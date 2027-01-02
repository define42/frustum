import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const source = readFileSync(new URL('../client/landscape.mjs', import.meta.url), 'utf8');

// The offline viewer bundles these functions inline. Supply a controlled
// worker to exercise stale responses and moves between individual uploads.
function viewer() {
  let worker, pending;
  const patches = [];
  const live = new Set(), uploads = [], evictions = [], offsets = [], sky = [], warnings = [];
  const canvas = {dataset:{}};
  const current = {seed:42, generatorVersion:1, contentChecksum:9, edits:[]};
  const scope = {
    canvas, current, dirty:false, URL, Blob, performance:{now:()=>0},
    console:{warn:(...args)=>warnings.push(args)},
    api:{page_chunks:()=>4,local_reach:()=>384,landscape_reach:()=>4096,landscape_drift:()=>4},
    renderer:{
      brickCenter() {},
      brickPage(x,z,rows) {
        const key = x+','+z;
        assert.equal(rows.length,0);
        assert.ok(live.delete(key));
        evictions.push(key);
      },
      meshedBrickPage(x,z,rows,designs,faces,cell) {
        const key = x+','+z;
        assert.equal(rows.length, x === 0 ? 0 : 11);
        assert.equal(designs.length,0);
        assert.equal(faces.length,16);
        assert.equal(faces[15],2);
        if (cell != null) {
          assert.ok(live.has(key));
          patches.push([key,cell]);
          return;
        }
        uploads.push(key);
        live.add(key);
      },
      landscape(bytes) { sky.push(bytes.length); },
      landscapeOffset(x,z) { offsets.push([x,z]); },
    },
    Worker: class {
      constructor() { worker=this; }
      postMessage(data) {
        assert.ok(!pending);
        pending=structuredClone(data);
      }
    },
  };
  const stream = runInNewContext(source+'\ncreateLandscape({})',scope);
  function reset() { stream.reset(current.seed,new Uint8Array([9]),new Uint8Array([1])); }
  function respond(failedPage) {
    const {generation,sky,skyVersion,pages} = pending;
    pending=null;
    if (pages) {
      assert.ok(pages.length <= 6);
      for (const page of pages) {
        if (page.key === failedPage) page.error = 'Brick page exceeds 4 MiB';
        else {
          const records = page.cx === 0 ? 0 : 1;
          page.bytes = new Uint8Array(16 + records*44 + 16);
          page.bytes[8] = records;
          page.bytes[12] = 1;
          page.bytes[page.bytes.length-1] = 2;
        }
      }
    }
    worker.onmessage({data:{generation,sky,skyVersion,pages,bytes:new Uint8Array(48)}});
    stream.upload();
  }
  function settle() {
    for (let i=0; pending && i<100; i++) respond();
    assert.ok(!pending);
  }
  reset();
  return {stream, reset, respond, settle, patches, current, live, uploads, evictions, offsets, sky, canvas, warnings,
    pending:()=>pending};
}

test('region edits keep the worker pack and retain queued content across a world change', () => {
  const {stream,reset,settle,current,pending} = viewer();
  stream.move(0,0,true);
  assert.deepEqual(pending().init.content,new Uint8Array([9]));
  settle();
  current.edits = [{plot:[0,0],elevation:19}];
  reset();
  stream.move(0,0,true);
  assert.equal(pending().init.content,null);
  settle();
  current.seed++;
  reset();
  current.edits = [];
  reset();
  stream.move(0,0,true);
  assert.deepEqual(pending().init.content,new Uint8Array([9]));
});

test('walking reuses GPU pages, shifts the skyline and evicts old pages', () => {
  const {stream,settle,live,uploads,evictions,offsets,sky,canvas} = viewer();
  stream.move(0,0,true);
  settle();
  assert.equal(canvas.dataset.landscape,4096);
  assert.equal(canvas.dataset.brickReach,384);
  for (const key of ['-8,0','0,-8','8,0','0,8']) assert.ok(live.has(key));
  for (const key of ['-12,0','0,-12','12,0','0,12']) assert.ok(!live.has(key));
  const size=live.size;
  stream.move(1,0,true);
  settle();
  assert.ok(evictions.length < size/4 && uploads.length < size*1.25);
  assert.deepEqual(offsets.at(-1),[-1,0]);
  assert.deepEqual(sky,[48]);
  stream.move(3,0,true);
  settle();
  assert.deepEqual(sky,[48,48]);
  stream.move(3,0,false);
  assert.equal(live.size,0);
  assert.deepEqual(canvas.dataset,{});
});

test('out-of-order responses never populate the wrong world or center', () => {
  const {stream,respond,settle,live,sky,current,reset} = viewer();
  stream.move(0,0,true);
  respond();
  stream.move(-9000,9000,true);
  respond();
  assert.equal(live.size,0);
  current.seed++;
  reset();
  stream.move(-(2**28),2**28-1,true);
  respond();
  assert.deepEqual(sky,[48,0]);
  settle();
  assert.ok(live.size > 0);
  for (const key of live) {
    for (const n of key.split(',').map(Number)) assert.ok(n >= -(2**28) && n < 2**28);
  }
});

test('switching generators on the same seed replaces the skyline and every page', () => {
  const {stream,settle,live,evictions,uploads,current,reset,sky} = viewer();
  stream.move(0,0,true);
  settle();
  const count = live.size;
  assert.ok(count > 0);
  current.generatorVersion = 2;
  reset();
  assert.equal(live.size,0);
  assert.equal(evictions.length,count);
  assert.deepEqual(sky,[48,0]);
  stream.move(0,0,true);
  settle();
  assert.equal(uploads.length,2*count);
  assert.deepEqual(sky,[48,0,48]);
});

