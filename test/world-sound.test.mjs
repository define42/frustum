import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { runInNewContext } from 'node:vm';

const source = readFileSync(new URL('../client/sound.mjs',import.meta.url),'utf8');

function audio(saved) {
  const events = {}, toggle = {}, sounds = [], buffers = [];
  const preferences = new Map([['frustum.footsteps',saved]]);
  const context = {
    state:'running', sampleRate:48000,
    createBuffer(channels,length) {
      const samples = new Float32Array(length);
      buffers.push(samples);
      return { samples, getChannelData:()=>samples };
    },
    createBufferSource() {
      return {playbackRate:{},connect(gain){this.gain=gain},start(){sounds.push(this)}};
    },
    createGain() {return {gain:{},connect(node){this.output=node;return node}};},
    createStereoPanner() {return {pan:{},connect(){}};},
  };
  const controls = {footsteps:toggle,guide:{open:false},frameReport:{open:false}};
  const page = {
    $:id=>controls[id],
    player:{position:[4,0,4]}, view:{x:4,z:4,yaw:0}, rad:Math.PI/180,
    document:{hidden:false}, addEventListener:(event,fn)=>{events[event]=fn;},
    window:{AudioContext:class {constructor(){return context;}}},
    localStorage:{getItem:key=>preferences.get(key),setItem:(key,value)=>preferences.set(key,value)},
  };
  const audio = runInNewContext(source+'\nsetupFootsteps()',page);
  return {...audio,events,toggle,sounds,buffers,page,preferences};
}

test('footsteps wait for a gesture, reuse dry and wet samples, and respect saved mute',()=>{
  const {events,toggle,sounds,buffers,play,page,preferences} = audio('off');
  const velocity = [8,0,0];
  events.keydown();
  play(velocity,0);
  assert.equal(buffers.length,0);
  toggle.checked=true;
  toggle.onchange();
  events.pointerdown();
  assert.equal(buffers.length,2);
  play(velocity,0);
  play(velocity,-1);
  assert.deepEqual(sounds.map(s=>s.buffer.samples),buffers);
  for (const samples of buffers) {
    assert.ok(samples.every(x=>Number.isFinite(x) && Math.abs(x)<1.5));
    assert.ok(samples.some(x=>Math.abs(x)>.1));
  }
  play(velocity,-5);
  play([0,0,0],0);
  page.document.hidden=true;
  play(velocity,0);
  page.document.hidden=false;
  page.$('frameReport').open=true;
  play(velocity,0,[7,4]);
  page.$('frameReport').open=false;
  toggle.checked=false;
  toggle.onchange();
  play(velocity,0);
  assert.equal(preferences.get('frustum.footsteps'),'off');
  assert.equal(sounds.length,2);
});

test('nearby contacts pan relative to gaze and fade with distance',()=>{
  const {events,play,sounds,page} = audio();
  events.touchend();
  play([8,0,0],0,[7,4]);
  page.view.yaw=180;
  play([8,0,0],0,[19,4]);
  play([8,0,0],0,[27,4]);
  assert.equal(sounds.length,2);
  assert.ok(sounds[0].gain.gain.value > sounds[1].gain.gain.value);
  assert.equal(sounds[0].gain.output.pan.value,1);
  assert.equal(sounds[1].gain.output.pan.value,-1);
});
