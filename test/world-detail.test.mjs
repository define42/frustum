import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';
import {runInNewContext} from 'node:vm';
import {encodeBrickId, DOOR, MINIFIGURE, RECTANGULAR, TILE, SLOPE,
  ROUND_BRICK, ARCH_BRICK, INVERTED_SLOPE} from '../src/brick-id.mjs';

const script = name => readFileSync(new URL('../client/'+name+'.mjs',import.meta.url),'utf8');
const source = [script('landscape'), script('chunks'), script('particles'), script('viewer').split('function location(')[0]].join('\n');
const grass = {elevation:18, base:-1, plates:[['grass',0,0]], parts:[], count:5};
const river = {...grass, water:'river', tone:'water', elevation:0, base:-4, basin:{depth:3}};
const brick = {size:[8,1/3,8],color:[.2,.6,.1], material:-1,shape:0};
const designs = {
  grass:brick, water:{...brick,color:[.1,.5,.7]}, sand:{...brick,size:[4,1/3,8]},
  trunk:{...brick,size:[2,4,2]}, foliage:{...brick,shape:5}, tile:{...brick,shape:3},
};
// A 4×2 Full turned to span 2×4, covered by a 2×2 brick and a 2×2 tile.
const wall = '0x1730200000008023';
const stack = {...grass,feature:'building.house',groundMask:'0xc0c0c0c00',parts:[
  ['0x1730000000008021',2,4,1], [wall,2,0,1,'all'], ['0x1730000C00008421',2,4,3],
]};

test('viewer and walking worker share equivalent rectangular meshes only', () => {
  const document = {getElementById:()=>({addEventListener(){}})};
  const view = runInNewContext(source + `
    finishes = Array.from({length:8},()=>Array(16).fill(-1));
    api = {memory:new Uint8Array(72),output_len:()=>72,read_mesh_lod:()=>0};
    let next = 0;
    renderer = {mesh:()=>++next};
    ({design,geometry})
  `, {document,TextDecoder,online:null});
  const worker = runInNewContext(script('chunk-worker')+'\nmeshes = []; geometry', {self:{},TextDecoder});
  for (const shapeType of [RECTANGULAR,TILE,SLOPE]) {
    const piece = (w,d,direction) => encodeBrickId(w,d,'full',0,{shapeType,direction});
    const original = piece(1,2,1);
    const turned = view.design(original);
    assert.equal(turned.id,original);
    for (const geometry of [view.geometry,worker]) {
      const straight = geometry(view.design(piece(2,1,0)));
      assert.equal(geometry(turned) === straight,shapeType !== SLOPE);
      assert.notEqual(geometry(view.design(piece(1,2,0))),straight);
      assert.notEqual(geometry(turned,1),geometry(turned,0));
    }
  }
});

test('door meshes share body paints and finishes but keep the selected design and trim', () => {
  const document = {getElementById:()=>({addEventListener(){}})};
  const view = runInNewContext(source + `
    finishes = Array.from({length:8},()=>Array(16).fill(-1));
    api = {memory:new Uint8Array(76),output_len:()=>76,read_painted_mesh:()=>0};
    let next = 0;
    renderer = {painted_mesh:data=>data.length === 19 ? ++next : 0};
    ({design,geometry})
  `, {document,TextDecoder,online:null});
  const door = (options = {}, paint = 0x287da1) =>
    view.design(encodeBrickId(4,1,'full',paint,{shapeType:DOOR, doorDesign:4, handleColor:31, ...options}));
  const leaf = door();
  assert.deepEqual([...leaf.size],[4,20/3,1]);
  const turned = door({direction:1});
  assert.deepEqual([...turned.size],[1,20/3,4]);
  for (const level of [0,1,2]) {
    const mesh = view.geometry(leaf,level);
    assert.ok(mesh);
    assert.equal(view.geometry({id:door({metalness:1},0xff0000).id},level),mesh);
    assert.notEqual(view.geometry(door({handleColor:0}),level),mesh);
    assert.notEqual(view.geometry(door({doorDesign:1}),level),mesh);
    assert.notEqual(view.geometry(turned,level),mesh);
  }
});

test('static figures keep hair and posture in the mesh cache and share across shirt colours', () => {
  const document = {getElementById:()=>({addEventListener(){}})};
  const view = runInNewContext(source + `
    finishes = Array.from({length:8},()=>Array(16).fill(-1));
    api = {memory:new Uint8Array(76),output_len:()=>76,read_figure_lod:()=>0};
    let next = 0;
    renderer = {staticFigureMesh:data=>data.length === 19 ? ++next : 0};
    ({design,geometry})
  `, {document,TextDecoder,online:null});
  const figure = (changes = {}, options = {}, shirt = 0xff0000) =>
    view.design(encodeBrickId(2,1,'full',shirt,{shapeType:MINIFIGURE, direction:1, ...options,
      figure:{pose:'sitting',hairStyle:'bun',hairColor:0x68a33a,...changes}}));
  const base = figure();
  assert.deepEqual([...base.size],[1,4/3,2]);
  const blue = figure({},{metalness:1, emission:5},0x0000ff);
  assert.notDeepEqual(base.color,blue.color);
  for (const level of [0,1,2]) {
    const mesh = view.geometry(base,level);
    assert.ok(mesh);
    // Both worker preload and distant pages only send the ID.
    assert.equal(view.geometry({id:blue.id},level),mesh);
    assert.notEqual(view.geometry(figure({hairColor:0xffffff}),level),mesh);
    assert.notEqual(view.geometry(figure({hairStyle:'bob'}),level),mesh);
    assert.notEqual(view.geometry(figure({pose:'standing'}),level),mesh);
    assert.notEqual(view.geometry(figure({},{direction:0}),level),mesh);
    if (level) assert.notEqual(view.geometry(base,level-1),mesh);
  }
});

