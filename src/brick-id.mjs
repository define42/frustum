// Format 6 uses all 64 bits. Keep the integer as BigInt through serialization.
const FORMAT = 6n;
const NO_COLOR = 1n << 11n;
const QUAD = 1n << 10n;
const RGB_MASK = 0xffffffn << 16n;
const SIDE_MASK = 31n;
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

/** Material options are independent integer codes. See docs/brick-id.md. */
export function encodeBrickId(studsX, studsZ, height = 'full', color, options = {}) {
  if (![studsX, studsZ].every(n => Number.isInteger(n) && n >= 1 && n <= 32)) {
    throw new RangeError('Each side must be an integer from 1 to 32 studs.');
  }
  if (height !== 'full' && height !== 'quad') {
    throw new RangeError("Height must be 'full' or 'quad'.");
  }
  if (!options || typeof options !== 'object' || Array.isArray(options) ||
      Object.keys(options).some(name => !Object.hasOwn(SHIFTS, name))) {
    throw new TypeError('Expected an options object with only ' + fields.join(', ') + '.');
  }
  const shape = (height === 'quad' ? QUAD : 0n) | (BigInt(studsZ - 1) << 5n) | BigInt(studsX - 1);
  const colorBits = color === undefined ? NO_COLOR : BigInt(rgbValue(color)) << 16n;
  let id = (FORMAT << 60n) | colorBits | shape;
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
  if ((id >> 60n) !== FORMAT) throw new RangeError('Only format 0x6 is supported.');
  if (Number((id >> SHIFTS.iorCode) & 15n) >= IOR_VALUES.length) throw new RangeError('Reserved IOR code.');
  if ((id & NO_COLOR) && (id & RGB_MASK)) throw new RangeError('Unspecified color requires zero RGB bits.');
}

export function decodeBrickId(id) {
  validateId(id);
  const part = {
    studsX: Number(id & SIDE_MASK) + 1,
    studsZ: Number((id >> 5n) & SIDE_MASK) + 1,
    height: (id & QUAD) === 0n ? 'full' : 'quad',
  };
  for (const field of fields) part[field] = Number((id >> SHIFTS[field]) & 15n);
  if (!(id & NO_COLOR)) part.color = Number((id & RGB_MASK) >> 16n);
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
