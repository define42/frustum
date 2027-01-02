// Exercise the real game process, two WebSockets, Wasm, both MCP transports and a restart.
// Run the debug builds, npm run world and npm run studio first. Uses only temporary databases.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { setTimeout as sleep } from 'node:timers/promises';
import { runInNewContext } from 'node:vm';
import { verifyTerrain } from './verify-terrain.mjs';

const dir = await mkdtemp(join(tmpdir(), 'frustum-live-'));
const tokenFile = join(dir,'live.token');
const env = {...process.env};
delete env.FRUSTUM_MCP_TOKEN;
delete env.FRUSTUM_OAUTH_SIGNING_KEY;
const remoteToken = randomBytes(32).toString('hex');
const auth = {authorization:'Bearer '+remoteToken};
const init = {protocolVersion:'2025-11-25',capabilities:{},clientInfo:{name:'live-test',version:'1'}};
let game, mcp, url, lines, sequence = 0;

async function start(token,fixture = 'harbor') {
  const options = fixture === 'harbor' ? ['--world','content/world/harbor.json','--spawn','4','36'] : [];
  game = spawn('target/debug/frustum-server', ['--bind',url?.host ?? '127.0.0.1:0',
    '--db', join(dir,fixture+'.sqlite3'), '--token-file',tokenFile,...options], {
    stdio:['ignore','pipe','inherit'], env:token === undefined ? env : {...env,FRUSTUM_MCP_TOKEN:token},
  });
  const reader = createInterface({input:game.stdout});
  const [line] = await once(reader,'line',{signal:AbortSignal.timeout(10000)});
  url = new URL(line.match(/http:\/\/\S+/)[0]);
  reader.close();
  assert.ok((await fetch(new URL('health',url))).ok);
  const before = Date.now();
  const clock = await fetch(new URL('clock',url));
  assert.ok(clock.ok);
  assert.equal(clock.headers.get('cache-control'),'no-store');
  const {unixMs} = await clock.json();
  assert.ok(Number.isSafeInteger(unixMs) && before <= unixMs && unixMs <= Date.now());
}

async function verifyStudio() {
  const studio = await readFile('target/world/studio.html','utf8');
  assert.match(studio,/<title>Frustum · Brick Studio<\/title>/);
  for (const path of ['/studio','/studio/','/studio?id=0x17300001D40CA021']) {
    const response = await fetch(new URL(path,url));
    assert.equal(response.status,200,path);
    assert.equal(response.headers.get('content-type'),'text/html; charset=utf-8');
    assert.equal(response.headers.get('cache-control'),'no-store');
    assert.ok((await response.text()) === studio,path);
  }
  assert.equal((await fetch(new URL('/studio',url),{method:'POST'})).status,405);
  for (const path of ['/studio/world.frcp','/studio.html','/web/app.mjs']) {
    assert.equal((await fetch(new URL(path,url))).status,404,path);
  }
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

function postMcp(request,headers) {
  return fetch(new URL('mcp',url), {
    method:'POST', body:JSON.stringify({jsonrpc:'2.0',...request}),
    headers:{accept:'application/json, text/event-stream','content-type':'application/json',
      'mcp-protocol-version':init.protocolVersion,...headers},
    signal:AbortSignal.timeout(5000),
  });
}

async function remoteRpc(method,params,notify = false) {
  const id = notify ? undefined : ++sequence;
  const response = await postMcp({id,method,params},auth);
  assert.equal(response.status,notify ? 202 : 200);
  if (notify) return;
  const body = await response.text();
  assert.ok(!body.includes(remoteToken));
  const reply = JSON.parse(body);
  assert.equal(reply.jsonrpc,'2.0');
  assert.equal(reply.id,id);
  assert.ifError(reply.error);
  return reply.result;
}

async function invoke(request,name,args = {},expectedError) {
  const result = await request('tools/call',{name,arguments:args});
  if (expectedError) {
    assert.ok(result.isError);
    assert.match(result.content[0].text,expectedError);
  } else {
    assert.ok(!result.isError,result.content[0]?.text);
  }
  return result;
}

const call = async (...args) => (await invoke(rpc,...args)).structuredContent;
const remoteCall = async (...args) => (await invoke(remoteRpc,...args)).structuredContent;

async function listTools(request) {
  const tools = [];
  let cursor;
  do {
    const page = await request('tools/list',{cursor});
    tools.push(...page.tools.map(({name,inputSchema,annotations}) =>
      ({name,inputSchema,readOnly:annotations?.readOnlyHint})));
    cursor = page.nextCursor;
  } while (cursor);
  return tools.sort((a,b) => a.name.localeCompare(b.name));
}

async function verifyRemoteEditor() {
  const tools = await listTools(rpc);
  assert.ok(tools.length >= 87);
  assert.deepEqual(await listTools(remoteRpc),tools);
  for (const name of ['render_live_region','render_player_view']) {
    assert.equal(tools.find(t => t.name === name)?.readOnly,true,name);
  }

  const model = await remoteCall('create_model',{template:'sapling'});
  assert.ok(model.brickCount > 0);
  assert.deepEqual(await remoteCall('get_statistics'),model);
  const render = await invoke(remoteRpc,'render_model',{width:96,height:96});
  const image = render.content.find(c => c.type === 'image');
  assert.equal(image.mimeType,'image/png');
  assert.match(image.data,/^iVBORw0KGgo/);
  const exported = await invoke(remoteRpc,'export_model',{format:'json',name:'sapling',embed:true});
  const {resource} = exported.content.find(c => c.type === 'resource');
  assert.equal(resource.mimeType,'application/json');
  assert.equal(resource.text,await readFile(join(dir,'mcp','exports','sapling.json'),'utf8'));
  assert.equal(JSON.parse(resource.text).parts.length,model.brickCount);

  const {assets} = await remoteCall('list_content');
  assert.deepEqual(assets,(await call('list_content')).assets);
  assert.deepEqual([...new Set(assets.map(a => a.kind))].sort(),['biome','template']);
  const {asset:oak} = await remoteCall('get_content',{id:'oak'});
  assert.match(oak.parts.find(p => p.key === 'trunk').brickId,/^0x[0-9a-f]{16}$/i);
  const seed = 17427;
  await remoteCall('create_world',{seed});
  const chunk = await remoteCall('inspect_chunk',{chunk:[0,0],includeChanges:true});
  assert.equal(chunk.changes.seed,seed);
  assert.equal(chunk.changes.generatorVersion,2);
  assert.ok(chunk.brickCount > 0);
  assert.notEqual((await remoteCall('inspect_live_world')).seed,seed);
  console.log(`All ${tools.length} HTTP MCP tools match stdio. Model, render, export, content and session world verified.`);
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
    if (msg.type === 'welcome') Object.assign(client,{
      id:msg.id, token:msg.token, performanceIntervalMs:msg.performanceIntervalMs,
      supportsLook:msg.supportsLook, performanceDetails:msg.performanceDetails,
      performanceGpu:msg.performanceGpu,
    });
    if (msg.type === 'performanceAck') client.performanceAck = msg.seq;
    if (msg.type === 'error') client.error = msg.error;
    if (msg.type === 'snapshot') {
      client.snapshot = msg;
      if (msg.changes) client.changes = msg.changes;
      if ('contentPack' in msg) {
        client.pack = msg.contentPack;
        client.refresh = msg.revision;
      }
    }
  };
  ws.onopen = () => client.send({type:'join',token});
  await client.until(() => client.changes);
  return client;
}

