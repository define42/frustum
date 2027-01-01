import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';
import {runInNewContext} from 'node:vm';

const source = ['diagnostics','walk','viewer'].map(name =>
  readFileSync(new URL('../client/'+name+'.mjs',import.meta.url),'utf8')
).join('\n').split('\ntry {')[0];

// Drive the gameplay callback and walk controller with deterministic input.
// The fake renderer completes a submission only when a test frees a slot.
function game(backend = 'webgpu', reduced = true) {
  const nodes = {}, events = {};
  const node = id => nodes[id] ??= {dataset:{},addEventListener(){}};
  for (const id of ['xray','meshView','wireframe','overdraw','showTriangles']) {
    const box=node(id);
    box.checked=false;
    box.click=()=>{box.checked=!box.checked; box.onchange();};
  }
  node('scene').focus=()=>{};
  node('scene').dataset.backend = backend;
  node('telemetry').hidden = true;
  const document = {getElementById:node,addEventListener(name,fn){events[name]=fn;}};
  const state = {pending:0, reads:0, staged:0, warnings:0, skipped:0, sent:[], views:[], drawn:[], reports:[]};
  const memory = new WebAssembly.Memory({initial:1});
  const position = x => ({position:[x,1,0], velocity:[1,0,0], distance:x, grounded:true, soleLift:0});
  let x=0, eye, now;
  const {frame,keys} = runInNewContext(source+`
    current={};
    frameReport={log:createFrameLog(),update(){}};
    lighting={update(){},resync(){}};
    preload={installing:true};
    renderer=gpu;
    player=position(0);
    firstPerson=true;
    avatar={update(){}};
    api=controls;
    read=result=>result;
    walkingWindow=()=>[0,0];
    stream=()=>{};
    location=()=>{};
    releaseControls=()=>{};
    stopRendering=error=>{throw error;};
    ({frame,keys})
  `, {
    document, position, TextDecoder, addEventListener(name,fn){events[name]=fn;}, requestAnimationFrame(){},
    matchMedia:()=>({matches:reduced}), innerWidth:800, innerHeight:600,
    performance:{now:()=>now}, console:{warn(){state.warnings++;}},
    controls:{memory,walk_input(elapsed,yaw,right){
      new Float64Array(memory.buffer,8,5).set([right,0,0,0,1]);
      return 8;
    },follow_camera(x,y,z,yaw,pitch,distance,time,reduced,first,grounded){
      state.camera=[time,reduced,first,grounded];
      return {frame:{eye:[x,y,z],target:[x,y,z-1]},door:null,settling:state.settling};
    }},
    online:{
      move(right){state.sent.push(right); x+=right; return position(x);},
      view(){}, look(eye){state.views.push(eye[0]);}, crowd:{draw:()=>false},
      reports:{begin(){},cameraMoving(){},queueFull(){state.skipped++;},frame(start,end,submitted){state.reports.push(submitted);}},
    },
    drawAvatars(){state.staged++;},
    gpu:state.gpu={
      cameraTriangles:4000, shadowTriangles:500, diagnosticTriangles:48, cachedTriangles:2000,
      triangles:4548, shadowCpuMs:0,
      get framesInFlight(){state.reads++; return state.pending;},
      setXray(value){state.xray=value;}, setMeshView(value){state.mesh=value;},
      setWireframe(value){state.wireframe=value;}, setOverdraw(value){state.overdraw=value;},
      walk(point){eye=point[0];}, waterTime(){},waterVolume(){},
      render(){state.pending++; state.drawn.push(eye); return true;},
    },
  });
  keys.add('d');
  return Object.assign(state,{
    node, key(key,options={}){events.keydown({target:node('scene'),key,...options});},
    step(time){now=time; frame(time);},
    stop(){keys.clear();},
    hide(hidden){document.hidden=hidden; events.visibilitychange();},
  });
}

test('first person redraws after walking stops only until the step has settled', () => {
  const v=game('webgl2',false);
  v.stop();
  v.settling=true;
  v.step(16);
  v.step(32);
  assert.deepEqual(v.camera,[32,false,true,true]);
  v.settling=false;
  v.step(48);
  v.step(64);
  assert.deepEqual(v.drawn,[0,0,0]);
});

test('X-ray and mesh redraw an idle view independently and the legend clears both', () => {
  const v=game('webgl2');
  const xray=v.node('xray'), mesh=v.node('meshView'), legend=v.node('renderLegend');
  v.stop();
  v.step(0);
  v.key('x',{repeat:true});
  v.key('x',{ctrlKey:true});
  v.key('t',{target:{tagName:'INPUT'}});
  v.node('guide').open=true;
  v.key('t');
  v.node('guide').open=false;
  v.step(16);
  assert.equal(v.drawn.length,1);
  function check(frame,a,b) {
    v.step(frame*16);
    assert.equal(v.drawn.length,frame);
    assert.deepEqual([v.xray,v.mesh,xray.checked,mesh.checked],[a,b,a,b]);
    assert.deepEqual([v.node('xrayLegend').hidden,v.node('meshLegend').hidden,legend.hidden],
      [!a,!b,!a&&!b]);
  }
  v.key('X');
  check(2,true,false);
  v.key('t');
  check(3,true,true);
  xray.click();
  check(4,false,true);
  xray.click();
  check(5,true,true);
  legend.onclick();
  check(6,false,false);
  v.step(112);
  assert.equal(v.drawn.length,6);
});

