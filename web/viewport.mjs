import { ellipseDistance, lightReflective, lightPlastic, roundCell, roundMask, showTriangleEdges } from "./studio-material.mjs";
import * as T from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { TILE } from '../src/brick-id.mjs';
import { createFrustumBrickGeometry } from '../src/frustum-brick.mjs';

function highlightEdges({ geometry, round, arch, body }, { studsX, studsZ, geometry: { pitch } }) {
  // The walls and inclines trace every rim. Including flat strips would make
  // EdgesGeometry highlight their unmatched T-junctions as well.
  const { position, normal } = geometry.attributes;
  const walls = new T.BufferGeometry().setAttribute('position', position);
  const indices = [];
  for (let i = 0; i < position.count; i += 3) {
    if (normal.getX(i) || normal.getZ(i)) indices.push(i, i + 1, i + 2);
  }
  walls.setIndex(indices);
  const edges = new T.EdgesGeometry(walls, 8);
  if (round || arch) {
    // At the narrow ends of an ellipse adjacent facets can exceed 8°.
    // Keep the rim highlights without drawing seams down the curved wall.
    const lines = edges.attributes.position, visible = [];
    const offset = (v, cells) => Math.abs((v / pitch + cells / 2) % 1 - .5) * pitch;
    for (let i = 0; i < lines.count; i += 2) {
      const a = lines.getY(i), b = lines.getY(i+1);
      if (round && a !== b && Math.max(a,b) <= Math.fround(body)) {
        // Below the shoulder, keep the corners of square cuts and sockets.
        const d = Math.max(offset(lines.getX(i), studsX), offset(lines.getZ(i), studsZ));
        if (Math.max(a,b) === Math.fround(body) || d > round.partialPocketSize / 2 + pitch * 1e-5) continue;
      }
      if (arch && a === b && a > 0 && a <= Math.fround(arch.rise) && lines.getX(i) === lines.getX(i+1) &&
          Math.abs(lines.getX(i)) < arch.radiusX) continue;
      visible.push(i,i+1);
    }
    edges.setIndex(visible);
  }
  return edges;
}

// A small HDR studio, built locally so reflections also work without a network.
function studio(renderer) {
  const w = 512, h = 256;
  const pixels = new Float32Array(w * h * 4);
  const panel = (u, v, a, b) => Math.exp(-((u / a) ** 8) - (v / b) ** 8);
  for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) {
    const lat = (j / h - 0.5) * Math.PI, lon = (i / w - 0.5) * 2 * Math.PI;
    const x = Math.cos(lat) * Math.cos(lon), y = Math.sin(lat), z = Math.cos(lat) * Math.sin(lon);
    let L = .09 + .12 * (1 + y);
    if (x > 0) L += 2.2 * panel(z + .4, y - .69, .77, .23) + 8 * panel(z + .7, y, .06, .87);
    if (x < 0) L += 3.6 * panel(z + .64, y + .41, .15, .55) + 4.0 * panel(z - .33, y - .6, .36, .12);
    if (z > 0) L += 5.5 * panel(x - .46, y - .22, .09, .84);
    if (z < 0) L += 3 * panel(x + .47, y - .18, .24, .38);
    L += 1.8 * panel(x, z, .33, .85) * Math.max(y, 0);
    pixels.set([L, L * .974, L * .97, 1], (j * w + i) * 4);
  }
  const hdr = new T.DataTexture(pixels, w, h, T.RGBAFormat, T.FloatType);
  hdr.mapping = T.EquirectangularReflectionMapping;
  hdr.needsUpdate = true;
  const converter = new T.PMREMGenerator(renderer);
  const map = converter.fromEquirectangular(hdr);
  converter.dispose();
  hdr.dispose();
  return map.texture;
}

function backdrop() {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 512;
  const ctx = canvas.getContext('2d');
  const texture = new T.CanvasTexture(canvas);
  texture.colorSpace = T.SRGBColorSpace;
  function set(style) {
    const [center, edge] = {
      Slate: ['#303744', '#16191f'], Light: ['#ffffff', '#c4cbd7'], Black: ['#191a1e', '#060709'],
    }[style];
    const g = ctx.createRadialGradient(246, 202, 0, 256, 235, 353);
    g.addColorStop(0, center);
    g.addColorStop(1, edge);
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, 512, 512);
    texture.needsUpdate = true;
  }
  set('Slate');
  return { texture, set };
}

