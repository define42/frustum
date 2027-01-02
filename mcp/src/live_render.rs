//! Render a captured multiplayer revision without holding the editor or game.
//! The worker generates just the visible plots, in local stud coordinates.
use crate::render::live;
pub use crate::render::{reflectance, Triangle};
use base64::{engine::general_purpose::STANDARD, Engine};
use frustum_brick::{
    architecture::Piece,
    id::{BrickId, Parameters},
    Brick, Height, Shape,
};
use frustum_content::Feature;
use frustum_world::{
    avatar_mesh, camera, chunk_of, live::Render, origin, stud_rows, ShoreBrick, State, World,
    PLOTS, PLOT_STUDS,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::Instant,
};

#[path = "../../crates/frustum-renderer/src/fabric.rs"]
mod fabric;

const MAX_TRIANGLES: usize = 300_000;
const LIMIT: &str = "Live scene exceeds 300000 triangles. Select a smaller or less dense region";
const TIMEOUT: &str = "Live render timed out";
// 12 plots (96 studs) on all sides of the viewer's plot.
const REACH: i32 = 12;

// The editor uses Triangle.part as a placement index. Live scenes instead
// use it to identify the surface treatment for the two renderers.
pub const COLUMN: u32 = 1;
pub const BOX: u32 = 2;
pub const PLATE: u32 = 3;
/// A terrain wall encodes its uncut thickness in Quads as `STACK + layers`.
pub const STACK: u32 = 8;

// Keep the low 15 bits for the surface kind and terrain depth. The high
// 17 bits hold the ID finish. Zero is free for unpainted geometry (water,
// avatars etc.) because fully invisible bricks never enter the scene.
const FINISH_SHIFT: u32 = 15;
pub(crate) fn painted(kind: u32, p: Parameters) -> u32 {
    debug_assert!(kind < 1 << FINISH_SHIFT && p.opacity != 0);
    kind | (p.material_bits() << FINISH_SHIFT)
}

/// Split a live triangle's part field into the surface kind and ID finish.
pub fn surface(part: u32) -> (u32, u32) {
    (part & ((1 << FINISH_SHIFT) - 1), part >> FINISH_SHIFT)
}

pub(crate) fn transparent(part: u32) -> bool {
    let (_, bits) = surface(part);
    bits != 0 && bits >> 11 != 7 << 3
}

/// Shared local coordinates and camera for the server's native renderer.
/// A backend returns packed RGB8, or None to use the CPU renderer.
pub struct Frame<'a> {
    pub origin: [f64; 2],
    /// Opaque geometry first, followed by all translucent triangles.
    pub scene: &'a [Triangle],
    pub width: u32,
    pub height: u32,
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub pixels_per_stud: f32,
    pub vertical_fov: Option<f32>,
}

// Project the four corners of the camera cone onto the XZ plane. As long as
// none point behind the player, two vertical planes bound every visible plot
// at any elevation. Leave room for overhangs and nearby shadow casters.
struct Wedge {
    eye: [f32; 3],
    forward: [f32; 2],
    slope: f32,
}

impl Wedge {
    fn new((eye, target, fov): ([f32; 3], [f32; 3], f32), aspect: f32) -> Option<Self> {
        let [dx, dy, dz] = std::array::from_fn(|i| target[i] - eye[i]);
        let horizontal = dx.hypot(dz);
        let half = (fov * 0.5).tan();
        let near = horizontal - dy.abs() * half;
        (near > 0.).then(|| Self {
            eye,
            forward: [dx / horizontal, dz / horizontal],
            slope: aspect * half * horizontal.hypot(dy) / near,
        })
    }

    fn includes(&self, x: f32, z: f32) -> bool {
        let [dx, dz] = [x - self.eye[0], z - self.eye[2]];
        let [u, v] = self.forward;
        let along = dx * u + dz * v;
        let across = (dx * v - dz * u).abs();
        across <= self.slope * along + 24. * self.slope.hypot(1.)
    }
}

pub struct Figure {
    pub id: u32,
    pub state: State,
    /// Body heading, independent of the player's gaze. Zero faces -Z.
    pub yaw: f64,
    pub gaze: (f64, f64),
}

pub struct Snapshot {
    pub request: Render,
    pub world: Arc<World>,
    pub revision: u64,
    pub tick: u64,
    pub players: Vec<Figure>,
}

