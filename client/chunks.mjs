// Shared by the viewer and the walking worker. Both pack exactly the same
// instance variants. Each supplies its own Wasm API and mesh lookup.
const designs = new Map(), templates = new Map();

// The scene uses linear RGB. Only the 2D radar needs CSS colors.
function linear(byte) {
  const x = byte / 255;
  return x <= .04045 ? x / 12.92 : ((x + .055) / 1.055) ** 2.4;
}

// Upright slopes have studs on their flat cells. Inverted slopes have
// matching flat seats underneath. Cache the rotated rows once per design,
// following Brick::has_stud and Brick::rotate_cell in rust/lib.rs.
function slopeContacts(shape, w, d, direction) {
  const rows = new Uint32Array(direction & 1 ? w : d);
  for (let z=0; z<d; z++) for (let x=0; x<w; x++) {
    const rear = d > 1 && z === d-1, side = w > 1 && x === w-1;
    const flat = shape === 1 || shape === 5 ? rear
      : shape === 4 || shape === 6 ? rear && side : rear || side;
    if (!flat) continue;
    switch (direction) {
      case 0: rows[z] |= 1 << x; break;
      case 1: rows[x] |= 1 << (d-1-z); break;
      case 2: rows[d-1-z] |= 1 << (w-1-x); break;
      case 3: rows[w-1-x] |= 1 << z; break;
    }
  }
  return rows.some(Boolean) ? rows : null;
}

function design(hex) {
  if (designs.has(hex)) return designs.get(hex);
  const id = BigInt(hex);
  const field = (bit, mask) => Number((id >> BigInt(bit)) & BigInt(mask));
  const channel = bit => Math.round(field(bit, 63) * 255 / 63);
  const rgb = [28,22,16].map(channel);
  const color = rgb.map(linear);
  const shape = field(34, 63);
  // Figures and doors repurpose the size bits for appearance.
  const size = shape === 42 ? [2, 4/3, 1] : shape === 11 ? [4, 20/3, 1]
    : [1 + field(0, 31), field(10, 1) ? 1/3 : 4/3, 1 + field(5, 31)];
  const direction = field(45, 3);
  const contacts = shape === 1 || shape === 2 || (shape >= 4 && shape <= 7)
    ? slopeContacts(shape,size[0],size[2],direction) : null;
  if (direction & 1) [size[0], size[2]] = [size[2], size[0]];
  const ior = field(52, 7), roughness = field(12, 15);
  const metal = field(44, 1), emission = field(48, 7);
  const transmission = field(40, 7), opacity = field(56, 7);
  const transparent = transmission !== 0 || opacity !== 7;
  // Match Parameters::material_bits. All 17 bits fit exactly in the existing
  // instance float, below the ordinary plastic range (-104 to 0).
  const material = transparent || metal || emission
    ? -128 - (roughness | ior<<4 | metal<<7 | emission<<8 | transmission<<11 | opacity<<14)
    : finishes[ior][roughness];
  // A rotated 1×2 brick and a 2×1 brick have identical world geometry.
  // Reuse the mesh for their actual footprint, keeping the authored ID intact.
  const pane = (shape === 0 || shape === 3) && transmission === 7;
  const meshId = shape === 0 || shape === 3
    ? (id & ~((3n << 45n) | 1023n)) | BigInt((size[0]-1) | ((size[2]-1) << 5))
    : id;
  const info = { id, meshId, color, size, material, shape, contacts, transparent, pane, opacity, css: 'rgb('+rgb.join(',')+')' };
  designs.set(hex, info);
  return info;
}

const waterMaterial = { ocean:4, lake:5, river:6 };
const waterTint = { ocean:.86, lake:1.16, river:1.35 };

function topColor(tile) {
  const color = design(tile.tone).color;
  if (!tile.water) return color;
  return color.map(c => c * waterTint[tile.water]);
}

function expandChunk(x, z, tiles) {
  for (const tile of tiles) {
    const id = tile.feature;
    if (!id || id.startsWith('building.')) continue;
    if (!templates.has(id)) {
      const {parts} = tile;
      // The world selects tier colours from the original tree, before
      // nearby bricks are merged. Bounds are plot-local, in Quad layers on Y.
      const distant = tile.tiers?.map(({min:[x,y,z],max:[right,top,back],color,material}) => ({
        x, y:y/3, z, right, top:top/3, back, material,
        color:[16,8,0].map(bit => linear((color >> bit) & 255)),
      }));
      templates.set(id, {parts, distant});
    }
    Object.assign(tile, templates.get(id));
  }
  return {x, z, tiles};
}