// Use a real server snapshot as the physics seed. Predict before the
// server can receive any input, then compare the same ticks on both sides.
async function verifyPrediction(a,b) {
  const wasm = (await WebAssembly.instantiate(await readFile(
    'target/wasm32-unknown-unknown/release/frustum_world.wasm'))).instance.exports;
  function upload(bytes) {
    const ptr = wasm.reserve_input(bytes.length);
    new Uint8Array(wasm.memory.buffer,ptr,bytes.length).set(bytes);
  }
  function read(ptr) {
    const data = JSON.parse(Buffer.from(wasm.memory.buffer,ptr,wasm.output_len()).toString());
    assert.ifError(data?.error);
    return data;
  }
  const pack = await readFile('target/world/world.frcp');
  upload(Buffer.concat([pack,Buffer.from(JSON.stringify(a.changes))]));
  read(wasm.init_region(0,pack.length));
  function sync(reset=false) {
    const snapshot = {state:a.self(),...a.snapshot.prediction};
    upload(Buffer.from(JSON.stringify(snapshot)));
    assert.equal(read(wasm.reconcile_player(reset,false)),true);
  }
  sync(true);
  const startZ = a.self().position[2];
  const local = read(wasm.predict_player(1,0,-1,false,false,6));
  assert.equal(a.self().soleLift, .22); // Studded grassland at the fresh spawn.
  assert.equal(local.soleLift, a.self().soleLift);
  assert.ok(local.position[2] < startZ && a.self().position[2] === startZ);
  sync();
  assert.deepEqual(read(wasm.predict_player(1,0,-1,false,false,0)),local);
  a.send({type:'input',seq:1,movement:[0,-1],jump:false,sprint:false});
  await a.until(s => s.prediction.seq === 1 && s.prediction.held >= 6);
  const {held} = a.snapshot.prediction;
  assert.ok(held <= 60);
  // Advance through additional server ticks even on a busy test machine.
  for (let i=6; i<held; i+=10) read(wasm.predict_player(1,0,-1,false,false,Math.min(10,held-i)));
  if (held <= 24) {
    const same = read(wasm.predict_player(1,0,-1,false,false,0));
    assert.ok(Math.abs(same.position[2]-a.self().position[2]) < 1e-8);
  }
  sync();
  assert.equal(b.snapshot.prediction.seq,0);
  assert.ok(!b.snapshot.players.some(p => 'controller' in p || 'prediction' in p));
  await a.until(() => a.self().position[2] <= startZ-4);
  a.send({type:'input',seq:2,movement:[0,0],jump:false,sprint:false});
  await a.until(s => s.prediction.seq === 2 && a.self().grounded && a.self().velocity[2] === 0);
  sync();
  assert.equal(a.self().respawns,0);
  assert.equal(read(wasm.predict_player(2,0,0,false,false,1)).velocity[2],0);
  console.log('Predicted movement before sending, verified server ticks, private acknowledgments and stopping.');
}