impl Snapshot {
    pub fn render(
        self,
        deadline: Instant,
        accelerated: impl FnOnce(Frame<'_>) -> Option<Vec<u8>>,
    ) -> Result<Value, String> {
        let start = Instant::now();
        let (width, height) = self.request.dimensions()?;
        let (center, radius, frame, viewer) = match self.request {
            Render::Region(args) => {
                let center = origin(args.chunk)?.map(|p| p + PLOTS / 2);
                (
                    center,
                    PLOTS / 2 + i32::from(args.radius) * PLOTS,
                    None,
                    None,
                )
            }
            Render::Player(args) => {
                let player = self.players.iter().find(|p| p.id == args.player_id).ok_or(
                    "Unknown live player. Call inspect_live_world for connected player IDs",
                )?;
                let [x, _, z] = player.state.position;
                let center = [x, z].map(|p| (p / f64::from(PLOT_STUDS)).floor() as i32);
                let (yaw, pitch) = player.gaze;
                let frame = camera::first_person(player.state.position, yaw, pitch);
                (center, REACH, Some(frame), Some(player.id))
            }
        };
        // Subtract in f64 before converting to f32, including at the signed
        // grid limits where adjacent studs would otherwise be indistinguishable.
        let [cx, cz] = center.map(|p| f64::from(p) * f64::from(PLOT_STUDS));
        let offset = [cx, 0., cz];
        let local = |p: [f64; 3]| std::array::from_fn(|i| (p[i] - offset[i]) as f32);
        let absolute =
            |p: [f32; 3]| -> [f64; 3] { std::array::from_fn(|i| f64::from(p[i]) + offset[i]) };
        let fov: f32 = if width < height { 82. } else { 68. };
        let perspective = frame.map(|f| (local(f.eye), local(f.target), fov.to_radians()));
        let wedge = perspective.and_then(|p| Wedge::new(p, width as f32 / height as f32));
        let mut scene = Scene::new(
            deadline,
            frame.is_some_and(|f| self.world.water_at(f.eye).is_some()),
        );
        let mut sampler = self.world.terrain_sampler();
        let end = radius + i32::from(frame.is_some());
        for z in -radius..end {
            for x in -radius..end {
                let (Some(px), Some(pz)) = (center[0].checked_add(x), center[1].checked_add(z))
                else {
                    continue;
                };
                let at = [x * PLOT_STUDS, z * PLOT_STUDS];
                let [u, v] = at.map(|a| (a + PLOT_STUDS / 2) as f32);
                if wedge.as_ref().is_none_or(|w| w.includes(u, v)) {
                    scene.plot(&mut sampler, [px, pz], at)?;
                }
            }
        }
        // Region views always contain whole chunks. The player view may
        // have omitted the plot owning part of a building at the edge.
        if frame.is_some() {
            scene.building_edges(&self.world)?;
        }
        scene.shore_layers(&self.world)?;
        let mut avatars = 0;
        for player in self.players {
            if Some(player.id) == viewer {
                continue;
            }
            let at = local(player.state.position);
            let range = (-radius * PLOT_STUDS) as f32..(end * PLOT_STUDS) as f32;
            if range.contains(&at[0])
                && range.contains(&at[2])
                && wedge.as_ref().is_none_or(|w| w.includes(at[0], at[2]))
            {
                scene.avatar(player, at)?;
                avatars += 1;
            }
        }
        let faces = scene.into_faces();
        let count = faces.len();
        let mut backend = "cpu";
        let (png, eye, target) = live::draw(
            &faces,
            [cx, cz],
            width,
            height,
            perspective,
            deadline,
            |frame| {
                let pixels = accelerated(frame)?;
                backend = "wgpu";
                Some(pixels)
            },
        )?;
        let mut result = json!({
            "revision":self.revision,"tick":self.tick,"width":width,"height":height,
            "renderer":backend,
            "cameraPosition":frame.map_or_else(||absolute(eye),|f|f.eye),
            "cameraTarget":frame.map_or_else(||absolute(target),|f|f.target),
            "triangleCount":count,"avatarCount":avatars,
            "renderMs":start.elapsed().as_secs_f64()*1000.,
        });
        if let Some(id) = viewer {
            result["playerId"] = json!(id);
            result["verticalFovDegrees"] = json!(fov);
        }
        result["png"] = Value::String(STANDARD.encode(png));
        if Instant::now() >= deadline {
            return Err(TIMEOUT.into());
        }
        Ok(result)
    }
}

// One bit per requested plot of a given kind in this chunk. The owner
// of a brick can be outside the camera wedge while part of it is visible.
struct ChunkView {
    offset: [i32; 2],
    visible: u64,
    scenery: u64,
}

impl ChunkView {
    fn mark(views: &mut BTreeMap<[i32; 2], Self>, plot: [i32; 2], [x, z]: [i32; 2]) {
        let [u, v] = plot.map(|p| p.rem_euclid(PLOTS));
        let view = views.entry(chunk_of(plot)).or_insert(Self {
            offset: [x - u * PLOT_STUDS, z - v * PLOT_STUDS],
            visible: 0,
            scenery: 0,
        });
        view.visible |= 1 << (v * PLOTS + u);
    }

    fn touches(&self, x: i32, z: i32, w: i32, d: i32) -> bool {
        (z / PLOT_STUDS..=(z + d - 1) / PLOT_STUDS).any(|row| {
            (x / PLOT_STUDS..=(x + w - 1) / PLOT_STUDS)
                .any(|col| self.visible & (1 << (row * PLOTS + col)) != 0)
        })
    }
}

struct Scene {
    deadline: Instant,
    submerged: bool,
    faces: Vec<Triangle>,
    glass: Vec<Triangle>,
    // The same posed ID can have different exposed studs in each placement.
    meshes: HashMap<(u64, u64), Vec<Triangle>>,
    shores: BTreeMap<[i32; 2], ChunkView>,
    buildings: BTreeMap<[i32; 2], ChunkView>,
}

impl Scene {
    fn new(deadline: Instant, submerged: bool) -> Self {
        Self {
            deadline,
            submerged,
            faces: Vec::new(),
            glass: Vec::new(),
            meshes: HashMap::new(),
            shores: BTreeMap::new(),
            buildings: BTreeMap::new(),
        }
    }

    fn into_faces(mut self) -> Vec<Triangle> {
        self.faces.append(&mut self.glass);
        self.faces
    }

    fn check(&self, n: usize) -> Result<(), String> {
        if self.faces.len() + self.glass.len() + n > MAX_TRIANGLES {
            return Err(LIMIT.into());
        }
        if Instant::now() >= self.deadline {
            return Err(TIMEOUT.into());
        }
        Ok(())
    }

