import assert from 'node:assert/strict';
import test from 'node:test';
import { Box3, Mesh, Raycaster, Vector3 } from 'three';
import { SLOPE, encodeBrickId } from '../src/brick-id.mjs';
import { createBrickMesh } from '../src/brick-mesh.mjs';
import { createFrustumBrickGeometry } from '../src/frustum-brick.mjs';

const radians = Math.PI / 180;
const slope = (x, z, options = {}) => createFrustumBrickGeometry(x, z, { ...options, shapeType: SLOPE });

function close(actual, expected, tolerance = 0.00005) {
  assert.ok(Math.abs(actual - expected) < tolerance, `${actual} ≠ ${expected}`);
}

// Probe the generated surfaces from outside. Front-face culling also checks winding.
function probe(mesh, x, z, underside = false) {
  mesh.updateMatrixWorld();
  const sign = underside ? 1 : -1;
  const ray = new Raycaster(new Vector3(x, -100 * sign, z), new Vector3(0, sign, 0));
  const [hit] = ray.intersectObject(mesh, false);
  assert.ok(hit, `Missing ${underside ? 'bottom' : 'top'} face at (${x}, ${z})`);
  return hit;
}

function checkSolid(geometry) {
  const { position, normal, uv } = geometry.attributes;
  assert.equal(position.count % 3, 0);
  assert.equal(normal.count, position.count);
  assert.equal(uv.count, position.count);
  assert.ok(uv.array.every(Number.isFinite));
  const vertices = new Map(), edges = new Map();
  const points = [new Vector3(), new Vector3(), new Vector3()];
  const face = new Vector3(), side = new Vector3(), storedNormal = new Vector3();
  let volume = 0;
  for (let i = 0; i < position.count; i += 3) {
    // Weld identical coordinates. Matching exact Float32 values catches cracks.
    const ids = points.map((p, j) => {
      p.fromBufferAttribute(position, i + j);
      const key = p.toArray().join(',');
      if (!vertices.has(key)) vertices.set(key, vertices.size);
      return vertices.get(key);
    });
    const [a, b, c] = points;
    face.subVectors(b, a).cross(side.subVectors(c, a));
    assert.ok(face.lengthSq() > 0, 'degenerate triangle');
    volume += a.dot(face) / 6;
    face.normalize();
    for (let j = 0; j < 3; j++) {
      storedNormal.fromBufferAttribute(normal, i + j);
      close(face.distanceTo(storedNormal), 0);
      const from = ids[j], to = ids[(j + 1) % 3];
      const key = Math.min(from, to) * position.count + Math.max(from, to);
      const edge = edges.get(key) ?? { count: 0, winding: 0 };
      edge.count++;
      edge.winding += from < to ? 1 : -1;
      edges.set(key, edge);
    }
  }
  for (const edge of edges.values()) {
    assert.equal(edge.count, 2, 'each edge has exactly two incident faces');
    assert.equal(edge.winding, 0, 'neighbors traverse their common edge in opposite directions');
  }
  assert.equal(vertices.size - edges.size + position.count / 3, 2);
  assert.ok(volume > 0, 'outward-facing shell');
}

test('Slope is a closed solid with consistent normals at minimum, ordinary and maximum sizes', () => {
  for (const [x, z] of [[1, 1], [4, 1], [1, 2], [4, 3], [1, 32], [32, 32]]) {
    for (const height of ['full', 'quad']) {
      const geometry = slope(x, z, { height });
      checkSolid(geometry);
      const { min, max } = geometry.boundingBox;
      close(min.x, -5 * x + 0.1);
      close(max.x, 5 * x - 0.1);
      close(min.z, -5 * z + 0.1);
      close(max.z, 5 * z - 0.1);
      close(min.y, 0);
      close(max.y, (height === 'quad' ? 10 / 3 : 40 / 3) + (z > 1 ? 2.2 : 0));
    }
  }
  checkSolid(slope(4, 3, { includeBottomPockets: false }));
  checkSolid(slope(1, 1, { height: 'quad', includeBottomPockets: false }));
});

