//! Single-sample, off-screen screenshots using the browser's world shader.
//! All coordinates, including the camera and sun, are chunk-relative studs.
use crate::pipeline::{self, Frame, Pass, Pipelines};
use bytemuck::{bytes_of, cast_slice};
use glam::{Mat4, Vec3};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::Instant,
};
use wgpu::{self as w, util::DeviceExt};

mod geometry;
pub use geometry::{Triangle, View};

const FORMAT: w::TextureFormat = w::TextureFormat::Rgba8UnormSrgb;
const TIMEOUT: &str = "Live render timed out";

// Colours and material travel with the expanded vertices. One identity
// instance supplies the offset and scale expected by both brick passes.
const IDENTITY: [f32; 6] = [0., 0., 0., 1., 1., 1.];
pub(super) const BRICKS: [w::VertexBufferLayout<'static>; 2] = [
    w::VertexBufferLayout {
        array_stride: size_of::<geometry::PaintedVertex>() as u64,
        step_mode: w::VertexStepMode::Vertex,
        attributes: &w::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Snorm16x4, 5 => Float32x3, 6 => Float32],
    },
    w::VertexBufferLayout {
        array_stride: size_of_val(&IDENTITY) as u64,
        step_mode: w::VertexStepMode::Instance,
        attributes: &w::vertex_attr_array![3 => Float32x3, 4 => Float32x3],
    },
];

impl Frame {
    fn new(view: &View) -> Result<Self, String> {
        let eye = Vec3::from(view.eye);
        let target = Vec3::from(view.target);
        let (w, h) = (view.width as f32, view.height as f32);
        let (projection, center, extent) = if let Some(fov) = view.vertical_fov {
            (
                Mat4::perspective_rh(fov, w / h, 0.08, crate::HORIZON + 128.),
                eye,
                128.,
            )
        } else {
            // The CPU camera fits the projected scene and reports the eye
            // along the centre ray, with the target halfway through the scene.
            let x = w * 0.5 / view.pixels_per_stud;
            let y = h * 0.5 / view.pixels_per_stud;
            let far = 2. * eye.distance(target) + 1.;
            (
                Mat4::orthographic_rh(-x, x, -y, y, 0.01, far),
                target,
                (1.2 * x).clamp(64., 160.),
            )
        };
        let vp = projection * Mat4::look_at_rh(eye, target, Vec3::Y);
        let inverse = vp.inverse();
        if !inverse.is_finite() {
            return Err("Invalid live camera".into());
        }
        let sun = center + Vec3::new(-185., 325., 145.);
        let light = Mat4::orthographic_rh(-extent, extent, -extent, extent, 10., 1000.)
            * Mat4::look_at_rh(sun, center, Vec3::Y);
        Ok(Self {
            view_proj: vp.to_cols_array_2d(),
            light: light.to_cols_array_2d(),
            inverse: inverse.to_cols_array_2d(),
            eye: eye.extend(f32::from(view.vertical_fov.is_some())).into(),
            // No local avatar contact shadow. The attachment encodes sRGB.
            foot: [0., -100., 0., 0.],
            viewport: [w, h, 0., 0.],
            // Screenshots use local geometry and the shader's short-range fog.
            landscape: [0.; 4],
            brick_origin: [0.; 4],
        })
    }
}

/// Keep the device, pipelines and shadow map warm between screenshots.
pub struct Renderer {
    device: w::Device,
    queue: w::Queue,
    pipelines: Pipelines,
    uniform: w::Buffer,
    identity: w::Buffer,
    name: String,
    software: bool,
    failed: Arc<AtomicBool>,
}

