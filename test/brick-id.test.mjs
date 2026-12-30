import assert from 'node:assert/strict';
import test from 'node:test';
import {
  ARCH_BRICK, BRICK_ID_VERSION, CONVEX_CORNER, CONVEX_INVERTED_SLOPE, INNER_CORNER, INVERTED_INNER_CORNER,
  INVERTED_SLOPE, RIDGE_TILE, ROUND_BRICK, TILE,
  DOOR, DOOR_DESIGNS, HANDLE_COLORS, MINIFIGURE, HAIR_COLORS, HAIR_STYLES, hairColorIndex,
  decodeBrickId, encodeBrickId, formatBrickId, packRGB666, parseBrickId, unpackRGB666,
} from '../src/brick-id.mjs';

const defaults = { roughness: 8, metalness: 0, transmission: 0, iorCode: 3, opacity: 7, emission: 0 };
const shifts = { opacity: 56n, iorCode: 52n, emission: 48n, metalness: 44n, transmission: 40n, roughness: 12n };
const levels = { metalness: 2, iorCode: 8, roughness: 16, opacity: 8, emission: 8, transmission: 8 };

test('v1 requires an explicit color and accepts black in numeric and hex form', () => {
  assert.throws(() => encodeBrickId(1, 1), RangeError);
  assert.throws(() => encodeBrickId(1, 1, 'full'), RangeError);
  assert.equal(encodeBrickId(1, 1, 'full', 0), 0x1730000000008000n);
  assert.equal(encodeBrickId(1, 1, undefined, '#000000'), 0x1730000000008000n);
  assert.equal(encodeBrickId(2, 4, 'quad', 0), 0x1730000000008461n);
  assert.equal(encodeBrickId(2, 4, 'quad', '#0080ff'), 0x17300000083F8461n);
  assert.equal(encodeBrickId(4, 2, 'full', 0x0080ff), 0x17300000083F8023n);
  assert.deepEqual(decodeBrickId(0x1730000000008000n), {
    studsX: 1, studsZ: 1, height: 'full', shapeType: 0, direction: 0, color: 0, ...defaults,
  });
});

test('v1 IDs have a clear high bit and survive unsigned 64-bit and JSON storage', () => {
  const id = encodeBrickId(2, 4, 'full', 0xffffff, { transmission: 7, roughness: 2, iorCode: 6 });
  assert.equal(id, 0x17600703FFFF2061n);
  assert.equal(id >> 60n, BRICK_ID_VERSION);
  assert.equal(id >> 63n, 0n);
  const view = new DataView(new ArrayBuffer(8));
  view.setBigUint64(0, id);
  assert.equal(view.getBigUint64(0), id);
  assert.throws(() => decodeBrickId(id | (1n << 63n)), RangeError);
  const saved = JSON.stringify({ id: formatBrickId(id) });
  assert.equal(parseBrickId(JSON.parse(saved).id), id);
});

test('RGB666 rounds each channel independently and preserves black and white', () => {
  assert.equal(packRGB666('#000000'), 0);
  assert.equal(packRGB666('#FFFFFF'), 0x3ffff);
  assert.equal(unpackRGB666(0), 0);
  assert.equal(unpackRGB666(0x3ffff), 0xffffff);
  assert.equal(packRGB666('#D92323'), 0x36249);
  assert.equal(unpackRGB666(0x36249), 0xdb2424);
  for (let byte = 0; byte <= 255; byte++) {
    const level = Math.round(byte * 63 / 255);
    const expanded = Math.round(level * 255 / 63);
    for (const [inputShift, packedShift] of [[16, 12], [8, 6], [0, 0]]) {
      const packed = packRGB666(byte << inputShift);
      assert.equal(packed, level << packedShift);
      assert.equal(unpackRGB666(packed), expanded << inputShift);
    }
  }
});

test('all 262,144 RGB666 codes survive expansion and repacking', () => {
  for (let packed = 0; packed <= 0x3ffff; packed++) {
    assert.equal(packRGB666(unpackRGB666(packed)), packed);
  }
});

