import assert from 'node:assert/strict';
import { once } from 'node:events';
import { after, before, test } from 'node:test';
import { createPlaygroundServer } from '../server.mjs';

const server = createPlaygroundServer();
let origin;
before(async () => {
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  origin = 'http://127.0.0.1:' + server.address().port;
});
after(() => server.close());

test('the playground also serves Studio at the multiplayer URL paths', async () => {
  const index = await (await fetch(origin)).text();
  assert.match(index, /Brick Studio/);
  for (const path of ['/studio', '/studio/', '/studio?id=0x17300001D40CA021']) {
    const response = await fetch(origin + path);
    assert.equal(response.status, 200);
    assert.equal(await response.text(), index);
  }
  assert.equal((await fetch(origin + '/studio/package.json')).status, 404);
});

test('the playground serves the brick modules, Three.js and its addons locally', async () => {
  for (const path of [
    '/src/brick-mesh.mjs?v=5',
    '/three/build/three.module.js',
    '/three/build/three.core.js',
    '/three/examples/jsm/controls/OrbitControls.js',
    '/three/examples/jsm/exporters/GLTFExporter.js',
  ]) {
    const response = await fetch(origin + path);
    assert.equal(response.status, 200, path);
    assert.match(response.headers.get('content-type'), /^text\/javascript/);
    assert.equal(response.headers.get('cache-control'), 'no-store');
    const body = await response.arrayBuffer();
    assert.ok(body.byteLength > 0);

    const head = await fetch(origin + path, { method: 'HEAD' });
    assert.equal(head.status, 200);
    assert.equal(Number(head.headers.get('content-length')), body.byteLength);
    assert.equal(await head.text(), '');
  }
});

test('the server rejects unknown paths, directory traversal and writes', async () => {
  for (const path of [
    '/package.json', '/server.mjs', '/test/server.test.mjs', '/src/missing.mjs',
    '/src/..%2fserver.mjs', '/src/%2e%2e%5Cpackage.json', '/web/%2E%2E%2Fpackage.json',
  ]) {
    assert.equal((await fetch(origin + path)).status, 404, path);
  }
  assert.equal((await fetch(origin + '/src/%zz')).status, 400);
  const post = await fetch(origin + '/src/brick-id.mjs', { method: 'POST' });
  assert.equal(post.status, 405);
  assert.equal(post.headers.get('allow'), 'GET, HEAD');
});
