import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';
import {runInNewContext} from 'node:vm';

const script = name => readFileSync(new URL('../client/'+name+'.mjs',import.meta.url),'utf8');
const source = [script('walk'), script('landscape'), script('chunks'), script('viewer').split('function openWorld(')[0]].join('\n');
const initial = {seed:42, generatorVersion:2, contentChecksum:9, edits:[]};

function viewer() {
  const moves = [], saves = [];
  const worker = {
    reset(seed,content,save) { saves.push(JSON.parse(new TextDecoder().decode(save))); },
    move(...args) { moves.push(args); },
  };
  // Echo the save through the Wasm buffer. Door actions update the plan
  // list directly, without calling init_world and losing the player.
  const memory = new WebAssembly.Memory({initial:1});
  let length;
  const wasm = {
    memory, reserve_input(size) { length = size; return 8; },
    init_world() { return 8; }, output_len() { return length; },
    read_map_colors:()=>reply({biomes:{},water:{}}),
    building_extents:()=>reply(wasm.extents ?? {}),
    toggle_door:()=>reply({id:'house'}), saved_buildings:()=>reply(wasm.plans),
  };
  function reply(value) {
    const bytes = new TextEncoder().encode(JSON.stringify(value));
    new Uint8Array(memory.buffer,8).set(bytes);
    length = bytes.length;
    return 8;
  }
  const document = {getElementById:()=>({addEventListener(){},focus(){}})};
  const state = runInNewContext(source + `
    api = wasm;
    finishes = Array.from({length:8},()=>Array(16).fill(-1));
    player = {};
    pack = new Uint8Array();
    landscape = worker;
    function populate() {
      for (let x=-2; x<=2; x++) for (let z=-2; z<=2; z++) cache.set(x+','+z,{});
      templates.set('tree',{});
      dirty = false;
      return anchor = {cx:0, cz:0, lod:3};
    }
    ({cache, templates, populate, useDoor, anchor:()=>anchor, dirty:()=>dirty,
      load:changes=>loadRegion(changes.seed,changes)})
  `, {wasm, worker, document, online:null, TextEncoder, TextDecoder});
  state.load(initial);
  return {...state, wasm, moves, saves};
}

test('distant snapshots refresh the worker without dropping the close scene', () => {
  const v = viewer(), anchor = v.populate(), chunk = v.cache.get('0,0');
  v.load({...initial, edits:[{plot:[80,0], elevation:12}]});
  v.load(initial);
  assert.equal(v.anchor(),anchor);
  assert.equal(v.cache.size,25);
  assert.equal(v.cache.get('0,0'),chunk);
  assert.equal(v.templates.size,1);
  assert.deepEqual(v.moves,[[0,0,true],[0,0,true]]);
});

test('a moved edit invalidates both footprints and the river across the signed boundary', () => {
  const v = viewer();
  v.load({...initial, edits:[{plot:[-1,4], elevation:8}]});
  v.populate();
  v.load({...initial, edits:[{plot:[12,12], elevation:8}]});
  assert.ok(v.anchor().stale);
  assert.ok(v.dirty());
  assert.equal(v.cache.size,22);
  for (const key of ['-1,0','0,0','1,1']) assert.ok(!v.cache.has(key));
  assert.equal(v.templates.size,1);
});

test('a saved building refreshes its full rotated footprint on placement and removal', () => {
  const v = viewer();
  v.wasm.extents = {sizes:[[52,3]]};
  const building = {id:'hall',template:'long-hall',plot:[-44,2],plan:{direction:1}};
  for (const buildings of [[building], []]) {
    v.populate();
    v.load({...initial, buildings});
    for (const key of ['-2,0','0,0','1,0']) assert.ok(!v.cache.has(key));
    for (const key of ['0,1','2,0']) assert.ok(v.cache.has(key));
  }
});

test('only an overlapping edit refreshes the far side of a surveyed building', () => {
  const v = viewer();
  v.wasm.extents = {surveyed:[[[0,-5],[50,22]]]};
  for (const [plot, hit] of [[[50,0],false],[[49,0],true],[[50,0],true]]) {
    v.populate();
    v.load({...initial, edits:[{plot,elevation:0}]});
    assert.equal(v.cache.has('0,0'), !hit);
    assert.ok(v.cache.has('-2,0'));
  }
});

test('multi-plot scenery keeps distinct parts and masks and invalidates every touched chunk', () => {
  const expand = runInNewContext(script('chunks') + '\nexpandChunk');
  const tiles = [1,2].map(n=>({feature:'arch',multiPlot:true,parts:[[n]],groundMask:String(n)}));
  expand(0,0,tiles);
  assert.deepEqual(tiles.map(t=>[t.parts[0][0],t.groundMask]),[[1,'1'],[2,'2']]);
  const v=viewer();
  v.populate();
  v.load({...initial,edits:[{plot:[-3,-3],template:'arch'}]});
  for(const key of ['-1,-1','0,-1','-1,0','0,0']) assert.ok(!v.cache.has(key));
});

