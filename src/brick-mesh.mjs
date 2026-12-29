import { DataTexture, Mesh, MeshPhysicalMaterial } from 'three';
import { decodeBrickId, Finish } from './brick-id.mjs';
import { createFrustumBrickGeometry } from './frustum-brick.mjs';

// At 40 × 40 pixels each 1% step adds exactly 16 flecks. Replaying the same
// sequence keeps every fleck in place as density increases.
const fleckMaps = { [Finish.Glitter]: [], [Finish.Speckle]: [] };
function getFleckMap(finish, level) {
  const cache = fleckMaps[finish];
  if (cache[level]) return cache[level];
  // Glitter masks the reflections. Speckle darkens the base color without
  // changing alpha, so its background must be opaque white.
  const background = finish === Finish.Speckle ? 255 : 0;
  const fleck = finish === Finish.Speckle ? 48 : 255;
  const size = 40;
  const data = new Uint8Array(size * size * 4).fill(background);
  const count = level * size * size / 100;
  let seed = 1;
  for (let drawn = 0; drawn < count;) {
    seed = (seed * 48271) % 2147483647;
    const offset = (seed % (size * size)) * 4;
    if (data[offset] !== background) continue;
    data.fill(fleck, offset, offset + 3);
    data[offset + 3] = 255;
    drawn++;
  }
  const map = new DataTexture(data, size, size);
  map.needsUpdate = true;
  cache[level] = map;
  return map;
}

function finishOptions(finish, level, color) {
  const t = level / 15;
  switch (finish) {
    case Finish.Solid:
      return { roughness: t, metalness: 0.05 };
    case Finish.Transparent:
      return { roughness: 0.12, transmission: t };
    case Finish.Chrome:
      // Three.js ignores dielectric reflectivity at full metalness.
      return { roughness: 0.06, reflectivity: t, metalness: t };
    case Finish.Pearl:
      return { roughness: 0.3, iridescence: t, clearcoat: 0.5, clearcoatRoughness: 0.15 };
    case Finish.Metallic:
      return { roughness: 0.35, metalness: t };
    case Finish.Satin:
      return { roughness: t, sheen: 0.6 * (1 - t), sheenColor: 0xffffff, sheenRoughness: t };
    case Finish.Glitter: {
      const mask = getFleckMap(finish, level);
      return {
        roughness: 0.4, clearcoat: 1, clearcoatRoughness: 0.08, clearcoatMap: mask,
        sheen: 1, sheenColor: 0xffffff, sheenRoughness: 0.4, sheenColorMap: mask,
      };
    }
    case Finish.Glow:
      return { roughness: 0.65, specularIntensity: 0.3, emissive: color, emissiveIntensity: t };
    case Finish.Rubber:
      return { roughness: t, specularIntensity: 0.15 };
    case Finish.Milky:
      // Approximate scattering by blurring and reducing transmitted light.
      return { roughness: 0.1 + 0.8 * t, transmission: 0.8 * (1 - t) };
    case Finish.Speckle:
      return { roughness: 0.4, map: getFleckMap(finish, level) };
    case Finish.Opalescent:
      return {
        roughness: 0.35, transmission: 0.4, iridescence: t,
        sheen: 0.5 * t, sheenColor: 0xffffff, sheenRoughness: 0.5,
      };
    case Finish.Translucent:
      return { roughness: 0.65, transmission: t };
    case Finish.Neon:
      return { roughness: 0.2, emissive: color, emissiveIntensity: 2 * t };
    default:
      throw new RangeError('Unsupported brick finish.');
  }
}

/** Build a brick. Only IDs with unspecified color use the fallback. */
export function createBrickMesh(id, fallbackColor = 0xd92323) {
  const { studsX, studsZ, height, color = fallbackColor, finish, surfaceModifier, opacity } = decodeBrickId(id);
  const geometry = createFrustumBrickGeometry(studsX, studsZ, { height });
  const material = new MeshPhysicalMaterial({
    color, emissiveIntensity: 0,
    ...finishOptions(finish, surfaceModifier, color),
    opacity: opacity / 15, transparent: opacity < 15, depthWrite: opacity === 15,
    visible: opacity !== 0,
  });
  return new Mesh(geometry, material);
}
