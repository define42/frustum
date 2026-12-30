import { Vector3 } from 'three';

// In unit-circle coordinates the inside radius of a regular 64-gon is
// cos(pi/64). Leave a little more room for Float32 rounding at the rim.
const segments = 64;
const radiusLimit = Math.cos(Math.PI / segments) - 1e-5;

export function addRoundBrick(
  { studsX, studsZ, pitch, height, xMax, zMax, half, pockets },
  { addFeature, addQuad, border, surfaceTriangle },
) {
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

  const top = deck(false), bottom = deck(true);
  for (let i = 0; i < top.length; i++) {
    const j = (i + 1) % top.length;
    addQuad(bottom[i], top[i], top[j], bottom[j]);
  }
  return { studCount, round: { radiusLimit, segments: top.length, pocketCount: pockets ? studCount : 0 } };
}
