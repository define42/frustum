// Run from the repository root after node client/build.mjs and a debug MCP build.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { createInterface } from 'node:readline';
import { ARCH_BRICK, DOOR, DOOR_DESIGNS, HANDLE_COLORS, MINIFIGURE, ROUND_BRICK, encodeBrickId } from '../../src/brick-id.mjs';
import { verifyTerrain } from './verify-terrain.mjs';

const pack = await readFile('target/world/world.frcp');
const binary = await readFile('target/wasm32-unknown-unknown/release/frustum_world.wasm');
const wasm = (await WebAssembly.instantiate(binary)).instance.exports;
const seed = 0xfedcba98;
const html = await readFile('target/world/index.html', 'utf8');
const bundled = html.match(/<script id="assets" type="application\/json">(.*?)<\/script>/s);
assert.ok(bundled, 'Missing offline world assets');
const {tours, trail, harbor, village} = JSON.parse(bundled[1]);
const tour = id => tours.find(t => t.id === id).save;
const reef = tour('swim'), meadow = tour('grassland'), cave = tour('cave');
for (const [name, save] of Object.entries({trail, harbor, cave, roads:tour('roads'), glacier:tour('glacier'), riverbank:village})) {
  assert.deepEqual(save, JSON.parse(await readFile('content/world/'+name+'.json')), name);
}

function output(ptr) {
  const data = JSON.parse(Buffer.from(wasm.memory.buffer, ptr, wasm.output_len()).toString());
  assert.ifError(data?.error);
  return data;
}

function init(changes, initialize = wasm.init_world) {
  const input = changes ? Buffer.concat([pack, Buffer.from(JSON.stringify(changes))]) : pack;
  const ptr = wasm.reserve_input(input.length);
  new Uint8Array(wasm.memory.buffer, ptr, input.length).set(input);
  return output(initialize(changes ? 0 : seed, pack.length));
}

// Copy each result before Wasm reuses its output buffer. Level 0 must
// preserve every interleaved position and normal from the original API.
function mesh(ptr) {
  const data = new Float32Array(wasm.memory.buffer, ptr, wasm.output_len() / 4).slice();
  assert.ok(data.length && data.length % 18 === 0 && data.every(Number.isFinite));
  return data;
}

// Walking exports return temporary f64 slices. Read them before the next call.
function checkWalk(ptr, expected) {
  assert.notEqual(ptr, 0);
  const values = [...new Float64Array(wasm.memory.buffer, ptr, expected.length)];
  assert.ok(values.every((v,i) => Math.abs(v - expected[i]) < 1e-9),
    `Expected [${expected}], got [${values}]`);
  return values;
}

function verifyControls() {
  const dt = wasm.tick_duration();
  wasm.reset_walk_input();
  checkWalk(wasm.walk_stick(2,2), [0,0]);
  checkWalk(wasm.walk_stick(16.5,0), [.5,0]);
  checkWalk(wasm.walk_input(dt,0,0,0,false,false,false), [.5,0,0,0,1]);
  checkWalk(wasm.walk_stick(0,-66), [0,-1]);
  wasm.walk_jump();
  assert.equal(wasm.walk_input(dt/2,0,0,0,false,false,false), 0);
  checkWalk(wasm.walk_input(dt/2,0,0,0,false,false,false), [0,-1,1,1,1]);
  const [yaw] = checkWalk(wasm.walk_drag(0,0,false,325,400,1000), [-90,72]);
  checkWalk(wasm.walk_input(dt,yaw,0,0,false,false,false), [1,0,0,1,1]);
  // Full stick travel in water must not act like holding the Dive button.
  checkWalk(wasm.walk_input(dt,yaw,0,0,false,false,true), [1,0,0,0,1]);
  checkWalk(wasm.walk_input(dt,yaw,0,0,false,true,true), [1,0,0,1,1]);
  checkWalk(wasm.walk_drag(yaw,0,true,-325,-400,1000), [0,-84]);
  assert.equal(wasm.walk_zoom(false,19,2), 32);
  assert.equal(wasm.walk_zoom(true,1,.25), .5);

  // Releasing all controls discards both a queued jump and a partial tick.
  wasm.walk_jump();
  assert.equal(wasm.walk_input(dt/2,0,0,0,false,false,false), 0);
  wasm.reset_walk_input();
  assert.equal(wasm.walk_input(dt/2,0,0,0,false,false,false), 0);
  checkWalk(wasm.walk_input(dt/2,0,0,0,false,false,false), [0,0,0,0,1]);
  checkWalk(wasm.walk_input(2*dt,0,1,-1,true,true,false), [Math.SQRT1_2,-Math.SQRT1_2,1,1,2]);
  wasm.reset_walk_input();
}

verifyControls();

function verifyStepCamera(before, after) {
  // The front step and its smooth threshold raise the feet by four plates.
  assert.ok(before.grounded && after.grounded);
  assert.ok(Math.abs(after.position[1] - before.position[1] - 4/3) < 1e-8);
  for (const first of [true,false]) {
    wasm.reset_walk_input();
    const follow = (state, time) =>
      output(wasm.follow_camera(...state.position,0,0,19,time,false,first,state.grounded));
    const start = follow(before,0).frame;
    const goal = output(wasm.camera_at(...after.position,first,0,0,19));
    let view = follow(after,16);
    const rise = view.frame.eye[1] - start.eye[1];
    assert.ok(view.settling && rise >= 0 && rise < .5);
    assert.equal(view.frame.eye[2],goal.frame.eye[2]);
    assert.equal(view.frame.eye[1],view.frame.target[1]);
    assert.equal(view.door,goal.door);
    assert.deepEqual(view.leaves,goal.leaves);
    for (let t = 32; t <= 1000 && view.settling; t += 16) view = follow(after,t);
    assert.equal(view.settling,false);
    assert.deepEqual(view.frame,goal.frame);
  }
  wasm.reset_walk_input();
}

function verifyChase(position) {
  // Turn away from the Harbor Row wall without moving the player.
  const blocked = 3*Math.PI/4;
  const follow = (yaw, time, reduced = false) =>
    output(wasm.follow_camera(...position,yaw,0,19,time,reduced,false,true));
  const reach = ({frame}) => Math.hypot(...frame.eye.map((v,i) => v-frame.target[i]));
  const open = output(wasm.camera_at(...position,false,0,0,19));
  const near = follow(blocked,0);
  // The diagonal passes beside the narrow porch and under its lantern.
  // The chase camera stops 0.4 studs short of the front wall at z=15.
  assert.ok(near.frame.showAvatar);
  assert.ok(Math.abs(near.frame.eye[0]-8.6) < 1e-6);
  assert.ok(Math.abs(near.frame.eye[2]-15.4) < 1e-6);
  const extending = follow(0,16);
  assert.ok(extending.settling && reach(near) < reach(extending) && reach(extending) < reach(open));
  let final = extending;
  for (let t = 32; t <= 1000 && final.settling; t += 16) final = follow(0,t);
  assert.equal(final.settling,false);
  assert.deepEqual(final.frame,open.frame);
  assert.deepEqual(follow(blocked,1024).frame,near.frame);
  assert.deepEqual(follow(0,1040,true).frame,open.frame);
  follow(blocked,1056);
  wasm.reset_walk_input();
  assert.deepEqual(follow(0,1072).frame,open.frame);
}

for (const shapeType of [...Array(ARCH_BRICK + 1).keys(), MINIFIGURE]) {
  const [x,z] = shapeType === MINIFIGURE ? [2,1] : [4,3];
  const id = encodeBrickId(x,z,'full',0xff0000,{shapeType, direction:1});
  const [full, medium, low] = [0,1,2].map(level => mesh(wasm.read_mesh_lod(id,level)));
  assert.deepEqual(full, mesh(wasm.read_mesh(id)));
  assert.ok(low.length <= medium.length && medium.length <= full.length);
  if ([ROUND_BRICK, ARCH_BRICK, MINIFIGURE].includes(shapeType)) assert.ok(low.length < medium.length);
}

