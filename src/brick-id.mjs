// All versions share the bottom 11 bits. V2 and V3 store sRGB in bits 39–16.
const V1 = 1n << 60n;
const V2 = 2n << 60n;
const V3 = 3n << 60n;
const SIDE_MASK = 0x1fn;
const QUAD = 1n << 10n;
const SHAPE_MASK = 0x7ffn;
const RGB_SHIFT = 16n;
const RGB_MASK = 0xffffffn << RGB_SHIFT;
const GLOW_SHIFT = 40n;
const TRANSPARENCY_SHIFT = 44n;
const LEVEL_MASK = 0xfn;
const EFFECT_MASK = (LEVEL_MASK << TRANSPARENCY_SHIFT) | (LEVEL_MASK << GLOW_SHIFT);
const NO_COLOR = 1n << 48n;
const V3_MASK = NO_COLOR | EFFECT_MASK | RGB_MASK | SHAPE_MASK;

function rgbValue(color) {
  if (typeof color === 'string' && /^#[0-9a-f]{6}$/i.test(color)) {
    return parseInt(color.slice(1), 16);
  }
  if (Number.isInteger(color) && color >= 0 && color <= 0xffffff) return color;
  throw new RangeError('Color must be #RRGGBB or an integer from 0 to 0xFFFFFF.');
}

/** Color is optional sRGB (an integer or '#RRGGBB'). Both effect levels range from 0 to 15. */
export function encodeBrickId(studsX, studsZ, height = 'full', color, effects = {}) {
  if (![studsX, studsZ].every(n => Number.isInteger(n) && n >= 1 && n <= 32)) {
    throw new RangeError('Each side must be an integer from 1 to 32 studs.');
  }
  if (height !== 'full' && height !== 'quad') {
    throw new RangeError("Height must be 'full' or 'quad'.");
  }
  if (!effects || typeof effects !== 'object' || Array.isArray(effects)) {
    throw new TypeError('Expected an object with optional transparency and glow levels.');
  }
  const { transparency = 0, glow = 0 } = effects;
  if (![transparency, glow].every(n => Number.isInteger(n) && n >= 0 && n <= 15)) {
    throw new RangeError('Transparency and glow must each be integers from 0 to 15.');
  }
  const shape = (height === 'quad' ? QUAD : 0n) |
    (BigInt(studsZ - 1) << 5n) | BigInt(studsX - 1);
  const rgb = color === undefined ? 0n : BigInt(rgbValue(color)) << RGB_SHIFT;
  if (transparency === 0 && glow === 0) {
    return (color === undefined ? V1 : V2) | rgb | shape;
  }
  return V3 | (color === undefined ? NO_COLOR : 0n) |
    (BigInt(transparency) << TRANSPARENCY_SHIFT) | (BigInt(glow) << GLOW_SHIFT) | rgb | shape;
}

function validateId(id) {
  if (typeof id !== 'bigint') throw new TypeError('A brick ID must be a BigInt.');
  if (id < 0n || id >= (1n << 64n)) throw new RangeError('Expected an unsigned 64-bit ID.');
  if ((id & ~SHAPE_MASK) === V1) return V1;
  if ((id & ~(RGB_MASK | SHAPE_MASK)) === V2) return V2;
  if ((id & ~V3_MASK) === V3) {
    if ((id & EFFECT_MASK) === 0n) throw new RangeError('Use v1 or v2 when both effects are zero.');
    if ((id & NO_COLOR) && (id & RGB_MASK)) throw new RangeError('Unspecified color requires zero RGB bits.');
    return V3;
  }
  throw new RangeError('Unsupported brick ID version or nonzero reserved bits.');
}

/** Keep the v1 and v2 object shapes intact. V3 always returns both effect levels. */
export function decodeBrickId(id) {
  const version = validateId(id);
  const part = {
    studsX: Number(id & SIDE_MASK) + 1,
    studsZ: Number((id >> 5n) & SIDE_MASK) + 1,
    height: (id & QUAD) === 0n ? 'full' : 'quad',
  };
  if (version === V2 || (version === V3 && !(id & NO_COLOR))) {
    part.color = Number((id & RGB_MASK) >> RGB_SHIFT);
  }
  if (version === V3) {
    part.transparency = Number((id >> TRANSPARENCY_SHIFT) & LEVEL_MASK);
    part.glow = Number((id >> GLOW_SHIFT) & LEVEL_MASK);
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
