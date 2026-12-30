import assert from 'node:assert/strict';
import test from 'node:test';
import { Box3, Vector3 } from 'three';
import {
  CONVEX_CORNER, CONVEX_INVERTED_SLOPE, encodeBrickId, INVERTED_INNER_CORNER, INVERTED_SLOPE, IOR_VALUES, ROUGHNESS_VALUES, TILE,
} from '../src/brick-id.mjs';
import { createBrickMaterial, createBrickMesh } from '../src/brick-mesh.mjs';
import { createFrustumBrickGeometry, SUPPORTED_SHAPES } from '../src/frustum-brick.mjs';

test('roughness and IOR use stable lookup tables with finer steps for polished surfaces', () => {
  assert.ok(Object.isFrozen(ROUGHNESS_VALUES));
  assert.ok(Object.isFrozen(IOR_VALUES));
  assert.deepEqual(ROUGHNESS_VALUES, [
    0, 0.01, 0.02, 0.05, 0.08, 0.12, 0.15, 0.20, 0.25, 0.30, 0.35, 0.40, 0.50, 0.65, 0.80, 1,
  ]);
  assert.deepEqual(IOR_VALUES, [1, 1.33, 1.49, 1.5, 1.52, 1.59, 1.65, 2.33]);
});

test('each code independently controls the corresponding Three.js property', () => {
  const baseline = { roughness: 6, metalness: 1, transmission: 3, iorCode: 2, opacity: 6, emission: 4 };
  const levels = { metalness: 2, iorCode: IOR_VALUES.length, roughness: 16, opacity: 8, emission: 8, transmission: 8 };
  for (const name of Object.keys(baseline)) {
    for (let code = 0; code < levels[name]; code++) {
      const options = { ...baseline, [name]: code };
      const id = encodeBrickId(2, 4, 'quad', '#0080FF', options);
      const material = createBrickMaterial(id);
      assert.ok(material.isMeshPhysicalMaterial);
      assert.equal(material.color.getHex(), 0x0082ff);
      assert.equal(material.roughness, ROUGHNESS_VALUES[options.roughness]);
      assert.equal(material.metalness, options.metalness);
      assert.equal(material.transmission, options.transmission / 7);
      assert.equal(material.ior, IOR_VALUES[options.iorCode]);
      assert.equal(material.emissiveIntensity, 2 * options.emission / 7);
      assert.equal(material.emissive.getHex(), options.emission ? 0x0082ff : 0);
      assert.equal(material.opacity, options.opacity / 7);
      assert.equal(material.transparent, options.opacity < 7);
      assert.equal(material.depthWrite, options.opacity === 7);
      assert.equal(material.visible, options.opacity > 0);
    }
  }
});

