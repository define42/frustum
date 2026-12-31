# Frustum content

`frustum-content` is a Rust crate in the Frustum workspace. A **registry** loads working definitions, checks references and expands templates once. A **pack** stores the resulting brick placements and biome rules in a single binary file. A game can load the pack once and use it across many regions.

[Starter library](../../examples/content) · [JSON Schema](asset.schema.json) · [MCP calls](../../mcp/README.md#manage-a-content-library) · [Rust region example](examples/region.rs)

For generated worlds, the [rectangle packer](src/merge.rs) considers the largest filled rectangles first, up to 8 × 8 studs. It combines bricks or tiles that share a layer, shape, height, color and finish. When joining whole pieces, the northwest placement keeps its key and orientation. The authored definitions and compiled pack stay intact.

- `merge_bricks` works within each 8 × 8 plot. Fully covered bricks stay separate from exposed bricks so the viewer can skip hidden studs. The coverage test uses the same rotated contact cells as the renderer, including the solid rear of an inverted slope.
- `merge_chunk_bricks` can join pieces across plot edges within a 64 × 64 stud chunk. Pass a chunk corner in the same X/Z coordinates as the placements and a predicate for protected parts. The world computes coverage per stud after merging.
- `repack_chunk_bricks` first joins whole opaque pieces and then tries moving the joints in matching courses. For example, a 4 + 8 + 4 stud run can become 8 + 8. The [second pass](src/merge/repack.rs) tries bands along both axes and changes the layout only when it needs fewer pieces. It requires a supporting stud on a flat brick for each replacement above the base. Use it for generated buildings before assigning instance IDs. A key can move with a new joint.
- `pack_cells` lays out each shoreline layer from a mask of 2 × 2 stud cells. If that increases the piece count, `join_cells` finds joins that preserve whole input rectangles. For stepped edges, `sweep_cells` uses the same strip algorithm as buildings along either axis. The shoreline generator keeps a new layout only when it saves pieces.

## Try the starter library

Use a current stable Rust toolchain from the repository root. Start in a fresh directory under `target` to keep edits separate from the examples.

```sh
mkdir -p target
cp -R examples/content target/my-library
cargo run --locked -p frustum-content -- check target/my-library
cargo run --locked -p frustum-content -- compile target/my-library target/world-v1.frcp
cargo run --locked -p frustum-content --example region -- target/world-v1.frcp 102 > target/region.json
cargo run --locked --example tree -- --input target/region.json --out target/region.glb
```

Open `target/region.html` offline to orbit the model or inspect one layer at a time. The example uses a 12 × 12 area starting at plot `[-6,-6]`. Seed 102 spans all three starter biomes. Try another seed with the same pack. After changing definitions, compile to a fresh filename.

[![Snow, forest and desert generated from the starter library](../../docs/content-region.png)](../../docs/content-region.png)

## Edit through MCP

Build the [Frustum MCP server](../../mcp/README.md#connect-a-client) and add `--content-dir` followed by the absolute path to `target/my-library` in your client's server arguments. Without this option, content tools are disabled. An empty directory starts a new library.

| Task | Tool | Arguments |
| --- | --- | --- |
| Browse definitions | `list_content` | `{}` |
| Read a nested template | `get_content` | `{"id":"snow-pine"}` |
| Render the archway | `preview_template` | `{"id":"gate"}` |
| Render one biome | `preview_biome` | `{"id":"forest","size":[3,3]}` |
| Reproduce the image above | `preview_region` | `{"seed":102,"origin":[-6,-6],"size":[12,12],"camera":{"width":1000,"height":750,"pitch":29,"yaw":32}}` |
| Add one tree to the current model | `insert_content` | `{"id":"snow-pine","name":"tree","at":[0,0,0]}` |

Use `get_content_schema` for the file format. Check a proposed change with `validate_content` and an `asset`. Save with `create_content` or `update_content`. An update requires the previous `expectedVersion` and a higher `asset.version`. MCP writes revalidate the library, including dependants, and update the working registry immediately. After editing files directly, call `reload_content`. A failed reload keeps the last valid registry in memory.

Previews check grid connectivity and collisions independently of file validation. Each plot has a separate base plate, so separate components are expected. The preview PNG budget is one million triangles. Try a smaller region for detailed templates. The library, pack, MCP previews and inserted groups preserve all six material codes from each brick ID.

## Author a definition

Each JSON file contains one definition. The directory matches its kind and the filename matches its ID. All kinds share one namespace. IDs and local keys start with a lowercase ASCII letter, then use lowercase letters, digits, hyphens or underscores, up to 64 characters. Reserved device names are excluded. Each definition has its own positive integer version.

| File | Contents |
| --- | --- |
| [templates/pine.json](../../examples/content/templates/pine.json) | Inline Brick IDs with stable keys, grid coordinates and optional rotations. |
| [templates/snow-pine.json](../../examples/content/templates/snow-pine.json) | A nested pine with a separate cap. |
| [biomes/forest.json](../../examples/content/biomes/forest.json) | A ground brick, climate ranges, density and weighted template choices. |

Each part has exactly one source. Use `brickId` for a brick or `asset` for another template. Both `brickId` and the biome’s `ground` field hold a [Frustum design ID](../../docs/brick-id.md) as a quoted `0x` followed by 16 hexadecimal digits, such as `"0x17300001E995B4E7"`. The string preserves all 64 bits in JavaScript. JSON numbers are rejected.

The snow pine combines the pine template with one extra brick.

```json
{
  "kind": "template",
  "id": "snow-pine",
  "version": 1,
  "parts": [
    {"key": "tree", "asset": "pine", "at": [0, 0, 0]},
    {"key": "snowcap", "brickId": "0x17300003AF7EB463", "at": [1, 20, 1]}
  ]
}
```

- `at` is `[x,y,z]` in studs on X and Z and Quad layers on Y. A Full brick adds four layers. A brick uses the minimum corner of its rotated footprint. A nested template uses its local origin. `direction` adds 0–3 clockwise quarter turns about Y.
- Keys are unique within each template. The placement `tree/stump` keeps its identity when the part list is reordered. Missing references, cycles and invalid brick designs fail validation.
- A biome uses a studded 8 × 8 Quad ground brick. Each plot can hold one centered template with minimum Y of zero and an 8 × 8 or smaller footprint. `density` is a percentage. The positive integer weights of `vegetation` and `buildings` form one pool. Both lists may be empty.
- Optional `houseChance` (0–100, default 0) lets [Frustum World](../frustum-world/README.md#generated-houses) try one full-size house per chunk. The flat content preview and `sample_plot` use only the single-plot choices.
- Automatic selection uses temperature in °C from −50 to 50 and moisture in percent from 0 to 100. The closest climate range wins. Ties use distance to the range center, then asset ID. A fixed seed and world plot coordinates produce the same features across adjacent or overlapping requests.

The native loader accepts 10,000 definitions, 16 MiB per file and 64 MiB total. Expansion allows 32 template levels, 100,000 parts per template or region and 500,000 cached placements across the registry. A region covers 1–16 plots on each axis. These limits apply to the content library independently of the model editor.

## Load a pack in Rust

Add the crate from a neighboring project with `cargo add frustum-content --path ../frustum/crates/frustum-content`. Native and WebAssembly consumers can both load a byte slice. The native store also supports numbered releases.

```rust
use frustum_content::{Pack, Placement};

fn sample(bytes: &[u8]) -> Result<Vec<Placement>, String> {
    let pack = Pack::from_bytes(bytes)?;
    let gate = pack.resolve("gate")?;
    assert_eq!(gate.len(), 12);
    pack.preview(None, 102, [-6, -6], [12, 12])
}
```

Pass `Some("forest")` to force a biome. Positions are local to the requested area. Add `8 * origin_x` and `8 * origin_z` in studs to place a region in the world. The returned keys already include the signed world plot coordinates. Keep the pack loaded for subsequent calls. It prepares the weighted choices and centering offsets once.

The [region example](examples/region.rs) translates placements into the [v1 resolved blueprint](../../examples/tree/README.md#reuse-the-generated-parts) accepted by the viewer and the MCP editor. The pack stores the appearance encoded in each brick ID, including minifigure hair and sitting state. Additional per-instance pose overrides stay in model blueprints.

## Publish and roll back

`publish_content` writes a new local `.frustum/N.frcp`, then atomically switches `.frustum/current`. `rollback_content` checks the requested pack before switching that pointer. Both actions preserve working files, previews and the active model. Model undo applies to inserted groups. A library write has its own version history through releases.

To [apply a published release to a running multiplayer world](../../mcp/README.md#change-biomes-in-the-live-world), call `reload_live_world` with the live `revision` and the desired `contentRelease` number. The server validates the save against the selected pack before refreshing connected players.

Native servers can use `Pack::open_published(root)` to read the selected number and pack even during a broken JSON edit. Pin the release number along with a world's seed and generator version. Use `Pack::open_release(root, number)` for that world on subsequent loads. Existing in-memory packs remain unchanged until the consumer reloads. Preserve numbered packs while worlds reference them.

The CLI `compile` command writes one standalone pack and leaves the published pointer untouched. FRCP uses a versioned header, a CRC32 checksum and a Postcard payload. FRCP v3 stores placements and biome ground as 64-bit IDs, with a `houseChance` value in each biome. The runtime index contains only templates and biomes. The checksum detects accidental damage. Load packs only from trusted publishers. The maximum pack size is 128 MiB.

## Upgrade a library

The bundled libraries are already converted. Loading or seeding a library fails if it still contains `bricks/*.json`. To upgrade a custom library, work in a fresh directory and keep the original as a backup.

1. Copy the templates and biomes. For each template part that refers to a brick, replace `"asset": "trunk"` with the corresponding `"brickId": "0x17300001C48CB021"` from the old definition. Keep the keys, coordinates, rotations and nested template references.
2. In each biome, replace the ground name with the corresponding hexadecimal ID. Keep the weighted template names. Only `templates/` and `biomes/` belong in the new source directory.
3. Run `cargo run --locked -p frustum-content -- check NEW_DIR` and compile or publish a fresh pack. FRCP v1 and v2 releases require the older reader.

Remote MCP starts a new workspace in `mcp/content-v3` beside the database and preserves the old drafts and releases in `mcp/content`. To seed a converted library, pass `--mcp-content NEW_DIR` on first startup. A server using an older custom pack pinned in SQLite needs a separate migration before upgrading. [Bundled worlds](../frustum-world/README.md#bundled-content-upgrades) upgrade automatically.

## Run checks

```sh
cargo test --locked -p frustum-content
cargo test --locked --manifest-path mcp/Cargo.toml
cargo check --locked -p frustum-content --lib --target wasm32-unknown-unknown
cargo run --locked -q -p frustum-content -- schema > crates/frustum-content/asset.schema.json
```

The WebAssembly check needs `rustup target add wasm32-unknown-unknown`. Regenerate the schema after changing the authoring types.
