import assert from 'node:assert/strict';
import test from 'node:test';
import { Color, Mesh } from 'three';
import { STLLoader } from 'three/addons/loaders/STLLoader.js';
import {
  ARCH_BRICK, CONVEX_CORNER, CONVEX_INVERTED_SLOPE, INNER_CORNER, INVERTED_INNER_CORNER, INVERTED_SLOPE,
  IOR_VALUES, RECTANGULAR, RIDGE_TILE, ROUGHNESS_VALUES, ROUND_BRICK, SLOPE, TILE,
  DOOR, DOOR_DESIGNS, HAIR_STYLES, MINIFIGURE, encodeBrickId, formatBrickId,
} from '../src/brick-id.mjs';
import { createFrustumBrickGeometry, SUPPORTED_SHAPES } from '../src/frustum-brick.mjs';
import { POSES } from '../src/minifigure.mjs';
import { encodeBrick } from '../web/export.mjs';
import {
  build, defaults, door, fromFile, minifigure, preset, properties, readID, shapeNames, standard, withCode, withPhysical,
} from '../web/parameters.mjs';

const crystalID = '0x17600703FFFF2061';
const goldID = '0x17301003FD407061';
const glassID = '0x17300703FFFF5061';
const aluminiumID = '0x17301002FBEFA061';
const levels = Array.from({ length: 8 }, (_, i) => i / 7);
const codes = [
  ['iorCode', 'ior', IOR_VALUES], ['roughness', 'roughness', ROUGHNESS_VALUES],
  ['metalness', 'metalness', [0, 1]], ['transmission', 'transmission', levels],
  ['opacity', 'opacity', levels], ['emission', 'emissiveIntensity', levels.map(x => 2 * x)],
];

test('the 2 × 4 Full presets reproduce the reference IDs and reuse geometry', () => {
  const part = standard();
  assert.deepEqual(readID(goldID), part);
  assert.equal(part.iorCode, 3);
  assert.equal(part.opacity, 7);
  assert.equal(part.shapeType, 0);
  assert.equal(part.direction, 0);
  const first = build(part);
  assert.equal(first.placeholder, false);
  assert.deepEqual(first.size, [19.8, 39.8, 40 / 3 + 2.2]);
  for (const [name, id, roughness, metalness, transmission, ior] of [
    ['Crystal', crystalID, 0.02, 0, 1, 1.65],
    ['Glass', glassID, 0.12, 0, 1, 1.50],
    ['Gold', goldID, 0.20, 1, 0, 1.50],
    ['Aluminium', aluminiumID, 0.35, 1, 0, 1.50],
  ]) {
    const next = { ...part, ...preset(name) };
    assert.deepEqual(readID(id), next);
    const model = build(next, first);
    assert.equal(model.id, id);
    assert.equal(model.geometry, first.geometry);
    assert.equal(model.material.color.getHex(), parseInt(next.color.slice(1), 16));
    assert.equal(model.material.metalness, metalness);
    assert.equal(model.material.transmission, transmission);
    assert.equal(model.material.opacity, 1);
    assert.equal(model.material.roughness, roughness);
    assert.equal(model.material.ior, ior);
  }
  for (const [name, color] of [['Plastic', '#DB2424'], ['Chrome', '#F7F7FF']]) {
    const next = { ...part, ...preset(name) };
    assert.equal(next.color, color);
    assert.deepEqual(readID(build(next).id), next);
  }
});

test('Studio rotates world dimensions while keeping local dimensions and reusing geometry', () => {
  const source = standard();
  const reference = build(source);
  const ids = [goldID, '0x17303003FD407061', '0x17305003FD407061', '0x17307003FD407061'];
  for (const [direction, id] of ids.entries()) {
    const part = { ...source, direction };
    const restored = fromFile(JSON.parse(JSON.stringify({ ...part, id: goldID })));
    assert.deepEqual(restored, part);
    assert.deepEqual(readID(id), part);
    const model = build(restored, reference);
    assert.equal(model.id, id);
    assert.equal(model.geometry, reference.geometry);
    assert.ok(Math.abs(model.yaw + direction * Math.PI / 2) < 1e-12);
    const [x, z] = direction % 2 ? [39.8, 19.8] : [19.8, 39.8];
    assert.deepEqual(model.size, [x, z, 40 / 3 + 2.2]);
    const crystal = build({ ...part, ...preset('Crystal') }, model);
    assert.equal(crystal.yaw, model.yaw);
    assert.equal(readID(crystal.id).direction, direction);
  }
  const withoutDirection = standard();
  delete withoutDirection.direction;
  assert.throws(() => fromFile(withoutDirection), /direction/);
  for (const direction of [-1, 4, 90, 1.5, '2', null, false, NaN, Infinity]) {
    assert.throws(() => fromFile({ ...source, direction }));
    assert.throws(() => build({ ...source, direction }));
  }
});

test('all shape types survive IDs and settings with unassigned shapes marked as placeholders', () => {
  const source = standard();
  const reference = build(source);
  for (let shapeType = 0; shapeType < 64; shapeType++) {
    const part = shapeType === MINIFIGURE ? minifigure() : shapeType === DOOR ? door() : { ...source, shapeType };
    const model = build(part, reference);
    assert.equal(model.placeholder, shapeType >= 12 && shapeType !== MINIFIGURE);
    const expected = model.placeholder ? reference.geometry : createFrustumBrickGeometry(part.studsX, part.studsZ, { shapeType });
    assert.deepEqual(model.geometry.attributes.position.array, expected.attributes.position.array);
    assert.equal(model.id, shapeType === MINIFIGURE ? '0x173000AB62498001' : shapeType === DOOR ? '0x1730002CA7E88000' :
      formatBrickId(BigInt(goldID) | (BigInt(shapeType) << 34n)));
    assert.deepEqual(readID(model.id), part);
    assert.deepEqual(fromFile(JSON.parse(JSON.stringify(part))), part);
  }
  const quad = { ...source, height: 'quad', color: '#000000', shapeType: 63, direction: 3 };
  const model = build(quad);
  assert.equal(model.placeholder, true);
  assert.deepEqual(model.size, [39.8, 19.8, 10 / 3 + 2.2]);
  assert.deepEqual(readID(model.id), quad);
  assert.equal(model.material.color.getHex(), 0);
  assert.equal(build({ ...quad, shapeType: 0 }, model).placeholder, false);
});

test('Studio counts mesh triangles through rotation and pocket edits and omits placeholder counts', () => {
  const part = readID('0x1730001BFFFF8021');
  const corner = build(part);
  assert.equal(corner.triangleCount, 90);
  const turned = build({ ...part, direction: 1 }, corner);
  assert.equal(turned.geometry, corner.geometry);
  assert.equal(turned.triangleCount, 90);
  const solid = build({ ...part, geometry: { ...defaults, includeBottomPockets: false } }, turned);
  assert.equal(solid.triangleCount, 74);

  const brick = build({ ...part, shapeType: 0 });
  assert.equal(brick.triangleCount, 124);
  const placeholder = build({ ...part, shapeType: 12 }, brick);
  assert.equal(placeholder.geometry, brick.geometry);
  assert.equal(placeholder.triangleCount, null);

  const full = standard();
  const tile = { ...full, shapeType: TILE };
  const flat = { ...defaults, includeBottomPockets: false };
  assert.equal(build(full).triangleCount, 220);
  assert.equal(build({ ...full, studsX: 4, studsZ: 2 }).triangleCount, 220);
  assert.equal(build({ ...full, geometry: flat }).triangleCount, 116);
  assert.equal(build(tile).triangleCount, 116);
  assert.equal(build({ ...tile, geometry: flat }).triangleCount, 12);
});

