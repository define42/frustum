//! Render a captured multiplayer revision without holding the editor or game.
//! The worker generates just the visible plots, in local stud coordinates.
use crate::render::live;
pub use crate::render::Triangle;
use base64::{engine::general_purpose::STANDARD, Engine};
use frustum_brick::{architecture::Piece, id::BrickId, Brick, Height, Shape};
use frustum_world::{avatar_brick, camera, live::Render, origin, State, World, PLOTS, PLOT_STUDS};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Arc, time::Instant};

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

/// Shared local coordinates and camera for the server's native renderer.
/// A backend returns packed RGB8, or None to use the CPU renderer.
pub struct Frame<'a> {
    pub scene: &'a [Triangle],
    pub width: u32,
    pub height: u32,
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub pixels_per_stud: f32,
    pub vertical_fov: Option<f32>,
    pub landscape: Option<LandscapeFrame>,
}

/// The immutable world and chunk origin needed for the browser horizon mesh.
pub struct LandscapeFrame {
    pub world: Arc<World>,
    pub chunk: [i32; 2],
    pub offset: [f32; 2],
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
    pub camera_settings: Option<frustum_world::live::CameraSettings>,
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
        let (center, radius, frame, viewer, settings) = match self.request {
            Render::Region(args) => {
                let center = origin(args.chunk)?.map(|p| p + PLOTS / 2);
                (
                    center,
                    PLOTS / 2 + i32::from(args.radius) * PLOTS,
                    None,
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
                (center, REACH, Some(frame), Some(player.id), player.camera_settings)
            }
        };
        // Subtract in f64 before converting to f32, including at the signed
        // grid limits where adjacent studs would otherwise be indistinguishable.
        let [cx, cz] = center.map(|p| f64::from(p) * f64::from(PLOT_STUDS));
        let offset = [cx, 0., cz];
        let local = |p: [f64; 3]| std::array::from_fn(|i| (p[i] - offset[i]) as f32);
        let absolute =
            |p: [f32; 3]| -> [f64; 3] { std::array::from_fn(|i| f64::from(p[i]) + offset[i]) };
        let fov: f32 = settings.map_or(if width < height { 82. } else { 68. }, |s| {
            s.vertical_fov.to_degrees()
        });
        let wants_landscape = viewer.is_some() && settings.is_none_or(|s| s.landscape_ready);
        let perspective = frame.map(|f| (local(f.eye), local(f.target), fov.to_radians()));
        let wedge = perspective.and_then(|p| Wedge::new(p, width as f32 / height as f32));
        let mut scene = Scene::new(deadline, frame.is_some_and(|f| f.eye[1] < 0.));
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
                    scene.plot(&self.world, [px, pz], at)?;
                }
            }
        }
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
        drop(scene.meshes);
        let count = scene.faces.len();
        let mut backend = "cpu";
        let (png, eye, target) = live::draw(
            &scene.faces,
            width,
            height,
            perspective,
            deadline,
            |mut render_frame| {
                if wants_landscape {
                    let chunk = center.map(|p| p.div_euclid(PLOTS));
                    render_frame.landscape = Some(LandscapeFrame {
                        world: Arc::clone(&self.world),
                        chunk,
                        offset: std::array::from_fn(|i| {
                            (chunk[i] * PLOTS - center[i]) as f32 / PLOTS as f32
                        }),
                    });
                }
                let pixels = accelerated(render_frame)?;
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
            result["clientAspect"] = json!(settings.map(|s| s.aspect));
            result["clientLandscapeReady"] = json!(settings.map(|s| s.landscape_ready));
            result["detailRadiusStuds"] = json!(REACH * PLOT_STUDS);
            result["landscapeReachStuds"] = json!(if backend == "wgpu" && wants_landscape {
                frustum_world::LANDSCAPE_REACH
            } else {
                0
            });
        }
        result["png"] = Value::String(STANDARD.encode(png));
        if Instant::now() >= deadline {
            return Err(TIMEOUT.into());
        }
        Ok(result)
    }
}

struct Scene {
    deadline: Instant,
    submerged: bool,
    faces: Vec<Triangle>,
    meshes: HashMap<u64, Vec<Triangle>>,
}

impl Scene {
    fn new(deadline: Instant, submerged: bool) -> Self {
        Self {
            deadline,
            submerged,
            faces: Vec::new(),
            meshes: HashMap::new(),
        }
    }

    fn check(&self, n: usize) -> Result<(), String> {
        if self.faces.len() + n > MAX_TRIANGLES {
            return Err(LIMIT.into());
        }
        if Instant::now() >= self.deadline {
            return Err(TIMEOUT.into());
        }
        Ok(())
    }