test('full wireframe and overdraw each replace every other geometry mode', () => {
  const v=game('webgl2');
  const controls=['xray','meshView','wireframe','overdraw'];
  const legends=['xrayLegend','meshLegend','wireframeLegend','overdrawLegend'];
  v.stop();
  function check(...active) {
    const expected=controls.map(id=>active.includes(id));
    assert.deepEqual(controls.map(id=>v.node(id).checked),expected);
    assert.deepEqual(legends.map(id=>!v.node(id).hidden),expected);
    assert.deepEqual([v.xray,v.mesh,v.wireframe,v.overdraw],expected);
    assert.equal(v.node('renderLegend').hidden,!active.length);
    const before=v.drawn.length;
    v.step(16*before);
    assert.equal(v.drawn.length,before+1);
  }
  v.key('x');
  v.key('t');
  check('xray','meshView');
  v.key('F');
  v.key('f',{repeat:true});
  v.key('o',{metaKey:true});
  check('wireframe');
  v.node('overdraw').click();
  check('overdraw');
  v.node('meshView').click();
  check('meshView');
  v.key('o');
  check('overdraw');
  v.key('f');
  check('wireframe');
  v.key('x');
  check('xray');
  v.key('o');
  v.key('o');
  check();
});

test('switching directly between overlays preserves the cached terrain ranges', () => {
  const v=game();
  let captures=0;
  for (const name of ['setXray','setMeshView','setWireframe','setOverdraw']) {
    const set=v.gpu[name];
    v.gpu[name]=enabled=>{
      // Entering diagnostics from a normal view requires a fresh capture.
      if (enabled && !v.xray && !v.mesh && !v.wireframe && !v.overdraw) captures++;
      set(enabled);
    };
  }
  for (const key of ['x','t','x','f','o','f','x','t','o','t','x','f']) {
    v.key(key);
    assert.equal(captures,1,'unexpected terrain capture on '+key);
  }
  v.node('renderLegend').onclick();
  v.key('o');
  assert.equal(captures,2);
});

test('triangle counts follow the last successful draw independently of overlays and telemetry', () => {
  const v=game();
  v.stop();
  v.step(0);
  v.node('showTriangles').click();
  assert.equal(v.node('triangleStats').hidden,false);
  const counts=()=>['submitted','camera','shadow','diagnostic','cached']
    .map(name=>v.node(name+'Triangles').textContent);
  assert.deepEqual(counts(),['4,548','4,000','500','48','2,000']);
  v.step(16);
  assert.equal(v.drawn.length,1); // inspecting a frame does not replace it
  v.key('o');
  v.pending=3;
  Object.assign(v.gpu,{triangles:4202,cameraTriangles:2,shadowTriangles:0,diagnosticTriangles:4200});
  v.step(32);
  assert.equal(v.node('submittedTriangles').textContent,'4,548');
  v.pending=0;
  v.step(48);
  assert.deepEqual(counts(),['4,202','2','0','4,200','2,000']);
  v.node('renderLegend').onclick();
  v.node('guide').open=true; // the local recorder pauses with Help open
  Object.assign(v.gpu,{triangles:2,diagnosticTriangles:0});
  v.step(64);
  assert.deepEqual(counts(),['2','2','0','0','2,000']);
  assert.equal(v.node('triangleStats').hidden,false);
  v.node('showTriangles').click();
  assert.equal(v.node('triangleStats').hidden,true);
});

test('three outstanding WebGPU frames pause drawing but keep the latest input and camera', () => {
  const v=game();
  for (const t of [16,32,48,64,80]) v.step(t);
  assert.deepEqual(v.drawn,[1,2,3]);
  assert.equal(v.staged,3);
  assert.equal(v.skipped,2);
  assert.deepEqual(v.reports,[true,true,true,false,false]);
  v.stop();
  v.step(96);
  assert.deepEqual(v.sent,[1,1,1,1,1,0]);
  assert.deepEqual(v.views,[1,2,3,4,5,5]);
  v.pending--;
  v.step(112);
  v.step(128);
  assert.deepEqual(v.drawn,[1,2,3,5]);
  assert.deepEqual(v.reports.slice(-3),[false,true,false]);
  assert.equal(v.staged,4);
  assert.equal(v.skipped,3);
});

test('only an uninterrupted visible two-second stall disables the WebGPU limit', () => {
  const v=game();
  v.pending=3;
  v.step(0);
  v.step(1999);
  assert.equal(v.drawn.length,0);
  v.pending--;
  v.step(2000);
  v.step(2016);
  v.hide(true);
  v.hide(false);
  v.step(10000);
  v.step(11999);
  assert.equal(v.drawn.length,1);
  v.step(12000);
  v.step(12016);
  assert.equal(v.drawn.length,3);
  assert.equal(v.warnings,1);
});

test('WebGL 2 draws without querying WebGPU completions', () => {
  const v=game('webgl2');
  for (const t of [16,32,48,64,80]) v.step(t);
  assert.deepEqual(v.drawn,[1,2,3,4,5]);
  assert.equal(v.reads,0);
  assert.equal(v.skipped,0);
});
