import assert from 'node:assert/strict';
import test from 'node:test';
import { decodeBrickId, encodeBrickId, formatBrickId, parseBrickId } from '../src/brick-id.mjs';

const defaults = { roughness: 8, metalness: 0, transmission: 0, iorCode: 4, opacity: 15, emission: 0 };
const shifts = { opacity: 56n, iorCode: 52n, emission: 48n, metalness: 44n, transmission: 40n, roughness: 12n };

test('v6 default material and color flag distinguish omitted color from explicit black', () => {
  assert.equal(encodeBrickId(1, 1), 0x6F40000000008800n);
  assert.equal(encodeBrickId(1, 1, 'full', 0), 0x6F40000000008000n);
  assert.equal(encodeBrickId(2, 4, 'quad', undefined), 0x6F40000000008C61n);
  assert.equal(encodeBrickId(2, 4, 'quad', '#0080ff'), 0x6F40000080FF8461n);
  assert.equal(encodeBrickId(4, 2, 'full', 0x0080ff), 0x6F40000080FF8023n);
  assert.deepEqual(decodeBrickId(0x6F40000000008000n), {
    studsX: 1, studsZ: 1, height: 'full', color: 0, ...defaults,
  });
});

test('all 2,048 ordered shapes use the low eleven bits and survive JSON round trips', () => {
  for (let shape = 0; shape < 2048; shape++) {
    const studsX = (shape & 31) + 1;
    const studsZ = ((shape >> 5) & 31) + 1;
    const height = shape & 1024 ? 'quad' : 'full';
    const id = encodeBrickId(studsX, studsZ, height);
    assert.equal(id, 0x6F40000000008800n | BigInt(shape));
    const text = JSON.parse(JSON.stringify(formatBrickId(id)));
    assert.deepEqual(decodeBrickId(parseBrickId(text)), { studsX, studsZ, height, ...defaults });
  }
});

test('the material examples use six numeric codes without storing a preset name', () => {
  for (const [text, color, options] of [
    ['0x6F40F0FFD7007061', 0xffd700, { metalness: 15, roughness: 7 }],
    ['0x6F40F0C0C0C0A061', 0xc0c0c0, { metalness: 15, roughness: 10 }],
    ['0x6F400FFFFFFF5061', 0xffffff, { transmission: 15, roughness: 5 }],
    ['0x6F700FFFFFFF2061', 0xffffff, { transmission: 15, roughness: 2, iorCode: 7 }],
  ]) {
    const id = encodeBrickId(2, 4, 'full', color, options);
    assert.equal(formatBrickId(id), text);
    assert.deepEqual(decodeBrickId(parseBrickId(text.toLowerCase())), {
      studsX: 2, studsZ: 4, height: 'full', color, ...defaults, ...options,
    });
  }
});

test('every pair of material fields varies independently across all legal levels', () => {
  const fields = Object.keys(shifts);
  const levels = name => name === 'iorCode' ? 11 : 16;
  const baseline = { opacity: 9, iorCode: 2, emission: 12, metalness: 15, transmission: 8, roughness: 10 };
  const id = 0x692CF8D92323A461n;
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
            studsX: 2, studsZ: 4, height: 'quad', color: 0xd92323, ...options,
          });
        }
      }
    }
  }
});

test('all-zero and maximum legal codes leave the color and shape bits untouched', () => {
  const low = { roughness: 0, metalness: 0, transmission: 0, iorCode: 0, opacity: 0, emission: 0 };
  const high = { roughness: 15, metalness: 15, transmission: 15, iorCode: 10, opacity: 15, emission: 15 };
  assert.equal(encodeBrickId(1, 1, 'full', 0, low), 0x6000000000000000n);
  assert.equal(encodeBrickId(32, 32, 'quad', 0xffffff, high), 0x6FAFFFFFFFFFF7FFn);
  assert.equal(encodeBrickId(32, 32, 'quad', undefined, high), 0x6FAFFF000000FFFFn);
});

test('the encoder rejects invalid geometry, colors, levels and removed fields', () => {
  for (const n of [-1, 0, 1.5, 33, Infinity, NaN, '2', null, undefined]) {
    assert.throws(() => encodeBrickId(n, 2), RangeError);
    assert.throws(() => encodeBrickId(2, n), RangeError);
  }
  for (const height of ['half', 'plate', 1, null]) {
    assert.throws(() => encodeBrickId(2, 4, height), RangeError);
  }
  for (const color of [-1, 0x1000000, 0.5, NaN, Infinity, null, false, '#fff', '#GG1122', '#112233FF', 'red']) {
    assert.throws(() => encodeBrickId(2, 4, 'full', color), RangeError);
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

test('all read paths reject other versions, reserved IOR codes and inconsistent colors', () => {
  function reject(id) {
    assert.throws(() => parseBrickId('0x' + id.toString(16).padStart(16, '0')), RangeError);
    assert.throws(() => decodeBrickId(id), RangeError);
    assert.throws(() => formatBrickId(id), RangeError);
  }
  for (let version = 0n; version <= 15n; version++) {
    if (version !== 6n) reject((version << 60n) | 0x0F701FFFFFFF0061n);
  }
  for (let iorCode = 11; iorCode <= 15; iorCode++) {
    assert.throws(() => encodeBrickId(2, 4, 'full', 0, { iorCode }), RangeError);
    reject(0x6F000FFFFFFF0061n | (BigInt(iorCode) << 52n));
  }
  for (let bit = 16n; bit <= 39n; bit++) reject(0x6F40000000008800n | (1n << bit));
});

test('text IDs have exactly sixteen hex digits and numeric IDs require unsigned 64-bit BigInts', () => {
  for (const value of [-1n, 1n << 64n, 0x16F700FFFFFFF2061n]) {
    assert.throws(() => decodeBrickId(value), RangeError);
    assert.throws(() => formatBrickId(value), RangeError);
  }
  assert.throws(() => decodeBrickId(Number(0x6F700FFFFFFF2061n)), TypeError);
  for (const text of ['0x61', '0x60000000000000000', '0x600000000000000G', '6F700FFFFFFF2061', 0x6F700FFFFFFF2061n]) {
    assert.throws(() => parseBrickId(text), TypeError);
  }
});
