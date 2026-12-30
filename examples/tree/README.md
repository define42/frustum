# Frustum JSON blueprints

A blueprint describes a model on the Frustum grid. The Rust demo expands the instructions into individual bricks, sorts them by their bottom layer and builds the 3D model. Start with the four instructions in [sapling.json](sapling.json) or edit [maple.json](maple.json). The [JSON Schema](blueprint.schema.json) describes both the editable input and the generated parts list.

Run from the root of the crate.

```sh
cargo run --example tree -- --input examples/tree/maple.json --parts
```

| File | Contents |
| --- | --- |
| `target/tree.glb` | A glTF 2.0 scene in metres with Y up, one node per brick and a string ID in `extras.brickId`. |
| `target/tree.html` | An offline WebGL 2 viewer with the GLB embedded. Use the layer slider to inspect construction. |
| `target/tree.parts.json` | With `--parts`, the chosen palette and one placement per brick, ready for reuse. |

Use `--out target/oak.glb` to change the base name for all output files. The demo embeds the maple as its default input, so it also runs without `--input`. The loader uses Serde and serde_json, both development dependencies.

## Write a blueprint

This model stacks a Full brick on a Quad plate. Save the JSON as `stack.json` and run `cargo run --example tree -- --input stack.json --out target/stack.glb --parts`.

```json
{
  "version": 1,
  "name": "Stack",
  "palette": [
    {"name": "Grass", "rgb": "#719A3D"},
    {"name": "Bark", "rgb": "#71412D"}
  ],
  "groups": [
    {
      "name": "Base and trunk",
      "parts": [
        {"shape": "brick", "at": [-2, 0, -2], "size": [5, 5], "height": "quad", "color": "Grass"},
        {"shape": "brick", "at": [0, 1, 0], "size": [1, 1], "color": "Bark"}
      ]
    }
  ]
}
```

- `at` is the minimum corner of the rotated footprint, in `[x, y, z]` order. X and Z count 10 mm cells. Y counts Quad layers of 10/3 mm. A Full brick adds four layers. The example's plate starts at Y = 0, so its stud tips seat in the brick at Y = 1.
- `size` specifies the **world** width and depth after rotation, each 1–32 cells. The loader converts these to local brick dimensions. `direction` defaults to 0 and counts clockwise quarter-turns from above, from 0 to 3. `height` defaults to `full` and also accepts `quad`.
- `shape` accepts `brick`, `slope`, `innerCorner`, `tile`, `convexCorner`, `invertedSlope`, `convexInvertedSlope`, `invertedInnerCorner`, `ridgeTile`, `roundBrick` and `archBrick`. Each entry places one part.
- An `archBrick` has studs across the top. Its tunnel runs along Z at directions 0 and 2, and along X at directions 1 and 3. The two outer columns across the span have pockets when the span is at least three cells.
- A `roundBrick` is circular for equal dimensions and elliptical otherwise. A 3 × 3 has five studs and five matching pockets in a cross. Cutouts along the rim let it sit on a fully studded plate. The four corner studs clear the cutouts without connecting. Sizes 1 × 2, 2 × 1 and 2 × 2 have no connectors.
- `color` names a palette entry. A list such as `["Bark", "Heartwood"]` picks one entry using the seed. Each unique palette name has an sRGB `rgb` value and may also have `autumn` and `spring` overrides. Colours round to the nearest RGB666 value for Studio IDs.
- The generator visits groups and their instructions in file order. Each position is absolute. The optional top-level `seed` is an unsigned 32-bit integer, default 42. The optional `season` selects `summer`, `autumn` or `spring`. Command-line `--seed` and `--season` override these fields.

## Generate a crown

A `crown` instruction builds foliage from standard bricks, slopes and corners. Here is the last instruction from the sapling.

```json
{"shape": "crown", "at": [0, 9, 0], "radius": 3, "colors": ["Shade", "Shade", "Leaf", "Leaf", "Tip", "Tip"]}
```

For a crown, `at` marks the **centre cell** of its bottom 3 × 3 plate. The radius is 3–15 cells. The widest row spans `2 × radius + 1` cells. The six palette names run from deep shade to bright tips. Repetition is allowed. The seed varies the placement and colours of the upper leaves. The default maple combines 160 explicit parts and eight crowns to produce 415 bricks.

The loader checks the format, shape parameters and colour references. When editing a layout, check that parts connect and leave enough space for each other. The demo does not perform structural analysis of custom designs.

## Reuse the generated parts

The two-piece stack above produces these entries in the top-level `parts` array.

```json
[
  {"brickId": "0x17300001C98FB484", "at": [-2, 0, -2]},
  {"brickId": "0x17300001C40BB000", "at": [0, 1, 0]}
]
```

Each 64-bit ID is a hex string to preserve all bits in JSON readers. It stores the local size, shape, height, turn and appearance. Every occurrence has its own grid position. Repeated IDs represent repeated instances of the same design. A resolved file also includes the version, name, seed, selected colours and any season label. Use the complete file as input.

```sh
cargo run --example tree -- --input target/tree.parts.json --out target/rebuilt.glb
```

A placement can also have an `instanceId` assigned by the [MCP editor](../../mcp/README.md). This positive integer is unique in the model and preserved in JSON and GLB.

A resolved file uses `parts` in place of `groups`. The loader restores the bricks directly from their IDs. It supports the demo's standard nonmetallic finish with roughness 0.4. To change the random choices or season, apply the options to the editable blueprint and generate a new parts file.
