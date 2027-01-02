const $ = id => document.getElementById(id);
const canvas = $('scene');
const clamp = (x, low, high) => Math.min(high, Math.max(low, x));
const rad = Math.PI / 180;
const cache = new Map();
const view = { x: 4, z: 4, yaw: 25, pitch: 42, span: 215 };
const home = { ...view };
const overview = () => $('mapView').getAttribute('aria-pressed') === 'true';
const decoder = new TextDecoder();
let api, pack, finishes, renderer, landscape, preload, lighting, anchor, current, chunkEdits, previousView, message;
let frameReport, trace, mapColors, routePlanner;
let width, height, dirty = true, stopped = false;

function parseBytes(encoded) {
  if (typeof Uint8Array.fromBase64 === 'function') return Uint8Array.fromBase64(encoded);
  const raw = atob(encoded);
  const bytes = new Uint8Array(raw.length);
  for (let i=0; i<raw.length; i++) bytes[i] = raw.charCodeAt(i);
  return bytes;
}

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
  if (value?.error) throw new Error(value.error);
  return value;
}

function loadRegion(seed, changes, content = pack) {
  const save = changes ? new TextEncoder().encode(JSON.stringify(changes)) : new Uint8Array();
  const reuse = online && current && changes && worldIdentity(current) === worldIdentity(changes);
  const result = loadSnapshot(api,seed,reuse ? null : content,save,online);
  const next = read(result);
  // Workers must receive the corrected poses when importing an older save.
  const snapshot = !online && changes
    ? new Uint8Array(api.memory.buffer, result, api.output_len()).slice() : save;
  if (current?.contentChecksum !== next.contentChecksum) mapColors = read(api.read_map_colors());
  refreshRegion(next, content, snapshot);
}