test('a structure at a four-page intersection refreshes only the affected pages', () => {
  const {stream,settle,evictions,uploads,current,reset} = viewer();
  stream.move(0,0,true);
  settle();
  uploads.length=0;
  current.buildings=[{plot:[-1,-1],plan:{kind:'house'}}];
  reset();
  stream.move(0,0,true);
  settle();
  const crossed=['-4,-4','-4,0','0,-4','0,0'];
  assert.deepEqual(evictions,[]);
  assert.deepEqual(uploads.sort(),crossed);
});

test('a distant edit refreshes the skyline without a camera move or a gap', () => {
  const {stream,settle,sky,current,reset} = viewer();
  stream.move(0,0,true);
  settle();
  current.buildings=[{plot:[8*8,0],plan:{kind:'house'}}];
  reset();
  stream.move(0,0,true);
  assert.deepEqual(sky,[48]);
  settle();
  assert.deepEqual(sky,[48,48]);
  current.buildings=[];
  reset();
  stream.move(0,0,true);
  settle();
  assert.deepEqual(sky,[48,48,48]);
});

test('one oversized page keeps its terrain while neighboring pages load', () => {
  const {stream,respond,settle,live,warnings,canvas} = viewer();
  stream.move(0,0,true);
  respond(); // terrain
  respond('-4,0');
  settle();
  assert.equal(warnings.length,1);
  assert.ok(!live.has('-4,0') && live.has('-8,0'));
  assert.equal(canvas.dataset.landscape,4096);
  assert.equal(canvas.dataset.brickReach,undefined);
  stream.move(100,0,true);
  settle();
  assert.equal(canvas.dataset.brickReach,384);
});

test('a burst of local trunk removals leaves the entire far bank resident', () => {
  const {stream,reset,settle,current,live,sky,uploads,evictions,patches} = viewer();
  stream.move(-1,-1,true);
  settle();
  const initial = [...live];
  uploads.length=0;
  for (let i=0; i<10; i++) {
    current.removed = [...(current.removed ?? []),{x:-10,z:-16,y:32773+i}];
    reset();
    stream.move(-1,-1,true);
    assert.deepEqual([...live],initial);
    settle();
  }
  assert.deepEqual([uploads,evictions,patches,sky],[[],[],[],[48]]);
  stream.move(2,-1,true);
  settle();
  assert.deepEqual(patches,[['-4,-4',15]]);
});

test('stale work cannot overwrite a newer visible edit or expose the skyline', () => {
  const {stream,reset,settle,respond,current,live,evictions,patches,sky} = viewer();
  stream.move(0,0,true);
  settle();
  for (const y of [32773,32769]) {
    current.removed = [{x:205,z:5,y}];
    reset();
    stream.move(0,0,true);
  }
  respond();
  assert.deepEqual(patches,[]);
  assert.ok(live.has('0,0'));
  settle();
  assert.deepEqual(patches,[['0,0',3]]);
  assert.deepEqual(evictions,[]);
  assert.deepEqual(sky,[48]);
});

test('a corner cut patches the two exposed border chunks and defers the close chunk', () => {
  const {stream,reset,settle,current,evictions,patches,sky} = viewer();
  stream.move(0,0,true);
  settle();
  current.mined = [{chunk:[2,2],section:300,mask:'8'+'0'.repeat(383)}];
  reset();
  stream.move(0,0,true);
  settle();
  assert.deepEqual(patches.sort(),[['0,0',11],['0,0',14]]);
  assert.deepEqual(evictions,[]);
  assert.deepEqual(sky,[48]);
});

test('continuous distant digging lets visible replacements through between skyline jobs', () => {
  const {stream,reset,respond,settle,current,patches,evictions} = viewer();
  stream.move(0,0,true);
  settle();
  for (const word of ['1','3']) {
    current.mined = [{chunk:[3,0],section:300,mask:'00000000'+word+'0000000'+'0'.repeat(368)}];
    reset();
    stream.move(0,0,true);
  }
  respond(); // first skyline
  respond(); // patch latest terrain before the second skyline
  assert.deepEqual(patches,[['0,0',3]]);
  assert.deepEqual(evictions,[]);
  settle();
});

test('mining while the far bank loads preserves its page and repairs only hidden edits', () => {
  const {stream,reset,current,live,respond,settle,uploads,patches} = viewer();
  stream.move(-1,-1,true);
  respond(); // skyline loaded, first six pages in flight
  for (let i=0; i<4; i++) {
    current.removed = [{x:-10,z:-16,y:32773+i}];
    reset();
    stream.move(-1,-1,true);
    respond();
    assert.ok(live.has('-4,-4'));
  }
  settle();
  assert.equal(live.size,20);
  assert.equal(uploads.length,20);
  assert.deepEqual(patches,[]);
  stream.move(2,-1,true);
  settle();
  assert.deepEqual(patches,[['-4,-4',15]]);
});

test('failed cell replacement keeps the old page and reports incomplete coverage until repaired', () => {
  const {stream,reset,current,live,respond,settle,patches,canvas} = viewer();
  stream.move(0,0,true);
  settle();
  current.removed = [{x:205,z:5,y:32773}];
  reset();
  stream.move(0,0,true);
  respond('0,0');
  settle();
  assert.ok(live.has('0,0'));
  assert.equal(canvas.dataset.brickReach,undefined);
  stream.move(0,0,true);
  settle();
  assert.deepEqual(patches,[['0,0',3]]);
  assert.equal(canvas.dataset.brickReach,384);
});
