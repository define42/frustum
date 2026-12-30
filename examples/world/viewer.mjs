import * as THREE from 'three';

const $ = id => document.getElementById(id);
const canvas = $('scene');
const clamp = THREE.MathUtils.clamp;
const rad = Math.PI / 180;
const parseBytes = s => Uint8Array.from(atob(s), c => c.charCodeAt(0));
const cache = new Map(), designs = new Map(), meshes = new Map();
const view = { x: 4, z: 4, yaw: 25, pitch: 42, span: 215 };
const home = { ...view };
const overview = () => $('mapView').getAttribute('aria-pressed') === 'true';
const decoder = new TextDecoder();
let api, pack, renderer, anchor, current, previousView, message;
let width, height, dirty = true;
const scene = new THREE.Scene();
const camera = new THREE.OrthographicCamera(-1, 1, 1, -1, 1, 1400);
const perspective = new THREE.PerspectiveCamera(62,1,.08,165);
const haze = new THREE.Fog(0xcde6ef,56,128);
// The sky follows the camera. Blend into the same horizon as distant terrain.
const sky = new THREE.Mesh(new THREE.SphereGeometry(150,32,16), new THREE.ShaderMaterial({
  uniforms: { horizon: { value:haze.color }, zenith:{value:new THREE.Color(0x519ce6)} },
  side:THREE.BackSide, depthWrite:false,
  vertexShader:`varying vec3 direction;
    void main() {
      direction = position;
      gl_Position = projectionMatrix * modelViewMatrix * vec4(position,1.);
    }`,
  fragmentShader:`varying vec3 direction;
    uniform vec3 horizon, zenith;
    void main() {
      vec3 v = normalize(direction);
      vec3 tint = mix(horizon,zenith,smoothstep(-.05,.72,v.y));
      gl_FragColor = vec4(tint,1.);
      #include <colorspace_fragment>
    }`
}));
sky.renderOrder = 1;
scene.add(sky);
const sun = new THREE.DirectionalLight(0xffefd7, 2.15);
const white = new THREE.MeshStandardMaterial({ roughness: .78 });
const terrain = new THREE.MeshStandardMaterial({ roughness: .84 });
const footShadow = new THREE.Vector3(0,-100,0);
white.onBeforeCompile = shader => {
  // Project a soft contact shadow onto the actual surfaces below the boots.
  // This uniform moves every frame without re-baking the sun shadow map.
  shader.uniforms.footShadow = { value: footShadow };
  shader.vertexShader = 'varying vec3 vSurface;\n' + shader.vertexShader.replace(
    '#include <begin_vertex>', `#include <begin_vertex>
      vSurface = (instanceMatrix * vec4(position,1.)).xyz;`);
  shader.fragmentShader = 'varying vec3 vSurface; uniform vec3 footShadow;\n' + shader.fragmentShader.replace(
    '#include <color_fragment>', `#include <color_fragment>
      float gap = footShadow.y - vSurface.y;
      if (gap > -.12 && gap < 6.) {
        vec2 delta = vSurface.xz - footShadow.xz - vec2(.45,-.35) * (gap + .6);
        float shade = 1. - smoothstep(.5, 2.3 + .24*gap, length(delta*vec2(.9,1.15)));
        diffuseColor.rgb *= 1. - .48 * shade * (1.-gap/6.);
      }`);
};
const box = new THREE.BoxGeometry(1, 1, 1).translate(.5, .5, .5);

function notify(text, transient = true) {
  clearTimeout(message);
  $('status').textContent = text;
  $('status').hidden = false;
  if (transient) message = setTimeout(() => { $('status').hidden = true; }, 3200);
}

// Input and output use linear memory owned by Rust. Read before calling back into Wasm.
function read(ptr) {
  const value = JSON.parse(decoder.decode(new Uint8Array(api.memory.buffer, ptr, api.output_len())));
  if (value.error) throw new Error(value.error);
  return value;
}

