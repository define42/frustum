// The offline HTML has no worker URL or network dependency. Share the
// compiled world module, but give the landscape its own Wasm memory/cache.
function workerWorld({module, seed, content, save}) {
  const world = new WebAssembly.Instance(module).exports;
  const ptr = world.reserve_input(content.length + save.length);
  if (!ptr) throw Error('World content is too large');
  const input = new Uint8Array(world.memory.buffer, ptr, content.length + save.length);
  input.set(content);
  input.set(save, content.length);
  const result = world.init_region(seed, content.length);
  const json = new Uint8Array(world.memory.buffer, result, world.output_len());
  const {error} = JSON.parse(new TextDecoder().decode(json));
  if (error) throw Error(error);
  return world;
}

function worldWorker(script) {
  const source = new Blob([workerWorld.toString(), '\n', script], {type:'text/javascript'});
  const url = URL.createObjectURL(source);
  try {
    return new Worker(url);
  } finally {
    URL.revokeObjectURL(url);
  }
}

function landscapeWorker() {
  let world;
  self.onmessage = ({data: {init, generation, sky, pages}}) => {
    if (init) world = workerWorld(init);
    const copy = ptr => new Uint8Array(world.memory.buffer, ptr, world.output_len()).slice();
    if (sky) {
      const bytes = copy(world.read_landscape(sky.cx, sky.cz));
      self.postMessage({generation, sky, bytes}, [bytes.buffer]);
    } else {
      const buffers = [];
      for (const page of pages) {
        const bytes = copy(world.read_meshed_brick_page(page.cx, page.cz));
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

// Buildings span three plots, scenery four. Any edit can also suppress a
// generated site extending three plots in the opposite direction.
function pageEdits(changes, width, border = 0) {
  border = Math.max(border, 3);
  const edits = new Map();
  const floor = p => Math.floor(p/(8*width))*width;
  // A packed shore course can span plots anywhere in its owning chunk.
  const removed = (changes.removed ?? []).map(brick =>
    ({...brick,chunk:[Math.floor(brick.x/64),Math.floor(brick.z/64)]}));
  for (const item of [...changes.edits, ...(changes.buildings ?? []), ...(changes.mined ?? []), ...removed]) {
    const [x,z] = item.chunk ? item.chunk.map(n => n*8) : item.plot;
    const extent = item.chunk ? 7 : item.plan ? 2 : item.template ? 3 : 0;
    for (let v=floor(z-border); v<=floor(z+extent+border); v+=width) {
      for (let u=floor(x-border); u<=floor(x+extent+border); u+=width) {
        const key = u+','+v;
        if (!edits.has(key)) edits.set(key,[]);
        edits.get(key).push(item);
      }
    }
  }
  for (const [key,items] of edits) edits.set(key,JSON.stringify(items));
  return edits;
}

function createLandscape(module) {
  const width = api.page_chunks(), reach = api.local_reach(), drift = api.landscape_drift();
  const resident = new Map(), missing = new Map();
  let worker, init, shown, center, edits, identity, reply;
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

  // One bounded request at a time. Recompute priorities after a move so a
  // jump never queues an entire abandoned window ahead of the current view.
  function request() {
    if (!center || busy || failed) return;
    // Keep the previous mesh visible while rebuilding edited silhouettes,
    // even if the player is standing still outside the edited brick range.
    const sky = !shown || shown.generation !== generation || offset(shown) > drift/2 ? center : null;
    if (!sky && !missing.size) {
      if (![...resident.values()].some(p => p.error)) canvas.dataset.brickReach = reach;
      dirty = true;
      return;
    }
    try {
      if (!worker) start();
      const pages = sky ? null : [...missing.values()].slice(0,6);
      worker.postMessage({init, generation, sky, pages});
      init = null;
      busy = true;
    } catch (e) { fallback(e); }
  }

  function install({key, cx, cz, bytes, error}) {
    if (!missing.delete(key)) return;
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
      renderer.meshedBrickPage(cx, cz, records, designs, bytes.subarray(start+records.byteLength));
    }
    resident.set(key, {key, cx, cz, error});
  }

  return {
    reset(seed, content, save) {
      ++generation;
      const next = [seed, current.generatorVersion, current.contentChecksum, current.skipMinasTirith,
        current.biomeScale, current.waterScale, current.formationScale].join(',');
      const updated = pageEdits(current, width);
      if (identity !== next) clear();
      else {
        for (const page of resident.values()) {
          if (edits.get(page.key) !== updated.get(page.key)) evict(page);
        }
      }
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
      for (const page of pages) if (!resident.has(page.key)) missing.set(page.key, page);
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
              shown = {...reply.sky, generation};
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
