//! One session-local world with a frozen copy of the working content pack.
//! Plot coordinates are signed. Eight by eight plots make one 64-stud chunk.
use crate::{content, editor::Editor, image, render, Frustum};
use frustum_content::{FormationKind, Pack, Placement};
use frustum_world::{
    chunk_of, elevation, Changes, Input, Paving, Player, RoadSettings, Scale, State, Structure,
    TerrainColumn, World, WorldScales, BEDROCK, DT, GENERATOR_VERSION, PLOTS, PLOT_STUDS,
    SKY_LIMIT, STUDS,
};
use rmcp::{handler::server::wrapper::Parameters, model::CallToolResult, tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MiningCell {
    /// World stud X.
    x: i64,
    /// Absolute Quad layer above bedrock, inclusive, 0 to 65534.
    #[schemars(range(max = 65534))]
    y: u32,
    /// World stud Z.
    z: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Create {
    /// Terrain seed. Defaults to 42. Omit when restoring changes.
    seed: Option<u32>,
    /// Climate region scale for a fresh world. Omit to use generation.json.
    biome_scale: Option<Scale>,
    /// Horizontal scale of coasts, lakes and rivers.
    water_scale: Option<Scale>,
    /// Formation footprints and spacing. Does not scale template bricks.
    formation_scale: Option<Scale>,
    /// Generated road settings. Omit to use the world profile.
    roads: Option<RoadSettings>,
    /// Restore the changes returned by inspect_chunk against the same content.
    changes: Option<Changes>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Map {
    /// Top-left [x,z] in plots. Default centres the map on [0,0].
    origin: Option<[i32; 2]>,
    /// Width and depth in plots, 1–256 each. Defaults to [128,128].
    #[schemars(inner(range(min = 1, max = 256)))]
    size: Option<[u16; 2]>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Chunk {
    /// Signed [chunkX,chunkZ]. One chunk spans 8 × 8 plots.
    chunk: [i32; 2],
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Inspect {
    /// Signed [chunkX,chunkZ]. One chunk spans 8 × 8 plots.
    chunk: [i32; 2],
    /// Optional vertical section, numbered from bedrock in 96-Quad increments (0–682).
    section: Option<u16>,
    /// Include the surface and feature of every plot in the chunk.
    #[serde(default)]
    details: bool,
    /// Include the complete world edit log for a later create_world call.
    #[serde(default)]
    include_changes: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Find {
    /// Search from world plot [x,z]. Defaults to [0,0].
    near: Option<[i32; 2]>,
    /// Search radius in plots, 0–128. Defaults to 64.
    #[schemars(range(max = 128))]
    radius: Option<u8>,
    /// Any biome ID in this world, as returned by create_world.
    biome: Option<String>,
    /// dry, river, lake or ocean.
    water: Option<String>,
    /// Exact surface ID listed by create_world.
    surface: Option<String>,
    /// Match any surface layer (true) or no surface layer (false).
    has_surface: Option<bool>,
    /// Terrain shape, independent of the surface material.
    formation: Option<FormationKind>,
    /// Exact biome-local ID, defaults to matching every ID of the requested type.
    formation_id: Option<String>,
    /// Inclusive minimum surface height in Quad layers.
    min_elevation: Option<i32>,
    /// Inclusive maximum surface height in Quad layers.
    max_elevation: Option<i32>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Place {
    /// Northwest plot [x,z]. Each occupied plot covers 8 × 8 studs.
    plot: [i32; 2],
    /// A template ID from the world's frozen content pack.
    template: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Terrain {
    /// World plot [x,z]. One plot covers 8 × 8 studs.
    plot: [i32; 2],
    /// Dry ground in sea-relative Quads, -32748 through 32787. Omit when specifying column.
    #[schemars(range(min = -32748, max = 32787))]
    elevation: Option<i32>,
    /// Absolute Quad heights. Bedrock 0, sea 32748, street 32768, sky 65535.
    column: Option<TerrainColumn>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Spawn {
    /// Absolute [x,z] in studs, defaults to [0,0].
    #[serde(default)]
    near: [f64; 2],
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Step {
    /// Held world-axis [x,z] input, each from -1 to 1. Defaults to [0,0].
    #[serde(default)]
    #[schemars(inner(range(min = -1, max = 1)))]
    movement: [f64; 2],
    /// Hold jump for the entire call. Release before jumping again.
    #[serde(default)]
    jump: bool,
    /// Hold sprint for the entire call.
    #[serde(default)]
    sprint: bool,
    /// Number of 1/60-second simulation steps. Defaults to 1.
    #[schemars(range(min = 1, max = 600))]
    steps: Option<u16>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BuildingId {
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Door {
    id: String,
    open: bool,
    /// Both by default. Choose left or right as seen from outside a double entrance.
    #[serde(default)]
    leaf: frustum_world::DoorLeaf,
    /// True swings out to the street, false swings in. Omit to keep the direction.
    outward: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Street {
    /// First [x,z] plot on the straight street, inclusive.
    from: [i32; 2],
    /// Last [x,z] plot, inclusive. Keep X or Z constant.
    to: [i32; 2],
    /// Sea-relative ground height in Quad layers, before paving.
    #[schemars(range(min = -32748, max = 32787))]
    elevation: i32,
    paving: Paving,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct VehicleTrip {
    /// Start plot [x,z] on a generated street.
    from: [i32; 2],
    /// Destination plot [x,z] on the same road network.
    to: [i32; 2],
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Route {
    /// Spawn near this [x,z] in absolute studs.
    near: [f64; 2],
    /// Reach this [x,z] in absolute studs while grounded.
    target: [f64; 2],
    /// Include foot height in the distance test. Absolute studs.
    target_y: Option<f64>,
    /// Maximum distance from target in studs. Defaults to 1.
    #[schemars(range(min = 0, max = 8))]
    tolerance: Option<f64>,
    /// Replay 1–64 step_player commands, up to 3,600 steps total.
    #[schemars(length(min = 1, max = 64))]
    inputs: Vec<Step>,
}

impl Step {
    fn checked(self) -> Result<(Input, u16), String> {
        let steps = self.steps.unwrap_or(1);
        if !(1..=600).contains(&steps) {
            return Err("Use 1–600 steps".into());
        }
        if !self.movement.iter().all(|v| (-1.0..=1.0).contains(v)) {
            return Err("Each movement axis must be between -1 and 1".into());
        }
        Ok((
            Input {
                movement: self.movement,
                jump: self.jump,
                sprint: self.sprint,
            },
            steps,
        ))
    }
}

impl Route {
    fn check(self, world: &World) -> Result<Value, String> {
        if !(1..=64).contains(&self.inputs.len()) {
            return Err("Supply 1–64 inputs".into());
        }
        let tolerance = self.tolerance.unwrap_or(1.);
        if !(0.0..=8.0).contains(&tolerance) {
            return Err("Use a tolerance of 0–8 studs".into());
        }
        let edge = -f64::from(i32::MIN) * f64::from(PLOT_STUDS);
        if !self.target.iter().all(|x| (-edge..edge).contains(x)) {
            return Err("Target outside the signed plot grid".into());
        }
        let commands = self
            .inputs
            .into_iter()
            .map(Step::checked)
            .collect::<Result<Vec<_>, _>>()?;
        let steps: usize = commands.iter().map(|(_, n)| usize::from(*n)).sum();
        if steps > 3600 {
            return Err("A route can run at most 3600 steps".into());
        }
        let mut player = world.spawn_player(self.near)?;
        let start = player.state();
        let distance = |[x, y, z]: [f64; 3]| {
            let horizontal = (x - self.target[0]).hypot(z - self.target[1]);
            self.target_y
                .map_or(horizontal, |h| horizontal.hypot(y - h))
        };
        let mut closest = distance(start.position);
        let mut first = (closest <= tolerance).then_some(0);
        let mut tick = 0;
        for (input, frames) in commands {
            for _ in 0..frames {
                player.step(world, input);
                tick += 1;
                let state = player.state();
                if state.grounded && state.respawns == 0 {
                    closest = closest.min(distance(state.position));
                    if closest <= tolerance {
                        first.get_or_insert(tick);
                    }
                }
            }
        }
        let end = player.state();
        Ok(json!({"reached":first.is_some() && end.respawns==0,
            "firstReachedStep":first,"closestDistance":closest,"steps":steps,"dt":DT,
            "start":start,"end":end}))
    }
}

pub(crate) struct Session {
    world: World,
    // Keep the exact pack paired with the draft even after further library edits.
    pack_bytes: Vec<u8>,
    player: Option<Player>,
}

impl Session {
    pub(crate) fn snapshot(&self) -> (&Changes, &[u8]) {
        (self.world.changes(), &self.pack_bytes)
    }

    // Drop the player only once the terrain under it could have changed.
    fn edit(
        &mut self,
        update: impl FnOnce(&mut World) -> Result<(), String>,
    ) -> Result<&World, String> {
        update(&mut self.world)?;
        self.player = None;
        Ok(&self.world)
    }
}

fn player_state(state: State) -> Value {
    let mut report = json!(state);
    report["dt"] = json!(DT);
    report
}

fn active(editor: &mut Editor) -> Result<&mut Session, String> {
    editor
        .world
        .as_mut()
        .ok_or_else(|| "Call create_world first".into())
}

fn status(world: &World) -> Value {
    let c = world.changes();
    json!({"seed":c.seed,"generatorVersion":c.generator_version,
        "biomeScale":c.scales.biome_scale,"waterScale":c.scales.water_scale,
        "formationScale":c.scales.formation_scale,"roads":c.scales.roads,
        "contentChecksum":c.content_checksum,"editCount":c.edits.len(),"buildingCount":c.buildings.len()})
}

fn counts<T: Ord + serde::Serialize>(names: impl Iterator<Item = T>) -> Value {
    let mut counts = BTreeMap::new();
    for name in names {
        *counts.entry(name).or_insert(0usize) += 1;
    }
    json!(counts)
}

fn inspect(world: &World, args: Inspect) -> Result<Value, String> {
    let chunk = world.chunk(args.chunk)?;
    let mut result = status(world);
    result["chunk"] = json!(args.chunk);
    if let Some(section) = args.section {
        result["section"] = json!(world.terrain_section(args.chunk, section)?);
    }
    result["brickCount"] = json!(chunk.parts.len());
    result["plotCount"] = json!(chunk.plots.len());
    result["biomes"] = counts(chunk.plots.iter().map(|p| p.surface.biome.as_str()));
    result["water"] = counts(chunk.plots.iter().filter_map(|p| p.surface.water));
    result["surfaces"] = counts(
        chunk
            .plots
            .iter()
            .filter_map(|p| p.surface.surface_id.as_deref()),
    );
    result["formations"] = counts(chunk.plots.iter().filter_map(|p| p.surface.formation));
    result["formationIds"] = counts(
        chunk
            .plots
            .iter()
            .filter_map(|p| p.surface.formation_id.as_deref()),
    );
    result["features"] = counts(chunk.plots.iter().filter_map(|p| p.feature.as_deref()));
    let buildings: BTreeMap<_, _> = chunk
        .plots
        .iter()
        .filter_map(|p| world.building_at(p.coord))
        .map(|b| (b.id.clone(), b))
        .collect();
    result["buildings"] = json!(buildings.values().collect::<Vec<_>>());
    let mut scenery = BTreeMap::new();
    for p in &chunk.plots {
        if p.feature
            .as_deref()
            .is_some_and(|id| world.is_large_template(id))
        {
            if let Some(s) = world.scenery_at(p.coord) {
                scenery.entry(s.plot).or_insert_with(|| {
                    json!({
                        "plot":s.plot, "template":s.template, "size":s.footprint.size
                    })
                });
            }
        }
    }
    result["scenery"] = json!(scenery.values().collect::<Vec<_>>());
    if args.details {
        result["plots"] = json!(chunk.plots);
    }
    if args.include_changes {
        result["changes"] = json!(world.changes());
    }
    Ok(result)
}

impl Find {
    fn search(self, world: &World) -> Result<Value, String> {
        let [x, z] = self.near.unwrap_or_default();
        let r = i32::from(self.radius.unwrap_or(64));
        let min = self.min_elevation.unwrap_or(elevation(BEDROCK));
        let max = self.max_elevation.unwrap_or(elevation(SKY_LIMIT));
        if r > 128 || min < elevation(BEDROCK) || max > elevation(SKY_LIMIT) || min > max {
            return Err("Use radius 0–128 and -32748 ≤ minElevation ≤ maxElevation ≤ 32787".into());
        }
        let biome = self.biome.as_deref();
        let water = self.water.as_deref();
        let surface = self.surface.as_deref();
        if surface.is_some_and(|s| world.pack().surface(s).is_none()) {
            return Err("Unknown surface".into());
        }
        if surface.is_some() && self.has_surface == Some(false) {
            return Err("A surface filter requires hasSurface".into());
        }
        if biome.is_some_and(|b| world.pack().biome(b).is_none()) {
            return Err("Unknown biome".into());
        }
        if !matches!(water, None | Some("dry" | "lake" | "river" | "ocean")) {
            return Err("Use water dry, lake, river or ocean".into());
        }
        // Compare squared distances. Keep the first match in north-to-south,
        // west-to-east order on ties. Clamp at the world coordinate limits.
        let mut best = None;
        for v in z.saturating_sub(r)..=z.saturating_add(r) {
            for u in x.saturating_sub(r)..=x.saturating_add(r) {
                let d = (u - x).pow(2) + (v - z).pow(2);
                if d > r * r || best.is_some_and(|(score, _, _)| score <= d) {
                    continue;
                }
                let s = world.sample([u, v]);
                if (min..=max).contains(&s.elevation)
                    && biome.is_none_or(|b| b == s.biome)
                    && water.is_none_or(|w| w == s.water.unwrap_or("dry"))
                    && surface.is_none_or(|id| s.surface_id == Some(id))
                    && self
                        .has_surface
                        .is_none_or(|present| s.surface_id.is_some() == present)
                    && self.formation.is_none_or(|kind| s.formation == Some(kind))
                    && self
                        .formation_id
                        .as_deref()
                        .is_none_or(|id| s.formation_id == Some(id))
                {
                    best = Some((d, [u, v], s));
                }
            }
        }
        Ok(match best {
            Some((_, plot, surface)) => {
                json!({"found":true,"plot":plot,"chunk":chunk_of(plot),"surface":surface})
            }
            None => json!({"found":false}),
        })
    }
}

// Shade the same pack colours that we publish in the map legend.
fn shade(color: [u8; 3], light: i32) -> [u8; 3] {
    color.map(|c| (i32::from(c) + light).clamp(0, 255) as u8)
}

fn overview(world: &World, args: Map) -> Result<CallToolResult, String> {
    let size = args.size.unwrap_or([128, 128]);
    if !size.iter().all(|n| (1..=256).contains(n)) {
        return Err("Map width and depth must each be 1–256 plots".into());
    }
    let origin = args
        .origin
        .unwrap_or_else(|| size.map(|n| -i32::from(n) / 2));
    for i in 0..2 {
        origin[i]
            .checked_add(i32::from(size[i]) - 1)
            .ok_or("Map extends beyond world coordinates")?;
    }
    let [w, h] = size.map(usize::from);
    let scale = (768 / w.max(h)).min(32);
    // Sample one neighbour outside each edge so neighbouring maps have the
    // same shading as an equivalent single map.
    let stride = w + 2;
    let mut cells = Vec::with_capacity(stride * (h + 2));
    for z in -1..=h as i32 {
        for x in -1..=w as i32 {
            cells.push(world.sample([origin[0].saturating_add(x), origin[1].saturating_add(z)]));
        }
    }
    let colors = world.map_colors();
    let mut extra = BTreeMap::new();
    let mut pixels = Vec::with_capacity(3 * w * h * scale * scale);
    for z in 1..=h {
        let start = pixels.len();
        for x in 1..=w {
            let i = z * stride + x;
            let surface = cells[i];
            let dx = cells[i + 1].elevation - cells[i - 1].elevation;
            let dz = cells[i + stride].elevation - cells[i - stride].elevation;
            let light = if surface.water.is_some() {
                0
            } else {
                (2 * (dx + dz)).clamp(-40, 35) + surface.elevation / 6 - 6
            };
            let plot = [origin[0] + (x - 1) as i32, origin[1] + (z - 1) as i32];
            let overlay = match world.paving_at(plot) {
                Some(Paving::Road) => Some(("road", 0x798798)),
                Some(Paving::Path) => Some(("path", 0xf4ddae)),
                Some(Paving::Square) => Some(("square", 0xe9aa88)),

                None if world.building_at(plot).is_some() => Some(("building", 0xd0784du32)),
                None => None,
            };
            let color = if let Some(id) = surface.surface_id {
                colors.surfaces[id].map_color
            } else if let Some((name, rgb)) = overlay {
                extra.insert(name, rgb);
                let [_, r, g, b] = rgb.to_be_bytes();
                [r, g, b]
            } else {
                let base = surface
                    .water
                    .and_then(|kind| colors.water.get(kind))
                    .unwrap_or_else(|| &colors.biomes[surface.biome]);
                shade(*base, light)
            };
            for _ in 0..scale {
                pixels.extend(color);
            }
        }
        let row = start..pixels.len();
        for _ in 1..scale {
            pixels.extend_from_within(row.clone());
        }
    }
    let png = render::rgb_png((w * scale) as u32, (h * scale) as u32, &pixels)?;
    let mut report = status(world);
    report["origin"] = json!(origin);
    report["size"] = json!(size);
    report["pixelsPerPlot"] = json!(scale);
    let visible = cells
        .chunks_exact(stride)
        .skip(1)
        .take(h)
        .flat_map(|row| &row[1..=w]);
    report["biomes"] = counts(visible.clone().map(|s| s.biome));
    report["surfaces"] = counts(visible.clone().filter_map(|s| s.surface_id));
    report["formations"] = counts(visible.clone().filter_map(|s| s.formation));
    report["formationIds"] = counts(visible.clone().filter_map(|s| s.formation_id));
    for (id, settings) in colors.surfaces {
        let [r, g, b] = settings.map_color;
        report["surfaceLegend"][id] = json!(format!("#{r:02X}{g:02X}{b:02X}"));
    }
    report["water"] = counts(visible.filter_map(|s| s.water));
    for (name, [r, g, b]) in colors.biomes {
        report["legend"][name] = json!(format!("#{r:02X}{g:02X}{b:02X}"));
    }
    for (name, [r, g, b]) in colors.water {
        extra.insert(name, u32::from_be_bytes([0, r, g, b]));
    }
    for (name, rgb) in extra {
        // A custom biome can itself be called "lake" or "road".
        let key = if report["legend"].get(name).is_some() {
            format!("map.{name}")
        } else {
            name.to_owned()
        };
        report["legend"][key] = json!(format!("#{rgb:06X}"));
    }
    let mut result = CallToolResult::structured(report);
    result.content.push(image(png));
    Ok(result)
}

fn ground(column: &[Placement], surface: i32) -> Result<usize, String> {
    // At bedrock the terrain has no physical cap. Keep every feature part,
    // including any user-authored part whose key happens to end in /ground.
    if surface == elevation(BEDROCK) {
        return Ok(0);
    }
    column
        .iter()
        .position(|p| p.key.ends_with("/ground"))
        .ok_or_else(|| "Missing plot ground".into())
}

// Validate a whole site, including supports outside the requested chunk.
// Site-relative studs avoid overflow at signed grid edges.
fn site_parts(
    world: &World,
    anchor: [i32; 2],
    [width, depth]: [i32; 2],
) -> Result<(Vec<Placement>, usize), String> {
    let mut parts = Vec::new();
    for z in 0..depth {
        for x in 0..width {
            let at = |i: usize, offset| {
                anchor[i]
                    .checked_add(offset)
                    .ok_or("Site outside world grid")
            };
            let plot = world.plot([at(0, x)?, at(1, z)?])?;
            let top = ground(&plot.parts, plot.surface.elevation)?;
            for mut part in plot.parts.into_iter().skip(top) {
                part.at[0] += x * PLOT_STUDS;
                part.at[2] += z * PLOT_STUDS;
                parts.push(part);
            }
        }
    }
    Ok((parts, (width * depth) as usize))
}

// Group the chunk's shore bricks so an upper course can connect to a
// support owned by another plot. Buildings still span whole sites.
fn validate_chunk(world: &World, chunk: [i32; 2]) -> Result<Value, String> {
    let data = world.chunk(chunk)?;
    let mut parts = data.parts.as_slice();
    let mut buildings = std::collections::BTreeSet::new();
    let mut scenery = std::collections::BTreeSet::new();
    let mut failures = Vec::new();
    let mut invalid_plots = 0;
    let mut invalid_buildings = 0;
    let mut checked = 0;
    let mut plots = 0;
    let mut remaining = 6_000_000;
    let mut shores = Vec::new();
    let last_shore = data.plots.iter().rposition(|p| p.shore.is_some());
    for (index, plot) in data.plots.iter().enumerate() {
        let (column, rest) = parts.split_at(plot.part_count);
        parts = rest;
        let building = world.building_at(plot.coord);
        let full;
        let placements = if plot.shore.is_some() {
            plots += 1;
            shores.extend_from_slice(column);
            if Some(index) != last_shore {
                continue;
            }
            shores.as_slice()
        } else if let Some(b) = building.as_ref() {
            if !buildings.insert(b.id.clone()) {
                continue;
            }
            full = site_parts(
                world,
                b.plot,
                world.building_size(&b.id).ok_or("Unknown building")?,
            )?;
            plots += full.1;
            full.0.as_slice()
        } else if let Some(s) = world.scenery_at(plot.coord) {
            if !scenery.insert(s.plot) {
                continue;
            }
            full = site_parts(world, s.plot, s.footprint.size)?;
            plots += full.1;
            full.0.as_slice()
        } else {
            plots += 1;
            &column[ground(column, plot.surface.elevation)?..]
        };
        let Some(bottom) = placements.iter().map(|p| p.at[1]).min() else {
            continue;
        };
        checked += placements.len();
        let model = content::model(placements)?;
        let (_, triangles) = crate::editor::stats_with_limit(&model, remaining)
            .map_err(|why| format!("Validation stopped at plot {:?}. {why}", plot.coord))?;
        remaining -= triangles;
        let foundation: Vec<_> = placements
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                // Shore supports can sit at different heights. Only those
                // supports share a foundation, even with other bricks nearby.
                if plot.shore.is_some() {
                    return p.key.ends_with("/ground");
                }
                let brick = &model.parts[*i].brick;
                match plot.feature.as_deref() {
                    // The implicit terrain joins the surface cap, the floor
                    // tiles and each lintel touching the cavity ceiling.
                    Some("paving.tunnel") => {
                        p.key.ends_with("/ground")
                            || plot.column.as_ref().is_some_and(|column| {
                                column.cavities.iter().any(|c| {
                                    (p.key.contains("/paving.tunnel/road-")
                                        && p.at[1] == elevation(c.bottom))
                                        || (p.key.contains("/paving.tunnel/span-")
                                            && p.at[1] + brick.height_layers() == elevation(c.top))
                                })
                            })
                    }
                    // A suspended girder bears on adjacent plots. Where a
                    // pier exists locally, check every joint down to the bed.
                    Some("paving.bridge") if plot.surface.water.is_some() => {
                        p.key.ends_with("/ground")
                            || (p.key.contains("/paving.bridge/span-")
                                && i32::from(brick.studs_x) == PLOT_STUDS
                                && i32::from(brick.studs_z) == PLOT_STUDS
                                && !placements.iter().any(|q| {
                                    q.at[1] < p.at[1] && q.key.contains("/paving.bridge/span-")
                                }))
                    }
                    _ => p.at[1] == bottom,
                }
            })
            .map(|(i, _)| i)
            .collect();
        let validation = content::grid_validation(&model, placements, &foundation)?;
        if validation["valid"] != true {
            if building.is_some() {
                invalid_buildings += 1;
            } else {
                invalid_plots += 1;
            }
            if failures.len() < 4 {
                failures.push(json!({"plot":plot.coord,"feature":plot.feature,
                    "building":building.map(|b| b.id),"validation":validation}));
            }
        }
    }
    Ok(
        json!({"chunk":chunk,"valid":invalid_plots+invalid_buildings==0,
        "brickCount":data.parts.len(),"checkedBricks":checked,"checkedPlots":plots,
        "checkedBuildings":buildings.len(),"checkedScenery":scenery.len(),"invalidPlots":invalid_plots,
        "invalidBuildings":invalid_buildings,"failures":failures}),
    )
}

#[tool_router(router = world_router, vis = "pub(crate)")]
impl Frustum {
    #[tool(
        description = "Create or restore a session-local world using a snapshot of the loaded content library. Replaces any previous world and its edits. Requires at least one land biome and one biome defining world.water. Leaves the model unchanged.",
        annotations(open_world_hint = false)
    )]
    async fn create_world(&self, Parameters(args): Parameters<Create>) -> CallToolResult {
        self.json(move |e| {
            if args.changes.is_some()
                && (args.seed.is_some()
                    || args.biome_scale.is_some()
                    || args.water_scale.is_some()
                    || args.formation_scale.is_some()
                    || args.roads.is_some())
            {
                return Err(
                    "Supply changes alone or a fresh seed with optional generation settings".into(),
                );
            }
            let store = e.content.as_ref().ok_or("Missing --content-dir")?;
            let pack_bytes = store.registry().compile()?;
            let pack = Pack::from_bytes(&pack_bytes)?;
            let world = if let Some(changes) = args.changes {
                World::restore(changes, pack)?
            } else {
                let defaults = WorldScales::configured()?;
                let scales = WorldScales {
                    biome_scale: args.biome_scale.unwrap_or(defaults.biome_scale),
                    water_scale: args.water_scale.unwrap_or(defaults.water_scale),
                    formation_scale: args.formation_scale.unwrap_or(defaults.formation_scale),
                    roads: args.roads.unwrap_or(defaults.roads),
                };
                World::with_scales(args.seed.unwrap_or(42), pack, GENERATOR_VERSION, scales)?
            };
            let mut result = status(&world);
            result["biomeIds"] = json!(world.pack().biomes().map(|(id, _)| id).collect::<Vec<_>>());
            result["surfaceIds"] = json!(world
                .pack()
                .surfaces()
                .map(|(id, _)| id)
                .collect::<Vec<_>>());
            let palette = world.map_colors();
            result["particlesByBiome"] = json!(palette.particles);
            result["particlesBySurface"] = json!(palette
                .surfaces
                .iter()
                .filter(|(_, s)| !s.particles.is_empty())
                .map(|(id, s)| (*id, &s.particles))
                .collect::<BTreeMap<_, _>>());
            result["formationsByBiome"] = json!(world
                .pack()
                .biomes()
                .filter(|(_, b)| !b.formations.is_empty())
                .map(|(name, b)| (
                    name,
                    b.formations
                        .iter()
                        .map(|f| (f.id(), f.kind))
                        .collect::<BTreeMap<_, _>>()
                ))
                .collect::<BTreeMap<_, _>>());
            result["plotsPerChunkSide"] = json!(PLOTS);
            result["studsPerChunkSide"] = json!(STUDS);
            e.world = Some(Session {
                world,
                pack_bytes,
                player: None,
            });
            Ok(result)
        })
        .await
    }

    #[tool(
        description = "Render a shaded terrain PNG and legend for an area of the current world. X increases right and Z down. Each plot covers 8 × 8 studs. Use inspect_chunk to see structures.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn preview_world(&self, Parameters(args): Parameters<Map>) -> CallToolResult {
        self.run(move |e| overview(&active(e)?.world, args)).await
    }

    #[tool(
        description = "Count bricks, biomes, water and features in one 64 × 64 stud world chunk. Optionally inspect exposed faces of one vertical section, list plots or include the complete changes for restoring the world.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn inspect_chunk(&self, Parameters(args): Parameters<Inspect>) -> CallToolResult {
        self.json(move |e| inspect(&active(e)?.world, args)).await
    }

    #[tool(
        description = "Find the nearest matching plot in the current world by biome, water, surface ID, formation type or ID and height. Returns found=false when the search radius contains no match.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn find_location(&self, Parameters(args): Parameters<Find>) -> CallToolResult {
        self.json(move |e| args.search(&active(e)?.world)).await
    }

    #[tool(
        description = "Place a template on dry land at its northwest plot. Building templates create an interactive building. The footprint is inferred and leveled to the anchor. Buildings can span up to 128 × 128 plots. Scenery can span up to 4 × 4 plots. The active model is unchanged.",
        annotations(open_world_hint = false)
    )]
    async fn place_structure(&self, Parameters(args): Parameters<Place>) -> CallToolResult {
        self.json(move |e| {
            let w = active(e)?.edit(|w| w.place_structure(args.plot, &args.template))?;
            let mut result = json!({"plot":args.plot,"chunk":chunk_of(args.plot),"feature":args.template,
                "size":w.placed_size(args.plot),
                "editCount":w.changes().edits.len()});
            if let Some(building) = w.building_at(args.plot) {
                result["building"] = json!(building);
            }
            Ok(result)
        })
        .await
    }

    #[tool(
        description = "Set one plot using either elevation above sea level or a sparse column with absolute top, cavities and water. Replaces previous terrain and features. The active model is unchanged.",
        annotations(open_world_hint = false)
    )]
    async fn edit_terrain(&self, Parameters(args): Parameters<Terrain>) -> CallToolResult {
        self.json(move |e| {
            let w = active(e)?.edit(|w| match (args.elevation, args.column) {
                (Some(y), None) => w.edit_terrain(args.plot, y),
                (None, Some(column)) => w.edit_column(args.plot, column),
                _ => Err("Provide exactly one of elevation or column".into()),
            })?;
            Ok(
                json!({"plot":args.plot,"chunk":chunk_of(args.plot),"surface":w.sample(args.plot),
                "editCount":w.changes().edits.len()}),
            )
        })
        .await
    }

    #[tool(
        description = "Mine one 8×8 stud surface plate or aligned 4-Quad brick containing this point. Use top minus one for the surface. Returns the solid depth removed in Quads.",
        annotations(open_world_hint = false)
    )]
    async fn mine_cell(&self, Parameters(c): Parameters<MiningCell>) -> CallToolResult {
        self.json(move |e| {
            let session = active(e)?;
            let depth = session.world.mine_cell(c.x, c.y, c.z)?;
            if depth != 0 {
                session.player = None;
            }
            Ok(json!({"removedQuads":depth}))
        })
        .await
    }

    #[tool(
        description = "Restore one surface plate or aligned mining cell, preserving existing air and water.",
        annotations(open_world_hint = false)
    )]
    async fn restore_cell(&self, Parameters(c): Parameters<MiningCell>) -> CallToolResult {
        self.json(move |e| {
            let session = active(e)?;
            let restored = session.world.restore_cell(c.x, c.y, c.z)?;
            if restored {
                session.player = None;
            }
            Ok(json!({"restored":restored}))
        })
        .await
    }

    #[tool(
        description = "Fill a box with air, solid terrain or water in a 64×64 stud, 96-Quad section. Use section-local [x,y,z] bounds, minimum inclusive and maximum exclusive, aligned to 8 studs on X/Z. Preserves terrain outside the box. Clears the draft player on change.",
        annotations(open_world_hint = false)
    )]
    async fn edit_section(
        &self,
        Parameters(args): Parameters<frustum_world::SectionEdit>,
    ) -> CallToolResult {
        self.json(move |e| {
            let session = active(e)?;
            let changed = session.world.edit_section(args)?;
            if changed != 0 {
                session.player = None;
            }
            Ok(
                json!({"chunk":args.chunk, "section":args.section, "changedPlots":changed,
                      "editCount":session.world.changes().edits.len()}),
            )
        })
        .await
    }

    #[tool(
        description = "Discard all local edits in one chunk, including entire buildings touching it. Restore generated terrain and features. Clears the player.",
        annotations(open_world_hint = false)
    )]
    async fn regenerate_chunk(&self, Parameters(args): Parameters<Chunk>) -> CallToolResult {
        self.json(move |e| {
            let w = active(e)?.edit(|w| w.regenerate_chunk(args.chunk))?;
            Ok(json!({"chunk":args.chunk,"editCount":w.changes().edits.len()}))
        })
        .await
    }

    #[tool(
        description = "Check grid collisions and stud connections for surface bricks, features and the connected shoreline layers in a chunk. Checks whole buildings and scenery across chunk boundaries and reports up to four failures.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn validate_world(&self, Parameters(args): Parameters<Chunk>) -> CallToolResult {
        self.json(move |e| validate_chunk(&active(e)?.world, args.chunk))
            .await
    }

    #[tool(
        description = "Place a house, shop or tower at the minimum plot corner, flattening its footprint. Supply an existing ID to replace or move a building. Success clears the player.",
        annotations(open_world_hint = false)
    )]
    async fn place_building(&self, Parameters(building): Parameters<Structure>) -> CallToolResult {
        self.json(move |e| {
            let id = building.id.clone();
            let world = active(e)?.edit(|w| w.place_building(building))?;
            Ok(json!({"id":id,"size":world.building_size(&id),"buildingCount":world.changes().buildings.len()}))
        }).await
    }

    #[tool(
        description = "Remove one building by ID and release its plots. Success clears the player.",
        annotations(open_world_hint = false)
    )]
    async fn remove_building(&self, Parameters(args): Parameters<BuildingId>) -> CallToolResult {
        self.json(move |e| {
            let world = active(e)?.edit(|w| w.remove_building(&args.id))?;
            Ok(json!({"id":args.id,"buildingCount":world.changes().buildings.len()}))
        })
        .await
    }

    #[tool(
        description = "Open or close one building's entrance by ID. Success clears the player. Use check_route to verify access.",
        annotations(open_world_hint = false)
    )]
    async fn set_door(&self, Parameters(args): Parameters<Door>) -> CallToolResult {
        self.json(move |e| {
            active(e)?.edit(|w| {
                w.set_door_leaf(&args.id, args.leaf, args.open, args.outward)
                    .map(|_| ())
            })?;
            Ok(json!({"id":args.id,"open":args.open}))
        })
        .await
    }

    #[tool(
        description = "Pave an inclusive straight line of plots at one elevation. Replaces plot edits and clears the player on success. Building plots are reserved.",
        annotations(open_world_hint = false)
    )]
    async fn pave_street(&self, Parameters(args): Parameters<Street>) -> CallToolResult {
        self.json(move |e| {
            let world =
                active(e)?.edit(|w| w.pave(args.from, args.to, args.elevation, args.paving))?;
            Ok(json!({"from":args.from,"to":args.to,"editCount":world.changes().edits.len()}))
        })
        .await
    }

    #[tool(
        description = "Plan a vehicle route between two generated street plots [x,z]. Returns lane waypoints [x,y,z] and distance in studs, with turns, crossings and switchbacks. Does not move the player.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn vehicle_route(&self, Parameters(args): Parameters<VehicleTrip>) -> CallToolResult {
        self.json(move |e| Ok(json!(active(e)?.world.vehicle_route(args.from, args.to)?)))
            .await
    }

    #[tool(
        description = "Replay fixed inputs with a temporary player. Check whether it reaches a target in absolute studs while grounded, without respawning. Leaves the session player and world unchanged.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn check_route(&self, Parameters(args): Parameters<Route>) -> CallToolResult {
        self.json(move |e| args.check(&active(e)?.world)).await
    }

    #[tool(
        description = "Spawn or replace the session player near absolute [x,z] in studs. Returns foot position, velocity, grounded, health, damagePerSecond, horizontal distance and respawns. Successful world edits clear the player.",
        annotations(open_world_hint = false)
    )]
    async fn spawn_player(&self, Parameters(args): Parameters<Spawn>) -> CallToolResult {
        self.json(move |e| {
            let session = active(e)?;
            let player = session.world.spawn_player(args.near)?;
            let report = player_state(player.state());
            session.player = Some(player);
            Ok(report)
        })
        .await
    }

    #[tool(
        description = "Advance the session player by 1–600 fixed 1/60-second steps. Hold movement, jump and sprint for every step. In deep water, sprint dives and jump rises. Release both to float.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn step_player(&self, Parameters(args): Parameters<Step>) -> CallToolResult {
        self.json(move |e| {
            let session = active(e)?;
            let player = session.player.as_mut().ok_or("Call spawn_player first")?;
            let (input, steps) = args.checked()?;
            for _ in 0..steps {
                player.step(&session.world, input);
            }
            Ok(player_state(player.state()))
        })
        .await
    }

    #[tool(
        description = "Read the session player without advancing time. Position is [x,y,z] in absolute studs at the feet. Velocity is in studs per second.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_player(&self) -> CallToolResult {
        self.json(|e| {
            let player = active(e)?
                .player
                .as_ref()
                .ok_or("Call spawn_player first")?;
            Ok(player_state(player.state()))
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_empty_bedrock_and_features_without_a_ground_piece() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../content");
        let bytes = frustum_content::Registry::load(path)
            .unwrap()
            .compile()
            .unwrap();
        let mut world = World::new(42, Pack::from_bytes(&bytes).unwrap()).unwrap();
        for x in 0..PLOTS {
            for z in 0..PLOTS {
                world.edit_terrain([x, z], elevation(BEDROCK)).unwrap();
            }
        }
        let empty = validate_chunk(&world, [0, 0]).unwrap();
        assert_eq!(empty["valid"], true);
        assert_eq!(empty["brickCount"], 0);
        world.place_structure([0, 0], "rocks").unwrap();
        let report = validate_chunk(&world, [0, 0]).unwrap();
        assert_eq!(report["valid"], true, "{report}");
        assert_eq!(
            report["checkedBricks"],
            world.plot([0, 0]).unwrap().parts.len()
        );
    }
}
