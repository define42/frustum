const $ = id => document.getElementById(id);
const canvas = $('scene');
const clamp = (x, low, high) => Math.min(high, Math.max(low, x));
const rad = Math.PI / 180;
const parseBytes = s => Uint8Array.from(atob(s), c => c.charCodeAt(0));
const cache = new Map(), designs = new Map(), templates = new Map();
const view = { x: 4, z: 4, yaw: 25, pitch: 42, span: 215 };
const home = { ...view };
const overview = () => $('mapView').getAttribute('aria-pressed') === 'true';
const decoder = new TextDecoder();
let api, pack, finishes, renderer, landscape, lighting, anchor, current, chunkEdits, previousView, message;
let width, height, dirty = true, stopped = false;

function notify(text, transient = true) {
  if (stopped) return;
  clearTimeout(message);
  $('status').textContent = text;
  $('status').hidden = false;
  if (transient) message = setTimeout(() => { $('status').hidden = true; }, 3200);
}

function stopRendering(error) {
  if (stopped) return;
  stopped = true;
  releaseControls(); // Also sends a final stop to the multiplayer server.
  if (error) console.error(error);
  $('status').hidden = true;
  const prompt = document.createElement('dialog');
  prompt.setAttribute('aria-labelledby', 'graphicsTitle');
  prompt.innerHTML = `<h2 id="graphicsTitle" tabindex="-1" autofocus>Graphics paused</h2>
    <p>The world stopped rendering. Reload this page to continue.</p>
    <button class="panel" style="margin-top:18px;padding:0 18px">Reload</button>`;
  prompt.querySelector('button').onclick = () => window.location.reload();
  if (!online && current) {
    const save = document.createElement('a');
    save.href = URL.createObjectURL(new Blob([JSON.stringify(current)], { type:'application/json' }));
    save.download = 'frustum-world.json';
    save.textContent = 'Save world before reloading';
    save.style.cssText = 'display:block;margin-top:16px;color:var(--green)';
    prompt.append(save);
  }
  prompt.oncancel = e => e.preventDefault();
  document.body.append(prompt);
  prompt.showModal();
}

canvas.addEventListener('webglcontextlost', () => stopRendering());

// Input and output use linear memory owned by Rust. Read before calling back into Wasm.
function read(ptr) {
  const value = JSON.parse(decoder.decode(new Uint8Array(api.memory.buffer, ptr, api.output_len())));
  if (value.error) throw new Error(value.error);
  return value;
}

function loadRegion(seed, changes, content = pack) {
  const save = changes ? new TextEncoder().encode(JSON.stringify(changes)) : new Uint8Array();
  const ptr = api.reserve_input(content.length + save.length);
  if (!ptr) throw new Error('Content is too large');
  const bytes = new Uint8Array(api.memory.buffer, ptr, content.length + save.length);
  bytes.set(content);
  bytes.set(save, content.length);
  refreshRegion(read(api.init_world(seed, content.length)), content, save);
}

function refreshRegion(next, content, save) {
  // Snapshots replace the previous set of overrides. Comparing both sets
  // catches removed plans and the old footprint of a moved building.
  const edits = pageEdits(next, 1, 1);
  if (!current || current.seed !== next.seed || current.generatorVersion !== next.generatorVersion ||
      current.contentChecksum !== next.contentChecksum) {
    cache.clear();
    templates.clear();
    anchor = null;
  } else {
    for (const key of cache.keys()) {
      if (chunkEdits.get(key) === edits.get(key)) continue;
      cache.delete(key);
      // A local edit should refill the affected chunks without moving the
      // window when the walker is inside its boundary margin.
      if (anchor) anchor.stale = true;
    }
  }
  chunkEdits = edits;
  current = next;
  $('generator').textContent = current.generatorVersion;
  landscape.reset(current.seed, content, save);
  // A distant edit can require new pages even when stream() won't run.
  if (anchor && !anchor.stale) landscape.move(anchor.cx, anchor.cz, anchor.lod === 3);
  dirty = true;
}

function openWorld(seed, changes) {
  loadRegion(seed, changes);
  leaveWalk();
  paused = null;
  $('seed').value = current.seed;
  updateInput();
  reset();
  if (current.edits.length || current.buildings?.length) {
    const edits = [...current.edits,...(current.buildings ?? [])];
    const midpoint = [0,1].map(axis => {
      const positions = edits.map(e => e.plot[axis]);
      const low = Math.min(...positions), high = Math.max(...positions);
      return Math.floor((low+high)/2);
    });
    const spread = Math.max(...edits.flatMap(e => e.plot.map((p,i) => Math.abs(p-midpoint[i]))));
    jump(...(spread > 13 ? edits[0].plot : midpoint));
    view.span = clamp((spread*2+4)*8*Math.max(1, innerHeight/innerWidth), 50, 215);
  }
  $('status').hidden = true;
}

