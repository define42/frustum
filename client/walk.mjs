// Browser events feed the Rust walk controller. Both local physics and
// multiplayer consume the same camera-relative input from Wasm.
let player, avatar, spawnXZ, orbit, lastPose, poseDistance = 0;
let firstPerson = false, paused, armLength = 19, lens = 1;
const stick = { pointer: null };
const rise = { id:'leap', pointer:null }, dive = { id:'dive', pointer:null };
const dig = {id:'mine', pointer:null};
const holdButtons = [rise,dive,dig];
let mining;

function releaseControls({keepMouse = false} = {}) {
  if (!keepMouse) releaseMouseLook();
  mining?.stop();
  keys.clear();
  pointers.clear();
  clickAt = null;
  online?.stop();
  rise.pointer = dive.pointer = dig.pointer = null;
  api?.reset_walk_input();
  clearStickUI();
}

function walkingUI(active) {
  releaseControls({keepMouse:active});
  document.body.classList.toggle('walking',active);
  $('walk').setAttribute('aria-pressed',String(active));
  $('walk').querySelector('span').textContent = active ? 'Explore' : 'Walk';
  $('reset').title = $('reset').ariaLabel = active ? 'Respawn (R)' : 'Return to origin';
  $('mapView').disabled = active;
  avatar.visible = active && !firstPerson;
  doorControls(null);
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
    poseDistance = start.distance;
    if (!resume) {
      spawnXZ = [start.position[0],start.position[2]];
      armLength = 19;
      lens = 1;
    }
    lastPose = 0;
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
  const ptr = api.walk_drag(view.yaw,view.pitch,firstPerson,dx,dy,canvas.clientWidth);
  [view.yaw,view.pitch] = new Float64Array(api.memory.buffer,ptr,2);
  dirty = true;
}

// A request can still be pending when the player opens a dialog or leaves.
let mouseLook = false, firstMotion = false;
function releaseMouseLook() {
  mouseLook = false;
  if (document.pointerLockElement === canvas) document.exitPointerLock();
}

function setupMouseLook() {
  const hint = $('mouseHint');
  const prompt = 'Double-click to look';
  if (canvas.requestPointerLock) hint.textContent = prompt;

  function failed() {
    if (!mouseLook) return;
    mouseLook = false;
    notify('Mouse capture unavailable. Drag to look around.');
  }
  canvas.ondblclick = e => {
    if (!player || !mouseClick || e.button !== 0 || mouseLook || stopped || $('guide').open || $('frameReport').open) return;
    if (!canvas.requestPointerLock) return notify('Drag to look around in this browser.');
    mouseLook = true;
    firstMotion = true;
    // Older browsers report errors only by event and return no promise.
    try { canvas.requestPointerLock()?.catch(failed); }
    catch { failed(); }
  };
  document.addEventListener('pointerlockerror', failed);
  document.addEventListener('pointerlockchange', () => {
    if (document.pointerLockElement === canvas) {
      if (!mouseLook) return releaseMouseLook();
      mining?.stop();
      pointers.clear();
      clickAt = null;
      hint.textContent = 'Esc to release mouse';
    } else {
      hint.textContent = prompt;
      // The browser may handle Escape without sending a key event.
      if (mouseLook) releaseControls();
    }
  });
  document.addEventListener('mousemove', e => {
    if (!mouseLook || document.pointerLockElement !== canvas || !player) return;
    const {movementX:dx, movementY:dy} = e;
    if (!dx && !dy) return;
    if (firstMotion) {
      firstMotion = false;
      // Ignore a synthetic jump to the screen origin when capture starts.
      if (dx === -e.screenX && dy === -e.screenY) return;
    }
    turnCamera(dx,dy);
  });
}

function respawn() {
  if (!online) return enterWalk(...spawnXZ, firstPerson);
  releaseControls({keepMouse:true});
  online.send({type:'respawn'});
}

const doorButtons = ['door','doorLeft','doorRight'];
const doorSides = ['both','left','right'];

function doorControls(door, leaves) {
  for (const [which, id] of doorButtons.entries()) {
    const button = $(id);
    const open = which ? leaves?.[which-1] : door;
    button.hidden = open == null;
    if (!button.hidden) {
      const label = (open ? 'Close ' : 'Open ') + (leaves ? doorSides[which] : 'door');
      const span = button.querySelector('span');
      if (span.textContent !== label) span.textContent = label;
    }
  }
}

function useDoor(which = 0, reverse = false) {
  if (!player || $(doorButtons[which]).hidden) return;
  if (online) {
    online.send({ type:'door', revision:online.revision, leaf:doorSides[which], reverse });
    canvas.focus();
    return;
  }
  try {
    read(which || reverse ? api.toggle_door_leaf(which, reverse) : api.toggle_door());
    const next = {...current, buildings:read(api.saved_buildings())};
    refreshRegion(next, pack, new TextEncoder().encode(JSON.stringify(next)));
  } catch (e) { notify(e.message); }
  canvas.focus();
}

function walkKeys(e, key) {
  if (key === 'v' && !e.repeat) cycleCamera();
  if (key === 'm') {
    if (!e.repeat) player ? leaveWalk() : enterWalk();
  } else if (player) {
    if (mouseLook && (key === 'escape' || key === 'tab')) releaseControls();
    else if (key === 'escape' && !e.repeat) leaveWalk();
    if (key === 'r' && !e.repeat) respawn();
    if (key === 'e' && !e.repeat) useDoor(0, e.shiftKey);
    if (e.code === 'BracketLeft' && !e.repeat) useDoor(1, e.shiftKey);
    if (e.code === 'BracketRight' && !e.repeat) useDoor(2, e.shiftKey);
    if (key === 'shift') keys.add(key);
    if (key === ' ' && e.target.tagName !== 'BUTTON') {
      e.preventDefault();
      if (!e.repeat) api.walk_jump();
      keys.add(key);
    }
  }
}