function loadRegion(seed, changes) {
  const save = changes ? new TextEncoder().encode(JSON.stringify(changes)) : new Uint8Array();
  const ptr = api.reserve_input(pack.length + save.length);
  if (!ptr) throw new Error('Content is too large');
  const bytes = new Uint8Array(api.memory.buffer, ptr, pack.length + save.length);
  bytes.set(pack);
  bytes.set(save, pack.length);
  current = read(api.init_world(seed, pack.length));
  cache.clear();
  anchor = null;
  dirty = true;
}

function openWorld(seed, changes) {
  loadRegion(seed, changes);
  leaveWalk();
  paused = null;
  document.querySelector('.brand span').textContent = current.buildings?.some(b=>b.id==='harbor-house') ? 'Harbor Row' : 'World explorer';
  $('seed').value = current.seed;
  updateInput();
  reset();
  if (current.edits.length || current.buildings?.length) {
    const edits = [...current.edits,...(current.buildings ?? [])];
    const midpoint = [0,1].map(axis => {
      const positions = edits.map(e => e.plot[axis]);
      const low = Math.min(...positions), high = Math.max(...positions);
      return Math.floor((low+high)/2);
    });
    const spread = Math.max(...edits.flatMap(e => e.plot.map((p,i) => Math.abs(p-midpoint[i]))));
    jump(...(spread > 13 ? edits[0].plot : midpoint));
    view.span = clamp((spread*2+4)*8*Math.max(1, innerHeight/innerWidth), 50, 215);
  }
  $('status').hidden = true;
}

// The box shader depicts the horizontal courses of a solid brick column.
// At a distance, tiny raised squares replace the individual stud triangles.
terrain.onBeforeCompile = shader => {
  shader.vertexShader = 'varying vec3 vGrid; varying float vUp;\n' + shader.vertexShader
    .replace('#include <begin_vertex>', `#include <begin_vertex>
      vGrid = (instanceMatrix * vec4(position, 1.)).xyz;
      vUp = normal.y;`);
  shader.fragmentShader = 'varying vec3 vGrid; varying float vUp;\n' + shader.fragmentShader
    .replace('#include <color_fragment>', `#include <color_fragment>
      if (vUp > 0.9) {
        vec2 st = fract(vGrid.xz) - .5;
        float px = max(.001, max(fwidth(vGrid.x), fwidth(vGrid.z)));
        float surface = max(abs(st.x),abs(st.y));
        float dotMask = 1. - smoothstep(.29 - px*.5, .29 + px*.5, surface);
        float relief = clamp((st.y - st.x)*2.5,-1.,1.);
        diffuseColor.rgb *= 1. + (.09 - .29*relief)*dotMask*(1.-smoothstep(.15,.55,px));
        vec2 edge = abs(fract(vGrid.xz/8.)-.5)*8.;
        diffuseColor.rgb *= 1.-.14*smoothstep(3.92-px*.4,4.,max(edge.x,edge.y));
      } else {
        float seam = abs(fract((vGrid.y*3.+1.)/4.+.5)-.5);
        diffuseColor.rgb *= .91 - .13*(1.-smoothstep(.0,.075,seam));
      }`);
};

function design(hex) {
  if (designs.has(hex)) return designs.get(hex);
  const id = BigInt(hex);
  const field = (bit, mask) => Number((id >> BigInt(bit)) & BigInt(mask));
  const channel = bit => Math.round(field(bit, 63) * 255 / 63);
  const color = new THREE.Color((channel(28) << 16) | (channel(22) << 8) | channel(16));
  const size = [1 + field(0, 31), field(10, 1) ? 1/3 : 4/3, 1 + field(5, 31)];
  if (field(45, 1)) [size[0], size[2]] = [size[2], size[0]];
  const info = { id, color, size, shape: field(34, 63) };
  designs.set(hex, info);
  return info;
}