test('all 64 shape types occupy bits 39–34 independently of RGB666', () => {
  for (let shapeType = 0; shapeType < 64; shapeType++) {
    for (const [color, bits] of [[0, 0n], [0x0082ff, 0x083f0000n], [0xffffff, 0x3ffff0000n]]) {
      const shape = shapeType === MINIFIGURE
        ? { studsX: 2, studsZ: 1, height: 'full', figure: { hairStyle: 'none', hairColor: HAIR_COLORS[0], pose: 'standing' } }
        : shapeType === DOOR ? { studsX: 4, studsZ: 1, height: 'full', doorDesign: 0, handleColor: 0 }
        : { studsX: 2, studsZ: 4, height: 'quad' };
      const id = encodeBrickId(shape.studsX, shape.studsZ, shape.height, color, { shapeType });
      const base = shapeType === MINIFIGURE ? 0x1730000000008001n : shapeType === DOOR ? 0x1730000000008000n : 0x1730000000008461n;
      assert.equal(id, base | (BigInt(shapeType) << 34n) | bits);
      const part = decodeBrickId(parseBrickId(formatBrickId(id)));
      assert.deepEqual(part, { ...shape, shapeType, direction: 0, color, ...defaults });
    }
  }
});

test('shape 11 stores independent door and handle codes, including unassigned designs', () => {
  assert.equal(DOOR, 11);
  assert.deepEqual(DOOR_DESIGNS, ['Classic', 'Panelled', 'French', 'Porthole', 'Cottage']);
  assert.ok(Object.isFrozen(HANDLE_COLORS));
  assert.deepEqual(HANDLE_COLORS, [
    0xffb32e, 0xc4cbd3, 0x272d35, 0xfafaf6, 0x7e8c99, 0x515b66, 0xb56a3d, 0x815337,
    0xe5c49b, 0xda9183, 0xf6d875, 0xfff1cf, 0xa57c55, 0x633d2d, 0x412723, 0x812b3a,
    0xcc3032, 0xed7025, 0xfadc28, 0xa2c948, 0x3d9457, 0x215f49, 0x207e7d, 0x4dc7c4,
    0x62c3ec, 0x2475c8, 0x24455d, 0x51418f, 0x9658ad, 0xcb4f88, 0xf9a4ba, 0xc4a5e6,
  ]);
  const design = { shapeType: DOOR, direction: 3, roughness: 6, metalness: 1 };
  for (let bits = 0; bits < 1024; bits++) {
    const doorDesign = bits & 31, handleColor = bits >> 5;
    const id = encodeBrickId(4, 1, 'full', '#0080FF', { ...design, doorDesign, handleColor });
    assert.equal(id, 0x1730702C083F6000n | BigInt(bits));
    const part = decodeBrickId(parseBrickId(formatBrickId(id)));
    assert.deepEqual(part, { studsX: 4, studsZ: 1, height: 'full', color: 0x0082ff, ...defaults, ...design, doorDesign, handleColor });
    const { studsX, studsZ, height, color, ...options } = part;
    assert.equal(encodeBrickId(studsX, studsZ, height, color, options), id);
  }
  const invalid = 0x1730002C00008400n;
  assert.throws(() => decodeBrickId(invalid), /Door bit 10/);
  assert.throws(() => parseBrickId('0x'+invalid.toString(16)), /Door bit 10/);
  assert.throws(() => formatBrickId(invalid), /Door bit 10/);
  for (const value of [null, '1', 1.5, -1, 32, false, NaN]) {
    assert.throws(() => encodeBrickId(4, 1, 'full', 0, { ...design, doorDesign: value }), RangeError);
    assert.throws(() => encodeBrickId(4, 1, 'full', 0, { ...design, handleColor: value }), RangeError);
  }
  for (const [x,z,height] of [[1,1,'full'],[4,2,'full'],[4,1,'quad']]) {
    assert.throws(() => encodeBrickId(x,z,height,0,design), /4 × 1 Full/);
  }
  assert.throws(() => encodeBrickId(4,1,'full',0,{ doorDesign: 0 }), TypeError);
  assert.throws(() => encodeBrickId(4,1,'full',0,{ handleColor: 0 }), TypeError);
});

