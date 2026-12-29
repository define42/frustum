//! Orthographic software rasterizer. No window system, GPU or installed fonts needed.
use crate::{blueprint::Model, editor::origin_mm};

type V = [f32; 3];
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

struct Triangle {
    points: [V; 3],
    normal: V,
    rgb: u32,
}

fn triangles(model: &Model) -> Result<Vec<Triangle>, String> {
    let origin = origin_mm(model.parts.first().ok_or("cannot render an empty model")?);
    let mut scene = Vec::new();
    for part in &model.parts {
        let mesh = part.brick.mesh().map_err(|e| e.to_string())?;
        let rgb = model.palette.get(part.color).ok_or("missing paint")?.1;
        // Remove the world offset before converting to single precision.
        let pos = origin_mm(part);
        let center: V = std::array::from_fn(|i| (pos[i] - origin[i]) as f32);
        for (i, p) in mesh.positions.as_chunks::<3>().0.iter().enumerate() {
            scene.push(Triangle {
                points: p.map(|v| std::array::from_fn(|k| v[k] + center[k])),
                normal: mesh.normals[i * 3],
                rgb,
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

    fn project(&self, p: V) -> V {
        std::array::from_fn(|i| dot(self.axes[i], p) * self.scale + self.offset[i])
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
fn raster([a, b, c]: [V; 3], w: usize, h: usize, mut write: impl FnMut(usize, f32)) {
    let [bx, by, bz] = std::array::from_fn(|i| b[i] - a[i]);
    let [cx, cy, cz] = std::array::from_fn(|i| c[i] - a[i]);
    let area = bx * cy - cx * by;
    if area.abs() < 1e-7 {
        return;
    }
    let span = |i: usize, n: usize| {
        let start = a[i].min(b[i]).min(c[i]).ceil() as usize;
        let end = a[i].max(b[i]).max(c[i]).floor() as usize;
        start..=end.min(n - 1)
    };
    let inv = area.recip();
    let xs = span(0, w);
    for y in span(1, h) {
        let dy = y as f32 - a[1];
        for x in xs.clone() {
            let dx = x as f32 - a[0];
            let u = (dx * cy - dy * cx) * inv;
            let v = (dy * bx - dx * by) * inv;
            if u >= -1e-5 && v >= -1e-5 && u + v <= 1.00001 {
                write(y * w + x, a[2] + u * bz + v * cz);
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
    fn new(scene: &[Triangle], size: usize, yaw: f64, pitch: f64) -> Self {
        // Light from the viewer's left. Illuminate the pockets for underside views.
        let view = View::fit(
            scene,
            size,
            size,
            yaw - 66.,
            if pitch < 0. { -54. } else { 54. },
            0.02,
        );
        let mut depth = vec![f32::NEG_INFINITY; size * size];
        for t in scene {
            // Use the back of each solid as the blocker to avoid self-shadow artifacts.
            if dot(t.normal, view.axes[2]) < 0. {
                raster(t.points.map(|p| view.project(p)), size, size, |i, z| {
                    depth[i] = depth[i].max(z)
                });
            }
        }
        Self { view, size, depth }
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

struct Paint {
    normal: V,
    shade: V,
    light: V,
}

impl Paint {
    fn new(t: &Triangle, camera: &View, sun: V) -> Self {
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
            shade: base.map(|v| 0.88 * v * fill + rim),
            light: base.map(|v| (0.54 * v + 0.014) * key + 0.11 * gloss),
        }
    }
}

#[derive(Clone, Copy)]
struct Pixel {
    depth: f32,
    paint: u32,
}

// Neighbours above the tangent plane darken joints and pockets. A narrow
// highlight on convex edges keeps studs legible even on black plastic.
fn ambient(depth: &[Pixel], w: usize, h: usize, x: usize, y: usize, n: V, r: isize) -> (f32, f32) {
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
                depth[v * w + u].depth - depth[y * w + x].depth,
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

/// Render the whole model to an RGB PNG. Angles are in degrees from +Z toward +X and above the grid.
pub fn render(
    model: &Model,
    width: u32,
    height: u32,
    yaw: f64,
    pitch: f64,
) -> Result<Vec<u8>, String> {
    if !(64..=1600).contains(&width) || !(64..=1600).contains(&height) {
        return Err("image dimensions must be 64–1600 pixels".into());
    }
    if !yaw.is_finite() || !pitch.is_finite() {
        return Err("camera angles must be finite".into());
    }
    let scene = triangles(model)?;
    let (w, h) = (width as usize * 2, height as usize * 2);
    let camera = View::fit(&scene, w, h, yaw, pitch, 0.085);
    let shadow = Shadow::new(&scene, w.max(h).clamp(512, 2048), yaw, pitch);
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
    for t in scene {
        if dot(t.normal, camera.axes[2]) > 0. {
            let paint = paints.len() as u32;
            paints.push(Paint::new(&t, &camera, shadow.view.axes[2]));
            raster(t.points.map(|p| camera.project(p)), w, h, |i, z| {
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
        for x in (0..w).step_by(2) {
            let u = x as f32 / w as f32 - 0.5;
            let v = y as f32 / h as f32 - 0.4;
            let fade = ((0.5 - u.abs().max((v - 0.1).abs())) * 9.).clamp(0., 1.);
            let bg = 0.97 - 0.19 * (u * u + v * v) - 0.20 * fade * floor[(y / 2) * (w / 2) + x / 2];
            let mut rgb = [0.; 3];
            for (sx, sy) in [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)] {
                let sample = depth[sy * w + sx];
                let color = if sample.depth.is_finite() {
                    let p = &paints[sample.paint as usize];
                    let pos = camera.world([sx as f32, sy as f32, sample.depth]);
                    let key = shadow.visibility(pos);
                    let (ao, edge) = ambient(&depth, w, h, sx, sy, p.normal, r);
                    std::array::from_fn(|i| {
                        ao * (p.shade[i] + key * p.light[i]) * (1. - 0.12 * v - 0.075 * u)
                            + 0.034 * edge
                    })
                } else {
                    [bg, bg - 0.008, bg - 0.036]
                };
                for i in 0..3 {
                    rgb[i] += color[i];
                }
            }
            pixels.extend(rgb.map(|v| ((v * 0.25).powf(1. / 2.2) * 255. + 0.5) as u8));
        }
    }
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer
        .write_image_data(&pixels)
        .map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint::Part;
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
                    instance_id: None,
                })
                .collect(),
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
}
