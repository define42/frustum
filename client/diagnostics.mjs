// Keep the timing for a submission until the very next animation
// callback (even an idle one). Waiting for the next draw would count deliberate
// pauses as stalls. A late callback belongs to the preceding frame.
const frameStages = [
  ['movementMs','Motion & physics'], ['chunksMs','Chunks'], ['uploadsMs','Uploads'],
  ['landscapeMs','Landscape'], ['shadowsMs','Shadows'], ['renderMs','Render'],
  ['otherMs','Other'],
];

const triangleFields = ['triangles','cameraTriangles','shadowTriangles','diagnosticTriangles','cachedTriangles'];
let countFormat;
function updateTriangleStats(frame) {
  countFormat ??= new Intl.NumberFormat('en-US');
  for (const key of triangleFields) {
    const node = $(key === 'triangles' ? 'submittedTriangles' : key);
    const count = countFormat.format(frame[key]);
    if (node.textContent !== count) node.textContent = count;
  }
}

function createFrameLog(capacity = 120) {
  const ms = value => Math.round(value * 10) / 10;
  const summary = {}, sample = {}, recent = [], peak = {};
  let start, mark, stage, pending, cursor, slow, high, report, worst;

  function resetInterval() {
    slow = high = 0;
    peak.frameMs = 0;
  }
  function clear() {
    pending = false;
    worst = null;
    recent.length = cursor = 0;
    Object.assign(summary, {frames:0, slowUpdates:0, over16:0, over33:0, worstMs:0});
    resetInterval();
  }
  clear();

  function commit(nextStart) {
    if (!pending) return;
    pending = false;
    // A hidden tab or an open dialog interrupts cadence. The completed CPU
    // work is still measurable. Never charge the same delay to two draws.
    sample.intervalMs = nextStart > start ? ms(nextStart-start) : null;
    sample.frameMs = Math.max(sample.cpuMs, sample.intervalMs ?? 0);
    if (sample.submitted) summary.frames++;
    else summary.slowUpdates++;
    sample.frame = summary.frames;
    report?.(sample);
    if (sample.frameMs > peak.frameMs) Object.assign(peak,sample);
    summary.worstMs = Math.max(summary.worstMs,sample.frameMs);
    if (sample.frameMs <= 16.7) return;
    summary.over16++;
    slow++;
    if (sample.frameMs > 33.3) {
      summary.over33++;
      high++;
    }
    // Keep the worst sample even when small overruns fill the ring.
    if (recent[cursor] === worst) recent[cursor] = {};
    const entry = Object.assign(recent[cursor] ??= {}, sample);
    if (!worst || entry.frameMs > worst.frameMs) worst = entry;
    cursor = (cursor+1) % capacity;
  }

  function begin(now, onSample) {
    // The animation timestamp may predate the actual callback by many
    // milliseconds. Use the same monotonic clock as the CPU measurements.
    commit(now);
    // Bind this sample to its original connection, even across a reconnect.
    report = onSample;
    start = mark = now;
    stage = 'otherMs';
    for (const [key] of frameStages) sample[key] = 0;
    sample.staged = sample.reused = sample.loaded = sample.repacked = 0;
    sample.workerMs = 0;
    sample.shifted = false;
  }

  // Account for exclusive main-thread time, including nested upload calls.
  function phase(next, now = performance.now()) {
    sample[stage] += now-mark;
    mark = now;
    const previous = stage;
    stage = next;
    return previous;
  }

  function finish(now, submitted, camera, gpu) {
    phase('otherMs',now);
    sample.cpuMs = ms(now-start);
    if (!submitted && sample.cpuMs <= 16.7) return;
    sample.timeMs = ms(start);
    sample.camera = camera;
    sample.submitted = !!submitted;
    const width = gpu.renderWidth, height = gpu.renderHeight;
    if (sample.resolution?.[0] !== width || sample.resolution?.[1] !== height)
      sample.resolution = [width,height];
    for (const key of triangleFields) sample[key] = submitted ? gpu[key] : 0;
    sample.workerMs = ms(sample.workerMs);
    sample.shadowsMs = submitted ? Math.min(sample.renderMs,gpu.shadowCpuMs) : 0;
    sample.renderMs -= sample.shadowsMs;
    for (const [key] of frameStages) sample[key] = ms(sample[key]);
    pending = true;
    // A heavy update can block input even if it submitted no draw.
    if (!submitted) commit();
  }

  function records() {
    return Array.from({length:recent.length}, (_,i) =>
      recent[(cursor+capacity-1-i)%capacity]);
  }
  return {begin, phase, finish, pause:() => commit(), clear, sample, summary, records,
    peak, resetInterval, get worst(){return worst;}, get slow(){return slow;}, get high(){return high;}};
}

