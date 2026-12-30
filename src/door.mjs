import { BufferGeometry, Color, Float32BufferAttribute } from 'three';
import { DOOR_DESIGNS, HANDLE_COLORS } from './brick-id.mjs';

// Match the full-detail profiles in rust/geometry/door.rs. Coordinates are
// in studs, measured from the left side of the four-stud bay.
const bottom = 1/3 + .046, top = 20/3 - .06, face = .105;
const navy = 0x24455d, shade = 0x134862;

function rectangle(x, y, w, h, kind, accent) {
  function corners(inset = 0, depth = face) {
    const a = w/2 - inset, b = h/2 - inset;
    return [[x-a,y-b,depth], [x+a,y-b,depth], [x+a,y+b,depth], [x-a,y+b,depth]];
  }
  return { x, y, kind, accent, corners };
}

function pattern(design, hardware) {
  const scale = design === 2 ? .75 : 1;
  const details = [rectangle(design === 2 ? 3.575 : 3.34, 3.415, .64*scale, .66*scale, 'handle')];
  if (design === 0) {
    details.push(rectangle(2, 5.03, 3.01, 2.14, 'window'), rectangle(2, 1.79, 3.01, 2.13, 'panel'));
  } else if (design === 1) {
    for (const x of [1.19, 2.81]) {
      details.push(rectangle(x, 1.86, 1.33, 2.08, 'panel', hardware), rectangle(x, 4.99, 1.33, 2.32, 'panel', hardware));
    }
    details.push(rectangle(2, 3.415, 1.15, .18, 'badge', hardware));
  } else if (design === 2) {
    for (const x of [1.33, 2.67]) for (const y of [1.92, 3.53, 5.14]) {
      details.push(rectangle(x, y, 1.20, 1.47, 'window', hardware));
    }
  } else if (design === 3) {
    details.push(rectangle(2, 4.91, 2.32, 2.32, 'porthole'), rectangle(2, .63, 3.48, .21, 'badge', hardware));
    for (let i = 0; i < 3; i++) details.push(rectangle(2, 1.07 + i*.29, 2.42, .12, 'badge', shade));
  } else {
    for (const x of [1.317, 2.683]) {
      details.push(rectangle(x, 5.563, 1.218, 1.246, 'arch'), rectangle(x, 4.33, 1.218, .94, 'window', hardware));
    }
    details.push(rectangle(2, 1.9, 3, 2.15, 'braces'));
  }
  return details;
}

