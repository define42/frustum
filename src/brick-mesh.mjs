import { DataTexture, Mesh, MeshPhysicalMaterial } from 'three';
import { decodeBrickId, Finish } from './brick-id.mjs';
import { createFrustumBrickGeometry } from './frustum-brick.mjs';

// At 40 × 40 pixels each 1% step adds exactly 16 flecks. Replaying the same
// sequence keeps every fleck in place as density increases.
const glitterMasks = [];
function getGlitterMask(level) {
  if (glitterMasks[level]) return glitterMasks[level];
  const size = 40;
  const data = new Uint8Array(size * size * 4);
  const count = level * size * size / 100;
  let seed = 1;
  for (let drawn = 0; drawn < count;) {
    seed = (seed * 48271) % 2147483647;
    const offset = (seed % (size * size)) * 4;
    if (data[offset]) continue;
    data.fill(255, offset, offset + 4);
    drawn++;
  }
  const mask = new DataTexture(data, size, size);
  mask.needsUpdate = true;
  glitterMasks[level] = mask;
  return mask;
}

function finishOptions(finish, level, color) {
  switch (finish) {
    case Finish.Solid:
      return { roughness: 0.25, metalness: 0.05 };
    case Finish.Transparent:
      return { roughness: 0.12, transparent: true, opacity: 0.5, depthWrite: false };
    case Finish.Chrome:
      return { roughness: 0.06, metalness: 1 };
    case Finish.Pearl:
      return { roughness: 0.3, iridescence: 0.65, clearcoat: 0.5, clearcoatRoughness: 0.15 };
    case Finish.Metallic:
      return { roughness: 0.35, metalness: 0.8 };
    case Finish.Satin: {
      const roughness = level / 15;
      return { roughness, sheen: 0.6 * (1 - roughness), sheenColor: 0xffffff, sheenRoughness: roughness };
    }
    case Finish.Glitter: {
      const mask = getGlitterMask(level);
      return {
        roughness: 0.4, clearcoat: 1, clearcoatRoughness: 0.08, clearcoatMap: mask,
        sheen: 1, sheenColor: 0xffffff, sheenRoughness: 0.4, sheenColorMap: mask,
      };
    }
    case Finish.Glow:
      return { roughness: 0.65, specularIntensity: 0.3, emissive: color, emissiveIntensity: level / 15 };
    case Finish.Rubber:
      return { roughness: 0.95, specularIntensity: 0.15 };
    default:
      throw new RangeError('Unsupported brick finish.');
  }
}

/** Build a brick. Only IDs with unspecified color use the fallback. */
export function createBrickMesh(id, fallbackColor = 0xd92323) {
  const { studsX, studsZ, height, color = fallbackColor, finish, surfaceModifier } = decodeBrickId(id);
  const geometry = createFrustumBrickGeometry(studsX, studsZ, { height });
  const material = new MeshPhysicalMaterial({
    color, emissiveIntensity: 0, ...finishOptions(finish, surfaceModifier, color),
  });
  return new Mesh(geometry, material);
}
