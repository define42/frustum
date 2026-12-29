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

The [ID format](SPEC.md#64-bit-brick-id) preserves the two local stud counts (1–32 each), height and optional color. Pass a 24-bit sRGB integer such as `0xd92323` or a string such as `'#D92323'` to create a v2 ID. Omit the color to keep the original v1 ID. Black (`0`) is a valid color.

The [encoder and decoder](src/brick-id.mjs) use JavaScript `BigInt`. Use the hexadecimal string for JSON. The decoder returns a numeric `color` for v2. For v1, the example uses the reference brick's red as a display fallback.

```js
import * as THREE from 'three';
import { encodeBrickId, decodeBrickId, formatBrickId, parseBrickId } from './src/brick-id.mjs';
import { createFrustumBrickGeometry } from './src/frustum-brick.mjs';

const id = encodeBrickId(2, 4, 'quad', '#D92323');
const text = formatBrickId(id); // '0x200000D923230461'
const { studsX, studsZ, height, color } = decodeBrickId(parseBrickId(text));
const geometry = createFrustumBrickGeometry(studsX, studsZ, { height });
const material = new THREE.MeshStandardMaterial({ color: color ?? 0xd92323 });
const brick = new THREE.Mesh(geometry, material);
```

Run `node --test` to check both ID versions across all 2,048 shapes, color handling and the alignment of four fully seated Quads with one Full.
