//! Single-threaded browser adapter. JS copies the pack and optional save into
//! the input buffer. Returned byte slices stay valid until the next call.
#![allow(unsafe_code)] // Exported C symbols only. All buffers are Rust-owned.
use crate::controls::{self, WalkControls};
use crate::{Input, Player, World, PLOTS, PLOT_STUDS};
use frustum_brick::{architecture::Piece, id::BrickId, Lod, Shape};
use frustum_content::Pack;
use serde::Serialize;
use std::cell::RefCell;

#[derive(Default)]
struct Session {
    world: Option<World>,
    landscape: Option<crate::Landscape>,
    player: Option<Player>,
    predictor: Option<crate::prediction::Predictor>,
    controls: WalkControls,
    chase: crate::camera::Follow,
    steps: crate::camera::StepHeight,
    control_output: [f64; 5],
    input: Vec<u8>,
    output: Vec<u8>,
}

impl Session {
    fn install(&mut self, mut world: World) -> Result<Vec<u8>, String> {
        let result = serde_json::to_vec(world.changes()).map_err(|e| e.to_string())?;
        if let Some(previous) = &mut self.world {
            world.reuse_shores(previous);
        }
        self.world = Some(world);
        self.landscape = None;
        self.player = None;
        Ok(result)
    }

    fn reset_camera(&mut self) {
        self.chase = Default::default();
        self.steps = Default::default();
    }
}

thread_local! {
    static SESSION: RefCell<Session> = RefCell::default();
}

#[no_mangle]
pub extern "C" fn reserve_input(size: usize) -> *mut u8 {
    SESSION.with_borrow_mut(|s| {
        if size > 130 * 1024 * 1024 {
            return std::ptr::null_mut();
        }
        s.input.resize(size, 0);
        s.input.as_mut_ptr()
    })
}

#[no_mangle]
pub extern "C" fn output_len() -> usize {
    SESSION.with_borrow(|s| s.output.len())
}

fn output(f: impl FnOnce(&mut Session) -> Result<Vec<u8>, String>) -> *const u8 {
    SESSION.with_borrow_mut(|s| {
        s.output = match f(s) {
            Ok(bytes) => bytes,
            Err(error) => serde_json::to_vec(&serde_json::json!({"error":error})).unwrap(),
        };
        s.output.as_ptr()
    })
}

#[no_mangle]
pub extern "C" fn init_world(seed: u32, pack_len: usize) -> *const u8 {
    initialize(seed, pack_len, World::restore)
}

/// Consume a region already checked by the server or the main viewer.
#[no_mangle]
pub extern "C" fn init_region(seed: u32, pack_len: usize) -> *const u8 {
    initialize(seed, pack_len, World::restore_region)
}

/// Apply another snapshot of the same world without decoding all templates again.
#[no_mangle]
pub extern "C" fn replace_region() -> *const u8 {
    output(|s| {
        let previous = s.world.as_ref().ok_or("Missing world")?;
        let changes = serde_json::from_slice(&s.input).map_err(|e| e.to_string())?;
        let world = previous.replace_region(changes)?;
        s.install(world)
    })
}

fn initialize(
    seed: u32,
    pack_len: usize,
    restore: fn(crate::Changes, Pack) -> Result<World, String>,
) -> *const u8 {
    output(|s| {
        let (bytes, save) = s.input.split_at_checked(pack_len).ok_or("Missing pack")?;
        let pack = Pack::from_bytes(bytes)?;
        let world = if save.is_empty() {
            World::configured(seed, pack)?
        } else {
            restore(
                serde_json::from_slice(save).map_err(|e| e.to_string())?,
                pack,
            )?
        };
        s.install(world)
    })
}

/// Replace the server's transient water without replacing the predictor,
/// controls, pack or durable edits. The input is a complete region.
#[no_mangle]
pub extern "C" fn set_flow() -> *const u8 {
    output(|s| {
        let world = s.world.as_mut().ok_or("Missing world")?;
        let spans = serde_json::from_slice(&s.input).map_err(|e| e.to_string())?;
        world.replace_flow(spans)?;
        Ok(b"null".to_vec())
    })
}

/// Read once per pack change, independently of streamed chunk data.
#[no_mangle]
pub extern "C" fn read_map_colors() -> *const u8 {
    output(|s| {
        let world = s.world.as_ref().ok_or("Missing world")?;
        serde_json::to_vec(&world.map_colors()).map_err(|e| e.to_string())
    })
}

