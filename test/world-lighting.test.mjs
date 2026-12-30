import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { setImmediate } from 'node:timers/promises';
import { runInNewContext } from 'node:vm';

const source = readFileSync(new URL('../client/lighting.mjs',import.meta.url),'utf8');

function viewer({multiplayer=false, search='', settings=new Map()} = {}) {
  let time = 0, tick, shadows;
  const requests = [];
  const controls = {sunShadows:{id:'sunShadows'},cloudShadows:{id:'cloudShadows'}};
  const scope = {
    multiplayer, URLSearchParams, AbortSignal, window:{location:{search}},
    Date:{now:()=>1200000}, performance:{now:()=>time}, reducedMotion:{matches:false},
    $:id=>controls[id], localStorage:{getItem:k=>settings.get(k),setItem:(k,v)=>settings.set(k,v)},
    renderer:{
      setSolarTick(t) { tick = t; },
      setShadows(sun,cloud) { shadows = [sun,cloud]; },
    },
    fetch:(path,options)=>new Promise(resolve=>requests.push({path,options,resolve})),
  };
  const light = runInNewContext(source + '\nsetupLighting(multiplayer)',scope);
  return {
    controls, requests, resync:light.resync, motion:scope.reducedMotion,
    get shadows() { return shadows; },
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
