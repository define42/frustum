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

function reportWindow(start, last) {
  return {
    ...newMetrics(start, last),
    active:false, callbacks:0, peakCallbackGap:0,
    peakCpu:0, peakTriangles:0, shadowTriangles:0,
    sceneBuilds:0, peakScene:0, snapshots:0, peakGap:0,
  };
}

// A reporter exists only for a connected, visible, opted-in multiplayer page.
// Keep running totals, never a trace of frames, input events or movements.
function createReporter(interval, clientVersion, sendReport) {
  const ms = value => Math.round(value * 10) / 10;
  let m = reportWindow(performance.now());
  const pending = new Map();
  let previous, lastCallback, lastSnapshot, rttMs = null;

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

  function frame(start, now, rendered, triangles) {
    // Measure the browser's animation cadence even when no draw was needed.
    m.callbacks++;
    if (lastCallback !== undefined) m.peakCallbackGap = Math.max(m.peakCallbackGap, start-lastCallback);
    lastCallback = start;
    if (rendered) {
      countFrame(m, start, now, triangles);
      m.peakCpu = Math.max(m.peakCpu, now - start);
      m.peakTriangles = Math.max(m.peakTriangles, triangles);
      m.shadowTriangles += renderer.shadowTriangles;
      // Idle avatar and remote-player animations also submit frames. A change
      // in the local view distinguishes those redraws from walking or turning.
      if (previous && (previous.x !== view.x || previous.z !== view.z ||
          previous.yaw !== view.yaw || previous.pitch !== view.pitch ||
          previous.span !== view.span || previous.y !== player?.position[1])) m.active = true;
      previous ??= {};
      Object.assign(previous, view);
      previous.y = player?.position[1];
    }
    const elapsed = now - m.start;
    if (elapsed < interval) return;
    // Discard suspended windows and skip rather than queue behind gameplay.
    if (elapsed <= 60_000 && anchor && canvas.dataset.backend && innerWidth && innerHeight) {
      if (lastSnapshot !== undefined) m.peakGap = Math.max(m.peakGap, now - lastSnapshot);
      const report = sendReport({
        clientVersion, backend:canvas.dataset.backend,
        camera:player ? (firstPerson ? 'firstPerson' : 'chase') : (overview() ? 'map' : 'explorer'),
        active:m.active, touch:navigator.maxTouchPoints > 0,
        viewport:[innerWidth, innerHeight],
        resolution:[renderer.renderWidth, renderer.renderHeight],
        pixelRatio:Math.round(devicePixelRatio*100)/100, samples:renderer.samples,
        windowMs:Math.round(elapsed), frames:m.frames, fps:ms(m.frames*1000/elapsed),
        callbackHz:ms(m.callbacks*1000/elapsed), peakCallbackGapMs:ms(Math.min(m.peakCallbackGap,60_000)),
        peakMs:ms(m.peak), cpuMs:m.frames ? ms(m.cpu/m.frames) : 0, peakCpuMs:ms(m.peakCpu),
        trianglesPerSecond:Math.round(m.triangles*1000/elapsed),
        peakTriangles:m.peakTriangles, shadowTriangles:m.shadowTriangles,
        sceneBuilds:m.sceneBuilds, peakSceneMs:ms(m.peakScene),
        bricks:anchor.bricks, chunks:cache.size, instances:anchor.instances,
        snapshots:m.snapshots, peakSnapshotGapMs:ms(Math.min(m.peakGap,60_000)), rttMs,
      });
      if (report) {
        // A delayed acknowledgement can arrive after the next report.
        if (pending.size >= 15) pending.delete(pending.keys().next().value);
        pending.set(report.seq, report.sent);
      }
    } else {
      lastCallback = undefined;
      lastSnapshot = undefined;
      pending.clear();
    }
    rttMs = null;
    m = reportWindow(now, elapsed <= 60_000 && m.frames ? m.last : undefined);
  }

  return {snapshot, acknowledge, scene, frame};
}
