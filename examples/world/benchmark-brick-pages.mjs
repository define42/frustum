// Run node examples/world/benchmark-brick-pages.mjs after npm run world.
// Measure page generation and geometry before view-frustum culling.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { runInNewContext } from 'node:vm';

const pack = await readFile('target/world/world.frcp');
const binary = await readFile('target/wasm32-unknown-unknown/release/frustum_world.wasm');
const wasm = (await WebAssembly.instantiate(binary)).instance.exports;
const source = await readFile('examples/world/landscape.mjs', 'utf8');
const width = wasm.page_chunks(), reach = wasm.local_reach();
const pages = runInNewContext(source + '\nwalkingPages')(0, 0, width, reach);
const triangles = new Map();

function lowTriangles(id) {
  if (!triangles.has(id)) {
    wasm.read_mesh_lod(id, 2);
    const count = wasm.output_len() / (3 * 6 * 4); // XYZ and normal per vertex
    assert.ok(count > 0 && Number.isInteger(count));
    triangles.set(id, count);
  }
  return triangles.get(id);
}

function measure(seed, meshed) {
  const ptr = wasm.reserve_input(pack.length);
  new Uint8Array(wasm.memory.buffer, ptr, pack.length).set(pack);
  const result = wasm.init_world(seed, pack.length);
  assert.ifError(JSON.parse(Buffer.from(wasm.memory.buffer, result, wasm.output_len())).error);
  const read = meshed ? wasm.read_meshed_brick_page : wasm.read_brick_page;
  const stats = {seed, mode: meshed ? 'meshed' : 'original', bricks: 0, bytes: 0,
    quads: 0, triangles: 0, inRange: 0, generationMs: 0};
  for (const {cx, cz} of pages) {
    const start = performance.now();
    const address = read(cx, cz);
    stats.generationMs += performance.now() - start;
    // Copy before lowTriangles reuses the Wasm output buffer.
    const page = Buffer.from(new Uint8Array(wasm.memory.buffer, address, wasm.output_len()));
    const header = meshed ? 16 : 8, count = page.readUInt32LE(0);
    const records = header + count*8;
    const instances = meshed ? page.readUInt32LE(8) : (page.length-records)/44;
    const faces = meshed ? page.readUInt32LE(12) : 0;
    assert.ok(Number.isInteger(instances) && instances >= 0);
    assert.equal(records + instances*44 + faces*16, page.length);
    stats.bytes += page.length;
    stats.bricks += page.readUInt32LE(4);
    const meshes = [12];
    for (let i=0; i<count; i++) meshes.push(lowTriangles(page.readBigUInt64LE(header + i*8)));
    // Eye at (32, 32). Skip the detailed 5 × 5 chunks and the preload margin.
    const gap = n => Math.max(0, Math.abs(n)*64 - 32);
    function add(x, z, n) {
      stats.triangles += n;
      if (Math.max(Math.abs(x), Math.abs(z)) > 2 && Math.hypot(gap(x), gap(z)) <= reach) {
        stats.inRange += n;
      }
    }
    let offset = records;
    for (let i=0; i<instances; i++, offset+=44) {
      const mesh = page.readFloatLE(offset);
      if (mesh === 0) stats.quads += 6;
      const x = Math.floor(page.readFloatLE(offset+4)/64);
      const z = Math.floor(page.readFloatLE(offset+12)/64);
      add(cx+x, cz+z, meshes[mesh]);
    }
    stats.quads += faces;
    for (let i=0; i<faces; i++, offset+=16) {
      const cell = page.readUInt16LE(offset+6) >> 3;
      add(cx + cell%width, cz + Math.floor(cell/width), 2);
    }
  }
  stats.generationMs = Math.round(stats.generationMs);
  return stats;
}

// Each run starts from a fresh world. Report median generation time after
// warming both paths. Reading the output and tallying geometry are untimed.
function medianRun(seed, meshed) {
  const runs = Array.from({length:3}, () => measure(seed, meshed));
  return runs.sort((a,b) => a.generationMs - b.generationMs)[1];
}
measure(26289, false);
measure(26289, true);
console.log(`${pages.length} buffered pages, median of three runs. inRange counts distant triangles within ${reach} studs before camera culling.`);
const reduction = (a, b) => ((1-b/a)*100).toFixed(1) + '%';
for (const seed of [26289, 42, 17427]) {
  const before = medianRun(seed, false), after = medianRun(seed, true);
  assert.equal(after.bricks, before.bricks);
  assert.equal(after.triangles - after.quads*2, before.triangles - before.quads*2);
  assert.ok(after.quads < before.quads && after.inRange < before.inRange);
  console.table([before, after]);
  console.log('Reduction', reduction(before.quads, after.quads), 'quads,',
    reduction(before.triangles, after.triangles), 'triangles,', reduction(before.inRange, after.inRange), 'in range,',
    reduction(before.bytes, after.bytes), 'transfer bytes');
}