async function verifyFreshWorld() {
  await start(remoteToken,'fresh');
  await remoteRpc('initialize',init);
  await remoteRpc('notifications/initialized',{},true);
  const a = await player(), b = await player();
  assert.notEqual(a.id,b.id);
  assert.notDeepEqual(a.self().position,b.self().position);
  const profile = JSON.parse(await readFile('content/world/generation.json'));
  for (const client of [a,b]) {
    const {position:[x,,z],grounded} = client.self();
    assert.ok(grounded);
    const chunk = [x,z].map(n => Math.floor(n/64));
    const live = await remoteCall('inspect_live_world',{chunk});
    assert.equal(live.seed,201);
    assert.equal(live.generatorVersion,2);
    assert.equal(client.changes.generatorVersion,2);
    for (const [key,value] of Object.entries(profile)) {
      assert.deepEqual(live[key],value);
      assert.deepEqual(client.changes[key],value);
    }
    assert.equal(live.editCount,0);
    assert.equal(live.buildingCount,0);
    const plot = live.chunk.plots.find(({coord:[i,j]}) => i === Math.floor(x/8) && j === Math.floor(z/8));
    assert.equal(plot.surface.biome,'grassland');
    assert.equal(plot.surface.water,null);
    if (client === a) assert.equal(plot.feature,null);
  }
  await verifyPrediction(a,b);
  // Restore the original generated house at its historical coordinates.
  const legacy = await remoteCall('replace_live_world',{revision:a.snapshot.revision,
    changes:{seed:29836,generatorVersion:1,contentChecksum:a.changes.contentChecksum,edits:[]}});
  assert.equal(legacy.generatorVersion,1);
  const id = 'home--1x0';
  const west = await remoteCall('inspect_live_world',{chunk:[-1,0]});
  assert.equal(west.chunk.plots.filter(p => p.feature === 'building.' + id).length,9);
  let revision = west.revision;
  for (const open of [false,true]) {
    const changed = await remoteCall('edit_live_world',{revision, edits:[{kind:'door',id,open}]});
    revision = changed.revision;
    for (const client of [a,b]) {
      await client.until(s => s.revision === revision);
      const plans = client.changes.buildings ?? [];
      assert.equal(plans.length, open ? 0 : 1);
      if (!open) {
        assert.equal(plans[0].id,id);
        assert.equal(plans[0].plan.open,false);
      }
    }
  }
  await stop();
  console.log('Two players spawned in v2 and saw the original v1 house door close and reopen.');
}

// Run the same sampler as the bundled viewer with a deterministic clock.
async function samplePerformance(interval, details, gpuEnabled) {
  let now = 0;
  const browser = {
    performance:{now:()=>now}, view:{x:12,z:21,yaw:23,span:1,pitch:0},
    player:{position:[12,5,21]}, firstPerson:false, lens:1, armLength:19, canvas:{dataset:{backend:'webgpu'}},
    renderer:{
      renderWidth:1536,renderHeight:1152,samples:1,backend:'webgpu',gpuTimestamps:true,
      setGpuReporting(){},
      // Completed samples, sum and peak for queue, frame, shadow, capture and composition.
      takeGpuMetrics:()=>new Float64Array([120,1800,36, 4,40,16, 1,3,3, 2,12,8, 3,9,5]),
    },
    anchor:{bricks:42000,instances:24000}, cache:{size:25},
    navigator:{maxTouchPoints:5}, innerWidth:1024, innerHeight:768, devicePixelRatio:2,
  };
  const source = await readFile('client/performance.mjs','utf8');
  const create = runInNewContext(source+'\ncreateReporter', browser);
  const reports = [];
  const sampler = create(interval,'1700000000000-0123456789abcdef',
    stats => ({seq:reports.push(structuredClone(stats)),sent:now}), details, gpuEnabled);
  // The recorder reuses a single sample and numbers draws across report windows.
  const costs = {movementMs:0.5,chunksMs:0.5,uploadsMs:0.4,landscapeMs:0.1,shadowsMs:0,renderMs:3,otherMs:0.5};
  const sample = {frame:0,resolution:[1536,1152]};
  const gaps = new Map([[121,33.3],[124,55],[182,18],[193,40]]);
  for (let i=1;i<=360;i++) {
    const moving = i>120 && i<=240;
    const draw = moving || (i<=120 && i%12===0);
    now = (i-1)*1000/60;
    sampler.begin(now);
    if (i%3===0) sampler.snapshot();
    if (i===244) sampler.acknowledge(1); // Arrived after report 2 was sent.
    if (moving) browser.view.z++;
    if (i===124) sampler.scene(4);
    if (draw || i===256) {
      if (draw) sample.frame++;
      const gap = gaps.get(i) ?? 16.7, crossing = i===124;
      Object.assign(sample,costs,{
        timeMs:now, camera:crossing ? 'First person' : 'Chase', submitted:draw,
        intervalMs:draw ? gap : null, frameMs:draw ? gap : 23, cpuMs:draw ? 5 : 23,
        chunksMs:draw ? costs.chunksMs : 18.5, shadowTriangles:crossing ? 500 : 0,
        cameraTriangles:draw ? 1000 : 0, cachedTriangles:i===193 ? 8000 : 0,
        diagnosticTriangles:crossing ? 1000 : i===193 ? 9000 : 0,
        workerMs:crossing ? 9 : 0, staged:+crossing, reused:crossing ? 4 : 0,
        loaded:+crossing, repacked:+crossing, shifted:crossing,
      });
      sampler.sample(sample);
    }
    sampler.frame(now,now+5,draw,sample);
  }
  now = 6000;
  sampler.begin(now);
  assert.deepEqual(reports.map(r=>[r.active,r.fps,r.callbackHz,r.rttMs]),[
    [false,5,60,null], [true,60,60,null], [false,0,60,2050],
  ]);
  const moving = reports[1];
  assert.deepEqual(moving.gpu,{
    timer:'timestamp-query',
    queue:{skipped:0,blockedMs:0,completions:120,meanMs:15,peakMs:36},
    frame:{samples:4,meanMs:10,peakMs:16},
    shadow:{samples:1,meanMs:3,peakMs:3},
    opaque:{samples:2,meanMs:6,peakMs:8},
    composition:{samples:3,meanMs:3,peakMs:5},
  });
  assert.equal(moving.cpuMs,5);
  assert.equal(moving.shadowTriangles,500);
  assert.equal(moving.cameraTriangles,120000);
  assert.equal(moving.diagnosticTriangles,10000);
  assert.equal(moving.diagnosticFrames,2);
  assert.equal(moving.cachedTriangles,8000);
  assert.equal(moving.peakTriangles,1500);
  assert.equal(moving.trianglesPerSecond,60250);
  assert.equal(moving.peakSceneMs,4);
  assert.equal(moving.snapshots,40);
  const {frames,slowUpdates,over16,over33,worstMs,meanMs,slowFrames} = moving.diagnostics;
  assert.deepEqual([frames,slowUpdates,over16,over33,worstMs],[120,0,4,2,55]);
  assert.deepEqual(meanMs,costs);
  assert.deepEqual(slowFrames.map(f=>[f.frame,f.frameMs,f.camera]),[
    [4,55,'firstPerson'],[73,40,'chase'],[1,33.3,'chase'],
  ]);
  assert.ok(slowFrames.every(f=>!('timeMs' in f)));
  assert.deepEqual(slowFrames[0],{
    ...costs,frame:4,resolution:[1536,1152],camera:'firstPerson',submitted:true,
    intervalMs:55,frameMs:55,cpuMs:5,shadowTriangles:500,workerMs:9,
    cameraTriangles:1000,diagnosticTriangles:1000,cachedTriangles:0,
    staged:1,reused:4,loaded:1,repacked:1,shifted:true,
  });
  const idle = reports[2].diagnostics;
  assert.deepEqual([idle.frames,idle.slowUpdates,idle.over16,idle.over33],[0,1,1,0]);
  assert.equal(idle.slowFrames[0].submitted,false);
  assert.equal(idle.slowFrames[0].intervalMs,null);
  return moving;
}