    fn plot(
        &mut self,
        sampler: &mut frustum_world::TerrainSampler<'_>,
        plot: [i32; 2],
        [x, z]: [i32; 2],
    ) -> Result<(), String> {
        self.check(0)?;
        let world = sampler.world();
        let (tile, faces) = sampler.plot(plot)?;
        let side = PLOT_STUDS as f32;
        // These static renderers draw opaque water. Above water, show
        // just the surface and falls. Below it, place the reef on its bed.
        let water_color = |rgb, kind| {
            let tint = match kind {
                "ocean" => 0.86,
                "lake" => 1.16,
                "river" => 1.35,
                _ => 1.,
            };
            srgb(fabric::rgb(rgb).map(|c| c * tint))
        };
        if let Some(faces) = faces {
            let paint = BrickId::try_from(tile.plates[0].0)
                .map_err(|e| e.to_string())?
                .decode();
            let finish_at = |x: i32, z: i32| {
                if tile.shore.is_none() {
                    return paint;
                }
                tile.plates
                    .iter()
                    .find_map(|&(id, u, v)| {
                        let brick = BrickId::try_from(id).ok()?;
                        let [w, d] = Piece::new([0; 3], brick.brick().ok()?).footprint();
                        ((u..u + w).contains(&x) && (v..v + d).contains(&z)).then(|| brick.decode())
                    })
                    .unwrap_or(paint)
            };
            let coverage = tile
                .feature()
                .as_ref()
                .map(|f| world.stud_coverage_at(plot, f));
            let covered = tile.feature_y == tile.surface.elevation
                && coverage.as_ref().is_some_and(|c| c.ground == u64::MAX);
            for f in faces {
                let [a, b, c] = f.min;
                let [u, v, w] = f.max;
                let axis = f.normal.iter().position(|&n| n != 0).unwrap();
                let mut high = f.normal[axis] > 0;
                let (color, material) = if f.water {
                    if self.submerged {
                        high = !high;
                    }
                    let color = tile.shore.map_or_else(
                        || {
                            if let Some(kind) = tile.surface.water.filter(|_| tile.column.is_none())
                            {
                                let rgb = BrickId::try_from(tile.tone).unwrap().decode().color;
                                water_color(rgb, kind)
                            } else {
                                0x409dc8
                            }
                        },
                        |shore| water_color(shore.water, shore.kind),
                    );
                    (color, BOX)
                } else {
                    let paint = finish_at(
                        i32::from(a) - i32::from(f.normal[0] > 0),
                        i32::from(c) - i32::from(f.normal[2] > 0),
                    );
                    if paint.opacity == 0 {
                        continue;
                    }
                    let studs = f.normal[1] > 0
                        && !(covered && frustum_world::elevation(b) == tile.surface.elevation);
                    (paint.color, painted(if studs { PLATE } else { BOX }, paint))
                };
                self.check(2)?;
                self.face(
                    [
                        (x + i32::from(a)) as f32,
                        frustum_world::elevation(b) as f32 / 3.,
                        (z + i32::from(c)) as f32,
                    ],
                    [f32::from(u - a), f32::from(v - b) / 3., f32::from(w - c)],
                    axis,
                    high,
                    color,
                    material,
                );
            }
            if let Some(basin) = tile.basin {
                if let Some(spring) = basin.spring.filter(|_| !self.submerged) {
                    let rgb = BrickId::try_from(tile.tone)
                        .map_err(|e| e.to_string())?
                        .decode()
                        .color;
                    self.waterfall(
                        [x as f32, 0., z as f32],
                        spring,
                        water_color(rgb, tile.surface.water.unwrap_or_default()),
                    )?;
                }
            }
            if let (Some(feature), Some(coverage)) = (tile.feature(), coverage) {
                if feature.id.starts_with("building.") || world.is_large_template(feature.id) {
                    ChunkView::mark(&mut self.buildings, plot, [x, z]);
                }
                self.feature_parts(
                    world,
                    plot,
                    feature,
                    &coverage.parts,
                    [x, tile.feature_y, z],
                    None,
                )?;
            }
            return Ok(());
        }
        let mut y = tile.surface.elevation;
        let mut base = -1;
        if let Some(shore) = tile.shore {
            base = shore.base();
            ChunkView::mark(&mut self.shores, plot, [x, z]);
        } else if let Some(basin) = tile.basin {
            let at = [x as f32, 0., z as f32];
            if !self.submerged {
                let rgb = BrickId::try_from(tile.tone)
                    .map_err(|e| e.to_string())?
                    .decode()
                    .color;
                let water = water_color(rgb, tile.surface.water.unwrap_or_default());
                if let Some(spring) = basin.spring {
                    self.waterfall(at, spring, water)?;
                }
                self.cuboid([at[0], -1. / 3., at[2]], [side, 1. / 3., side], water, BOX)?;
                // Omit submerged reefs, but keep the bridge above the waterline.
                if let Some(f) = tile.feature().filter(|f| f.id == "paving.bridge") {
                    let coverage = world.stud_coverage_at(plot, &f);
                    self.feature_parts(
                        world,
                        plot,
                        f,
                        &coverage.parts,
                        [x, tile.feature_y, z],
                        None,
                    )?;
                }
                return Ok(());
            }
            // A diver sees the underside of the surface at sea level.
            self.check(2)?;
            self.face(at, [side, 0., side], 1, false, 0x68d4df, BOX);
            y = -basin.depth;
            base = y - 1;
        }
        // Keep the region's surface framing. Divers also see the sides of
        // shallower beds and the shared Quad beneath each detailed shore.
        let bottom = if self.submerged {
            frustum_world::COAST_BASE
        } else {
            -1
        };
        if bottom < base {
            let paint = tile.shore.map_or_else(|| tile.plates[0].0, |s| s.support());
            let finish = BrickId::try_from(paint)
                .map_err(|e| e.to_string())?
                .decode();
            let seal = base - i32::from(tile.shore.is_some());
            if bottom < seal && finish.opacity != 0 {
                self.cuboid(
                    [x as f32, bottom as f32 / 3., z as f32],
                    [side, (seal - bottom) as f32 / 3., side],
                    finish.color,
                    painted(COLUMN, finish),
                )?;
            }
            if seal < base && finish.opacity != 0 {
                self.walls([x as f32, z as f32], [side, side], seal, base, finish)?;
            }
        }
        let coverage = tile
            .feature()
            .as_ref()
            .map(|f| world.stud_coverage_at(plot, f));
        // Keep relief on any exposed portion of this 8×8 plate. Both
        // renderers shade it only on visible pixels.
        let covered_ground = coverage.as_ref().is_some_and(|c| c.ground == u64::MAX);
        for &(raw, dx, dz) in &tile.plates {
            let id = BrickId::try_from(raw).map_err(|e| e.to_string())?;
            let brick = id.brick().map_err(|e| e.to_string())?;
            let [w, d] = Piece::new([0; 3], brick).footprint().map(|n| n as f32);
            let (u, v) = ((x + dx) as f32, (z + dz) as f32);
            if let Some(shore) = tile.shore {
                // Water follows the logical heights. Solid walls and tops
                // come from the physical layers once all visible plots are known.
                if shore.heights[(4 * (dz / 2) + dx / 2) as usize] < 0 {
                    self.check(2)?;
                    let water = if self.submerged {
                        0x68d4df
                    } else {
                        water_color(shore.water, shore.kind)
                    };
                    self.face([u, 0., v], [w, 0., d], 1, !self.submerged, water, BOX);
                }
                continue;
            }
            let finish = id.decode();
            if finish.opacity == 0 {
                continue;
            }
            self.walls([u, v], [w, d], base, y, finish)?;
            self.check(2)?;
            let kind = if brick.shape == Shape::Brick && !covered_ground {
                PLATE
            } else {
                BOX
            };
            self.face(
                [u, y as f32 / 3., v],
                [w, 0., d],
                1,
                true,
                finish.color,
                painted(kind, finish),
            );
        }
        let (Some(feature), Some(coverage)) = (tile.feature(), coverage) else {
            return Ok(());
        };
        if feature.id.starts_with("building.") {
            ChunkView::mark(&mut self.buildings, plot, [x, z]);
        } else if world.is_large_template(feature.id) {
            ChunkView::mark(&mut self.buildings, plot, [x, z]);
            let chunk = chunk_of(plot);
            let view = self.buildings.get_mut(&chunk).unwrap();
            if let Some(site) = world.scenery_at(plot) {
                for owner in site.plots().filter(|&p| chunk_of(p) == chunk) {
                    let [u, v] = owner.map(|n| n.rem_euclid(PLOTS));
                    view.scenery |= 1 << (v * PLOTS + u);
                }
            }
        }
        self.feature_parts(
            world,
            plot,
            feature,
            &coverage.parts,
            [x, tile.feature_y, z],
            None,
        )
    }

