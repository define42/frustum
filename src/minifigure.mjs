import * as THREE from 'three';
import { normalizeFigure, rgb } from './figure-settings.mjs';
export { DEFAULT_FIGURE, normalizeFigure, POSES } from './figure-settings.mjs';

// Profiles are in millimetres at a 10 mm pitch. A section gives its center
// and two radii. Powers below one flatten the sides of the superellipse.
const UP = 0, FRONT = 1, RIGHT = 2;
const INK = 0x182338, SOLE = 0x273650, MILK = 0xfffcf1, BRASS = 0xffcf56;

function ring(axis, n, power, [x, y, z, a, b]) {
  const scale = Math.cos(Math.PI / n);
  const curve = t => Math.sign(t) * (Math.abs(t) / scale) ** power;
  return Array.from({ length: n }, (_, i) => {
    const theta = (2 * i + 1) * Math.PI / n;
    const u = a * curve(Math.cos(theta)), v = b * curve(Math.sin(theta));
    if (axis === FRONT) return [x + u, y - v, z];
    if (axis === RIGHT) return [x, y - u, z + v];
    return [x + u, y, z + v];
  });
}

// Twelve vertices make a square opening mate with the rounded boot rim.
function square(x, y, r) {
  const points = [];
  for (const [u, v] of [[1, 0], [0, 1], [-1, 0], [0, -1]]) {
    for (const [a, b] of [[1, 1 / 3], [1, 1], [1 / 3, 1]]) {
      points.push([x + r * (a * u - b * v), y, r * (a * v + b * u)]);
    }
  }
  return points;
}