// Keep the viewer's detail selection and record packing. Track geometry
// uploads separately from updates to the active detail flags.
function viewer(plot = () => grass) {
  const reads = [], uploads = [], moves = [], windows = [], details = [];
  const pages = {move(...args) { moves.push(args); }};
  const gpu = {
    sceneChunk(x,z,rows,walking,selectors,levels) {
      assert.equal(selectors.constructor.name,'Uint32Array');
      assert.equal(selectors.length,walking ? rows.length/11 : 0);
      assert.equal(levels.length,64);
      for (let i=0; i<rows.length; i+=11) {
        // The outward +X and +Z face meshes can lie on the far edge.
        assert.ok(rows[i+1] >= 0 && (rows[i+1] < 64 || rows[i+1] === 64 && rows[i] === 2));
        assert.ok(rows[i+3] >= 0 && (rows[i+3] < 64 || rows[i+3] === 64 && rows[i] === 6));
      }
      uploads.push(x+','+z);
    },
    sceneDetail(x,z,levels) {
      assert.equal(levels.length,64);
      details.push(x+','+z);
    },
    sceneWindow(...args) { windows.push(args); },
  };
  function generate(x,z,overview) {
    reads.push(x+','+z);
    return {x,z,overview,tiles:Array.from({length:64},(_,i)=>plot(x,z,i))};
  }
  const document = {getElementById:()=>({addEventListener(){}})};
  const state = runInNewContext(source + `
    api = {coast_base:()=>-55,sea_level:()=>32748};
    renderer = gpu;
    landscape = pages;
    sceneChunk = generate;
    finishes = Array.from({length:8},()=>Array(16).fill(-1));
    const decode = design;
    design = id => fixtures[id] ?? decode(id);
    geometry = (info,level=0,hidden) => info.meshId < 0n ? Number(-info.meshId) : hidden ? 999 : 17 + 3*info.shape + level;
    ({cache, windowAxis, stream, expandChunk, updateDetail, chunkRecords, updateFlow, inWater, poolAt, cameraWater, anchor:()=>anchor})
  `, {document, TextDecoder, performance, gpu, pages, generate, fixtures:designs, online:null});
  function walk(x,z) {
    const cx = state.windowAxis(x,state.anchor()?.cx);
    const cz = state.windowAxis(z,state.anchor()?.cz);
    state.stream(cx,cz,2,3,[x-cx*64,10,z-cz*64]);
  }
  return {...state, walk, moves, windows, uploads, reads, details};
}

test('a short walk across both signed axes and back keeps the walking window', () => {
  const v = viewer();
  v.walk(2.8,-5);
  const origin = v.cache.get('0,0');
  assert.equal(v.uploads.length,25);
  assert.equal(v.windows.length,1);
  v.uploads.length = v.windows.length = v.details.length = 0;
  for (let i=1; i<=32; i++) {
    const t = 1-Math.abs(16-i)/16;
    v.walk(2.8-3.1*t,-5+16*t);
  }
  assert.ok(v.details.length);
  assert.equal(v.uploads.length,0);
  assert.equal(v.windows.length,0);
  assert.deepEqual(v.moves,[[0,-1,true]]);
  assert.equal(v.reads.length,25);
  assert.equal(v.cache.get('0,0'),origin);
  assert.equal(v.anchor().bricks,25*64*grass.count);
  assert.equal(v.windowAxis(-16,0),0);
  assert.equal(v.windowAxis(-16.1,0),-1);
  assert.equal(v.windowAxis(15.9,-1),-1);
  assert.equal(v.windowAxis(16,-1),0);
});

test('a local edit inside the margin refills only the missing chunk', () => {
  const v = viewer();
  v.walk(2,-5);
  v.walk(-.3,11);
  v.reads.length = v.uploads.length = 0;
  v.cache.delete('-1,0');
  v.anchor().stale = true;
  v.walk(-.3,11);
  assert.deepEqual(v.reads,['-1,0']);
  assert.deepEqual(v.uploads,v.reads);
  assert.deepEqual(v.moves.at(-1),[0,-1,true]);
});

test('rebasing the same world eye uploads only the entering row or diagonal', () => {
  const v = viewer();
  // Hold the eye at (-7.8, 10.65, 64) while moving the origin.
  for (const [cx,cz,count] of [[-1,0,25],[-1,1,5],[0,0,9]]) {
    v.reads.length = v.uploads.length = 0;
    v.stream(cx,cz,2,3,[-7.8-cx*64,10.65,64-cz*64]);
    assert.equal(v.cache.size,25);
    assert.equal(v.reads.length,count);
    assert.deepEqual(v.uploads,v.reads);
    assert.deepEqual(v.windows.at(-1),[cx,cz,2,3]);
  }
  v.stream(0,0,2,3,[-7.8,10.65,64]);
  assert.equal(v.windows.length,3);
  assert.equal(v.uploads.length,9);
});

test('a rebased river reloads its spring only when the bank enters or leaves the window', () => {
  const spring = {...river,basin:{depth:3,spring:[1,8,0]}};
  const v = viewer((x,z,i)=>x === 2 && z === 0 && i === 7 ? spring : grass);
  for (const cx of [0,1,0]) {
    v.reads.length = v.uploads.length = 0;
    v.stream(cx,0,2,3,[64-cx*64,10,4]);
    const retained = v.uploads.filter(key=>!v.reads.includes(key));
    assert.deepEqual(retained,v.windows.length === 1 ? [] : ['2,0']);
    const rows = v.chunkRecords(v.cache.get('2,0'));
    assert.equal(rows.some((n,i)=>i%11 === 10 && n === 7),cx === 1);
  }
});

