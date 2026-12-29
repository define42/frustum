// Frustum v1. The top nibble is 1, the bottom 11 bits describe the part.
const V1 = 1n << 60n;
const SIDE_MASK = 0x1fn;
const QUAD = 1n << 10n;
const PAYLOAD_MASK = 0x7ffn;

/** Encode the ordered local X and Z stud counts and the standard body height. */
export function encodeBrickId(studsX, studsZ, height = 'full') {
  if (![studsX, studsZ].every(n => Number.isInteger(n) && n >= 1 && n <= 32)) {
    throw new RangeError('Each side must be an integer from 1 to 32 studs.');
  }
  if (height !== 'full' && height !== 'quad') {
    throw new RangeError("Height must be 'full' or 'quad'.");
  }
  return V1 | (height === 'quad' ? QUAD : 0n) |
    (BigInt(studsZ - 1) << 5n) | BigInt(studsX - 1);
}

function validateId(id) {
  if (typeof id !== 'bigint') throw new TypeError('A brick ID must be a BigInt.');
  if (id < 0n || id >= (1n << 64n)) throw new RangeError('Expected an unsigned 64-bit ID.');
  if ((id & ~PAYLOAD_MASK) !== V1) {
    throw new RangeError('Expected a version 1 brick ID with all reserved bits clear.');
  }
}

/** Return the dimensions and height for createFrustumBrickGeometry. */
export function decodeBrickId(id) {
  validateId(id);
  return {
    studsX: Number(id & SIDE_MASK) + 1,
    studsZ: Number((id >> 5n) & SIDE_MASK) + 1,
    height: (id & QUAD) === 0n ? 'full' : 'quad',
  };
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
