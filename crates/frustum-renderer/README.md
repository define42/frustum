# frustum-renderer

The [world explorer and multiplayer client](../../client/README.md) use this Rust crate to draw into an HTML canvas. It runs in WebAssembly and selects WebGPU or WebGL 2 through [wgpu](https://wgpu.rs/). Open **? → Renderer** in the game to check which backend is active.

Both backends use one sample per pixel. MSAA is always off. The viewer keeps its existing canvas resolution and caps pixel density at 2×. On WebGPU, the viewer defers drawing when three frames are still in flight. Input, movement and multiplayer updates continue. The next available slot draws the latest view. A two-second stall while visible disables the limit if the browser stops reporting completions.

Run `npm run world` at the repository root after installing the `wasm32-unknown-unknown` target. The build uses [frustum-bindgen](../frustum-bindgen) to embed the bindings in the offline HTML. When updating wasm-bindgen, keep the exact version in sync with wasm-bindgen-cli-support.

### GPU measurements

The multiplayer client enables [GPU diagnostics](../../mcp/README.md#gpu-diagnostics) only during a visible reporting session. On WebGPU, the existing queue completion callback measures submission latency, which includes browser scheduling. If the device supports timestamp queries, [timing.rs](src/gpu/timing.rs) samples existing render passes at least 241 ms apart. One asynchronous readback can be pending at a time. WebGL 2 uses a full-frame timer query in [performance.mjs](../../client/performance.mjs) when available.

`takeGpuMetrics()` drains five WebGPU measurements in order. Each triple contains the count, total milliseconds and peak milliseconds for queue completion, GPU frame, shadow, opaque water background and composition. The last two have separate timings only when the renderer uses separate passes. Cached frames skip the background pass. Readbacks belong to the window in which they finish. Stopping a session isolates its outstanding callbacks from the next session.

## Headless rendering

The `headless` feature enables the server's offscreen Vulkan renderer on native targets. [Live MCP screenshots](../../mcp/README.md#render-the-live-world) share the browser's [world shader](src/world.wgsl), sun and material model. The server sends a bounded triangle list in local studs, with poses already applied. [Geometry conversion](src/headless/geometry.rs) corrects winding and reconstructs rectangular bevel distances without drawing a seam across each face.

The worker keeps the device, pipelines and 1024² shadow map between requests. Each render uses a single-sample sRGB texture, reads the padded rows back into RGB8 and passes them to the shared PNG encoder. A submitted GPU pass keeps the render slot until completion, including after a caller timeout. [Server configuration](../frustum-server/README.md#screenshot-renderers) controls adapter selection and CPU fallback.

## Data flow

1. [viewer.mjs](../../client/viewer.mjs) reads chunk data from the independent world Wasm module. Each chunk stores positions relative to its own origin. GPU offsets wrap every 16,384 studs. The shader subtracts the wrapped window origin before adding mesh vertices. One stud is one world unit. Y points up.
2. The viewer registers each distinct mesh once with `mesh`. Mesh 0 is a unit cube. The viewer stages new geometry with `sceneChunk` and commits changes with `sceneWindow`. The latter evicts chunks outside the window and refreshes the water in chunks with changed neighbours. The separate `scene` entry point accepts a single camera-relative scene. Each record contains eleven floats in order — mesh index, offset XYZ, scale XYZ, linear RGB and a [material value](#brick-edges-and-finishes). Zero selects standard plastic. Material 1 draws a distant column, 2 reserves a single Quad for a separate plate, and 3 adds shader studs to a medium-distance box. A negative mesh index requests a terrain column with the supplied plastic finish. Its magnitude is the thickness in Quad layers, including the separate top brick and excluding the extension to bedrock. Picking and water depth use the full column bounds.
3. [scene.rs](src/scene.rs) groups instances by mesh and location. For walking, each instance has a selector with the plot index, required flags and excluded flags in the low three bytes. The high byte gives the solid body height of a detailed rectangular brick or the [draw depth of a terrain support](#terrain-joints), both in Quads. Other geometry leaves this byte zero. A zero selector always draws. `sceneDetail` receives the 64 plot flags for one chunk and merges consecutive active camera ranges in the existing brick buffer. A change to a full-plot support also schedules a refresh of the shared terrain buffer. The light and camera use independent visibility tests.
4. `explore` supplies an orthographic camera. `pick` unprojects screen coordinates into this same view and returns a chunk-relative plot. `walk` uses the collision-aware perspective camera from [frustum-camera](../frustum-camera).
5. A neutral type-42 mesh and fifteen [generated poses](../frustum-world/src/avatar.rs) are uploaded once. `animated_avatar` reads each player's [`AvatarGait`](src/gait.rs) directly from Wasm. Each 92-byte instance carries the transform, hip turn, sine and cosine of the forward lean, fabric colors and up to five active pose weights and offsets. The [vertex shader](src/world.wgsl) blends matching positions and normals by vertex index. The legs follow the full hip turn, the torso and arms follow 60%, and the head follows the view. Remote players also have depth-tested name labels.
6. `render` draws the scene and clears the per-frame player list. A surface timeout or reconfiguration requests a retry. Full device loss pauses input and offers a reload.

### Camera visibility

Explorer projects the bounds of solid, water and glass batches onto the map camera axes. The batches that overlap the viewport set the depth range. The camera can move back to include tall terrain without changing orthographic zoom. Offscreen peaks do not widen the clipping range.

The renderer bounds each avatar around its belt using the maximum vertex distance across uploaded poses. The bound accounts for lean, yaw and pose blending. Bodies outside the final camera frustum skip the camera and overlay draws and the comparison for water background reuse. Name labels have independent screen-space bounds, and movement and footstep sounds continue offscreen.

The renderer tests each draw's bounding box against the six clip planes. In the local scene, the box covers only the consecutive instances selected for the current detail level. Switching levels reuses the uploaded buffer. Shadows and picking remain independent of camera visibility.

In Walk mode, local and distant opaque boxes using mesh 0 submit six triangles each. The vertex shader chooses one face per axis using the eye and the wrapped box centre. If the eye lies between two opposite faces, both point away and the rasterizer culls the chosen face. Orthographic views, glass and chunks with mirrored local boxes keep the full mesh. Terrain supports use separate side masks.

After culling, consecutive visible solids with the same mesh and chunk buffer share a draw. Rejected ranges leave gaps. The shadow pass merges ranges independently using the light's view. WebGPU binds an instance buffer once for a run of draws and changes the first instance index. WebGL 2 shifts the buffer offset and starts each draw at instance zero.

The [visibility cache](src/scene/visibility.rs) retains the camera's solid, terrain, water, glass, distant brick and landscape ranges across changes to lighting, waves and avatar poses. Moving the camera, changing the local scene or detail flags, or shifting the local origin refreshes the lists. Page uploads, evictions and landscape changes refresh only the distant selection, including which chunks replace the coarse landscape.

In Walk mode, [occlusion tests](src/scene/occlusion.rs) first check up to eight opaque faces within 48 studs. The renderer ranks faces by their shorter apparent dimension, accounting for distance, foreshortening and camera direction. A single face covering the entire box can hide local scenery, glass, water, distant bricks or landscape.

For local opaque draws, water, distant bricks and landscape, the renderer also builds a [hierarchical depth buffer](src/scene/occlusion/grid.rs) on the CPU. It projects opaque blockers within 96 studs into a 256 × 144 grid using the current camera. Each tile must lie entirely inside the projection of one solid. The tile records the nearest guaranteed blocker depth, measured conservatively across the solid's visible faces.

Each 4 × 4 block of tiles stores its nearest and farthest depths in a 64 × 36 grid. Uncovered tiles count as infinitely far away. The renderer checks whole blocks first and inspects individual tiles along mixed edges. It skips a draw only when every tile touched by its projected bounds is blocked in front of its nearest corner. Partial coverage can trigger finer checks of distant groups. Both WebGL 2 and WebGPU reuse this depth buffer with the camera visibility cache, without a GPU readback.

Both tests use solid boxes and opaque rectangular brick bodies at the active detail level. Only complete touching faces with matching selectors can join. Glass, studs and arbitrary mesh bounds cannot close an opening. The grid rejects solids crossing the near plane and insets their edges, so a narrow opening can still reveal scenery.

Neighbouring terrain supports share a mesh that omits their internal faces. Sparse terrain uses one bounds record per solid interval. Material 9 marks opaque rock for occlusion and picking. Material 8 retains picking bounds for clear terrain. Neither adds triangles. When the eye or near plane touches an active support, the renderer temporarily skips these supports as blockers across the walking window and bypasses the ground test for water. Other solid walls still block scenery. Moving clear of the support restores both tests without rebuilding the terrain.

Each [distant chunk](src/page.rs) still replaces its coarse landscape even if all its geometry is hidden. When a chunk crosses a view boundary or has partial wall coverage, the renderer checks its mesh, glass and packed face ranges. Ranges that are still partly visible get a finer check in **32 × 32 × 16 stud groups** (X × Z × height).

The renderer indexes each item by its centre at upload time. A group's bounds include the full extent of every member, including doors and long faces that cross a boundary. Groups can span multiple runs in the original buffer order. The camera and inspection overlays share the resulting draws. To limit draw calls, compatible opaque runs can span small hidden gaps of up to 48 quads, 16 boxes or four other mesh instances. Glass keeps its original order and skips every hidden gap.

### Inspecting triangles

The browser exposes four views through **? → Overlays**. **T** (`setMeshView`) traces triangles that pass the normal camera depth test. **X** (`setXray`) traces only portions farther away than the nearest opaque surface. Amber marks hidden solids and cyan marks hidden glass and water. Glass and water normally read depth without writing it, so they do not hide other triangles from X-ray. T and X can run together.

**F** (`setWireframe`) and **O** (`setOverdraw`) each replace the other overlays. Both ignore camera depth. Full wireframe disables back-face culling and draws mint front edges and lilac back edges. It restores all six faces on local and distant opaque boxes, so its diagnostic triangle count can exceed the camera count. Overdraw retains normal face culling and increments an 8-bit counter per pixel with additive blending. A fullscreen pass maps the counts to seven colour bands. Coincident surfaces each contribute, as do faces beneath water. The renderer releases the counter texture when overdraw is disabled or the canvas changes size.

The [overlay shader](src/mesh_view.wgsl) derives triangle edges from vertex indices and screen-space derivatives. It uses the same camera transforms, active detail levels, instance buffers and CPU culling as the regular scene. The overlays include characters and the distant landscape. They exclude shadow maps, sky, fullscreen effects and labels. A procedural stud or an embossed joint can appear in the shaded image without adding any triangles.

The renderer creates each overlay's pipelines on first use. Each replays the camera geometry, including the geometry represented by a cached water background. The overlay never writes to the depth buffer or the cached image. Overlap can include fragments the GPU rejects before shading. Turn off the geometry overlays to measure normal performance.

**Triangle counts** can run independently. For the last successful frame, `triangles` equals `cameraTriangles` (including sky, copies and labels) plus `shadowTriangles` and `diagnosticTriangles` (including the heatmap colour pass). The separate `cachedTriangles` counter reports opaque geometry reused from the water background. A shadow cache hit contributes zero shadow triangles. Counts measure submitted primitives, including triangles later clipped or culled on the GPU.

### Walking and sprinting

Local and remote players share eight stride poses. Each supporting boot stays level and moves backward at ground speed while the other boot lifts and passes it. The shins connect the ankles to the shifting hips. Blending these poses toward neutral shortens the step from 2.5 studs at full sprint to 2 studs walking and 1.6 studs backing up. The gait follows measured travel, so a wall slide changes the direction of the step. The `footfall` flag marks the update that crosses a sole contact for sound playback.

As speed rises from 8.5 to 14 studs per second, the arms swing farther and the upper body leans forward by up to 10°. The shader applies the lean around the belt, keeping both boots on their original paths. Sprinting uses the same pose texture and draw call as walking.

### Preparing a walking window

`stageChunk` stores a predicted chunk outside the active 5 × 5 window. Dry chunks can upload immediately. Shoreline foam and depth depend on neighbouring columns, so `prepareWindow(cx, cz)` uses the proposed window to prepare one affected wet chunk per call. Call it until it returns true. The active scene keeps its buffers, picking data and cached shadow map throughout preparation.

At the crossing, the viewer calls `useChunk` with the actual camera's plot flags for each incoming chunk, then commits the set with `sceneWindow`. The renderer finishes missing work synchronously and retains outgoing chunks within one ring for quick reversals. A change of direction replaces the predicted shoreline. `clearStaged` discards predictions and retained chunks after edits or when leaving Walk mode.

## Daylight and shadows

The [client clock](../../client/lighting.mjs) supplies `setSolarTick` with one of 9,600 ticks in a repeating 20-minute day. Tick 0 is sunrise. [Rust](src/lighting.rs) computes the sun and moon directions, a blend between day, twilight and night, and the light projection. [WGSL](src/world.wgsl) uses those values for the sky, fog, surfaces and water. Disabling sun shadows with `setShadows` skips the depth pass.

Walking chunks keep a fixed set of shadow casters. Ordinary bricks share the camera buffer. Full-plot terrain supports use a separate buffer for the coarse shadow geometry. Clearing all plot flags selects solid terrain columns, brick bodies and simplified shapes. Individual studs stay visible up close but do not cast separate shadows in this map. Changing camera detail leaves the cached depth intact. The next light update uses the same casters. Explorer and single-scene uploads use their existing opaque geometry.

The shadow pass reuses the [terrain face masks](src/scene/terrain.rs) for ordinary boxes and terrain supports. The orthographic light sees the same sides of every box, so the renderer can omit faces pointing away from it before submission. It keeps both sides at grazing angles. Chunks containing mirrored boxes retain the full box mesh. Camera occlusion never removes a shadow caster.

For designs of up to 32 triangles, [the shadow packer](src/scene/shadow.rs) appends at most one reordered copy to the vertex buffer at upload. It records a single draw range for each of 16 intervals along the shared sun and moon arc. A triangle can be omitted only if its winding faces away from the light at both ends of the interval. The light projection still uses the exact tick. Grazing faces stay in the draw. Near sunrise or sunset and in chunks containing scaled designs, these designs keep their full geometry.

The renderer refreshes depth when the active light changes, a scene or window is committed, or the walking eye moves more than 32 studs from the cached centre. The centre snaps to the same eight-stud grid across chunk origins. This keeps nearby shadows in range even with the offline sun frozen at noon.

`shadowTriangles` counts triangles in the last successful frame's sun depth pass. The read-only `shadowCpuMs` getter reports elapsed CPU time in milliseconds for encoding that pass, including culling and closing the pass. It excludes the frame's shared queue submission and GPU execution. The renderer reads `performance.now()` twice per refresh. Cached, disabled and unsuccessful render attempts report zero milliseconds. A short refresh can also round to zero at the browser's timer resolution.

[Cloud generation](src/clouds.rs) runs once per renderer. A 512 × 512 RGBA8 texture (1 MiB) stores coverage, edge brightness and two normal components. Both camera rays and rays toward the light intersect the same horizontal layer 240 studs above sea level. The texture repeats every 1,024 studs, an exact divisor of the wrapped world origin. Cloud shadows fade at low light angles and in distant haze. Disabling cloud shadows leaves the sky and its water reflections intact.

To compare synchronized frame times on a fixed test scene, run `python3 tools/benchmarks/benchmark-sky.py` after `npm run world`. Use `--baseline path/to/previous.html` to include an earlier build. The benchmark simulates an 8 Hz sun at 32 FPS and counts shadow passes. It uses Chromium SwiftShader and includes synchronization costs. Measure real device performance separately.

## Terrain joints

When preparing a walking chunk, [the world generator](../frustum-world/src/plates.rs) checks each plot and its four neighbours, including plots across chunk boundaries. It uses the riverbed or the lowest shoreline cell wherever water covers the ground. A dry terrace also accounts for its shared foundation. The support extends two studs below the lowest of those five levels, down to bedrock at most. Dry cliffs with drops over two studs, special finishes and unknown neighbours keep full depth.

The [client](../../client/chunks.mjs) converts this common bottom to a draw depth for each coarse shoreline rectangle and the detailed foundation skirt. The renderer saves the full columns for picking and water depth before shortening the boxes used for drawing, shadows and occlusion. Water surfaces, waterfalls and physical shore bricks keep their original dimensions.

[Terrain batching](src/scene/terrain.rs) compares the selected opaque 8 × 8 supports across the active walking window. A side can be omitted only if the adjoining box covers its entire height, from the clipped base to the underside of any separate cap. Matching boxes lose both shared faces. If only one side is fully covered, the taller box keeps its side. Partial shore rectangles, special finishes and neighbours outside the window cannot hide a face.

The renderer groups supports by the four sides it can omit. Within each group it traverses chunk rows in alternating directions so neighbouring chunks can share a draw across row boundaries. Sixteen shared cube variants preserve the original top, bottom and edge shading. Each group retains per-chunk bounds, so adjacent visible ranges can share a draw. A window commit or a change to the selected supports rebuilds the camera buffer once before the next draw, at most 1,600 instances (64,000 bytes) for a 5 × 5 window. Camera turns and unrelated detail changes reuse it. X-ray and overdraw use the same geometry. The shadow buffer uses coarse supports and only needs rebuilding after a window change or edit.

`Scene::build` draws a merged support up to the underside of the top brick. It reserves a Full brick when the stack height divides evenly by four Quad layers and a Quad otherwise. The [shader](src/world.wgsl) measures up from the base in groups of four layers, then one layer at a time for any remaining Quads at the top. The extension to bedrock has no extra joints. The shader measures the pixel footprint before repeating these distances, so each joint uses the same rounded edges, highlights and distance fade as individual bricks.

At close range, shore plots draw the [physical layer placements](../frustum-world/README.md#detailed-shores) once per owning plot. A brick can extend beneath a step and span several plots. A mesh-0 input record with material 8 adds the original level rectangle to the picking and water depth calculations. The scene builder discards the record before drawing. Walking uses the same bounds from the stored column variant at every level. The viewer switches an entire chunk to the simpler column view together so that both ends of a spanning piece change detail in the same frame.

## Water

The browser draws water after the opaque scene, avatars and sky. A mesh-0 instance with material 4 (ocean), 5 (lake) or 6 (river) draws a two-sided transparent quad at the top of its box. Set the box bottom at the bed and its height to the water depth in studs. The bed and its features are ordinary opaque geometry. At sea level the whole water column remains pickable. A raised spring uses the same surface, with a material-7 waterfall running down the middle of its box along the wider horizontal axis. These decorative sheets leave picking to the underlying plot.

The renderer batches water separately so it never casts opaque shadows or writes depth. [Shore sampling](src/scene/shore.rs) averages the loaded water columns around each 8 × 8 plot corner by area. Dry land contributes zero depth. Unloaded plots are ignored. Each sea-level sheet carries four six-bit depths in its unused Y offset. Bilinear interpolation across these corners smooths the color while leaving the actual brick steps visible. A partly dry edge divides a large sheet into 2 × 2 sections. The four bits above the material's low three bits mark dry neighbors in −X, +X, −Z, +Z order, restricting foam to the bank.

After sampling the corners, the renderer merges adjacent sea-level sheets within each culling batch. They must have matching paint, water type, depth interpolation and foam edges. A bank edge cannot cross a join. Picking and physics keep the original columns. Waterfalls and raised springs remain separate.

For an above-water walking camera, a second check can hide water behind a bank made of multiple plots. It caches the solid height above sea level for each full 8 × 8 plot in the local window. Only active opaque boxes contribute. For dry supports whose buried sides are clipped, the grid retains their physical fill up to the drawn top. Individual face tests still use the shortened boxes. The renderer skips a batch only if an entire cross section of the rays to its bounds fits inside the bank beyond the near clip plane. Gaps, detailed shores and high waterfalls can therefore keep animation active even when no water pixels happen to be visible.

After culling, the renderer combines adjacent visible ranges in each chunk's existing instance buffer into one draw. It preserves the original order and skips gaps. The [visibility list](src/scene/visibility.rs) survives changes to the light and water phase. Camera, local geometry, detail and window changes invalidate it.

Walk mode captures the opaque scene in a texture for nearby and underwater views. Alpha stores the exact height of level beds down to 54 Quads below the surface and logarithmic camera distance elsewhere. The water shader checks up to six points along a reflected ray and refines possible hits. Misses fall back to the sky. Wave slopes displace the background sample in screen space. The shader checks the displaced ray against the water plane to exclude foreground objects. The distortion fades from 48 to 56 studs of travel through water. The unshifted background and depth tint remain visible beyond that range. Explore and canvas formats without a compatible alpha channel use sky reflections and transparent tinting.

When only the waves change, the renderer reuses the captured colour, depth and distant visibility lists. Camera, light, shadow, visible avatar, scene, page and target changes invalidate the capture. The composition pass explicitly loads and preserves opaque depth for water, glass and labels. This avoids losing foreground occlusion on WebKit versions affected by [bug 315092](https://bugs.webkit.org/show_bug.cgi?id=315092). Moving light patterns on the bed are applied during composition, including when a submerged camera faces away from the surface.

The fade to distant opaque water uses horizontal distance, so raising the camera preserves nearby depth gradients. When all visible sheets are at sea level and at least 116 studs away, a walking camera at least 0.2 studs above water skips the scene capture and fullscreen copy. Each wave frequency stops once its contribution fades to zero. Beyond the detailed window, the [walking horizon](#walking-horizon) uses plot-scale geometry.

A submerged walking camera looking at sea-level sheets alone uses a smaller shader without shadow or cloud textures. It keeps the same waves, internal reflection, refraction and haze. If a raised pool or waterfall is also visible, the general shader handles both sides of the water and skips sunlight and foam on the underside.

Call `waterTime(seconds)` before rendering, or pass zero to freeze motion. `waterVisible` reports whether water animation may change the last view. Culled or distant static sheets do not trigger idle redraws. Wave coordinates repeat every 256 studs and time wraps every 128 seconds so scrolling across chunk boundaries preserves the animation.

The viewer calls `waterVolume(mode, top, bottom)` using the camera's terrain column and shore cell. Mode 0 keeps seabed light moving when the camera is inside a natural water column or within 0.2 studs above it, even when the surface is clipped. Mode 1 keeps underground air and dry basins clear. Mode 2 uses the bounds of an independent pool in sea-relative studs. Dry faces below sea level carry finish bit 19 and use the sky alpha code in the capture so that a nearby water surface cannot add moving underwater light to the rock.

## Walking horizon

`landscape(bytes)` uploads a [packed triangle list](../frustum-world/README.md#distant-landscape) in one buffer. `landscapeOffset(dx, dz)` moves the previous mesh by whole chunks between uploads. The offset is the landscape center minus the current local center. A new upload resets it to zero.

`meshedBrickPage(cx, cz, records, designs, faces)` caches a 4 × 4 group of chunks in a single GPU buffer. Use a chunk origin divisible by four on each axis. Each [merged face](../frustum-world/README.md#brick-pages) occupies 16 bytes. The vertex shader expands it into two triangles. The remaining shapes keep their own mesh instances. Either stream may be empty. `brickPage(cx, cz, records, designs)` uploads only instances, and calling it with no records evicts the entire page.

`brickCenter(cx, cz)` updates the local origin without uploading the pages again. When a chunk's nearest horizontal point is within 384 studs of the camera, the renderer checks its combined face and instance bounds for [camera visibility](#camera-visibility). Partially visible chunks can skip individual draw ranges. Adjacent visible face ranges share one draw, as do adjacent instance ranges with the same mesh and buffer.

The detailed 5 × 5 window takes precedence over streamed bricks. Both hide corresponding landscape tiles so the terrain can fill in for missing pages. The two distant passes skip shadow maps, picking and stud shading. All three layers share height-dependent haze that fades into the sky near the 4,096-stud horizon. Uploading an empty landscape clears it and restores short fog. Orthographic views skip both distant passes.

## Brick edges and finishes

When a design is registered, [bevel.rs](src/bevel.rs) finds edges where two faces meet at a sharp angle. It checks overlapping segments on compact decks with T-junctions and skips coplanar diagonals and shallow steps around curves. Each vertex stores up to four signed edge distances in eight bytes. The sign distinguishes raised rims from recessed joints. Mesh 0 uses the dimensions of each scaled box to compute its distances in the vertex shader.

The [fragment shader](src/world.wgsl) rounds the lighting normal within 0.045 studs of a rim and darkens the joint slightly. The original face normal still controls shadow bias. Both camera modes filter edges by their size in pixels. These effects add no triangles or render passes.

The shader uses a GGX distribution with height-correlated Smith visibility for sunlight. A smoother finish concentrates the highlight. Schlick Fresnel controls how much light reflects from the sun and the sky and ground gradient. While walking, bevels and direct highlights fade between 36 and 84 studs. The broader sky reflection continues into the distance.

The [world build](../../client/build.mjs) makes a lookup table using the brick ID's [roughness](../../docs/brick-id.md#roughness) and [refractive index](../../docs/brick-id.md#refractive-index) (IOR). At normal incidence the reflected fraction is `F0 = ((IOR - 1) / (IOR + 1))²`. Standard plastic has IOR 1.50 and reflects 4%. IOR 1.00 disables dielectric reflections.

For ordinary opaque plastic with standard IOR, the instance material is `-1 - roughness`. Other IORs use `-3 - round(100 × roughness) - F0`. All roughness entries are exact multiples of 0.01, so the vertex shader can recover the roughness from the whole number and F0 from the fraction after removing the sign and offset. Different finishes share one mesh.

### Metal, emission and transparency

The [chunk packer](../../client/chunks.mjs) and [Rust ID module](../../rust/id.rs) pack special finishes into the same float using `-128 - bits`. Bits 0–3 carry roughness, 4–6 IOR, 7 metalness, 8–10 emission, 11–13 transmission and 14–16 opacity. The renderer reserves bit 17 for shader studs and bit 18 for wrapped coordinates on transparent pages.

Metal reflects the environment through the brick's color. Emission adds the linear paint color scaled by twice the emission code divided by seven. Emissive pieces stay bright at night.

The browser also gives up to eight nearby road fixtures a warm downlight. The viewer finds the lenses (tiles with emission 6) in rendered paving and sends their chunk-relative positions to the shader. Street and bridge lamps fade in at dusk. Tunnel lamps remain on through the day. Their diffuse light falls off within 24 studs and casts no additional shadows. Headless views retain the lenses' emission alone.

Opacity zero skips the piece. Lower opacity or positive transmission sends any shape to the blended pass after water. It tests depth without writing it, leaves studs underneath visible and stays out of the shadow map. Transmission reveals the existing scene with more tint on rough or grazing surfaces. This approximation keeps straight sight lines through windows and requires no refraction texture.

The browser draws a vertical stack of matching rectangular bricks or tiles at transmission 7 as one box to avoid tinting internal faces. The detailed chunk window sorts different tints back to front by instance center. Transparent doors and figures are sorted individually even when the body colors match because individual details can have different colors. For matching window boxes the renderer trims hidden or off-screen panes from both ends of each batch and sorts the surviving draws by batch center. The depth test handles gaps inside the batch and partial cover, such as a trunk in front of a window.

Equal depths use signed chunk coordinates and then the instance buffer offset to break ties. The visible ranges and sort order are cached until the camera or local geometry changes. Distant pages omit clear, non-emissive, nonmetallic window boxes and draw other transparent pieces in mesh batches in signed page order. Both local and distant uploads group transparent designs by first appearance so worker completion order cannot change their order.

Live GPU screenshots use the same shader and sort transparent triangles by their centers. The CPU fallback approximates reflections per face and blends only the nearest transparent layer.

### Placed minifigures

Shape 42 uses a fixed 2 × 1 Full mounting grid. The [world mesh reader](../frustum-world/src/wasm.rs) appends a color to each triangle in `read_figure_lod`. The renderer stores fixed linear RGB values in the existing rim slots and uses the instance paint for the shirt and sleeves. Figures with matching direction, posture, hairstyle and shade can share a mesh across shirt colors and finishes.

## Checks

```sh
cargo test --locked -p frustum-renderer
cargo clippy --locked -p frustum-renderer --target wasm32-unknown-unknown --release -- -D warnings
npm run world
python3 tools/verification/verify-renderer.py
```

Native tests cover edge detection on generated shapes, unchanged geometry, WGSL validation, pose data, spatial batching, camera projections and picking. The [browser checks](../../client/README.md#verify-the-build) use Chromium, Playwright and Pillow to check both backends.
