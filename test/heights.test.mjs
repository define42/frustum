import assert from 'node:assert/strict';
import test from 'node:test';
import { createFrustumBrickGeometry } from '../src/frustum-brick.mjs';

// Coordinates in the geometry are stored as Float32 values.
function close(actual, expected) {
  assert.ok(Math.abs(actual - expected) < 1e-5, `${actual} ≠ ${expected}`);
}

function levels(geometry) {
  const p = geometry.getAttribute('position');
  const ys = new Set();
  for (let i = 0; i < p.count; i++) ys.add(p.getY(i));
  assert.equal(ys.size, 4);
  const [base, ceiling, deck, tip] = [...ys].sort((a, b) => a - b);
  return { base, ceiling, deck, tip };
}

test('four fully seated Quads align with one Full at the deck and stud tips', () => {
  const full = levels(createFrustumBrickGeometry());
  const quad = levels(createFrustumBrickGeometry(2, 4, { height: 'quad' }));
  for (const part of [full, quad]) {
    close(part.base, 0);
    close(part.ceiling, 2.2);
    close(part.tip - part.deck, 2.2);
  }
  close(quad.deck, 10 / 3);
  close(quad.deck * 4, full.deck);
  close(quad.deck * 3 + quad.tip, full.tip);
});

test('named heights and their exact numeric equivalents generate the same geometry', () => {
  for (const pitch of [10, 12]) {
    for (const [name, mm] of [['full', 4 * pitch / 3], ['quad', pitch / 3]]) {
      const make = height => createFrustumBrickGeometry(1, 2, { pitch, height });
      close(levels(make(name)).deck, mm);
      assert.deepEqual(make(name).attributes.position.array, make(mm).attributes.position.array);
    }
  }
});

test('unsupported body heights are rejected', () => {
  for (const height of [20 / 3, 10, 3.33, 'other', null, NaN]) {
    assert.throws(() => createFrustumBrickGeometry(2, 4, { height }), RangeError);
  }
});