test('every shape exports the rotated print mesh and leaves its compact preview intact', async () => {
  const geometry = { ...defaults, pitch: 12, clearance: 0.4, studHeight: 3 };
  const part = { ...standard(), direction: 1, height: 'quad', geometry };
  // Expected preview and STL triangle counts for this 2 × 4 footprint.
  const counts = {
    [RECTANGULAR]: [220, 268], [TILE]: [116, 140], [RIDGE_TILE]: [120, 144],
    [INNER_CORNER]: [188, 226], [INVERTED_INNER_CORNER]: [188, 226],
    [SLOPE]: [148, 176], [INVERTED_SLOPE]: [148, 176],
    [CONVEX_CORNER]: [138, 162], [CONVEX_INVERTED_SLOPE]: [138, 162],
    [ROUND_BRICK]: [626, 626], [ARCH_BRICK]: [248, 272],
  };
  for (const shapeType of SUPPORTED_SHAPES) {
    const settings = shapeType === MINIFIGURE ? { ...minifigure('waving', { hairStyle: 'swept' }), direction: 1 }
      : shapeType === DOOR ? { ...door(4), direction: 1 } : { ...part, shapeType };
    const model = build(settings);
    const mesh = new Mesh(model.geometry, model.material);
    mesh.rotation.y = model.yaw;
    mesh.position.y = -model.size[2] / 2;
    const preview = mesh.geometry.attributes.position.array.slice();
    const print = createFrustumBrickGeometry(settings.studsX, settings.studsZ, {
      ...settings.geometry, shapeType, height: settings.height, doorDesign: settings.doorDesign, figure: settings.figure, allowTJunctions: false,
    }).attributes.position;

    const file = await encodeBrick('stl', mesh, settings);
    const actual = new STLLoader().parse(await file.arrayBuffer()).attributes.position;
    if (shapeType !== MINIFIGURE && shapeType !== DOOR) {
      assert.deepEqual([model.triangleCount, actual.count / 3], counts[shapeType], shapeNames[shapeType]);
    }
    assert.equal(actual.count, print.count);
    // Direction 1 followed by conversion to Z up maps (x, y, z) to (-z, -x, y).
    for (let i = 0; i < print.count; i++) {
      assert.ok(Math.abs(actual.getX(i) + print.getZ(i)) < 1e-6);
      assert.ok(Math.abs(actual.getY(i) + print.getX(i)) < 1e-6);
      assert.ok(Math.abs(actual.getZ(i) - print.getY(i)) < 1e-6);
    }
    assert.deepEqual(mesh.geometry.attributes.position.array, preview);
  }
});

test('the triangle overlay receives consecutive vertex triples for every supported shape', () => {
  for (const shapeType of SUPPORTED_SHAPES) {
    const model = build(shapeType === MINIFIGURE ? minifigure() : shapeType === DOOR ? door() : { ...standard(), shapeType });
    // The preview shader uses gl_VertexID % 3 to identify each triangle corner.
    assert.equal(model.geometry.index, null);
    assert.equal(model.geometry.attributes.position.count, 3 * model.triangleCount);
  }
});

test('Studio door IDs, settings, dimensions and cached geometry follow the selected design', () => {
  let prev;
  for (const design of DOOR_DESIGNS.keys()) {
    const part = door(design);
    const model = build(part, prev);
    assert.equal(model.id, '0x1730002CA7E8800'+design);
    assert.deepEqual(readID(model.id), part);
    assert.deepEqual(fromFile(JSON.parse(JSON.stringify(part))), part);
    assert.equal(model.geometry.userData.doorDesign, design);
    assert.notEqual(model.geometry, prev?.geometry);
    assert.equal(model.hasStuds, false);
    assert.equal(model.placeholder, false);
    assert.equal(model.door, true);
    assert.equal(model.material.vertexColors, true);
    const turned = build({ ...part, direction: 3 }, model);
    assert.equal(turned.geometry, model.geometry);
    assert.deepEqual(turned.size.map(x=>+x.toFixed(2)), [2.6,39.2,62.27]);
    assert.notEqual(build({ ...part, color: '#000000' }, model).geometry, model.geometry);
    prev = model;
  }
  const legacy = door(1);
  delete legacy.handleColor;
  assert.deepEqual(fromFile(legacy),door(1,0));
  const lavender = door(1,31);
  assert.deepEqual(fromFile(JSON.parse(JSON.stringify(lavender))),lavender);
  const colored = build(lavender,build(legacy));
  assert.equal(colored.id,'0x1730002CA7E883E1');
  assert.deepEqual(readID(colored.id),lavender);
  assert.equal(colored.geometry.userData.handleColor,31);
  const reserved = readID('0x1730002CA7E883FF');
  assert.equal(reserved.doorDesign,31);
  assert.equal(reserved.handleColor,31);
  assert.equal(build(reserved).placeholder, true);
  assert.equal(build(fromFile(reserved)).id, '0x1730002CA7E883FF');
  for (const invalid of [{...door(),doorDesign:'3'}, {...door(),doorDesign:32},
    {...door(),handleColor:32}, {...door(),handleColor:null}, {...standard(),handleColor:1},
    {...door(),height:'quad'}, {...standard(),doorDesign:1}]) assert.throws(() => fromFile(invalid));
});

test('Minifigure settings retain individual joint angles and extra colors beyond the ID', () => {
  const standardFigure = minifigure();
  const id = '0x173000AB62498001';
  assert.deepEqual(readID(id), standardFigure);
  assert.equal(shapeNames[MINIFIGURE], 'Minifigure');
  for (const [name, pose] of Object.entries(POSES)) {
    const part = fromFile({ ...standardFigure, figure: { pose: name, armColor: 'torso' } });
    assert.deepEqual(part.figure.pose, pose);
    assert.equal(Object.hasOwn(part.figure, 'armColor'), false);
    assert.equal(build(part).id, name === 'sitting' ? '0x173000AB62498401' : id);
  }
  const figure = {
    ...standardFigure.figure,
    headColor: '#CE7342', armColor: '#13A646', handColor: '#68CFB0', legColor: '#530C87',
    pose: { head: -12, leftArm: 45, rightArm: 127, leftLeg: -18, rightLeg: 34 },
  };
  const part = { ...standardFigure, figure };
  const saved = fromFile(JSON.parse(JSON.stringify({ ...part, id })));
  assert.deepEqual(saved, part);
  const model = build(saved);
  assert.equal(model.id, id);
  assert.equal(model.geometry.userData.pocketCount, 2);
  assert.equal(model.material.vertexColors, true);
  assert.equal(model.material.color.getHex(), 0xffffff);
  const turned = build({ ...saved, direction: 1 }, model);
  assert.equal(turned.geometry, model.geometry);
  const { min, max } = model.geometry.boundingBox;
  assert.deepEqual(turned.size, [max.z-min.z, max.x-min.x, max.y-min.y]);
  const recolored = build({ ...saved, color: '#000000' }, model);
  assert.notEqual(recolored.id, id);
  assert.notDeepEqual(recolored.geometry.attributes.color.array, model.geometry.attributes.color.array);
  const seated = build(minifigure('sitting'), model);
  assert.notDeepEqual(seated.geometry.attributes.position.array, model.geometry.attributes.position.array);
  assert.deepEqual(readID(seated.id), minifigure('sitting'));
});

