// Both live and offline checks reconstruct the physical stack from its exposed brick.
import assert from 'node:assert/strict';
import { decodeBrickId } from '../../src/brick-id.mjs';

export function verifyTerrain(tile) {
  const {shore, plates, tone, parts, elevation, basin} = tile;
  const design = decodeBrickId(BigInt(tone));
  assert.equal(design.height, 'quad');
  if (shore) {
    assert.equal(shore.heights.length, 16);
    assert.ok(shore.heights.every(y => Number.isInteger(y) && y !== 0));
    assert.equal(parts.length, 0);
  } else {
    assert.equal(plates.length, 1);
  }
  const floor = basin ? -basin.depth : elevation;
  const base = shore ? Math.min(1, ...shore.heights) - 1 : basin ? floor - 1 : -1;
  const heightAt = (x, z) => shore ? shore.heights[4 * Math.floor(z / 2) + Math.floor(x / 2)] : floor;
  let count = parts.length + (shore ? 1 : 0); // One shared 8×8 support beneath the shore.
  const covered = new Uint8Array(64);
  for (const [id, x, z] of plates) {
    const cap = decodeBrickId(BigInt(id));
    const {studsX, studsZ, direction, height} = cap;
    const [w, d] = direction % 2 ? [studsZ, studsX] : [studsX, studsZ];
    assert.ok([x, z, w, d].every(n => Number.isInteger(n) && n >= 0 && n % 2 === 0));
    assert.ok(x + w <= 8 && z + d <= 8);
    const top = heightAt(x, z);
    for (let v = z; v < z + d; v++) for (let u = x; u < x + w; u++) {
      assert.equal(covered[8 * v + u]++, 0, 'overlapping terrain bricks');
      assert.equal(heightAt(u, v), top, 'terrain brick spans different heights');
    }
    const layers = top - base;
    assert.ok(layers >= 1);
    assert.equal(height, layers % 4 === 0 ? 'full' : 'quad');
    if (!shore && !basin) assert.deepEqual(cap, {...design, height});
    count += Math.floor(layers / 4) + layers % 4;
  }
  assert.ok(covered.every(n => n === 1), 'terrain leaves a gap');
  assert.equal(tile.count, count);
  return base;
}