test('the 2×2 blue Full Inner Corner encodes shape 2 and its RGB666 color', () => {
  assert.equal(INNER_CORNER, 2);
  const id = encodeBrickId(2, 2, 'full', '#0055BF', { shapeType: INNER_CORNER });
  assert.equal(formatBrickId(id), '0x17300008056F8021');
  assert.deepEqual(decodeBrickId(id), {
    studsX: 2, studsZ: 2, height: 'full', shapeType: 2, direction: 0, color: 0x0055be, ...defaults,
  });
});

test('the grey 2×4 Tile encodes shape 3 at both heights', () => {
  assert.equal(TILE, 3);
  for (const [height, text] of [['quad', '0x1730000E8A6A8461'], ['full', '0x1730000E8A6A8061']]) {
    const id = encodeBrickId(2, 4, height, '#A0A5A9', { shapeType: TILE });
    assert.equal(formatBrickId(id), text);
    assert.deepEqual(decodeBrickId(id), {
      studsX: 2, studsZ: 4, height, shapeType: 3, direction: 0, color: 0xa2a6aa, ...defaults,
    });
  }
});

test('the dark grey 2×2 Convex Corner encodes shape 4 at both heights', () => {
  assert.equal(CONVEX_CORNER, 4);
  for (const [height, text] of [['full', '0x17300011861A8021'], ['quad', '0x17300011861A8421']]) {
    const id = encodeBrickId(2, 2, height, '#60636A', { shapeType: CONVEX_CORNER });
    assert.equal(formatBrickId(id), text);
    assert.deepEqual(decodeBrickId(id), {
      studsX: 2, studsZ: 2, height, shapeType: 4, direction: 0, color: 0x616169, ...defaults,
    });
  }
});

test('the red 2×2 Inverted Slope encodes shape 5 at both heights', () => {
  assert.equal(INVERTED_SLOPE, 5);
  for (const [height, text] of [['full', '0x1730001762498021'], ['quad', '0x1730001762498421']]) {
    const id = encodeBrickId(2, 2, height, '#D92323', { shapeType: INVERTED_SLOPE });
    assert.equal(formatBrickId(id), text);
    assert.deepEqual(decodeBrickId(id), {
      studsX: 2, studsZ: 2, height, shapeType: 5, direction: 0, color: 0xdb2424, ...defaults,
    });
  }
});

test('the white 2×2 Convex Inverted Slope encodes shape 6 at both heights', () => {
  assert.equal(CONVEX_INVERTED_SLOPE, 6);
  for (const [height, text] of [['full', '0x1730001BFFFF8021'], ['quad', '0x1730001BFFFF8421']]) {
    const id = encodeBrickId(2, 2, height, '#FFFFFF', { shapeType: CONVEX_INVERTED_SLOPE });
    assert.equal(formatBrickId(id), text);
    assert.deepEqual(decodeBrickId(id), {
      studsX: 2, studsZ: 2, height, shapeType: 6, direction: 0, color: 0xffffff, ...defaults,
    });
  }
});

test('the green 2×2 Inverted Inner Corner encodes shape 7 at both heights', () => {
  assert.equal(INVERTED_INNER_CORNER, 7);
  for (const [height, text] of [['full', '0x1730001C08D38021'], ['quad', '0x1730001C08D38421']]) {
    const id = encodeBrickId(2, 2, height, '#008F4C', { shapeType: INVERTED_INNER_CORNER });
    assert.equal(formatBrickId(id), text);
    assert.deepEqual(decodeBrickId(id), {
      studsX: 2, studsZ: 2, height, shapeType: 7, direction: 0, color: 0x008e4d, ...defaults,
    });
  }
});

test('the terracotta 3×3 Ridge Tile encodes shape 8 at both heights', () => {
  assert.equal(RIDGE_TILE, 8);
  for (const [height, text] of [['full', '0x17300023058A8042'], ['quad', '0x17300023058A8442']]) {
    const id = encodeBrickId(3, 3, height, '#C45A2A', { shapeType: RIDGE_TILE });
    assert.equal(formatBrickId(id), text);
    assert.deepEqual(decodeBrickId(id), {
      studsX: 3, studsZ: 3, height, shapeType: 8, direction: 0, color: 0xc25928, ...defaults,
    });
  }
});

