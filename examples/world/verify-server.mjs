// Exercise the real game process, two WebSockets, Wasm, MCP stdio and a restart.
// Run the debug builds and npm run world first. Uses only a temporary database.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { setTimeout as sleep } from 'node:timers/promises';

const dir = await mkdtemp(join(tmpdir(), 'frustum-live-'));
const tokenFile = join(dir,'live.token');
let game, mcp, url, lines, sequence = 0;

async function start() {
  game = spawn('target/debug/frustum-server', ['--bind',url?.host ?? '127.0.0.1:0',
    '--db', join(dir,'test.sqlite3'), '--token-file',tokenFile], { stdio:['ignore','pipe','inherit'] });
  const reader = createInterface({input:game.stdout});
  const [line] = await once(reader,'line',{signal:AbortSignal.timeout(10000)});
  url = new URL(line.match(/http:\/\/\S+/)[0]);
  reader.close();
  assert.ok((await fetch(new URL('health',url))).ok);
}

async function stop() {
  if (!game || game.exitCode !== null || game.signalCode) return;
  const exited = once(game,'exit',{signal:AbortSignal.timeout(5000)});
  game.kill();
  await exited;
}

async function rpc(method,params,notify = false) {
  const id = notify ? undefined : ++sequence;
  mcp.stdin.write(JSON.stringify({jsonrpc:'2.0',id,method,params})+'\n');
  if (notify) return;
  const response = JSON.parse((await lines.next()).value);
  assert.equal(response.id,id);
  assert.ifError(response.error);
  return response.result;
}

async function call(name,args,expectedError) {
  const result = await rpc('tools/call',{name,arguments:args});
  if (expectedError) {
    assert.ok(result.isError);
    assert.match(result.content[0].text,expectedError);
  } else {
    assert.ok(!result.isError,result.content[0]?.text);
    return result.structuredContent;
  }
}

async function player(token) {
  const ws = new WebSocket('ws://'+url.host+'/ws');
  const client = {
    send: msg => ws.send(JSON.stringify(msg)),
    self: () => client.snapshot.players.find(p => p.id === client.id),
    async until(condition) {
      const end = Date.now()+5000;
      while (!condition(client.snapshot)) {
        assert.ifError(client.error);
        assert.ok(Date.now()<end, 'Timed out waiting for '+condition);
        await sleep(10);
      }
    },
  };
  ws.onmessage = ({data}) => {
    const msg = JSON.parse(data);
    if (msg.type === 'welcome') Object.assign(client,{id:msg.id, token:msg.token});
    if (msg.type === 'error') client.error = msg.error;
    if (msg.type === 'snapshot') {
      client.snapshot = msg;
      if (msg.changes) client.changes = msg.changes;
    }
  };
  ws.onopen = () => client.send({type:'join',token});
  await client.until(() => client.changes);
  return client;
}

async function compareChunks(client) {
  const pack = await readFile('target/world/world.frcp');
  const wasm = (await WebAssembly.instantiate(await readFile(
    'target/wasm32-unknown-unknown/release/frustum_world.wasm'))).instance.exports;
  const read = ptr => JSON.parse(Buffer.from(wasm.memory.buffer,ptr,wasm.output_len()).toString());
  const biomes = new Set();
  for (const chunk of [[-1,0],[268435455,-268435456],[-268435456,268435455],[0,0]]) {
    client.send({type:'view',chunk,radius:2});
    await client.until(s => String(s.center) === String(chunk));
    const input = Buffer.concat([pack,Buffer.from(JSON.stringify(client.changes))]);
    const ptr = wasm.reserve_input(input.length);
    new Uint8Array(wasm.memory.buffer,ptr,input.length).set(input);
    assert.ifError(read(wasm.init_world(0,pack.length)).error);
    const tiles = read(wasm.read_chunk(...chunk));
    const native = (await call('inspect_live_world',{chunk})).chunk;
    assert.equal(native.brickCount,tiles.reduce((sum,t) => sum+t.count,0));
    assert.deepEqual(native.plots,tiles.map(({count,feature,ground,parts,...surface},i) => {
      biomes.add(surface.biome);
      return {coord:[chunk[0]*8+i%8,chunk[1]*8+Math.floor(i/8)],partCount:count,feature,surface};
    }));
  }
  assert.deepEqual([...biomes].sort(),['alpine','desert','forest','grassland','ocean']);
  console.log('All five biomes and signed grid extremes match across the server and Wasm.');
}

const inspect = () => call('inspect_live_world',{includeChanges:true});
const edit = (revision,edits,err) => call('edit_live_world',{revision,edits},err);
const doorOpen = c => c.changes.buildings.find(b => b.id === 'harbor-house').plan.open;
try {
  await start();
  assert.equal((await fetch(new URL('api/live',url),{method:'POST',body:'{}'})).status,401);
  assert.equal((await fetch(new URL('live.token',url))).status,404);
  mcp = spawn('mcp/target/debug/frustum-mcp',['--no-preview','--live-server',url.origin,
    '--live-token-file',tokenFile],{stdio:['pipe','pipe','inherit']});
  lines = createInterface({input:mcp.stdout})[Symbol.asyncIterator]();
  await rpc('initialize',{protocolVersion:'2025-11-25',capabilities:{},clientInfo:{name:'live-test',version:'1'}});
  await rpc('notifications/initialized',{},true);
  const a = await player(), b = await player();
  await compareChunks(b);
  const first = await inspect();
  assert.equal(first.players.length,2);
  assert.ok(!JSON.stringify(first).includes(a.token));
  const move = z => a.send({type:'input',movement:[0,z],jump:false,sprint:true});
  move(-1);
  const pulse = setInterval(() => move(-1),200);
  try { await a.until(() => a.self().position[2] <= 21.5); }
  finally { clearInterval(pulse); }
  move(0);
  await a.until(() => a.self().velocity[2] === 0);
  const position = a.self().position;
  a.send({type:'door',revision:first.revision});
  await b.until(s => s.revision > first.revision);
  assert.equal(doorOpen(b),false);
  const current = await inspect();
  assert.equal(doorOpen(current),false);
  const tree = {kind:'structure',plot:[-6,1],template:'maple'};
  await edit(first.revision,[tree],/409/);
  await edit(current.revision,[tree,{kind:'door',id:'missing',open:true}],/422/);
  await edit(current.revision,[{kind:'terrain',plot:[0,4],elevation:144}],/block a player/);
  assert.deepEqual((await inspect()).changes,current.changes);
  const result = await edit(current.revision,[tree]);
  for (const client of [a,b]) {
    await client.until(s => s.revision === result.revision);
    assert.ok(client.changes.edits.some(e => String(e.plot)==='-6,1' && e.template==='maple'));
  }
  console.log('Both players received the door and MCP changes. Unsafe, stale and partial edits were rejected.');
  await stop();
  await start();
  const resumed = await player(a.token);
  assert.deepEqual(resumed.self().position,position);
  assert.equal(resumed.snapshot.revision,result.revision);
  assert.deepEqual(resumed.changes,a.changes);
  assert.equal(doorOpen(await inspect()),false);
  resumed.send({type:'respawn'});
  await resumed.until(() => resumed.self().respawns === 1);
  assert.deepEqual(resumed.self().position,[4,10/3,36]);
  console.log('Server restart restored the edit revision, world, player checkpoint and original spawn.');
} finally {
  mcp?.stdin.end();
  await stop();
  await rm(dir,{recursive:true,force:true});
}
