import { Vector3 } from 'three';

// In unit-circle coordinates the inside radius of a regular 64-gon is
// cos(pi/64). Leave a little more room for Float32 rounding at the rim.
const segments = 64;
const radiusLimit = Math.cos(Math.PI / segments) - 1e-5;

export function addRoundBrick(shape, mesh) {
  const { studsX, studsZ, pitch, height, xMax, zMax, half, pockets, clearance } = shape;
  const { addFeature, addQuad, border, surfaceTriangle } = mesh;
  // The farthest corner of each square determines whether it fits. Each
  // occupied row is contiguous and symmetric around the middle of the deck.
  const rows = [];
  let studCount = 0;
  for (let iz = 0; iz < studsZ; iz++) {
    const z = (iz + 0.5 - studsZ / 2) * pitch;
    const v = (Math.abs(z) + half) / zMax;
    const cells = [];
    for (let ix = 0; ix < studsX; ix++) {
      const x = (ix + 0.5 - studsX / 2) * pitch;
      const u = (Math.abs(x) + half) / xMax;
      if (u * u + v * v < radiusLimit * radiusLimit) cells.push(ix);
    }
    if (cells.length) rows.push({ iz, z, cells });
    studCount += cells.length;
  }

  // Split the ellipse at each populated row centre and halfway between
  // rows. Use the same perimeter on both decks so the walls match exactly.
  const cuts = [];
  for (const { z } of rows) {
    if (cuts.length) cuts.push(z - pitch / 2);
    cuts.push(z);
  }
  const zs = [-zMax, ...cuts, zMax];
  for (let k = 1 - segments / 4; k < segments / 4; k++) {
    const z = zMax * Math.sin(k * 2 * Math.PI / segments);
    if (!cuts.some(cut => Math.abs(z - cut) <= zMax * 1e-5)) zs.push(z);
  }
  zs.sort((a, b) => a - b);
  const indices = cuts.map(z => zs.indexOf(z));

  function deck(down) {
    const y = down ? 0 : height;
    // On short facets, compute normals from the same rounded rim that the
    // mesh stores. Small changes in either endpoint can shift the normal.
    const right = zs.map(z => new Vector3(
      Math.fround(xMax * Math.sqrt(1 - (z / zMax) ** 2)), y, Math.fround(z),
    ));
    const left = right.map(p => new Vector3(-p.x, y, p.z));
    const rim = right.concat(left.slice(1, -1).reverse());
    const triangle = surfaceTriangle(down);
    if (!rows.length || (down && !pockets)) {
      const centre = new Vector3(0, y, 0);
      for (let i = 0; i < rim.length; i++) triangle(rim[i], rim[(i + 1) % rim.length], centre);
      return rim;
    }

    // Each strip has a straight edge against the next strip. At the two
    // ends of the ellipse that edge shrinks to a single point.
    function join(a, b, inner) {
      if (a.x !== b.x) return border(triangle, a, b, inner);
      for (let i = 0; i + 1 < inner.length; i++) triangle(a, inner[i + 1], inner[i]);
    }
    for (const [r, { iz, cells }] of rows.entries()) {
      const start = indices[2 * r - 1] ?? 0;
      const mid = indices[2 * r];
      const end = indices[2 * r + 1] ?? zs.length - 1;
      const bases = cells.map(ix => addFeature(ix, iz, down));
      for (let i = 1; i < bases.length; i++) {
        const [, b, c] = bases[i - 1], [a, , , d] = bases[i];
        triangle(b, a, d);
        triangle(b, d, c);
      }
      join(left[start], right[start], bases.flatMap(([a, b]) => [a, b]));
      join(right[end], left[end], bases.flatMap(([, , c, d]) => [d, c]).reverse());

      // Fan the curved portions from the nearest outer feature corners.
      const [a, , , d] = bases[0], [, b, c] = bases.at(-1);
      for (let i = start; i < end; i++) {
        triangle(right[i], right[i + 1], i < mid ? b : c);
        triangle(left[i + 1], left[i], i < mid ? a : d);
      }
      triangle(right[mid], c, b);
      triangle(left[mid], a, d);
    }
    return rim;
  }

  const top = deck(false);
  const round = {
    radiusLimit, segments: top.length, pocketCount: pockets ? studCount : 0,
    partialPocketCount: 0,
    partialPocketSize: 2 * half + Math.min(clearance, (pitch - 2 * half) / 2),
  };
  if (pockets && studCount < studsX * studsZ) {
    round.partialPocketCount = addClippedBase(shape, mesh, top, rows, round.partialPocketSize);
  } else {
    const bottom = deck(true);
    for (let i = 0; i < top.length; i++) {
      const j = (i + 1) % top.length;
      addQuad(bottom[i], top[i], top[j], bottom[j]);
    }
  }
  return { studCount, round };
}