test('the blue 3×3 Round Brick encodes shape 9 at both heights', () => {
  assert.equal(ROUND_BRICK, 9);
  for (const [height, text] of [['full', '0x1730002497708042'], ['quad', '0x1730002497708442']]) {
    const id = encodeBrickId(3, 3, height, '#2576C2', { shapeType: ROUND_BRICK });
    assert.equal(formatBrickId(id), text);
    assert.deepEqual(decodeBrickId(id), {
      studsX: 3, studsZ: 3, height, shapeType: 9, direction: 0, color: 0x2475c2, ...defaults,
    });
  }
});

test('the amber 4×1 Arch Brick encodes shape 10 at both heights', () => {
  assert.equal(ARCH_BRICK, 10);
  for (const [height, text] of [['full', '0x1730002B9AD48003'], ['quad', '0x1730002B9AD48403']]) {
    const id = encodeBrickId(4, 1, height, '#E5AD52', { shapeType: ARCH_BRICK });
    assert.equal(formatBrickId(id), text);
    assert.deepEqual(decodeBrickId(id), {
      studsX: 4, studsZ: 1, height, shapeType: 10, direction: 0, color: 0xe7ae51, ...defaults,
    });
  }
});

test('all four directions use only bits 45 and 46, independently of metalness and the local footprint', () => {
  const mask = 0x0000600000000000n;
  for (const metalness of [0, 1]) {
    const options = { metalness, transmission: 7, emission: 7, shapeType: 63 };
    const original = encodeBrickId(3, 17, 'quad', '#FFFFFF', options);
    assert.equal(original & mask, 0n);
    for (let direction = 0; direction < 4; direction++) {
      const id = encodeBrickId(3, 17, 'quad', '#FFFFFF', { ...options, direction });
      assert.equal(id ^ original, BigInt(direction) << 45n);
      assert.equal(id & ~mask, original);
      assert.deepEqual(decodeBrickId(parseBrickId(formatBrickId(id))), {
        studsX: 3, studsZ: 17, height: 'quad', color: 0xffffff, ...defaults, ...options, direction,
      });
    }
  }
});

test('all 2,048 ordered dimensions and heights use the low eleven bits and survive JSON round trips', () => {
  for (let shape = 0; shape < 2048; shape++) {
    const studsX = (shape & 31) + 1;
    const studsZ = ((shape >> 5) & 31) + 1;
    const height = shape & 1024 ? 'quad' : 'full';
    const id = encodeBrickId(studsX, studsZ, height, 0);
    assert.equal(id, 0x1730000000008000n | BigInt(shape));
    assert.equal(id & (1n << 11n), 0n);
    const text = JSON.parse(JSON.stringify(formatBrickId(id)));
    assert.deepEqual(decodeBrickId(parseBrickId(text)), { studsX, studsZ, height, shapeType: 0, direction: 0, color: 0, ...defaults });
  }
});

test('the material examples use six numeric codes without storing a preset name', () => {
  for (const [text, input, color, options] of [
    ['0x17301003FD407061', 0xffd700, 0xffd700, { metalness: 1, roughness: 7 }],
    ['0x17301002FBEFA061', 0xc0c0c0, 0xbebebe, { metalness: 1, roughness: 10 }],
    ['0x17300703FFFF5061', 0xffffff, 0xffffff, { transmission: 7, roughness: 5 }],
    ['0x17600703FFFF2061', 0xffffff, 0xffffff, { transmission: 7, roughness: 2, iorCode: 6 }],
    ['0x17600700083F2061', 0x0080ff, 0x0082ff, { transmission: 7, roughness: 2, iorCode: 6 }],
  ]) {
    const id = encodeBrickId(2, 4, 'full', input, options);
    assert.equal(formatBrickId(id), text);
    assert.deepEqual(decodeBrickId(parseBrickId(text.toLowerCase())), {
      studsX: 2, studsZ: 4, height: 'full', shapeType: 0, direction: 0, color, ...defaults, ...options,
    });
  }
});