test('Minifigure IDs restore hair, snapped palette colors and sitting with the same footprint', () => {
  const hair = { hairStyle: 'swept', hairColor: '#663D2A' };
  const standing = minifigure('standing', hair);
  const waving = minifigure('waving', hair);
  const seated = minifigure('sitting', hair);
  assert.equal(build(waving).id, '0x173000AB62498062');
  assert.deepEqual(readID(build(waving).id), standing);
  assert.equal(build(seated).id, '0x173000AB62498462');
  assert.deepEqual(readID(build(seated).id), seated);
  const custom = minifigure({ ...POSES.sitting, head: 35, leftArm: -22 }, hair);
  assert.equal(build(custom).id, build(seated).id);
  assert.deepEqual(fromFile(JSON.parse(JSON.stringify(custom))), custom);
  custom.figure.pose.leftLeg = 89;
  assert.equal(build(custom).id, build(standing).id);
  const bald = build(minifigure());
  for (const hairStyle of HAIR_STYLES) {
    const settings = fromFile({ ...standing, figure: { hairStyle, hairColor: '#663D29' } });
    assert.equal(settings.figure.hairColor, '#663D2A');
    const model = build(settings, bald);
    assert.deepEqual(readID(model.id), settings);
    assert.equal(model.size[2] > bald.size[2], hairStyle !== 'none');
  }
});

test('Minifigure import rejects incompatible footprints and invalid joint or color settings', () => {
  const part = minifigure();
  for (const [x, z, height] of [[1, 2, 'full'], [2, 1, 'quad'], [2, 4, 'full']]) {
    const wrong = { ...part, studsX: x, studsZ: z, height };
    assert.throws(() => fromFile(wrong), /2 × 1 Full/);
    assert.throws(() => build(wrong), /2 × 1 Full/);
  }
  assert.throws(() => readID('0x173000AB62498005'));
  for (const figure of [{ pose: 'unknown' }, { pose: { leftArm: 181 } }, { headColor: '#FFF' },
    { hairStyle: 'unknown' }, { hairColor: 'abc' }]) {
    assert.throws(() => fromFile({ ...part, figure }));
  }
  assert.throws(() => fromFile({ ...standard(), figure: part.figure }));
});

async function glbData(t, part, model) {
  // The Three.js binary exporter uses the browser FileReader API.
  if (!globalThis.FileReader) {
    globalThis.FileReader = class {
      async readAsArrayBuffer(blob) { this.result = await blob.arrayBuffer(); this.onloadend(); }
    };
    t.after(() => { delete globalThis.FileReader; });
  }
  const mesh = new Mesh(model.geometry, model.material);
  mesh.rotation.y = model.yaw;
  const glb = await encodeBrick('glb', mesh, { ...part, id: model.id });
  const bytes = await glb.arrayBuffer();
  const end = 20 + new DataView(bytes).getUint32(12, true);
  const scene = JSON.parse(new TextDecoder().decode(bytes.slice(20, end)));
  const colors = scene.accessors[scene.meshes[0].primitives[0].attributes.COLOR_0];
  const offset = scene.bufferViews[colors.bufferView].byteOffset + (colors.byteOffset ?? 0);
  const rgb = new Float32Array(bytes, end + 8 + offset, colors.count * 3);
  assert.deepEqual(rgb, model.geometry.attributes.color.array);
  function indices(primitive) {
    const accessor = scene.accessors[primitive.indices];
    const view = scene.bufferViews[accessor.bufferView];
    const Type = accessor.componentType === 5123 ? Uint16Array : Uint32Array;
    return new Type(bytes, end + 8 + view.byteOffset + (accessor.byteOffset ?? 0), accessor.count);
  }
  return { scene, rgb, indices };
}

test('door GLB keeps the selected design, handle color, direction, ID and vertex paint', async t => {
  const part = { ...door(3,16), direction: 2 };
  const model = build(part);
  const { scene } = await glbData(t, part, model);
  assert.equal(scene.nodes.length, 1);
  assert.equal(scene.meshes[0].primitives.length, 1);
  const { extras, matrix } = scene.nodes[0];
  assert.equal(extras.brickId, '0x1730402CA7E88203');
  assert.equal(extras.doorDesign, 3);
  assert.equal(extras.handleColor, 16);
  assert.equal(extras.direction, 2);
  assert.equal(matrix[0], -1);
  assert.equal(matrix[10], -1);
});

test('Studio and GLB apply emission to each paint at both coded and custom intensities', async t => {
  const french = { ...door(2, 16), color: '#000000', metalness: 1 };
  const off = build(french);
  for (const part of [withCode(french, 'emission', 7), withPhysical(french, 'emissiveIntensity', .375),
    withCode(minifigure('waving'), 'emission', 2)]) {
    const model = build(part, off);
    const intensity = part.overrides.emissiveIntensity ?? part.emission * 2 / 7;
    assert.equal(model.material.emissiveIntensity, intensity);
    assert.equal(model.material.emissive.getHex(), 0xffffff);
    if (model.door) assert.equal(model.geometry, off.geometry);
    const { scene, rgb, indices } = await glbData(t, part, model);
    const primitives = scene.meshes[0].primitives;
    const seen = new Set(), swatches = new Set();
    for (const primitive of primitives) {
      const m = scene.materials[primitive.material];
      assert.equal(m.pbrMetallicRoughness.metallicFactor, part.metalness);
      const strength = m.extensions?.KHR_materials_emissive_strength?.emissiveStrength ?? 1;
      const emitted = (m.emissiveFactor ?? [0,0,0]).map(c => c * strength);
      const vertices = indices(primitive);
      swatches.add(new Color().fromArray(rgb, 3 * vertices[0]).getHex());
      for (const i of vertices) {
        assert.ok(!seen.has(i));
        seen.add(i);
        for (let k = 0; k < 3; k++) assert.ok(Math.abs(emitted[k] - intensity * rgb[3*i+k]) < 1e-6);
      }
    }
    assert.equal(seen.size, rgb.length / 3);
    assert.equal(swatches.size, primitives.length);
    if (model.door) assert.deepEqual(swatches, new Set([0, 0xcc3032, 0x24455d]));
    assert.equal(model.geometry.index, null);
    assert.deepEqual(model.geometry.groups, []);
    assert.equal(model.material.emissiveIntensity, intensity);
  }
  const dark = build(withCode(french, 'emission', 0), off);
  assert.equal(dark.material.emissive.getHex(), 0);
  assert.equal(dark.material.emissiveIntensity, 0);
});