test('moving the eye within one window changes detail without replacing geometry', () => {
  const v = viewer();
  v.walk(39,4);
  // The first plot in (2,0) is centered at (132,4), 93 studs away.
  const chunk = v.cache.get('2,0');
  assert.equal(v.chunkRecords(chunk)[11],0);
  v.uploads.length = v.details.length = 0;
  v.walk(55,4);
  assert.equal(v.chunkRecords(chunk)[11],17);
  assert.ok(v.details.includes('2,0'));
  assert.ok(!v.details.includes('0,0'));
  assert.equal(v.uploads.length,0);
  assert.equal(v.windows.length,1);
  assert.equal(v.reads.length,25);
  assert.equal(v.moves.length,1);
});

test('viewer and worker cache distinct partial masks without losing high or low bits', () => {
  const calls = [];
  const document = {getElementById:()=>({addEventListener(){}})};
  const view = runInNewContext(source + `
    finishes = Array.from({length:8},()=>Array(16).fill(-1));
    api = {memory:new Uint8Array(72),output_len:()=>72,read_mesh_lod:()=>0,
      read_masked_mesh:(id,bits)=>{calls.push([id,bits]);return 0}};
    let next = 0;
    renderer = {mesh:()=>++next};
    ({design,geometry})
  `, {calls,document,TextDecoder,online:null});
  const worker = runInNewContext(script('chunk-worker')+'\nmeshes = []; ({geometry,meshes})', {self:{},TextDecoder});
  const id = encodeBrickId(8,8,'full',0x4488ee);
  const piece = view.design(id);
  const masks = ['0x8000000000000001','0x8000000000000000','0x1'];
  for (const geometry of [view.geometry,worker.geometry]) {
    const ids = new Set([geometry(piece),geometry(piece,1)]);
    for (const hidden of masks) {
      const first = geometry(piece,0,hidden);
      assert.equal(first,geometry(piece,0,hidden));
      ids.add(first);
    }
    assert.equal(ids.size,5);
  }
  assert.deepEqual(calls.map(([brick,bits])=>[brick,bits]),masks.map(h=>[id,BigInt(h)]));
  assert.deepEqual(Array.from(worker.meshes.slice(2),r=>Array.from(r)),masks.map(h=>[id,0,h]));
  const repaint = view.design(encodeBrickId(8,8,'full',0xffffff));
  assert.equal(view.geometry(piece,0,masks[0]),view.geometry(repaint,0,masks[0]));
});

test('near meshes preserve partial decks and fully covered curves at full resolution', () => {
  const v = viewer();
  const id = type=>encodeBrickId(4,4,'full',0x4488ee,{shapeType:type});
  function lowerMesh(type,mask,eye=4) {
    const chunk = v.expandChunk(0,0,[{...grass,parts:[[id(type),0,0,0,mask]]}]);
    v.updateDetail(chunk,0,0,2,3,[eye,10,4]);
    return v.chunkRecords(chunk).at(-11);
  }
  for (const shape of [RECTANGULAR,SLOPE,INVERTED_SLOPE,ROUND_BRICK,ARCH_BRICK]) {
    assert.equal(lowerMesh(shape,undefined),17+3*shape);
    assert.equal(lowerMesh(shape,'0x2000000'),999);
    assert.equal(lowerMesh(shape,'all'),shape < ROUND_BRICK ? 18+3*shape : 999);
    assert.notEqual(lowerMesh(shape,'0x2000000',-100),999);
  }
});

test('the terrain cap and shoreline use partial masks only for near meshes', () => {
  const v = viewer();
  const partial = {...grass,groundMask:'0x8000000000000001'};
  const shore = {...grass,shore:{kind:'lake',water:0x4267a4,heights:Array(16).fill(1)},
    layers:[['grass',0,-4,0,false],['sand',0,-3,0,true,'0x303']]};
  for (const tile of [partial,shore]) {
    const draw = level=>v.chunkRecords({tiles:[tile],levels:[level]});
    assert.equal(draw(39).at(-11),999);
    assert.notEqual(draw(38).at(-11),999);
  }
  assert.equal(v.chunkRecords({tiles:[{...grass,groundMask:'all'}],levels:[7]}).at(-11),0);
});

test('only solid rectangular wall meshes declare a body below the studs', () => {
  const v = viewer();
  for (const [piece, expected] of [
    [wall, 4], ['0x1730200000008423', 1], ['0x1730202800008023', 0],
    [encodeBrickId(4,2,'full',0xb9e8ff,{shapeType:RECTANGULAR,transmission:4}), 0],
  ]) {
    const chunk = v.expandChunk(0,0,[{...stack,parts:[[piece,2,0,1]]}]);
    v.updateDetail(chunk,0,0,2,3,[4,10,4]);
    const selectors = [], rows = v.chunkRecords(chunk,selectors);
    const i = selectors.findIndex((_,i)=>rows[11*i]>0 && rows[11*i+2]===6);
    assert.ok(i >= 0);
    assert.equal(selectors[i]>>>24,expected);
    assert.equal((selectors[i]>>>8)&255,1);
  }
});

test('glass keeps sill studs visible and uses one transparent box at every detail level', () => {
  const v = viewer();
  for (const shapeType of [RECTANGULAR,TILE]) {
    const pane = encodeBrickId(4,2,'full',0xb9e8ff,{shapeType,direction:1,transmission:7,roughness:5});
    const parts = [[wall,2,0,1],[pane,2,4,1],[pane,2,8,1],[pane,2,12,1]];
    const chunk = v.expandChunk(0,0,[{...stack,parts}]);
    for (const eye of [4,200]) {
      v.updateDetail(chunk,0,0,2,3,[eye,10,4]);
      for (const selectors of [undefined,[]]) {
        const rows = v.chunkRecords(chunk,selectors);
        const glass = Array.from(rows).filter((value,i)=>i%11 === 10 && value <= -128);
        assert.equal(glass.length,1);
        const box = rows.slice(-11);
        assert.equal(box[0],0);
        assert.deepEqual([box[1],box[3],box[4],box[6]],[2,1,2,4]);
        assert.equal(box[5],4);
        assert.equal(box[10],-128 - (5 | 3<<4 | 7<<11 | 7<<14));
        if (selectors) assert.equal(selectors.at(-1),0);
      }
    }
    assert.equal(v.chunkRecords({tiles:[{...grass,parts}],levels:[7]}).at(-22),17);
  }
});

