// A small sequential MCP client for Node 22+. Run from any working directory.
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { readFile, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';

const root = resolve(import.meta.dirname, '../..');
const output = join(root, 'target', 'pavilion');
const binary = process.platform === 'win32' ? 'frustum-mcp.exe' : 'frustum-mcp';
const server = spawn(join(root, 'mcp', 'target', 'release', binary),
  ['--no-preview', '--output-dir', output], { stdio: ['pipe', 'pipe', 'inherit'] });
await once(server, 'spawn');
const replies = createInterface({ input: server.stdout })[Symbol.asyncIterator]();
let sequence = 0;

function send(message) {
  server.stdin.write(JSON.stringify({ jsonrpc: '2.0', ...message }) + '\n');
}

async function request(method, params) {
  const id = ++sequence;
  send({ id, method, params });
  while (true) {
    const { value, done } = await replies.next();
    if (done) throw Error('Frustum closed the connection');
    const reply = JSON.parse(value);
    if (reply.id !== id) continue; // Notifications have no request ID.
    if (reply.error) throw Error(reply.error.message);
    return reply.result;
  }
}

async function call(name, args = {}) {
  const result = await request('tools/call', { name, arguments: args });
  if (result.isError) throw Error(result.content[0].text);
  return result.structuredContent;
}

const load = async file => JSON.parse(await readFile(join(import.meta.dirname, file), 'utf8'));

try {
  await request('initialize', {
    protocolVersion: '2025-11-25', capabilities: {},
    clientInfo: { name: 'frustum-pavilion', version: '1' },
  });
  send({ method: 'notifications/initialized' });
  await call('create_model', { name: 'Garden pavilion' });
  const result = await call('generate_assembly', await load('pavilion.json'));
  console.log(`${result.addedCount} bricks in ${result.components.length} groups`);
  const { instanceId } = await call('add_minifigure', {
    at: [-1, 10, 13], pose: 'waving', hairStyle: 'bun',
    color: '#DB3923', legColor: '#29506C', headColor: '#FFBF6B',
  });
  const route = await call('validate_route', { instanceId, ...await load('route.json') });
  if (!route.valid) throw Error(JSON.stringify(route.failures));
  console.log(`${route.twoStudStops} stops and ${route.clearanceChecks} raised positions passed`);
  const validation = await call('validate_model');
  const support = await call('analyze_support');
  if (!validation.valid || support.unsupportedCount) {
    throw Error(JSON.stringify({ validation, support }));
  }

  const model = await call('export_model', { name: 'pavilion', format: 'json' });
  const mesh = await call('export_model', { name: 'pavilion', format: 'glb' });
  const template = await readFile(join(root, 'examples/tree/viewer.html'), 'utf8');
  const html = template.replaceAll('MODEL_TITLE', 'Garden pavilion')
    .replace('Seed SEED_VALUE', 'Generated with Frustum MCP')
    .replace('SEED_VALUE', 'pavilion')
    .replace('TREE_DATA', await readFile(mesh.path, 'base64'));
  const viewer = mesh.path.replace(/\.glb$/, '.html');
  await writeFile(viewer, html, { flag: 'wx' });
  console.log([model.path, mesh.path, viewer].join('\n'));
} finally {
  server.stdin.end();
}
