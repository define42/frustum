import assert from 'node:assert/strict';
import test from 'node:test';
import {
  BRICK_ID_VERSION, decodeBrickId, encodeBrickId, formatBrickId, packRGB666, parseBrickId, unpackRGB666,
} from '../src/brick-id.mjs';

const defaults = { roughness: 8, metalness: 0, transmission: 0, iorCode: 4, opacity: 15, emission: 0 };
const shifts = { opacity: 56n, iorCode: 52n, emission: 48n, metalness: 44n, transmission: 40n, roughness: 12n };

test('v1 requires an explicit color and accepts black in numeric and hex form', () => {
  assert.throws(() => encodeBrickId(1, 1), RangeError);
  assert.throws(() => encodeBrickId(1, 1, 'full'), RangeError);
  assert.equal(encodeBrickId(1, 1, 'full', 0), 0x1F40000000008000n);
  assert.equal(encodeBrickId(1, 1, undefined, '#000000'), 0x1F40000000008000n);
  assert.equal(encodeBrickId(2, 4, 'quad', 0), 0x1F40000000008461n);
  assert.equal(encodeBrickId(2, 4, 'quad', '#0080ff'), 0x1F400000083F8461n);
  assert.equal(encodeBrickId(4, 2, 'full', 0x0080ff), 0x1F400000083F8023n);
  assert.deepEqual(decodeBrickId(0x1F40000000008000n), {
    studsX: 1, studsZ: 1, height: 'full', shapeType: 0, color: 0, ...defaults,
  });
});

test('v1 IDs have a clear high bit and survive unsigned 64-bit and JSON storage', () => {
  const id = encodeBrickId(2, 4, 'full', 0xffffff, { transmission: 15, roughness: 2, iorCode: 7 });
  assert.equal(id, 0x1F700F03FFFF2061n);
  assert.equal(id >> 60n, BRICK_ID_VERSION);
  assert.equal(id >> 63n, 0n);
  const view = new DataView(new ArrayBuffer(8));
  view.setBigUint64(0, id);
  assert.equal(view.getBigUint64(0), id);
  assert.throws(() => decodeBrickId(id | (1n << 63n)), RangeError);
  const saved = JSON.stringify({ id: formatBrickId(id) });
  assert.equal(parseBrickId(JSON.parse(saved).id), id);
});

test('RGB666 rounds each channel independently and preserves black and white', () => {
  assert.equal(packRGB666('#000000'), 0);
  assert.equal(packRGB666('#FFFFFF'), 0x3ffff);
  assert.equal(unpackRGB666(0), 0);
  assert.equal(unpackRGB666(0x3ffff), 0xffffff);
  assert.equal(packRGB666('#D92323'), 0x36249);
  assert.equal(unpackRGB666(0x36249), 0xdb2424);
  for (let byte = 0; byte <= 255; byte++) {
    const level = Math.round(byte * 63 / 255);
    const expanded = Math.round(level * 255 / 63);
    for (const [inputShift, packedShift] of [[16, 12], [8, 6], [0, 0]]) {
      const packed = packRGB666(byte << inputShift);
      assert.equal(packed, level << packedShift);
      assert.equal(unpackRGB666(packed), expanded << inputShift);
    }
  }
});

test('all 262,144 RGB666 codes survive expansion and repacking', () => {
  for (let packed = 0; packed <= 0x3ffff; packed++) {
    assert.equal(packRGB666(unpackRGB666(packed)), packed);
  }
});

test('all 64 shape types occupy bits 39–34 independently of RGB666', () => {
  for (let shapeType = 0; shapeType < 64; shapeType++) {
    for (const [color, bits] of [[0, 0n], [0x0082ff, 0x083f0000n], [0xffffff, 0x3ffff0000n]]) {
      const id = encodeBrickId(2, 4, 'quad', color, { shapeType });
      assert.equal(id, 0x1F40000000008461n | (BigInt(shapeType) << 34n) | bits);
      const part = decodeBrickId(parseBrickId(formatBrickId(id)));
      assert.deepEqual(part, {
        studsX: 2, studsZ: 4, height: 'quad', shapeType, color, ...defaults,
      });
    }
  }
});

test('all 2,048 ordered dimensions and heights use the low eleven bits and survive JSON round trips', () => {
  for (let shape = 0; shape < 2048; shape++) {
    const studsX = (shape & 31) + 1;
    const studsZ = ((shape >> 5) & 31) + 1;
    const height = shape & 1024 ? 'quad' : 'full';
    const id = encodeBrickId(studsX, studsZ, height, 0);
    assert.equal(id, 0x1F40000000008000n | BigInt(shape));
    assert.equal(id & (1n << 11n), 0n);
    const text = JSON.parse(JSON.stringify(formatBrickId(id)));
    assert.deepEqual(decodeBrickId(parseBrickId(text)), { studsX, studsZ, height, shapeType: 0, color: 0, ...defaults });
  }
});

test('the material examples use six numeric codes without storing a preset name', () => {
  for (const [text, input, color, options] of [
    ['0x1F40F003FD407061', 0xffd700, 0xffd700, { metalness: 15, roughness: 7 }],
    ['0x1F40F002FBEFA061', 0xc0c0c0, 0xbebebe, { metalness: 15, roughness: 10 }],
    ['0x1F400F03FFFF5061', 0xffffff, 0xffffff, { transmission: 15, roughness: 5 }],
    ['0x1F700F03FFFF2061', 0xffffff, 0xffffff, { transmission: 15, roughness: 2, iorCode: 7 }],
    ['0x1F700F00083F2061', 0x0080ff, 0x0082ff, { transmission: 15, roughness: 2, iorCode: 7 }],
  ]) {
    const id = encodeBrickId(2, 4, 'full', input, options);
    assert.equal(formatBrickId(id), text);
    assert.deepEqual(decodeBrickId(parseBrickId(text.toLowerCase())), {
      studsX: 2, studsZ: 4, height: 'full', shapeType: 0, color, ...defaults, ...options,
    });
  }
});

