import assert from 'node:assert/strict';
import test from 'node:test';
import { encodeBrickId, Finish } from '../src/brick-id.mjs';
import { createBrickMesh } from '../src/brick-mesh.mjs';

function mesh(finish, surfaceModifier = 0, opacity) {
  return createBrickMesh(encodeBrickId(2, 4, 'quad', '#0080FF', { finish, surfaceModifier, opacity }));
}

test('all finishes preserve geometry and color, and only Glow and Neon emit', () => {
  const reference = mesh(Finish.Solid);
  for (const finish of Object.values(Finish)) {
    for (let level = 0; level <= 15; level++) {
      const { geometry, material } = mesh(finish, level);
      assert.deepEqual(geometry.attributes.position.array, reference.geometry.attributes.position.array);
      assert.equal(material.color.getHex(), 0x0080ff);
      assert.equal(material.opacity, 1);
      assert.equal(material.transparent, false);
      assert.equal(material.depthWrite, true);
      const maximum = finish === Finish.Neon ? 2 : finish === Finish.Glow ? 1 : 0;
      assert.equal(material.emissiveIntensity, maximum * level / 15);
      if (maximum) assert.equal(material.emissive.getHex(), 0x0080ff);
    }
  }
});

test('opacity controls visibility and blending independently of every finish', () => {
  function finishSettings(material) {
    const { uuid, opacity, transparent, depthWrite, visible, ...settings } = material.toJSON();
    return settings;
  }
  for (const finish of Object.values(Finish)) {
    const expected = finishSettings(mesh(finish, 12).material);
    for (let opacity = 0; opacity <= 15; opacity++) {
      const { material } = mesh(finish, 12, opacity);
      assert.equal(material.opacity, opacity / 15);
      assert.equal(material.transparent, opacity < 15);
      assert.equal(material.depthWrite, opacity === 15);
      assert.equal(material.visible, opacity > 0);
      assert.deepEqual(finishSettings(material), expected);
    }
  }
});

test('black stays distinct from the fallback color for both emissive finishes', () => {
  for (const finish of [Finish.Glow, Finish.Neon]) {
    for (const color of [undefined, 0]) {
      const id = encodeBrickId(1, 1, 'full', color, { finish, surfaceModifier: 15 });
      const { material } = createBrickMesh(id, 0x123456);
      assert.equal(material.color.getHex(), color ?? 0x123456);
      assert.equal(material.emissive.getHex(), color ?? 0x123456);
    }
  }
});

test('Solid, Satin and Rubber range from smooth to matte', () => {
  for (let level = 0; level <= 15; level++) {
    const solid = mesh(Finish.Solid, level).material;
    const satin = mesh(Finish.Satin, level).material;
    const rubber = mesh(Finish.Rubber, level).material;
    assert.equal(solid.roughness, level / 15);
    assert.equal(satin.roughness, level / 15);
    assert.equal(satin.sheenRoughness, level / 15);
    assert.equal(satin.sheen, 0.6 * (1 - level / 15));
    assert.equal(rubber.roughness, level / 15);
    assert.ok(rubber.specularIntensity < solid.specularIntensity);
  }
});

test('Transparent and Translucent transmit light with different blur, Milky scatters it', () => {
  for (let level = 0; level <= 15; level++) {
    const clear = mesh(Finish.Transparent, level).material;
    const frosted = mesh(Finish.Translucent, level).material;
    const milky = mesh(Finish.Milky, level).material;
    const t = level / 15;
    assert.equal(clear.transmission, t);
    assert.equal(frosted.transmission, t);
    assert.ok(clear.roughness < frosted.roughness);
    assert.equal(milky.roughness, 0.1 + 0.8 * t);
    assert.equal(milky.transmission, 0.8 * (1 - t));
  }
});

test('Chrome varies reflectivity while Metallic has a rougher metal surface', () => {
  for (let level = 0; level <= 15; level++) {
    const chrome = mesh(Finish.Chrome, level).material;
    const metallic = mesh(Finish.Metallic, level).material;
    // Three.js derives reflectivity from the index of refraction.
    assert.ok(Math.abs(chrome.reflectivity - level / 15) < 1e-12);
    assert.equal(chrome.metalness, level / 15);
    assert.equal(metallic.metalness, level / 15);
    assert.ok(chrome.roughness < metallic.roughness);
  }
});

test('Pearl has a clear coat and Opalescent combines iridescence with transmission and sheen', () => {
  for (let level = 0; level <= 15; level++) {
    const pearl = mesh(Finish.Pearl, level).material;
    const opal = mesh(Finish.Opalescent, level).material;
    assert.equal(pearl.iridescence, level / 15);
    assert.ok(pearl.clearcoat > 0);
    assert.equal(pearl.transmission, 0);
    assert.equal(opal.iridescence, level / 15);
    assert.equal(opal.transmission, 0.4);
    assert.equal(opal.sheen, 0.5 * (level / 15));
  }
});

test('Glitter and Speckle reuse nested maps and add exactly 1% coverage per level', () => {
  let previous;
  for (let level = 0; level <= 15; level++) {
    const glitter = mesh(Finish.Glitter, level).material;
    const speckle = mesh(Finish.Speckle, level).material;
    const mask = glitter.clearcoatMap;
    assert.ok(mask.isDataTexture);
    assert.equal(mask, glitter.sheenColorMap);
    assert.equal(mask, mesh(Finish.Glitter, level).material.clearcoatMap);
    assert.equal(speckle.map, mesh(Finish.Speckle, level).material.map);
    const { data, width, height } = mask.image;
    const specks = speckle.map.image.data;
    let flecks = 0;
    for (let i = 0; i < data.length; i += 4) {
      if (previous?.[i]) assert.equal(data[i], 255);
      if (data[i]) flecks++;
      assert.equal(specks[i] < 255, data[i] === 255);
      assert.equal(specks[i + 3], 255);
    }
    assert.equal(flecks, width * height * level / 100);
    previous = data;
  }
});
