import assert from 'node:assert/strict';
import test from 'node:test';
import { Box3, Color, Raycaster, ShaderLib, Vector3 } from 'three';
import {
  CONVEX_CORNER, CONVEX_INVERTED_SLOPE, DOOR, DOOR_DESIGNS, HANDLE_COLORS, encodeBrickId, INVERTED_INNER_CORNER, INVERTED_SLOPE, IOR_VALUES, ROUGHNESS_VALUES, TILE,
} from '../src/brick-id.mjs';
import { createBrickMaterial, createBrickMesh } from '../src/brick-mesh.mjs';
import { createFrustumBrickGeometry, SUPPORTED_SHAPES } from '../src/frustum-brick.mjs';

test('roughness and IOR use stable lookup tables with finer steps for polished surfaces', () => {
  assert.ok(Object.isFrozen(ROUGHNESS_VALUES));
  assert.ok(Object.isFrozen(IOR_VALUES));
  assert.deepEqual(ROUGHNESS_VALUES, [
    0, 0.01, 0.02, 0.05, 0.08, 0.12, 0.15, 0.20, 0.25, 0.30, 0.35, 0.40, 0.50, 0.65, 0.80, 1,
  ]);
  assert.deepEqual(IOR_VALUES, [1, 1.33, 1.49, 1.5, 1.52, 1.59, 1.65, 2.33]);
});

test('each code independently controls the corresponding Three.js property', () => {
  const baseline = { roughness: 6, metalness: 1, transmission: 3, iorCode: 2, opacity: 6, emission: 4 };
  const levels = { metalness: 2, iorCode: IOR_VALUES.length, roughness: 16, opacity: 8, emission: 8, transmission: 8 };
  for (const name of Object.keys(baseline)) {
    for (let code = 0; code < levels[name]; code++) {
      const options = { ...baseline, [name]: code };
      const id = encodeBrickId(2, 4, 'quad', '#0080FF', options);
      const material = createBrickMaterial(id);
      assert.ok(material.isMeshPhysicalMaterial);
      assert.equal(material.color.getHex(), 0x0082ff);
      assert.equal(material.roughness, ROUGHNESS_VALUES[options.roughness]);
      assert.equal(material.metalness, options.metalness);
      assert.equal(material.transmission, options.transmission / 7);
      assert.equal(material.ior, IOR_VALUES[options.iorCode]);
      assert.equal(material.emissiveIntensity, 2 * options.emission / 7);
      assert.equal(material.emissive.getHex(), options.emission ? 0x0082ff : 0);
      assert.equal(material.opacity, options.opacity / 7);
      assert.equal(material.transparent, options.opacity < 7);
      assert.equal(material.depthWrite, options.opacity === 7);
      assert.equal(material.visible, options.opacity > 0);
    }
  }
});

test('gold, aluminium, glass and crystal share the same 2×4 Full geometry', () => {
  const reference = createFrustumBrickGeometry(2, 4, { height: 'full' });
  for (const [id, color, roughness, metalness, transmission, ior] of [
    [0x17301003FD407061n, 0xffd700, 0.20, 1, 0, 1.50],
    [0x17301002FBEFA061n, 0xbebebe, 0.35, 1, 0, 1.50],
    [0x17300703FFFF5061n, 0xffffff, 0.12, 0, 1, 1.50],
    [0x17600703FFFF2061n, 0xffffff, 0.02, 0, 1, 1.65],
    [0x17600700083F2061n, 0x0082ff, 0.02, 0, 1, 1.65],
    [0x1760070000002061n, 0x000000, 0.02, 0, 1, 1.65],
  ]) {
    const { geometry, material } = createBrickMesh(id);
    assert.deepEqual(geometry.attributes.position.array, reference.attributes.position.array);
    assert.equal(material.color.getHex(), color);
    assert.equal(material.roughness, roughness);
    assert.equal(material.metalness, metalness);
    assert.equal(material.transmission, transmission);
    assert.equal(material.ior, ior);
    assert.equal(material.emissiveIntensity, 0);
    assert.equal(material.opacity, 1);
    assert.equal(material.transparent, false);
    assert.equal(material.depthWrite, true);
  }
});

