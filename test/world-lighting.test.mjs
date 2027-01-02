import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { setImmediate } from 'node:timers/promises';
import { runInNewContext } from 'node:vm';

const source = readFileSync(new URL('../client/lighting.mjs',import.meta.url),'utf8');
const chunks = readFileSync(new URL('../client/chunks.mjs',import.meta.url),'utf8');

function viewer({multiplayer=false, search='', settings=new Map()} = {}) {
  let time = 0, tick, shadows, lamps;
  const requests = [];
  const controls = {sunShadows:{id:'sunShadows'},cloudShadows:{id:'cloudShadows'}};
  const scope = {
    multiplayer, URLSearchParams, AbortSignal, window:{location:{search}},
    Date:{now:()=>1200000}, performance:{now:()=>time}, reducedMotion:{matches:false},
    $:id=>controls[id], localStorage:{getItem:k=>settings.get(k),setItem:(k,v)=>settings.set(k,v)},
    renderer:{
      setSolarTick(t) { tick = t; },
      setShadows(sun,cloud) { shadows = [sun,cloud]; },
      setRoadLights(lights) { lamps = Array.from(lights); },
    },
    fetch:(path,options)=>new Promise(resolve=>requests.push({path,options,resolve})),
  };
  const light = runInNewContext(chunks + source + '\nsetupLighting(multiplayer)',scope);
  return {
    controls, requests, resync:light.resync, motion:scope.reducedMotion,
    get shadows() { return shadows; },
    get lamps() { return lamps; },
    roadLights:light.roadLights,
    update(now) {
      time = now;
      tick = undefined;
      scope.dirty = false;
      light.update(now);
      assert.equal(scope.dirty,tick !== undefined);
      return tick;
    },
    async respond(index,now,unixMs) {
      time = now;
      requests[index].resolve({ok:true,json:async()=>({unixMs})});
      await setImmediate();
    },
  };
}

// Opaque 3×1 Quad plate, emission 6. Use the same ID decoder as chunk packing.
const lens = (7n<<56n) | (6n<<48n) | (1n<<10n) | 2n;
test('only visible road lenses light the world, relative to their chunk and actual mount', () => {
  const v = viewer();
  const road = {feature:'paving.road',elevation:18,parts:[
    [lens,1,30,3], [lens-(1n<<48n),1,30,2], [lens-(7n<<56n),1,30,4],
  ]};
  const tile = {feature:'paving.tunnel',featureY:6,elevation:120,parts:[[lens|(1n<<45n),0,33,1]]};
  const chunk = {x:-200000001,z:2,tiles:[road,{...road,feature:'building.house'},
    ...Array(7).fill({}),tile]};
  const cache = new Map([['west',chunk]]);
  v.roadLights(cache,chunk.x+1,2,[-60,0,4]);
  assert.deepEqual(v.lamps,[-61.5,16,3.5,1, -55.5,13,10.5,-1]);
  v.roadLights(cache,chunk.x,2,[10,0,10]);
  assert.deepEqual(v.lamps,[8.5,13,10.5,-1, 2.5,16,3.5,1]);
  chunk.tiles = [];
  chunk.roadLights = undefined;
  v.roadLights(cache,chunk.x,2,[10,0,10]);
  assert.deepEqual(v.lamps,[]);
});

test('road lighting caps and fades nearby lamps, then clears on leaving the district', () => {
  const v = viewer();
  const tile = {feature:'paving.bridge',featureY:12,basin:{depth:20},parts:[[lens,0,12,0]]};
  const cache = new Map([['center',{x:0,z:0,tiles:Array(16).fill(tile)}]]);
  v.roadLights(cache,0,0,[1.5,0,.5]);
  assert.equal(v.lamps.length,8*4);
  assert.deepEqual(v.lamps.slice(0,4),[1.5,8,.5,1]);
  assert.ok(v.lamps.at(-1) < 1 && v.lamps.at(-1) > 0);
  v.roadLights(cache,2,0,[0,0,0]);
  assert.deepEqual(v.lamps,[]);
});

test('offline daylight advances only on a new tick and reduced motion allows idle frames', () => {
  const v = viewer();
  assert.equal(v.update(0),2400);
  assert.equal(v.update(124),undefined);
  assert.equal(v.update(125),2401);
  assert.equal(v.update(300000),4800);
  assert.equal(v.update(600000),7200);
  assert.equal(v.update(900000),0);
  v.motion.matches = true;
  assert.equal(v.update(900100),2400);
  assert.equal(v.update(1199999),undefined);
  v.motion.matches = false;
  assert.equal(v.update(1200125),2401);
  assert.equal(v.requests.length,0);
});

test('offline time accepts fractional hours and overrides reduced motion', () => {
  for (const [hour,tick] of [[0,7200],[6,0],[12,2400],[18.5,5000],[5.75,9500]]) {
    const v = viewer({search:'?time='+hour});
    assert.equal(v.update(0),tick);
    v.motion.matches = true;
    assert.equal(v.update(1000),undefined);
  }
  for (const invalid of ['', 'NaN', '-1', '24', '0x10']) {
    assert.equal(viewer({search:'?time='+invalid}).update(125),2401);
  }
});

test('multiplayer ignores local time overrides, accounts for latency and discards stale clock replies', async () => {
  const v = viewer({multiplayer:true,search:'?time=12'});
  v.motion.matches = true;
  assert.equal(v.update(0),0);
  assert.equal(v.requests[0].path,'/clock');
  assert.equal(v.requests[0].options.cache,'no-store');
  v.resync();
  v.update(100);
  await v.respond(1,140,1499980);
  assert.equal(v.update(140),2400);
  await v.respond(0,200,1200000);
  assert.equal(v.update(264),undefined);
  assert.equal(v.update(265),2401);
  assert.equal(v.requests.length,2);
  v.update(15100);
  assert.equal(v.requests.length,3);
  await v.respond(2,15700,1200000);
  assert.equal(v.update(15700),2524);
});

test('small clock corrections converge over ten seconds without jumping', async () => {
  const v = viewer({multiplayer:true});
  v.update(0);
  await v.respond(0,0,1200500);
  assert.equal(v.update(1),undefined);
  assert.equal(v.update(5000),42);
  assert.equal(v.update(10000),84);
});

test('sun and cloud shadows default on and persist independently', () => {
  const settings = new Map();
  const v = viewer({settings});
  assert.deepEqual(v.shadows,[true,true]);
  v.controls.sunShadows.checked = false;
  v.controls.sunShadows.onchange();
  assert.deepEqual(v.shadows,[false,true]);
  const reloaded = viewer({settings});
  assert.deepEqual(reloaded.shadows,[false,true]);
  reloaded.controls.cloudShadows.checked = false;
  reloaded.controls.cloudShadows.onchange();
  assert.deepEqual(viewer({settings}).shadows,[false,false]);
});
