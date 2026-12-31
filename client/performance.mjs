// The viewer redraws on demand. Share the counting rules between the local
// one-second HUD and the slower multiplayer reports, but keep separate windows.
function newMetrics(start, last) {
  return {start, last, frames:0, peak:0, cpu:0, triangles:0};
}

function countFrame(m, start, now, triangles) {
  m.frames++;
  m.cpu += now - start;
  m.triangles += triangles;
  if (m.last !== undefined) m.peak = Math.max(m.peak, now - m.last);
  m.last = now;
}

const reportStages = ['movementMs','chunksMs','uploadsMs','landscapeMs','shadowsMs','renderMs','otherMs'];

// GPU work can finish in a later report window. Report only completed samples.
function gpuDuration(ms) {
  return Math.min(60_000, Math.max(0, Math.round(ms*100)/100));
}

function gpuSample(samples, total, peak) {
  // Keep the average within the peak even at a rounding boundary.
  return {samples, meanMs:gpuDuration(Math.min(total/samples,peak)), peakMs:gpuDuration(peak)};
}

function webGpuReport() {
  renderer.setGpuReporting(true);
  let skipped = 0, blocked = 0, fullAt;
  return {
    queueFull(now) { skipped++; fullAt = now; },
    begin(now) {
      // Include cheap skipped updates that never enter the slow-frame log.
      if (fullAt === undefined) return;
      blocked += now-fullAt;
      fullAt = undefined;
    },
    take(windowMs) {
      // Each triple is a count, sum and peak. The first is queue latency,
      // including scheduling delay until the completion callback runs.
      const data = renderer.takeGpuMetrics();
      const [completions, total, peak] = data;
      const queue = {skipped, blockedMs:Math.min(windowMs,gpuDuration(blocked)), completions,
        meanMs:completions ? gpuDuration(Math.min(total/completions,peak)) : 0, peakMs:gpuDuration(peak)};
      skipped = blocked = 0;
      const stats = {queue, timer:renderer.gpuTimestamps ? 'timestamp-query' : 'unavailable'};
      if (stats.timer === 'timestamp-query') {
        let i = 3;
        for (const stage of ['frame','shadow','opaque','composition']) {
          if (data[i]) stats[stage] = gpuSample(data[i],data[i+1],data[i+2]);
          i += 3;
        }
      }
      return stats;
    },
    stop() { renderer.setGpuReporting(false); },
  };
}

// WebGL has no queue completion callback. Sample the full render and never
// read a result until the browser has it.
function webGlReport() {
  const interval = 241; // Match WebGPU and avoid multiples of the 125 ms solar tick.
  let gl, ext, query, pending = false, submitted = false, next = 0;
  let samples = 0, sum = 0, peak = 0;
  function stop() {
    if (query) {
      try { gl.deleteQuery(query); } catch { /* context lost */ }
    }
    query = null;
    samples = sum = peak = 0;
  }
  try {
    gl = canvas.getContext('webgl2');
    ext = gl?.getExtension('EXT_disjoint_timer_query_webgl2');
    if (ext) query = gl.createQuery();
  } catch { stop(); }

  function begin(now) {
    if (!pending || !query || now < next) return;
    try {
      const ready = gl.getQueryParameter(query,gl.QUERY_RESULT_AVAILABLE);
      if (ready === false) { next = now + interval; return; }
      if (!ready) return stop();
      pending = false;
      // A disjoint event invalidates measurements since the previous check.
      if (gl.getParameter(ext.GPU_DISJOINT_EXT) || !submitted) return;
      const ns = gl.getQueryParameter(query,gl.QUERY_RESULT);
      if (!Number.isFinite(ns) || ns < 0 || ns > 60_000e6) return;
      samples++;
      sum += ns / 1e6;
      peak = Math.max(peak, ns / 1e6);
    } catch { stop(); }
  }

  function render(now) {
    if (!query || pending || now < next) return renderer.render(true);
    next = now + interval;
    try {
      // A profiler may already have a query active on this context.
      if (!gl.getQuery(ext.TIME_ELAPSED_EXT,gl.CURRENT_QUERY)) {
        gl.beginQuery(ext.TIME_ELAPSED_EXT,query);
        pending = true;
      }
    } catch { stop(); }
    if (!pending) return renderer.render(true);
    submitted = false;
    try {
      submitted = renderer.render(true);
      return submitted;
    } finally {
      try { gl.endQuery(ext.TIME_ELAPSED_EXT); } catch { stop(); }
    }
  }

  function take() {
    const stats = {timer:query ? 'disjoint-timer-query' : 'unavailable'};
    if (samples) stats.frame = gpuSample(samples,sum,peak);
    samples = sum = peak = 0;
    return stats;
  }
  return {begin,render,take,stop};
}

