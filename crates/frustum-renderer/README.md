# frustum-renderer

The [world explorer and multiplayer client](../../examples/world/README.md) use this Rust crate to draw into an HTML canvas. It runs in WebAssembly and selects WebGPU or WebGL 2 through [wgpu](https://wgpu.rs/). Open **? → Renderer** in the game to check which backend is active.

Run `npm run world` at the repository root after installing the `wasm32-unknown-unknown` target. The build uses [frustum-bindgen](../frustum-bindgen) to embed the bindings in the offline HTML. When updating wasm-bindgen, keep the exact version in sync with wasm-bindgen-cli-support.

## Data flow

1. [viewer.mjs](../../examples/world/viewer.mjs) reads chunk data from the independent world Wasm module. It converts world positions to coordinates relative to the center chunk before reducing them to 32-bit floats. One stud is one world unit. Y points up.
2. The viewer registers each distinct mesh once with `mesh`. Mesh 0 is a unit cube. Each `scene` update replaces the visible instances. Each record contains eleven floats in order — mesh index, offset XYZ, scale XYZ, linear RGB and a material value. Zero selects standard plastic. The viewer passes `-1 - roughness` for pieces with a [brick ID](../../docs/brick-id.md#roughness). A positive value selects a terrain column, either filled (1) or with a separate surface plate (2).
3. [scene.rs](src/scene.rs) groups instances by mesh and location. The renderer tests each group's bounding box against the six clip planes. The light and camera use independent visibility tests. The sun depth map survives until the next scene update.
4. `explore` supplies an orthographic camera. `pick` unprojects screen coordinates into this same view and returns a chunk-relative plot. `walk` uses the collision-aware perspective camera from [frustum-camera](../frustum-camera).
5. A neutral type-42 mesh and thirteen generated poses are uploaded once. Each player contributes an 80-byte instance containing a transform, fabric colors and up to five active pose weights and offsets. The [vertex shader](src/world.wgsl) blends the poses using the vertex index to fetch matching positions and normals. Remote players also have depth-tested name labels.
6. `render` draws the scene and clears the per-frame player list. A surface timeout or reconfiguration requests a retry. Full device loss pauses input and offers a reload.

## Brick edges and finishes

When a design is registered, [bevel.rs](src/bevel.rs) finds edges where two faces meet at a sharp angle. It checks overlapping segments on compact decks with T-junctions and skips coplanar diagonals and shallow steps around curves. Each vertex stores up to four signed edge distances in eight bytes. The sign distinguishes raised rims from recessed joints. Mesh 0 uses the dimensions of each scaled box to compute its distances in the vertex shader.

The [fragment shader](src/world.wgsl) rounds the lighting normal within 0.045 studs of a rim and darkens the joint slightly. The original face normal still controls shadow bias. The shader uses GGX highlights and Fresnel reflections from a sky and ground gradient, with roughness from the same table as Brick Studio. While walking, the effect fades between 36 and 84 studs. Both camera modes filter edges by their size in pixels. These effects add no triangles or render passes.

## Checks

```sh
cargo test --locked -p frustum-renderer
cargo clippy --locked -p frustum-renderer --target wasm32-unknown-unknown --release -- -D warnings
npm run world
python3 examples/world/verify-renderer.py
```

Native tests cover edge detection on generated shapes, unchanged geometry, WGSL validation, pose data, spatial batching, camera projections and picking. The [browser checks](../../examples/world/README.md#verify-the-build) use Chromium, Playwright and Pillow to check both backends.
