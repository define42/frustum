// The same grounded contact that drives the leg animation triggers one tap.
// Prepare short, reusable Web Audio effects on the first user gesture.
let footsteps;

function footstepBuffer(context, wet) {
  const hz = context.sampleRate;
  const buffer = context.createBuffer(1, Math.ceil(hz * (wet ? .16 : .105)), hz);
  const samples = buffer.getChannelData(0);
  let low = 0, mid = 0;
  for (let i=0; i<samples.length; ++i) {
    const t = i/hz;
    const noise = Math.random()*2 - 1;
    low += (noise-low) * .045;
    mid += (noise-mid) * .32;
    const impact = .46 * Math.sin(2*Math.PI*t*(175-390*t)) * Math.exp(-50*t);
    const tap = (mid-low) * Math.exp(-125*t);
    const splash = (mid-low) * (1-Math.exp(-100*t)) * Math.exp(-25*t);
    samples[i] = Math.min(1,t*1500) * (wet ? .5*impact + splash : impact + .72*tap);
  }
  return buffer;
}

function setupFootsteps() {
  const toggle = $('footsteps');
  const Audio = window.AudioContext || window.webkitAudioContext;
  if (!Audio) {
    toggle.checked = false;
    toggle.disabled = true;
    return;
  }
  const key = 'frustum.footsteps';
  try { toggle.checked = localStorage.getItem(key) !== 'off'; } catch { /* private browsing */ }
  let context, dry, wet;
  function enable() {
    if (!toggle.checked || document.hidden) return;
    try {
      if (!context) {
        context = new Audio();
        dry = footstepBuffer(context,false);
        wet = footstepBuffer(context,true);
      }
      if (context.state !== 'running') context.resume().catch(()=>{});
    } catch {
      // Playback can be blocked independently of graphics and input.
      toggle.checked = false;
    }
  }
  for (const event of ['pointerdown','touchend','keydown']) {
    addEventListener(event,enable,{passive:true});
  }
  toggle.onchange = () => {
    try { localStorage.setItem(key,toggle.checked ? 'on' : 'off'); } catch { /* tab only */ }
    if (toggle.checked) enable();
  };

  function play([vx,,vz], feet, other) {
    if (!toggle.checked || context?.state !== 'running' || document.hidden ||
        !player || $('guide').open || $('frameReport').open || feet < -4) return;
    const speed = Math.hypot(vx,vz);
    if (speed < .1) return;
    let volume = .1 + Math.min(speed/14,1)*.12, pan = 0;
    if (other) {
      const dx = other[0]-view.x, dz = other[1]-view.z;
      const distance = Math.hypot(dx,feet-player.position[1],dz);
      if (distance >= 22) return;
      const yaw = view.yaw*rad;
      pan = (dx*Math.cos(yaw)-dz*Math.sin(yaw))/Math.max(distance,1);
      volume *= .48*(1-distance/22)**2;
    }
    const source = context.createBufferSource();
    source.buffer = feet < 0 ? wet : dry;
    source.playbackRate.value = .94 + Math.random()*.12;
    const gain = context.createGain();
    gain.gain.value = volume;
    source.connect(gain);
    if (other && context.createStereoPanner) {
      const stereo = context.createStereoPanner();
      stereo.pan.value = pan;
      gain.connect(stereo).connect(context.destination);
    } else gain.connect(context.destination);
    source.start();
  }
  return {play};
}
