import {
  BRICK_ID_VERSION, MATERIAL_DEFAULTS, RECTANGULAR, SLOPE, INNER_CORNER, TILE, CONVEX_CORNER, INVERTED_SLOPE,
  CONVEX_INVERTED_SLOPE, INVERTED_INNER_CORNER, RIDGE_TILE, ROUND_BRICK, ARCH_BRICK, MINIFIGURE, packRGB666, unpackRGB666,
  DOOR, DOOR_DESIGNS, encodeBrickId, decodeBrickId, formatBrickId, parseBrickId,
} from '../src/brick-id.mjs';
import { createBrickMaterial, directionYaw, MATERIAL_VALUES } from '../src/brick-mesh.mjs';
import { createFrustumBrickGeometry, hasPocketRow, PocketFitError, SUPPORTED_SHAPES } from '../src/frustum-brick.mjs';
import { normalizeFigure } from '../src/minifigure.mjs';

// The rectangular brick has no suffix in the preview title or export filename.
export const shapeNames = Object.freeze({
  [SLOPE]: 'Slope', [INNER_CORNER]: 'Inner Corner', [TILE]: 'Tile', [CONVEX_CORNER]: 'Convex Corner',
  [INVERTED_SLOPE]: 'Inverted Slope', [CONVEX_INVERTED_SLOPE]: 'Convex Inverted Slope',
  [INVERTED_INNER_CORNER]: 'Inverted Inner Corner',
  [RIDGE_TILE]: 'Ridge Tile',
  [ROUND_BRICK]: 'Round Brick',
  [ARCH_BRICK]: 'Arch Brick',
  [DOOR]: 'Door',
  [MINIFIGURE]: 'Minifigure',
});

export const defaults = Object.freeze({
  pitch: 10, clearance: 0.2, studHeight: 2.2, baseSize: 6.8, angleDegrees: 20,
  pocketBaseSize: 6.75, includeBottomPockets: true,
});

export const profiles = {
  pitch: ['Grid pitch', 0.1, 'mm'],
  clearance: ['Body clearance', 0.01, 'mm'],
  studHeight: ['Stud height', 0.05, 'mm'],
  baseSize: ['Stud base width', 0.05, 'mm'],
  angleDegrees: ['Taper from vertical', 1, '°'],
  pocketBaseSize: ['Pocket opening', 0.01, 'mm'],
};

export const properties = {
  roughness: ['Roughness', 0, 1],
  metalness: ['Metalness', 0, 1],
  transmission: ['Transmission', 0, 1],
  opacity: ['Opacity', 0, 1],
  emissiveIntensity: ['Emission', 0, 20],
  ior: ['Refractive index', 1, 2.33333334],
  thickness: ['Optical thickness', 0, 1000, 'mm'],
  specularIntensity: ['Specular intensity', 0, 1],
};

export const hexColor = color => '#' + color.toString(16).padStart(6, '0').toUpperCase();

// Keep the picker, saved JSON, preset matching and rendered appearance in sync.
export function studioColor(color) {
  return hexColor(unpackRGB666(packRGB666(color)));
}

export const presets = {
  Plastic: { color: studioColor('#D92323') },
  Gold: { color: studioColor('#FFD700'), metalness: 1, roughness: 7 },
  Aluminium: { color: studioColor('#C0C0C0'), metalness: 1, roughness: 10 },
  Chrome: { color: studioColor('#F5F7FF'), metalness: 1, roughness: 3 },
  Glass: { color: studioColor('#FFFFFF'), transmission: 7, roughness: 5 },
  Crystal: { color: studioColor('#FFFFFF'), transmission: 7, roughness: 2, iorCode: 6 },
};

export function preset(name) {
  if (!Object.hasOwn(presets, name)) throw new RangeError('Unknown preset.');
  return { ...MATERIAL_DEFAULTS, ...presets[name], overrides: {} };
}

export const materialFields = Object.freeze({
  roughness: 'roughness', metalness: 'metalness', transmission: 'transmission',
  opacity: 'opacity', emission: 'emissiveIntensity', iorCode: 'ior',
});
const fields = Object.keys(materialFields);
const codesFor = part => Object.fromEntries(fields.map(key => [key, part[key]]));

export function withCode(part, field, code) {
  if (!Object.hasOwn(materialFields, field)) throw new RangeError('Unknown material field.');
  const overrides = { ...part.overrides };
  delete overrides[materialFields[field]];
  return { ...part, [field]: code, overrides };
}

