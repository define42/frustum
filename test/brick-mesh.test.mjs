import assert from 'node:assert/strict';
import test from 'node:test';
import { encodeBrickId, IOR_VALUES, ROUGHNESS_VALUES } from '../src/brick-id.mjs';
import { createBrickMaterial, createBrickMesh } from '../src/brick-mesh.mjs';
import { createFrustumBrickGeometry } from '../src/frustum-brick.mjs';

test('roughness and IOR use stable lookup tables with finer steps for polished surfaces', () => {
  assert.ok(Object.isFrozen(ROUGHNESS_VALUES));
  assert.ok(Object.isFrozen(IOR_VALUES));
  assert.deepEqual(ROUGHNESS_VALUES, [
    0, 0.01, 0.02, 0.05, 0.08, 0.12, 0.15, 0.20, 0.25, 0.30, 0.35, 0.40, 0.50, 0.65, 0.80, 1,
  ]);
  assert.deepEqual(IOR_VALUES, [null, 1, 1.33, 1.49, 1.5, 1.52, 1.59, 1.65, 1.77, 2, 2.33]);
});

test('each code independently controls the corresponding Three.js property', () => {
  const baseline = { roughness: 6, metalness: 3, transmission: 9, iorCode: 2, opacity: 12, emission: 4 };
  for (const name of Object.keys(baseline)) {
    const levels = name === 'iorCode' ? IOR_VALUES.length : 16;
    for (let code = 0; code < levels; code++) {
      const options = { ...baseline, [name]: code };
      const id = encodeBrickId(2, 4, 'quad', '#0080FF', options);
      const material = createBrickMaterial(id);
      assert.ok(material.isMeshPhysicalMaterial);
      assert.equal(material.color.getHex(), 0x0080ff);
      assert.equal(material.roughness, ROUGHNESS_VALUES[options.roughness]);
      assert.equal(material.metalness, options.metalness / 15);
      assert.equal(material.transmission, options.transmission / 15);
      assert.equal(material.ior, IOR_VALUES[options.iorCode] ?? 1.5);
      assert.equal(material.emissiveIntensity, 2 * options.emission / 15);
      assert.equal(material.emissive.getHex(), options.emission ? 0x0080ff : 0);
      assert.equal(material.opacity, options.opacity / 15);
      assert.equal(material.transparent, options.opacity < 15);
      assert.equal(material.depthWrite, options.opacity === 15);
      assert.equal(material.visible, options.opacity > 0);
    }
  }
});

test('gold, aluminium, glass and crystal share the same 2×4 Full geometry', () => {
  const reference = createFrustumBrickGeometry(2, 4, { height: 'full' });
  for (const [id, color, roughness, metalness, transmission, ior] of [
    [0x6F40F0FFD7007061n, 0xffd700, 0.20, 1, 0, 1.50],
    [0x6F40F0C0C0C0A061n, 0xc0c0c0, 0.35, 1, 0, 1.50],
    [0x6F400FFFFFFF5061n, 0xffffff, 0.12, 0, 1, 1.50],
    [0x6F700FFFFFFF2061n, 0xffffff, 0.02, 0, 1, 1.65],
  ]) {
    const { geometry, material } = createBrickMesh(id);
    assert.deepEqual(geometry.attributes.position.array, reference.attributes.position.array);
    assert.equal(material.color.getHex(), color);
    assert.equal(material.roughness, roughness);
    assert.equal(material.metalness, metalness);
    assert.equal(material.transmission, transmission);
    assert.equal(material.ior, ior);
    assert.equal(material.emissiveIntensity, 0);
    assert.equal(material.opacity, 1);
    assert.equal(material.transparent, false);
    assert.equal(material.depthWrite, true);
  }
});

test('a rotated footprint and Quad height reach the mesh even with all material codes set', () => {
  const { geometry } = createBrickMesh(0x6FAFFFFF0000F423n);
  const reference = createFrustumBrickGeometry(4, 2, { height: 'quad' });
  assert.deepEqual(geometry.attributes.position.array, reference.attributes.position.array);
});

test('emission follows the base color, including explicit black and omitted color', () => {
  for (const color of [undefined, 0, 0x123456]) {
    const id = encodeBrickId(1, 1, 'quad', color, { emission: 15 });
    const { material } = createBrickMesh(id, 0xabcdef);
    assert.equal(material.color.getHex(), color ?? 0xabcdef);
    assert.equal(material.emissive.getHex(), color ?? 0xabcdef);
    assert.equal(material.emissiveIntensity, 2);
    assert.equal(createBrickMaterial(id).emissive.getHex(), color ?? 0xd92323);
  }
});

test('both rendering helpers reject old IDs and reserved IOR codes', () => {
  for (const id of [0x5F701FFFFFFF0061n, 0x6FB00FFFFFFF2061n]) {
    assert.throws(() => createBrickMaterial(id), RangeError);
    assert.throws(() => createBrickMesh(id), RangeError);
  }
});