test('all ID finishes survive chunk packing', () => {
  const v = viewer();
  const rows = (options,shapeType=SLOPE) => {
    const id = encodeBrickId(2,4,'full',0x4488ee,{...options,shapeType});
    const parts = [[wall,2,0,1],[id,2,4,1]];
    const tile = {...grass,parts};
    const records = v.chunkRecords({tiles:[tile],levels:[7]});
    if (options.opacity === 0) {
      assert.equal(records.at(-11),17); // Sill only
      return null;
    }
    return records.slice(-11);
  };
  for (const [field,count] of Object.entries({roughness:16,iorCode:8,metalness:2,emission:8,transmission:8,opacity:8})) {
    const codes = Array.from({length:count},(_,i)=>rows({transmission:4,[field]:i})?.[10]);
    assert.equal(new Set(codes).size,count,field);
  }
  for (let shape=0; shape<=10; shape++) {
    const part = rows({roughness:11,iorCode:4,metalness:1,emission:5,transmission:2,opacity:3},shape);
    assert.equal(part[0],17+3*shape); // authored mesh, including arches and slopes
    assert.equal(part[10],-128-0xd5cb); // same vector as rust/id.rs
  }
  assert.equal(rows({metalness:1})[10],-128-(8 | 3<<4 | 1<<7 | 7<<14));
  assert.equal(rows({emission:7})[10],-128-(8 | 3<<4 | 7<<8 | 7<<14));
  assert.equal(rows({})[10],-1); // ordinary opaque plastic takes the lookup path
});

test('special ground uses the ID on both support and cap and keeps its picking bounds', () => {
  const v = viewer();
  const terrain = options => ({...grass,plates:[[encodeBrickId(8,8,'quad',0x4488ee,options),0,0]]});
  const finish = -128 - (8 | 3<<4 | 4<<8 | 7<<14);
  for (const levels of [[0],[1],[7]]) {
    const records = v.chunkRecords({tiles:[terrain({emission:4})],levels});
    assert.deepEqual(Array.from(records).filter((_,i)=>i%11 === 10),
      [8,finish,levels[0]&1 ? finish : finish-(1<<17)]);
    const hidden = v.chunkRecords({tiles:[terrain({opacity:0})],levels});
    assert.equal(hidden.length,11);
    assert.equal(hidden[10],8);
  }
});

test('flow-only updates repack changed plots while the camera stands still', () => {
  const v = viewer();
  v.walk(2,2);
  const owner = v.cache.get('-1,0');
  const records = owner.packed.records;
  const flow = [[-6,32766,2,32772],[-6,32775,2,32778]];
  v.reads.length = v.uploads.length = 0;
  v.updateFlow(flow);
  assert.equal(owner.repack,1n<<7n);
  assert.equal(v.inWater([-5,7,3]),true);
  assert.equal(v.inWater([-5,8,3]),false);
  assert.equal(v.inWater([-5,9,3]),true);
  assert.equal(v.inWater([-4,7,3]),false);
  v.walk(2,2);
  assert.ok(owner.packed.records.length > records.length);
  v.updateFlow(flow);
  v.walk(2,2);
  assert.deepEqual(v.uploads,['-1,0']);
  v.updateFlow([]);
  v.walk(2,2);
  assert.deepEqual(v.uploads,['-1,0','-1,0']);
  assert.deepEqual(owner.packed.records,records);
  assert.deepEqual(v.reads,[]);
  assert.deepEqual(v.moves,[[0,0,true]]);
});

function plotRows(v,key,index) {
  const {records,starts} = v.cache.get(key).packed;
  return Array.from({length:starts[index+1]-starts[index]},(_,i)=>{
    const offset = (starts[index]+i)*11;
    return Array.from(records.slice(offset,offset+11));
  });
}

test('newly flooded patches of mixed shore share the lake sheet at (73, 0, -35)', () => {
  // Seed 201. Two originally dry 2×2 samples on a lake plot lose their
  // sand course. Their neighbours retain the original water and terrain.
  const heights = [-2,-2,-2,-2,-2,-1,1,2,2,3,4,4,4,4,4,4];
  const shore = {...river,water:'lake',basin:{depth:2},
    shore:{kind:'lake',water:3247822,heights},layers:[['grass',0,-4,0,false]],
    shoreSolids:heights.map((h,i)=>[i,0,32748+([6,7].includes(i)?-3:h)])};
  const cut = {...grass,elevation:-4,plates:[[encodeBrickId(8,8,'full',0x448822),0,0]],
    column:{top:32744,cavities:[{bottom:32732,top:32736}]},
    faces:[32732,32744].map(y=>({min:[0,y,0],max:[8,y,8],normal:[0,1,0],ignoreSeaTint:true}))};
  const v = viewer((x,z,i)=>x===1 && z===-1 && i===24 ? shore :
    x===1 && z===-1 && i===25 ? cut : grass);
  const waves = i => plotRows(v,'1,-1',i).filter(r=>r[10]===5);
  v.walk(73,-35);
  const original = waves(24);
  assert.equal(original.length,6);
  v.updateFlow([[68,32745,-38,32748],[70,32745,-38,32748],[72,32744,-38,32748]]);
  v.walk(73,-35);
  const sheets = [...waves(24),...waves(25)];
  assert.equal(sheets.length,9);
  assert.equal(new Set(sheets.map(r=>[r[1],r[3]].join())).size,9);
  for (const r of sheets) {
    assert.deepEqual(r.slice(7),original[0].slice(7));
    assert.equal(r[2]+r[5],0);
  }
  assert.deepEqual(sheets.filter(r=>r[3]===26).map(r=>[r[1],Math.round(r[5]*3)]),
    [[0,2],[2,1],[4,3],[6,3],[8,4]]);
  for (const y of [-.5,.1]) assert.equal(v.cameraWater(cut,73,y,-37)[0],0);
  assert.equal(v.cameraWater(cut,73,-2,-37)[0],1);
  const deckDry = () => plotRows(v,'1,-1',25)
    .filter(r=>r[0]===20).map(r=>r[10] <= -128 && !!((-128-r[10]) & (1<<19)));
  assert.deepEqual(deckDry(),[true,true]);
  const fullPlot = Array.from({length:16},(_,i)=>[72+(i%4)*2,32744,-40+(i>>2)*2,32748]);
  v.updateFlow([[68,32745,-38,32748],[70,32745,-38,32748],...fullPlot]);
  v.walk(73,-35);
  assert.equal(waves(25).length,16);
  assert.deepEqual(deckDry(),[true,false]); // The cave floor remains dry.
  v.updateFlow([]);
  v.walk(73,-35);
  assert.deepEqual(waves(24),original);
  assert.deepEqual(waves(25),[]);
  assert.deepEqual(deckDry(),[true,true]);
});