test('clockwise quarter-turns rotate the mesh from local −Z without rotating its geometry', () => {
  const headings = [[0, 0, -1], [1, 0, 0], [0, 0, 1], [-1, 0, 0]];
  const local = createFrustumBrickGeometry(2, 4, { height: 'quad' });
  for (const [direction, expected] of headings.entries()) {
    const id = encodeBrickId(2, 4, 'quad', '#FFD700', { direction, metalness: 1 });
    const mesh = createBrickMesh(id);
    assert.ok(Math.abs(mesh.rotation.y + direction * Math.PI / 2) < 1e-12);
    const heading = new Vector3(0, 0, -1).applyQuaternion(mesh.quaternion);
    assert.ok(heading.distanceTo(new Vector3(...expected)) < 1e-12);
    assert.deepEqual(mesh.geometry.attributes.position.array, local.attributes.position.array);
    assert.equal(mesh.material.metalness, 1);
    const size = new Box3().setFromObject(mesh).getSize(new Vector3());
    const [x, z] = direction % 2 ? [39.8, 19.8] : [19.8, 39.8];
    assert.ok(size.distanceTo(new Vector3(x, 10 / 3 + 2.2, z)) < 1e-5);
  }
});

test('a 4×2 local footprint and Quad height reach the mesh even with all material codes set', () => {
  const { geometry } = createBrickMesh(0x17771703F000F423n);
  const reference = createFrustumBrickGeometry(4, 2, { height: 'quad' });
  assert.deepEqual(geometry.attributes.position.array, reference.attributes.position.array);
});

test('emission uses the expanded RGB666 color including explicit black', () => {
  for (const [color, expanded] of [[0, 0], ['#000000', 0], [0x123456, 0x103555], [0xffffff, 0xffffff]]) {
    const id = encodeBrickId(1, 1, 'quad', color, { emission: 7 });
    const { material } = createBrickMesh(id);
    assert.equal(material.color.getHex(), expanded);
    assert.equal(material.emissive.getHex(), expanded);
    assert.equal(material.emissiveIntensity, 2);
    assert.equal(createBrickMaterial(id).emissive.getHex(), expanded);
  }
});

test('a black French door emits the vertex paint of its red trim', () => {
  const id = encodeBrickId(4, 1, 'full', 0, { shapeType: DOOR, doorDesign: 2, handleColor: 16, emission: 7 });
  const mesh = createBrickMesh(id);
  for (const material of [mesh.material, mesh.material.clone(), createBrickMaterial(id)]) {
    assert.equal(material.emissive.getHex(), 0xffffff);
    assert.equal(material.emissiveIntensity, 2);
    const shader = { ...ShaderLib.physical };
    material.onBeforeCompile(shader);
    assert.match(shader.fragmentShader, /totalEmissiveRadiance \*= vColor\.rgb;/);
  }
});

test('the grey 2×4 Quad Tile retains its plastic finish and body height in every direction', () => {
  for (let direction = 0; direction < 4; direction++) {
    const id = encodeBrickId(2, 4, 'quad', '#A0A5A9', { shapeType: TILE, direction });
    const mesh = createBrickMesh(id);
    assert.equal(mesh.material.color.getHex(), 0xa2a6aa);
    assert.equal(mesh.material.metalness, 0);
    assert.equal(mesh.material.roughness, 0.25);
    assert.ok(Math.abs(mesh.rotation.y + direction * Math.PI / 2) < 1e-12);
    const size = new Box3().setFromObject(mesh).getSize(new Vector3());
    const [x, z] = direction % 2 ? [39.8, 19.8] : [19.8, 39.8];
    assert.ok(size.distanceTo(new Vector3(x, 10 / 3, z)) < 1e-5);
  }
});

