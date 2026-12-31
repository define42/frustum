# Garden pavilion

[The recipe](pavilion.json) builds a garden pavilion in one `generate_assembly` call. Its 28 named groups contain 1,690 editable bricks before the visitor is added. The entrance stairs climb eight Quad layers to a terrace. Four identical arches meet under an onion dome. A second dome recipe creates the four corner cupolas.

The tower and dome generators join adjacent opaque bricks within each course before copying the four corner towers. This saves 355 pieces across the pavilion. The coloured trim stays separate from the body, and all four cupolas have the same brick layout.

## Run the demo

From the repository root, use stable Rust and Node.js 22 or newer. The client uses only built-in Node modules.

```sh
cargo build --release --locked --manifest-path mcp/Cargo.toml
node examples/architecture/pavilion.mjs
```

Open the HTML path printed by the client. Drag to orbit, zoom in on the brickwork and slide through the layers to expose the interior. The viewer works offline. The GLB and editable v1 JSON model are alongside it in `target/pavilion/`. Repeated runs create numbered files. To serve the viewer with Brick Studio, copy it to `web/pavilion.html` and open `/web/pavilion.html` on your Studio server.

[The client](pavilion.mjs) starts a separate MCP session, sends the recipe, adds a waving visitor and checks connectivity, collisions and support. It combines the returned minifigure ID with [the route](route.json) for `validate_route`. All 10 stops require two seated feet. The 48 additional samples check clearance while lifting the visitor up the stairs and through both arches. The route check leaves the visitor on the terrace.

## Try a variation

In a fresh [Frustum MCP session](../../mcp/README.md#connect-a-client), pass the contents of `pavilion.json` as the arguments to `generate_assembly`. Use the returned `previewUrl` to watch later edits.

- Set `profile` on **Main dome** to `"hemisphere"` to change the silhouette. Use `smoothness: "standard"` for broader facets.
- Change `color` and `accentColor` on **Cupolas** to recolour all four roofs.
- Inspect one roof with `get_model` and `{"group":"Main dome","details":true,"limit":5}`. Save it for reuse with `save_prefab` and `{"group":"Main dome","name":"onion-roof"}`.

Use `undo` immediately after generation to remove the assembly in one operation. Undo any later edits first. Keep the recipe for changing dimensions and rebuilding. The exported v1 JSON stores expanded placements and instance IDs. Use that file with `--input` to continue editing individual bricks.

See the [generator reference](../../mcp/README.md#generate-architecture) for dimensions, placement conventions and rotation.
