// The solver runs in the same Wasm world as the player. Keep only the
// selected trip in the viewer, never a second copy of the road network.
function createRoutePlanner() {
  const panel = $('vehicle');
  const form = $('routePlan');
  const summary = $('routeSummary');
  const clear = $('routeClear');
  const directions = $('routeSteps');
  const inputs = ['fromX','fromZ','toX','toZ'].map($);
  let trip;

  function redraw() {
    $('mapView').classList.toggle('routing',!!trip);
    if (anchor) anchor.radar = null;
    dirty = true;
  }

  function reset() {
    if (trip) {
      trip = null;
      redraw();
    }
    clear.hidden = true;
    summary.textContent = '';
    directions.replaceChildren();
  }

  function load(destination) {
    reset();
    panel.hidden = !current?.roads?.enabled;
    const values = [Math.floor(view.x/8),Math.floor(view.z/8),...(destination ?? [])];
    inputs.forEach((field,i) => { field.value = values[i] ?? ''; });
  }

  // Snapshot changes can close a stretch of road. Never keep showing
  // directions computed from a previous world or a removed piece of paving.
  function refresh(changed) {
    if (!changed) load();
    else if (trip && changed.size) {
      reset();
      summary.textContent = 'Terrain changed. Plan the route again.';
    }
  }

  function show() {
    panel.hidden = !current?.roads?.enabled;
    if (!trip && !inputs[2].value && !inputs[3].value) load();
  }

  function instruction(step, previous, next) {
    if (step.bridge && !previous?.bridge) return 'Cross the bridge';
    if (step.tunnel && !previous?.tunnel) return 'Enter the tunnel';
    if (step.maneuver === 'roundabout') {
      if (!next) return 'Follow the roundabout';
      const [x,z] = step.cell, [u,v] = next.cell;
      const side = u < x ? 'west' : u > x ? 'east' : v < z ? 'north' : 'south';
      return 'Take the ' + side + ' exit at the roundabout';
    }
    if (step.maneuver === 'straight') return '';
    return 'Turn ' + step.maneuver + (step.switchback ? ' at the switchback' : '');
  }

  function addStep(label, [x,,z]) {
    const item = document.createElement('li');
    const plot = [Math.floor(x/8), Math.floor(z/8)];
    item.textContent = label + ' · ' + plot.join(', ');
    directions.append(item);
  }

  form.onsubmit = event => {
    event.preventDefault();
    reset();
    const plots = inputs.map(el => el.valueAsNumber);
    if (!plots.every(v => Number.isInteger(v) && v >= -(2**31) && v < 2**31)) {
      summary.textContent = 'Use signed 32-bit plot coordinates.';
      return;
    }
    try {
      trip = read(api.vehicle_route(...plots));
    } catch (error) {
      summary.textContent = error.message;
      return;
    }
    summary.textContent = Math.round(trip.distanceStuds) + ' studs';
    addStep('Start',trip.waypoints[0]);
    trip.steps.forEach((step,i) => {
      const label = instruction(step,trip.steps[i-1],trip.steps[i+1]);
      if (label) addStep(label,trip.waypoints[step.firstWaypoint]);
    });
    addStep('Arrive',trip.waypoints.at(-1));
    clear.hidden = false;
    redraw();
  };
  form.oninput = reset;
  clear.onclick = reset;

  function draw(ctx,x,z,scale) {
    if (!trip) return;
    // The radar origin is the centre of the current plot. Draw under the
    // player arrow so a trip remains readable in both travel directions.
    ctx.save();
    ctx.translate(-x-.5,-z-.5);
    ctx.scale(1/8,1/8);
    ctx.lineJoin = ctx.lineCap = 'round';
    ctx.beginPath();
    for (const [u,,v] of trip.waypoints) ctx.lineTo(u,v);
    ctx.lineWidth = 48/scale;
    ctx.strokeStyle = '#0a414a';
    ctx.stroke();
    ctx.lineWidth = 25/scale;
    ctx.strokeStyle = '#35ebee';
    ctx.stroke();
    for (const [point,color] of [[trip.waypoints[0],'#fff'],[trip.waypoints.at(-1),'#c7fa90']]) {
      ctx.beginPath();
      ctx.arc(point[0],point[2],44/scale,0,Math.PI*2);
      ctx.fillStyle = color;
      ctx.fill();
      ctx.strokeStyle = '#12373b';
      ctx.lineWidth = 14/scale;
      ctx.stroke();
    }
    ctx.restore();
  }

  return {load,refresh,show,draw,get active() { return !!trip; }};
}