    fn building_edges(&mut self, world: &World) -> Result<(), String> {
        for (chunk, view) in std::mem::take(&mut self.buildings) {
            let [cx, cz] = origin(chunk)?;
            // An 8×8 or smaller brick reaching a visible plot can only
            // start one plot west, north or northwest, in this same chunk.
            let west = (view.visible & !u64::from_le_bytes([1; 8])) >> 1;
            let north = (view.visible | west) >> PLOTS;
            // A scenery beam can reach a visible plot from anywhere in its site.
            let mut owners = (west | north | view.scenery) & !view.visible;
            while owners != 0 {
                self.check(0)?;
                let i = owners.trailing_zeros() as i32;
                owners &= owners - 1;
                let [u, v] = [i % PLOTS, i / PLOTS];
                let plot = [cx + u, cz + v];
                let tile = world.visible_plot(plot)?;
                let Some(feature) = tile
                    .feature()
                    .filter(|f| f.id.starts_with("building.") || world.is_large_template(f.id))
                else {
                    continue;
                };
                let coverage = world.stud_coverage_at(plot, &feature);
                let x = view.offset[0] + u * PLOT_STUDS;
                let z = view.offset[1] + v * PLOT_STUDS;
                self.feature_parts(
                    world,
                    plot,
                    feature,
                    &coverage.parts,
                    [x, tile.feature_y, z],
                    Some(&view),
                )?;
            }
        }
        Ok(())
    }

    fn feature_parts(
        &mut self,
        world: &World,
        plot: [i32; 2],
        feature: Feature<'_>,
        masks: &[u64],
        [x, y, z]: [i32; 3],
        fringe: Option<&ChunkView>,
    ) -> Result<(), String> {
        let [ox, oz] = feature.offset;
        for (p, &hidden) in feature.parts.iter().zip(masks) {
            if world.missing_part(plot, y, feature.offset, p) {
                continue;
            }
            let [dx, dy, dz] = p.at;
            if let Some(view) = fringe {
                // Ownership follows the mounted footprint, including for
                // doors whose posed mesh can swing outside the chunk.
                let id = BrickId::try_from(p.brick_id).map_err(|e| e.to_string())?;
                let brick = id.brick().map_err(|e| e.to_string())?;
                let [w, d] = Piece::new(p.at, brick).footprint();
                if !view.touches(
                    x + ox + dx - view.offset[0],
                    z + oz + dz - view.offset[1],
                    w,
                    d,
                ) {
                    continue;
                }
            }
            let (posed, [sx, sz]) = p.posed();
            let at = [
                (x + ox + dx) as f32 + sx as f32,
                (y + dy) as f32 / 3.,
                (z + oz + dz) as f32 + sz as f32,
            ];
            let id = BrickId::try_from(posed).map_err(|e| e.to_string())?;
            self.feature_part(id, at, hidden)?;
        }
        Ok(())
    }

    fn feature_part(&mut self, id: BrickId, at: [f32; 3], hidden: u64) -> Result<(), String> {
        let finish = id.decode();
        if finish.opacity == 0 {
            return Ok(());
        }
        let brick = id.brick().map_err(|e| e.to_string())?;
        let [w, d] = Piece::new([0; 3], brick).footprint().map(|n| n as f32);
        if matches!(brick.shape, Shape::Brick | Shape::Tile) {
            let h = if brick.height == Height::Full {
                4. / 3.
            } else {
                1. / 3.
            };
            // Rectangles stay at twelve triangles even with partial cover.
            let kind =
                if brick.shape == Shape::Brick && finish.transmission != 7 && hidden != u64::MAX {
                    PLATE
                } else {
                    BOX
                };
            return self.cuboid(at, [w, h, d], finish.color, painted(kind, finish));
        }
        let key = (id.raw(), hidden);
        if let std::collections::hash_map::Entry::Vacant(slot) = self.meshes.entry(key) {
            slot.insert(mesh(brick, finish.color, hidden)?);
        }
        let faces = &self.meshes[&key];
        self.check(faces.len())?;
        let part = painted(0, finish);
        let output = if transparent(part) {
            &mut self.glass
        } else {
            &mut self.faces
        };
        output.extend(faces.iter().map(|t| {
            Triangle {
                part,
                points: t
                    .points
                    .map(|[a, b, c]| [a + at[0] + w * 0.5, b + at[1], c + at[2] + d * 0.5]),
                ..*t
            }
        }));
        Ok(())
    }

    // Resolve each visible chunk once and release it before the next.
    // Draw the full footprint of every touching piece to preserve its rims.
    fn shore_layers(&mut self, world: &World) -> Result<(), String> {
        for (chunk, view) in std::mem::take(&mut self.shores) {
            self.check(0)?;
            let layers = world.shore_layers(chunk)?;
            let [cx, cz] = origin(chunk)?;
            for v in 0..PLOTS {
                for u in 0..PLOTS {
                    self.shore_bricks(
                        &view,
                        [u * PLOT_STUDS, v * PLOT_STUDS],
                        layers.owned([cx + u, cz + v]),
                    )?;
                }
            }
        }
        Ok(())
    }

    fn shore_bricks(
        &mut self,
        view: &ChunkView,
        [u, v]: [i32; 2],
        parts: &[ShoreBrick],
    ) -> Result<(), String> {
        // Contiguous courses with the same design and footprint
        // can share their walls. Keep all exposed tops.
        let mut ordered: Vec<_> = parts.iter().collect();
        ordered.sort_unstable_by_key(|p| (p.at[0], p.at[2], p.brick_id, p.at[1]));
        let mut pieces = ordered.into_iter().peekable();
        while let Some(p) = pieces.next() {
            let [dx, base, dz] = p.at;
            let id = BrickId::try_from(p.brick_id).map_err(|e| e.to_string())?;
            let brick = id.brick().map_err(|e| e.to_string())?;
            let [w, d] = Piece::new([0; 3], brick).footprint();
            let x = u + dx;
            let z = v + dz;
            if !view.touches(x, z, w, d) {
                continue;
            }
            let h = if brick.height == Height::Full { 4 } else { 1 };
            let mut top = base + h;
            let mut exposed = p.exposed;
            while !exposed && (h == 4 || top - base < 3) {
                let Some(next) =
                    pieces.next_if(|q| q.brick_id == p.brick_id && q.at == [dx, top, dz])
                else {
                    break;
                };
                exposed = next.exposed;
                top += h;
            }
            if !self.submerged && top <= -1 {
                continue;
            }
            let x = (view.offset[0] + x) as f32;
            let z = (view.offset[1] + z) as f32;
            let size = [w as f32, d as f32];
            let finish = id.decode();
            if finish.opacity == 0 {
                continue;
            }
            self.walls([x, z], size, base, top, finish)?;
            if exposed {
                self.check(2)?;
                self.face(
                    [x, top as f32 / 3., z],
                    [size[0], 0., size[1]],
                    1,
                    true,
                    finish.color,
                    painted(PLATE, finish),
                );
            }
        }
        Ok(())
    }

