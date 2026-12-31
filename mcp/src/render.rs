//! CPU software rasterizer. No window system, GPU or installed fonts needed.
pub(crate) mod live;
mod transparency;
use crate::{
    blueprint::{Model, Part},
    editor::{origin_mm, unique_ids},
};
use frustum_brick::id::{IOR_VALUES, ROUGHNESS_VALUES};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Camera {
    /// Pixels, 64 to 1600. Default 800.
    #[schemars(range(min = 64, max = 1600))]
    pub width: Option<u32>,
    /// Pixels, 64 to 1600. Default 800.
    #[schemars(range(min = 64, max = 1600))]
    pub height: Option<u32>,
    /// Degrees around Y, from +Z towards +X. Default 29.
    pub yaw: Option<f64>,
    /// Elevation in degrees. 90 is top, -90 underside. Default 20.
    #[schemars(range(min = -90, max = 90))]
    pub pitch: Option<f64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pick {
    /// Zero-based pixel column from the left of the original PNG.
    pub x: u32,
    /// Zero-based pixel row from the top of the original PNG.
    pub y: u32,
    /// Reject a stale pick by supplying the revision returned with the PNG.
    pub revision: Option<u64>,
    #[serde(flatten)]
    pub camera: Camera,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Highlight {
    /// Distinct placement IDs to emphasize in orange. Other bricks appear muted.
    #[schemars(length(min = 1))]
    pub instance_ids: Vec<u64>,
    #[serde(flatten)]
    pub camera: Camera,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Layers {
    /// Inclusive lower bound on the placement's base Y, in Quad layers.
    min_layer: Option<i32>,
    /// Inclusive upper bound on the placement's base Y. Supply either bound or both.
    max_layer: Option<i32>,
    #[serde(flatten)]
    camera: Camera,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Axis {
    X,
    Y,
    Z,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Keep {
    #[default]
    Lower,
    Upper,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Section {
    /// Grid axis perpendicular to the cutting plane.
    axis: Axis,
    /// Cut coordinate in X/Z cells or Y Quad layers. Fractions are allowed.
    at: f64,
    /// Keep lower or upper coordinates. Defaults to lower.
    #[serde(default)]
    keep: Keep,
    #[serde(flatten)]
    camera: Camera,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Direction {
    Front,
    Right,
    Back,
    Left,
    Top,
    Bottom,
    Isometric,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Views {
    /// Distinct views in output order. Defaults to front, right, top and isometric.
    #[schemars(length(min = 1, max = 7))]
    views: Option<Vec<Direction>>,
    /// Width of each PNG in pixels. Default 512.
    #[schemars(range(min = 64, max = 800))]
    width: Option<u32>,
    /// Height of each PNG in pixels. Default 512.
    #[schemars(range(min = 64, max = 800))]
    height: Option<u32>,
}

type V = [f32; 3];
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[derive(Clone, Copy)]
pub struct Triangle {
    pub part: u32,
    pub points: [V; 3],
    pub normal: V,
    pub rgb: u32,
}

// A hidden placement cannot move the camera or reduce precision for visible
// parts. Keep the original indices so picks and selections still identify them.
fn origin(model: &Model) -> Result<[f64; 3], String> {
    let first = model.parts.first().ok_or("cannot render an empty model")?;
    Ok(origin_mm(
        model
            .parts
            .iter()
            .find(|p| p.finish.opacity != 0)
            .unwrap_or(first),
    ))
}

fn solid(part: &Part) -> bool {
    part.finish.opacity == 7 && part.finish.transmission == 0
}

fn top(part: &Part) -> i64 {
    i64::from(part.pos[1]) + i64::from(part.brick.height_layers())
}

// Each 8×8 block packs into one word. A maximum-size 32×32 brick spans
// at most 25 blocks even when off grid. Overlapping drafts simply union bits.
type Seats = HashMap<[i64; 2], u64>;
type SeatIndex = HashMap<i64, Seats>;

fn cell(part: &Part, dx: i32, dz: i32) -> ([i64; 2], u64) {
    let x = i64::from(part.pos[0]) + i64::from(dx);
    let z = i64::from(part.pos[2]) + i64::from(dz);
    ([x >> 3, z >> 3], 1 << ((z & 7) * 8 + (x & 7)))
}

fn stud_seats(model: &Model) -> SeatIndex {
    // Index only layers that can meet an opaque part in this particular view.
    let mut index = SeatIndex::new();
    for part in &model.parts {
        if solid(part) {
            index.entry(top(part)).or_default();
        }
    }
    for part in &model.parts {
        let Some(seats) = index
            .get_mut(&i64::from(part.pos[1]))
            .filter(|_| solid(part))
        else {
            continue;
        };
        let b = &part.brick;
        for z in 0..b.studs_z {
            for x in 0..b.studs_x {
                if b.covers_stud(x, z) {
                    let (dx, dz) = b.rotate_cell(x.into(), z.into());
                    let (block, bit) = cell(part, dx, dz);
                    *seats.entry(block).or_default() |= bit;
                }
            }
        }
    }
    index
}

fn hidden_studs(part: &Part, index: &SeatIndex) -> [u32; 32] {
    let mut hidden = [0; 32];
    let b = &part.brick;
    // A translucent lower brick can expose its studs inside the upper pockets.
    if !solid(part) || b.studs_x > 32 || b.studs_z > 32 {
        return hidden;
    }
    if let Some(seats) = index.get(&top(part)).filter(|s| !s.is_empty()) {
        for z in 0..b.studs_z {
            for x in 0..b.studs_x {
                if b.has_stud(x, z) {
                    let (dx, dz) = b.rotate_cell(x.into(), z.into());
                    let (block, bit) = cell(part, dx, dz);
                    if seats.get(&block).is_some_and(|mask| mask & bit != 0) {
                        hidden[dz as usize] |= 1 << dx;
                    }
                }
            }
        }
    }
    hidden
}

fn triangles(model: &Model) -> Result<Vec<Triangle>, String> {
    model_triangles(model, &stud_seats(model))
}

fn model_triangles(model: &Model, seats: &SeatIndex) -> Result<Vec<Triangle>, String> {
    let origin = origin(model)?;
    let mut scene = Vec::new();
    for (part_index, part) in model.parts.iter().enumerate() {
        if part.finish.opacity == 0 {
            continue;
        }
        let hidden = hidden_studs(part, seats);
        let mesh = if hidden == [0; 32] {
            part.brick.mesh()
        } else {
            part.brick.mesh_with_hidden_studs(&hidden)
        }
        .map_err(|e| e.to_string())?;
        let rgb = model.palette.get(part.color).ok_or("missing paint")?.1;
        // Remove the world offset before converting to single precision.
        let pos = origin_mm(part);
        let center: V = std::array::from_fn(|i| (pos[i] - origin[i]) as f32);
        for (i, p) in mesh.positions.as_chunks::<3>().0.iter().enumerate() {
            scene.push(Triangle {
                part: part_index as u32,
                points: p.map(|v| std::array::from_fn(|k| v[k] + center[k])),
                normal: mesh.normals[i * 3],
                rgb: mesh.colors.get(i).copied().flatten().unwrap_or(rgb),
            });
        }
    }
    Ok(scene)
}

struct View {
    // Right, down, toward the camera. Larger depth wins.
    axes: [V; 3],
    scale: f32,
    offset: V,
}

impl View {
    fn fit(scene: &[Triangle], w: usize, h: usize, yaw: f64, pitch: f64, margin: f32) -> Self {
        let (sy, cy) = yaw.to_radians().sin_cos();
        let (sp, cp) = pitch.to_radians().sin_cos();
        let axes = [
            [cy, 0., -sy],
            [sy * sp, -cp, cy * sp],
            [sy * cp, sp, cy * cp],
        ]
        .map(|a| a.map(|v| v as f32));
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        for point in scene.iter().flat_map(|t| t.points) {
            for i in 0..2 {
                let v = dot(axes[i], point);
                lo[i] = lo[i].min(v);
                hi[i] = hi[i].max(v);
            }
        }
        let (w, h) = (w as f32, h as f32);
        let scale = (1. - 2. * margin) * (w / (hi[0] - lo[0])).min(h / (hi[1] - lo[1]));
        let offset = [
            (w - 1. - (hi[0] + lo[0]) * scale) / 2.,
            (h - 1. - (hi[1] + lo[1]) * scale) / 2.,
            0.,
        ];
        Self {
            axes,
            scale,
            offset,
        }
    }

    fn project_axis(&self, p: V, axis: usize) -> f32 {
        dot(self.axes[axis], p) * self.scale + self.offset[axis]
    }

    fn project(&self, p: V) -> V {
        std::array::from_fn(|i| self.project_axis(p, i))
    }

    fn world(&self, [x, y, z]: V) -> V {
        std::array::from_fn(|i| {
            ((x - self.offset[0]) * self.axes[0][i]
                + (y - self.offset[1]) * self.axes[1][i]
                + z * self.axes[2][i])
                / self.scale
        })
    }
}

// Barycentric coverage and depth at integer pixel centres, for either winding.
fn raster(
    [a, b, c]: [V; 3],
    xs: std::ops::Range<usize>,
    ys: std::ops::Range<usize>,
    mut write: impl FnMut(usize, usize, f32),
) {
    let [bx, by, bz] = std::array::from_fn(|i| b[i] - a[i]);
    let [cx, cy, cz] = std::array::from_fn(|i| c[i] - a[i]);
    let area = bx * cy - cx * by;
    if area.abs() < 1e-7 {
        return;
    }
    let span = |i: usize, range: std::ops::Range<usize>| {
        let start = a[i].min(b[i]).min(c[i]).ceil() as usize;
        let end = a[i].max(b[i]).max(c[i]).floor() as usize;
        start.max(range.start)..=end.min(range.end - 1)
    };
    let inv = area.recip();
    let xs = span(0, xs);
    for y in span(1, ys) {
        let dy = y as f32 - a[1];
        for x in xs.clone() {
            let dx = x as f32 - a[0];
            let u = (dx * cy - dy * cx) * inv;
            let v = (dy * bx - dx * by) * inv;
            if u >= -1e-5 && v >= -1e-5 && u + v <= 1.00001 {
                write(x, y, a[2] + u * bz + v * cz);
            }
        }
    }
}

struct Shadow {
    view: View,
    size: usize,
    depth: Vec<f32>,
}

impl Shadow {
    fn new(
        scene: &[Triangle],
        size: usize,
        yaw: f64,
        pitch: f64,
        opaque: impl Fn(&Triangle) -> bool,
    ) -> Self {
        // Light from the viewer's left. Illuminate the pockets for underside views.
        let view = View::fit(
            scene,
            size,
            size,
            yaw - 66.,
            if pitch < 0. { -54. } else { 54. },
            0.02,
        );
        Self::build(scene.iter().filter(|t| opaque(t)), size, view, || false).unwrap()
    }

    fn build<'a>(
        scene: impl IntoIterator<Item = &'a Triangle>,
        size: usize,
        view: View,
        expired: impl Fn() -> bool,
    ) -> Option<Self> {
        let mut depth = vec![f32::NEG_INFINITY; size * size];
        for t in scene {
            if expired() {
                return None;
            }
            // Use the back of each solid as the blocker to avoid self-shadow artifacts.
            if dot(t.normal, view.axes[2]) < 0. {
                raster(
                    t.points.map(|p| view.project(p)),
                    0..size,
                    0..size,
                    |x, y, z| {
                        let i = y * size + x;
                        depth[i] = depth[i].max(z)
                    },
                );
            }
        }
        Some(Self { view, size, depth })
    }

    fn blocked(&self, x: i32, y: i32, z: f32) -> bool {
        (x as usize) < self.size
            && (y as usize) < self.size
            && self.depth[y as usize * self.size + x as usize] > z + 0.35
    }

    fn visibility(&self, p: V) -> f32 {
        let [x, y, z] = self.view.project(p);
        let (x, y) = (x.round() as i32, y.round() as i32);
        let mut occluded = 0;
        for dy in -1..=1 {
            for dx in -1..=1 {
                occluded += self.blocked(x + dx, y + dy, z) as i32;
            }
        }
        1. - occluded as f32 / 9.
    }

    // Project the shadow map onto the ground, then soften the silhouette.
    fn floor(&self, camera: &View, w: usize, h: usize, bottom: f32) -> Vec<f32> {
        let mut mask = vec![0.; w * h];
        let up = camera.axes[2][1];
        if up <= 0.01 {
            return mask;
        }
        for y in 0..h {
            let sy = y as f32 * 2. + 0.5;
            let depth = (bottom - camera.world([0., sy, 0.])[1]) * camera.scale / up;
            for x in 0..w {
                let p = camera.world([x as f32 * 2. + 0.5, sy, depth]);
                let [u, v, z] = self.view.project(p);
                if self.blocked(u.round() as i32, v.round() as i32, z) {
                    mask[y * w + x] = 1.;
                }
            }
        }
        let radius = (w.min(h) / 55).max(1);
        let mut tmp = vec![0.; w * h];
        for _ in 0..2 {
            blur(&mask, &mut tmp, w, h, radius);
            blur(&tmp, &mut mask, h, w, radius);
        }
        mask
    }
}

// Sliding box blur transposes the output, so the same pass works along both axes.
fn blur(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize) {
    for (y, row) in src.chunks_exact(w).enumerate() {
        let mut sum: f32 = row[..r].iter().sum();
        for x in 0..w {
            if x + r < w {
                sum += row[x + r];
            }
            if x > r {
                sum -= row[x - r - 1];
            }
            dst[x * h + y] = sum / (2 * r + 1) as f32;
        }
    }
}

const HORIZON: V = [0.61, 0.79, 0.86];

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn mix(a: V, b: V, w: f32) -> V {
    std::array::from_fn(|i| a[i] + w * (b[i] - a[i]))
}

/// Perceptual roughness and normal-incidence dielectric reflectance.
pub fn reflectance(bits: u32) -> (f32, f32) {
    let index = IOR_VALUES[((bits >> 4) & 7) as usize];
    let f0 = ((index - 1.) / (index + 1.)).powi(2);
    (ROUGHNESS_VALUES[(bits & 15) as usize], f0)
}

struct Paint {
    normal: V,
    shade: V,
    light: V,
    glow: V,
    alpha: f32,
}

impl Paint {
    fn plain(t: &Triangle, camera: &View, sun: V) -> Self {
        let normal = camera.axes.map(|axis| dot(axis, t.normal));
        let key = dot(sun, t.normal).max(0.);
        let half = std::array::from_fn(|i| sun[i] + camera.axes[2][i]);
        let gloss = (dot(t.normal, half) / dot(half, half).sqrt())
            .max(0.)
            .powi(26);
        let sky = if sun[1] > 0. {
            t.normal[1]
        } else {
            -t.normal[1]
        };
        let fill = 0.37 + 0.09 * sky + 0.10 * normal[0].max(0.) + 0.05 * normal[2];
        let rim = 0.004 + 0.017 * sky.max(0.).powi(2) + 0.018 * (1. - normal[2]).powi(3);
        let base = [16, 8, 0].map(|s| (((t.rgb >> s) & 255) as f32 / 255.).powf(2.2));
        Self {
            normal,
            glow: [0.; 3],
            alpha: 1.,
            shade: base.map(|v| 0.88 * v * fill + rim),
            light: base.map(|v| (0.54 * v + 0.014) * key + 0.11 * gloss),
        }
    }

    // Resolve the ID once per triangle (per visible span in live screenshots).
    // Both paths share the roughness, Fresnel F0 and emission scales from
    // the world shader, with a simple sky reflection for software rendering.
    fn new(t: &Triangle, view: &View, light: V, bits: u32) -> Self {
        if bits == 0 {
            return Self::plain(t, view, light);
        }
        let (roughness, f0) = reflectance(bits);
        let metal = bits & (1 << 7) != 0;
        let emission = ((bits >> 8) & 7) as f32 * (2. / 7.);
        let transmission = ((bits >> 11) & 7) as f32 / 7.;
        let opacity = (bits >> 14) as f32 / 7.;
        let base = [16, 8, 0].map(|s| (((t.rgb >> s) & 255) as f32 / 255.).powf(2.2));
        let normal = view.axes.map(|axis| dot(axis, t.normal));
        let facing = normal[2].clamp(0., 1.);
        let fresnel = if metal || f0 == 0. {
            0.
        } else {
            f0 + (1. - roughness - f0).max(0.) * (1. - facing).powi(5)
        };
        let elevation = 2. * facing * t.normal[1] - view.axes[2][1];
        let sky = mix([0.24, 0.21, 0.18], HORIZON, smooth(0.5 + elevation));
        let specular = if metal { base } else { [fresnel; 3] };
        let diffuse = if metal { 0. } else { 1. - fresnel };
        let up = if light[1] > 0. {
            t.normal[1]
        } else {
            -t.normal[1]
        };
        let fill = 0.37 + 0.09 * up + 0.10 * normal[0].max(0.) + 0.05 * facing;
        let sun = dot(light, t.normal).max(0.);
        let half = std::array::from_fn(|i| light[i] + view.axes[2][i]);
        let gloss = (dot(t.normal, half) / dot(half, half).sqrt().max(1e-6))
            .clamp(0., 1.)
            .powf(2. / (0.01 + roughness * roughness));
        let shade = std::array::from_fn(|i| {
            base[i] * fill * diffuse + sky[i] * specular[i] * (1. - 0.55 * roughness)
        });
        let key = std::array::from_fn(|i| {
            sun * (0.54 * base[i] * diffuse + gloss * (1. - roughness) * 3. * specular[i])
        });
        // A frosted or grazing pane keeps more of its own tint.
        let clear = (0.84 - 0.55 * roughness) * (1. - fresnel);
        Self {
            normal,
            shade,
            light: key,
            glow: base.map(|c| c * emission),
            alpha: opacity * (1. - transmission * clear),
        }
    }

    fn shade(&self, sun: f32, ao: f32, edge: f32) -> V {
        std::array::from_fn(|i| {
            ao * (self.shade[i] + sun * self.light[i]) + 0.034 * edge + self.glow[i]
        })
    }
}

#[derive(Clone, Copy)]
struct Pixel {
    depth: f32,
    paint: u32,
}

// Neighbours above the tangent plane darken joints and pockets. A narrow
// highlight on convex edges keeps studs legible even on black plastic.
fn ambient(
    depth: &[Pixel],
    w: usize,
    h: usize,
    [x, y]: [usize; 2],
    n: V,
    r: isize,
    depth_scale: f32,
) -> (f32, f32) {
    let mut sum = 0.;
    let mut edge = 0f32;
    let s = (r / 3).max(1);
    let reach = (r as f32 * 6.).powi(2);
    for (dx, dy) in [
        (s, 0),
        (-s, 0),
        (0, s),
        (0, -s),
        (r, r),
        (r, -r),
        (-r, r),
        (-r, -r),
    ] {
        let u = x.wrapping_add_signed(dx);
        let v = y.wrapping_add_signed(dy);
        if u < w && v < h {
            let d = [
                dx as f32,
                dy as f32,
                (depth[v * w + u].depth - depth[y * w + x].depth) * depth_scale,
            ];
            let d2 = dot(d, d);
            if d2 < reach {
                let slope = dot(n, d) / d2.sqrt();
                sum += slope.max(0.) * (1. - d2 / reach);
                if dx == 0 || dy == 0 {
                    edge = edge.max(-slope * (1. - d2 / reach));
                }
            }
        }
    }
    (1. - 0.12 * sum, edge)
}

impl Camera {
    fn defaults(self) -> (u32, u32, f64, f64) {
        (
            self.width.unwrap_or(800),
            self.height.unwrap_or(800),
            self.yaw.unwrap_or(29.),
            self.pitch.unwrap_or(20.),
        )
    }

    fn frame(self) -> Result<Frame, String> {
        let (w, h, yaw, pitch) = self.defaults();
        Frame::new(w, h, yaw, pitch)
    }
}

// Render and pick use exactly the same projection, down to the four subsamples per pixel.
struct Frame {
    w: usize,
    h: usize,
    yaw: f64,
    pitch: f64,
}

impl Frame {
    fn new(width: u32, height: u32, yaw: f64, pitch: f64) -> Result<Self, String> {
        if !(64..=1600).contains(&width) || !(64..=1600).contains(&height) {
            return Err("image dimensions must be 64–1600 pixels".into());
        }
        if !yaw.is_finite() || !(-90.0..=90.0).contains(&pitch) {
            return Err("Use a finite yaw and a pitch between -90 and 90 degrees".into());
        }
        Ok(Self {
            w: width as usize * 2,
            h: height as usize * 2,
            yaw,
            pitch,
        })
    }

    fn view(&self, scene: &[Triangle]) -> View {
        View::fit(scene, self.w, self.h, self.yaw, self.pitch, 0.085)
    }
}

pub fn camera(model: &Model, args: Camera) -> Result<Vec<u8>, String> {
    let (width, height, yaw, pitch) = args.defaults();
    render(model, width, height, yaw, pitch)
}

fn opaque(model: &Model, t: &Triangle) -> bool {
    solid(&model.parts[t.part as usize])
}

/// Rasterize only the requested pixel; nearest depth wins even on a partially covered edge.
pub fn pick(model: &Model, args: Pick) -> Result<Value, String> {
    let frame = args.camera.frame()?;
    if args.x as usize >= frame.w / 2 || args.y as usize >= frame.h / 2 {
        return Err("Pixel lies outside the image".into());
    }
    let scene = triangles(model)?;
    let miss = || json!({"instanceId":null,"brickId":null,"at":null,"pointMm":null});
    if scene.is_empty() {
        return Ok(miss());
    }
    let view = frame.view(&scene);
    let (sx, sy) = (args.x as usize * 2, args.y as usize * 2);
    let mut depth = f32::NEG_INFINITY;
    let mut hit_opaque = false;
    let mut hit = None;
    for t in &scene {
        if dot(t.normal, view.axes[2]) > 0. {
            raster(
                t.points.map(|p| view.project(p)),
                sx..sx + 2,
                sy..sy + 2,
                |x, y, z| {
                    // The blend pass only draws glass strictly in front of an
                    // opaque sample. Match that rule for overlapping drafts.
                    if z > depth || (z == depth && !hit_opaque && opaque(model, t)) {
                        depth = z;
                        hit_opaque = opaque(model, t);
                        hit = Some((t.part, [x as f32, y as f32, z]));
                    }
                },
            );
        }
    }
    let Some((index, p)) = hit else {
        return Ok(miss());
    };
    let part = &model.parts[index as usize];
    let id = part
        .instance_id
        .ok_or("Hit placement is missing its instance ID")?;
    let origin = origin(model)?;
    let local = view.world(p);
    let point = [0, 1, 2].map(|i| origin[i] + f64::from(local[i]));
    Ok(
        json!({"instanceId":id,"brickId":part.id(&model.palette).to_string(),"at":part.pos,"pointMm":point}),
    )
}

pub fn highlight(model: &Model, args: Highlight) -> Result<Vec<u8>, String> {
    let frame = args.camera.frame()?;
    let ids = unique_ids(&args.instance_ids)?;
    let selected: Vec<_> = model
        .parts
        .iter()
        .map(|p| p.instance_id.is_some_and(|id| ids.contains(&id)))
        .collect();
    if selected.iter().filter(|&&s| s).count() != ids.len() {
        return Err("Unknown instanceId in selection".into());
    }
    let mut scene = triangles(model)?;
    for t in &mut scene {
        t.rgb = if selected[t.part as usize] {
            0xff6500
        } else {
            // Neutral slate with enough tonal variation to distinguish adjacent parts.
            let [r, g, b] = [16, 8, 0].map(|s| (t.rgb >> s) & 255);
            0x657484 + ((r + 2 * g + b) / 14) * 0x010101
        };
    }
    draw(&scene, frame, model)
}

pub fn layers(model: &Model, args: Layers) -> Result<Vec<u8>, String> {
    if args.min_layer.is_none() && args.max_layer.is_none() {
        return Err("Specify minLayer, maxLayer or both".into());
    }
    let range = args.min_layer.unwrap_or(i32::MIN)..=args.max_layer.unwrap_or(i32::MAX);
    if range.is_empty() {
        return Err("minLayer must not exceed maxLayer".into());
    }
    let mut subset = model.clone();
    subset.parts.retain(|p| range.contains(&p.pos[1]));
    if subset.parts.is_empty() {
        return Err("No bricks start in this layer range".into());
    }
    camera(&subset, args.camera)
}

fn intersection(mut a: V, mut b: V, axis: usize, at: f32) -> V {
    // Shared triangle edges must round identically whichever way we traverse them.
    if a[axis] > b[axis] {
        std::mem::swap(&mut a, &mut b);
    }
    if at == a[axis] {
        return a;
    }
    if at == b[axis] {
        return b;
    }
    let t = (at - a[axis]) / (b[axis] - a[axis]);
    let mut p: V = std::array::from_fn(|i| a[i] + t * (b[i] - a[i]));
    p[axis] = at;
    p
}

// Cut one closed part at a time. Pair the boundary crossings in each strip of
// the cutting plane. Even/odd filling preserves pockets and disconnected studs.
fn cut_part(part: &[Triangle], axis: usize, at: f32, sign: f32, out: &mut Vec<Triangle>) {
    let inside = |p: V| (p[axis] - at) * sign < 0.;
    let v = if axis == 1 { 2 } else { 1 };
    let u = 3 - axis - v;
    let mut edges = Vec::new();
    let mut levels = Vec::new();
    for &t in part {
        if t.points.iter().all(|&p| inside(p)) {
            out.push(t);
            continue;
        }
        if !t.points.iter().any(|&p| inside(p)) {
            continue;
        }
        let mut polygon = Vec::with_capacity(4);
        let mut hits = Vec::with_capacity(2);
        let mut a = t.points[2];
        for b in t.points {
            if inside(a) != inside(b) {
                let p = intersection(a, b, axis, at);
                polygon.push(p);
                hits.push(p);
            }
            if inside(b) {
                polygon.push(b);
            }
            a = b;
        }
        for i in 2..polygon.len() {
            out.push(Triangle {
                points: [polygon[0], polygon[i - 1], polygon[i]],
                ..t
            });
        }
        let (mut a, mut b) = (hits[0], hits[1]);
        if a[v] > b[v] {
            std::mem::swap(&mut a, &mut b);
        }
        if a[v] < b[v] {
            edges.push((a, b));
            levels.extend([a[v], b[v]]);
        }
    }
    levels.sort_unstable_by(f32::total_cmp);
    levels.dedup();
    let mut normal = [0.; 3];
    normal[axis] = sign;
    // Tint newly exposed material amber, retaining differences between paints.
    let rgb = ((part[0].rgb & 0xfefefe) >> 1) + 0x805314;
    let mut spans = Vec::new();
    for pair in levels.windows(2) {
        spans.clear();
        let (lo, hi) = (pair[0], pair[1]);
        for &(a, b) in &edges {
            if a[v] <= lo && b[v] >= hi {
                spans.push([intersection(a, b, v, lo), intersection(a, b, v, hi)]);
            }
        }
        spans.sort_unstable_by(|a, b| (a[0][u] + a[1][u]).total_cmp(&(b[0][u] + b[1][u])));
        for &[[a, b], [c, d]] in spans.as_chunks::<2>().0 {
            for points in [[a, b, c], [b, c, d]] {
                out.push(Triangle {
                    points,
                    normal,
                    rgb,
                    ..part[0]
                });
            }
        }
    }
}

pub fn section(model: &Model, args: Section) -> Result<Vec<u8>, String> {
    let frame = args.camera.frame()?;
    let axis = args.axis as usize;
    let sign = match args.keep {
        Keep::Lower => 1.,
        Keep::Upper => -1.,
    };
    let origin = origin(model)?;
    let at = (args.at * [10., 10. / 3., 10.][axis] - origin[axis]) as f32;
    if !at.is_finite() {
        return Err("Use a finite cut coordinate".into());
    }
    // A section can expose any part of the stud inside its matching pocket.
    let mut scene = model_triangles(model, &SeatIndex::new())?;
    // Snap representational noise at shared Quad boundaries.
    for p in scene.iter_mut().flat_map(|t| &mut t.points) {
        if (p[axis] - at).abs() <= 1e-5 + at.abs() * f32::EPSILON {
            p[axis] = at;
        }
    }
    let mut kept = Vec::new();
    for part in scene.chunk_by(|a, b| a.part == b.part) {
        if part
            .iter()
            .flat_map(|t| t.points)
            .all(|p| (p[axis] - at) * sign <= 0.)
        {
            kept.extend_from_slice(part);
        } else {
            cut_part(part, axis, at, sign, &mut kept);
        }
    }
    if kept.is_empty() && !scene.is_empty() {
        return Err("No geometry on the requested side of the cut".into());
    }
    drop(scene);
    draw(&kept, frame, model)
}

impl Direction {
    fn angles(self) -> (&'static str, f64, f64) {
        match self {
            Self::Front => ("front", 0., 0.),
            Self::Right => ("right", 90., 0.),
            Self::Back => ("back", 180., 0.),
            Self::Left => ("left", -90., 0.),
            Self::Top => ("top", 0., 90.),
            Self::Bottom => ("bottom", 0., -90.),
            Self::Isometric => ("isometric", 45., 35.264389682754654),
        }
    }
}

pub fn views(model: &Model, args: Views) -> Result<Vec<(&'static str, Vec<u8>)>, String> {
    use Direction::*;
    let (w, h) = (args.width.unwrap_or(512), args.height.unwrap_or(512));
    if !(64..=800).contains(&w) || !(64..=800).contains(&h) {
        return Err("Each view must be 64–800 pixels per dimension".into());
    }
    let directions = args
        .views
        .unwrap_or_else(|| vec![Front, Right, Top, Isometric]);
    if directions.is_empty()
        || directions
            .iter()
            .enumerate()
            .any(|(i, d)| directions[..i].contains(d))
    {
        return Err("Provide a nonempty list of distinct views".into());
    }
    let scene = triangles(model)?;
    directions
        .into_iter()
        .map(|d| {
            let (name, yaw, pitch) = d.angles();
            Ok((name, draw(&scene, Frame::new(w, h, yaw, pitch)?, model)?))
        })
        .collect()
}

/// Render the whole model to an RGB PNG. Angles are in degrees from +Z toward +X and above the grid.
pub fn render(
    model: &Model,
    width: u32,
    height: u32,
    yaw: f64,
    pitch: f64,
) -> Result<Vec<u8>, String> {
    let frame = Frame::new(width, height, yaw, pitch)?;
    draw(&triangles(model)?, frame, model)
}

fn draw(scene: &[Triangle], frame: Frame, model: &Model) -> Result<Vec<u8>, String> {
    let (w, h) = (frame.w, frame.h);
    if scene.is_empty() {
        // A nonempty model containing only hidden parts has no bounds to fit.
        return rgb_png((w / 2) as u32, (h / 2) as u32, &vec![248; w * h * 3 / 4]);
    }
    let camera = frame.view(scene);
    let shadow = Shadow::new(
        scene,
        w.max(h).clamp(512, 2048),
        frame.yaw,
        frame.pitch,
        |t| opaque(model, t),
    );
    let bottom = scene
        .iter()
        .flat_map(|t| t.points)
        .map(|p| p[1])
        .fold(f32::INFINITY, f32::min);
    let floor = shadow.floor(&camera, w / 2, h / 2, bottom);
    let mut depth = vec![
        Pixel {
            depth: f32::NEG_INFINITY,
            paint: 0
        };
        w * h
    ];
    let mut paints = Vec::new();
    let mut previous = None;
    let mut glass = transparency::Layers::new(scene, &camera);
    for (index, t) in scene.iter().enumerate() {
        if dot(t.normal, camera.axes[2]) > 0. {
            let finish = model.parts[t.part as usize].finish;
            // Coplanar faces (especially the two halves of a quad) share
            // lighting without putting an extra material on every triangle.
            let key = (t.normal, t.rgb, finish);
            if previous != Some(key) {
                paints.push(Paint::new(
                    t,
                    &camera,
                    shadow.view.axes[2],
                    finish.material_bits(),
                ));
                previous = Some(key);
            }
            let paint = (paints.len() - 1) as u32;
            if !opaque(model, t) {
                glass.add(index, paint);
                continue;
            }
            let points = t.points.map(|p| camera.project(p));
            raster(points, 0..w, 0..h, |x, y, z| {
                let i = y * w + x;
                if z > depth[i].depth {
                    depth[i] = Pixel { depth: z, paint };
                }
            });
        }
    }

    // Shade only the visible samples. Resolve four samples per pixel in linear light.
    let mut pixels = Vec::with_capacity(w * h * 3 / 4);
    let r = (camera.scale * 1.1)
        .min(w.min(h) as f32 * 0.012)
        .round()
        .max(1.) as isize;
    for y in (0..h).step_by(2) {
        let translucent = glass.prepare(y, w, &depth);
        for x in (0..w).step_by(2) {
            let u = x as f32 / w as f32 - 0.5;
            let v = y as f32 / h as f32 - 0.4;
            let fade = ((0.5 - u.abs().max((v - 0.1).abs())) * 9.).clamp(0., 1.);
            let bg = 0.97 - 0.19 * (u * u + v * v) - 0.20 * fade * floor[(y / 2) * (w / 2) + x / 2];
            let mut rgb = [0.; 3];
            for (sx, sy) in [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)] {
                let sample = depth[sy * w + sx];
                let mut color = if sample.depth.is_finite() {
                    let p = &paints[sample.paint as usize];
                    let pos = camera.world([sx as f32, sy as f32, sample.depth]);
                    let key = shadow.visibility(pos);
                    let (ao, edge) = ambient(&depth, w, h, [sx, sy], p.normal, r, 1.);
                    p.shade(key, ao * (1. - 0.12 * v - 0.075 * u), edge)
                } else {
                    [bg, bg - 0.008, bg - 0.036]
                };
                if translucent {
                    color = glass.blend([sx, sy], w, color, &shadow, &paints);
                }
                for i in 0..3 {
                    rgb[i] += color[i];
                }
            }
            pixels.extend(rgb.map(|v| ((v * 0.25).powf(1. / 2.2) * 255. + 0.5) as u8));
        }
    }
    rgb_png((w / 2) as u32, (h / 2) as u32, &pixels)
}

pub(crate) fn rgb_png(width: u32, height: u32, pixels: &[u8]) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(pixels).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint::{Finish, Part};
    use frustum_brick::Brick;

    fn sample() -> Model {
        Model {
            name: "Two bricks".into(),
            seed: 42,
            season: None,
            palette: vec![("Red".into(), 0xff0000), ("Blue".into(), 0x0000ff)],
            parts: (0..2)
                .map(|color| Part {
                    brick: Brick::new(1, 1),
                    pos: [0, 0, color as i32],
                    color,
                    finish: Default::default(),
                    instance_id: Some(781 + color as u64),
                })
                .collect(),
        }
    }

    fn center(png: Vec<u8>) -> [u8; 3] {
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut data).unwrap();
        let i = (info.height / 2 * info.width + info.width / 2) as usize * 3;
        data[i..i + 3].try_into().unwrap()
    }

    fn front_pick(model: &Model) -> Value {
        let args =
            serde_json::from_value(json!({"width":96,"height":80,"yaw":0,"pitch":0,"x":48,"y":40}))
                .unwrap();
        pick(model, args).unwrap()
    }

    #[test]
    fn masks_individual_studs_across_rotated_and_negative_grid_blocks() {
        let mut model = sample();
        let base = &mut model.parts[0];
        base.pos = [-8, -5, -1];
        base.brick = Brick::new(1, 32);
        base.brick.direction = 1;
        // Only the rear row of this rotated inverted slope seats a stud.
        let cap = &mut model.parts[1];
        cap.pos = [-8, -1, -1];
        cap.brick = Brick::new(1, 3);
        cap.brick.direction = 3;
        cap.brick.shape = frustum_brick::Shape::InvertedSlope;
        model.parts.push(Part {
            pos: [23, -1, -1],
            brick: Brick::new(1, 1),
            instance_id: Some(783),
            ..model.parts[1].clone()
        });
        model.parts.reverse();
        let lower = &model.parts[2];
        let mask = hidden_studs(lower, &stud_seats(&model));
        assert_eq!(mask[0], (1 << 2) | (1 << 31));
        let mesh = lower.brick.mesh_with_hidden_studs(&mask).unwrap();
        assert_eq!((mesh.stud_count, mesh.pocket_count), (30, 32));
        let scene = triangles(&model).unwrap();
        assert_eq!(
            scene.iter().filter(|t| t.part == 2).count(),
            mesh.triangle_count()
        );
        assert!(mesh.triangle_count() < lower.brick.mesh().unwrap().triangle_count());
    }

    #[test]
    fn transparent_parts_leave_both_sides_of_a_stud_connection_intact() {
        let mut model = sample();
        model.parts[1].pos = [0, 4, 0];
        let full = model_triangles(&model, &SeatIndex::new()).unwrap().len();
        for i in [0, 1] {
            model.parts[i].finish.transmission = 1;
            assert_eq!(triangles(&model).unwrap().len(), full);
            model.parts[i].finish = Finish::default();
            model.parts[i].finish.opacity = 6;
            assert_eq!(triangles(&model).unwrap().len(), full);
            model.parts[i].finish = Finish::default();
        }
        model.parts[1].finish.opacity = 0;
        assert_eq!(triangles(&model).unwrap().len(), full / 2);
    }

    #[test]
    fn covered_studs_preserve_images_picks_and_reappear_in_layers_and_cuts() {
        let mut model = sample();
        model.parts[1].pos = [0, 4, 0];
        let original = model.clone();
        let full = model_triangles(&model, &SeatIndex::new()).unwrap();
        let reduced = triangles(&model).unwrap();
        assert!(reduced.len() < full.len());
        for (yaw, pitch) in [(0., 90.), (29., 20.), (0., -90.)] {
            let frame = Frame::new(96, 80, yaw, pitch).unwrap();
            assert_eq!(
                render(&model, 96, 80, yaw, pitch).unwrap(),
                draw(&full, frame, &model).unwrap()
            );
        }
        let args = serde_json::from_value(json!({"width":96,"height":80,"pitch":90,"x":48,"y":40}))
            .unwrap();
        let hit = pick(&model, args).unwrap();
        assert_eq!(hit["instanceId"], 782);
        assert_eq!(
            hit["brickId"],
            model.parts[1].id(&model.palette).to_string()
        );

        let args = serde_json::from_value(json!({"width":96,"height":80,"maxLayer":0})).unwrap();
        let layer = layers(&model, args).unwrap();
        let mut lower = model.clone();
        lower.parts.truncate(1);
        assert_eq!(layer, render(&lower, 96, 80, 29., 20.).unwrap());
        // Halfway through the stud, the pocket contains a cut face of red plastic.
        let cut = || {
            serde_json::from_value(json!({"width":96,"height":80,"axis":"y","at":4.3,"pitch":90}))
                .unwrap()
        };
        assert_eq!(
            center(section(&model, cut()).unwrap()),
            center(section(&lower, cut()).unwrap())
        );
        assert_eq!(model, original);
    }

    #[test]
    fn hidden_parts_leave_no_pick_shadow_or_framing_offset() {
        let mut model = sample();
        model.parts[1].finish.opacity = 0;
        assert_eq!(front_pick(&model)["instanceId"], 781);
        model.parts[1].pos = [30000, 0, 0];
        model.parts.reverse();
        let image = render(&model, 96, 80, 31., 18.).unwrap();
        let hit = front_pick(&model);
        model.parts.remove(0);
        assert_eq!(image, render(&model, 96, 80, 31., 18.).unwrap());
        assert_eq!(hit, front_pick(&model));
        model.parts[0].finish.opacity = 0;
        assert!(front_pick(&model)["instanceId"].is_null());
        assert_eq!(center(render(&model, 96, 80, 0., 0.).unwrap()), [248; 3]);
    }

    #[test]
    fn coincident_opaque_faces_win_over_glass_in_both_picking_and_rendering() {
        let mut model = sample();
        model.parts[0].pos = model.parts[1].pos;
        model.parts[0].finish.opacity = 3;
        for _ in 0..2 {
            let [red, _, blue] = center(render(&model, 96, 80, 0., 0.).unwrap());
            assert!(blue > red);
            assert_eq!(front_pick(&model)["instanceId"], 782);
            model.parts.reverse();
        }
    }

    #[test]
    fn overlapping_translucent_bricks_blend_in_depth_order_and_remain_pickable() {
        let mut model = sample();
        let mut front = model.parts[1].clone();
        front.pos[2] += 1;
        front.instance_id = Some(783);
        front.color = 2;
        front.finish.opacity = 3;
        model.palette.push(("green".into(), 0x00ff00));
        model.parts.push(front);
        model.parts[1].finish.transmission = 5;
        let hit = front_pick(&model);
        assert_eq!(hit["instanceId"], 783);
        assert_eq!(
            hit["brickId"],
            model.parts[2].id(&model.palette).to_string()
        );
        let pixel = |model: &Model| center(render(model, 96, 80, 0., 0.).unwrap());
        let color = pixel(&model);
        assert!(color.into_iter().all(|c| c > 60), "{color:?}");
        model.parts.reverse();
        assert_eq!(pixel(&model), color);
        model.parts[0].finish.opacity = 7;
        let [red, green, blue] = pixel(&model);
        assert!(green > red + 80 && green > blue + 80);
    }

    #[test]
    fn editor_shading_uses_all_six_finish_codes() {
        let mut model = sample();
        model.palette[1].1 = 0xa06040;
        let base = Finish::default();
        let reference = render(&model, 96, 80, 0., 0.).unwrap();
        for finish in [
            Finish {
                roughness: 15,
                ..base
            },
            Finish {
                ior_code: 7,
                ..base
            },
            Finish {
                metalness: 1,
                ..base
            },
            Finish {
                emission: 7,
                ..base
            },
            Finish {
                transmission: 5,
                ..base
            },
            Finish { opacity: 4, ..base },
        ] {
            model.parts[1].finish = finish;
            assert!(
                render(&model, 96, 80, 0., 0.).unwrap() != reference,
                "{finish:?}"
            );
        }
    }

    #[test]
    fn layers_sections_highlights_and_named_views_keep_the_finish() {
        let camera = Camera {
            width: Some(64),
            height: Some(64),
            yaw: Some(0.),
            pitch: Some(0.),
        };
        let previews = |model: &Model| {
            let front = views(
                model,
                Views {
                    views: Some(vec![Direction::Front]),
                    width: camera.width,
                    height: camera.height,
                },
            )
            .unwrap()
            .remove(0)
            .1;
            let layer = layers(
                model,
                Layers {
                    min_layer: Some(0),
                    max_layer: None,
                    camera,
                },
            )
            .unwrap();
            let cut = section(
                model,
                Section {
                    axis: Axis::Z,
                    at: 1.5,
                    keep: Keep::Lower,
                    camera,
                },
            )
            .unwrap();
            let selected = highlight(
                model,
                Highlight {
                    instance_ids: vec![782],
                    camera,
                },
            )
            .unwrap();
            assert_eq!(front, layer);
            [front, cut, selected].map(center)
        };
        let mut model = sample();
        let solid = previews(&model);
        model.parts[1].finish.opacity = 2;
        let faded = previews(&model);
        for (a, b) in solid.into_iter().zip(faded) {
            assert_ne!(a, b);
        }
    }

    #[test]
    fn opposite_views_show_the_nearest_brick() {
        let model = sample();
        for (yaw, dominant) in [(0., 2), (180., 0)] {
            let png = render(&model, 96, 80, yaw, 0.).unwrap();
            let mut reader = png::Decoder::new(std::io::Cursor::new(png))
                .read_info()
                .unwrap();
            let mut data = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut data).unwrap();
            assert_eq!(
                (info.width, info.height, info.color_type),
                (96, 80, png::ColorType::Rgb)
            );
            let center = (40 * 96 + 48) * 3;
            assert!(data[center + dominant].saturating_sub(data[center + 2 - dominant]) > 80);
        }
    }

    #[test]
    fn framing_tracks_the_model_even_from_below() {
        let mut model = sample();
        let image = render(&model, 64, 80, 29., -45.).unwrap();
        for part in &mut model.parts {
            part.pos = [30000, -20000, part.pos[2] + 10000];
        }
        assert_eq!(image, render(&model, 64, 80, 29., -45.).unwrap());
        assert_ne!(image, render(&model, 64, 80, 29., 45.).unwrap());
        model.parts.clear();
        assert!(render(&model, 64, 80, 29., 45.).is_err());
    }

    #[test]
    fn picks_respect_depth_background_and_the_top_left_origin() {
        let model = sample();
        let at = |x: u32, y: u32, yaw: i32, pitch: i32| {
            let args = serde_json::from_value(
                json!({"width":96,"height":80,"yaw":yaw,"pitch":pitch,"x":x,"y":y}),
            )
            .unwrap();
            pick(&model, args)
        };
        let front = at(48, 40, 0, 0).unwrap();
        assert_eq!(front["instanceId"], 782);
        assert_eq!(
            front["brickId"],
            model.parts[1].id(&model.palette).to_string()
        );
        assert_eq!(front["at"], json!([0, 0, 1]));
        assert!((front["pointMm"][2].as_f64().unwrap() - 19.9).abs() < 0.001);
        assert_eq!(at(48, 40, 180, 0).unwrap()["instanceId"], 781);
        assert_eq!(at(48, 22, 0, 90).unwrap()["instanceId"], 781);
        assert_eq!(at(48, 57, 0, 90).unwrap()["instanceId"], 782);
        assert!(at(0, 0, 0, 0).unwrap()["instanceId"].is_null());
        assert!(at(96, 40, 0, 0).is_err());
        assert!(at(48, 80, 0, 0).is_err());
        assert!(at(48, 40, 0, 91).is_err());
        assert!(serde_json::from_value::<Pick>(json!({"x":1,"y":1,"typo":1})).is_err());
    }

    #[test]
    fn highlights_are_render_only_and_validate_ids() {
        let model = sample();
        let request = |ids: Vec<u64>| {
            let args = serde_json::from_value(
                json!({"width":96,"height":80,"yaw":0,"pitch":90,"instanceIds":ids}),
            )
            .unwrap();
            highlight(&model, args)
        };
        let png = request(vec![782]).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        let upper = (22 * 96 + 48) * 3;
        let lower = (57 * 96 + 48) * 3;
        assert!(pixels[upper + 2] > pixels[upper]); // formerly red, now slate
        assert!(pixels[lower].saturating_sub(pixels[lower + 2]) > 100); // blue, now orange
        assert_eq!(model, sample());
        assert!(request(vec![781, 781]).is_err());
        assert!(request(vec![0]).is_err());
        assert!(request(vec![]).is_err());
    }

    #[test]
    fn named_views_and_layer_ranges_use_the_same_camera() {
        let mut model = sample();
        model.parts[1].pos[1] = 4;
        let args =
            serde_json::from_value(json!({"width":64,"height":64,"views":["bottom","right"]}))
                .unwrap();
        let images = views(&model, args).unwrap();
        assert_eq!(
            images[0],
            ("bottom", render(&model, 64, 64, 0., -90.).unwrap())
        );
        assert_eq!(
            images[1],
            ("right", render(&model, 64, 64, 90., 0.).unwrap())
        );
        let args =
            serde_json::from_value(json!({"width":64,"height":64,"minLayer":4,"maxLayer":4}))
                .unwrap();
        let image = layers(&model, args).unwrap();
        model.parts.remove(0);
        assert_eq!(image, render(&model, 64, 64, 29., 20.).unwrap());
    }

    #[test]
    fn section_caps_leave_the_tapered_pocket_open() {
        let mut model = sample();
        model.parts.truncate(1);
        let mut cut = vec![];
        cut_part(&triangles(&model).unwrap(), 1, 1., 1., &mut cut);
        let mut area = 0.;
        for t in cut {
            assert!(t.points.iter().all(|p| p[1] <= 1.));
            if t.points.iter().all(|p| p[1] == 1.) {
                let [a, b, c] = t.points;
                area += ((b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0])).abs() / 2.;
            }
        }
        let expected = 9.8_f32.powi(2) - (6.75 - 2. * 20_f32.to_radians().tan()).powi(2);
        assert!((area - expected).abs() < 0.001);
        let request = |keep: &str| {
            let args = serde_json::from_value(
                json!({"axis":"x","at":0,"keep":keep,"width":64,"height":64}),
            )
            .unwrap();
            section(&model, args)
        };
        assert!(request("lower").is_err());
        assert_eq!(
            request("upper").unwrap(),
            render(&model, 64, 64, 29., 20.).unwrap()
        );
    }
}
