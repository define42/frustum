import * as THREE from 'three';
import {
  RECTANGULAR, SLOPE, INNER_CORNER, TILE, CONVEX_CORNER, INVERTED_SLOPE, CONVEX_INVERTED_SLOPE,
} from './brick-id.mjs';

export const SUPPORTED_SHAPES = Object.freeze([
  RECTANGULAR, SLOPE, INNER_CORNER, TILE, CONVEX_CORNER, INVERTED_SLOPE, CONVEX_INVERTED_SLOPE,
]);

export function hasPocketRow(shapeType, studsZ, studsX) {
  if (shapeType === CONVEX_INVERTED_SLOPE) return studsX > 1 && studsZ > 1;
  return shapeType !== INVERTED_SLOPE || studsZ > 1;
}

// Studio can reveal hidden dimensions when resizing restores studs or pockets.
export class StudFitError extends RangeError {}
export class PocketFitError extends RangeError {}

/**
 * A flat-shaded brick centered on X and Z, with the bottom face at Y = 0.
 * All linear dimensions are in millimetres. The angle of each face is measured
 * from vertical in a section through the middle of the square.
 * The body height excludes studs. Set height to 'full' (default, 4 × pitch / 3)
 * or 'quad' (pitch / 3). The exact numeric heights are also accepted.
 * Clearance is the total gap between adjacent bricks on the same grid.
 * By default the pocket is 0.05 mm narrower than the stud across its
 * full width. Use pocketBaseSize = baseSize for a nominal line-to-line fit.
 * The Slope (shapeType 1) has a smooth slope toward −Z and one rear stud
 * row, except at length 1 where the slope occupies the entire top.
 * The Inner Corner (shapeType 2) adds a second face sloping toward −X.
 * Their diagonal valley ends at the (−X, −Z) corner of the footprint.
 * The Tile (shapeType 3) has a smooth, flat top at the chosen body height.
 * Its studHeight sets pocket depth only.
 * The Convex Corner (shapeType 4) has a diagonal ridge rising toward +X,+Z.
 * A single stud sits at the high corner when both counts exceed one.
 * The Inverted Slope (shapeType 5) has a flat deck with solid studs. The underside
 * rises toward −Z, leaving only the rear row for pockets at lengths ≥ 2.
 * The Convex Inverted Slope (shapeType 6) also rises toward −X underneath,
 * leaving one pocket at +X,+Z when both dimensions exceed one cell.
 * Brick and Tile decks allow T-junctions by default. For a print mesh
 * whose triangles share complete edges, set allowTJunctions to false.
 */
