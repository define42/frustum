import assert from 'node:assert/strict';
import test from 'node:test';
import { encodeBrickId, Finish } from '../src/brick-id.mjs';
import { createBrickMesh } from '../src/brick-mesh.mjs';

function mesh(finish, surfaceModifier = 0) {
  return createBrickMesh(encodeBrickId(2, 4, 'quad', '#0080FF', { finish, surfaceModifier }));
}

test('the nine finishes preserve geometry and color, and only Glow emits', () => {
  const reference = mesh(Finish.Solid);
  for (const finish of Object.values(Finish)) {
    for (let level = 0; level <= 15; level++) {
      const { geometry, material } = mesh(finish, level);
      assert.deepEqual(geometry.attributes.position.array, reference.geometry.attributes.position.array);
      assert.equal(material.color.getHex(), 0x0080ff);
      assert.equal(material.transparent, finish === Finish.Transparent);
      assert.equal(material.opacity, finish === Finish.Transparent ? 0.5 : 1);
      assert.equal(material.depthWrite, finish !== Finish.Transparent);
      assert.equal(material.emissiveIntensity, finish === Finish.Glow ? level / 15 : 0);
      if (finish === Finish.Glow) assert.equal(material.emissive.getHex(), 0x0080ff);
    }
  }
});

test('black stays distinct from the fallback color for Glow', () => {
  for (const color of [undefined, 0]) {
    const id = encodeBrickId(1, 1, 'full', color, { finish: Finish.Glow, surfaceModifier: 15 });
    const { material } = createBrickMesh(id, 0x123456);
    assert.equal(material.color.getHex(), color ?? 0x123456);
    assert.equal(material.emissive.getHex(), color ?? 0x123456);
  }
});

test('Satin ranges from smooth to matte as the modifier increases', () => {
  for (let level = 0; level <= 15; level++) {
    const { material } = mesh(Finish.Satin, level);
    assert.equal(material.roughness, level / 15);
    assert.equal(material.sheenRoughness, level / 15);
    assert.equal(material.sheen, 0.6 * (1 - level / 15));
  }
});

test('Glitter reuses nested masks and adds exactly 1% coverage per level', () => {
  let previous;
  for (let level = 0; level <= 15; level++) {
    const { material } = mesh(Finish.Glitter, level);
    const mask = material.clearcoatMap;
    assert.ok(mask.isDataTexture);
    assert.equal(mask, material.sheenColorMap);
    assert.equal(mask, mesh(Finish.Glitter, level).material.clearcoatMap);
    const { data, width, height } = mask.image;
    let flecks = 0;
    for (let i = 0; i < data.length; i += 4) {
      if (previous?.[i]) assert.equal(data[i], 255);
      if (data[i]) flecks++;
    }
    assert.equal(flecks, width * height * level / 100);
    previous = data;
  }
});

test('the other six finishes ignore the modifier', () => {
  function settings(finish, level) {
    const { uuid, ...options } = mesh(finish, level).material.toJSON();
    return options;
  }
  for (const finish of [Finish.Solid, Finish.Transparent, Finish.Chrome, Finish.Pearl, Finish.Metallic, Finish.Rubber]) {
    assert.deepEqual(settings(finish, 0), settings(finish, 15));
  }
  assert.equal(mesh(Finish.Chrome).material.metalness, 1);
  assert.ok(mesh(Finish.Metallic).material.roughness > mesh(Finish.Chrome).material.roughness);
  assert.ok(mesh(Finish.Pearl).material.iridescence > 0);
  assert.ok(mesh(Finish.Rubber).material.roughness > mesh(Finish.Solid).material.roughness);
});