test('Minifigure GLB carries each vertex color and the current pose', async t => {
  const part = minifigure('waving', { hairStyle: 'bun', hairColor: '#663D2A' });
  part.figure.armColor = '#24BCBD';
  const model = build(part);
  const { scene, rgb } = await glbData(t, part, model);
  assert.deepEqual(scene.nodes[0].extras.figure, part.figure);
  const swatches = new Set();
  for (let i=0; i<rgb.length; i+=3) swatches.add(new Color().fromArray(rgb, i).getHexString().toUpperCase());
  for (const key of ['headColor', 'armColor', 'handColor', 'legColor', 'hairColor']) {
    assert.ok(swatches.has(part.figure[key].slice(1)), key);
  }
  assert.ok(swatches.has(part.color.slice(1)));
});

test('Studio switches between Slope and rectangular meshes and only counts studs for a rear row', () => {
  for (const height of ['full', 'quad']) {
    const body = height === 'full' ? 40 / 3 : 10 / 3;
    for (const studsZ of [1, 3]) {
      const brick = { ...standard(), studsX: 4, studsZ, height };
      const part = { ...brick, shapeType: SLOPE };
      const rectangle = build(brick);
      const model = build(part, rectangle);
      assert.equal(model.placeholder, false);
      assert.equal(model.slope.hasStuds, studsZ > 1);
      assert.notDeepEqual(model.geometry.attributes.position.array, rectangle.geometry.attributes.position.array);
      assert.deepEqual(readID(model.id), part);
      const overall = body + (studsZ === 1 ? 0 : 2.2);
      assert.deepEqual(model.size, [39.8, 10 * studsZ - 0.2, overall]);
      const rotated = build({ ...part, direction: 1 }, model);
      assert.equal(rotated.geometry, model.geometry);
      assert.deepEqual(rotated.size, [10 * studsZ - 0.2, 39.8, overall]);
      assert.deepEqual(build(brick, model).geometry.attributes.position.array, rectangle.geometry.attributes.position.array);
    }
  }
});

test('Studio switches to Inner Corner, preserves its profile on rotation and handles a studless 1×1', () => {
  const blue = readID('0x17300008056F8021');
  assert.equal(blue.shapeType, INNER_CORNER);
  assert.equal(blue.color, '#0055BE');
  for (const height of ['full', 'quad']) {
    const body = height === 'full' ? 40 / 3 : 10 / 3;
    for (const [studsX, studsZ, count] of [[1, 1, 0], [1, 5, 1], [4, 1, 1], [2, 2, 3], [4, 3, 6]]) {
      const part = { ...blue, studsX, studsZ, height };
      const straight = build({ ...part, shapeType: SLOPE });
      const model = build(part, straight);
      assert.equal(model.placeholder, false);
      assert.notEqual(model.geometry, straight.geometry);
      assert.equal(model.slope.studCount, count);
      assert.equal(model.slope.hasStuds, count > 0);
      assert.deepEqual(model.slope, model.geometry.userData.slope);
      const overall = body + (count ? 2.2 : 0);
      assert.deepEqual(model.size, [studsX * 10 - 0.2, studsZ * 10 - 0.2, overall]);
      assert.deepEqual(fromFile(JSON.parse(JSON.stringify(part))), part);
      assert.deepEqual(readID(model.id), part);
      const turned = build({ ...part, direction: 3 }, model);
      assert.equal(turned.geometry, model.geometry);
      assert.deepEqual(turned.size, [studsZ * 10 - 0.2, studsX * 10 - 0.2, overall]);
    }
  }
});

test('Studio switches to a studless Tile and preserves its dimensions and settings on rotation', () => {
  const tile = readID('0x1730000E8A6A8461');
  assert.equal(tile.shapeType, TILE);
  const slope = build({ ...tile, shapeType: SLOPE });
  const model = build(tile, slope);
  assert.equal(model.hasStuds, false);
  assert.equal(model.slope, undefined);
  assert.deepEqual(model.size, [19.8, 39.8, 10 / 3]);
  const turned = build({ ...tile, direction: 1 }, model);
  assert.equal(turned.geometry, model.geometry);
  assert.deepEqual(turned.size, [39.8, 19.8, 10 / 3]);
  assert.deepEqual(readID(turned.id), { ...tile, direction: 1 });
  const brick = build({ ...tile, shapeType: 0 }, turned);
  assert.equal(brick.hasStuds, true);
  assert.deepEqual(brick.size, [19.8, 39.8, 10 / 3 + 2.2]);

  // The disabled stud and pocket widths shouldn't limit the pitch of a solid Tile.
  const custom = { ...tile, height: 'full', geometry: { ...defaults, pitch: 6, includeBottomPockets: false } };
  const restored = fromFile(JSON.parse(JSON.stringify(custom)));
  assert.deepEqual(restored, custom);
  const flat = build(restored, brick);
  assert.equal(flat.id, null);
  assert.deepEqual(flat.size, [11.8, 23.8, 8]);
});

test('Ridge Tile rotates its studless roof and preserves the pocket grid in settings', () => {
  const tile = readID('0x17300023058A8042');
  assert.equal(tile.shapeType, RIDGE_TILE);
  assert.equal(shapeNames[tile.shapeType], 'Ridge Tile');
  assert.equal(tile.color, '#C25928');
  assert.equal(build(tile).triangleCount, 136);
  for (const height of ['full', 'quad']) {
    const body = height === 'full' ? 40 / 3 : 10 / 3;
    for (const [studsX, studsZ] of [[1, 1], [3, 3], [2, 4]]) {
      const part = { ...tile, height, studsX, studsZ };
      const flat = build({ ...part, shapeType: TILE });
      const model = build(part, flat);
      assert.notEqual(model.geometry, flat.geometry);
      assert.equal(model.hasStuds, false);
      assert.equal(model.slope.ridgeTile, true);
      assert.equal(model.slope.run, (10 * studsZ - 0.2) / 2);
      assert.equal(model.slope.pocketCount, studsX * studsZ);
      const turned = { ...part, direction: 1 };
      const rotated = build(fromFile(JSON.parse(JSON.stringify(turned))), model);
      assert.equal(rotated.geometry, model.geometry);
      assert.deepEqual(readID(rotated.id), turned);
      assert.deepEqual(rotated.size, [studsZ * 10 - 0.2, studsX * 10 - 0.2, body]);
    }
  }
});

