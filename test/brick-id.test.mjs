import assert from 'node:assert/strict';
import test from 'node:test';
import { decodeBrickId, encodeBrickId, formatBrickId, parseBrickId } from '../src/brick-id.mjs';

test('v1 IDs have stable numeric and text representations', () => {
  for (const [x, z, height, text] of [
    [1, 1, 'full', '0x1000000000000000'],
    [32, 1, 'full', '0x100000000000001F'],
    [1, 32, 'full', '0x10000000000003E0'],
    [2, 4, 'full', '0x1000000000000061'],
    [4, 2, 'full', '0x1000000000000023'],
    [2, 4, 'quad', '0x1000000000000461'],
    [32, 32, 'full', '0x10000000000003FF'],
    [32, 32, 'quad', '0x10000000000007FF'],
  ]) {
    const id = encodeBrickId(x, z, height);
    assert.equal(id, BigInt(text));
    assert.equal(formatBrickId(id), text);
    assert.equal(parseBrickId(text.toLowerCase()), id);
  }
  assert.equal(encodeBrickId(2, 4), encodeBrickId(2, 4, 'full'));
});

test('all v1 shapes have unique IDs and round-trip through JSON', () => {
  const ids = new Set();
  for (const height of ['full', 'quad']) {
    for (let studsX = 1; studsX <= 32; studsX++) {
      for (let studsZ = 1; studsZ <= 32; studsZ++) {
        const id = encodeBrickId(studsX, studsZ, height);
        ids.add(id);
        const text = JSON.parse(JSON.stringify(formatBrickId(id)));
        assert.deepEqual(decodeBrickId(parseBrickId(text)), { studsX, studsZ, height });
      }
    }
  }
  assert.equal(ids.size, 2048);
});

test('v2 packs sRGB in byte order and distinguishes black from unspecified color', () => {
  for (const [x, z, height, hex, text] of [
    [1, 1, 'full', '#000000', '0x2000000000000000'],
    [2, 4, 'quad', '#d92323', '0x200000D923230461'],
    [2, 4, 'full', '#0080FF', '0x2000000080FF0061'],
    [32, 32, 'quad', '#FFFFFF', '0x200000FFFFFF07FF'],
  ]) {
    const color = parseInt(hex.slice(1), 16);
    const id = encodeBrickId(x, z, height, hex);
    assert.equal(id, encodeBrickId(x, z, height, color));
    assert.equal(formatBrickId(id), text);
    assert.deepEqual(decodeBrickId(parseBrickId(text)), { studsX: x, studsZ: z, height, color });
  }
  assert.notEqual(encodeBrickId(1, 1, 'full', 0), encodeBrickId(1, 1));
});

test('color preserves the shape bits for all sizes and both heights', () => {
  for (const height of ['full', 'quad']) {
    for (let studsX = 1; studsX <= 32; studsX++) {
      for (let studsZ = 1; studsZ <= 32; studsZ++) {
        const shape = encodeBrickId(studsX, studsZ, height);
        const color = 0x123456;
        const id = encodeBrickId(studsX, studsZ, height, color);
        assert.equal(id & 0x7ffn, shape & 0x7ffn);
        const text = JSON.parse(JSON.stringify(formatBrickId(id)));
        assert.deepEqual(decodeBrickId(parseBrickId(text)), { studsX, studsZ, height, color });
      }
    }
  }
});

test('invalid colors and reserved bits are rejected', () => {
  for (const color of [-1, 0x1000000, 0.5, NaN, Infinity, null, false, '#fff', '#GG1122', '#112233FF', 'red']) {
    assert.throws(() => encodeBrickId(2, 4, 'full', color), RangeError);
  }
  const id = encodeBrickId(2, 4, 'quad', 0);
  for (let bit = 11n; bit <= 63n; bit++) {
    if (bit < 16n || bit >= 40n) {
      assert.throws(() => decodeBrickId(id ^ (1n << bit)), RangeError);
    }
  }
  assert.throws(() => parseBrickId('0x100000D923230461'), RangeError);
});