const meshesByDesign = new Map();
function geometry(info) {
  // A change in paint does not require a separate instanced draw call.
  const key = info.id & ~(0x3ffffn << 16n);
  if (meshesByDesign.has(key)) return meshesByDesign.get(key);
  const ptr = api.read_mesh(info.id);
  const bytes = new Uint8Array(api.memory.buffer, ptr, api.output_len()).slice();
  if (!bytes.length || bytes.length % 72 !== 0) throw new Error('Invalid brick mesh');
  const buffer = new THREE.InterleavedBuffer(new Float32Array(bytes.buffer), 6);
  const mesh = new THREE.BufferGeometry();
  mesh.setAttribute('position', new THREE.InterleavedBufferAttribute(buffer, 3, 0));
  mesh.setAttribute('normal', new THREE.InterleavedBufferAttribute(buffer, 3, 3));
  meshesByDesign.set(key,mesh);
  return mesh;
}

function initRenderer() {
  renderer = new THREE.WebGLRenderer({ canvas, antialias: true, alpha: false });
  renderer.setClearColor(0x9bc4cd);
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = THREE.PCFSoftShadowMap;
  renderer.shadowMap.autoUpdate = false;
  scene.add(new THREE.HemisphereLight(0xfffeff, 0xd1dfed, 1.65), sun, sun.target);
  sun.castShadow = true;
  sun.shadow.mapSize.set(2048, 2048);
  sun.shadow.normalBias = .12;
  sun.shadow.bias = -.00024;
  sun.shadow.camera.near = 10;
  sun.shadow.camera.far = 1000;
  resize();
}

function resize() {
  renderer.setPixelRatio(Math.min(2, devicePixelRatio));
  renderer.setSize(innerWidth, innerHeight, false);
  dirty = true;
}

function tile(x, z) {
  const cx = Math.floor(x / 8), cz = Math.floor(z / 8);
  return cache.get(cx + ',' + cz)?.tiles[(z - cz*8)*8 + (x - cx*8)];
}

function topColor(tile) {
  const color = design(tile.ground).color.clone();
  const gain = tile.water ? { ocean: .86, lake: 1.16, river: 1.35 }[tile.water]
    : .91 + .14 * Math.sin(tile.elevation * .18);
  return color.multiplyScalar(gain);
}