// Fade the work plane at the horizon, keep grid lines about one pixel wide,
// and hide it altogether when inspecting the pockets from below.
function workplane() {
  const material = new T.ShaderMaterial({
    transparent: true, depthWrite: false,
    uniforms: {
      halfSize: { value: new T.Vector2() }, scale: { value: 1 }, pitch: { value: 10 },
      baseCenter: { value: new T.Vector2() }, innerBase: { value: false }, roundCell: { value: new T.Vector4() },
      tunnel: { value: new T.Vector2() },
      grid: { value: 1 }, alpha: { value: 1 }, light: { value: 0 }, fade: { value: 1 },
    },
    vertexShader: `
      varying vec2 floorPos;
      void main(){
        vec4 world = modelMatrix * vec4(position,1.);
        floorPos = world.xz;
        gl_Position = projectionMatrix * viewMatrix * world;
      }`,
    fragmentShader: `
      varying vec2 floorPos;
      uniform vec2 halfSize, baseCenter, tunnel;
      uniform bool innerBase;
      uniform float scale, pitch, grid, alpha, light, fade;
      ${ellipseDistance}
      ${roundMask}
      float baseDistance(vec2 p) {
        if (roundCell.y > 0.) {
          float rim = ellipseDistance(p, halfSize);
          // A partial pocket lifts the rim away from the workplane.
          vec2 cell = cellOffset(p, halfSize, pitch);
          if (roundCell.z > 0. && !hasConnector(p - cell, halfSize)) {
            rim = max(rim, roundCell.z - max(abs(cell.x), abs(cell.y)));
          }
          return max(rim, 0.);
        }
        // An arch casts a contact shadow only under its two feet.
        vec2 corner = max(max(abs(p - baseCenter) - halfSize, tunnel - abs(p)), vec2(0.));
        if (!innerBase) return length(corner);
        // Each arm of the L extends the flat corner across one full axis.
        vec2 outer = max(abs(p) - halfSize - abs(baseCenter), vec2(0.));
        return min(length(vec2(outer.x, corner.y)), length(vec2(corner.x, outer.y)));
      }
      float gridline(vec2 uv) {
        vec2 w = max(fwidth(uv),vec2(.0001));
        vec2 d = abs(fract(uv-.5)-.5)/w;
        return (1.-smoothstep(.06, .9, min(d.x,d.y))) * (1.-smoothstep(.3,.8,max(w.x,w.y)));
      }
      void main() {
        vec2 p = floorPos;
        float falloff = exp(-1.35*pow(length(p)/scale,2.0));
        float lines = gridline(p/pitch) * .10 + gridline(p/(5.*pitch)) * .055;
        float nearD = baseDistance(p);
        float farD = baseDistance(p-vec2(.062,.04)*scale);
        float shade = (.44*exp(-nearD/(.024*scale))+.48*exp(-pow(farD/(.135*scale),2.))) * alpha;
        float ink = lines * grid * falloff * (1.-shade);
        float a = ink+shade;
        vec3 col = mix(vec3(.64,.74,.91),vec3(.06,.12,.19),light)*ink/max(.0001,a);
        gl_FragColor = vec4(col,a*fade);
      }`
  });
  const mesh = new T.Mesh(new T.PlaneGeometry(1,1),material);
  mesh.rotation.x = -Math.PI / 2;
  mesh.renderOrder = -1;
  return mesh;
}

const directions = {
  Perspective: [-1, .716, .645], Top: [0, 1, .0001], Front: [0, 0, 1], Side: [-1, 0, 0], Underside: [0, -1, .0001],
};

