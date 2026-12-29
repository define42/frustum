# Frustum

Frustum supports two brick heights on a **10 mm stud grid**. The **Full** brick has a 4:3 body height to pitch ratio. The **Quad** brick is one quarter as tall. Four fully seated Quads match one Full at both the top face and the stud tips.

![End sections of a Full brick and four fully seated Quad bricks. Both reach 13⅓ mm to the top face and about 15.53 mm to the stud tips.](docs/layer-heights.svg)

## Reference 2 × 4 bricks

| [Specification](SPEC.md) | Body height | With studs | Drawing | 3D model | Print model |
| --- | ---: | ---: | --- | --- | --- |
| [Full](SPEC.md#full-brick) | 13⅓ mm | ≈ 15.53 mm | [Full drawing](docs/brick-2x4.svg) | [GLB](models/brick-2x4-ratio-4-3.glb) | [STL](models/brick-2x4-ratio-4-3.stl) |
| [Quad](SPEC.md#quad-brick) | 3⅓ mm | ≈ 5.53 mm | [Quad drawing](docs/quad-2x4.svg) | [GLB](models/quad-2x4.glb) | [STL](models/quad-2x4.stl) |

Both bricks measure 19.80 × 39.80 mm across the base. Their square studs and pockets taper 20° from vertical. The fit and [stack alignment](SPEC.md#stack-alignment) still need physical testing.

GLB files use metres with Y up. STL files use millimetres with Z up.

## Generate a brick

Install Three.js with `npm install three`. From the repository root, use the [geometry generator](src/frustum-brick.mjs) in an ES module. Its units are millimetres with Y up.

```js
import { createFrustumBrickGeometry } from './src/frustum-brick.mjs';

const full = createFrustumBrickGeometry(2, 4);
const quad = createFrustumBrickGeometry(2, 4, { height: 'quad' });
```

Use `height: 'full'` (the default) or `height: 'quad'`. The generator also accepts the exact numeric body heights `4 * pitch / 3` and `pitch / 3`. Other heights throw a `RangeError`.

## 64-bit brick IDs

**[Complete ID format reference](docs/brick-id.md)** · [Bit diagram](docs/brick-id-layout.svg) · [Test vectors](docs/brick-id.md#test-vectors)

Each ID stores local X and Z stud counts (1–32 each), height, optional sRGB color, [finish](docs/brick-id.md#finish-codes) and a [surface modifier](docs/brick-id.md#surface-modifier). Only format `0x4` is accepted.

The modifier ranges from **0 to 15**. It controls **luminance** for Glow, **fleck density** for Glitter and **roughness** for Satin, with 15 producing a matte surface. Solid, Transparent, Chrome, Pearl, Metallic and Rubber use fixed presets. The defaults are Solid and level 0.

The [encoder and decoder](src/brick-id.mjs) use JavaScript `BigInt`. Use the hexadecimal string for JSON. The [Three.js mesh helper](src/brick-mesh.mjs) applies the selected material.

```js
import { Finish, encodeBrickId, formatBrickId, parseBrickId } from './src/brick-id.mjs';
import { createBrickMesh } from './src/brick-mesh.mjs';

const id = encodeBrickId(2, 4, 'quad', '#D92323', {
  finish: Finish.Glow,
  surfaceModifier: 12,
});
const text = formatBrickId(id); // '0x40007CD923230461'
const brick = createBrickMesh(parseBrickId(text));
```

Pass a color as a 24-bit sRGB integer such as `0xd92323` or a string such as `'#D92323'`. Use `undefined` to leave the color unspecified. The mesh helper uses red by default and accepts a fallback color as its second argument. Black (`0`) is valid. For reflective finishes, give the scene an environment map or suitable lighting.

Run `node --test` to check all 144 finish and modifier combinations, ID validation, material settings and brick heights.
