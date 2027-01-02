import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { runInNewContext } from 'node:vm';

// Load the bundled input handlers up to the Wasm startup block.
const script = name => readFileSync(new URL('../client/'+name+'.mjs',import.meta.url),'utf8');
const source = script('walk') + '\n' + script('viewer').split('\ntry {')[0];

function controls(online = null) {
  const listeners = {}, nodes = {}, captured = new Map();
  // Use distinctive replies to test the browser/Wasm handoff. The actual
  // control math runs against the Wasm binary in tools/verification/verify.mjs.
  const calls = {stick:[], jumps:0, resets:0};
  const memory = new WebAssembly.Memory({initial:1});
  function pair(x,y) {
    new Float64Array(memory.buffer,16,2).set([x,y]);
    return 16;
  }
  const wasm = {
    memory,
    walk_input(...args) { calls.input = args; return 0; },
    walk_stick(x,z) {
      calls.stick.push([x,z]);
      return x || z ? pair(.25,-.5) : pair(0,0);
    },
    walk_jump() { calls.jumps++; },
    reset_walk_input() { calls.resets++; },
    walk_drag(...args) { calls.drag = args; return pair(-17,32); },
    walk_zoom(...args) { calls.zoom = args; return 13; },
  };
  function addEventListener(type,fn) { (listeners[type] ??= []).push(fn); }
  function node(id) {
    return nodes[id] ??= {
      firstElementChild:{style:{}}, querySelector(){return this.firstElementChild}, clientWidth:1024, focus(){}, addEventListener(){},
      contains(target) { return target === this || target === this.firstElementChild; },
      getBoundingClientRect:()=>({x:0,y:0,width:110,height:110}),
      setPointerCapture(key) { captured.set(key,this); },
      hasPointerCapture(key) { return captured.get(key) === this; },
    };
  }
  function emit(type,event={}) {
    event.type = type;
    for (const fn of listeners[type] ?? []) fn(event);
    event.target?.['on'+type]?.(event);
  }
  function down(id,pointerId,clientX=55,clientY=10,pointerType='touch') {
    emit('pointerdown',{target:node(id),pointerId,clientX,clientY,pointerType,isPrimary:true,button:0});
  }
  const document = {
    getElementById:node,addEventListener,
    exitPointerLock() { this.pointerLockElement = null; emit('pointerlockchange'); },
  };
  function doubleClick(type = 'mouse') {
    const target = node('scene');
    for (let i=0; i<2; i++) {
      down('scene',1,40,40,type);
      emit('pointerup',{target,pointerId:1,pointerType:type,button:0});
    }
    // The browser's dblclick may omit pointerType even for touch input.
    emit('dblclick',{target,button:0});
  }
  const state = runInNewContext(source + `
    api = wasm;
    setupWalking();
    player = {position:[4,-4,4]};
    ({stick, dig, pointers, keys, view, checkCaptures, advancePlayer, doorControls, zoom:()=>armLength})
  `, {document,addEventListener,TextDecoder,matchMedia:()=>({matches:false}),online,wasm,
    inWater:([,y])=>y<0,setTimeout(){},clearTimeout(){}});
  return {emit,node,down,doubleClick,captured,document,calls,...state};
}

test('door keys and taps follow the nearest entrance and shared revision', () => {
  const messages = [];
  const {doorControls,emit,node} = controls({revision:17,send:msg => messages.push({...msg})});
  const press = (key,code,shiftKey=false) => emit('keydown',{target:node('scene'),key,code,shiftKey});
  doorControls(false,[true,false]);
  assert.equal(node('doorLeft').firstElementChild.textContent,'Close left');
  assert.equal(node('doorRight').firstElementChild.textContent,'Open right');
  assert.equal(node('door').firstElementChild.textContent,'Open both');
  press('}','BracketRight',true);
  emit('click',{target:node('doorLeft'),shiftKey:false});
  doorControls(true);
  assert.equal(node('door').firstElementChild.textContent,'Close door');
  assert.ok(node('doorLeft').hidden && node('doorRight').hidden);
  press('[','BracketLeft');
  press('e','KeyE');
  doorControls(null);
  press('e','KeyE');
  assert.deepEqual(messages,[
    {type:'door',revision:17,leaf:'right',reverse:true},
    {type:'door',revision:17,leaf:'left',reverse:false},
    {type:'door',revision:17,leaf:'both',reverse:false},
  ]);
});