test('switching from non-metal to fully metallic changes only bit 44', () => {
  const encode = metalness => encodeBrickId(2, 4, 'full', '#FFD700', { metalness, roughness: 7 });
  const plain = encode(0);
  const gold = encode(1);
  assert.equal(plain ^ gold, 1n << 44n);
  assert.deepEqual(decodeBrickId(gold), { ...decodeBrickId(plain), metalness: 1 });
});

test('every pair of material fields varies independently across all legal levels', () => {
  const fields = Object.keys(shifts);
  const baseline = { opacity: 5, iorCode: 2, emission: 6, metalness: 1, transmission: 4, roughness: 10 };
  const id = 0x152614036249A461n;
  assert.equal(encodeBrickId(2, 4, 'quad', '#D92323', baseline), id);
  for (const [i, a] of fields.entries()) {
    for (const b of fields.slice(i + 1)) {
      for (let x = 0; x < levels[a]; x++) {
        for (let y = 0; y < levels[b]; y++) {
          const options = { ...baseline, [a]: x, [b]: y };
          const actual = encodeBrickId(2, 4, 'quad', 0xd92323, options);
          const changed = (BigInt(x ^ baseline[a]) << shifts[a]) | (BigInt(y ^ baseline[b]) << shifts[b]);
          assert.equal(actual ^ id, changed);
          assert.deepEqual(decodeBrickId(actual), {
            studsX: 2, studsZ: 4, height: 'quad', shapeType: 0, direction: 0, color: 0xdb2424, ...options,
          });
        }
      }
    }
  }
});

test('all-zero and maximum legal codes leave the color and shape bits untouched', () => {
  const low = { roughness: 0, metalness: 0, transmission: 0, iorCode: 0, opacity: 0, emission: 0 };
  const high = { shapeType: 63, direction: 3, roughness: 15, metalness: 1, transmission: 7, iorCode: 7, opacity: 7, emission: 7 };
  assert.equal(encodeBrickId(1, 1, 'full', 0, low), 0x1000000000000000n);
  assert.equal(encodeBrickId(32, 32, 'quad', 0xffffff, high), 0x177777FFFFFFF7FFn);
  assert.equal(encodeBrickId(32, 32, 'quad', 0, high), 0x177777FC0000F7FFn);
});

test('the encoder rejects invalid geometry, colors, levels and removed fields', () => {
  for (const n of [-1, 0, 1.5, 33, Infinity, NaN, '2', null, undefined]) {
    assert.throws(() => encodeBrickId(n, 2, 'full', 0), RangeError);
    assert.throws(() => encodeBrickId(2, n, 'full', 0), RangeError);
  }
  for (const height of ['half', 'plate', 1, null]) {
    assert.throws(() => encodeBrickId(2, 4, height, 0), RangeError);
  }
  for (const color of [-1, 0x1000000, 0.5, NaN, Infinity, undefined, null, false, '#fff', '#GG1122', '#112233FF', 'red']) {
    assert.throws(() => encodeBrickId(2, 4, 'full', color), RangeError);
    assert.throws(() => packRGB666(color), RangeError);
  }
  for (const packed of [-1, 0x40000, 0.5, NaN, Infinity, null, false, '123', undefined]) {
    assert.throws(() => unpackRGB666(packed), RangeError);
  }
  for (const shapeType of [-1, 64, 1.5, NaN, Infinity, null, false, '1']) {
    assert.throws(() => encodeBrickId(2, 4, 'full', 0, { shapeType }), RangeError);
  }
  for (const direction of [-1, 4, 90, 1.5, NaN, Infinity, null, false, '1']) {
    assert.throws(() => encodeBrickId(2, 4, 'full', 0, { direction }), RangeError);
  }
  for (const name of Object.keys(shifts)) {
    for (let code = levels[name]; code <= 15; code++) {
      assert.throws(() => encodeBrickId(2, 4, 'full', 0, { [name]: code }), RangeError);
    }
    for (const value of [-1, 16, 0.5, NaN, Infinity, '1', false, true, null]) {
      assert.throws(() => encodeBrickId(2, 4, 'full', 0, { [name]: value }), RangeError);
    }
  }
  for (const options of [null, [], 7, { finish: 0 }, { surfaceModifier: 1 }, { glow: 12 }, { ior: 1.65 }]) {
    assert.throws(() => encodeBrickId(2, 4, 'full', 0, options), TypeError);
  }
});

