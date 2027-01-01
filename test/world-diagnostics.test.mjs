import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { runInNewContext } from 'node:vm';

const script = name => readFileSync(new URL('../client/'+name+'.mjs',import.meta.url),'utf8');
const create = runInNewContext(script('diagnostics')+'\ncreateFrameLog');
const cached = {shadowTriangles:0,shadowCpuMs:0};

test('local frame samples preserve every triangle count and clear them on updates without a draw', () => {
  const log = create();
  const gpu = {...cached, triangles:1520, cameraTriangles:1000, shadowTriangles:400,
    diagnosticTriangles:120, cachedTriangles:2000};
  log.begin(0);
  log.finish(1,true,'Chase',gpu);
  log.begin(30);
  log.finish(50,false,'Chase',gpu);
  const [update,frame] = log.records();
  assert.equal(frame.triangles,frame.cameraTriangles+frame.shadowTriangles+frame.diagnosticTriangles);
  assert.equal(frame.cachedTriangles,2000);
  for (const [key,value] of Object.entries(gpu)) {
    if (key === 'shadowCpuMs') continue;
    assert.equal(frame[key],value);
    assert.equal(update[key],0);
  }
});

test('a late callback is paired with the work that preceded it, including a shadow refresh', () => {
  const log = create();
  log.begin(101);
  log.phase('movementMs',102);
  log.phase('chunksMs',104);
  const old = log.phase('uploadsMs',106);
  log.phase(old,110);
  log.phase('landscapeMs',111);
  log.phase('renderMs',114);
  log.phase('otherMs',122);
  Object.assign(log.sample,{staged:1,workerMs:37,shifted:true});
  log.finish(123,true,'Chase',{shadowTriangles:6000,shadowCpuMs:5});
  log.begin(151);
  log.finish(154,true,'Map',cached);
  log.begin(168);
  const [second,first] = log.records();
  assert.equal(first.intervalMs,50);
  assert.equal(first.cpuMs,22);
  assert.equal(first.frameMs,50);
  assert.equal(first.workerMs,37);
  assert.equal(first.camera,'Chase');
  assert.equal(first.shadowTriangles,6000);
  assert.deepEqual([first.movementMs,first.chunksMs,first.uploadsMs,first.landscapeMs,
    first.shadowsMs,first.renderMs,first.otherMs],[2,3,4,3,5,3,2]);
  assert.equal(second.intervalMs,17);
  assert.equal(second.frameMs,17);
  assert.equal(second.shadowsMs,0);
  assert.equal(second.staged,0);
  assert.equal(second.workerMs,0);
  assert.equal(second.shifted,false);
  assert.equal(log.peak.frame,1);
  assert.equal(log.slow,2);
  assert.equal(log.high,1);
  log.resetInterval();
  assert.equal(log.peak.frameMs,0);
  assert.equal(log.slow,0);
  assert.equal(log.high,0);
  assert.equal(log.summary.over16,2);
});

test('idle gaps between draws, a modal and a hidden tab do not create slow frames', () => {
  const log = create();
  for (let i=0;i<60;i++) {
    const t = i*1000/60;
    log.begin(t);
    log.finish(t+2,i%12===0,'Chase',cached);
  }
  log.begin(3000);
  log.finish(3005,true,'Chase',cached);
  log.pause();
  log.pause();
  log.begin(90001);
  log.finish(90003,true,'Chase',cached);
  log.pause();
  assert.equal(log.summary.frames,7);
  assert.equal(log.summary.over16,0);
  assert.equal(log.summary.worstMs,16.7);
  assert.equal(log.records().length,0);
});

test('strict thresholds include both callback delays and CPU overruns, each counted once', () => {
  const log = create();
  let time = 0;
  for (const [gap,cpu] of [[16.7,2],[16.8,1],[33.3,25],[33.4,19],[15,34]]) {
    log.begin(time);
    log.finish(time+cpu,true,'Explorer',cached);
    time += gap;
  }
  log.begin(time);
  log.finish(time+37,false,'Explorer',cached);
  log.pause();
  assert.deepEqual({...log.summary},{frames:5,slowUpdates:1,over16:5,over33:3,worstMs:37});
  const [work,draw] = log.records();
  assert.equal(draw.frameMs,34);
  assert.equal(draw.intervalMs,15);
  assert.equal(work.submitted,false);
  assert.equal(work.intervalMs,null);
  assert.equal(work.frameMs,37);
});

