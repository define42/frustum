import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';
import {runInNewContext} from 'node:vm';

const source = readFileSync(new URL('../client/performance.mjs',import.meta.url),'utf8');

function activeAfter(initial,change) {
  const browser = {
    performance:{now:()=>0}, view:{x:4,z:36,pitch:0,yaw:25,span:215},
    player:{position:[4,3,36]}, firstPerson:false, armLength:19, lens:1, overview:()=>false,
    canvas:{dataset:{backend:'webgpu'}}, renderer:{renderWidth:1536,renderHeight:1152,samples:4,shadowTriangles:0},
    navigator:{maxTouchPoints:5}, innerWidth:1024, innerHeight:768, devicePixelRatio:2,
    anchor:{bricks:42000,instances:24000}, cache:{size:25}, ...initial,
  };
  const create = runInNewContext(source+'\ncreateReporter',browser);
  let active;
  const sampler = create(2000,'1700000000000-0123456789abcdef',stats => { active = stats.active; });
  sampler.begin(10);
  const counts = {cameraTriangles:100,shadowTriangles:0,cachedTriangles:0,diagnosticTriangles:0};
  sampler.frame(10,15,true,counts);
  change(browser,sampler);
  sampler.begin(500);
  sampler.frame(500,505,true,counts);
  sampler.begin(2000);
  return active;
}

test('zoom counts as activity only for the camera being rendered', () => {
  assert.equal(activeAfter({},b => b.armLength *= .72),true);
  assert.equal(activeAfter({firstPerson:true},b => b.lens *= .72),true);
  assert.equal(activeAfter({player:null},b => b.view.span *= .72),true);
  assert.equal(activeAfter({},b => b.lens *= .72),false);
  assert.equal(activeAfter({firstPerson:true},b => b.armLength *= .72),false);
});

test('changing camera mode counts even without turning or moving', () => {
  assert.equal(activeAfter({},b => b.firstPerson = true),true);
  assert.equal(activeAfter({player:null},b => b.overview = () => true),true);
});

test('a chase camera recovering from a wall remains active after the player stops', () => {
  assert.equal(activeAfter({},()=>{}),false);
  assert.equal(activeAfter({},(_,sampler)=>sampler.cameraMoving()),true);
});

test('buoyancy settling is idle while a vertical swim or a turn is active', () => {
  const afloat = () => ({player:{position:[4,-4.000000124742015,36]}});
  assert.equal(activeAfter(afloat(),b => b.player.position[1] = -4),false);
  assert.equal(activeAfter(afloat(),b => b.player.position[1] = -4.01),true);
  assert.equal(activeAfter(afloat(),b => b.view.yaw += 1),true);
});
