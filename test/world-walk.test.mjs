import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const source = readFileSync(new URL('../client/walk.mjs', import.meta.url), 'utf8');
const rad = Math.PI / 180;

// Model a wall across Z. Physics removes the blocked component but the
// input sent to the player should keep its original world direction.
function atWall(yaw, multiplayer = false) {
  const view = {yaw}, pointers = new Map();
  let x = 0, distance = 0, input;
  function slide(dx, dz) {
    input = [dx, dz];
    x += dx/60;
    distance += Math.abs(dx)/60;
    return { position:[x,0,0], velocity:[dx,0,0], grounded:true, distance, respawns:0 };
  }
  const scope = {
    view, pointers, rad, keys:new Set(), dirty:false, document:{hidden:false},
    $:()=>({open:false}), clamp:(n,min,max)=>Math.min(max,Math.max(min,n)),
    api:{tick_duration:()=>1/60, step_player:slide}, read:state=>state,
    online:multiplayer ? {move:slide} : null,
  };
  const walk = runInNewContext(source + `
    player = {distance:0, respawns:0, grounded:true};
    avatar = {update() {}};
    accumulator = 0;
    facing = Math.PI;
    stick.pointer = 1;
    (x,z,first) => {
      stick.x = x;
      stick.z = z;
      firstPerson = first;
      advancePlayer(1/60, 0, 0, 0);
      return facing;
    }
  `, scope);
  function hold(angle, first = false) {
    let facing;
    for (let i=0; i<120; i++) facing = walk(Math.sin(angle*rad), -Math.cos(angle*rad), first);
    return {facing, input};
  }
  return {view, pointers, hold};
}

test('a slight wall slide turns the avatar without swinging the chase camera', () => {
  const {view, hold} = atWall(-1);
  const {facing, input} = hold(0);
  assert.ok(view.x > 0 && view.z === 0);
  assert.ok(Math.abs(facing - Math.PI/2) < 1e-6);
  assert.ok(Math.abs(view.yaw + 1) < 1e-6);
  assert.ok(Math.abs(input[0] - Math.sin(rad)) < 1e-6 && input[1] < -.99);
});

test('steering during a multiplayer slide uses the current stick angle and original camera basis', () => {
  const {view, hold} = atWall(15, true);
  hold(45);
  assert.ok(Math.abs(view.yaw + 30) < .001);
  hold(-30);
  assert.ok(Math.abs(view.yaw - 45) < .001);
});

test('dragging the camera and first person both suppress automatic turns', () => {
  const {view, pointers, hold} = atWall(10);
  pointers.set(2, {});
  hold(45);
  assert.equal(view.yaw, 10);
  pointers.clear();
  hold(45, true);
  assert.equal(view.yaw, 10);
});