// Only exact matches move into the ID. Keep the last code beneath any custom value.
export function withPhysical(part, property, value) {
  if (!Object.hasOwn(properties, property) || !Number.isFinite(value)) {
    throw new TypeError('Enter a valid material value.');
  }
  const field = fields.find(key => materialFields[key] === property);
  if (field) {
    const code = MATERIAL_VALUES[property].indexOf(value);
    if (code !== -1) return withCode(part, field, code);
    if (field === 'metalness') throw new RangeError('Metalness must be 0 or 1.');
  }
  const overrides = { ...part.overrides, [property]: value };
  if ((property === 'thickness' && value === 0) || (property === 'specularIntensity' && value === 1)) {
    delete overrides[property];
  }
  return { ...part, overrides };
}

export const standard = () => ({
  studsX: 2, studsZ: 4, height: 'full', shapeType: RECTANGULAR, direction: 0, geometry: { ...defaults }, ...preset('Gold'),
});

export function door(doorDesign = 0, handleColor = 0) {
  return { ...standard(), ...preset('Plastic'), shapeType: DOOR, studsX: 4, studsZ: 1,
    doorDesign, handleColor, color: studioColor('#287DA1') };
}

// Older settings omit the handle color, which corresponds to brass in the ID.
function doorSettings({ shapeType, doorDesign = 0, handleColor = 0 }) {
  return shapeType === DOOR ? { doorDesign, handleColor } : {};
}

// The ID carries torso colour, finish, hair and seated posture. JSON also
// keeps each individual joint and colour. Omitted arms follow the torso.
function figureSettings({ studsX, studsZ, height, figure }) {
  if (studsX !== 2 || studsZ !== 1 || height !== 'full') {
    throw new RangeError('A Minifigure requires a 2 × 1 Full footprint.');
  }
  const { headColor, armColor, handColor, legColor, hairStyle, hairColor, pose } = normalizeFigure(figure);
  return {
    headColor: hexColor(headColor), ...(armColor == null ? {} : { armColor: hexColor(armColor) }),
    handColor: hexColor(handColor), legColor: hexColor(legColor), hairStyle, hairColor: hexColor(hairColor), pose,
  };
}

export function minifigure(pose = 'standing', appearance = {}) {
  const part = { ...standard(), ...preset('Plastic'), shapeType: MINIFIGURE, studsZ: 1 };
  return { ...part, figure: figureSettings({ ...part, figure: { ...appearance, pose } }) };
}

export function readID(text) {
  const part = decodeBrickId(parseBrickId(text.trim()));
  if (part.shapeType === MINIFIGURE) part.figure = figureSettings(part);
  return { ...part, color: hexColor(part.color), geometry: { ...defaults }, overrides: {} };
}

// A settings file is data only. Reconstruct the shape and validate each field before use.
export function fromFile(data) {
  const { studsX, studsZ, height, shapeType, direction, color, geometry, overrides } = data;
  if (!Number.isInteger(direction)) throw new Error('Settings must include an integer direction from 0 to 3.');
  if (!geometry || typeof geometry !== 'object' || Array.isArray(geometry) ||
      !overrides || typeof overrides !== 'object' || Array.isArray(overrides) ||
      !['full', 'quad'].includes(height) || !Number.isInteger(shapeType) || !fields.every(k => Number.isInteger(data[k])) ||
      Object.hasOwn(data, 'finish') || Object.hasOwn(data, 'surfaceModifier') ||
      typeof color !== 'string' || !/^#[0-9a-f]{6}$/i.test(color) ||
      Object.keys(geometry).some(k => !Object.hasOwn(defaults, k))) {
    throw new Error('Choose a Frustum v' + BRICK_ID_VERSION + ' settings file with an explicit color.');
  }
  const codes = codesFor(data);
  let part = { studsX, studsZ, height, shapeType, direction, color: studioColor(color), ...codes, geometry, overrides: {} };
  if (shapeType === MINIFIGURE) part.figure = figureSettings(data);
  else if (Object.hasOwn(data, 'figure')) throw new Error('Figure settings require shape 42.');
  if (shapeType !== DOOR && (Object.hasOwn(data, 'doorDesign') || Object.hasOwn(data, 'handleColor'))) {
    throw new Error('Door design and handle color require shape 11.');
  }
  const design = doorSettings(data);
  Object.assign(part, design);
  encodeBrickId(studsX, studsZ, height, color, { shapeType, direction, ...codes,
    ...(part.figure && { figure: part.figure }), ...design });
  for (const [key, value] of Object.entries(overrides)) part = withPhysical(part, key, value);
  return part;
}

