// This layout is the version 1 baseline. Keep IDs as unsigned 64-bit values or BigInt.
export const BRICK_ID_VERSION = 1n;
const RESERVED_BIT = 1n << 11n;
const QUAD = 1n << 10n;
const RGB_MASK = 0x3ffffn << 16n;
const SHAPE_SHIFT = 34n;
const SIDE_MASK = 31n;
export const RECTANGULAR = 0;
const SHIFTS = Object.freeze({
  opacity: 56n, iorCode: 52n, emission: 48n,
  metalness: 44n, transmission: 40n, roughness: 12n,
});
const fields = Object.keys(SHIFTS);

export const MATERIAL_DEFAULTS = Object.freeze({
  opacity: 15, iorCode: 4, emission: 0, metalness: 0, transmission: 0, roughness: 8,
});

// The first IOR code leaves the base index unspecified, rendered as 1.50.
export const IOR_VALUES = Object.freeze([
  null, 1.00, 1.33, 1.49, 1.50, 1.52, 1.59, 1.65, 1.77, 2.00, 2.33,
]);

// Finer steps at the smooth end distinguish glass and polished metal.
export const ROUGHNESS_VALUES = Object.freeze([
  0, 0.01, 0.02, 0.05, 0.08, 0.12, 0.15, 0.20,
  0.25, 0.30, 0.35, 0.40, 0.50, 0.65, 0.80, 1,
]);

function rgbValue(color) {
  if (typeof color === 'string' && /^#[0-9a-f]{6}$/i.test(color)) {
    return parseInt(color.slice(1), 16);
  }
  if (Number.isInteger(color) && color >= 0 && color <= 0xffffff) return color;
  throw new RangeError('Color must be #RRGGBB or an integer from 0 to 0xFFFFFF.');
}

/** Quantize 8-bit sRGB channels independently, then concatenate R6, G6, B6. */
export function packRGB666(color) {
  const rgb = rgbValue(color);
  const channel = shift => Math.round(((rgb >> shift) & 255) * 63 / 255);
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

/** Color is required. Options contain shapeType and six independent material codes. */
export function encodeBrickId(studsX, studsZ, height = 'full', color, options = {}) {
  if (![studsX, studsZ].every(n => Number.isInteger(n) && n >= 1 && n <= 32)) {
    throw new RangeError('Each side must be an integer from 1 to 32 studs.');
  }
  if (height !== 'full' && height !== 'quad') {
    throw new RangeError("Height must be 'full' or 'quad'.");
  }
  if (!options || typeof options !== 'object' || Array.isArray(options) ||
      Object.keys(options).some(name => name !== 'shapeType' && !Object.hasOwn(SHIFTS, name))) {
    throw new TypeError('Expected an options object with only shapeType, ' + fields.join(', ') + '.');
  }
  const { shapeType = RECTANGULAR } = options;
  if (!Number.isInteger(shapeType) || shapeType < 0 || shapeType > 63) {
    throw new RangeError('Shape type must be an integer from 0 to 63.');
  }
  const dimensions = (height === 'quad' ? QUAD : 0n) | (BigInt(studsZ - 1) << 5n) | BigInt(studsX - 1);
  const colorBits = BigInt(packRGB666(color)) << 16n;
  let id = (BRICK_ID_VERSION << 60n) | (BigInt(shapeType) << SHAPE_SHIFT) | colorBits | dimensions;
  for (const field of fields) {
    const value = options[field] === undefined ? MATERIAL_DEFAULTS[field] : options[field];
    const max = field === 'iorCode' ? IOR_VALUES.length - 1 : 15;
    if (!Number.isInteger(value) || value < 0 || value > max) {
      throw new RangeError(field + ' must be an integer code from 0 to ' + max + '.');
    }
    id |= BigInt(value) << SHIFTS[field];
  }
  return id;
}

function validateId(id) {
  if (typeof id !== 'bigint') throw new TypeError('A brick ID must be a BigInt.');
  if (id < 0n || id >= (1n << 64n)) throw new RangeError('Expected an unsigned 64-bit ID.');
  if ((id >> 60n) !== BRICK_ID_VERSION) {
    throw new RangeError('Only format 0x' + BRICK_ID_VERSION.toString(16) + ' is supported.');
  }
  if (id & RESERVED_BIT) throw new RangeError('Reserved bit 11 must be zero.');
  if (Number((id >> SHIFTS.iorCode) & 15n) >= IOR_VALUES.length) throw new RangeError('Reserved IOR code.');
}

export function decodeBrickId(id) {
  validateId(id);
  const part = {
    studsX: Number(id & SIDE_MASK) + 1,
    studsZ: Number((id >> 5n) & SIDE_MASK) + 1,
    height: (id & QUAD) === 0n ? 'full' : 'quad',
    shapeType: Number((id >> SHAPE_SHIFT) & 63n),
    color: unpackRGB666(Number((id & RGB_MASK) >> 16n)),
  };
  for (const field of fields) part[field] = Number((id >> SHIFTS[field]) & 15n);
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
