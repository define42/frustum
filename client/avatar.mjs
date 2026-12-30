// A session shares one type-42 mesh and one set of poses across all players.
let poseRenderer;
// Label swatches match the linear jacket colours in frustum-renderer/src/avatar.rs.
const jackets = [
  0xff4734, 0x2592ff, 0x53ce76, 0xb271ff, 0xffbd20, 0x17c6c5,
  0xff519c, 0x6a68ff, 0xb3da36, 0xff792f, 0xd252db, 0x76d6ff,
];

function createAvatar(api) {
  if (poseRenderer !== renderer) {
    for (let frame = 0; frame < 14; frame++) {
      const ptr = frame === 0 ? api.avatar_neutral() : api.avatar_mesh(frame);
      const bytes = new Uint8Array(api.memory.buffer, ptr, api.output_len());
      if (!bytes.length || bytes.length % (frame === 0 ? 120 : 108)) throw new Error('Invalid explorer mesh');
      // Wasm returns bytes, which need not be aligned to a float boundary.
      renderer.pose(frame, new Float32Array(bytes.slice().buffer), frame === 0);
    }
    poseRenderer = renderer;
  }
  const weights = new Float32Array(13);
  let id = 1, last = 0, stride = 0, air = 0;
  let hipTurn = 0, reversing = false, previousDistance, phase = 0;
  const body = { settling: false, x: 0, y: 0, z: 0, yaw: 0, visible: false, update, setPlayerId, draw };

  function setPlayerId(value = 1) {
    id = value;
  }

  function draw(remote) {
    if (body.visible) renderer.avatar(id, body.x, body.y, body.z, body.yaw, weights, remote, hipTurn);
  }

  function update(distance, grounded, [vx, verticalSpeed, vz], moving, time = performance.now()) {
    const now = time / 1000;
    const dt = clamp(now - last, 0, .1);
    last = now;
    const ease = 1 - Math.exp(-25 * dt);
    stride += ((moving ? 1 : 0) - stride) * ease;
    air += ((grounded ? 0 : 1) - air) * ease;
    weights.fill(0);

    // Aim the legs along the actual slide while the head follows the view.
    // Backpedal for rearward motion. Leave a margin around a pure strafe
    // so small corrections near 90 degrees cannot flip the hips each frame.
    let turn = 0;
    if (moving && grounded && (vx || vz)) {
      const c = Math.cos(body.yaw), s = Math.sin(body.yaw);
      const forward = vx*s + vz*c, sideways = vx*c - vz*s;
      reversing = forward < -Math.hypot(vx,vz) * (reversing ? .05 : .25);
      turn = reversing ? Math.atan2(-sideways,-forward) : Math.atan2(sideways,forward);
    } else {
      reversing = false;
    }
    hipTurn += (turn - hipTurn) * ease;
    body.settling = stride > .01 || Math.abs(hipTurn) > .01;

    // Advance the same two 2.2-stud steps in reverse without a phase jump.
    const delta = Math.max(0, distance - (previousDistance ?? distance));
    previousDistance = distance;
    phase = (phase + (reversing ? -1 : 1) * (delta % 4.4) * 8 / 4.4 + 8) % 8;
    const i = Math.floor(phase), t = phase - i;
    weights[i] = (1 - air) * stride * (1 - t);
    weights[(i + 1) % 8] = (1 - air) * stride * t;

    // Launch, reach at the apex, then bring the hands forward for landing.
    const speed = clamp(verticalSpeed / 19.5, -1, 1);
    weights[8] = air * Math.max(0, speed);
    weights[9] = air * (1 - Math.abs(speed));
    weights[10] = air * Math.max(0, -speed);

    // At rest occasionally turn the head, leaving the remaining weight neutral.
    const glance = Math.sin(now * .85 + (id - 1) * 1.7) ** 5;
    weights[glance > 0 ? 11 : 12] = (1 - air) * (1 - stride) * Math.abs(glance);
  }
  return body;
}

function drawAvatars() {
  // Exploring detaches the camera. In a shared session the server still
  // keeps our character at the last authoritative position.
  if (!player && online?.self && avatar) {
    const self = online.self;
    avatar.x = self.position[0] - 64 * Math.floor(view.x / 64);
    avatar.y = self.position[1] + .14;
    avatar.z = self.position[2] - 64 * Math.floor(view.z / 64);
    avatar.yaw = Math.PI + self.yaw;
    avatar.visible = Math.abs(avatar.x - 32) <= 176 && Math.abs(avatar.z - 32) <= 176;
    avatar.update(self.distance, self.grounded, self.velocity, false);
  }
  avatar?.draw(false);
  online?.crowd.render();
}