// The scene uses linear RGB. Only the 2D radar needs CSS colors.
function linear(byte) {
  const x = byte / 255;
  return x <= .04045 ? x / 12.92 : ((x + .055) / 1.055) ** 2.4;
}

function radarColor(t) {
  if (t.basin?.depth <= 3) return '#48c7c7';
  if (t.feature?.startsWith('building.')) return '#d0784d';
  if (t.feature?.startsWith('paving.')) return '#f4ddae';
  const rgb = topColor(t).map(c => {
    const x = c * (.82 + t.elevation/280);
    return Math.round(255 * (x <= .0031308 ? 12.92*x : 1.055*x**(1/2.4)-.055));
  });
  return 'rgb(' + rgb.join(',') + ')';
}

function design(hex) {
  if (designs.has(hex)) return designs.get(hex);
  const id = BigInt(hex);
  const field = (bit, mask) => Number((id >> BigInt(bit)) & BigInt(mask));
  const channel = bit => Math.round(field(bit, 63) * 255 / 63);
  const rgb = [28,22,16].map(channel);
  const color = rgb.map(linear);
  const size = [1 + field(0, 31), field(10, 1) ? 1/3 : 4/3, 1 + field(5, 31)];
  if (field(45, 1)) [size[0], size[2]] = [size[2], size[0]];
  const material = finishes[field(52, 7)][field(12, 15)]; // IOR, roughness
  const info = { id, color, size, material, shape: field(34, 63), css: 'rgb('+rgb.join(',')+')' };
  designs.set(hex, info);
  return info;
}

const meshesByDetail = [new Map(), new Map(), new Map()];
function geometry(info, detail = 0) {
  // Pieces with different paints or finishes can share the same mesh.
  const meshes = meshesByDetail[detail];
  const key = info.id & ~((0x3fffffn << 12n) | (7n << 52n));
  if (meshes.has(key)) return meshes.get(key);
  const ptr = api.read_mesh_lod(info.id, detail);
  const bytes = new Uint8Array(api.memory.buffer, ptr, api.output_len()).slice();
  if (!bytes.length || bytes.length % 72 !== 0) throw new Error('Invalid brick mesh');
  const mesh = renderer.mesh(new Float32Array(bytes.buffer));
  meshes.set(key,mesh);
  return mesh;
}

async function initRenderer(bytes) {
  await wasm_bindgen({ module_or_path: bytes });
  renderer = await wasm_bindgen.Renderer.create(canvas);
  resize();
}

function resize() {
  renderer.resize(innerWidth,innerHeight,Math.min(2,devicePixelRatio));
  dirty = true;
}

function tile(x, z) {
  const cx = Math.floor(x / 8), cz = Math.floor(z / 8);
  return cache.get(cx + ',' + cz)?.tiles[(z - cz*8)*8 + (x - cx*8)];
}

const waterMaterial = { ocean:4, lake:5, river:6 };
const waterTint = { ocean:.86, lake:1.16, river:1.35 };

// The same half-open two-stud cells as Shore::height_at, including west
// and north of the origin. Normal plots retain their original height.
function bedAt(tile, x, z) {
  if (!tile.shore) return tile.basin ? -tile.basin.depth : tile.elevation;
  return tile.shore.heights[(Math.floor(x/2)&3) + 4*(Math.floor(z/2)&3)];
}

function topColor(tile) {
  const color = design(tile.tone).color;
  if (!tile.water) return color;
  return color.map(c => c * waterTint[tile.water]);
}

// At map scale, retain the trunk and the outline and dominant paint of
// each foliage tier. Never merge bricks used for collisions or placement.
function distantTree(parts) {
  const tiers = new Map();
  for (const [hex, x, y, z] of parts) {
    const info = design(hex);
    const [w,h,d] = info.size;
    const level = Math.max(0, 1 + Math.floor((y - 20) / 12));
    if (!tiers.has(level)) tiers.set(level, {
      x, y: y/3, z, right: 0, top: 0, back: 0, area: 0,
    });
    const tier = tiers.get(level);
    tier.x = Math.min(tier.x, x);
    tier.y = Math.min(tier.y, y/3);
    tier.z = Math.min(tier.z, z);
    tier.right = Math.max(tier.right, x+w);
    tier.top = Math.max(tier.top, y/3+h);
    tier.back = Math.max(tier.back, z+d);
    if (w*d > tier.area) Object.assign(tier, {area: w*d, color: info.color});
  }
  return [...tiers.values()];
}