function releaseStick() {
  api.walk_stick(0,0);
  clearStickUI();
}

function clearStickUI() {
  stick.pointer = null;
  $('stick').firstElementChild.style.transform = '';
}

function setupWalking(trail,harbor) {
  setupMouseLook();
  $('cameraMode').onclick = cycleCamera;
  for (const [which,id] of doorButtons.entries()) $(id).onclick = e => useDoor(which, e.shiftKey);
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
    const ptr = api.walk_stick(x,z);
    const [u,v] = new Float64Array(api.memory.buffer,ptr,2);
    pad.firstElementChild.style.transform = 'translate(' + 33*u + 'px,' + 33*v + 'px)';
  };
  pad.onpointerdown = e => {
    if (stick.pointer !== null || !captureContact(pad,e,stick)) return;
    stick.pointer = e.pointerId;
    move(e);
  };
  addEventListener('pointermove', move, true);
  // A second finger can jump while the first is steering. Browsers only
  // synthesize clicks for the primary pointer. Keep keyboard activation too.
  for (const point of holdButtons) {
    const button = $(point.id);
    button.onpointerdown = e => {
      if (point.pointer !== null || !captureContact(button,e,point)) return;
      point.pointer = e.pointerId;
      if (point === rise) api.walk_jump();
      if (point === dig) mining?.restart();
    };
  }
  $('leap').onclick = e => { if (!e.detail) api.walk_jump(); };
}

function advancePlayer(elapsed, time, right, down) {
  if ($('guide').open || $('frameReport').open || document.hidden) return;
  const ptr = api.walk_input(elapsed,view.yaw,right,down,
    keys.has(' ') || rise.pointer !== null, keys.has('shift') || dive.pointer !== null,
    inWater(player.position));
  if (!ptr) return;
  const [dx,dz,leap,run,ticks] = new Float64Array(api.memory.buffer,ptr,5);
  // The multiplayer protocol requires JSON booleans.
  const jump = Boolean(leap), sprint = Boolean(run);
  const next = online ? online.move(dx,dz,jump,sprint,time,ticks) : read(api.step_player(dx,dz,jump,sprint,ticks));
  if (player.respawns !== next.respawns) {
    mining?.stop();
    notify(player.damagePerSecond ? 'Health depleted. Back at spawn' : 'Back on dry land');
    dirty = true;
  }
  // A server correction can revise accumulated distance in either direction.
  // Time online footfalls to visible travel, excluding teleports and settling.
  const dxMoved = next.position[0] - player.position[0], dzMoved = next.position[2] - player.position[2];
  const moved = dxMoved !== 0 || dzMoved !== 0;
  const moving = online ? moved && player.respawns === next.respawns &&
    (next.velocity[0] !== 0 || next.velocity[2] !== 0) : next.distance > player.distance;
  if (!online) poseDistance = next.distance;
  else if (moving) poseDistance += Math.hypot(dxMoved,dzMoved);
  // Buoyancy settles asymptotically. A floating player is never grounded,
  // but a stationary first-person camera can still idle between wave frames.
  const floating = !next.grounded && inWater(next.position) &&
    Math.abs(next.position[1]-player.position[1]) < 1e-6;
  const poseInterval = floating && !reducedMotion.matches ? 1000/24 : 200;
  dirty ||= moved || player.health !== next.health || player.damagePerSecond !== next.damagePerSecond || next.soleLift !== player.soleLift ||
    (next.position[1] !== player.position[1] && !floating) || player.grounded !== next.grounded || (!next.grounded && !floating) ||
    (!firstPerson && (avatar.settling || time-lastPose >= poseInterval));
  player = next;
  view.x = next.position[0];
  view.z = next.position[2];
  if (dirty) {
    lastPose = time;
    avatar.yaw = Math.PI + view.yaw*rad;
    avatar.update(poseDistance,player.grounded,player.velocity,moving,player.position[1],time);
    if (avatar.footfall && player.grounded && moving) footsteps?.play(player.velocity,player.position[1]);
  }
}

function followPlayer(cx,cz,aspect) {
  const yaw = view.yaw*rad, pitch = view.pitch*rad;
  const {frame,door,leaves,settling} = read(api.follow_camera(...player.position,
    yaw,pitch,armLength,lastFrame,reducedMotion.matches,firstPerson,player.grounded));
  online?.look(frame.eye,frame.target);
  doorControls(door, leaves);
  const local = ([x,y,z]) => [x - cx*64, y, z - cz*64];
  const foot = local(player.position);
  // Only the rendered boots and their contact shadow ride on the studs.
  foot[1] += player.soleLift;
  [avatar.x,avatar.y,avatar.z] = foot;
  avatar.yaw = Math.PI + view.yaw*rad;
  avatar.visible = frame.showAvatar;
  return {
    eye: local(frame.eye),
    target: local(frame.target),
    fov: (aspect < 1 ? 82 : 68) * (firstPerson ? lens : 1) * Math.PI / 180,
    shift: frame.showAvatar ? .24 : 0,
    settling,
    foot,
  };
}
