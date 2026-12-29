import assert from 'node:assert/strict';
import test from 'node:test';
import { Finish, decodeBrickId, encodeBrickId, formatBrickId, parseBrickId } from '../src/brick-id.mjs';

test('v4 IDs preserve ordered axes, color and the default Solid finish', () => {
  for (const [studsX, studsZ, height, color, text] of [
    [1, 1, 'full', undefined, '0x4001000000000000'],
    [32, 1, 'full', undefined, '0x400100000000001F'],
    [1, 32, 'full', undefined, '0x40010000000003E0'],
    [2, 4, 'full', undefined, '0x4001000000000061'],
    [4, 2, 'full', undefined, '0x4001000000000023'],
    [2, 4, 'quad', undefined, '0x4001000000000461'],
    [1, 1, 'full', 0, '0x4000000000000000'],
    [2, 4, 'quad', 0xd92323, '0x400000D923230461'],
    [2, 4, 'full', 0x0080ff, '0x4000000080FF0061'],
    [32, 32, 'quad', 0xffffff, '0x400000FFFFFF07FF'],
  ]) {
    const id = encodeBrickId(studsX, studsZ, height, color);
    assert.equal(id, BigInt(text));
    assert.equal(formatBrickId(id), text);
    assert.equal(parseBrickId(text.toLowerCase()), id);
    const expected = { studsX, studsZ, height, finish: Finish.Solid, surfaceModifier: 0 };
    if (color !== undefined) expected.color = color;
    assert.deepEqual(decodeBrickId(id), expected);
  }
  assert.equal(encodeBrickId(2, 4), 0x4001000000000061n);
  assert.equal(encodeBrickId(2, 4, 'quad', '#d92323'), 0x400000d923230461n);
});

test('all 2,048 shapes have unique IDs and round-trip through JSON', () => {
  const ids = new Set();
  for (const height of ['full', 'quad']) {
    for (let studsX = 1; studsX <= 32; studsX++) {
      for (let studsZ = 1; studsZ <= 32; studsZ++) {
        const id = encodeBrickId(studsX, studsZ, height);
        ids.add(id);
        const text = JSON.parse(JSON.stringify(formatBrickId(id)));
        assert.deepEqual(decodeBrickId(parseBrickId(text)), {
          studsX, studsZ, height, finish: Finish.Solid, surfaceModifier: 0,
        });
        const colored = encodeBrickId(studsX, studsZ, height, 0x123456);
        assert.equal(colored & 0x7ffn, id & 0x7ffn);
      }
    }
  }
  assert.equal(ids.size, 2048);
});

test('finish codes and surface modifier occupy separate four-bit fields', () => {
  assert.deepEqual(Finish, {
    Solid: 0x00, Transparent: 0x01, Chrome: 0x02, Pearl: 0x03, Metallic: 0x04,
    Satin: 0x05, Glitter: 0x06, Glow: 0x07, Rubber: 0x08,
  });
  const make = options => encodeBrickId(2, 4, 'quad', '#D92323', options);
  assert.equal(make({ finish: Finish.Solid, surfaceModifier: 0 }), make());
  assert.equal(make({ surfaceModifier: 12 }), 0x40000cd923230461n);
  assert.equal(make({ finish: Finish.Metallic, surfaceModifier: 12 }), 0x40004cd923230461n);
  assert.equal(encodeBrickId(1, 1, 'full', undefined, { finish: Finish.Transparent }), 0x4001100000000000n);
  assert.equal(encodeBrickId(32, 32, 'quad', 0xffffff, { finish: Finish.Rubber, surfaceModifier: 15 }), 0x40008fffffff07ffn);
});

test('all 144 finish and surface modifier pairs round-trip with RGB, black and unspecified color', () => {
  const ids = new Set();
  for (const color of [undefined, 0, 0x0080ff]) {
    const shape = decodeBrickId(encodeBrickId(2, 4, 'quad', color));
    for (const finish of Object.values(Finish)) {
      for (let surfaceModifier = 0; surfaceModifier <= 15; surfaceModifier++) {
        const id = encodeBrickId(2, 4, 'quad', color, { finish, surfaceModifier });
        ids.add(id);
        assert.deepEqual(decodeBrickId(parseBrickId(formatBrickId(id))), { ...shape, finish, surfaceModifier });
      }
    }
  }
  assert.equal(ids.size, 3 * 144);
});

test('invalid inputs never wrap into a valid ID', () => {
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
  for (const value of [-1, 16, 0.5, NaN, Infinity, '1', false, null]) {
    assert.throws(() => encodeBrickId(2, 4, 'full', 0, { finish: value }), RangeError);
    assert.throws(() => encodeBrickId(2, 4, 'full', 0, { surfaceModifier: value }), RangeError);
  }
  for (const options of [{ transparency: 0 }, { glow: 12 }, { finish: Finish.Solid, typo: 1 }]) {
    assert.throws(() => encodeBrickId(2, 4, 'full', 0, options), TypeError);
  }
});

test('the codec accepts only v4, valid finishes and consistent fields', () => {
  function reject(id) {
    assert.throws(() => parseBrickId('0x' + id.toString(16).padStart(16, '0')), RangeError);
    assert.throws(() => decodeBrickId(id), RangeError);
    assert.throws(() => formatBrickId(id), RangeError);
  }
  for (let version = 0n; version <= 15n; version++) {
    if (version !== 4n) reject((version << 60n) | 0x61n);
  }
  reject(0x30004cd923230461n);
  for (let finish = 9; finish <= 15; finish++) {
    assert.throws(() => encodeBrickId(2, 4, 'full', 0, { finish }), RangeError);
    reject(0x40000cd923230461n | (BigInt(finish) << 44n));
  }
  const id = 0x40004cd923230461n;
  for (let bit = 11n; bit <= 59n; bit++) {
    if (bit < 16n || bit >= 48n) reject(id | (1n << bit));
  }
  for (const value of [-1n, 0n, 1n << 64n, id - (1n << 64n)]) {
    assert.throws(() => decodeBrickId(value), RangeError);
    assert.throws(() => formatBrickId(value), RangeError);
  }
  assert.throws(() => decodeBrickId(Number(id)), TypeError);
  for (const text of ['0x61', '0x40000000000000000', '0x400000000000000G', id]) {
    assert.throws(() => parseBrickId(text), TypeError);
  }
});
