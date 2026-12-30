// Run from the repository root with the world pack, Wasm and debug MCP server built.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { createInterface } from 'node:readline';

const pack = await readFile('target/world/world.frcp');
const binary = await readFile('target/wasm32-unknown-unknown/release/frustum_world.wasm');
const wasm = (await WebAssembly.instantiate(binary)).instance.exports;
const seed = 0xfedcba98;

function output(ptr) {
  const data = JSON.parse(Buffer.from(wasm.memory.buffer, ptr, wasm.output_len()).toString());
  assert.ifError(data.error);
  return data;
}

function init(changes) {
  const input = changes ? Buffer.concat([pack, Buffer.from(JSON.stringify(changes))]) : pack;
  const ptr = wasm.reserve_input(input.length);
  new Uint8Array(wasm.memory.buffer, ptr, input.length).set(input);
  return output(wasm.init_world(changes ? 0 : seed, pack.length));
}

const server = spawn('mcp/target/debug/frustum-mcp', [
  '--content-dir', 'examples/world/content', '--no-preview',
], { stdio: ['pipe', 'pipe', 'inherit'] });
const lines = createInterface({ input: server.stdout })[Symbol.asyncIterator]();
let sequence = 0;
async function rpc(method, params, notify = false) {
  const id = notify ? undefined : ++sequence;
  server.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
  if (notify) return;
  const reply = JSON.parse((await lines.next()).value);
  assert.equal(reply.id, id);
  assert.ifError(reply.error);
  return reply.result;
}

async function call(name, args) {
  const result = await rpc('tools/call', { name, arguments: args });
  assert.ok(!result.isError, result.content[0]?.text);
  return result.structuredContent;
}

async function compare(chunk, changes) {
  const native = await call('inspect_chunk', { chunk, details: true, includeChanges: true });
  const tiles = output(wasm.read_chunk(...chunk));
  assert.deepEqual(native.changes, changes);
  assert.equal(tiles.length, 64);
  assert.equal(tiles.reduce((sum, tile) => sum + tile.count, 0), native.brickCount);
  assert.deepEqual(tiles.map(({ feature, count, ground, parts, ...surface }, i) => ({
    coord: [chunk[0] * 8 + i % 8, chunk[1] * 8 + Math.floor(i / 8)],
    surface, feature, partCount: count,
  })), native.plots);
  return tiles;
}

try {
  await rpc('initialize', { protocolVersion: '2025-11-25', capabilities: {},
    clientInfo: { name: 'world-parity', version: '1' } });
  await rpc('notifications/initialized', {}, true);
  await call('create_world', { seed });
  const original = init();
  const chunk = [-1, 0];
  for (const coord of [[0, 0], [3, -4], [-9, -3], chunk]) await compare(coord, original);

  // The plot immediately west of zero is the final column in chunk -1.
  const edit = { plot: [-1, 0], elevation: 37, template: 'cottage' };
  await call('edit_terrain', { plot: edit.plot, elevation: edit.elevation });
  await call('place_structure', { plot: edit.plot, template: edit.template });
  const { changes } = await call('inspect_chunk', { chunk, includeChanges: true });
  assert.deepEqual(changes.edits, [edit]);
  assert.deepEqual(init(changes), changes);
  await call('create_world', { changes });
  const cottage = (await compare(chunk, changes))[7];
  assert.equal(cottage.feature, edit.template);
  assert.equal(cottage.elevation, edit.elevation);
  const ptr = wasm.read_mesh(BigInt(cottage.parts[0][0]));
  const floats = new Float32Array(wasm.memory.buffer, ptr, wasm.output_len() / 4);
  assert.ok(floats.length && floats.length % 18 === 0 && floats.every(Number.isFinite));
  console.log('Native and Wasm chunks match before and after restoring edits.');
} finally {
  server.stdin.end();
}