test('only connected sea-level flow carries river waves across chunk borders', () => {
  const cut = {...grass,elevation:-8,column:{top:32740},faces:[]};
  const v = viewer((x,z,i)=>x===-1 && z===0 && i===7 ? river : cut);
  const flow = [[0,32740,2,32748],[2,32740,2,32748],[4,32740,2,32744],[6,32740,2,32748]];
  v.updateFlow(flow);
  v.walk(2,2);
  const sheets = () => plotRows(v,'0,0',0).filter(r=>r[10]===6);
  assert.deepEqual(sheets().map(r=>r[1]),[0,2]);
  assert.equal(v.cameraWater(cut,3,-.4,3)[0],0);
  assert.equal(v.cameraWater(cut,5,-2,3)[0],2); // Lower pool.
  assert.equal(v.cameraWater(cut,7,-.4,3)[0],2); // Isolated pool.
  v.updateFlow(flow.slice(1));
  v.walk(2,2);
  assert.deepEqual(sheets(),[]);
  assert.equal(v.cameraWater(cut,3,-.4,3)[0],2);
});

test('a water front clips against a pool and a ledge across a signed chunk boundary', () => {
  const flowFaces = runInNewContext(script('chunks')+'\nflowFaces');
  const faces = [];
  const flow = {
    cells:new Map([['-2,2',[{bottom:32734,top:32745}]],['0,2',[{bottom:32738,top:32739}]]]),
    tile:x=>x < 0 ? {column:{top:32734}} :
      {column:{top:32741,cavities:[{bottom:32736,top:32740}],water:[{bottom:32742,top:32747}]}},
  };
  const draw = flowFaces(flow,32748,(...face)=>faces.push(face));
  draw(-2,2);
  assert.deepEqual(faces.filter(f=>f[0]===1),[
    [1,0,32736,2,0,2,2], [1,0,32739,2,0,1,2], [1,0,32741,2,0,1,2],
  ]);
  assert.equal(faces.filter(f=>f[0]===2).length,0);
  faces.length = 0;
  draw(0,2);
  assert.deepEqual(faces.filter(f=>f[0]===0),[[0,0,32745,2,0,2,2]]);
});

test('a natural river beside a dry cut keeps its exposed side and one wave sheet', () => {
  const v = viewer();
  const faces = [
    {min:[0,32748,0],max:[8,32748,8],normal:[0,1,0],water:true},
    {min:[8,32745,0],max:[8,32748,8],normal:[1,0,0],water:true},
    {min:[8,32148,0],max:[8,32745,8],normal:[1,0,0],water:false,ignoreSeaTint:true},
  ];
  const tile = {...river,faces,plates:[[encodeBrickId(8,8,'quad',0x4488ee),0,0]]};
  const rows = v.chunkRecords({tiles:[tile],levels:[7]},[]);
  assert.equal(rows.length,44);
  assert.equal(rows[10],6); // natural river
  assert.equal(rows[21],9); // solid bounds
  assert.equal(rows[24],-1);
  assert.equal(rows[27],1);
  assert.ok(rows[32] < -128); // transparent side
  assert.equal(rows[35],-200);
  assert.equal(rows[38],199);
  assert.ok(rows[43] < -(1<<19)); // rock below the bed
  const lowered = {...tile,column:{top:32742,water:[{bottom:32745,top:32748}]}};
  const mined = v.chunkRecords({tiles:[lowered],levels:[7]},[]);
  assert.equal(mined.length,rows.length);
  assert.equal(mined[10],6);
  v.updateFlow([[0,32742,0,32745]]);
  for (const y of [-1.5,-.5]) {
    const pool = v.poolAt(lowered,1,y,1);
    assert.deepEqual([pool.bottom,pool.top],[32742,32748]);
  }
  assert.equal(v.poolAt(lowered,3,-1.5,1),undefined);
});

test('only opaque rock spans block water and the cave stays open', () => {
  const v = viewer();
  for (const [options,code] of [[{},9],[{opacity:0},8],[{transmission:4},8]]) {
    const column = {top:32766,cavities:[{bottom:32742,top:32760}]};
    const plates = [[encodeBrickId(8,8,'quad',0x4488ee,options),0,0]];
    const records = v.chunkRecords({tiles:[{...grass,plates,column,faces:[]}],levels:[7]},[]);
    assert.equal(records.length,22);
    assert.deepEqual([records[10],records[21]],[code,code]);
    assert.equal(records[2]+records[5],-2);
    assert.equal(records[13],4);
    assert.equal(records[13]+records[16],6);
  }
});