test('gold, aluminium, glass and crystal share the same 2×4 Full geometry', () => {
  const reference = createFrustumBrickGeometry(2, 4, { height: 'full' });
  for (const [id, color, roughness, metalness, transmission, ior] of [
    [0x17301003FD407061n, 0xffd700, 0.20, 1, 0, 1.50],
    [0x17301002FBEFA061n, 0xbebebe, 0.35, 1, 0, 1.50],
    [0x17300703FFFF5061n, 0xffffff, 0.12, 0, 1, 1.50],
    [0x17600703FFFF2061n, 0xffffff, 0.02, 0, 1, 1.65],
    [0x17600700083F2061n, 0x0082ff, 0.02, 0, 1, 1.65],
    [0x1760070000002061n, 0x000000, 0.02, 0, 1, 1.65],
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

test('clockwise quarter-turns rotate the mesh from local −Z without rotating its geometry', () => {
  const headings = [[0, 0, -1], [1, 0, 0], [0, 0, 1], [-1, 0, 0]];
  const local = createFrustumBrickGeometry(2, 4, { height: 'quad' });
  for (const [direction, expected] of headings.entries()) {
    const id = encodeBrickId(2, 4, 'quad', '#FFD700', { direction, metalness: 1 });
    const mesh = createBrickMesh(id);
    assert.ok(Math.abs(mesh.rotation.y + direction * Math.PI / 2) < 1e-12);
    const heading = new Vector3(0, 0, -1).applyQuaternion(mesh.quaternion);
    assert.ok(heading.distanceTo(new Vector3(...expected)) < 1e-12);
    assert.deepEqual(mesh.geometry.attributes.position.array, local.attributes.position.array);
    assert.equal(mesh.material.metalness, 1);
    const size = new Box3().setFromObject(mesh).getSize(new Vector3());
    const [x, z] = direction % 2 ? [39.8, 19.8] : [19.8, 39.8];
    assert.ok(size.distanceTo(new Vector3(x, 10 / 3 + 2.2, z)) < 1e-5);
  }
});

test('a 4×2 local footprint and Quad height reach the mesh even with all material codes set', () => {
  const { geometry } = createBrickMesh(0x17771703F000F423n);
  const reference = createFrustumBrickGeometry(4, 2, { height: 'quad' });
  assert.deepEqual(geometry.attributes.position.array, reference.attributes.position.array);
});

test('emission uses the expanded RGB666 color including explicit black', () => {
  for (const [color, expanded] of [[0, 0], ['#000000', 0], [0x123456, 0x103555], [0xffffff, 0xffffff]]) {
    const id = encodeBrickId(1, 1, 'quad', color, { emission: 7 });
    const { material } = createBrickMesh(id);
    assert.equal(material.color.getHex(), expanded);
    assert.equal(material.emissive.getHex(), expanded);
    assert.equal(material.emissiveIntensity, 2);
    assert.equal(createBrickMaterial(id).emissive.getHex(), expanded);
  }
});

test('the grey 2×4 Quad Tile retains its plastic finish and body height in every direction', () => {
  for (let direction = 0; direction < 4; direction++) {
    const id = encodeBrickId(2, 4, 'quad', '#A0A5A9', { shapeType: TILE, direction });
    const mesh = createBrickMesh(id);
    assert.equal(mesh.material.color.getHex(), 0xa2a6aa);
    assert.equal(mesh.material.metalness, 0);
    assert.equal(mesh.material.roughness, 0.25);
    assert.ok(Math.abs(mesh.rotation.y + direction * Math.PI / 2) < 1e-12);
    const size = new Box3().setFromObject(mesh).getSize(new Vector3());
    const [x, z] = direction % 2 ? [39.8, 19.8] : [19.8, 39.8];
    assert.ok(size.distanceTo(new Vector3(x, 10 / 3, z)) < 1e-5);
  }
});

test('the dark grey 2×2 Full Convex Corner turns its single stud clockwise from +X, +Z', () => {
  const centers = [[5, 5], [-5, 5], [-5, -5], [5, -5]];
  for (const [direction, [x, z]] of centers.entries()) {
    const id = encodeBrickId(2, 2, 'full', '#60636A', { shapeType: CONVEX_CORNER, direction });
    const mesh = createBrickMesh(id);
    assert.equal(mesh.material.color.getHex(), 0x616169);
    assert.equal(mesh.material.metalness, 0);
    assert.equal(mesh.material.roughness, 0.25);
    assert.equal(mesh.geometry.userData.studCount, 1);
    const positions = mesh.geometry.attributes.position;
    const tip = new Box3();
    for (let i = 0; i < positions.count; i++) {
      const point = new Vector3().fromBufferAttribute(positions, i);
      if (point.y > 40 / 3 + 1e-5) tip.expandByPoint(point.applyQuaternion(mesh.quaternion));
    }
    assert.ok(tip.getCenter(new Vector3()).distanceTo(new Vector3(x, 40 / 3 + 2.2, z)) < 1e-5);
  }
});

test('the 2×2 inverted shape IDs select the local mesh and plastic finish', () => {
  for (const [shapeType, height, id, color, pockets] of [
    [INVERTED_SLOPE, 'full', 0x1730001762498021n, 0xdb2424, 2],
    [INVERTED_SLOPE, 'quad', 0x1730001762498421n, 0xdb2424, 2],
    [CONVEX_INVERTED_SLOPE, 'full', 0x1730001BFFFF8021n, 0xffffff, 1],
    [CONVEX_INVERTED_SLOPE, 'quad', 0x1730001BFFFF8421n, 0xffffff, 1],
    [INVERTED_INNER_CORNER, 'full', 0x1730001C08D38021n, 0x008e4d, 3],
    [INVERTED_INNER_CORNER, 'quad', 0x1730001C08D38421n, 0x008e4d, 3],
  ]) {
    const mesh = createBrickMesh(id);
    const local = createFrustumBrickGeometry(2, 2, { height, shapeType });
    assert.deepEqual(mesh.geometry.attributes.position.array, local.attributes.position.array);
    assert.equal(mesh.geometry.userData.slope.inverted, true);
    assert.equal(mesh.geometry.userData.slope.pocketCount, pockets);
    assert.equal(mesh.geometry.userData.studCount, 4);
    assert.equal(mesh.material.color.getHex(), color);
    assert.equal(mesh.material.metalness, 0);
    assert.equal(mesh.material.roughness, 0.25);
  }
});

test('unassigned shape types support materials but cannot silently generate rectangular meshes', () => {
  for (let shapeType = 0; shapeType <= 63; shapeType++) {
    if (SUPPORTED_SHAPES.includes(shapeType)) continue;
    const height = shapeType % 2 ? 'full' : 'quad';
    const id = encodeBrickId(2, 4, height, '#D92323', { shapeType, metalness: 1 });
    const material = createBrickMaterial(id);
    assert.equal(material.color.getHex(), 0xdb2424);
    assert.equal(material.metalness, 1);
    assert.throws(() => createBrickMesh(id), RangeError);
    assert.throws(() => createFrustumBrickGeometry(2, 4, { shapeType }), RangeError);
  }
});

test('both rendering helpers reject old IDs and each reserved bit', () => {
  const invalid = [59n, 55n, 51n, 47n, 43n, 11n].map(bit => 0x17600703FFFF2061n | (1n << bit));
  for (const id of [0x5F701FFFFFFF0061n, 0x6F700FFFFFFF2061n, 0x7F700F03FFFF2061n, 0x8F700F03FFFF2061n,
    0x1F401003FD407061n, 0x1F700F03FFFF2061n, ...invalid]) {
    assert.throws(() => createBrickMaterial(id), RangeError);
    assert.throws(() => createBrickMesh(id), RangeError);
  }
});