function reportWindow(start, last, details) {
  return {
    ...newMetrics(start, last),
    active:false, callbacks:0, peakCallbackGap:0,
    peakCpu:0, peakTriangles:0, shadowTriangles:0,
    diagnosticFrames:0, diagnosticTriangles:0, cachedTriangles:0,
    sceneBuilds:0, peakScene:0, snapshots:0, peakGap:0,
    diagnostics:details ? {
      frames:0, slowUpdates:0, over16:0, over33:0, worstMs:0,
      meanMs:Object.fromEntries(reportStages.map(key => [key,0])), slowFrames:[],
    } : null,
  };
}

// Old servers reject unknown fields. Only collect details when negotiated.
function createReporter(interval, clientVersion, sendReport, details = false, gpuEnabled = false) {
  const tenths = value => Math.min(600_000, Math.max(0, Math.round(value * 10)));
  const ms = value => tenths(value) / 10;
  const cameraMode = () => player ? (firstPerson ? 'firstPerson' : 'chase') : (overview() ? 'map' : 'explorer');
  let m = reportWindow(performance.now(), undefined, details);
  const pending = new Map();
  const gpu = details && gpuEnabled
    ? (renderer.backend === 'webgpu' ? webGpuReport() : webGlReport()) : null;
  let previous, lastCallback, lastSnapshot, rttMs = null;

  // Give each report its own numbering independent of the local history.
  function sample(f) {
    const d = m.diagnostics;
    if (!d) return;
    const frameMs = ms(f.frameMs);
    if (f.submitted) d.frames++;
    else if (frameMs > 16.7) d.slowUpdates++;
    else return;
    // Sum integer tenths until the report is ready to avoid rounding drift.
    for (const key of reportStages) d.meanMs[key] += tenths(f[key]);
    d.worstMs = Math.max(d.worstMs,frameMs);
    if (frameMs <= 16.7) return;
    d.over16++;
    if (frameMs > 33.3) d.over33++;
    const slow = d.slowFrames;
    if (slow.length === 3 && frameMs <= slow[2].frameMs) return;
    // The local recorder reuses its scratch sample. Copy only wire fields.
    const record = {
      frame:d.frames, camera:f.camera === 'First person' ? 'firstPerson' : f.camera.toLowerCase(),
      resolution:[f.resolution[0],f.resolution[1]], submitted:f.submitted,
      intervalMs:f.intervalMs === null ? null : ms(f.intervalMs), frameMs, cpuMs:ms(f.cpuMs),
      workerMs:ms(f.workerMs), cameraTriangles:f.cameraTriangles, shadowTriangles:f.shadowTriangles,
      diagnosticTriangles:f.diagnosticTriangles, cachedTriangles:f.cachedTriangles,
      staged:f.staged, reused:f.reused, loaded:f.loaded, repacked:f.repacked, shifted:f.shifted,
    };
    for (const key of reportStages) record[key] = ms(f[key]);
    slow.push(record);
    slow.sort((a,b) => b.frameMs-a.frameMs);
    if (slow.length > 3) slow.pop();
  }

  function snapshot() {
    const now = performance.now();
    if (lastSnapshot !== undefined) m.peakGap = Math.max(m.peakGap, now - lastSnapshot);
    lastSnapshot = now;
    m.snapshots++;
  }

  function acknowledge(seq) {
    if (!pending.has(seq)) return;
    const elapsed = performance.now() - pending.get(seq);
    pending.delete(seq);
    if (elapsed <= 60_000) rttMs = ms(elapsed);
  }

  function scene(elapsed) {
    m.sceneBuilds++;
    m.peakScene = Math.max(m.peakScene, elapsed);
  }

  // After clearing an obstacle the chase camera can continue to move while
  // its requested zoom and the player's position both stay fixed.
  function cameraMoving() {
    m.active = true;
  }

  function frame(start, now, rendered, counts) {
    m.callbacks++;
    if (rendered) {
      // Separate each frame before taking a peak. The largest overlay draw
      // and the largest gameplay draw may occur on different frames.
      const gameplay = counts.cameraTriangles + counts.shadowTriangles;
      countFrame(m, start, now, gameplay);
      m.peakCpu = Math.max(m.peakCpu, now - start);
      m.peakTriangles = Math.max(m.peakTriangles, gameplay);
      m.shadowTriangles += counts.shadowTriangles;
      m.cachedTriangles += counts.cachedTriangles;
      m.diagnosticTriangles += counts.diagnosticTriangles;
      if (counts.diagnosticTriangles) m.diagnosticFrames++;
      // Only changes to the current camera count. Use the same tolerance
      // as advancePlayer for small vertical changes as a swimmer settles.
      const camera = cameraMode();
      const y = player?.position[1] ?? 0;
      const zoom = player ? (firstPerson ? lens : armLength) : view.span;
      if (previous && (previous.x !== view.x || previous.z !== view.z ||
          previous.yaw !== view.yaw || previous.pitch !== view.pitch ||
          previous.camera !== camera || previous.zoom !== zoom ||
          Math.abs(previous.y-y) >= 1e-6)) m.active = true;
      previous ??= {};
      Object.assign(previous, view);
      previous.y = y;
      previous.camera = camera;
      previous.zoom = zoom;
    }
  }

  // The recorder has just committed the previous callback's sample. Account
  // for its interval before closing this window and starting any new work.
  function begin(now) {
    gpu?.begin(now);
    if (lastCallback !== undefined) m.peakCallbackGap = Math.max(m.peakCallbackGap, now-lastCallback);
    lastCallback = now;
    const elapsed = now - m.start;
    if (elapsed < interval) return;
    const gpuStats = gpu?.take(Math.round(elapsed));
    // Discard suspended windows and skip rather than queue behind gameplay.
    if (elapsed <= 60_000 && anchor && canvas.dataset.backend && innerWidth && innerHeight) {
      if (lastSnapshot !== undefined) m.peakGap = Math.max(m.peakGap, now - lastSnapshot);
      const stats = {
        clientVersion, backend:canvas.dataset.backend,
        camera:m.frames ? previous.camera : cameraMode(),
        active:m.active, touch:navigator.maxTouchPoints > 0,
        viewport:[innerWidth, innerHeight],
        resolution:[renderer.renderWidth, renderer.renderHeight],
        pixelRatio:Math.round(devicePixelRatio*100)/100, samples:renderer.samples,
        windowMs:Math.round(elapsed), frames:m.frames, fps:ms(m.frames*1000/elapsed),
        callbackHz:ms(m.callbacks*1000/elapsed), peakCallbackGapMs:ms(m.peakCallbackGap),
        peakMs:ms(m.peak), cpuMs:m.frames ? ms(m.cpu/m.frames) : 0, peakCpuMs:ms(m.peakCpu),
        trianglesPerSecond:Math.round(m.triangles*1000/elapsed),
        peakTriangles:m.peakTriangles, shadowTriangles:m.shadowTriangles,
        sceneBuilds:m.sceneBuilds, peakSceneMs:ms(m.peakScene),
        bricks:anchor.bricks, chunks:cache.size, instances:anchor.instances,
        snapshots:m.snapshots, peakSnapshotGapMs:ms(m.peakGap), rttMs,
      };
      if (m.diagnostics) {
        stats.cameraTriangles = m.triangles - m.shadowTriangles;
        stats.cachedTriangles = m.cachedTriangles;
        stats.diagnosticTriangles = m.diagnosticTriangles;
        stats.diagnosticFrames = m.diagnosticFrames;
        const d = m.diagnostics, count = d.frames + d.slowUpdates;
        for (const key of reportStages) d.meanMs[key] = count ? Math.round(d.meanMs[key]/count)/10 : 0;
        stats.diagnostics = d;
      }
      if (gpuStats) stats.gpu = gpuStats;
      const report = sendReport(stats);
      if (report) {
        // A delayed acknowledgement can arrive after the next report.
        if (pending.size >= 15) pending.delete(pending.keys().next().value);
        pending.set(report.seq, report.sent);
      }
    } else {
      lastSnapshot = undefined;
      previous = undefined;
      pending.clear();
    }
    rttMs = null;
    m = reportWindow(now, elapsed <= 60_000 && m.frames ? m.last : undefined, details);
  }

  return {snapshot, acknowledge, scene, cameraMoving, begin, frame, sample,
    queueFull:gpu?.queueFull && (() => gpu.queueFull(lastCallback)),
    render:gpu?.render && (() => gpu.render(lastCallback)),
    stop:gpu?.stop};
}
