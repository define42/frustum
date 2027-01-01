import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { runInNewContext } from 'node:vm';

const script = name => readFileSync(new URL('../client/'+name+'.mjs',import.meta.url),'utf8');
const viewer = ['landscape','chunks','particles','preload','diagnostics'].map(script).join('\n') + '\n' +
  script('viewer').split('function location(')[0];
const generator = script('chunks') + '\n' + script('chunk-worker');

// Run the actual packer on both sides. Control when messages arrive and how
// long each mesh/shore upload takes, independently of the test machine.
function fixture() {
  const calls = {reads:[],jobs:[],stages:[],used:[],windows:[],warn:[],pending:[],banks:0};
  const clock = {time:0,mesh:0,water:0,stage:0};
  const live = new Map(), staged = new Map();
  const grass = {elevation:18,base:-1,count:5,plates:[['0x17300000000080E7',0,0]],parts:[]};
  const tiles = Array(64).fill(grass);
  const brick = grass.plates[0][0];
  tiles[0] = {...grass,feature:'building.tower',groundMask:'all',parts:[[brick,0,0,0,'all'],[brick,0,4,0,'0x8000000000000001']]};
  const bytes = new TextEncoder().encode(JSON.stringify(tiles));
  const wasm = {
    memory:bytes, output_len:()=>bytes.length, coast_base:()=>-55, sea_level:()=>32748,
    read_scene_chunk:(x,z)=>{ calls.reads.push([x,z]); return 0; },
  };
  const gpu = {
    sceneDetail() {},
    sceneChunk(x,z,rows,walking) { live.set(x+','+z,{x,z,walking}); },
    stageChunk(x,z,rows,selectors) {
      clock.time+=clock.stage;
      assert.equal(rows.length,selectors.length*11);
      assert.ok(rows.some((n,i)=>i%11 === 0 && n === 17),'local mesh IDs resolved');
      assert.ok(rows.some((n,i)=>i%11 === 0 && n === 18 && rows[i+2] === 6),'covered brick uses bare mesh');
      assert.ok(rows.some((n,i)=>i%11 === 0 && n === 19),'partial mask survives worker remapping');
      assert.ok(rows.some((n,i)=>i%11 === 0 && n < 0),'negative stacks preserved');
      staged.set(x+','+z,{x,z,walking:true});
      calls.stages.push([x,z]);
    },
    prepareWindow() {
      calls.banks++;
      clock.time += clock.water;
      return calls.banks >= 4 || !clock.water;
    },
    useChunk(x,z) {
      const key=x+','+z;
      assert.ok(staged.has(key));
      if (calls.missing === key) return false;
      live.set(key,staged.get(key));
      staged.delete(key);
      calls.used.push([x,z]);
      return true;
    },
    sceneWindow(cx,cz,radius,lod) {
      for (const [k,c] of live) {
        const d=Math.max(Math.abs(c.x-cx),Math.abs(c.z-cz));
        if (d>radius) live.delete(k);
        if (d===3 && c.walking && lod===3) staged.set(k,c);
      }
      calls.windows.push([cx,cz]);
    },
    clearStaged() { staged.clear(); },
  };
  const worker = {
    postMessage(data) {
      assert.ok(data.jobs.length<=3);
      calls.jobs.push(...data.jobs);
      calls.pending.push(structuredClone(data));
    },
    terminate() {},
  };
  const self = {postMessage(data,transfer) {
    worker.onmessage({data:structuredClone(data,{transfer})});
  }};
  let workerTime = 0;
  runInNewContext(generator,{self, performance:{now:()=>workerTime}, TextDecoder,
    workerWorld:()=>({...wasm,read_scene_chunk:()=>{ workerTime+=23; return 0; }})});
  const document = {getElementById:()=>({addEventListener(){}})};
  const state=runInNewContext(viewer+`
    api=wasm;
    finishes=Array.from({length:8},()=>Array(16).fill(-1.25));
    geometry=(info,detail=0,mask)=>{ clock.time+=clock.mesh; return mask==='0x8000000000000001' ? 19 : 17+detail; };
    renderer=gpu;
    landscape={move(){}};
    worldWorker=()=>worker;
    preload=createPreload({},'');
    const reset=changed=>preload.reset(42,new Uint8Array(),new Uint8Array(),changed);
    reset();
    ({cache,reset,radarOffset,updateFlow,inWater,anchor:()=>anchor,
      record(x,z) {
        trace=createFrameLog();
        trace.begin(clock.time);
        trace.phase('chunksMs');
        this.move(x,z);
        trace.finish(clock.time,true,'Chase',{shadowTriangles:0,shadowCpuMs:0});
        trace.begin(clock.time+40);
        const [sample]=trace.records();
        trace=null;
        return sample;
      },
      move(x,z) {
        const [cx,cz]=walkingWindow(x,z);
        stream(cx,cz,2,3,[x-cx*64,10,z-cz*64]);
      },
      explore() { stream(0,0,2,1,[0,0,0]); }
    })
  `, {document,TextDecoder,online:null,gpu,worker,wasm,clock,
    performance:{now:()=>clock.time},console:{warn:message=>calls.warn.push(message)}});
  function reply() {
    for (const data of calls.pending.splice(0)) self.onmessage({data});
  }
  function pump(x,z,n=20) {
    for (let i=0;i<n;i++) {
      reply();
      state.move(x,z);
    }
  }
  state.move(32,32);
  state.move(34,34);
  calls.reads.length=0;
  return {...state,calls,pump,reply,worker,live,staged,clock};
}

