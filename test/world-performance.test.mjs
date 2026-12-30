import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';
import {runInNewContext} from 'node:vm';

const source = readFileSync(new URL('../client/performance.mjs',import.meta.url),'utf8');
const version = '1700000000000-0123456789abcdef';
const stages = {movementMs:1,chunksMs:1,uploadsMs:1,landscapeMs:1,shadowsMs:1,renderMs:1,otherMs:1};
const counts = {cameraTriangles:58,shadowTriangles:42,cachedTriangles:0,diagnosticTriangles:0};

function reporter(details) {
  const browser = {
    performance:{now:()=>0}, view:{x:1,z:2}, player:{position:[1,3,2]}, firstPerson:false, armLength:19, lens:1,
    canvas:{dataset:{backend:'webgpu'}}, renderer:{renderWidth:1536,renderHeight:1152,samples:4,shadowTriangles:42},
    navigator:{maxTouchPoints:5}, innerWidth:1024, innerHeight:768, devicePixelRatio:2,
    anchor:{bricks:42000,instances:24000}, cache:{size:25},
  };
  const create = runInNewContext(source+'\ncreateReporter',browser);
  const reports = [];
  // An undefined return simulates a send skipped by a busy socket.
  const sampler = create(2000,version,stats => { reports.push(structuredClone(stats)); },details);
  return {sampler,reports,browser};
}

function draw(frameMs,camera = 'Chase') {
  return {
    frame:999, timeMs:123.4, camera, resolution:[1536,1152], submitted:true,
    intervalMs:frameMs, frameMs, cpuMs:7, ...stages, workerMs:11.2, ...counts,
    staged:1, reused:2, loaded:3, repacked:4, shifted:true,
  };
}

test('legacy servers receive only the existing aggregate report', () => {
  const {sampler,reports} = reporter();
  sampler.sample(draw(75));
  sampler.frame(1995,2000,true,counts);
  sampler.begin(2000);
  assert.equal(reports[0].frames,1);
  assert.equal(reports[0].cpuMs,5);
  assert.equal(reports[0].shadowTriangles,42);
  assert.equal('diagnostics' in reports[0],false);
  assert.equal('diagnosticTriangles' in reports[0],false);
});

test('water replays and overlay draws stay out of gameplay peaks and throughput', () => {
  const {sampler,reports} = reporter(true);
  const heat = {...draw(50),cameraTriangles:2191,shadowTriangles:0,
    diagnosticTriangles:225709,cachedTriangles:223518};
  sampler.frame(0,7,true,heat);
  sampler.sample(heat);
  sampler.frame(50,57,true,{...counts,cameraTriangles:3000});
  sampler.sample({...draw(12),cameraTriangles:3000});
  sampler.frame(100,105,false,heat);
  sampler.begin(2000);
  const [stats] = reports;
  assert.equal(stats.frames,2);
  assert.equal(stats.peakTriangles,3042);
  assert.equal(stats.trianglesPerSecond,2617);
  assert.equal(stats.diagnosticFrames,1);
  assert.equal(stats.cameraTriangles,5191);
  assert.equal(stats.shadowTriangles,42);
  for (const key of ['diagnosticTriangles','cachedTriangles']) {
    assert.equal(stats[key],heat[key]);
    assert.equal(stats.diagnostics.slowFrames[0][key],heat[key]);
  }
  sampler.begin(4000);
  for (const key of ['cameraTriangles','cachedTriangles','diagnosticTriangles','diagnosticFrames','peakTriangles'])
    assert.equal(reports[1][key],0);
});

test('reports count committed samples independently and copy only the three slowest allowed records', () => {
  const {sampler,reports} = reporter(true);
  const scratch = {
    ...draw(40,'Explorer'), submitted:false, intervalMs:null, cpuMs:40,
    movementMs:36, shadowsMs:0, renderMs:0, cameraTriangles:0, shadowTriangles:0, position:[1,2,3],
  };
  sampler.sample(scratch);
  for (const [ms,camera] of [[16.7,'Explorer'],[33.3,'Map'],[17,'Chase'],[33.4,'First person'],[50,'Chase'],[24,'Explorer']]) {
    Object.assign(scratch,draw(ms,camera));
    sampler.sample(scratch);
    scratch.resolution[0] = 100;
  }
  sampler.begin(2000);
  const {slowFrames,...summary} = reports[0].diagnostics;
  assert.deepEqual(summary,{
    frames:6, slowUpdates:1, over16:6, over33:3, worstMs:50,
    meanMs:{...stages,movementMs:6,shadowsMs:0.9,renderMs:0.9},
  });
  assert.deepEqual(slowFrames.map(f=>[f.frame,f.camera,f.frameMs,f.intervalMs,f.submitted]),[
    [5,'chase',50,50,true], [0,'explorer',40,null,false], [4,'firstPerson',33.4,33.4,true],
  ]);
  assert.deepEqual(slowFrames[0],{
    frame:5, camera:'chase', resolution:[1536,1152], submitted:true,
    intervalMs:50, frameMs:50, cpuMs:7, ...stages, workerMs:11.2, ...counts,
    staged:1, reused:2, loaded:3, repacked:4, shifted:true,
  });
  sampler.sample(draw(18,'Map'));
  sampler.begin(4000);
  const next = reports[1].diagnostics;
  assert.equal(next.frames,1);
  assert.deepEqual(next.meanMs,stages);
  assert.deepEqual(next.slowFrames.map(f=>[f.frame,f.camera]),[[1,'map']]);
});