async function verifyPerformance(sender,other) {
  const {revision} = sender.snapshot;
  assert.equal(sender.performanceIntervalMs,2000);
  assert.equal(sender.performanceDetails,true);
  assert.equal(sender.performanceGpu,true);
  const stats = await samplePerformance(sender.performanceIntervalMs,sender.performanceDetails,sender.performanceGpu);
  assert.ok(Buffer.byteLength(JSON.stringify({type:'performance',seq:7,stats})) <= 4096);
  sender.send({type:'performance',seq:7,stats});
  await sender.until(() => sender.performanceAck === 7);
  const tool = 'inspect_live_performance';
  const report = await remoteCall(tool);
  assert.equal(report.revision,revision);
  assert.equal(report.players.length,2); // The two MCP guests have no browsers.
  assert.deepEqual(report.players.find(p => p.playerId === other.id).samples,[]);
  const {samples} = report.players.find(p => p.playerId === sender.id);
  assert.equal(samples.length,1);
  assert.deepEqual(samples[0].stats,stats);
  assert.deepEqual(samples[0].position,sender.self().position);
  assert.equal(samples[0].revision,revision);
  assert.ok(samples[0].ageMs >= 0 && samples[0].ageMs < 30_000 && samples[0].tick <= report.tick);
  const filtered = await call(tool,{playerId:sender.id,samples:3});
  assert.deepEqual(filtered.players.map(p => p.playerId),[sender.id]);
  assert.deepEqual(filtered.players[0].samples[0].stats,stats);
  for (const client of [sender,other]) {
    await client.until(s => s.tick > report.tick);
    assert.equal(client.snapshot.revision,revision);
    assert.doesNotMatch(JSON.stringify(client.snapshot),/"(?:stats|performance|trianglesPerSecond|diagnostics|slowFrames|gpu)":/);
  }
  assert.equal(other.performanceAck,undefined);
  console.log('Both MCP transports read per-browser performance without publishing it to players.');
}