test('a staged chunk reports its worker time separately from the main thread upload', () => {
  const v=fixture();
  v.move(32,60);
  v.reply();
  v.clock.stage=3;
  const stage=v.record(32,60);
  assert.equal(stage.staged,1);
  assert.equal(stage.workerMs,23);
  assert.equal(stage.uploadsMs,3);
  assert.equal(stage.cpuMs,3);
  v.pump(32,60);
  const shift=v.record(32,80);
  assert.equal(shift.reused,5);
  assert.equal(shift.loaded,0);
  assert.equal(shift.workerMs,0);
  assert.equal(shift.shifted,true);
});

test('a missing prepared buffer counts as a repack without a second tile read', () => {
  const v=fixture();
  v.pump(32,60);
  v.calls.missing='0,3';
  const shift=v.record(32,80);
  assert.equal(shift.reused,4);
  assert.equal(shift.repacked,1);
  assert.equal(shift.loaded,0);
  assert.equal(v.calls.reads.length,0);
});

test('flow reaches staged and returning chunks without regenerating the strip', () => {
  const v=fixture();
  v.pump(32,60);
  const key = '0,3';
  assert.ok(v.staged.has(key));
  const hasWater = () => v.cache.get(key).packed.records.some((n,i)=>i%11 === 10 && n < -128);
  v.updateFlow([[2,32766,194,32772]]);
  v.move(32,80);
  assert.ok(hasWater());
  assert.ok(v.inWater([2,7,194]));
  v.move(32,47);
  assert.ok(v.staged.has(key));
  v.updateFlow([]);
  v.move(32,80);
  assert.ok(!hasWater());
  assert.ok(!v.inWater([2,7,194]));
  assert.deepEqual(v.calls.reads,[]);
});

test('diagonal prediction keeps hidden buffers separate and supports either first crossing', () => {
  for (const [x,z,count] of [[80,80,9],[80,79,5],[79,80,5]]) {
    const v=fixture();
    v.pump(60,60);
    assert.equal(v.calls.stages.length,11);
    assert.deepEqual(v.calls.windows,[[0,0]]);
    assert.equal(v.live.size,25);
    assert.equal(v.cache.size,25);
    assert.ok(!v.cache.has('3,3'));
    v.move(x,z);
    assert.equal(v.calls.used.length,count);
    assert.equal(v.live.size,25);
    assert.equal(v.cache.size,25);
    assert.deepEqual(v.calls.windows.at(-1),[+(x===80),+(z===80)]);
    // Returning across the opposite margin uses the displaced strip.
    v.move(47,47);
    assert.deepEqual(v.calls.windows.at(-1),[0,0]);
    assert.equal(v.calls.used.length,2*count);
    assert.equal(v.calls.jobs.length,11);
    assert.deepEqual(v.calls.reads,[]);
    assert.deepEqual(v.calls.warn,[]);
  }
});

