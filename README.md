# Frustum

Frustum has eleven resizable shapes, a hinged **[Door](SPEC.md#door)** and an articulated **[Minifigure](#minifigures)** on a **10 mm grid**. The rectangular **Brick**, **[Slope](SPEC.md#slope)**, **[Inner Corner](SPEC.md#inner-corner)**, **[Tile](SPEC.md#tile)**, **[Convex Corner](SPEC.md#convex-corner)**, **[Inverted Slope](SPEC.md#inverted-slope)**, **[Convex Inverted Slope](SPEC.md#convex-inverted-slope)**, **[Inverted Inner Corner](SPEC.md#inverted-inner-corner)**, **[Ridge Tile](SPEC.md#ridge-tile)**, **[Round Brick](SPEC.md#round-brick)** and **[Arch Brick](SPEC.md#arch-brick)** support footprints from 1 × 1 through 32 × 32. The **Full** body height is 4/3 of the grid spacing. The **Quad** is one quarter as tall. Four fully seated Quad Bricks match one Full Brick at both the top face and the stud tips.

## Rust library

The [`frustum-brick` crate](rust/README.md) generates all thirteen shapes in pure Rust with no external dependencies. It supports the same dimensions, directions and [64-bit IDs](docs/brick-id.md) as Brick Studio. You can use it without installing Node.js.

From a Rust project alongside this checkout, run `cargo add frustum-brick --path ../frustum`. The library returns positions, normals and UVs in triangle order.

```rust
use frustum_brick::Brick;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let brick = Brick::new(2, 4);
    let mesh = brick.mesh()?;
    assert_eq!(mesh.triangle_count(), 220);
    assert_eq!(brick.print_mesh()?.triangle_count(), 268);
    Ok(())
}
```

For distant objects, [`brick.mesh_lod(Lod::Medium)` and `brick.mesh_lod(Lod::Low)`](rust/README.md#levels-of-detail) generate simpler versions of all thirteen shapes from the same brick ID. A 2 × 4 brick drops to 12 triangles. Slopes keep their inclines and arches keep their openings. [Compare triangle counts for twelve shapes.](docs/brick-lod.png)

In this repository, run `cargo test` to check the library or `cargo run --example export -- target/slope.stl` to write a printable 4 × 3 Slope. After `npm ci`, run `cargo test --test studio -- --ignored` to compare Rust vertex buffers with the JavaScript generator.

### Generate a maple tree

<img src="docs/maple-demo.jpg" alt="The default summer maple with eight clusters of green leaves above a studded base" width="360">

The [Rust tree demo](examples/tree/main.rs) reads the [maple blueprint](rust/model/presets/maple.json). Its 160 individual bricks form the ground, trunk and branches. Eight `crown` entries generate the clusters of leaves. The example uses Serde to read JSON. The Rust library still has no external dependencies.

```sh
cargo run --example tree
```

Open `target/tree.html` in a WebGL 2 browser. Drag to orbit, scroll or pinch to zoom, and move the layer slider to see how the tree fits together. The viewer works offline. The default summer maple has 415 bricks across 50 layers.

The demo also writes `target/tree.glb` in metres with Y up. Each brick has its own node with a Studio ID in `extras.brickId`. Repeated parts share geometry.

To edit a model without changing Rust, start with the [four instructions for a sapling](rust/model/presets/sapling.json) or the full maple. Pass a JSON file with `--input` and add `--parts` for a reusable list of brick IDs and positions.

```sh
cargo run --example tree -- --input rust/model/presets/maple.json --parts
cargo run --example tree -- --input target/tree.parts.json --out target/rebuilt.glb
```

See the [blueprint format](examples/tree/README.md) for coordinates, colours, supported shapes and the difference between editable groups and resolved parts.

Change the seed to vary the foliage or choose a palette with `--season summer`, `--season autumn` or `--season spring`. The output path names the GLB and its matching HTML file. For example, this writes `target/autumn.glb` and `target/autumn.html` while keeping the summer tree.

```sh
cargo run --example tree -- --season autumn --seed 7 --out target/autumn.glb
```

To view the tree on the Brick Studio server, run `cargo run --example tree -- --out web/tree.glb` and open [the tree viewer](http://127.0.0.1:4173/web/tree.html) after starting the server below.

Run `cargo test --example tree` to check the exported geometry, colours, reproducibility and stud connections across several seeds.

### Build a pavilion from a recipe

<img src="docs/pavilion-demo.png" alt="A waving minifigure on the steps of a garden pavilion with four towers and a turquoise onion dome" width="360">

Frustum's [Rust architecture module](rust/README.md#procedural-architecture) generates walls, stairs, arches, towers and domes. The [garden pavilion](examples/architecture/README.md) combines all five in [one JSON recipe](examples/architecture/pavilion.json). Each component becomes a named group of editable bricks. Change one cupola's parameters to update all four corners on the next build.

```sh
cargo build --release --locked --manifest-path mcp/Cargo.toml
node examples/architecture/pavilion.mjs
```

The example uses Node.js 22 or newer to call the MCP server over stdio. It adds a visitor, checks the route through both arches and writes an offline 3D viewer, GLB and editable JSON to `target/pavilion/`.

### Walk through Minas Tirith

[The Minas Tirith generator](tools/buildings/minas-tirith/README.md) builds a city of 85,427 pieces through the MCP server. Replay the 21 construction stages, walk all seven ring walls and enter 136 houses with a minifigure. The Python client generates two offline viewers, an editable blueprint and a GLB. Its optional route tests check the figure's feet and clearance throughout the city.

## Generate regions from JSON

<img src="docs/content-region.png" alt="A region of snowy pines, green forest and desert with stone gates" width="520">

The [`frustum-content` workspace crate](crates/frustum-content/README.md) loads reusable templates and biome rules with inline hexadecimal Brick IDs. Use [building templates](crates/frustum-content/README.md#building-templates) to combine hand-built structures and procedurally generated houses, shops and towers in a biome. Edit the [game library](content/) in JSON, preview changes through [MCP](mcp/README.md#manage-a-content-library) and compile a binary pack for a game or WebAssembly client. The geometry crate stays dependency-free.

The illustration shows a custom library with snowy pines and stone gates. See the [template fixtures](tests/fixtures/content/templates/) for their definitions.

Run these commands from the repository root to generate a 12 × 12 region with the default game library. Open `target/region.html` to orbit the model and inspect its layers. The compiler requires a fresh output filename.

```sh
cargo run -p frustum-content -- compile content target/region.frcp
cargo run -p frustum-content --example region -- target/region.frcp 102 > target/region.json
cargo run --example tree -- --input target/region.json --out target/region.glb
```

## Explore a procedural world

<img src="docs/world-explorer.png" alt="Generated oak, maple and fir trees beside a river, a two-storey house and snowy hills" width="600">

The world explorer and multiplayer server use [`content/`](content/) as their default game library. Edit [`content/biomes/grassland.json`](content/biomes/grassland.json) to change Grassland’s roughness, terrain smoothing or building weights. Browse the [biomes](content/biomes/) and [templates](content/templates/) for other terrain and building options.

Find [generation defaults](content/world/generation.json), [tours](content/world/tours.json) and bundled saves in [`content/world/`](content/world/). The [world tour guide](docs/world-tours.md) covers the bundled routes and optional test packs. [Alpine](content/biomes/alpine.json) selects [Minas Tirith](content/templates/minas-tirith.json) through the same `buildings` list used for houses and shops.

New worlds include [generated roads](crates/frustum-world/README.md#generated-roads) built from Quad tiles. On seed 201, visit plot `[12,10]` to walk from a house to the main road. Each [land biome](crates/frustum-content/README.md#roads-between-buildings) controls its road finish, routing cost and building connections.

The [`frustum-world` crate](crates/frustum-world/README.md) generates 64 × 64 stud chunks of hills, mountains, rivers, lakes and ocean. The [world explorer](client/README.md) runs the generator and [wgpu renderer](crates/frustum-renderer) in WebAssembly. Both the offline and multiplayer clients use WebGPU where available and fall back to WebGL 2 through wgpu. Pan across the landscape, zoom in to see individual bricks and use the minimap to switch to an overhead view.

```sh
rustup target add wasm32-unknown-unknown
npm run world
```

Open `target/world/index.html` offline, or run `npm ci` and `npm start` and visit [World explorer](http://127.0.0.1:4173/web/world.html). The [world tools in MCP](mcp/README.md#explore-a-world) let you locate plots, edit terrain and place structures. Import saved edits into the explorer with **? → Open saved world**.

## Play Harbor Row

<img src="docs/harbor-row.png" alt="The market square facing a two-storey brick house, shop and lookout tower" width="600">

After building the world explorer, open [Harbor Row](http://127.0.0.1:4173/web/world.html#village) or choose **? → Play Harbor Row** offline. Walk through the open front door with **W**. Once inside, move left with **A** to the staircase along the wall. Climb with **W** and move right with **D** at the landing to reach the middle window. Press **V** to look across the harbor. Use **E** near entrances to open or close them.

The [village save](content/world/harbor.json) uses [frustum-architecture](crates/frustum-architecture/README.md) to generate nine buildings, each spanning multiple plots. [frustum-camera](crates/frustum-camera/README.md) provides first-person and collision-aware chase views. **V** cycles through those views and the aerial explorer. Use the [MCP world tools](mcp/README.md#explore-a-world) to place buildings, pave streets and check walking routes.

## Play together

<img src="docs/grassland-multiplayer.png" alt="Two players on open grassland in a new multiplayer world" width="600">

Use [Docker](crates/frustum-server/README.md#run-with-docker) or run `npm ci` and `npm run multiplayer` after the [world explorer setup](#explore-a-procedural-world). Open [the game](http://127.0.0.1:8080/) in two tabs. The default multiplayer world and offline explorer both open on seed **201**, beside a lake where grassland meets forest. Existing worlds retain their original terrain. You can also [load Harbor Row or choose another seed](crates/frustum-server/README.md#select-a-world).

The [Rust multiplayer server](crates/frustum-server/README.md) runs physics, streams nearby changes and saves player checkpoints and world edits to SQLite. The generator discovers [biomes from JSON](crates/frustum-content/README.md#world-biome-settings) and creates terrain as you explore. The [live MCP tools](mcp/README.md#edit-a-live-multiplayer-world) can inspect and edit the world while players are connected.

To see the game through MCP, use [`render_live_region` or `render_player_view`](mcp/README.md#render-the-live-world). They return an isometric overview or a player's eye-level PNG along with the exact world revision and tick captured.

## Walk as a minifigure

<img src="docs/world-walk.png" alt="A Frustum minifigure at the riverside trailhead" width="600">

Choose **Walk** in the explorer or try **? → Walk the riverside trail**. Use **WASD** or the arrow keys to move, **Shift** to sprint and **Space** to jump. Press **R** to return to the start or **M** to switch modes. Touchscreens have a joystick and a jump button. Move sideways to strafe or backward to backpedal. Drag the scene to look around or double-click to capture the mouse. Press **Esc** to release it.

A centered player fits through a two-stud gap and walks up dry ledges up to two studs high. On building stairs, the camera and player follow a continuous incline. Listen for the change from foot taps to splashes as you enter shallow water. Turn them off under **? → Sound**.

Choose **? → Swim the reef** or open [the reef](http://127.0.0.1:4173/web/world.html#swim). Walk forward from the beach, through the shallows and out into deep water. Hold **Shift** or the **↓** button to dive. Hold **Space** or the **↑** button to rise. Release both to float back up. Press **V** for a first-person view.

The [`frustum-physics` crate](crates/frustum-physics/README.md) runs the same fixed-step character controller in Rust, the browser and MCP. With an active MCP world, use `spawn_player`, `step_player` and `get_player` to test a route.

## Edit models through MCP

The [Frustum MCP server](mcp/README.md) lets a connected assistant create, inspect and edit individual bricks. Use [procedural generators](mcp/README.md#generate-architecture) to build a single structure or an entire assembly in one undoable operation. The server returns PNGs directly to the client and updates a read-only browser preview as edits arrive. Pick a brick from a PNG, find free studs, mirror a named group or reuse it as a JSON prefab. Inspect sections, preview changes, check support and review proposed brick merges before exporting JSON, GLB or STL.

Build it with `cargo build --release --locked --manifest-path mcp/Cargo.toml`. Follow the [client setup and tool examples](mcp/README.md#connect-a-client) to start with an empty model, a saved blueprint or the built-in maple. To use the full tool catalog over HTTPS, set [`FRUSTUM_MCP_TOKEN` on the multiplayer server](crates/frustum-server/README.md#live-mcp-editing) and connect to `/mcp`. Enable [ChatGPT OAuth](crates/frustum-server/README.md#chatgpt-oauth) for renewable credentials that survive redeployments.

## Run Brick Studio

The [multiplayer server](crates/frustum-server/README.md) serves Brick Studio at [`/studio`](http://127.0.0.1:8080/studio). Open a specific design by passing its brick ID, for example [a 2 × 2 tree trunk brick](http://127.0.0.1:8080/studio?id=0x17300001D40CA021). Studio runs entirely in your browser and leaves the shared world unchanged.

To run just Studio during development, use Node.js 22 or newer and a browser with WebGL 2. Run these commands in the directory containing `server.mjs`.

```sh
npm ci
npm start
```

Open [Brick Studio](http://127.0.0.1:4173/). The server listens only on this computer. Set `PORT` to change the port. Press Ctrl+C to stop it. For an offline copy, run `npm run studio` and open `target/world/studio.html`. It includes Three.js, the Inter typeface and all other assets.

Drag to orbit the camera, scroll or pinch to zoom, and right-drag or use two fingers to pan. The camera menu includes an underside view. Press **F** to frame the model, **G** to toggle the grid and **R** to toggle rotation. The lighting menu adjusts exposure, light direction and the backdrop.

The triangle count beside the dimensions updates as you edit the mesh and matches the GLB export. STL exports can have more triangles because they use fully matched edges for printing. Click the count, use the triangle button beside the grid, or press **T** to toggle triangle edges on the shaded brick. Choose **Top** to inspect the studs or **Underside** to see the pockets. PNG snapshots include the overlay when it’s on. Toggling the overlay leaves GLB, STL and settings files unchanged. Placeholder shapes have no count or overlay.

Choose a shape, set the width and length in grid cells, then choose Full or Quad. Studio remembers separate settings for resizable shapes and the fixed-size Door and Minifigure. Use an example button to load the complete design.

| Type | Shape | Example button | Height | Finish | ID |
| ---: | --- | --- | --- | --- | --- |
| 0 | Brick | **2 × 4 Brick** | Full | Gold | `0x17301003FD407061` |
| 1 | Slope | **4 × 3 Slope** | Full | Red plastic | `0x1730000762498043` |
| 2 | Inner Corner | **2 × 2 Corner** | Full | Blue plastic | `0x17300008056F8021` |
| 3 | Tile | **2 × 4 Tile** | Quad | Grey plastic | `0x1730000E8A6A8461` |
| 4 | Convex Corner | **2 × 2 Convex** | Full | Dark grey plastic | `0x17300011861A8021` |
| 5 | Inverted Slope | **2 × 2 Inverted** | Full | Red plastic | `0x1730001762498021` |
| 6 | Convex Inverted Slope | **2 × 2 Convex Inverted** | Full | White plastic | `0x1730001BFFFF8021` |
| 7 | Inverted Inner Corner | **2 × 2 Inverted Inner** | Full | Green plastic | `0x1730001C08D38021` |
| 8 | Ridge Tile | **3 × 3 Ridge Tile** | Full | Terracotta plastic | `0x17300023058A8042` |
| 9 | Round Brick | **3 × 3 Round Brick** | Full | Blue plastic | `0x1730002497708042` |
| 10 | Arch Brick | **4 × 1 Arch Brick** | Full | Amber plastic | `0x1730002B9AD48003` |
| 11 | Door | **Classic door** | 20-Quad opening | Blue plastic | `0x1730002CA7E88000` |
| 42 | Minifigure | **Waving figure** | Standing | Red plastic, swept hair | `0x173000AB62498062` |

- Expand **Stud & pocket geometry** to adjust pitch, clearance, stud height, base width, taper or pocket opening. Stud height sets pocket depth. Clear the pocket checkbox to remove pockets. On a Tile or Ridge Tile, expand **Tile & pocket geometry** to adjust pocket depth directly. The last valid model stays visible during an invalid edit.
- Choose **Direction** to turn the brick clockwise in 90° steps. The ID and settings file record this angle. Orbiting the camera leaves it unchanged. At 90° or 270°, a local 2 × 4 spans 4 × 2 cells in the preview grid.
- Select **Door** or open `/studio#door` to try Classic, Panelled, French, Porthole and Cottage. Choose one of 32 swatches under **Handle color** to recolor both pulls. The same swatch colors the [matching trim](docs/brick-id.md#door-handle-colors) on both sides of the leaf. Drag **Preview swing** through ±90° with or without the separate 4 × 1 Quad Tile. The model exports contain only the closed leaf. The PNG captures the preview. By default, [building plans](crates/frustum-architecture/README.md#doors) give houses one four-stud door and shops and towers a pair.
- Shape codes 12–41 and 43–63 are unassigned. Studio shows a labelled rectangular placeholder and disables GLB, STL and PNG export for those codes. You can still copy the ID and save settings as JSON.
- Choose a material sample or set **roughness**, **metalness**, **transmission**, **refractive index**, **opacity** and **emission** directly. Metalness has two choices, **Non-metal** (0) and **Metal** (1). For a crystal glass 2 × 4 Full brick, paste `0x17600703FFFF2061`. Try increasing roughness to frost the glass.
- Enter a six-digit sRGB color, such as `#000000` for black. Studio displays the nearest [RGB666 color](docs/brick-id.md#color) stored by the ID.
- Use **IOR preset** beside Color to select one of eight refractive indices stored in the ID. The **Refractive index** slider and number field below it also accept custom values. Choosing a listed value restores the IOR code.
- Paste a [64-bit ID](docs/brick-id.md) to load a standard design and clear any overrides. Custom geometry and material values outside the ID format require **Export → Settings**. Reopen the JSON file with **Load settings**.
- Export a GLB in metres with Y up, a binary STL in millimetres with Z up, or a PNG of the current view. GLB stores the turn on the mesh node. STL stores the rotated vertex positions and contains geometry only. Studio lighting, contact shadows and edge highlights appear in the preview and PNG. A GLB viewer supplies its own lighting and needs transmission support for glass.

## Layer heights

![End sections of a Full brick and four fully seated Quad bricks. Both reach 13⅓ mm to the top face and about 15.53 mm to the stud tips.](docs/layer-heights.svg)

## Reference 2 × 4 bricks

| [Specification](SPEC.md) | Body height | With studs | Drawing | 3D model | Print model |
| --- | ---: | ---: | --- | --- | --- |
| [Full](SPEC.md#full-brick) | 13⅓ mm | ≈ 15.53 mm | [Full drawing](docs/brick-2x4.svg) | [GLB](models/brick-2x4-ratio-4-3.glb) | [STL](models/brick-2x4-ratio-4-3.stl) |
| [Quad](SPEC.md#quad-brick) | 3⅓ mm | ≈ 5.53 mm | [Quad drawing](docs/quad-2x4.svg) | [GLB](models/quad-2x4.glb) | [STL](models/quad-2x4.stl) |

Both bricks measure 19.80 × 39.80 mm across the base. Their square studs and pockets taper 20° from vertical. The fit and [stack alignment](SPEC.md#stack-alignment) still need physical testing.

Each [2 × 4 brick](SPEC.md#brick-and-tile-triangulation) has **220 triangles** in Studio and GLB. The top and underside use 106 each, including the eight studs and eight pockets. The four outer walls use two triangles each. Turning off pockets reduces the total to 116. The corresponding STL files have 268 and 140 triangles.

GLB files use metres with Y up. STL files use millimetres with Z up.

## Triangle counts for the other shapes

The [inclined faces](SPEC.md#slope-and-corner-triangulation) span the full run of the slope. Press **T** in Studio to see the two triangles on the 4 × 3 Slope’s incline or the single diagonal that forms the Inner Corner’s valley.

| Example | Preview and GLB | STL |
| --- | ---: | ---: |
| 4 × 3 Slope | 224 | 272 |
| 2 × 2 Inner Corner | 116 | 130 |
| 2 × 2 Convex Corner | 90 | 98 |
| 2 × 2 Inverted Slope | 100 | 112 |
| 2 × 2 Convex Inverted Slope | 90 | 98 |
| 2 × 2 Inverted Inner Corner | 116 | 130 |
| 3 × 3 Ridge Tile | 136 | 160 |
| 3 × 3 Round Brick | 628 | 628 |
| 4 × 1 Arch Brick | 228 | 240 |

## Reference 4 × 3 Slope

The [Full Slope](SPEC.md#slope) measures 39.80 × 29.80 mm at the base. Its smooth top rises 25° from horizontal to one level row of four studs. The underside has twelve pockets. The low edge points toward −Z at direction 0.

[GLB model](models/slope-4x3.glb) · [STL print model](models/slope-4x3.stl) · [Dimensions and slope calculation](SPEC.md#slope)

Resizing the footprint keeps the end heights fixed, so a longer part has a gentler incline. The Quad limits the drop to leave material above the pockets. At length 1 the incline spans the entire top and there are no studs.

## Reference 2 × 2 Inner Corner

The [Full Inner Corner](SPEC.md#inner-corner) measures 19.80 × 19.80 mm at the base. Two sloping faces meet along a diagonal valley. At direction 0, the valley drops toward the −X, −Z corner. Three studs form an L around the sloped cell and four pockets cover the underside.

[GLB model](models/inner-corner-2x2.glb) · [STL print model](models/inner-corner-2x2.stl) · [Dimensions and valley calculation](SPEC.md#inner-corner)

On a wider or longer part, the studded row and column stay at the high edges. A 1 × N or N × 1 Inner Corner has one stud for N greater than 1. The 1 × 1 version has no studs.

## Reference 2 × 4 Tiles

Both grey [Tiles](SPEC.md#tile) have a 19.80 × 39.80 mm base and a flat, studless top. Choose **2 × 4 Tile** in Studio to load the Quad, then select **Full** for the taller version. Choose **Underside** in the camera menu to see the eight pockets.

| Tile | Overall height | Brick ID | 3D model | Print model |
| --- | ---: | --- | --- | --- |
| Quad | 3⅓ mm | `0x1730000E8A6A8461` | [GLB](models/tile-2x4.glb) | [STL](models/tile-2x4.stl) |
| Full | 13⅓ mm | `0x1730000E8A6A8061` | [GLB](models/tile-2x4-full.glb) | [STL](models/tile-2x4-full.stl) |

## Reference 2 × 2 Convex Corner

The dark grey [Full Convex Corner](SPEC.md#convex-corner) measures 19.80 × 19.80 mm at the base. Two sloping faces meet along a diagonal ridge. At direction 0, the ridge rises from (−X, −Z) toward a single stud at (+X, +Z). Four pockets cover the underside.

[GLB model](models/convex-corner-2x2.glb) · [STL print model](models/convex-corner-2x2.stl) · [Dimensions and ridge calculation](SPEC.md#convex-corner)

Resizing keeps the end heights fixed. The high corner carries one stud whenever both dimensions exceed one cell. A 1 × N or N × 1 Convex Corner has no studs.

## Reference 2 × 2 Inverted Slope

The red [Full Inverted Slope](SPEC.md#inverted-slope) spans 19.80 × 19.80 mm. Its flat top has the same four solid studs as a 2 × 2 Brick. At direction 0, the underside rises toward −Z from a flat rear row with two pockets.

[GLB model](models/inverted-slope-2x2.glb) · [STL print model](models/inverted-slope-2x2.stl) · [Dimensions and underside calculation](SPEC.md#inverted-slope)

Choose **2 × 2 Inverted** in Studio, then **Underside** to see the ramp. Clear **Base pockets** to fill the rear pockets. At length 1 the incline spans the entire underside, so there are no pockets and Studio hides the pocket controls.

## Reference 2 × 2 Convex Inverted Slope

The white [Full Convex Inverted Slope](SPEC.md#convex-inverted-slope) spans 19.80 × 19.80 mm. Its flat top carries four solid studs. Two sloping faces meet along a diagonal on the underside. At direction 0, only the (+X, +Z) cell rests flat and has a pocket.

[GLB model](models/convex-inverted-slope-2x2.glb) · [STL print model](models/convex-inverted-slope-2x2.stl) · [Dimensions and underside calculation](SPEC.md#convex-inverted-slope)

Choose **2 × 2 Convex Inverted** in Studio, then **Underside** to see the pocket. Clear **Base pocket** to fill it. If either dimension is one cell, the part has no pocket.

## Reference 2 × 2 Inverted Inner Corner

The green [Full Inverted Inner Corner](SPEC.md#inverted-inner-corner) spans 19.80 × 19.80 mm. Its flat top carries four studs. At direction 0, the underside rises toward (−X, −Z), leaving three pockets in an L along the +X and +Z edges.

[GLB model](models/inverted-inner-corner-2x2.glb) · [STL print model](models/inverted-inner-corner-2x2.stl) · [Dimensions and underside calculation](SPEC.md#inverted-inner-corner)

Choose **2 × 2 Inverted Inner** in Studio, then **Underside** to see both arms. Clear **Base pockets** to fill them. A 1 × N or N × 1 part has one pocket for N greater than 1. A 1 × 1 has none.

## Reference 3 × 3 Ridge Tile

The terracotta [Full Ridge Tile](SPEC.md#ridge-tile) spans 29.80 × 29.80 mm. Two smooth 31.91° faces meet at a centred crest, 13⅓ mm above the base. The top has no studs. Nine pockets cover the underside.

[GLB model](models/ridge-tile-3x3.glb) · [STL print model](models/ridge-tile-3x3.stl) · [Dimensions and slope calculation](SPEC.md#ridge-tile)

Choose **3 × 3 Ridge Tile** in Studio. At direction 0, increasing the width extends the ridge along X. Increasing the length gives both faces a gentler slope. Turn the tile 90° to run the ridge along Z.

## Reference 3 × 3 Round Brick

The blue [Full Round Brick](SPEC.md#round-brick) has a 29.80 mm diameter. Five studs and five matching pockets form a cross on the 10 mm grid. Four partial pockets open through the rim to clear the corner studs of a fully studded plate. Centre it directly on a 9 × 9 plate or stack two to make a column.

[GLB model](models/round-brick-3x3.glb) · [STL print model](models/round-brick-3x3.stl) · [Dimensions and connector placement](SPEC.md#round-brick)

Choose **3 × 3 Round Brick** in Studio, then **Underside** to see both kinds of pockets. Change one dimension to make an ellipse. A standard 2 × 2 has four partial pockets and no studs. It can rest on a plate but has no gripping connection.

## Reference 4 × 1 Arch Brick

The amber [Full Arch Brick](SPEC.md#arch-brick) has four top studs and a pocket in each foot. A semicircular opening 20 mm wide and 10 mm high runs through the brick. It clears the two middle studs of a standard 4 × 1 base. For the lower Quad arch, use separate supports under the feet.

[GLB model](models/arch-brick-4x1.glb) · [STL print model](models/arch-brick-4x1.stl) · [Dimensions and opening profile](SPEC.md#arch-brick)

Choose **4 × 1 Arch Brick** in Studio. Increase Width (X) to widen the arch or Length (Z) to extend the tunnel. A 90° turn aligns the tunnel with X. At widths of one or two cells the feet have no pockets.

## Minifigures

![Five figures, from left to right, standing, waving, walking, sitting and cheering](docs/minifigures.png)

Select **Minifigure** in Studio or open `/#minifigure` to try the waving example. A standing figure measures **53.33 mm** from sole to bare crown, the height of four Full brick bodies. With swept hair the figure reaches **57.17 mm**. Each foot has a standard pocket. The feet sit one stud apart on a 2 × 1 grid. Allow room for the shoulders and any extended limbs.

Choose **Standing**, **Waving**, **Walking**, **Sitting** or **Cheering**, then adjust the head, shoulders and hips independently. Choose a hairstyle and one of 32 hair colours. The [brick ID](docs/brick-id.md#minifigure-ids) records the shirt colour, material, direction, hairstyle, hair colour and whether the figure is sitting. Export **Settings** as JSON to keep the exact angles and other colours. GLB keeps the colours and posed mesh. STL contains the posed shells without colours or movable joints.

Try all five poses in one [example model](examples/tree/minifigures.json) using the Rust demo.

```sh
cargo run --example tree -- --input examples/tree/minifigures.json --out target/minifigures.glb
```

Open `target/minifigures.html` for the offline viewer. See the [joint limits](SPEC.md#minifigure), [Rust API](rust/README.md#minifigures) and [MCP tools](mcp/README.md#pose-a-minifigure).

## Generate a brick

After running `npm ci`, use the [geometry generator](src/frustum-brick.mjs) in an ES module from the repository root. Its units are millimetres with Y up.

```js
import {
  SLOPE, INNER_CORNER, TILE, CONVEX_CORNER, INVERTED_SLOPE, CONVEX_INVERTED_SLOPE,
  INVERTED_INNER_CORNER, RIDGE_TILE, ROUND_BRICK, ARCH_BRICK, MINIFIGURE,
} from './src/brick-id.mjs';
import { createFrustumBrickGeometry } from './src/frustum-brick.mjs';

const full = createFrustumBrickGeometry(2, 4);
const printable = createFrustumBrickGeometry(2, 4, { allowTJunctions: false });
const quad = createFrustumBrickGeometry(2, 4, { height: 'quad' });
const slope = createFrustumBrickGeometry(4, 3, { shapeType: SLOPE });
slope.userData.slope.angleDegrees; // approximately 25
const corner = createFrustumBrickGeometry(2, 2, { shapeType: INNER_CORNER });
corner.userData.slope.studCount; // 3
const quadTile = createFrustumBrickGeometry(2, 4, { shapeType: TILE, height: 'quad' });
const fullTile = createFrustumBrickGeometry(2, 4, { shapeType: TILE, height: 'full' });
const convex = createFrustumBrickGeometry(2, 2, { shapeType: CONVEX_CORNER });
convex.userData.slope.studCount; // 1
const inverted = createFrustumBrickGeometry(2, 2, { shapeType: INVERTED_SLOPE });
inverted.userData.slope.studCount; // 4
inverted.userData.slope.pocketCount; // 2
const convexInverted = createFrustumBrickGeometry(2, 2, { shapeType: CONVEX_INVERTED_SLOPE });
convexInverted.userData.slope.studCount; // 4
convexInverted.userData.slope.pocketCount; // 1
const invertedInner = createFrustumBrickGeometry(2, 2, { shapeType: INVERTED_INNER_CORNER });
invertedInner.userData.slope.studCount; // 4
invertedInner.userData.slope.pocketCount; // 3
const ridge = createFrustumBrickGeometry(3, 3, { shapeType: RIDGE_TILE });
ridge.userData.slope.angleDegrees; // approximately 31.91
ridge.userData.slope.pocketCount; // 9
const round = createFrustumBrickGeometry(3, 3, { shapeType: ROUND_BRICK });
round.userData.studCount; // 5
round.userData.round.pocketCount; // 5
round.userData.round.partialPocketCount; // 4
const arch = createFrustumBrickGeometry(4, 1, { shapeType: ARCH_BRICK });
arch.userData.arch.radiusX; // 10 mm
arch.userData.arch.rise; // 10 mm
arch.userData.arch.pocketCount; // 2
const figure = createFrustumBrickGeometry(2, 1, {
  shapeType: MINIFIGURE, color: '#D92323',
  figure: { pose: 'waving', hairStyle: 'swept', hairColor: '#663D2A', armColor: '#FFF6DF', legColor: '#254260' },
}); // Use a white material with vertexColors enabled.
```

Use `height: 'full'` (the default) or, for resizable shapes, `height: 'quad'`. The generator also accepts the exact numeric body heights `4 * pitch / 3` and `pitch / 3`. Other heights throw a `RangeError`.

The default preview allows [T-junctions](SPEC.md#brick-and-tile-triangulation). The Round Brick always uses fully matched edges. Set `allowTJunctions: false` for the same fully matched edges as Studio’s STL export.

## 64-bit brick IDs

**[Complete ID format reference](docs/brick-id.md)** · [Bit diagram](docs/brick-id-layout.svg) · [Test vectors](docs/brick-id.md#test-vectors)

Format `0x1` stores a six-bit [shape type](docs/brick-id.md#shape), the local X and Z grid counts (1–32 each), height, two-bit [direction](docs/brick-id.md#direction), 18-bit sRGB color and six material properties. Doors use the X bits for the [design code](docs/brick-id.md#door-ids) and the Z bits for the [handle color](docs/brick-id.md#door-handle-colors). Minifigures reuse the size and height bits for hair and sitting posture. Opacity, transmission, emission and refractive index each use three bits, with codes from 0 to 7. Roughness uses four bits and metalness uses one. The [material table](docs/brick-id.md#material-properties) maps the codes to Three.js values. Material names are shortcuts for combinations of values.

| 2 × 4 Full | Decoded sRGB | Roughness | Metalness | Transmission | IOR | ID |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| Gold | `#FFD700` | 0.20 | 1 | 0 | 1.50 | `0x17301003FD407061` |
| Aluminium | `#BEBEBE` | 0.35 | 1 | 0 | 1.50 | `0x17301002FBEFA061` |
| Clear glass | `#FFFFFF` | 0.12 | 0 | 1 | 1.50 | `0x17300703FFFF5061` |
| Crystal glass | `#FFFFFF` | 0.02 | 0 | 1 | 1.65 | `0x17600703FFFF2061` |

All four examples use direction 0, full opacity and zero emission. For glass, transmission lets light pass through the brick. Reducing opacity fades the whole surface, including its reflections.

The [encoder and decoder](src/brick-id.mjs) use JavaScript `BigInt` to preserve the unsigned 64-bit ID. Six [reserved bits](docs/brick-id.md#bit-layout) must stay zero. Pass integer codes to the encoder and store the hexadecimal string in JSON. The [mesh helper](src/brick-mesh.mjs) applies the decoded values.

```js
import {
  SLOPE, INNER_CORNER, TILE, CONVEX_CORNER, INVERTED_SLOPE, CONVEX_INVERTED_SLOPE,
  INVERTED_INNER_CORNER, RIDGE_TILE, ROUND_BRICK, ARCH_BRICK,
  encodeBrickId, formatBrickId, parseBrickId,
} from './src/brick-id.mjs';
import { createBrickMesh } from './src/brick-mesh.mjs';

const redSlope = encodeBrickId(4, 3, 'full', '#D92323', { shapeType: SLOPE });
formatBrickId(redSlope); // '0x1730000762498043'
const slopeMesh = createBrickMesh(redSlope);

const blueCorner = encodeBrickId(2, 2, 'full', '#0055BF', { shapeType: INNER_CORNER });
formatBrickId(blueCorner); // '0x17300008056F8021'
const cornerMesh = createBrickMesh(blueCorner);

const greyTile = encodeBrickId(2, 4, 'quad', '#A0A5A9', { shapeType: TILE });
formatBrickId(greyTile); // '0x1730000E8A6A8461'
const tileMesh = createBrickMesh(greyTile);

const darkGreyCorner = encodeBrickId(2, 2, 'full', '#60636A', { shapeType: CONVEX_CORNER });
formatBrickId(darkGreyCorner); // '0x17300011861A8021'
const convexMesh = createBrickMesh(darkGreyCorner);

const redInverted = encodeBrickId(2, 2, 'full', '#D92323', { shapeType: INVERTED_SLOPE });
formatBrickId(redInverted); // '0x1730001762498021'
const invertedMesh = createBrickMesh(redInverted);

const whiteConvexInverted = encodeBrickId(2, 2, 'full', '#FFFFFF', { shapeType: CONVEX_INVERTED_SLOPE });
formatBrickId(whiteConvexInverted); // '0x1730001BFFFF8021'
const convexInvertedMesh = createBrickMesh(whiteConvexInverted);

const greenInvertedInner = encodeBrickId(2, 2, 'full', '#008F4C', { shapeType: INVERTED_INNER_CORNER });
formatBrickId(greenInvertedInner); // '0x1730001C08D38021'
const invertedInnerMesh = createBrickMesh(greenInvertedInner);

const terracottaRidge = encodeBrickId(3, 3, 'full', '#C45A2A', { shapeType: RIDGE_TILE });
formatBrickId(terracottaRidge); // '0x17300023058A8042'
const ridgeMesh = createBrickMesh(terracottaRidge);

const blueRound = encodeBrickId(3, 3, 'full', '#2576C2', { shapeType: ROUND_BRICK });
formatBrickId(blueRound); // '0x1730002497708042'
const roundMesh = createBrickMesh(blueRound);

const amberArch = encodeBrickId(4, 1, 'full', '#E5AD52', { shapeType: ARCH_BRICK });
formatBrickId(amberArch); // '0x1730002B9AD48003'
const archMesh = createBrickMesh(amberArch);

const crystal = encodeBrickId(2, 4, 'full', '#FFFFFF', {
  shapeType: 0,     // Rectangular brick
  direction: 0,     // 0, 1, 2 or 3 clockwise quarter turns
  roughness: 2,     // 0.02
  transmission: 7,  // 1.00
  iorCode: 6,       // 1.65
});
const text = formatBrickId(crystal); // '0x17600703FFFF2061'
const mesh = createBrickMesh(parseBrickId(text));

const gold = encodeBrickId(2, 4, 'quad', '#FFD700', { metalness: 1, roughness: 7 });
formatBrickId(gold); // '0x17301003FD407461'

const turned = encodeBrickId(2, 4, 'full', '#FFD700', {
  metalness: 1, roughness: 7, direction: 1,
});
formatBrickId(turned); // '0x17303003FD407061'
```

The fourth argument is required. Pass a 24-bit sRGB integer or a `'#RRGGBB'` string. Zero means black. Each channel rounds to one of 64 levels. For example, `#C0C0C0` decodes as `#BEBEBE`.

Only the current `0x1` layout is supported. Historical IDs with the same tag can decode incorrectly. The codec has no legacy converter.

Run `node --test` to check ID validation, material settings, Brick Studio and brick heights.