async function screenshot(request,name,args,revision) {
  const {content,structuredContent:info} = await invoke(request,name,args);
  const image = content.find(c => c.type === 'image');
  assert.equal(image.mimeType,'image/png');
  const png = Buffer.from(image.data,'base64');
  assert.equal(png.subarray(0,8).toString('hex'),'89504e470d0a1a0a');
  assert.equal(png.toString('ascii',12,16),'IHDR');
  assert.equal(png.readUInt32BE(16),args.width ?? 640);
  assert.equal(png.readUInt32BE(20),args.height ?? 480);
  assert.equal(info.revision,revision);
  assert.ok(['cpu','wgpu'].includes(info.renderer));
  if (env.FRUSTUM_EXPECT_RENDERER) assert.equal(info.renderer,env.FRUSTUM_EXPECT_RENDERER);
  assert.ok(Number.isInteger(info.tick) && info.tick >= 0);
  assert.ok(Number.isInteger(info.triangleCount) && info.triangleCount > 0);
  assert.ok(Number.isInteger(info.avatarCount) && info.avatarCount >= 0);
  assert.ok(Number.isFinite(info.renderMs) && info.renderMs >= 0);
  for (const v of [info.cameraPosition,info.cameraTarget]) {
    assert.equal(v.length,3);
    assert.ok(v.every(Number.isFinite));
  }
  return {png,info};
}

async function verifyLiveRenders(browser,guest) {
  const before = await inspect();
  const {revision} = before;
  assert.ok(before.buildingCount > 0);
  const {info:region} = await screenshot(remoteRpc,'render_live_region',{},revision);
  assert.ok(region.avatarCount > 0 && region.avatarCount <= before.players.length);
  assert.ok(region.cameraPosition[1] > region.cameraTarget[1]);
  // The stationary browser turned toward -X. The idle MCP guest faces -Z.
  for (const [request,playerId,axis] of [[rpc,browser.id,0],[remoteRpc,guest.playerId,2]]) {
    // The GPU pads rows to a 256 byte boundary. The PNG must not.
    const args = {playerId,width:319,height:240};
    const {info} = await screenshot(request,'render_player_view',args,revision);
    const {position:[x,y,z]} = before.players.find(p => p.id === playerId);
    const eye = info.cameraPosition;
    assert.ok(eye.every((v,i) => Math.abs(v-[x,y+4.65,z][i]) < 1e-4));
    assert.ok(info.cameraTarget[axis] < eye[axis]);
    assert.ok(Math.abs(info.cameraTarget[2-axis]-eye[2-axis]) < 1e-4);
    assert.ok(info.tick >= before.tick);
  }
  for (const args of [{width:0},{width:1024,height:1024},{radius:2},{chunk:[268435455,0],radius:1}]) {
    await remoteCall('render_live_region',args,/./);
  }
  await call('render_player_view',{playerId:0},/./);
  await remoteCall('render_player_view',{playerId:1000000},/./);
  const after = await inspect();
  assert.ok(before.tick <= region.tick && region.tick <= after.tick);
  assert.deepEqual(after,{...before,tick:after.tick});
  console.log('Both MCP transports rendered live PNGs without changing players or world state.');
}

async function verifyLivePlayers(observer,other) {
  const {revision} = observer.snapshot;
  const movement = [0,1], steps = 15;
  const guests = [];
  for (const request of [remoteCall,call]) {
    await request('walk_live_player',{movement,steps},/./);
    await request('join_live_world',{token:'not-a-player-token'},/./);
    const joined = await request('join_live_world');
    assert.equal(joined.revision,revision);
    assert.equal(joined.player.id,joined.playerId);
    assert.equal((await request('join_live_world')).playerId,joined.playerId);
    for (const invalid of [{movement:[2,0]},{movement:[0,-2]},{steps:0},{steps:181},{playerId:observer.id}]) {
      await request('walk_live_player',{movement,steps,...invalid},/./);
    }
    guests.push({request,joined});
  }
  assert.notEqual(guests[0].joined.playerId,guests[1].joined.playerId);
  await observer.until(s => s.online === 4 && guests.every(({joined}) =>
    s.players.some(p => p.id === joined.playerId && p.distance === 0)));
  assert.equal(observer.supportsLook,true);
  observer.send({type:'look',yaw:Math.PI/2,pitch:0});
  // The subsequent performance ACK confirms the server processed the look.
  await verifyPerformance(observer,other);
  await verifyLiveRenders(observer,guests[0].joined);

  for (const {request,joined} of guests) {
    const {playerId,player} = joined;
    const startTick = observer.snapshot.tick;
    const walked = await request('walk_live_player',{movement,steps,sprint:true,jump:true});
    assert.equal(walked.playerId,playerId);
    assert.equal(walked.player.id,playerId);
    assert.equal(walked.revision,revision);
    assert.ok(walked.tick >= Math.max(startTick,joined.tick)+steps);
    assert.ok(walked.player.distance > player.distance+0.5);
    assert.ok(walked.player.position[1] > player.position[1]);
    assert.ok(walked.player.position[2] > player.position[2]);
    await observer.until(s => s.players.some(p => p.id === playerId &&
      p.distance > player.distance && p.position[2] > player.position[2]));
    await request('leave_live_world',{playerId:observer.id},/./);
    const left = await request('leave_live_world');
    assert.equal(left.left,true);
    assert.equal((await request('leave_live_world')).left,false);
    const replies = JSON.stringify([joined,walked,left]);
    assert.ok(!replies.includes(observer.token) && !/"(?:token|controller|controllerId|secret)":/i.test(replies));
  }
  await observer.until(s => s.online === 2);

  // Keep the game and MCP responsive while a caller waits on the server clock.
  const {playerId} = await remoteCall('join_live_world');
  const pending = remoteCall('walk_live_player',{movement,steps:180},/interrupted/i);
  await observer.until(s => s.players.some(p => p.id === playerId && p.distance > 0));
  const live = await remoteCall('inspect_live_world');
  assert.ok(live.players.some(p => p.id === playerId && p.distance > 0));
  await remoteCall('walk_live_player',{movement},/already in progress/i);
  assert.equal((await remoteCall('leave_live_world')).left,true);
  await pending;
  await observer.until(s => s.online === 2);
  assert.equal(observer.snapshot.revision,revision);
  assert.equal(observer.self().distance,0);
  console.log('WebSocket player saw HTTP and stdio MCP guests join, walk and leave independently.');
}