test('the dark grey 2×2 Full Convex Corner turns its single stud clockwise from +X, +Z', () => {
  const centers = [[5, 5], [-5, 5], [-5, -5], [5, -5]];
  for (const [direction, [x, z]] of centers.entries()) {
    const id = encodeBrickId(2, 2, 'full', '#60636A', { shapeType: CONVEX_CORNER, direction });
    const mesh = createBrickMesh(id);
    assert.equal(mesh.material.color.getHex(), 0x616169);
    assert.equal(mesh.material.metalness, 0);
    assert.equal(mesh.material.roughness, 0.25);
    assert.equal(mesh.geometry.userData.studCount, 1);
    const positions = mesh.geometry.attributes.position;
    const tip = new Box3();
    for (let i = 0; i < positions.count; i++) {
      const point = new Vector3().fromBufferAttribute(positions, i);
      if (point.y > 40 / 3 + 1e-5) tip.expandByPoint(point.applyQuaternion(mesh.quaternion));
    }
    assert.ok(tip.getCenter(new Vector3()).distanceTo(new Vector3(x, 40 / 3 + 2.2, z)) < 1e-5);
  }
});

test('the 2×2 inverted shape IDs select the local mesh and plastic finish', () => {
  for (const [shapeType, height, id, color, pockets] of [
    [INVERTED_SLOPE, 'full', 0x1730001762498021n, 0xdb2424, 2],
    [INVERTED_SLOPE, 'quad', 0x1730001762498421n, 0xdb2424, 2],
    [CONVEX_INVERTED_SLOPE, 'full', 0x1730001BFFFF8021n, 0xffffff, 1],
    [CONVEX_INVERTED_SLOPE, 'quad', 0x1730001BFFFF8421n, 0xffffff, 1],
    [INVERTED_INNER_CORNER, 'full', 0x1730001C08D38021n, 0x008e4d, 3],
    [INVERTED_INNER_CORNER, 'quad', 0x1730001C08D38421n, 0x008e4d, 3],
  ]) {
    const mesh = createBrickMesh(id);
    const local = createFrustumBrickGeometry(2, 2, { height, shapeType });
    assert.deepEqual(mesh.geometry.attributes.position.array, local.attributes.position.array);
    assert.equal(mesh.geometry.userData.slope.inverted, true);
    assert.equal(mesh.geometry.userData.slope.pocketCount, pockets);
    assert.equal(mesh.geometry.userData.studCount, 4);
    assert.equal(mesh.material.color.getHex(), color);
    assert.equal(mesh.material.metalness, 0);
    assert.equal(mesh.material.roughness, 0.25);
  }
});

test('door leaves have open windows, trim on both sides and independent threshold clearance', () => {
  const check = (v, expected) => assert.ok(Math.abs(v-expected) < 1e-5, String(v));
  const design = (doorDesign, direction=0) => encodeBrickId(4, 1, 'full', '#0080FF', { shapeType: DOOR, doorDesign, direction, roughness: 4 });
  for (const doorDesign of DOOR_DESIGNS.keys()) {
    const mesh = createBrickMesh(design(doorDesign));
    const { geometry, material } = mesh;
    const { min, max } = geometry.boundingBox;
    assert.equal(geometry.userData.doorDesign, doorDesign);
    assert.equal(geometry.userData.pivotX, -18.5);
    assert.equal(geometry.userData.studCount, 0);
    assert.equal(geometry.userData.pocketCount, 0);
    check(min.x, -19.6); check(max.x, 19.6);
    check(min.y, 10*(1/3+.046)); check(max.y, 10*(20/3-.06));
    check(min.z, -1.3); check(max.z, 1.3);
    assert.equal(material.vertexColors, true);
    assert.equal(material.roughness, .08);
    const { position, color } = geometry.attributes;
    const colors = new Set();
    for (let i=0; i<color.count; i++) colors.add(new Color().fromBufferAttribute(color,i).getHex());
    assert.ok(colors.has(0x0082ff) && colors.has(0xffb32e));
    const x = doorDesign === 2 || doorDesign === 4 ? -6.7 : 0;
    const ray = new Raycaster(new Vector3(x,52,10), new Vector3(0,0,-1));
    assert.equal(ray.intersectObject(mesh).length > 0, doorDesign === 1);
    const turned = createBrickMesh(design(doorDesign, 1));
    check(turned.rotation.y, -Math.PI/2);
    assert.deepEqual(turned.geometry.attributes.position.array, position.array);
  }
  for (const code of [5,31]) assert.throws(() => createBrickMesh(design(code)), /Unassigned door design/);
  assert.throws(() => createFrustumBrickGeometry(3,1,{shapeType:DOOR}), /4 × 1 Full/);
  assert.throws(() => createFrustumBrickGeometry(4,1,{shapeType:DOOR,height:'quad'}), /4 × 1 Full/);
  assert.throws(() => createFrustumBrickGeometry(4,1,{shapeType:DOOR, handleColor:32}), /Handle color/);
});