export function build(part, previous) {
  const { studsX, studsZ, height, shapeType = RECTANGULAR, direction = 0, color, geometry: g, overrides } = part;
  const figure = shapeType === MINIFIGURE ? figureSettings(part) : null;
  const design = doorSettings(part);
  const encoded = encodeBrickId(studsX, studsZ, height, color, { shapeType, direction, ...codesFor(part),
    ...(figure && { figure }), ...design });
  for (const [k, value] of Object.entries(overrides)) {
    if (k === 'metalness') throw new RangeError('Set metalness directly to 0 or 1.');
    if (!Object.hasOwn(properties, k)) throw new Error('Unknown material override.');
    const [label, min, max] = properties[k];
    if (!Number.isFinite(value) || value < min || value > max) throw new RangeError(label + ' must be between ' + min + ' and ' + (+max.toFixed(3)) + '.');
  }
  if (typeof g.includeBottomPockets !== 'boolean' || !Object.keys(profiles).every(k => Number.isFinite(g[k]))) {
    throw new TypeError('Enter all geometry values.');
  }
  const body = g.pitch * (height === 'quad' ? 1 : 4) / 3;
  const tile = shapeType === TILE || shapeType === RIDGE_TILE;
  const inset = 2 * g.studHeight * Math.tan(g.angleDegrees * Math.PI / 180);
  const tip = g.baseSize - inset, ceiling = g.pocketBaseSize - inset;
  if (g.pitch <= 0 || g.pitch > 10000 || g.studHeight <= 0 || g.studHeight > 10000) throw new RangeError('Pitch and stud height must be positive and at most 10,000 mm.');
  if (g.clearance < 0 || g.clearance >= g.pitch) throw new RangeError('Clearance must be zero or more and smaller than the pitch.');
  if (g.angleDegrees < 0 || g.angleDegrees >= 90) throw new RangeError('Choose a taper from 0° to below 90°.');
  if (g.includeBottomPockets && hasPocketRow(shapeType, studsZ, studsX)) {
    if (g.studHeight >= body) throw new PocketFitError('Reduce ' + (tile ? 'pocket depth' : 'stud height') + ' below the body height of ' + body.toFixed(3) + ' mm.');
    if (g.pocketBaseSize >= g.pitch - g.clearance || ceiling <= 0) throw new PocketFitError('Pocket width must exceed ' + inset.toFixed(3) + ' mm and stay below ' + (g.pitch - g.clearance).toFixed(3) + ' mm.');
  }
  // Unassigned shapes retain their own code but use a rectangular preview.
  const placeholder = !SUPPORTED_SHAPES.includes(shapeType) || (shapeType === DOOR && !DOOR_DESIGNS[design.doorDesign]);
  const renderedType = placeholder ? RECTANGULAR : shapeType;
  const door = renderedType === DOOR;
  const appearance = figure ? { figure, color: studioColor(color) } : door ? { ...design, color: studioColor(color) } : {};
  const key = JSON.stringify([renderedType, studsX, studsZ, height, g, appearance]);
  const geometry = key === previous?.key ? previous.geometry :
    createFrustumBrickGeometry(studsX, studsZ, { ...g, height, shapeType: renderedType, ...appearance });
  const triangleCount = placeholder ? null : (geometry.index ?? geometry.attributes.position).count / 3;
  const { slope, round, arch, studCount } = geometry.userData;
  const hasStuds = studCount > 0;
  const material = createBrickMaterial(encoded);
  if (placeholder && shapeType === DOOR) {
    material.vertexColors = false;
    material.color.set(studioColor(color));
  }
  const base = Object.fromEntries(Object.keys(properties).map(k => [k, material[k]]));
  Object.assign(material, overrides);
  if (material.emissiveIntensity > 0) material.emissive.set(door ? studioColor(color) : material.color);
  else material.emissive.set(0);
  material.transparent = material.opacity < 1;
  material.depthWrite = material.opacity === 1;
  material.visible = material.opacity > 0;
  const custom = Object.keys(defaults).some(k => defaults[k] !== g[k]) || Object.keys(overrides).length > 0;
  const id = custom ? null : formatBrickId(encoded);
  // Keep the mesh in local coordinates and fit the camera to its placed footprint.
  const [x, z] = direction % 2 ? [studsZ, studsX] : [studsX, studsZ];
  let size = [x * g.pitch - g.clearance, z * g.pitch - g.clearance, body + (hasStuds ? g.studHeight : 0)];
  if (figure || door) {
    // Poses and door leaves have physical extents distinct from their mounting footprint.
    if (!geometry.boundingBox) geometry.computeBoundingBox();
    const { min, max } = geometry.boundingBox;
    const width = max.x - min.x, depth = max.z - min.z;
    size = [...(direction % 2 ? [depth, width] : [width, depth]), max.y - min.y];
  }
  return { key, id, placeholder, material, base, geometry, triangleCount, slope, round, arch, studCount, hasStuds, tip, ceiling, body, size, figure, door, yaw: directionYaw(direction) };
}
