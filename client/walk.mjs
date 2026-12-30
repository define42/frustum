// The same Rust controller runs in the native MCP server. Only input, camera
// and animation are local to the viewer.
let player, avatar, spawnXZ, orbit, jumpPending, accumulator, lastPose;
let firstPerson = false, paused, armLength = 19, lens = 1;
const stick = { x: 0, z: 0, pointer: null };

function releaseControls() {
  keys.clear();
  pointers.clear();
  clickAt = null;
  online?.stop();
  jumpPending = false;
  releaseStick();
}

function walkingUI(active) {
  releaseControls();
  document.body.classList.toggle('walking',active);
  $('walk').setAttribute('aria-pressed',String(active));
  $('walk').querySelector('span').textContent = active ? 'Explore' : 'Walk';
  $('reset').title = $('reset').ariaLabel = active ? 'Respawn (R)' : 'Return to origin';
  $('mapView').disabled = active;
  avatar.visible = active && !firstPerson;
  $('door').hidden = true;
  const label = active ? (firstPerson ? 'First person' : 'Chase') : 'Explorer';
  $('cameraMode').querySelector('span').textContent = label;
  $('cameraMode').ariaLabel = label + ' view. Switch camera (V)';
  canvas.focus();
  dirty = true;
}

function leaveWalk() {
  if (!player) return;
  paused = { player, yaw:view.yaw, pitch:view.pitch, firstPerson };
  player = null;
  Object.assign(view,orbit);
  walkingUI(false);
}

function enterWalk(x, z, first = false) {
  try {
    // Keep an upstairs or airborne player when just switching views.
    const resume = paused && x === undefined && view.x === paused.player.position[0] && view.z === paused.player.position[2];
    if (online && !online.self) return;
    const start = online ? online.self : resume ? paused.player : read(api.spawn_player(x ?? view.x, z ?? view.z));
    if (!avatar) avatar = createAvatar(api);
    avatar.setPlayerId(online?.self?.id);
    if (overview()) $('mapView').click();
    if (!player) orbit = { span:view.span, yaw:view.yaw, pitch:view.pitch };
    player = start;
    if (!resume) {
      spawnXZ = [start.position[0],start.position[2]];
      armLength = 19;
      lens = 1;
    }
    accumulator = lastPose = 0;
    firstPerson = first;
    const pitch = resume && paused.firstPerson === first ? paused.pitch : (first ? 0 : 8);
    Object.assign(view, { x:start.position[0], z:start.position[2], yaw:resume ? paused.yaw : 0, pitch });
    paused = null;
    walkingUI(true);
  } catch (e) { notify(e.message); }
}

function cycleCamera() {
  if (!player) enterWalk();
  else if (firstPerson) leaveWalk();
  else {
    firstPerson = true;
    view.pitch = 0;
    walkingUI(true);
  }
}

function turnCamera(dx,dy) {
  // Scale a drag to the viewport so the same swipe works on phones and tablets.
  const degrees = 180 / Math.max(350, canvas.clientWidth * .65);
  view.yaw = (view.yaw - dx*degrees) % 360;
  const pitch = view.pitch + dy*degrees;
  view.pitch = firstPerson ? clamp(pitch,-84,84) : clamp(pitch,-35,72);
  dirty = true;
}

function respawn() {
  if (!online) return enterWalk(...spawnXZ, firstPerson);
  releaseControls();
  online.send({type:'respawn'});
}

function useDoor() {
  if (!player || $('door').hidden) return;
  if (online) {
    online.send({ type:'door', revision:online.revision });
    canvas.focus();
    return;
  }
  try {
    const building = read(api.toggle_door());
    current.buildings = read(api.saved_buildings());
    landscape.reset(current.seed, pack, new TextEncoder().encode(JSON.stringify(current)));
    // Refresh all visible chunks the building occupies, including any
    // adjoining chunk on the other side of a door.
    for (const [key,chunk] of cache) {
      if (chunk.tiles.some(t => t.feature === 'building.' + building.id)) cache.delete(key);
    }
    anchor = null;
    dirty = true;
  } catch (e) { notify(e.message); }
  canvas.focus();
}

function walkKeys(e, key) {
  if (key === 'v' && !e.repeat) cycleCamera();
  if (key === 'm') {
    if (!e.repeat) player ? leaveWalk() : enterWalk();
  } else if (player) {
    if (key === 'escape') leaveWalk();
    if (key === 'r' && !e.repeat) respawn();
    if (key === 'e' && !e.repeat) useDoor();
    if (key === 'shift') keys.add(key);
    if (key === ' ' && e.target.tagName !== 'BUTTON') {
      e.preventDefault();
      if (!e.repeat) jumpPending = true;
      keys.add(key);
    }
  }
}

