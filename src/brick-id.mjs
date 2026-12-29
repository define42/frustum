// One unsigned 64-bit layout. All shifts use BigInt to preserve the low bits.
const FORMAT = 5n << 60n;
const OPACITY_SHIFT = 56n;
const NO_COLOR = 1n << 48n;
const FINISH_SHIFT = 44n;
const MODIFIER_SHIFT = 40n;
const RGB_SHIFT = 16n;
const NIBBLE = 0xfn;
const RGB_MASK = 0xffffffn << RGB_SHIFT;
const SIDE_MASK = 0x1fn;
const QUAD = 1n << 10n;
const PAYLOAD = (NIBBLE << OPACITY_SHIFT) | NO_COLOR | (NIBBLE << FINISH_SHIFT) |
  (NIBBLE << MODIFIER_SHIFT) | RGB_MASK | 0x7ffn;

/** Stable wire codes for bits 47–44. Codes 0x0E and 0x0F are reserved. */
export const Finish = Object.freeze({
  Solid: 0x00,
  Transparent: 0x01,
  Chrome: 0x02,
  Pearl: 0x03,
  Metallic: 0x04,
  Satin: 0x05,
  Glitter: 0x06,
  Glow: 0x07,
  Rubber: 0x08,
  Milky: 0x09,
  Speckle: 0x0A,
  Opalescent: 0x0B,
  Translucent: 0x0C,
  Neon: 0x0D,
});

function checkFinish(finish) {
  if (!Number.isInteger(finish) || finish < Finish.Solid || finish > Finish.Neon) {
    throw new RangeError('Finish must be an integer from 0x00 to 0x0D.');
  }
}

function rgbValue(color) {
  if (typeof color === 'string' && /^#[0-9a-f]{6}$/i.test(color)) {
    return parseInt(color.slice(1), 16);
  }
  if (Number.isInteger(color) && color >= 0 && color <= 0xffffff) return color;
  throw new RangeError('Color must be #RRGGBB or an integer from 0 to 0xFFFFFF.');
}

/** The finish defines the modifier's meaning. Opacity is independent, from 0 (invisible) to 15. */
export function encodeBrickId(studsX, studsZ, height = 'full', color, options = {}) {
  if (![studsX, studsZ].every(n => Number.isInteger(n) && n >= 1 && n <= 32)) {
    throw new RangeError('Each side must be an integer from 1 to 32 studs.');
  }
  if (height !== 'full' && height !== 'quad') {
    throw new RangeError("Height must be 'full' or 'quad'.");
  }
  if (!options || typeof options !== 'object' || Array.isArray(options) ||
      Object.keys(options).some(key => key !== 'finish' && key !== 'surfaceModifier' && key !== 'opacity')) {
    throw new TypeError('Expected an options object with only finish, surfaceModifier and opacity fields.');
  }
  const { finish = Finish.Solid, surfaceModifier = 0, opacity = 15 } = options;
  checkFinish(finish);
  if (!Number.isInteger(surfaceModifier) || surfaceModifier < 0 || surfaceModifier > 15) {
    throw new RangeError('Surface modifier must be an integer from 0 to 15.');
  }
  if (!Number.isInteger(opacity) || opacity < 0 || opacity > 15) {
    throw new RangeError('Opacity must be an integer from 0 to 15.');
  }
  const shape = (height === 'quad' ? QUAD : 0n) |
    (BigInt(studsZ - 1) << 5n) | BigInt(studsX - 1);
  const colorBits = color === undefined ? NO_COLOR : BigInt(rgbValue(color)) << RGB_SHIFT;
  return FORMAT | (BigInt(opacity) << OPACITY_SHIFT) | (BigInt(finish) << FINISH_SHIFT) |
    (BigInt(surfaceModifier) << MODIFIER_SHIFT) | colorBits | shape;
}

function validateId(id) {
  if (typeof id !== 'bigint') throw new TypeError('A brick ID must be a BigInt.');
  if (id < 0n || id >= (1n << 64n)) throw new RangeError('Expected an unsigned 64-bit ID.');
  if ((id & ~PAYLOAD) !== FORMAT) throw new RangeError('Invalid format or nonzero reserved bits.');
  if ((id & NO_COLOR) && (id & RGB_MASK)) throw new RangeError('Unspecified color requires zero RGB bits.');
  checkFinish(Number((id >> FINISH_SHIFT) & NIBBLE));
}

export function decodeBrickId(id) {
  validateId(id);
  const part = {
    studsX: Number(id & SIDE_MASK) + 1,
    studsZ: Number((id >> 5n) & SIDE_MASK) + 1,
    height: (id & QUAD) === 0n ? 'full' : 'quad',
    finish: Number((id >> FINISH_SHIFT) & NIBBLE),
    surfaceModifier: Number((id >> MODIFIER_SHIFT) & NIBBLE),
    opacity: Number((id >> OPACITY_SHIFT) & NIBBLE),
  };
  if (!(id & NO_COLOR)) part.color = Number((id & RGB_MASK) >> RGB_SHIFT);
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