async function compareChunks(client,forestGround,expected = ['alpine','desert','forest','glacier','grassland','ocean','volcanic']) {
  const pack = client.pack ? Buffer.from(client.pack,'base64') : await readFile('target/world/world.frcp');
  const wasm = (await WebAssembly.instantiate(await readFile(
    'target/wasm32-unknown-unknown/release/frustum_world.wasm'))).instance.exports;
  const read = ptr => JSON.parse(Buffer.from(wasm.memory.buffer,ptr,wasm.output_len()).toString());
  const biomes = new Set();
  const chunks = [[-1,0],[268435455,-268435456],[-268435456,268435455],[0,0]];
  // Sample Glacier on both generators. In the scaled seed 17427 world,
  // also cover Alpine, Desert and the volcanic edge outside spawn.
  if (client.changes.generatorVersion === 2) chunks.push([-17,8],[4,0],[3,1],[0,-1]);
  else chunks.push([4,4]);
  // Finish on the volcanic chunk that keeps Harbor Row in view for door tests.
  chunks.push([1,-2]);
  for (const chunk of chunks) {
    client.send({type:'view',chunk,radius:2});
    await client.until(s => String(s.center) === String(chunk));
    const input = Buffer.concat([pack,Buffer.from(JSON.stringify(client.changes))]);
    const ptr = wasm.reserve_input(input.length);
    new Uint8Array(wasm.memory.buffer,ptr,input.length).set(input);
    const restored = read(wasm.init_region(0,pack.length));
    assert.ifError(restored.error);
    assert.equal(restored.generatorVersion,client.changes.generatorVersion);
    const palette = read(wasm.read_map_colors());
    if (forestGround) assert.equal(palette.particles.forest[0].color,'#9ADCF4');
    if (expected.includes('jungle')) assert.deepEqual(palette.biomes.jungle,[17,88,45]);
    const tiles = read(wasm.read_chunk(...chunk));
    verifyTerrain(tiles,read(wasm.read_scene_chunk(...chunk, false)));
    const native = (await call('inspect_live_world',{chunk})).chunk;
    assert.equal(native.brickCount,tiles.reduce((sum,t) => sum+t.count,0));
    // verifyTerrain checks the feature and shore offsets separately from the native surface.
    assert.deepEqual(native.plots,tiles.map(({count,feature,featureY,ground,tone,plates,layers,parts,basin,beach,shore,shoreFloor,column,faces,...surface},i) => {
      biomes.add(surface.biome);
      if (forestGround && surface.biome === 'forest' && !beach) assert.equal(ground,forestGround);
      return {coord:[chunk[0]*8+i%8,chunk[1]*8+Math.floor(i/8)],partCount:count,feature,basin,beach,shore,surface,
        ...(column ? {column} : {})};
    }));
  }
  assert.deepEqual([...biomes].sort(),expected);
  console.log(`${expected.join(', ')} and signed grid extremes match across the server and Wasm for generator v${client.changes.generatorVersion}.`);
}

const inspect = () => call('inspect_live_world',{includeChanges:true});
const edit = (revision,edits,err) => call('edit_live_world',{revision,edits},err);
const doorOpen = c => c.changes.buildings.find(b => b.id === 'harbor-house').plan.open;

