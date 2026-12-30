import assert from 'node:assert/strict';
import test from 'node:test';
import { Box3, Mesh, Raycaster, Vector3 } from 'three';
import {
  ARCH_BRICK, CONVEX_CORNER, CONVEX_INVERTED_SLOPE, INNER_CORNER, INVERTED_INNER_CORNER, INVERTED_SLOPE,
  RECTANGULAR, RIDGE_TILE, ROUND_BRICK, SLOPE, TILE, encodeBrickId,
} from '../src/brick-id.mjs';
import { createBrickMesh } from '../src/brick-mesh.mjs';
import { createFrustumBrickGeometry } from '../src/frustum-brick.mjs';

const radians = Math.PI / 180;
const slope = (x, z, options = {}) => createFrustumBrickGeometry(x, z, { ...options, shapeType: SLOPE });
const inverted = (x, z, options = {}) => createFrustumBrickGeometry(x, z, { ...options, shapeType: INVERTED_SLOPE });
const corner = (x, z, options = {}) => createFrustumBrickGeometry(x, z, { ...options, shapeType: INNER_CORNER });
const convex = (x, z, options = {}) => createFrustumBrickGeometry(x, z, { ...options, shapeType: CONVEX_CORNER });
const convexInverted = (x, z, options = {}) => createFrustumBrickGeometry(x, z, { ...options, shapeType: CONVEX_INVERTED_SLOPE });
const invertedInner = (x, z, options = {}) => createFrustumBrickGeometry(x, z, { ...options, shapeType: INVERTED_INNER_CORNER });
const tile = (x, z, options = {}) => createFrustumBrickGeometry(x, z, { ...options, shapeType: TILE });
const ridgeTile = (x, z, options = {}) => createFrustumBrickGeometry(x, z, { ...options, shapeType: RIDGE_TILE });
const roundBrick = (x, z, options = {}) => createFrustumBrickGeometry(x, z, { ...options, shapeType: ROUND_BRICK });
const archBrick = (x, z, options = {}) => createFrustumBrickGeometry(x, z, { ...options, shapeType: ARCH_BRICK });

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
  return checkTriangles(geometry, true);
}

