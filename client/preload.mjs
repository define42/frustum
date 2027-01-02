// The walking window is 5×5 chunks. Predict one step in each moving axis,
// starting 32 studs before the current window's 16-stud exit margin.
const preloadDistance = 32;
const installBudget = 4;
const inWorld = c => c >= -(2**28) && c < 2**28;

function walkingWindow(x,z) {
  const prior = anchor?.lod === 3 ? anchor : null;
  const cx = windowAxis(x,prior?.cx), cz = windowAxis(z,prior?.cz);
  if (!prior || prior.stale) return [cx,cz];
  if (!preload.advance(x,z,cx,cz)) return [prior.cx,prior.cz];
  // The walker may have stopped while waiting for an incoming strip.
  if (cx !== prior.cx || cz !== prior.cz) dirty = true;
  return [cx,cz];
}

// In a delayed handoff let the marker move within the radar, keeping
// its background pinned to the last complete row of plots.
function radarOffset(plot,center) {
  const local = plot - center*8, margin = walkMargin/8;
  return local - clamp(local,-margin,7+margin);
}

function createPreload(module, source) {
  // Only ready chunks have matching hidden buffers in Rust. Never put a
  // prediction in the live cache used by the minimap or performance counters.
  const ready = new Map(), pending = new Set(), replies = new Map();
  let worker, init, failed = false, generation = 0;
  let lastX, lastZ, dx = 0, dz = 0, waiting, preparedFor, banksPending;

  function clear() {
    generation++;
    ready.clear();
    // In-flight jobs still occupy the worker until their replies arrive.
    // Keep their slots reserved across rapid edits and changes of mode.
    replies.clear();
    renderer.clearStaged();
    lastX = lastZ = waiting = preparedFor = undefined;
    banksPending = false;
    dx = dz = 0;
  }

  function fallback(error) {
    console.warn('Walking prefetch unavailable', error);
    failed = true;
    worker?.terminate();
    pending.clear();
    clear();
    dirty = true;
  }

  function request(wanted) {
    const jobs = [];
    for (const [key,job] of wanted) {
      // Keep at most three results in flight or waiting for the main thread.
      if (pending.size + replies.size >= 3) break;
      if (pending.has(key) || replies.has(key) || ready.has(key)) continue;
      jobs.push(job);
      pending.add(key);
    }
    if (!jobs.length) return;
    if (!worker) {
      worker = worldWorker(source);
      worker.onerror = worker.onmessageerror = fallback;
      worker.onmessage = ({data}) => {
        const key = data.x+','+data.z;
        if (pending.delete(key) && data.generation === generation) replies.set(key,data);
      };
    }
    worker.postMessage({init,generation,jobs});
    init = null;
  }

  function install(job, end) {
    const {x,z,meshes,records,selectors,levels,bytes} = job;
    // A cold design can need a new mesh. Resume between designs when the
    // budget expires. Slot zero is the cube and negative IDs encode stacks.
    const ids = job.ids ??= [0];
    while (ids.length <= meshes.length) {
      const [id,detail,hidden] = meshes[ids.length-1];
      ids.push(geometry({id},detail,hidden));
      if (performance.now() >= end) return false;
    }
    if (!job.chunk) {
      for (let i=0; i<records.length; i+=11) {
        if (records[i] > 0) records[i] = ids[records[i]];
      }
      const chunk = expandChunk(x,z,JSON.parse(decoder.decode(bytes)));
      job.chunk = {...chunk,levels,instances:records.length/11,packed:{records,selectors,starts:job.starts}};
      if (performance.now() >= end) return false;
    }
    trace?.phase('uploadsMs');
    renderer.stageChunk(x,z,records,selectors,levels);
    trace?.phase('chunksMs');
    if (trace) {
      trace.sample.staged++;
      trace.sample.workerMs += job.workerMs;
    }
    ready.set(x+','+z,job.chunk);
    return true;
  }

  function prepare(wanted,mx,mz) {
    const end = performance.now() + installBudget;
    // Finish at most one new chunk per frame, even on coarse browser clocks.
    for (const key of wanted.keys()) {
      const job = replies.get(key);
      if (!job) continue;
      if (install(job,end)) replies.delete(key);
      request(wanted);
      return false;
    }
    request(wanted);
    for (const [key,job] of wanted) {
      if (job.cx === mx && job.cz === mz && !ready.has(key)) return false;
    }
    // Foam and depth depend on the exact neighbours in the next window.
    // Rebuild these one bank at a time, keeping the old sheets visible.
    const target = mx+','+mz;
    if (preparedFor === target) return true;
    preparedFor = undefined;
    banksPending = true;
    for (let i=0; i<4 && performance.now()<end; i++) {
      trace?.phase('uploadsMs');
      const prepared = renderer.prepareWindow(mx,mz);
      trace?.phase('chunksMs');
      if (prepared) {
        preparedFor = target;
        banksPending = false;
        return true;
      }
    }
    return false;
  }

  function advance(x,z,cx,cz) {
    const {cx:ax,cz:az} = anchor;
    const crossing = cx !== ax || cz !== az;
    const u = x-ax*64, v = z-az*64;
    // A teleport or a worker that fell behind must not leave the camera
    // outside the old detailed area. Use the normal synchronous load.
    if (failed || Math.min(u,v) < -maxWalkMargin || Math.max(u,v) >= 64+maxWalkMargin) return true;
    if (lastX !== undefined && lastX !== x) dx = Math.sign(x-lastX);
    if (lastZ !== undefined && lastZ !== z) dz = Math.sign(z-lastZ);
    lastX = x;
    lastZ = z;
    const toward = (p,d) => d > 0 && p >= 64+walkMargin-preloadDistance ? 1 :
      d < 0 && p <= preloadDistance-walkMargin ? -1 : 0;
    const sx = crossing ? cx-ax : inWorld(ax+dx) ? toward(u,dx) : 0;
    const sz = crossing ? cz-az : inWorld(az+dz) ? toward(v,dz) : 0;
    banksPending = false;
    if (!crossing) waiting = undefined;
    if (!sx && !sz) {
      replies.clear();
      return true;
    }
    const wanted = new Map();
    function include(mx,mz) {
      for (let z=mz-2; z<=mz+2; z++) for (let x=mx-2; x<=mx+2; x++) {
        if (!inWorld(x) || !inWorld(z) || Math.max(Math.abs(x-ax),Math.abs(z-az)) <= 2) continue;
        const key = x+','+z;
        if (!wanted.has(key)) wanted.set(key,{x,z,cx:mx,cz:mz});
      }
    }
    include(ax+sx,az+sz);
    // Either axis may cross first. Include the two end caps missing from
    // the diagonal's nine chunks so that either intermediate window is valid.
    if (!crossing && sx && sz) {
      include(ax+sx,az);
      include(ax,az+sz);
    }
    for (const key of replies.keys()) if (!wanted.has(key)) replies.delete(key);
    try {
      if (prepare(wanted,ax+sx,az+sz) || !crossing) return true;
    } catch (error) {
      fallback(error);
      return true;
    }
    // Hold the window, never the player. A stalled worker cannot strand
    // a stationary walker at a boundary indefinitely.
    waiting ??= performance.now();
    return performance.now() - waiting > 1000;
  }

  return {
    reset(seed,content,save,changed) {
      // Keep predictions for unedited chunks, including jobs in flight.
      // A touched prediction invalidates its shared water halo as well.
      if (!changed || [...changed].some(k => ready.has(k) || pending.has(k) || replies.has(k))) clear();
      else if (changed.size) preparedFor = undefined;
      if (changed && !init?.content && save.length) content = null;
      init = {module,seed,content,save,finishes};
    },
    clear,
    advance,
    get installing() { return banksPending || replies.size > 0; },
    retain(cx,cz) {
      preparedFor = waiting = undefined;
      banksPending = false;
      // Match the renderer's single ring for predictions and quick reversals.
      const distance = c => Math.max(Math.abs(c.x-cx),Math.abs(c.z-cz));
      for (const [key,chunk] of ready) if (distance(chunk) > 3) ready.delete(key);
      for (const [key,chunk] of cache) {
        if (distance(chunk) === 3 && chunk.lod === 3 && !chunk.patch) ready.set(key,chunk);
      }
    },
    take(key,cx,cz,eye) {
      const saved = ready.get(key);
      if (!saved) return;
      ready.delete(key);
      // A predicted eye must never seed the camera's detail hysteresis.
      const {x,z,tiles,instances} = saved;
      const chunk = {x,z,tiles,instances,packed:saved.packed};
      updateDetail(chunk,cx,cz,2,3,eye);
      // Waterfalls depend on which banks are inside the actual window.
      const springChanged = chunk.levels.some((level,i) => (level^saved.levels[i]) & springVisible);
      if (!springChanged && renderer.useChunk(x,z,chunk.levels)) return chunk;
      return {x,z,tiles};
    }
  };
}