test('all read paths reject other versions and all 63 nonzero combinations of the six reserved bits', () => {
  function reject(id) {
    assert.throws(() => parseBrickId('0x' + id.toString(16).padStart(16, '0')), RangeError);
    assert.throws(() => decodeBrickId(id), RangeError);
    assert.throws(() => formatBrickId(id), RangeError);
  }
  for (let version = 0n; version <= 15n; version++) {
    if (version !== 1n) reject((version << 60n) | 0x07600703FFFF2061n);
  }
  const reserved = [59n, 55n, 51n, 47n, 43n, 11n];
  for (let mask = 1; mask < (1 << reserved.length); mask++) {
    let id = 0x17606703FFFF2061n;
    for (const [i, bit] of reserved.entries()) {
      if (mask & (1 << i)) id |= 1n << bit;
    }
    reject(id);
  }
  reject(0x1F700F03FFFF2061n);
  for (let code = 8n; code <= 15n; code++) reject(0x17300003FD407061n | (code << 44n));
  reject(0x1000000000000800n);
  for (let bit = 16n; bit <= 33n; bit++) reject(0x173000FC00008800n | (1n << bit));
});

test('text IDs have exactly sixteen hex digits and numeric IDs require unsigned 64-bit BigInts', () => {
  for (const value of [-1n, 1n << 64n, 0x117600703FFFF2061n]) {
    assert.throws(() => decodeBrickId(value), RangeError);
    assert.throws(() => formatBrickId(value), RangeError);
  }
  assert.throws(() => decodeBrickId(Number(0x17600703FFFF2061n)), TypeError);
  for (const text of ['0x61', '0x10000000000000000', '0x100000000000000G', '17600703FFFF2061', 0x17600703FFFF2061n]) {
    assert.throws(() => parseBrickId(text), TypeError);
  }
});

test('shape 42 repurposes only the low 11 bits while preserving its mounting dimensions', () => {
  for (let bits = 0; bits < 2048; bits++) {
    const id = 0x173000AB62498000n | BigInt(bits);
    const { studsX, studsZ, height, color, figure, ...fields } = decodeBrickId(id);
    assert.deepEqual([studsX, studsZ, height], [2, 1, 'full']);
    assert.equal(figure.hairStyle, HAIR_STYLES[bits & 31] ?? (bits & 31));
    assert.equal(figure.hairColor, HAIR_COLORS[(bits >> 5) & 31]);
    assert.equal(figure.pose, (bits & 1024) ? 'sitting' : 'standing');
    assert.equal(encodeBrickId(studsX, studsZ, height, color, { ...fields, figure }), id);
  }
  assert.equal(hairColorIndex('#653D2A'), 3);
  const design = figure => encodeBrickId(2, 1, 'full', '#D92323', { shapeType: MINIFIGURE, figure });
  const appearance = { hairStyle: 'swept', hairColor: '#663D2A' };
  const walk = design({ ...appearance, pose: 'walking' });
  assert.equal(walk, 0x173000AB62498062n);
  assert.equal(design({ ...appearance, pose: 'sitting' }), walk | 0x400n);
  assert.equal(design({ ...appearance, pose: { leftLeg: 90, rightLeg: 90, leftArm: 45 } }), walk | 0x400n);
  assert.throws(() => design({ hairStyle: 'bad' }), RangeError);
  assert.throws(() => design({ hairColor: 'bad' }), RangeError);
  assert.throws(() => encodeBrickId(2, 1, 'full', 0, { figure: appearance }), TypeError);
});