// Called by createFrustumBrickGeometry with validated dimensions.
export function createFigureGeometry(settings, color = 0xffffff, scale, foot, pocket) {
  const { headColor, armColor, handColor, legColor, hairStyle, hairColor, pose } = normalizeFigure(settings);
  const primary = rgb(color);
  const points = [], paints = [];
  function triangle(tint, a, b, c) {
    points.push(a, b, c);
    paints.push(tint ?? primary);
  }
  // Each pair of sections forms a strip, optionally with its own color.
  function shell(rows, color, bands = []) {
    const n = rows[0].length;
    const center = row => row[0].map((x, i) => (x + row[n / 2][i]) / 2);
    const bottom = center(rows[0]), top = center(rows.at(-1));
    for (let i = 0; i < n; i++) {
      const j = (i + 1) % n;
      triangle(color, bottom, rows[0][i], rows[0][j]);
      for (let k = 1; k < rows.length; k++) {
        const a = rows[k - 1], b = rows[k], c = bands[k - 1] ?? color;
        triangle(c, a[i], b[i], b[j]);
        triangle(c, a[i], b[j], a[j]);
      }
      triangle(color, top, rows.at(-1)[j], rows.at(-1)[i]);
    }
  }
  function loft(axis, n, power, color, rows, bands) {
    shell(rows.map(row => ring(axis, n, power, row)), color, bands);
  }

  // The head turns with the facial features. Other joints swing about X.
  function joint(start, degrees, pivot, leg = false) {
    if (!degrees) return;
    const angle = degrees * Math.PI / 180, c = Math.cos(angle), s = Math.sin(angle);
    let floor = 0;
    for (let i = start; i < points.length; i++) {
      const [x, y, z] = points[i];
      points[i] = pivot === null ? [c * x - s * z, y, s * x + c * z]
        : [x, pivot + (y - pivot) * c + z * s, z * c - (y - pivot) * s];
      floor = Math.min(floor, points[i][1]);
    }
    // A small hip swing can lower the heel. Keep the standing boot seated.
    if (leg && floor < 0) for (let i = start; i < points.length; i++) points[i][1] -= floor;
  }

  function torso() {
    // Trousers, belt and polished clasp.
    loft(UP, 12, 0.32, legColor, [
      [0, 15.9, 0, 8.5, 3.8], [0, 17.4, 0, 9.35, 4.85],
      [0, 19.8, 0, 9.35, 4.85], [0, 20.7, 0, 8.8, 4.4],
    ]);
    loft(UP, 12, 0.32, INK, [
      [0, 18.7, 0, 9.4, 4.9], [0, 19, 0, 9.55, 5.12],
      [0, 20.4, 0, 9.55, 5.12], [0, 20.7, 0, 9.4, 4.9],
    ]);
    loft(FRONT, 8, 0.35, BRASS, [[0, 19.7, 4.9, 2.15, 1.24], [0, 19.7, 5.6, 1.93, 1.05]]);
    loft(FRONT, 8, 0.3, INK, [[0, 19.7, 5.5, 1.19, 0.47], [0, 19.7, 5.7, 1.19, 0.47]]);

    // Tapered jacket, rolled collar, and a compass rose on a hexagonal patch.
    loft(UP, 16, 0.36, null, [
      [0, 20.5, 0, 8.65, 4.98], [0, 21, 0, 9.65, 5.5],
      [0, 22.1, 0, 9.65, 5.5], [0, 23, 0, 9.35, 5.45],
      [0, 33.65, 0, 8.2, 5.3], [0, 35.4, 0, 7.7, 4.9],
      [0, 36.6, 0, 6.05, 4.4], [0, 36.9, 0, 5.3, 4],
    ], [null, MILK]);
    loft(UP, 16, 0.9, headColor, [
      [0, 36.5, 0, 3.85, 3.5], [0, 39.3, 0, 3.85, 3.5],
    ]);
    loft(UP, 16, 0.8, MILK, [
      [0, 35.9, 0, 5.65, 4.9], [0, 36.7, 0, 5.9, 4.95], [0, 37.25, 0, 4.75, 4],
    ]);
    loft(FRONT, 6, 1, BRASS, [
      [0, 29, 4.9, 3.55, 3.65], [0, 29, 5.8, 3.55, 3.65], [0, 29, 6.02, 3.24, 3.34],
    ]);
    loft(FRONT, 6, 1, SOLE, [[0, 29, 5.95, 2.9, 3], [0, 29, 6.1, 2.9, 3]]);
    const star = z => Array.from({ length: 8 }, (_, i) => {
      const r = i % 2 ? 0.99 : 2.41, angle = i * Math.PI / 4;
      return [r * Math.cos(angle), 29 - r * Math.sin(angle), z];
    });
    shell([star(6.05), star(6.3)], MILK);
  }

  function leg(side, angle) {
    const x = side * 5, start = points.length;
    const boot = [
      [x, 0, 0, foot * 0.945, foot * 0.945], [x, 0.55, 0, foot, foot],
      [x, 1.28, 0, foot, foot], [x, 1.56, 0, foot * 0.98, foot * 0.98],
      [x, 3.5, 0, foot * 0.96, foot * 0.98], [x, 4.47, -0.22, foot * 0.91, foot * 0.92],
      [x, 5, 0, foot * 0.83, foot * 0.82],
    ].map(row => ring(UP, 12, 0.28, row));
    const bands = [INK, INK, MILK, SOLE, SOLE, SOLE];
    if (pocket) {
      boot.unshift(square(x, pocket.depth, pocket.top), square(x, 0, pocket.base));
      bands.unshift(INK, INK);
    }
    shell(boot, INK, bands);
    loft(UP, 12, 0.32, legColor, [
      [x, 4.45, 0, 4.05, 4.05], [x, 5.2, 0, 4.5, 4.3],
      [x, 6.45, 0, 4.5, 4.3], [x, 6.9, 0, 4.27, 4.05],
      [x, 15.8, 0, 4.56, 4.45], [x, 17.45, 0, 4.1, 3.55],
    ]);
    joint(start, angle, 16.25, true);
  }

  function arm(side, angle) {
    const start = points.length;
    loft(UP, 12, 0.78, armColor, [
      [12.95 * side, 22.6, 1.5, 2.62, 2.95], [12.95 * side, 23.2, 1.4, 3.05, 3.3],
      [12.95 * side, 24.7, 1.05, 3.05, 3.35], [12.8 * side, 25.15, 0.85, 2.9, 3.2],
      [12.4 * side, 28.1, 0, 3.08, 3.4], [11.4 * side, 33.3, 0, 3.8, 4.06],
      [11.2 * side, 34.93, 0, 3.4, 3.8], [11 * side, 36.21, 0, 2.3, 2.7],
      [11 * side, 36.6, 0, 1.15, 1.38],
    ], [INK, MILK]);
    loft(UP, 12, 0.72, handColor, [
      [13 * side, 17.5, 2.8, 1.24, 1.55], [13 * side, 18.25, 2.65, 2.4, 2.6],
      [13 * side, 19.8, 2.55, 2.81, 3.1], [13 * side, 21.3, 2.35, 2.6, 2.91],
      [13 * side, 22.4, 1.78, 1.92, 1.96], [13 * side, 23.15, 1.55, 1.9, 1.89],
    ]);
    loft(UP, 8, 1, handColor, [
      [11.8 * side, 19.9, 4.55, 0.82, 0.78], [11.67 * side, 21, 4.55, 1.36, 1.35],
      [11.8 * side, 22.1, 4.15, 0.84, 0.77],
    ]);
    joint(start, angle, 33.3);
  }

  function head() {
    const start = points.length;
    loft(UP, 24, 0.65, headColor, [
      [0, 37.9, 0, 5.45, 4.5], [0, 38.45, 0, 7.08, 5.95],
      [0, 39.82, 0, 8.23, 6.93], [0, 41.5, 0, 8.65, 7.25],
      [0, 48.95, 0, 8.65, 7.25], [0, 50.55, 0, 8.25, 6.95],
      [0, 52.13, 0, 6.84, 5.96], [0, 53.03, 0, 4.74, 4.05],
      [0, 160 / 3, 0, 2.78, 2.3],
    ]);
    for (const s of [-1, 1]) {
      loft(UP, 8, 1, headColor, [
        [8.44 * s, 42.39, 0, 0.55, 0.76], [8.44 * s, 43.9, 0, 1.13, 1.42],
        [8.44 * s, 45.33, 0, 0.87, 1.03], [8.44 * s, 45.69, 0, 0.45, 0.58],
      ]);
      const x = s * 3.08;
      loft(FRONT, 12, 1, INK, [
        [x, 45.55, 6.55, 1.05, 1.47], [x, 45.55, 7.35, 1.08, 1.51],
        [x, 45.55, 7.54, 0.86, 1.28],
      ]);
      loft(FRONT, 8, 1, MILK, [
        [x - 0.29, 46.14, 7.5, 0.34, 0.37], [x - 0.29, 46.14, 7.61, 0.33, 0.36],
      ]);
      loft(RIGHT, 6, 1, INK, [
        [x - 1.4, 48.38 + s * 0.21, 7.02, 0.13, 0.29],
        [x - 0.65, 48.79 + s * 0.1, 7.04, 0.27, 0.38],
        [x + 0.65, 48.79 - s * 0.1, 7.04, 0.27, 0.38],
        [x + 1.4, 48.38 - s * 0.21, 7.02, 0.13, 0.29],
      ]);
    }
    const smile = [];
    for (let i = -5; i <= 5; i++) {
      const x = i / 5;
      smile.push([x * 2.74, 41.77 + 1.21 * x * x, 7.22, Math.abs(i) === 5 ? 0.17 : 0.34, 0.28]);
    }
    loft(RIGHT, 6, 1, INK, smile);
    if (hairStyle !== 'none') hair();
    joint(start, pose.head, null);
  }

  function hair() {
    // Following the head's 24 meridians gives a fitted cap. Drop the hem
    // at the temples and nape while keeping the brow line clear.
    const bob = hairStyle === 'bob';
    const bun = hairStyle === 'bun';
    const hem = bob
      ? [49.78, 49.86, 49.5, 47.69, 40.1, 39.44, 39.2, 39, 39.1, 39.35, 39.44, 39.5]
      : [50.55, 50.72, 49.78, 47.62, 46.2, 45.92, 45.84, 43.18, 42.6, 42.02, 41.7, 41.5];
    const edge = ring(UP, 24, 0.65, [0, 0, 0, 1, 1]);
    const skirt = (rx, rz, lift, blend) => edge.map(([x, , z], i) => {
      const t = i < 6 ? 5 - i : i < 18 ? i - 6 : 29 - i;
      const low = hem[t] + (bun && t < 4 ? 0.48 : 0);
      return [x * rx, low + (51.95 - low) * blend + lift, z * rz - 0.08];
    });
    shell([
      skirt(8, 6.55, 0.27, 0),
      skirt(bob ? 9.56 : 8.98, 7.65, 0, 0),
      skirt(bob ? 9.97 : 9.33, 8, 0.48, 0),
      skirt(bob ? 10.1 : 9.42, 8.15, 0, 0.72),
      ring(UP, 24, 0.65, [0, 51.95, -0.15, 9.12, 7.83]),
      ring(UP, 24, 0.69, [0, 53.58, -0.32, 7.65, 6.65]),
      ring(UP, 24, 0.77, [0, 54.59, -0.45, 5.36, 4.77]),
      ring(UP, 24, 0.88, [0, 55, -0.6, 2.44, 2.25]),
    ], hairColor);
    for (const s of [-1, 1]) {
      if (bob) {
        // Curled locks just in front of the ears.
        loft(UP, 10, 0.65, hairColor, [
          [7.28 * s, 39.87, 4.01, 0.69, 0.62], [8.18 * s, 41.32, 4.02, 1.08, 1.45],
          [8.45 * s, 45.92, 4.16, 1.11, 1.69], [8.02 * s, 49.12, 4.64, 1.17, 1.52],
          [7.36 * s, 51.75, 4.05, 0.73, 1.08],
        ]);
      } else {
        loft(UP, 8, 0.54, hairColor, [
          [8.36 * s, 43.94, 3.25, 0.31, 0.49], [8.59 * s, 45.44, 3.38, 0.64, 0.96],
          [8.41 * s, 47.98, 3.78, 0.78, 1.44], [7.9 * s, 50.65, 3.82, 0.35, 0.96],
        ]);
      }
    }
    if (hairStyle === 'swept') {
      // Two offset waves leave a curved part visible across the crown.
      loft(RIGHT, 12, 0.83, hairColor, [
        [-9.04, 51.44, 0.72, 0.43, 0.71], [-7.8, 52.96, 1.82, 1.46, 2.07],
        [-4.6, 54.23, 2.94, 2.15, 2.83], [-1.18, 54.89, 3.17, 2.28, 2.89],
        [1.69, 54.66, 3.02, 2.16, 2.55], [4.12, 53.28, 2.72, 0.97, 2.02],
      ]);
      loft(RIGHT, 12, 0.82, hairColor, [
        [-9.25, 49.24, 4.22, 0.36, 0.56], [-8.65, 49.68, 4.85, 1.26, 1.44],
        [-7.12, 50.27, 5.61, 2.06, 2.12], [-4.47, 51.63, 6.46, 2.09, 2.42],
        [-1.28, 52.45, 6.69, 2.35, 2.58], [1.94, 53.04, 6.14, 2.51, 2.55],
        [4.18, 52.8, 5.76, 1.96, 2.08], [5.91, 52.09, 5.22, 0.94, 1.26],
      ]);
    } else if (bun) {
      loft(UP, 16, 1, BRASS, [
        [0, 53.36, -3.1, 3.52, 3.36], [0, 54.6, -3.36, 3.85, 3.74],
        [0, 55.55, -3.53, 3.44, 3.34],
      ]);
      loft(UP, 16, 0.86, hairColor, [
        [0, 54.82, -3.56, 3.2, 3.06], [0, 55.84, -3.93, 4.56, 4.33],
        [0, 57.76, -4.25, 5.15, 4.83], [0, 59.72, -4.35, 4.69, 4.36],
        [0, 61.2, -4.28, 3.25, 3.09], [0, 61.78, -4.12, 1.49, 1.48],
      ]);
    }
  }

  torso();
  leg(-1, pose.rightLeg);
  arm(-1, pose.rightArm);
  leg(1, pose.leftLeg);
  arm(1, pose.leftArm);
  head();
  return buffers(points, paints, scale, pocket);
}

