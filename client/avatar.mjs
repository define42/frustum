// A session shares one type-42 mesh and one set of poses across all players.
let poseRenderer;
// Label swatches match the linear jacket colours in frustum-renderer/src/avatar.rs.
const jackets = [
  0xff4734, 0x2592ff, 0x53ce76, 0xb271ff, 0xffbd20, 0x17c6c5,
  0xff519c, 0x6a68ff, 0xb3da36, 0xff792f, 0xd252db, 0x76d6ff,
];

function createAvatar(api) {
  if (poseRenderer !== renderer) {
    for (let frame = 0; frame < 16; frame++) {
      const ptr = frame === 0 ? api.avatar_neutral() : api.avatar_mesh(frame);
      const bytes = new Uint8Array(api.memory.buffer, ptr, api.output_len());
      if (!bytes.length || bytes.length % (frame === 0 ? 120 : 108)) throw new Error('Invalid explorer mesh');
      // Wasm returns bytes, which need not be aligned to a float boundary.
      renderer.pose(frame, new Float32Array(bytes.slice().buffer), frame === 0);
    }
    poseRenderer = renderer;
  }
  const gait = new wasm_bindgen.AvatarGait();
  let id = 1;
  const body = {
    settling: false, x: 0, y: 0, z: 0, yaw: 0, visible: false,
    get footfall() { return gait.footfall; },
    setPlayerId(value = 1) { id = value; },
    draw(remote) {
      if (body.visible) renderer.animated_avatar(id, body.x, body.y, body.z, body.yaw, gait, remote);
    },
    update(distance, grounded, [vx, vy, vz], moving, feet, time = performance.now()) {
      body.settling = gait.update(id, body.yaw, distance, grounded, vx, vy, vz, moving, feet, time);
    },
    free() { gait.free(); },
  };
  return body;
}

function drawAvatars() {
  // Exploring detaches the camera. In a shared session the server still
  // keeps our character at the last authoritative position.
  if (!player && online?.self && avatar) {
    const self = online.self;
    avatar.x = self.position[0] - 64 * Math.floor(view.x / 64);
    avatar.y = self.position[1] + self.soleLift;
    avatar.z = self.position[2] - 64 * Math.floor(view.z / 64);
    avatar.yaw = Math.PI + self.yaw;
    avatar.visible = Math.abs(avatar.x - 32) <= 176 && Math.abs(avatar.z - 32) <= 176;
    avatar.update(self.distance, self.grounded, self.velocity, false, self.position[1]);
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
    others.get(id).avatar.free();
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
        entry = { avatar, samples: [], velocity: [0,0,0], lastPose: -Infinity };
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
      const { samples, avatar, velocity } = entry;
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
      const feet = lerp(from.position[1], to.position[1], t);
      const y = feet + lerp(from.soleLift, to.soleLift, t);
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
      velocity[0] = state.velocity[0];
      velocity[1] = lerp(from.velocity[1], to.velocity[1], t);
      velocity[2] = state.velocity[2];
      const moving = Math.hypot(velocity[0], velocity[2]) > .1;
      avatar.update(lerp(from.distance, to.distance, t), state.grounded, velocity, moving, feet, now);
      if (state.grounded && avatar.footfall) footsteps?.play(velocity, feet, [x + cx*64, z + cz*64]);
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
