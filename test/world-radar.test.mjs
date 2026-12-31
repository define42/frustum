import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { runInNewContext } from 'node:vm';

const script = name => readFileSync(new URL('../client/'+name+'.mjs',import.meta.url),'utf8');
const source = ['landscape','preload','chunks'].map(script).join('\n') + '\n' +
  script('viewer').split('function draw(')[0];

// Use the viewer's real window changes and drawing code, counting background
// paints separately from blits and marker rotations.
function viewer() {
  const calls = {canvases:0, paints:0, copies:0, turns:[], offsets:[]};
  const background = {
    save(){}, restore(){}, translate(){}, scale(){},
    fillRect(x,z,w,h) { if (w > 1 && h > 1 && x === 0 && z === 0) calls.paints++; },
  };
  const display = {
    save(){}, restore(){}, beginPath(){}, closePath(){}, moveTo(){}, lineTo(){}, fill(){}, stroke(){},
    drawImage() { calls.copies++; },
    translate(x,z) { calls.offsets.push([x,z]); },
    rotate(yaw) { calls.turns.push(yaw); },
  };
  const nodes = {
    scene:{addEventListener(){}},
    radar:{width:216,height:216,getContext:()=>display},
    compass:{firstElementChild:{style:{}}},
  };
  const document = {
    body:{classList:{contains:()=>false}},
    getElementById:id=>nodes[id] ??= {},
    createElement() { calls.canvases++; return {getContext:()=>background}; },
  };
  const compact = {matches:false};
  const state = runInNewContext(source + `
    renderer = {sceneWindow(){}};
    landscape = {move(){}};
    sceneChunk = (x,z) => ({x,z,bricks:64,instances:64,tiles:Array(64).fill({
      biome:'forest', elevation:3, feature:'paving.road',
    })});
    updateDetail = () => false;
    let player;
    ({
      render(x,z,degrees,cx=0,walking=true) {
        player = walking ? {position:[x*8,1,z*8],grounded:true} : null;
        Object.assign(view,{x:x*8,z:z*8,yaw:degrees});
        stream(cx,0,2,walking ? 3 : 1,[view.x-cx*64,1,view.z]);
        location(x,z,degrees*rad);
        dirty = false;
      },
      vitals(hp,damagePerSecond,surfaceId) {
        player = {position:[0,1,0],grounded:true,health:hp,damagePerSecond};
        cache.get('0,0').tiles[0] = {biome:'flats',elevation:2,surfaceId,formation:surfaceId && 'basin'};
        location(0,0,0);
      },
      color(tile, palette) { mapColors = palette; return radarColor(tile); },
      edit() { cache.delete('0,0'); anchor.stale = true; },
      dirty:()=>dirty,
    })
  `, {document, TextDecoder, performance, online:null,
    matchMedia:query=>query.includes('any-pointer') ? compact : {}});
  return {calls,nodes,compact,...state};
}

test('the radar shades each pack’s own biome colours, including renamed ocean and lake land', () => {
  const {color} = viewer();
  const palette = {biomes:{lagoon:[7,40,89], lake:[100,0,50]}, water:{lake:[20,80,40]}};
  assert.equal(color({biome:'lagoon',water:'ocean'},palette),'rgb(7,40,89)');
  assert.equal(color({biome:'lagoon',water:'lake'},palette),'rgb(20,80,40)');
  assert.equal(color({biome:'lake',elevation:50},palette),'rgb(100,0,50)');
});

test('the surface palette drives the radar and the health display clears after recovery', () => {
  const {render,vitals,nodes,color} = viewer();
  render(0,0,0);
  assert.equal(nodes.vitals.hidden,true);
  const surfaces = {brine:{mapColor:[77,88,99],damagePerSecond:7},ice:{damagePerSecond:0}};
  assert.equal(color({surfaceId:'brine'},{surfaces}),'rgb(77,88,99)');
  vitals(98,7,'brine');
  assert.equal(nodes.vitals.hidden,false);
  assert.equal(nodes.health.value,98);
  assert.equal(nodes.healthState.textContent,'−7 HP/s');
  assert.equal(nodes.biome.textContent,'Brine basin');
  vitals(99,0,null);
  assert.equal(nodes.healthState.textContent,'Health');
  vitals(100,0,'ice');
  assert.equal(nodes.vitals.hidden,true);
});

