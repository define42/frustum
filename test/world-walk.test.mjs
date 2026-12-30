import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const source = ['avatar','walk'].map(name =>
  readFileSync(new URL('../client/' + name + '.mjs', import.meta.url), 'utf8')
).join('\n');
const rad = Math.PI / 180;
const near = (actual, expected) => assert.ok(Math.abs(actual - expected) < 1e-5,
  `expected ${expected}, got ${actual}`);

// Exercise the bundled walking and animation code with an optional wall
// blocking Z. Record both the movement request and the rendered pose.
function walker({yaw = 0, wall = false, multiplayer = false, first = false} = {}) {
  const view = {yaw, pitch:0};
  let x = 0, z = 0, distance = 0, time = 0, input, pose;
  function step(dx, dz, jump, sprint) {
    input = {dx, dz, jump, sprint};
    if (wall) dz = 0;
    x += dx/60;
    z += dz/60;
    distance += Math.hypot(dx,dz)/60;
    return { position:[x,0,z], velocity:[dx,0,dz], grounded:true, distance, respawns:0 };
  }
  const scope = {
    view, rad, first, keys:new Set(), dirty:true, document:{hidden:false},
    canvas:{clientWidth:1000}, $:()=>({open:false}),
    clamp:(n,min,max)=>Math.min(max,Math.max(min,n)),
    api:{tick_duration:()=>1/60, step_player:step}, read:state=>state,
    online:multiplayer ? {move:step} : null,
    renderer:{avatar(id,x,y,z,yaw,weights,remote,hipTurn) {
      pose = {yaw, hipTurn, weights:[...weights]};
    }},
  };
  const controls = runInNewContext(source + `
    player = {distance:0, respawns:0, grounded:true};
    poseRenderer = renderer;
    avatar = createAvatar(api);
    avatar.visible = true;
    firstPerson = first;
    accumulator = lastPose = 0;
    ({stick, turnCamera, advancePlayer, avatar})
  `, scope);
  function hold(right = 0, down = 0, ticks = 60) {
    for (let i=0; i<ticks; i++) {
      controls.advancePlayer(1/60, time += 1000/60, right, down);
      controls.avatar.draw(false);
      scope.dirty = false;
    }
    return {pose, input};
  }
  return {view, hold, stick:controls.stick, drag:controls.turnCamera};
}

test('a slight wall slide turns the legs while the gaze and chase camera stay steady', () => {
  const {view, hold, stick} = walker({wall:true, yaw:-1});
  stick.z = -1;
  const {pose, input} = hold();
  assert.ok(view.x > 0 && view.z === 0);
  near(input.dx, Math.sin(rad));
  near(input.dz, -Math.cos(rad));
  near(view.yaw, -1);
  near(pose.yaw, Math.PI - rad);
  near(pose.yaw + pose.hipTurn, Math.PI/2);
  stick.z = 0;
  near(hold().pose.hipTurn, 0);
});

test('strafe and reverse never steer the camera or turn the head around', () => {
  const {view, hold, stick} = walker();
  stick.x = .5;
  const {input, pose} = hold();
  near(input.dx, .5);
  near(input.dz, 0);
  assert.equal(input.sprint, false);
  near(pose.hipTurn, -Math.PI/2);
  stick.x = 0;
  const back = hold(0, 1);
  near(back.input.dz, 1);
  near(back.pose.hipTurn, 0);
  near(back.pose.yaw, Math.PI);
  near(view.yaw, 0);
});

test('backpedaling runs the walking poses in reverse and stops on release', () => {
  const {hold} = walker();
  // At one stud per second, 33 ticks advance exactly one of eight poses.
  hold(0, 0, 1);
  const reverse = hold(0, 1, 33).pose;
  assert.ok(reverse.weights[7] > .99);
  const forward = hold(0, -1, 33).pose;
  assert.ok(forward.weights[0] > .99);
  const idle = hold().pose;
  assert.ok(idle.weights.slice(0, 8).every(w => w < .01));
});

for (const first of [false, true]) {
  test(`held joystick and keyboard follow a drag immediately in ${first ? 'first person' : 'chase'}`, () => {
    const {view, hold, drag, stick} = walker({multiplayer:true, first});
    stick.z = -1;
    near(hold().input.dz, -1);
    drag(325, 0);
    const {input} = hold(0, 0, 1);
    near(input.dx, 1);
    near(input.dz, 0);
    assert.equal(input.sprint, true);
    stick.z = 0;
    const diagonal = hold(1, -1).input;
    near(diagonal.dx, Math.SQRT1_2);
    near(diagonal.dz, Math.SQRT1_2);
    near(view.yaw, -90);
  });
}
