// One city day takes twenty minutes. Tick zero is sunrise at 06:00.
const solarDay = 9600;
const solarTickMs = 125;

function fixedSolarTick(search) {
  const value = new URLSearchParams(search).get('time');
  if (!value || !/^(?:\d+(?:\.\d*)?|\.\d+)$/.test(value) || Number(value) >= 24) return null;
  return (Math.floor(Number(value) * (solarDay/24)) + 3*solarDay/4) % solarDay;
}

// Cache the downward-facing lenses on actual road fixtures. Keep coordinates
// local to their chunk until the viewer supplies the current render origin.
function roadLamps(tiles) {
  const lamps = [];
  for (let i=0; i<tiles.length; i++) {
    const tile = tiles[i];
    if (!tile.feature?.startsWith('paving.')) continue;
    const mount = tile.featureY ?? (tile.basin ? -tile.basin.depth : tile.elevation);
    for (const [hex,px,py,pz] of tile.parts) {
      const {shape,finish,opacity,size} = design(hex);
      if (shape !== 0 || ((finish>>8) & 7) !== 6 || !opacity) continue;
      lamps.push({x:8*(i%8)+px+size[0]/2, y:(mount+py)/3, z:8*Math.floor(i/8)+pz+size[2]/2,
        tunnel:tile.feature === 'paving.tunnel'});
    }
  }
  return lamps;
}

function roadLights(cache,cx,cz,eye) {
  const nearby = [];
  for (const chunk of cache.values()) {
    const dx = (chunk.x-cx)*64, dz = (chunk.z-cz)*64;
    if (Math.abs(dx+32-eye[0]) > 96 || Math.abs(dz+32-eye[2]) > 96) continue;
    chunk.roadLights ??= roadLamps(chunk.tiles);
    for (const lamp of chunk.roadLights) {
      const x = lamp.x+dx, z = lamp.z+dz;
      const d2 = (x-eye[0])**2 + (z-eye[2])**2;
      if (d2 < 64*64) nearby.push({d2,x,y:lamp.y,z,tunnel:lamp.tunnel});
    }
  }
  nearby.sort((a,b)=>a.d2-b.d2 || a.x-b.x || a.z-b.z);
  // Fade the last few studs before a lamp leaves the renderer's eight
  // light budget. A negative gain requests a daylit tunnel lamp.
  const limit = Math.max(24,Math.sqrt(nearby[8]?.d2 ?? 64*64));
  const lights = new Float32Array(4*Math.min(8,nearby.length));
  for (let i=0; i<lights.length/4; i++) {
    const {d2,x,y,z,tunnel} = nearby[i];
    const gain = Math.min(1,(limit-Math.sqrt(d2))/12);
    lights.set([x,y,z,tunnel ? -gain : gain],4*i);
  }
  renderer.setRoadLights(lights);
}

function setupLighting(multiplayer) {
  const sun = $('sunShadows'), clouds = $('cloudShadows');
  function applyShadows() {
    renderer.setShadows(sun.checked, clouds.checked);
    dirty = true;
  }
  for (const control of [sun, clouds]) {
    const key = 'frustum.' + control.id;
    try { control.checked = localStorage.getItem(key) !== 'off'; } catch { /* private browsing */ }
    control.onchange = () => {
      try { localStorage.setItem(key, control.checked ? 'on' : 'off'); } catch { /* tab only */ }
      applyShadows();
    };
  }
  applyShadows();

  // Offline tours open at noon. Multiplayer follows the server's wall clock
  // across world changes, using the local clock until the first good sample.
  const fixed = multiplayer ? null : fixedSolarTick(window.location.search);
  const noon = solarDay/4;
  let base = multiplayer ? Date.now() : noon * solarTickMs;
  let sampledAt = performance.now(), adjustment = 0;
  let lastTick, nextSample = 0, generation = 0;

  function milliseconds(now) {
    const elapsed = now - sampledAt;
    return base + elapsed + adjustment * Math.min(elapsed/10000, 1);
  }

  async function sample(start) {
    const request = ++generation;
    nextSample = start + 15000;
    try {
      const response = await fetch('/clock', {cache:'no-store', signal:AbortSignal.timeout(3000)});
      if (!response.ok) return;
      const {unixMs} = await response.json();
      const now = performance.now(), roundTrip = now - start;
      if (request !== generation || roundTrip > 500 || !Number.isSafeInteger(unixMs) || unixMs <= 0) return;
      // Estimate one-way latency, then ease small corrections over ten seconds.
      // Jump directly to shared time after a long suspension or clock error.
      const target = unixMs + roundTrip/2;
      const difference = target - milliseconds(now);
      adjustment = Math.abs(difference) <= 1000 ? difference : 0;
      sampledAt = now;
      base = target - adjustment;
    } catch { /* Keep advancing between valid samples. */ }
  }

  function resync() {
    generation++;
    nextSample = 0;
  }

  function update(now) {
    if (multiplayer && now >= nextSample) void sample(now);
    const tick = fixed ?? (!multiplayer && reducedMotion.matches
      ? noon : Math.floor(milliseconds(now)/solarTickMs) % solarDay);
    if (tick === lastTick) return;
    renderer.setSolarTick(tick);
    lastTick = tick;
    dirty = true;
  }
  return {update, resync, roadLights};
}
