import assert from 'node:assert/strict';
import test from 'node:test';
import { Color, Mesh, Raycaster, Vector3 } from 'three';
import { encodeBrickId, MINIFIGURE } from '../src/brick-id.mjs';
import { createBrickMesh } from '../src/brick-mesh.mjs';
import { createFrustumBrickGeometry, PocketFitError } from '../src/frustum-brick.mjs';
import { DEFAULT_FIGURE, normalizeFigure, POSES } from '../src/minifigure.mjs';

const geometry = (figure, options) => createFrustumBrickGeometry(2, 1, {
  shapeType: MINIFIGURE, figure, ...options,
});

test('shape 42 keeps the v1 ID and carries secondary colors in the vertex buffer', () => {
  const id = encodeBrickId(2, 1, 'full', '#D92323', { shapeType: MINIFIGURE });
  assert.equal(id, 0x173000AB62498001n);
  const mesh = createBrickMesh(id, { armColor: '#34bd86', handColor: 0x995522 });
  assert.equal(mesh.material.vertexColors, true);
  assert.equal(mesh.material.color.getHex(), 0xffffff);
  const { position, normal, color } = mesh.geometry.attributes;
  assert.equal(mesh.geometry.index, null);
  assert.equal(position.count, 3 * 3296);
  assert.equal(normal.count, position.count);
  assert.equal(color.count, position.count);
  const tints = new Set(), c = new Color();
  for (let i = 0; i < color.count; i += 3) tints.add(c.fromBufferAttribute(color, i).getHex());
  for (const tint of [0xdb2424, 0x34bd86, 0x995522, DEFAULT_FIGURE.headColor, DEFAULT_FIGURE.legColor]) {
    assert.ok(tints.has(tint));
  }
});

test('both soles have square, tapered pockets at the two grid centers', () => {
  const mesh = new Mesh(geometry());
  assert.equal(mesh.geometry.userData.studCount, 0);
  assert.equal(mesh.geometry.userData.pocketCount, 2);
  assert.ok(Math.abs(mesh.geometry.boundingBox.max.y - 160 / 3) < 1e-5);
  function underside(x, z) {
    const ray = new Raycaster(new Vector3(x, -1, z), new Vector3(0, 1, 0));
    return ray.intersectObject(mesh)[0].point.y;
  }
  for (const x of [-5, 5]) {
    assert.ok(Math.abs(underside(x + 2.4, 2.4) - 2.2) < 1e-5);
    assert.ok(Math.abs(underside(x + 3, 0) - 0.375 / Math.tan(Math.PI / 9)) < 1e-5);
    assert.equal(underside(x, 3.45), 0);
  }
  mesh.geometry = geometry({}, { includeBottomPockets: false, pitch: 12 });
  assert.equal(mesh.geometry.boundingBox.max.y, 64);
  assert.equal(mesh.geometry.userData.pocketCount, 0);
  assert.equal(underside(-6, 0), 0);
});

test('articulation moves the chosen joint without moving the other side or the floor', () => {
  const neutral = geometry().attributes.position;
  for (const [part, angle, sign] of [
    ['head', 25, 0], ['leftArm', 135, 1], ['rightArm', -45, -1],
    ['leftLeg', 37, 1], ['rightLeg', -30, -1],
  ]) {
    const g = geometry({ pose: { [part]: angle } });
    assert.equal(g.boundingBox.min.y, 0);
    const p = g.attributes.position;
    let moved = 0;
    for (let i = 0; i < p.count; i++) {
      if (p.getX(i) === neutral.getX(i) && p.getY(i) === neutral.getY(i) && p.getZ(i) === neutral.getZ(i)) continue;
      if (sign) assert.ok(sign * neutral.getX(i) > 0);
      else assert.ok(neutral.getY(i) > 37);
      moved++;
    }
    assert.ok(moved > 100);
  }
  assert.ok(geometry({ pose: 'sitting' }).boundingBox.max.y < 43);
  assert.deepEqual(normalizeFigure({ pose: 'waving', armColor: 'torso' }),
    { ...DEFAULT_FIGURE, pose: POSES.waving });
});

test('shape 42 requires its local 2 × 1 Full footprint and valid joint and pocket settings', () => {
  assert.throws(() => createFrustumBrickGeometry(1, 2, { shapeType: MINIFIGURE }), RangeError);
  assert.throws(() => geometry({}, { height: 'quad' }), RangeError);
  assert.throws(() => geometry({}, { studHeight: 4 }), PocketFitError);
  for (const figure of [{ headColor: -1 }, { armColor: 'blue' }, { pose: 'seated' }, { pose: { head: 91 } },
    { pose: { leftArm: -91 } }, { pose: { leftLeg: -61 } }, { pose: { rightLeg: 0.4 } }]) {
    assert.throws(() => normalizeFigure(figure), RangeError);
  }
  assert.throws(() => normalizeFigure({ pose: { arm: 0 } }), TypeError);
});

test('the ID alone restores the seated body and hair, including when a sleeve is recolored', () => {
  const mesh = createBrickMesh(0x173000AB62498462n, { armColor: '#FFF6DF' });
  const expected = geometry({ hairStyle: 'swept', hairColor: '#663D2A', pose: 'sitting', armColor: '#FFF6DF' },
    { color: '#DB2424' });
  assert.deepEqual(mesh.geometry.attributes.position.array, expected.attributes.position.array);
  assert.deepEqual(mesh.geometry.attributes.color.array, expected.attributes.color.array);
  assert.throws(() => createBrickMesh(0x173000AB6249847Fn), RangeError);
});
