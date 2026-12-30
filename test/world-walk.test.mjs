import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const source = ['avatar','walk'].map(name =>
  readFileSync(new URL('../client/' + name + '.mjs', import.meta.url), 'utf8')
).join('\n');
const rad = Math.PI / 180;

// Check the browser adapters independently of a Wasm build. Rust tests cover
// the controller and animation math. examples/world/verify.mjs runs the Wasm.
function walker(multiplayer = false) {
  const calls = {jumps:0};
  const memory = new WebAssembly.Memory({initial:1});
  const view = {yaw:-1, pitch:8};
  const keys = new Set();
  const api = {
    memory,
    walk_jump() { calls.jumps++; },
    walk_input(...args) {
      calls.input = args;
      if (!calls.result) return 0;
      new Float64Array(memory.buffer,16,5).set(calls.result);
      return 16;
    },
  };
  // Simulate a wall that blocks all requested Z movement.
  function step(...args) {
    calls.step = args;
    return calls.next || { position:[4,0,0], velocity:[.8,0,0], grounded:true, distance:4, respawns:0 };
  }
  if (!multiplayer) api.step_player = step;
  class AvatarGait {
    update(...args) { calls.gait = args; return true; }
    free() { calls.freed = this; }
  }
  const scope = {
    api, view, rad, keys, dirty:true, document:{hidden:false}, $:()=>({open:false}),
    read:state=>state, online:multiplayer ? {move:step} : null,
    wasm_bindgen:{AvatarGait},
    renderer:{animated_avatar(...args) { calls.draw = args; }},
  };
  const controls = runInNewContext(source + `
    player = {position:[0,0,0], distance:0, respawns:0, grounded:true};
    poseRenderer = renderer;
    avatar = createAvatar(api);
    avatar.visible = true;
    lastPose = 0;
    ({walkKeys, advancePlayer, avatar})
  `, scope);
  return {view, keys, calls, ...controls};
}

for (const multiplayer of [false,true]) {
  test(`Wasm walking input drives ${multiplayer ? 'multiplayer' : 'offline'} without steering into a slide`, () => {
    const {view, keys, calls, advancePlayer, avatar} = walker(multiplayer);
    keys.add('shift');
    calls.result = [.1,-.9,1,1,2];
    advancePlayer(.035,100,1,-1);
    assert.deepEqual(calls.input,[.035,-1,1,-1,false,true,false]);
    assert.deepEqual(calls.step,[.1,-.9,true,true,...(multiplayer ? [100,2] : [2])]);
    assert.deepEqual(view,{x:4,z:0,yaw:-1,pitch:8});
    assert.deepEqual(calls.gait,[1,Math.PI-rad,4,true,.8,0,0,true,0,100]);
    assert.equal(avatar.settling,true);
    keys.clear();
    calls.result = [0,0,0,0,1];
    advancePlayer(.015,115,0,0);
    assert.deepEqual(calls.step,[0,0,false,false,...(multiplayer ? [115,1] : [1])]);
  });
}

test('space queues a single jump and forwards held state until keyup', () => {
  const {keys, calls, walkKeys, advancePlayer} = walker();
  const event = {target:{tagName:'CANVAS'},preventDefault(){}};
  walkKeys(event,' ');
  walkKeys({...event,repeat:true},' ');
  assert.equal(calls.jumps,1);
  advancePlayer(.008,8,0,0);
  assert.deepEqual(calls.input,[.008,-1,0,0,true,false,false]);
  assert.equal(calls.step,undefined);
  assert.equal(calls.gait,undefined);
  keys.delete(' ');
  calls.result = [0,0,1,0,1];
  advancePlayer(.01,18,0,0);
  assert.deepEqual(calls.input,[.01,-1,0,0,false,false,false]);
  assert.deepEqual(calls.step,[0,0,true,false,1]);
});

test('each avatar draws with the same Wasm gait until it is freed', () => {
  const {calls, avatar} = walker();
  avatar.setPlayerId(7);
  avatar.update(5,false,[1,3,2],true,-4,750);
  assert.deepEqual(calls.gait,[7,0,5,false,1,3,2,true,-4,750]);
  avatar.draw(true);
  const gait = calls.draw[5];
  assert.deepEqual(calls.draw,[7,0,0,0,0,gait,true]);
  avatar.draw(false);
  assert.equal(calls.draw[5],gait);
  avatar.free();
  assert.equal(calls.freed,gait);
});

test('a revised server distance cannot repeat a footstep or animate a stopped player', () => {
  const {calls,advancePlayer} = walker(true);
  calls.result = [1,0,0,0,1];
  advancePlayer(.017,17,1,0);
  calls.next = {position:[4.1,0,0], velocity:[6,0,0], grounded:true, distance:3.98, respawns:0};
  advancePlayer(.017,34,1,0);
  assert.equal(calls.gait[2],4.1);
  assert.equal(calls.gait[7],true);
  calls.next = {...calls.next,position:[4.2,0,0],velocity:[0,0,0],distance:4.3};
  advancePlayer(.017,51,0,0);
  assert.equal(calls.gait[2],4.1);
  assert.equal(calls.gait[7],false);
});