/** One closed leaf with open windows. The threshold and supports are separate parts. */
export function createDoorGeometry(design = 0, color = 0x287da1, pitch = 10, handleColor = 0) {
  if (!Number.isInteger(design) || design < 0 || design >= DOOR_DESIGNS.length) {
    throw new RangeError('Unassigned door design. Choose a design from 0 to ' + (DOOR_DESIGNS.length - 1) + '.');
  }
  if (!Number.isInteger(handleColor) || handleColor < 0 || handleColor >= HANDLE_COLORS.length) {
    throw new RangeError('Handle color must be an integer from 0 to 31.');
  }
  const positions = [], colors = [], uvs = [];
  const paint = new Color(color), tint = new Color();
  const hardware = HANDLE_COLORS[handleColor];
  function triangle(a, b, c, accent) {
    const rgb = accent === undefined ? paint : tint.setHex(accent);
    // Reflect both the relief and its winding. The halves meet at Z=0.
    for (const sign of [1, -1]) {
      for (const [x,y,z] of sign === 1 ? [a,b,c] : [a,c,b]) {
        positions.push((x-2)*pitch, y*pitch, sign*z*pitch);
        colors.push(rgb.r, rgb.g, rgb.b);
        uvs.push(x/4, y/top);
      }
    }
  }
  function quad([a,b,c,d], accent) {
    triangle(a,b,c,accent);
    triangle(c,d,a,accent);
  }
  function ring(outer, inner, accent) {
    for (let i = 0; i < outer.length; i++) {
      const j = (i+1) % outer.length;
      quad([outer[i], outer[j], inner[j], inner[i]], accent);
    }
  }
  function opening(edge) {
    ring(edge, edge.map(([x,y]) => [x,y,0]));
  }

  function detail({ kind, x, y, accent, corners }, rim) {
    if (kind === 'panel' || kind === 'window') {
      const inset = design === 2 ? .06 : .10;
      const lip = corners(.028, .126), edge = corners(inset - .018, .126), inner = corners(inset);
      ring(rim, lip, accent);
      ring(lip, edge, accent);
      ring(edge, inner, accent);
      if (kind === 'window') return opening(inner);
      const recess = corners(.14, .045), panel = corners(.23, .085);
      ring(inner, recess, shade);
      ring(recess, panel);
      quad(panel);
    } else if (kind === 'handle') {
      const trim = corners(.045, .114), pull = corners(.10, .130);
      ring(rim, trim, navy);
      ring(trim, pull, hardware);
      quad(pull, handleColor === 0 ? 0xffc653 : hardware);
    } else if (kind === 'badge') {
      const badge = corners(.032, .125);
      ring(rim, badge, accent);
      quad(badge, accent);
    } else if (kind === 'braces') {
      // Four triangular recesses leave a continuous raised X.
      const raised = corners(.04, .124);
      ring(rim, raised, hardware);
      for (let i = 0; i < 4; i++) {
        const tri = [raised[i], raised[(i+1)%4], [x,y,.124]];
        const cx = (tri[0][0]+tri[1][0]+x)/3, cy = (tri[0][1]+tri[1][1]+y)/3;
        const inset = tri.map(([u,v]) => [.75*u+.25*cx,.75*v+.25*cy,.074]);
        ring(tri, inset, hardware);
        triangle(...inset, shade);
      }
    } else if (kind === 'porthole') {
      const circle = (r,d) => Array.from({ length: 64 }, (_,i) => {
        const angle = i*Math.PI/32;
        return [x+r*Math.sin(angle), y-r*Math.cos(angle), d];
      });
      const outer = circle(1.14,face), lip = circle(1.11,.126), inner = circle(.93,.126), hole = circle(.90,face);
      for (let i = 0; i < 4; i++) {
        const corner = rim[(i+1)%4];
        triangle(rim[i], corner, outer[i*16]);
        for (let j = i*16; j < (i+1)*16; j++) triangle(corner, outer[(j+1)%64], outer[j]);
      }
      ring(outer, lip, hardware);
      ring(lip, inner, hardware);
      ring(inner, hole, hardware);
      opening(hole);
    } else if (kind === 'arch') {
      // Each half of the arch is a quadrant beside the central mullion.
      const left = x < 2;
      function curve(inset, depth) {
        const [base, side, , end] = corners(inset, depth);
        const points = Array.from({ length: 17 }, (_,i) => {
          const angle = i*Math.PI/32;
          return [base[0]+(side[0]-base[0])*Math.cos(angle), base[1]+(end[1]-base[1])*Math.sin(angle), depth];
        });
        if (left) {
          points.reverse();
          for (const p of points) p[0] = 2*x - p[0];
          base[0] = side[0];
        }
        return [base, ...points];
      }
      const outer = curve(.01,face), lip = curve(.038,.126), hole = curve(.12,face);
      for (let i = 1; i <= 16; i++) triangle(rim[left ? 3 : 2], outer[i+1], outer[i]);
      ring(outer, lip, hardware);
      ring(lip, hole, hardware);
      opening(hole);
    }
  }

  const body = rectangle(2, (top+bottom)/2, 3.84, top-bottom-.08);
  const features = pattern(design, hardware);
  const holes = features.map(r => r.corners());
  const cuts = axis => [...new Set([body.corners(), ...holes].flatMap(([a,,b]) => [a[axis], b[axis]]))].sort((a,b) => a-b);
  const xs = cuts(0), ys = cuts(1);
  for (let i = 1; i < xs.length; i++) for (let j = 1; j < ys.length; j++) {
    const l = xs[i-1], r = xs[i], b = ys[j-1], t = ys[j];
    if (!holes.some(([a,,c]) => l >= a[0] && r <= c[0] && b >= a[1] && t <= c[1])) {
      quad([[l,b,face],[r,b,face],[r,t,face],[l,t,face]]);
    }
  }
  // Match every split along the flat face to its adjoining bevel. This
  // avoids T-junctions and internal faces in both Studio and the print mesh.
  function margin(outer, inner, outside = false) {
    for (let i = 0; i < 4; i++) {
      const j = (i+1)%4, axis = i%2;
      const [from,to] = outside ? [j,i] : [i,j];
      let a = outer[from];
      const b = outer[to], c = inner[to], d = inner[from];
      const values = axis ? ys : xs;
      for (const v of a[axis] < b[axis] ? values : [...values].reverse()) {
        if ((v-a[axis])*(v-b[axis]) >= 0) continue;
        const point = [...a];
        point[axis] = v;
        triangle(a, point, d);
        a = point;
      }
      quad([a,b,c,d]);
    }
  }
  const edge = body.corners(-.04,.065);
  margin(body.corners(), edge, true);
  ring(body.corners(-.04,0), edge);
  features.forEach((rect,i) => {
    const rim = rect.corners(.01);
    margin(holes[i], rim);
    detail(rect, rim);
  });

  const geometry = new BufferGeometry();
  geometry.setAttribute('position', new Float32BufferAttribute(positions, 3));
  geometry.setAttribute('color', new Float32BufferAttribute(colors, 3));
  geometry.setAttribute('uv', new Float32BufferAttribute(uvs, 2));
  geometry.computeVertexNormals();
  geometry.userData = { studCount: 0, pocketCount: 0, doorDesign: design, handleColor, pivotX: (.15-2)*pitch };
  geometry.computeBoundingBox();
  geometry.computeBoundingSphere();
  return geometry;
}