function sceneChunk(x, z) {
  const tiles = read(api.read_scene_chunk(x, z));
  for (const tile of tiles) {
    const id = tile.feature;
    if (!id || id.startsWith('building.')) continue;
    if (!templates.has(id)) {
      const {parts} = tile;
      const distant = id.startsWith('tall-') ? distantTree(parts) : null;
      templates.set(id, {parts, distant});
    }
    Object.assign(tile, templates.get(id));
  }
  return {x, z, tiles};
}

// Keep the walking window still when the player straddles a boundary.
// This also works across zero, where a short diagonal can cross both axes.
function windowAxis(value, previous) {
  if (previous !== undefined && value >= previous*64-walkMargin &&
      value < (previous+1)*64+walkMargin) return previous;
  return Math.floor(value/64);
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
  const records = [];
  const bottom = api.bedrock();
  let plot, level;
  // Mesh 0 is the reusable unit cube. Other designs resolve lazily so map
  // views do not have to build every detailed mesh.
  function instance(required, excluded, mesh, color, x, y, z, w, h, d, material = 0, detail = 0) {
    if (selectors) {
      selectors.push(required || excluded ? plot | required<<8 | excluded<<16 : 0);
    } else if ((level & required) !== required || (level & excluded)) return;
    const id = typeof mesh === 'number' ? mesh : geometry(mesh,detail);
    records.push(id,x,y,z,w,h,d,...color,material);
  }
  // The plain and capped supports have identical physical bounds. A negative
  // mesh index encodes the stack height including the separately drawn cap.
  function terrain([hex, ox, oz], u, v, top, base, cap, covered) {
    const brick = design(hex);
    const [w,h,d] = brick.size;
    const x = u+ox, z = v+oz;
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
        const boundsOnly = !selectors && (level & layers);
        instance(0,boundsOnly ? 0 : layers,0,sample.color,u+ox,bottom/3,v+oz,
          sample.size[0],(top-bottom)/3,sample.size[2],boundsOnly ? 8 : 1);
      }
      if (!selectors && !(level & layers)) continue;
      const foundation = t.layers[0];
      const skirt = foundation[2] - bottom;
      if (skirt > 0) instance(layers,0,0,design(foundation[0]).color,u,bottom/3,v,8,skirt/3,8);
      for (const [hex, ox, y, oz, exposed] of t.layers) {
        const brick = design(hex);
        const exact = exposed ? full : 0;
        const relief = exposed && y/3 + brick.size[1] > 0 ? studs : 0;
        if (exact) instance(layers|full,0,brick,brick.color,u+ox,y/3,v+oz,1,1,1,brick.material);
        if (relief) instance(layers|studs,full,0,brick.color,u+ox,y/3,v+oz,...brick.size,3);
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
        instance(farTree,0,0,b.color,u+b.x,t.elevation/3+b.y,v+b.z,b.right-b.x,b.top-b.y,b.back-b.z);
      }
      if (!selectors && (level & farTree)) continue;
    }
    // Boxes can share one scaled cube at medium and low detail. Keep
    // the silhouettes of roofs, arches and figures at any range.
    const tree = t.distant ? farTree : 0;
    for (const [hex, px, py, pz] of t.parts) {
      const info = design(hex);
      const x = u+px, y = (floor+py)/3, z = v+pz;
      const flat = covered && info.shape === 3;
      if (!flat) instance(full,tree,info,info.color,x,y,z,1,1,1,info.material);
      if (info.shape === 0 || info.shape === 3) {
        instance(0,tree|(flat ? 0 : full),0,info.color,x,y,z,...info.size,info.material);
      } else {
        instance(medium,tree|full,info,info.color,x,y,z,1,1,1,info.material,1);
        instance(0,tree|full|medium,info,info.color,x,y,z,1,1,1,info.material,2);
      }
    }
  }
  return new Float32Array(records);
}