function avatarLabel(id) {
  const canvas = document.createElement('canvas');
  const ctx = canvas.getContext('2d');
  const font = '650 12px Inter, system-ui, sans-serif';
  const name = 'Player ' + id;
  ctx.font = font;
  const w = Math.ceil(ctx.measureText(name).width) + 35, h = 26;
  canvas.width = w * 3;
  canvas.height = h * 3;
  ctx.scale(3, 3);
  ctx.font = font;
  ctx.fillStyle = '#142324ef';
  ctx.strokeStyle = '#ffffff6b';
  ctx.beginPath();
  ctx.roundRect(.5, .5, w - 1, h - 1, h / 2);
  ctx.fill();
  ctx.stroke();
  ctx.fillStyle = jackets[id - 1]
    ? '#' + jackets[id - 1].toString(16).padStart(6, '0')
    : 'hsl(' + (id * .618034 % 1) * 360 + ' 83% 55%)';
  ctx.beginPath();
  ctx.arc(13, h / 2, 4.5, 0, Math.PI * 2);
  ctx.fill();
  ctx.fillStyle = '#f9fff9';
  ctx.fillText(name, 22, 17);
  const pixels = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
  renderer.label(id, w, h, new Uint8Array(pixels.buffer));
}

function createCrowd(api) {
  const others = new Map();
  // Equal endpoints stay bit-identical, so stationary snapshots can skip draws.
  const lerp = (a, b, t) => a + (b - a) * t;
  let generation = 0, changed = false;

  function remove(id) {
    renderer.removeLabel(id);
    others.delete(id);
    changed = true;
  }

  function clear() {
    for (const id of others.keys()) remove(id);
  }

  function sync(players, localId) {
    const time = performance.now();
    generation++;
    for (const state of players) {
      if (state.id === localId) continue;
      let entry = others.get(state.id);
      if (!entry) {
        const avatar = createAvatar(api);
        avatar.setPlayerId(state.id);
        avatarLabel(state.id);
        entry = { avatar, samples: [], lastPose: -Infinity };
        others.set(state.id, entry);
      }
      entry.generation = generation;
      const samples = entry.samples;
      const last = samples.at(-1);
      if (last && (last.state.respawns !== state.respawns || time - last.time > 250)) {
        samples.length = 0;
      }
      samples.push({ time, state });
      if (samples.length > 4) samples.shift();
    }
    for (const [id, entry] of others) {
      if (entry.generation !== generation) remove(id);
    }
  }

  function draw(cx, cz, now) {
    // Display slightly more than one 20 Hz snapshot behind the server. Keep
    // the same clock for travel, joint motion and shortest-arc turns.
    const time = now - 75;
    let redraw = changed;
    changed = false;
    for (const entry of others.values()) {
      const { samples, avatar } = entry;
      while (samples.length > 1 && samples[1].time <= time) samples.shift();
      const a = samples[0], b = samples[1] || a;
      const t = clamp((time - a.time) / Math.max(1, b.time - a.time), 0, 1);
      const from = a.state, to = b.state;
      const x = lerp(from.position[0], to.position[0], t) - cx * 64;
      const z = lerp(from.position[2], to.position[2], t) - cz * 64;
      if (Math.abs(x - 32) > 176 || Math.abs(z - 32) > 176) {
        redraw ||= avatar.visible;
        avatar.visible = false;
        continue;
      }
      const y = lerp(from.position[1], to.position[1], t) + .14;
      const turn = to.yaw - from.yaw;
      const yaw = Math.PI + from.yaw + Math.atan2(Math.sin(turn), Math.cos(turn)) * t;
      if (avatar.visible && avatar.x === x && avatar.y === y && avatar.z === z &&
          avatar.yaw === yaw && !avatar.settling && now - entry.lastPose < 200) continue;
      avatar.visible = true;
      avatar.x = x;
      avatar.y = y;
      avatar.z = z;
      avatar.yaw = yaw;
      const state = t < .5 ? from : to;
      const moving = Math.hypot(state.velocity[0], state.velocity[2]) > .1;
      avatar.update(lerp(from.distance, to.distance, t), state.grounded,
        [state.velocity[0], lerp(from.velocity[1], to.velocity[1], t), state.velocity[2]], moving, now);
      entry.lastPose = now;
      redraw = true;
    }
    return redraw;
  }

  function render() {
    for (const entry of others.values()) entry.avatar.draw(true);
  }

  return { sync, draw, render, clear };
}