test('Ridge Tile validates pocket depth only when the pockets are enabled', () => {
  const part = { ...readID('0x17300023058A8442'), geometry: { ...defaults, studHeight: 4 } };
  assert.throws(() => build(part), /pocket depth/);
  const solid = build({ ...part, geometry: { ...part.geometry, includeBottomPockets: false } });
  assert.equal(solid.id, null);
  assert.equal(solid.slope.pocketCount, 0);
  assert.equal(solid.triangleCount, 16);
  assert.deepEqual(solid.size, [29.8, 29.8, 10 / 3]);
});

test('Round Brick keeps the connector grid and overall height through rotation and settings', () => {
  const blue = readID('0x1730002497708042');
  assert.equal(blue.shapeType, ROUND_BRICK);
  assert.equal(shapeNames[blue.shapeType], 'Round Brick');
  assert.equal(blue.color, '#2475C2');
  assert.equal(build(blue).triangleCount, 628);
  for (const height of ['full', 'quad']) {
    const body = height === 'full' ? 40 / 3 : 10 / 3;
    for (const [studsX, studsZ, count, partials] of [
      [1, 1, 1, 0], [1, 2, 0, 2], [2, 1, 0, 2], [2, 2, 0, 4],
      [3, 3, 5, 4], [2, 4, 4, 4], [6, 6, 24, 8],
    ]) {
      const part = { ...blue, studsX, studsZ, height };
      const model = build(part);
      assert.equal(model.slope, undefined);
      assert.equal(model.studCount, count);
      assert.equal(model.round.pocketCount, count);
      assert.equal(model.round.partialPocketCount, partials);
      if (partials) assert.equal(model.round.partialPocketSize, 7);
      const turned = { ...part, direction: 1 };
      const rotated = build(fromFile(JSON.parse(JSON.stringify(turned))), model);
      assert.equal(rotated.geometry, model.geometry);
      assert.deepEqual(readID(rotated.id), turned);
      assert.deepEqual(rotated.size, [studsZ * 10 - 0.2, studsX * 10 - 0.2, body + (count ? 2.2 : 0)]);
    }
  }
});

test('Round Brick recalculates the cells that fit after changing either connector width', () => {
  const part = { ...standard(), shapeType: ROUND_BRICK, studsZ: 2 };
  const resize = (edit, previous) => build({ ...part, geometry: { ...defaults, ...edit } }, previous);
  const narrow = resize({ baseSize: 3.8 });
  assert.equal(narrow.studCount, 0);
  assert.equal(narrow.round.partialPocketCount, 4);
  assert.equal(narrow.round.partialPocketSize, 6.95);
  const paired = resize({ baseSize: 3.8, pocketBaseSize: 3.8 }, narrow);
  assert.equal(paired.studCount, 4);
  assert.equal(paired.round.pocketCount, 4);
  assert.equal(paired.round.partialPocketCount, 0);
  const solid = resize({ baseSize: 3.8, includeBottomPockets: false }, paired);
  assert.equal(solid.id, null);
  assert.equal(solid.studCount, 4);
  assert.equal(solid.round.pocketCount, 0);
  assert.equal(solid.round.partialPocketCount, 0);
  const smooth = resize({ includeBottomPockets: false }, narrow);
  assert.equal(smooth.studCount, 0);
  assert.equal(smooth.round.partialPocketCount, 0);
});

test('Arch Brick rotates its tunnel and keeps the end columns for pockets', () => {
  const amber = readID('0x1730002B9AD48003');
  assert.equal(amber.shapeType, ARCH_BRICK);
  assert.equal(shapeNames[amber.shapeType], 'Arch Brick');
  assert.equal(amber.color, '#E7AE51');
  assert.equal(build(amber).triangleCount, 228);
  for (const height of ['full', 'quad']) {
    const body = height === 'full' ? 40 / 3 : 10 / 3;
    for (const [studsX, studsZ, radiusX, pockets] of [[1, 1, 2.45, 0], [2, 4, 4.95, 0], [3, 2, 5, 4], [4, 1, 10, 2]]) {
      const part = { ...amber, height, studsX, studsZ };
      const model = build(part);
      assert.equal(model.studCount, studsX * studsZ);
      assert.equal(model.arch.radiusX, radiusX);
      assert.equal(model.arch.rise, body * 3 / 4);
      assert.equal(model.arch.pocketCount, pockets);
      const turned = { ...part, direction: 1 };
      const rotated = build(fromFile(JSON.parse(JSON.stringify(turned))), model);
      assert.equal(rotated.geometry, model.geometry);
      assert.deepEqual(readID(rotated.id), turned);
      assert.deepEqual(rotated.size, [studsZ * 10 - 0.2, studsX * 10 - 0.2, body + 2.2]);
    }
  }
});

test('Arch Brick restores pocket validation once the two feet fit whole cells', () => {
  const part = { ...readID('0x1730002B9AD48403'), geometry: { ...defaults, studHeight: 4 } };
  const narrow = build({ ...part, studsX: 2 });
  assert.equal(narrow.arch.pocketCount, 0);
  assert.throws(() => build({ ...part, studsX: 3 }, narrow), /stud height/);
  const solid = build({ ...part, geometry: { ...part.geometry, includeBottomPockets: false } });
  assert.equal(solid.id, null);
  assert.equal(solid.arch.pocketCount, 0);
  assert.equal(solid.studCount, 4);
  assert.equal(solid.arch.radiusX, 10);
});

test('Studio switches from Inner to Convex Corner and preserves the ridge and stud count on rotation', () => {
  const grey = readID('0x17300011861A8021');
  assert.equal(grey.shapeType, CONVEX_CORNER);
  assert.equal(shapeNames[grey.shapeType], 'Convex Corner');
  assert.equal(grey.color, '#616169');
  for (const height of ['full', 'quad']) {
    const body = height === 'full' ? 40 / 3 : 10 / 3;
    for (const [studsX, studsZ, count] of [[1, 1, 0], [1, 5, 0], [4, 1, 0], [2, 2, 1], [4, 3, 1]]) {
      const part = { ...grey, height, studsX, studsZ };
      const inner = build({ ...part, shapeType: INNER_CORNER });
      const model = build(part, inner);
      assert.equal(model.placeholder, false);
      assert.notEqual(model.geometry, inner.geometry);
      assert.equal(model.hasStuds, count > 0);
      assert.equal(model.slope.convex, true);
      assert.equal(model.slope.studCount, count);
      assert.equal(model.slope.angleDegrees, inner.slope.angleDegrees);
      assert.equal(model.slope.angleXDegrees, inner.slope.angleXDegrees);
      const turned = { ...part, direction: 1 };
      const restored = fromFile(JSON.parse(JSON.stringify(turned)));
      assert.deepEqual(restored, turned);
      const rotated = build(restored, model);
      assert.deepEqual(readID(rotated.id), turned);
      assert.equal(rotated.geometry, model.geometry);
      assert.deepEqual(rotated.size, [studsZ * 10 - 0.2, studsX * 10 - 0.2, body + count * 2.2]);
    }
  }
});