function checkDoorHardware(doorDesign) {
  const model = handleColor => createBrickMesh(encodeBrickId(4,1,'full',0x287da1,
    {shapeType:DOOR, doorDesign, handleColor})).geometry;
  const { position, color } = model().attributes;
  const current = new Color();
  const reference = Array.from({length:color.count},(_,i)=>current.fromBufferAttribute(color,i).getHex());
  // Identify the hardware on the brass design before comparing the paint of
  // every vertex. Some palette entries also match the fixed backplate color.
  const faces = [0,1].map(()=>({
    rim:0, pull:0, backplate:0, slot:0, porthole:0, kickPlate:0,
    panelRims:[0,0,0,0], panelCenters:[0,0,0,0],
    windowRims:Array(doorDesign === 2 ? 6 : 2).fill(0), arches:[0,0], brace:0, recesses:0,
  }));
  for (const [i,before] of reference.entries()) {
    const x = position.getX(i), y = position.getY(i), z = position.getZ(i);
    const side = faces[z > 0 ? 1 : 0];
    if (before === 0x24455d) side.backplate++;
    if (before === 0xffc653) side.pull++;
    // The Cottage brace surrounds four shaded triangular recesses.
    if (doorDesign === 4 && y < 30) {
      if (before === 0xffb32e) side.brace++;
      if (before === 0x134862) side.recesses++;
      continue;
    }
    // The four panels lie above and below the handle and mail slot.
    if (doorDesign === 1 && (y < 30 || y > 38)) {
      const panel = (x > 0 ? 1 : 0) + (y > 38 ? 2 : 0);
      if (before === 0xffb32e) side.panelRims[panel]++;
      if (Math.abs(Math.abs(z) - .85) < 1e-5) {
        assert.equal(before,0x287da2); // Leaf paint after RGB666 expansion.
        side.panelCenters[panel]++;
      }
      continue;
    }
    if (before !== 0xffb32e) continue;
    if (doorDesign === 4 && y > 38) {
      const windows = y > 49 ? side.arches : side.windowRims;
      windows[x > 0 ? 1 : 0]++;
    } else if (doorDesign === 2 && x < 13) {
      // The French handle sits to the right of the two columns of windows.
      const row = y < 27 ? 0 : y < 43 ? 1 : 2;
      side.windowRims[row * 2 + (x > 0 ? 1 : 0)]++;
    } else if (y < 8) side.kickPlate++;
    else if (y > 37.5) side.porthole++;
    else if (Math.abs(x) < 6) side.slot++;
    else side.rim++;
  }
  for (const side of faces) {
    assert.equal(side.rim,24);
    assert.equal(side.pull,6);
    assert.equal(side.backplate,24);
    const bandVertices = 3 * 4 * 6; // Two bevels and a flat band around each rectangle.
    if (doorDesign === 1) {
      assert.equal(side.slot,30);
      assert.deepEqual(side.panelRims,Array(4).fill(bandVertices));
      assert.deepEqual(side.panelCenters,Array(4).fill(18)); // Flat face and shared bevel vertices.
    } else if (doorDesign === 2) {
      assert.deepEqual(side.windowRims,Array(6).fill(bandVertices));
    } else if (doorDesign === 4) {
      assert.deepEqual(side.arches,Array(2).fill(2 * 18 * 6)); // Two bands per arch.
      assert.deepEqual(side.windowRims,Array(2).fill(bandVertices));
      assert.equal(side.brace,(4 + 4 * 3) * 6); // Outer edge and four triangular borders.
      assert.equal(side.recesses,4 * 3);
    } else {
      assert.equal(side.kickPlate,30);
      assert.equal(side.porthole,3 * 64 * 6); // Both bevels and the flat ring.
    }
  }
  for (const [code,rgb] of HANDLE_COLORS.entries()) {
    const { attributes, userData } = model(code);
    assert.equal(userData.handleColor,code);
    assert.deepEqual(attributes.position.array,position.array);
    for (const [i,before] of reference.entries()) {
      const expected = before === 0xffb32e || (code !== 0 && before === 0xffc653) ? rgb : before;
      assert.equal(current.fromBufferAttribute(attributes.color,i).getHex(),expected);
    }
  }
}