    fn plot(&mut self, world: &World, plot: [i32; 2], [x, z]: [i32; 2]) -> Result<(), String> {
        self.check(0)?;
        let tile = world.visible_plot(plot)?;
        let side = PLOT_STUDS as f32;
        // These static renderers draw opaque triangles. Above water, show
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
        if let Some(shore) = tile.shore {
            let water = water_color(shore.water, shore.kind);
            let bottom = if self.submerged {
                frustum_world::BEDROCK
            } else {
                -1
            };
            for ((raw, dx, dz), height) in tile.plates.into_iter().zip(shore.heights) {
                let (u, v) = ((x + dx) as f32, (z + dz) as f32);
                if height < 0 {
                    if !self.submerged {
                        self.check(2)?;
                        self.face([u, 0., v], [2., 0., 2.], 1, true, water, BOX);
                        continue;
                    }
                    self.check(2)?;
                    self.face([u, 0., v], [2., 0., 2.], 1, false, 0x68d4df, BOX);
                }
                let paint = BrickId::try_from(raw)
                    .map_err(|e| e.to_string())?
                    .decode()
                    .color;
                self.cuboid(
                    [u, bottom as f32 / 3., v],
                    [2., (height - bottom) as f32 / 3., 2.],
                    paint,
                    None,
                )?;
                self.check(2)?;
                self.face(
                    [u, height as f32 / 3., v],
                    [2., 0., 2.],
                    1,
                    true,
                    paint,
                    PLATE,
                );
            }
            return Ok(());
        }
        let mut y = tile.surface.elevation;
        let mut ground = tile.tone;
        if let Some(basin) = tile.basin {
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
                return self.cuboid(
                    [at[0], -1. / 3., at[2]],
                    [side, 1. / 3., side],
                    water,
                    Some(Shape::Tile),
                );
            }
            // A diver sees the underside of the surface at sea level.
            self.check(2)?;
            self.face(at, [side, 0., side], 1, false, 0x68d4df, BOX);
            y = -basin.depth;
            ground = tile.plates[0].0;
        }
        // Close cliffs and the sides of shallower beds down to the deepest
        // water column. Keep region framing unchanged for surface views.
        let bottom = if self.submerged {
            frustum_world::BEDROCK
        } else {
            -1
        };
        let tone = BrickId::try_from(ground)
            .map_err(|e| e.to_string())?
            .decode()
            .color;
        self.cuboid(
            [x as f32, bottom as f32 / 3., z as f32],
            [side, (y - bottom) as f32 / 3., side],
            tone,
            None,
        )?;
        for (raw, dx, dz) in tile.plates {
            let id = BrickId::try_from(raw).map_err(|e| e.to_string())?;
            let design = id.decode();
            let brick = id.brick().map_err(|e| e.to_string())?;
            let [w, d] = Piece::new([0; 3], brick).footprint();
            self.check(2)?;
            self.face(
                [(x + dx) as f32, y as f32 / 3., (z + dz) as f32],
                [w as f32, 0., d as f32],
                1,
                true,
                design.color,
                if brick.shape == Shape::Brick {
                    PLATE
                } else {
                    BOX
                },
            );
        }
        let Some(feature) = tile.feature else {
            return Ok(());
        };
        let [ox, oz] = feature.offset;
        for p in feature.parts {
            let [dx, dy, dz] = p.at;
            let at = [
                (x + ox + dx) as f32,
                (y + dy) as f32 / 3.,
                (z + oz + dz) as f32,
            ];
            let id = BrickId::try_from(p.brick_id).map_err(|e| e.to_string())?;
            let color = id.decode().color;
            let brick = id.brick().map_err(|e| e.to_string())?;
            let [w, d] = Piece::new([0; 3], brick).footprint().map(|n| n as f32);
            if matches!(brick.shape, Shape::Brick | Shape::Tile) {
                let h = if brick.height == Height::Full {
                    4. / 3.
                } else {
                    1. / 3.
                };
                self.cuboid(at, [w, h, d], color, Some(brick.shape))?;
            } else {
                if let std::collections::hash_map::Entry::Vacant(slot) =
                    self.meshes.entry(p.brick_id)
                {
                    slot.insert(mesh(brick, color)?);
                }
                let faces = &self.meshes[&p.brick_id];
                self.check(faces.len())?;
                self.faces.extend(faces.iter().map(|t| {
                    Triangle {
                        points: t
                            .points
                            .map(|[a, b, c]| [a + at[0] + w * 0.5, b + at[1], c + at[2] + d * 0.5]),
                        ..*t
                    }
                }));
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
        self.cuboid(
            [x - w / 2., 0., z - d / 2.],
            [w, h, d],
            color,
            Some(Shape::Tile),
        )?;
        self.cuboid(
            [x + (dx - 1.) * 1.5, h - 0.2, z + (dz - 1.) * 1.5],
            [3., 0.2, 3.],
            color,
            Some(Shape::Tile),
        )
    }

    // Same reduced display geometry as the browser's medium-detail bricks.
    // Mark studded tops for per-pixel shading rather than tessellating studs.
    fn cuboid(
        &mut self,
        at: [f32; 3],
        size: [f32; 3],
        rgb: u32,
        top: Option<Shape>,
    ) -> Result<(), String> {
        self.check(if top.is_some() { 12 } else { 10 })?;
        for axis in 0..3 {
            for high in [false, true] {
                if axis != 1 || !high || top.is_some() {
                    let kind = match top {
                        None => COLUMN,
                        Some(Shape::Brick) if axis == 1 && high => PLATE,
                        _ => BOX,
                    };
                    self.face(at, size, axis, high, rgb, kind);
                }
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
        for points in [[a, b, c], [c, b, d]] {
            self.faces.push(Triangle {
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
        let mut brick = avatar_brick(frame)?;
        brick.figure.arm_color = Some(srgb(arm));
        let faces = mesh(brick, srgb(shirt))?;
        self.check(faces.len())?;
        let (s, c) = (std::f64::consts::PI + player.yaw).sin_cos();
        let (s, c) = (s as f32, c as f32);
        let rotate = |[x, y, z]: [f32; 3]| [x * c + z * s, y, z * c - x * s];
        self.faces.extend(faces.into_iter().map(|t| Triangle {
            normal: rotate(t.normal),
            points: t.points.map(|p| {
                let [x, y, z] = rotate(p);
                [at[0] + x, at[1] + y + 0.14, at[2] + z]
            }),
            ..t
        }));
        Ok(())
    }
}

fn mesh(mut brick: Brick, rgb: u32) -> Result<Vec<Triangle>, String> {
    brick.dimensions.include_bottom_pockets = false;
    let mesh = brick.mesh().map_err(|e| e.to_string())?;
    Ok(mesh
        .positions
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .map(|(i, p)| Triangle {
            part: 0,
            points: p.map(|v| v.map(|c| c / 10.)),
            normal: mesh.normals[i * 3],
            rgb: mesh.colors.get(i).copied().flatten().unwrap_or(rgb),
        })
        .collect())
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
    use std::time::Duration;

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
    fn diving_reveals_the_reef_at_bed_height_and_seals_the_bank() {
        use frustum_content::{Pack, Registry};
        let library =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/world/content");
        let bytes = Registry::load(library).unwrap().compile().unwrap();
        // Use the original seed 42 reef, bank and waterfall coordinates.
        let world = World::new_with_version(42, Pack::from_bytes(&bytes).unwrap(), 1).unwrap();
        let coral = [-1, -2];
        let bed = -(world.visible_plot(coral).unwrap().basin.unwrap().depth as f32) / 3.;
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut above = Scene::new(deadline, false);
        above.plot(&world, coral, [0, 0]).unwrap();
        assert!(above
            .faces
            .iter()
            .flat_map(|t| t.points)
            .all(|p| (-1. / 3. ..=0.).contains(&p[1])));
        above.plot(&world, [19, -15], [8, 0]).unwrap();
        assert!(above
            .faces
            .iter()
            .flat_map(|t| t.points)
            .any(|p| p[1] > 11. / 3.));

        let mut below = Scene::new(deadline, true);
        below.plot(&world, coral, [0, 0]).unwrap();
        assert!(below
            .faces
            .iter()
            .any(|t| t.part == PLATE && t.points[0][1] == bed));
        let highest = below
            .faces
            .iter()
            .filter(|t| t.part == PLATE)
            .map(|t| t.points[0][1])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!((highest - (bed + 5. / 3.)).abs() < 1e-5);
        below.faces.clear();
        let bank = [3, -8];
        below.plot(&world, bank, [0, 0]).unwrap();
        let heights = world.visible_plot(bank).unwrap().shore.unwrap().heights;
        let tops = below
            .faces
            .iter()
            .filter(|t| t.part == PLATE)
            .map(|t| t.points[0][1]);
        assert!(tops.eq(heights.into_iter().flat_map(|h| [h as f32 / 3.; 2])));
        assert!(below.faces.iter().any(|t| t.part == COLUMN
            && t.normal[1] == 0.
            && t.points.iter().any(|p| p[1] < bed)
            && t.points.iter().any(|p| p[1] > 0.)));
    }

    #[test]
    fn geometry_limit_accounts_for_each_visible_face() {
        let mut scene = Scene::new(Instant::now() + Duration::from_secs(3), false);
        scene.cuboid([0.; 3], [1.; 3], 0, None).unwrap();
        assert_eq!(scene.faces.len(), 10);
        scene
            .cuboid([0.; 3], [1.; 3], 0, Some(Shape::Brick))
            .unwrap();
        assert_eq!(scene.faces.len(), 22);
        assert!(scene.check(MAX_TRIANGLES - 22).is_ok());
        assert_eq!(scene.check(MAX_TRIANGLES - 21).unwrap_err(), LIMIT);
    }
}
