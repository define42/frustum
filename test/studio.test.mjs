import assert from 'node:assert/strict';
import test from 'node:test';
import { IOR_VALUES, ROUGHNESS_VALUES, encodeBrickId, formatBrickId } from '../src/brick-id.mjs';
import {
  build, defaults, fromFile, preset, properties, readID, standard, withCode, withPhysical,
} from '../web/parameters.mjs';

const crystalID = '0x1F700F03FFFF2061';
const goldID = '0x1F40F003FD407061';
const glassID = '0x1F400F03FFFF5061';
const aluminiumID = '0x1F40F002FBEFA061';
const levels = Array.from({ length: 16 }, (_, i) => i / 15);
const codes = [
  ['iorCode', 'ior', IOR_VALUES], ['roughness', 'roughness', ROUGHNESS_VALUES],
  ['metalness', 'metalness', levels], ['transmission', 'transmission', levels],
  ['opacity', 'opacity', levels], ['emission', 'emissiveIntensity', levels.map(x => 2 * x)],
];

test('the 2 × 4 Full presets reproduce the reference IDs and reuse geometry', () => {
  const part = standard();
  assert.deepEqual(readID(goldID), part);
  assert.equal(part.shapeType, 0);
  const first = build(part);
  assert.equal(first.placeholder, false);
  assert.deepEqual(first.size, [19.8, 39.8, 40 / 3 + 2.2]);
  for (const [name, id, roughness, metalness, transmission, ior] of [
    ['Crystal', crystalID, 0.02, 0, 1, 1.65],
    ['Glass', glassID, 0.12, 0, 1, 1.50],
    ['Gold', goldID, 0.20, 1, 0, 1.50],
    ['Aluminium', aluminiumID, 0.35, 1, 0, 1.50],
  ]) {
    const next = { ...part, ...preset(name) };
    assert.deepEqual(readID(id), next);
    const model = build(next, first);
    assert.equal(model.id, id);
    assert.equal(model.geometry, first.geometry);
    assert.equal(model.material.color.getHex(), parseInt(next.color.slice(1), 16));
    assert.equal(model.material.metalness, metalness);
    assert.equal(model.material.transmission, transmission);
    assert.equal(model.material.opacity, 1);
    assert.equal(model.material.roughness, roughness);
    assert.equal(model.material.ior, ior);
  }
  for (const [name, color] of [['Plastic', '#DB2424'], ['Chrome', '#F7F7FF']]) {
    const next = { ...part, ...preset(name) };
    assert.equal(next.color, color);
    assert.deepEqual(readID(build(next).id), next);
  }
});

test('all shape types survive IDs and settings with unassigned shapes marked as placeholders', () => {
  const source = standard();
  const reference = build(source);
  for (let shapeType = 0; shapeType < 64; shapeType++) {
    const part = { ...source, shapeType };
    const model = build(part, reference);
    assert.equal(model.placeholder, shapeType !== 0);
    assert.deepEqual(model.geometry.attributes.position.array, reference.geometry.attributes.position.array);
    assert.equal(model.id, formatBrickId(BigInt(goldID) | (BigInt(shapeType) << 34n)));
    assert.deepEqual(readID(model.id), part);
    assert.deepEqual(fromFile(JSON.parse(JSON.stringify(part))), part);
  }
  const quad = { ...source, height: 'quad', color: '#000000', shapeType: 63 };
  const model = build(quad);
  assert.equal(model.placeholder, true);
  assert.deepEqual(readID(model.id), quad);
  assert.equal(model.material.color.getHex(), 0);
  assert.equal(build({ ...quad, shapeType: 0 }, model).placeholder, false);
});

test('imported colors use canonical expanded RGB666 values across settings, IDs and previews', () => {
  for (const [input, color] of [['#C0C0C0', '#BEBEBE'], ['#d92323', '#DB2424'], ['#000001', '#000000']]) {
    const part = fromFile({ ...standard(), color: input });
    assert.equal(part.color, color);
    const model = build(part);
    assert.equal(model.material.color.getHex(), parseInt(color.slice(1), 16));
    assert.deepEqual(readID(model.id), part);
    assert.deepEqual(fromFile(part), part);
  }
});

