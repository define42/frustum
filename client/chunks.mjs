// Shared by the viewer and the walking worker. Both pack exactly the same
// instance variants. Each supplies its own Wasm API and mesh lookup.
const designs = new Map(), templates = new Map();
const terrainDeck = 3; // Full-detail top and studs without the brick body.
const terrainWallFinish = 1 << 20; // Matches TERRAIN_WALL in world.wgsl.
const dryTerrainFinish = 1 << 19; // Matches NO_SEA_TINT in world.wgsl.

// The scene uses linear RGB. Only the 2D radar needs CSS colors.
function linear(byte) {
  const x = byte / 255;
  return x <= .04045 ? x / 12.92 : ((x + .055) / 1.055) ** 2.4;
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
  if (field(45, 1)) [size[0], size[2]] = [size[2], size[0]];
  const ior = field(52, 7), roughness = field(12, 15);
  const metal = field(44, 1), emission = field(48, 7);
  const transmission = field(40, 7), opacity = field(56, 7);
  const transparent = transmission !== 0 || opacity !== 7;
  // Match Parameters::material_bits. All 17 bits fit exactly in the existing
  // instance float, below the ordinary plastic range (-104 to 0).
  const finish = roughness | ior<<4 | metal<<7 | emission<<8 | transmission<<11 | opacity<<14;
  const material = transparent || metal || emission
    ? -128 - finish
    : finishes[ior][roughness];
  // A rotated 1×2 brick and a 2×1 brick have identical world geometry.
  // Reuse the mesh for their actual footprint, keeping the authored ID intact.
  const pane = (shape === 0 || shape === 3) && transmission === 7;
  const meshId = shape === 0 || shape === 3
    ? (id & ~((3n << 45n) | 1023n)) | BigInt((size[0]-1) | ((size[2]-1) << 5))
    : id;
  const info = { id, meshId, color, size, material, finish, shape, transparent, pane, opacity, css: 'rgb('+rgb.join(',')+')' };
  designs.set(hex, info);
  return info;
}

const waterMaterial = { ocean:4, lake:5, river:6 };
const waterTint = { ocean:.86, lake:1.16, river:1.35 };
// Arbitrary liquid volumes use the transparent pass. Sea-level refraction
// assumes one shared horizontal plane.
const liquidColor = [.055,.37,.57], liquidFinish = -128-(3 | 2<<4 | 5<<11 | 4<<14);

// A mixed shore can also have a coarse basin. Only the original wet
// samples have a generated water surface.
function naturalSea(t,index) {
  return t?.shore ? t.shore.heights[index] < 0 : !!t?.basin;
}

function shoreTint({kind,water}) {
  return [16,8,0].map(bit => linear((water >> bit) & 255) * waterTint[kind]);
}

function waterSpans(t,index,sea,flow) {
  const water = [...(flow ?? []), ...(t?.column?.water ?? [])];
  const bed = t?.shore?.heights[index] ?? (t?.basin ? -t.basin.depth : 0);
  if (bed < 0 && !t.column) water.push({bottom:sea+bed,top:sea});
  const wet = [];
  for (const span of water.sort((a,b)=>a.bottom-b.bottom)) {
    const last = wet.at(-1);
    if (last && last.top >= span.bottom) last.top = Math.max(last.top,span.top);
    else wet.push({bottom:span.bottom,top:span.top});
  }
  return wet;
}