// Keep only the rectangle around the camera. Rebase coordinates at every chunk
// boundary so a far-away world still uses small, precise float32 translations.
function stream(cx, cz, radius, lod) {
  const group = new Map(), live = new Set();
  const matrix = new THREE.Matrix4();
  // Base LOD on chunk center to avoid changing detail depending on travel direction.
  const eyeX = 32, eyeZ = 32;
  let bricks = 0;
  const instance = (shape, color, x, y, z, w = 1, h = 1, d = 1) => {
    // At walking distance most studs are outside the view. Batch detailed
    // meshes in 16-stud squares so Three can cull them independently.
    const local = lod === 3 && shape !== 'ground' && shape !== box;
    const key = local ? [shape.id,x >> 4,z >> 4].join() : shape;
    if (!group.has(key)) group.set(key, { shape, list:[] });
    group.get(key).list.push([color,x,y,z,w,h,d]);
  };
  for (let dz = -radius; dz <= radius; dz++) {
    for (let dx = -radius; dx <= radius; dx++) {
      const x = cx + dx, z = cz + dz;
      if (x < -268435456 || z < -268435456 || x > 268435455 || z > 268435455) continue;
      const key = x + ',' + z;
      live.add(key);
      if (!cache.has(key)) cache.set(key, { x, z, tiles: read(api.read_chunk(x, z)) });
      const { tiles } = cache.get(key);
      for (let i = 0; i < tiles.length; i++) {
        const t = tiles[i];
        bricks += t.count;
        const u = dx*64 + (i%8)*8, v = dz*64 + Math.floor(i/8)*8;
        const distance = Math.hypot(u + 4 - eyeX, v + 4 - eyeZ);
        const exact = lod >= 2 && distance < 84;
        const covered = t.feature?.startsWith('building.') || t.feature?.startsWith('paving.');
        const plate = exact && !covered && (lod !== 3 || !t.water || distance < 54);
        const color = topColor(t);
        if (!plate || t.elevation > 0) {
          instance('ground', color, u, -1/3, v, 8, (t.elevation + (plate ? 0 : 1))/3, 8);
        }
        if (plate) instance(geometry(design(t.ground)), color, u, (t.elevation-1)/3, v);
        for (const [hex, px, py, pz] of t.parts) {
          const info = design(hex);
          const detailed = exact || info.shape === 42 || (info.shape > 0 && distance < (lod === 3 ? 100 : lod ? 205 : 145));
          if (detailed && !(covered && info.shape === 3)) instance(geometry(info), info.color, dx*64+px, py/3, dz*64+pz);
          else instance(box, info.color, dx*64+px, py/3, dz*64+pz, ...info.size);
        }
      }
    }
  }
  for (const key of cache.keys()) if (!live.has(key)) cache.delete(key);
  for (const [key, mesh] of meshes) {
    if (!group.has(key) || mesh.instanceMatrix.count < group.get(key).list.length) {
      scene.remove(mesh);
      mesh.dispose();
      meshes.delete(key);
    }
  }
  for (const [key, { shape, list }] of group) {
    const isGround = shape === 'ground';
    if (!meshes.has(key)) {
      const mesh = new THREE.InstancedMesh(isGround ? box : shape, isGround ? terrain : white, Math.ceil(list.length * 1.35));
      mesh.castShadow = mesh.receiveShadow = true;
      meshes.set(key, mesh);
      scene.add(mesh);
    }
    const mesh = meshes.get(key);
    mesh.count = list.length;
    list.forEach(([color,x,y,z,w,h,d], i) => {
      mesh.setMatrixAt(i, matrix.makeScale(w,h,d).setPosition(x,y,z));
      mesh.setColorAt(i, color);
    });
    mesh.instanceMatrix.needsUpdate = mesh.instanceColor.needsUpdate = true;
    mesh.computeBoundingSphere();
  }
  const extent = lod >= 2 ? 110 : lod === 1 ? 220 : 320;
  Object.assign(sun.shadow.camera, { left: -extent, right: extent, top: extent, bottom: -extent });
  sun.shadow.camera.updateProjectionMatrix();
  sun.position.set(-185, 325, 145);
  renderer.shadowMap.needsUpdate = true;
  anchor = { cx, cz, radius, lod };
  $('stats').textContent = bricks.toLocaleString('en-US') + ' bricks · ' + cache.size + ' chunks';
}

function location(x, z, yaw) {
  const plot = tile(x,z);
  if (!plot) return;
  const name = plot.water || plot.biome;
  const site = plot.feature?.startsWith('building.') ? plot.feature.slice('building.'.length)
    : { 'paving.square':'Market Square', 'paving.road':'High Street','paving.path':'Footpath' }[plot.feature];
  $('biome').textContent = site ? site.replaceAll(/[-_]/g,' ').replace(/\b\w/g,l=>l.toUpperCase()) : name[0].toUpperCase()+name.slice(1);
  $('coords').textContent = 'Plot ' + x + ', ' + z;
  $('height').textContent = player ? player.position[1].toFixed(1) + ' studs · ' +
    (player.grounded ? 'Grounded' : 'Airborne') : 'Height ' + plot.elevation + ' quads';
  const marker = [x,z,yaw].join();
  if (anchor.marker === marker) return;
  anchor.marker = marker;
  const ctx = $('radar').getContext('2d');
  ctx.fillStyle = '#283b3d';
  ctx.fillRect(0,0,216,216);
  const scale = 216 / Math.min(37, 16*anchor.radius+1);
  ctx.save();
  ctx.translate(108,108);
  ctx.scale(scale,scale);
  for (let i=-18; i<=18;i++) for (let j=-18;j<=18;j++) {
    const t = tile(x+i,z+j);
    if (!t) continue;
    const c = t.feature?.startsWith('building.') ? new THREE.Color(0xd0784d) :
      t.feature?.startsWith('paving.') ? new THREE.Color(0xf4ddae) : topColor(t).multiplyScalar(.82+t.elevation/280);
    ctx.fillStyle = c.getStyle();
    ctx.fillRect(i-.5,j-.5,1.08,1.08);
  }
  ctx.restore();
  ctx.save();
  ctx.translate(108,108);
  ctx.rotate(-yaw);
  ctx.fillStyle = '#fff';
  ctx.strokeStyle = '#1b292f';
  ctx.lineWidth = 3;
  ctx.beginPath();
  ctx.moveTo(0,-18); ctx.lineTo(13,13); ctx.lineTo(0,7); ctx.lineTo(-13,13); ctx.closePath();
  ctx.fill(); ctx.stroke();
  ctx.restore();
  $('compass').firstElementChild.style.transform = 'rotate(' + view.yaw + 'deg)';
}