function buffers(points, paints, scale, pocket) {
  const floor = points.reduce((y, p) => Math.min(y, p[1]), Infinity);
  const positions = [], normals = [], uvs = [], colors = [];
  const tint = new THREE.Color();
  const a = new THREE.Vector3(), n = new THREE.Vector3(), side = new THREE.Vector3();
  for (let i = 0; i < points.length; i += 3) {
    a.fromArray(points[i]);
    n.fromArray(points[i + 1]).sub(a).cross(side.fromArray(points[i + 2]).sub(a)).normalize();
    tint.setHex(paints[i / 3]);
    for (let j = i; j < i + 3; j++) {
      const [x, y, z] = points[j];
      positions.push(x * scale, (y - floor) * scale, z * scale);
      normals.push(n.x, n.y, n.z);
      colors.push(tint.r, tint.g, tint.b);
    }
    uvs.push(0, 0, 1, 0, 0, 1);
  }
  const geometry = new THREE.BufferGeometry();
  geometry.userData.studCount = 0;
  geometry.userData.pocketCount = pocket ? 2 : 0;
  geometry.setAttribute('position', new THREE.Float32BufferAttribute(positions, 3));
  geometry.setAttribute('normal', new THREE.Float32BufferAttribute(normals, 3));
  geometry.setAttribute('uv', new THREE.Float32BufferAttribute(uvs, 2));
  geometry.setAttribute('color', new THREE.Float32BufferAttribute(colors, 3));
  geometry.computeBoundingBox();
  geometry.computeBoundingSphere();
  return geometry;
}