test('shared templates retain both masks and a replaced building receives the new coverage', () => {
  const v = viewer();
  const feature = 'wall-template';
  const original = {...stack,feature};
  const chunk = v.expandChunk(0,0,[original,{...grass,feature}]);
  const next = v.expandChunk(1,0,[{...grass,feature}]);
  for (const tile of [chunk.tiles[1],next.tiles[0]]) {
    assert.equal(tile.parts,original.parts);
    assert.equal(tile.groundMask,original.groundMask);
  }
  const edited = {...stack,parts:[[wall,2,0,1,'0x303'],stack.parts[0]]};
  const building = v.expandChunk(0,0,[stack,edited]);
  v.updateDetail(building,0,0,2,3,[4,10,4]);
  const records = v.chunkRecords(building);
  assert.deepEqual(Array.from(records).filter((_,i)=>i%11===0 && records[i+2]===6),[18,999]);
});

test('distant foliage keeps its authored paint even when a merged branch is larger', () => {
  const v = viewer();
  const tree = {...grass, feature:'tall-tree', parts:[['foliage',0,12,0]],
    tiers:[{min:[0,12,0],max:[8,16,8],color:0xffffff}]};
  const chunk = v.expandChunk(0,0,[tree,{...grass,feature:tree.feature}]);
  assert.equal(chunk.tiles[0].distant,chunk.tiles[1].distant);
  v.updateDetail(chunk,0,0,2,3,[230,10,4]);
  const records = v.chunkRecords(chunk);
  assert.deepEqual(Array.from(records.slice(11,22)),[0,0,10,0,8,Math.fround(4/3),8,1,1,1,0]);
});

test('walking packs the same wall depth for both terrain supports and leaves the cap alone', () => {
  const v = viewer();
  for (const wall of [6, 12, undefined]) {
    const selectors = [];
    const wallBase = wall && grass.elevation-wall;
    const chunk = {tiles:[{...grass,wallBase}],levels:[0]};
    const records = v.chunkRecords(chunk,selectors);
    assert.deepEqual(selectors.map(s=>s>>>24),[wall ?? 0,wall ?? 0,1,0]);
    assert.equal(records[5],Math.fround(73/3));
    assert.equal(records[16],records[5]);
    assert.deepEqual(v.chunkRecords(chunk),v.chunkRecords({tiles:[grass],levels:[0]}));
  }
});

test('a mixed riverbank clips the coarse cells and detailed skirt at the same height', () => {
  const v = viewer();
  const tile = {...grass,wallBase:-10,base:-5,plates:[['sand',0,0],['sand',4,0]],
    shore:{kind:'river',water:0x4267a4,heights:Array.from({length:16},(_,i)=>i%4<2 ? 3 : -4)},
    layers:[['grass',0,-6,0,false],['sand',0,-5,0,true]]};
  const selectors = [];
  const chunk = {tiles:[tile],levels:[39]};
  const records = v.chunkRecords(chunk,selectors);
  const depths = selectors.map(s=>s>>>24);
  // Eight water cells, two sampled columns, one skirt and the physical foundation.
  assert.deepEqual(depths.slice(0,12),[0,0,0,0,0,0,0,0,13,6,4,0]);
  assert.equal(records[8*11+2],Math.fround(-55/3));
  assert.equal(records[10*11+2],Math.fround(-55/3));
  const pool = [];
  v.chunkRecords({tiles:[{...river,wallBase:-11}],levels:[1]},pool);
  assert.deepEqual(pool.slice(0,3).map(s=>s>>>24),[0,8,8]);
});

test('dense and sparse chunks transfer exactly their packed 11-float rows', () => {
  const v = viewer();
  const color = brick.color;
  const base = [0,0,-55/3,0,8,73/3,8,...color,1];
  const parts = Array.from({length:64},(_,i)=>['trunk',2,i*12,3,i===63 ? undefined : 'all']);
  const building = {...stack,parts,groundMask:'all'};
  const chunk = {tiles:[building], levels:[0]};
  const walking = [...base, -19,0,-55/3,0,8,73/3,8,...color,-1,
    0,0,17/3,0,8,1/3,8,...color,-1];
  const explorer = [...base];
  for (let i=0; i<parts.length; i++) {
    const body = [0,2,6+i*4,3,2,4,2,...color,-1];
    walking.push(i === parts.length-1 ? 17 : 18,2,6+i*4,3,1,1,1,...color,-1,...body);
    explorer.push(...body);
  }
  function check(records, expected) {
    assert.equal(records.constructor.name,'Float32Array');
    assert.equal(records.length,expected.length);
    // The worker transfers records.buffer. A shortened view would still
    // send every spare byte of the larger allocation.
    const bytes = structuredClone(records.buffer,{transfer:[records.buffer]});
    assert.deepEqual(new Uint8Array(bytes),new Uint8Array(new Float32Array(expected).buffer));
  }
  const selectors = [];
  check(v.chunkRecords(chunk,selectors),walking);
  assert.equal(selectors.length,walking.length/11);
  check(v.chunkRecords(chunk),explorer);
  chunk.tiles = [grass];
  check(v.chunkRecords(chunk),base);
  check(v.chunkRecords({tiles:[],levels:[]},[]),[]);
});