test('late work keeps the old window whole and resumes within the per-frame budget', () => {
  const v=fixture();
  v.move(32,80);
  v.reply();
  v.clock.mesh=4;
  v.move(32,80);
  assert.equal(v.calls.stages.length,0);
  v.clock.mesh=0;
  v.clock.water=2;
  for (let i=1;i<=5;i++) {
    v.pump(32,80,1);
    assert.equal(v.calls.stages.length,i);
    assert.equal(v.anchor().cz,0);
    assert.equal(v.live.size,25);
  }
  v.move(32,80);
  assert.equal(v.calls.banks,2);
  assert.equal(v.anchor().cz,0);
  v.move(32,80);
  assert.equal(v.anchor().cz,1);
  assert.equal(v.calls.used.length,5);
  assert.deepEqual(v.calls.reads,[]);
});

test('removed predictions, reversed movement and stale world replies never enter the scene', () => {
  const v=fixture();
  v.move(32,60);
  for (let i=0;i<5;i++) {
    v.reset();
    v.move(32,58);
    v.move(32,60);
  }
  assert.equal(v.calls.pending.length,1);
  assert.equal(v.calls.jobs.length,3);
  v.reply();
  v.move(32,60);
  assert.equal(v.calls.stages.length,0);
  assert.equal(v.calls.pending.length,1);
  assert.equal(v.calls.pending[0].init.seed,42);
  v.reply();
  v.move(32,59);
  assert.equal(v.calls.stages.length,0);
  v.pump(32,61);
  assert.equal(v.staged.size,5);
  v.explore();
  assert.equal(v.staged.size,0);
  assert.deepEqual(v.calls.warn,[]);
});

test('a late handoff keeps the radar covered and bounded in either direction', () => {
  for (const [held,exit,cz] of [[95.99,96,1],[-32,-32.01,-1]]) {
    const v=fixture();
    v.move(32,held);
    assert.equal(v.anchor().cz,0);
    for (const [plot,offset] of [[9,0],[10,1],[11,2],[-2,0],[-3,-1],[-4,-2]]) {
      assert.equal(v.radarOffset(plot,0),offset);
      assert.equal(v.radarOffset(plot-8,-1),offset);
    }
    v.move(32,exit);
    assert.equal(v.anchor().cz,cz);
    assert.equal(v.calls.reads.length,5);
    assert.equal(v.cache.size,25);
  }
});

test('predictions clip at both signed world edges', () => {
  for (const [edge,d] of [[-(2**28),-1],[2**28-1,1]]) {
    const v=fixture();
    const z=edge*64+32;
    v.move(32,z);
    v.move(32,z+d);
    v.pump(32,z+31*d);
    assert.equal(v.anchor().cz,edge);
    assert.equal(v.calls.jobs.length,0);
    assert.equal(v.live.size,15);
    v.pump(60,z+31*d);
    assert.equal(v.calls.jobs.length,3);
    assert.ok(v.calls.jobs.every(job=>d*(job.z-edge)<=0));
  }
});

test('unavailable or stalled workers and teleports still load complete scenes', () => {
  for (const fault of ['blocked','stalled','jump']) {
    const v=fixture();
    if (fault==='blocked') v.worker.postMessage=()=>{ throw Error('blocked'); };
    v.move(32,60);
    const z=fault==='jump' ? -1000 : 80;
    v.move(32,z);
    if (fault==='stalled') {
      assert.equal(v.anchor().cz,0);
      v.clock.time=1001;
      v.move(32,z);
    }
    assert.equal(v.anchor().cz,Math.floor(z/64));
    assert.equal(v.cache.size,25);
    assert.equal(v.live.size,25);
    assert.equal(v.calls.warn.length,+(fault==='blocked'));
    assert.equal(v.calls.reads.length,fault==='jump' ? 25 : 5);
  }
});

test('mining inside the active window keeps an unrelated predicted strip ready', () => {
  const v=fixture();
  v.move(32,32);
  v.pump(32,61);
  assert.equal(v.staged.size,5);
  v.reset(new Set(['0,0']));
  assert.equal(v.staged.size,5);
  v.move(32,81);
  assert.equal(v.calls.used.length,5);
});