async function verifyWorldSwitches() {
  const a = await player(), b = await player();
  const original = await inspect();
  assert.equal(original.generatorVersion,1);
  let revision = original.revision;
  async function change(name,args = {},request = remoteCall) {
    const result = await request(name,{revision,...args});
    assert.equal(result.revision,++revision);
    for (const client of [a,b]) {
      await client.until(() => client.refresh === revision);
      assert.equal(client.changes.seed,result.seed);
      assert.equal(client.changes.generatorVersion,result.generatorVersion);
      assert.equal(client.changes.contentChecksum,result.contentChecksum);
      assert.ok(client.self().grounded);
      assert.ok(result.players.some(p => p.id === client.id));
    }
    return result;
  }
  await remoteCall('replace_live_world',{revision},/create_world/);
  const draft = await remoteCall('create_world',{seed:17427});
  await remoteCall('edit_terrain',{plot:[1,1],elevation:19});
  const {asset} = await remoteCall('get_content',{id:'forest'});
  const {asset:grassland} = await remoteCall('get_content',{id:'grassland'});
  assert.match(grassland.ground,/^0x[0-9a-f]{16}$/i);
  assert.notEqual(asset.ground,grassland.ground);
  assert.equal(draft.particlesByBiome.forest[0].shape,'leaf');
  asset.world.particles[0].color = '#9ADCF4';
  await remoteCall('update_content',{expectedVersion:asset.version,
    asset:{...asset,version:asset.version+1,ground:grassland.ground,density:0}});
  const {release} = await remoteCall('publish_content');
  assert.deepEqual((await inspect()).changes,original.changes);
  await change('reload_live_world',{},call);
  assert.deepEqual((await inspect()).changes,original.changes);
  const migrated = await change('reload_live_world',{contentRelease:release});
  assert.notEqual(migrated.contentChecksum,original.contentChecksum);
  const active = await inspect();
  assert.deepEqual(active.changes,{...original.changes,contentChecksum:migrated.contentChecksum});
  assert.equal(typeof a.pack,'string');
  assert.equal(b.pack,a.pack);
  await compareChunks(b,grassland.ground);
  await remoteCall('reset_live_world',{revision:revision-1,seed:0},/stale/i);
  await remoteCall('reload_live_world',{revision,contentRelease:release+1},/invalid content release/i);
  await remoteCall('replace_live_world',{revision,changes:original.changes},/different content pack/);
  await remoteCall('replace_live_world',{revision,changes:{...active.changes,generatorVersion:99}},
    /unsupported world generator/i);
  await remoteCall('replace_live_world',{revision,changes:{...active.changes,
    edits:[...active.changes.edits,active.changes.edits[0]]}},/duplicate plot/i);
  assert.equal((await inspect()).revision,revision);
  assert.deepEqual((await inspect()).changes,active.changes);
  const promoted = await change('replace_live_world');
  assert.equal(promoted.seed,draft.seed);
  assert.equal(promoted.generatorVersion,2);
  assert.equal(promoted.contentChecksum,draft.contentChecksum);
  assert.equal(a.pack,null);
  assert.deepEqual((await inspect()).changes.edits,[{plot:[1,1],elevation:19}]);
  await screenshot(rpc,'render_live_region',{width:320,height:240},promoted.revision);
  await compareChunks(b);
  const reset = await change('reset_live_world',{seed:0},call);
  assert.equal(reset.seed,0);
  assert.equal(reset.generatorVersion,2);
  assert.equal(reset.editCount,0);
  assert.equal(reset.buildingCount,0);
  // A new high-priority biome wins all land climates. Exercise discovery in
  // a draft, both connected Wasm clients and the native server without a rebuild.
  const jungle = {...asset,id:'jungle',version:1,density:0,temperature:[-50,50],moisture:[0,100],
    world:{priority:2,mapColor:[17,88,45],regionSize:120,transitionWidth:0,roughness:0,elevationOffset:4}};
  await remoteCall('create_content',{asset:jungle});
  const first = await remoteCall('create_world',{seed:0});
  assert.ok(first.biomeIds.includes('jungle'));
  const found = await remoteCall('find_location',{biome:'jungle',radius:8});
  assert.equal(found.surface.biome,'jungle');
  const map = await remoteCall('preview_world',{origin:found.plot,size:[1,1]});
  assert.equal(map.legend.jungle,'#11582D');
  assert.equal(map.biomes.jungle,1);
  const added = await remoteCall('publish_content');
  const switched = await change('reload_live_world',{contentRelease:added.release});
  assert.equal(switched.contentChecksum,first.contentChecksum);
  assert.equal(a.pack,b.pack);
  await compareChunks(a,undefined,['jungle','ocean']);
  await change('replace_live_world',{changes:active.changes,contentRelease:release});
  assert.deepEqual((await inspect()).changes,active.changes);
  await stop();
  await start();
  const resumed = await player(a.token);
  assert.equal(resumed.token,a.token);
  assert.equal(resumed.pack,a.pack);
  assert.equal(resumed.snapshot.revision,revision);
  assert.deepEqual((await inspect()).changes,active.changes);
  console.log('Live reload, biome migration, draft promotion, reset, save import and reconnect passed.');
}

