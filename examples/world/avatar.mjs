// A session shares one type-42 mesh and one set of poses across all players.
const avatarMeshes = new WeakMap();
const jackets = [
  0xff4734, 0x2592ff, 0x53ce76, 0xb271ff, 0xffbd20, 0x17c6c5,
  0xff519c, 0x6a68ff, 0xb3da36, 0xff792f, 0xd252db, 0x76d6ff,
];

function avatarGeometry(api) {
  if (avatarMeshes.has(api)) return avatarMeshes.get(api);
  const geometry = new THREE.BufferGeometry();
  const targets = geometry.morphAttributes;
  targets.position = [];
  targets.normal = [];
  for (let frame = 0; frame < 14; frame++) {
    const ptr = api.avatar_mesh(frame);
    const bytes = new Uint8Array(api.memory.buffer, ptr, api.output_len());
    if (!bytes.length || bytes.length % 108) throw new Error('Invalid explorer mesh');
    // Rust reuses the output buffer. Retain the colours only for the base pose.
    const data = new Float32Array(bytes.slice().buffer);
    const attribute = offset => {
      const values = new Float32Array(data.length / 3);
      for (let i = offset, j = 0; i < data.length; i += 9) {
        values[j++] = data[i];
        values[j++] = data[i + 1];
        values[j++] = data[i + 2];
      }
      return new THREE.BufferAttribute(values, 3);
    };
    if (frame === 0) {
      geometry.setAttribute('position', attribute(0));
      geometry.setAttribute('normal', attribute(3));
      geometry.setAttribute('color', attribute(6));
    } else {
      targets.position.push(attribute(0));
      targets.normal.push(attribute(3));
    }
  }
  // Identify the two fabric colours from avatar.rs once. The face, compass,
  // gloves and boots keep their original colours for every player.
  const colors = geometry.getAttribute('color');
  const cloth = new Uint8Array(colors.count);
  const color = new THREE.Color();
  for (let i = 0; i < cloth.length; i++) {
    const rgb = color.fromBufferAttribute(colors, i).getHex();
    cloth[i] = rgb === jackets[0] ? 1 : rgb === 0xff9827 ? 2 : 0;
  }
  geometry.setAttribute('cloth', new THREE.BufferAttribute(cloth, 1));
  avatarMeshes.set(api, geometry);
  return geometry;
}

function createAvatar(api) {
  const geometry = avatarGeometry(api);
  const material = new THREE.MeshStandardMaterial({ vertexColors: true, roughness: .6 });
  const jacket = new THREE.Color(jackets[0]);
  const sleeve = new THREE.Color(0xff9827);
  material.onBeforeCompile = shader => {
    shader.uniforms.jacket = { value: jacket };
    shader.uniforms.sleeve = { value: sleeve };
    shader.vertexShader = 'attribute float cloth; uniform vec3 jacket, sleeve;\n' +
      shader.vertexShader.replace('#include <color_vertex>', `#include <color_vertex>
        if (cloth > .5) vColor.rgb = cloth < 1.5 ? jacket : sleeve;`);
  };
  const object = new THREE.Mesh(geometry, material);
  object.receiveShadow = true;
  const weights = object.morphTargetInfluences;
  let last = 0, stride = 0, air = 0, offset = 0;

  function setPlayerId(id = 1) {
    if (jackets[id - 1]) jacket.setHex(jackets[id - 1]);
    else jacket.setHSL((id * .618034) % 1, .83, .55, THREE.SRGBColorSpace);
    if (id === 1) sleeve.setHex(0xff9827);
    else sleeve.copy(jacket).offsetHSL(.04, -.12, .13);
    offset = (id - 1) * 1.7;
    return jacket;
  }

  function update(distance, grounded, verticalSpeed, moving, time = performance.now()) {
    const now = time / 1000;
    const dt = THREE.MathUtils.clamp(now - last, 0, .1);
    last = now;
    stride = THREE.MathUtils.damp(stride, moving ? 1 : 0, 25, dt);
    air = THREE.MathUtils.damp(air, grounded ? 0 : 1, 25, dt);
    weights.fill(0);

    // Two 2.2-stud steps per cycle. Keep the planted boot in sync with travel
    // at both walking and sprinting speeds, independent of the render rate.
    const phase = (distance % 4.4) * 8 / 4.4;
    const i = Math.floor(phase), t = phase - i;
    weights[i] = (1 - air) * stride * (1 - t);
    weights[(i + 1) % 8] = (1 - air) * stride * t;

    // Launch, reach at the apex, then bring the hands forward for landing.
    const speed = THREE.MathUtils.clamp(verticalSpeed / 19.5, -1, 1);
    weights[8] = air * Math.max(0, speed);
    weights[9] = air * (1 - Math.abs(speed));
    weights[10] = air * Math.max(0, -speed);

    // At rest occasionally turn the head, leaving the remaining weight neutral.
    const glance = Math.sin(now * .85 + offset) ** 5;
    weights[glance > 0 ? 11 : 12] = (1 - air) * (1 - stride) * Math.abs(glance);
  }
  return { object, update, setPlayerId };
}