test('invalid inputs never wrap into a valid ID', () => {
  for (const n of [-1, 0, 1.5, 33, Infinity, NaN, '2', null, undefined]) {
    assert.throws(() => encodeBrickId(n, 2), RangeError);
    assert.throws(() => encodeBrickId(2, n), RangeError);
  }
  for (const h of ['half', 'plate', 1, null]) {
    assert.throws(() => encodeBrickId(2, 4, h), RangeError);
  }
  const id = encodeBrickId(2, 4);
  for (let bit = 11n; bit <= 64n; bit++) {
    assert.throws(() => decodeBrickId(id ^ (1n << bit)), RangeError);
  }
  for (const value of [-1n, 0n, 1n << 64n, id - (1n << 64n)]) {
    assert.throws(() => decodeBrickId(value), RangeError);
    assert.throws(() => formatBrickId(value), RangeError);
  }
  assert.throws(() => decodeBrickId(Number(id)), TypeError);
  for (const text of ['0x61', '0x10000000000000000', '0x100000000000000G', id]) {
    assert.throws(() => parseBrickId(text), TypeError);
  }
  assert.throws(() => parseBrickId('0x1000000000000800'), RangeError);
});

test('v3 stores transparency and glow in separate nibbles before RGB', () => {
  for (const [x, z, height, color, effects, text] of [
    [2, 4, 'quad', '#D92323', { transparency: 4, glow: 12 }, '0x30004CD923230461'],
    [1, 1, 'full', undefined, { transparency: 1 }, '0x3001100000000000'],
    [1, 1, 'full', 0, { glow: 1 }, '0x3000010000000000'],
    [32, 32, 'quad', 0xffffff, { transparency: 15, glow: 15 }, '0x3000FFFFFFFF07FF'],
  ]) {
    const id = encodeBrickId(x, z, height, color, effects);
    assert.equal(formatBrickId(id), text);
    const shape = decodeBrickId(encodeBrickId(x, z, height, color));
    assert.deepEqual(decodeBrickId(parseBrickId(text)), { ...shape, transparency: 0, glow: 0, ...effects });
  }
});

test('all 256 effect pairs round-trip with or without a color, preserving zero-effect IDs', () => {
  for (const color of [undefined, 0, 0x0080ff]) {
    const legacy = encodeBrickId(2, 4, 'quad', color);
    const shape = decodeBrickId(legacy);
    const ids = new Set();
    for (let transparency = 0; transparency < 16; transparency++) {
      for (let glow = 0; glow < 16; glow++) {
        const id = encodeBrickId(2, 4, 'quad', color, { transparency, glow });
        ids.add(id);
        const part = decodeBrickId(parseBrickId(formatBrickId(id)));
        if (transparency === 0 && glow === 0) {
          assert.equal(id, legacy);
          assert.deepEqual(part, shape);
        } else {
          assert.deepEqual(part, { ...shape, transparency, glow });
        }
      }
    }
    assert.equal(ids.size, 256);
  }
});

test('effects require integers from 0 to 15 and canonical v3 fields', () => {
  for (const value of [-1, 16, 0.5, NaN, Infinity, '1', false, null]) {
    assert.throws(() => encodeBrickId(2, 4, 'full', 0, { transparency: value }), RangeError);
    assert.throws(() => encodeBrickId(2, 4, 'full', 0, { glow: value }), RangeError);
  }
  const id = 0x30004cd923230461n;
  for (let bit = 11n; bit <= 59n; bit++) {
    if (bit < 16n || bit >= 49n) assert.throws(() => decodeBrickId(id | (1n << bit)), RangeError);
  }
  assert.throws(() => parseBrickId('0x30014CD923230461'), RangeError); // Unspecified color with RGB.
  assert.throws(() => parseBrickId('0x300000D923230461'), RangeError); // No effects, use v2.
  assert.throws(() => parseBrickId('0x3001000000000461'), RangeError); // No effects, use v1.
});
