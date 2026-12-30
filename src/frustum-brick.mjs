import * as THREE from 'three';
import { createFigureGeometry } from './minifigure.mjs';
import { createDoorGeometry } from './door.mjs';
import { addRoundBrick } from './round-brick.mjs';
import {
  RECTANGULAR, SLOPE, INNER_CORNER, TILE, CONVEX_CORNER, INVERTED_SLOPE, CONVEX_INVERTED_SLOPE,
  INVERTED_INNER_CORNER, RIDGE_TILE, ROUND_BRICK, ARCH_BRICK, DOOR, MINIFIGURE,
} from './brick-id.mjs';

export const SUPPORTED_SHAPES = Object.freeze([
  RECTANGULAR, SLOPE, INNER_CORNER, TILE, CONVEX_CORNER, INVERTED_SLOPE, CONVEX_INVERTED_SLOPE,
  INVERTED_INNER_CORNER, RIDGE_TILE, ROUND_BRICK, ARCH_BRICK, DOOR, MINIFIGURE,
]);

export function hasPocketRow(shapeType, studsZ, studsX) {
  if (shapeType === DOOR) return false;
  if (shapeType === ARCH_BRICK) return studsX >= 3;
  if (shapeType === INVERTED_INNER_CORNER) return studsX > 1 || studsZ > 1;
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
 * The Inverted Inner Corner (shapeType 7) raises the −X,−Z underside
 * corner, leaving pockets on the +X column and +Z row where present.
 * The Ridge Tile (shapeType 8) has two studless faces meeting at Z = 0.
 * Its crest runs parallel to X above a complete grid of optional pockets.
 * The Round Brick (shapeType 9) has a circular or elliptical footprint.
 * Matching studs and pockets stay inside the rim. Partial pockets in
 * the underside clear any additional studs beneath the curved wall.
 * The Arch Brick (shapeType 10) has a full stud grid above a tunnel along Z.
 * At widths of three cells or more, both feet accept a column of pockets.
 * The Door (shapeType 11) uses a fixed local 4 × 1 Full footprint.
 * doorDesign selects a leaf with clearance for a separate Quad threshold.
 * handleColor is an independent index into HANDLE_COLORS, defaulting to brass.
 * Minifigure (shapeType 42) requires local 2 × 1, Full height. The figure
 * option sets secondary colors and pose. Color sets the primary torso color.
 * Level faces allow T-junctions by default. For a print mesh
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
  const ridgeTile = shapeType === RIDGE_TILE;
  const tile = shapeType === TILE;
  const inverted = shapeType === INVERTED_SLOPE || shapeType === CONVEX_INVERTED_SLOPE ||
    shapeType === INVERTED_INNER_CORNER;
  const pockets = includeBottomPockets && hasPocketRow(shapeType, studsZ, studsX);
  const convex = shapeType === CONVEX_CORNER || shapeType === CONVEX_INVERTED_SLOPE;
  const corner = shapeType === INNER_CORNER || shapeType === INVERTED_INNER_CORNER || convex;
  const slopedRows = ridgeTile ? studsZ
    : shapeType === SLOPE || inverted || corner ? Math.max(studsZ - 1, 1) : 0;
  const slopedColumns = corner ? Math.max(studsX - 1, 1) : studsX;
  // The level cells on the inclined side carry studs or, when inverted, pockets.
  const levelCount = convex ? (studsX - slopedColumns) * (studsZ - slopedRows)
    : studsX * studsZ - slopedColumns * slopedRows;
  const studCount = tile || shapeType === MINIFIGURE || shapeType === DOOR ? 0 : inverted ? studsX * studsZ : levelCount;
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

  if (shapeType === DOOR) {
    if (studsX !== 4 || studsZ !== 1 || height !== fullHeight) {
      throw new RangeError('Use local 4 × 1 Full dimensions for a door.');
    }
    return createDoorGeometry(options.doorDesign, options.color, pitch, options.handleColor);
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

  if (shapeType === MINIFIGURE) {
    if (studsX !== 2 || studsZ !== 1 || height !== fullHeight) {
      throw new RangeError('Use local 2 × 1 Full dimensions for a minifigure.');
    }
    const scale = pitch / 10;
    const foot = Math.min(4.9, (pitch - clearance) / (2 * scale));
    if (foot < 3.6 || (pockets && (pocketBaseSize / scale >= foot * 1.65 || studHeight / scale >= 3.5))) {
      throw new PocketFitError('Leave a rim and a ceiling around the boot pockets.');
    }
    return createFigureGeometry(options.figure, options.color, scale, foot, pockets ? {
      base: pocketBaseSize / (2 * scale), top: pocketTopSize / (2 * scale), depth: studHeight / scale,
    } : null);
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

  // Studs and pockets have opposite winding.
  function addFeature(ix, iz, pocket) {
    const cx = (ix + 0.5 - studsX / 2) * pitch;
    const cz = (iz + 0.5 - studsZ / 2) * pitch;
    const y = pocket ? 0 : height;
    const a = (pocket ? pocketBaseSize : baseSize) / 2;
    const b = (pocket ? pocketTopSize : topSize) / 2;
    const base = corners(cx - a, cx + a, cz - a, cz + a, y);
    const tip = corners(cx - b, cx + b, cz - b, cz + b, y + studHeight);
    for (let i = 0; i < 4; i++) {
      const j = (i + 1) % 4;
      if (pocket) addQuad(base[i], base[j], tip[j], tip[i]);
      else addQuad(base[i], tip[i], tip[j], base[j]);
    }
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

  // Project level and inclined faces onto the full footprint. A wall uses
  // its horizontal span and height so its texture continues past a bend.
  function addTriangle(a, b, c, wall = false) {
    const n = faceNormal(a, b, c);
    for (const p of [a, b, c]) {
      positions.push(p.x, p.y, p.z);
      normals.push(n.x, n.y, n.z);
      const u = (p.x - xMin) / (xMax - xMin), v = (p.z - zMin) / (zMax - zMin);
      if (wall) uvs.push(p.y / height, n.x ? v : u);
      else uvs.push(u, v);
    }
  }

  // Follow the same XZ perimeter on either face, reversing the top winding.
  function surfaceTriangle(underside) {
    return underside ? addTriangle : (a, b, c) => addTriangle(a, c, b);
  }

  function rectangle(triangle, x0, x1, z0, z1, y) {
    const [a, b, c, d] = corners(x0, x1, z0, z1, y);
    triangle(a, b, c);
    triangle(a, c, d);
  }

  // Each print border has a single outer edge. Fan from its nearer end
  // to keep the diagonals short, meeting at the middle inner vertex.
  function border(triangle, a, b, inner) {
    const mid = Math.floor(inner.length / 2);
    triangle(a, b, inner[mid]);
    for (let i = 0; i < inner.length - 1; i++) {
      triangle(i < mid ? a : b, inner[i + 1], inner[i]);
    }
  }

  // The full footprint, a rear row, a side column or a single seating cell.
  // The feature centres always stay on the original grid.
  function addFlatDeck(underside, startX = 0, startZ = 0, endX = studsX) {
    const left = edge(startX, studsX), right = edge(endX, studsX), front = edge(startZ, studsZ);
    const y = underside ? 0 : height;
    const rim = corners(left, right, front, zMax, y);
    if (underside ? !pockets : tile) {
      if (underside) addQuad(...rim);
      else addQuad(rim[0], rim[3], rim[2], rim[1]);
      return;
    }
    const triangle = surfaceTriangle(underside);
    const rows = [];
    for (let iz = startZ; iz < studsZ; iz++) {
      const near = [], far = [];
      for (let ix = startX; ix < endX; ix++) {
        const [a, b, c, d] = addFeature(ix, iz, underside);
        near.push(a, b);
        far.push(d, c);
      }
      rows.push(near, far);
    }

    // Run continuous strips along the longer axis. In each intervening
    // column, fill just the gaps between openings. A single cell saves
    // no triangles, so keep its edges fully matched.
    const width = endX - startX, length = studsZ - startZ;
    if (allowTJunctions && width * length > 1) {
      const xs = [left, ...rows[0].map(p => p.x), right];
      const zs = [front, ...rows.map(row => row[0].z), zMax];
      const alongZ = length >= width;
      const [across, along] = alongZ ? [xs, zs] : [zs, xs];
      const full = [along[0], along.at(-1)];
      for (let i = 0; i < across.length - 1; i++) {
        const u0 = across[i], u1 = across[i + 1];
        const gaps = i % 2 === 0 ? full : along;
        for (let j = 0; j < gaps.length; j += 2) {
          const v0 = gaps[j], v1 = gaps[j + 1];
          if (alongZ) rectangle(triangle, u0, u1, v0, v1, y);
          else rectangle(triangle, v0, v1, u0, u1, y);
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

    const borders = [
      rows[0], rows.map(row => row.at(-1)),
      rows.at(-1).slice().reverse(), rows.map(row => row[0]).reverse(),
    ];
    for (const [i, inner] of borders.entries()) {
      border(triangle, rim[i], rim[(i + 1) % 4], inner);
    }
  }

  // Keep the end heights fixed as the footprint changes. A three-row Full
  // Slope has a 25° slope. Leave solid material over the front pockets even
  // for Quad height and custom stud depths.
  let slope;
  if (slopedRows) {
    const ridgeZ = ridgeTile ? 0 : edge(slopedRows, studsZ);
    const run = ridgeZ - zMin;
    const drop = (2 * pitch - clearance / 2) * Math.tan(THREE.MathUtils.degToRad(25)) * height / fullHeight;
    const abovePockets = pockets && !inverted;
    const minimum = abovePockets ? studHeight + Math.min(.04 * pitch, (height - studHeight) / 2) : 0;
    const toe = Math.max(height - drop, minimum);
    if (abovePockets && (Math.fround(toe) <= Math.fround(studHeight) || Math.fround(toe) >= Math.fround(height))) {
      throw new PocketFitError('Reduce pocket depth to leave material below the slope.');
    }
    const grade = (height - toe) / run;
    slope = { ridgeZ, run, toe, grade, angleDegrees: THREE.MathUtils.radToDeg(Math.atan(grade)), hasStuds: studCount > 0, studCount };
    if (ridgeTile) Object.assign(slope, { ridgeTile: true, pocketCount: pockets ? studsX * studsZ : 0 });
    if (inverted) Object.assign(slope, { inverted: true, pocketCount: pockets ? levelCount : 0 });
    if (corner) {
      const ridgeX = edge(slopedColumns, studsX);
      const runX = ridgeX - edge(0, studsX);
      const gradeX = (height - toe) / runX;
      Object.assign(slope, { ridgeX, runX, gradeX, angleXDegrees: THREE.MathUtils.radToDeg(Math.atan(gradeX)) });
      if (convex) slope.convex = true;
    }
  }

  // The two arms share one stud or pocket where they meet.
  function addInnerDeck(front, joint, left) {
    const [, frontRight, rearRight, rearLeft] = inverted ? bottom : deck;
    const triangle = surfaceTriangle(inverted);
    if (inverted && !pockets) {
      // Join the two arms diagonally to keep all six rim edges whole.
      triangle(front, frontRight, rearRight);
      triangle(front, rearRight, joint);
      triangle(joint, rearRight, rearLeft);
      triangle(joint, rearLeft, left);
      return;
    }
    const rear = Array.from({ length: studsX }, (_, x) => addFeature(x, studsZ - 1, inverted));
    const right = Array.from({ length: studsZ - 1 }, (_, z) => addFeature(studsX - 1, z, inverted));
    const [a, b, c] = rear.at(-1);
    const fill = (x0, x1, z0, z1) => rectangle(triangle, x0, x1, z0, z1, joint.y);
    if (allowTJunctions) {
      // Extend the outermost strip past the shared cell. The two rear
      // strips stop at its edge, so no extra patch is needed at the turn.
      fill(b.x, xMax, zMin, zMax);
      fill(xMin, b.x, c.z, zMax);
      fill(xMin, b.x, joint.z, a.z);
      fill(joint.x, a.x, zMin, joint.z);
      let x = xMin, z = zMin;
      for (const [start, end] of rear) {
        fill(x, start.x, a.z, c.z);
        x = end.x;
      }
      for (const [start, , end] of right) {
        fill(a.x, b.x, z, start.z);
        z = end.z;
      }
      fill(a.x, b.x, z, joint.z);
      return;
    }

    // Match all six outer edges of the L to the feature perimeter.
    // Both inner borders terminate at the shared feature's near corner.
    right.push(rear.at(-1));
    for (let i = 1; i < rear.length; i++) fill(rear[i - 1][1].x, rear[i][0].x, a.z, c.z);
    for (let i = 1; i < right.length; i++) fill(a.x, b.x, right[i - 1][3].z, right[i][0].z);
    border(triangle, left, joint, rear.flatMap(([p, q]) => [p, q]).slice(0, -1));
    border(triangle, joint, front, right.flatMap(([p, , , s]) => [p, s]).slice(0, -1).reverse());
    border(triangle, front, frontRight, [right[0][0], right[0][1]]);
    border(triangle, frontRight, rearRight, right.flatMap(([, q, r]) => [q, r]));
    border(triangle, rearRight, rearLeft, rear.flatMap(([, , r, s]) => [s, r]).reverse());
    border(triangle, rearLeft, left, [rear[0][3], rear[0][0]]);
  }

  function finish(userData) {
    const geometry = new THREE.BufferGeometry();
    geometry.userData = userData;
    geometry.setAttribute('position', new THREE.Float32BufferAttribute(positions, 3));
    geometry.setAttribute('normal', new THREE.Float32BufferAttribute(normals, 3));
    geometry.setAttribute('uv', new THREE.Float32BufferAttribute(uvs, 2));
    geometry.computeBoundingBox();
    geometry.computeBoundingSphere();
    return geometry;
  }

  if (shapeType === ROUND_BRICK) {
    // Both faces use the same cells, even with custom pocket openings.
    const half = (pockets ? Math.max(baseSize, pocketBaseSize) : baseSize) / 2;
    return finish(addRoundBrick(
      { studsX, studsZ, pitch, height, xMax, zMax, half, pockets, clearance, studHeight },
      { addFeature, addQuad, addTriangle, border, corners, surfaceTriangle },
    ));
  }

  const deck = corners(xMin, xMax, zMin, zMax, height);
  const bottom = corners(xMin, xMax, zMin, zMax, 0);
  if (shapeType === ARCH_BRICK) {
    // Leave one cell for each foot. Narrow decorative arches instead
    // devote half the overall width to the opening and have plain feet.
    const radiusX = studsX >= 3 ? edge(studsX - 1, studsX) : xMax / 2;
    const rise = height * 0.75, segments = 32;
    addFlatDeck(false);
    if (pockets) {
      addFlatDeck(true, 0, 0, 1);
      addFlatDeck(true, studsX - 1);
    } else {
      addQuad(...corners(xMin, -radiusX, zMin, zMax, 0));
      addQuad(...corners(radiusX, xMax, zMin, zMax, 0));
    }
    addQuad(bottom[1], deck[1], deck[2], bottom[2]);
    addQuad(bottom[3], deck[3], deck[0], bottom[0]);

    // Extrude the half ellipse. Exact endpoints match the two flat feet.
    const near = [], far = [];
    for (let i = 0; i <= segments; i++) {
      const theta = Math.PI * i / segments;
      const x = i === segments / 2 ? 0 : -radiusX * Math.cos(theta);
      const y = i === segments ? 0 : rise * Math.sin(theta);
      near.push(new THREE.Vector3(x, y, zMin));
      far.push(new THREE.Vector3(x, y, zMax));
    }
    for (let i = 0; i < segments; i++) addQuad(near[i], near[i + 1], far[i + 1], far[i]);

    // Fan each half of the wall from its upper corner. The triangle
    // above the crown keeps the entire edge of the top deck intact.
    function archWall(arc, left, right, back) {
      const triangle = (a, b, c) => back ? addTriangle(a, c, b, true) : addTriangle(a, b, c, true);
      triangle(bottom[left], deck[left], arc[0]);
      for (let i = 0; i < segments; i++) {
        triangle(deck[i < segments / 2 ? left : right], arc[i + 1], arc[i]);
      }
      triangle(deck[left], deck[right], arc[segments / 2]);
      triangle(deck[right], bottom[right], arc[segments]);
    }
    archWall(near, 0, 1, false);
    archWall(far, 3, 2, true);
    const arch = { radiusX, rise, segments, pocketCount: pockets ? 2 * studsZ : 0 };
    return finish({ studCount, arch });
  }

  const bends = []; // Wall order follows corners() around −Z, +X, +Z, −X.
  if (slope) {
    // The only non-level vertices are the toe corners. Each incline is
    // bounded by those corners and the ends of the ridge or valley.
    const [a, b, c, d] = inverted ? bottom : deck;
    const toe = inverted ? height - slope.toe : slope.toe;
    a.y = toe;
    if (!corner || convex) b.y = toe;
    if (convex) d.y = toe;
    const level = (x, z) => new THREE.Vector3(x, inverted ? 0 : height, z);
    const left = level(xMin, slope.ridgeZ), right = level(xMax, slope.ridgeZ);
    const hasRow = slopedRows < studsZ, hasColumn = slopedColumns < studsX;
    const triangle = surfaceTriangle(inverted);

    // Every shape has a complete grid opposite the inclined face.
    addFlatDeck(!inverted);
    if (!corner) {
      triangle(a, b, right);
      triangle(a, right, left);
      if (ridgeTile || hasRow) {
        bends[1] = right;
        bends[3] = left;
      }
      if (ridgeTile) {
        // The second plane returns to the same eave height at +Z.
        c.y = d.y = toe;
        triangle(left, right, c);
        triangle(left, c, d);
      } else if (hasRow) addFlatDeck(inverted, 0, slopedRows);
    } else {
      const joint = level(slope.ridgeX, slope.ridgeZ);
      if (convex) {
        // Extend each plane out to the wall with at most one more triangle.
        triangle(a, b, joint);
        triangle(a, joint, d);
        const rear = level(slope.ridgeX, zMax);
        if (hasColumn) {
          triangle(b, right, joint);
          bends[2] = rear;
        }
        if (hasRow) {
          triangle(d, joint, rear);
          bends[1] = right;
        }
        if (hasColumn && hasRow) addFlatDeck(inverted, slopedColumns, slopedRows);
      } else {
        const front = level(slope.ridgeX, zMin);
        triangle(a, front, joint);
        triangle(a, joint, left);
        if (hasColumn) bends[0] = front;
        if (hasRow) bends[3] = left;
        if (hasColumn && hasRow) addInnerDeck(front, joint, left);
        else if (hasColumn || hasRow) {
          // A narrow valley ends on a straight wall edge. Match that vertex
          // for printing, even though the wall stays rectangular.
          if (!allowTJunctions) bends[hasColumn ? 2 : 1] = joint;
          addFlatDeck(inverted, hasColumn ? slopedColumns : 0, hasRow ? slopedRows : 0);
        }
      }
    }
  }

  // Keep the opposite edge whole even when the profile bends. Fan the
  // five-sided wall from that bend with the same winding on inverted parts.
  for (let i = 0; i < 4; i++) {
    const j = (i + 1) % 4;
    const bend = bends[i];
    if (!bend) {
      addQuad(bottom[i], deck[i], deck[j], bottom[j]);
      continue;
    }
    const [a, b, c, d] = inverted
      ? [deck[j], bottom[j], bottom[i], deck[i]]
      : [bottom[i], deck[i], deck[j], bottom[j]];
    addTriangle(a, b, bend, true);
    addTriangle(a, bend, d, true);
    addTriangle(d, bend, c, true);
  }

  if (!slope) {
    addFlatDeck(false);
    addFlatDeck(true);
  }

  return finish(slope ? { studCount, slope } : { studCount });
}

// const brick = new THREE.Mesh(createFrustumBrickGeometry(),
//   new THREE.MeshStandardMaterial({ color: 0xd92323, roughness: 0.25, metalness: 0.05 }));
