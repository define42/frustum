# Frustum content

`frustum-content` is a Rust crate in the Frustum workspace. A **registry** loads working definitions, checks references and expands templates once. A **pack** stores the resulting brick placements and biome rules in a single binary file. A game can load the pack once and use it across many regions.

[Default game library](../../content/) · [Template fixtures](../../tests/fixtures/content/templates/) · [JSON Schema](asset.schema.json) · [MCP calls](../../mcp/README.md#manage-a-content-library) · [Rust region example](examples/region.rs)

For generated worlds, the [rectangle packer](../frustum-placement/src/merge.rs) considers the largest filled rectangles first, up to 8 × 8 studs. It combines bricks or tiles that share a layer, shape, height, color and finish. When joining whole pieces, the northwest placement keeps its key and orientation. The authored definitions and compiled pack stay intact.

- `merge_bricks` works within each 8 × 8 plot. Fully covered bricks stay separate from exposed bricks so the viewer can skip hidden studs. The coverage test uses the same rotated contact cells as the renderer, including the solid rear of an inverted slope.
- `merge_chunk_bricks` can join pieces across plot edges within a 64 × 64 stud chunk. Pass a chunk corner in the same X/Z coordinates as the placements and a predicate for protected parts. The world computes coverage per stud after merging.
- `repack_chunk_bricks` first joins whole opaque pieces and then tries moving the joints in matching courses. For example, a 4 + 8 + 4 stud run can become 8 + 8. The [second pass](../frustum-placement/src/merge/repack.rs) tries bands along both axes and changes the layout only when it needs fewer pieces. It requires a supporting stud on a flat brick for each replacement above the base. Use it for generated buildings before assigning instance IDs. A key can move with a new joint.
- `pack_cells` lays out each shoreline layer from a mask of 2 × 2 stud cells. If that increases the piece count, `join_cells` finds joins that preserve whole input rectangles. For stepped edges, `sweep_cells` uses the same strip algorithm as buildings along either axis. The shoreline generator keeps a new layout only when it saves pieces.

## Try the default game library

Use a current stable Rust toolchain from the repository root. Copy `content/` to a new directory under `target` so you can edit the copy without changing the game.

```sh
mkdir -p target
cp -R content target/my-library
cargo run --locked -p frustum-content -- check target/my-library
cargo run --locked -p frustum-content -- compile target/my-library target/my-region.frcp
cargo run --locked -p frustum-content --example region -- target/my-region.frcp 102 > target/region.json
cargo run --locked --example tree -- --input target/region.json --out target/region.glb
```

Open `target/region.html` offline to orbit the model or inspect one layer at a time. The example uses a 12 × 12 area starting at plot `[-6,-6]`. Try replacing seed 102 with another seed using the same pack. After changing definitions, compile to a fresh filename.

The illustration below shows a custom library that uses the [template fixtures](../../tests/fixtures/content/templates/).

[![Snow, forest and desert generated from a custom library](../../docs/content-region.png)](../../docs/content-region.png)

## Edit through MCP

Build the [Frustum MCP server](../../mcp/README.md#connect-a-client) and add `--content-dir` followed by the absolute path to `target/my-library` in your client's server arguments. Without this option, content tools are disabled. An empty directory starts a new library.

| Task | Tool | Arguments |
| --- | --- | --- |
| Browse definitions | `list_content` | `{}` |
| Read a nested template | `get_content` | `{"id":"tall-snow-fir"}` |
| Render the ice arch | `preview_template` | `{"id":"glacier-arch"}` |
| Render one biome | `preview_biome` | `{"id":"forest","size":[3,3]}` |
| Preview a 12 × 12 region | `preview_region` | `{"seed":102,"origin":[-6,-6],"size":[12,12],"camera":{"width":1000,"height":750,"pitch":29,"yaw":32}}` |
| Add one tree to the current model | `insert_content` | `{"id":"tall-snow-fir","name":"tree","at":[0,0,0]}` |

Use `get_content_schema` for the file format. Check a proposed change with `validate_content` and an `asset`. Save with `create_content` or `update_content`. An update requires the previous `expectedVersion` and a higher `asset.version`. MCP writes revalidate the library, including dependants, and update the working registry immediately. After editing files directly, call `reload_content`. A failed reload keeps the last valid registry in memory.

Previews check grid connectivity and collisions independently of file validation. Each plot has a separate base plate, so separate components are expected. The preview PNG budget is one million triangles. Try a smaller region for detailed templates. The library, pack, MCP previews and inserted groups preserve all six material codes from each brick ID.

## Author a definition

Each JSON file contains one definition. The directory matches its kind and the filename matches its ID. All kinds share one namespace. IDs and local keys start with a lowercase ASCII letter, then use lowercase letters, digits, hyphens or underscores, up to 64 characters. Reserved device names are excluded. Each definition has its own positive integer version.

| File | Contents |
| --- | --- |
| [templates/pine.json](../../tests/fixtures/content/templates/pine.json) | Inline Brick IDs with stable keys, grid coordinates and optional rotations. |
| [templates/snow-pine.json](../../tests/fixtures/content/templates/snow-pine.json) | A nested pine with a separate cap. |
| [templates/house-classic.json](../../content/templates/house-classic.json) | A building generator with a palette and door choices. |
| [templates/minas-tirith.json](../../content/templates/minas-tirith.json) | A compressed model with a south entrance and foundation settings. |
| [biomes/forest.json](../../content/biomes/forest.json) | A ground brick, climate ranges, density and weighted template choices. |

Each part has exactly one source. Use `brickId` for a brick or `asset` for another template. Both `brickId` and the biome’s `ground` field hold a [Frustum design ID](../../docs/brick-id.md) as a quoted `0x` followed by 16 hexadecimal digits, such as `"0x17300001E995B4E7"`. The string preserves all 64 bits in JavaScript. JSON numbers are rejected.

The snow pine adds a single brick to the [pine fixture](../../tests/fixtures/content/templates/pine.json). The default game library has its own [pine](../../content/templates/pine.json) with different dimensions.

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
- A biome uses a studded 8 × 8 Quad ground brick. Land templates start at Y = 0.
- Automatic selection uses temperature in °C from −50 to 50 and moisture in percent from 0 to 100. The closest climate range wins. Ties use higher `world.priority`, then distance to the range center, then asset ID. A fixed seed and world plot coordinates produce the same features across adjacent or overlapping requests.

The native loader accepts 10,000 definitions, 16 MiB per file and 64 MiB total. Expansion allows 32 template levels, 100,000 parts per template or region and 500,000 cached placements across the registry. A region covers 1–16 plots on each axis. These limits apply to the content library independently of the model editor.

### Building templates

Give each template one source. Choose a nonempty `parts` list, a `generator` or `"blueprint": true`. For example, [Glacier's refuge](../../content/templates/glacier-refuge.json) defines the bricks individually. [Grassland's classic house](../../content/templates/house-classic.json) uses the [architecture generator](../frustum-architecture/README.md).

```json
{
  "kind": "template",
  "id": "house-classic",
  "version": 1,
  "generator": {
    "type": "house",
    "palette": "classic",
    "doorDesigns": [0, 1, 2, 3, 4]
  }
}
```

Choose `house`, `shop` or `tower` for `type` and `classic` (default), `coastal` or `orchard` for `palette`. The optional `doorDesigns` list takes 1–64 entries. Indices 0–4 select Classic, Panelled, French, Porthole and Cottage. World generator 2 selects each design with equal probability by default. Repeat an index to increase its weight. Static previews and world generator 1 use the first design.

For a building made from parts, face the entrance south (+Z). It can have an open passage, one [door](../../docs/brick-id.md#door-ids) or a pair of adjacent doors. Use direction 0 for a left hinge and 2 for a right hinge. Place a double entrance’s right leaf four studs east of its left leaf at the same Y and Z. The engine infers the footprint from the resolved geometry and rounds it up to whole plots. Each axis can span up to 128 plots (1,024 studs).

Save the template under `templates/<id>.json`. For repeated buildings, add the template ID and a positive integer weight (default 1) to the biome’s `buildings` list and set `buildingChance`. For example, [Grassland](../../content/biomes/grassland.json) tries a building in 48% of eligible 8 × 8 plot cells. Its three house weights add up to 90 and its shop weight is 10, so one in ten attempts selects a shop. [Site checks](../frustum-world/README.md#generated-buildings) can still rule out an attempt.

#### Instance limits and placement

For a fixed upper limit, use `maxInstances` in the same list. [Alpine](../../content/biomes/alpine.json) requests one city with this fragment.

```json
{
  "buildings": [
    {"template": "minas-tirith", "maxInstances": 1}
  ]
}
```

Generator 2 surveys suitable sites independently of `buildingChance`. The cap is 1–64 instances per template in that biome across the whole world. Fewer can appear if there is insufficient space. You can mix capped entries and weighted entries in a biome. Use each capped template only once in the list and omit its weight.

The [city template](../../content/templates/minas-tirith.json) defines the model and its terrain requirements.

```json
{
  "kind": "template",
  "id": "minas-tirith",
  "version": 1,
  "blueprint": true,
  "placement": {
    "entranceX": -26,
    "maxElevationDifference": 48,
    "flattenTerrain": true,
    "blendRadius": 3
  }
}
```

| Template placement field | Effect |
| --- | --- |
| `entranceX` | X in authored studs for an open passage on the south edge. The default is the center. A modeled door determines its own entrance. |
| `maxElevationDifference` | Maximum difference in Quad layers from the entrance grade, default 6. The survey for capped buildings measures base relief before peak boosts. |
| `flattenTerrain` | Defaults to true. False requires an already level site at the final entrance height. |
| `blendRadius` | Blend the occupied plots into the hills over 0–16 surrounding plots, default 0. |

With `"blueprint": true`, put a gzip-compressed Frustum v1 model beside the definition as `templates/<id>.json.gz`. It must contain resolved `parts` without editable groups or minifigures. The lowest part becomes Y = 0. The loader checks both compressed and expanded sizes against the 16 MiB file limit. The compiled pack contains all geometry, so the game needs no external model file or build script.

### Roads between buildings

The [world generation profile](../../content/world/generation.json) enables generated roads for new games. Each land biome that allows roads adds a top-level `roads` object alongside `buildings`. For example, [Grassland](../../content/biomes/grassland.json) requests asphalt and connections to building entrances.

```json
{
  "roads": {
    "style": "asphalt",
    "routingCost": 1,
    "connectBuildings": true
  }
}
```

Choose `asphalt`, `gravel`, `sandstone`, `cobblestone`, `snow` or `basalt` for the Quad tile finish. A lower integer `routingCost` (1–100) makes a route through that biome more attractive. Set `connectBuildings` to `false` to allow routes through a biome without requesting paths to its buildings. Omit `roads` to exclude a biome from routing. Water biomes cannot define roads.

The world profile controls widths on both sides of each biome boundary. `mainRoadWidth` accepts 8, 16, 24 or 32 studs including sidewalks. The default 32-stud street has two 12-stud lanes and 4-stud sidewalks. A 24-stud street has two 8-stud lanes and the same sidewalks. A 16-stud street has two 6-stud lanes and 2-stud sidewalks. An 8-stud street omits sidewalks. A local street is 8 studs wide (`localRoadWidth` of 8). Set `pathWidth` to 2, 4, 6 or 8 studs and `maxStepHeight` to 1–3 Quad layers. Enable `mergeFlatTiles` to combine adjacent tiles of the same height and finish. Saved worlds carry their own settings. An omitted `roads` field in a save leaves generated roads off.

The following switches belong in the world profile's `roads` object. All six default to `true` when roads are enabled.

| Setting | Effect |
| --- | --- |
| `bridges` | Allow level crossings over sea-level rivers and lakes. |
| `switchbacks` | Let the route climb steeper slopes by turning back on itself. |
| `roundabouts` | Place 64 × 64-stud roundabouts at junctions with at least three full-width approaches and enough clear space. |
| `tunnels` | Allow level passages through dry ridges. |
| `streetlights` | Add roadside lamps, bridge lights and tunnel lighting. |
| `signs` | Add yield signs, bend chevrons, junction and dead-end signs. |

The first four features require 32-stud main roads. Roadside lights and signs need at least a 24-stud street. The [route generator](../frustum-world/README.md#generated-roads) chooses crossings between dry approaches. A river or lake can pass under a bridge without having a road style.

### Large scenery templates

Add a template to `scenery`, for example `{"template":"glacier-arch","weight":4}` in [Glacier](../../content/biomes/glacier.json). The engine resolves all nested parts and rotations, rounds the bounds up to whole plots and centers the result. The [ice arch](../../content/templates/glacier-arch.json) fills 24 × 16 studs, or 3 × 2 plots. The limit is 32 × 32 studs (4 × 4 plots). Underwater decorations and surface decks still occupy one plot.

Each 5 × 5 plot cell gets one chance at a large site. The seed determines the template and its position inside the cell. Single-plot scenery uses a separate draw on each plot. Both use `sceneryChance`, with weights relative to other entries in the same size class.

`sample_plot` returns the single-plot choices. Use `Pack::scenery_at` for a proposed site. A flat preview includes whole sites contained in the preview and biome. Try `preview_biome` with `{"id":"glacier","seed":80,"origin":[-10,20],"size":[5,5]}`. The [world generator](../frustum-world/README.md#large-scenery) also checks terrain, reservations and chunk boundaries.

## World biome settings

Frustum World discovers biome IDs in the pack. A playable world needs at least one land biome and exactly one biome with `world.water`. The library also accepts standalone assets for editing and flat previews. The default game library includes [six land biomes and one water biome](../../content/biomes/).

To add another biome, save the following as `biomes/jungle.json` in a copy of the bundled library, or send the object as `asset` to MCP `create_content`. The new biome wins the warm, wet part of the existing forest range. The ground ID stays a string so JavaScript preserves all 64 bits.

```json
{
  "kind": "biome",
  "id": "jungle",
  "version": 1,
  "ground": "0x1730000159D3B4E7",
  "temperature": [22, 32],
  "moisture": [49, 63],
  "density": 70,
  "vegetation": [{"template": "tall-oak", "weight": 3}, {"template": "hazel-bush", "weight": 1}],
  "sceneryChance": 5,
  "scenery": [{"template": "fieldstones", "weight": 1}],
  "buildingChance": 8,
  "buildings": [{"template": "house-coastal", "weight": 2}, {"template": "house-orchard", "weight": 1}],
  "world": {
    "priority": 1,
    "mapColor": [17, 88, 45],
    "regionSize": 110,
    "transitionWidth": 14,
    "elevationOffset": 2,
    "roughness": 120,
    "greenTint": true
  }
}
```

The three template lists use independent percentages from 0 to 100. Weights must be positive integers. A zero chance disables weighted draws. Capped buildings remain eligible. If a plant and a rock both qualify for a plot, the rock takes priority.

| Category | Placement |
| --- | --- |
| `vegetation` | `density` per plot for plants that fit within 8 × 8 studs, including trees and flowers. |
| `scenery` | `sceneryChance` per plot for rocks and per 5 × 5 cell for [large scenery](#large-scenery-templates). Defaults to 0. |
| `buildings` | `buildingChance` per cell for weighted [building templates](#building-templates), default 0. Use [instance limits](#instance-limits-and-placement) for a bounded count. |
| `world.formations` | `world.formationChance` per cell of each independent [terrain rule](#formations-and-surfaces), including arches. Defaults to 100. |

All land settings in `world` are optional. Generator 2 samples regional centers from −7 to 32 °C and 10 to 63% moisture. Choose ranges that intersect those values. A biome might be far from the spawn point for a given seed. Generator 1 samples a local climate for each plot. With the bundled library and the example above, try generator 2, seed 42, plot `[-52,-22]` to visit the jungle.

| Field | Effect |
| --- | --- |
| `priority` | Signed integer from −32768 to 32767, default 0. Higher values win equal climate distances. |
| `mapColor` | Three RGB bytes for the radar and MCP overview before shading. Defaults to the ground color. |
| `regionSize` | Relative influence on neighboring regions in generator 2, from 50 to 150. Default 100. Increasing every region equally leaves their relative sizes unchanged. |
| `transitionWidth` | Half-width of the generator 2 ground and vegetation blend in grid units of roughly 3.58 studs. Range 0–60, default 22. Adjacent regions average their widths. Zero on either side makes the boundary sharp. |
| `elevationOffset`, `roughness` | Add −32,768 to 32,767 Quads to street level and scale relief by 0–400%. Defaults are 0 and 100. With zero roughness and no boost, the regional inland plateau is at absolute height `32768 + elevationOffset`. Shorelines taper to meet the water. |
| `peakBoost` | Add 0–32,643 Quad layers to summits, up to the sky limit. The default is 0. The lift increases linearly from zero at base layer 80 to the full amount at 144. The generator applies it after shore shaping and before formations. Alpine uses 72 (24 studs) and Glacier uses 64 (21⅓ studs). |
| `greenTint`, `preservePeaks` | Enable greener ground variation or preserve peaks on the horizon. Both default to false. |

### Adaptive terrain smoothing

Add this fragment to a land biome’s `world` object to turn elevation changes into steps. Smoothing defaults to off. Each biome can use different settings.

```json
{
  "roughness": 400,
  "terrainSmoothing": {
    "enabled": true,
    "maxStepHeight": 3,
    "minPlateSize": 2,
    "mergeFlatPlates": true
  }
}
```

- `maxStepHeight` limits the rise between adjacent cells across smoothed plots and chunk boundaries in Quads (1–255, default 3). The walking controller can climb up to 6 Quads per step.
- `minPlateSize` sets the smallest plate edge in studs. Choose 2 (default) for four steps per axis, 4 for two, or 8 to retain whole plots.
- `mergeFlatPlates` defaults to true. Equal-height cells share rectangular plates. Set it to false to keep separate cells on slopes. Level plots always keep one 8×8 top.

The generator starts with large plates on gentle ground and interpolates steeper slopes. When a rise needs more steps than one plot can hold, it lowers the uphill cells across as many plots as needed. Equal-height cells can still share a plate. Trees and plants move with their supporting cells. Adjacent smoothed biomes use the smaller step limit at their boundary.

The limit applies to continuous smoothed land. Shores, water, caves, buildings and their entrances, multi-plot scenery, explicit edits and unsmoothed biomes keep their own heights, so transitions to those surfaces can be steeper. Use `World::terrain_at` for the height under a particular stud. `World::sample` retains the coarse plot elevation.

### Formations and surfaces

In a land biome, put terrain shapes in `world.formations` and name the material on each shape in `world.surfaces`. Omit `surface` to sculpt the ground alone. This fragment of the [volcanic biome](../../content/biomes/volcanic.json) goes inside `world`.

```json
{
  "elevationOffset": 12,
  "formationChance": 100,
  "formations": [
    {"type": "crater", "spacing": 44, "radius": 16, "rimHeight": 24, "depth": 48, "surface": "lava"},
    {"type": "channel", "source": "crater", "length": 13, "width": 3, "surface": "lava"},
    {"type": "basin", "source": "channel", "radius": 2, "surface": "lava"}
  ],
  "surfaces": {
    "lava": {
      "templates": ["lava-pool", "lava-vent", "lava-flow", "lava-stream"],
      "mapColor": [255, 114, 13],
      "damagePerSecond": 60,
      "allowSpawn": false,
      "particles": [
        {"shape": "mist", "color": "#534A4E", "size": 0.38, "growth": 7, "density": 0.16, "velocity": [0.75, 2.4, 0.26], "wind": 1, "lifetime": 5, "opacity": 0.52, "spread": 0.35},
        {"shape": "mist", "color": "#F0E8DA", "size": 0.26, "growth": 7, "density": 0.22, "velocity": [1.4, 2.6, 0.48], "wind": 0.65, "lifetime": 2.7, "opacity": 0.34, "spread": 0.25}
      ]
    }
  }
}
```

Set `world.formationChance` from 0 to 100 to control how often the generator tries a site. At 50, each crater has a 50% chance of being considered together with its channel and terminal basin. The same rule applies to whole cave systems, lakes and arches. Lowering the percentage keeps the positions of retained candidates fixed. Terrain and clearance checks still apply.

A land biome accepts up to 32 entries in `world.formations`. Each entry has a unique `id` within the biome. Omitting `id` uses the shape's type name. A named site has its own seeded grid, so repeated shapes can use the same spacing. A `source` points to another ID in the same list, including one defined later. Each independent crater or basin can feed one channel, and the channel can feed one terminal basin.

For example, the following list defines two sizes of dune and a linked pair of features. Add the array to a biome's `world` object under `formations`.

```json
[
  {"id":"low-dunes","type":"dune","spacing":20,"length":12,"width":6,"height":5},
  {"id":"high-dunes","type":"dune","spacing":32,"length":22,"width":10,"height":10},
  {"id":"spring","type":"basin","spacing":40,"radius":4},
  {"id":"outflow","type":"channel","source":"spring","width":2,"length":12}
]
```

Set `spacing` to 12–65,535 plots on independent entries. Allow room for the complete shape, banks, center variation and any outlet. Links inherit their source's grid and orientation. The first matching terrain profile takes priority where footprints overlap. Set `surface` to apply a named deck to the sculpted ground. Arches use the Brick IDs of a [large scenery template](#large-scenery-templates) for materials and leave the opening clear.

The [Karst test pack](../../tests/fixtures/world/karst) puts `lake` and `cave` formations in a cool limestone biome and `dry-basin` formations in a warmer salt-pan biome. A seed chooses the location and orientation. Each cave has a surface landing, a stepped descent and a covered passage. Its entire footprint must fit in the same dry biome, clear of shores, surveyed buildings and other formations. A dry basin cuts dry land down below sea level. The usual hydrology rules still decide where rivers, lakes and oceans begin.

The [salt flats test pack](../../tests/fixtures/world/salt-flats) uses an ice basin to feed a channel of damaging brine. Run `npm run world -- tests/fixtures/world/salt-flats` from the repository root to build the viewer with this pack, then open `target/world/index.html`. Run `npm run world` to rebuild the bundled game.

| Shape | Settings |
| --- | --- |
| `crater` | Independent. Set `radius` to 6–64 plots and `rimHeight` to 2–65,535 Quad layers, subject to the sky limit. Optional `depth` measures the drop from the crest to the exposed floor in Quad layers. It defaults to half of `rimHeight`, rounded up. |
| `channel` | Set `source` to a crater or basin ID, `width` to 1–16 plots and optional `length` to 5–64 plots (default 13). |
| `basin` | Set `radius` to 1–64 plots. Use `spacing` for an independent basin or set `source` to a channel ID for a terminal pool. |
| `canyon` | Winding depression with a broad floor. Set `length`, `width` and `depth`. |
| `ravine` | Winding cut with a V-shaped cross section. Set `length`, `width` and `depth`. |
| `cliff` | Steep face and sloping back. Set `length`, `width` and `height`. |
| `ridge` | Meandering crest with lower saddles. Set `length`, `width` and `height`. |
| `dune` | Curved crest with a steep slip face. Set `length`, `width` and `height`. |
| `mesa` | Flat summit with steep sides. Set `radius` and `height`. |
| `cave` | One profile per biome. Set `length` to 5–24 plots of covered passage, `width` to 1–4 plots, `depth` to 6–65,535 Quads of descent, and `height` to 22–65,532 Quads of clearance. Allow one entrance step per five Quads of descent in `spacing`. Generation skips sites where the floor would cross bedrock or the three-Quad roof would cross the sky. |
| `lake` | One [independent lake profile](#independent-lakes) per land biome. A profile can generate many lakes. |
| `dry-basin` | Set `radius` to 6–64 plots and `depth` to 1–32,748 Quads below sea level. |
| `terrace` | Concentric level shelves. Set `radius`, `height` and `steps` (2–16, at most the radius and height). |
| `arch` | Specify a multi-plot `template` such as [sandstone-arch](../../content/templates/sandstone-arch.json). The engine checks the entire site, levels it and uses the template's actual collision geometry. |

For the linear shapes, `length` is 5–64 plots and `width` is 1–16 plots. Mesa and terrace radii are 1–64 plots. Set `height` or `depth` to 1–65,535 Quad layers. Relief tapers toward shorelines and stops at bedrock or the sky. Dry cuts below sea level stay dry. Arches follow their own spacing regardless of the biome's vegetation density. The author supplies the piers and span in the template.

One stud equals three Quad layers. In the example the crest is 24 layers above the plateau and the lava surface is 48 layers (16 studs) below the crest. Changing `depth` leaves the outer slopes and rim unchanged. A connected channel and terminal basin descend with a deep floor. Shorelines can still cut through the formation.

For a crater, the crest must fit under the sky and the floor must be at or above bedrock. The compiler reserves space for a one-Quad tile if the crater or a connected shape uses a named surface. For the bundled volcanic plateau at layer 32 with `rimHeight: 24`, the maximum is 32,803 with tiles or 32,804 on bare ground.

Each surface needs an RGB `mapColor` and 1–16 template choices. Each template must cover one 8 × 8 plot exactly once at Y = 0 with opaque, non-transmissive Quad tiles. The Brick IDs supply color and emission. The generator chooses a template by seed and plot. Use separate templates for ordinary scenery. A deck template belongs to one surface ID across the pack, so a manually placed deck has the same behavior. Biomes sharing an ID must supply identical definitions.

`damagePerSecond` is an integer from 0 to 6000, default 0. `allowSpawn` defaults to false and may only be enabled when damage is zero. Surfaces are solid. Use water settings for swimming and currents.

The [Glacier biome](../../content/biomes/glacier.json) starts with an independent `basin` and sets `source` to `"basin"` on its channel. Both shapes use the `ice` surface. Its three tile patterns allow spawning and use the default of zero damage. Translucent ice appears in separate scenery templates such as the [ice pinnacle](../../content/templates/glacier-pinnacle.json).

### Independent lakes

Add a `lake` entry to a land biome’s `world.formations` array. The default [Forest biome](../../content/biomes/forest.json) and the [Karst fixture](../../tests/fixtures/world/karst/biomes/karst.json) both include lake caves.

```json
{
  "type": "lake", "id": "sinkhole", "spacing": 52, "radius": 5,
  "minElevation": -36, "maxElevation": 30, "maxDepth": 18,
  "cave": {
    "height": 24, "minRockThickness": 6,
    "floodedPercent": 50, "undergroundLakeDepth": 15
  }
}
```

The seed selects a waterline from the inclusive elevation range, in Quads relative to the ocean. Set both limits equal for a fixed level. The regional `water.terrain.lakeLevel` still controls the footprint of sea-level lakes. Independent lakes use the land biome’s formation grid. Each site needs room for its entire bank and entrance in one biome, clear of regional water, surveyed buildings, and other formations.

- `radius` is 4–12 plots before scaling. The generator keeps at least four plots after scaling, adds a two-plot bank and places its lip three Quads above the waterline. `maxDepth` is the positive centre depth in Quads. A dive shaft extends below the bed.
- Omit `cave` for a simple lake. Otherwise set `height` to at least 22 Quads and `minRockThickness` to at least one Quad. The ceiling stays that far below the deepest part of the bed except at a dive entrance.
- `floodedPercent` ranges from 0 (always dry access) to 100 (always flooded). Flooded sites have a vertical shaft from the lake into a water-filled passage. Dry sites have a stepped entrance outside the bank. Optional `undergroundLakeDepth` deepens the far chamber below the dry floor and fills just that depression. It defaults to zero and must be zero for an always-flooded profile.
- For dry access, allow one plot per five Quads of descent, rounding up, up to 32 steps. Descent equals 3 + `maxDepth` + `minRockThickness` + `height`. Use `spacing` of at least twice (radius + 2 + step count) plus 5. All solid and water boundaries must fit between bedrock and sky.

Water volumes are fixed during generation. Editing a wall does not simulate drainage or flooding.

### Particle rules

A biome can have up to four rules in `world.particles`. Each named surface can have up to four more in `world.surfaces.<id>.particles`. The client reads both from the published pack. An empty array disables emission for that group. Particles are visual effects and have no collision or contact damage.

For snowfall, add this array to the biome's `world` object. The [Glacier example](../../content/biomes/glacier.json) uses this effect. For rain, choose `streak`, reduce `wind` and give Y a larger negative velocity.

```json
{
  "particles": [
    {
      "shape": "flake", "color": "#FFFFFF", "size": 0.12,
      "density": 0.4, "count": 12, "spread": 5,
      "velocity": [0.2, -1.5, 0], "wind": 0.6,
      "lifetime": 8, "opacity": 0.8, "emissive": false
    }
  ]
}
```

| `source` | Origin and selection |
| --- | --- |
| `atmosphere` | Default for biome rules. Falling sprites start one lifetime above the plot's landing height. Building plots are skipped. |
| `terrain` | Dry, uncovered terrain. Skips paving, buildings and named surfaces. |
| `water` | Water level in a water biome. Use a negative `offset` for bubbles. Shallow plots that would bury the origin are skipped. |
| `vegetation` | Top of a placed vegetation template. Set `template` to an entry from the biome's vegetation list. |
| `brick` | Top center of a feature brick. Set `brickId` to its exact 16-digit hexadecimal ID including rotation and finish. Uses the first eight matching placements per plot per rule after merging. |
| `surface` | Top of the named deck. This is the default and only source for surface rules, including hand-placed decks. |

The four required fields are `shape`, `color`, `size` and `lifetime`. Use at most four decimal places for numeric parameters.

| Parameter | Meaning |
| --- | --- |
| `shape`, `color` | Choose `dot`, `mist`, `flake`, `streak`, `leaf`, `glow` or `ring`. Provide sRGB color as `"#RRGGBB"`. |
| `size`, `growth` | Starting radius in studs (0.01–4). Final radius is size times growth (0–8, default 1). |
| `lifetime`, `velocity` | Lifetime in seconds (0.1–30). Velocity in studs per second along X, Y, Z (each −64 to 64, default zero). Positive Y rises. |
| `spread`, `wind`, `offset` | Horizontal spawn radius and sway in studs (0–8), then vertical offset (−64 to 64). All default to zero. |
| `density`, `count` | Seeded probability per source (0–1, default 1) and simultaneous sprites per active source (integer 1–16, default 6). |
| `opacity`, `emissive` | Peak opacity (0–1, default 1). Set `emissive` to true for full brightness at night. It casts no light onto surrounding bricks. |
| `time` | `always` (default), `day` or `night`. Brightness changes gradually at sunrise and sunset. |

Use [Forest](../../content/biomes/forest.json) for maple leaves, [Grassland](../../content/biomes/grassland.json) for night fireflies and [Volcanic](../../content/biomes/volcanic.json) for glowing sparks, smoke and steam. All three use the same renderer. The client keeps up to 480 visible sprites in one instanced draw, culls paths outside the view and fades distant sources out by 112 studs. Reduced motion freezes the animation. Mesh diagnostics omit particles.

### Water and shorelines

The [ocean example](../../content/biomes/ocean.json) defines the settings shared by oceans, lakes and rivers. The water biome supplies the water brick color. Set `beachBiome` to the land biome supplying sand and `reclaimedLand` to the biome for raised water plots. Both references are required, even for an all-dry world.

In `world.water.terrain`, arrays use ocean, lake, river order.

| Field | Effect |
| --- | --- |
| `oceans`, `lakes`, `seaLevel`, `lakeLevel` | Both enabled by default. Level offsets range from −800 to 800 in terrain field units, default 0. Positive offsets expand water. The water surface stays at Y = 0. |
| `riverWidth`, `riverSpacing` | Channel half-width in 64ths of a plot, 0–256, default 84. Zero disables rivers. Spacing is 32–1024 plots, default 208 in generator 2 or 52 in generator 1. |
| `depthLimits` | Maximum bed depths of 4–54 Quad layers, default `[54,30,18]`. |
| `beachWidths`, `beachHeight` | Sand widths in each water field’s units, 0–1024, default `[72,0,18]`. Height limit in Quad layers, 0–144, default 4. |
| `lakeColor`, `riverColor` | RGB bytes for the radar and MCP map. Oceans use the water biome's `mapColor`. |

`world.water.underwater` holds up to 64 rules in priority order. Each rule requires a `template`, a `habitat` of `any`, `ocean`, `lake` or `river`, an inclusive `depth` range in layers (2–54), a `patch` noise range (−1024 to 1024) and a `chance` threshold (0–100). The first matching rule wins. Rules share one seeded integer roll from 0 to 99 per plot. For example, a threshold of 6 followed by 34 gives the second rule rolls 6–33 where both rules qualify. Omitting the list leaves beds bare.

Underwater templates keep their X and Z positions inside the 8 × 8 plot. They start at Y = 0 on the bed and must leave at least two Quad layers clear at the shallowest configured depth. See [coral](../../content/templates/coral.json), [kelp](../../content/templates/kelp.json) and [rocks](../../content/templates/rocks.json).

## Load a pack in Rust

Add the crate from a neighboring project with `cargo add frustum-content --path ../frustum/crates/frustum-content`. Native and WebAssembly consumers can both load a byte slice. The native store also supports numbered releases.

```rust
use frustum_content::{Pack, Placement};

fn sample(bytes: &[u8]) -> Result<Vec<Placement>, String> {
    let pack = Pack::from_bytes(bytes)?;
    let tree = pack.resolve("tall-snow-fir")?;
    assert!(!tree.is_empty());
    pack.preview(None, 102, [-6, -6], [12, 12])
}
```

Pass `Some("forest")` to force a biome. Positions are local to the requested area. Add `8 * origin_x` and `8 * origin_z` in studs to place a region in the world. The returned keys already include the signed world plot coordinates. Keep the pack loaded for subsequent calls. It prepares the weighted choices and centering offsets once.

The [region example](examples/region.rs) translates placements into the [v1 resolved blueprint](../../examples/tree/README.md#reuse-the-generated-parts) accepted by the viewer and the MCP editor. The pack stores the appearance encoded in each brick ID, including minifigure hair and sitting state. Additional per-instance pose overrides stay in model blueprints.

## Publish and roll back

`publish_content` writes a new local `.frustum/N.frcp`, then atomically switches `.frustum/current`. `rollback_content` checks the requested pack before switching that pointer. Both actions preserve working files, previews and the active model. Model undo applies to inserted groups. A library write has its own version history through releases.

To [apply a published release to a running multiplayer world](../../mcp/README.md#change-biomes-in-the-live-world), call `reload_live_world` with the live `revision` and the desired `contentRelease` number. The server validates the save against the selected pack before refreshing connected players.

Native servers can use `Pack::open_published(root)` to read the selected number and pack even during a broken JSON edit. Pin the release number along with a world's seed and generator version. Use `Pack::open_release(root, number)` for that world on subsequent loads. Existing in-memory packs remain unchanged until the consumer reloads. Preserve numbered packs while worlds reference them.

The CLI `compile` command writes one standalone pack and leaves the published pointer untouched. FRCP uses a versioned header, a CRC32 checksum and a Postcard payload. FRCP v15 adds road styles and routing rules to each biome. The pack includes template placement settings, instance limits and compact blueprint data alongside procedural generators and weighted template lists. It stores placements and biome ground as 64-bit IDs along with biome settings, named formation links, surfaces, particle emitters and underwater rules. The runtime index contains only templates and biomes. The checksum detects accidental damage. Load packs only from trusted publishers. The maximum pack size is 128 MiB.

## Upgrade a library

Recompile v14 libraries for FRCP v15. Add [road rules](#roads-between-buildings) to each land biome where routes are welcome. The pack checksum changes even when roads are disabled. The bundled libraries are already converted. Loading or seeding a library fails if it still contains `bricks/*.json`. To upgrade an older custom library, work in a fresh directory and keep the original as a backup.

1. Copy the templates and biomes. For each template part that refers to a brick, replace `"asset": "trunk"` with the corresponding `"brickId": "0x17300001C48CB021"` from the old definition. Keep the keys, coordinates, rotations and nested template references.
2. In each biome, replace the ground name with the corresponding hexadecimal ID. Move rocks, arches and decorations into `scenery` and set `sceneryChance`. Keep plants in `vegetation` and adjust `density` for plants alone. Replace `houseChance` with `buildingChance`. Convert `world.houseStyles` and `world.doorDesigns` into [building templates](#building-templates), then reference those templates in `buildings`. Replace the old city flag with a [capped building entry](#instance-limits-and-placement) and copy its template and compressed model together. Remove the old fields before validation.
3. For a playable world, add [water settings](#water-and-shorelines) to one biome and copy any referenced templates. Existing inline Brick IDs need no conversion.
4. Replace legacy `type` entries for smoke and steam with [particle rules](#particle-rules) using the `mist` shape. Convert any RGB arrays for particles to hex colors.
5. Run `cargo run --locked -p frustum-content -- check NEW_DIR` and compile or publish a fresh pack. Readers for this release accept only FRCP v15.

Remote MCP starts a new workspace in `mcp/content-v15` beside the database and preserves older workspaces. To seed a converted library, pass `--mcp-content NEW_DIR` on first startup. A server using an older custom pack pinned in SQLite needs a separate migration before upgrading. Saved worlds require a [matching pack](../frustum-world/README.md#pack-checksums).

## Run checks

```sh
cargo test --locked -p frustum-content
cargo test --locked --manifest-path mcp/Cargo.toml
cargo check --locked -p frustum-content --lib --target wasm32-unknown-unknown
cargo run --locked -q -p frustum-content -- schema > crates/frustum-content/asset.schema.json
```

The WebAssembly check needs `rustup target add wasm32-unknown-unknown`. Regenerate the schema after changing the authoring types.
