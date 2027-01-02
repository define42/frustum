import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const source = ['avatar','walk'].map(name =>
  readFileSync(new URL('../client/' + name + '.mjs', import.meta.url), 'utf8')
).join('\n');
const rad = Math.PI / 180;

// Check the browser adapters independently of a Wasm build. Rust tests cover
// the controller and animation math. tools/verification/verify.mjs runs the Wasm.
function walker(multiplayer = false) {
  const calls = {jumps:0};
  const memory = new WebAssembly.Memory({initial:1});
  const view = {yaw:-1, pitch:8};
  const keys = new Set();
  const api = {
    memory,
    follow_camera(...args) {
      calls.camera = args;
      return {frame:{eye:[4,8,12], target:[4,5,0], showAvatar:true}};
    },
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
    inWater:([,y])=>y<0,
    api, view, rad, keys, dirty:true, document:{hidden:false}, $:()=>({open:false}),
    read:state=>state, online:multiplayer ? {move:step,look(){}} : null,
    lastFrame:0, reducedMotion:{matches:false}, performance:{now:()=>calls.time},
    clamp:(n,min,max)=>Math.max(min,Math.min(max,n)),
    wasm_bindgen:{AvatarGait},
    renderer:{animated_avatar(...args) { calls.draw = args; }},
  };
  const controls = runInNewContext(source + `
    player = {position:[0,0,0], distance:0, respawns:0, grounded:true};
    poseRenderer = renderer;
    avatar = createAvatar(api);
    avatar.visible = true;
    lastPose = 0;
    ({walkKeys, advancePlayer, followPlayer, avatar, drawAvatars})
  `, scope);
  return {view, keys, calls, scope, ...controls};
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

test('only the rendered avatar and contact shadow follow a change in sole lift', () => {
  const {calls,scope,advancePlayer,followPlayer,avatar} = walker();
  calls.result = [0,0,0,0,1];
  for (const soleLift of [.22,0]) {
    calls.next = {position:[4,3,0],velocity:[0,0,0],grounded:true,distance:0,respawns:0,soleLift};
    scope.dirty = avatar.settling = false;
    advancePlayer(.017,17,0,0);
    assert.equal(scope.dirty,true);
    const {foot} = followPlayer(0,0,1);
    avatar.draw(false);
    assert.equal(foot[1],3 + soleLift);
    assert.equal(calls.draw[2],foot[1]);
    assert.equal(calls.camera[1],3);
    assert.equal(calls.gait[8],3);
  }
});

test('explorer and remote avatars use snapshot lift while gait keeps physical height', () => {
  const {calls,scope,drawAvatars} = walker(true);
  const crowd = runInNewContext('player = null; avatarLabel = () => {}; createCrowd(api)',scope);
  const state = {position:[4,3,0],velocity:[0,0,0],yaw:0,grounded:true,distance:0,respawns:0};
  scope.view.x = scope.view.z = 0;
  scope.online.self = {...state,id:1,soleLift:.22};
  scope.online.crowd = crowd;
  drawAvatars();
  assert.equal(calls.draw[2],3.22);
  assert.equal(calls.gait[8],3);
  calls.time = 0;
  crowd.sync([{...state,id:2,soleLift:0}],1);
  calls.time = 50;
  crowd.sync([{...state,id:2,soleLift:.22}],1);
  // Remote players are displayed with a 75 ms delay.
  for (const [time,height] of [[75,3],[100,3.11],[125,3.22]]) {
    assert.equal(crowd.draw(0,0,time),true);
    crowd.render();
    assert.equal(calls.draw[0],2);
    assert.equal(calls.draw[2],height);
    assert.equal(calls.gait[8],3);
  }
});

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