function stream(cx, cz, radius, lod, eye) {
  const moved = !anchor || anchor.stale || cx !== anchor.cx || cz !== anchor.cz ||
    radius !== anchor.radius || lod !== anchor.lod;
  if (!moved && Math.hypot(eye[0]-anchor.x,eye[2]-anchor.z) < 2) return;
  const start = performance.now();
  if (moved) {
    for (const [key, {x,z}] of cache) {
      if (Math.max(Math.abs(x-cx),Math.abs(z-cz)) > radius) cache.delete(key);
    }
    for (let z=cz-radius; z<=cz+radius; z++) {
      for (let x=cx-radius; x<=cx+radius; x++) {
        if (x < -268435456 || z < -268435456 || x > 268435455 || z > 268435455) continue;
        const key = x + ',' + z;
        if (!cache.has(key)) cache.set(key, sceneChunk(x,z));
      }
    }
    anchor = {cx, cz, radius, lod};
    landscape.move(cx,cz,lod === 3);
  }
  anchor.x = eye[0];
  anchor.z = eye[2];
  let bricks = 0, instances = 0, upload = moved;
  for (const chunk of cache.values()) {
    if (updateDetail(chunk,cx,cz,radius,lod,eye)) {
      if (chunk.rebuild) {
        const selectors = lod === 3 ? [] : null;
        const records = chunkRecords(chunk,selectors);
        renderer.sceneChunk(chunk.x,chunk.z,records,lod === 3,new Uint32Array(selectors),chunk.levels);
        chunk.instances = records.length/11;
        upload = true;
      } else {
        renderer.sceneDetail(chunk.x,chunk.z,chunk.levels);
      }
    }
    bricks += chunk.bricks;
    instances += chunk.instances;
  }
  if (!upload) return;
  renderer.sceneWindow(cx,cz,radius,lod);
  anchor.bricks = bricks;
  anchor.instances = instances;
  online?.reports?.scene(performance.now()-start);
  if (moved) $('stats').textContent = bricks.toLocaleString('en-US') + ' bricks · ' + cache.size + ' chunks';
}

function location(x, z, yaw) {
  const plot = tile(x,z);
  if (!plot) return;
  // Use world studs even when the renderer rebases at a chunk boundary.
  const bed = bedAt(plot,view.x,view.z);
  const y = player ? player.position[1] : Math.max(0,bed)/3;
  const position = [view.x,y,view.z].map(Math.round).join(', ');
  if ($('position').textContent !== position) $('position').textContent = position;
  const water = plot.shore?.kind ?? plot.water;
  const name = plot.basin?.spring ? 'waterfall' : bed < 0
    ? (water === 'ocean' && bed >= -3 ? 'shallows' : water)
    : (plot.beach || plot.water ? 'beach' : plot.biome);
  const site = /^building\.home--?\d+x-?\d+$/.test(plot.feature) ? name + ' house'
    : plot.feature?.startsWith('building.') ? plot.feature.slice('building.'.length)
    : { 'paving.square':'Market Square', 'paving.road':'High Street','paving.path':'Footpath' }[plot.feature];
  $('biome').textContent = site ? site.replaceAll(/[-_]/g,' ').replace(/\b\w/g,l=>l.toUpperCase()) : name[0].toUpperCase()+name.slice(1);
  $('coords').textContent = 'Plot ' + x + ', ' + z;
  const wet = player && y < 0 && bed < 0;
  const swim = Boolean(wet && -bed > 3*api.float_depth());
  const motion = wet ? (y < -4.65 ? 'Diving' : swim ? 'Swimming' : 'Wading')
    : player?.grounded ? 'Grounded' : 'Airborne';
  $('height').textContent = player ? y.toFixed(1) + ' studs · ' + motion
    : bed < 0 ? 'Depth ' + (-bed) + ' quads' : 'Height ' + bed + ' quads';
  if (swim !== document.body.classList.contains('swimming')) {
    document.body.classList.toggle('swimming',swim);
    $('sprintHint').textContent = swim ? 'Dive' : 'Sprint';
    $('jumpHint').textContent = swim ? 'Rise' : 'Jump';
    $('leap').ariaLabel = swim ? 'Rise' : 'Jump';
    $('dive').hidden = !swim;
    if (!swim) dive.pointer = null;
  }
  const marker = [x,z,yaw].join();
  if (anchor.marker === marker) return;
  anchor.marker = marker;
  const ctx = $('radar').getContext('2d');
  ctx.fillStyle = '#283b3d';
  ctx.fillRect(0,0,216,216);
  const margin = player ? walkMargin/8 : 0;
  const scale = 216 / Math.min(37, 16*anchor.radius+1-2*margin);
  ctx.save();
  ctx.translate(108,108);
  ctx.scale(scale,scale);
  for (let i=-18; i<=18;i++) for (let j=-18;j<=18;j++) {
    const t = tile(x+i,z+j);
    if (!t) continue;
    if (t.shore) {
      for (const [hex, ox, oz] of t.plates) {
        const h = t.shore.heights[oz*2 + ox/2];
        const brick = design(hex);
        ctx.fillStyle = h < 0 ? (h >= -3 ? '#48c7c7' : '#318cb7') : brick.css;
        ctx.fillRect(i-.5+ox/8,j-.5+oz/8,brick.size[0]/8+.02,brick.size[2]/8+.02);
      }
    } else {
      ctx.fillStyle = radarColor(t);
      ctx.fillRect(i-.5,j-.5,1.08,1.08);
    }
  }
  ctx.restore();
  ctx.save();
  ctx.translate(108,108);
  ctx.rotate(-yaw);
  ctx.fillStyle = '#fff';
  ctx.strokeStyle = '#1b292f';
  ctx.lineWidth = 3;
  ctx.beginPath();
  ctx.moveTo(0,-18); ctx.lineTo(13,13); ctx.lineTo(0,7); ctx.lineTo(-13,13); ctx.closePath();
  ctx.fill(); ctx.stroke();
  ctx.restore();
  $('compass').firstElementChild.style.transform = 'rotate(' + view.yaw + 'deg)';
}