test('Studio switches to Inverted Slope and preserves its full stud grid and rear pockets on rotation', () => {
  const red = readID('0x1730001762498021');
  assert.equal(red.shapeType, INVERTED_SLOPE);
  assert.equal(shapeNames[red.shapeType], 'Inverted Slope');
  assert.equal(red.color, '#DB2424');
  for (const height of ['full', 'quad']) {
    const body = height === 'full' ? 40 / 3 : 10 / 3;
    const drop = 19.9 * Math.tan(25 * Math.PI / 180) * body / (40 / 3);
    for (const [studsX, studsZ] of [[1, 1], [4, 1], [1, 5], [2, 2], [4, 3]]) {
      const part = { ...red, height, studsX, studsZ };
      const upright = build({ ...part, shapeType: SLOPE });
      const model = build(part, upright);
      assert.equal(model.placeholder, false);
      assert.notEqual(model.geometry, upright.geometry);
      assert.equal(model.hasStuds, true);
      assert.equal(model.slope.inverted, true);
      assert.equal(model.slope.studCount, studsX * studsZ);
      assert.equal(model.slope.pocketCount, studsZ > 1 ? studsX : 0);
      assert.equal(model.slope.run, upright.slope.run);
      assert.ok(Math.abs(model.slope.toe - (body - drop)) < 1e-9);
      const turned = { ...part, direction: 1 };
      const restored = fromFile(JSON.parse(JSON.stringify(turned)));
      assert.deepEqual(restored, turned);
      const rotated = build(restored, model);
      assert.deepEqual(readID(rotated.id), turned);
      assert.equal(rotated.geometry, model.geometry);
      assert.deepEqual(rotated.size, [studsZ * 10 - 0.2, studsX * 10 - 0.2, body + 2.2]);
    }
  }
});

test('disabling Inverted Slope pockets preserves the incline and all top studs in settings', () => {
  const red = readID('0x1730001762498421');
  const reference = build(red);
  const custom = { ...red, geometry: { ...defaults, includeBottomPockets: false } };
  const restored = fromFile(JSON.parse(JSON.stringify(custom)));
  assert.deepEqual(restored, custom);
  const model = build(restored, reference);
  assert.equal(model.id, null);
  assert.equal(model.slope.pocketCount, 0);
  assert.equal(model.slope.studCount, 4);
  assert.equal(model.slope.angleDegrees, reference.slope.angleDegrees);
  assert.deepEqual(model.size, reference.size);
});

test('a one-row Inverted Slope validates pocket depth only when a rear row is added', () => {
  const part = { ...readID('0x1730001762498421'), studsZ: 1, geometry: { ...defaults, studHeight: 4 } };
  const single = build(part);
  assert.equal(single.slope.pocketCount, 0);
  assert.deepEqual(single.size, [19.8, 9.8, 10 / 3 + 4]);
  assert.throws(() => build({ ...part, studsZ: 2 }, single), RangeError);
  const longer = build({ ...part, studsZ: 2, geometry: { ...defaults } }, single);
  assert.equal(longer.slope.pocketCount, 2);
});

function checkInvertedCorner(example, footprints) {
  for (const height of ['full', 'quad']) {
    const body = height === 'full' ? 40 / 3 : 10 / 3;
    for (const [studsX, studsZ, pockets] of footprints) {
      const part = { ...example, height, studsX, studsZ };
      const straight = build({ ...part, shapeType: INVERTED_SLOPE });
      const across = build({ ...part, shapeType: INVERTED_SLOPE, studsX: studsZ, studsZ: studsX });
      const model = build(part, straight);
      assert.equal(model.placeholder, false);
      assert.notEqual(model.geometry, straight.geometry);
      assert.equal(model.hasStuds, true);
      assert.equal(model.slope.inverted, true);
      assert.equal(!!model.slope.convex, part.shapeType === CONVEX_INVERTED_SLOPE);
      assert.equal(model.slope.studCount, studsX * studsZ);
      assert.equal(model.slope.pocketCount, pockets);
      assert.equal(model.slope.toe, straight.slope.toe);
      assert.equal(model.slope.angleDegrees, straight.slope.angleDegrees);
      assert.equal(model.slope.angleXDegrees, across.slope.angleDegrees);
      const turned = { ...part, direction: 3 };
      const restored = fromFile(JSON.parse(JSON.stringify(turned)));
      assert.deepEqual(restored, turned);
      const rotated = build(restored, model);
      assert.deepEqual(readID(rotated.id), turned);
      assert.equal(rotated.geometry, model.geometry);
      assert.deepEqual(rotated.size, [studsZ * 10 - 0.2, studsX * 10 - 0.2, body + 2.2]);
    }
  }
}

test('Studio switches to Convex Inverted Slope and preserves the two underside angles on rotation', () => {
  const white = readID('0x1730001BFFFF8021');
  assert.equal(white.shapeType, CONVEX_INVERTED_SLOPE);
  assert.equal(shapeNames[white.shapeType], 'Convex Inverted Slope');
  assert.equal(white.color, '#FFFFFF');
  checkInvertedCorner(white, [[1, 1, 0], [1, 5, 0], [4, 1, 0], [2, 2, 1], [4, 3, 1]]);
});

test('Convex Inverted Slope checks pocket depth only when the corner has a pocket', () => {
  const part = { ...readID('0x1730001BFFFF8421'), geometry: { ...defaults, studHeight: 4 } };
  for (const edit of [{ studsX: 1 }, { studsZ: 1 }]) {
    const narrow = build({ ...part, ...edit });
    assert.equal(narrow.slope.pocketCount, 0);
    assert.throws(() => build(part, narrow), RangeError);
  }
  const custom = { ...part, geometry: { ...part.geometry, includeBottomPockets: false } };
  const restored = fromFile(JSON.parse(JSON.stringify(custom)));
  assert.deepEqual(restored, custom);
  const model = build(restored);
  assert.equal(model.id, null);
  assert.equal(model.slope.pocketCount, 0);
  assert.equal(model.slope.studCount, 4);
  assert.deepEqual(model.size, [19.8, 19.8, 10 / 3 + 4]);
});

test('Inverted Inner Corner keeps the full deck and L-shaped pocket layout on rotation', () => {
  const green = readID('0x1730001C08D38021');
  assert.equal(green.shapeType, INVERTED_INNER_CORNER);
  assert.equal(shapeNames[green.shapeType], 'Inverted Inner Corner');
  assert.equal(green.color, '#008E4D');
  checkInvertedCorner(green, [[1, 1, 0], [1, 5, 1], [4, 1, 1], [2, 2, 3], [4, 3, 6]]);
});

test('Inverted Inner Corner restores pocket validation when either axis grows beyond one', () => {
  const part = { ...readID('0x1730001C08D38421'), geometry: { ...defaults, studHeight: 4 } };
  const single = build({ ...part, studsX: 1, studsZ: 1 });
  assert.equal(single.slope.pocketCount, 0);
  for (const edit of [{ studsX: 1 }, { studsZ: 1 }, {}]) {
    assert.throws(() => build({ ...part, ...edit }, single), /stud height/);
  }
  const custom = { ...part, geometry: { ...part.geometry, includeBottomPockets: false } };
  const model = build(fromFile(JSON.parse(JSON.stringify(custom))));
  assert.equal(model.id, null);
  assert.equal(model.slope.pocketCount, 0);
  assert.equal(model.slope.studCount, 4);
  assert.deepEqual(model.size, [19.8, 19.8, 10 / 3 + 4]);
});