test('preloaded walking variants select the same terrain, trees and buildings at every distance', () => {
  const v = viewer();
  const tree = {...grass, feature:'tall-tree', parts:[['trunk',3,0,3],['foliage',0,12,0,'all'],['tile',0,13,0]],
    tiers:[{min:[1,12,1],max:[7,27,7],color:0x7cbc59}]};
  const paving = {...grass,feature:'paving.road',groundMask:'all',parts:[['tile',0,0,0]]};
  const shore = {...river, shore:{kind:'river', water:0x4267a4,
    heights:Array.from({length:16},(_,i)=>i%4<2 ? -2 : 2)},
    plates:[['sand',0,0],['sand',4,0]],
    layers:[['grass',0,-4,0,false],['sand',0,-3,0,true],['sand',4,-3,0,false],['sand',4,1,0,true]]};
  const row = [grass,tree,shore,paving,river,shore,tree,stack];
  const chunk = v.expandChunk(0,0,Array.from({length:64},(_,i)=>row[i%8]));
  const look = x => v.updateDetail(chunk,0,0,2,3,[x,10,4]);
  look(4);
  const selectors = [], records = v.chunkRecords(chunk,selectors);
  assert.equal(records.length,selectors.length*11);
  for (const x of [4,-45,-85,-115,-150,-183,-230,-125,4]) {
    look(x);
    const selected = [];
    for (const [i,selector] of selectors.entries()) {
      const flags = chunk.levels[selector & 255];
      const required = (selector >>> 8) & 255, excluded = (selector >>> 16) & 255;
      if ((flags & required) === required && !(flags & excluded)) {
        selected.push(...records.subarray(i*11,i*11+11));
      }
    }
    // Material 8 contributes picking bounds only. Walking gets those
    // bounds from the distant column already present in the buffer.
    const rows = v.chunkRecords(chunk), visible = [];
    for (let i=0; i<rows.length; i+=11) {
      if (rows[i+10] !== 8) visible.push(...rows.subarray(i,i+11));
    }
    assert.deepEqual(selected,visible,'eye X = '+x);
  }
});

test('entering Walk upgrades Explorer chunks once and retains their support data', () => {
  const v = viewer();
  v.stream(0,0,2,1,[4,10,4]);
  assert.equal(v.cache.get('0,0').overview,true);
  v.reads.length = 0;
  v.walk(4,4);
  assert.equal(v.reads.length,25);
  assert.equal(v.cache.get('0,0').overview,false);
  v.stream(0,0,2,1,[4,10,4]);
  v.walk(4,4);
  assert.equal(v.reads.length,25);
});

test('switching between explorer and walking replaces the selected and resident geometry', () => {
  const v = viewer();
  for (const lod of [3,1,3]) {
    v.uploads.length = 0;
    v.stream(0,0,2,lod,[4,10,4]);
    assert.equal(v.uploads.length,25);
    assert.equal(v.reads.length,25);
    assert.deepEqual(v.windows.at(-1),[0,0,2,lod]);
  }
});

test('the actual eye controls terrain detail without toggling near the threshold', () => {
  const v = viewer();
  const chunk = {x:1,z:0,tiles:[grass]};
  // The plot center is (68,4). The full mesh has index 17, shader studs
  // use the unit cube with material 3. Oscillate around the 84-stud cutoff.
  function check(distance,changed,exact) {
    assert.equal(v.updateDetail(chunk,0,0,2,3,[68-distance,10,4]),changed);
    const rows = v.chunkRecords(chunk);
    assert.equal(rows.length,22);
    assert.equal(rows[11],exact ? 17 : 0);
    assert.equal(rows[21],exact ? -1 : 3);
  }
  check(89,true,false);
  check(83,false,false);
  check(86,false,false);
  check(79,true,true);
  check(86,false,true);
  check(83,false,true);
  check(89,true,false);
});

test('the walking window clips at the signed plot limits', () => {
  const v = viewer();
  const lo = -(2**28), hi = 2**28-1;
  v.stream(lo,hi,2,3,[0,10,63]);
  assert.equal(v.cache.size,9);
  assert.equal(v.reads.length,9);
  for (const {x,z} of v.cache.values()) {
    assert.ok(x >= lo && x <= lo+2);
    assert.ok(z >= hi-2 && z <= hi);
  }
});

test('mined ground leaves shared tree parts and distant crowns at their mount',()=>{
  const v=viewer();
  const tree={...grass,feature:'tall-tree',parts:[['foliage',0,12,0]],
    tiers:[{min:[0,12,0],max:[8,16,8],color:0xffffff}]};
  const cut={...grass,feature:tree.feature,elevation:6,featureY:18};
  const chunk=v.expandChunk(0,0,[tree,cut]);
  for(const distance of [4,240]){
    v.updateDetail(chunk,0,0,2,3,[distance,10,4]);
    const rows=v.chunkRecords(chunk);
    assert.equal(rows.at(-9),10);
  }
});

test('mining preserves the near deck, masks and aligned wall joints across sea level', () => {
  const v = viewer();
  const plates = [[encodeBrickId(8,8,'full',0x4488ee),0,0]];
  const faces = [
    {min:[0,32766,0],max:[8,32766,8],normal:[0,1,0]},
    {min:[8,32741,0],max:[8,32766,8],normal:[1,0,0],ignoreSeaTint:true},
  ];
  const tile = {...grass,plates,faces};
  const draw = (t,level=7,selectors) => v.chunkRecords({tiles:[t],levels:[level]},selectors);
  const close = draw(tile);
  assert.equal(close.length,33); // bounds, exact deck, one merged wall
  assert.equal(close[11],20); // cached terrain deck
  assert.equal(close[13],6);
  assert.equal(close[21],draw({...tile,faces:null}).at(-1));
  assert.equal(draw({...tile,groundMask:'0x10'})[11],999);
  assert.equal(draw({...tile,groundMask:'all'})[11],999);
  assert.equal(draw({...tile,groundMask:'all',featureY:22})[11],20);
  assert.equal(draw(tile,2)[21],3); // procedural studs at medium distance
  const bits = -128-close[32];
  assert.ok(bits & (1<<20));
  assert.ok(bits & (1<<19));
  const selectors = [];
  draw(tile,7,selectors);
  assert.deepEqual(selectors,[0,1<<8,1<<16,0]); // no solid body on the deck
});

