import { HAIR_STYLES, HAIR_COLORS, normalizeFigure, rgb } from './figure-settings.mjs';
export { HAIR_STYLES, HAIR_COLORS, hairColorIndex } from './figure-settings.mjs';

// This layout is the version 1 baseline. Keep IDs as unsigned 64-bit values or BigInt.
export const BRICK_ID_VERSION = 1n;
const RESERVED_BITS = 0x0888_8800_0000_0800n;
const DIRECTION_SHIFT = 45n;
const BIT_10 = 1n << 10n;
const RGB_MASK = 0x3ffffn << 16n;
const SHAPE_SHIFT = 34n;
const SIDE_MASK = 31n;
export const RECTANGULAR = 0;
export const SLOPE = 1;
export const INNER_CORNER = 2;
export const TILE = 3;
export const CONVEX_CORNER = 4;
export const INVERTED_SLOPE = 5;
export const CONVEX_INVERTED_SLOPE = 6;
export const INVERTED_INNER_CORNER = 7;
export const RIDGE_TILE = 8;
export const ROUND_BRICK = 9;
export const ARCH_BRICK = 10;
export const DOOR = 11;
export const DOOR_DESIGNS = Object.freeze(['Classic', 'Panelled', 'French', 'Porthole', 'Cottage']);
// Door bits 5–9 index exact sRGB paints, independently of the leaf's RGB666.
export const HANDLE_COLORS = Object.freeze([
  0xffb32e, 0xc4cbd3, 0x272d35, 0xfafaf6, 0x7e8c99, 0x515b66, 0xb56a3d, 0x815337,
  0xe5c49b, 0xda9183, 0xf6d875, 0xfff1cf, 0xa57c55, 0x633d2d, 0x412723, 0x812b3a,
  0xcc3032, 0xed7025, 0xfadc28, 0xa2c948, 0x3d9457, 0x215f49, 0x207e7d, 0x4dc7c4,
  0x62c3ec, 0x2475c8, 0x24455d, 0x51418f, 0x9658ad, 0xcb4f88, 0xf9a4ba, 0xc4a5e6,
]);
export const MINIFIGURE = 42;

const MATERIAL_FIELDS = Object.freeze({
  opacity:      { shift: 56n, mask: 7n },
  iorCode:      { shift: 52n, mask: 7n },
  emission:     { shift: 48n, mask: 7n },
  metalness:    { shift: 44n, mask: 1n },
  transmission: { shift: 40n, mask: 7n },
  roughness:    { shift: 12n, mask: 15n },
});
const fields = Object.keys(MATERIAL_FIELDS);

export const MATERIAL_DEFAULTS = Object.freeze({
  opacity: 7, iorCode: 3, emission: 0, metalness: 0, transmission: 0, roughness: 8,
});

// Each 3-bit code selects a distinct refractive index.
export const IOR_VALUES = Object.freeze([
  1.00, 1.33, 1.49, 1.50, 1.52, 1.59, 1.65, 2.33,
]);

// Finer steps at the smooth end distinguish glass and polished metal.
export const ROUGHNESS_VALUES = Object.freeze([
  0, 0.01, 0.02, 0.05, 0.08, 0.12, 0.15, 0.20,
  0.25, 0.30, 0.35, 0.40, 0.50, 0.65, 0.80, 1,
]);

/** Quantize 8-bit sRGB channels independently, then concatenate R6, G6, B6. */
export function packRGB666(color) {
  const value = rgb(color);
  const channel = shift => Math.round(((value >> shift) & 255) * 63 / 255);
  return (channel(16) << 12) | (channel(8) << 6) | channel(0);
}

/** Expand RGB666 to the nearest displayable 0xRRGGBB sRGB color. */
export function unpackRGB666(packed) {
  if (!Number.isInteger(packed) || packed < 0 || packed > 0x3ffff) {
    throw new RangeError('RGB666 must be an integer from 0 to 0x3FFFF.');
  }
  const channel = shift => Math.round(((packed >> shift) & 63) * 255 / 63);
  return (channel(12) << 16) | (channel(6) << 8) | channel(0);
}

function figureBits(figure) {
  // Preserve unassigned style codes on a decode/encode round trip. Geometry
  // still requires a named style, just as a mesh requires a known shape.
  const { hairStyle, hairColor, pose } = normalizeFigure(figure, { allowReservedStyles: true });
  const style = Number.isInteger(hairStyle) ? hairStyle : HAIR_STYLES.indexOf(hairStyle);
  const sitting = pose.leftLeg === 90 && pose.rightLeg === 90;
  return (sitting ? BIT_10 : 0n) | (BigInt(HAIR_COLORS.indexOf(hairColor)) << 5n) | BigInt(style);
}