test('all four Panelled rims and the mail slot follow the handle on both faces, preserving centers and backplates', () => checkDoorHardware(1));
test('all six French window frames follow the handle on both faces', () => checkDoorHardware(2));
test('the handle, porthole ring and bottom stripe share a color on both faces', () => checkDoorHardware(3));
test('both Cottage arches, lower windows and raised X follow the handle on both faces, preserving shaded recesses', () => checkDoorHardware(4));

test('every printable door closes all edges and preserves the intended number of window openings', () => {
  for (const [doorDesign, openings] of [1,0,6,1,4].entries()) {
    const leaf = createFrustumBrickGeometry(4,1,{shapeType:DOOR, doorDesign, allowTJunctions:false});
    const { position } = leaf.attributes;
    const vertices = new Set(), edges = new Set();
    for (let i=0; i<position.count; i+=3) {
      const points = [0,1,2].map(j=>new Vector3().fromBufferAttribute(position,i+j));
      const [a,b,c] = points.map(p=>p.toArray().join());
      for (const [from,to] of [[a,b],[b,c],[c,a]]) {
        vertices.add(from);
        const key = from+'|'+to;
        assert.ok(!edges.has(key), 'duplicate oriented edge '+key);
        edges.add(key);
      }
      assert.ok(points[1].sub(points[0]).cross(points[2].sub(points[0])).lengthSq() > 0);
    }
    for (const key of edges) assert.ok(edges.has(key.split('|').reverse().join('|')), 'open edge '+key);
    assert.equal(vertices.size - edges.size/2 + position.count/3, 2 - 2*openings, DOOR_DESIGNS[doorDesign]);
  }
});

test('unassigned shape types support materials but cannot silently generate rectangular meshes', () => {
  for (let shapeType = 0; shapeType <= 63; shapeType++) {
    if (SUPPORTED_SHAPES.includes(shapeType)) continue;
    const height = shapeType % 2 ? 'full' : 'quad';
    const id = encodeBrickId(2, 4, height, '#D92323', { shapeType, metalness: 1 });
    const material = createBrickMaterial(id);
    assert.equal(material.color.getHex(), 0xdb2424);
    assert.equal(material.metalness, 1);
    assert.throws(() => createBrickMesh(id), RangeError);
    assert.throws(() => createFrustumBrickGeometry(2, 4, { shapeType }), RangeError);
  }
});

test('both rendering helpers reject old IDs and each reserved bit', () => {
  const invalid = [59n, 55n, 51n, 47n, 43n, 11n].map(bit => 0x17600703FFFF2061n | (1n << bit));
  for (const id of [0x5F701FFFFFFF0061n, 0x6F700FFFFFFF2061n, 0x7F700F03FFFF2061n, 0x8F700F03FFFF2061n,
    0x1F401003FD407061n, 0x1F700F03FFFF2061n, ...invalid]) {
    assert.throws(() => createBrickMaterial(id), RangeError);
    assert.throws(() => createBrickMesh(id), RangeError);
  }
});