test('only the mouse locks, relative motion turns once and Escape releases without leaving Walk', () => {
  const {down,emit,node,doubleClick,document,keys,pointers,view,calls} = controls();
  const target = node('scene');
  target.requestPointerLock = () => {
    document.pointerLockElement = target;
    emit('pointerlockchange');
  };
  doubleClick('touch');
  doubleClick('pen');
  assert.ok(!document.pointerLockElement);
  keys.add('w');
  doubleClick();
  assert.equal(document.pointerLockElement,target);
  assert.ok(keys.has('w'));
  const {yaw,pitch} = view;
  emit('mousemove',{movementX:-400,movementY:-300,screenX:400,screenY:300});
  assert.equal(calls.drag,undefined);
  down('scene',1,40,40,'mouse');
  assert.equal(pointers.size,0);
  emit('pointermove',{pointerId:1,clientX:40,clientY:40,movementX:25,movementY:-5});
  emit('mousemove',{movementX:25,movementY:-5});
  assert.deepEqual(calls.drag,[yaw,pitch,false,25,-5,1024]);
  emit('keydown',{target,key:'Escape'});
  assert.ok(!document.pointerLockElement);
  assert.equal(keys.size,0);
  emit('mousemove',{movementX:8,movementY:9});
  assert.equal(calls.drag[3],25);
  down('scene',1,40,40,'mouse');
  emit('pointermove',{pointerId:1,clientX:60,clientY:40});
  assert.deepEqual(calls.drag.slice(3,5),[20,0]);
});

test('mouse capture recovers from denial, late grants and native unlock', async () => {
  const {doubleClick,node,emit,keys,document} = controls();
  const scene = node('scene');
  doubleClick();
  assert.match(node('status').textContent,/Drag/);
  scene.requestPointerLock = () => Promise.reject(new Error('Blocked'));
  doubleClick();
  await Promise.resolve();
  assert.match(node('status').textContent,/unavailable/);
  let requests = 0;
  scene.requestPointerLock = () => { requests++; };
  doubleClick();
  emit('pointerlockerror');
  doubleClick();
  emit('blur');
  document.pointerLockElement = scene;
  emit('pointerlockchange');
  assert.ok(!document.pointerLockElement);
  doubleClick();
  assert.equal(requests,3);
  document.pointerLockElement = scene;
  emit('pointerlockchange');
  keys.add('w');
  document.exitPointerLock();
  assert.equal(keys.size,0);
  assert.match(node('mouseHint').textContent,/Double-click/);
});

test('drag, steer and jump together even when another contact reports primary', () => {
  const {down,emit,node,stick,calls,view,pointers,checkCaptures} = controls();
  down('stick',4);
  assert.deepEqual(calls.stick,[[0,-45]]);
  assert.match(node('stick').firstElementChild.style.transform,/8\.25px,\s*-16\.5px/);
  emit('pointerout',{pointerId:4,buttons:0});
  down('scene',8);
  down('leap',9);
  checkCaptures();
  assert.equal(stick.pointer,4);
  assert.equal(calls.jumps,1);
  const {yaw,pitch} = view;
  emit('pointermove',{pointerId:8,clientX:145,clientY:30});
  assert.deepEqual(calls.drag,[yaw,pitch,false,90,20,1024]);
  assert.deepEqual([view.yaw,view.pitch],[-17,32]);
  emit('pointermove',{pointerId:4,clientX:140,clientY:55});
  emit('pointerup',{pointerId:8});
  assert.equal(pointers.size,0);
  assert.deepEqual(calls.stick,[[0,-45],[85,0]]);
  emit('pointercancel',{pointerId:4});
  assert.equal(stick.pointer,null);
  assert.deepEqual(calls.stick.at(-1),[0,0]);
  assert.equal(calls.resets,0);
});