const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)');
let lastDraw = 0;
reducedMotion.onchange = () => { dirty = true; };

function draw(cx,cz) {
  const aspect = innerWidth / innerHeight;
  width = view.span * Math.min(aspect,1);
  height = width / aspect;
  const yaw = view.yaw*rad, pitch = view.pitch*rad;
  const reach = player ? 0 : Math.hypot(width/2, height/(2*Math.sin(pitch))+48/Math.tan(pitch));
  const radius = player ? 2 : clamp(Math.ceil(reach/64 + .5), 1, 7);
  const lod = player ? 3 : view.span < 93 ? 2 : view.span < 280 ? 1 : 0;
  online?.view(player ? null : [cx,cz], radius);
  const camera = player && followPlayer(cx,cz,aspect);
  stream(cx,cz,radius,lod,camera?.eye ?? [view.x-cx*64,0,view.z-cz*64]);
  const x = Math.floor(view.x/8), z = Math.floor(view.z/8);
  if (player) {
    const {eye,target,fov,shift,foot} = camera;
    renderer.walk(eye,target,fov,aspect,shift,foot);
  } else {
    renderer.explore([view.x - cx*64, Math.max(0,bedAt(tile(x,z),view.x,view.z))/3, view.z - cz*64],yaw,pitch,width,height);
  }
  drawAvatars();
  renderer.waterTime(reducedMotion.matches ? 0 : lastFrame/1000);
  if (!renderer.render()) return; // Retry a resized or temporarily unavailable surface.
  if (!canvas.dataset.backend) {
    canvas.dataset.backend = renderer.backend;
    const backend = canvas.dataset.backend === 'webgpu' ? 'WebGPU' : 'WebGL 2';
    $('backend').textContent = 'wgpu · ' + backend;
    $('graphics').textContent = backend;
    $('telemetry').hidden = !$('showStats').checked;
  }
  lastDraw = lastFrame;
  location(x,z,yaw);
  dirty = false;
  return true;
}

const keys = new Set(), pointers = new Map();
const edge = 2 ** 31 * 8;
let clickAt, lastFrame, mouseClick = false;
function jump(x,z) {
  leaveWalk();
  view.x = clamp(x*8 + 4, -edge, edge-1);
  view.z = clamp(z*8 + 4, -edge, edge-1);
  dirty = true;
}

function reset() {
  Object.assign(view,home);
  $('mapView').setAttribute('aria-pressed','false');
  dirty = true;
}

function pan(right, down) {
  const c = Math.cos(view.yaw*rad), s = Math.sin(view.yaw*rad);
  view.x = clamp(view.x + c*right + s*down, -edge, edge-1);
  view.z = clamp(view.z - s*right + c*down, -edge, edge-1);
  dirty = true;
}

function zoom(factor) {
  if (player) {
    if (firstPerson) lens = api.walk_zoom(true,lens,factor);
    else armLength = api.walk_zoom(false,armLength,factor);
  } else view.span = clamp(view.span * factor, 24, 320);
  dirty = true;
}

function tap(e) {
  const plot = renderer.pick(2*e.clientX/innerWidth - 1, 1 - 2*e.clientY/innerHeight);
  if (plot.length) jump(plot[0]+anchor.cx*8,plot[1]+anchor.cz*8);
}

