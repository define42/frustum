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
  let input, lastSent = -Infinity, retry = 500, connected = false;
  let supportsLook, supportsViewSettings, gaze, sentLook, lastLookAt;
  let interval, reports, seq = 0;
  const sharing = $('shareStats');
  try { sharing.checked = localStorage.getItem('frustum.shareStats') !== 'off'; } catch { /* private browsing */ }
  sharing.onchange = () => {
    try { localStorage.setItem('frustum.shareStats', sharing.checked ? 'on' : 'off'); } catch { /* tab only */ }
    resetReports();
  };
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

  function sendReport(stats) {
    if (!connected || socket.readyState !== WebSocket.OPEN || socket.bufferedAmount > 8192) return;
    seq = (seq + 1) >>> 0;
    const sent = performance.now();
    send({type:'performance',seq,stats});
    return {seq,sent};
  }

  function resetReports() {
    reports = connected && interval && !document.hidden && sharing.checked
      ? createReporter(interval, version, sendReport) : undefined;
  }

  function requestView(chunk,radius) {
    const next = [chunk,radius].join();
    if (!connected || next === lastView) return;
    lastView = next;
    send({type:'view',chunk,radius});
  }

  // Use the rendered eye-to-target direction, including chase camera
  // adjustments under ceilings. Never send a position or the explorer view.
  function look(eye,target,settings) {
    if (!supportsLook || !connected) return;
    const x = eye[0]-target[0], y = eye[1]-target[1], z = eye[2]-target[2];
    const yaw = Math.atan2(x,z), pitch = Math.atan2(y,Math.hypot(x,z));
    if (!supportsViewSettings) settings = undefined;
    if (gaze && Math.abs(yaw-gaze.yaw)<1e-5 && Math.abs(pitch-gaze.pitch)<1e-5
        && JSON.stringify(settings) === JSON.stringify(gaze.settings)) return;
    gaze = {type:'look',yaw,pitch,settings};
  }

  function steer(dx,dz,jump,sprint) {
    if (!connected) return;
    const now = performance.now();
    const sameButtons = input && jump === input.jump && sprint === input.sprint;
    if (sameButtons && ((input.movement[0] === dx && input.movement[1] === dz)
        || (now-lastSent < 25 && (dx || dz)))) return;
    input = {type:'input',movement:[dx,dz],jump,sprint};
    lastSent = now;
    send(input);
  }

  function stop() { steer(0,0,false,false); }
  setInterval(() => {
    if (input && (input.movement[0] || input.movement[1] || input.jump || input.sprint)) send(input);
  },200);

  function move(dx,dz,jump,sprint,now) {
    steer(dx,dz,jump,sprint);
    if (!previous || latest.respawns !== previous.respawns) return latest;
    // Interpolate the camera and local avatar over one snapshot interval.
    const t = clamp((now-received)/50,0,1);
    const mix = (a,b) => a+(b-a)*t;
    return { ...latest, position:latest.position.map((v,i)=>mix(previous.position[i],v)),
      distance:mix(previous.distance,latest.distance) };
  }

  function update(data) {
    if (data.type === 'error') { notify(data.error); return; }
    if (data.type === 'performanceAck') { reports?.acknowledge(data.seq); return; }
    if (data.type === 'welcome') {
      id = data.id;
      token = data.token;
      supportsLook = data.supportsLook === true;
      supportsViewSettings = data.supportsViewSettings === true;
      const ms = data.performanceIntervalMs;
      interval = Number.isInteger(ms) && ms >= 1000 && ms <= 60000 ? ms : 0;
      $('reportSetting').hidden = !interval;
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
    previous = connected && !refresh ? latest : null;
    latest = self;
    received = performance.now();
    revision = data.revision;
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
        reports = undefined;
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
      connected = false;
      reports = undefined;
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
  return { crowd, send, view:requestView, look, move, stop, get self(){ return latest; },
    get revision(){ return revision; }, get reports(){ return reports; } };
}