test('editing or restoring a spring source invalidates the bank two plots away', () => {
  const v = viewer();
  for (const edits of [[{plot:[113,-119],elevation:10}],[]]) {
    v.populate();
    for (const key of ['14,-15','14,-16','14,-17']) v.cache.set(key,{});
    v.load({...initial,edits});
    assert.ok(!v.cache.has('14,-15'));
    assert.ok(!v.cache.has('14,-16'));
    assert.ok(v.cache.has('14,-17'));
  }
});

test('offline door changes and plan removal refresh all four chunks of a house', () => {
  const v = viewer();
  for (const open of [true,false,undefined]) {
    const anchor = v.populate();
    v.wasm.plans = open === undefined ? [] : [{id:'house',plot:[-1,-1],plan:{open}}];
    v.useDoor();
    assert.equal(v.anchor(),anchor);
    assert.ok(anchor.stale);
    assert.equal(v.cache.size,21);
    for (const key of ['-1,-1','0,-1','-1,0','0,0']) assert.ok(!v.cache.has(key));
    assert.deepEqual(v.saves.at(-1).buildings,v.wasm.plans);
  }
});

test('changing world generation, road settings or content clears every chunk and template', () => {
  for (const change of [{seed:43}, {generatorVersion:1}, {contentChecksum:10}, {roads:{enabled:true}}]) {
    const v = viewer();
    v.populate();
    v.load({...initial, ...change});
    assert.equal(v.anchor(),null);
    assert.equal(v.cache.size,0);
    assert.equal(v.templates.size,0);
  }
});

test('browser assets and multiplayer content packs decode every byte with or without native Base64', () => {
  const bytes = Uint8Array.from({length:256},(_,i)=>i);
  const encoded = Buffer.from(bytes).toString('base64');
  // Simulate each browser capability without changing the host's built-ins.
  for (const native of [true,false]) {
    class Bytes extends Uint8Array {}
    Bytes.fromBase64 = native ? s=>new Bytes(Buffer.from(s,'base64')) : undefined;
    const parse = runInNewContext(source+'\nparseBytes', {
      document:{getElementById:()=>({addEventListener(){}})},
      Uint8Array:Bytes, TextDecoder, atob:native ? assert.fail : atob,
    });
    assert.deepEqual(new Uint8Array(parse(encoded)),bytes);
    assert.equal(parse('').length,0);
  }
});

test('mining only refreshes chunks sharing changed faces, including across zero', () => {
  const v = viewer();
  const section = {chunk:[-1,0], section:300, mask:'0'.repeat(383)+'1'};
  for (const [mined,keys] of [
    [[section], ['-2,0','-1,0','-1,-1']],
    [[{...section,mask:'0'.repeat(383)+'3'}], ['-1,0','-1,-1']],
    [[], ['-2,0','-1,0','-1,-1']],
  ]) {
    v.populate();
    v.load({...initial, mined});
    assert.equal(v.cache.size,25-keys.length);
    for (const key of keys) assert.ok(!v.cache.has(key));
  }
});

test('one removal touches one plot and terrain changes merge before a draw', () => {
  const v = viewer();
  v.populate();
  const tiles = Array.from({length:64},()=>({}));
  const chunk = {tiles};
  v.cache.set('-1,-1',chunk);
  const removed = [{x:-10,z:-16,y:32773}];
  v.load({...initial,removed});
  assert.equal(chunk.patch,1n<<54n);
  const mined = [{chunk:[-1,-1],section:300,mask:'0'.repeat(368)+'0000000008000000'}];
  v.load({...initial,removed,mined});
  assert.equal(chunk.patch,[19n,26n,27n,28n,35n,54n].reduce((m,i)=>m|(1n<<i),0n));
  assert.equal(v.cache.size,25);
  tiles[54].shore = {};
  v.load(initial);
  assert.equal(v.cache.size,25);
  assert.equal(v.cache.get('-1,-1'),chunk);
});

test('a removed 2×8 shore plate refreshes both facing plots across a chunk seam', () => {
  const v = viewer();
  const removed = [{x:126,y:32744,z:-238,brickId:'0x17300003ACE484E1'}];
  for (const changes of [{...initial,removed},initial]) {
    const tiles = Array.from({length:64},()=>({}));
    tiles[23].shore = {};
    v.cache.set('1,-4',{tiles});
    const neighbour = {tiles:Array.from({length:64},()=>({}))};
    v.cache.set('2,-4',neighbour);
    v.load(changes);
    const owner = v.cache.get('1,-4');
    assert.equal(owner.tiles,tiles);
    assert.ok(owner.patch & (1n<<23n));
    assert.ok(owner.patch & (1n<<31n));
    assert.equal(neighbour.patch,(1n<<16n)|(1n<<24n));
  }
});

test('shore masks include a diagonal support owner and keep adjacent packed chunks resident', () => {
  const v = viewer();
  const tiles = Array.from({length:64},()=>({shore:{}}));
  const owner = {tiles}, neighbour = {tiles};
  v.cache.set('0,0',owner);
  v.cache.set('-1,0',neighbour);
  v.load({...initial,removed:[{x:8,z:8,y:32744,brickId:'0x17300003ACE484E1'}]});
  assert.equal(owner.patch,(1n<<9n)|(1n<<8n)|(1n<<1n)|1n);
  v.load({...initial,removed:[{x:0,z:8,y:32744,brickId:'0x17300003ACE484E1'}]});
  assert.equal(neighbour.patch,undefined);
});