function draw() {
  const aspect = innerWidth / innerHeight;
  width = view.span * Math.min(aspect,1);
  height = width / aspect;
  const yaw = view.yaw*rad, pitch = view.pitch*rad;
  const cx = Math.floor(view.x/64), cz = Math.floor(view.z/64);
  const reach = player ? 0 : Math.hypot(width/2, height/(2*Math.sin(pitch))+48/Math.tan(pitch));
  const radius = player ? 2 : clamp(Math.ceil(reach/64 + .5), 1, 7);
  const lod = player ? 3 : view.span < 93 ? 2 : view.span < 280 ? 1 : 0;
  online?.view(player ? null : [cx,cz], radius);
  if (!anchor || cx !== anchor.cx || cz !== anchor.cz || radius !== anchor.radius || lod !== anchor.lod) {
    stream(cx,cz,radius,lod);
  }
  const x = Math.floor(view.x/8), z = Math.floor(view.z/8);
  scene.fog = player ? haze : null;
  scene.background = player ? haze.color : null;
  sky.visible = Boolean(player);
  if (player) {
    followPlayer(cx,cz,aspect);
    sky.position.copy(perspective.position);
    renderer.render(scene,perspective);
  } else {
    const focus = new THREE.Vector3(view.x - cx*64, tile(x,z).elevation/3, view.z - cz*64);
    camera.position.set(Math.sin(yaw)*Math.cos(pitch), Math.sin(pitch), Math.cos(yaw)*Math.cos(pitch));
    camera.position.multiplyScalar(655).add(focus);
    camera.lookAt(focus);
    Object.assign(camera, { left: -width/2, right: width/2, top: height/2, bottom: -height/2 });
    camera.updateProjectionMatrix();
    renderer.render(scene,camera);
  }
  location(x,z,yaw);
  dirty = false;
}

const keys = new Set(), pointers = new Map();
const edge = 2 ** 31 * 8;
let clickAt, lastFrame;
function jump(x,z) {
  leaveWalk();
  view.x = clamp(x*8 + 4, -edge, edge-1);
  view.z = clamp(z*8 + 4, -edge, edge-1);
  dirty = true;
}

function reset() {
  Object.assign(view,home);
  $('mapView').setAttribute('aria-pressed','false');
  dirty = true;
}

function pan(right, down) {
  const c = Math.cos(view.yaw*rad), s = Math.sin(view.yaw*rad);
  view.x = clamp(view.x + c*right + s*down, -edge, edge-1);
  view.z = clamp(view.z - s*right + c*down, -edge, edge-1);
  dirty = true;
}

function zoom(factor) {
  if (player) {
    if (firstPerson) lens = clamp(lens*factor,.5,1.15);
    else armLength = clamp(armLength * factor, 7,32);
  } else view.span = clamp(view.span * factor, 24, 320);
  dirty = true;
}