// Combine fixed water and the moving water front for rendering only.
// Adjacent cells can have different floors, roofs and multiple wet layers.
// Clip against the neighbouring solids as well as the water so a buried
// passage never draws through a wall or tints the same view twice.
function flowFaces(flow,sea,emit,sheet) {
  const samples = new Map();
  function sample(x,z) {
    const key = x+','+z;
    if (samples.has(key)) return samples.get(key);
    const t = flow.tile(Math.floor(x/8),Math.floor(z/8));
    const index = ((z&7)>>1)*4 + ((x&7)>>1);
    const rock = [];
    if (t?.shoreSolids) {
      for (const [i,bottom,top] of t.shoreSolids) if (index === i) rock.push({bottom,top});
    } else if (t) {
      let bottom = 0;
      for (const gap of t.column?.cavities ?? []) {
        rock.push({bottom,top:gap.bottom});
        bottom = gap.top;
      }
      const top = t.column?.top ?? sea + (t.shore ? t.shore.heights[index] :
        t.basin ? -t.basin.depth : t.elevation);
      rock.push({bottom,top});
    }
    const wet = waterSpans(t,index,sea,flow.cells.get(key));
    const source = naturalSea(t,index) ? t : flow.surfaces?.get(key);
    const cell = {rock,wet,source,blocked:[...rock,...wet].sort((a,b)=>a.bottom-b.bottom)};
    samples.set(key,cell);
    return cell;
  }
  return (x,z) => {
    const {rock,wet,source} = sample(x,z);
    const solid = y => rock.some(s => s.bottom <= y && y < s.top);
    for (const {bottom,top} of wet) {
      if (!solid(top)) {
        if (top === sea && source) sheet(x,z,bottom,source);
        else emit(3,x,top,z,2,0,2);
      }
      if (bottom > 0 && !solid(bottom-1)) emit(2,x,bottom,z,2,0,2);
      for (const [face,dx,dz] of [[0,-2,0],[1,2,0],[4,0,-2],[5,0,2]]) {
        let low = bottom;
        const side = high => emit(face,x+Math.max(0,dx),low,z+Math.max(0,dz),
          Math.abs(dz),high-low,Math.abs(dx));
        for (const s of sample(x+dx,z+dz).blocked) {
          if (s.bottom >= top) break;
          if (s.bottom > low) side(s.bottom);
          low = Math.max(low,s.top);
          if (low >= top) break;
        }
        if (low < top) side(top);
      }
    }
  };
}

function topColor(tile) {
  const color = design(tile.tone).color;
  if (!tile.water) return color;
  return color.map(c => c * waterTint[tile.water]);
}