/// Surveyed building IDs and approach plots for the explorer.
#[no_mangle]
pub extern "C" fn building_destinations() -> *const u8 {
    output(|s| {
        let world = s.world.as_ref().ok_or("Missing world")?;
        serde_json::to_vec(&world.building_destinations()).map_err(|e| e.to_string())
    })
}

/// Extents in plots for invalidating the viewer's cached chunks and pages.
/// Include suppressed sites so restoring their terrain refreshes all parts.
#[no_mangle]
pub extern "C" fn building_extents() -> *const u8 {
    output(|s| {
        let world = s.world.as_ref().ok_or("Missing world")?;
        let sizes = world
            .changes()
            .buildings
            .iter()
            .map(|building| world.building_size(&building.id).ok_or("Missing building"))
            .collect::<Result<Vec<_>, _>>()?;
        serde_json::to_vec(&serde_json::json!({
            "sizes": sizes,
            "margin": world.repeating_building_margin(),
            "surveyed": world.surveyed_footprints().collect::<Vec<_>>(),
        }))
        .map_err(|e| e.to_string())
    })
}

/// Packed horizon vertices. A separate worker session reuses the same
/// snapshot and chunk cache until init_world supplies a new seed or save.
#[no_mangle]
pub extern "C" fn read_landscape(cx: i32, cz: i32) -> *const u8 {
    output(|s| {
        let world = s.world.as_ref().ok_or("Missing world")?;
        s.landscape
            .get_or_insert_with(|| world.landscape())
            .mesh([cx, cz])
    })
}

#[no_mangle]
pub extern "C" fn landscape_reach() -> i32 {
    crate::LANDSCAPE_REACH
}

#[no_mangle]
pub extern "C" fn landscape_drift() -> i32 {
    crate::LANDSCAPE_DRIFT
}

#[no_mangle]
pub extern "C" fn local_reach() -> i32 {
    crate::LOCAL_REACH
}

#[no_mangle]
pub extern "C" fn max_elevation() -> i32 {
    crate::MAX_ELEVATION
}

#[no_mangle]
pub extern "C" fn bedrock() -> u16 {
    crate::BEDROCK
}

#[no_mangle]
pub extern "C" fn sea_level() -> u16 {
    crate::SEA_LEVEL
}

#[no_mangle]
pub extern "C" fn coast_base() -> i32 {
    crate::COAST_BASE
}

#[no_mangle]
pub extern "C" fn float_depth() -> f64 {
    frustum_physics::FLOAT_DEPTH
}

#[no_mangle]
pub extern "C" fn page_chunks() -> i32 {
    crate::PAGE_CHUNKS
}

/// One independently replaceable page of walking LOD instances.
#[no_mangle]
pub extern "C" fn read_brick_page(cx: i32, cz: i32) -> *const u8 {
    output(|s| {
        s.world
            .as_ref()
            .ok_or("Missing world")?
            .brick_page([cx, cz])
    })
}

/// Walking pages with merged static faces and residual shape instances.
#[no_mangle]
pub extern "C" fn read_meshed_brick_page(cx: i32, cz: i32) -> *const u8 {
    output(|s| {
        s.world
            .as_ref()
            .ok_or("Missing world")?
            .meshed_brick_page([cx, cz])
    })
}

#[no_mangle]
pub extern "C" fn read_meshed_brick_cell(cx: i32, cz: i32, cell: usize) -> *const u8 {
    output(|s| {
        s.world
            .as_ref()
            .ok_or("Missing world")?
            .meshed_brick_cell([cx, cz], cell)
    })
}

// Design ID, local X, sea-relative Y, local Z, any studs exposed, and an
// optional coverage mask. Hex strings survive the JS 53-bit integer limit.
#[derive(Serialize)]
#[serde(untagged)]
enum Layer {
    Uniform(String, i32, i32, i32, bool),
    Partial(String, i32, i32, i32, bool, String),
}

fn mask(hidden: u64) -> String {
    if hidden == u64::MAX {
        "all".into()
    } else {
        format!("0x{hidden:x}")
    }
}

// Only the scene endpoint includes render masks. Physical placements
// and the full-detail design APIs always retain the original studs.
#[derive(Serialize)]
#[serde(untagged)]
enum ScenePart {
    Grid(String, i32, i32, i32),
    Masked(String, i32, i32, i32, String),
    Swung(String, f64, i32, f64),
}