try {
  // A pre-upgrade editor may have unpublished work in the previous format.
  const legacy = join(dir,'mcp','content-v8','templates');
  const draft = '{"kind":"template","id":"custom","version":1,"parts":[{"key":"log","asset":"timber","at":[0,0,0]}]}';
  await mkdir(legacy,{recursive:true});
  await writeFile(join(legacy,'custom.json'),draft);
  await verifyFreshWorld();
  assert.equal(await readFile(join(legacy,'custom.json'),'utf8'),draft);
  await start(remoteToken);
  await verifyStudio();
  assert.equal((await fetch(new URL('api/live',url),{method:'POST',body:'{}'})).status,401);
  assert.equal((await fetch(new URL('api/live',url),{method:'POST',body:'{}',headers:auth})).status,401);
  assert.equal((await fetch(new URL('live.token',url))).status,404);
  const ping = {id:0,method:'ping'};
  const localToken = (await readFile(tokenFile,'utf8')).trim();
  assert.ok(!(await (await fetch(url)).text()).includes(remoteToken));
  const denied = await postMcp(ping);
  assert.equal(denied.status,401);
  assert.match(denied.headers.get('www-authenticate'),/^Bearer /);
  assert.equal((await fetch(new URL('mcp',url))).status,401);
  assert.equal((await postMcp(ping,{authorization:'Bearer '+localToken})).status,401);
  assert.equal((await postMcp(ping,{...auth,origin:'https://example.org'})).status,403);
  assert.equal((await remoteRpc('initialize',init)).protocolVersion,init.protocolVersion);
  await remoteRpc('notifications/initialized',{},true);
  mcp = spawn('mcp/target/debug/frustum-mcp',['--no-preview','--live-server',url.origin,
    '--live-token-file',tokenFile,'--content-dir','content'],{stdio:['pipe','pipe','inherit'],env});
  lines = createInterface({input:mcp.stdout})[Symbol.asyncIterator]();
  await rpc('initialize',init);
  await rpc('notifications/initialized',{},true);
  await verifyRemoteEditor();
  const a = await player(), b = await player();
  assert.equal(a.self().soleLift, 0); // Smooth paving at the harbor spawn.
  await verifyLivePlayers(a,b);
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
  const single = b.changes.buildings.find(b => b.id === 'harbor-house');
  const closedRevision = b.snapshot.revision;
  await edit(closedRevision,[{kind:'door',id:single.id,leaf:'right',open:true}],/422/);

  // Temporarily install an explicit pair for the independent pull test.
  // Restore the regular single door before saving the player checkpoint.
  const pair = {...single,plan:{...single.plan,doorLayout:'double'}};
  const installed = await edit(closedRevision,[{kind:'building',building:pair}]);
  await b.until(s => s.revision === installed.revision);
  await sleep(350);
  a.send({type:'door',revision:installed.revision,leaf:'right',reverse:true});
  await b.until(s => s.revision > installed.revision);
  const half = b.changes.buildings.find(b => b.id === 'harbor-house').plan;
  assert.equal(half.open,false);
  assert.equal(half.rightDoor.open,true);
  assert.equal(half.rightDoor.outward,true);
  const halfRevision = b.snapshot.revision;
  await edit(halfRevision,[{kind:'door',id:'harbor-house',leaf:'right',open:false,outward:false}]);
  await b.until(s => s.revision > halfRevision);
  assert.deepEqual(b.changes.buildings.find(b => b.id === pair.id),pair);
  const restored = await edit(b.snapshot.revision,[{kind:'building',building:single}]);
  await b.until(s => s.revision === restored.revision);
  const current = await inspect();
  assert.deepEqual(current.changes.buildings.find(b => b.id === single.id),single);
  const tree = {kind:'structure',plot:[-6,1],template:'maple'};
  await edit(first.revision,[tree],/409/);
  await edit(current.revision,[tree,{kind:'door',id:'missing',open:true}],/422/);
  await edit(current.revision,[{kind:'terrain',plot:[0,4],elevation:144}],/block a player/);
  assert.deepEqual((await inspect()).changes,current.changes);
  const remote = await remoteCall('inspect_live_world',{includeChanges:true});
  assert.deepEqual(remote.changes,current.changes);
  assert.equal(remote.revision,current.revision);
  const args = {revision:remote.revision,edits:[{...tree,plot:[-6,2]}]};
  const west = {chunk:[-1,0],width:320,height:240};
  const beforeTrees = await screenshot(rpc,'render_live_region',west,remote.revision);
  const edited = await remoteCall('edit_live_world',args);
  assert.equal(edited.revision,current.revision+1);
  await remoteCall('edit_live_world',args,/stale/i);
  const passage = {kind:'column',plot:[-7,1],column:{top:32768,
    cavities:[{bottom:28800,top:28818}],water:[{bottom:28800,top:28803}]}};
  const result = await edit(edited.revision,[tree,passage]);
  const section = (await remoteCall('inspect_live_world',{chunk:[-1,0],section:300})).section;
  assert.equal(section.kind,'mixed');
  assert.ok(section.faces.some(f => f.water && f.min[1]===28803));
  const afterTrees = await screenshot(remoteRpc,'render_live_region',west,result.revision);
  assert.ok(!beforeTrees.png.equals(afterTrees.png),'Live PNG should reflect the new trees');
  for (const client of [a,b]) {
    await client.until(s => s.revision === result.revision);
    assert.deepEqual(client.changes.edits.find(e => String(e.plot)==='-7,1').column,passage.column);
    assert.ok(client.changes.edits.some(e => String(e.plot)==='-6,1' && e.template==='maple'));
    assert.ok(client.changes.edits.some(e => String(e.plot)==='-6,2' && e.template==='maple'));
  }
  console.log('Both players received the door, HTTP MCP and stdio MCP changes. Unsafe, stale and partial edits were rejected.');
  await stop();
  await start();
  assert.equal((await postMcp(ping,auth)).status,404);
  const resumed = await player(a.token);
  assert.deepEqual(resumed.self().position,position);
  const resumedStats = await call('inspect_live_performance',{playerId:resumed.id});
  assert.deepEqual(resumedStats.players[0].samples,[]);
  assert.equal(resumed.snapshot.revision,result.revision);
  assert.deepEqual(resumed.changes,a.changes);
  assert.equal(doorOpen(await inspect()),false);
  resumed.send({type:'respawn'});
  await resumed.until(() => resumed.self().respawns === 1);
  assert.deepEqual(resumed.self().position,[4,10/3,36]);
  console.log('Server restart restored the edit revision, world, player checkpoint and original spawn.');
  await stop();
  await start('');
  assert.equal((await postMcp(ping,auth)).status,404);
  console.log('Missing and empty FRUSTUM_MCP_TOKEN both disable HTTP MCP.');
  await stop();
  await start(remoteToken);
  await verifyWorldSwitches();
} finally {
  mcp?.stdin.end();
  await stop();
  await rm(dir,{recursive:true,force:true});
}