function refreshRegion(next, content, save) {
  // Snapshots replace the previous set of overrides. Comparing both sets
  // catches removed plans and the old footprint of a moved building.
  // An edited spring source can reshape the next plot's bed. A support
  // bordering that plot also depends on the new bed height.
  const extents = next.edits.length || next.buildings?.length ? read(api.building_extents()) : undefined;
  const edits = pageEdits(next, 1, extents);
  const delta = miningDelta(current,next,cache);
  let changed;
  if (!current || worldIdentity(current) !== worldIdentity(next)) {
    cache.clear();
    templates.clear();
    anchor = null;
  } else {
    changed = new Set(delta.plots.keys());
    for (const [key,value] of edits) if (chunkEdits.get(key) !== value) changed.add(key);
    for (const key of chunkEdits.keys()) if (!edits.has(key)) changed.add(key);
    for (const [key,chunk] of cache) {
      if (!changed.has(key)) continue;
      const mask = delta.plots.get(key);
      const same = chunkEdits.get(key) === edits.get(key);
      if (same && chunk.tiles && mask) {
        // Merge multiple snapshots before the next draw.
        chunk.patch = (chunk.patch ?? 0n) | mask;
      } else cache.delete(key);
      // A local edit should refill the affected chunks without moving the
      // window when the walker is inside its boundary margin.
      if (anchor) anchor.stale = true;
    }
  }
  chunkEdits = edits;
  current = next;
  routePlanner?.refresh(changed);
  if ($('guide').open) showBuildingDestinations();
  $('generator').textContent = current.generatorVersion;
  $('worldScales').textContent = `Biomes ${current.biomeScale ?? 1}× · Water ${current.waterScale ?? 1}× · Formations ${current.formationScale ?? 1}×`;
  preload?.reset(current.seed, content, save, changed);
  landscape.reset(current.seed, content, save, delta, extents);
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
  if (current.edits.length || current.buildings?.length || current.mined?.length || current.removed?.length) {
    const edits = [...current.edits,...(current.buildings ?? [])];
    for (const {x,z} of current.removed ?? []) edits.push({plot:[Math.floor(x/8),Math.floor(z/8)]});
    for (const {chunk} of current.mined ?? []) edits.push({plot: chunk.map(n => n*8+4)});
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

function radarColor(t) {
  if (t.surfaceId) return 'rgb(' + mapColors.surfaces[t.surfaceId].mapColor.join(',') + ')';
  if (t.feature === 'paving.bridge') return '#f4ddae';
  if (t.water) {
    const base = mapColors.water[t.water] ?? mapColors.biomes[t.biome];
    const rgb = t.basin?.depth <= 3 ? base.map(c => Math.round(c + (255-c)*.22)) : base;
    return 'rgb(' + rgb.join(',') + ')';
  }
  if (t.feature?.startsWith('building.')) return '#d0784d';
  if (t.feature?.startsWith('paving.')) return '#f4ddae';
  const rgb = mapColors.biomes[t.biome].map(c => {
    const x = linear(c) * (.82 + clamp(t.elevation,-54,240)/280);
    return Math.round(255 * (x <= .0031308 ? 12.92*x : 1.055*x**(1/2.4)-.055));
  });
  return 'rgb(' + rgb.join(',') + ')';
}

const meshesByDetail = [new Map(), new Map(), new Map(), new Map()];
function geometry({id, meshId = id}, detail = 0, hidden) {
  // Keep shape, direction and the low 11 bits (size, door design and trim,
  // or figure hair and posture). Body colour and finish come from the instance.
  const meshes = meshesByDetail[detail];
  // Negative local mesh keys cannot collide with unsigned Brick IDs.
  if (meshId < 0n) {
    if (!meshes.has(meshId)) {
      const face = Number(-meshId)-1, axis = face>>1;
      const normal = [0,0,0], data = [];
      normal[axis] = face&1 ? 1 : -1;
      for (const i of (face&1 ? [0,1,3,0,3,2] : [0,3,1,0,2,3])) {
        const point = [0,0,0];
        point[(axis+1)%3] = i&1;
        point[(axis+2)%3] = i>>1;
        data.push(...point,...normal);
      }
      meshes.set(meshId,renderer.mesh(new Float32Array(data)));
    }
    return meshes.get(meshId);
  }
  const designKey = meshId & ((63n << 34n) | (3n << 45n) | 0x7ffn);
  // Keep the 64 rotated mask bits separate from the authored design ID.
  const key = hidden ? designKey + '/' + hidden : designKey;
  if (meshes.has(key)) return meshes.get(key);
  const shape = (meshId >> 34n) & 63n;
  const figure = shape === 42n, door = shape === 11n;
  const readMesh = figure ? api.read_figure_lod : door ? api.read_painted_mesh : api.read_mesh_lod;
  const ptr = hidden ? api.read_masked_mesh(meshId, hidden === 'all' ? -1n : BigInt(hidden))
    : readMesh(meshId, detail === terrainDeck ? 0 : detail);
  const bytes = new Uint8Array(api.memory.buffer, ptr, api.output_len()).slice();
  if (!bytes.length || bytes.length % (figure || door ? 76 : 72) !== 0) throw new Error('Invalid brick mesh');
  const previous = trace?.phase('uploadsMs');
  const vertices = new Float32Array(bytes.buffer);
  const mesh = detail === terrainDeck ? renderer.terrainDeck(vertices) :
    figure ? renderer.staticFigureMesh(vertices) :
    door ? renderer.painted_mesh(vertices) : renderer.mesh(vertices);
  trace?.phase(previous);
  meshes.set(key,mesh);
  return mesh;
}

async function initRenderer(bytes) {
  await wasm_bindgen({ module_or_path: bytes });
  renderer = await wasm_bindgen.Renderer.create(canvas);
  for (const id of Object.values(overlayKeys)) $(id).disabled = false;
  $('showTriangles').disabled = false;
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

// Runtime water is independent of the saved terrain sent to workers.
// Each 2×2 stud sample can have several disjoint vertical spans.
let flowCells = new Map(), flowMasks = new Map(), flowSurfaces = new Map();

// Carry the nearest lake, river or ocean paint across connected surface
// samples. Only label cells already filled by the server, once per update.
// Enclosed pools and falls keep their independent transparent faces.
function refreshFlowSurfaces() {
  const sea = api.sea_level(), next = new Map(), open = new Set(), queue = [];
  const sides = [[-2,0],[2,0],[0,-2],[0,2]];
  const index = (x,z) => ((z&7)>>1)*4 + ((x&7)>>1);
  for (const [key,spans] of flowCells) {
    if (!spans.some(s=>s.top === sea)) continue;
    const {x,z} = spans[0];
    const t = tile(Math.floor(x/8),Math.floor(z/8));
    if (!t || t.column?.top > sea ||
        t.shoreSolids?.some(([i,,hi])=>i === index(x,z) && hi > sea)) continue;
    open.add(key);
    for (const [dx,dz] of sides) {
      const u = x+dx, v = z+dz;
      const source = tile(Math.floor(u/8),Math.floor(v/8));
      if (naturalSea(source,index(u,v))) {
        next.set(key,source);
        queue.push([x,z,source]);
        break;
      }
    }
  }
  for (const [x,z,source] of queue) {
    for (const [dx,dz] of sides) {
      const u = x+dx, v = z+dz, key = u+','+v;
      if (!open.has(key) || next.has(key)) continue;
      next.set(key,source);
      queue.push([u,v,source]);
    }
  }
  // A cut can join or separate pools even where the depth has not changed.
  for (const [key,[{x,z}]] of flowCells) {
    if (next.get(key) === flowSurfaces.get(key)) continue;
    const chunk = cache.get(Math.floor(x/64)+','+Math.floor(z/64));
    const plot = ((z&63)>>3)*8 + ((x&63)>>3);
    if (chunk) chunk.repack = (chunk.repack ?? 0n) | (1n << BigInt(plot));
  }
  flowSurfaces = next;
}

function updateFlow(rows) {
  const cells = new Map(), masks = new Map(), changed = new Map();
  for (const [x,bottom,z,top] of rows) {
    const key = x+','+z;
    if (!cells.has(key)) cells.set(key,[]);
    cells.get(key).push({x,z,bottom,top});
  }
  // An edge cell also controls the visible water face in the next plot.
  function mark(map,{x,z}) {
    const add = (i,j) => {
      const key = Math.floor(i/8)+','+Math.floor(j/8);
      const flag = 1n << BigInt((j&7)*8+(i&7));
      map.set(key,(map.get(key) ?? 0n) | flag);
    };
    const i = Math.floor(x/8), j = Math.floor(z/8);
    add(i,j);
    if ((x&7) === 0) add(i-1,j);
    if ((x&7) === 6) add(i+1,j);
    if ((z&7) === 0) add(i,j-1);
    if ((z&7) === 6) add(i,j+1);
  }
  for (const [key,list] of cells) {
    const old = flowCells.get(key);
    mark(masks,list[0]);
    if (old?.length !== list.length ||
        list.some((s,i)=>s.bottom !== old[i].bottom || s.top !== old[i].top))
      mark(changed,list[0]);
  }
  for (const [key,list] of flowCells) if (!cells.has(key)) mark(changed,list[0]);
  flowCells = cells;
  flowMasks = masks;
  for (const [key,mask] of changed) {
    const chunk = cache.get(key);
    if (!chunk) continue;
    chunk.repack = (chunk.repack ?? 0n) | mask;
    if (anchor) anchor.flowChanged = true;
    dirty = true;
  }
}

// The same half-open two-stud cells as Shore::height_at, including west
// and north of the origin. Normal plots retain their original height.
function poolAt(t,x,y,z) {
  const spans = flowCells.size ? flowCells.get(Math.floor(x/2)*2+','+Math.floor(z/2)*2) : null;
  if (!spans && !t?.column) return;
  const sea = api.sea_level(), height = y*3 + sea;
  // A cut below a lake connects two intervals. Use their total depth for
  // the swimming controls and camera even when the eye passes the old bed.
  const water = spans ? waterSpans(t,(Math.floor(z/2)&3)*4 + (Math.floor(x/2)&3),sea,spans) : t.column.water;
  return water?.find(w => w.bottom <= height && height < w.top);
}

function inWater([x,y,z]) {
  const t = tile(Math.floor(x/8),Math.floor(z/8));
  return !!poolAt(t,x,y,z) || (!t?.column && y < 0 && (!t || bedAt(t,x,z) <= y*3));
}

// Keep the same refraction pass as the connected lake on both sides of
// the waterline. The eye can cross the surface before the near plane does.
function cameraWater(t,x,y,z) {
  const pool = poolAt(t,x,y,z);
  if (y < .2) {
    const u = Math.floor(x/2), v = Math.floor(z/2);
    const natural = (t?.basin || t?.shore) && naturalSea(t,(v&3)*4+(u&3));
    const flooded = flowSurfaces.size && flowSurfaces.has(u*2+','+v*2);
    if ((natural || flooded) && (y >= 0 || pool?.top === api.sea_level())) return [0,0,0];
    if (natural && !pool && y*3 >= bedAt(t,x,z)) return [0,0,0];
  }
  if (pool) return [2,(pool.top-api.sea_level())/3,(pool.bottom-api.sea_level())/3];
  const underground = t?.column && y*3+api.sea_level() < t.column.top;
  return [underground || y < .2 ? 1 : 0,0,0];
}

function bedAt(tile, x, z) {
  if (tile.surfaceId) return (tile.featureY ?? tile.elevation)+1;
  if (!tile.shore) return tile.basin ? -tile.basin.depth : tile.elevation;
  return tile.shore.heights[(Math.floor(x/2)&3) + 4*(Math.floor(z/2)&3)];
}

function sceneChunk(x, z, overview = false) {
  const chunk = expandChunk(x, z, read(api.read_scene_chunk(x, z, overview)));
  chunk.overview = overview;
  return chunk;
}

// Keep the walking window still when the player straddles a boundary.
// This also works across zero, where a short diagonal can cross both axes.
function windowAxis(value, previous) {
  if (previous !== undefined && value >= previous*64-walkMargin &&
      value < (previous+1)*64+walkMargin) return previous;
  return Math.floor(value/64);
}

function stream(cx, cz, radius, lod, eye) {
  const moved = !anchor || anchor.stale || cx !== anchor.cx || cz !== anchor.cz ||
    radius !== anchor.radius || lod !== anchor.lod;
  if (!moved && !anchor.flowChanged && Math.hypot(eye[0]-anchor.x,eye[2]-anchor.z) < 2) return;
  const start = performance.now();
  if (moved) {
    if (trace && anchor) trace.sample.shifted = cx !== anchor.cx || cz !== anchor.cz;
    const walking = lod === 3 && radius === 2;
    if (walking) preload?.retain(cx,cz);
    else if (anchor?.lod === 3) preload?.clear();
    for (const [key, {x,z}] of cache) {
      if (Math.max(Math.abs(x-cx),Math.abs(z-cz)) > radius) cache.delete(key);
    }
    for (let z=cz-radius; z<=cz+radius; z++) {
      for (let x=cx-radius; x<=cx+radius; x++) {
        if (x < -268435456 || z < -268435456 || x > 268435455 || z > 268435455) continue;
        const key = x + ',' + z;
        // Explorer skips support depths. Upgrade such chunks once on entry
        // to Walk, and keep walking chunks reusable in both modes.
        const cached = cache.get(key);
        if (cached && !(walking && cached.overview)) {
          if (cached.patch) {
            const patch = read(api.read_scene_patch(x,z,!!cached.overview,cached.patch));
            expandChunk(x,z,patch);
            let j = 0;
            for (let i=0; i<64; i++) if (cached.patch & (1n << BigInt(i))) {
              const tile = patch[j++];
              cached.bricks += tile.count - cached.tiles[i].count;
              cached.tiles[i] = tile;
            }
            cached.cutShore = cached.tiles.some(t => t.shoreSolids || t.shoreFoundation || t.shoreFloor != null);
            cached.emitters = undefined;
            cached.roadLights = undefined;
            cached.repack = (cached.repack ?? 0n) | cached.patch;
            cached.patch = 0n;
          }
          continue;
        }
        const prepared = walking ? preload?.take(key,cx,cz,eye) : null;
        // A worker knows the saved terrain only. A retained chunk returning
        // from the outer ring can also contain water which has since drained.
        if (prepared?.packed) prepared.repack =
          (prepared.packed.flowMask ?? 0n) | (flowMasks.get(key) ?? 0n);
        if (trace) {
          if (!prepared) trace.sample.loaded++;
          else if (prepared.levels) trace.sample.reused++;
          else trace.sample.repacked++;
        }
        cache.set(key,prepared ?? sceneChunk(x,z,!walking));
      }
    }
    anchor = {cx, cz, radius, lod};
    updateParticles(cx,cz);
    trace?.phase('landscapeMs');
    landscape.move(cx,cz,lod === 3);
    trace?.phase('chunksMs');
  }
  lighting?.roadLights?.(cache,cx,cz,eye);
  anchor.x = eye[0];
  anchor.z = eye[2];
  if ((moved || anchor.flowChanged) && (flowCells.size || flowSurfaces.size)) refreshFlowSurfaces();
  anchor.flowChanged = false;
  let bricks = 0, instances = 0, upload = moved;
  for (const chunk of cache.values()) {
    if (updateDetail(chunk,cx,cz,radius,lod,eye) || chunk.repack) {
      if (chunk.rebuild || chunk.repack) {
        const selectors = lod === 3 ? [] : null;
        const mask = flowMasks.get(chunk.x+','+chunk.z);
        const records = chunkRecords(chunk,selectors,mask && {mask,cells:flowCells,surfaces:flowSurfaces,tile});
        chunk.repack = 0n;
        trace?.phase('uploadsMs');
        renderer.sceneChunk(chunk.x,chunk.z,records,lod === 3,chunk.packed?.selectors ?? new Uint32Array(),chunk.levels);
        trace?.phase('chunksMs');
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
  trace?.phase('uploadsMs');
  renderer.sceneWindow(cx,cz,radius,lod);
  trace?.phase('chunksMs');
  anchor.bricks = bricks;
  anchor.instances = instances;
  if (trace) online?.reports?.scene(performance.now()-start);
  if (moved) $('stats').textContent = bricks.toLocaleString('en-US') + ' bricks · ' + cache.size + ' chunks';
}

function buildingName(id) {
  return id.replaceAll(/[-_]+/g,' ').replace(/\b\w/g,l=>l.toUpperCase());
}

function location(x, z, yaw) {
  const plot = tile(x,z);
  if (!plot) return;
  const vitals = $('vitals');
  const rate = player?.damagePerSecond;
  vitals.hidden = !(player && (player.health < 100 || rate || (plot.surfaceId &&
    mapColors.surfaces[plot.surfaceId].damagePerSecond)));
  if (!vitals.hidden) {
    vitals.className = rate ? 'onFoot panel damaged' : 'onFoot panel';
    $('healthState').textContent = rate ? '−' + rate + ' HP/s' : 'Health';
    $('health').value = player.health;
    $('hp').textContent = player.health + ' HP';
  }
  // Use world studs even when the renderer rebases at a chunk boundary.
  const bed = bedAt(plot,view.x,view.z);
  const y = player ? player.position[1] : (plot.lakeLevel ?? (plot.column ? bed : Math.max(0,bed)))/3;
  const pool = poolAt(plot,view.x,y,view.z);
  const naturalWater = !plot.column && bed < 0;
  const position = [view.x,y,view.z].map(Math.round).join(', ');
  if ($('position').textContent !== position) $('position').textContent = position;
  const lake = plot.lakeLevel != null && (!player || y*3 >= bed);
  const water = lake ? 'lake' : pool ? 'water' : plot.shore?.kind ?? plot.water;
  const name = plot.surfaceId ? [plot.surfaceId.replaceAll(/[-_]/g,' '),plot.formation].filter(Boolean).join(' ')
    : plot.basin?.spring ? 'waterfall' : lake || pool || naturalWater
    ? (water === 'ocean' && bed >= -3 ? 'shallows' : water)
    : (plot.caveEntrance && y*3 < bed ? 'cave' :
      plot.beach || plot.water ? 'beach' : [plot.biome,plot.formation].filter(Boolean).join(' '));
  const site = plot.buildingTemplate ? plot.buildingTemplate
    : plot.feature?.startsWith('building.') ? plot.feature.slice('building.'.length)
    : { 'paving.square':'Market Square', 'paving.road':'High Street','paving.path':'Footpath',
        'paving.bridge':'Bridge','paving.tunnel':'Tunnel','paving.switchback':'Switchback',
        'paving.roundabout':'Roundabout' }[plot.feature];
  $('biome').textContent = site ? buildingName(site) : name[0].toUpperCase()+name.slice(1);
  $('coords').textContent = 'Plot ' + x + ', ' + z;
  const wet = player && (pool || (y < 0 && naturalWater));
  const depth = pool ? pool.top - pool.bottom : -bed;
  const surfaceY = pool ? (pool.top-api.sea_level())/3 : 0;
  const swim = Boolean(wet && depth > 3*api.float_depth());
  const motion = wet ? (y < surfaceY-4.65 ? 'Diving' : swim ? 'Swimming' : 'Wading')
    : player?.grounded ? 'Grounded' : 'Airborne';
  $('height').textContent = player ? y.toFixed(1) + ' studs · ' + motion
    : lake || pool || naturalWater ? 'Depth ' + depth + ' quads' : 'Height ' + bed + ' quads';
  if (swim !== document.body.classList.contains('swimming')) {
    document.body.classList.toggle('swimming',swim);
    $('sprintHint').textContent = swim ? 'Dive' : 'Sprint';
    $('jumpHint').textContent = swim ? 'Rise' : 'Jump';
    $('leap').ariaLabel = swim ? 'Rise' : 'Jump';
    $('dive').hidden = !swim;
    if (!swim) dive.pointer = null;
  }
  updateRadar(x,z,yaw);
}

// Match the walking controls in style.css without forcing layout on each turn.
const compactControls = matchMedia('(any-pointer: coarse), (max-width: 740px)');
compactControls.onchange = () => { dirty = true; };
let radarTerrain;

function updateRadar(x,z,yaw) {
  const turned = anchor.heading !== yaw;
  if (turned) {
    $('compass').firstElementChild.style.transform = 'rotate(' + view.yaw + 'deg)';
    anchor.heading = yaw;
  }
  if (player && compactControls.matches && !routePlanner?.active) {
    anchor.radar = null;
    return;
  }
  // stream() replaces the anchor on a window shift, mode change or local edit.
  // Reuse the canvas across windows but keep its validity with that anchor.
  const radar = $('radar');
  const previous = anchor.radar;
  if (!previous || previous.x !== x || previous.z !== z ||
      radarTerrain.width !== radar.width || radarTerrain.height !== radar.height) {
    anchor.radar = paintRadarTerrain(x,z,radar.width,radar.height);
  } else if (!turned) return;
  const ctx = radar.getContext('2d');
  ctx.drawImage(radarTerrain,0,0);
  ctx.save();
  ctx.translate(anchor.radar.px,anchor.radar.pz);
  ctx.rotate(-yaw);
  ctx.fillStyle = '#fff';
  ctx.strokeStyle = '#1b292f';
  ctx.lineWidth = 3;
  ctx.beginPath();
  ctx.moveTo(0,-18); ctx.lineTo(13,13); ctx.lineTo(0,7); ctx.lineTo(-13,13); ctx.closePath();
  ctx.fill(); ctx.stroke();
  ctx.restore();
}

function paintRadarTerrain(x,z,width,height) {
  radarTerrain ??= document.createElement('canvas');
  if (radarTerrain.width !== width) radarTerrain.width = width;
  if (radarTerrain.height !== height) radarTerrain.height = height;
  const ctx = radarTerrain.getContext('2d');
  ctx.fillStyle = '#283b3d';
  ctx.fillRect(0,0,width,height);
  const margin = player ? walkMargin/8 : 0;
  const scale = Math.min(width,height) / Math.min(37, 16*anchor.radius+1-2*margin);
  const px = width/2 + (player ? radarOffset(x,anchor.cx)*scale : 0);
  const pz = height/2 + (player ? radarOffset(z,anchor.cz)*scale : 0);
  ctx.save();
  ctx.translate(px,pz);
  ctx.scale(scale,scale);
  for (let i=-18; i<=18;i++) for (let j=-18;j<=18;j++) {
    const t = tile(x+i,z+j);
    if (!t) continue;
    if (t.shore && !t.feature?.startsWith('paving.')) {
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
  routePlanner?.draw(ctx,x,z,scale);
  ctx.restore();
  return {x,z,px,pz};
}

const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)');
let lastDraw = 0;
reducedMotion.onchange = () => { dirty = true; };

let queueFullSince, limitQueue = true;
function gpuQueueFull() {
  if (!limitQueue || canvas.dataset.backend !== 'webgpu') return false;
  if (renderer.framesInFlight >= 3) {
    queueFullSince ??= lastFrame;
    if (lastFrame - queueFullSince < 2000) return true;
    // A browser that never delivers completion callbacks must still redraw.
    limitQueue = false;
    console.warn('WebGPU queue stayed full for two seconds. Disabling the frame limit.');
  }
  queueFullSince = undefined;
  return false;
}

function draw(cx,cz) {
  const aspect = innerWidth / innerHeight;
  width = view.span * Math.min(aspect,1);
  height = width / aspect;
  const yaw = view.yaw*rad, pitch = view.pitch*rad;
  // At a shallow angle, high peaks can project into view from outside the flat map.
  // Keep the overview streaming radius local even for worlds with enormous cliffs.
  const reach = player ? 0 : Math.hypot(width/2, height/(2*Math.sin(pitch))+240/3/Math.tan(pitch));
  const radius = player ? 2 : clamp(Math.ceil(reach/64 + .5), 1, 7);
  const lod = player ? 3 : view.span < 93 ? 2 : view.span < 280 ? 1 : 0;
  online?.view(player ? null : [cx,cz], radius);
  if (player) trace?.phase('movementMs');
  const camera = player && followPlayer(cx,cz,aspect);
  // Keep movement and multiplayer camera updates running. Leave dirty set
  // so the next free slot draws the latest state, even if input has stopped.
  if (gpuQueueFull()) {
    if (trace) online?.reports?.queueFull?.();
    return false;
  }
  trace?.phase('chunksMs');
  stream(cx,cz,radius,lod,camera?.eye ?? [view.x-cx*64,0,view.z-cz*64]);
  trace?.phase('otherMs');
  const x = Math.floor(view.x/8), z = Math.floor(view.z/8);
  if (player) {
    const {eye,target,fov,shift,foot} = camera;
    renderer.walk(eye,target,fov,aspect,shift,foot);
    const cameraTile = tile(Math.floor(eye[0]/8)+cx*8,Math.floor(eye[2]/8)+cz*8);
    renderer.waterVolume(...cameraWater(cameraTile,eye[0]+cx*64,eye[1],eye[2]+cz*64));
  } else {
    const focus = tile(x,z);
    renderer.waterVolume(focus.column && focus.elevation < 0 ? 1 : 0,0,0);
    const bed = focus.lakeLevel ?? bedAt(focus,view.x,view.z);
    renderer.explore([view.x - cx*64, (focus.column ? bed : Math.max(0,bed))/3, view.z - cz*64],yaw,pitch,width,height);
  }
  drawAvatars();
  renderer.waterTime(reducedMotion.matches ? 0 : lastFrame/1000);
  trace?.phase('renderMs');
  const timedRender = trace && online?.reports?.render;
  const drawn = timedRender ? timedRender() : renderer.render(!!trace);
  trace?.phase('otherMs');
  if (!drawn) return; // Retry a resized or temporarily unavailable surface.
  if (trace && camera?.settling) online?.reports?.cameraMoving();
  if (!canvas.dataset.backend) {
    canvas.dataset.backend = renderer.backend;
    const backend = canvas.dataset.backend === 'webgpu' ? 'WebGPU' : 'WebGL 2';
    $('backend').textContent = 'wgpu · ' + backend;
    $('graphics').textContent = backend;
    $('telemetry').hidden = !$('showStats').checked;
    frameReport.visibility();
  }
  if (camera) mining?.aim(camera,cx,cz);
  lastDraw = lastFrame;
  location(x,z,yaw);
  dirty = camera?.settling ?? false;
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
  mining?.release(id);
  if (stick.pointer === id) releaseStick();
  for (const point of holdButtons) if (point.pointer === id) point.pointer = null;
  if (pointers.delete(id)) clickAt = null;
}

function checkCaptures() {
  if (stick.pointer !== null && !$('stick').hasPointerCapture(stick.pointer)) releaseStick();
  for (const point of holdButtons) {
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
  for (const point of holdButtons) {
    if (point.pointer !== null && ended($(point.id),point)) point.pointer = null;
  }
  for (const [id,point] of pointers) if (ended(canvas,point)) cancelContact(id);
}
for (const type of ['touchstart','touchend','touchcancel']) {
  addEventListener(type, syncTouches, {capture:true, passive:true});
}

canvas.oncontextmenu = e => e.preventDefault();
canvas.onpointerdown = e => {
  const mine = player && e.pointerType === 'mouse' && e.button === 0;
  if (document.pointerLockElement === canvas) {
    if (mine) mining?.press(e.pointerId);
    return;
  }
  canvas.focus({preventScroll:true});
  const point = {x:e.clientX, y:e.clientY};
  if (!captureContact(canvas,e,point)) return;
  if (mine) mining?.press(e.pointerId);
  pointers.set(e.pointerId,point);
  clickAt = pointers.size === 1 && e.button === 0 ? [e.clientX,e.clientY] : null;
};
addEventListener('pointermove', e => {
  if (!pointers.has(e.pointerId)) return;
  const before = gesture();
  pointers.set(e.pointerId,{...pointers.get(e.pointerId),x:e.clientX,y:e.clientY});
  if (clickAt && Math.hypot(e.clientX-clickAt[0], e.clientY-clickAt[1]) > 4) clickAt = null;
  // An unlocked drag turns the camera. Only a stationary hold digs.
  if (!clickAt || !(e.buttons & 1)) mining?.release(e.pointerId);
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
let displayedDestinations;
function showBuildingDestinations() {
  const destinations = current ? read(api.building_destinations()) : [];
  // Keep the focused button when an unrelated multiplayer edit arrives.
  const key = JSON.stringify(destinations);
  if (key === displayedDestinations) return;
  displayedDestinations = key;
  $('buildingDestinations').replaceChildren(...destinations.map(([template, approach]) => {
    const button = document.createElement('button');
    button.textContent = 'View ' + buildingName(template) + ' · ' + approach.join(', ');
    button.onclick = () => {
      jump(...approach);
      Object.assign(view, {yaw:0, pitch:36, span:165});
      $('mapView').setAttribute('aria-pressed','false');
      $('guide').close();
    };
    return button;
  }));
}

$('help').onclick = () => {
  frameReport?.log.pause();
  $('x').value = Math.floor(view.x/8);
  $('z').value = Math.floor(view.z/8);
  releaseControls();
  showBuildingDestinations();
  routePlanner.show();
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
    const m = current.mined?.length ?? 0;
    notify('Loaded ' + n + (n === 1 ? ' plot edit' : ' plot edits') +
      (b ? ' and ' + b + (b === 1 ? ' building' : ' buildings') : '') +
      (m ? ' and ' + m + (m === 1 ? ' mined section' : ' mined sections') : ''));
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
const overlayKeys = {x:'xray', t:'meshView', f:'wireframe', o:'overdraw'};
addEventListener('keydown', e => {
  if (stopped || e.target.tagName === 'INPUT' || $('guide').open || $('frameReport').open ||
      e.ctrlKey || e.metaKey || e.altKey) return;
  const key = e.key.toLowerCase();
  if (key === 'h' && !e.repeat) $('showStats').click();
  if (!e.repeat && Object.hasOwn(overlayKeys,key)) $(overlayKeys[key]).click();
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
  frameReport?.log.pause();
  frameReport?.log.resetInterval();
  if (!document.hidden) frameReport?.update();
  lastFrame = undefined;
  queueFullSince = undefined;
  metrics = null;
});
$('showStats').onchange = () => {
  $('telemetry').hidden = !$('showStats').checked || !canvas.dataset.backend;
  frameReport?.visibility();
  metrics = null;
};
function updateOverlays() {
  const xray = $('xray').checked, mesh = $('meshView').checked;
  const wireframe = $('wireframe').checked, overdraw = $('overdraw').checked;
  // Enable the new view first. Passing through an all-off state would
  // make the renderer recapture terrain ranges it already has.
  for (const enabled of [true,false]) {
    if (xray === enabled) renderer.setXray(enabled);
    if (mesh === enabled) renderer.setMeshView(enabled);
    if (wireframe === enabled) renderer.setWireframe(enabled);
    if (overdraw === enabled) renderer.setOverdraw(enabled);
  }
  $('xrayLegend').hidden = !xray;
  $('meshLegend').hidden = !mesh;
  $('wireframeLegend').hidden = !wireframe;
  $('overdrawLegend').hidden = !overdraw;
  $('renderLegend').hidden = !xray && !mesh && !wireframe && !overdraw;
  dirty = true;
}
for (const id of Object.values(overlayKeys)) {
  $(id).onchange = () => {
    if ($(id).checked) {
      if (id === 'wireframe' || id === 'overdraw') $('xray').checked = $('meshView').checked = false;
      $('wireframe').checked = id === 'wireframe';
      $('overdraw').checked = id === 'overdraw';
    }
    updateOverlays();
  };
}
$('renderLegend').onclick = () => {
  for (const id of Object.values(overlayKeys)) $(id).checked = false;
  updateOverlays();
  canvas.focus({preventScroll:true});
};
$('showTriangles').onchange = () => {
  $('triangleStats').hidden = !$('showTriangles').checked;
  if ($('showTriangles').checked) updateTriangleStats(renderer);
};
addEventListener('resize', () => {
  if (renderer && !stopped) {
    try { resize(); } catch (error) { stopRendering(error); }
  }
});

// The world only redraws on demand. Count successful submissions, not idle
// animation callbacks, and keep the CPU timer separate from frame spacing.
let metrics;
function beginTelemetry(now) {
  if (!metrics) {
    // A draw made while the HUD was hidden may just have been committed.
    frameReport.log.resetInterval();
    metrics = newMetrics(now);
  }
  const elapsed = now - metrics.start;
  if (elapsed < 1000) return;
  const {frames, peak, cpu, triangles, last} = metrics;
  metrics = newMetrics(now, frames ? last : undefined);
  frameReport.update();
  const fps = frames * 1000 / elapsed;
  const avg = frames ? triangles / frames : 0;
  const label = frames ? (fps < 1 ? '<1' : Math.round(fps)) + ' FPS' : '0 FPS (idle)';
  if (!frames && $('fps').textContent === label) return;
  $('fps').textContent = label;
  $('peak').textContent = 'Peak ' + (peak ? Math.round(peak) : '—') + ' ms';
  $('cpu').textContent = 'CPU ' + (frames ? (cpu/frames).toFixed(1) : '—') + ' ms';
  $('throughput').textContent = (avg >= 1e6 ? (avg/1e6).toFixed(1) + 'M'
    : avg >= 1e3 ? (avg/1e3).toFixed(1) + 'k' : Math.round(avg)) + ' tri/frame';
}

function frame(time) {
  if (stopped) return;
  if (document.hidden) return requestAnimationFrame(frame);
  try {
    const start = performance.now();
    if (renderer.lost) return stopRendering();
    checkCaptures();
    // Both the local log and multiplayer reports are independent of the HUD.
    // Exclude the initial world load and callbacks behind a modal dialog.
    trace = canvas.dataset.backend && !$('guide').open && !$('frameReport').open ? frameReport.log : null;
    const reports = online?.reports, hud = !$('telemetry').hidden;
    // Finish the previous draw before either timer can roll over. Both
    // reports then include its CPU cost, interval and stage timings together.
    trace?.begin(start,reports?.sample);
    reports?.begin(start);
    if (hud) beginTelemetry(start);
    if (current) lighting.update(start);
    // Give local installs priority over distant page uploads this frame.
    if (!preload.installing) {
      trace?.phase('landscapeMs');
      landscape.upload();
      trace?.phase('otherMs');
    }
    const rendered = advance(time);
    if (rendered || !dirty) mining?.step(time);
    const end = performance.now();
    const submitted = !!(trace && rendered);
    if (trace) {
      const camera = player ? (firstPerson ? 'First person' : 'Chase') : overview() ? 'Map' : 'Explorer';
      trace.finish(end,rendered,camera,renderer);
    }
    if (rendered && $('showTriangles').checked) updateTriangleStats(trace?.sample ?? renderer);
    trace = null;
    if (hud && submitted) countFrame(metrics, start, end, frameReport.log.sample.triangles);
    reports?.frame(start, end, submitted, frameReport.log.sample);
    requestAnimationFrame(frame);
  } catch (error) { stopRendering(error); }
}

function advance(time) {
  const elapsed = (time - (lastFrame || time))/1000;
  lastFrame = time;
  const held = (a,b) => Number(keys.has(a) || keys.has(b));
  const right = held('d','arrowright')-held('a','arrowleft');
  const down = held('s','arrowdown')-held('w','arrowup');
  trace?.phase('movementMs');
  if (player) advancePlayer(elapsed,time,right,down);
  else if (right || down) {
    const speed = view.span * Math.min(.09,elapsed) * .55;
    pan(right*speed,down*speed);
  }
  trace?.phase('chunksMs');
  const [cx,cz] = player ? walkingWindow(view.x,view.z) : [windowAxis(view.x),windowAxis(view.z)];
  trace?.phase('otherMs');
  if (online?.crowd.draw(cx,cz,time)) dirty = true;
  if (!reducedMotion.matches && (renderer.waterVisible || renderer.particlesVisible) && time-lastDraw >= 1000/24) dirty = true;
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
  frameReport = setupFrameReport();
  preload = createPreload(world.module, payload.chunkWorker);
  mining = createMining();
  const multiplayer = document.documentElement.hasAttribute('data-multiplayer');
  lighting = setupLighting(multiplayer);
  routePlanner = createRoutePlanner();
  footsteps = setupFootsteps();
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
  let selected;
  for (const tour of payload.tours) {
    const button = document.createElement('button');
    button.textContent = tour.label;
    button.onclick = () => {
      $('guide').close();
      openWorld(0,tour.save);
      enterWalk(...tour.position,tour.firstPerson);
      view.yaw = tour.yaw;
      view.pitch = tour.pitch;
      routePlanner.load(tour.destination);
    };
    $('tours').append(button);
    if (window.location.hash === '#' + tour.id) selected = button.onclick;
  }
  if (payload.village) {
    $('village').hidden = false;
    $('village').onclick = () => {
      $('guide').close();
      openWorld(0, payload.village);
    };
  }
  setupWalking(payload.trail,payload.harbor);
  if (selected) return selected();
  const harbor = window.location.hash === '#village' && payload.harbor;
  const trail = window.location.hash === '#walk' && payload.trail;
  openWorld(201, harbor || trail || (window.location.hash === '#riverbank' ? payload.village : null));
  if (harbor) enterWalk(4,36);
  if (trail) enterWalk(4,4);
}