// Check the full 64-bit Wasm mask at both ends of a rotated plate. The
// physical design stays intact and hidden bases leave no holes in the deck.
{
  const plate = encodeBrickId(8,8,'quad',0x4488ee,{direction:1});
  const original = mesh(wasm.read_mesh(plate));
  const masked = mesh(wasm.read_masked_mesh(plate,0x8000000000000001n));
  const studs = new Set();
  for (let i=0; i<masked.length; i+=6) {
    if (masked[i+1] > .34) studs.add(Math.floor(masked[i])+8*Math.floor(masked[i+2]));
  }
  assert.equal(studs.size,62);
  assert.ok(!studs.has(0) && !studs.has(63));
  assert.ok(masked.length < original.length);
  assert.deepEqual(mesh(wasm.read_mesh(plate)),original);
}

// Static figures share their pose and hair mesh across shirt colours.
// The extra float on each triangle is an sRGB override or -1 for the shirt.
for (const level of [0,1,2]) {
  const figure = {hairStyle:'bun', hairColor:0x68a33a, pose:'sitting'};
  const id = encodeBrickId(2,1,'full',0xff0000,{shapeType:MINIFIGURE, direction:1, figure});
  const bare = mesh(wasm.read_mesh_lod(id,level));
  const ptr = wasm.read_figure_lod(id,level);
  const data = new Float32Array(wasm.memory.buffer, ptr, wasm.output_len()/4);
  assert.equal(data.length, bare.length/18*19);
  const paints = new Set();
  for (let i=0; i<data.length/19; i++) {
    assert.deepEqual(data.subarray(i*19,i*19+18),bare.subarray(i*18,i*18+18));
    paints.add(data[i*19+18]);
  }
  for (const color of [-1, 0xffbd45, 0x234875, figure.hairColor]) assert.ok(paints.has(color));
}

// The handle and decorative trim share one colour. French, Porthole and
// Cottage window frames retain that colour even on the distant mesh.
for (const doorDesign of DOOR_DESIGNS.keys()) {
  const door = handleColor => encodeBrickId(4,1,'full',0x287da1,{shapeType:DOOR, doorDesign, handleColor});
  for (const level of [0,1,2]) {
    const raw = mesh(wasm.read_mesh_lod(door(0),level));
    const paint = handleColor => {
      const ptr = wasm.read_painted_mesh(door(handleColor),level);
      const painted = new Float32Array(wasm.memory.buffer,ptr,wasm.output_len()/4);
      assert.equal(painted.length,raw.length/18*19);
      const colors = new Float32Array(painted.length/19);
      for (let i=0; i<colors.length; i++) {
        assert.deepEqual(painted.subarray(i*19,i*19+18),raw.subarray(i*18,i*18+18));
        colors[i] = painted[i*19+18];
      }
      assert.ok(colors.includes(-1));
      return colors;
    };
    const brass = paint(0);
    const hardware = c => c === HANDLE_COLORS[0] || c === 0xffc653;
    assert.equal(brass.some(hardware),level !== 2 || [2,3,4].includes(doorDesign));
    for (let i=1; i<HANDLE_COLORS.length; i++) {
      const expected = brass.map(c => hardware(c) ? HANDLE_COLORS[i] : c);
      assert.deepEqual(paint(i),expected);
    }
  }
}

const brick = encodeBrickId(2,4,'full',0xff0000);
assert.throws(() => output(wasm.read_figure_lod(brick, 0)), /Expected a minifigure/);
assert.throws(() => output(wasm.read_mesh_lod(brick, 3)), /Invalid mesh detail level/);

const server = spawn('mcp/target/debug/frustum-mcp', [
  '--content-dir', 'content', '--no-preview',
], { stdio: ['pipe', 'pipe', 'inherit'] });
const lines = createInterface({ input: server.stdout })[Symbol.asyncIterator]();
let sequence = 0;
async function rpc(method, params, notify = false) {
  const id = notify ? undefined : ++sequence;
  server.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
  if (notify) return;
  const reply = JSON.parse((await lines.next()).value);
  assert.equal(reply.id, id);
  assert.ifError(reply.error);
  return reply.result;
}

async function call(name, args) {
  const result = await rpc('tools/call', { name, arguments: args });
  assert.ok(!result.isError, result.content[0]?.text);
  return result.structuredContent;
}

async function compare(chunk, changes) {
  const native = await call('inspect_chunk', { chunk, details: true, includeChanges: true });
  const tiles = output(wasm.read_chunk(...chunk));
  const scene = output(wasm.read_scene_chunk(...chunk, false));
  const overview = output(wasm.read_scene_chunk(...chunk, true));
  assert.deepEqual(overview, scene.map(({wallBase, ...tile}) => tile));
  verifyTerrain(tiles, scene);
  const templates = new Map();
  for (const [i, tile] of scene.entries()) {
    const {feature, parts, elevation} = tile;
    const building = feature?.startsWith('building.');
    if (building) {
      const record = native.buildings.find(b => 'building.' + b.id === feature);
      assert.equal(tile.buildingTemplate, record?.template);
    }
    if (feature && !tile.multiPlot && !building && !templates.has(feature)) templates.set(feature, parts);
    const local = templates.get(feature) ?? parts;
    const mount = tile.featureY ?? (tile.basin ? -tile.basin.depth : elevation);
    assert.deepEqual(local.map(([id,x,y,z]) => [id, x+i%8*8, y+mount, z+Math.floor(i/8)*8]),
      tiles[i].parts);
  }
  assert.deepEqual(native.changes, changes);
  assert.equal(tiles.reduce((sum, tile) => sum + tile.count, 0), native.brickCount);
  assert.deepEqual(tiles.map(({ feature, featureY, count, ground, tone, plates, layers, parts, basin, beach, shore, shoreFloor, faces, column, ...surface }, i) => ({
    coord: [chunk[0] * 8 + i % 8, chunk[1] * 8 + Math.floor(i / 8)],
    surface, basin, beach, shore, feature, partCount: count, ...(column ? {column} : {}),
  })), native.plots);
  return tiles;
}

async function verifyShores(changes, chunks) {
  assert.deepEqual(init(changes), changes);
  await call('create_world', {changes});
  const flat = [];
  let merged = false;
  for (const [kind, chunk] of Object.entries(chunks)) {
    const tiles = await compare(chunk, changes);
    flat.push(...tiles.filter(tile => !tile.shore));
    merged ||= tiles.some(tile => tile.shore && tile.plates.length < 16);
    assert.ok(tiles.some(({shore}) => shore?.kind === kind &&
      shore.heights.some(h => h > 0) && shore.heights.some(h => h < 0)), kind);
    const validation = await call('validate_world', {chunk});
    assert.ok(validation.valid, JSON.stringify(validation.failures));
  }
  assert.ok(merged, 'adjacent level shore cells should share logical plates');
  assert.ok(flat.some(tile => tile.water) && flat.some(tile => !tile.water));
}