test('glass keeps its explicit color in the preview, settings and recomputed ID', () => {
  for (const [input, color, id] of [
    ['#000000', '#000000', '0x1F700F0000002061'],
    ['#ffffff', '#FFFFFF', crystalID],
    ['#0080ff', '#0082FF', '0x1F700F00083F2061'],
  ]) {
    const data = { ...readID(crystalID), color: input, id: goldID };
    const restored = fromFile(JSON.parse(JSON.stringify(data)));
    assert.equal(restored.color, color);
    assert.deepEqual(restored, readID(id));
    const model = build(restored);
    assert.equal(model.id, id);
    assert.equal(model.material.color.getHex(), parseInt(color.slice(1), 16));
    assert.equal(model.material.transmission, 1);
    assert.equal(model.material.ior, 1.65);
  }
});

test('ID input preserves both axes, heights, explicit color and all six codes', () => {
  for (let i = 0; i < 16; i++) {
    const studsX = i + 1, studsZ = 32 - i;
    const height = i % 2 ? 'full' : 'quad';
    const color = ['#FFFFFF', '#000000', '#00AACE'][i % 3];
    const appearance = { roughness: 15 - i, metalness: (i + 2) % 16, transmission: (i + 4) % 16,
      opacity: i, iorCode: i % 11, emission: (i + 6) % 16 };
    const id = formatBrickId(encodeBrickId(studsX, studsZ, height, color, appearance));
    const part = readID(' ' + id.toLowerCase() + ' ');
    assert.deepEqual(part, { studsX, studsZ, height, shapeType: 0, color, ...appearance, geometry: defaults, overrides: {} });
    const model = build(part);
    assert.equal(model.id, id);
    assert.equal(model.material.color.getHex(), parseInt(color.slice(1), 16));
    assert.equal(model.material.opacity, appearance.opacity / 15);
    assert.equal(model.material.visible, appearance.opacity !== 0);
  }
});

test('each exact physical value maps back to its code and survives both save formats', () => {
  const initial = standard();
  const base = build(initial);
  for (const [field, property, values] of codes) {
    for (const [code, value] of values.entries()) {
      const part = withCode(initial, field, code);
      assert.deepEqual(part, { ...initial, [field]: code });
      if (value !== null) assert.deepEqual(withPhysical(initial, property, value), part);
      const model = build(part, base);
      assert.equal(model.geometry, base.geometry);
      assert.equal(model.material[property], value ?? 1.5);
      assert.deepEqual(readID(model.id), part);
      assert.deepEqual(fromFile(JSON.parse(JSON.stringify(part))), part);
    }
  }
  assert.equal(withPhysical(withCode(initial, 'iorCode', 0), 'ior', 1.50).iorCode, 4);
});

test('nonrepresentable values retain the previous codes until each override is cleared', () => {
  const base = standard();
  const reference = build(base);
  const values = { ior: 1.655683, roughness: 0.02001, metalness: 0.49, transmission: 0.71,
    opacity: 0.52, emissiveIntensity: 1.53, thickness: 4, specularIntensity: 0.375 };
  assert.deepEqual(Object.keys(properties).sort(), Object.keys(values).sort());
  let part = base;
  for (const [name, value] of Object.entries(values)) {
    part = withPhysical(part, name, value);
    const model = build(part, reference);
    assert.equal(model.id, null, name);
    assert.equal(model.geometry, reference.geometry);
    assert.equal(model.material[name], value, name);
    assert.equal(model.base[name], reference.material[name]);
  }
  assert.deepEqual(part, { ...standard(), overrides: values });
  assert.deepEqual(fromFile(JSON.parse(JSON.stringify(part))), part);
  const custom = build(part, reference).material;
  assert.equal(custom.transparent, true);
  assert.equal(custom.depthWrite, false);
  assert.equal(custom.emissive.getHex(), custom.color.getHex());
  const expected = { ...values };
  for (const [field, property] of codes) {
    part = withCode(part, field, base[field]);
    delete expected[property];
    assert.deepEqual(part, { ...base, overrides: expected });
  }
  part = withPhysical(part, 'thickness', 0);
  part = withPhysical(part, 'specularIntensity', 1);
  assert.deepEqual(part, base);
  const fine = withPhysical(base, 'roughness', 0.20001);
  assert.deepEqual(withPhysical(fine, 'roughness', 0.20), base);
  assert.equal(build(withCode(fine, 'roughness', 7)).id, goldID);
});

