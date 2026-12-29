import { Mesh, MeshPhysicalMaterial } from 'three';
import { decodeBrickId, IOR_VALUES, ROUGHNESS_VALUES, RECTANGULAR } from './brick-id.mjs';
import { createFrustumBrickGeometry } from './frustum-brick.mjs';

// These values drive both the renderer and the Studio controls.
const linear = Object.freeze(Array.from({ length: 16 }, (_, code) => code / 15));
export const MATERIAL_VALUES = Object.freeze({
  roughness: ROUGHNESS_VALUES,
  metalness: linear,
  transmission: linear,
  opacity: linear,
  emissiveIntensity: Object.freeze(linear.map(value => 2 * value)),
  ior: IOR_VALUES,
});

function materialFor(part, fallbackColor) {
  const { color = fallbackColor, roughness, metalness, transmission, opacity, iorCode, emission } = part;
  return new MeshPhysicalMaterial({
    color,
    roughness: ROUGHNESS_VALUES[roughness],
    metalness: MATERIAL_VALUES.metalness[metalness],
    transmission: MATERIAL_VALUES.transmission[transmission],
    opacity: MATERIAL_VALUES.opacity[opacity],
    ior: IOR_VALUES[iorCode] ?? 1.5,
    emissive: emission > 0 ? color : 0,
    emissiveIntensity: MATERIAL_VALUES.emissiveIntensity[emission],
    transparent: opacity < 15,
    depthWrite: opacity === 15,
    visible: opacity > 0,
  });
}

/** Build only the material when editing an existing part. */
export function createBrickMaterial(id, fallbackColor = 0xd92323) {
  return materialFor(decodeBrickId(id), fallbackColor);
}

/** Build standard geometry in millimetres with the ID's six optical properties. */
export function createBrickMesh(id, fallbackColor = 0xd92323) {
  const part = decodeBrickId(id);
  if (part.shapeType !== RECTANGULAR) {
    throw new RangeError('No geometry is defined for shape type ' + part.shapeType + '.');
  }
  const geometry = createFrustumBrickGeometry(part.studsX, part.studsZ, { height: part.height });
  return new Mesh(geometry, materialFor(part, fallbackColor));
}