impl Renderer {
    pub async fn new(allow_software: bool) -> Result<Self, String> {
        if w::Instance::enabled_backend_features().is_empty() {
            return Err("No native wgpu backend available".into());
        }
        let adapter = w::Instance::default()
            .request_adapter(&w::RequestAdapterOptions {
                power_preference: w::PowerPreference::HighPerformance,
                ..Default::default()
            })
            .await
            .map_err(|e| e.to_string())?;
        let info = adapter.get_info();
        let software = matches!(info.device_type, w::DeviceType::Cpu | w::DeviceType::Other);
        if software && !allow_software {
            return Err("No hardware wgpu adapter available".into());
        }
        let (device, queue) = adapter
            .request_device(&w::DeviceDescriptor::default())
            .await
            .map_err(|e| e.to_string())?;
        // A lost device or allocation failure should fail the screenshot
        // rather than invoke wgpu's default panic handler in the server.
        let failed = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&failed);
        device.set_device_lost_callback(move |_, _| flag.store(true, Ordering::Relaxed));
        let flag = Arc::clone(&failed);
        device.on_uncaptured_error(Arc::new(move |_| flag.store(true, Ordering::Relaxed)));
        device.push_error_scope(w::ErrorFilter::Validation);
        let uniform = device.create_buffer(&w::BufferDescriptor {
            label: Some("Camera and sun"),
            size: size_of::<Frame>() as u64,
            usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let identity = device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("Identity instance"),
            contents: bytes_of(&IDENTITY),
            usage: w::BufferUsages::VERTEX,
        });
        let pipelines = Pipelines::new(&device, FORMAT, 1, &uniform);
        if let Some(error) = device.pop_error_scope().await {
            return Err(error.to_string());
        }
        Ok(Self {
            device,
            queue,
            pipelines,
            uniform,
            identity,
            name: info.name,
            software,
            failed,
        })
    }

    pub fn adapter_name(&self) -> &str {
        &self.name
    }

    pub fn is_software(&self) -> bool {
        self.software
    }

    /// Return tightly packed, top-down RGB8. Run only on a render worker.
    pub fn render(
        &mut self,
        view: View,
        scene: impl ExactSizeIterator<Item = Triangle>,
        deadline: Instant,
    ) -> Result<Vec<u8>, String> {
        self.render_with_landscape(view, scene, &[], [0.; 2], 0., deadline)
    }

    /// Draw the same packed horizon mesh as the browser. The offset is
    /// the landscape origin relative to the detailed scene, in chunks.
    pub fn render_with_landscape(
        &mut self,
        view: View,
        scene: impl ExactSizeIterator<Item = Triangle>,
        landscape: &[u8],
        offset: [f32; 2],
        brick_reach: f32,
        deadline: Instant,
    ) -> Result<Vec<u8>, String> {
        let device = &self.device;
        if self.failed.load(Ordering::Relaxed) {
            return Err("Headless wgpu device failed".into());
        }
        let (w, h) = (view.width, view.height);
        if !(1..=1024).contains(&w)
            || !(1..=1024).contains(&h)
            || w * h > 1024 * 768
            || !(1..=300_000).contains(&scene.len())
        {
            return Err("Invalid live scene size".into());
        }
        let mut frame = Frame::new(&view)?;
        if !landscape.len().is_multiple_of(48)
            || landscape.len() as u64 > device.limits().max_buffer_size
            || (!landscape.is_empty() && view.vertical_fov.is_none())
        {
            return Err("Invalid live landscape".into());
        }
        let horizon = (!landscape.is_empty()).then(|| {
            frame.landscape = [offset[0], 0., offset[1], crate::HORIZON];
            // Use the browser's walking haze rather than the short-range fog.
            frame.brick_origin[3] = brick_reach;
            device.create_buffer_init(&w::util::BufferInitDescriptor {
                label: Some("Live landscape"),
                contents: landscape,
                usage: w::BufferUsages::VERTEX,
            })
        });
        let data = geometry::vertices(scene, deadline)?;
        let count = data.len() as u32;
        let vertices = device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("Live triangles"),
            contents: cast_slice(&data),
            usage: w::BufferUsages::VERTEX,
        });
        drop(data);
        let color = pipeline::texture(
            device,
            "Live image",
            FORMAT,
            w,
            h,
            1,
            w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
        );
        let target = color.create_view(&Default::default());
        let depth = pipeline::texture(
            device,
            "Live depth",
            pipeline::DEPTH,
            w,
            h,
            1,
            w::TextureUsages::RENDER_ATTACHMENT,
        )
        .create_view(&Default::default());
        let stride = (4 * w).next_multiple_of(w::COPY_BYTES_PER_ROW_ALIGNMENT);
        let output = device.create_buffer(&w::BufferDescriptor {
            label: Some("Live image readback"),
            size: u64::from(stride * h),
            usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        let draw = |pass: &mut w::RenderPass<'_>, stage: &Pass| {
            pass.set_pipeline(&stage.pipeline);
            pass.set_bind_group(0, &stage.group, &[]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_vertex_buffer(1, self.identity.slice(..));
            pass.draw(0..count, 0..1);
        };
        let pipes = &self.pipelines;
        {
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("Sun"),
                depth_stencil_attachment: Some(depth_attachment(
                    &pipes.shadow_map,
                    w::StoreOp::Store,
                )),
                ..Default::default()
            });
            draw(&mut pass, &pipes.shadow);
        }
        {
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("Live world"),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: &target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: w::Operations {
                        load: w::LoadOp::Clear(w::Color {
                            r: 0.61,
                            g: 0.77,
                            b: 0.8,
                            a: 1.,
                        }),
                        store: w::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(depth_attachment(&depth, w::StoreOp::Discard)),
                ..Default::default()
            });
            draw(&mut pass, &pipes.solid);
            if let Some(buffer) = &horizon {
                pass.set_pipeline(&pipes.landscape.pipeline);
                pass.set_bind_group(0, &pipes.landscape.group, &[]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..(landscape.len() / 16) as u32, 0..1);
            }
            if view.vertical_fov.is_some() {
                pass.set_pipeline(&pipes.sky.pipeline);
                pass.set_bind_group(0, &pipes.sky.group, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        encoder.copy_texture_to_buffer(
            color.as_image_copy(),
            w::TexelCopyBufferInfo {
                buffer: &output,
                layout: w::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            color.size(),
        );
        if Instant::now() >= deadline {
            return Err(TIMEOUT.into());
        }
        self.queue.write_buffer(&self.uniform, 0, bytes_of(&frame));
        let index = self.queue.submit([encoder.finish()]);
        let (tx, rx) = mpsc::channel();
        output.map_async(w::MapMode::Read, .., move |result| {
            let _ = tx.send(result);
        });
        // The server times out its response independently. Submitted work
        // cannot be cancelled. Retain the worker's render permit until it
        // finishes, even if the caller has disconnected.
        device
            .poll(w::PollType::Wait {
                submission_index: Some(index),
                timeout: None,
            })
            .map_err(|e| e.to_string())?;
        rx.try_recv()
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        if self.failed.load(Ordering::Relaxed) {
            return Err("Headless wgpu device failed".into());
        }
        let mut rgb = Vec::with_capacity((3 * w * h) as usize);
        for row in output.get_mapped_range(..).chunks_exact(stride as usize) {
            if Instant::now() >= deadline {
                return Err(TIMEOUT.into());
            }
            for rgba in row[..(4 * w) as usize].as_chunks::<4>().0 {
                rgb.extend_from_slice(&rgba[..3]);
            }
        }
        output.unmap();
        Ok(rgb)
    }
}

fn depth_attachment(
    view: &w::TextureView,
    store: w::StoreOp,
) -> w::RenderPassDepthStencilAttachment<'_> {
    w::RenderPassDepthStencilAttachment {
        view,
        depth_ops: Some(w::Operations {
            load: w::LoadOp::Clear(1.),
            store,
        }),
        stencil_ops: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perspective_matches_the_game_camera() {
        let view = View {
            width: 641,
            height: 480,
            eye: [3., 9., 7.],
            target: [0., 8., 4.],
            vertical_fov: Some(68f32.to_radians()),
            pixels_per_stud: 0.,
        };
        let frame = Frame::new(&view).unwrap();
        let expected = crate::scene::perspective(
            view.eye.into(),
            view.target.into(),
            view.vertical_fov.unwrap(),
            view.width as f32 / view.height as f32,
            0.,
        );
        assert_eq!(frame.view_proj, expected.to_cols_array_2d());
        assert_eq!(frame.eye[3], 1.);
    }

    #[test]
    fn orthographic_projection_preserves_the_fitted_scale() {
        let view = View {
            width: 640,
            height: 480,
            eye: [99., 102., 97.],
            target: [-1., 2., -3.],
            vertical_fov: None,
            pixels_per_stud: 8.,
        };
        let frame = Frame::new(&view).unwrap();
        let projection = Mat4::from_cols_array_2d(&frame.view_proj);
        let center = Vec3::from(view.target);
        let right = Vec3::new(1., 0., -1.).normalize();
        let p = projection.project_point3(center + right);
        assert!((p.x * 320. - 8.).abs() < 0.001);
        assert!(p.y.abs() < 1e-5 && (0.0..1.0).contains(&p.z));
        assert_eq!(frame.eye[3], 0.);
    }
}