test('each custom geometry field invalidates the standard ID and rebuilds the shape', () => {
  const base = build(standard());
  const edits = { pitch: 11, clearance: 0.3, studHeight: 2, baseSize: 7,
    angleDegrees: 15, pocketBaseSize: 6.7, includeBottomPockets: false };
  for (const [field, value] of Object.entries(edits)) {
    const part = standard();
    part.geometry[field] = value;
    const model = build(part, base);
    assert.equal(model.id, null, field);
    assert.notDeepEqual(model.geometry.attributes.position.array, base.geometry.attributes.position.array, field);
    assert.equal(build(standard(), model).id, goldID);
  }
  const quad = build({ ...standard(), height: 'quad', geometry: edits });
  assert.deepEqual(quad.size, [21.7, 43.7, 11 / 3 + 2]);
  assert.equal(quad.tip, 7 - 4 * Math.tan(15 * Math.PI / 180));
});

test('settings preserve custom geometry and optics, recomputing the ID independently of camera data', () => {
  const custom = { ...standard(), studsX: 4, studsZ: 2, height: 'quad', color: '#0082FF',
    geometry: { ...defaults, pitch: 12 }, iorCode: 7, overrides: { transmission: 0.81, thickness: 4 } };
  for (const part of [standard(), custom]) {
    const saved = JSON.stringify({ ...part, id: glassID, camera: 'Bottom' });
    const restored = fromFile(JSON.parse(saved));
    assert.deepEqual(restored, part);
    assert.equal(build(restored).id, part === custom ? null : goldID);
  }

  const saved = { ...readID(glassID), id: glassID, overrides: { ior: 1.65, roughness: 0.02 } };
  assert.deepEqual(fromFile(saved), readID(crystalID));
  assert.equal(build(fromFile(saved)).id, crystalID);
});

test('settings require a complete shape, color, geometry and six numeric codes', () => {
  for (const color of [null, undefined, 0, 0xffffff, false, '000000', '#fff', 'Default']) {
    assert.throws(() => fromFile({ ...standard(), color, id: goldID }));
  }
  for (const shapeType of [null, false, '1', 0.1, -1, 64, Infinity, NaN, undefined]) {
    assert.throws(() => fromFile({ ...standard(), shapeType }));
  }
  for (const key of Object.keys(standard())) {
    const part = standard();
    delete part[key];
    assert.throws(() => build(fromFile(part)), key);
  }
  for (const [key] of codes) {
    for (const bad of [null, false, '7', 0.1, -1, 16, Infinity, NaN]) {
      assert.throws(() => build(fromFile({ ...standard(), [key]: bad })), key);
    }
  }
  for (const [key, [, min, max]] of Object.entries(properties)) {
    for (const bad of [null, '1', false, min - 1, max + 1, Infinity, NaN]) {
      assert.throws(() => build(fromFile({ ...standard(), overrides: { [key]: bad } })), key);
    }
  }
});

test('invalid IDs, malformed settings and impossible geometry are rejected', () => {
  assert.throws(() => withCode(standard(), 'shapeType', 1));
  assert.throws(() => withCode(standard(), 'finish', 0));
  assert.throws(() => withPhysical(standard(), 'sheen', 0.3));
  assert.throws(() => withPhysical(standard(), 'ior', null));
  for (const id of ['0x123', '0x5F701FFFFFFF0061', '0x6F700FFFFFFF2061', '0x7F700F03FFFF2061', '0x8F700F03FFFF2061',
    '0x1FB00F03FFFF2061', '0x1F700F03FFFF2861', '0x1F40000000008800']) {
    assert.throws(() => readID(id));
  }
  for (const change of [
    { studsX: 0 }, { studsZ: 33 }, { height: 'half' }, { color: 'blue' }, { finish: 0 },
    { surfaceModifier: 0 }, { overrides: [] }, { overrides: { unknown: 1 } },
    { overrides: { sheen: 0.8 } }, { geometry: {} }, { iorCode: 11 },
  ]) {
    assert.throws(() => build(fromFile({ ...standard(), ...change })));
  }
  for (const edit of [
    { pitch: 0 }, { clearance: -1 }, { baseSize: 9.8 }, { angleDegrees: 80 },
    { studHeight: 4 }, { pocketBaseSize: 1 }, { includeBottomPockets: 1 }, { unknown: 0 },
  ]) {
    const part = { ...standard(), height: 'quad', geometry: { ...defaults, ...edit } };
    assert.throws(() => build(fromFile(part)));
  }
});
