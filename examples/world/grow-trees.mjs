// Run node examples/world/grow-trees.mjs to regenerate woodland trees in content/templates/.
// The runtime consumes ordinary JSON. Coordinates are in studs, Y is in Quads.
import { writeFileSync } from 'node:fs';
import {
  CONVEX_CORNER, CONVEX_INVERTED_SLOPE, INVERTED_SLOPE, RECTANGULAR, SLOPE,
  encodeBrickId, formatBrickId,
} from '../../src/brick-id.mjs';

function brick(x, z, color, shapeType = RECTANGULAR, roughness = 10) {
  const code = encodeBrickId(x, z, 'full', color, {shapeType, roughness});
  return {brickId: formatBrickId(code)};
}

function part(key, source, x, y, z, direction = 0) {
  return {key, ...source, at: [x, y, z], direction};
}

function template(id, parts, version = 1) {
  // One line per placement, like the hand-written world templates.
  const rows = parts.map(({key, brickId, asset, at, direction}) => {
    const source = brickId ? `"brickId": "${brickId}"` : `"asset": "${asset}"`;
    const turn = direction ? `, "direction": ${direction}` : '';
    return `    {"key": "${key}", ${source}, "at": [${at.join(', ')}]${turn}}`;
  });
  writeFileSync(new URL(`../../content/templates/${id}.json`, import.meta.url), `{
  "kind": "template",
  "id": "${id}",
  "version": ${version},
  "parts": [
${rows.join(',\n')}
  ]
}
`);
  return {asset: id};
}

const timber = brick(2, 2, '#925131', RECTANGULAR, 11);
const bark = brick(2, 2, '#774132');
const twig = brick(1, 1, '#784234');
const fork = brick(1, 2, '#8e5030', INVERTED_SLOPE);

// One 2×2 Full brick per trunk layer. Keep the lighter timber at the
// base and every third layer, with the first branch above head height.
function trunk(height) {
  const parts = [part('base', timber, -1, 0, -1)];
  for (let y = 4; y < height; y += 4) {
    if (y % 12 === 0) {
      parts.push(part('knot-' + y, timber, -1, y, -1));
    } else {
      parts.push(part('trunk-' + y, bark, -1, y, -1));
    }
  }
  return parts;
}

// Each limb grows in one quadrant from its own stud on top of the trunk.
// A stepped fork carries a spreading crown, with sloped leaves at the rim.
function broadleaf(species, height, stagger, [shade, green, light, highlight]) {
  const heart = brick(2, 2, shade);
  const spread = brick(2, 3, green);
  const tip = brick(2, 2, light);
  const rim = brick(2, 2, green, SLOPE);
  const bud = brick(2, 2, highlight, CONVEX_CORNER, 11);
  const limb = template(species + '-limb', [
    part('fork', fork, 0, 0, 0, 2),
    part('branch', fork, 0, 4, 1, 1),
    part('shade', heart, 0, 8, 0),
    part('fan', spread, 0, 12, 0),
    part('split', spread, 0, 16, 0, 1),
    part('lower', heart, 0, 16, 2),
    part('core', heart, 0, 20, 0),
    part('outer', tip, 2, 20, 0),
    part('lower-tip', rim, 0, 20, 2, 2),
    part('diagonal', bud, 1, 24, 2, 2),
    part('upper', tip, 0, 24, 0),
    part('outer-tip', bud, 2, 24, 0, 2),
    part('rise', rim, 0, 28, 0, 1),
    part('crest', bud, 0, 32, 0, 2),
  ]);
  const parts = trunk(height);
  stagger.forEach((levels, i) => {
    const x = i === 1 || i === 2 ? -1 : 0;
    const z = i < 2 ? 0 : -1;
    for (let j = 0; j < levels; j++) {
      parts.push(part(`stem-${i}-${j}`, twig, x, height + 4 * j, z));
    }
    parts.push(part('limb-' + i, limb, 0, height + 4 * levels, 0, i));
  });
  template('tall-' + species, parts, 2);
}

broadleaf('oak', 24, [1, 0, 2, 1], ['#26613e', '#4d913d', '#87b844', '#aece45']);
broadleaf('maple', 20, [0, 2, 1, 3], ['#a33b2c', '#d75724', '#f69123', '#ffc63d']);

// Interlocked whorls. The inner corner of the upper slope carries the next
// course. The outer spray reaches further on the lowest course only.
function conifer(species, height, tiers, [shade, middle, sun, peak]) {
  const name = suffix => species + '-' + suffix;
  const spar = brick(1, 3, shade, INVERTED_SLOPE);
  const fan = brick(2, 2, middle);
  const flared = brick(2, 2, shade, CONVEX_INVERTED_SLOPE);
  const blade = brick(2, 2, sun, SLOPE);
  const mantle = brick(3, 2, sun, CONVEX_CORNER);
  const needle = brick(2, 2, peak, CONVEX_CORNER);
  const tuft = brick(1, 1, peak, CONVEX_CORNER);
  const spray = brick(3, 2, middle);
  const bough = {
    4: template(name('tier-4'), [
      part('branch', spar, 0, 0, 0, 2),
      part('base', fan, 0, 4, 0),
      part('end', fan, 0, 4, 2),
      part('sweep', blade, 0, 8, 2, 2),
      part('hood', mantle, 0, 8, 0, 2),
    ]),
    3: template(name('tier-3'), [
      part('shoulder', flared, 0, 0, 0, 2),
      part('middle', spray, 0, 4, 0),
      part('hood', mantle, 0, 8, 0, 2),
    ]),
    2: template(name('tier-2'), [
      part('shoulder', flared, 0, 0, 0, 2),
      part('hood', needle, 0, 4, 0, 2),
    ]),
  };
  const parts = trunk(height);
  let y = height;
  for (const [tier, radius] of tiers.entries()) {
    for (let i = 0; i < 4; i++) parts.push(part(`tier-${tier}-${i}`, bough[radius], 0, y, 0, i));
    y += radius === 2 ? 8 : 12;
  }
  for (let i = 0; i < 4; i++) {
    parts.push(part('tip-' + i, tuft, i % 2 - 1, y, Math.floor(i / 2) - 1, [0, 1, 3, 2][i]));
  }
  template('tall-' + species, parts, 2);
}

conifer('pine', 24, [4, 3, 2], ['#204c38', '#2e7050', '#4b9556', '#80b854']);
conifer('fir', 20, [4, 4, 3, 2], ['#153c3d', '#19534b', '#217c63', '#5bad77']);
conifer('snow-fir', 20, [4, 3, 3, 2], ['#214b59', '#347477', '#b3d5de', '#f2fbff']);
