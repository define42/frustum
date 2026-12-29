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

test('every supported descriptor has a unique ID and round-trips through JSON', () => {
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
