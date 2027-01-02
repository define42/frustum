import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { runInNewContext } from 'node:vm';

const script = readFileSync(new URL('../client/navigation.mjs',import.meta.url),'utf8');

function planner() {
  const calls = [], steps = [];
  const nodes = {
    fromX:{},fromZ:{},toX:{},toZ:{},
    vehicle:{},routePlan:{},routeClear:{},routeSummary:{},
    mapView:{classList:{toggle(_,v){ nodes.mapped = v; }}},
    routeSteps:{append(item){ steps.push(item.textContent); },replaceChildren(){ steps.length = 0; }},
  };
  const submit = () => {
    for (const id of ['fromX','fromZ','toX','toZ']) nodes[id].valueAsNumber = Number(nodes[id].value);
    nodes.routePlan.onsubmit({preventDefault(){}});
  };
  const current = {roads:{enabled:true}};
  const anchor = {radar:{}};
  const api = {
    vehicle_route(...plots) {
      calls.push(plots);
      if (plots[2] === 0) throw new Error('No connected vehicle route');
      return {
        distanceStuds:96.25,
        waypoints:[[-2,1,-1],[-2,1,16],[-2,1,24],[-2,1,40],[30,1,42]],
        steps:[
          {firstWaypoint:0,cell:[-2,-2],maneuver:'straight'},
          {firstWaypoint:1,cell:[-2,2],maneuver:'straight',bridge:true},
          {firstWaypoint:2,cell:[-2,6],maneuver:'straight',bridge:true},
          {firstWaypoint:3,cell:[-2,10],maneuver:'roundabout'},
          {firstWaypoint:4,cell:[2,10],maneuver:'right',switchback:true},
        ],
      };
    },
  };
  const plan = runInNewContext(script+'\ncreateRoutePlanner()',{
    $:id=>nodes[id],document:{createElement:()=>({})},view:{x:-2,z:-1},anchor,current,api,read:v=>v,dirty:false,
  });
  return {plan,nodes,submit,calls,steps,current,anchor};
}

test('planning draws a lane on the minimap and lists one instruction per crossing', () => {
  const {plan,nodes,submit,calls,steps,anchor} = planner();
  plan.load([3,5]);
  submit();
  assert.deepEqual(calls,[[-1,-1,3,5]]);
  assert.equal(nodes.routeSummary.textContent,'96 studs');
  assert.deepEqual(steps,[
    'Start · -1, -1','Cross the bridge · -1, 2','Take the east exit at the roundabout · -1, 5',
    'Turn right at the switchback · 3, 5','Arrive · 3, 5',
  ]);
  assert.equal(anchor.radar,null);
  assert.ok(plan.active && nodes.mapped && !nodes.routeClear.hidden);
  const trail = [];
  plan.draw({
    save(){},restore(){},translate(){},scale(){},beginPath(){},stroke(){},arc(){},fill(){},
    lineTo(x,z){ trail.push([x,z]); },
  },-1,-1,6);
  assert.deepEqual(trail,[[-2,-1],[-2,16],[-2,24],[-2,40],[30,42]]);
  plan.refresh(new Set());
  assert.ok(plan.active);
  plan.refresh(new Set(['0,0']));
  assert.ok(!plan.active && !nodes.mapped && nodes.routeClear.hidden);
  assert.deepEqual(steps,[]);
  assert.match(nodes.routeSummary.textContent,/Terrain changed/);
});

test('reject invalid plots before Wasm and remove stale directions on errors or world changes', () => {
  const {plan,nodes,submit,calls,current,steps} = planner();
  plan.load([3,5]);
  submit();
  nodes.routeClear.onclick();
  assert.ok(!plan.active && !nodes.mapped && nodes.routeClear.hidden);
  for (const bad of [2**31,-(2**31)-1,3.5,NaN]) {
    nodes.toX.value = bad;
    submit();
    assert.match(nodes.routeSummary.textContent,/32-bit/);
  }
  assert.equal(calls.length,1);
  nodes.toX.value = 0;
  submit();
  assert.match(nodes.routeSummary.textContent,/No connected/);
  assert.ok(!plan.active && !steps.length);
  current.roads.enabled = false;
  plan.refresh();
  assert.ok(nodes.vehicle.hidden);
  assert.equal(nodes.toX.value,'');
});
