function worldIdentity(changes) {
  return [changes.seed, changes.generatorVersion, changes.contentChecksum,
    changes.biomeScale, changes.waterScale, changes.formationScale,
    JSON.stringify(changes.roads)].join(',');
}

// For updates to the same world, send only the region. Decoding the pack
// again for every edit is particularly expensive for large buildings.
function loadSnapshot(world, seed, content, save, region) {
  const size = content?.length ?? 0;
  const ptr = world.reserve_input(size + save.length);
  if (!ptr) throw Error('World content is too large');
  const input = new Uint8Array(world.memory.buffer, ptr, size + save.length);
  if (content) input.set(content);
  input.set(save, size);
  if (!content) return world.replace_region();
  return region ? world.init_region(seed, size) : world.init_world(seed, size);
}

// The offline HTML has no worker URL or network dependency. Share the
// compiled world module, but give the landscape its own Wasm memory/cache.
function workerWorld({module, seed, content, save}, previous) {
  const world = previous ?? new WebAssembly.Instance(module).exports;
  const result = loadSnapshot(world, seed, content, save, true);
  const json = new Uint8Array(world.memory.buffer, result, world.output_len());
  const {error} = JSON.parse(new TextDecoder().decode(json));
  if (error) throw Error(error);
  return world;
}

function worldWorker(script) {
  const source = new Blob([loadSnapshot.toString(), '\n', workerWorld.toString(), '\n', script], {type:'text/javascript'});
  const url = URL.createObjectURL(source);
  try {
    return new Worker(url);
  } finally {
    URL.revokeObjectURL(url);
  }
}

function landscapeWorker() {
  let world;
  self.onmessage = ({data: {init, generation, sky, skyVersion, pages}}) => {
    if (init) world = workerWorld(init,world);
    const copy = ptr => new Uint8Array(world.memory.buffer, ptr, world.output_len()).slice();
    if (sky) {
      const bytes = copy(world.read_landscape(sky.cx, sky.cz));
      self.postMessage({generation, sky, skyVersion, bytes}, [bytes.buffer]);
    } else {
      const buffers = [];
      for (const page of pages) {
        const bytes = copy(page.cell == null ? world.read_meshed_brick_page(page.cx, page.cz)
          : world.read_meshed_brick_cell(page.cx, page.cz, page.cell));
        const header = new DataView(bytes.buffer);
        const count = offset => bytes.length >= 16 ? header.getUint32(offset, true) : 0;
        const records = count(8), faces = count(12);
        if (!(records || faces) || 16 + count(0)*8 + records*44 + faces*16 !== bytes.length) {
          page.error = new TextDecoder().decode(bytes);
          continue;
        }
        page.bytes = bytes;
        buffers.push(bytes.buffer);
      }
      self.postMessage({generation, pages}, buffers);
    }
  };
}

const walkMargin = 16;
// If the next strip is late, the current window can follow the walker
// another 16 studs while it finishes. Cover the chase arm at that limit.
const maxWalkMargin = walkMargin + 16;

// A page remains resident until its bounding rectangle leaves the camera's
// range. Include every eye position in the buffered window plus the chase arm.
function walkingPages(cx, cz, width, reach) {
  const limit = reach + 32 + Math.SQRT2*maxWalkMargin;
  const radius = Math.ceil(limit/64);
  const start = c => Math.floor((c-radius)/width)*width;
  const gap = (p,c) => Math.max(p-c-1,c-p-width,0);
  const pages = [];
  for (let z=start(cz); z<=cz+radius; z+=width) {
    for (let x=start(cx); x<=cx+radius; x+=width) {
      if (x < -(2**28) || z < -(2**28) || x >= 2**28 || z >= 2**28) continue;
      const distance = Math.hypot(gap(x,cx),gap(z,cz))*64;
      if (distance <= limit) pages.push({key:x+','+z, cx:x, cz:z, distance});
    }
  }
  return pages.sort((a,b) => a.distance - b.distance);
}