#[derive(Serialize)]
struct Tile<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    column: Option<std::borrow::Cow<'a, crate::TerrainColumn>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    faces: Option<Vec<crate::TerrainFace>>,
    #[serde(flatten)]
    surface: crate::Surface<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    base: Option<i32>,
    #[serde(rename = "wallBase", skip_serializing_if = "Option::is_none")]
    wall_base: Option<i32>,
    basin: Option<crate::Basin>,
    shore: Option<crate::Shore>,
    // 2×2 sample index, bottom and exclusive top in absolute Quads.
    #[serde(rename = "shoreSolids", skip_serializing_if = "Option::is_none")]
    shore_solids: Option<Vec<[u16; 3]>>,
    #[serde(rename = "shoreFloor", skip_serializing_if = "Option::is_none")]
    shore_floor: Option<i32>,
    #[serde(rename = "shoreFoundation", skip_serializing_if = "Option::is_none")]
    shore_foundation: Option<&'a crate::TerrainColumn>,
    beach: bool,
    ground: String,
    tone: String,
    plates: Vec<(String, i32, i32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    layers: Option<Vec<Layer>>,
    feature: Option<String>,
    #[serde(rename = "buildingTemplate", skip_serializing_if = "Option::is_none")]
    building_template: Option<&'a str>,
    #[serde(rename = "featureY", skip_serializing_if = "Option::is_none")]
    feature_y: Option<i32>,
    #[serde(rename = "multiPlot", skip_serializing_if = "Option::is_none")]
    multi_plot: Option<bool>,
    #[serde(rename = "groundMask", skip_serializing_if = "Option::is_none")]
    ground_mask: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tiers: Option<&'a [crate::brick_page::Tier]>,
    count: usize,
    parts: Vec<ScenePart>,
}

/// Send chunk-local features and terrain samples. Shore tiles also carry
/// the physical bricks they own, using plot-local X/Z and sea-relative Y.
#[no_mangle]
pub extern "C" fn read_chunk(cx: i32, cz: i32) -> *const u8 {
    chunk_tiles(cx, cz, false, false, None)
}

/// Scene tiles use offsets from the plot surface and send each repeating
/// template once per chunk. Building fragments are unique to each plot.
#[no_mangle]
pub extern "C" fn read_scene_chunk(cx: i32, cz: i32, overview: bool) -> *const u8 {
    chunk_tiles(cx, cz, true, !overview, None)
}

// A mask selects changed plots, X fastest. Shore courses share the same
// packed layout used for collision, even for a single-plot patch.
#[no_mangle]
pub extern "C" fn read_scene_patch(cx: i32, cz: i32, overview: bool, mask: u64) -> *const u8 {
    chunk_tiles(cx, cz, true, !overview, Some(mask))
}