    // One face per side. Both renderers shade joints down from the top,
    // preserving the original stack even where sea level hides its base.
    fn walls(
        &mut self,
        [x, z]: [f32; 2],
        [w, d]: [f32; 2],
        base: i32,
        top: i32,
        finish: Parameters,
    ) -> Result<(), String> {
        let bottom = if self.submerged { base } else { base.max(-1) };
        let part = painted(STACK + (top - base) as u32, finish);
        let at = [x, bottom as f32 / 3., z];
        let size = [w, (top - bottom) as f32 / 3., d];
        self.check(8)?;
        for axis in [0, 2] {
            for high in [false, true] {
                self.face(at, size, axis, high, finish.color, part);
            }
        }
        Ok(())
    }

    // Match the narrow falling sheet and the spring crossing the bank
    // in the browser's plot geometry. Only the bank height is in Quads.
    fn waterfall(
        &mut self,
        [x, _, z]: [f32; 3],
        spring: [i32; 3],
        color: u32,
    ) -> Result<(), String> {
        let [dx, height, dz] = spring.map(|n| n as f32);
        let x = x + 4. + dx * 3.86;
        let z = z + 4. + dz * 3.86;
        let h = height / 3. + 0.21;
        let (w, d) = if dx == 0. { (3., 0.2) } else { (0.2, 3.) };
        self.cuboid([x - w / 2., 0., z - d / 2.], [w, h, d], color, BOX)?;
        self.cuboid(
            [x + (dx - 1.) * 1.5, h - 0.2, z + (dz - 1.) * 1.5],
            [3., 0.2, 3.],
            color,
            BOX,
        )
    }

    // Same reduced display geometry as the browser's medium-detail bricks.
    // Mark studded tops for per-pixel shading rather than tessellating studs.
    fn cuboid(&mut self, at: [f32; 3], size: [f32; 3], rgb: u32, part: u32) -> Result<(), String> {
        let (kind, bits) = surface(part);
        self.check(if kind == COLUMN { 10 } else { 12 })?;
        for axis in 0..3 {
            for high in [false, true] {
                let top = axis == 1 && high;
                let surface = match kind {
                    COLUMN if top => continue,
                    PLATE if !top => BOX | (bits << FINISH_SHIFT),
                    _ => part,
                };
                self.face(at, size, axis, high, rgb, surface);
            }
        }
        Ok(())
    }

    fn face(&mut self, at: [f32; 3], size: [f32; 3], axis: usize, high: bool, rgb: u32, part: u32) {
        let u = (axis + 1) % 3;
        let v = (axis + 2) % 3;
        let mut a = at;
        if high {
            a[axis] += size[axis];
        }
        let mut b = a;
        let mut c = a;
        b[u] += size[u];
        c[v] += size[v];
        let mut d = b;
        d[v] += size[v];
        let mut normal = [0.; 3];
        normal[axis] = if high { 1. } else { -1. };
        let faces = if transparent(part) {
            &mut self.glass
        } else {
            &mut self.faces
        };
        for points in [[a, b, c], [c, b, d]] {
            faces.push(Triangle {
                part,
                points,
                normal,
                rgb,
            });
        }
    }

    fn avatar(&mut self, player: Figure, at: [f32; 3]) -> Result<(), String> {
        let state = player.state;
        let [vx, vy, vz] = state.velocity;
        let frame = if !state.grounded {
            if vy > 6. {
                9
            } else if vy < -6. {
                11
            } else {
                10
            }
        } else if vx.hypot(vz) > 0.01 {
            1 + (state.distance.rem_euclid(4.4) * 8. / 4.4).round() as i32 % 8
        } else {
            0
        };
        let (shirt, arm) = fabric::fabric(player.id);
        let mesh = avatar_mesh(frame, srgb(arm))?;
        self.check(mesh.triangle_count())?;
        let feet = at[1] + state.sole_lift as f32;
        let (s, c) = (std::f64::consts::PI + player.yaw).sin_cos();
        let (s, c) = (s as f32, c as f32);
        let rotate = |[x, y, z]: [f32; 3]| [x * c + z * s, y, z * c - x * s];
        self.faces
            .extend(triangles(&mesh, srgb(shirt)).map(|t| Triangle {
                normal: rotate(t.normal),
                points: t.points.map(|p| {
                    let [x, y, z] = rotate(p);
                    [at[0] + x, feet + y, at[2] + z]
                }),
                ..t
            }));
        Ok(())
    }
}

fn mesh(mut brick: Brick, rgb: u32, hidden: u64) -> Result<Vec<Triangle>, String> {
    brick.dimensions.include_bottom_pockets = false;
    let mesh = if hidden == 0 {
        brick.mesh()
    } else {
        brick.mesh_with_hidden_studs(&stud_rows(hidden))
    }
    .map_err(|e| e.to_string())?;
    Ok(triangles(&mesh, rgb).collect())
}

fn triangles(mesh: &frustum_brick::Mesh, rgb: u32) -> impl Iterator<Item = Triangle> + '_ {
    mesh.positions
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .map(move |(i, p)| Triangle {
            part: 0,
            points: p.map(|v| v.map(|c| c / 10.)),
            normal: mesh.normals[i * 3],
            rgb: mesh.colors.get(i).copied().flatten().unwrap_or(rgb),
        })
}

fn srgb(linear: [f32; 3]) -> u32 {
    let [r, g, b] = linear.map(|v| {
        let v = if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        };
        (v * 255.).round() as u8
    });
    u32::from_be_bytes([0, r, g, b])
}

#[cfg(test)]
mod tests {
    use super::*;
    use frustum_content::{Pack, Registry};
    use std::time::Duration;

