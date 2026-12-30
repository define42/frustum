// One city day takes twenty minutes. Tick zero is sunrise at 06:00.
const solarDay = 9600;
const solarTickMs = 125;

function fixedSolarTick(search) {
  const value = new URLSearchParams(search).get('time');
  if (!value || !/^(?:\d+(?:\.\d*)?|\.\d+)$/.test(value) || Number(value) >= 24) return null;
  return (Math.floor(Number(value) * (solarDay/24)) + 3*solarDay/4) % solarDay;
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
  return {update, resync};
}