fn chunk_tiles(cx: i32, cz: i32, compact: bool, walking: bool, patch: Option<u64>) -> *const u8 {
    output(|s| {
        let world = s.world.as_ref().ok_or("Missing world")?;
        let [ox, oz] = crate::origin([cx, cz])?;
        let layout = patch
            .is_none()
            .then(|| world.chunk_columns([cx, cz]))
            .transpose()?;
        let profiles = layout.as_ref().map(|l| l.profiles(world)).transpose()?;
        let mut sparse = std::collections::BTreeMap::new();
        let indices = (0..64usize).filter(|i| patch.is_none_or(|m| m & (1u64 << i) != 0));
        let coord = |i: usize| [ox + i as i32 % PLOTS, oz + i as i32 / PLOTS];
        let neighbours = |p| crate::section::DIRECTIONS.map(|d| crate::section::neighbour(p, d));
        if patch.is_some() {
            for plot in indices.clone().map(coord) {
                for p in std::iter::once(plot).chain(neighbours(plot).into_iter().flatten()) {
                    if let std::collections::btree_map::Entry::Vacant(slot) = sparse.entry(p) {
                        slot.insert(world.column(p)?);
                    }
                }
            }
        }
        let packed = (patch.is_some()
            && indices.clone().any(|i| sparse[&coord(i)].shore.is_some()))
        .then(|| world.shore_contacts([cx, cz]));
        let mut tiles = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for i in indices {
            let plot = coord(i);
            let (col, tone, owned, adjacent) =
                if let (Some(layout), Some(profiles)) = (&layout, &profiles) {
                    let (_, ref col, tone) = layout.columns[i];
                    (col, tone, layout.layers.owned(plot), profiles.adjacent(i))
                } else {
                    let col = &sparse[&plot];
                    (
                        col,
                        col.ground_tone(world.seed(), plot)?,
                        packed.as_ref().map_or(&[][..], |p| p.layers.owned(plot)),
                        neighbours(plot).map(|p| p.map(|p| &sparse[&p])),
                    )
                };
            let [dx, dz] = plot.map(|p| p.rem_euclid(PLOTS));
            let mut parts = Vec::new();
            let mut ground_mask = None;
            let mut tiers = None;
            let modified = world.removed_in(plot, PLOT_STUDS);
            let mut count = col.count(owned);
            let multi_plot = modified
                || col.road.is_some()
                || col.building.is_some()
                    && col
                        .feature()
                        .is_some_and(|f| !f.id.starts_with("building."));
            if let Some(feature) = col
                .feature()
                .filter(|f| !compact || multi_plot || col.building.is_some() || seen.insert(f.id))
            {
                if compact && !multi_plot && feature.id.starts_with("tall-") {
                    tiers = Some(world.tree_tiers(feature));
                }
                let [ox, oz] = feature.offset;
                let coverage = (compact && !modified).then(|| match col.building {
                    Some(g) => std::borrow::Cow::Borrowed(&g.coverage),
                    None => world.stud_coverage(&feature),
                });
                if let Some(c) = &coverage {
                    ground_mask = (c.ground != 0).then(|| mask(c.ground));
                }
                let [u, y, v] = if compact {
                    [0; 3]
                } else {
                    [dx * PLOT_STUDS, col.feature_y, dz * PLOT_STUDS]
                };
                for (i, p) in feature.parts.iter().enumerate() {
                    if modified && world.missing_part(plot, col.feature_y, feature.offset, p) {
                        count -= 1;
                        continue;
                    }
                    let (id, [dx, dz]) = p.posed();
                    let hex = format!("0x{id:016X}");
                    let [x, h, z] = [u + ox + p.at[0], y + p.at[1], v + oz + p.at[2]];
                    let hidden = coverage.as_ref().map_or(0, |c| c.parts[i]);
                    parts.push(if p.swing != 0 {
                        ScenePart::Swung(hex, f64::from(x) + dx, h, f64::from(z) + dz)
                    } else if hidden != 0 {
                        ScenePart::Masked(hex, x, h, z, mask(hidden))
                    } else {
                        ScenePart::Grid(hex, x, h, z)
                    });
                }
            }
            let layers = col.shore.map(|shore| {
                let mut pieces = Vec::with_capacity(1 + owned.len());
                let top = col.shore_top(shore);
                if let Some(y) = crate::absolute_y(top).filter(|&y| y > 0) {
                    let hidden = col.shore_profiles.as_ref().map_or(u64::MAX, |cells| {
                        let covered = cells
                            .iter()
                            .enumerate()
                            .fold(0u16, |bits, (i, p)| bits | (u16::from(p.is_solid(y)) << i));
                        crate::shore_layers::hidden_studs(covered)
                    });
                    let id = format!("0x{:016X}", shore.support());
                    pieces.push(if compact && hidden != 0 && hidden != u64::MAX {
                        Layer::Partial(id, 0, top - 1, 0, true, mask(hidden))
                    } else {
                        Layer::Uniform(id, 0, top - 1, 0, hidden != u64::MAX)
                    });
                }
                for brick in owned {
                    let [x, y, z] = brick.at;
                    let id = format!("0x{:016X}", brick.brick_id);
                    pieces.push(if compact && brick.hidden_studs != 0 {
                        Layer::Partial(id, x, y, z, true, mask(brick.hidden_studs))
                    } else {
                        Layer::Uniform(id, x, y, z, brick.exposed)
                    });
                }
                pieces
            });
            tiles.push(Tile {
                // Never replace a single shore plot with sparse faces. Its
                // physical bricks may extend into a plot still using layers.
                faces: if col.shore.is_some() {
                    None
                } else {
                    World::faces_for(col, adjacent)
                },
                surface: col.surface,
                wall_base: if walking {
                    crate::plates::wall_base(col, adjacent)
                } else {
                    None
                },
                base: compact.then(|| {
                    if let Some(shore) = col.shore {
                        shore.base()
                    } else if col.profile.is_some() {
                        col.cap_bottom().unwrap_or(crate::MIN_ELEVATION)
                    } else {
                        col.basin.map_or(-1, |b| -b.depth - 1)
                    }
                }),
                basin: col.basin,
                shore: col.shore,
                shore_solids: col.shore_profiles.as_ref().map(|cells| {
                    cells
                        .iter()
                        .enumerate()
                        .flat_map(|(i, cell)| {
                            cell.solids().map(move |s| [i as u16, s.bottom, s.top])
                        })
                        .collect()
                }),
                // Physical courses replace sparse faces on a cut bank. Extend
                // its foundation down to any adjacent tunnel or deep pit.
                shore_floor: if col.shore.is_some() {
                    adjacent
                        .iter()
                        .flatten()
                        .filter_map(|other| other.profile.as_ref())
                        .map(|p| crate::elevation(p.cavities.first().map_or(p.top, |s| s.bottom)))
                        .min()
                } else {
                    None
                },
                beach: col.beach,
                ground: format!("0x{:016X}", col.ground),
                tone: format!("0x{tone:016X}"),
                plates: col
                    .plates(tone)?
                    .into_iter()
                    .map(|(id, x, z)| (format!("0x{id:016X}"), x, z))
                    .collect(),
                feature: col.feature_id(),
                building_template: if compact && col.building.is_some() {
                    col.site.map(|(_, name)| name).or_else(|| {
                        let lot = world.lots.get(&plot)?;
                        world.structure(lot.id())?.template.as_deref()
                    })
                } else {
                    None
                },
                feature_y: (col.feature().is_some() && col.feature_y != col.floor())
                    .then_some(col.feature_y),
                multi_plot: (compact && multi_plot).then_some(true),
                ground_mask,
                tiers,
                count,
                layers,
                parts,
                shore_foundation: col.shore.and(col.profile.as_deref()),
                column: if col.shore.is_some() {
                    None
                } else {
                    col.profile.as_deref().map(std::borrow::Cow::Borrowed)
                },
            });
        }
        serde_json::to_vec(&tiles).map_err(|e| e.to_string())
    })
}

