// All poses share the same type-42 topology. Upload them once and animate only
// the blend weights, including in the shadow pass.
function createAvatar(api) {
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
  const material = new THREE.MeshStandardMaterial({ vertexColors: true, roughness: .6 });
  const object = new THREE.Mesh(geometry, material);
  object.castShadow = object.receiveShadow = true;
  const weights = object.morphTargetInfluences;
  let last = 0, stride = 0, air = 0;

  function update(distance, grounded, verticalSpeed, moving) {
    const now = performance.now() / 1000;
    const dt = Math.min(now - last, .1);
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
    const glance = Math.sin(now * .85) ** 5;
    weights[glance > 0 ? 11 : 12] = (1 - air) * (1 - stride) * Math.abs(glance);
  }
  return { object, update };
}
