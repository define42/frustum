import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { runInNewContext } from 'node:vm';

// Load the bundled input handlers up to the Wasm startup block.
const script = name => readFileSync(new URL('../client/'+name+'.mjs',import.meta.url),'utf8');
const source = script('walk') + '\n' + script('viewer').split('\ntry {')[0];

function controls() {
  const listeners = {}, nodes = {}, captured = new Map();
  function addEventListener(type,fn) { (listeners[type] ??= []).push(fn); }
  function node(id) {
    return nodes[id] ??= {
      firstElementChild:{style:{}}, clientWidth:1024, focus(){}, addEventListener(){},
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
  const document = {getElementById:node,addEventListener};
  const state = runInNewContext(source + `
    setupWalking();
    player = {};
    ({stick, pointers, keys, view, checkCaptures, jump:()=>jumpPending, zoom:()=>armLength})
  `, {document,addEventListener,TextDecoder,online:null});
  return {emit,node,down,captured,document,...state};
}

test('drag, steer and jump together even when another contact reports primary', () => {
  const {down,emit,stick,jump,view,pointers,checkCaptures} = controls();
  down('stick',4);
  emit('pointerout',{pointerId:4,buttons:0});
  down('scene',8);
  down('leap',9);
  checkCaptures();
  assert.equal(stick.z,-1);
  assert.equal(jump(),true);
  const yaw = view.yaw;
  emit('pointermove',{pointerId:8,clientX:145,clientY:10});
  assert.ok(view.yaw < yaw);
  emit('pointermove',{pointerId:4,clientX:140,clientY:55});
  assert.equal(stick.x,1);
  emit('pointerup',{pointerId:8});
  assert.equal(pointers.size,0);
  assert.equal(stick.x,1);
  emit('pointercancel',{pointerId:4});
  assert.equal(stick.x,0);
});

test('touchend and touchcancel recover missed pointer releases during a pinch', () => {
  const {down,emit,node,stick,pointers,keys,zoom} = controls();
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
  assert.equal(zoom(),initial/2);
  emit('touchend',{touches:[b,pad]});
  assert.deepEqual([...pointers.keys()],[12]);
  assert.equal(stick.z,-1);
  emit('touchcancel',{touches:[b]});
  assert.equal(stick.pointer,null);
  assert.equal(node('stick').firstElementChild.style.transform,'');
  assert.ok(keys.has('w'));
  emit('touchend',{touches:[]});
  assert.equal(pointers.size,0);
});

test('capture failure, silent loss and reused IDs leave controls available', () => {
  const {down,emit,node,captured,stick,pointers,checkCaptures} = controls();
  const pad = node('stick'), capture = pad.setPointerCapture;
  pad.setPointerCapture = () => { throw new Error('Contact ended'); };
  down('stick',2);
  assert.equal(stick.pointer,null);
  pad.setPointerCapture = capture;
  down('stick',3);
  down('scene',4);
  captured.clear();
  checkCaptures();
  assert.equal(stick.pointer,null);
  assert.equal(pointers.size,0);
  down('scene',4);
  down('stick',4);
  emit('lostpointercapture',{target:node('scene'),pointerId:4});
  assert.equal(stick.z,-1);
  assert.equal(pointers.size,0);
  down('stick',4,55,100);
  assert.equal(stick.z,1);
  captured.delete(4);
  emit('lostpointercapture',{target:pad,pointerId:4});
  assert.equal(stick.pointer,null);
});

test('mouse drags survive touch cleanup and page transitions clear all held input', () => {
  const {down,emit,document,stick,pointers,keys} = controls();
  for (const type of ['pagehide','blur','visibilitychange']) {
    down('scene',1,40,40,'mouse');
    emit('touchend',{touches:[]});
    assert.ok(pointers.has(1));
    down('stick',2);
    keys.add('w');
    document.hidden = type === 'visibilitychange';
    emit(type);
    assert.equal(stick.pointer,null);
    assert.equal(pointers.size,0);
    assert.equal(keys.size,0);
  }
});