/// Lane-centre waypoints for a route between two road plots.
#[no_mangle]
pub extern "C" fn vehicle_route(x: i32, z: i32, to_x: i32, to_z: i32) -> *const u8 {
    output(|s| {
        let world = s.world.as_ref().ok_or("Missing world")?;
        let route = world.vehicle_route([x, z], [to_x, to_z])?;
        serde_json::to_vec(&route).map_err(|e| e.to_string())
    })
}

/// Full-detail world geometry for callers that don't request a level.
#[no_mangle]
pub extern "C" fn read_mesh(id: u64) -> *const u8 {
    read_mesh_lod(id, 0)
}

/// Interleaved position and normal in stud units, relative to the minimum
/// corner of the rotated footprint. Cache one buffer per design and level.
#[no_mangle]
pub extern "C" fn read_mesh_lod(id: u64, level: u32) -> *const u8 {
    design_mesh(id, level, None, 0)
}

/// A separate cached near mesh for a rotated, partially occluded stud grid.
#[no_mangle]
pub extern "C" fn read_masked_mesh(id: u64, hidden: u64) -> *const u8 {
    design_mesh(id, 0, None, hidden)
}

/// Static minifigures append one sRGB override to each triangle. A float
/// stores all 24 bits exactly. A value of -1 selects the instance's shirt colour.
#[no_mangle]
pub extern "C" fn read_figure_lod(id: u64, level: u32) -> *const u8 {
    design_mesh(id, level, Some(Shape::Minifigure), 0)
}

/// Door hardware uses the same interleaved sRGB overrides as figures.
#[no_mangle]
pub extern "C" fn read_painted_mesh(id: u64, level: u32) -> *const u8 {
    design_mesh(id, level, Some(Shape::Door), 0)
}

