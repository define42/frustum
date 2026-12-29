// Both versions share the bottom 11 bits. V2 stores sRGB in bits 39–16.
const V1 = 1n << 60n;
const V2 = 2n << 60n;
const SIDE_MASK = 0x1fn;
const QUAD = 1n << 10n;
const SHAPE_MASK = 0x7ffn;
const RGB_SHIFT = 16n;
const RGB_MASK = 0xffffffn << RGB_SHIFT;

function rgbValue(color) {
  if (typeof color === 'string' && /^#[0-9a-f]{6}$/i.test(color)) {
    return parseInt(color.slice(1), 16);
  }
  if (Number.isInteger(color) && color >= 0 && color <= 0xffffff) return color;
  throw new RangeError('Color must be #RRGGBB or an integer from 0 to 0xFFFFFF.');
}

/** Omit color for v1 or pass a 24-bit sRGB integer or '#RRGGBB' for v2. */
export function encodeBrickId(studsX, studsZ, height = 'full', color) {
  if (![studsX, studsZ].every(n => Number.isInteger(n) && n >= 1 && n <= 32)) {
    throw new RangeError('Each side must be an integer from 1 to 32 studs.');
  }
  if (height !== 'full' && height !== 'quad') {
    throw new RangeError("Height must be 'full' or 'quad'.");
  }
  const shape = (height === 'quad' ? QUAD : 0n) |
    (BigInt(studsZ - 1) << 5n) | BigInt(studsX - 1);
  if (color === undefined) return V1 | shape;
  return V2 | (BigInt(rgbValue(color)) << RGB_SHIFT) | shape;
}

function validateId(id) {
  if (typeof id !== 'bigint') throw new TypeError('A brick ID must be a BigInt.');
  if (id < 0n || id >= (1n << 64n)) throw new RangeError('Expected an unsigned 64-bit ID.');
  if ((id & ~SHAPE_MASK) === V1) return V1;
  if ((id & ~(RGB_MASK | SHAPE_MASK)) === V2) return V2;
  throw new RangeError('Unsupported brick ID version or nonzero reserved bits.');
}

/** V2 adds a numeric sRGB color suitable for a Three.js material. */
export function decodeBrickId(id) {
  const version = validateId(id);
  const part = {
    studsX: Number(id & SIDE_MASK) + 1,
    studsZ: Number((id >> 5n) & SIDE_MASK) + 1,
    height: (id & QUAD) === 0n ? 'full' : 'quad',
  };
  if (version === V2) part.color = Number((id & RGB_MASK) >> RGB_SHIFT);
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