function gesture() {
  const [a,b] = pointers.values();
  if (!b) return a;
  return {x:(a.x+b.x)/2, y:(a.y+b.y)/2, gap:Math.max(1,Math.hypot(a.x-b.x,a.y-b.y))};
}

// Safari also emits native gesture events for pinches. Keep those on the
// game surface, where the canvas handles camera zoom through pointer events.
const game = $('game');
for (const type of ['gesturestart','gesturechange']) {
  game.addEventListener(type, e => e.preventDefault(), { passive:false });
}

function captureContact(element,e,point) {
  // A short-lived contact can disappear before Safari grants capture.
  try { element.setPointerCapture(e.pointerId); }
  catch { return false; }
  point.touch = e.pointerType === 'touch';
  point.identifier = null;
  return true;
}

function cancelContact(id) {
  if (stick.pointer === id) releaseStick();
  for (const point of swimButtons) if (point.pointer === id) point.pointer = null;
  if (pointers.delete(id)) clickAt = null;
}

function checkCaptures() {
  if (stick.pointer !== null && !$('stick').hasPointerCapture(stick.pointer)) releaseStick();
  for (const point of swimButtons) {
    if (point.pointer !== null && !$(point.id).hasPointerCapture(point.pointer)) point.pointer = null;
  }
  for (const id of pointers.keys()) if (!canvas.hasPointerCapture(id)) cancelContact(id);
}

// WebKit can reuse IDs or report another primary touch during a drag.
// Only evict the reused ID and contacts whose capture actually ended.
addEventListener('pointerdown', e => {
  cancelContact(e.pointerId);
  checkCaptures();
}, true);
addEventListener('pointercancel', e => cancelContact(e.pointerId), true);
addEventListener('lostpointercapture', checkCaptures, true);

// Touch.identifier and pointerId use different numbering. Pair contacts by
// their original target so a missing pointerup cannot leave a thumb held.
function syncTouches(e) {
  const starting = e.type === 'touchstart';
  const active = Array.from(starting ? e.changedTouches : e.touches);
  function ended(element,point) {
    if (!point.touch || (starting && point.identifier !== null)) return false;
    const i = active.findIndex(t => element.contains(t.target) &&
      (point.identifier === null || t.identifier === point.identifier));
    if (i < 0) return !starting;
    point.identifier = active.splice(i,1)[0].identifier;
    return false;
  }
  if (stick.pointer !== null && ended($('stick'),stick)) releaseStick();
  for (const point of swimButtons) {
    if (point.pointer !== null && ended($(point.id),point)) point.pointer = null;
  }
  for (const [id,point] of pointers) if (ended(canvas,point)) cancelContact(id);
}
for (const type of ['touchstart','touchend','touchcancel']) {
  addEventListener(type, syncTouches, {capture:true, passive:true});
}

