import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const walk = readFileSync(new URL('../examples/world/walk.mjs', import.meta.url), 'utf8');

test('floating in first person can idle without missing a dive or a landing', () => {
  const view = { yaw:0 }, keys = new Set();
  const state = (y, grounded = false) => ({
    position:[4,y,4], velocity:[0,0,0], distance:0, respawns:0, grounded,
  });
  const scope = {
    view, keys, initial:state(-4), reducedMotion:{ matches:true },
    document:{ hidden:false }, $:() => ({ open:false }),
    api:{ tick_duration:() => 1/60 }, online:{ move:() => scope.next },
    rad:Math.PI/180, clamp:(x,a,b) => Math.min(b,Math.max(a,x)),
  };
  const step = runInNewContext(walk + `
    player = initial;
    firstPerson = true;
    accumulator = lastPose = 0;
    avatar = { update() {} };
    time => {
      dirty = false;
      advancePlayer(1/60,time,0,0);
      return dirty;
    }
  `, scope);
  scope.next = state(-4.00000001);
  assert.equal(step(1000), false);
  scope.next = state(-4.1);
  assert.equal(step(1017), true);
  scope.next = state(-4.1, true);
  assert.equal(step(1034), true);
  assert.equal(step(1051), false);
});
