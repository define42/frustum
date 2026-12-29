import { Mesh, MeshStandardMaterial } from 'three';
import { decodeBrickId } from './brick-id.mjs';
import { createFrustumBrickGeometry } from './frustum-brick.mjs';

/** Build a standard brick. Only IDs with unspecified color use the fallback. */
export function createBrickMesh(id, fallbackColor = 0xd92323) {
  const { studsX, studsZ, height, color = fallbackColor, transparency = 0, glow = 0 } = decodeBrickId(id);
  const geometry = createFrustumBrickGeometry(studsX, studsZ, { height });
  const material = new MeshStandardMaterial({
    color,
    transparent: transparency > 0,
    opacity: (15 - transparency) / 15,
    depthWrite: transparency === 0,
    emissive: color,
    emissiveIntensity: glow / 15,
  });
  return new Mesh(geometry, material);
}