function releaseStick() {
  stick.pointer = null;
  stick.x = stick.z = 0;
  $('stick').firstElementChild.style.transform = '';
}

function setupWalking(trail,harbor) {
  $('cameraMode').onclick = cycleCamera;
  $('door').onclick = useDoor;
  if (harbor) {
    $('harbor').hidden = false;
    $('harbor').onclick = () => {
      $('guide').close();
      openWorld(0,harbor);
      enterWalk(4,36);
    };
  }
  $('walk').onclick = () => player ? leaveWalk() : enterWalk();
  if (trail) {
    $('trail').hidden = false;
    $('trail').onclick = () => {
      $('guide').close();
      openWorld(0,trail);
      enterWalk(4,4);
    };
  }
  const pad = $('stick');
  const move = e => {
    if (stick.pointer !== e.pointerId) return;
    const rect = pad.getBoundingClientRect();
    const x = e.clientX - rect.x - rect.width/2;
    const z = e.clientY - rect.y - rect.height/2;
    const length = Math.hypot(x,z);
    const scale = length < 4 ? 0 : 1/Math.max(33,length);
    stick.x = x*scale;
    stick.z = z*scale;
    pad.firstElementChild.style.transform = 'translate(' + 33*stick.x + 'px,' + 33*stick.z + 'px)';
  };
  pad.onpointerdown = e => {
    if (stick.pointer !== null || !captureContact(pad,e,stick)) return;
    stick.pointer = e.pointerId;
    move(e);
  };
  addEventListener('pointermove', move, true);
  // A second finger can jump while the first is steering. Browsers only
  // synthesize clicks for the primary pointer. Keep keyboard activation too.
  $('leap').onpointerdown = () => { jumpPending = true; };
  $('leap').onclick = e => { if (!e.detail) jumpPending = true; };
}

function advancePlayer(elapsed, time, right, down) {
  if ($('guide').open || document.hidden) return;
  accumulator += elapsed;
  const dt = api.tick_duration(), ticks = Math.floor(accumulator/dt);
  if (!ticks) return;
  accumulator -= ticks*dt;
  const u = right+stick.x, v = down+stick.z;
  const magnitude = Math.max(1,Math.hypot(u,v));
  // Both walking views use the current camera axes, including during a drag.
  const basis = view.yaw*rad;
  const c = Math.cos(basis)/magnitude, s = Math.sin(basis)/magnitude;
  const dx = clamp(c*u+s*v,-1,1), dz = clamp(c*v-s*u,-1,1);
  const sprint = keys.has('shift') || Math.hypot(stick.x,stick.z) > .9;
  const jump = jumpPending || keys.has(' ');
  const next = online ? online.move(dx,dz,jump,sprint,time) : read(api.step_player(dx,dz,jump,sprint,ticks));
  jumpPending = false;
  if (player.respawns !== next.respawns) {
    notify('Back on dry land');
    dirty = true;
  }
  const moving = next.distance !== player.distance;
  // Let the legs return to rest before slowing idle redraws.
  dirty ||= moving || !player.grounded || !next.grounded ||
    (!firstPerson && (avatar.settling || time-lastPose >= 200));
  player = next;
  view.x = next.position[0];
  view.z = next.position[2];
  if (dirty) {
    lastPose = time;
    avatar.yaw = Math.PI + basis;
    avatar.update(player.distance,player.grounded,player.velocity,moving,time);
  }
}

function followPlayer(cx,cz,aspect) {
  const args = [firstPerson,view.yaw*rad,view.pitch*rad,armLength];
  const {frame,door} = read(online ? api.camera_at(...player.position,...args) : api.camera_frame(...args));
  online?.look(frame.eye,frame.target);
  $('door').hidden = door === null;
  if (door !== null) $('door').querySelector('span').textContent = door ? 'Close door' : 'Open door';
  const local = ([x,y,z]) => [x - cx*64, y, z - cz*64];
  const foot = local(player.position);
  foot[1] += .14;
  [avatar.x,avatar.y,avatar.z] = foot;
  avatar.yaw = Math.PI + view.yaw*rad;
  avatar.visible = frame.showAvatar;
  return {
    eye: local(frame.eye),
    target: local(frame.target),
    fov: (aspect < 1 ? 82 : 68) * (firstPerson ? lens : 1) * Math.PI / 180,
    shift: frame.showAvatar ? .24 : 0,
    foot,
  };
}
