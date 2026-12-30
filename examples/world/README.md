# Frustum world explorer

Fly over an original brick landscape in the browser. The explorer uses the [Rust world generator](../../crates/frustum-world/README.md) compiled to WebAssembly, with GPU instancing and a moving cache of chunks. It bundles the content pack, WebAssembly, Three.js and the UI in a single HTML file.

## Run locally

Use stable Rust with rustup, Node.js 22 or newer and a WebGL 2 browser. From the repository root, run

```sh
rustup target add wasm32-unknown-unknown
npm ci
npm run world
```

Open `target/world/index.html` in a browser. Alternatively, run `npm start` and visit [the explorer in Brick Studio](http://127.0.0.1:4173/web/world.html). The same build writes the reusable pack to `target/world/world.frcp`.

| Control | Action |
| --- | --- |
| WASD, arrow keys, right drag or two fingers | Pan |
| Left drag or one finger | Orbit |
| Scroll, pinch or + and − | Zoom |
| Click a plot | Center the camera |
| Click the minimap | Toggle the overhead map |
| Compass or target | Face north or return to the origin |
| Seed field or shuffle button | Enter a 32-bit unsigned seed or generate a new one |
| Question mark | Jump to signed plot coordinates or open a saved world |

Choose **? → Visit Riverbank village** to inspect [15 original plot edits](riverbank.json) made through MCP. That example appears when the embedded pack and generator match the save.

Try seed **17427** for a river with snowy mountains nearby. Jump to `[-7,-6]` to look down from the summit. With seed **42**, the origin lies at sea level.

The readout counts physical bricks in all cached chunks, including buried courses. The renderer combines the buried stacks into columns, simplifies distant details and uses exact surface meshes for close views. It rebases the camera at chunk boundaries to maintain precision far from the origin.

## Customize the world

The [library](content) contains original definitions for 49 brick designs, ten templates and five biomes. Try editing the [forest](content/biomes/forest.json), [fir](content/templates/fir.json) or [cottage](content/templates/cottage.json). Build again after changes. To use your own copy, run `npm run world -- /path/to/your/library`. The library needs the five biome IDs described in the [MCP world guide](../../mcp/README.md#explore-a-world).

To use MCP edits in the browser, launch the server with `--content-dir` pointing to the same library used to build the page. Call `create_world`, `edit_terrain` or `place_structure`, then `inspect_chunk` with `includeChanges` set to true. Save its `changes` object as JSON. In the explorer, choose **? → Open saved world** and select that file. The viewer also accepts the full structured result of `inspect_chunk`. This is a snapshot. Later edits require another import.

## Verify the build

```sh
cargo test --locked -p frustum-world
cargo build --locked --manifest-path mcp/Cargo.toml
npm run world
node examples/world/verify.mjs
```

The parity check compares native MCP and WebAssembly terrain, feature choices and brick counts across signed chunks, restores an edited world and checks a mesh buffer.