    fn world() -> World {
        let library = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../content");
        let bytes = Registry::load(library).unwrap().compile().unwrap();
        World::new_with_version(42, Pack::from_bytes(&bytes).unwrap(), 1).unwrap()
    }

    #[test]
    fn live_avatar_plants_a_boot_at_the_support_height_throughout_the_stride() {
        let mut scene = Scene::new(Instant::now() + Duration::from_secs(3), false);
        let (shirt, arm) = fabric::fabric(2);
        for sole_lift in [0., 0.22] {
            let mut resting = 0;
            for frame in 0..=8 {
                let player = Figure {
                    id: 2,
                    state: State {
                        position: [1., 4., 3.],
                        velocity: if frame == 0 { [0.; 3] } else { [0., 0., -8.] },
                        grounded: true,
                        sole_lift,
                        distance: f64::from(frame - 1).max(0.) * 4.4 / 8.,
                        respawns: 0,
                        health: 100,
                        damage_per_second: 0,
                    },
                    yaw: 0.7,
                    gaze: (0., 0.),
                };
                scene.faces.clear();
                scene.avatar(player, [1., 4., 3.]).unwrap();
                let heights = scene.faces.iter().flat_map(|t| t.points.map(|p| p[1]));
                let bottom = heights.clone().fold(f32::INFINITY, f32::min);
                assert_eq!(bottom, 4. + sole_lift as f32, "frame {frame}");
                let planted = heights.filter(|&y| y == bottom).count();
                if frame == 0 {
                    resting = planted;
                }
                assert!(planted * 2 >= resting, "frame {frame}");
                for color in [srgb(shirt), srgb(arm)] {
                    assert!(scene.faces.iter().any(|t| t.rgb == color));
                }
            }
        }
    }

    #[test]
    fn finish_survives_boxes_and_cached_meshes_and_invisible_parts_are_skipped() {
        let mut scene = Scene::new(Instant::now() + Duration::from_secs(3), false);
        let mut design = Parameters::new(2, 1, 0xabcdef);
        design.shape_type = Shape::Slope as u8;
        design.opacity = 0;
        scene
            .feature_part(BrickId::encode(design).unwrap(), [0.; 3], 0)
            .unwrap();
        assert!(scene.meshes.is_empty() && scene.glass.is_empty() && scene.faces.is_empty());

        design.opacity = 4;
        design.ior_code = 6;
        design.roughness = 3;
        let id = BrickId::encode(design).unwrap();
        for x in [0., 2.] {
            scene.feature_part(id, [x, 0., 0.], 0).unwrap();
        }
        assert_eq!(scene.glass.len(), 2 * scene.meshes[&(id.raw(), 0)].len());
        assert!(scene.glass.iter().all(|t| t.part == painted(0, design)));

        design.shape_type = Shape::Brick as u8;
        design.opacity = 7;
        design.metalness = 1;
        design.emission = 6;
        scene
            .feature_part(BrickId::encode(design).unwrap(), [4., 0., 0.], 0)
            .unwrap();
        design.transmission = 2;
        scene
            .feature_part(BrickId::encode(design).unwrap(), [6., 0., 0.], 0)
            .unwrap();
        let faces = scene.into_faces();
        assert_eq!(faces.partition_point(|t| !transparent(t.part)), 12);
        design.transmission = 0;
        for t in &faces[..12] {
            assert_eq!(surface(t.part).1, design.material_bits());
            assert_eq!(
                surface(t.part).0,
                if t.normal[1] > 0. { PLATE } else { BOX }
            );
        }
        assert!(faces[12..].iter().all(|t| transparent(t.part)));
    }

    #[test]
    fn live_mesh_cache_keeps_rotated_partial_coverage_separate() {
        let mut scene = Scene::new(Instant::now() + Duration::from_secs(3), false);
        let mut design = Parameters::new(2, 3, 0x346625);
        design.shape_type = Shape::InvertedSlope as u8;
        design.direction = 1;
        let id = BrickId::encode(design).unwrap();
        // The rotated footprint is 3×2. Cover different single studs,
        // then reuse the first partial mesh after rendering the bare body.
        let mut counts = Vec::new();
        for hidden in [0, 1 << 10, 1, u64::MAX, 1 << 10] {
            scene.faces.clear();
            scene.feature_part(id, [0.; 3], hidden).unwrap();
            let mut exposed = 0u64;
            for [x, y, z] in scene.faces.iter().flat_map(|t| t.points) {
                if y > 4. / 3. + 0.01 {
                    exposed |= 1 << (z as u32 * 8 + x as u32);
                }
            }
            assert_eq!(exposed, 0x0707 & !hidden);
            counts.push(scene.faces.len());
        }
        assert!(counts[0] > counts[1] && counts[1] > counts[3]);
        assert_eq!(counts[1], counts[4]);
        assert_eq!(scene.meshes.len(), 4);
    }

    #[test]
    fn live_plates_keep_partial_relief_without_extra_triangles() {
        let mut scene = Scene::new(Instant::now() + Duration::from_secs(3), false);
        let mut design = Parameters::new(2, 3, 0xabc123);
        design.direction = 1;
        design.emission = 3;
        let id = BrickId::encode(design).unwrap();
        for (hidden, kind) in [(0, PLATE), (0x0703, PLATE), (u64::MAX, BOX)] {
            scene.faces.clear();
            scene.feature_part(id, [0.; 3], hidden).unwrap();
            assert_eq!(scene.faces.len(), 12);
            for t in &scene.faces {
                let expected = if t.normal[1] > 0. { kind } else { BOX };
                assert_eq!(t.part, painted(expected, design));
            }
        }
    }