canvas.oncontextmenu = e => e.preventDefault();
canvas.onpointerdown = e => {
  if (document.pointerLockElement === canvas) return;
  canvas.focus({preventScroll:true});
  const point = {x:e.clientX, y:e.clientY};
  if (!captureContact(canvas,e,point)) return;
  pointers.set(e.pointerId,point);
  clickAt = pointers.size === 1 && e.button === 0 ? [e.clientX,e.clientY] : null;
};
addEventListener('pointermove', e => {
  if (!pointers.has(e.pointerId)) return;
  const before = gesture();
  pointers.set(e.pointerId,{...pointers.get(e.pointerId),x:e.clientX,y:e.clientY});
  if (clickAt && Math.hypot(e.clientX-clickAt[0], e.clientY-clickAt[1]) > 4) clickAt = null;
  const after = gesture();
  const dx = after.x - before.x, dy = after.y - before.y;
  if (player && after.gap) {
    zoom(before.gap/after.gap);
  } else if (player) {
    turnCamera(dx,dy);
  } else if (pointers.size > 1 || e.buttons !== 1 || e.shiftKey || overview()) {
    pan(-dx*width/innerWidth,-dy*height/innerHeight/Math.sin(view.pitch*rad));
    if (after.gap) zoom(before.gap/after.gap);
  } else {
    view.yaw = (view.yaw - dx*.32) % 360;
    view.pitch = clamp(view.pitch + dy*.25, 30, 78);
    dirty = true;
  }
}, true);
addEventListener('pointerup', e => {
  // dblclick is a MouseEvent, even when synthesized from a double tap.
  mouseClick = e.pointerType === 'mouse' && pointers.has(e.pointerId) && !!clickAt;
  if (pointers.has(e.pointerId) && !player && clickAt && anchor) tap(e);
  cancelContact(e.pointerId);
}, true);
canvas.onwheel = e => {
  e.preventDefault();
  zoom(Math.exp(clamp(e.deltaY * (e.deltaMode ? .035 : .0013),-.4,.4)));
};
$('mapView').onclick = () => {
  if (!overview()) {
    previousView = { span:view.span, yaw:view.yaw, pitch:view.pitch };
    Object.assign(view,{ span:320, yaw:0, pitch:89.99 });
  } else Object.assign(view,previousView);
  $('mapView').setAttribute('aria-pressed',String(!overview()));
  dirty = true;
};
$('plus').onclick = () => zoom(.72);
$('minus').onclick = () => zoom(1/.72);
$('reset').onclick = () => player ? respawn() : reset();
$('compass').onclick = () => { view.yaw = 0; dirty = true; };
$('full').hidden = !document.fullscreenEnabled;
$('full').onclick = async () => {
  try {
    if (document.fullscreenElement) await document.exitFullscreen();
    else await document.documentElement.requestFullscreen();
  } catch (e) { notify(e.message); }
};
$('help').onclick = () => {
  $('x').value = Math.floor(view.x/8);
  $('z').value = Math.floor(view.z/8);
  releaseControls();
  $('guide').showModal();
};
$('jump').onsubmit = e => {
  e.preventDefault();
  jump($('x').valueAsNumber,$('z').valueAsNumber);
  $('guide').close();
};
$('close').onclick = () => $('guide').close();
$('load').onclick = () => $('save').click();
$('save').onchange = async () => {
  const file = $('save').files[0];
  if (!file) return;
  $('guide').close();
  try {
    if (file.size > 2*1024*1024) throw new Error('Save exceeds 2 MiB');
    const data = JSON.parse(await file.text());
    if (!data || typeof data !== 'object') throw new Error('Expected a world save');
    openWorld(0, data.changes ?? data);
    const n = current.edits.length, b = current.buildings?.length ?? 0;
    notify('Loaded ' + n + (n === 1 ? ' plot edit' : ' plot edits') +
      (b ? ' and ' + b + (b === 1 ? ' building' : ' buildings') : ''));
  } catch (e) { notify('Cannot load save. ' + e.message); }
  $('save').value = '';
};
function updateInput() {
  const seed = $('seed');
  seed.style.width = Math.max(5,seed.value.length+.4) + 'ch';
  seed.setCustomValidity(+seed.value > 4294967295 ? 'Use a seed between 0 and 4294967295.' : '');
  $('shuffle').title = $('shuffle').ariaLabel = +seed.value === current.seed ? 'Random seed' : 'Apply seed';
}
$('seed').oninput = updateInput;
$('seed').onkeydown = event => {
  if (event.key === 'Enter') {
    event.preventDefault();
    $('seedForm').requestSubmit();
  }
};
$('seedForm').onsubmit = e => {
  e.preventDefault();
  let seed = Number($('seed').value);
  if (seed === current.seed && e.submitter) seed = crypto.getRandomValues(new Uint32Array(1))[0];
  openWorld(seed);
  canvas.focus();
};
addEventListener('keydown', e => {
  if (stopped || e.target.tagName === 'INPUT' || $('guide').open || e.ctrlKey || e.metaKey || e.altKey) return;
  const key = e.key.toLowerCase();
  if (key === 'h' && !e.repeat) $('showStats').click();
  walkKeys(e,key);
  if (['a','d','w','s','arrowleft','arrowup','arrowright','arrowdown'].includes(key)) {
    e.preventDefault();
    keys.add(key);
  }
  if (key === '+' || key === '=') zoom(.85);
  if (key === '-') zoom(1/.85);
});
addEventListener('keyup', e => keys.delete(e.key.toLowerCase()));
addEventListener('blur', releaseControls);
addEventListener('pagehide', releaseControls);
document.addEventListener('visibilitychange', () => {
  if (document.hidden) releaseControls();
  else lighting?.resync();
  lastFrame = undefined;
  metrics = null;
});
$('showStats').onchange = () => {
  $('telemetry').hidden = !$('showStats').checked || !canvas.dataset.backend;
  metrics = null;
};
addEventListener('resize', () => {
  if (renderer && !stopped) {
    try { resize(); } catch (error) { stopRendering(error); }
  }
});

