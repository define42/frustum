//! Single-sample live screenshots. Use the editor's CPU depth, shadow and
//! lighting code, but bound the working set independently of editor settings.
use super::{ambient, dot, raster, rgb_png, Paint, Pixel, Shadow, Triangle, View, V};
use crate::live_render::{reflectance, surface, transparent, Frame, PLATE, STACK};
use std::time::Instant;

const NEAR: f32 = 0.1;
const TIMEOUT: &str = "Live render timed out";
const HORIZON: V = [0.61, 0.79, 0.86];

type Perspective = (V, V, f32);

struct Camera {
    view: View,
    eye: V,
    target: V,
    perspective: bool,
}

impl Camera {
    fn new(
        scene: &[Triangle],
        w: usize,
        h: usize,
        pose: Option<Perspective>,
    ) -> Result<Self, String> {
        let cx = (w - 1) as f32 * 0.5;
        let cy = (h - 1) as f32 * 0.5;
        if let Some((eye, target, fov)) = pose {
            let back: V = std::array::from_fn(|i| eye[i] - target[i]);
            let length = dot(back, back).sqrt();
            let horizontal = back[0].hypot(back[2]);
            if !length.is_finite()
                || horizontal < 1e-6
                || !(0.01..std::f32::consts::PI).contains(&fov)
            {
                return Err("Invalid live camera direction or field of view".into());
            }
            let back = back.map(|a| a / length);
            let right = [
                (eye[2] - target[2]) / horizontal,
                0.,
                (target[0] - eye[0]) / horizontal,
            ];
            // Right cross back gives screen down. With a level camera facing
            // -Z, image right is +X and image down is -Y.
            let down = [
                -right[2] * back[1],
                -horizontal / length,
                right[0] * back[1],
            ];
            let view = View {
                axes: [right, down, back],
                scale: h as f32 * 0.5 / (fov * 0.5).tan(),
                offset: [cx, cy, 0.],
            };
            return Ok(Self {
                view,
                eye,
                target,
                perspective: true,
            });
        }
        let view = View::fit(
            scene,
            w,
            h,
            45.,
            (1f64 / 3f64.sqrt()).asin().to_degrees(),
            0.045,
        );
        // Orthographic rays are parallel. Place the reported eye on the
        // centre ray, clear of the frontmost vertex of the selected region.
        let mut min = f32::INFINITY;
        let mut max = f32::NEG_INFINITY;
        for t in scene {
            for p in t.points {
                let depth = dot(p, view.axes[2]) * view.scale;
                min = min.min(depth);
                max = max.max(depth);
            }
        }
        Ok(Self {
            eye: view.world([cx, cy, max + w.max(h) as f32]),
            target: view.world([cx, cy, (min + max) * 0.5]),
            view,
            perspective: false,
        })
    }

    fn ray(&self, x: f32, y: f32) -> V {
        let u = (x - self.view.offset[0]) / self.view.scale;
        let v = (y - self.view.offset[1]) / self.view.scale;
        let [right, down, back] = self.view.axes;
        std::array::from_fn(|i| right[i] * u + down[i] * v - back[i])
    }