    #[test]
    fn live_plot_uses_feature_coverage_for_ground_and_tree_parts() {
        let mut world = world();
        world.edit_terrain([0, 0], 12).unwrap();
        world.place_structure([0, 0], "tall-pine").unwrap();
        world
            .pave([1, 0], [1, 0], 12, frustum_world::Paving::Path)
            .unwrap();
        for (plot, expected) in [([0, 0], PLATE), ([1, 0], BOX)] {
            let mut scene = Scene::new(Instant::now() + Duration::from_secs(3), false);
            scene
                .plot(&mut world.terrain_sampler(), plot, [0, 0])
                .unwrap();
            let ground: Vec<_> = scene
                .faces
                .iter()
                .filter(|t| t.normal[1] == 1. && t.points[0][1] == 4.)
                .map(|t| surface(t.part).0)
                .collect();
            assert_eq!(ground, [expected; 2]);
            if plot == [0, 0] {
                // Four inverted slopes cap the trunk at layer 24. Its
                // central four studs must not show through the branches.
                assert!(!scene
                    .faces
                    .iter()
                    .any(|t| t.points[0][1] == 12. && surface(t.part).0 == PLATE));
                assert!(scene.meshes.keys().any(|&(_, hidden)| hidden == u64::MAX));
            }
        }

        // A fork and a lower tip in each orientation have one of two studs
        // covered. Check the actual live plot, including its mesh cache.
        world.place_structure([0, 0], "tall-oak").unwrap();
        let mut scene = Scene::new(Instant::now() + Duration::from_secs(3), false);
        scene
            .plot(&mut world.terrain_sampler(), [0, 0], [0, 0])
            .unwrap();
        let mut saved = 0;
        for (&(raw, hidden), faces) in &scene.meshes {
            if hidden != 0 && hidden != u64::MAX {
                let brick = BrickId::try_from(raw).unwrap().brick().unwrap();
                let full = mesh(brick, 0, 0).unwrap();
                assert_eq!(hidden.count_ones(), 1);
                assert_eq!(full.len() - faces.len(), 12);
                saved += full.len() - faces.len();
            }
        }
        assert_eq!(saved, 96);
    }

    #[test]
    fn live_door_hardware_uses_the_turned_mesh_and_hinge_offset() {
        use frustum_brick::id::HANDLE_COLORS;
        use frustum_world::{DoorLayout, Plan, Structure};
        for (door_layout, hinges) in [
            (DoorLayout::Auto, &[10.15_f32][..]),
            (DoorLayout::Right, &[13.85][..]),
            (DoorLayout::Double, &[8.15, 15.85][..]),
        ] {
            let mut world = world();
            world
                .place_building(Structure {
                    template: None,
                    id: "house".into(),
                    plot: [0, 0],
                    elevation: 12,
                    plan: Plan {
                        door_layout,
                        handle_color: 31,
                        ..Plan::default()
                    },
                })
                .unwrap();
            let mut scene = Scene::new(Instant::now() + Duration::from_secs(3), false);
            scene
                .plot(&mut world.terrain_sampler(), [1, 2], [8, 16])
                .unwrap();
            let mut seen = vec![false; hinges.len()];
            for face in scene.faces.iter().filter(|t| t.rgb == HANDLE_COLORS[31]) {
                for [x, _, z] in face.points {
                    // Inward-open handles align with the hinges inside the entry.
                    let hinge = hinges
                        .iter()
                        .position(|h| (x - h).abs() < 0.15)
                        .expect("handle outside the expected hinge positions");
                    assert!(z < 20.);
                    seen[hinge] = true;
                }
            }
            assert!(seen.into_iter().all(|v| v), "{door_layout:?}");
        }
    }

    #[test]
    fn windows_follow_opaque_geometry_in_the_accelerated_frame() {
        use frustum_world::{live::RenderRegion, Structure};
        let mut world = world();
        world
            .place_building(Structure {
                template: None,
                id: "house".into(),
                plot: [0, 0],
                elevation: 12,
                plan: Default::default(),
            })
            .unwrap();
        let panes = world
            .chunk([0, 0])
            .unwrap()
            .parts
            .iter()
            .filter(|p| BrickId::try_from(p.brick_id).unwrap().decode().transmission == 7)
            .count();
        assert!(panes > 0);
        let snapshot = Snapshot {
            request: Render::Region(RenderRegion {
                chunk: [0, 0],
                radius: 0,
                width: 128,
                height: 128,
            }),
            world: Arc::new(world),
            revision: 1,
            tick: 0,
            players: vec![],
        };
        let result = snapshot
            .render(Instant::now() + Duration::from_secs(3), |frame| {
                let (solid, glass) = frame.scene.split_at(frame.scene.len() - 12 * panes);
                assert!(solid.iter().all(|t| !transparent(t.part)));
                assert!(glass
                    .iter()
                    .all(|t| transparent(t.part) && surface(t.part).0 == BOX));
                Some(vec![0; 128 * 128 * 3])
            })
            .unwrap();
        assert_eq!(result["renderer"], "wgpu");
    }

    #[test]
    fn culling_preserves_nearby_and_steep_views() {
        let fov = 68_f32.to_radians();
        let wedge = Wedge::new(([0.; 3], [0., 0., -1.], fov), 4. / 3.).unwrap();
        assert!(wedge.includes(70., -90.));
        assert!(wedge.includes(0., 8.));
        assert!(!wedge.includes(0., 80.));
        assert!(!wedge.includes(-90., 0.));
        assert!(Wedge::new(([0.; 3], [0., -1., -0.02], fov), 1.).is_none());
    }

    #[test]
    fn dry_cut_exposes_both_the_water_and_the_rock_below_it() {
        let mut world = world();
        let coral = [-1, -2];
        let bed = -(world.visible_plot(coral).unwrap().basin.unwrap().depth as f32) / 3.;
        world.edit_terrain([0, -2], -600).unwrap();
        let mut scene = Scene::new(Instant::now() + Duration::from_secs(3), false);
        scene
            .plot(&mut world.terrain_sampler(), coral, [0, 0])
            .unwrap();
        for (low, high) in [(-200., bed), (bed, 0.)] {
            assert!(
                scene.faces.iter().any(|tri| {
                    tri.points.iter().all(|p| p[0] == 8.)
                        && tri.points.iter().any(|p| (p[1] - low).abs() < 0.0001)
                        && tri.points.iter().any(|p| (p[1] - high).abs() < 0.0001)
                }),
                "missing east face from {low} to {high}"
            );
        }
    }