// The world only redraws on demand. Count successful submissions, not idle
// animation callbacks, and keep the CPU timer separate from frame spacing.
let metrics;
function measureFrame(start, now, rendered, submitted) {
  metrics ??= newMetrics(start);
  if (rendered) countFrame(metrics, start, now, submitted);
  const elapsed = now - metrics.start;
  if (elapsed < 1000) return;
  const {frames, peak, cpu, triangles, last} = metrics;
  metrics = newMetrics(now, frames ? last : undefined);
  const fps = frames * 1000 / elapsed;
  const rate = triangles * 1000 / elapsed;
  const label = frames ? (fps < 1 ? '<1' : Math.round(fps)) + ' FPS' : '0 FPS (idle)';
  if (!frames && $('fps').textContent === label) return;
  $('fps').textContent = label;
  $('peak').textContent = 'Peak ' + (peak ? Math.round(peak) : '—') + ' ms';
  $('cpu').textContent = 'CPU ' + (frames ? (cpu/frames).toFixed(1) : '—') + ' ms';
  $('throughput').textContent = (rate >= 1e6 ? (rate/1e6).toFixed(1) + 'M'
    : rate >= 1e3 ? (rate/1e3).toFixed(1) + 'k' : Math.round(rate)) + ' tri/s';
}

function frame(time) {
  if (stopped) return;
  if (document.hidden) return requestAnimationFrame(frame);
  try {
    if (renderer.lost) return stopRendering();
    checkCaptures();
    const start = performance.now();
    if (current) lighting.update(start);
    landscape.upload();
    const rendered = advance(time);
    if (!$('telemetry').hidden || online?.reports) {
      const now = rendered ? performance.now() : start;
      const triangles = rendered ? renderer.triangles : 0;
      if (!$('telemetry').hidden) measureFrame(start, now, rendered, triangles);
      online?.reports?.frame(start, now, rendered, triangles);
    }
    requestAnimationFrame(frame);
  } catch (error) { stopRendering(error); }
}

function advance(time) {
  const elapsed = (time - (lastFrame || time))/1000;
  lastFrame = time;
  const held = (a,b) => Number(keys.has(a) || keys.has(b));
  const right = held('d','arrowright')-held('a','arrowleft');
  const down = held('s','arrowdown')-held('w','arrowup');
  if (player) advancePlayer(elapsed,time,right,down);
  else if (right || down) {
    const speed = view.span * Math.min(.09,elapsed) * .55;
    pan(right*speed,down*speed);
  }
  const previous = player && anchor?.lod === 3 ? anchor : null;
  const cx = windowAxis(view.x,previous?.cx), cz = windowAxis(view.z,previous?.cz);
  if (online?.crowd.draw(cx,cz,time)) dirty = true;
  if (!reducedMotion.matches && renderer.waterVisible && time-lastDraw >= 1000/24) dirty = true;
  return dirty && current && draw(cx,cz);
}

try {
  const payload = JSON.parse($('assets').textContent);
  pack = parseBytes(payload.pack);
  finishes = payload.finishes;
  const world = await WebAssembly.instantiate(parseBytes(payload.wasm));
  api = world.instance.exports;
  landscape = createLandscape(world.module);
  await initRenderer(parseBytes(payload.renderer));
  const multiplayer = document.documentElement.hasAttribute('data-multiplayer');
  lighting = setupLighting(multiplayer);
  if (multiplayer) {
    setupWalking();
    online = connectMultiplayer();
  } else {
    startOffline(payload);
  }
  frame(0);
} catch (e) {
  console.error(e);
  notify('Unable to open the world. ' + e.message, false);
}

function startOffline(payload) {
  const grassland = () => {
    $('guide').close();
    openWorld(0, payload.grassland);
    enterWalk(4,36);
  };
  const swim = () => {
    $('guide').close();
    openWorld(0, payload.reef);
    enterWalk(28,-60);
    // Look southwest across the shallows toward the coral at [-1,-2].
    view.yaw = 145;
    view.pitch = 14;
  };
  $('swim').hidden = false;
  $('swim').onclick = swim;
  $('grassland').hidden = false;
  $('grassland').onclick = grassland;
  if (payload.village) {
    $('village').hidden = false;
    $('village').onclick = () => {
      $('guide').close();
      openWorld(0, payload.village);
    };
  }
  setupWalking(payload.trail,payload.harbor);
  if (window.location.hash === '#swim') return swim();
  if (window.location.hash === '#grassland') return grassland();
  const harbor = window.location.hash === '#village' && payload.harbor;
  const trail = window.location.hash === '#walk' && payload.trail;
  openWorld(201, harbor || trail || (window.location.hash === '#riverbank' ? payload.village : null));
  if (harbor) enterWalk(4,36);
  if (trail) enterWalk(4,4);
}