fn design_mesh(id: u64, level: u32, painted_shape: Option<Shape>, hidden: u64) -> *const u8 {
    output(|_| {
        let lod = match level {
            0 => Lod::Full,
            1 => Lod::Medium,
            2 => Lod::Low,
            _ => return Err("Invalid mesh detail level".into()),
        };
        let id = BrickId::try_from(id).map_err(|e| e.to_string())?;
        let mut brick = id.brick().map_err(|e| e.to_string())?;
        if let Some(expected) = painted_shape {
            if brick.shape != expected {
                return Err(if expected == Shape::Minifigure {
                    "Expected a minifigure"
                } else {
                    "Expected a door"
                }
                .into());
            }
        }
        let painted = painted_shape.is_some();
        brick.dimensions.include_bottom_pockets = false;
        let [w, d] = Piece::new([0; 3], brick).footprint();
        let mesh = if hidden == 0 {
            brick.mesh_lod(lod)
        } else {
            brick.mesh_with_hidden_studs(&crate::stud_rows(hidden))
        }
        .map_err(|e| e.to_string())?;
        let mut data = Vec::with_capacity(mesh.triangle_count() * if painted { 76 } else { 72 });
        for (i, ([x, y, z], normal)) in mesh.positions.into_iter().zip(mesh.normals).enumerate() {
            for v in [x / 10. + w as f32 / 2., y / 10., z / 10. + d as f32 / 2.]
                .into_iter()
                .chain(normal)
            {
                data.extend(v.to_le_bytes());
            }
            if painted && i % 3 == 2 {
                let color = mesh.colors[i / 3].map_or(-1., |rgb| rgb as f32);
                data.extend(color.to_le_bytes());
            }
        }
        Ok(data)
    })
}

#[no_mangle]
pub extern "C" fn avatar_mesh(frame: i32) -> *const u8 {
    output(|_| crate::avatar::mesh(frame, false))
}

/// The rest pose with a tenth float giving each vertex's share of the hip turn.
#[no_mangle]
pub extern "C" fn avatar_neutral() -> *const u8 {
    output(|_| crate::avatar::mesh(0, true))
}

#[no_mangle]
pub extern "C" fn spawn_player(x: f64, z: f64) -> *const u8 {
    output(|s| {
        let world = s.world.as_ref().ok_or("Missing world")?;
        let player = world.spawn_player([x, z])?;
        let state = serde_json::to_vec(&player.state()).map_err(|e| e.to_string())?;
        s.player = Some(player);
        s.reset_camera();
        Ok(state)
    })
}

// The walking exports share an aligned f64 buffer. JS reads each result
// immediately, before the next call. Region updates leave held input intact.
#[no_mangle]
pub extern "C" fn reset_walk_input() {
    SESSION.with_borrow_mut(|s| {
        s.controls = WalkControls::default();
        s.reset_camera();
    });
}

#[no_mangle]
pub extern "C" fn walk_stick(x: f64, z: f64) -> *const f64 {
    SESSION.with_borrow_mut(|s| {
        s.control_output[..2].copy_from_slice(&s.controls.set_stick(x, z));
        s.control_output.as_ptr()
    })
}

#[no_mangle]
pub extern "C" fn walk_jump() {
    SESSION.with_borrow_mut(|s| s.controls.queue_jump());
}

/// Return [dx, dz, jump, sprint, ticks] or null until a tick is due.
/// Both local physics and the multiplayer client consume this same input.
#[no_mangle]
pub extern "C" fn walk_input(
    elapsed: f64,
    yaw: f64,
    right: f64,
    down: f64,
    jump: bool,
    shift: bool,
    in_water: bool,
) -> *const f64 {
    SESSION.with_borrow_mut(|s| {
        let Some((input, ticks)) =
            s.controls
                .advance(elapsed, yaw, [right, down], jump, shift, in_water)
        else {
            return std::ptr::null();
        };
        let [dx, dz] = input.movement;
        s.control_output = [
            dx,
            dz,
            f64::from(input.jump),
            f64::from(input.sprint),
            f64::from(ticks),
        ];
        s.control_output.as_ptr()
    })
}

#[no_mangle]
pub extern "C" fn walk_drag(
    yaw: f64,
    pitch: f64,
    first: bool,
    dx: f64,
    dy: f64,
    width: f64,
) -> *const f64 {
    SESSION.with_borrow_mut(|s| {
        let angles = controls::drag([yaw, pitch], first, [dx, dy], width);
        s.control_output[..2].copy_from_slice(&angles);
        s.control_output.as_ptr()
    })
}

#[no_mangle]
pub extern "C" fn walk_zoom(first: bool, current: f64, factor: f64) -> f64 {
    controls::zoom(first, current, factor)
}