/** Direction counts clockwise quarter-turns from above. Stud counts stay local. */
export function encodeBrickId(studsX, studsZ, height = 'full', color, options = {}) {
  if (![studsX, studsZ].every(n => Number.isInteger(n) && n >= 1 && n <= 32)) {
    throw new RangeError('Each side must be an integer from 1 to 32 studs.');
  }
  if (height !== 'full' && height !== 'quad') {
    throw new RangeError("Height must be 'full' or 'quad'.");
  }
  if (!options || typeof options !== 'object' || Array.isArray(options) ||
      Object.keys(options).some(name => name !== 'shapeType' && name !== 'direction' &&
        !(name === 'figure' && options.shapeType === MINIFIGURE) &&
        !((name === 'doorDesign' || name === 'handleColor') && options.shapeType === DOOR) &&
        !Object.hasOwn(MATERIAL_FIELDS, name))) {
    throw new TypeError('Expected an options object with only shapeType, direction, doorDesign and handleColor (type 11), figure (type 42), ' + fields.join(', ') + '.');
  }
  const { shapeType = RECTANGULAR, direction = 0 } = options;
  if (!Number.isInteger(shapeType) || shapeType < 0 || shapeType > 63) {
    throw new RangeError('Shape type must be an integer from 0 to 63.');
  }
  if (!Number.isInteger(direction) || direction < 0 || direction > 3) {
    throw new RangeError('Direction must be an integer from 0 to 3.');
  }
  if (shapeType === MINIFIGURE && (studsX !== 2 || studsZ !== 1 || height !== 'full')) {
    throw new RangeError('A minifigure requires a 2 × 1 Full footprint.');
  }
  let lower;
  if (shapeType === DOOR) {
    const { doorDesign = 0, handleColor = 0 } = options;
    if (studsX !== 4 || studsZ !== 1 || height !== 'full') {
      throw new RangeError('A door requires a 4 × 1 Full footprint.');
    }
    if (!Number.isInteger(doorDesign) || doorDesign < 0 || doorDesign > 31) {
      throw new RangeError('Door design must be an integer from 0 to 31.');
    }
    if (!Number.isInteger(handleColor) || handleColor < 0 || handleColor >= HANDLE_COLORS.length) {
      throw new RangeError('Handle color must be an integer from 0 to 31.');
    }
    lower = (BigInt(handleColor) << 5n) | BigInt(doorDesign);
  } else if (shapeType === MINIFIGURE) {
    lower = figureBits(options.figure);
  } else {
    lower = (height === 'quad' ? BIT_10 : 0n) | (BigInt(studsZ - 1) << 5n) | BigInt(studsX - 1);
  }
  const colorBits = BigInt(packRGB666(color)) << 16n;
  let id = (BRICK_ID_VERSION << 60n) | (BigInt(direction) << DIRECTION_SHIFT) |
    (BigInt(shapeType) << SHAPE_SHIFT) | colorBits | lower;
  for (const field of fields) {
    const value = options[field] === undefined ? MATERIAL_DEFAULTS[field] : options[field];
    const { shift, mask } = MATERIAL_FIELDS[field];
    const max = Number(mask);
    if (!Number.isInteger(value) || value < 0 || value > max) {
      throw new RangeError(field + ' must be an integer code from 0 to ' + max + '.');
    }
    id |= BigInt(value) << shift;
  }
  return id;
}

function validateId(id) {
  if (typeof id !== 'bigint') throw new TypeError('A brick ID must be a BigInt.');
  if (id < 0n || id >= (1n << 64n)) throw new RangeError('Expected an unsigned 64-bit ID.');
  if ((id >> 60n) !== BRICK_ID_VERSION) {
    throw new RangeError('Only format 0x' + BRICK_ID_VERSION.toString(16) + ' is supported.');
  }
  if (id & RESERVED_BITS) throw new RangeError('Reserved bits 59, 55, 51, 47, 43 and 11 must be zero.');
  if (((id >> SHAPE_SHIFT) & 63n) === BigInt(DOOR) && (id & BIT_10)) {
    throw new RangeError('Door bit 10 must be zero.');
  }
}

export function decodeBrickId(id) {
  validateId(id);
  const shapeType = Number((id >> SHAPE_SHIFT) & 63n);
  const x = Number(id & SIDE_MASK), z = Number((id >> 5n) & SIDE_MASK);
  const bit10 = (id & BIT_10) !== 0n;
  const figure = shapeType === MINIFIGURE;
  const part = {
    studsX: figure ? 2 : shapeType === DOOR ? 4 : x + 1,
    studsZ: figure || shapeType === DOOR ? 1 : z + 1,
    height: !figure && bit10 ? 'quad' : 'full',
    shapeType,
    direction: Number((id >> DIRECTION_SHIFT) & 3n),
    color: unpackRGB666(Number((id & RGB_MASK) >> 16n)),
  };
  if (figure) {
    part.figure = { hairStyle: HAIR_STYLES[x] ?? x, hairColor: HAIR_COLORS[z], pose: bit10 ? 'sitting' : 'standing' };
  }
  if (shapeType === DOOR) {
    part.doorDesign = x;
    part.handleColor = z;
  }
  for (const field of fields) {
    const { shift, mask } = MATERIAL_FIELDS[field];
    part[field] = Number((id >> shift) & mask);
  }
  return part;
}

/** Lossless text representation for JSON and other text formats. */
export function formatBrickId(id) {
  validateId(id);
  return '0x' + id.toString(16).toUpperCase().padStart(16, '0');
}

export function parseBrickId(text) {
  if (typeof text !== 'string' || !/^0x[0-9a-f]{16}$/i.test(text)) {
    throw new TypeError('Expected 0x followed by 16 hexadecimal digits.');
  }
  const id = BigInt(text);
  validateId(id);
  return id;
}
