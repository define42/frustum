// The same Rust controller runs in the native MCP server. Only input, camera
// and animation are local to the viewer.
let player, avatar, spawnXZ, orbit, jumpPending, accumulator, lastPose, facing, cameraY;
const stick = { x: 0, z: 0, pointer: null };

function releaseControls() {
  keys.clear();
  jumpPending = false;
  stick.x = stick.z = 0;
  stick.pointer = null;
  $('stick').firstElementChild.style.transform = '';
}

function walkingUI(active) {
  releaseControls();
  pointers.clear();
  clickAt = null;
  document.body.classList.toggle('walking',active);
  $('walk').setAttribute('aria-pressed',String(active));
  $('walk').querySelector('span').textContent = active ? 'Explore' : 'Walk';
  $('reset').title = $('reset').ariaLabel = active ? 'Respawn (R)' : 'Return to origin';
  $('mapView').disabled = active;
  avatar.object.visible = active;
  canvas.focus();
  dirty = true;
}

function leaveWalk() {
  if (!player) return;
  player = null;
  footShadow.y = -100;
  Object.assign(view,orbit);
  walkingUI(false);
}

function enterWalk(x = view.x, z = view.z) {
  try {
    const start = read(api.spawn_player(x,z));
    if (!avatar) {
      avatar = createAvatar(api);
      // The terrain shadow map is baked per chunk, so do not paint the
      // moving player's silhouette into it.
      avatar.object.castShadow = false;
      scene.add(avatar.object);
    }
    if (overview()) $('mapView').click();
    if (!player) orbit = { span:view.span, yaw:view.yaw, pitch:view.pitch };
    player = start;
    spawnXZ = [start.position[0],start.position[2]];
    cameraY = start.position[1];
    facing = -.35;
    accumulator = lastPose = 0;
    Object.assign(view, { x:spawnXZ[0], z:spawnXZ[1], yaw:0, pitch:31, span:39 });
    walkingUI(true);
  } catch (e) { notify(e.message); }
}

function walkKeys(e, key) {
  if (key === 'm') {
    if (!e.repeat) player ? leaveWalk() : enterWalk();
  } else if (player) {
    if (key === 'escape') leaveWalk();
    if (key === 'r' && !e.repeat) enterWalk(...spawnXZ);
    if (key === 'shift') keys.add(key);
    if (key === ' ' && e.target.tagName !== 'BUTTON') {
      e.preventDefault();
      if (!e.repeat) jumpPending = true;
      keys.add(key);
    }
  }
}

function setupWalking(trail) {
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
    if (stick.pointer !== null) return;
    pad.setPointerCapture(e.pointerId);
    stick.pointer = e.pointerId;
    move(e);
  };
  pad.onpointermove = move;
  pad.onlostpointercapture = e => {
    if (stick.pointer !== e.pointerId) return;
    stick.pointer = null;
    stick.x = stick.z = 0;
    pad.firstElementChild.style.transform = '';
  };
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
  const c = Math.cos(view.yaw*rad)/magnitude, s = Math.sin(view.yaw*rad)/magnitude;
  const dx = clamp(c*u+s*v,-1,1), dz = clamp(c*v-s*u,-1,1);
  const sprint = keys.has('shift') || Math.hypot(stick.x,stick.z) > .9;
  const next = read(api.step_player(dx,dz,jumpPending || keys.has(' '),sprint,ticks));
  jumpPending = false;
  if (player.respawns !== next.respawns) notify('Back on dry land');
  // Lag behind vertical motion so that jumping lifts the avatar on screen.
  const height = next.position[1];
  cameraY = THREE.MathUtils.damp(cameraY,height,next.grounded ? 14 : 3.5,ticks*dt);
  cameraY = clamp(cameraY,height-3,height+3);
  if (Math.abs(height-cameraY) < .01 || player.respawns !== next.respawns) cameraY = height;
  const moving = next.distance !== player.distance;
  if (moving && (next.velocity[0] || next.velocity[2])) {
    const target = Math.atan2(next.velocity[0],next.velocity[2]);
    const turn = Math.atan2(Math.sin(target-facing),Math.cos(target-facing));
    facing = THREE.MathUtils.damp(facing,facing+turn,20,elapsed);
  }
  // Limit redraws for an idle head turn. Stepping continues at the same rate.
  dirty ||= moving || cameraY !== height || !player.grounded || !next.grounded || time-lastPose >= 100;
  player = next;
  view.x = next.position[0];
  view.z = next.position[2];
  if (dirty) {
    lastPose = time;
    avatar.update(player.distance,player.grounded,player.velocity[1],moving);
  }
}

function followPlayer(focus) {
  const feet = player.position[1];
  avatar.object.position.set(focus.x, feet + .18, focus.z);
  avatar.object.rotation.y = facing;
  footShadow.copy(avatar.object.position);
  focus.y = cameraY + 3.6;
}
