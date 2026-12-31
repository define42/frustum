import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {runInNewContext} from 'node:vm';
import test from 'node:test';

const script = readFileSync(new URL('../client/particles.mjs',import.meta.url),'utf8');
const effect = {shape:'dot',color:'#00FF00',size:0.125,density:1,velocity:[0,1,0],
  lifetime:4,offset:0,spread:0,wind:0,opacity:1,count:6,emissive:false,time:'always',growth:1};
const rock = '0x1737000FF9C95461';
const ground = {biome:'plains',elevation:44,parts:[]};
function fixture(tiles,rules=[],surface=[]) {
  const cache = new Map([['-2,1',{x:-2,z:1,tiles}]]);
  const uploads = [];
  const update = runInNewContext(script+'\nupdateParticles',{
    cache,current:{seed:17427},design:()=>({size:[2,1/3,4]}),
    mapColors:{particles:{plains:rules},surfaces:{mist:{particles:surface}}},
    renderer:{particleSources:data=>uploads.push([...data])}});
  return {cache,uploads,update};
}

test('sources are cached, rebased and cleared with stable density, tint and phase',()=>{
  const tiles = Array(64).fill({...ground,surfaceId:'mist'});
  const {cache,uploads,update} = fixture(tiles,[],[
    effect,{...effect,color:'#FF0000',density:0.25},{...effect,color:'#0000FF',density:0},
  ]);
  update(-2,1);
  const local = cache.get('-2,1').emitters;
  update(-1,0);
  assert.equal(cache.get('-2,1').emitters,local);
  const [a,b] = uploads;
  const colors = a.filter((v,i)=>i%20===5);
  assert.equal(colors.filter(v=>v===1).length,64);
  assert.ok(colors.length>64 && colors.length<128);
  for (let i=0;i<a.length;i+=20) {
    assert.deepEqual(b.slice(i,i+4),[a[i]-64,15,a[i+2]+64,a[i+3]]);
    assert.deepEqual(b.slice(i+4,i+20),a.slice(i+4,i+20));
    assert.deepEqual(a.slice(i+4,i+7),a[i+5] ? [0,1,0] : [1,0,0]);
  }
  update(1,1);
  cache.clear();
  update(0,0);
  assert.equal(uploads.length,3);
  assert.deepEqual(uploads[2],[]);
});

test('a biome with no rules cannot inherit a source from the JS prototype',()=>{
  const {update,uploads} = fixture([{...ground,biome:'constructor'}],[effect]);
  update(-2,1);
  assert.deepEqual(uploads,[]);
});

test('falling weather starts above the landing plot and avoids buildings',()=>{
  const {update,uploads} = fixture([ground,{...ground,feature:'building.house'},
    {...ground,basin:{depth:6},elevation:0}],
    [{...effect,shape:'flake',velocity:[0.5,-2,0],lifetime:5,wind:1,spread:4}]);
  update(-2,1);
  const [a] = uploads;
  assert.equal(a.length,40);
  assert.ok(Math.abs(a[1]-44/3-10)<0.00001);
  assert.equal(a[21],10);
  assert.deepEqual(a.slice(8,20),[0.5,-2,0,5,0.125,1,4,1,2,0,0,6]);
});

test('vegetation and brick emitters use real placement heights and exact 64-bit IDs',()=>{
  const tree = {...ground,feature:'maple',parts:[[rock,2,6,0],['0x1737000FF9C95460',2,12,1]]};
  const {update,uploads} = fixture([tree,ground],[
    {...effect,source:'vegetation',template:'maple',shape:'leaf'},
    {...effect,source:'brick',brickId:rock.toLowerCase(),shape:'glow',time:'night',emissive:true},
    {...effect,source:'vegetation',template:'oak',shape:'leaf'}
  ]);
  update(-2,1);
  const [a] = uploads;
  assert.equal(a.length,40);
  assert.deepEqual(a.slice(0,3),[4,19,4]);
  assert.deepEqual(a.slice(20,23),[3,17,2]);
  assert.deepEqual(a.slice(36),[5,1,-1,6]);
});

test('terrain and submerged emitters respect water depth, detailed shores and paving',()=>{
  const {update,uploads} = fixture([ground,{...ground,feature:'paving.road'},
    {...ground,basin:{depth:9},elevation:0},{...ground,shore:{heights:Array(16).fill(-1)}}],[
    {...effect,source:'terrain',time:'day'},{...effect,source:'water',offset:-2,shape:'ring'}]);
  update(-2,1);
  const [a] = uploads;
  assert.equal(a.length,40);
  assert.equal(a[18],1);
  assert.deepEqual(a.slice(20,23),[20,-2,4]);
});