// Edits can suppress scenery (up to four plots) and generated buildings.
// Refresh an entire surveyed site only when the edit intersects it.
function pageEdits(changes, width, {sizes = [], margin = 3, surveyed = []} = {}) {
  const border = Math.max(margin, 3);
  const edits = new Map();
  const floor = p => Math.floor(p/(8*width))*width;
  function record(item, [w,d]) {
    const [x,z] = item.plot;
    let left=x, top=z, right=x+w, bottom=z+d;
    for (const [[u,v],[sx,sz]] of surveyed) {
      if (x >= u+sx || z >= v+sz || x+w <= u || z+d <= v) continue;
      left=Math.min(left,u); top=Math.min(top,v);
      right=Math.max(right,u+sx); bottom=Math.max(bottom,v+sz);
    }
    for (let v=floor(top-border); v<=floor(bottom-1+border); v+=width) {
      for (let u=floor(left-border); u<=floor(right-1+border); u+=width) {
        const key = u+','+v;
        if (!edits.has(key)) edits.set(key,[]);
        edits.get(key).push(item);
      }
    }
  }
  for (const edit of changes.edits) record(edit,edit.template ? [4,4] : [1,1]);
  changes.buildings?.forEach((building,i) => record(building,sizes[i] ?? [3,3]));
  for (const [key,items] of edits) edits.set(key,JSON.stringify(items));
  return edits;
}

// Save masks contain 27 consecutive 64-bit words, X fastest. Only
// changed bits can expose a neighbour. Compare both ways for restores.
function miningDelta(before, after, local) {
  const plots = new Map(), terrain = new Set();
  function mark(x,z) {
    const cx = Math.floor(x/8), cz = Math.floor(z/8);
    const key = cx+','+cz;
    const bit = BigInt((x-cx*8) + 8*(z-cz*8));
    plots.set(key,(plots.get(key) ?? 0n) | (1n << bit));
  }
  const removed = new Map();
  for (const b of before?.removed ?? []) removed.set(JSON.stringify(b),b);
  function piece(b) {
    const x = Math.floor(b.x/8), z = Math.floor(b.z/8);
    mark(x,z);
    if (!local?.size || !b.brickId) return;
    const cx = Math.floor(x/8), cz = Math.floor(z/8);
    const tile = (i,j) => {
      const u = Math.floor(i/8), v = Math.floor(j/8);
      return local.get(u+','+v)?.tiles?.[(j-v*8)*8+i-u*8];
    };
    const owner = tile(x,z);
    if (owner && !owner.shore) return;
    // A course spans at most 8×8 studs and never leaves its chunk.
    // Include each touched profile, its facing walls and possible owners
    // of the supporting pieces below (up to six studs back on each axis).
    const [w,,d] = design(b.brickId).size;
    const right = b.x+w, back = b.z+d;
    for (let j=z; j*8<back; j++) for (let i=x; i*8<right; i++) {
      mark(i,j);
      // Neighbouring packed shores already draw the whole physical brick.
      // Only a terrain wall needs its newly exposed faces recalculated.
      if (!tile(i-1,j)?.shore) mark(i-1,j);
      if (!tile(i+1,j)?.shore) mark(i+1,j);
      if (!tile(i,j-1)?.shore) mark(i,j-1);
      if (!tile(i,j+1)?.shore) mark(i,j+1);
    }
    for (let j=Math.max(cz*8,Math.floor((b.z-6)/8)); j*8<back; j++)
      for (let i=Math.max(cx*8,Math.floor((b.x-6)/8)); i*8<right; i++)
        mark(i,j);
  }
  for (const b of after.removed ?? []) if (!removed.delete(JSON.stringify(b))) piece(b);
  for (const b of removed.values()) piece(b);
  const prior = new Map();
  const id = s => s.chunk+':'+s.section;
  for (const s of before?.mined ?? []) prior.set(id(s),s);
  function compare({chunk:[cx,cz],mask}, old) {
    if (mask === old) return;
    let bits = 0n;
    for (let i=0; i<mask.length; i+=16) {
      const word = mask.slice(i,i+16), prev = old?.slice(i,i+16);
      if (word !== prev) bits |= BigInt('0x'+word) ^ (prev ? BigInt('0x'+prev) : 0n);
    }
    if (bits) terrain.add(cx+','+cz);
    for (let i=0; bits; i++,bits >>= 1n) if (bits & 1n) {
      const x = cx*8+i%8, z = cz*8+Math.floor(i/8);
      mark(x,z); mark(x-1,z); mark(x+1,z); mark(x,z-1); mark(x,z+1);
    }
  }
  for (const s of after.mined ?? []) {
    compare(s,prior.get(id(s))?.mask);
    prior.delete(id(s));
  }
  for (const s of prior.values()) compare(s);
  return {plots, terrain};
}