test('studs and Tile pockets must retain a rim and a flat end at mesh precision', () => {
  for (const [shapeType, field] of [[TILE, 'pocketBaseSize'], [0, 'baseSize']]) {
    const make = edit => build({ ...standard(), shapeType, geometry: { ...defaults, ...edit } });
    assert.throws(() => make({ angleDegrees: 45, [field]: 4.4 }), RangeError);
    assert.throws(() => make({ pitch: 7.4, clearance: 0.6, [field]: 6.8 }), RangeError);
    assert.doesNotThrow(() => make({ angleDegrees: 45, [field]: 4.41 }));
  }
  const tile = { ...standard(), shapeType: TILE, height: 'quad' };
  assert.throws(() => build({ ...tile, geometry: { ...defaults, studHeight: 10 / 3 - 1e-9 } }), RangeError);
});

test('imported colors use canonical expanded RGB666 values across settings, IDs and previews', () => {
  for (const [input, color] of [['#C0C0C0', '#BEBEBE'], ['#d92323', '#DB2424'], ['#000001', '#000000']]) {
    const part = fromFile({ ...standard(), color: input });
    assert.equal(part.color, color);
    const model = build(part);
    assert.equal(model.material.color.getHex(), parseInt(color.slice(1), 16));
    assert.deepEqual(readID(model.id), part);
    assert.deepEqual(fromFile(part), part);
  }
});

test('glass keeps its explicit color in the preview, settings and recomputed ID', () => {
  for (const [input, color, id] of [
    ['#000000', '#000000', '0x1760070000002061'],
    ['#ffffff', '#FFFFFF', crystalID],
    ['#0080ff', '#0082FF', '0x17600700083F2061'],
  ]) {
    const data = { ...readID(crystalID), color: input, id: goldID };
    const restored = fromFile(JSON.parse(JSON.stringify(data)));
    assert.equal(restored.color, color);
    assert.deepEqual(restored, readID(id));
    const model = build(restored);
    assert.equal(model.id, id);
    assert.equal(model.material.color.getHex(), parseInt(color.slice(1), 16));
    assert.equal(model.material.transmission, 1);
    assert.equal(model.material.ior, 1.65);
  }
});

test('ID input preserves both axes, heights, explicit color and all six codes', () => {
  for (let i = 0; i < 16; i++) {
    const studsX = i + 1, studsZ = 32 - i;
    const height = i % 2 ? 'full' : 'quad';
    const color = ['#FFFFFF', '#000000', '#00AACE'][i % 3];
    const appearance = { roughness: 15 - i, metalness: i % 2, transmission: (i + 4) % 8,
      opacity: i % 8, iorCode: (i + 2) % 8, emission: (i + 6) % 8 };
    const id = formatBrickId(encodeBrickId(studsX, studsZ, height, color, appearance));
    const part = readID(' ' + id.toLowerCase() + ' ');
    assert.deepEqual(part, { studsX, studsZ, height, shapeType: 0, direction: 0, color, ...appearance, geometry: defaults, overrides: {} });
    const model = build(part);
    assert.equal(model.id, id);
    assert.equal(model.material.color.getHex(), parseInt(color.slice(1), 16));
    assert.equal(model.material.opacity, appearance.opacity / 7);
    assert.equal(model.material.transmission, appearance.transmission / 7);
    assert.equal(model.material.emissiveIntensity, 2 * appearance.emission / 7);
    assert.equal(model.material.ior, IOR_VALUES[appearance.iorCode]);
    assert.equal(model.material.visible, appearance.opacity !== 0);
  }
});

test('each exact physical value maps back to its code and survives both save formats', () => {
  const initial = standard();
  const base = build(initial);
  for (const [field, property, values] of codes) {
    for (const [code, value] of values.entries()) {
      const part = withCode(initial, field, code);
      assert.deepEqual(part, { ...initial, [field]: code });
      assert.deepEqual(withPhysical(initial, property, value), part);
      const model = build(part, base);
      assert.equal(model.geometry, base.geometry);
      assert.equal(model.material[property], value);
      assert.deepEqual(readID(model.id), part);
      assert.deepEqual(fromFile(JSON.parse(JSON.stringify(part))), part);
    }
  }
});

test('unlisted refractive indices remain exact in JSON until a listed value is chosen', () => {
  const crystal = readID(crystalID);
  assert.equal(crystal.iorCode, 6);
  for (const ior of [1.01, 1.64, 1.77, 2, 2.329]) {
    const part = withPhysical(crystal, 'ior', ior);
    assert.deepEqual(part, { ...crystal, overrides: { ior } });
    const restored = fromFile(JSON.parse(JSON.stringify(part)));
    assert.deepEqual(restored, part);
    const model = build(restored);
    assert.equal(model.id, null);
    assert.equal(model.material.ior, ior);
    assert.deepEqual(withPhysical(restored, 'ior', 1.65), crystal);
  }
  const air = withPhysical(crystal, 'ior', 1.00);
  assert.equal(air.iorCode, 0);
  assert.equal(build(air).material.ior, 1);
  assert.equal(withPhysical(air, 'ior', 1.50).iorCode, 3);
});

test('Studio switches only bit 44 for metalness and imports binary overrides as codes', () => {
  const gold = standard();
  assert.equal(gold.metalness, 1);
  const plain = withPhysical(gold, 'metalness', 0);
  assert.equal(BigInt(build(plain).id) ^ BigInt(goldID), 1n << 44n);
  assert.deepEqual(withPhysical(plain, 'metalness', 1), gold);
  for (const metalness of [0, 1]) {
    const saved = { ...gold, metalness: 1 - metalness, overrides: { metalness } };
    const restored = fromFile(saved);
    assert.deepEqual(restored, { ...gold, metalness });
    assert.equal(build(restored).material.metalness, metalness);
    assert.throws(() => build(saved));
  }
  for (const metalness of [-1, 0.01, 0.49, 0.99, 2, 15, '1', true]) {
    assert.throws(() => withPhysical(gold, 'metalness', metalness));
    assert.throws(() => fromFile({ ...gold, metalness }));
    assert.throws(() => fromFile({ ...gold, overrides: { metalness } }));
    assert.throws(() => build({ ...gold, overrides: { metalness } }));
  }
});

