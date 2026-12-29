import * as THREE from 'three';
import { RECTANGULAR, SLOPE, INNER_CORNER, TILE, CONVEX_CORNER, INVERTED_SLOPE } from './brick-id.mjs';

export const SUPPORTED_SHAPES = Object.freeze([RECTANGULAR, SLOPE, INNER_CORNER, TILE, CONVEX_CORNER, INVERTED_SLOPE]);

export function hasPocketRow(shapeType, studsZ) {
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
 * The Inverted Slope (shapeType 5) has a level stud grid. The underside
 * rises toward −Z, leaving only the rear row for pockets at lengths ≥ 2.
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
  } = options;
  if (!SUPPORTED_SHAPES.includes(shapeType)) {
    throw new RangeError('No geometry is defined for shape type ' + shapeType + '.');
  }

  if (![studsX, studsZ].every(n => Number.isSafeInteger(n) && n > 0)) {
    throw new RangeError('Stud counts must be positive integers.');
  }
  const tile = shapeType === TILE;
  const inverted = shapeType === INVERTED_SLOPE;
  const pockets = includeBottomPockets && hasPocketRow(shapeType, studsZ);
  const convex = shapeType === CONVEX_CORNER;
  const corner = shapeType === INNER_CORNER || convex;
  const slopedRows = shapeType === SLOPE || inverted || corner ? Math.max(studsZ - 1, 1) : 0;
  const slopedColumns = corner ? Math.max(studsX - 1, 1) : studsX;
  let studCount = studsX * studsZ;
  if (tile) studCount = 0;
  else if (convex) studCount = (studsX - slopedColumns) * (studsZ - slopedRows);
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
  function addQuad(p0, p1, p2, p3) {
    const e1 = new THREE.Vector3().subVectors(p1, p0);
    const e2 = new THREE.Vector3().subVectors(p2, p0);
    const n = new THREE.Vector3().crossVectors(e1, e2).normalize();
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

  // Link two square outlines. Reverse the winding for underside pockets.
  function ring(outer, inner, reverse = false, sides) {
    for (let i = 0; i < 4; i++) {
      if (sides && !sides[i]) continue;
      const j = (i + 1) % 4;
      if (reverse) addQuad(outer[i], outer[j], inner[j], inner[i]);
      else addQuad(outer[i], inner[i], inner[j], outer[j]);
    }
  }

  function addCell(cell, cx, cz, y, width, tipWidth, pocket) {
    const a = width / 2, b = tipWidth / 2;
    const base = corners(cx - a, cx + a, cz - a, cz + a, y);
    const tip = corners(cx - b, cx + b, cz - b, cz + b, y + studHeight);
    ring(cell, base, pocket);
    ring(base, tip, pocket);
    if (pocket) addQuad(...tip);
    else addQuad(tip[0], tip[3], tip[2], tip[1]);
  }

  // Trim only the outer edges. Studs and pockets stay on the original grid.
  function edge(i, count) {
    const trim = i === 0 ? clearance / 2 : i === count ? -clearance / 2 : 0;
    return (i - count / 2) * pitch + trim;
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
    if (inverted) {
      const rim = Math.min(.08 * pitch, (pitch - clearance - baseSize) / 4);
      if (rim <= resolution || .2 * topSize <= resolution) {
        throw new StudFitError('Leave room for the tray rim and hollow stud walls.');
      }
      Object.assign(slope, { inverted: true, pocketCount: pockets ? studsX : 0,
        rim, floorThickness: Math.min(.12 * pitch, toe / 2), opening: .6 * topSize });
    }
    if (corner) {
      const ridgeX = edge(slopedColumns, studsX);
      const runX = ridgeX - edge(0, studsX);
      const gradeX = (height - toe) / runX;
      Object.assign(slope, { ridgeX, runX, gradeX, angleXDegrees: THREE.MathUtils.radToDeg(Math.atan(gradeX)) });
      if (convex) slope.convex = true;
    }
  }

  function undersideY(z) {
    return slope.grade * (slope.ridgeZ - z);
  }

  // The overhang forms one open tray. Only its perimeter gets a rim and
  // walls. Adjacent cells share floor edges, including across grid rows.
  function addOverhang(deck, cx, cz, sides) {
    const [front, right, back, left] = sides;
    const { rim, opening, floorThickness } = slope;
    const lip = corners(deck[0].x + (left ? rim : 0), deck[2].x - (right ? rim : 0),
      deck[0].z + (front ? rim : 0), deck[2].z - (back ? rim : 0), height);
    const onFloor = p => new THREE.Vector3(p.x, undersideY(p.z) + floorThickness, p.z);
    const floor = lip.map(onFloor);
    ring(deck, lip, false, sides);
    ring(lip, floor, false, sides);

    // Continue the post down to the floor, retaining the standard external
    // taper above seating height. The square recess stops at that height.
    const square = (w, y) => corners(cx - w / 2, cx + w / 2, cz - w / 2, cz + w / 2, y);
    const base = square(baseSize, height);
    const foot = base.map(onFloor);
    const tip = square(topSize, height + studHeight);
    const mouth = square(opening, height + studHeight);
    const end = square(opening, height);
    ring(floor, foot);
    ring(foot, base);
    ring(base, tip);
    ring(tip, mouth);
    ring(mouth, end);
    addQuad(end[0], end[3], end[2], end[1]);
  }

  // The higher plane forms a valley. The lower plane forms a convex ridge.
  function deckY(x, z) {
    let drop = slope.grade * (slope.ridgeZ - z);
    if (corner) {
      const dropX = slope.gradeX * (slope.ridgeX - x);
      drop = convex ? Math.max(drop, dropX) : Math.min(drop, dropX);
    }
    return height - Math.max(0, drop);
  }

  if (corner) {
    const xMin = edge(0, studsX), zMin = edge(0, studsZ);
    const point = (x, z) => new THREE.Vector3(x, deckY(x, z), z);
    function triangle(a, b, c) {
      const normal = new THREE.Vector3().crossVectors(b.clone().sub(a), c.clone().sub(a)).normalize();
      for (const p of [a, b, c]) {
        positions.push(p.x, p.y, p.z);
        normals.push(normal.x, normal.y, normal.z);
        uvs.push((p.x - xMin) / slope.runX, (p.z - zMin) / slope.run);
      }
    }
    // Triangulate each entire face, not individual cells. Its two legs must
    // match the grid vertices of the wall and deck. The diagonal stays one
    // straight shared edge even when it cuts across a non-square grid.
    function face(wall, ridge, reverse) {
      const emit = reverse ? (a, b, c) => triangle(a, c, b) : triangle;
      for (let i = 0; i < wall.length - 2; i++) emit(wall[i], ridge[0], wall[i + 1]);
      for (let i = 0; i < ridge.length - 1; i++) emit(wall.at(-2), ridge[i], ridge[i + 1]);
    }
    const xs = Array.from({ length: slopedColumns + 1 }, (_, i) => edge(i, studsX));
    const zs = Array.from({ length: slopedRows + 1 }, (_, i) => edge(i, studsZ));
    face(xs.map(x => point(x, zMin)), zs.map(z => point(slope.ridgeX, z)).reverse(), false);
    face(zs.map(z => point(xMin, z)), xs.map(x => point(x, slope.ridgeZ)).reverse(), true);
  }

  for (let ix = 0; ix < studsX; ix++) {
    const x0 = edge(ix, studsX), x1 = edge(ix + 1, studsX);
    const cx = (ix + 0.5 - studsX / 2) * pitch;
    for (let iz = 0; iz < studsZ; iz++) {
      const z0 = edge(iz, studsZ), z1 = edge(iz + 1, studsZ);
      const cz = (iz + 0.5 - studsZ / 2) * pitch;
      const deck = corners(x0, x1, z0, z1, height);
      // On a convex corner each incline continues across the outer strip
      // beyond the triangulated diagonal region, up to the single high cell.
      const inBoth = iz < slopedRows && ix < slopedColumns;
      const inclined = convex ? iz < slopedRows || ix < slopedColumns : inBoth;
      const bottom = corners(x0, x1, z0, z1, 0);
      const overhang = inverted && inclined;
      if (overhang) for (const p of bottom) p.y = undersideY(p.z);
      else if (inclined) for (const p of deck) p.y = deckY(p.x, p.z);

      // Segment each outside wall at grid boundaries to match both decks.
      const outside = [iz === 0, ix === studsX - 1, iz === studsZ - 1, ix === 0];
      for (let i = 0; i < 4; i++) {
        const j = (i + 1) % 4;
        if (outside[i]) addQuad(bottom[i], deck[i], deck[j], bottom[j]);
      }
      if (overhang) addOverhang(deck, cx, cz, [iz === 0, ix === studsX - 1, iz === slopedRows - 1, ix === 0]);
      else if (!tile && !inclined) addCell(deck, cx, cz, height, baseSize, topSize, false);
      else if (!corner || !inBoth) addQuad(deck[0], deck[3], deck[2], deck[1]);
      if (pockets && !overhang) addCell(bottom, cx, cz, 0, pocketBaseSize, pocketTopSize, true);
      else addQuad(...bottom);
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