try {
  await rpc('initialize', { protocolVersion: '2025-11-25', capabilities: {},
    clientInfo: { name: 'world-parity', version: '1' } });
  await rpc('notifications/initialized', {}, true);
  const fresh = await call('create_world', { seed });
  // A complete save can repair an old obstructed leaf. A region can omit
  // the terrain edit just beyond its edge and must keep the server's pose.
  const region = {...meadow, buildings:[{id:'door', plot:[0,5], elevation:1,
    plan:{kind:'house', direction:0, open:true, outward:true, palette:'classic'}}]};
  const complete = {...region, edits:[{plot:[1,8], elevation:1}]};
  assert.deepEqual(init(complete), complete);
  assert.equal(init(region).buildings[0].plan.open, false);
  assert.deepEqual(init(region, wasm.init_region), region);
  assert.deepEqual(output(wasm.building_extents()).sizes, [[3,3]]);

  // The main viewer and both workers retain their compiled templates on
  // streamed edits. A different world must go through full initialization.
  const replaceRegion = changes => {
    const bytes = Buffer.from(JSON.stringify(changes));
    const ptr = wasm.reserve_input(bytes.length);
    new Uint8Array(wasm.memory.buffer, ptr, bytes.length).set(bytes);
    return output(wasm.replace_region());
  };
  assert.deepEqual(replaceRegion(meadow), meadow);
  assert.deepEqual(output(wasm.building_extents()).sizes, []);
  assert.throws(() => replaceRegion({...meadow, seed:meadow.seed+1}));
  assert.deepEqual(replaceRegion(region), region);
  const alpine = {...init(),seed:201};
  init(alpine, wasm.init_region);
  const destinations = output(wasm.building_destinations());
  const city = destinations.filter(([id]) => id === 'minas-tirith');
  assert.equal(city.length,1);
  assert.equal(city[0][1].length,2);
  assert.ok(city[0][1].every(Number.isInteger));
  assert.deepEqual(replaceRegion(alpine), alpine);
  assert.deepEqual(output(wasm.building_destinations()), destinations);

  // Crosshair bounds and local removal must agree after each save reload.
  for (const elevation of [18,19]) {
    let save = {...init(), edits:[{plot:[-1,0],elevation},{plot:[0,0],elevation}]};
    for (let top=elevation; top>=16; top--) {
      init(save);
      const {position} = output(wasm.spawn_player(4,4));
      const hit = output(wasm.mining_target(...position,4,position[1]+4.65,4,-7,-4.65,0));
      assert.equal(hit.y, wasm.sea_level()+top-1);
      assert.equal(hit.min[1], (top === 16 ? 12 : top-1)/3);
      assert.equal(hit.max[1], top/3);
      save = output(wasm.mine_local(BigInt(hit.x),hit.y,BigInt(hit.z)));
    }
  }

  // A buried 2×8 shoreline plate crosses a plot seam along a chunk border.
  // Both the full scene and the incremental patch must expose the same wall.
  {
    const {contentChecksum,generatorVersion} = init();
    const removed = [{x:126,y:32744,z:-238,brickId:'0x17300003ACE484E1'}];
    init({seed:201,contentChecksum,generatorVersion,edits:[],removed});
    const shore = output(wasm.read_scene_chunk(1,-4,false));
    const bank = output(wasm.read_scene_chunk(2,-4,false));
    const shorePatch = output(wasm.read_scene_patch(1,-4,false,(1n<<23n)|(1n<<31n)));
    assert.deepEqual(shorePatch,[shore[23],shore[31]]);
    const patch = output(wasm.read_scene_patch(2,-4,false,(1n<<16n)|(1n<<24n)));
    assert.deepEqual(patch.map(t=>t.faces),[bank[16].faces,bank[24].faces]);
    for (const [i,cell] of [[23,7],[31,3]]) {
      const spans = shore[i].shoreSolids.filter(([index])=>index===cell);
      assert.deepEqual(spans,[[cell,0,32744],[cell,32745,32746]]);
      assert.ok(bank[i-7].faces.some(f=>f.normal[0]===-1 && f.min[1]===32744 && f.max[1]===32745));
    }
  }

  // The lake bank at (29, 0, -31) has a plate spanning two plots.
  // Removing it exposes six studs across each of the first two rows.
  {
    const bank = {...init(),seed:201,removed:[{x:26,y:32745,z:-32,brickId:'0x17300003ACE48427'}]};
    const inspect = (save,y) => {
      init(save);
      const tile = output(wasm.read_scene_chunk(0,-1,false))[35];
      assert.deepEqual(output(wasm.read_scene_patch(0,-1,false,1n<<35n)),[tile]);
      output(wasm.spawn_player(4,36));
      const hit = output(wasm.mining_target(29,0,-31,29,4.65,-31,0,-1,0));
      assert.deepEqual([hit.x,hit.y,hit.z,hit.protected],[29,y,-31,false]);
      return tile;
    };
    const exposed = inspect(bank,32744);
    assert.deepEqual(exposed.layers[0].slice(1),[0,-4,0,true,'0xffffffffffff0303']);
    const words = Array(27).fill(0n);
    words[24] = words[(32740%96)/4] = 1n<<35n; // One plate and the Full beneath it.
    const mask = words.map(v=>v.toString(16).padStart(16,'0')).join('');
    const cut = inspect({...bank,mined:[{chunk:[0,-1],section:341,mask}]},32739);
    assert.deepEqual(cut.shoreFoundation,{top:32740});
    assert.deepEqual(cut.layers[0].slice(1),[0,-9,0,true]);
    assert.deepEqual(cut.layers.slice(1),exposed.layers.slice(1));
  }

  // A flow-only update changes buoyancy without resetting the player.
  {
    init({...init(),edits:[{plot:[0,0],column:{top:32748}}]});
    assert.deepEqual(output(wasm.spawn_player(4,4)).position,[4,0,4]);
    const replace = rows => {
      const bytes = Buffer.from(JSON.stringify(rows));
      const ptr = wasm.reserve_input(bytes.length);
      new Uint8Array(wasm.memory.buffer,ptr,bytes.length).set(bytes);
      assert.equal(output(wasm.set_flow()),null);
      return output(wasm.step_player(0,0,false,false,200)).position[1];
    };
    const pool = Array.from({length:16},(_,i)=>[i%4*2,32748,(i>>2)*2,32766]);
    assert.ok(Math.abs(replace(pool)-2)<1e-6);
    assert.equal(replace([]),0);
  }

  // A cut on one side of a chunk seam must not switch the other bank
  // to sparse faces and discard the far end of an intact 4×2 plate.
  {
    const {contentChecksum,generatorVersion} = init();
    const base = {seed:201,contentChecksum,generatorVersion,edits:[]};
    init(base);
    const before = output(wasm.read_scene_chunk(-4,-5,false));
    assert.ok(before[0].layers.some(([,x,y,z])=>x===6 && y===-3 && z===4));
    const removed = [{x:-264,z:-320,y:32748,brickId:'0x17300003BC9EB4A7'}];
    init({...base,removed});
    const after = output(wasm.read_scene_chunk(-4,-5,false));
    assert.deepEqual(after.slice(0,2),before.slice(0,2));
    assert.equal(after[0].faces,undefined);
    assert.deepEqual(output(wasm.read_scene_patch(-4,-5,false,1n)),[after[0]]);
  }

  const original = init();
  const effects = output(wasm.read_map_colors());
  assert.deepEqual(fresh.particlesByBiome,effects.particles);
  assert.deepEqual(fresh.particlesBySurface.lava,effects.surfaces.lava.particles);
  assert.equal(effects.particles.glacier[0].shape,'flake');
  assert.equal(effects.particles.forest[0].source,'vegetation');
  assert.equal(effects.particles.volcanic[0].brickId,'0x1737000FF9C95461');
  assert.equal(original.generatorVersion, 2);
  const profile = JSON.parse(await readFile('content/world/generation.json'));
  for (const [k,v] of Object.entries(profile)) {
    assert.deepEqual(fresh[k],v);
    assert.deepEqual(original[k],v);
  }
  const nativeScale = {seed, generatorVersion:2, contentChecksum:original.contentChecksum, edits:[]};
  assert.throws(() => init({...original, generatorVersion:0}), /Unsupported world generator version/);
  assert.deepEqual(reef, {...nativeScale, seed:42, generatorVersion:1});
  assert.deepEqual(meadow, {...nativeScale, seed:29836, generatorVersion:1});
  const chunk = [-1, 0];
  const origin = await compare([0, 0], original);
  for (const coord of [[3, -4], [-9, -3], chunk]) await compare(coord, original);

  // The landscape is grouped by owner, including the worker overlap.
  // Positions stay relative even at opposite extremes of the signed grid.
  function landscape(cx, cz) {
    const ptr = wasm.read_landscape(cx, cz);
    const bytes = Buffer.from(new Uint8Array(wasm.memory.buffer, ptr, wasm.output_len()));
    assert.ok(bytes.length > 0 && bytes.length % 48 === 0);
    const chunks = new Set();
    for (let i=0; i<bytes.length; i+=16) {
      const dx = bytes.readInt8(i+6), dz = bytes.readInt8(i+7);
      if (i%48) assert.equal(bytes.readUInt16LE(i+6), bytes.readUInt16LE(i-10));
      else chunks.add([dx,dz].join(','));
      const side = bytes[i+11] === 2 ? 128 : 64;
      assert.ok(Math.abs(cx+dx+.5) < 2**28 && Math.abs(cz+dz+.5) < 2**28);
      const x = bytes.readInt16LE(i) - dx*64, z = bytes.readInt16LE(i+4) - dz*64;
      assert.ok(x >= 0 && x <= side && z >= 0 && z <= side);
    }
    return {bytes,chunks};
  }
  assert.equal(wasm.landscape_reach(),4096);
  assert.equal(wasm.local_reach(),384);
  assert.equal(wasm.page_chunks(),4);
  const initialLandscape = landscape(0,0);
  // Both brick boundaries need terrain underneath when the eye moves one stud.
  for (const n of [2,-3,6,-7,16,-16,64,-64]) {
    assert.ok(initialLandscape.chunks.has(n+',0'));
    assert.ok(initialLandscape.chunks.has('0,'+n));
  }
  landscape(-1,1);
  assert.ok(initialLandscape.bytes.equals(landscape(0,0).bytes));
  landscape(-(2**28),2**28-1);
  assert.throws(() => output(wasm.read_landscape(2**28,0)), /outside/);
  // Check that the packed pages carry all 1,024 separate plot columns,
  // and every non-box design resolves through the ordinary Low mesh API.
  function brickPage(x, z) {
    const ptr = wasm.read_brick_page(x, z);
    const page = Buffer.from(new Uint8Array(wasm.memory.buffer, ptr, wasm.output_len()));
    const count = page.readUInt32LE(0);
    const records = page.subarray(8 + 8*count);
    assert.ok(records.length > 0 && records.length % 44 === 0);
    let columns = 0;
    for (let i=0; i<records.length; i+=44) {
      if (records.readFloatLE(i+40) === 1) columns++;
      assert.ok(records.readFloatLE(i) <= count);
    }
    assert.equal(columns,1024);
    for (let i=0; i<count; i++) mesh(wasm.read_mesh_lod(page.readBigUInt64LE(8+i*8),2));
    return page;
  }
  function meshedPage(x, z) {
    const raw = brickPage(x, z);
    const ptr = wasm.read_meshed_brick_page(x, z);
    const page = Buffer.from(new Uint8Array(wasm.memory.buffer, ptr, wasm.output_len()));
    const table = page.readUInt32LE(0)*8;
    const instances = page.readUInt32LE(8), faces = page.readUInt32LE(12);
    const offset = 16 + table + instances*44;
    assert.deepEqual(page.subarray(0,8),raw.subarray(0,8)); // physical and design counts
    assert.deepEqual(page.subarray(16,16+table),raw.subarray(8,8+table));
    assert.equal(page.length,offset+faces*16);
    assert.ok(faces && 6*instances+faces < 6*(raw.length-8-table)/44);
    let owner = -1;
    for (let i=offset; i<page.length; i+=16) {
      const flags = page.readUInt16LE(i+6);
      assert.ok((flags>>3) >= owner && flags < 128 && (flags&7) < 6);
      owner = flags>>3;
      assert.ok(page.readUInt16LE(i+8) && page.readUInt16LE(i+10) && page[i+15] <= 4);
    }
    // A door changes the residual instances. The walls stay merged.
    return {instances:page.subarray(0,offset), faces:page.subarray(offset)};
  }
  const west = brickPage(-4,0);
  brickPage(12,-4);
  meshedPage(-(2**28),2**28-4);
  assert.ok(west.equals(brickPage(-4,0)));
  assert.throws(() => output(wasm.read_brick_page(2**28,0)), /outside/);
  assert.throws(() => output(wasm.read_meshed_brick_page(2**28,0)), /outside/);
  console.log('Distant landscape covers the horizon and rebases across signed chunks.');

  // Changing scale on the same seed must switch local and distant terrain.
  const overrides = {biomeScale:0.83, waterScale:1.25, formationScale:1.5};
  const custom = {...original, ...overrides};
  assert.deepEqual(init(custom), custom);
  const scaled = await call('create_world', {seed, ...overrides});
  for (const [k,v] of Object.entries(overrides)) assert.equal(scaled[k],v);
  await compare([-2, 1], custom);
  assert.ok(!west.equals(brickPage(-4,0)));
  assert.ok(!initialLandscape.bytes.equals(landscape(0,0).bytes));

  // Junctions, slopes and paths use plot-specific parts even when two
  // neighbouring plots share the same paving ID.
  {
    const town = tour('roads');
    assert.deepEqual(init(town),town);
    await call('create_world', {changes:town});
    assert.equal(town.roads.mainRoadWidth,32);
    const streets = await compare([9,4],town);
    assert.equal(streets[0].feature,'paving.road');
    assert.equal(streets[4*8+4].feature,'paving.path');
    assert.equal(streets[5*8+4].feature,'paving.path');
    const slope = streets[4*8];
    assert.equal(slope.feature,'paving.road');
    assert.ok(slope.shore);
    assert.deepEqual(output(wasm.spawn_player(612,292)).position,[612,5,292]);
    const start = tours.find(t => t.id === 'roads').position;
    // The four plots of Main Street straddle the chunk boundary at Z = 72.
    const north = await compare([1,8],town);
    const south = await compare([1,9],town);
    const column = Math.floor(start[0]/8) % 8;
    const curb = north[6*8+column];
    for (const tile of [curb,north[7*8+column],south[column],south[8+column]]) {
      assert.equal(tile.feature,'paving.road');
      assert.equal(tile.elevation,curb.elevation);
    }
    const {position:[x,,z],grounded} = output(wasm.spawn_player(...start));
    assert.ok(grounded);
    assert.deepEqual([x,z],start);
    // Cross both lanes from the north sidewalk to the south sidewalk.
    const across = output(wasm.step_player(0,1,false,false,200));
    assert.ok(across.grounded && !across.respawns);
    assert.ok(across.position[2] >= 588 && across.position[2] < 592);
    for (const [chunk,kind] of [
      [[10,7],'bridge'],[[11,7],'bridge'],[[27,22],'tunnel'],[[27,23],'tunnel'],
      [[10,15],'roundabout'],[[-51,51],'roundabout'],[[-51,52],'roundabout'],[[27,-33],'switchback'],
      [[10,23],'road'],[[-21,59],'switchback'],
    ]) {
      const plots = await compare(chunk,town);
      assert.ok(plots.some(tile => tile.feature === 'paving.'+kind));
      const validation = await call('validate_world',{chunk});
      assert.ok(validation.valid,JSON.stringify(validation.failures));
    }
    const trips = tours.filter(t => t.destination);
    // Both lanes of the diagonal link, a wide mountain switchback and
    // the three-way roundabout across the boundary of two chunks.
    for (const [id,x,z,destination] of [
      ['roads',73,188,[84,177]],['roads',84,177,[73,188]],['switchback',-162,476,[-168,469]],
      ['roundabout',-410,416,[-399,415]],
    ]) {
      trips.push({id,position:[x*8+4,z*8+4],destination});
    }
    for (const {id,position,destination:to} of trips) {
      const from = position.map(v => Math.floor(v/8));
      const {position:[x,,z],grounded} = output(wasm.spawn_player(...position));
      assert.ok(grounded);
      assert.deepEqual([x,z],position);
      const trip = output(wasm.vehicle_route(...from,...to));
      const native = await call('vehicle_route',{from,to});
      assert.ok(trip.distanceStuds > 0 && Math.abs(trip.distanceStuds-native.distanceStuds) < 1e-6);
      assert.deepEqual(trip.steps,native.steps);
      assert.equal(trip.waypoints.length,native.waypoints.length);
      for (const [i,point] of trip.waypoints.entries()) {
        assert.ok(point.every((v,j) => Math.abs(v-native.waypoints[i][j]) < 1e-6));
      }
      if (id !== 'roads') assert.ok(trip.steps.some(step => step[id] || step.maneuver === id),id);
    }
    assert.throws(() => output(wasm.vehicle_route(76,37,77,34)),/not a generated street/);
  }
  console.log('Road surfaces, structures and vehicle directions match across MCP and Wasm.');

  // The original generator retains its authored coordinates.
  const legacy = {...nativeScale, generatorVersion:1};
  assert.deepEqual(init(legacy), legacy);
  await call('create_world', {changes:legacy});
  const oldOrigin = await compare([0, 0], legacy);
  assert.notDeepEqual(oldOrigin.map(t => t.elevation), origin.map(t => t.elevation));
  assert.ok(!west.equals(brickPage(-4,0)));
  assert.ok(!initialLandscape.bytes.equals(landscape(0,0).bytes));
  assert.deepEqual(init(original), original);
  await call('create_world', {changes:original});
  assert.deepEqual(await compare([0, 0], original), origin);
  assert.ok(west.equals(brickPage(-4,0)));
  console.log('Both generator versions match native terrain and restore the correct pages.');

  // The plot immediately west of zero is the final column in chunk -1.
  const edit = { plot: [-1, 0], elevation: 37, template: 'cottage' };
  await call('edit_terrain', { plot: edit.plot, elevation: edit.elevation });
  await call('place_structure', { plot: edit.plot, template: edit.template });
  const { changes } = await call('inspect_chunk', { chunk, includeChanges: true });
  assert.deepEqual(changes.edits, [edit]);
  assert.deepEqual(init(changes), changes);
  await call('create_world', { changes });
  assert.ok(!west.equals(brickPage(-4,0)));
  const cottage = (await compare(chunk, changes))[7];
  assert.equal(cottage.feature, edit.template);
  assert.equal(cottage.elevation, edit.elevation);
  mesh(wasm.read_mesh(BigInt(cottage.parts[0][0])));
  console.log('Native and Wasm chunks match before and after restoring edits.');

  assert.deepEqual(init(trail),trail);
  await call('create_world', { changes: trail });
  const edited = new Set(trail.edits.map(e => e.plot.map(n => Math.floor(n/8)).join(',')));
  for (const key of edited) {
    const report = await call('validate_world', { chunk: key.split(',').map(Number) });
    assert.ok(report.valid, JSON.stringify(report.failures));
  }
  for (let frame = 0; frame < 16; frame++) {
    const ptr = wasm.avatar_mesh(frame);
    const data = new Float32Array(wasm.memory.buffer, ptr, wasm.output_len()/4);
    assert.ok(data.length && data.length % 27 === 0 && data.every(Number.isFinite));
  }
  function samePlayer(state, native) {
    assert.equal(native.dt, wasm.tick_duration());
    for (const key of ['grounded', 'respawns', 'soleLift', 'health', 'damagePerSecond']) assert.equal(state[key], native[key]);
    for (const key of ['position', 'velocity', 'distance']) {
      const expected = [native[key]].flat();
      for (const [i, v] of [state[key]].flat().entries()) {
        assert.ok(Math.abs(v-expected[i]) < 1e-8, key+' mismatch: '+v+' vs '+expected[i]);
      }
    }
    return state;
  }
  async function spawnPlayer() {
    return samePlayer(output(wasm.spawn_player(4,4)), await call('spawn_player', { near:[4,4] }));
  }
  async function run(steps, jump = false, direction = -1) {
    return samePlayer(output(wasm.step_player(0,direction,jump,true,steps)),
      await call('step_player', { movement:[0,direction], jump, sprint:true, steps }));
  }
  // Climb one brick at a time, stop at each boulder, then jump on top.
  const start = await spawnPlayer();
  assert.deepEqual(start.position,[4,8/3,4]);
  assert.equal(start.soleLift, .22);
  for (const [steps,z] of [[120,-18],[100,-42]]) {
    const blocked = await run(steps);
    assert.equal(blocked.position[2],z);
    assert.ok(blocked.grounded);
    const leap = await run(20,true);
    assert.ok(!leap.grounded && leap.position[1] > blocked.position[1]);
    assert.equal(leap.soleLift, 0);
    const landed = await run(20,true);
    assert.ok(landed.grounded && landed.position[2] < z);
  }
  const end = await run(100);
  assert.ok(end.grounded && end.position[2] < -64 && end.respawns === 0);
  samePlayer(end, await call('get_player', {}));
  await spawnPlayer();
  // A small camera angle sends the held stick into the first boulder.
  // The collision blocks Z but leaves the player free to slide along X.
  const wall = await run(120);
  wasm.walk_stick(0,-33);
  const angle = Math.PI/180;
  const input = checkWalk(wasm.walk_input(wasm.tick_duration(),-1,0,0,false,false,false),
    [Math.sin(angle),-Math.cos(angle),0,1,1]);
  const slide = output(wasm.step_player(...input));
  assert.ok(slide.position[0] > wall.position[0]);
  assert.equal(slide.position[2], wall.position[2]);
  wasm.reset_walk_input();
  console.log('Wasm controls preserve touch jumps, rotate with the camera and slide along walls.');
  await spawnPlayer();
  const river = await run(60,false,1);
  assert.equal(river.respawns, 0);
  assert.ok(river.position[1] < 0);
  const volcano = tour('volcano');
  assert.deepEqual(init(volcano),volcano);
  const draft = await call('create_world',{changes:volcano});
  assert.deepEqual(draft.surfaceIds,['ice','lava']);
  for (const formation of ['crater','channel','basin']) {
    const found = await call('find_location',{surface:'lava',formation,radius:32});
    assert.equal(found.surface.surfaceId,'lava');
    assert.equal(found.surface.formation,formation);
    if (formation === 'crater') {
      const rim = await call('find_location',{near:[10,-18],radius:0});
      assert.equal(rim.surface.elevation - (found.surface.elevation + 1),48);
    }
    const plots = await compare(found.chunk,volcano);
    assert.ok(plots.some(tile => tile.formation === formation && tile.feature.startsWith('lava-')));
    const map = await call('preview_world',{origin:found.plot,size:[1,1]});
    assert.equal(map.surfaces.lava,1);
    assert.equal(map.formations[formation],1);
    assert.equal(map.surfaceLegend.lava,'#FF720D');
  }
  const bank = samePlayer(output(wasm.spawn_player(92,-60)),await call('spawn_player',{near:[92,-60]}));
  const hot = await run(35);
  assert.ok(hot.damagePerSecond === 60 && hot.health < 100);
  const dry = await run(hot.health,false,0);
  assert.deepEqual(dry.position,bank.position);
  assert.ok(dry.respawns === 1 && dry.health === 100 && dry.damagePerSecond === 0);
  console.log('Volcanic decks, lava contact and dry respawn match across MCP and Wasm.');
  const glacier = tours.find(t => t.id === 'glacier');
  assert.deepEqual(init(glacier.save),glacier.save);
  await call('create_world',{changes:glacier.save});
  const channel = await call('find_location',{surface:'ice',formation:'channel',radius:36});
  assert.equal(channel.surface.biome,'glacier');
  const iceMap = await call('preview_world',{origin:channel.plot,size:[1,1]});
  assert.equal(iceMap.surfaceLegend.ice,'#2D9ACC');
  assert.equal(iceMap.formations.channel,1);
  assert.equal(iceMap.surfaces.ice,1);
  const basin = (await compare([1,1],glacier.save))[1*8+4];
  assert.equal(basin.surfaceId,'ice');
  assert.equal(basin.formation,'basin');
  assert.equal((await compare([1,0],glacier.save))[5*8+4].feature,'building.refuge');
  const arrival = samePlayer(output(wasm.spawn_player(...glacier.position)),
    await call('spawn_player',{near:glacier.position}));
  assert.deepEqual(arrival.position,[100,47/3,76]);
  const onIce = await run(72);
  assert.equal(onIce.position[1],arrival.position[1]);
  assert.ok(onIce.grounded && onIce.health === 100 && onIce.damagePerSecond === 0);
  const inside = await run(72);
  assert.ok(inside.grounded && inside.health === 100 && inside.respawns === 0);
  assert.ok(inside.position[1] === 18 && inside.position[2] > 42 && inside.position[2] < 46);
  console.log('Glacier maps and the walk from the frozen lake into the refuge match across MCP and Wasm.');
  const archWorld = {...glacier.save, seed:80};
  delete archWorld.buildings;
  assert.deepEqual(init(archWorld),archWorld);
  await call('create_world',{changes:archWorld});
  const archPlot = [-10,23];
  for (const chunk of [[-2,2],[-1,2],[-2,3],[-1,3]]) {
    const tiles = await compare(chunk,archWorld);
    assert.ok(tiles.some(t => t.feature === 'glacier-arch'));
    const report = await call('validate_world',{chunk});
    assert.ok(report.valid && report.checkedScenery >= 1, JSON.stringify(report.failures));
  }
  const approach = [-68,204];
  samePlayer(output(wasm.spawn_player(...approach)),await call('spawn_player',{near:approach}));
  const through = await run(108);
  assert.ok(through.position[2] < 184 && through.respawns === 0);
  const placed = await call('place_structure',{plot:archPlot,template:'glacier-arch'});
  assert.deepEqual(placed.size,[3,2]);
  const placedWorld = {...archWorld, edits:[{plot:archPlot,template:'glacier-arch'}]};
  assert.deepEqual(init(placedWorld),placedWorld);
  await compare([-1,3],placedWorld);
  await call('regenerate_chunk',{chunk:[-1,3]});
  init(archWorld);
  await compare([-2,2],archWorld);
  console.log('The six-plot ice arch spans four chunks in MCP and Wasm, with a walkable opening.');
  const landforms = {...archWorld, seed:201};
  assert.deepEqual(init(landforms),landforms);
  await call('create_world',{changes:landforms});
  const column = {top:32768,cavities:[{bottom:28800,top:28818}],water:[{bottom:28800,top:28804}]};
  await call('edit_terrain',{plot:[0,0],column});
  const sparse = await call('inspect_chunk',{chunk:[0,0],includeChanges:true,section:300});
  assert.equal(sparse.section.kind,'mixed');
  assert.equal(sparse.section.modified,true);
  assert.equal(wasm.bedrock(),0);
  assert.equal(wasm.sea_level(),32748);
  init(sparse.changes);
  const sparseTiles = await compare([0,0],sparse.changes);
  assert.deepEqual(sparseTiles[0].column,column);
  assert.ok(sparseTiles[0].faces.some(f => f.min[1]===28818 && f.normal[1]===-1));
  assert.ok(sparseTiles[0].faces.some(f => f.water && f.max[1]===28804));
  const across = output(wasm.read_scene_chunk(-1,0,false))[7];
  assert.ok(across.faces.some(f => f.min[1]===28800 && f.normal[0]===1));
  console.log('MCP and Wasm agree on a flooded passage and the wall across its chunk seam.');

  // Two ordinary terrain edits span the full vertical range across a chunk edge.
  await call('edit_terrain',{plot:[7,0],elevation:32787});
  await call('edit_terrain',{plot:[8,0],elevation:-32748});
  const cliff = await call('inspect_chunk',{chunk:[0,0],includeChanges:true,section:682});
  init(cliff.changes);
  const summitTile = (await compare([0,0],cliff.changes))[7];
  const baseTile = (await compare([1,0],cliff.changes))[0];
  assert.equal(summitTile.column.top,65535);
  assert.equal(baseTile.column.top,0);
  assert.ok(summitTile.faces.some(f => f.normal[0]===1 && f.min[1]===0 && f.max[1]===65535));
  assert.ok(baseTile.faces.some(f => f.normal[1]===1 && f.min[1]===0));
  console.log('MCP and Wasm agree on a full-height cliff from bedrock to sky.');

  // Follow the authored route from dry surface to the pool and back at walking speed.
  await call('create_world',{changes:cave});
  init(cave);
  const caveWest = await compare([-1,0],cave);
  const caveEast = await compare([0,0],cave);
  const floor = 32742, roof = 32765;
  for (const [tile, direction, boundary] of [[caveWest[39],1,8],[caveEast[32],-1,0]]) {
    assert.ok(!tile.faces.some(f => f.normal[0]===direction && f.min[0]===boundary &&
      f.min[1]<roof && f.max[1]>floor), 'A face blocks the passage at the chunk seam');
  }
  const caveSpawn = tours.find(t => t.id==='cave').position;
  const outside = samePlayer(output(wasm.spawn_player(...caveSpawn)),await call('spawn_player',{near:caveSpawn}));
  assert.deepEqual(outside.position,[-44,16/3,36]);
  assert.ok(outside.grounded);
  async function walkCave([x,z],steps) {
    const state = samePlayer(output(wasm.step_player(x,z,false,false,steps)),
      await call('step_player',{movement:[x,z],steps}));
    assert.equal(state.respawns,0);
    assert.equal(state.health,outside.health);
    return state;
  }
  const beneathEntrance = await walkCave([1,0],274);
  assert.ok(beneathEntrance.position[0] > -8 && beneathEntrance.position[0] < 0);
  assert.equal(beneathEntrance.position[1],-2);
  const acrossSeam = await walkCave([1,0],60);
  assert.ok(acrossSeam.position[0] > 0 && acrossSeam.position[0] < 8);
  assert.equal(acrossSeam.position[1],-2);
  await walkCave([1,0],70);
  await walkCave([0,0],20);
  const shallows = await walkCave([0,1],209);
  assert.ok(shallows.position[2] > 56 && shallows.grounded);
  await walkCave([0,0],40);
  await walkCave([1,0],68);
  const floating = await walkCave([0,0],30);
  assert.ok(floating.position[0] > 16 && !floating.grounded);
  assert.ok(Math.abs(floating.position[1] - (-7/3 - wasm.float_depth())) < 0.02);
  await walkCave([-1,0],71);
  await walkCave([0,0],20);
  await walkCave([0,-1],205);
  await walkCave([0,0],20);
  await walkCave([-1,0],405);
  const returned = await walkCave([0,0],20);
  assert.ok(returned.grounded && returned.position[0] < -40);
  assert.equal(returned.position[1],outside.position[1]);
  console.log('The cave tour walks in from the surface, crosses the dry seam, swims and returns to daylight in MCP and Wasm.');

  init(landforms);
  const catalog = await call('create_world',{changes:landforms});
  assert.equal(wasm.max_elevation(),32787);
  for (const [x,z,level,flooded] of [[-72,42,29,true],[-137,43,43,false]]) {
    const route = tours.find(t => t.id === (flooded ? 'lake-dive' : 'lake-cave'));
    assert.deepEqual(route.save,landforms);
    const start = samePlayer(output(wasm.spawn_player(...route.position)),await call('spawn_player',{near:route.position}));
    assert.deepEqual([start.position[0],start.position[2]],route.position);
    const found = await call('find_location',{near:[x,z],radius:0,formation:'lake',water:'lake'});
    assert.equal(found.surface.lakeLevel,level);
    const tiles = await compare(found.chunk,landforms);
    const tile = tiles[(z & 7)*8+(x & 7)];
    assert.equal(tile.lakeLevel,level);
    assert.equal(tile.column.water.at(-1).top,wasm.sea_level()+level);
    assert.equal(tile.column.water.length,flooded ? 2 : 1);
    assert.equal(tile.column.top-tile.column.cavities[0].top,6);
    const stepLake = async (movement,steps,sprint=false) => {
      const state = samePlayer(output(wasm.step_player(...movement,false,sprint,steps)),
        await call('step_player',{movement,sprint,steps}));
      assert.equal(state.respawns,0);
      return state.position;
    };
    const floor = (level-48)/3;
    if (flooded) {
      await stepLake([0,-1],230);
      await stepLake([0,0],220,true);
      const below = await stepLake([0,-1],160,true);
      assert.equal(below[1],floor);
      assert.equal(Math.floor(below[2]/8),z);
      await stepLake([0,1],160,true);
      assert.ok((await stepLake([0,0],260))[1] > level/3-4.1);
    } else {
      await stepLake([-1,0],510);
      const below = await stepLake([-1,0],510);
      assert.equal(Math.floor(below[0]/8),x);
      assert.equal(below[1],floor);
      await stepLake([-1,0],120);
      assert.ok(Math.abs((await stepLake([0,0],40))[1]-(floor-4)) < .01);
    }
  }
  console.log('Sealed and flooded lake caves match in MCP and Wasm.');
  const summit = await call('find_location',{near:[266,-108],radius:0,minElevation:200});
  assert.equal(summit.surface.elevation,228);
  await compare(summit.chunk,landforms);
  const peak = summit.plot.map(p => p*8+4);
  samePlayer(output(wasm.spawn_player(...peak)),await call('spawn_player',{near:peak}));
  for (const [biome, formationId, formation, near] of [
    ['desert','high-dunes','dune',[-59,102]],
    ['desert','low-dunes','dune',[-75,111]],
    ['desert','red-gorge','canyon',[-86,102]],
    ['desert','table-rock','mesa',[-156,-95]],
    ['desert','wind-gate','arch',[-106,86]],
    ['alpine','escarpment','cliff',[290,-139]],
    ['alpine','high-spine','ridge',[276,-77]],
    ['forest','cleft','ravine',[-88,45]],
    ['forest','green-steps','terrace',[-85,55]],
  ]) {
    assert.equal(catalog.formationsByBiome[biome][formationId],formation);
    const found = await call('find_location',{biome,formationId,formation,near,radius:0});
    assert.deepEqual(found.plot,near,formationId);
    assert.equal(found.surface.formationId,formationId);
    const tiles = await compare(found.chunk,landforms);
    assert.ok(tiles.some(t => t.formationId === formationId && t.formation === formation));
    const map = await call('preview_world',{origin:near,size:[1,1]});
    assert.equal(map.formationIds[formationId],1);
    assert.equal(map.formations[formation],1);
  }
  for (const chunk of [[-14,10],[-13,10]]) {
    const result = await call('validate_world',{chunk});
    assert.ok(result.valid && result.checkedScenery >= 1, JSON.stringify(result.failures));
  }
  const gate = [-832,708];
  samePlayer(output(wasm.spawn_player(...gate)),await call('spawn_player',{near:gate}));
  const beyond = await run(108);
  assert.ok(beyond.position[2] < 688 && beyond.respawns === 0);
  console.log('All eight additional formation types and both dune IDs agree in MCP and Wasm.');
  const lake = {...nativeScale, seed:201};
  await verifyShores(lake, {ocean:[-3,-4], lake:[0,-1], river:[0,6]});
  // The bottom sand Quad at world (70, 0, -42) crosses the x=72 plot boundary.
  // Successively narrower Quads share its row, leaving part of each top exposed.
  const shore = await compare([1,-1], lake);
  for (const [x, y, width] of [[70,0,8], [72,1,6], [76,2,2]]) {
    const owner = 16 + Math.floor((x - 64) / 8);
    const sand = encodeBrickId(width, 2, 'quad', 0xf3da9f);
    assert.ok(shore[owner].layers.some(([id, dx, bottom, dz, exposed]) =>
      BigInt(id) === sand && dx === x % 8 && bottom === y && dz === 6 && exposed),
      `missing ${width}×2 sand Quad at (${x}, ${y}, -42)`);
  }
  // The rotated house at seed 201 has a single 4×4 stair support across X = −88.
  await compare([-2,0], lake);
  const stairCheck = await call('validate_world', {chunk:[-2,0]});
  assert.equal(stairCheck.checkedBuildings, 1);
  assert.ok(stairCheck.valid, JSON.stringify(stairCheck.failures));
  const houseScene = output(wasm.read_scene_chunk(-2,0,false));
  const oak = encodeBrickId(4, 4, 'full', 0x78432c, {direction:1, roughness:11});
  const supports = houseScene[20].parts.filter(([,x,y,z]) => x === 7 && y === 16 && z === 2);
  assert.equal(supports.length, 1);
  assert.equal(BigInt(supports[0][0]), oak);
  assert.equal(BigInt(supports[0][4]), 0x0e0e0e0en);
  assert.ok(!houseScene[21].parts.some(([,x,y,z]) => x === 0 && y === 16 && z === 2));
  await verifyShores(reef, {ocean:[0,-1], lake:[6,5], river:[2,-2]});
  await compare([-1,-1], reef);
  const valid = await call('validate_world', {chunk:[-1,-1]});
  assert.ok(valid.valid, JSON.stringify(valid.failures));
  samePlayer(output(wasm.spawn_player(28,-60)), await call('spawn_player',{near:[28,-60]}));
  for (const [direction, sprint, steps, depth] of [[1,false,375,3.8],[0,true,100,4.65],[0,false,220,3.9]]) {
    const heading = 145 * Math.PI / 180;
    const movement = [-Math.sin(heading)*direction, -Math.cos(heading)*direction];
    const state = samePlayer(output(wasm.step_player(...movement,false,sprint,steps)),
      await call('step_player',{movement,jump:false,sprint,steps}));
    assert.equal(state.respawns,0);
    assert.ok(state.position[1] < -depth);
    if (!direction && !sprint) assert.ok(state.position[1] > -4.1);
  }
  init();
  const result = wasm.step_player(0,0,false,false,1);
  assert.match(JSON.parse(Buffer.from(wasm.memory.buffer,result,wasm.output_len()).toString()).error,/player/i);
  console.log('Player replay matches across two boulders, signed chunk borders and a reef dive.');

  // The generated house west of the grassland spawn faces east. Interacting
  // with its door creates the first saved plan in this otherwise empty world.
  assert.deepEqual(init(meadow),meadow);
  await call('create_world', {changes:meadow});
  const house = await compare([-1,0], meadow);
  assert.equal(house.filter(t => t.feature === 'building.home--1x0').length, 9);
  const validation = await call('validate_world', {chunk:[-1,0]});
  assert.ok(validation.valid, JSON.stringify(validation.failures));
  const near = [-12,28];
  samePlayer(output(wasm.spawn_player(...near)), await call('spawn_player',{near}));
  const camera = first => output(wasm.camera_frame(first,0,0,19));
  assert.equal(camera(false).door,true);
  assert.equal(camera(false).leaves,undefined);
  const openPage = meshedPage(-4,0);
  const closed = output(wasm.toggle_door());
  assert.equal(closed.plan.open,false);
  const closedPage = meshedPage(-4,0);
  assert.ok(!openPage.instances.equals(closedPage.instances));
  assert.ok(openPage.faces.equals(closedPage.faces));
  assert.deepEqual(output(wasm.saved_buildings()), [closed]);
  await call('set_door',{id:closed.id,open:false});
  const saved = {...meadow, buildings:[closed]};
  assert.deepEqual(init(saved), saved);
  await compare([-1,0], saved);
  assert.deepEqual(closedPage,meshedPage(-4,0));
  output(wasm.spawn_player(...near));
  assert.ok(output(wasm.toggle_door()).plan.open);
  assert.deepEqual(openPage,meshedPage(-4,0));
  assert.deepEqual(output(wasm.saved_buildings()), []);
  console.log('Generated grassland house, terrain plates and door save match across MCP and Wasm.');

  assert.deepEqual(init(harbor), harbor);
  await call('create_world', {changes:harbor});
  const chunks = new Set(harbor.edits.map(e => e.plot.map(n => Math.floor(n/8)).join(',')));
  for (const key of chunks) {
    const chunk = key.split(',').map(Number);
    await compare(chunk,harbor);
    const report = await call('validate_world', {chunk});
    assert.ok(report.valid, JSON.stringify(report.failures));
  }
  // Clear the door sweep, brake in the hall, sidestep to the left-hand
  // flight and cross the landing to the middle window. Mirror for houses
  // facing the opposite side of the street.
  function houseRoute(north, approach, sprint = false) {
    const sign = north ? 1 : -1;
    return [
      {movement:[0,-sign],sprint,steps:approach}, {steps:12},
      {movement:[-sign,0],steps:56}, {steps:8},
      {movement:[0,-sign],steps:110}, {steps:8},
      {movement:[sign,0],steps:56}, {steps:8}
    ];
  }
  async function replayHouse(inputs, compareNative) {
    let state;
    for (const input of inputs) {
      const {movement = [0,0],sprint = false,steps} = input;
      state = output(wasm.step_player(...movement,false,sprint,steps));
      if (compareNative) samePlayer(state,await call('step_player',input));
      assert.ok(state.grounded && state.respawns === 0);
    }
    return state;
  }
  const route = { near:[4,36], target:[4,-5], targetY:37/3, tolerance:.01,
    inputs:houseRoute(true,115,true) };
  assert.ok((await call('check_route',route)).reached);
  const street = samePlayer(output(wasm.spawn_player(4,36)),await call('spawn_player',{near:route.near}));
  assert.equal(street.soleLift, 0);
  const chase = camera(false);
  assert.equal(chase.door,null);
  assert.ok(chase.frame.showAvatar && chase.frame.eye[2] > 36);
  verifyStepCamera(await run(86), await run(1));
  assert.equal((await run(9)).soleLift, 0); // Smooth threshold
  await run(route.inputs[0].steps - 96); // Finish the approach after the camera checks.
  const landing = await replayHouse(route.inputs.slice(1),true);
  assert.equal(landing.soleLift, 0);
  assert.ok(Math.abs(landing.position[0] - 4) < 1e-8);
  assert.deepEqual(landing.position.slice(1),[37/3,-5]);
  const first = camera(true).frame;
  assert.equal(first.showAvatar,false);
  assert.deepEqual(first.eye,[landing.position[0],37/3+4.65,-5]);
  assert.ok(first.target[2] < first.eye[2]);
  verifyChase(output(wasm.spawn_player(4,20)).position);
  assert.equal(camera(false).door,true);
  assert.equal(camera(false).leaves,undefined);
  const front = output(wasm.toggle_door());
  assert.equal(front.plan.open,false);
  assert.equal(camera(false).door,false);
  assert.equal(camera(false).leaves,undefined);
  for (const leaf of [1,2]) {
    assert.throws(() => output(wasm.toggle_door_leaf(leaf,false)),/single door/);
  }
  const withEntrance = house => ({...harbor,buildings:harbor.buildings.map(b=>b.id===house.id ? house : b)});
  await call('set_door',{id:front.id,open:false});
  await compare([0,0],withEntrance(front));
  assert.equal((await call('check_route',route)).reached,false);
  samePlayer(output(wasm.spawn_player(4,36)),await call('spawn_player',{near:route.near}));
  assert.ok(Math.abs((await run(210)).position[2]-15.64)<1e-6);
  assert.equal(output(wasm.toggle_door()).plan.open,true);
  const reopened = await replayHouse(houseRoute(true,28,true),false);
  assert.deepEqual(reopened.position,landing.position);
  console.log('Harbor Row validates and the upstairs view, four-chunk house and working door match the native route.');

  // Explicit double doors still expose a button for each independently moving leaf.
  const pair = withEntrance({...front,plan:{...front.plan,doorLayout:'double'}});
  assert.deepEqual(init(pair),pair);
  await call('create_world',{changes:pair});
  output(wasm.spawn_player(4,20));
  assert.deepEqual(camera(false).leaves,[false,false]);
  const half = output(wasm.toggle_door_leaf(2,true));
  assert.equal(half.plan.rightDoor.outward,true);
  assert.deepEqual(camera(false).leaves,[false,true]);
  await call('set_door',{id:front.id,leaf:'right',open:true,outward:true});
  await compare([0,0],withEntrance(half));
  output(wasm.toggle_door_leaf(2,false));
  assert.deepEqual(camera(false).leaves,[false,false]);
  await call('set_door',{id:front.id,open:false,outward:false});
  await compare([0,0],pair);

  await call('create_world',{changes:harbor});
  // Check all nine frontages from the streets, including rotated shops
  // and tower entrances centered on a plot boundary.
  for (const {id,plot:[x,z],plan} of harbor.buildings) {
    if (!plan.open) await call('set_door',{id,open:true});
    const tower = plan.kind === 'tower';
    const depth = plan.kind === 'house' ? 24 : 16;
    const north = plan.direction === 0;
    const center = 8*x + (tower ? 8 : 12);
    const near = [center-(tower ? 1.75 : 0),8*z+(north ? depth+4 : -4)];
    const target = [center,8*z+(north ? 3 : depth-3)];
    const inputs = plan.kind === 'house' ? houseRoute(north,76) : [];
    if (tower) inputs.push({movement:[1,0],steps:12},{steps:8});
    if (plan.kind !== 'house') inputs.push({movement:[0,north ? -1 : 1],steps:210});
    const result = await call('check_route',{near,target,targetY:37/3,tolerance:.15,inputs});
    assert.deepEqual(result.start.position,[near[0],10/3,near[1]],id+' approach');
    assert.ok(result.reached,id+' upper floor');
    if (tower) {
      // The return flight is on the west side and climbs south.
      inputs.push({steps:8},{movement:[-1,0],steps:28},{steps:8},{movement:[0,1],steps:75});
      const roof = await call('check_route',{near,target:[center-4,8*z+11],targetY:61/3,tolerance:.3,inputs});
      assert.ok(roof.reached,id+' battlements');
    }
  }
  console.log('All nine street entrances, upper floors and both tower staircases are accessible.');
} finally {
  server.stdin.end();
}