function setupFrameReport() {
  const log = createFrameLog();
  const panel = $('frameReport'), pick = $('pickFrame'), pin = $('showTimings');
  const duration = n => n.toFixed(1)+' ms';
  const bars = frameStages.map(([key,label]) => {
    const row = document.createElement('div');
    const name = document.createElement('span'), value = document.createElement('b');
    const meter = document.createElement('meter');
    name.textContent = label;
    meter.setAttribute('aria-label',label);
    row.append(name,meter,value);
    $('stageBars').append(row);
    return {key,meter,value};
  });

  function select(frame) {
    const interval = frame.intervalMs === null ? '—' : duration(frame.intervalMs);
    $('frameCost').textContent = 'Interval '+interval+' · CPU '+duration(frame.cpuMs);
    $('frameCost').classList.toggle('late',frame.frameMs > 33.3);
    for (const {key,meter,value} of bars) {
      meter.max = frame.cpuMs || 1;
      meter.value = frame[key];
      value.textContent = duration(frame[key]);
    }
    $('frameWork').textContent = frame.resolution.join(' × ')+' · '+(frame.shifted ? 'Window moved · ' : '') +
      frame.staged+' staged · '+frame.reused+' reused · '+frame.loaded+' loaded'+
      (frame.repacked ? ' · '+frame.repacked+' repacked' : '')+
      (frame.staged ? ' · Chunk generation in worker '+duration(frame.workerMs) : '');
    const count = n => n.toLocaleString('en-US');
    $('frameTriangles').textContent = frame.submitted
      ? count(frame.triangles)+' triangles submitted · '+count(frame.cameraTriangles)+' camera · '+
        count(frame.shadowTriangles)+' shadows · '+count(frame.diagnosticTriangles)+' diagnostics · '+
        count(frame.cachedTriangles)+' cached (excluded)'
      : 'No triangles submitted during this update.';
  }

  function refresh() {
    const {frames,slowUpdates,over16,over33,worstMs} = log.summary;
    $('frameContext').textContent = $('graphics').textContent+' · '+frames+' frames'+
      (slowUpdates ? ' · '+slowUpdates+' slow updates' : '');
    $('over16').textContent = over16;
    $('over33').textContent = over33;
    $('over33').classList.toggle('late',over33 > 0);
    $('worstFrame').textContent = worstMs ? duration(worstMs) : '—';
    const {worst} = log;
    $('emptyFrames').hidden = !!worst;
    $('frameDetails').hidden = !worst;
    $('saveFrames').disabled = !worst;
    pick.replaceChildren();
    pick.onchange = null;
    if (!worst) return;
    const recent = log.records().filter(f => f !== worst);
    const choices = [];
    function group(label, samples) {
      if (!samples.length) return;
      const section = document.createElement('optgroup');
      section.label = label;
      for (const f of samples) {
        const text = duration(f.frameMs)+' · '+f.camera+' · '+(f.submitted ? 'Frame '+f.frame : 'Update');
        section.append(new Option(text,String(choices.length)));
        choices.push(f);
      }
      pick.append(section);
    }
    group('Slowest since clearing',[worst]);
    group('Recent over 33.3 ms',recent.filter(f => f.frameMs > 33.3));
    group('Recent 16.8–33.3 ms',recent.filter(f => f.frameMs <= 33.3));
    pick.onchange = () => select(choices[pick.selectedIndex]);
    select(worst);
  }

  function open() {
    releaseControls();
    log.pause();
    refresh();
    panel.showModal();
  }
  $('openFrames').onclick = $('frameStats').onclick = open;
  $('closeFrames').onclick = () => panel.close();
  panel.onclose = () => {
    // Space should jump after closing with the mouse or Escape.
    if (!$('guide').open) canvas.focus({preventScroll:true});
  };
  $('clearFrames').onclick = () => {
    log.clear();
    update();
    refresh();
  };
  $('saveFrames').onclick = () => {
    const data = {
      version:document.querySelector('meta[name="frustum-version"]').content,
      backend:renderer.backend, currentResolution:[renderer.renderWidth,renderer.renderHeight],
      multiplayer:!!online, summary:log.summary, worstFrame:log.worst, slowFrames:log.records(),
    };
    const link = document.createElement('a');
    link.href = URL.createObjectURL(new Blob([JSON.stringify(data,null,2)],{type:'application/json'}));
    link.download = 'frustum-frames.json';
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href),60000);
  };

  function visibility() {
    $('frameTimings').hidden = !pin.checked || $('telemetry').hidden;
    log.resetInterval();
  }
  pin.onchange = () => {
    if (pin.checked && !$('showStats').checked) $('showStats').click();
    visibility();
  };
  function update() {
    const {peak,slow,high} = log;
    const count = slow+' over 16.7 ms';
    if ($('slowCount').textContent !== count) $('slowCount').textContent = count;
    $('slowCount').classList.toggle('late', high > 0);
    if (!$('frameTimings').hidden) {
      $('frameThresholds').textContent = slow+' over 16.7 ms · '+high+' over 33.3 ms'+
        (peak.frameMs ? ' · Slowest '+duration(peak.frameMs) : '');
      $('stageTimes').textContent = peak.frameMs ? frameStages.map(([key,label]) =>
        label+'\u00a0'+duration(peak[key])).join(' · ') : 'Idle';
    }
    log.resetInterval();
  }
  return {log,update,visibility};
}