    #[test]
    fn diving_reveals_the_reef_at_bed_height_and_seals_the_bank() {
        // Use the original seed 42 reef, bank and waterfall coordinates.
        let world = world();
        let coral = [-1, -2];
        let bed = -(world.visible_plot(coral).unwrap().basin.unwrap().depth as f32) / 3.;
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut above = Scene::new(deadline, false);
        above
            .plot(&mut world.terrain_sampler(), coral, [0, 0])
            .unwrap();
        assert!(above
            .faces
            .iter()
            .flat_map(|t| t.points)
            .all(|p| (-1. / 3. ..=0.).contains(&p[1])));
        above
            .plot(&mut world.terrain_sampler(), [18, -15], [8, 0])
            .unwrap();
        assert!(above
            .faces
            .iter()
            .flat_map(|t| t.points)
            .any(|p| p[1] > 11. / 3.));

        let mut below = Scene::new(deadline, true);
        below
            .plot(&mut world.terrain_sampler(), coral, [0, 0])
            .unwrap();
        assert!(below
            .faces
            .iter()
            .any(|t| surface(t.part).0 == PLATE && t.points[0][1] == bed));
        let highest = below
            .faces
            .iter()
            .filter(|t| surface(t.part).0 == PLATE)
            .map(|t| t.points[0][1])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!((highest - (bed + 5. / 3.)).abs() < 1e-5);
        below.faces.clear();
        let bank = [3, -8];
        below
            .plot(&mut world.terrain_sampler(), bank, [0, 0])
            .unwrap();
        let tile = world.visible_plot(bank).unwrap();
        let shore = tile.shore.unwrap();
        above.faces.clear();
        above
            .plot(&mut world.terrain_sampler(), bank, [0, 0])
            .unwrap();
        for scene in [&mut above, &mut below] {
            scene.shore_layers(&world).unwrap();
            // The top of a spanning piece can be covered in some cells.
            // Compare the highest face at each logical 2×2 cell centre.
            let mut covered = [i32::MIN; 16];
            for t in scene.faces.iter().filter(|t| t.normal[1] > 0.).step_by(2) {
                let [[x, y, z], [_, _, end_z], [end_x, _, _]] = t.points;
                let top = (y * 3.).round() as i32;
                assert_eq!(surface(t.part).0, if top == 0 { BOX } else { PLATE });
                for (i, highest) in covered.iter_mut().enumerate() {
                    let [u, v] = [i % 4, i / 4].map(|p| (p * 2 + 1) as f32);
                    if (x..end_x).contains(&u) && (z..end_z).contains(&v) {
                        *highest = (*highest).max(top);
                    }
                }
            }
            assert_eq!(
                covered,
                shore
                    .heights
                    .map(|h| if scene.submerged { h } else { h.max(0) })
            );
        }
        let seal = (shore.base() - 1) as f32 / 3.;
        assert!(below.faces.iter().any(|t| surface(t.part).0 == COLUMN
            && t.normal[1] == 0.
            && t.points.iter().any(|p| p[1] < bed)
            && t.points.iter().any(|p| (p[1] - seal).abs() < 1e-5)));
    }

    #[test]
    fn a_tower_step_draws_once_even_if_only_its_far_corner_is_visible() {
        use frustum_world::{Kind, Plan, Structure};
        let mut world = world();
        world
            .place_building(Structure {
                template: None,
                id: "tower".into(),
                plot: [-2, -2],
                elevation: 12,
                plan: Plan {
                    kind: Kind::Tower,
                    direction: 1,
                    ..Plan::default()
                },
            })
            .unwrap();
        // Use the southeast plot as the scene origin. The lowest rotated
        // tread spans all four plots and is owned by the northwest one.
        let plots = [[-2, -2], [-1, -2], [-2, -1], [-1, -1]];
        for visible in [2, 4, 8, 14, 15] {
            let mut scene = Scene::new(Instant::now() + Duration::from_secs(3), false);
            for (i, plot) in plots.into_iter().enumerate() {
                if visible & (1 << i) != 0 {
                    scene
                        .plot(
                            &mut world.terrain_sampler(),
                            plot,
                            plot.map(|p| (p + 1) * 8),
                        )
                        .unwrap();
                }
            }
            scene.building_edges(&world).unwrap();
            let y = 16. / 3.;
            let underside = [[-2., y, -2.], [-2., y, 2.], [3., y, -2.]];
            assert_eq!(
                scene.faces.iter().filter(|t| t.points == underside).count(),
                1,
                "visible plots {visible:04b}"
            );
        }
    }

    #[test]
    fn spanning_shore_bricks_draw_once_even_with_the_owner_culled() {
        let mut design = frustum_brick::id::Parameters::new(2, 4, 0xacebee);
        design.direction = 1;
        design.height = Height::Full;
        let brick_id = BrickId::encode(design).unwrap().raw();
        let pieces = [-4, 0, 4].map(|y| ShoreBrick {
            brick_id,
            at: [6, y, 2],
            exposed: y == 4,
            hidden_studs: 0,
        });
        let mut scene = Scene::new(Instant::now() + Duration::from_secs(3), true);
        for visible in [2, 3, 4] {
            scene.faces.clear();
            let view = ChunkView {
                offset: [-8, 0],
                visible,
                scenery: 0,
            };
            scene.shore_bricks(&view, [0, 0], &pieces).unwrap();
            if visible == 4 {
                assert!(scene.faces.is_empty());
            } else {
                assert_eq!(scene.faces.len(), 10);
                assert!(scene.faces[..8]
                    .iter()
                    .all(|t| t.part == painted(STACK + 12, design)));
                let top = scene.faces[8];
                assert_eq!(top.part, painted(PLATE, design));
                assert_eq!(top.points[0], [-2., 8. / 3., 2.]);
                assert_eq!(top.points[2], [2., 8. / 3., 2.]);
            }
        }
    }

    #[test]
    fn terrain_walls_encode_all_layers_even_when_clipped() {
        let mut scene = Scene::new(Instant::now() + Duration::from_secs(3), false);
        for (base, top) in [(-1, 1), (-1, 142), (-19, 3)] {
            scene.faces.clear();
            scene
                .walls([0.; 2], [8.; 2], base, top, Parameters::new(8, 8, 0))
                .unwrap();
            assert_eq!(scene.faces.len(), 8);
            for t in &scene.faces {
                assert_eq!(surface(t.part).0, STACK + (top - base) as u32);
                let ys = t.points.map(|p| (3. * p[1]).round() as i32);
                assert!(ys.contains(&-1) && ys.contains(&top));
            }
        }
    }

    #[test]
    fn geometry_limit_accounts_for_each_visible_face() {
        let mut scene = Scene::new(Instant::now() + Duration::from_secs(3), false);
        scene.cuboid([0.; 3], [1.; 3], 0, COLUMN).unwrap();
        assert_eq!(scene.faces.len(), 10);
        scene.cuboid([0.; 3], [1.; 3], 0, PLATE).unwrap();
        assert_eq!(scene.faces.len(), 22);
        let mut glass = Parameters::new(1, 1, 0);
        glass.transmission = 7;
        scene
            .cuboid([0.; 3], [1.; 3], 0, painted(BOX, glass))
            .unwrap();
        assert!(scene.check(MAX_TRIANGLES - 34).is_ok());
        assert_eq!(scene.check(MAX_TRIANGLES - 33).unwrap_err(), LIMIT);
    }
}