test('patched walking records reuse untouched plots and match a fresh pack', () => {
  const v = viewer();
  const tiles = [grass,stack,grass,stack];
  const chunk = {tiles,levels:[7,7,7,7]};
  v.chunkRecords(chunk,[]);
  for (const tile of [grass,stack]) {
    const expected = {tiles:[grass,tile,grass,stack],levels:chunk.levels};
    const fresh = v.chunkRecords(expected,[]);
    chunk.tiles[1] = tile;
    chunk.repack = 2n;
    chunk.tiles[3] = {get parts() { throw Error('repacked unrelated plot'); }};
    assert.deepEqual(v.chunkRecords(chunk,[]),fresh);
    assert.deepEqual(chunk.packed.selectors,expected.packed.selectors);
    assert.deepEqual(chunk.packed.starts,expected.packed.starts);
  }
});

test('mined walls split only the exposed surface remainder into Quad plates', () => {
  const v = viewer();
  const plates = [[encodeBrickId(8,8,'quad',0x4488ee),0,0]];
  function cap(elevation, bottom=-12, end=elevation) {
    const faces = [{min:[8,32748+bottom,0],max:[8,32748+end,8],normal:[1,0,0]}];
    const records = v.chunkRecords({tiles:[{...grass,elevation,plates,faces}],levels:[7]});
    assert.equal(records.length,22); // bounds and a single merged wall
    const bits = -128-records.at(-1);
    assert.ok(bits & (1<<20));
    return (bits>>21)&3;
  }
  for (const base of [-8,0,16]) {
    for (let n=0; n<4; n++) assert.equal(cap(base+n),n);
  }
  assert.equal(cap(19,17),2);
  assert.equal(cap(19,8,18),2);
  assert.equal(cap(19,8,15),0);
});

test('an excavated bank retains a gap under a plate at every local detail level', () => {
  const v = viewer();
  const tile = {...grass,shore:{kind:'river',water:0x4267a4,heights:Array(16).fill(2)},
    layers:[['grass',0,-1,0,false],['sand',0,1,0,true]],
    shoreSolids:[[0,0,32748],[0,32749,32750]],shoreFloor:-80};
  const chunk = {x:0,z:0,tiles:[tile]};
  for (const lod of [3,0]) {
    v.updateDetail(chunk,0,0,2,lod,[4,5,4]);
    assert.ok(chunk.levels[0] & 32);
    const rows = v.chunkRecords(chunk);
    assert.equal(rows.length,8*11); // two bounds, four walls, covered top and surviving plate
    assert.equal(rows[10],8);
    assert.equal(rows[21],8);
    assert.equal(rows[2]+rows[5],0);
    assert.equal(rows[13],Math.fround(1/3));
    assert.equal(rows[24],Math.fround(-80/3));
    assert.equal(rows[27],Math.fround(80/3));
    assert.ok((-128-rows[32]) & (1<<20));
    assert.equal((-128-rows[32])>>21,0);
  }
});

test('a mined shoreline exposes masked studs, keeps deep cavities open and ends at bedrock', () => {
  const v = viewer();
  const support = encodeBrickId(8,8,'quad',0x415642);
  const tile = {...grass,shore:{kind:'lake',water:0x4267a4,heights:Array(16).fill(1)},
    layers:[[support,0,-1,0,true,'0x303']],shoreSolids:[[0,0,32748]]};
  function draw(t,level=33,selectors) {
    const records = v.chunkRecords({tiles:[t],levels:[level]},selectors);
    return Array.from({length:records.length/11},(_,i)=>Array.from(records.slice(i*11,i*11+11)));
  }
  const exposed = draw(tile);
  assert.equal(exposed.at(-1)[0],999); // 8×8 support deck uses the mask
  assert.equal(exposed.at(-1)[2],0);
  const cut = {...tile, layers:[[support,0,-7,0,true]],
    shoreSolids:[[0,0,32648],[0,32652,32742]],shoreFloor:-110,
    shoreFoundation:{top:32742,cavities:[{bottom:32648,top:32652}]}};
  const records = draw(cut);
  const walls = records.filter(r=>r[0]===1);
  assert.deepEqual(walls.map(r=>[Math.round(r[2]*3),Math.round((r[2]+r[5])*3)]),[[-110,-100],[-96,-6]]);
  assert.deepEqual(walls.map(r=>(-128-r[10])>>21),[0,2]);
  assert.deepEqual(records.filter(r=>r[0]===20).map(r=>Math.round(r[2]*3)),[-100,-6]);
  assert.equal(records.find(r=>r[0]===3)[2],-32); // underside of the roof
  const selectors = [];
  draw(cut,33,selectors);
  assert.equal(selectors.filter(n=>(n>>8&255)===33).length,2);
  const bed = {...tile,layers:[],shoreSolids:[],shoreFoundation:{top:0}};
  const atBed = draw(bed);
  assert.equal(atBed.length,1);
  assert.deepEqual(atBed[0].slice(0,7),[4,0,-10916,0,8,1,8]);
  const overhang = draw({...bed,layers:[['sand',0,-2,0,true]]});
  assert.equal(overhang.length,2);
  assert.equal(overhang[1][2],Math.fround(-2/3));
});

test('vegetation on a dry slope survives both layered and coarse terrain rendering', () => {
  const v = viewer();
  const tile = {...grass, feature:'oak', parts:[['trunk',3,0,3]],
    shore:{kind:'terrain',water:0,heights:Array.from({length:16},(_,i)=>i%4<2 ? 18 : 19)},
    plates:[['sand',0,0],['sand',4,0]],
    layers:[['grass',0,16,0,false],['grass',0,17,0,true],['sand',4,18,0,true]]};
  for (const level of [0,32,33]) {
    const rows = v.chunkRecords({tiles:[tile],levels:[level]});
    const trunks = [];
    for (let i=0; i<rows.length; i+=11)
      if (rows[i+1]===3 && rows[i+3]===3) trunks.push(rows[i+2]);
    assert.deepEqual(trunks,[6]);
  }
});
