# Frustum

Frustum is a modular construction brick with flat-topped square studs and matching pockets. The **4:3 ratio** gives a 13⅓ mm body height on a 10 mm stud grid. Four fully seated 3⅓ mm plates equal one full brick in height.

**[Brick specification](SPEC.md)** · [Full brick](docs/brick-2x4.svg) · [Half plate](docs/half-plate-2x4.svg) · [Quarter plate](docs/quarter-plate-2x4.svg)

![One full brick, two half plates and four quarter plates each measure 13⅓ mm to the top deck when fully seated, or about 15.53 mm including the top studs.](docs/layer-heights.svg)

## Reference 2 × 4 brick

The brick measures 19.8 × 39.8 × 15.53 mm overall, including the 2.2 mm studs. The stud and pocket faces taper 20° from vertical. The fit is a prototype and still needs physical testing.

- [3D model (GLB)](models/brick-2x4-ratio-4-3.glb) with a red plastic finish, in metres with Y up
- [Print model (STL)](models/brick-2x4-ratio-4-3.stl) in millimetres with Z up
- [Three.js geometry generator](src/frustum-brick.mjs) in millimetres with Y up

## Generate a brick or plate

Install Three.js with `npm install three`. From the repository root, an ES module can generate all three sizes.

```js
import { createFrustumBrickGeometry } from './src/frustum-brick.mjs';

const brick = createFrustumBrickGeometry(2, 4);
const halfPlate = createFrustumBrickGeometry(2, 4, { height: 20 / 3 });
const quarterPlate = createFrustumBrickGeometry(2, 4, { height: 10 / 3 });
```

The `height` option sets the body height. The studs and pockets retain their original dimensions.
