# Frustum MCP server

Connect an MCP client to the Frustum brick engine to build a model, inspect it from different angles and edit individual bricks. A local WebGL 2 viewer follows each revision. The server renders PNGs directly on the CPU, so the client can also see the model without opening a browser.

## Connect a client

Build from the Frustum repository root with a current stable Rust toolchain. The server has its own Cargo manifest and lockfile. The core `frustum-brick` library keeps its original dependency set.

```sh
cargo build --release --locked --manifest-path mcp/Cargo.toml
```

With the Codex CLI, run the following command from the same directory and start a new session.

```sh
codex mcp add frustum -- "$PWD/mcp/target/release/frustum-mcp" --output-dir "$PWD/frustum-exports"
```

For another stdio client, use absolute paths in its configuration. On Windows the binary name ends in `.exe`.

```json
{
  "mcpServers": {
    "frustum": {
      "command": "/absolute/path/to/frustum/mcp/target/release/frustum-mcp",
      "args": ["--output-dir", "/absolute/path/to/frustum-exports"]
    }
  }
}
```

Try asking your client to run this sequence.

> Create an autumn maple with seed 42. Give me the live preview URL. Check whether the bricks connect, show me a PNG from above, and save the model as JSON and GLB.

The client starts one process and communicates over **stdio**. Each process owns one in-memory model. Export the JSON before ending the session to keep your work. The server prints the local preview URL to stderr and returns it as `previewUrl` in the statistics and edit results.

| Startup option | Behaviour |
| --- | --- |
| `--input FILE` | Load an editable or resolved [v1 blueprint](../examples/tree/README.md). Defaults to an empty model. |
| `--output-dir DIR` | Write exports here. Defaults to `frustum-exports` in the working directory. |
| `--preview-port 4174` | Use a fixed local port. By default the OS chooses a free port for each session. |
| `--no-preview` | Disable HTTP. The PNG renderer and all editing tools still work. |

The browser connects to the server's own machine at `127.0.0.1`. Its three read-only routes serve the viewer, revision information and the current GLB. The viewer checks for new revisions, keeps the camera and layer controls, and lets you save the GLB. Edits go through MCP only. A remote client can use the PNG and embedded exports without reaching the preview port.

## Tool reference

| Tool | Example arguments |
| --- | --- |
| `create_model` | `{"template":"maple","season":"autumn","seed":42}` |
| `get_model` | `{"details":true,"limit":10,"offset":0}` |
| `add_bricks` | `{"bricks":[{"at":[0,0,0],"size":[2,4],"color":"#DC2424"}]}` |
| `update_bricks` | `{"changes":[{"instanceId":1,"at":[1,0,2],"direction":1,"color":"#2461DB"}]}` |
| `remove_bricks` | `{"instanceIds":[1]}` |
| `render_model` | `{"yaw":29,"pitch":20,"width":800,"height":800}` |
| `validate_model` | `{}` |
| `get_statistics` | `{}` |
| `undo` | `{}` |
| `export_model` | `{"format":"glb","name":"maple","embed":true}` |

### Start and inspect a model

`create_model` replaces the current model. Use `{"name":"Tower"}` to start empty, select the `maple` or `sapling` template, or supply a complete JSON object as `blueprint`. Templates and editable groups accept `seed` and `season` overrides. The generator expands groups into placements before editing begins.

`get_model` returns the resolved `blueprint`, or `null` for an empty model. Omit filters to read the entire assembly. To inspect specific placements, supply `instanceIds`. For large models use `limit` and `offset` and continue at `nextOffset` until it is null. A filtered blueprint contains only the requested placements. Use `details: true` to include readable sizes, shapes, turns, colours and positions.

A **brickId** is a 64-bit design ID represented as a hex string. Two identical bricks share it. A numeric **instanceId** identifies one placement. Moving or recolouring a brick preserves its instance ID. Use the actual IDs returned by `add_bricks` or `get_model`. A full JSON export preserves them for the next session.

### Edit on the grid

To make a two-piece stack, first call `create_model` with `{"name":"Stack"}`, then pass this object to `add_bricks`.

```json
{
  "bricks": [
    {"at": [0, 0, 0], "size": [2, 4], "color": "#2461DB"},
    {"at": [0, 4, 1], "size": [2, 2], "shape": "slope", "color": "#FFBA24"}
  ]
}
```

- `at` is the minimum corner `[x,y,z]`. X and Z count 10 mm cells. Y counts Quad layers of 10/3 mm. A `full` body adds four layers and a `quad` adds one.
- `size` is the world footprint after rotation, 1–32 cells on each axis. `direction` counts clockwise quarter-turns from above, 0–3. A turn alone keeps the local dimensions and the minimum corner.
- `shape` accepts `brick`, `slope`, `innerCorner`, `tile`, `convexCorner`, `invertedSlope`, `convexInvertedSlope` and `invertedInnerCorner`. New parts default to `brick`, `full` and direction 0.
- `color` accepts a palette name or a six-digit sRGB value such as `#2461DB`. The ID stores the nearest RGB666 colour. The server uses the blueprint format's standard nonmetallic finish.
- A batch either succeeds completely or leaves the model and undo history unchanged. Each success advances the revision. The last 32 edits are undoable. The editor supports up to 10,000 parts and 1,000,000 display triangles.

To build a corner overhang, place a 2 × 2 `invertedInnerCorner` on a 2 × 2 `innerCorner` with the same direction. Three pockets seat on the lower part’s L-shaped stud pattern. The top has all four studs.

### Check the result and save

`render_model` returns PNG image content in the tool response. Yaw starts at +Z and turns towards +X. Pitch runs from −90° underneath to 90° overhead. Each image dimension accepts 64–1600 pixels. The server frames the entire model automatically.

`get_statistics` reports counts by shape, unique designs, dimensions in millimetres including studs, and display triangles. `validate_model` checks occupied cells, stud clearance and connected components. Overlapping and disconnected pieces can be edited. The report lists up to 32 collision pairs and 64 placements outside the largest component. Full cell bounds can flag overlapping slope envelopes even when the surfaces clear. Validation does not predict strength, balance or print tolerances.

`export_model` always writes a fresh file in the configured directory and returns its path. An optional `name` is a file stem of 1–100 ASCII letters, digits, hyphens or underscores. Existing names receive a numeric suffix. With `embed: true`, the result also includes an MCP resource containing the file.

| Format | Contents |
| --- | --- |
| `json` | Resolved v1 placements, palette, instance IDs and brick IDs, ready for `--input` or `create_model`. |
| `glb` | Y-up scene in metres with one node per placement. The node's `extras` include both IDs. |
| `stl` | Z-up binary STL in millimetres. Each brick contributes its own closed print mesh at its assembly position. Shells remain separate, with no colours or IDs. |

## Development

```sh
cargo test --locked --manifest-path mcp/Cargo.toml
cargo clippy --locked --manifest-path mcp/Cargo.toml --all-targets -- -D warnings
```

The integration tests launch the actual executable, exchange MCP messages over stdio, and check the loopback preview against the exported model.