function checkTriangles(geometry, requireClosed) {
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
    points.forEach((p, j) => p.fromBufferAttribute(position, i + j));
    const [a, b, c] = points;
    face.subVectors(b, a).cross(side.subVectors(c, a));
    assert.ok(face.lengthSq() > 0, 'degenerate triangle');
    volume += a.dot(face) / 6;
    face.normalize();
    for (let j = 0; j < 3; j++) {
      storedNormal.fromBufferAttribute(normal, i + j);
      close(face.distanceTo(storedNormal), 0);
    }
    if (!requireClosed) continue;
    // Weld identical coordinates. Matching exact Float32 values catches cracks.
    const ids = points.map(p => {
      const key = p.toArray().join(',');
      if (!vertices.has(key)) vertices.set(key, vertices.size);
      return vertices.get(key);
    });
    for (let j = 0; j < 3; j++) {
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
  if (requireClosed) assert.equal(vertices.size - edges.size + position.count / 3, 2);
  assert.ok(volume > 0, 'outward-facing shell');
  return volume;
}

function checkFlatFaces(geometry, body, studs, pockets) {
  checkSolid(geometry);
  checkFaceCounts(geometry, body, 2 + 16 * studs, 2 + 16 * pockets);
}

function checkFaceCounts(geometry, body, expectedTop, expectedBottom) {
  const { position, normal } = geometry.attributes;
  const deck = Math.fround(body);
  let top = 0, bottom = 0;
  const walls = {};
  for (let i = 0; i < position.count; i += 3) {
    const ys = [position.getY(i), position.getY(i + 1), position.getY(i + 2)];
    if (Math.min(...ys) >= deck) {
      assert.ok(normal.getY(i) >= 0);
      top++;
    } else if (Math.max(...ys) < deck) {
      assert.ok(normal.getY(i) <= 0);
      bottom++;
    } else {
      const direction = [normal.getX(i), normal.getZ(i)].join(',');
      walls[direction] = (walls[direction] ?? 0) + 1;
      for (let j = i; j < i + 3; j++) {
        assert.equal(Math.abs(position.getX(j)), geometry.boundingBox.max.x);
        assert.equal(Math.abs(position.getZ(j)), geometry.boundingBox.max.z);
        assert.ok(position.getY(j) === 0 || position.getY(j) === deck);
      }
    }
  }
  assert.deepEqual(walls, { '-1,0': 2, '1,0': 2, '0,-1': 2, '0,1': 2 });
  assert.equal(top, expectedTop);
  assert.equal(bottom, expectedBottom);
}

// Measure only the flat surface around the studs or pocket openings.
function flatArea(geometry, y) {
  const { position } = geometry.attributes;
  const a = new Vector3(), b = new Vector3(), c = new Vector3();
  let area = 0;
  for (let i = 0; i < position.count; i += 3) {
    if (position.getY(i) !== y || position.getY(i + 1) !== y || position.getY(i + 2) !== y) continue;
    a.fromBufferAttribute(position, i);
    b.fromBufferAttribute(position, i + 1);
    c.fromBufferAttribute(position, i + 2);
    area += Math.abs(b.sub(a).cross(c.sub(a)).y) / 2;
  }
  return area;
}

test('default Brick and Tile cover the gaps between features using strips along the longer axis', () => {
  const custom = { pitch: 12, clearance: 0.4, baseSize: 8, pocketBaseSize: 7.8 };
  for (const [x, z, options = {}] of [[1, 1], [1, 8], [8, 1], [2, 4], [4, 2], [32, 32],
    [3, 5, custom], [5, 3, { ...custom, includeBottomPockets: false }]]) {
    const { pitch = 10, clearance = 0.2, baseSize = 6.8, pocketBaseSize = 6.75, includeBottomPockets = true } = options;
    const body = pitch / 3, footprint = (x * pitch - clearance) * (z * pitch - clearance);
    const count = 2 + 12 * x * z + 4 * Math.min(x, z);
    for (const shapeType of [RECTANGULAR, TILE]) {
      const geometry = createFrustumBrickGeometry(x, z, { ...options, shapeType, height: 'quad' });
      const studs = shapeType === RECTANGULAR;
      if (x * z === 1) checkSolid(geometry);
      checkFaceCounts(geometry, body, studs ? count : 2, includeBottomPockets ? count : 2);
      assert.equal(geometry.userData.studCount, studs ? x * z : 0);
      close(flatArea(geometry, Math.fround(body)) / footprint, 1 - (studs ? x * z * baseSize ** 2 / footprint : 0));
      close(flatArea(geometry, 0) / footprint, 1 - (includeBottomPockets ? x * z * pocketBaseSize ** 2 / footprint : 0));
      if (x * z > 32) continue;
      const mesh = new Mesh(geometry);
      for (let i = 0; i < x; i++) for (let j = 0; j < z; j++) {
        const cx = (i + 0.5 - x / 2) * pitch, cz = (j + 0.5 - z / 2) * pitch;
        close(probe(mesh, cx, cz).point.y, body + (studs ? 2.2 : 0));
        close(probe(mesh, cx, cz, true).point.y, includeBottomPockets ? 2.2 : 0);
        for (const [dx, dz] of [[0.43, 0], [0, 0.43], [0.43, 0.43]]) {
          close(probe(mesh, cx + dx * pitch, cz + dz * pitch).point.y, body);
          close(probe(mesh, cx + dx * pitch, cz + dz * pitch, true).point.y, 0);
        }
      }
    }
  }
});

test('Brick uses two triangles per wall and retains its full tapered stud and pocket grid', () => {
  const inset = 1.1 * Math.tan(20 * radians);
  for (const [x, z] of [[1, 1], [1, 5], [5, 1], [2, 4], [3, 3], [32, 32]]) {
    for (const height of ['full', 'quad']) {
      const body = height === 'full' ? 40 / 3 : 10 / 3;
      const geometry = createFrustumBrickGeometry(x, z, { height, allowTJunctions: false });
      checkFlatFaces(geometry, body, x * z, x * z);
      if (x * z > 32) continue;
      const mesh = new Mesh(geometry);
      for (let i = 0; i < x; i++) for (let j = 0; j < z; j++) {
        const cx = 10 * (i + 0.5 - x / 2), cz = 10 * (j + 0.5 - z / 2);
        close(probe(mesh, cx, cz).point.y, body + 2.2);
        close(probe(mesh, cx + 3.4 - inset, cz).point.y, body + 1.1);
        close(probe(mesh, cx + 4, cz).point.y, body);
        close(probe(mesh, cx, cz, true).point.y, 2.2);
        close(probe(mesh, cx, cz + 6.75 / 2 - inset, true).point.y, 1.1);
        close(probe(mesh, cx, cz + 4, true).point.y, 0);
      }
    }
  }
});

test('a custom Brick without pockets has a single rectangular underside', () => {
  const geometry = createFrustumBrickGeometry(4, 3, {
    allowTJunctions: false,
    pitch: 12, clearance: 0.4, height: 'quad', baseSize: 8, angleDegrees: 0, studHeight: 3, includeBottomPockets: false,
  });
  checkFlatFaces(geometry, 4, 12, 0);
  const mesh = new Mesh(geometry);
  close(probe(mesh, 18, -12, true).point.y, 0);
  close(probe(mesh, 21.9, -12).point.y, 7);
  close(probe(mesh, 22.1, -12).point.y, 4);
});

// Compare the optimized surfaces with the watertight mesh used for printing.
function checkSlopedMeshes(make, x, z, options = {}) {
  const geometry = make(x, z, options);
  const solid = make(x, z, { ...options, allowTJunctions: false });
  close(checkTriangles(geometry, false) / checkSolid(solid), 1);
  assert.deepEqual(geometry.boundingBox, solid.boundingBox);
  assert.deepEqual(geometry.userData, solid.userData);
  checkSlopeCounts(geometry, make, x, z, false);
  checkSlopeCounts(solid, make, x, z, true);
  return geometry;
}

function checkSlopeCounts(geometry, make, x, z, requireClosed) {
  const { position, normal } = geometry.attributes;
  const { grade, gradeX } = geometry.userData.slope;
  const { max } = geometry.boundingBox;
  const walls = [0, 0, 0, 0]; // −X, +X, −Z, +Z
  const inclines = [0, 0]; // rising along X and Z
  for (let i = 0; i < position.count; i += 3) {
    const nx = normal.getX(i), ny = Math.abs(normal.getY(i)), nz = normal.getZ(i);
    if (Math.abs(nx) === 1 && position.getX(i) === nx * max.x) walls[nx < 0 ? 0 : 1]++;
    if (Math.abs(nz) === 1 && position.getZ(i) === nz * max.z) walls[nz < 0 ? 2 : 3]++;
    if (nx < 0 && gradeX && Math.abs(nx + ny * gradeX) < 1e-5) inclines[0]++;
    if (nz < 0 && Math.abs(nz + ny * grade) < 1e-5) inclines[1]++;
  }
  // Only walls crossing a bend need a third triangle. Convex faces extend
  // into the last strip along the perpendicular axis when it exists.
  const bendX = x > 1 ? 1 : 0, bendZ = z > 1 ? 1 : 0;
  if (make === ridgeTile) {
    assert.deepEqual(walls, [3, 3, 2, 2]);
    // Both planes run across the whole width, with no triangle crossing the crest.
    const halves = [0, 0];
    for (let i = 0; i < position.count; i += 3) {
      if (normal.getY(i) <= 0) continue;
      const sign = Math.sign(normal.getZ(i));
      close(normal.getZ(i) / normal.getY(i), sign * grade);
      for (let j = i; j < i + 3; j++) {
        assert.ok(sign * position.getZ(j) >= 0);
        close(position.getY(j), max.y - grade * Math.abs(position.getZ(j)));
      }
      halves[sign < 0 ? 0 : 1]++;
    }
    assert.deepEqual(halves, [2, 2]);
  } else if (make === slope || make === inverted) {
    assert.deepEqual(walls, [2 + bendZ, 2 + bendZ, 2, 2]);
    assert.deepEqual(inclines, [0, 2]);
  } else if (make === corner || make === invertedInner) {
    // On a one-cell-wide print the valley ends on a straight wall edge.
    const splitX = requireClosed && x === 1 ? bendZ : 0;
    const splitZ = requireClosed && z === 1 ? bendX : 0;
    assert.deepEqual(walls, [2 + bendZ, 2 + splitX, 2 + bendX, 2 + splitZ]);
    assert.deepEqual(inclines, [1, 1]);
  } else {
    assert.deepEqual(walls, [2, 2 + bendZ, 2, 2 + bendX]);
    assert.deepEqual(inclines, [1 + bendZ, 1 + bendX]);
  }
}

test('Slope has minimal walls and a single inclined quad at minimum, ordinary and maximum sizes', () => {
  for (const [x, z] of [[1, 1], [4, 1], [1, 2], [4, 3], [1, 32], [32, 32]]) {
    for (const height of ['full', 'quad']) {
      const geometry = checkSlopedMeshes(slope, x, z, { height });
      const { min, max } = geometry.boundingBox;
      close(min.x, -5 * x + 0.1);
      close(max.x, 5 * x - 0.1);
      close(min.z, -5 * z + 0.1);
      close(max.z, 5 * z - 0.1);
      close(min.y, 0);
      close(max.y, (height === 'quad' ? 10 / 3 : 40 / 3) + (z > 1 ? 2.2 : 0));
    }
  }
  checkSlopedMeshes(slope, 4, 3, { includeBottomPockets: false });
  checkSlopedMeshes(slope, 1, 1, { height: 'quad', includeBottomPockets: false });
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
  const mesh = new Mesh(checkSlopedMeshes(slope, 3, 3, options));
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
    const geometry = checkSlopedMeshes(slope, 2, 3, { height: 'quad', studHeight });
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

test('Inverted Slope is closed and the underside rises to the full target drop at both heights', () => {
  for (const [x, z] of [[1, 1], [4, 1], [1, 2], [4, 3], [1, 32], [32, 32]]) {
    for (const height of ['full', 'quad']) {
      const geometry = checkSlopedMeshes(inverted, x, z, { height });
      const mesh = new Mesh(geometry);
      const body = height === 'full' ? 40 / 3 : 10 / 3;
      const drop = 19.9 * Math.tan(25 * radians) * (height === 'full' ? 1 : 0.25);
      const front = -5 * z + 0.1, run = z === 1 ? 9.8 : 10 * (z - 1) - 0.1;
      const profile = geometry.userData.slope;
      assert.equal(profile.inverted, true);
      assert.equal(profile.hasStuds, true);
      assert.equal(profile.studCount, x * z);
      assert.equal(geometry.userData.studCount, x * z);
      assert.equal(profile.pocketCount, z === 1 ? 0 : x);
      close(profile.run, run);
      close(profile.ridgeZ, front + run);
      close(profile.toe, body - drop);
      close(profile.grade, drop / run);
      close(profile.angleDegrees, Math.atan(drop / run) / radians);
      close(geometry.boundingBox.min.y, 0);
      close(geometry.boundingBox.max.y, body + 2.2);
      for (const fraction of [0.001, 0.33, 0.67, 0.999]) {
        const hit = probe(mesh, 1.23, front + fraction * run, true);
        close(hit.point.y, drop * (1 - fraction));
        close(hit.face.normal.x, 0);
        close(hit.face.normal.z / hit.face.normal.y, drop / run);
      }
    }
  }
});

test('Inverted Slope has solid tapered studs on a flat deck at every length and height', () => {
  const halfway = 6.8 / 2 - 1.1 * Math.tan(20 * radians);
  for (const height of ['full', 'quad']) {
    const body = height === 'full' ? 40 / 3 : 10 / 3;
    for (let z = 1; z <= 32; z++) {
      const mesh = new Mesh(inverted(1, z, { height }));
      for (let j = 0; j < z; j++) {
        const cz = 10 * (j + 0.5 - z / 2);
        close(probe(mesh, 0, cz).point.y, body + 2.2);
        close(probe(mesh, halfway, cz).point.y, body + 1.1);
        close(probe(mesh, 4, cz).point.y, body);
      }
    }
  }
});

test('Inverted Slope has tapered pockets only along the rear seating row', () => {
  const mesh = new Mesh(inverted(2, 3));
  const halfway = 6.75 / 2 - 1.1 * Math.tan(20 * radians);
  for (const x of [-5, 5]) {
    close(probe(mesh, x, 10, true).point.y, 2.2);
    close(probe(mesh, x + halfway, 10, true).point.y, 1.1);
    close(probe(mesh, x + 4, 10, true).point.y, 0);
    for (const z of [-10, 0]) {
      close(probe(mesh, x, z, true).point.y, (5 - z) * Math.tan(25 * radians));
    }
  }
});

test('Inverted Slope preserves the incline and stud profiles when rear pockets are disabled', () => {
  const options = { pitch: 12, clearance: 0.4, angleDegrees: 15, baseSize: 8, studHeight: 3, height: 'quad' };
  const halfway = 4 - 1.5 * Math.tan(15 * radians);
  for (const includeBottomPockets of [true, false]) {
    const mesh = new Mesh(checkSlopedMeshes(inverted, 3, 3, { ...options, includeBottomPockets }));
    const profile = mesh.geometry.userData.slope;
    assert.equal(profile.pocketCount, includeBottomPockets ? 3 : 0);
    close(profile.run, 23.8);
    close(probe(mesh, 0, -12, true).point.y, 18 * Math.tan(25 * radians) / 4);
    close(probe(mesh, 0, 12, true).point.y, includeBottomPockets ? 3 : 0);
    for (const z of [-12, 0, 12]) {
      close(probe(mesh, 0, z).point.y, 7);
      close(probe(mesh, halfway, z).point.y, 5.5);
      close(probe(mesh, 4.5, z).point.y, 4);
    }
  }
});

test('Inverted Slope shape 5 turns the raised underside and rear pocket row together', () => {
  assert.equal(INVERTED_SLOPE, 5);
  const headings = [[0, -1], [1, 0], [0, 1], [-1, 0]];
  for (const [direction, [x, z]] of headings.entries()) {
    const id = encodeBrickId(1, 3, 'full', '#D92323', { shapeType: INVERTED_SLOPE, direction });
    const mesh = createBrickMesh(id);
    close(probe(mesh, x * 10, z * 10, true).point.y, 15 * Math.tan(25 * radians));
    close(probe(mesh, -x * 10, -z * 10, true).point.y, 2.2);
    close(probe(mesh, x * 10, z * 10).point.y, 40 / 3 + 2.2);
    close(probe(mesh, x * 14, z * 14).point.y, 40 / 3);
    close(probe(mesh, -x * 10, -z * 10).point.y, 40 / 3 + 2.2);
  }
});

const cornerSizes = [[1, 1], [1, 32], [32, 1], [2, 2], [4, 3], [3, 4], [31, 32], [32, 32]];

// Every inclined triangle must lie wholly on one plane. A triangle spanning the
// diagonal can have correct corner heights and still bridge the intended crease.
function checkCornerPlanes(geometry, x, z, height, shapeType) {
  const { position, normal } = geometry.attributes;
  const profile = geometry.userData.slope;
  const isConvex = shapeType === CONVEX_CORNER || shapeType === CONVEX_INVERTED_SLOPE;
  const isInverted = shapeType === INVERTED_INNER_CORNER || shapeType === CONVEX_INVERTED_SLOPE;
  const orientation = isInverted ? -1 : 1;
  assert.equal(profile.convex, isConvex ? true : undefined);
  const surface = isConvex ? Math.min : Math.max;
  const body = height === 'full' ? 40 / 3 : 10 / 3;
  const drop = 19.9 * Math.tan(25 * radians) * (height === 'full' ? 1 : 0.25);
  const toe = height === 'quad' && !isInverted ? 2.6 : body - drop;
  const runX = x === 1 ? 9.8 : 10 * (x - 1) - 0.1;
  const runZ = z === 1 ? 9.8 : 10 * (z - 1) - 0.1;
  const left = -5 * x + 0.1, front = -5 * z + 0.1;
  const gradeX = (body - toe) / runX, gradeZ = (body - toe) / runZ;
  close(profile.toe, toe);
  close(profile.runX, runX);
  close(profile.run, runZ);
  close(profile.ridgeX, left + runX);
  close(profile.ridgeZ, front + runZ);
  close(profile.gradeX, gradeX);
  close(profile.grade, gradeZ);
  close(profile.angleXDegrees, Math.atan(gradeX) / radians);
  close(profile.angleDegrees, Math.atan(gradeZ) / radians);
  const projected = [0, 0];
  const points = [new Vector3(), new Vector3(), new Vector3()];
  for (let i = 0; i < position.count; i += 3) {
    const ny = orientation * normal.getY(i);
    if (ny <= 0) continue;
    points.forEach((p, j) => p.fromBufferAttribute(position, i + j));
    if (isInverted) {
      // Exclude the level seating area and reflect the underside back to a roof.
      const side = points.every(p => p.x >= left + runX - 1e-5);
      const rear = points.every(p => p.z >= front + runZ - 1e-5);
      if (isConvex ? side && rear : side || rear) continue;
      for (const p of points) p.y = body - p.y;
    }
    if (points.some(p => p.y > body + 1e-5)) continue;
    if (points.every(p => p.y >= body - 1e-5)) continue;
    const alongX = Math.abs(normal.getX(i)) > Math.abs(normal.getZ(i));
    close(-normal.getX(i) / ny, alongX ? gradeX : 0);
    close(-normal.getZ(i) / ny, alongX ? 0 : gradeZ);
    for (const p of points) {
      const u = (p.x - left) / runX, v = (p.z - front) / runZ;
      close(p.y, toe + (body - toe) * surface(u, v));
      close(p.y, toe + (body - toe) * (alongX ? u : v));
    }
    const [a, b, c] = points;
    projected[alongX ? 0 : 1] += orientation * b.sub(a).cross(c.sub(a)).y / 2;
  }
  // A convex roof also covers the strips outside the diagonal region.
  close(projected[0] / (runX * runZ), 0.5 + (isConvex && z > 1 ? 9.9 / runZ : 0));
  close(projected[1] / (runX * runZ), 0.5 + (isConvex && x > 1 ? 9.9 / runX : 0));
}

test('Inner Corner has two planar faces meeting in a concave valley on a closed solid', () => {
  for (const [x, z] of cornerSizes) {
    for (const height of ['full', 'quad']) {
      const geometry = checkSlopedMeshes(corner, x, z, { height });
      checkCornerPlanes(geometry, x, z, height, INNER_CORNER);
      const { min, max } = geometry.boundingBox;
      close(min.x, -5 * x + 0.1);
      close(min.z, -5 * z + 0.1);
      close(max.x, 5 * x - 0.1);
      close(max.z, 5 * z - 0.1);
      close(min.y, 0);
      close(max.y, (height === 'full' ? 40 / 3 : 10 / 3) + (x * z > 1 ? 2.2 : 0));
    }
  }
});

test('Inner Corner has one stud on each raised cell and a pocket beneath every cell', () => {
  for (const [x, z, count] of [[1, 1, 0], [1, 5, 1], [5, 1, 1], [2, 2, 3], [4, 3, 6]]) {
    const mesh = new Mesh(corner(x, z));
    assert.equal(mesh.geometry.userData.slope.studCount, count);
    assert.equal(mesh.geometry.userData.slope.hasStuds, count > 0);
    let studs = 0;
    for (let i = 0; i < x; i++) for (let j = 0; j < z; j++) {
      const cx = (i + 0.5 - x / 2) * 10, cz = (j + 0.5 - z / 2) * 10;
      const top = probe(mesh, cx, cz).point.y;
      if ((x > 1 && i === x - 1) || (z > 1 && j === z - 1)) {
        close(top, 40 / 3 + 2.2);
        close(probe(mesh, cx + 4, cz).point.y, 40 / 3);
        studs++;
      } else {
        assert.ok(top < 40 / 3);
      }
      close(probe(mesh, cx, cz, true).point.y, 2.2);
      close(probe(mesh, cx + 4, cz, true).point.y, 0);
    }
    assert.equal(studs, count);
  }
  const flat = new Mesh(checkSlopedMeshes(corner, 4, 3, { includeBottomPockets: false }));
  close(probe(flat, -15, -10, true).point.y, 0);
  const deep = checkSlopedMeshes(corner, 3, 4, { height: 'quad', studHeight: 3.1 });
  close(deep.userData.slope.toe, (10 / 3 + 3.1) / 2);
});

test('both Inner Corner deck layouts cover the turn around the shared stud once', () => {
  const options = { pitch: 12, clearance: 0.4, baseSize: 8, height: 'quad' };
  for (const allowTJunctions of [true, false]) {
    const geometry = corner(5, 3, { ...options, allowTJunctions });
    const { runX, run, ridgeX, ridgeZ } = geometry.userData.slope;
    const area = 59.6 * 35.6 - runX * run - 7 * options.baseSize ** 2;
    close(flatArea(geometry, 4) / area, 1);
    const mesh = new Mesh(geometry);
    // Sample both arms, the inside turn and the two outer strips.
    for (const [dx, dz] of [[-1, 1], [1, -1], [1, 1], [6, 1], [1, 6], [11, 6], [6, 11], [11, 11]]) {
      close(probe(mesh, ridgeX + dx, ridgeZ + dz).point.y, 4);
    }
    close(probe(mesh, ridgeX + 6, ridgeZ + 6).point.y, 6.2);
  }
});

test('the 2×2 blue Inner Corner rotates the low corner clockwise from −X, −Z', () => {
  const corners = [[-1, -1], [1, -1], [1, 1], [-1, 1]];
  const local = corner(2, 2);
  for (const [direction, [x, z]] of corners.entries()) {
    const id = encodeBrickId(2, 2, 'full', '#0055BF', { shapeType: INNER_CORNER, direction });
    const mesh = createBrickMesh(id);
    assert.deepEqual(mesh.geometry.attributes.position.array, local.attributes.position.array);
    assert.equal(mesh.material.color.getHex(), 0x0055be);
    const low = probe(mesh, x * 5, z * 5).point.y;
    close(low, 40 / 3 - 19.9 * Math.tan(25 * radians) * (5 / 9.9));
    for (const [sx, sz] of corners) {
      if (sx !== x || sz !== z) close(probe(mesh, sx * 5, sz * 5).point.y, 40 / 3 + 2.2);
    }
  }
});

test('Convex Corner forms a closed solid with two planes meeting at a diagonal ridge', () => {
  for (const [x, z] of cornerSizes) {
    for (const height of ['full', 'quad']) {
      const geometry = checkSlopedMeshes(convex, x, z, { height });
      checkCornerPlanes(geometry, x, z, height, CONVEX_CORNER);
      const count = x > 1 && z > 1 ? 1 : 0;
      assert.equal(geometry.userData.studCount, count);
      assert.equal(geometry.userData.slope.studCount, count);
      assert.equal(geometry.userData.slope.hasStuds, count === 1);
      close(geometry.boundingBox.max.y, (height === 'full' ? 40 / 3 : 10 / 3) + count * 2.2);
    }
  }
});

test('Convex Corner only studs the high corner and keeps every pocket below the roof', () => {
  for (const [x, z] of [[1, 1], [1, 5], [5, 1], [2, 2], [4, 3]]) {
    const mesh = new Mesh(convex(x, z, { height: 'quad', studHeight: 3.1 }));
    const body = 10 / 3, toe = (body + 3.1) / 2;
    close(mesh.geometry.userData.slope.toe, toe);
    for (let i = 0; i < x; i++) for (let j = 0; j < z; j++) {
      const cx = (i + 0.5 - x / 2) * 10, cz = (j + 0.5 - z / 2) * 10;
      const u = (10 * i + 4.9) / (x === 1 ? 9.8 : 10 * (x - 1) - 0.1);
      const v = (10 * j + 4.9) / (z === 1 ? 9.8 : 10 * (z - 1) - 0.1);
      const stud = x > 1 && z > 1 && i === x - 1 && j === z - 1;
      close(probe(mesh, cx, cz).point.y, stud ? body + 3.1 : toe + (body - toe) * Math.min(u, v));
      close(probe(mesh, cx, cz, true).point.y, 3.1);
    }
  }
  const flat = new Mesh(checkSlopedMeshes(convex, 3, 4, { height: 'quad', includeBottomPockets: false, pitch: 12, clearance: 0.4 }));
  close(flat.geometry.userData.slope.toe, 4 - 23.8 * Math.tan(25 * radians) / 4);
  close(probe(flat, 12, 18, true).point.y, 0);
});

test('Convex Corner shape 4 rotates its high stud clockwise through all four directions', () => {
  assert.equal(CONVEX_CORNER, 4);
  const high = [[5, 10], [-10, 5], [-5, -10], [10, -5]];
  for (const [direction, [x, z]] of high.entries()) {
    const id = encodeBrickId(2, 3, 'full', '#0055BF', { shapeType: CONVEX_CORNER, direction });
    const mesh = createBrickMesh(id);
    close(probe(mesh, x, z).point.y, 40 / 3 + 2.2);
    close(probe(mesh, -x, -z).point.y, 40 / 3 - 15 * Math.tan(25 * radians));
  }
});

test('Convex Inverted Slope is closed with a diagonal underside and a solid stud in every cell', () => {
  for (const [x, z] of cornerSizes) {
    for (const height of ['full', 'quad']) {
      const geometry = checkSlopedMeshes(convexInverted, x, z, { height });
      checkCornerPlanes(geometry, x, z, height, CONVEX_INVERTED_SLOPE);
      const profile = geometry.userData.slope;
      assert.equal(profile.inverted, true);
      assert.equal(profile.hasStuds, true);
      assert.equal(profile.studCount, x * z);
      assert.equal(geometry.userData.studCount, x * z);
      assert.equal(profile.pocketCount, x > 1 && z > 1 ? 1 : 0);
      const body = height === 'full' ? 40 / 3 : 10 / 3;
      close(geometry.boundingBox.min.y, 0);
      close(geometry.boundingBox.max.y, body + 2.2);
      // Raycasting each cell scans the whole mesh. Keep those probes on small parts.
      if (x * z > 32) continue;
      const mesh = new Mesh(geometry);
      for (let i = 0; i < x; i++) for (let j = 0; j < z; j++) {
        const cx = 10 * (i + 0.5 - x / 2), cz = 10 * (j + 0.5 - z / 2);
        close(probe(mesh, cx, cz).point.y, body + 2.2);
        close(probe(mesh, cx + 4, cz).point.y, body);
      }
    }
  }
});

test('Convex Inverted Slope has a single optional pocket at +X,+Z and keeps both custom inclines', () => {
  const options = { height: 'quad', pitch: 12, clearance: 0.4, studHeight: 3, angleDegrees: 15 };
  const drop = 23.8 * Math.tan(25 * radians) / 4;
  for (const includeBottomPockets of [true, false]) {
    const mesh = new Mesh(checkSlopedMeshes(convexInverted, 4, 3, { ...options, includeBottomPockets }));
    assert.equal(mesh.geometry.userData.slope.pocketCount, includeBottomPockets ? 1 : 0);
    close(probe(mesh, 18, 12, true).point.y, includeBottomPockets ? 3 : 0);
    const halfway = 6.75 / 2 - 1.5 * Math.tan(15 * radians);
    close(probe(mesh, 18 + halfway, 12, true).point.y, includeBottomPockets ? 1.5 : 0);
    close(probe(mesh, 18 + 4, 12, true).point.y, 0);
    close(probe(mesh, -18, 12, true).point.y, drop * 30 / 35.8);
    close(probe(mesh, 18, -12, true).point.y, drop * 18 / 23.8);
    close(probe(mesh, -18, -12).point.y, 7);
  }
});

test('Convex Inverted Slope shape 6 rotates its single seating cell clockwise', () => {
  assert.equal(CONVEX_INVERTED_SLOPE, 6);
  const seats = [[5, 10], [-10, 5], [-5, -10], [10, -5]];
  for (const [direction, [x, z]] of seats.entries()) {
    const id = encodeBrickId(2, 3, 'full', '#0055BF', { shapeType: CONVEX_INVERTED_SLOPE, direction });
    const mesh = createBrickMesh(id);
    close(probe(mesh, x, z, true).point.y, 2.2);
    close(probe(mesh, -x, -z, true).point.y, 15 * Math.tan(25 * radians));
  }
});

test('Inverted Inner Corner has two underside planes, a fully studded top and an L of pockets', () => {
  for (const [x, z] of cornerSizes) {
    for (const height of ['full', 'quad']) {
      const geometry = checkSlopedMeshes(invertedInner, x, z, { height });
      checkCornerPlanes(geometry, x, z, height, INVERTED_INNER_CORNER);
      const profile = geometry.userData.slope;
      assert.equal(profile.inverted, true);
      assert.equal(profile.studCount, x * z);
      assert.equal(profile.pocketCount, x > 1 && z > 1 ? x + z - 1 : Number(x * z > 1));
      const body = height === 'full' ? 40 / 3 : 10 / 3;
      close(geometry.boundingBox.min.y, 0);
      close(geometry.boundingBox.max.y, body + 2.2);
      if (x * z > 32) continue;
      const mesh = new Mesh(geometry);
      for (let i = 0; i < x; i++) for (let j = 0; j < z; j++) {
        const cx = 10 * (i + 0.5 - x / 2), cz = 10 * (j + 0.5 - z / 2);
        close(probe(mesh, cx, cz).point.y, body + 2.2);
        close(probe(mesh, cx + 4, cz).point.y, body);
        const pocket = (x > 1 && i === x - 1) || (z > 1 && j === z - 1);
        const rise = Math.min((profile.ridgeX - cx) * profile.gradeX, (profile.ridgeZ - cz) * profile.grade);
        close(probe(mesh, cx, cz, true).point.y, pocket ? 2.2 : rise);
      }
    }
  }
});

test('Inverted Inner Corner keeps the entire seating area when pockets are filled', () => {
  const options = { height: 'quad', pitch: 12, clearance: 0.4, studHeight: 3, pocketBaseSize: 8, angleDegrees: 15 };
  for (const includeBottomPockets of [true, false]) {
    const geometry = checkSlopedMeshes(invertedInner, 5, 3, { ...options, includeBottomPockets });
    const { runX, run, pocketCount, toe } = geometry.userData.slope;
    assert.equal(pocketCount, includeBottomPockets ? 7 : 0);
    close(toe, 4 - 23.8 * Math.tan(25 * radians) / 4);
    close(flatArea(geometry, 0) / (59.6 * 35.6 - runX * run - pocketCount * 8 ** 2), 1);
    const mesh = new Mesh(geometry);
    for (const [x, z] of [[-24, 12], [24, 12], [24, -12]]) {
      close(probe(mesh, x, z, true).point.y, includeBottomPockets ? 3 : 0);
      close(probe(mesh, x + 4 - 1.5 * Math.tan(15 * radians), z, true).point.y, includeBottomPockets ? 1.5 : 0);
    }
    for (const [x, z] of [[1, 4], [4, 1]]) checkSlopedMeshes(invertedInner, x, z, { includeBottomPockets });
  }
});

test('Inverted Inner Corner shape 7 rotates the lifted corner and all three seats together', () => {
  const corners = [[-5, -5], [5, -5], [5, 5], [-5, 5]];
  for (let direction = 0; direction < 4; direction++) {
    const id = encodeBrickId(2, 2, 'full', '#008F4C', { shapeType: INVERTED_INNER_CORNER, direction });
    const mesh = createBrickMesh(id);
    for (const [i, [x, z]] of corners.entries()) {
      close(probe(mesh, x, z, true).point.y, i === direction ? 19.9 * Math.tan(25 * radians) * 5 / 9.9 : 2.2);
    }
  }
});

test('Ridge Tile has two equal studless slopes and a pocket under every cell', () => {
  for (const [x, z] of [[1, 1], [1, 32], [32, 1], [2, 4], [3, 3], [32, 32]]) {
    for (const height of ['full', 'quad']) {
      const geometry = checkSlopedMeshes(ridgeTile, x, z, { height });
      const profile = geometry.userData.slope;
      const body = height === 'full' ? 40 / 3 : 10 / 3;
      const toe = height === 'full' ? body - 19.9 * Math.tan(25 * radians) : 2.6;
      const run = 5 * z - 0.1;
      assert.equal(profile.ridgeTile, true);
      assert.equal(profile.hasStuds, false);
      assert.equal(geometry.userData.studCount, 0);
      assert.equal(profile.pocketCount, x * z);
      close(profile.ridgeZ, 0);
      close(profile.run, run);
      close(profile.toe, toe);
      close(profile.angleDegrees, Math.atan((body - toe) / run) / radians);
      close(geometry.boundingBox.max.y, body);
      if (x * z > 32) continue;
      const mesh = new Mesh(geometry);
      for (const t of [-0.999, -0.5, 0, 0.5, 0.999]) {
        close(probe(mesh, 0.31, run * t).point.y, body - Math.abs(t) * (body - toe));
      }
      for (let i = 0; i < x; i++) for (let j = 0; j < z; j++) {
        const cx = 10 * (i + 0.5 - x / 2), cz = 10 * (j + 0.5 - z / 2);
        close(probe(mesh, cx, cz, true).point.y, 2.2);
        close(probe(mesh, cx + 4, cz, true).point.y, 0);
      }
    }
  }
});

test('Ridge Tile clears deep pockets and uses the full drop with a flat underside', () => {
  const options = { height: 'quad', pitch: 12, clearance: 0.4, studHeight: 3.8, baseSize: 1 };
  const deep = checkSlopedMeshes(ridgeTile, 2, 3, options);
  close(deep.userData.slope.toe, 3.9);
  close(deep.userData.slope.run, 17.8);
  assert.throws(() => ridgeTile(2, 3, { ...options, studHeight: 4 }), RangeError);
  // The ceiling still fits, but the eave would round up to the ridge in Float32.
  assert.throws(() => ridgeTile(2, 3, { height: 'quad', studHeight: 3.3333331 }), /Reduce pocket depth/);
  const flat = checkSlopedMeshes(ridgeTile, 2, 3, { ...options, includeBottomPockets: false });
  close(flat.userData.slope.toe, 4 - 23.8 * Math.tan(25 * radians) / 4);
  assert.equal(flat.userData.slope.pocketCount, 0);
  assert.equal(flat.attributes.position.count / 3, 16);
  close(probe(new Mesh(flat), 6, 12, true).point.y, 0);
});

test('Ridge Tile turns the crest and both eaves together through all four directions', () => {
  for (let direction = 0; direction < 4; direction++) {
    const id = encodeBrickId(2, 4, 'full', '#C45A2A', { shapeType: RIDGE_TILE, direction });
    const mesh = createBrickMesh(id);
    assert.equal(mesh.material.color.getHex(), 0xc25928);
    const heightAt = (x, z) => (direction % 2 ? probe(mesh, z, x) : probe(mesh, x, z)).point.y;
    for (const sign of [-1, 1]) {
      close(heightAt(sign * 9, 0), 40 / 3);
      close(heightAt(0, sign * 18), 40 / 3 - 18 * Math.tan(25 * radians));
    }
  }
});

test('Tile has a closed shell with a level, studless top across the whole footprint', () => {
  for (const [x, z] of [[1, 1], [1, 32], [32, 1], [2, 4], [32, 32]]) {
    for (const height of ['full', 'quad']) {
      const body = height === 'full' ? 40 / 3 : 10 / 3;
      const geometry = tile(x, z, { height, allowTJunctions: false });
      checkFlatFaces(geometry, body, 0, x * z);
      assert.equal(geometry.userData.studCount, 0);
      assert.equal(geometry.userData.slope, undefined);
      const { min, max } = geometry.boundingBox;
      close(min.x, -5 * x + 0.1);
      close(max.x, 5 * x - 0.1);
      close(min.z, -5 * z + 0.1);
      close(max.z, 5 * z - 0.1);
      close(min.y, 0);
      close(max.y, body);
      const { position, normal } = geometry.attributes;
      for (let i = 0; i < position.count; i++) {
        if (normal.getY(i) <= 0) continue;
        close(normal.getY(i), 1);
        close(position.getY(i), body);
      }
    }
  }
});

test('the 2×4 Quad Tile has a standard tapered pocket under every cell', () => {
  const mesh = new Mesh(tile(2, 4, { height: 'quad', allowTJunctions: false }));
  const halfway = 6.75 / 2 - 1.1 * Math.tan(20 * radians);
  for (const x of [-5, 5]) for (const z of [-15, -5, 5, 15]) {
    close(probe(mesh, x, z).point.y, 10 / 3);
    close(probe(mesh, x, z, true).point.y, 2.2);
    close(probe(mesh, x + halfway, z, true).point.y, 1.1);
    close(probe(mesh, x, z + 3.4, true).point.y, 0);
  }
});

test('Tile accepts custom pocket depth and pitch or a completely flat underside', () => {
  // The stud base width is irrelevant to a Tile, even if its taper would leave no tip.
  const options = { pitch: 12, clearance: 0.4, height: 4, studHeight: 3, baseSize: 1, allowTJunctions: false };
  const mesh = new Mesh(tile(3, 2, options));
  checkFlatFaces(mesh.geometry, 4, 0, 6);
  close(mesh.geometry.boundingBox.max.x, 17.8);
  close(mesh.geometry.boundingBox.max.z, 11.8);
  close(probe(mesh, 12, 6).point.y, 4);
  close(probe(mesh, 12, 6, true).point.y, 3);
  assert.throws(() => tile(3, 2, { ...options, studHeight: 4 }), RangeError);
  const flat = tile(3, 2, { ...options, includeBottomPockets: false });
  checkFlatFaces(flat, 4, 0, 0);
  const { position } = flat.attributes;
  for (let i = 0; i < position.count; i++) {
    assert.ok(position.getY(i) === 0 || position.getY(i) === 4);
  }
});

test('3×3 Round Brick seats over all nine plate studs and grips the five in a cross', () => {
  for (const height of ['full', 'quad']) {
    const geometry = roundBrick(3, 3, { height });
    checkSolid(geometry);
    const { round, studCount } = geometry.userData;
    assert.equal(studCount, 5);
    assert.equal(round.pocketCount, 5);
    assert.equal(round.partialPocketCount, 4);
    assert.equal(round.partialPocketSize, 7);
    assert.equal(round.segments, 72);
    const { position } = geometry.attributes;
    assert.equal(position.count / 3, 628);
    const mesh = new Mesh(geometry);
    const h = height === 'full' ? 40 / 3 : 10 / 3;
    // The top edge of the outer wall retains its original diameter.
    const rim = new Set();
    for (let i = 0; i < position.count; i++) {
      if (position.getY(i) !== Math.fround(h)) continue;
      const x = position.getX(i), z = position.getZ(i);
      if (Math.hypot(x, z) < 14) continue;
      close(Math.hypot(x, z), 14.9);
      rim.add([x, z].join(','));
    }
    assert.equal(rim.size, 72);
    for (const x of [-10, 0, 10]) for (const z of [-10, 0, 10]) {
      const feature = x === 0 || z === 0 ? 2.2 : 0;
      close(probe(mesh, x, z).point.y, h + feature);
      close(probe(mesh, x, z, true).point.y, 2.2);
    }
    // Each corner cut clears the full 6.8 mm stud base to tip height.
    // Check both inner walls and the narrow area just inside the rim.
    for (const sx of [-1, 1]) for (const sz of [-1, 1]) {
      for (const [x, z] of [[6.6, 6.6], [6.6, 13.3], [13.3, 6.6], [10.5, 10.5]]) {
        close(probe(mesh, sx * x, sz * z, true).point.y, 2.2);
      }
      close(probe(mesh, sx * 6.4, sz * 10, true).point.y, 0);
      close(probe(mesh, sx * 10, sz * 6.4, true).point.y, 0);
    }
    const outside = new Raycaster(new Vector3(12, 100, 12), new Vector3(0, -1, 0));
    assert.equal(outside.intersectObject(mesh).length, 0);
  }
});

test('Round Brick clearance follows custom widths and depth, and switches off with pockets', () => {
  const options = { pitch: 12, clearance: .4, baseSize: 8, pocketBaseSize: 8.2, studHeight: 3 };
  const mesh = new Mesh(roundBrick(3, 3, options));
  checkSolid(mesh.geometry);
  close(mesh.geometry.userData.round.partialPocketSize, 8.6);
  close(probe(mesh, 7.8, 12, true).point.y, 3);
  close(probe(mesh, 7.6, 12, true).point.y, 0);
  const flat = new Mesh(roundBrick(3, 3, { ...options, includeBottomPockets: false }));
  checkSolid(flat.geometry);
  assert.equal(flat.geometry.userData.round.pocketCount, 0);
  assert.equal(flat.geometry.userData.round.partialPocketCount, 0);
  assert.equal(flat.geometry.userData.studCount, 5);
  close(probe(flat, 12, 12, true).point.y, 0);
  close(probe(flat, 0, 0, true).point.y, 0);
});

test('Round Brick shares exact rim intersections on long elliptical footprints', () => {
  // These cuts fall midway between adjacent Float32 coordinates.
  checkSolid(roundBrick(7, 25));
  checkSolid(roundBrick(21, 23, { height: 'quad' }));
});

test('Round Brick fits whole squares to the rim, including custom pockets and narrow sizes', () => {
  for (const [x, z, count, partial] of [[1, 1, 1, 0], [1, 2, 0, 2], [2, 1, 0, 2], [2, 2, 0, 4], [2, 4, 4, 4], [32, 32, 764, 76]]) {
    const geometry = roundBrick(x, z, { allowTJunctions: false });
    checkSolid(geometry);
    assert.equal(geometry.userData.studCount, count);
    assert.equal(geometry.userData.round.pocketCount, count);
    assert.equal(geometry.userData.round.partialPocketCount, partial);
    close(geometry.boundingBox.max.y, 40 / 3 + (count ? 2.2 : 0));
  }
  const sizes = { baseSize: 3.8, pocketBaseSize: 3.75 };
  const small = roundBrick(2, 2, sizes);
  checkSolid(small);
  assert.equal(small.userData.round.pocketCount, 4);
  assert.equal(roundBrick(2, 2, { baseSize: 3.8 }).userData.studCount, 0);
  const flat = roundBrick(2, 2, { baseSize: 3.8, includeBottomPockets: false });
  checkSolid(flat);
  assert.equal(flat.userData.studCount, 4);
  assert.equal(flat.userData.round.pocketCount, 0);
  close(probe(new Mesh(flat), 5, 5, true).point.y, 0);
});

test('Round Brick rotates the elliptical wall and its connector grid together', () => {
  for (let direction = 0; direction < 4; direction++) {
    const mesh = createBrickMesh(encodeBrickId(2, 4, 'full', '#2576C2', { shapeType: ROUND_BRICK, direction }));
    const { max } = new Box3().setFromObject(mesh);
    close(max.x, direction % 2 ? 19.9 : 9.9);
    close(max.z, direction % 2 ? 9.9 : 19.9);
    close(probe(mesh, 5, 5).point.y, 40 / 3 + 2.2);
    const [x, z] = direction % 2 ? [15, 0] : [0, 15];
    close(probe(mesh, x, z).point.y, 40 / 3);
  }
});

test('4×1 Arch Brick spans a clear tunnel between two pocketed feet', () => {
  for (const height of ['full', 'quad']) {
    const h = height === 'full' ? 40 / 3 : 10 / 3;
    const rise = height === 'full' ? 10 : 2.5;
    const print = archBrick(4, 1, { height, allowTJunctions: false });
    const preview = archBrick(4, 1, { height });
    close(checkSolid(print), checkTriangles(preview, false));
    assert.equal(print.attributes.position.count / 3, 240);
    assert.equal(preview.attributes.position.count / 3, 228);
    assert.equal(print.userData.studCount, 4);
    assert.deepEqual(print.userData.arch, { radiusX: 10, rise, segments: 32, pocketCount: 2 });
    const mesh = new Mesh(print);
    for (const x of [-15, -5, 5, 15]) close(probe(mesh, x, 0).point.y, h + 2.2);
    for (const sign of [-1, 1]) {
      close(probe(mesh, sign * 15, 0, true).point.y, 2.2);
      close(probe(mesh, sign * 11, 0, true).point.y, 0);
      close(probe(mesh, sign * 10 / Math.SQRT2, 0, true).point.y, rise / Math.SQRT2);
    }
    for (const z of [-4.8, 0, 4.8]) close(probe(mesh, 0, z, true).point.y, rise);
    // Look through the opening, then aim just above its crown.
    for (const sign of [-1, 1]) {
      const wallAt = y => new Raycaster(new Vector3(0, y, -20 * sign), new Vector3(0, 0, sign)).intersectObject(mesh);
      assert.equal(wallAt(rise - 0.1).length, 0);
      close(wallAt(rise + 0.1)[0].point.z, -4.9 * sign);
    }
  }
});

test('Arch Brick changes span with width, extrudes along Z, and retains plain feet below three cells', () => {
  for (const [x, z] of [[1, 1], [1, 32], [2, 4], [3, 2], [6, 3], [32, 32]]) {
    for (const includeBottomPockets of [true, false]) {
      const geometry = archBrick(x, z, { includeBottomPockets, allowTJunctions: false });
      checkSolid(geometry);
      const { arch, studCount } = geometry.userData;
      assert.equal(studCount, x * z);
      const count = includeBottomPockets && x >= 3 ? 2 * z : 0;
      assert.equal(arch.pocketCount, count);
      close(arch.radiusX, x >= 3 ? 5 * (x - 2) : (10 * x - 0.2) / 4);
      const mesh = new Mesh(geometry);
      close(probe(mesh, 0, (z - 1) * 5, true).point.y, 10);
      const foot = (arch.radiusX + 5 * x - 0.1) / 2;
      for (const side of [-1, 1]) {
        close(probe(mesh, side * foot, (z - 1) * 5, true).point.y, count ? 2.2 : 0);
      }
    }
  }
  const options = { pitch: 12, clearance: 0.4, height: 'quad', studHeight: 4 };
  assert.throws(() => archBrick(3, 1, options), /pocket/);
  const narrow = archBrick(2, 1, { ...options, allowTJunctions: false });
  checkSolid(narrow);
  close(narrow.userData.arch.rise, 3);
  close(narrow.userData.arch.radiusX, 5.9);
});

test('Arch Brick rotates the opening and both feet through all four directions', () => {
  for (let direction = 0; direction < 4; direction++) {
    const id = encodeBrickId(4, 1, 'full', '#E5AD52', { shapeType: ARCH_BRICK, direction });
    const mesh = createBrickMesh(id);
    const bottomAt = x => (direction % 2 ? probe(mesh, 0, x, true) : probe(mesh, x, 0, true)).point.y;
    close(bottomAt(0), 10);
    for (const x of [-15, 15]) close(bottomAt(x), 2.2);
  }
});