function tap(e) {
  // Pick the terrain columns directly, independent of the current level of detail.
  const mouse = new THREE.Vector2(2*e.clientX/innerWidth - 1, 1 - 2*e.clientY/innerHeight);
  const ray = new THREE.Raycaster();
  ray.setFromCamera(mouse,camera);
  const bounds = new THREE.Box3();
  const point = new THREE.Vector3();
  let closest = Infinity, plot;
  for (const chunk of cache.values()) {
    chunk.tiles.forEach((t, i) => {
      const px = chunk.x*8 + i%8, pz = chunk.z*8 + Math.floor(i/8);
      const x = (px - anchor.cx*8)*8, z = (pz - anchor.cz*8)*8;
      bounds.min.set(x,-1/3,z);
      bounds.max.set(x+8,t.elevation/3,z+8);
      if (ray.ray.intersectBox(bounds,point)) {
        const d = ray.ray.origin.distanceToSquared(point);
        if (d < closest) {
          closest = d;
          plot = [px,pz];
        }
      }
    });
  }
  if (plot) jump(...plot);
}

function gesture() {
  const [a,b] = pointers.values();
  if (!b) return a;
  return {x:(a.x+b.x)/2, y:(a.y+b.y)/2, gap:Math.max(1,Math.hypot(a.x-b.x,a.y-b.y))};
}

canvas.oncontextmenu = e => e.preventDefault();
canvas.onpointerdown = e => {
  canvas.focus();
  canvas.setPointerCapture(e.pointerId);
  pointers.set(e.pointerId,{ x:e.clientX, y:e.clientY });
  clickAt = pointers.size === 1 && e.button === 0 ? [e.clientX,e.clientY] : null;
};
canvas.onpointermove = e => {
  if (!pointers.has(e.pointerId)) return;
  const before = gesture();
  pointers.set(e.pointerId,{x:e.clientX,y:e.clientY});
  if (clickAt && Math.hypot(e.clientX-clickAt[0], e.clientY-clickAt[1]) > 4) clickAt = null;
  const after = gesture();
  const dx = after.x - before.x, dy = after.y - before.y;
  if (player && after.gap) {
    zoom(before.gap/after.gap);
  } else if (player) {
    turnCamera(dx,dy);
  } else if (pointers.size > 1 || e.buttons !== 1 || e.shiftKey || overview()) {
    pan(-dx*width/innerWidth,-dy*height/innerHeight/Math.sin(view.pitch*rad));
    if (after.gap) zoom(before.gap/after.gap);
  } else {
    view.yaw = (view.yaw - dx*.32) % 360;
    view.pitch = clamp(view.pitch + dy*.25, 30, 78);
    dirty = true;
  }
};
canvas.onpointerup = e => {
  pointers.delete(e.pointerId);
  if (!player && clickAt && anchor) tap(e);
  clickAt = null;
};
canvas.onlostpointercapture = e => pointers.delete(e.pointerId);
canvas.onwheel = e => {
  e.preventDefault();
  zoom(Math.exp(clamp(e.deltaY * (e.deltaMode ? .035 : .0013),-.4,.4)));
};
$('mapView').onclick = () => {
  if (!overview()) {
    previousView = { span:view.span, yaw:view.yaw, pitch:view.pitch };
    Object.assign(view,{ span:320, yaw:0, pitch:89.99 });
  } else Object.assign(view,previousView);
  $('mapView').setAttribute('aria-pressed',String(!overview()));
  dirty = true;
};
$('plus').onclick = () => zoom(.72);
$('minus').onclick = () => zoom(1/.72);
$('reset').onclick = () => player ? respawn() : reset();
$('compass').onclick = () => { view.yaw = 0; dirty = true; };
$('full').hidden = !document.fullscreenEnabled;
$('full').onclick = async () => {
  try {
    if (document.fullscreenElement) await document.exitFullscreen();
    else await document.documentElement.requestFullscreen();
  } catch (e) { notify(e.message); }
};
$('help').onclick = () => {
  $('x').value = Math.floor(view.x/8);
  $('z').value = Math.floor(view.z/8);
  releaseControls();
  $('guide').showModal();
};
$('jump').onsubmit = e => {
  e.preventDefault();
  jump($('x').valueAsNumber,$('z').valueAsNumber);
  $('guide').close();
};
$('close').onclick = () => $('guide').close();
$('load').onclick = () => $('save').click();
$('save').onchange = async () => {
  const file = $('save').files[0];
  if (!file) return;
  $('guide').close();
  try {
    if (file.size > 2*1024*1024) throw new Error('Save exceeds 2 MiB');
    const data = JSON.parse(await file.text());
    if (!data || typeof data !== 'object') throw new Error('Expected a world save');
    openWorld(0, data.changes ?? data);
    const n = current.edits.length, b = current.buildings?.length ?? 0;
    notify('Loaded ' + n + (n === 1 ? ' plot edit' : ' plot edits') +
      (b ? ' and ' + b + (b === 1 ? ' building' : ' buildings') : ''));
  } catch (e) { notify('Cannot load save. ' + e.message); }
  $('save').value = '';
};
function updateInput() {
  const seed = $('seed');
  seed.style.width = Math.max(5,seed.value.length+.4) + 'ch';
  seed.setCustomValidity(+seed.value > 4294967295 ? 'Use a seed between 0 and 4294967295.' : '');
  $('shuffle').title = $('shuffle').ariaLabel = +seed.value === current.seed ? 'Random seed' : 'Apply seed';
}
$('seed').oninput = updateInput;
$('seed').onkeydown = event => {
  if (event.key === 'Enter') {
    event.preventDefault();
    $('seedForm').requestSubmit();
  }
};
$('seedForm').onsubmit = e => {
  e.preventDefault();
  let seed = Number($('seed').value);
  if (seed === current.seed && e.submitter) seed = crypto.getRandomValues(new Uint32Array(1))[0];
  openWorld(seed);
  canvas.focus();
};
addEventListener('keydown', e => {
  if (e.target.tagName === 'INPUT' || $('guide').open || e.ctrlKey || e.metaKey || e.altKey) return;
  const key = e.key.toLowerCase();
  walkKeys(e,key);
  if (['a','d','w','s','arrowleft','arrowup','arrowright','arrowdown'].includes(key)) {
    e.preventDefault();
    keys.add(key);
  }
  if (key === '+' || key === '=') zoom(.85);
  if (key === '-') zoom(1/.85);
});
addEventListener('keyup', e => keys.delete(e.key.toLowerCase()));
addEventListener('blur', releaseControls);
addEventListener('resize', () => { if (renderer) resize(); });