test('every pair of material fields varies independently across all legal levels', () => {
  const fields = Object.keys(shifts);
  const levels = name => name === 'iorCode' ? 11 : 16;
  const baseline = { opacity: 9, iorCode: 2, emission: 12, metalness: 15, transmission: 8, roughness: 10 };
  const id = 0x192CF8036249A461n;
  assert.equal(encodeBrickId(2, 4, 'quad', '#D92323', baseline), id);
  for (const [i, a] of fields.entries()) {
    for (const b of fields.slice(i + 1)) {
      for (let x = 0; x < levels(a); x++) {
        for (let y = 0; y < levels(b); y++) {
          const options = { ...baseline, [a]: x, [b]: y };
          const actual = encodeBrickId(2, 4, 'quad', 0xd92323, options);
          const changed = (BigInt(x ^ baseline[a]) << shifts[a]) | (BigInt(y ^ baseline[b]) << shifts[b]);
          assert.equal(actual ^ id, changed);
          assert.deepEqual(decodeBrickId(actual), {
            studsX: 2, studsZ: 4, height: 'quad', shapeType: 0, color: 0xdb2424, ...options,
          });
        }
      }
    }
  }
});

test('all-zero and maximum legal codes leave the color and shape bits untouched', () => {
  const low = { roughness: 0, metalness: 0, transmission: 0, iorCode: 0, opacity: 0, emission: 0 };
  const high = { shapeType: 63, roughness: 15, metalness: 15, transmission: 15, iorCode: 10, opacity: 15, emission: 15 };
  assert.equal(encodeBrickId(1, 1, 'full', 0, low), 0x1000000000000000n);
  assert.equal(encodeBrickId(32, 32, 'quad', 0xffffff, high), 0x1FAFFFFFFFFFF7FFn);
  assert.equal(encodeBrickId(32, 32, 'quad', 0, high), 0x1FAFFFFC0000F7FFn);
});

test('the encoder rejects invalid geometry, colors, levels and removed fields', () => {
  for (const n of [-1, 0, 1.5, 33, Infinity, NaN, '2', null, undefined]) {
    assert.throws(() => encodeBrickId(n, 2, 'full', 0), RangeError);
    assert.throws(() => encodeBrickId(2, n, 'full', 0), RangeError);
  }
  for (const height of ['half', 'plate', 1, null]) {
    assert.throws(() => encodeBrickId(2, 4, height, 0), RangeError);
  }
  for (const color of [-1, 0x1000000, 0.5, NaN, Infinity, undefined, null, false, '#fff', '#GG1122', '#112233FF', 'red']) {
    assert.throws(() => encodeBrickId(2, 4, 'full', color), RangeError);
    assert.throws(() => packRGB666(color), RangeError);
  }
  for (const packed of [-1, 0x40000, 0.5, NaN, Infinity, null, false, '123', undefined]) {
    assert.throws(() => unpackRGB666(packed), RangeError);
  }
  for (const shapeType of [-1, 64, 1.5, NaN, Infinity, null, false, '1']) {
    assert.throws(() => encodeBrickId(2, 4, 'full', 0, { shapeType }), RangeError);
  }
  for (const name of Object.keys(shifts)) {
    for (const value of [-1, 16, 0.5, NaN, Infinity, '1', false, null]) {
      assert.throws(() => encodeBrickId(2, 4, 'full', 0, { [name]: value }), RangeError);
    }
  }
  for (const options of [null, [], 7, { finish: 0 }, { surfaceModifier: 1 }, { glow: 12 }, { ior: 1.65 }]) {
    assert.throws(() => encodeBrickId(2, 4, 'full', 0, options), TypeError);
  }
});

test('all read paths reject other versions, reserved IOR codes and bit 11 even for black', () => {
  function reject(id) {
    assert.throws(() => parseBrickId('0x' + id.toString(16).padStart(16, '0')), RangeError);
    assert.throws(() => decodeBrickId(id), RangeError);
    assert.throws(() => formatBrickId(id), RangeError);
  }
  for (let version = 0n; version <= 15n; version++) {
    if (version !== 1n) reject((version << 60n) | 0x0F700F03FFFF2061n);
  }
  for (let iorCode = 11; iorCode <= 15; iorCode++) {
    assert.throws(() => encodeBrickId(2, 4, 'full', 0, { iorCode }), RangeError);
    reject(0x1F000F03FFFF0061n | (BigInt(iorCode) << 52n));
  }
  reject(0x1000000000000800n);
  reject(0x1F700F03FFFF2861n);
  for (let bit = 16n; bit <= 33n; bit++) reject(0x1F4000FC00008800n | (1n << bit));
});

test('text IDs have exactly sixteen hex digits and numeric IDs require unsigned 64-bit BigInts', () => {
  for (const value of [-1n, 1n << 64n, 0x11F700F03FFFF2061n]) {
    assert.throws(() => decodeBrickId(value), RangeError);
    assert.throws(() => formatBrickId(value), RangeError);
  }
  assert.throws(() => decodeBrickId(Number(0x1F700F03FFFF2061n)), TypeError);
  for (const text of ['0x61', '0x10000000000000000', '0x100000000000000G', '1F700F03FFFF2061', 0x1F700F03FFFF2061n]) {
    assert.throws(() => parseBrickId(text), TypeError);
  }
});