test('nonrepresentable continuous values retain the previous codes until each override is cleared', () => {
  const base = standard();
  const reference = build(base);
  const values = { ior: 1.655683, roughness: 0.02001, transmission: 0.71,
    opacity: 0.52, emissiveIntensity: 1.53, thickness: 4, specularIntensity: 0.375 };
  assert.deepEqual(Object.keys(properties).sort(), [...Object.keys(values), 'metalness'].sort());
  let part = base;
  for (const [name, value] of Object.entries(values)) {
    part = withPhysical(part, name, value);
    const model = build(part, reference);
    assert.equal(model.id, null, name);
    assert.equal(model.geometry, reference.geometry);
    assert.equal(model.material[name], value, name);
    assert.equal(model.base[name], reference.material[name]);
  }
  assert.deepEqual(part, { ...standard(), overrides: values });
  assert.deepEqual(fromFile(JSON.parse(JSON.stringify(part))), part);
  const custom = build(part, reference).material;
  assert.equal(custom.transparent, true);
  assert.equal(custom.depthWrite, false);
  assert.equal(custom.emissive.getHex(), custom.color.getHex());
  const expected = { ...values };
  for (const [field, property] of codes) {
    part = withCode(part, field, base[field]);
    delete expected[property];
    assert.deepEqual(part, { ...base, overrides: expected });
  }
  part = withPhysical(part, 'thickness', 0);
  part = withPhysical(part, 'specularIntensity', 1);
  assert.deepEqual(part, base);
  const fine = withPhysical(base, 'roughness', 0.20001);
  assert.deepEqual(withPhysical(fine, 'roughness', 0.20), base);
  assert.equal(build(withCode(fine, 'roughness', 7)).id, goldID);
});

test('each custom geometry field invalidates the standard ID and rebuilds the shape', () => {
  const base = build(standard());
  const edits = { pitch: 11, clearance: 0.3, studHeight: 2, baseSize: 7,
    angleDegrees: 15, pocketBaseSize: 6.7, includeBottomPockets: false };
  for (const [field, value] of Object.entries(edits)) {
    const part = standard();
    part.geometry[field] = value;
    const model = build(part, base);
    assert.equal(model.id, null, field);
    assert.notDeepEqual(model.geometry.attributes.position.array, base.geometry.attributes.position.array, field);
    assert.equal(build(standard(), model).id, goldID);
  }
  const quad = build({ ...standard(), height: 'quad', geometry: edits });
  assert.deepEqual(quad.size, [21.7, 43.7, 11 / 3 + 2]);
  assert.equal(quad.tip, 7 - 4 * Math.tan(15 * Math.PI / 180));
});

test('settings preserve custom geometry and optics, recomputing the ID independently of camera data', () => {
  const custom = { ...standard(), studsX: 4, studsZ: 2, height: 'quad', direction: 1, color: '#0082FF',
    geometry: { ...defaults, pitch: 12 }, iorCode: 6, overrides: { transmission: 0.81, thickness: 4 } };
  for (const part of [standard(), custom]) {
    const saved = JSON.stringify({ ...part, id: glassID, camera: 'Bottom' });
    const restored = fromFile(JSON.parse(saved));
    assert.deepEqual(restored, part);
    assert.equal(build(restored).id, part === custom ? null : goldID);
  }

  const saved = { ...readID(glassID), id: glassID, overrides: { ior: 1.65, roughness: 0.02 } };
  assert.deepEqual(fromFile(saved), readID(crystalID));
  assert.equal(build(fromFile(saved)).id, crystalID);
});

test('settings require a complete shape, color, geometry and six numeric codes', () => {
  for (const color of [null, undefined, 0, 0xffffff, false, '000000', '#fff', 'Default']) {
    assert.throws(() => fromFile({ ...standard(), color, id: goldID }));
  }
  for (const shapeType of [null, false, '1', 0.1, -1, 64, Infinity, NaN, undefined]) {
    assert.throws(() => fromFile({ ...standard(), shapeType }));
  }
  for (const key of Object.keys(standard())) {
    const part = standard();
    delete part[key];
    assert.throws(() => build(fromFile(part)), key);
  }
  for (const [key, , values] of codes) {
    for (const bad of [null, false, '7', 0.1, -1, values.length, 16, Infinity, NaN]) {
      assert.throws(() => build(fromFile({ ...standard(), [key]: bad })), key);
    }
    for (let bad = values.length; bad < 16; bad++) {
      assert.throws(() => build(withCode(standard(), key, bad)), key);
      assert.throws(() => fromFile({ ...standard(), [key]: bad }), key);
    }
  }
  for (const [key, [, min, max]] of Object.entries(properties)) {
    for (const bad of [null, '1', false, min - 1, max + 1, Infinity, NaN]) {
      assert.throws(() => build(fromFile({ ...standard(), overrides: { [key]: bad } })), key);
    }
  }
});

test('invalid IDs, malformed settings and impossible geometry are rejected', () => {
  assert.throws(() => withCode(standard(), 'shapeType', 1));
  assert.throws(() => withCode(standard(), 'direction', 1));
  assert.throws(() => withCode(standard(), 'finish', 0));
  assert.throws(() => withPhysical(standard(), 'sheen', 0.3));
  assert.throws(() => withPhysical(standard(), 'ior', null));
  for (const bit of [59n, 55n, 51n, 47n, 43n, 11n]) {
    const invalid = BigInt(crystalID) | (1n << bit);
    assert.throws(() => readID('0x' + invalid.toString(16)));
  }
  for (const id of ['0x123', '0x5F701FFFFFFF0061', '0x6F700FFFFFFF2061', '0x7F700F03FFFF2061', '0x8F700F03FFFF2061',
    '0x1F401003FD407061', '0x1F700F03FFFF2061', '0x1730000000008800']) {
    assert.throws(() => readID(id));
  }
  for (const change of [
    { studsX: 0 }, { studsZ: 33 }, { height: 'half' }, { color: 'blue' }, { finish: 0 },
    { surfaceModifier: 0 }, { overrides: [] }, { overrides: { unknown: 1 } },
    { overrides: { sheen: 0.8 } }, { geometry: {} }, { iorCode: 11 },
  ]) {
    assert.throws(() => build(fromFile({ ...standard(), ...change })));
  }
  for (const edit of [
    { pitch: 0 }, { clearance: -1 }, { baseSize: 9.8 }, { angleDegrees: 80 },
    { studHeight: 4 }, { pocketBaseSize: 1 }, { includeBottomPockets: 1 }, { unknown: 0 },
  ]) {
    const part = { ...standard(), height: 'quad', geometry: { ...defaults, ...edit } };
    assert.throws(() => build(fromFile(part)));
  }
});

test('resizing a Convex Corner validates its stud only when the high cell is level', () => {
  const part = { ...standard(), shapeType: CONVEX_CORNER, studsX: 1, geometry: { ...defaults, pitch: 7 } };
  const narrow = build(part);
  assert.equal(narrow.hasStuds, false);
  assert.throws(() => build({ ...part, studsX: 2 }, narrow), /stud base/);
  const resized = build({ ...part, studsX: 2, geometry: { ...part.geometry, baseSize: 6.7 } }, narrow);
  assert.equal(resized.geometry.userData.studCount, 1);
});

test('Convex Corner rejects pocket ceilings that touch the roof after Float32 rounding', () => {
  const geometry = { ...defaults, pitch: 13, studHeight: 4.333333 };
  assert.throws(() => build({ ...standard(), shapeType: CONVEX_CORNER, height: 'quad', geometry }), /pocket depth/);
});