test('local history wraps newest first, retains totals and clears pending measurements', () => {
  const log = create();
  for (let n=0;n<124;n++) {
    log.begin(50*n);
    log.finish(50*n+2,true,'Chase',cached);
  }
  const all = log.records();
  assert.equal(all.length,120);
  assert.equal(all[0].frame,123);
  assert.equal(all.at(-1).frame,4);
  assert.equal(log.summary.over33,123);
  log.clear();
  log.begin(8001);
  assert.equal(log.records().length,0);
  assert.equal(log.summary.frames,0);
  assert.equal(log.summary.over16,0);
  assert.equal(log.summary.worstMs,0);
});

// Drive the viewer with a deterministic clock and the HUD hidden. Network
// reporting receives the finished sample even when the HUD is off.
test('the game records local stages independently of the HUD, dialogs and network reporting', () => {
  const nodes = {}, calls = [], sent = [];
  const node = id => nodes[id] ??= {dataset:{},addEventListener(){},getAttribute(){ return 'false'; }};
  node('telemetry').hidden = true;
  node('scene').dataset.backend = 'webgl2';
  const clock = {time:0};
  const source = ['diagnostics','walk','viewer'].map(script).join('\n').split('\ntry {')[0];
  const state = runInNewContext(source+`
    frameReport={log:createFrameLog()};
    current={};
    lighting={update(){}};
    landscape={upload(){clock.time+=4;}};
    preload={installing:false};
    renderer={renderWidth:1024,renderHeight:768,shadowCpuMs:1,shadowTriangles:45,triangles:99,render(){clock.time+=8;return true;},walk(){},waterTime(){},waterVolume(){}};
    player={};
    advancePlayer=()=>{clock.time+=2;};
    walkingWindow=()=>{clock.time+=3;return [0,0];};
    followPlayer=()=>{clock.time+=1;return {eye:[1,2,3]};};
    stream=()=>{clock.time+=1;};
    location=()=>{};
    ({frame, log:frameReport.log})
  `,{
    document:{getElementById:node,addEventListener(){}},
    performance:{now:()=>clock.time},clock,TextDecoder,matchMedia:()=>({matches:true}),
    innerWidth:800,innerHeight:600,requestAnimationFrame(){},addEventListener(){},
    online:{view(){},crowd:{draw:()=>true},reports:{begin(){},frame:(start,end,ok,f)=>calls.push([start,end,ok,f.triangles]),sample:f=>sent.push(structuredClone(f))}},
    drawAvatars(){},
  });
  state.frame(100);
  clock.time=50;
  state.frame(116.7); // Browser timestamp is 16.7 ms later, actual callback is 50 ms later.
  const [first] = state.log.records();
  assert.equal(first.movementMs,3);
  assert.equal(first.chunksMs,4);
  assert.equal(first.landscapeMs,4);
  assert.equal(first.shadowsMs,1);
  assert.equal(first.renderMs,7);
  assert.equal(first.cpuMs,19);
  assert.equal(first.intervalMs,50);
  assert.equal(sent.length,1);
  assert.equal(sent[0].intervalMs,50);
  assert.deepEqual(sent[0].resolution,[1024,768]);
  assert.deepEqual(calls,[[0,19,true,99],[50,69,true,99]]);
  node('frameReport').open = true;
  state.log.pause();
  state.frame(200);
  assert.equal(sent.length,2);
  assert.equal(state.log.summary.frames,2);
  assert.equal(state.log.records().length,2);
});

// Run both timers in the actual frame loop, including the callback that
// finalizes a draw and the visible-tab reset.
function timedViewer() {
  const nodes = {}, events = {}, reports = [], clock = {time:0,cpu:0};
  const node = id => nodes[id] ??= {dataset:{},append(){},addEventListener(){},getAttribute:()=>null,
    classList:{toggle(){}}};
  node('scene').dataset.backend = 'webgpu';
  const document = {getElementById:node,hidden:false,addEventListener:(name,fn)=>{events[name]=fn;},
    createElement:()=>({setAttribute(){},append(){}})};
  const source = ['performance','diagnostics','walk','viewer'].map(script).join('\n').split('\ntry {')[0];
  const {frame,log,renderer} = runInNewContext(source+`
    frameReport=setupFrameReport();
    lighting={resync(){}};
    preload={installing:true};
    renderer={renderWidth:1024,renderHeight:768,samples:1,shadowCpuMs:0,shadowTriangles:42,
      diagnosticTriangles:1200,cachedTriangles:1100};
    anchor={bricks:200,instances:100};
    player={position:[0,1,0]};
    online.reports=createReporter(2000,'test',s=>{reports.push(s)},true);
    releaseControls=()=>{};
    advance=()=>{clock.time+=clock.cpu;return clock.cpu>0;};
    ({frame,log:frameReport.log,renderer})
  `,{document,clock,performance:{now:()=>clock.time},reports,online:{},navigator:{maxTouchPoints:5},
    TextDecoder,innerWidth:800,innerHeight:600,devicePixelRatio:1,matchMedia:()=>({matches:true}),
    requestAnimationFrame(){},addEventListener(){}});
  return {node,log,reports,
    step(time,cpu=0,cameraTriangles=57){
      renderer.cameraTriangles = cameraTriangles;
      renderer.triangles = cameraTriangles + renderer.shadowTriangles + renderer.diagnosticTriangles;
      Object.assign(clock,{time,cpu});
      frame(time);
    },
    hide(hidden){ document.hidden=hidden; events.visibilitychange(); },
  };
}

