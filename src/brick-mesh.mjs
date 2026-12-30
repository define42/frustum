import { Mesh, MeshPhysicalMaterial } from 'three';
import { decodeBrickId, IOR_VALUES, ROUGHNESS_VALUES, DOOR, MINIFIGURE } from './brick-id.mjs';
import { createFrustumBrickGeometry } from './frustum-brick.mjs';

// These values drive both the renderer and the Studio controls.
const linear = Object.freeze(Array.from({ length: 8 }, (_, code) => code / 7));
export const MATERIAL_VALUES = Object.freeze({
  roughness: ROUGHNESS_VALUES,
  metalness: Object.freeze([0, 1]),
  transmission: linear,
  opacity: linear,
  emissiveIntensity: Object.freeze(linear.map(value => 2 * value)),
  ior: IOR_VALUES,
});

// Keep the paint shader when Three.js clones a material.
class PaintedMaterial extends MeshPhysicalMaterial {
  // Three applies vertex paint only to the base colour. Use the same linear
  // RGB for emission so that trim can glow even when the body is black.
  onBeforeCompile(shader) {
    shader.fragmentShader = shader.fragmentShader.replace('#include <emissivemap_fragment>', `
      #include <emissivemap_fragment>
      #ifdef USE_COLOR
        totalEmissiveRadiance *= vColor.rgb;
      #endif
    `);
  }
}

function materialFor(part) {
  const { color, roughness, metalness, transmission, opacity, iorCode, emission } = part;
  const alpha = MATERIAL_VALUES.opacity[opacity];
  const vertexColors = part.shapeType === MINIFIGURE || part.shapeType === DOOR;
  const paint = vertexColors ? 0xffffff : color;
  const Material = vertexColors ? PaintedMaterial : MeshPhysicalMaterial;
  return new Material({
    color: paint,
    vertexColors,
    roughness: ROUGHNESS_VALUES[roughness],
    metalness: MATERIAL_VALUES.metalness[metalness],
    transmission: MATERIAL_VALUES.transmission[transmission],
    opacity: alpha,
    ior: IOR_VALUES[iorCode],
    emissive: emission > 0 ? paint : 0,
    emissiveIntensity: MATERIAL_VALUES.emissiveIntensity[emission],
    transparent: alpha < 1,
    depthWrite: alpha === 1,
    visible: alpha > 0,
  });
}

/** Build only the material when editing an existing part. */
export function createBrickMaterial(id) {
  return materialFor(decodeBrickId(id));
}

// Three.js uses a right-handed Y axis. Clockwise from above is negative yaw.
export function directionYaw(direction) {
  return direction === 0 ? 0 : -direction * Math.PI / 2;
}

/** Build standard geometry in millimetres with the ID's six optical properties. */
export function createBrickMesh(id, figure) {
  const part = decodeBrickId(id);
  const geometry = createFrustumBrickGeometry(part.studsX, part.studsZ, {
    height: part.height, shapeType: part.shapeType, color: part.color,
    doorDesign: part.doorDesign, handleColor: part.handleColor,
    figure: part.figure ? { ...part.figure, ...figure } : figure,
  });
  const mesh = new Mesh(geometry, materialFor(part));
  mesh.rotation.y = directionYaw(part.direction);
  return mesh;
}