// Templates share one parts array. Each building fragment gets its own, and
// replacing an edited chunk lets the old coverage drop out of the cache.
const studCoverage = new WeakMap();
function coveredStuds(parts) {
  const cached = studCoverage.get(parts);
  if (cached) return cached;

  // Features fit an 8×8 plot. Union solid undersides by Quad layer, with
  // one byte per row, so several pieces can cap a brick in any order.
  const bottoms = new Map();
  for (const [hex,x,y,z] of parts) {
    const {shape,contacts,transparent,size:[w,h,d]} = design(hex);
    if (transparent) continue;
    // Full slopes, corners and ridges have a solid base above stud height.
    // A Quad slope's thin end can expose the stud underneath.
    const solidRoof = h === 4/3 && [1,2,4,8].includes(shape);
    const seats = shape >= 5 && shape <= 7 ? contacts : null;
    if (shape !== 0 && shape !== 3 && !solidRoof && !seats) continue;
    let rows = bottoms.get(y);
    if (!rows) {
      rows = new Uint8Array(8);
      bottoms.set(y,rows);
    }
    const mask = (1 << w) - 1;
    for (let row=0; row<d; row++) rows[z+row] |= (seats ? seats[row] : mask) << x;
  }

  const hidden = new Uint8Array(parts.length);
  for (let i=0; i<parts.length; i++) {
    const [hex,x,y,z] = parts[i];
    const {shape,contacts,size:[w,h,d]} = design(hex);
    // Detail 1 removes the whole set of studs. Require every actual stud
    // to be covered, including when several pieces meet over a trunk.
    const grid = shape === 0 || (shape >= 5 && shape <= 7);
    if (!grid && !contacts) continue;
    const rows = bottoms.get(y + h*3);
    if (!rows) continue;
    const mask = (1 << w) - 1;
    let row = 0;
    for (; row<d; row++) {
      const required = (grid ? mask : contacts[row]) << x;
      if ((rows[z+row] & required) !== required) break;
    }
    if (row === d) hidden[i] = 1;
  }
  studCoverage.set(parts,hidden);
  return hidden;
}

const full = 1, studs = 2, medium = 4, farTree = 8, springVisible = 16, layers = 32;

// Measure from the actual eye, independent of the window's current origin.
// Use a four-stud margin on either side of each change in detail.
function near(distance, reach, previous) {
  return distance < reach + (previous === undefined ? 0 : previous ? 4 : -4);
}

function updateDetail(chunk, cx, cz, radius, lod, eye) {
  const {tiles} = chunk;
  const dx = (chunk.x-cx)*64, dz = (chunk.z-cz)*64;
  const x = dx-eye[0], z = dz-eye[2];
  const mediumReach = lod === 3 ? 135 : lod ? 205 : 145;
  const reset = chunk.lod !== lod;
  if (!chunk.levels) {
    chunk.levels = new Uint8Array(tiles.length);
    chunk.bricks = tiles.reduce((count, t) => count + t.count, 0);
    chunk.shore = tiles.some(t => t.shore);
  }
  // Shore bricks can span plots. Keep their supporting layers together.
  const layered = chunk.shore && lod > 0 &&
    near(Math.hypot(x+32,z+32),155+Math.SQRT2*32,reset ? undefined : chunk.layered);
  let changed = reset || chunk.layered !== layered;
  chunk.rebuild = reset || lod !== 3;
  chunk.lod = lod;
  chunk.layered = layered;
  for (let i=0; i<tiles.length; i++) {
    const t = tiles[i], previous = chunk.levels[i];
    const u = (i%8)*8+4, v = Math.floor(i/8)*8+4;
    const distance = Math.hypot(x+u,z+v);
    let level = t.shore && layered ? layers : 0;
    if (lod >= 2 && near(distance,84,reset ? undefined : previous & full)) level |= full;
    if (lod > 0 && (!t.water || t.shore) && near(distance,155,reset ? undefined : previous & studs)) level |= studs;
    if (t.parts?.length && near(distance,mediumReach,reset ? undefined : previous & medium)) level |= medium;
    if (t.distant && !near(distance,lod ? 195 : 115,reset ? undefined : !(previous & farTree))) level |= farTree;
    const spring = t.basin?.spring;
    if (spring && Math.max(Math.abs(dx+u+spring[0]*8-32),
        Math.abs(dz+v+spring[2]*8-32)) < radius*64+32) level |= springVisible;
    if (level !== previous) {
      if ((level ^ previous) & springVisible) chunk.rebuild = true;
      chunk.levels[i] = level;
      changed = true;
    }
  }
  return changed;
}