// Intersect the actual faceted rim with a convex patch. Each incoming
// edge retains its original rim index, or -1 for an edge of the patch.
function clip(rim, patch) {
  let polygon = rim;
  for (let i = 0; i < patch.length && polygon.length; i++) {
    const p = patch[i], q = patch[(i + 1) % patch.length];
    const dx = q.x - p.x, dz = q.z - p.z;
    const side = (v, origin = p) => dx * (v.z - origin.z) - dz * (v.x - origin.x);
    const origin = dx < 0 || (dx === 0 && dz < 0) ? q : p;
    const next = [];
    let a = polygon.at(-1), da = side(a);
    for (const b of polygon) {
      const db = side(b);
      if ((da < 0) !== (db < 0)) {
        // Adjacent patches approach a shared edge from opposite sides.
        // Intersect the original facet from the same origin in both cases
        // to avoid a one-ULP crack at the final Float32 rounding step.
        const from = b.edge < 0 ? a : rim[b.edge];
        const to = b.edge < 0 ? b : rim[(b.edge + 1) % rim.length];
        const start = side(from, origin);
        const t = start / (start - side(to, origin));
        next.push({
          x: from.x + (to.x - from.x) * t, z: from.z + (to.z - from.z) * t,
          edge: da < 0 ? -1 : b.edge,
        });
      }
      if (db >= 0) next.push(b);
      a = b;
      da = db;
    }
    polygon = next;
  }
  return polygon;
}

// Only the fully enclosed pockets grip a stud. Cut the remaining squares
// straight up through the side of the brick, leaving room for the whole
// stud base without putting a thin wall across the opening.
function addClippedBase(shape, mesh, top, rows, size) {
  const { studsX, studsZ, xMax, zMax, pitch, studHeight } = shape;
  const { addFeature, addQuad, addTriangle, corners } = mesh;
  const rim = top.map(({ x, z }, i) => ({ x, z, edge: (i + top.length - 1) % top.length }));
  const up = p => new Vector3(p.x, studHeight, p.z);
  // Subtraction at an axis crossing can leave tiny nonzero coordinates
  // even after conversion to Float32. Weld those to the exact grid axis.
  const snap = n => Math.abs(n) < pitch * 1e-10 ? 0 : Math.fround(n);
  const full = new Map(rows.map(({ iz, cells }) => [iz, cells]));
  let count = 0;

  function clippedFace(outline, ceiling) {
    const points = [];
    for (const v of clip(rim, outline)) {
      // Round the cut once, so neighbouring patches have identical edges.
      const p = new Vector3(snap(v.x), 0, snap(v.z));
      if (!points.length || !p.equals(points.at(-1))) {
        p.edge = v.edge;
        points.push(p);
      }
    }
    if (points.length && points[0].equals(points.at(-1))) points.shift();
    if (points.length < 3) return;
    if (ceiling) count++;
    const raised = points.map(up);
    const face = ceiling ? raised : points;
    for (let i = 1; i + 1 < face.length; i++) addTriangle(face[0], face[i], face[i + 1]);
    for (let i = 0; i < points.length; i++) {
      const j = (i + 1) % points.length, a = points[i], b = points[j];
      if (b.edge >= 0) {
        // Share every cut with the upper wall, keeping its top edge whole.
        if (!ceiling) addQuad(a, raised[i], raised[j], b);
        addTriangle(raised[i], top[(b.edge + 1) % top.length], raised[j], true);
      } else if (ceiling) {
        addQuad(a, b, raised[j], raised[i]);
      }
    }
  }

  for (let iz = 0; iz < studsZ; iz++) {
    const z = (iz + 0.5 - studsZ / 2) * pitch;
    for (let ix = 0; ix < studsX; ix++) {
      const x = (ix + 0.5 - studsX / 2) * pitch;
      const r = pitch / 2;
      const near = (Math.max(0, Math.abs(x) - r) / xMax) ** 2 + (Math.max(0, Math.abs(z) - r) / zMax) ** 2;
      if (near >= 1) continue;
      const far = ((Math.abs(x) + r) / xMax) ** 2 + ((Math.abs(z) + r) / zMax) ** 2;
      const interior = far < radiusLimit ** 2;
      // Match the precision of the row boundaries already on the rim.
      const cell = corners(Math.fround(x - r), Math.fround(x + r), Math.fround(z - r), Math.fround(z + r), 0);
      const complete = full.get(iz)?.includes(ix);
      const h = size / 2;
      const opening = complete ? addFeature(ix, iz, true) : corners(x - h, x + h, z - h, z + h, 0);
      // Four trapezoids keep cell edges whole even when the neighbouring
      // cell has a different opening width.
      for (let i = 0; i < 4; i++) {
        const j = (i + 1) % 4;
        const patch = [cell[i], cell[j], opening[j], opening[i]];
        if (interior) {
          addTriangle(patch[0], patch[1], patch[2]);
          addTriangle(patch[0], patch[2], patch[3]);
        } else clippedFace(patch, false);
      }
      if (!complete) clippedFace(opening, true);
    }
  }
  for (let i = 0; i < top.length; i++) {
    addTriangle(up(top[i]), top[i], top[(i + 1) % top.length], true);
  }
  return count;
}