/// The JS adapter supplies only the local avatar and its private snapshot
/// metadata. A region-only init_world must preserve pending movement.
#[no_mangle]
pub extern "C" fn reconcile_player(reset: bool, edited: bool) -> *const u8 {
    output(|s| {
        let snapshot = serde_json::from_slice(&s.input).map_err(|e| e.to_string())?;
        let world = s.world.as_ref().ok_or("Missing world")?;
        match &mut s.predictor {
            Some(predictor) if !reset => predictor.reconcile(world, snapshot, edited),
            _ => {
                s.predictor = Some(crate::prediction::Predictor::new(snapshot));
                s.reset_camera();
            }
        }
        Ok(b"true".to_vec())
    })
}

#[no_mangle]
pub extern "C" fn predict_player(
    seq: u32,
    dx: f64,
    dz: f64,
    jump: bool,
    sprint: bool,
    ticks: u32,
) -> *const u8 {
    output(|s| {
        if ticks > 10 || ![dx, dz].iter().all(|n| (-1.0..=1.0).contains(n)) {
            return Err("Invalid prediction request".into());
        }
        let world = s.world.as_ref().ok_or("Missing world")?;
        let predictor = s.predictor.as_mut().ok_or("Missing server snapshot")?;
        let input = Input {
            movement: [dx, dz],
            jump,
            sprint,
        };
        let state = predictor.advance(world, seq, input, ticks);
        serde_json::to_vec(&state).map_err(|e| e.to_string())
    })
}

/// Run a bounded batch with one held input.
#[no_mangle]
pub extern "C" fn step_player(dx: f64, dz: f64, jump: bool, sprint: bool, ticks: u32) -> *const u8 {
    output(|s| {
        if ticks > 600 || ![dx, dz].iter().all(|n| (-1.0..=1.0).contains(n)) {
            return Err("Invalid step request".into());
        }
        let world = s.world.as_ref().ok_or("Missing world")?;
        let player = s.player.as_mut().ok_or("Missing player")?;
        let input = Input {
            movement: [dx, dz],
            jump,
            sprint,
        };
        for _ in 0..ticks {
            player.step(world, input);
        }
        serde_json::to_vec(&player.state()).map_err(|e| e.to_string())
    })
}

#[no_mangle]
pub extern "C" fn tick_duration() -> f64 {
    crate::DT
}

#[no_mangle]
pub extern "C" fn camera_frame(first: bool, yaw: f64, pitch: f64, distance: f64) -> *const u8 {
    camera_for(None, first, yaw, pitch, distance, None)
}

/// A single camera sample at an explicit position, including a predicted pose.
#[no_mangle]
pub extern "C" fn camera_at(
    x: f64,
    y: f64,
    z: f64,
    first: bool,
    yaw: f64,
    pitch: f64,
    distance: f64,
) -> *const u8 {
    camera_for(Some([x, y, z]), first, yaw, pitch, distance, None)
}

struct Motion {
    time_ms: Option<f64>,
    grounded: bool,
}

/// Render either walking view. Return whether the camera needs further
/// redraws after the player stops.
#[no_mangle]
pub extern "C" fn follow_camera(
    x: f64,
    y: f64,
    z: f64,
    yaw: f64,
    pitch: f64,
    distance: f64,
    time_ms: f64,
    reduced: bool,
    first: bool,
    grounded: bool,
) -> *const u8 {
    camera_for(
        Some([x, y, z]),
        first,
        yaw,
        pitch,
        distance,
        Some(Motion {
            time_ms: (!reduced).then_some(time_ms),
            grounded,
        }),
    )
}