test('the 25° Full reference slope keeps both end heights while its run changes', () => {
  const body = 40 / 3;
  const drop = 19.9 * Math.tan(25 * radians);
  for (let z = 1; z <= 32; z++) {
    const mesh = new Mesh(slope(4, z));
    const front = -(10 * z - 0.2) / 2;
    const run = z === 1 ? 9.8 : 10 * (z - 1) - 0.1;
    const profile = mesh.geometry.userData.slope;
    close(profile.run, run);
    close(profile.ridgeZ, front + run);
    close(profile.toe, body - drop);
    close(profile.grade, drop / run);
    close(profile.angleDegrees, Math.atan(drop / run) / radians);
    assert.equal(profile.hasStuds, z > 1);
    for (const fraction of [0.001, 0.33, 0.67, 0.999]) {
      const hit = probe(mesh, 1.23, front + fraction * run);
      close(hit.point.y, body - drop * (1 - fraction));
      close(hit.face.normal.x, 0);
      close(-hit.face.normal.z / hit.face.normal.y, drop / run);
      if (z === 3) close(Math.acos(hit.face.normal.y) / radians, 25);
    }
    if (z > 1) close(probe(mesh, 0.12, front + run + 0.3).point.y, body);
  }
});

test('changing pitch, clearance and taper preserves the Full reference slope angle', () => {
  const options = { pitch: 12, clearance: 0.4, angleDegrees: 15 };
  const mesh = new Mesh(slope(3, 3, options));
  checkSolid(mesh.geometry);
  close(mesh.geometry.userData.slope.run, 23.8);
  close(mesh.geometry.userData.slope.angleDegrees, 25);
  close(probe(mesh, 0, 0).point.y, 16 - 6 * Math.tan(25 * radians));
  close(probe(mesh, 0, 12).point.y, 18.2);
});

test('only the high row carries tapered studs and every row has matching tapered pockets', () => {
  const body = 40 / 3;
  const inset = 2.2 * Math.tan(20 * radians);
  for (const z of [1, 2, 3]) {
    const mesh = new Mesh(slope(4, z));
    for (const x of [-15, -5, 5, 15]) {
      for (let row = 0; row < z; row++) {
        const center = 10 * (row + 0.5 - z / 2);
        const top = probe(mesh, x, center).point.y;
        if (z > 1 && row === z - 1) {
          close(top, body + 2.2);
          close(probe(mesh, x + 6.8 / 2 - inset / 2, center).point.y, body + 1.1);
        } else {
          assert.ok(top < body);
        }
        close(probe(mesh, x, center, true).point.y, 2.2);
        close(probe(mesh, x + 6.75 / 2 - inset / 2, center, true).point.y, 1.1);
        close(probe(mesh, x + 3.4, center, true).point.y, 0);
      }
    }
  }
});

test('the toe clears deep pockets and the flat-bottom option removes pockets', () => {
  const body = 10 / 3;
  for (const studHeight of [2.2, 3.1]) {
    const geometry = slope(2, 3, { height: 'quad', studHeight });
    checkSolid(geometry);
    const mesh = new Mesh(geometry);
    const gap = Math.min(0.4, (body - studHeight) / 2);
    const toe = probe(mesh, 1.2, -14.9 + 0.0001).point.y;
    close(toe, studHeight + gap);
    close(probe(mesh, 5, -10, true).point.y, studHeight);
  }
  const flat = new Mesh(slope(2, 3, { height: 'quad', includeBottomPockets: false }));
  close(flat.geometry.userData.slope.toe, body - 19.9 * Math.tan(25 * radians) / 4);
  for (const z of [-10, 0, 10]) close(probe(flat, 5, z, true).point.y, 0);
});

test('Slope shape 1 places the low end at −Z, +X, +Z and −X for successive quarter-turns', () => {
  assert.equal(SLOPE, 1);
  const local = slope(4, 3);
  const headings = [[0, -1], [1, 0], [0, 1], [-1, 0]];
  for (const [direction, [x, z]] of headings.entries()) {
    const id = encodeBrickId(4, 3, 'full', '#FFD700', { shapeType: SLOPE, direction });
    const mesh = createBrickMesh(id);
    assert.deepEqual(mesh.geometry.attributes.position.array, local.attributes.position.array);
    const low = probe(mesh, x * 14, z * 14).point.y;
    const high = probe(mesh, -x * 14, -z * 14).point.y;
    close(low, 40 / 3 - 19 * Math.tan(25 * radians));
    close(high, 40 / 3);
    const size = new Box3().setFromObject(mesh).getSize(new Vector3());
    close(size.x, direction % 2 ? 29.8 : 39.8);
    close(size.z, direction % 2 ? 39.8 : 29.8);
  }
});
