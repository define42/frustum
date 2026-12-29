import assert from 'node:assert/strict';
import test from 'node:test';
import { encodeBrickId } from '../src/brick-id.mjs';
import { createBrickMesh } from '../src/brick-mesh.mjs';

test('legacy IDs stay opaque with no emission and preserve black', () => {
  for (const color of [undefined, 0, 0x0080ff]) {
    const id = encodeBrickId(2, 4, 'quad', color);
    const { material } = createBrickMesh(id, 0xd92323);
    assert.equal(material.color.getHex(), color ?? 0xd92323);
    assert.equal(material.opacity, 1);
    assert.equal(material.transparent, false);
    assert.equal(material.depthWrite, true);
    assert.equal(material.emissiveIntensity, 0);
  }
});

test('v3 controls opacity and emission independently without changing the geometry', () => {
  const reference = createBrickMesh(encodeBrickId(2, 4, 'quad'));
  for (const [transparency, glow] of [[4, 12], [0, 15], [15, 0], [15, 15]]) {
    const id = encodeBrickId(2, 4, 'quad', '#0080FF', { transparency, glow });
    const { geometry, material } = createBrickMesh(id);
    assert.deepEqual(geometry.attributes.position.array, reference.geometry.attributes.position.array);
    assert.equal(material.transparent, transparency > 0);
    assert.equal(material.depthWrite, transparency === 0);
    assert.equal(material.opacity, (15 - transparency) / 15);
    assert.equal(material.emissive.getHex(), 0x0080ff);
    assert.equal(material.emissiveIntensity, glow / 15);
  }
  const id = encodeBrickId(1, 1, 'full', undefined, { glow: 3 });
  assert.equal(createBrickMesh(id, 0x123456).material.emissive.getHex(), 0x123456);
});
