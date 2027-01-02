# Frustum world

Generate one 64 × 64 stud chunk at a time from a seed and an immutable [Frustum content pack](../frustum-content/README.md). The same Rust generator runs in native applications, the [MCP server](../../mcp/README.md#explore-a-world) and the [interactive WebAssembly explorer](../../client/README.md).

## Use Rust

The following example loads one pack for the whole world. Each chunk can be dropped as soon as the player moves away. The engine retains the pack, seed, edits and a per-plot index of authored buildings.

```rust
use frustum_content::Pack;
use frustum_world::World;

fn inspect(bytes: &[u8]) -> Result<(), String> {
    let mut world = World::new(201, Pack::from_bytes(bytes)?)?;
    let summit = world.sample([264, -107]);
    println!("{} at layer {}", summit.biome, summit.elevation);

    world.edit_terrain([-1, 0], 24)?;
    world.place_structure([-1, 0], "cottage")?;
    let chunk = world.chunk([-1, 0])?;
    for p in &chunk.parts {
        println!("{} 0x{:016X} {:?}", p.key, p.brick_id, p.at);
    }

    let save = world.changes().clone();
    let mut restored = World::restore(save, Pack::from_bytes(bytes)?)?;
    assert_eq!(restored.chunk([-1, 0])?, chunk);
    restored.regenerate_chunk([-1, 0])?;
    assert!(restored.changes().edits.is_empty());
    Ok(())
}
```

Add both crates from the `crates` directory as local path dependencies. Build a pack from the repository root with `cargo run -p frustum-content -- compile content target/my-world.frcp`. Choose a fresh output filename.

## World scale

New games in the browser, multiplayer server and MCP use [generation.json](../../content/world/generation.json). Rebuild the relevant binaries and run `npm run world` after editing this file. The settings apply to generator version 2.

| Setting | Default | What it controls |
| --- | --- | --- |
| `biomeScale` | 0.50 | Horizontal distances between climate centers, transition widths and the relief associated with each region |
| `waterScale` | 0.75 | Horizontal scale of coastlines, lakes and rivers, including their banks |
| `formationScale` | 1.00 | Horizontal footprint and spacing of formations. Arches retain the template dimensions and scale only their spacing |

Each multiplier accepts 0.50 through 2.00 in steps of 0.01. A value of 0.50 halves distances along both axes. The length of a walk through a biome also depends on water and adjacent regions of the same type. Each biome's `regionSize` still adjusts its share of land relative to its neighbors. Plot size, bricks, buildings, vegetation templates and vertical measurements stay in the same units. Formation dimensions round to whole plots and leave room for linked channels, banks and outlets.

Use `World::configured(seed, pack)` to match new games. Use `World::with_scales(seed, pack, 2, scales)` for a custom `WorldScales` profile. The Rust example above uses `World::new`, which keeps all three scales at 1 for authored coordinates. Saves carry their own scale fields alongside the seed. Missing fields in a save mean 1. Changing the defaults leaves existing saves and authored tours in place.

## Coordinates and geometry

| Quantity | Unit and origin |
| --- | --- |
| Plot | Signed pair `[x,z]`, covering 8 × 8 studs |
| Chunk | 8 × 8 plots, ordered by increasing Z and then X |
| Placement | Minimum corner `[x,y,z]`, with X and Z in studs relative to the requested plot or chunk |
| Surface elevation and placement Y | Signed Quad layers relative to sea level, −32,748 to 32,787 for terrain |
| Terrain column boundaries | Unsigned Quad layers with bedrock at 0, sea at 32,748, street level at 32,768 and the sky limit at 65,535 |
| Vertical section | 96 Quad layers over one horizontal chunk, numbered from bedrock |

Use `chunk_of(plot)` for floor division across zero and `origin(chunk)` for its first plot. For example, plot `[-1,0]` lies at local X = 56 studs in chunk `[-1,0]`. Plot coordinates cover the full signed 32-bit range. Multiply the chunk coordinates by 64 using 64-bit arithmetic to recover absolute stud positions.

`sample` queries the surface. `plot` and `chunk` return exposed surface bricks and features. A flat plot above bedrock lists one 8 × 8 cap. At bedrock the surface has no underlying brick, so an empty plot exports zero parts. The engine represents the ground below as solid intervals. [Detailed shores](#detailed-shores) use 2 × 2 cells. Feature keys use signed plot coordinates and template part names, for example `tile/-1/0/cottage/foundation`. In a chunk, each `PlotInfo.part_count` gives the length of the next contiguous slice of `Chunk.parts`.

Buildings, shorelines and templates use the same [rectangle packer](../frustum-placement/src/merge.rs). It prefers large rectangles up to 8 × 8 studs. A building, scenery or shore brick may span plots in one chunk. Its minimum X and Z determine which plot owns, counts and exports it. Use `World::chunk` to get all the bricks covering a plot. Flat terrain and building foundations already use full 8 × 8 footprints.

Each single-plot template, including a tree, merges within its own plot so it can be edited independently. The world caches the merged placements on first use and shares them across world snapshots. Plot queries, close-up rendering and collision detection use the same pieces. The explorer and walking views share distant tree bounds and colors computed from the original branches, so merging cannot change the dominant foliage color. The original pack, its checksum and the authored placements returned by `Pack::resolve` and `Pack::preview` stay unchanged.

### World brick IDs

Use `chunk.bricks()` to iterate over `(&Placement, WorldBrickId)` pairs. `chunk.brick_ids()` provides exactly one ID per entry in `chunk.parts`, in the same order. For an individual owned placement, use `WorldBrickId::from_chunk(chunk.coord, part)` or `WorldBrickId::from_plot(plot_coord, part)` with the matching local coordinates. At bedrock, terrain faces retain their surface paint and a feature can start at absolute Y = 0. Implicit solid intervals have no brick placements.

`id.anchor()` returns world X and Z in studs and absolute Y in Quads as `(i64, u32, i64)` in XYZ order. For a door, the panel starts one Quad above the mounting origin, leaving the bottom layer for an optional threshold. Swinging the door preserves the installed direction and anchor. The full ID includes the rotated `brick_id` as a `u64`, written as a hexadecimal `brickId` string in JSON.

Plot and chunk exports reject repeated anchors regardless of design. Templates must have distinct anchors after expansion and after splitting at the requested site’s chunk boundaries. A split that causes a collision rules out only that alignment. Anchor checks do not test for arbitrary volume intersections. An ID describes a placement within one world revision. Moving or rotating a brick can change its ID, and replacing it with an identical brick at the same position can reuse it.

## Vertical terrain

`TerrainColumn` stores a top boundary and up to 32 cavities. A cavity removes solid ground between its `bottom` and `top` boundaries. Up to 32 separate water intervals can fill a cavity or sit above ground. Each interval includes its lower boundary and excludes its upper boundary. Each list must be sorted with a gap between successive intervals. Collision uses the resulting solid spans for floors and ceilings. Three Quad layers equal one stud.

Terrain edits, paving and building foundations use the same sea-relative range. All parts must fit between bedrock and the sky. Generation skips scenery that would exceed either boundary. The renderer uses the exposed faces of sparse columns for dry terrain outside the compact range of 1–240 Quads and for adjacent walls.

Use `World::terrain_at` to resolve the column at an X/Z stud coordinate. Use `World::edit_column` or the live `column` action to replace a plot and store the profile in the save. `World::terrain_section` samples a single vertical section and returns its occupancy and exposed faces. For example, a completely buried section has zero faces. A land biome can opt into seeded `cave`, `dry-basin` and [`lake`](../frustum-content/README.md#independent-lakes) formations in JSON. All use the same sparse terrain as column edits. Regenerating a chunk restores the profiles selected by its seed and pack.

### Individual brick removal

On foot, `World::mining_target` selects the first solid along the camera ray and checks visibility from the player’s eyes. A target with a `brick` contains the exact mounted `WorldBrickId` and an aim point in world studs, with Y relative to sea level. The outline uses the posed bounds, so swinging a door moves the outline while its identity stays fixed. Slopes use inclined faces for picking. Small details such as studs and curved edges use the collision body.

`mine_brick_for_player` checks the reach and first hit again and commits one removal. A failed commit restores the piece. Save files store the sorted IDs in `removed`. A removal matches the anchor and full design, including rotation. It remains effective if the same design returns at that anchor. Regenerating the owning chunk clears its removals.

Trees, building parts, paving, slopes, doors and individual packed shore courses can be mined. Adjacent pieces stay in place, even if they lose support. Ordinary ground uses mining cells. Mining exposed ground under a tree, building or paved surface leaves the original bricks in place. Exposed shoreline foundations and natural water beds use the same mining cells as ordinary ground. Water does not block the player's aim.

### Mining cells

`World::mine_cell(x, y, z)` removes the solid terrain in one 8 × 8 stud cell, up to 4 Quads deep. X and Z are signed world studs. Y is an absolute Quad layer above bedrock, from 0 through 65,534. Full bricks align to multiples of four Quads above bedrock. Any remaining surface layers are individually removable 8 × 8 Quad plates. For example, X = −1 selects studs −8 through −1. In a full brick, Y = 95 selects layers 92 through 95, even when the adjacent surface has a different height.

To dig from above, target the layer just below the current top. For a top of 32,767 the first three cuts each remove one plate, lowering the top to 32,766, then 32,765, then 32,764. The next cut removes a full brick down to 32,760. Mining a plate from the side leaves the plates above and below in place. Mining the lowest cell exposes the bedrock floor at zero. The topmost sky cell contains only three layers.

```rust,ignore
let top = world.terrain_at([x, z])?.top;
if let Some(y) = top.checked_sub(1) {
    let removed_quads = world.mine_cell(x, u32::from(y), z)?;
}
```

The result counts solid Quad layers removed. Repeating the operation or targeting existing air returns zero. Use `is_mined` to check the excavation bit and `restore_cell` to clear it. Existing caves and water remain in place. A surface cut lowers the terrain without changing the mounting height of features. The generator reconstructs that height from the plot before applying excavation masks, keeping each original `WorldBrickId` stable across saves. On a detailed shore, the original top of the shared foundation determines the plate and full brick boundaries. Individual packed pieces above that height use `mine_brick_for_player`. Restore the affected masks before replacing an excavated plot with a terrain or section edit. Regenerating a chunk clears its masks.

Each modified section stores 27 words of 64 bits (216 bytes). The first 24 record full bricks from the bottom up. The last three record individual plates from the bottom of each plot’s original partial surface cell, only in the section containing that surface. The optional `mined` array in a save encodes each mask as 432 hexadecimal characters to preserve all bits in JavaScript. Each word uses bit index `8 * local_plot_z + local_plot_x`. Empty sections disappear. Excavations consume no plot edits and can produce more than 32 cavities in a derived column. The authored column limits still apply to explicit replacements.

### Editing a section

Use `World::edit_section` to replace the contents of a box with air, solid terrain or water. This example cuts a passage 16 studs long, 8 studs wide and 6 studs high. Its floor is at absolute layer 28,800.

```rust
use frustum_world::{SectionEdit, TerrainFill, World};

fn cut_passage(world: &mut World) -> Result<usize, String> {
    world.edit_section(SectionEdit {
        chunk: [0, 0],
        section: 300,
        min: [0, 0, 0],
        max: [16, 18, 8],
        fill: TerrainFill::Air,
    })
}
```

Bounds are local XYZ coordinates, inclusive at `min` and exclusive at `max`. X and Z range from 0 to 64 studs in steps of 8. Y ranges from 0 to 96 Quads in steps of 1, except in section 682 where it ends at 63. Split passages at chunk or section boundaries. Removing the lowest layer exposes the bedrock floor at Y = 0.

The operation returns the number of changed plots. Each box is atomic. Only changed columns enter the existing save, subject to the 4,096-plot world limit and the interval limits above. A second edit to the same plot updates that column. Regenerating a chunk clears its edits. The existing `TerrainSection.modified` flag indicates a plot edit anywhere in the horizontal chunk.

A single-plot tree or other template can stay in place above a tunnel. Edits that would move that template or affect a building, multi-plot scenery, paving or reef are rejected. Subdivided shores have several heights in one plot and cannot be edited with this operation. Use [edit_section](../../mcp/README.md#explore-a-world) in a draft or send a `section` action in a live edit batch.

## Large scenery

`World::scenery_at(plot)` returns the same northwest anchor, template ID and size for every plot of a [large template](../frustum-content/README.md#large-scenery-templates). Generated sites require dry ground in one biome above beach height, with at most six Quad layers of relief. They avoid formations, special surfaces, building foundations and entrances, saved buildings and edits. The ground levels to the anchor height. Editing any part suppresses the entire generated site until the conflicting edit is removed.

`place_structure` uses the requested plot as the northwest anchor. It can span different land biomes and grades. An explicit site takes one save edit and reserves the entire rectangle. Replace or clear it at the anchor. Regenerating any intersecting chunk removes the whole placement.

The world caches terrain suitability separately from mutable reservations. It partitions the authored geometry once per template and chunk cut, keeping collision and stud coverage on every touched plot. Rectangular bricks and tiles split at chunk boundaries. Keep slopes and other indivisible parts within plot lines for maximum placement freedom. A cut through such a part skips a generated site or returns a placement error.

## Formations and surfaces

[Biome settings](../frustum-content/README.md#formations-and-surfaces) define the available formations. The pack resolves links by biome-local ID and precomputes each group's extent and seed value. The generator samples each profile in a rotated coordinate system shared across chunk boundaries. Linked shapes inherit the same center and orientation. Each affected plot reports its type in `formation` and its name in `formationId`. A cave also reports its surface landing in `caveEntrance`, as a world plot coordinate.

The terrain generator uses the local center elevation for mesas and terraces. Canyons and ravines cut into existing slopes. Ridges, cliffs and dunes add relief. An arch uses a multi-plot template for the span so players can pass underneath. Terrain edits suppress the arch as a whole. See the [seed 201 examples](../../client/README.md#find-terrain-formations).

Biome edges, shores and overrides can interrupt them. With the bundled pack and seed 17427, look at the crater at plot `[9,-10]`, the channel at `[7,-5]` and the lower basin at `[10,0]`. Each reports its own `formation` and the same `surfaceId` of `lava`.

The volcanic example has a crest at plot `[10,-18]` at layer 56. The crater floor supports lava tiles at layer 7, so the top of the lava is at layer 8. The 48-layer drop is 16 studs. Change `world.formations` in [volcanic.json](../../content/biomes/volcanic.json) to set `depth` independently of `rimHeight`.

On seed 80, [Glacier](../../content/biomes/glacier.json) has a frozen basin at plot `[12,1]` connected to a channel at `[12,-3]`. The player can spawn on the basin and walk north across the chunk boundary into the channel. Both shapes report `surfaceId` of `ice` and have no water volume.

A named surface adds a solid tile layer one Quad above the original terrain elevation. The player stands on this layer. The surface definition controls spawn eligibility, contact damage, particles and map color. Generated buildings skip these plots. Replacing the layer with ordinary terrain clears its effects. Regenerating the chunk restores them. Placing a registered surface template by hand activates its rules even outside its source biome.

## Water

`Surface.elevation` stays at zero for rivers, lakes and oceans. In `Plot`, `VisiblePlot` and `PlotInfo`, `basin` gives the water depth in Quad layers and an optional spring on the adjacent bank. A spring is `[dx, height, dz]` with offsets in plots and height in Quad layers. On flat plots the solid bed plate starts at `-depth - 1`. Its top supports any reef pieces. The fluid occupies the space between the bed and zero and has no solid brick at its surface.

The seed determines bed depth (2–54 layers), current direction and speed, beaches, sandbars and reef sites. Sandy beaches use the configured `beachBiome` ground, which defaults to desert in the bundled pack. The `beach` flag marks these dry plots without changing the underlying biome. Spring sheets are visual effects. Raising a wet plot removes its basin and reef, and editing a spring's bank closes the spring. The [water settings](../frustum-content/README.md#water-and-shorelines) control basins, shorelines and underwater templates.

### Flow after mining

The [multiplayer server](../frustum-server/README.md#flowing-water) runs `WaterSimulation`. Generated lakes, rivers and oceans and the water spans in authored columns supply water indefinitely. Committed excavations wake nearby cells. A cell covers 2 × 2 studs and tracks four individual Quad layers in one aligned course. A solid that overlaps any part of a cell blocks that layer. Water falls first, then spreads up to seven cells (14 studs) sideways across a supported surface. Falling into the next course renews that reach. Water cannot climb or pressurize a shaft. A disconnected stream drains.

`World::terrain_at`, `water_at` and player collision combine the original water and the moving water into continuous intervals. `flow_in_region` returns just the moving water for a square of chunks. Saves contain the excavations and the original water. On restart the server replays the cuts over successive water steps. Offline worlds keep their original water volumes.

### Detailed shores

Some unoccupied [shore plots](src/terrain/contours.rs) contain a mixture of land and water. The `shore` field on `Plot`, `VisiblePlot` and `PlotInfo` gives the finer terrain. Each of its 16 heights covers a 2 × 2 stud cell, ordered by increasing Z and then X. `shore.height_at([x, z])` takes absolute stud coordinates and returns the signed height in Quad layers. A positive height marks dry land. A negative height marks the bed of a water column extending to zero. Use `shore.kind` and `shore.water` for the water type and packed sRGB color.

With the bundled scales, plot `[0, -5]` of seed 201 straddles a lake shore. In the version 1 reef tour on seed 42, plot `[4, -8]` has a dry center and a submerged southern edge. `VisiblePlot.plates` groups equal-height cells into sampling rectangles for the minimap, picking and water. For a rectangle at local stud coordinates `(x, z)`, read the top from `shore.heights[(z / 2 * 4 + x / 2) as usize]` and the rotated footprint from the design ID.

The [layer generator](src/shore_layers.rs) starts each shore on a shared 8 × 8 support at `shore.base() - 1`. Removing a packed brick reveals just the studs it uncovered. Digging into the support lowers its deck or creates a cavity while leaving the other packed bricks in place. Full bricks go first and any remaining Quads go on top. At each height the generator groups compatible pieces by thickness, paint, direction and finish. It tries the largest rectangles first, up to 8 × 8 studs. If the new layout would take more pieces, it retries with joins that keep each input rectangle whole. This lets two 2 × 8 Quads form a 4 × 8 even when a larger rectangle elsewhere would leave extra fragments. The generator also tries strips along both axes and moves a seam only if this reduces the count. For example, a 6 × 4 plate with two 2 × 2 ends along one side can become a 2 × 8 strip and a 4 × 4 square. A brick can sit partly under a taller step. For example, the sand at Z = −42 on seed 201 uses a 2 × 8 Quad, a 2 × 6 Quad and a 2 × 2 Quad from bottom to top.

`World::plot` returns the pieces owned by the requested plot, including its 8 × 8 support. Use `World::shore_layers(chunk)?.owned(plot)` for the courses above a support. It reports plot-local X and Z and sea-relative Y in Quads. A brick is exposed if any part of its top is uncovered. Each chunk can be regenerated independently after a terrain edit. Buildings, paving, flat beds and features keep their level supports.

`World::sample` and the distant landscape keep the original plot-scale elevations and water classification. This preserves existing generation and placement rules. The controller checks each cell individually for ground contact, water depth and river flow.

### Stud coverage

[`World::stud_coverage_at(plot, &feature)`](src/studs.rs) checks the merged feature against its ground plate and the parts against one another. Each layer combines the solid contact areas of all opaque parts starting there. The renderer removes a stud only when its top deck meets one of those areas. Glass, the opening below an arch and the overhanging portion of an inverted slope leave studs visible. Repeated templates share the result. The world computes building contacts before splitting the layout into plots, so a cap in the next plot still hides the studs below it. Use `World::stud_coverage(&feature)` if the plot coordinate is unavailable.

In a part mask, bit `8 * dz + dx` marks a hidden stud relative to the minimum corner of the rotated footprint. The ground mask uses the plot corner. All bits set means no studs are visible. Pass `stud_rows(mask)` to `Brick::mesh_with_hidden_studs` to build the mesh. For a partially covered shore brick, `ShoreBrick.hidden_studs` includes the cells under taller steps across plot boundaries. The `exposed` flag is false for a fully covered shore brick.

The Wasm `read_scene_chunk` response can include `groundMask`, a fifth element on feature placements and a sixth on shore layers. The viewer passes these masks to `read_masked_mesh`. Hex strings preserve all 64 bits in JavaScript, and `"all"` marks full coverage. Physical placements in `read_chunk` remain unchanged.

## Walking terrain supports

The Wasm call `read_scene_chunk(cx, cz, overview)` includes an optional `wallBase` in walking mode. This is the absolute bottom of the visible terrain support in Quad layers. A missing value keeps the support down to bedrock. Explorer and map views pass `overview = true` to skip the neighbour checks. Entering Walk refreshes any cached overview chunks that need these measurements.

The walking cache tracks nearby edits, including anchors outside the chunk that affect large scenery. Editing the source of a waterfall can replace the adjacent pool with a contoured shore, changing the support depth on the far bank.

## Distant landscape

The walking viewer uses two visual layers outside its detailed 5 × 5 chunk window. Collision, picking and brick exports still use the local data.

### Brick pages

Chunk, section and page generation share the columns in each batch and sample one extra strip along each edge. For irregular views, reuse a single `world.terrain_sampler()` across calls to `plot` to share neighbours for the duration of a render. Drop the sampler before editing the world.

Distant pages use the first opening in each neighbouring column to decide how far a wall must extend. A dry cut beside a river exposes both the water and the rock below the riverbed. A cavity also keeps its own ceiling, even when all adjacent plots are solid.

Call `world.meshed_brick_page([cx, cz])?` with the northwest chunk of a 4 × 4 group. The [page generator](src/brick_page.rs) combines stacks into one column per plot and groups the foliage of seeded tall trees into tiers. The viewer caches pages and draws the chunks that intersect a 384-stud radius around the eye.

The [greedy mesher](src/brick_page/greedy.rs) works on the columns and rectangular bricks and tiles in buildings, paving and authored templates. It divides each chunk at the edges of these boxes. Where two solid cells meet, both internal faces disappear. On each plane, it joins exposed faces with the same direction, paint and material into rectangles. A chunk keeps its outer walls because its neighbors can unload independently. Edits and door changes rebuild the affected pages.

Slopes, arches, sparse vegetation and parts extending past a chunk edge retain individual instances. The generator also keeps ordinary boxes when the grid would exceed 262,144 cells, merging saves less than one third of the triangles, or the faces would exceed the page budget. A page exceeding 4 MiB even as ordinary instances returns an error so the viewer can keep the terrain there.

The little-endian page header has four u32 counts for designs, physical bricks, remaining instances and merged faces. It precedes the design, instance and face arrays in that order.

| Record | Layout |
| --- | --- |
| Design | One u64 brick ID. |
| Instance | Eleven f32 values for mesh index (0 for a box, otherwise a one-based design index), XYZ in studs relative to the page origin at Y = 0, XYZ scale, linear RGB and material (1 ground, 0 feature, negative for [special finishes](../frustum-renderer/README.md#metal-emission-and-transparency)). |
| Face | Three i16 coordinates for the minimum corner on the face, one u16 for ownership and orientation, two u16 spans, three sRGB bytes and a material byte (0 feature, 1 dry terrain, 2 ocean, 3 lake, 4 river). |

Swung doors carry their mounting chunk even when the open leaf extends outside that chunk. With `cell` the row-major chunk index, ordinary doors use `-(cell + 1)` and doors with special finishes use `material - (cell + 1) * 262144`. The renderer restores the finish before upload.

Faces use studs along X and Z and Quad layers along Y. The low three flag bits select −X, +X, −Y, +Y, −Z or +Z in order. The remaining bits give the chunk index with X increasing first. Faces are grouped by chunk. The spans follow the normal axis cyclically, so an X face stores Y and Z spans.

`world.brick_page` still supplies every box as an instance. Its header contains just the design and physical brick counts, followed by the same design and instance layouts. Both paths use the same world data.

### Terrain mesh

Call `let mut horizon = world.landscape();` once for a world snapshot, then `horizon.mesh([cx, cz])?` to cover 4,096 studs around a chunk. The snapshot shares its content pack and caches the current tiles. Create a fresh snapshot after changing the world. The viewer requests a new mesh after moving more than two chunks on either axis. Four extra chunks of coverage keep the previous one usable during generation.

The [generator](src/landscape.rs) starts with 8-stud plots, then groups them into 16, 32, 64 and 128-stud cells with distance. It favors high alpine samples to preserve peaks and lower terrain elsewhere to retain water channels. It merges adjacent matching tops, omits buried walls and closes tile edges down to sea level. The same seed, pack and available edits determine terrain, tree paints and building sites.

The returned bytes are a triangle list grouped by tile. Each 16-byte vertex carries three little-endian signed 16-bit positions (X and Z in relative studs, Y in Quad layers relative to street level), two signed bytes for the tile's chunk offsets from the center, three signed normalized normal bytes, one flag byte (2 for a tile spanning 2 × 2 chunks), three sRGB bytes and a surface code (0 ocean, 1 lake, 2 river, 3–9 surface emission levels 1–7, 255 ordinary land).

## Generated roads

[`World::configured`](../../content/world/generation.json) enables roads in new games. Main roads span four plots (32 studs) by default. Each side has a 12-stud lane and a 4-stud sidewalk. The dashed centre line sits inside the lanes. Two 6-stud vehicles centred in their lanes have a 6-stud gap between them and 3 studs of space to each curb on straight sections. Local streets span 8 studs and paths to building entrances span 4. Straight sections and bend approaches climb at most one Quad per 2-stud tread by default. Junctions and door landings are level. The generator combines neighbouring Quad tiles of equal height and colour within each plot. Lane markings and crossings replace the underlying asphalt so that the surface stays level.

The generator surveys 48 × 48 plot districts in 4 × 4 plot routing cells. Neighbours evaluate the same crossing sites and agree on a position and grade before either side draws tiles. Routes can cross [biome boundaries](../frustum-content/README.md#roads-between-buildings) and change finish along the way. A higher routing cost discourages a detour through that biome. Water, buildings, special surfaces and steep terrain constrain the available routes. Some buildings remain isolated where a path cannot reach a street.

Local streets and tight corners use a 16-stud centreline radius. On 32-stud main roads the generator checks for clear ground inside the turn and straight approaches on both sides.

- In open terrain, two 45° bends with 48-stud radii connect to a diagonal straight about 45 studs long.
- In mountain biomes with a positive `peakBoost`, on switchbacks and where the diagonal cannot fit, a single 90° turn uses a 48-stud radius.
- If the wider turn would cross a district edge, displace another feature or exceed the grade limit, the compact corner stays in place.

Both wide designs keep the two 12-stud lanes and 4-stud sidewalks. The lane centres follow radii of 42 and 54 studs. The approaches meet the original road at its existing grade and the middle of the turn stays level.

If the first dry route cannot meet the grade, a 32-stud main road can try a longer climb, a bridge across a sea-level river or lake, or a tunnel through a dry ridge. A switchback pairs two bends in the same direction with a climb of at least five Quads between them. Chevron signs show the turn. Bridges and tunnels run straight and level for up to 160 studs inside one district. The banks and portals connect to dry land. A bridge leaves the channel open under the deck. Both traffic lanes have 8 full bricks (32 Quads, or 10⅔ studs) of clearance beneath the tunnel lights and 11 studs beneath the bare ceiling.

Roundabouts span 64 × 64 studs (8 × 8 plots). The generator looks for interior junctions with at least three 32-stud roads and straight approaches. Each approach gives 16 studs to the level circle and keeps its original lane width. If the circle would interfere with another road, a building or water, or the remaining approaches would be too steep, the junction keeps its original shape.

Traffic enters on the right, yields and travels counterclockwise on a 17-stud radius around a raised, 16-stud-wide planted island. [Road settings](../frustum-content/README.md#roads-between-buildings) control the structures, lamps and signs. Try the [road tours](../../docs/world-tours.md) on seed 201.

On straight main roads, streetlights alternate between sidewalks every 32 studs. A wide 90° turn has three lamps and a pair of 45° bends has four. Switchback chevrons share the approach poles. Junctions keep a lamp on each eligible approach.

Use `World::paving_at(plot)` to identify a street or path and `World::visible_plot(plot)?.feature()` to read the tiles. Two plots with the same feature ID can have different pieces. Editing a plot or removing a tile leaves the surrounding route in place. Regenerating the chunk restores its original streets. Saves record the road settings and individual edits. `World::new` and authored saves without road settings keep generated roads disabled.

For bridges and tunnels, use the plot's `feature_y` as the mount for brick offsets. The surface elevation describes the outdoor terrain. `World::terrain_at` returns the water or tunnel cavity independently of the bricks.

### Vehicle routes

`World::vehicle_route(from, to)` takes two signed plot coordinates. It follows connected streets across district boundaries, snaps the trip to right-hand lane centres and returns a distance in studs, 3D waypoints in world studs and manoeuvres indexed by their first waypoint. Each step identifies the northwest plot of its routing cell and flags bridges, tunnels and switchbacks. A wide bend counts as one manoeuvre at the original corner cell. The waypoints follow the paved lanes across all the cells it occupies. Damage to paving anywhere on the bend closes the entire turn. A* searches at most 256 routing cells. Footpaths, disconnected roads and cells with damaged paving or overwritten road plots are unavailable. Planning is advisory and does not simulate vehicles or moving obstacles.

## Generated buildings

Every biome selects [building templates](../frustum-content/README.md#building-templates) through its top-level `buildings` list. All generated buildings use the same plot ownership, collision checks, editing and save format. Use `World::building_at` on any plot of a building and `World::building_size` to get its dimensions after rotation.

- **Weighted entries** use `buildingChance` from 0 to 100. [Grassland](../../content/biomes/grassland.json) considers 48% of eligible cells and draws from three house designs and a shop. [Glacier](../../content/biomes/glacier.json) uses a refuge defined brick by brick. The seed determines the position and rotation. The shared cell grid starts at 8 × 8 plots and grows in whole chunks to accommodate the largest repeating design, its blending area and a two-plot approach. Generator 2 can shift it by half a chunk on either axis.
- **Entries with `maxInstances`** use a bounded search in generator 2. The survey works outwards from spawn through a radius of 96 chunks. Sites face south, align to chunks and must fit entirely inside the selected dry biome. Each template has a separate limit in each biome. Capped entries leave the weighted grid spacing unchanged.

The survey rejects water, obstructed approaches, unsuitable relief and overlapping sites. [Placement settings](../frustum-content/README.md#instance-limits-and-placement) control grading. A 3 × 3 plot house, a 3 × 2 shop and a 2 × 2 tower use the default six-Quad elevation allowance. Explicit models can span up to 128 × 128 plots. The northwest plot determines the owning cell and the generated ID `home-<cellX>x<cellZ>`.

Large buildings use plot-sized roof silhouettes on the horizon. A part belongs to the plot containing its minimum corner. Large rectangular decks split at chunk boundaries and into pieces no larger than 8 × 8 studs. Shaped parts such as roofs stay intact across seams. Collision queries include incoming parts from neighboring plots and chunks. To export a whole building, include all its owning chunks.

The [house plan](../frustum-architecture/README.md#house-styles) generates the furnishings along with the shell. Walk straight between the bookcase and sofa to the kitchen or move left just inside the entrance to climb the stairs. The landing leads to a bedroom and bathroom. The furniture rotates with the house, uses the same collision checks as other bricks and takes no extra space in the save.

Generated buildings take no save slots until modified. Changing a door stores the plan, and returning it to its original state frees the slot. An edit on an unmodified site replaces the entire generated building. To clear a saved building, use `remove_building` first. Removing a generated building leaves one terrain edit to keep the site clear. Regenerating that chunk restores the original building.

### Minas Tirith in Alpine

[Alpine](../../content/biomes/alpine.json) requests a maximum of one [Minas Tirith](../../content/templates/minas-tirith.json). Its [offline generator](../../tools/buildings/minas-tirith/README.md#multiplayer-blueprint) creates a 404 × 310 stud model. The game infers a 51 × 39 plot footprint and blends the occupied plots into the hills over three plots. The city shares the same creation and removal rules as other generated buildings.

Use **? → View Minas Tirith** to move the explorer camera to the approach. On seed 201 the bundled scales place it at `[-386, -689]`. With all scales set to 1 it is at `[-42, 215]`. Walk north through the Great Gate and turn east to climb the outer wall. In multiplayer, the camera shortcut leaves the player in place. For a local test near the gate, start a separate server with `--db :memory: --seed 201 --spawn -3086 -5508`.

`World::building_destinations()` returns the template ID and approach plot for each active capped building. The help menu uses these locations. If an edit suppresses a building, the server includes the conflict in streamed snapshots so all clients agree on its absence.

## Multi-plot construction

Use [Frustum architecture](../frustum-architecture/README.md) to create a full-size building and `World::pave` to connect its entrance to the street. This sample house crosses the boundaries of four chunks.

```rust
use frustum_world::{Paving, Plan, Structure, World};

fn build(world: &mut World) -> Result<(), String> {
    world.place_building(Structure {
        id: "harbor-house".into(),
        template: None,
        plot: [-1, -1],
        elevation: 9,
        plan: Plan::default(),
    })?;
    world.pave([-5, 3], [5, 3], 9, Paving::Road)?;
    world.pave([0, 2], [0, 3], 9, Paving::Path)?;
    assert_eq!(world.building_size("harbor-house"), Some([3, 3]));
    assert_eq!(world.building_at([1, 1]).unwrap().id, "harbor-house");
    Ok(())
}
```

The anchor is the northwest plot of the rotated footprint. A building levels the site, covers any water and replaces generated vegetation. It reserves every plot, including those in adjacent chunks. The world rejects any overlap with another saved building or an explicit plot edit before changing the site. Reuse an ID to relocate a building or change its plan. `remove_building` restores the generated terrain. Regenerating a chunk also removes whole buildings touching it.

At seed 201 in version 2 with all scales set to 1, the house stair at X = −89, Z = 18 uses one 4 × 4 Full brick across the X = −88 plot boundary. Plot `[-12, 2]` owns the brick. Both plots index the whole brick for collision queries, so a player or camera can approach from either side. A query spanning both plots sees it once. At a chunk boundary the generator keeps separate pieces so either chunk can unload.

An outward-opening door can reach 2.35 studs into the next plot. Opening it checks the full swing against surrounding solids, including terrain and other doors across chunk boundaries. At threshold height the panel clears a smooth tile. For studded surfaces the swing checks each stud’s square base in its rotated position, including partial rows on slopes and corners. For a ramp, corner or ridge tile it checks only the part that reaches the panel, including the underside of an inverted slope. A blocked request leaves the entrance unchanged. Close the door before placing an obstacle in its path. Loading an older save closes any obstructed leaves and keeps their designs, handles and swing directions. A multiplayer region uses the poses checked by the server, since the region can omit neighbouring edits.

A street is an inclusive strip between two plots sharing X or Z. Each paving pattern adds one Quad above the chosen elevation. Join several strips at a common endpoint to turn a corner. An intersection takes the latest paving. The entire edit fails if part of the street crosses a saved building.

[Harbor Row](../../content/world/harbor.json) is a complete JSON example with three palettes, connected paths, a public square and a walkway across the water. Use the same save with the browser or the [MCP tools](../../mcp/README.md#explore-a-world).

## Walking through a world

`World::spawn_player` chooses a clear, dry location near an absolute X/Z position in **studs**. New starts avoid both swing directions of doors in generated and saved buildings. An existing respawn point only needs clearance in the closed and both open positions. If the requested position is underwater or occupied, the search checks up to 128 plots outward and tests at most 4,096 candidates. A failed search returns an error.

```rust
use frustum_world::{Input, World};

fn move_north(world: &World) -> Result<[f64; 3], String> {
    let mut player = world.spawn_player([4., 4.])?;
    let north = Input { movement: [0., -1.], ..Input::default() };
    for _ in 0..60 {
        player.step(world, north);
    }
    Ok(player.state().position)
}
```

The [browser controls](src/controls.rs) combine keyboard and joystick axes, normalize diagonal movement and rotate it by the camera yaw. `walk_input` returns the movement, jump and sprint flags with the number of physics ticks due. A quick jump tap stays queued until the next tick. The offline client calls `step_player` with that batch. The multiplayer client sends the same input to the server, which keeps its own clock. The browser also runs [local prediction](src/prediction.rs) with the same controller. `reconcile_player` restores the latest server state and replays unconfirmed ticks. `predict_player` advances the local player until the next snapshot, with a 24-tick limit. Small corrections ease the displayed position only.

The [physics controller](../frustum-physics/README.md) reads nearby columns and feature bricks without building a chunk or mesh. It converts terrain elevations from Quad layers to studs (Y = elevation / 3). Each dry column has one solid body. Feature pieces use individual axis-aligned bounds with the correct rotated footprint. Players walk on a continuous incline along building stairs. On Slopes, Convex Corners, Inner Corners and Ridge Tiles, their feet follow the highest point under their circular footprint. This leaves headroom under a lintel when only the low end of a ramp reaches the doorway. Players still use solid boxes for arches and inverted parts. Cameras use individual brick boxes for all shapes. The signed grid boundary is solid.

Player and camera collision checks ignore individual studs. The existing player contact pass also reports a visual `soleLift` in studs. The browser and MCP draw the boots 0.22 studs above studded decks and stair flights, and flush with smooth tiles and inclined faces. Flat studded rows on slopes have the same lift as a brick.

Use `nearby_door` to find an entrance and `use_door(&player)` to toggle it during play. On a double entrance, `use_door_leaf(&player, DoorLeaf::Right, false)` operates only the right leaf as seen from outside. On a single door, use `DoorLeaf::Both` for the whole entrance. Doors open away from the player by default. Pass `true` for the final argument to pull. Each [door](../frustum-architecture/README.md#doors) keeps its mounting ID and position even when its visible mesh and collider swing across a plot boundary. The interaction checks the full arc of each moving leaf against the player on opening and closing. A blocked leaf can move once the player steps clear. After editor changes, spawn a fresh player. The [camera library](../frustum-camera/README.md) uses the same scene for line-of-sight queries.

World saves include terrain, paving, building plans and door states. Player and camera state are local. The offline [MCP tools](../../mcp/README.md#explore-a-world) and browser each keep a separate player. For shared play, [frustum-server](../frustum-server/README.md) runs the controller for each guest and stores checkpoints separately in SQLite.

## Generation and edits

`World::new` creates a version 2 world. To reproduce version 1 terrain for a seed, use `World::new_with_version(seed, pack, 1)`. `World::restore` reads the generator version from the save before applying edits. Share the generator version and content pack along with a seed so other players can visit the same locations.

[Version 2](src/terrain/regions.rs) places climate centers about 1,070 studs apart and warps their boundaries with two scales of noise. With the bundled settings, neighboring biomes share ground colors and vegetation across a band roughly 160 studs wide. Each plot keeps a single biome ID. Cold regions lift connected mountain ridges and keep snow across the valleys between peaks. The optional biome setting `world.peakBoost` raises high ground above layer 80. The extra height tapers toward neighboring biomes with a lower boost. For capped buildings, the survey checks the underlying slope and grades the foundation to meet the final entrance height. Large ocean and lake basins retain 2 × 2 stud detail along the shore. A deterministic translation seeks dry starting ground without moving individual shorelines.

Both versions use integer coordinates. A plot uses the same inputs regardless of which neighboring chunks have loaded. The pack supplies all [biome IDs and settings](../frustum-content/README.md#world-biome-settings), including ground Brick IDs, climate ranges, terrain variation and weighted templates. A template can supply explicit parts with hexadecimal `brickId` values or name a building generator. Explicit parts can also reference other templates by name. One biome defines `world.water` for all water types. A land template starts at Y = 0 and occupies either one plot or a [larger site](#large-scenery).

A terrain edit replaces the ground profile and clears the previous feature. Raising water creates the configured `reclaimedLand` biome. Placing a structure replaces the feature and preserves the anchor height. A world accepts up to 4,096 edited plots and 128 saved building plans. The 100,000-part chunk budget allows up to 1,561 feature parts per flat plot alongside its surface cap. Use `validate_world` through MCP to check stud connections and collisions on plots and across whole buildings and scenery sites.

Serialize `World::changes()` with Serde and keep the original FRCP pack. The document stores the seed, generator version, content checksum and sorted plot overrides and building plans. Existing version 1 saves without buildings or paving remain readable. Restore checks compatibility before accepting any edits. The checksum detects accidental mismatches. Use trusted packs. Changes stay in memory until the caller saves them. The [multiplayer server](../frustum-server/README.md) uses `WorldAction` to validate and apply [live edits from MCP](../../mcp/README.md#edit-a-live-multiplayer-world).

### Pack checksums

`World::restore` requires the pack checksum recorded in the save. Changing a biome or template changes the pack. Start a fresh world after changing content or migrate a copy of the save explicitly. See [Upgrade a library](../frustum-content/README.md#upgrade-a-library) for rebuilding old definitions.