function expandChunk(x, z, tiles) {
  for (const tile of tiles) {
    const id = tile.feature;
    if (!id || tile.multiPlot || id.startsWith('building.')) continue;
    if (!templates.has(id)) {
      const {parts} = tile;
      // The world selects tier colours from the original tree, before
      // nearby bricks are merged. Bounds are plot-local, in Quad layers on Y.
      const distant = tile.tiers?.map(({min:[x,y,z],max:[right,top,back],color,material}) => ({
        x, y:y/3, z, right, top:top/3, back, material,
        color:[16,8,0].map(bit => linear((color >> bit) & 255)),
      }));
      templates.set(id, {parts, distant, groundMask:tile.groundMask});
    }
    Object.assign(tile, templates.get(id));
  }
  return {x, z, tiles};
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
    chunk.cutShore = tiles.some(t => t.shoreSolids || t.shoreFoundation || t.shoreFloor != null);
  }
  // Shore bricks can span plots. Keep their supporting layers together.
  const layered = chunk.cutShore || chunk.shore && lod > 0 &&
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
function chunkRecords(chunk, selectors, flow) {
  const {tiles, levels} = chunk;
  // Walking stores every detail variant. Reuse unchanged runs on edits,
  // except when a window shift has also changed a waterfall selector.
  const prior = selectors && chunk.repack && !chunk.rebuild ? chunk.packed : null;
  const starts = selectors && new Uint32Array(tiles.length+1);
  // Reserve more rows per plot for walking variants. Dense buildings and
  // shores grow the buffer geometrically without counting every part first.
  let records = new Float32Array(11 * tiles.length * (selectors ? 16 : 4));
  let used = 0;
  const bottom = api.coast_base();
  let plot, level, resampleWater, floodedCells;
  function reserve(length) {
    if (length <= records.length) return;
    const larger = new Float32Array(Math.max(length, records.length*2));
    larger.set(records);
    records = larger;
  }
  // Mesh 0 is the reusable unit cube. Other designs resolve lazily so map
  // views do not have to build every detailed mesh.
  function instance(required, excluded, mesh, color, x, y, z, w, h, d, material = 0, detail = 0, hidden, body = 0) {
    if (selectors) {
      // The high byte holds support depth or a brick's solid height in Quads.
      if (detail !== terrainDeck && typeof mesh !== 'number' && (mesh.shape === 0 || mesh.shape === 3) && !mesh.transparent) {
        body = mesh.size[1]*3;
      }
      selectors.push(required || excluded ? plot | required<<8 | excluded<<16 | body<<24 : 0);
    } else if ((level & required) !== required || (level & excluded)) return;
    // A fully capped flat or sloped body can share its existing bare mesh.
    // Keep the full curve resolution for masked round bricks and arches.
    if (hidden === 'all' && detail !== terrainDeck && mesh.shape < 9) {
      detail = 1;
      hidden = undefined;
    }
    const id = typeof mesh === 'number' ? mesh : geometry(mesh,detail,hidden);
    reserve(used+11);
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
  // Keep the entire physical column for picking and water depth. Shore
  // rectangles and their shared skirt end at different heights, so each
  // draws down to the same absolute cutoff using its own depth.
  function support(required, excluded, mesh, color, x, top, z, w, d, material) {
    const base = tiles[plot].wallBase;
    const depth = base == null ? 0 : top-base;
    instance(required,excluded,mesh,color,x,bottom/3,z,w,(top-bottom)/3,d,material,0,undefined,depth);
  }
  // The plain and capped supports have identical physical bounds. A negative
  // mesh index encodes the stack height including the separately drawn cap.
  function terrain([hex, ox, oz], u, v, top, base, cap, hidden) {
    const covered = hidden === 'all';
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
      if (!covered) instance(full,0,brick,brick.color,x,top/3-h,z,1,1,1,brick.material,0,hidden);
      instance(0,covered ? 0 : full,0,brick.color,x,top/3-h,z,w,h,d,
        covered ? brick.material : brick.material - (1<<17));
      return;
    }
    support(0,cap,0,brick.color,x,top,z,w,d,1);
    support(cap,0,base-top,brick.color,x,top,z,w,d,brick.material);
    if (covered) {
      instance(cap,0,0,brick.color,x,top/3-h,z,w,h,d,brick.material);
    } else {
      instance(cap|full,0,brick,brick.color,x,top/3-h,z,1,1,1,brick.material,0,hidden);
      if (cap !== full) instance(cap,full,0,brick.color,x,top/3-h,z,w,h,d,3);
    }
  }
  // Sparse plots and their neighbours share six immutable, one-sided
  // rectangles. Only the exposed height intervals produce triangles.
  function terrainFaces(t,u,v) {
    const sea = api.sea_level();
    const paint = design(t.plates[0][0]);
    const spans = t.column?.cavities ?? [];
    const top = t.column?.top ?? sea + (t.basin ? -t.basin.depth : t.elevation);
    if (t.shore) {
      for (const [hex,x,z] of t.plates) {
        const [w,,d] = design(hex).size;
        const height = t.shore.heights[z*2+x/2];
        instance(0,0,0,paint.color,u+x,-sea/3,v+z,w,(height+sea)/3,d,8);
      }
    } else {
      let base = 0;
      // The sparse faces already draw the rock. Reuse its solid intervals
      // for occlusion, leaving both cavities and clear materials open.
      const bounds = paint.transparent ? 8 : 9;
      for (let i=0; i<=spans.length; i++) {
        const end = spans[i]?.bottom ?? top;
        if (end > base || end === 0)
          instance(0,0,0,paint.color,u,(base-sea)/3,v,8,(end-base)/3,8,bounds);
        base = spans[i]?.top;
      }
    }
    for (const {min:[x,y,z],max:[a,b,c],normal,water,ignoreSeaTint:dry} of t.faces) {
      // The shared wave pass draws the top of sea-level water. An
      // exposed vertical edge beside a dry cut still needs a liquid face.
      if (water && (resampleWater || (t.basin || !t.column) && normal[1] > 0 && y === sea)) continue;
      const axis = normal.findIndex(n => n !== 0);
      const meshId = -BigInt(1 + 2*axis + (normal[axis]>0));
      const size = [a-x || 1, (b-y)/3 || 1, c-z || 1];
      let brick = paint;
      if (t.shore) {
        const cellX = x - Number(normal[0]>0), cellZ = z - Number(normal[2]>0);
        const plate = t.plates.find(([hex,u,v]) => {
          const [w,,d] = design(hex).size;
          return cellX >= u && cellX < u+w && cellZ >= v && cellZ < v+d;
        });
        if (plate) brick = design(plate[0]);
      }
      if (!water && !brick.opacity) continue;
      const surface = normal[1] > 0 && (y !== top || t.featureY != null || t.groundMask !== 'all');
      // The dry flag is per face so the entrance stays dry even when the
      // whole deck above it has become a lake bed.
      const ignoreSeaTint = dry && !(floodedCells === 16 && normal[1] > 0 && y === top);
      const plateFinish = 8 | (3<<4) | (7<<14); // Ordinary studded plate.
      const finish = surface && brick.material > -128 ? plateFinish : brick.finish;
      const material = water ? liquidFinish
        : ignoreSeaTint ? -128-(finish | dryTerrainFinish | (surface ? 1<<17 : 0))
        : !surface ? brick.material : brick.material <= -128 ? brick.material-(1<<17) : 3;
      // Keep the original deck and its stud mask up close. The sparse
      // rectangles own all walls and ceilings, even for very thin roofs.
      const deck = !water && !t.shore && !t.basin && normal[1] > 0 && y > 0;
      if (deck) {
        const hidden = y === top && t.featureY == null ? t.groundMask : undefined;
        instance(full,0,brick,brick.color,u+x,(y-sea)/3,v+z,1,1,1,
          ignoreSeaTint ? -128-(brick.finish | dryTerrainFinish) : brick.material,terrainDeck,hidden);
      }
      const wall = !water && !t.shore && !t.basin && normal[1] === 0;
      // Bits 21–22 count exposed Quad plates above the last aligned Full.
      // A face clipped below the cap must keep its original Full joints.
      const cap = wall ? Math.max(0, b - Math.max(y, top - top%4)) : 0;
      const color = water ? liquidColor : brick.color;
      instance(0,deck ? full : 0,{meshId},color,u+x,(y-sea)/3,v+z,...size,
        wall ? -128-(brick.finish | terrainWallFinish | (cap<<21) | (ignoreSeaTint ? dryTerrainFinish : 0)) : material);
    }
  }
  // The shoreline has a shared 8×8 support below its rectangular courses.
  // Keep the support's top as a deck only. Drawing a separate one-Quad
  // body here would split the top Full at a height divisible by four.
  function shoreFoundation(t,u,v) {
    const sea = api.sea_level(), profile = t.shoreFoundation;
    const top = profile?.top ?? sea + t.layers[0][2] + 1;
    const cap = top ? t.layers[0] : null;
    const brick = design((cap ?? t.plates[0])[0]);
    if (brick.opacity === 0) return;
    const {color,material} = brick;
    const gaps = profile?.cavities ?? [];
    // The skirt normally ends at the local coast cutoff. A neighbouring
    // tunnel or shaft may expose a deeper part of this wall.
    const floor = sea + Math.min(t.wallBase ?? bottom,t.shoreFloor ?? bottom);
    const face = (meshId,x,y,z,w,h,d,finish=material,excluded=0) =>
      instance(layers,excluded,{meshId},color,u+x,(y-sea)/3,v+z,w,h,d,finish);
    let lo = 0;
    for (let i=0; i<=gaps.length; i++) {
      const hi = gaps[i]?.bottom ?? top;
      const base = Math.max(lo,floor);
      if (hi > base) {
        const height = (hi-base)/3;
        const plates = Math.max(0,hi-Math.max(base,top-top%4));
        const wall = -128-(brick.finish | terrainWallFinish | (plates<<21));
        face(-1n,0,base,0,1,height,8,wall);
        face(-2n,8,base,0,1,height,8,wall);
        face(-5n,0,base,0,8,height,1,wall);
        face(-6n,0,base,8,8,height,1,wall);
      }
      if (lo > 0) face(-3n,0,lo,0,8,1,8);
      // Only the uppermost deck can still touch packed pieces. Bedrock
      // has no brick body or studs, even at the bottom of a cavity.
      const exposed = hi > 0 && (hi !== top || cap[4]);
      if (exposed) instance(layers|full,0,brick,color,u,(hi-sea)/3,v,1,1,1,
        material,terrainDeck,hi === top ? cap[5] : undefined);
      face(-4n,0,hi,0,8,1,8,material,exposed ? full : 0);
      lo = gaps[i]?.top;
    }
  }
  const sea = flow && api.sea_level();
  const liquid = flow && flowFaces(flow,sea,(face,x,y,z,w,h,d) => {
    const meshId = -BigInt(face+1);
    instance(0,0,{meshId},liquidColor,x-chunk.x*64,(y-sea)/3,z-chunk.z*64,w||1,h/3||1,d||1,liquidFinish);
  },(x,z,bed,source) => {
    const depth = (sea-bed)/3;
    const color = source.shore ? shoreTint(source.shore) : topColor(source);
    const kind = source.shore?.kind ?? source.water;
    if (bed === tiles[plot].column?.top) floodedCells++;
    instance(0,0,0,color,x-chunk.x*64,-depth,z-chunk.z*64,2,depth,2,waterMaterial[kind]);
  });
  for (plot=0; plot<tiles.length; plot++) {
    if (starts) starts[plot] = used/11;
    if (prior && !(chunk.repack & (1n << BigInt(plot)))) {
      const first = prior.starts[plot], last = prior.starts[plot+1];
      reserve(used + 11*(last-first));
      records.set(prior.records.subarray(11*first,11*last),used);
      used += 11*(last-first);
      for (let i=first; i<last; i++) selectors.push(prior.selectors[i]);
      continue;
    }
    const t = tiles[plot];
    level = levels[plot];
    const u = (plot%8)*8, v = Math.floor(plot/8)*8;
    floodedCells = 0;
    resampleWater = flow && (flow.mask & (1n << BigInt(plot)));
    if (resampleWater) {
      for (let z=0; z<8; z+=2) for (let x=0; x<8; x+=2)
        liquid(chunk.x*64+u+x,chunk.z*64+v+z);
    }
    if (t.shore) {
      const { kind, heights } = t.shore;
      // Water keeps its 2×2 depth samples even when one brick spans several cells.
      if (!resampleWater) {
        const tint = shoreTint(t.shore);
        for (let j = 0; j < heights.length; j++) {
          const h = heights[j];
          if (h < 0) instance(0,0,0,tint,u+(j%4)*2,h/3,v+Math.floor(j/4)*2,2,-h/3,2,waterMaterial[kind]);
        }
      }
      if (t.faces) {
        terrainFaces(t,u,v);
        continue;
      }
      if (t.shoreSolids) {
        // Preserve holes in the picking and water-depth bounds even when
        // the surviving brick belongs to another plot.
        const sea = api.sea_level(), paint = design(t.plates[0][0]);
        for (const [i,lo,hi] of t.shoreSolids)
          instance(0,0,0,paint.color,u+i%4*2,(lo-sea)/3,v+(i>>2)*2,2,(hi-lo)/3,2,8);
      } else for (const [hex, ox, oz] of t.plates) {
        const top = heights[oz*2 + ox/2], sample = design(hex);
        // The dry column supplies picking bounds and water depth even when
        // hidden by physical layers. Static views use bounds-only material 8.
        const boundsOnly = (!selectors && (level & layers)) || sample.material <= -128;
        support(0,boundsOnly ? 0 : layers,0,sample.color,u+ox,top,v+oz,
          sample.size[0],sample.size[2],boundsOnly ? 8 : 1);
        if (sample.material <= -128 && sample.opacity !== 0)
          instance(0,layers,0,sample.color,u+ox,bottom/3,v+oz,sample.size[0],(top-bottom)/3,sample.size[2],sample.material);
      }
      if (!selectors && !(level & layers)) continue;
      const foundation = t.layers[0];
      let first = 0;
      if (t.shoreFoundation || foundation[4] || t.shoreFloor != null && t.shoreFloor <= foundation[2]) {
        shoreFoundation(t,u,v);
        if (t.shoreFoundation?.top !== 0) first = 1;
      } else {
        const base = design(foundation[0]);
        if (foundation[2] > bottom && base.opacity !== 0)
          support(layers,0,0,base.color,u,foundation[2],v,8,8,base.material <= -128 ? base.material : 0);
      }
      for (let i=first; i<t.layers.length; i++) {
        const [hex, ox, y, oz, exposed, hidden] = t.layers[i];
        const brick = design(hex);
        if (brick.opacity === 0) continue;
        const exact = exposed ? full : 0;
        const relief = exposed && y/3 + brick.size[1] > 0 ? studs : 0;
        if (exact) instance(layers|full,0,brick,brick.color,u+ox,y/3,v+oz,1,1,1,brick.material,0,hidden);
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
      if (!resampleWater) instance(0,0,0,color,u,floor/3,v,8,-floor/3,8,kind);
      // A bank outside this window may have edits we haven't received.
      if (level & springVisible) {
        const [dx, height, dz] = t.basin.spring;
        const x = u+4+dx*3.86, z = v+4+dz*3.86, h = height/3+.21;
        const w = dx ? .2 : 3, d = dz ? .2 : 3;
        instance(0,0,0,color,x-w/2,0,z-d/2,w,h,d,7);
        instance(0,0,0,color,x+(dx-1)*1.5,h-.2,z+(dz-1)*1.5,3,.2,3,6);
      }
    }
    if (t.faces) terrainFaces(t,u,v);
    else terrain(t.plates[0],u,v,floor,t.base,t.water ? full : studs,t.groundMask);
    const mount = t.featureY ?? floor;
    if (t.distant) {
      for (const b of t.distant) {
        instance(farTree,0,0,b.color,u+b.x,mount/3+b.y,v+b.z,b.right-b.x,b.top-b.y,b.back-b.z,b.material);
      }
      if (!selectors && (level & farTree)) continue;
    }
    // Boxes can share one scaled cube at medium and low detail. Keep
    // the silhouettes of roofs, arches and figures at any range.
    const tree = t.distant ? farTree : 0;
    let panes;
    for (let i=0; i<t.parts.length; i++) {
      const [hex, px, py, pz, hidden] = t.parts[i];
      const info = design(hex);
      if (info.opacity === 0) continue;
      const x = u+px, y = (mount+py)/3, z = v+pz;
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
      if (!flat) instance(full,tree,info,info.color,x,y,z,1,1,1,info.material,0,hidden);
      if (info.shape === 0 || info.shape === 3) {
        instance(0,tree|(flat ? 0 : full),0,info.color,x,y,z,...info.size,info.material);
      } else {
        instance(medium,tree|full,info,info.color,x,y,z,1,1,1,info.material,1);
        instance(0,tree|full|medium,info,info.color,x,y,z,1,1,1,info.material,2);
      }
    }
  }
  // The worker transfers the entire backing buffer, including unused space.
  if (used !== records.length) records = records.slice(0,used);
  if (starts) {
    starts[tiles.length] = used/11;
    chunk.packed = {starts,records,selectors:new Uint32Array(selectors),flowMask:flow?.mask};
  } else chunk.packed = null;
  return records;
}