    fn project(&self, t: &Triangle, mut emit: impl FnMut([V; 3])) {
        if !self.perspective {
            if dot(t.normal, self.view.axes[2]) > 0. {
                emit(t.points.map(|p| self.view.project(p)));
            }
            return;
        }
        let relative = t
            .points
            .map(|p| std::array::from_fn(|i| p[i] - self.eye[i]));
        if dot(t.normal, relative[0]) >= 0. {
            return;
        }
        let [right, down, back] = self.view.axes;
        let vertices = relative.map(|p| [dot(right, p), dot(down, p), -dot(back, p)]);
        // Reciprocal distance is linear over a projected triangle, and the
        // nearest sample has the largest value, as for the orthographic view.
        let project = |[x, y, d]: V| {
            let z = d.recip();
            [
                self.view.offset[0] + x * self.view.scale * z,
                self.view.offset[1] + y * self.view.scale * z,
                z,
            ]
        };
        if vertices.iter().all(|p| p[2] >= NEAR) {
            emit(vertices.map(project));
            return;
        }
        // Clip the polygon in camera space before division. Intersections
        // with the near plane produce at most a quad, never mirrored faces.
        let mut poly = [[0.; 3]; 4];
        let mut n = 0;
        let mut prev = vertices[2];
        for p in vertices {
            if (prev[2] >= NEAR) != (p[2] >= NEAR) {
                let a = (NEAR - prev[2]) / (p[2] - prev[2]);
                poly[n] = project([
                    prev[0] + a * (p[0] - prev[0]),
                    prev[1] + a * (p[1] - prev[1]),
                    NEAR,
                ]);
                n += 1;
            }
            if p[2] >= NEAR {
                poly[n] = project(p);
                n += 1;
            }
            prev = p;
        }
        for i in 2..n {
            emit([poly[0], poly[i - 1], poly[i]]);
        }
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn mix(a: V, b: V, w: f32) -> V {
    std::array::from_fn(|i| a[i] + w * (b[i] - a[i]))
}

// Evaluate the finish once per span. Use the same roughness, Fresnel F0
// and emission scale as the world shader, with a simple sky reflection.
struct LivePaint {
    lighting: Paint,
    glow: V,
    alpha: f32,
}

impl LivePaint {
    fn new(t: &Triangle, view: &View, light: V) -> Self {
        let (_, bits) = surface(t.part);
        if bits == 0 {
            return Self {
                lighting: Paint::new(t, view, light),
                glow: [0.; 3],
                alpha: 1.,
            };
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
        let fill = 0.37 + 0.09 * t.normal[1] + 0.10 * normal[0].max(0.) + 0.05 * facing;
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
            lighting: Paint {
                normal,
                shade,
                light: key,
            },
            glow: base.map(|c| c * emission),
            alpha: opacity * (1. - transmission * clear),
        }
    }

    fn shade(&self, sun: f32, ao: f32, edge: f32) -> V {
        std::array::from_fn(|i| {
            ao * (self.lighting.shade[i] + sun * self.lighting.light[i])
                + 0.034 * edge
                + self.glow[i]
        })
    }
}

// Approximate the tapered top studs on simplified plates as in world.wgsl.
// Fade sub-pixel detail to avoid moiré when looking along the ground.
fn studs(p: V, view: V, light: V, footprint: f32) -> f32 {
    if footprint >= 0.7 {
        return 1.;
    }
    let x = p[0] - p[0].floor() - 0.5;
    let z = p[2] - p[2].floor() - 0.5;
    let coverage =
        |x: f32, z: f32, r: f32| smooth(0.5 + (r - x.abs().max(z.abs())) / footprint.max(0.01));
    let base = coverage(x, z, 0.34);
    let cap = coverage(x + 0.16 * view[0], z + 0.16 * view[2], 0.26);
    let shade = coverage(
        x + 0.22 * light[0] / light[1],
        z + 0.22 * light[2] / light[1],
        0.26,
    );
    let wall = (base - cap).max(0.);
    let shadow = shade * (1. - base.max(cap));
    1. + (0.08 * cap - 0.44 * wall - 0.36 * shadow) * smooth((0.7 - footprint) / 0.52)
}

// Measure from the joint between the top Quads and the Full bricks below.
// Depth is in Quad layers down from the walking surface.
fn joint_gap(depth: f32, layers: u32) -> f32 {
    let offset = depth - (layers % 4) as f32;
    let pitch = if offset < 0. { 1. } else { 4. };
    (offset - (offset / pitch).round() * pitch).abs()
}

pub(crate) fn draw(
    scene: &[Triangle],
    origin: [f64; 2],
    width: u32,
    height: u32,
    perspective: Option<Perspective>,
    deadline: Instant,
    accelerated: impl FnOnce(Frame<'_>) -> Option<Vec<u8>>,
) -> Result<(Vec<u8>, V, V), String> {
    let expired = || Instant::now() >= deadline;
    if expired() {
        return Err(TIMEOUT.into());
    }
    if scene.is_empty() || width == 0 || height == 0 {
        return Err("Cannot render an empty scene or image".into());
    }
    let (w, h) = (width as usize, height as usize);
    let camera = Camera::new(scene, w, h, perspective)?;
    let view = &camera.view;
    if let Some(rgb) = accelerated(Frame {
        origin,
        scene,
        width,
        height,
        eye: camera.eye,
        target: camera.target,
        vertical_fov: perspective.map(|p| p.2),
        pixels_per_stud: view.scale,
    }) {
        if expired() {
            return Err(TIMEOUT.into());
        }
        return Ok((rgb_png(width, height, &rgb)?, camera.eye, camera.target));
    }
    if expired() {
        return Err(TIMEOUT.into());
    }
    // Keep the sun in world space so turning around does not move shadows.
    let size = w.max(h).clamp(384, 1024);
    let sun = View::fit(scene, size, size, -51.9, 54.1, 0.02);
    let opaque = scene.partition_point(|t| !transparent(t.part));
    let shadow = Shadow::build(&scene[..opaque], size, sun, expired).ok_or(TIMEOUT)?;
    let light = shadow.view.axes[2];
    let mut depth = vec![
        Pixel {
            depth: f32::NEG_INFINITY,
            paint: 0
        };
        w * h
    ];
    let project = |depth: &mut [Pixel], indices: std::ops::Range<usize>| {
        for index in indices {
            if expired() {
                return Err(TIMEOUT);
            }
            camera.project(&scene[index], |points| {
                raster(points, 0..w, 0..h, |x, y, z| {
                    let pixel = &mut depth[y * w + x];
                    if z > pixel.depth {
                        *pixel = Pixel {
                            depth: z,
                            paint: index as u32,
                        };
                    }
                });
            });
        }
        Ok(())
    };
    project(&mut depth, 0..opaque)?;

    // Retain one paint per scan span rather than a second scene-sized array.
    let mut last = 0;
    let mut paint = LivePaint::new(&scene[0], view, light);
    let mut pixels = Vec::with_capacity(w * h * 3);
    let radius = (view.scale * 0.9)
        .min(w.min(h) as f32 * 0.012)
        .round()
        .max(1.) as isize;
    for y in 0..h {
        if expired() {
            return Err(TIMEOUT.into());
        }
        let bg = mix([0.94, 0.96, 0.96], [0.75, 0.84, 0.88], y as f32 / h as f32);
        for x in 0..w {
            let sample = depth[y * w + x];
            let z = sample.depth;
            let (x0, y0) = (x as f32, y as f32);
            let rgb = if !z.is_finite() {
                if camera.perspective {
                    let ray = camera.ray(x0, y0);
                    let elevation = ray[1] / dot(ray, ray).sqrt();
                    mix(
                        HORIZON,
                        [0.082, 0.333, 0.79],
                        smooth((elevation + 0.05) / 0.77),
                    )
                } else {
                    bg
                }
            } else {
                let id = sample.paint as usize;
                if id != last {
                    last = id;
                    paint = LivePaint::new(&scene[id], view, light);
                }
                let mut normal = paint.lighting.normal;
                let (pos, to_eye, depth_scale, footprint, fog) = if camera.perspective {
                    let ray = camera.ray(x0, y0);
                    let distance = 1. / z;
                    let p = std::array::from_fn(|i| camera.eye[i] + distance * ray[i]);
                    let length = dot(ray, ray).sqrt();
                    let to_eye = ray.map(|d| -d / length);
                    // Express depth differences in pixel units on this
                    // surface's tangent plane, including off-axis rays.
                    normal[2] = -dot(scene[id].normal, ray);
                    (
                        p,
                        to_eye,
                        view.scale * distance,
                        distance / view.scale,
                        smooth((distance - 44.) / 48.),
                    )
                } else {
                    (
                        view.world([x0, y0, z]),
                        view.axes[2],
                        1.,
                        view.scale.recip(),
                        0.,
                    )
                };
                let (mut ao, edge) = ambient(&depth, w, h, [x, y], normal, radius, depth_scale);
                let (kind, _) = surface(scene[id].part);
                if kind == PLATE && scene[id].normal[1] > 0.9 {
                    ao *= studs(pos, to_eye, light, footprint / to_eye[1].max(0.15));
                } else if kind > STACK {
                    // Both triangles on each wall reach the top of the stack.
                    let [a, b, c] = scene[id].points;
                    let top = a[1].max(b[1]).max(c[1]);
                    let gap = joint_gap((top - pos[1]) * 3., kind - STACK);
                    ao *= 1. - 0.25 * (1. - smooth(gap / 0.18)) * smooth(1. - footprint / 0.24);
                }
                let sun = shadow.visibility(pos);
                mix(paint.shade(sun, ao, edge), HORIZON, fog)
            };
            pixels.extend(rgb.map(|v| (v.powf(1. / 2.2) * 255. + 0.5) as u8));
        }
    }
    if opaque < scene.len() {
        // Reuse the depth buffer after opaque lighting. Tint once through the
        // nearest visible pane, even at shared edges or through two windows.
        project(&mut depth, opaque..scene.len())?;
        for (sample, pixel) in depth.iter().zip(pixels.as_chunks_mut::<3>().0) {
            let id = sample.paint as usize;
            if id >= opaque && sample.depth.is_finite() {
                if id != last {
                    last = id;
                    paint = LivePaint::new(&scene[id], view, light);
                }
                for (channel, tint) in pixel.iter_mut().zip(paint.shade(1., 1., 0.)) {
                    let behind = (f32::from(*channel) / 255.).powf(2.2);
                    let value = behind + (tint - behind) * paint.alpha;
                    *channel = (value.powf(1. / 2.2) * 255. + 0.5) as u8;
                }
            }
        }
    }
    let png = rgb_png(width, height, &pixels)?;
    if expired() {
        return Err(TIMEOUT.into());
    }
    Ok((png, camera.eye, camera.target))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_render::{painted, BOX};
    use frustum_brick::id::Parameters;
    use std::{io::Cursor, time::Duration};

    const FORWARD: Perspective = ([0.; 3], [0., 0., -1.], std::f32::consts::FRAC_PI_2);

    fn wall(z: f32, rgb: u32) -> Triangle {
        Triangle {
            points: [[-1., -1., z], [1., -1., z], [0., 1., z]],
            normal: [0., 0., -z.signum()],
            part: 0,
            rgb,
        }
    }

    #[test]
    fn joints_follow_top_quads_above_full_courses() {
        for layers in [1u32, 2, 3, 4, 5, 6, 7, 140, 143] {
            for depth in 0..=layers {
                let height = layers - depth;
                let joint = height.is_multiple_of(4) || height > layers / 4 * 4;
                assert_eq!(joint_gap(depth as f32, layers) == 0., joint);
            }
        }
        assert_eq!(joint_gap(2.5, 143), 0.5);
        assert_eq!(joint_gap(5., 143), 2.);
        assert_eq!(joint_gap(141., 143), 2.);
    }

    #[test]
    fn clips_the_near_plane_before_perspective_division() {
        let view = Camera::new(&[], 100, 100, Some(FORWARD)).unwrap();
        let mut t = wall(-2., 0);
        t.points[2][2] = 1.;
        let mut projected = Vec::new();
        view.project(&t, |points| projected.push(points));
        assert_eq!(projected.len(), 2);
        for [x, y, z] in projected.iter().flatten() {
            assert!(x.is_finite() && y.is_finite());
            assert!(*z > 0. && *z <= NEAR.recip());
        }
        view.project(&wall(2., 0), |_| {
            panic!("Geometry behind the eye was drawn")
        });
        // A face twice as far away spans half the pixels.
        let mut spans = Vec::new();
        for d in [2., 4.] {
            view.project(&wall(-d, 0), |[a, b, _]| spans.push(b[0] - a[0]));
        }
        assert_eq!(spans, [50., 25.]);
    }

    #[test]
    fn camera_turn_and_depth_control_which_wall_is_visible() {
        let scene = [wall(-2., 0xff0000), wall(-3., 0x00ff00), wall(2., 0x0000ff)];
        for (z, dominant) in [(-1., 0), (1., 2)] {
            let pose = ([0.; 3], [0., 0., z], FORWARD.2);
            let deadline = Instant::now() + Duration::from_secs(3);
            let (png, eye, target) =
                draw(&scene, [0.; 2], 96, 72, Some(pose), deadline, |_| None).unwrap();
            assert_eq!((eye, target), (pose.0, pose.1));
            let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
            let mut data = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut data).unwrap();
            assert_eq!((info.width, info.height), (96, 72));
            let center = (36 * 96 + 48) * 3;
            assert!(data[center + dominant] > 120);
            assert!(data[center + 1] < 100);
            assert!(data[center + 2 - dominant] < 100);
        }
    }

    #[test]
    fn software_finish_uses_each_material_code() {
        let view = Camera::new(&[], 100, 100, Some(FORWARD)).unwrap().view;
        let paint = |p| {
            LivePaint::new(
                &Triangle {
                    part: painted(BOX, p),
                    ..wall(-1., 0xa06040)
                },
                &view,
                [0., 0., 1.],
            )
        };
        let p = Parameters::new(1, 1, 0);
        let shade = |p| paint(p).shade(1., 1., 0.);
        let plastic = shade(p);
        assert_ne!(shade(Parameters { metalness: 1, ..p }), plastic);
        assert_ne!(shade(Parameters { roughness: 15, ..p }), plastic);
        assert_ne!(shade(Parameters { ior_code: 7, ..p }), plastic);
        let light = paint(Parameters { emission: 7, ..p });
        assert_eq!(light.shade(0., 0., 0.), light.glow);
        assert!(light.glow[0] > light.glow[1] && light.glow[1] > 0.);
        let pane = Parameters {
            transmission: 7,
            ..p
        };
        assert!(
            paint(pane).alpha
                < paint(Parameters {
                    transmission: 3,
                    ..p
                })
                .alpha
        );
        assert!(
            paint(pane).alpha
                < paint(Parameters {
                    roughness: 15,
                    ..pane
                })
                .alpha
        );
        assert_eq!(paint(Parameters { opacity: 4, ..p }).alpha, 4. / 7.);
    }

    #[test]
    fn glass_tints_once_without_hiding_the_wall_or_casting_an_opaque_shadow() {
        let center = |scene: &[Triangle]| {
            let deadline = Instant::now() + Duration::from_secs(3);
            let (png, _, _) =
                draw(scene, [0.; 2], 96, 72, Some(FORWARD), deadline, |_| None).unwrap();
            let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
            let mut data = vec![0; reader.output_buffer_size().unwrap()];
            reader.next_frame(&mut data).unwrap();
            let i = (36 * 96 + 48) * 3;
            [data[i], data[i + 1], data[i + 2]]
        };
        let red = wall(-2., 0xff0000);
        let mut glass = Parameters::new(1, 1, 0);
        glass.transmission = 7;
        let pane = Triangle {
            part: painted(BOX, glass),
            ..wall(-1., 0x99ccff)
        };
        let clear = center(&[red]);
        let tinted = center(&[red, pane]);
        assert!(tinted[0] > tinted[2] && tinted[2] > clear[2]);
        let behind = Triangle {
            part: pane.part,
            ..wall(-3., 0xffffff)
        };
        assert_eq!(center(&[red, behind]), clear);
        let second = Triangle {
            part: pane.part,
            ..wall(-1.5, 0x00ff00)
        };
        assert_eq!(center(&[red, second, pane]), tinted);
        // A large back face is hidden from the camera but between the wall
        // and the sun. Opaque geometry in this position would cast a shadow.
        let back = Triangle {
            points: [[-20., -20., -1.], [20., -20., -1.], [0., 20., -1.]],
            normal: [0., 0., -1.],
            ..pane
        };
        assert_eq!(center(&[red, back]), clear);
        assert!(center(&[red, Triangle { part: 0, ..back }])[0] < clear[0]);
    }

    #[test]
    fn isometric_eye_is_on_the_diagonal_and_expired_jobs_stop() {
        let scene = [wall(-2., 0xff0000)];
        let deadline = Instant::now() + Duration::from_secs(3);
        let (_, eye, target) = draw(&scene, [0.; 2], 96, 72, None, deadline, |_| None).unwrap();
        let delta: V = std::array::from_fn(|i| eye[i] - target[i]);
        assert!(delta[0] > 0.);
        for d in delta {
            assert!((d - delta[0]).abs() < 1e-4);
        }
        assert_eq!(
            draw(&scene, [0.; 2], 96, 72, None, Instant::now(), |_| None).unwrap_err(),
            TIMEOUT
        );
    }
}