fn camera_for(
    position: Option<[f64; 3]>,
    first: bool,
    yaw: f64,
    pitch: f64,
    distance: f64,
    follow: Option<Motion>,
) -> *const u8 {
    output(|s| {
        if !yaw.is_finite() || !(-1.55..=1.55).contains(&pitch) || !(2.0..=48.).contains(&distance)
        {
            return Err("Invalid camera request".into());
        }
        let world = s.world.as_ref().ok_or("Missing world")?;
        let position = position
            .or_else(|| s.player.as_ref().map(|p| p.state().position))
            .ok_or("Missing player")?;
        if !position.into_iter().all(f64::is_finite) {
            return Err("Invalid camera position".into());
        }
        let pivot = if let Some(motion) = &follow {
            s.steps
                .sample(world, position, motion.time_ms.filter(|_| motion.grounded))
        } else {
            position
        };
        let frame = if first {
            crate::camera::first_person(pivot, yaw, pitch)
        } else if let Some(motion) = &follow {
            s.chase
                .frame(world, pivot, yaw, pitch, distance, motion.time_ms)
        } else {
            crate::camera::chase(world, position, yaw, pitch, distance)
        };
        let nearby = world.nearby_door(position);
        let door = nearby.as_ref().map(|b| b.door_open(crate::DoorLeaf::Both));
        let mut reply = serde_json::json!({"frame":frame,"door":door});
        if let Some(b) = nearby.filter(|b| b.plan.entrance_layout() == crate::DoorLayout::Double) {
            let leaves = [crate::DoorLeaf::Left, crate::DoorLeaf::Right]
                .map(|leaf| world.has_leaf(&b, leaf).then(|| b.door_open(leaf)));
            reply["door"] = leaves.iter().flatten().all(|open| *open).into();
            reply["leaves"] = serde_json::json!(leaves);
        }
        if follow.is_some() {
            reply["settling"] = (pivot[1] != position[1] || (!first && s.chase.settling())).into();
        }
        serde_json::to_vec(&reply).map_err(|e| e.to_string())
    })
}

#[no_mangle]
pub extern "C" fn toggle_door() -> *const u8 {
    toggle_door_leaf(0, false)
}

#[no_mangle]
pub extern "C" fn toggle_door_leaf(which: u32, reverse: bool) -> *const u8 {
    output(|s| {
        let world = s.world.as_mut().ok_or("Missing world")?;
        let player = s.player.as_ref().ok_or("Missing player")?;
        let leaf = match which {
            0 => crate::DoorLeaf::Both,
            1 => crate::DoorLeaf::Left,
            2 => crate::DoorLeaf::Right,
            _ => return Err("Unknown door leaf".into()),
        };
        let building = world.use_door_leaf(player, leaf, reverse)?;
        serde_json::to_vec(&building).map_err(|e| e.to_string())
    })
}

#[no_mangle]
pub extern "C" fn saved_buildings() -> *const u8 {
    output(|s| {
        let world = s.world.as_ref().ok_or("Missing world")?;
        serde_json::to_vec(&world.changes().buildings).map_err(|e| e.to_string())
    })
}

#[no_mangle]
pub extern "C" fn mining_target(
    x: f64,
    y: f64,
    z: f64,
    ex: f64,
    ey: f64,
    ez: f64,
    dx: f64,
    dy: f64,
    dz: f64,
) -> *const u8 {
    output(|s| {
        let world = s.world.as_ref().ok_or("Missing world")?;
        let spawn = s
            .player
            .as_ref()
            .map(Player::respawn_position)
            .or_else(|| s.predictor.as_ref().map(|p| p.respawn_position()));
        let target = spawn
            .and_then(|start| world.mining_target([x, y, z], [ex, ey, ez], [dx, dy, dz], start));
        serde_json::to_vec(&target).map_err(|e| e.to_string())
    })
}

#[no_mangle]
pub extern "C" fn mine_local(x: i64, y: u32, z: i64) -> *const u8 {
    output(|s| {
        let world = s.world.as_mut().ok_or("Missing world")?;
        let player = s.player.as_ref().ok_or("Missing local player")?;
        world.mine_for_player(player, x, y, z, |candidate| {
            Player::spawn(candidate, player.respawn_position())
                .map(|_| ())
                .map_err(|_| "Mining would remove your respawn point".to_string())
        })?;
        s.landscape = None;
        serde_json::to_vec(world.changes()).map_err(|e| e.to_string())
    })
}

#[no_mangle]
pub extern "C" fn mine_brick_local(x: f64, y: f64, z: f64) -> *const u8 {
    output(|s| {
        let id = serde_json::from_slice(&s.input).map_err(|e| e.to_string())?;
        let world = s.world.as_mut().ok_or("Missing world")?;
        let player = s.player.as_ref().ok_or("Missing local player")?;
        world.mine_brick_for_player(player, id, [x, y, z], |candidate, _, _| {
            Player::spawn(candidate, player.respawn_position())
                .map(|_| ())
                .map_err(|_| "Mining would remove your respawn point".to_string())
        })?;
        s.landscape = None;
        serde_json::to_vec(world.changes()).map_err(|e| e.to_string())
    })
}