test('particle rules control tint and density and stay anchored across chunk rebases', () => {
  const script = source.slice(source.indexOf('let hasVents'),source.indexOf('function stream('));
  const uploads = [];
  const tiles = Array.from({length:64},()=>({elevation:44,surfaceId:'mist'}));
  const cache = new Map([['-2,1',{x:-2,z:1,tiles}]]);
  const particles = [
    {type:'steam',density:1,color:[0,255,0]},
    {type:'smoke',density:0.25,color:[255,0,0]},
    {type:'steam',density:0,color:[0,0,255]},
  ];
  const update = runInNewContext(script+'\nupdateVents',{cache,current:{seed:17427},
    mapColors:{surfaces:{mist:{particles}}},
    renderer:{particleSources:data=>uploads.push([...data])}});
  update(-2,1);
  update(-1,0);
  const [a,b] = uploads;
  const phases = a.filter((v,i)=>i%8===3);
  assert.equal(phases.filter(v=>v<0).length,64);
  assert.ok(phases.some(v=>v>0) && phases.length<128);
  for (let i=0;i<a.length;i+=8) {
    assert.deepEqual(b.slice(i,i+4),[a[i]-64,15,a[i+2]+64,a[i+3]]);
    assert.deepEqual(a.slice(i+4,i+7),a[i+3]<0 ? [0,1,0] : [1,0,0]);
  }
  cache.clear();
  update(0,0);
  update(0,1);
  assert.equal(uploads.length,3);
  assert.deepEqual(uploads[2],[]);
});

test('turns only redraw the arrow, and edits, plot changes and resizes refresh the map', () => {
  const {render,edit,calls,nodes} = viewer();
  render(0,0,0);
  render(0,0,90);
  render(0,0,90);
  assert.equal(calls.paints,1);
  assert.equal(calls.copies,2);
  assert.equal(calls.turns.at(-1),-Math.PI/2);
  render(-1,0,90);
  assert.equal(calls.paints,2);
  edit();
  render(-1,0,90);
  assert.equal(calls.paints,3);
  nodes.radar.width = nodes.radar.height = 144;
  render(-1,0,90);
  assert.equal(calls.paints,4);
  assert.deepEqual(calls.offsets.at(-1),[72,72]);
  assert.equal(calls.canvases,1);
});

test('the marker recenters after a delayed window shift on the same plot', () => {
  const {render,calls} = viewer();
  render(10,0,0);
  render(10,0,30);
  assert.equal(calls.paints,1);
  assert.ok(calls.offsets[0][0] > 108);
  assert.deepEqual(calls.offsets[0],calls.offsets[1]);
  render(10,0,30,1);
  assert.equal(calls.paints,2);
  assert.deepEqual(calls.offsets.at(-1),[108,108]);
});

test('hidden walking maps skip canvas work while the readout and compass stay live', () => {
  const {render,calls,nodes,compact,dirty} = viewer();
  compact.matches = true;
  render(0,0,0);
  render(1,0,35);
  assert.equal(calls.canvases,0);
  assert.equal(calls.copies,0);
  assert.equal(nodes.coords.textContent,'Plot 1, 0');
  assert.match(nodes.height.textContent,/Grounded/);
  assert.equal(nodes.compass.firstElementChild.style.transform,'rotate(35deg)');
  compact.matches = false;
  compact.onchange();
  assert.ok(dirty());
  render(1,0,35);
  assert.equal(calls.paints,1);
  compact.matches = true;
  render(1,0,90);
  assert.equal(calls.copies,1);
  compact.matches = false;
  render(1,0,90);
  assert.equal(calls.copies,2);
  compact.matches = true;
  render(1,0,90,0,false);
  assert.equal(calls.paints,3);
});