test('resetting the HUD and clearing local history preserve committed samples in the report', () => {
  const {sampler,reports,browser} = reporter(true);
  const diagnostics = readFileSync(new URL('../client/diagnostics.mjs',import.meta.url),'utf8');
  const log = runInNewContext(diagnostics+'\ncreateFrameLog()');
  const gpu = {...browser.renderer,shadowCpuMs:0};
  log.begin(100,sampler.sample);
  log.finish(103,true,'Chase',gpu);
  log.begin(150,sampler.sample);
  log.resetInterval();
  log.clear();
  log.begin(200,sampler.sample);
  log.finish(227,true,'Map',gpu);
  log.pause();
  sampler.begin(2000);
  assert.equal(log.summary.frames,1);
  assert.deepEqual(reports[0].diagnostics.slowFrames.map(f=>[f.frame,f.intervalMs]),[[1,50],[2,null]]);
});

test('discarded windows and idle updates leave no diagnostics in the next report', () => {
  const {sampler,reports,browser} = reporter(true);
  sampler.sample(draw(80));
  sampler.begin(65000);
  sampler.sample(draw(90));
  browser.canvas.dataset.backend = '';
  sampler.begin(67000);
  browser.canvas.dataset.backend = 'webgl2';
  sampler.sample({...draw(16.7),submitted:false,intervalMs:null});
  sampler.begin(69000);
  assert.equal(reports.length,1);
  assert.deepEqual(reports[0].diagnostics,{
    frames:0, slowUpdates:0, over16:0, over33:0, worstMs:0, slowFrames:[],
    meanMs:{movementMs:0,chunksMs:0,uploadsMs:0,landscapeMs:0,shadowsMs:0,renderMs:0,otherMs:0},
  });
});

test('large samples clamp durations and fit the 4096-byte WebSocket envelope', () => {
  const {sampler,reports} = reporter(true);
  const large = Object.fromEntries(Object.keys(counts).map(key=>[key,500_000_000_000]));
  for (let i=0;i<3;i++) sampler.sample({
    ...draw(70000,'First person'), resolution:[65535,65535], cpuMs:60001, workerMs:-2,
    movementMs:12345.67, chunksMs:70000, ...large,
    staged:225, reused:225, loaded:225, repacked:225,
  });
  sampler.frame(1998,2000,true,large);
  sampler.begin(2000);
  const stats = reports[0], d = stats.diagnostics;
  assert.equal(d.slowFrames.length,3);
  assert.equal(d.worstMs,60000);
  assert.equal(d.meanMs.chunksMs,60000);
  assert.equal(d.meanMs.movementMs,12345.7);
  const f = d.slowFrames[0];
  assert.deepEqual([f.frameMs,f.intervalMs,f.cpuMs,f.workerMs],[60000,60000,60000,0]);
  const message = JSON.stringify({type:'performance',seq:0xffffffff,stats});
  assert.ok(Buffer.byteLength(message) <= 4096);
});

test('the welcome message enables automatic sharing and negotiates frame details', () => {
  const multiplayer = readFileSync(new URL('../client/multiplayer.mjs',import.meta.url),'utf8');
  for (const details of [undefined,true]) {
    const nodes = {}, events = {};
    const node = id => nodes[id] ??= {querySelector:node,classList:{add(){}}};
    const document = {hidden:false,querySelector:()=>({content:version}),
      addEventListener:(name,fn)=>{ events[name]=fn; }};
    let socket;
    const client = runInNewContext(multiplayer+'\nconnectMultiplayer()',{
      document, $:node, api:{}, pack:[], history:{}, TextEncoder, performance:{now:()=>0},
      localStorage:{getItem:()=> 'off'}, current:{seed:1}, firstPerson:false, avatar:null,
      URL,window:{location:{href:'https://example.test/'}}, lighting:{resync(){}},
      WebSocket:class {constructor(){socket=this;} close(){assert.fail('Unexpected disconnect');}},
      createCrowd:()=>({sync(){}}), notify(){}, enterWalk(){}, setInterval(){},
      createReporter:(interval,version,send,details)=>({interval,details,snapshot(){}}),
    });
    const receive = message => socket.onmessage({data:JSON.stringify(message)});
    receive({type:'welcome',id:1,performanceIntervalMs:2000,performanceDetails:details});
    receive({type:'snapshot',players:[{id:1}],online:1,revision:1});
    const first = client.reports;
    assert.equal(first.interval,2000);
    assert.equal(first.details,!!details);
    assert.equal(node('reportDetails').hidden,!details);
    document.hidden = true;
    events.visibilitychange();
    assert.equal(client.reports,undefined);
    document.hidden = false;
    events.visibilitychange();
    assert.notEqual(client.reports,first);
    assert.equal(client.reports.details,!!details);
  }
});