function frame(time) {
  const elapsed = Math.min(.15, (time - (lastFrame || time))/1000);
  lastFrame = time;
  const held = (a,b) => Number(keys.has(a) || keys.has(b));
  const right = held('d','arrowright')-held('a','arrowleft');
  const down = held('s','arrowdown')-held('w','arrowup');
  if (player) advancePlayer(elapsed,time,right,down);
  else if (right || down) {
    const speed = view.span * Math.min(.09,elapsed) * .55;
    pan(right*speed,down*speed);
  }
  if (online?.crowd.draw(Math.floor(view.x/64),Math.floor(view.z/64),time)) dirty = true;
  if (dirty && current) draw();
  requestAnimationFrame(frame);
}

try {
  const payload = JSON.parse($('assets').textContent);
  pack = parseBytes(payload.pack);
  api = (await WebAssembly.instantiate(parseBytes(payload.wasm))).instance.exports;
  initRenderer();
  if (document.documentElement.hasAttribute('data-multiplayer')) {
    setupWalking();
    online = connectMultiplayer();
  } else {
    startOffline(payload);
  }
  frame(0);
} catch (e) {
  console.error(e);
  notify('Unable to open the world. ' + e.message, false);
}

function startOffline(payload) {
  if (payload.village) {
    $('village').hidden = false;
    $('village').onclick = () => {
      $('guide').close();
      openWorld(0, payload.village);
    };
  }
  setupWalking(payload.trail,payload.harbor);
  const harbor = window.location.hash === '#village' && payload.harbor;
  const trail = window.location.hash === '#walk' && payload.trail;
  openWorld(17427, harbor || trail || (window.location.hash === '#riverbank' ? payload.village : null));
  if (harbor) enterWalk(4,36);
  if (trail) enterWalk(4,4);
}
