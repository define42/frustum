// The offline bundle also works over file://. Only the Rust server marks its
// page as multiplayer, and the socket always uses that page's own origin.
let online;

function connectMultiplayer() {
  const crowd = createCrowd(api);
  const badge = $('online'), status = badge.querySelector('strong'), count = badge.querySelector('span');
  const version = document.querySelector('meta[name="frustum-version"]').content;
  // History state survives reloads in this tab, including when a proxy
  // temporarily returns the old HTML. Attempt each newer build only once.
  const pending = history.state?.frustumUpdate;
  if (pending && version >= pending) {
    history.replaceState({ ...history.state, frustumUpdate: null }, '');
  }
  const key = 'frustum.player';
  let token, socket, id, revision, latest, previous, received, lastView, lastRegion;
  let regionPack = pack;
  let prediction = false, fresh = false, inputSeq = 0;
  const encoder = new TextEncoder();
  let input, lastSent = -Infinity, retry = 500, connected = false;
  let supportsMining, supportsLook, gaze, sentLook, lastLookAt;
  let interval, performanceDetails, performanceGpu, reports, seq = 0;
  document.addEventListener('visibilitychange', resetReports);
  try { token = sessionStorage.getItem(key); } catch { /* ephemeral guest */ }
  $('walkHelp').textContent = 'Press M to explore freely. Press M again to return to your player. Moving the camera leaves your player in place.';
  $('plotTitle').textContent = 'Move the explorer camera to a plot';
  $('help').title = $('help').ariaLabel = 'Controls and server details';
  document.title = 'Multiplayer · Frustum';
  notify('Joining the world…', false);

  function send(message) {
    if (!connected || socket.readyState !== WebSocket.OPEN) return;
    socket.send(JSON.stringify(message));
  }

  // Only request mining in the live walking region. The server owns the
  // player position, reach, cooldown, and committed terrain revision.
  let miningInterval, onMined, minedRevision;
  function finishMine(ok) {
    const done = onMined;
    onMined = minedRevision = undefined;
    done?.(ok);
  }
  function mine(x,y,z,done = ()=>{},brick,point) {
    if (onMined || !supportsMining || !prediction || !player || !connected || socket.readyState !== WebSocket.OPEN) return false;
    if (![x,y,z].every(Number.isSafeInteger) || y < 0 || y >= 65535) return false;
    onMined = done;
    send(brick ? {type:'mineBrick',brick,point} : {type:'mine',x,y,z});
    return true;
  }

  function sendReport(stats) {
    if (!connected || socket.readyState !== WebSocket.OPEN || socket.bufferedAmount > 8192) return;
    seq = (seq + 1) >>> 0;
    const report = {type:'performance',seq,stats};
    let wire = JSON.stringify(report);
    // Keep the summary and the worst samples within the socket's byte limit.
    while (encoder.encode(wire).length > 4096) {
      if (!stats.diagnostics?.slowFrames.pop()) return;
      wire = JSON.stringify(report);
    }
    const sent = performance.now();
    socket.send(wire);
    return {seq,sent};
  }

  function resetReports() {
    reports?.stop?.();
    reports = connected && interval && !document.hidden
      ? createReporter(interval, version, sendReport, performanceDetails, performanceGpu) : undefined;
  }

  function requestView(chunk,radius) {
    const next = [chunk,radius].join();
    if (!connected || next === lastView) return;
    lastView = next;
    send({type:'view',chunk,radius});
  }

  // Use the rendered eye-to-target direction, including chase camera
  // adjustments under ceilings. Never send a position or the explorer view.
  function look(eye,target) {
    if (!supportsLook || !connected) return;
    const x = eye[0]-target[0], y = eye[1]-target[1], z = eye[2]-target[2];
    const yaw = Math.atan2(x,z), pitch = Math.atan2(y,Math.hypot(x,z));
    if (gaze && Math.abs(yaw-gaze.yaw)<1e-5 && Math.abs(pitch-gaze.pitch)<1e-5) return;
    gaze = {type:'look',yaw,pitch};
  }

  function steer(dx,dz,jump,sprint) {
    if (!connected) return;
    const now = performance.now();
    const sameButtons = input && jump === input.jump && sprint === input.sprint;
    if (sameButtons) {
      const [x,z] = input.movement;
      if (x === dx && z === dz) return;
      // Coalesce turns only. Starting and stopping must reach the next tick.
      if ((x || z) && (dx || dz) && now-lastSent < 25) return;
    }
    input = {type:'input',movement:[dx,dz],jump,sprint};
    if (prediction) input.seq = ++inputSeq;
    lastSent = now;
    send(input);
  }

  function stop() { steer(0,0,false,false); }
  setInterval(() => {
    if (!input || !(input.movement[0] || input.movement[1] || input.jump || input.sprint)) return;
    // Give a long hold a fresh timing reference after a slow browser frame.
    if (prediction) input.seq = ++inputSeq;
    send(input);
  },200);

  function move(dx,dz,jump,sprint,now,ticks) {
    if (!connected) return latest;
    steer(dx,dz,jump,sprint);
    if (prediction) {
      // Replay exactly the command that went on the wire, including any
      // coalesced joystick events. Positions never leave the browser here.
      // A fresh snapshot already accounts for elapsed time before a reconnect.
      if (fresh) ticks = Math.min(ticks,1);
      fresh = false;
      return read(api.predict_player(input.seq,...input.movement,input.jump,input.sprint,ticks));
    }
    // A previous server version can still run the viewer after a rollback.
    if (!previous || latest.respawns !== previous.respawns) return latest;
    // Interpolate the camera and local avatar over one snapshot interval.
    const t = clamp((now-received)/50,0,1);
    const mix = (a,b) => a+(b-a)*t;
    return { ...latest, position:latest.position.map((v,i)=>mix(previous.position[i],v)),
      soleLift:mix(previous.soleLift,latest.soleLift),
      distance:mix(previous.distance,latest.distance) };
  }

  function update(data) {
    if (data.type === 'error') { finishMine(false); notify(data.error); return; }
    // The following authoritative snapshot supplies the terrain and revision.
    if (data.type === 'mineAck') { minedRevision = data.revision; return; }
    if (data.type === 'performanceAck') { reports?.acknowledge(data.seq); return; }
    if (data.type === 'welcome') {
      lighting.resync();
      id = data.id;
      token = data.token;
      supportsLook = data.supportsLook === true;
      supportsMining = data.miningReach > 0;
      miningInterval = (data.miningCooldownTicks || 15)*1000/60;
      const ms = data.performanceIntervalMs;
      interval = Number.isInteger(ms) && ms >= 1000 && ms <= 60000 ? ms : 0;
      // Older servers strictly reject fields outside the original schema.
      performanceDetails = data.performanceDetails === true;
      performanceGpu = performanceDetails && data.performanceGpu === true;
      $('reportSetting').hidden = !interval;
      $('reportDetails').hidden = !interval || !performanceDetails;
      $('reportGpu').hidden = !interval || !performanceGpu;
      $('frameSharing').hidden = !interval;
      $('frameSharing').textContent = performanceDetails
        ? 'Multiplayer shares stage averages and up to three slow samples per report with server admins.'
        : 'Multiplayer shares performance summaries with server admins.';
      if (performanceGpu) $('frameSharing').textContent += ' This includes GPU timings and queue delays when available.';
      try { sessionStorage.setItem(key,token); } catch { /* ephemeral guest */ }
      const next = data.clientVersion;
      if (/^\d{13}-[0-9a-f]{16}$/.test(next) && next > version && (!pending || next > pending)) {
        history.replaceState({ ...history.state, frustumUpdate: next }, '');
        socket.onmessage = socket.onclose = null;
        socket.close();
        notify('Loading the updated game…', false);
        window.location.reload();
      }
      return;
    }
    const self = data.players.find(p => p.id === id);
    if (!self) throw new Error('Missing local player');
    // A rollback server may only supply the physical feet.
    if (self.soleLift == null) {
      for (const state of data.players) state.soleLift = 0;
      if (data.prediction?.controller) data.prediction.controller.startLift = 0;
    }
    // A full snapshot supplies a new pack or explicitly selects the embedded
    // one. Ordinary region updates keep using the last selection.
    const refresh = data.contentPack !== undefined;
    if (data.changes) {
      const region = JSON.stringify(data.changes);
      if (refresh || region !== lastRegion) {
        if (refresh) regionPack = data.contentPack === null ? pack : parseBytes(data.contentPack);
        loadRegion(data.changes.seed,data.changes,regionPack);
        lastRegion = region;
      }
    }
    // Flow is a separate, replaceable region snapshot. It can advance
    // without an edit, or be resent after init_region rebuilt the world.
    // Apply it before replaying local movement against server collision.
    if (data.flow !== undefined) {
      const bytes = encoder.encode(JSON.stringify(data.flow));
      const ptr = api.reserve_input(bytes.length);
      if (!ptr) throw Error('Water region is too large');
      new Uint8Array(api.memory.buffer,ptr,bytes.length).set(bytes);
      read(api.set_flow());
      updateFlow(data.flow);
    }
    if (refresh) {
      // Do not interpolate a respawn from positions in the previous world.
      crowd.clear();
      paused = null;
      if (avatar) {
        const previousAvatar = avatar;
        avatar = createAvatar(api);
        previousAvatar.free();
      }
    }
    // Explorer snapshots omit prediction until we have the walking region
    // again, including any buildings near the player.
    if (data.prediction) {
      const reset = !prediction || !connected || refresh || !player || document.hidden ||
        $('guide').open || $('frameReport').open ||
        performance.now() - received > 400 || self.respawns !== latest?.respawns;
      fresh ||= reset;
      if (!prediction || refresh || self.respawns !== latest?.respawns) input = null;
      const bytes = encoder.encode(JSON.stringify({state:self,...data.prediction}));
      const ptr = api.reserve_input(bytes.length);
      new Uint8Array(api.memory.buffer,ptr,bytes.length).set(bytes);
      read(api.reconcile_player(reset, revision !== data.revision));
    }
    prediction = Boolean(data.prediction);
    previous = connected && !refresh ? latest : null;
    latest = self;
    if (previous && !player && previous.soleLift !== latest.soleLift) dirty = true;
    received = performance.now();
    revision = data.revision;
    if (refresh) finishMine(false);
    else if (revision >= minedRevision) finishMine(true);
    crowd.sync(data.players,id);
    if (!connected || refresh) {
      connected = true;
      resetReports();
      retry = 500;
      lastView = null;
      gaze = sentLook = undefined;
      lastLookAt = -Infinity;
      dirty = true;
      badge.classList.add('connected');
      status.textContent = 'Player ' + id;
      $('status').hidden = true;
      if (!avatar || player) enterWalk(undefined,undefined,firstPerson);
      else {
        avatar.setPlayerId(id);
        if (refresh) {
          releaseControls();
          [view.x,,view.z] = self.position;
        }
      }
    }
    // Send at most ten changed directions per second, including the final
    // turn even if the viewer stops drawing or skips a network update.
    if (gaze !== sentLook && received-lastLookAt >= 100 && socket.bufferedAmount <= 8192) {
      send(gaze);
      sentLook = gaze;
      lastLookAt = received;
    }
    reports?.snapshot();
    const total = data.online + ' online';
    if (count.textContent !== total) count.textContent = total;
    const details = total + ' · Seed ' + current.seed + ' · Revision ' + revision + ' · Client ' + version;
    if (badge.title !== details) badge.title = $('session').textContent = details;
  }

  function connect() {
    const url = new URL('/ws',window.location.href);
    url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
    socket = new WebSocket(url);
    // After an update the old socket may still own the checkpoint briefly.
    socket.onopen = () => socket.send(JSON.stringify({type:'join',token,reconnect:Boolean(id || (token && pending))}));
    socket.onmessage = event => {
      try { update(JSON.parse(event.data)); }
      catch (e) {
        connected = false;
        resetReports();
        releaseControls();
        socket.onclose = null;
        socket.close();
        crowd.clear();
        badge.classList.remove('connected');
        status.textContent = 'Disconnected';
        count.textContent = '';
        notify('Unable to load the shared world. ' + e.message, false);
      }
    };
    socket.onclose = () => {
      finishMine(false);
      connected = false;
      resetReports();
      input = null;
      releaseControls();
      crowd.clear();
      badge.classList.remove('connected');
      status.textContent = 'Reconnecting';
      count.textContent = '';
      setTimeout(connect,retry);
      retry = Math.min(8000,retry*2);
    };
  }
  connect();
  return { crowd, send, mine, view:requestView, look, move, stop, get self(){ return latest; },
    get miningInterval(){ return miningInterval; }, get revision(){ return revision; }, get reports(){ return reports; } };
}
