// Compare the physical shoreline pieces with the logical surfaces used by physics.
import assert from 'node:assert/strict';
import { decodeBrickId } from '../../src/brick-id.mjs';

function footprint(id, x, z) {
  const design = decodeBrickId(BigInt(id));
  const {studsX, studsZ, height, ...material} = design;
  const [w, d] = material.direction % 2 ? [studsZ, studsX] : [studsX, studsZ];
  assert.ok([x, z].every(n => Number.isInteger(n) && n >= 0 && n < 8 && n % 2 === 0));
  assert.ok([w, d].every(n => n <= 8 && n % 2 === 0));
  return {design, w, d, height, material};
}

// Keys are chunk-local even when a brick reaches into a neighbouring plot.
function cell(i, x, y, z) {
  return [i % 8 * 8 + x, y, Math.floor(i / 8) * 8 + z].join(',');
}

function verifyPlot(tile, i, expected) {
  const {shore, plates, tone, parts, elevation, basin} = tile;
  const design = decodeBrickId(BigInt(tone));
  assert.equal(design.height, 'quad');
  if (shore) {
    assert.equal(shore.heights.length, 16);
    assert.ok(shore.heights.every(y => Number.isInteger(y) && y !== 0));
    assert.equal(parts.length, 0);
    assert.ok(Array.isArray(tile.layers) && tile.layers.length > 0, 'missing shoreline support');
    assert.equal(tile.count, tile.layers.length);
  } else {
    assert.equal(tile.layers, undefined);
    assert.equal(plates.length, 1);
  }
  const floor = basin ? -basin.depth : elevation;
  const base = shore ? Math.min(1, ...shore.heights) - 1 : basin || tile.column ? floor - 1 : -1;
  const heightAt = (x, z) => shore ? shore.heights[4 * Math.floor(z / 2) + Math.floor(x / 2)] : floor;
  const covered = new Uint8Array(16);
  for (const [id, x, z] of plates) {
    const {design:cap, w, d, height, material} = footprint(id, x, z);
    assert.ok(x + w <= 8 && z + d <= 8);
    const top = heightAt(x, z);
    for (let v = z; v < z + d; v += 2) for (let u = x; u < x + w; u += 2) {
      assert.equal(covered[4 * (v / 2) + u / 2]++, 0, 'overlapping terrain plates');
      assert.equal(heightAt(u, v), top, 'terrain brick spans different heights');
      if (shore) {
        for (let y = base; y < top;) {
          const full = top - y >= 4;
          const next = y + (full ? 4 : 1);
          expected.set(cell(i, u, y, v), {height:full ? 'full' : 'quad', material, exposed:next === top});
          y = next;
        }
      }
    }
    const layers = top - base;
    assert.ok(layers >= 1);
    assert.equal(height, layers % 4 === 0 ? 'full' : 'quad');
    if (!shore) {
      if (!basin) assert.deepEqual(cap, {...design, height});
      // A flat plot at bedrock supplies paint but has no physical cap.
      assert.equal(tile.count, parts.length + Number(floor > -32748));
    }
  }
  assert.ok(covered.every(n => n === 1), 'terrain leaves a gap');
  return Math.max(-32748, base);
}

export function verifyTerrain(tiles, scene) {
  assert.equal(tiles.length, 64);
  assert.equal(scene.length, tiles.length);
  const expected = new Map();
  for (const [i, tile] of tiles.entries()) {
    assert.equal(scene[i].base, verifyPlot(tile, i, expected));
    assert.equal(tile.wallBase, undefined);
    if (i >= 8 && i < 56 && i%8 !== 0 && i%8 !== 7) {
      const neighbours = [tile, tiles[i-1], tiles[i+1], tiles[i-8], tiles[i+8]];
      const solid = neighbours.every(t => {
        if (t.water) return true;
        const id = decodeBrickId(BigInt(t.ground));
        return id.opacity === 7 && !id.transmission && !id.emission && !id.metalness;
      });
      const floors = neighbours.map(t => t.shore ? Math.min(1,...t.shore.heights)
        : t.basin ? -t.basin.depth : t.elevation);
      const low = Math.min(...floors);
      const cliff = !tile.shore && !tile.basin && floors[0]-low > 6;
      assert.equal(scene[i].wallBase, solid && !cliff && low-6 > -55 ? low-6 : undefined);
    }
    assert.equal(scene[i].count, tile.count);
    assert.equal(scene[i].tone, tile.tone);
    assert.deepEqual(scene[i].shore, tile.shore);
    assert.deepEqual(scene[i].plates, tile.plates);
    assert.deepEqual(scene[i].layers?.map(layer => layer.slice(0,5)), tile.layers);
  }
  for (const [i, tile] of tiles.entries()) {
    if (!tile.shore) continue;
    const [support, ...layers] = tile.layers;
    const foundation = decodeBrickId(BigInt(support[0]));
    assert.deepEqual([foundation.studsX, foundation.studsZ, foundation.height], [8, 8, 'quad']);
    assert.deepEqual(support.slice(1), [0, scene[i].base - 1, 0, false]);
    for (const [index, [id, x, y, z, exposed]] of layers.entries()) {
      const {w, d, height, material} = footprint(id, x, z);
      assert.ok(Number.isInteger(y));
      let visible = false;
      let hidden = 0n;
      for (let v = z; v < z + d; v += 2) for (let u = x; u < x + w; u += 2) {
        const key = cell(i, u, y, v);
        const layer = expected.get(key);
        assert.ok(layer, 'unexpected or overlapping shore brick at ' + key);
        assert.equal(height, layer.height, key);
        assert.deepEqual(material, layer.material, key);
        visible ||= layer.exposed;
        if (!layer.exposed && material.opacity === 7 && !material.transmission) {
          hidden |= 0x303n << BigInt((v-z)*8 + u-x);
        }
        expected.delete(key);
      }
      assert.equal(exposed, visible);
      assert.equal(scene[i].layers[index+1][5], visible && hidden ? '0x'+hidden.toString(16) : undefined);
    }
  }
  assert.equal(expected.size, 0, 'missing shore brick at ' + expected.keys().next().value);
}