test('touchend and touchcancel recover missed pointer releases during a pinch', () => {
  const {down,emit,node,stick,pointers,keys,zoom,calls} = controls();
  const pad = {identifier:0,target:node('stick').firstElementChild};
  const a = {identifier:1,target:node('scene')}, b = {identifier:2,target:node('scene')};
  keys.add('w');
  down('scene',10,100);
  emit('touchstart',{changedTouches:[a]});
  down('stick',11);
  emit('touchstart',{changedTouches:[pad]});
  down('scene',12,200);
  emit('touchstart',{changedTouches:[b]});
  const initial = zoom();
  emit('pointermove',{pointerId:12,clientX:300,clientY:10});
  assert.deepEqual(calls.zoom,[false,initial,.5]);
  assert.equal(zoom(),13);
  emit('touchend',{touches:[b,pad]});
  assert.deepEqual([...pointers.keys()],[12]);
  assert.equal(stick.pointer,11);
  emit('touchcancel',{touches:[b]});
  assert.equal(stick.pointer,null);
  assert.deepEqual(calls.stick,[[0,-45],[0,0]]);
  assert.equal(node('stick').firstElementChild.style.transform,'');
  assert.ok(keys.has('w'));
  emit('touchend',{touches:[]});
  assert.equal(pointers.size,0);
});

test('capture failure, silent loss and reused IDs leave controls available', () => {
  const {down,emit,node,captured,stick,pointers,checkCaptures,calls} = controls();
  const pad = node('stick'), capture = pad.setPointerCapture;
  pad.setPointerCapture = () => { throw new Error('Contact ended'); };
  down('stick',2);
  assert.equal(stick.pointer,null);
  assert.deepEqual(calls.stick,[]);
  pad.setPointerCapture = capture;
  down('stick',3);
  down('scene',4);
  captured.clear();
  checkCaptures();
  assert.equal(stick.pointer,null);
  assert.deepEqual(calls.stick.at(-1),[0,0]);
  assert.equal(pointers.size,0);
  down('scene',4);
  down('stick',4);
  emit('lostpointercapture',{target:node('scene'),pointerId:4});
  assert.equal(stick.pointer,4);
  assert.equal(pointers.size,0);
  down('stick',4,55,100);
  assert.deepEqual(calls.stick.at(-1),[0,45]);
  captured.delete(4);
  emit('lostpointercapture',{target:pad,pointerId:4});
  assert.equal(stick.pointer,null);
  assert.deepEqual(calls.stick.at(-1),[0,0]);
});

test('mouse drags survive touch cleanup and page transitions clear all held input', () => {
  const {down,emit,document,stick,pointers,keys,calls} = controls();
  for (const type of ['pagehide','blur','visibilitychange']) {
    down('scene',1,40,40,'mouse');
    emit('touchend',{touches:[]});
    assert.ok(pointers.has(1));
    down('stick',2);
    keys.add('w');
    document.hidden = type === 'visibilitychange';
    const before = calls.resets;
    emit(type);
    assert.equal(calls.resets,before+1);
    assert.equal(stick.pointer,null);
    assert.equal(pointers.size,0);
    assert.equal(keys.size,0);
  }
});

test('rise and dive release independently of the joystick while swimming', () => {
  const {down,emit,node,captured,checkCaptures,advancePlayer,stick,calls} = controls();
  const buttons = () => {
    advancePlayer(1/60,100,0,0);
    return calls.input.slice(4);
  };
  down('stick',1);
  down('dive',2);
  assert.deepEqual(buttons(),[false,true,true]);
  down('leap',3);
  assert.deepEqual(buttons(),[true,true,true]);
  emit('pointercancel',{pointerId:2});
  assert.deepEqual(buttons(),[true,false,true]);
  captured.delete(3);
  checkCaptures();
  assert.deepEqual(buttons(),[false,false,true]);
  assert.equal(stick.pointer,1);
  down('dive',4);
  const pad = {identifier:1,target:node('stick')};
  emit('touchend',{touches:[pad]});
  assert.deepEqual(buttons(),[false,false,true]);
  assert.equal(stick.pointer,1);
});

test('mining touch is independent of steering and ends on release or lost capture', () => {
  const {down,emit,dig,stick,captured,checkCaptures} = controls();
  down('stick',1);
  down('mine',2);
  assert.equal(dig.pointer,2);
  emit('pointerup',{pointerId:2});
  assert.equal(dig.pointer,null);
  down('mine',3);
  captured.delete(3);
  checkCaptures();
  assert.equal(dig.pointer,null);
  assert.equal(stick.pointer,1);
});