function createLandscape(module) {
  const width = api.page_chunks(), reach = api.local_reach(), drift = api.landscape_drift();
  const resident = new Map(), missing = new Map();
  // Keep old buffers live until each replacement is ready. Mining can
  // supersede one cell without invalidating unrelated worker responses.
  const terrain = new Set(), invalid = new Map();
  let worker, init, shown, center, edits, identity, reply, previous;
  let skyVersion = 0, lastWasSky = false;
  let generation = 0, busy = false, failed = false;

  function clearSky() {
    if (shown) renderer.landscape(new Uint8Array());
    shown = null;
    delete canvas.dataset.landscape;
  }

  function evict(page) {
    if (!page.error) renderer.brickPage(page.cx, page.cz, new Float32Array(), new Uint32Array());
    resident.delete(page.key);
  }

  function clear() {
    clearSky();
    terrain.clear();
    for (const page of resident.values()) evict(page);
    missing.clear();
    delete canvas.dataset.brickReach;
  }

  function fallback(error) {
    // A browser that disallows blob workers can still play the close scene.
    console.warn('Distant landscape unavailable', error);
    failed = true;
    worker?.terminate();
    clear();
    dirty = true;
  }

  function start() {
    worker = worldWorker('(' + landscapeWorker.toString() + ')()');
    worker.onerror = fallback;
    worker.onmessage = ({data}) => { reply = data; };
  }

  const offset = sky => Math.max(Math.abs(sky.cx-center.cx), Math.abs(sky.cz-center.cz));

  const covered = (x,z) => Math.max(Math.abs(x-center.cx),Math.abs(z-center.cz)) <= 2;
  const hidden = ({cx,cz},cell) => covered(cx+cell%width,cz+Math.floor(cell/width));
  const incomplete = page => page.error || page.replace ||
    [...page.dirty].some(cell => !hidden(page,cell));

  // One bounded request at a time. Recompute priorities after a move so a
  // jump never queues an entire abandoned window ahead of the current view.
  function request() {
    if (!center || busy || failed) return;
    // Keep the previous mesh visible while rebuilding edited silhouettes,
    // even if the player is standing still outside the edited brick range.
    // Alternate when both queues stay busy. Repeated remote cuts must
    // not starve visible chunk replacements behind skyline generation.
    const refresh = !shown || shown.version !== skyVersion || offset(shown) > drift/2;
    const sky = refresh && (!shown || !lastWasSky || !missing.size) ? center : null;
    if (!sky && !missing.size) {
      if ([...resident.values()].some(incomplete)) delete canvas.dataset.brickReach;
      else canvas.dataset.brickReach = reach;
      dirty = true;
      return;
    }
    try {
      if (!worker) start();
      const pages = sky ? null : [...missing.values()].slice(0,6);
      lastWasSky = !!sky;
      invalid.clear();
      worker.postMessage({init, generation, sky, skyVersion, pages});
      init = null;
      busy = true;
    } catch (e) { fallback(e); }
  }

  function install(page) {
    const {key, cx, cz, cell, bytes, error} = page;
    const job = cell == null ? key : key+'/'+cell;
    const changed = invalid.get(key);
    // A close edit during a page load cannot affect the visible part of
    // the page. Install it and carry those hidden cells forward for repair.
    if (changed && (cell == null ? [...changed].some(i => !hidden(page,i)) : changed.has(cell))) return;
    if (!missing.delete(job)) return;
    const old = resident.get(key);
    if (error) {
      // A dense custom template may exceed the page budget. Keep its
      // lower-detail background and continue loading surrounding pages.
      console.warn('Cannot load brick page', key, error);
    } else {
      const header = new DataView(bytes.buffer);
      const ids = new BigUint64Array(bytes.buffer, 16, header.getUint32(0,true));
      const designs = Uint32Array.from(ids, id => geometry({id},2));
      const start = 16 + ids.byteLength;
      const records = new Float32Array(bytes.buffer, start, 11*header.getUint32(8,true));
      renderer.meshedBrickPage(cx, cz, records, designs, bytes.subarray(start+records.byteLength), cell);
    }
    if (cell != null) {
      if (!error) old.dirty.delete(cell);
    } else if (error && old && !old.error) {
      old.replace = true;
    } else {
      resident.set(key, {key, cx, cz, error, dirty:changed ?? new Set()});
    }
    dirty = true;
  }

  return {
    reset(seed, content, save, delta = miningDelta(previous,current), extents) {
      const next = worldIdentity(current);
      const updated = pageEdits(current, width, extents);
      const structural = identity !== next || edits.size !== updated.size ||
        [...updated].some(([key,value]) => edits.get(key) !== value);
      if (structural) {
        ++generation;
        ++skyVersion;
        terrain.clear();
      }
      if (identity !== next) clear();
      else {
        for (const page of resident.values()) {
          if (edits.get(page.key) !== updated.get(page.key)) page.replace = true;
        }
        for (const key of delta.terrain) terrain.add(key);
        for (const chunk of delta.plots.keys()) {
          const [x,z] = chunk.split(',').map(Number);
          const cx = Math.floor(x/width)*width, cz = Math.floor(z/width)*width;
          const key = cx+','+cz, cell = x-cx + width*(z-cz);
          const page = resident.get(key);
          if (page?.error) page.replace = true;
          page?.dirty.add(cell);
          if (busy) {
            if (!invalid.has(key)) invalid.set(key,new Set());
            invalid.get(key).add(cell);
          }
        }
      }
      previous = {removed:current.removed, mined:current.mined};
      // If the worker has yet to receive a changed pack, keep it attached
      // even when a newer edit replaces the queued snapshot.
      if (identity === next && !init?.content && save.length) content = null;
      identity = next;
      edits = updated;
      init = {module, seed, content, save};
    },
    move(cx, cz, walking) {
      center = walking ? {cx, cz} : null;
      renderer.brickCenter(cx, cz);
      if (!walking || failed) return clear();
      if (shown && offset(shown) > drift) clearSky();
      if (shown) renderer.landscapeOffset(shown.cx-cx, shown.cz-cz);
      const pages = walkingPages(cx, cz, width, reach);
      const keep = new Set(pages.map(page => page.key));
      for (const page of resident.values()) if (!keep.has(page.key)) evict(page);
      missing.clear();
      // The skyline samples mined elevation but never individual parts.
      // Coalesce local elevation changes until they leave the near window.
      for (const key of terrain) {
        if (!covered(...key.split(',').map(Number))) {
          ++skyVersion;
          terrain.clear();
          break;
        }
      }
      for (const page of pages) {
        const old = resident.get(page.key);
        if (!old || old.replace) missing.set(page.key, page);
        else for (const cell of old.dirty) {
          if (!hidden(page,cell))
            missing.set(page.key+'/'+cell, {...page,cell});
        }
      }
      if (missing.size) delete canvas.dataset.brickReach;
      request();
    },
    upload() {
      if (!reply || failed) return;
      try {
        if (center && reply.generation === generation) {
          if (reply.sky) {
            if (offset(reply.sky) <= drift) {
              renderer.landscape(reply.bytes);
              shown = {...reply.sky, version:reply.skyVersion};
              renderer.landscapeOffset(shown.cx-center.cx, shown.cz-center.cz);
              canvas.dataset.landscape = api.landscape_reach();
              dirty = true;
            }
          } else {
            // Spend at most a small slice of this frame installing pages.
            // Idle cameras redraw on completion. Moving cameras see each batch.
            const end = performance.now() + 3;
            do { install(reply.pages.shift()); }
            while (reply.pages.length && performance.now() < end);
            if (reply.pages.length) return;
          }
        }
        reply = null;
        busy = false;
        request();
      } catch (e) { fallback(e); }
    }
  };
}