// Walking keeps all detail levels resident. Each selector identifies a plot
// and the flags it needs on and off. Explorer can cover 225 chunks, so only
// pack its selected geometry. Both paths use the same placement rules.
function chunkRecords({tiles, levels}, selectors) {
  // Reserve more rows per plot for walking variants. Dense buildings and
  // shores grow the buffer geometrically without counting every part first.
  let records = new Float32Array(11 * tiles.length * (selectors ? 16 : 4));
  let used = 0;
  const bottom = api.bedrock();
  let plot, level;
  // Mesh 0 is the reusable unit cube. Other designs resolve lazily so map
  // views do not have to build every detailed mesh.
  function instance(required, excluded, mesh, color, x, y, z, w, h, d, material = 0, detail = 0) {
    if (selectors) {
      // Only rectangular bricks and tiles have a solid body up to the deck.
      // Record its height in Quads separately from any studs above it.
      const body = typeof mesh !== 'number' && (mesh.shape === 0 || mesh.shape === 3)
        && !mesh.transparent ? mesh.size[1]*3 : 0;
      selectors.push(required || excluded ? plot | required<<8 | excluded<<16 | body<<24 : 0);
    } else if ((level & required) !== required || (level & excluded)) return;
    const id = typeof mesh === 'number' ? mesh : geometry(mesh,detail);
    if (used === records.length) {
      const larger = new Float32Array(records.length * 2);
      larger.set(records);
      records = larger;
    }
    records[used++] = id;
    records[used++] = x;
    records[used++] = y;
    records[used++] = z;
    records[used++] = w;
    records[used++] = h;
    records[used++] = d;
    records[used++] = color[0];
    records[used++] = color[1];
    records[used++] = color[2];
    records[used++] = material;
  }
  // The plain and capped supports have identical physical bounds. A negative
  // mesh index encodes the stack height including the separately drawn cap.
  function terrain([hex, ox, oz], u, v, top, base, cap, covered) {
    const brick = design(hex);
    const [w,h,d] = brick.size;
    const x = u+ox, z = v+oz;
    if (brick.material <= -128) {
      // Special finishes cannot also encode the course count. Keep the
      // picking column and render its body and cap with the authored finish.
      instance(0,0,0,brick.color,x,bottom/3,z,w,(top-bottom)/3,d,8);
      if (brick.opacity === 0) return;
      const height = (top-bottom)/3-h;
      if (height > 0) instance(0,0,0,brick.color,x,bottom/3,z,w,height,d,brick.material);
      if (!covered) instance(full,0,brick,brick.color,x,top/3-h,z,1,1,1,brick.material);
      instance(0,covered ? 0 : full,0,brick.color,x,top/3-h,z,w,h,d,
        covered ? brick.material : brick.material - (1<<17));
      return;
    }
    instance(0,cap,0,brick.color,x,bottom/3,z,w,(top-bottom)/3,d,1);
    instance(cap,0,base-top,brick.color,x,bottom/3,z,w,(top-bottom)/3,d,brick.material);
    if (covered) {
      instance(cap,0,0,brick.color,x,top/3-h,z,w,h,d,brick.material);
    } else {
      instance(cap|full,0,brick,brick.color,x,top/3-h,z,1,1,1,brick.material);
      if (cap !== full) instance(cap,full,0,brick.color,x,top/3-h,z,w,h,d,3);
    }
  }
  for (plot=0; plot<tiles.length; plot++) {
    const t = tiles[plot];
    level = levels[plot];
    const u = (plot%8)*8, v = Math.floor(plot/8)*8;
    if (t.shore) {
      const { kind, water, heights } = t.shore;
      const tint = [16,8,0].map(bit => linear((water >> bit) & 255) * waterTint[kind]);
      // Water keeps its 2×2 depth samples even when one brick spans several cells.
      for (let j = 0; j < heights.length; j++) {
        const h = heights[j];
        if (h < 0) instance(0,0,0,tint,u+(j%4)*2,h/3,v+Math.floor(j/4)*2,2,-h/3,2,waterMaterial[kind]);
      }
      for (const [hex, ox, oz] of t.plates) {
        const top = heights[oz*2 + ox/2], sample = design(hex);
        // The dry column supplies picking bounds and water depth even when
        // hidden by physical layers. Static views use bounds-only material 8.
        const boundsOnly = (!selectors && (level & layers)) || sample.material <= -128;
        instance(0,boundsOnly ? 0 : layers,0,sample.color,u+ox,bottom/3,v+oz,
          sample.size[0],(top-bottom)/3,sample.size[2],boundsOnly ? 8 : 1);
        if (sample.material <= -128 && sample.opacity !== 0)
          instance(0,layers,0,sample.color,u+ox,bottom/3,v+oz,sample.size[0],(top-bottom)/3,sample.size[2],sample.material);
      }
      if (!selectors && !(level & layers)) continue;
      const foundation = t.layers[0];
      const skirt = foundation[2] - bottom;
      const support = design(foundation[0]);
      if (skirt > 0 && support.opacity !== 0)
        instance(layers,0,0,support.color,u,bottom/3,v,8,skirt/3,8,support.material <= -128 ? support.material : 0);
      for (const [hex, ox, y, oz, exposed] of t.layers) {
        const brick = design(hex);
        if (brick.opacity === 0) continue;
        const exact = exposed ? full : 0;
        const relief = exposed && y/3 + brick.size[1] > 0 ? studs : 0;
        if (exact) instance(layers|full,0,brick,brick.color,u+ox,y/3,v+oz,1,1,1,brick.material);
        if (relief) instance(layers|studs,full,0,brick.color,u+ox,y/3,v+oz,...brick.size,
          brick.material <= -128 ? brick.material - (1<<17) : 3);
        instance(layers,exact|relief,0,brick.color,u+ox,y/3,v+oz,...brick.size,brick.material);
      }
      continue;
    }
    const covered = t.feature?.startsWith('building.') || t.feature?.startsWith('paving.');
    const floor = t.basin ? -t.basin.depth : t.elevation;
    if (t.basin) {
      const color = topColor(t);
      const kind = waterMaterial[t.water];
      instance(0,0,0,color,u,floor/3,v,8,-floor/3,8,kind);
      // A bank outside this window may have edits we haven't received.
      if (level & springVisible) {
        const [dx, height, dz] = t.basin.spring;
        const x = u+4+dx*3.86, z = v+4+dz*3.86, h = height/3+.21;
        const w = dx ? .2 : 3, d = dz ? .2 : 3;
        instance(0,0,0,color,x-w/2,0,z-d/2,w,h,d,7);
        instance(0,0,0,color,x+(dx-1)*1.5,h-.2,z+(dz-1)*1.5,3,.2,3,6);
      }
    }
    terrain(t.plates[0],u,v,floor,t.base,t.water ? full : studs,covered);
    if (t.distant) {
      for (const b of t.distant) {
        instance(farTree,0,0,b.color,u+b.x,t.elevation/3+b.y,v+b.z,b.right-b.x,b.top-b.y,b.back-b.z,b.material);
      }
      if (!selectors && (level & farTree)) continue;
    }
    // Boxes can share one scaled cube at medium and low detail. Keep
    // the silhouettes of roofs, arches and figures at any range.
    const tree = t.distant ? farTree : 0;
    const hidden = t.parts.length > 1 && (selectors || (level & full)) ? coveredStuds(t.parts) : null;
    let panes;
    for (let i=0; i<t.parts.length; i++) {
      const [hex, px, py, pz] = t.parts[i];
      const info = design(hex);
      if (info.opacity === 0) continue;
      const x = u+px, y = (floor+py)/3, z = v+pz;
      // A pane is a stack of matching glass bricks. Draw just its outer
      // box so internal horizontal faces cannot tint the same view twice.
      if (info.pane) {
        panes ??= [];
        const key = px + 8*pz, last = panes[key], height = info.size[1]*3;
        if (last?.info === info && last.top === py) {
          last.top += height;
          records[last.row+5] = (last.top-last.base)/3;
        } else {
          panes[key] = {info, row:used, base:py, top:py+height};
          instance(0,tree,0,info.color,x,y,z,...info.size,info.material);
        }
        continue;
      }
      const flat = covered && info.shape === 3;
      // The bare body (detail 1) preserves the close-up gaps between bricks.
      if (!flat) instance(full,tree,info,info.color,x,y,z,1,1,1,info.material,hidden?.[i]);
      if (info.shape === 0 || info.shape === 3) {
        instance(0,tree|(flat ? 0 : full),0,info.color,x,y,z,...info.size,info.material);
      } else {
        instance(medium,tree|full,info,info.color,x,y,z,1,1,1,info.material,1);
        instance(0,tree|full|medium,info,info.color,x,y,z,1,1,1,info.material,2);
      }
    }
  }
  // The worker transfers the entire backing buffer, including unused space.
  return used === records.length ? records : records.slice(0,used);
}