export function createFrustumBrickGeometry(studsX = 2, studsZ = 4, options = {}) {
  const {
    shapeType = RECTANGULAR,
    pitch = 10,
    clearance = 0.2,
    height: requestedHeight = 'full',
    studHeight = 2.2,
    baseSize = 6.8,
    angleDegrees = 20,
    pocketBaseSize = 6.75,
    includeBottomPockets = true,
    allowTJunctions = true,
  } = options;
  if (!SUPPORTED_SHAPES.includes(shapeType)) {
    throw new RangeError('No geometry is defined for shape type ' + shapeType + '.');
  }

  if (![studsX, studsZ].every(n => Number.isSafeInteger(n) && n > 0)) {
    throw new RangeError('Stud counts must be positive integers.');
  }
  const tile = shapeType === TILE;
  const inverted = shapeType === INVERTED_SLOPE || shapeType === CONVEX_INVERTED_SLOPE;
  const pockets = includeBottomPockets && hasPocketRow(shapeType, studsZ, studsX);
  const convex = shapeType === CONVEX_CORNER || shapeType === CONVEX_INVERTED_SLOPE;
  const corner = shapeType === INNER_CORNER || convex;
  const slopedRows = shapeType === SLOPE || inverted || corner ? Math.max(studsZ - 1, 1) : 0;
  const slopedColumns = corner ? Math.max(studsX - 1, 1) : studsX;
  let studCount = studsX * studsZ;
  if (tile) studCount = 0;
  else if (shapeType === CONVEX_CORNER) studCount = (studsX - slopedColumns) * (studsZ - slopedRows);
  else if (!inverted) studCount -= slopedColumns * slopedRows;
  if (![pitch, studHeight, baseSize].every(n => Number.isFinite(n) && n > 0) ||
      !Number.isFinite(clearance) || clearance < 0 || clearance >= pitch ||
      !Number.isFinite(angleDegrees) || angleDegrees < 0 || angleDegrees >= 90) {
    throw new RangeError('Check the brick dimensions, clearance and angle.');
  }
  const quadHeight = pitch / 3;
  const fullHeight = 4 * quadHeight;
  let height;
  if (requestedHeight === 'full' || requestedHeight === fullHeight) {
    height = fullHeight;
  } else if (requestedHeight === 'quad' || requestedHeight === quadHeight) {
    height = quadHeight;
  } else {
    throw new RangeError("Use height 'full' (4 × pitch / 3) or 'quad' (pitch / 3).");
  }

  const inset = studHeight * Math.tan(THREE.MathUtils.degToRad(angleDegrees));
  const topSize = baseSize - 2 * inset;
  const pocketTopSize = pocketBaseSize - 2 * inset;
  // Tiny positive widths left by rounding (e.g. 4.4 mm at 45° with 2.2 mm
  // depth) can collapse at the outermost cell when stored as Float32 vertices.
  const resolution = Math.max(studsX, studsZ) * pitch * 2 ** -23;
  const fits = (base, top) => top > resolution && pitch - clearance - base > resolution;
  if (studCount > 0) {
    if (pitch - clearance - baseSize <= resolution) throw new StudFitError('Reduce the stud base width to leave a rim.');
    if (topSize <= resolution) throw new StudFitError('Reduce the taper or increase the stud width to keep a flat top.');
    if (Math.fround(height + studHeight) === Math.fround(height)) throw new StudFitError('Increase the stud height.');
  }
  if (pockets && (!Number.isFinite(pocketBaseSize) || !fits(pocketBaseSize, pocketTopSize) ||
      Math.fround(studHeight) >= Math.fround(height))) {
    throw new PocketFitError('Leave a rim around each pocket and a flat ceiling below the top face.');
  }

  const positions = [], normals = [], uvs = [];
  const normal = new THREE.Vector3(), side = new THREE.Vector3();
  function faceNormal(a, b, c) {
    return normal.subVectors(b, a).cross(side.subVectors(c, a)).normalize();
  }

  function addQuad(p0, p1, p2, p3) {
    const n = faceNormal(p0, p1, p2);
    for (const p of [p0, p1, p2, p0, p2, p3]) {
      positions.push(p.x, p.y, p.z);
      normals.push(n.x, n.y, n.z);
    }
    uvs.push(0, 0, 1, 0, 1, 1, 0, 0, 1, 1, 0, 1);
  }

  function corners(x0, x1, z0, z1, y) {
    return [
      new THREE.Vector3(x0, y, z0), new THREE.Vector3(x1, y, z0),
      new THREE.Vector3(x1, y, z1), new THREE.Vector3(x0, y, z1),
    ];
  }

  // Studs and pockets have opposite winding. On a slope, each feature
  // also needs a rim matching the adjacent cells of the sloped body.
  function addFeature(ix, iz, pocket, cell) {
    const cx = (ix + 0.5 - studsX / 2) * pitch;
    const cz = (iz + 0.5 - studsZ / 2) * pitch;
    const y = pocket ? 0 : height;
    const a = (pocket ? pocketBaseSize : baseSize) / 2;
    const b = (pocket ? pocketTopSize : topSize) / 2;
    const base = corners(cx - a, cx + a, cz - a, cz + a, y);
    const tip = corners(cx - b, cx + b, cz - b, cz + b, y + studHeight);
    function ring(outer, inner) {
      for (let i = 0; i < 4; i++) {
        const j = (i + 1) % 4;
        if (pocket) addQuad(outer[i], outer[j], inner[j], inner[i]);
        else addQuad(outer[i], inner[i], inner[j], outer[j]);
      }
    }
    if (cell) ring(cell, base);
    ring(base, tip);
    if (pocket) addQuad(...tip);
    else addQuad(tip[0], tip[3], tip[2], tip[1]);
    return base;
  }

  // Trim only the outer edges. Studs and pockets stay on the original grid.
  function edge(i, count) {
    const trim = i === 0 ? clearance / 2 : i === count ? -clearance / 2 : 0;
    return (i - count / 2) * pitch + trim;
  }

  const xMin = edge(0, studsX), zMin = edge(0, studsZ);
  const xMax = edge(studsX, studsX), zMax = edge(studsZ, studsZ);

  function addProjectedTriangle(a, b, c, spanX, spanZ) {
    const n = faceNormal(a, b, c);
    for (const p of [a, b, c]) {
      positions.push(p.x, p.y, p.z);
      normals.push(n.x, n.y, n.z);
      uvs.push((p.x - xMin) / spanX, (p.z - zMin) / spanZ);
    }
  }

  // Both triangulations use the same stud bases and pocket openings.
  function addFlatDeck(rim, underside) {
    const withFeatures = underside ? pockets : !tile;
    if (!withFeatures) {
      if (underside) addQuad(...rim);
      else addQuad(rim[0], rim[3], rim[2], rim[1]);
      return;
    }
    function triangle(a, b, c) {
      if (underside) addProjectedTriangle(a, b, c, xMax - xMin, zMax - zMin);
      else addProjectedTriangle(a, c, b, xMax - xMin, zMax - zMin);
    }
    const rows = [];
    for (let iz = 0; iz < studsZ; iz++) {
      const near = [], far = [];
      for (let ix = 0; ix < studsX; ix++) {
        const [a, b, c, d] = addFeature(ix, iz, underside);
        near.push(a, b);
        far.push(d, c);
      }
      rows.push(near, far);
    }

    // Run continuous strips along the longer axis. In each intervening
    // column, fill just the gaps between openings. Read the bounds from the
    // feature vertices so custom tapers and clearances meet the strips exactly.
    // A single cell saves no triangles, so keep its edges fully matched.
    if (allowTJunctions && studsX * studsZ > 1) {
      const xs = [xMin, ...rows[0].map(p => p.x), xMax];
      const zs = [zMin, ...rows.map(row => row[0].z), zMax];
      const alongZ = studsZ >= studsX;
      const [across, along] = alongZ ? [xs, zs] : [zs, xs];
      const full = [along[0], along.at(-1)];
      for (let i = 0; i < across.length - 1; i++) {
        const u0 = across[i], u1 = across[i + 1];
        const gaps = i % 2 === 0 ? full : along;
        for (let j = 0; j < gaps.length; j += 2) {
          const v0 = gaps[j], v1 = gaps[j + 1];
          const [a, b, c, d] = alongZ ? corners(u0, u1, v0, v1, rim[0].y) : corners(v0, v1, u0, u1, rim[0].y);
          triangle(a, b, c);
          triangle(a, c, d);
        }
      }
      return;
    }

    // Alternate feature footprints and gaps on each axis. Cover only the
    // gaps, including the small rectangle between four neighboring features.
    for (let z = 0; z < rows.length - 1; z++) {
      const a = rows[z], b = rows[z + 1];
      for (let x = 0; x < a.length - 1; x++) {
        if (x % 2 === 0 && z % 2 === 0) continue;
        triangle(a[x], a[x + 1], b[x + 1]);
        triangle(a[x], b[x + 1], b[x]);
      }
    }

    // Each border strip has a single outer edge. Fan from its nearer end
    // to keep the diagonals short, meeting at the middle inner vertex.
    const borders = [
      rows[0], rows.map(row => row.at(-1)),
      rows.at(-1).slice().reverse(), rows.map(row => row[0]).reverse(),
    ];
    for (const [side, border] of borders.entries()) {
      const a = rim[side], b = rim[(side + 1) % 4];
      const mid = border.length / 2;
      triangle(a, b, border[mid]);
      for (let i = 0; i < border.length - 1; i++) {
        triangle(i < mid ? a : b, border[i + 1], border[i]);
      }
    }
  }

  // Keep the end heights fixed as the footprint changes. A three-row Full
  // Slope has a 25° slope. Leave solid material over the front pockets even
  // for Quad height and custom stud depths.
  let slope;
  if (slopedRows) {
    const ridgeZ = edge(slopedRows, studsZ);
    const run = ridgeZ - edge(0, studsZ);
    const drop = (2 * pitch - clearance / 2) * Math.tan(THREE.MathUtils.degToRad(25)) * height / fullHeight;
    const abovePockets = pockets && !inverted;
    const minimum = abovePockets ? studHeight + Math.min(.04 * pitch, (height - studHeight) / 2) : 0;
    const toe = Math.max(height - drop, minimum);
    if (abovePockets && Math.fround(toe) <= Math.fround(studHeight)) {
      throw new PocketFitError('Reduce pocket depth to leave material below the slope.');
    }
    const grade = (height - toe) / run;
    slope = { ridgeZ, run, toe, grade, angleDegrees: THREE.MathUtils.radToDeg(Math.atan(grade)), hasStuds: studCount > 0, studCount };
    if (inverted) Object.assign(slope, { inverted: true, pocketCount: pockets ? (convex ? 1 : studsX) : 0 });
    if (corner) {
      const ridgeX = edge(slopedColumns, studsX);
      const runX = ridgeX - edge(0, studsX);
      const gradeX = (height - toe) / runX;
      Object.assign(slope, { ridgeX, runX, gradeX, angleXDegrees: THREE.MathUtils.radToDeg(Math.atan(gradeX)) });
      if (convex) slope.convex = true;
    }
  }

  // Measure displacement from the level face. Inverting reflects the same
  // profile onto the underside, including the whole diagonal ridge.
  function slopeY(x, z) {
    let drop = slope.grade * (slope.ridgeZ - z);
    if (corner) {
      const dropX = slope.gradeX * (slope.ridgeX - x);
      drop = convex ? Math.max(drop, dropX) : Math.min(drop, dropX);
    }
    drop = Math.max(0, drop);
    return inverted ? drop : height - drop;
  }

  if (corner) {
    const point = (x, z) => new THREE.Vector3(x, slopeY(x, z), z);
    function triangle(a, b, c) {
      addProjectedTriangle(a, b, c, slope.runX, slope.run);
    }
    // Triangulate each entire face, not individual cells. Its two legs must
    // match the grid vertices of the wall and deck. The diagonal stays one
    // straight shared edge even when it cuts across a non-square grid.
    function face(wall, ridge, reverse) {
      const emit = reverse !== inverted ? (a, b, c) => triangle(a, c, b) : triangle;
      for (let i = 0; i < wall.length - 2; i++) emit(wall[i], ridge[0], wall[i + 1]);
      for (let i = 0; i < ridge.length - 1; i++) emit(wall.at(-2), ridge[i], ridge[i + 1]);
    }
    const xs = Array.from({ length: slopedColumns + 1 }, (_, i) => edge(i, studsX));
    const zs = Array.from({ length: slopedRows + 1 }, (_, i) => edge(i, studsZ));
    face(xs.map(x => point(x, zMin)), zs.map(z => point(slope.ridgeX, z)).reverse(), false);
    face(zs.map(z => point(xMin, z)), xs.map(x => point(x, slope.ridgeZ)).reverse(), true);
  }

  if (!slope) {
    const deck = corners(xMin, xMax, zMin, zMax, height);
    const bottom = corners(xMin, xMax, zMin, zMax, 0);
    for (let i = 0; i < 4; i++) {
      const j = (i + 1) % 4;
      addQuad(bottom[i], deck[i], deck[j], bottom[j]);
    }
    addFlatDeck(deck, false);
    addFlatDeck(bottom, true);
  } else {
    for (let ix = 0; ix < studsX; ix++) addSlopedColumn(ix);
  }

  function addSlopedColumn(ix) {
    const x0 = edge(ix, studsX), x1 = edge(ix + 1, studsX);
    for (let iz = 0; iz < studsZ; iz++) {
      const z0 = edge(iz, studsZ), z1 = edge(iz + 1, studsZ);
      const deck = corners(x0, x1, z0, z1, height);
      // On a convex corner each incline continues across the outer strip
      // beyond the triangulated diagonal region, up to the single high cell.
      const inBoth = iz < slopedRows && ix < slopedColumns;
      const inclined = convex ? iz < slopedRows || ix < slopedColumns : inBoth;
      const bottom = corners(x0, x1, z0, z1, 0);
      if (inclined) {
        for (const p of inverted ? bottom : deck) p.y = slopeY(p.x, p.z);
      }

      // Segment each outside wall at grid boundaries to match both decks.
      const outside = [iz === 0, ix === studsX - 1, iz === studsZ - 1, ix === 0];
      for (let i = 0; i < 4; i++) {
        const j = (i + 1) % 4;
        if (outside[i]) addQuad(bottom[i], deck[i], deck[j], bottom[j]);
      }
      // The two corner faces already cover the diagonal region on one side.
      const triangulated = corner && inBoth;
      if (inverted || !inclined) addFeature(ix, iz, false, deck);
      else if (!triangulated) addQuad(deck[0], deck[3], deck[2], deck[1]);
      if (pockets && (!inverted || !inclined)) addFeature(ix, iz, true, bottom);
      else if (!(inverted && triangulated)) addQuad(...bottom);
    }
  }

  const geometry = new THREE.BufferGeometry();
  geometry.userData.studCount = studCount;
  if (slope) geometry.userData.slope = slope;
  geometry.setAttribute('position', new THREE.Float32BufferAttribute(positions, 3));
  geometry.setAttribute('normal', new THREE.Float32BufferAttribute(normals, 3));
  geometry.setAttribute('uv', new THREE.Float32BufferAttribute(uvs, 2));
  geometry.computeBoundingBox();
  geometry.computeBoundingSphere();
  return geometry;
}

// const brick = new THREE.Mesh(createFrustumBrickGeometry(),
//   new THREE.MeshStandardMaterial({ color: 0xd92323, roughness: 0.25, metalness: 0.05 }));