test('the HUD averages submitted draws from the previous second and skips idle callbacks', () => {
  const {step,node,reports} = timedViewer();
  step(0,2,1000);
  step(250);
  step(500,2,3000);
  step(1000,2,2e6);
  assert.equal(node('throughput').textContent,'3.2k tri/frame'); // 2,000 + 42 shadows + 1,200 overlay
  step(2000);
  assert.equal(node('throughput').textContent,'2.0M tri/frame');
  assert.equal(reports[0].trianglesPerSecond,(1000+3000+2e6+3*42)/2);
  step(3000);
  assert.equal(node('throughput').textContent,'0 tri/frame');
});

test('a draw across both timer boundaries stays with its CPU peak, interval and stage timings', () => {
  const {step,reports,node} = timedViewer();
  for (let t=0;t<1984;t+=16) step(t);
  step(1984,40);
  step(2032);
  assert.equal(node('cpu').textContent,'CPU 40.0 ms');
  assert.match(node('frameThresholds').textContent,/1 over 33.3 ms.*48.0 ms/);
  const [first] = reports;
  assert.equal(first.frames,1);
  assert.equal(first.diagnostics.frames,first.frames);
  assert.equal(first.peakCpuMs,40);
  assert.equal(first.diagnostics.meanMs.otherMs,40);
  assert.equal(first.peakCallbackGapMs,48);
  const [spike] = first.diagnostics.slowFrames;
  assert.equal(first.peakTriangles,99);
  assert.equal(first.diagnosticFrames,1);
  // The HUD's one-second window includes the overlay. The multiplayer
  // report covers two seconds and measures camera plus shadows separately.
  assert.equal(node('throughput').textContent,'1.3k tri/frame');
  assert.equal(first.trianglesPerSecond,49);
  for (const key of ['cameraTriangles','diagnosticTriangles','cachedTriangles'])
    assert.equal(spike[key],first[key]);
  assert.equal(spike.cpuMs,first.peakCpuMs);
  assert.equal(spike.intervalMs,48);
  assert.equal(spike.shadowTriangles,first.shadowTriangles);
  for (let t=2048;t<=4032;t+=16) step(t);
  const idle = reports[1];
  assert.equal(idle.frames,0);
  assert.equal(idle.diagnostics.frames,0);
  assert.equal(idle.diagnostics.over16,0);
  assert.equal(idle.diagnostics.slowFrames.length,0);
  assert.equal(node('stageTimes').textContent,'Idle');
});

test('returning to a visible tab starts a fresh HUD window and preserves local history', () => {
  const {step,hide,node,log} = timedViewer();
  step(0,126);
  step(128);
  hide(true);
  hide(false);
  for (let t=20000;t<=21024;t+=16) step(t);
  assert.equal(node('fps').textContent,'0 FPS (idle)');
  assert.equal(node('throughput').textContent,'0 tri/frame');
  assert.equal(node('slowCount').textContent,'0 over 16.7 ms');
  assert.equal(node('stageTimes').textContent,'Idle');
  assert.equal(log.summary.over33,1);
  assert.equal(log.records()[0].frameMs,128);
});

test('rotation and a new connection cannot reassign a pending sample', () => {
  const log = create(), a = [], b = [];
  const gpu = {...cached,renderWidth:1024,renderHeight:768};
  log.begin(100, f => a.push(structuredClone(f)));
  log.finish(104,true,'Chase',gpu);
  gpu.renderWidth=768;
  gpu.renderHeight=1024;
  log.begin(151, f => b.push(structuredClone(f)));
  log.finish(172,true,'Chase',gpu);
  log.pause();
  assert.equal(a.length,1);
  assert.equal(b.length,1);
  assert.deepEqual(a[0].resolution,[1024,768]);
  assert.deepEqual(b[0].resolution,[768,1024]);
  assert.equal(a[0].intervalMs,51);
  assert.equal(b[0].intervalMs,null);
  assert.deepEqual(Array.from(log.records()[1].resolution),[1024,768]);
});