function avatarLabel(id, color) {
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
  ctx.fillStyle = color.getStyle();
  ctx.beginPath();
  ctx.arc(13, h / 2, 4.5, 0, Math.PI * 2);
  ctx.fill();
  ctx.fillStyle = '#f9fff9';
  ctx.fillText(name, 22, 17);
  const map = new THREE.CanvasTexture(canvas);
  map.colorSpace = THREE.SRGBColorSpace;
  const label = new THREE.Sprite(new THREE.SpriteMaterial({
    map, depthTest: true, depthWrite: false, sizeAttenuation: false, fog: false,
  }));
  label.center.set(.5, 0);
  label.position.y = 6.05;
  // Keep the label legible through lens and window changes. Depth testing
  // lets a wall occlude it like any other object in the street.
  const point = new THREE.Vector3();
  label.onBeforeRender = (renderer, scene, camera) => {
    point.setFromMatrixPosition(label.matrixWorld);
    const range = point.distanceTo(camera.position);
    label.material.opacity = 1 - THREE.MathUtils.smoothstep(range, 60, 90);
    const pixel = 2 / (renderer.domElement.clientHeight * camera.projectionMatrix.elements[5]);
    label.scale.set(w * pixel, h * pixel, 1);
    label.updateMatrixWorld();
  };
  return label;
}

function createCrowd(api, scene) {
  const others = new Map();
  // Equal endpoints stay bit-identical, so stationary snapshots can skip draws.
  const lerp = (a, b, t) => a + (b - a) * t;
  let generation = 0, changed = false;

  function remove(id, entry) {
    scene.remove(entry.avatar.object);
    entry.label.material.map.dispose();
    entry.label.material.dispose();
    entry.avatar.object.material.dispose();
    others.delete(id);
    changed = true;
  }

  function clear() {
    for (const [id, entry] of others) remove(id, entry);
  }

  function sync(players, localId) {
    const time = performance.now();
    generation++;
    for (const state of players) {
      if (state.id === localId) continue;
      let entry = others.get(state.id);
      if (!entry) {
        const avatar = createAvatar(api);
        const label = avatarLabel(state.id, avatar.setPlayerId(state.id));
        avatar.object.add(label);
        avatar.object.visible = false;
        scene.add(avatar.object);
        entry = { avatar, label, samples: [], lastPose: -Infinity };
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
      if (entry.generation !== generation) remove(id, entry);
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
      const t = THREE.MathUtils.clamp((time - a.time) / Math.max(1, b.time - a.time), 0, 1);
      const from = a.state, to = b.state;
      const x = lerp(from.position[0], to.position[0], t) - cx * 64;
      const z = lerp(from.position[2], to.position[2], t) - cz * 64;
      const { object } = avatar;
      if (Math.abs(x - 32) > 176 || Math.abs(z - 32) > 176) {
        redraw ||= object.visible;
        object.visible = false;
        continue;
      }
      const y = lerp(from.position[1], to.position[1], t) + .14;
      const turn = to.yaw - from.yaw;
      const yaw = Math.PI + from.yaw + Math.atan2(Math.sin(turn), Math.cos(turn)) * t;
      const p = object.position;
      if (object.visible && p.x === x && p.y === y && p.z === z &&
          object.rotation.y === yaw && now - entry.lastPose < 200) continue;
      object.visible = true;
      p.set(x, y, z);
      object.rotation.y = yaw;
      const state = t < .5 ? from : to;
      const moving = Math.hypot(state.velocity[0], state.velocity[2]) > .1;
      avatar.update(lerp(from.distance, to.distance, t), state.grounded,
        lerp(from.velocity[1], to.velocity[1], t), moving, now);
      entry.lastPose = now;
      redraw = true;
    }
    return redraw;
  }

  return { sync, draw, clear };
}