export function viewport(canvas, axes, onManual) {
  const renderer = new T.WebGLRenderer({ canvas, antialias: true, powerPreference: 'high-performance' });
  const pixelRatio = Math.min(window.devicePixelRatio || 1, 2);
  renderer.setPixelRatio(pixelRatio);
  renderer.toneMapping = T.ACESFilmicToneMapping;
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = T.PCFSoftShadowMap;
  const scene = new T.Scene();
  const background = backdrop();
  scene.background = background.texture;
  scene.environment = studio(renderer);
  scene.environmentIntensity = .62;
  const camera = new T.PerspectiveCamera(29, 1, .1, 5000);
  camera.position.set(...directions.Perspective);
  const controls = new OrbitControls(camera, canvas);
  controls.enableDamping = true;
  controls.dampingFactor = .125;
  controls.rotateSpeed = .78;
  controls.autoRotateSpeed = 1.8;
  controls.addEventListener('start', onManual);
  const sun = new T.DirectionalLight(0xfff2db, 1.62);
  sun.castShadow = true;
  sun.shadow.mapSize.set(1024, 1024);
  sun.shadow.bias = -.00025;
  const rim = new T.DirectionalLight(0xe4edff, .85);
  rim.position.set(1, 2, 1.5);
  const shadow = workplane(), u = shadow.material.uniforms;
  const brick = new T.Mesh();
  brick.castShadow = brick.receiveShadow = true;
  // The door's hinge is preview-only. Exports read the placed mesh's local
  // rotation, leaving the swing angle out of both the ID and the model.
  const hinge = new T.Group();
  hinge.add(brick);
  scene.add(sun, rim, shadow, hinge);
  let tile, showTile = true;
  let edge, state, width, height, marginY, angle = 0, distance = 1;
  let plastic = false, triangles = false;
  let ready = false, frame, lastTime;
  const rotation = { value: 0 };
  const triangleScale = { value: 0 };
  const matrix = new T.Matrix4(), axis = new T.Vector3();
  const arms = ['X','Y','Z'].map((label, i) => {
    const el = document.createElementNS(axes.namespaceURI, 'g');
    const color = ['#fa8993','#70d9a1','#7fa9ff'][i];
    el.innerHTML = '<path stroke="'+color+'" stroke-width="1.7" stroke-linecap="round"/><circle r="3" fill="'+color+'"/><text font-weight="570" font-size="12" text-anchor="middle" fill="'+color+'" dy="4">'+label+'</text>';
    axes.append(el);
    return [...el.children];
  });
  function orientation() {
    for (let i=0;i<3;i++) {
      axis.set(0,0,0).setComponent(i,1).applyMatrix4(matrix.makeRotationFromQuaternion(camera.quaternion).invert());
      const x=axis.x*30, y=-axis.y*30;
      const [path, dot, label]=arms[i];
      path.setAttribute('d','M0 0 L'+x+' '+y);
      dot.setAttribute('cx',x);dot.setAttribute('cy',y);
      label.setAttribute('x',x*1.45);label.setAttribute('y',y*1.45);
    }
  }
  function draw() {
    if (!ready) return;
    triangleScale.value = triangles && !state.placeholder ? renderer.getPixelRatio() : 0;
    u.fade.value = T.MathUtils.smoothstep((camera.position.y - shadow.position.y) / distance, 0, .23);
    renderer.render(scene, camera);
    orientation();
  }
  function tick(now) {
    frame = null;
    const changed = controls.update(Math.min(.05, ((now-lastTime) || 16) / 1000));
    lastTime = now;
    draw();
    if (changed || controls.autoRotate) request();
  }
  function request() {
    if (!frame) frame = requestAnimationFrame(tick);
  }
  controls.addEventListener('change', request);
  function fit(view) {
    if (!state || !height || !width) return;
    // See both roof faces or the low end and stud row in the default slope view.
    let preset = directions[view];
    if (view === 'Perspective' && state.arch) {
      preset = Math.abs(Math.sin(state.yaw)) > .5 ? [1,.48,-.46] : [-.46,.48,-1];
    }
    if (view === 'Perspective' && state.slope) {
      if (state.slope.ridgeTile) preset = [-1,.81,-.48];
      else if (state.slope.inverted) preset = u.innerBase.value ? [-1,.62,-.74] : [1,.94,.74];
      else if (state.slope.convex) preset = [-1,1.1,-.74];
      else preset = state.slope.gradeX !== undefined ? [-.22,1.04,-1] : [-.87,.88,-1];
    }
    const direction = view ? new T.Vector3(...preset) : camera.position.clone().sub(controls.target);
    if (view === 'Perspective' && (state.figure || state.door)) {
      direction.set(.35,.22,1).applyAxisAngle(camera.up, state.yaw);
    }
    direction.normalize();
    controls.enableDamping = false;
    controls.update();
    controls.enableDamping = true;
    controls.target.set(0,0,0);
    const right = direction.clone().cross(camera.up).normalize();
    const top = right.clone().cross(direction);
    const [w,l,h] = state.size;
    const aspect = width/height;
    const ratio = Math.tan(camera.fov*Math.PI/360);
    const spanX = ratio*aspect*(width<600?.83:.70);
    const margin = (state.figure || state.door) && height > 560 ? Math.max(123, height * .14) : marginY;
    const spanY = ratio * (1 - 2 * margin / height);
    let fitDistance = 0;
    for(const x of [-w/2,w/2]) for(const y of [-h/2,h/2]) for(const z of [-l/2,l/2]) {
      const corner = new T.Vector3(x,y,z);
      fitDistance = Math.max(fitDistance, corner.dot(direction) + Math.max(Math.abs(corner.dot(right))/spanX,Math.abs(corner.dot(top))/spanY));
    }
    distance = Math.max(fitDistance, Math.hypot(w,l,h)*.79);
    // Leave room for the free edge to swing towards the camera.
    if (state.door) distance += 3 * u.pitch.value;
    camera.near = distance / 1000;
    camera.far = distance * 100;
    controls.minDistance = Math.min(distance*.8, Math.hypot(w,l,h)*.51);
    controls.maxDistance = distance * 9;
    camera.position.copy(direction).multiplyScalar(distance);
    camera.updateProjectionMatrix();
    controls.update();
    request();
  }
  function resize() {
    width=canvas.clientWidth; height=canvas.clientHeight;
    if (!width || !height) return;
    camera.aspect=width/height;
    // On short screens reserve room for the shape details above the brick
    // and the toolbar below it, even when the title wraps.
    marginY = Math.min(height * .35, Math.max(75, height * (height < 440 ? .215 : .195)));
    const offsetY = Math.min(height * .061, marginY - Math.min(80, height * .32));
    camera.setViewOffset(width,height,0,offsetY,width,height);
    renderer.setSize(width,height,false);
    camera.updateProjectionMatrix();
    fit();
  }
  function positionKey() {
    // A lower light casts short, directional shadows across the plastic deck.
    if (state?.figure || state?.door) sun.position.set(-1.1,1.4,1.55).applyAxisAngle(camera.up, state.yaw);
    else if (plastic) sun.position.set(-1.1,1.05,-1.48);
    else sun.position.set(-1,1.9,-1.15);
    sun.position.applyAxisAngle(camera.up,angle).multiplyScalar(u.scale.value);
  }
  function lighting(degrees, exposure, style) {
    angle=degrees*Math.PI/180;
    rotation.value=angle;
    scene.environmentRotation.y=angle;
    positionKey();
    renderer.toneMappingExposure=exposure;
    background.set(style);
    u.light.value=style==='Light'?1:0;
    request();
  }
  function swing(degrees) {
    hinge.rotation.y = T.MathUtils.degToRad(degrees);
    request();
  }
  function threshold(enabled) {
    showTile = enabled;
    if (tile) tile.visible = enabled && state.door;
    if (!state.door) return;
    // A real, independent tile remains at the floor while the leaf pivots.
    // The preview and its contact shadow are siblings of the exported mesh.
    u.alpha.value = enabled ? 1 : 0;
    if (enabled) {
      if (!tile) {
        tile = new T.Mesh(createFrustumBrickGeometry(4,1,{shapeType:TILE, height:'quad'}),
          new T.MeshStandardMaterial({color:0xe4ddca, roughness:.35}));
        tile.receiveShadow = true;
        scene.add(tile);
      }
      tile.position.y = brick.position.y;
      tile.rotation.y = state.yaw;
      tile.scale.setScalar(u.pitch.value/10);
      const wide = Math.abs(Math.cos(state.yaw)) > .5;
      u.halfSize.value.set(wide ? 3.98 : .98, wide ? .98 : 3.98).multiplyScalar(u.pitch.value/2);
    }
    request();
  }
  function update(next, part) {
    const reshape=next.geometry!==brick.geometry;
    const resized = !ready || next.size.some((length,i) => length !== state.size[i]);
    state=next;
    if (reshape) {
      brick.geometry.dispose();
      brick.geometry=next.geometry;
      if (edge) {
        brick.remove(edge);edge.geometry.dispose();edge.material.dispose();edge=null;
      }
      if (!next.figure && !next.door) {
        edge = new T.LineSegments(highlightEdges(next,part), new T.LineBasicMaterial({
          transparent:true, depthWrite:false, color:0xffffff,
        }));
        brick.add(edge);
      }
    }
    brick.material.dispose();
    brick.material=next.material;
    const m=brick.material;
    plastic = m.metalness === 0 && m.transmission === 0;
    if (next.figure || next.door) {
      // Keep the material's vertex-painted emission alongside the overlay.
      const paint = m.onBeforeCompile;
      m.onBeforeCompile = shader => {
        paint(shader);
        showTriangleEdges(shader,triangleScale);
      };
    } else (plastic ? lightPlastic : lightReflective)(m,next,part.geometry,rotation,triangleScale);
    const [w,l,h]=next.size;
    const extent=Math.max(w,l,h);
    brick.rotation.y=next.yaw;
    brick.position.set(0,-h*.5,0);
    if (next.door) {
      hinge.position.set(next.geometry.userData.pivotX,0,0).applyQuaternion(brick.quaternion);
      brick.position.sub(hinge.position);
      brick.position.y -= next.geometry.boundingBox.min.y;
    } else {
      hinge.position.set(0,0,0);
      swing(0);
    }
    shadow.position.y=brick.position.y-extent*.0002;
    shadow.scale.setScalar(extent*10);
    // Centre the contact shadow on the flat base, leaving the grid in place.
    const underside = next.slope?.inverted ? next.slope : null;
    u.roundCell.value = roundCell(next, part.geometry);
    u.innerBase.value = underside?.runX !== undefined && !underside.convex;
    const dx = (underside?.runX ?? 0) / 2, dz = (underside?.run ?? 0) / 2;
    const cos = Math.cos(next.yaw), sin = Math.sin(next.yaw);
    u.tunnel.value.set(Math.abs(cos), Math.abs(sin)).multiplyScalar(next.arch?.radiusX ?? 0);
    const center = u.baseCenter.value.set(dx * cos + dz * sin, dz * cos - dx * sin);
    u.halfSize.value.set(w/2 - Math.abs(center.x), l/2 - Math.abs(center.y));
    if (next.figure) {
      // Centre the posed silhouette for orbiting, but cast the contact shadow
      // only under the lowest part of the figure, including seated poses.
      const { boundingBox, attributes: { position } } = next.geometry;
      boundingBox.getCenter(brick.position).applyQuaternion(brick.quaternion).negate();
      const floor = new T.Box3(), point = new T.Vector3();
      for (let i=0; i<position.count; i++) {
        if (position.getY(i) <= boundingBox.min.y + part.geometry.pitch * .16) {
          floor.expandByPoint(point.fromBufferAttribute(position,i).applyQuaternion(brick.quaternion).add(brick.position));
        }
      }
      floor.getCenter(point);
      center.set(point.x,point.z);
      floor.getSize(point);
      u.halfSize.value.set(point.x/2,point.z/2);
    }
    u.scale.value=extent;
    u.pitch.value=part.geometry.pitch;
    u.alpha.value=m.opacity*(1-.63*m.transmission);
    threshold(showTile);
    if (edge) {
      edge.material.opacity=m.opacity*(.128+.40*m.transmission);
      edge.visible=m.visible && !plastic;
    }
    // Supersample narrow plastic highlights on standard-density displays.
    const ratio = plastic ? Math.max(pixelRatio, 1.5) : pixelRatio;
    if (renderer.getPixelRatio() !== ratio) renderer.setPixelRatio(ratio);
    renderer.toneMapping=plastic ? T.NeutralToneMapping : T.ACESFilmicToneMapping;
    scene.environmentIntensity=plastic ? .52 : .62;
    sun.intensity=plastic ? 2.12 : 1.62;
    rim.intensity=plastic ? .35 : .85;
    // The thin glass finish gains visible back faces so the pockets are readable.
    m.side=m.transmission>0?T.DoubleSide:T.FrontSide;
    brick.castShadow=m.opacity===1 && m.transmission<.3;
    positionKey();
    Object.assign(sun.shadow.camera,{left:-extent,right:extent,bottom:-extent,top:extent,near:extent*.1,far:extent*6});
    renderer.shadowMap.type=plastic ? T.PCFShadowMap : T.PCFSoftShadowMap;
    sun.shadow.radius=plastic ? Math.min(4, 15*part.geometry.pitch/extent) : 1;
    sun.shadow.normalBias=extent*.001;
    sun.shadow.camera.updateProjectionMatrix();
    if (resized) fit();
    ready=true;
    request();
  }
  function zoom(factor) {
    const offset=camera.position.clone().sub(controls.target);
    offset.setLength(T.MathUtils.clamp(offset.length()*factor,controls.minDistance,controls.maxDistance));
    camera.position.copy(controls.target).add(offset);
    controls.update();
    request();
  }
  function action(name, active) {
    if (name==='in'||name==='out') zoom(name==='in'?.8:1.25);
    if (name==='fit') fit();
    if (name==='grid') u.grid.value=active?1:0;
    if (name==='triangles') triangles=active;
    if (name==='rotate') controls.autoRotate=active;
    request();
  }
  canvas.addEventListener('keydown', e => {
    if(!['ArrowUp','ArrowDown','ArrowLeft','ArrowRight'].includes(e.key))return;
    e.preventDefault();
    const s = new T.Spherical().setFromVector3(camera.position.clone().sub(controls.target));
    s.theta+=({ArrowLeft:.13,ArrowRight:-.13}[e.key]||0);
    s.phi+=({ArrowUp:-.13,ArrowDown:.13}[e.key]||0);
    camera.position.setFromSpherical(s.makeSafe()).add(controls.target);
    onManual();controls.update();request();
  });
  resize();
  new ResizeObserver(resize).observe(canvas);
  return { update, action, fit, draw, lighting, swing, threshold, brick, canvas };
}
