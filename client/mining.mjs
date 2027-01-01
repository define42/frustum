// The chase camera has an off-axis lens. Use the same basis for the ray
// through the center pixel and for projecting the selected cell's edges.
function miningView({eye,target,fov,shift},cx,cz) {
  const scale = Math.tan(fov/2);
  const delta = target.map((n,i)=>n-eye[i]);
  const unit = a => { const length = Math.hypot(...a); return a.map(n=>n/length); };
  const forward = unit(delta);
  const [x,y,z] = forward;
  const right = unit([-z,0,x]);
  const up = [-right[2]*y,right[2]*x-right[0]*z,right[0]*y];
  const origin = [eye[0]+cx*64,eye[1],eye[2]+cz*64];
  const ray = forward.map((n,i)=>n+up[i]*shift*scale);
  const dot = (a,b) => a[0]*b[0]+a[1]*b[1]+a[2]*b[2];
  function outline(cell) {
    const corners = Array.from({length:8},(_,bits)=>{
      const p = origin.map((n,i)=>(bits & (1<<i) ? cell.max : cell.min)[i]-n);
      return [dot(right,p),dot(up,p),dot(forward,p)];
    });
    const pixels = innerHeight/(2*scale);
    const project = ([a,b,d]) => (innerWidth/2+pixels*a/d).toFixed(1)+','+
      (innerHeight*(1+shift)/2-pixels*b/d).toFixed(1);
    // Clip each edge at the renderer's near plane before dividing by depth.
    const clip = (a,b) => a[2]>=.08 ? a :
      a.map((n,i)=>n+(b[i]-n)*(.08-a[2])/(b[2]-a[2]));
    let path = '';
    for (let k=0;k<8;k++) for (const axis of [1,2,4]) {
      if (k & axis) continue;
      const a = corners[k], b = corners[k|axis];
      if (Math.max(a[2],b[2])<.08) continue;
      path += 'M'+project(clip(a,b))+'L'+project(clip(b,a));
    }
    return path;
  }
  return {origin,ray,outline};
}

function createMining() {
  const hud = $('mining'), edges = $('mineEdges'), progress = $('mineProgress');
  let target, key, since, pending = false, previousPath = '';
  let mouse = null, lastAim;
  const held = () => mouse !== null || dig.pointer !== null;
  const reset = () => {
    since = undefined;
    progress.style.strokeDashoffset = '1';
  };
  function stop() {
    lastAim = undefined;
    mouse = dig.pointer = null;
    reset();
  }
  function aim(camera,cx,cz) {
    // Ambient animation can redraw a stationary view. Region changes replace current.
    const inputs = [current,cx,cz,innerWidth,innerHeight,camera.fov,camera.shift,
      ...camera.eye,...camera.target,...player.position];
    if (lastAim && inputs.every((v,i)=>v===lastAim[i])) return;
    lastAim = inputs;
    const view = miningView(camera,cx,cz);
    target = read(api.mining_target(...player.position,...view.origin,...view.ray));
    const next = target?.brick ? JSON.stringify(target.brick) : target && [Math.floor(target.x/8),Math.floor(target.y/4),Math.floor(target.z/8)].join();
    if (next !== key) reset();
    key = next;
    const path = target ? view.outline(target) : '';
    if (path !== previousPath) {
      edges.setAttribute('d',path);
      previousPath = path;
    }
    hud.dataset.state = pending ? 'pending' : !target ? '' : target.protected ? 'protected' : 'ready';
  }
  function step(now) {
    if (!player || !held() || !target || target.protected || pending ||
        document.hidden || $('guide').open || $('frameReport').open) {
      if (since !== undefined) reset();
      return;
    }
    since ??= now;
    const fraction = Math.min(1,(now-since)/(online?.miningInterval ?? 250));
    progress.style.strokeDashoffset = String(1-fraction);
    if (fraction < 1) return;
    reset();
    const {x,y,z,brick,point} = target;
    if (online) {
      pending = online.mine(x,y,z,ok=>{
        pending = false;
        lastAim = undefined;
        if (!ok) stop();
        dirty = true;
      },brick,point);
      if (pending) hud.dataset.state = 'pending';
      else stop();
    } else {
      try {
        let next;
        if (brick) {
          const bytes = new TextEncoder().encode(JSON.stringify(brick));
          const ptr = api.reserve_input(bytes.length);
          new Uint8Array(api.memory.buffer,ptr,bytes.length).set(bytes);
          next = read(api.mine_brick_local(...point));
        } else next = read(api.mine_local(BigInt(x),y,BigInt(z)));
        refreshRegion(next,pack,new TextEncoder().encode(JSON.stringify(next)));
        target = null;
        lastAim = undefined;
      } catch (e) { stop(); notify(e.message); }
    }
  }
  return {aim,step,stop,restart:reset,
    press(id) { mouse = id; reset(); },
    release(id) { if (id === mouse) { mouse = null; reset(); } },
  };
}
