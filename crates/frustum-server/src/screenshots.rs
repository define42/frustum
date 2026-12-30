//! Live render backend selection. Device creation and readback happen only on
//! the blocking render worker. Neither the simulation nor stdio needs a GPU.
use frustum_mcp::live_render::{reflectance, surface, Frame, Snapshot, PLATE};
use frustum_renderer::headless::{Renderer, Triangle, View};
use serde_json::Value;
use std::{
    env,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::Mutex,
    time::Instant,
};

enum Device {
    Uninitialized,
    Wgpu(Box<Renderer>),
    Cpu,
}

// Keep the device, pipelines and shadow target warm across screenshots.
// The server admits only one job, so this lock never queues another render.
static DEVICE: Mutex<Device> = Mutex::new(Device::Uninitialized);

// Match the browser's compact plastic codes. Other finishes also need the
// plate flag since the material float no longer identifies a studded top.
fn finish(kind: u32, bits: u32) -> f32 {
    if bits == 0 {
        return 0.;
    }
    // PLATE alone uses the default roughness and IOR, so preserve any
    // custom plate finish alongside the procedural stud flag.
    let standard_plate = (7 << 14) | (3 << 4) | 8;
    if bits >> 7 != 7 << 7 || (kind == PLATE && bits != standard_plate) {
        return frustum_renderer::packed_material(bits | (u32::from(kind == PLATE) << 17));
    }
    let (roughness, f0) = reflectance(bits);
    if (bits >> 4) & 7 == 3 {
        -1. - roughness
    } else {
        -3. - (roughness * 100.).round() - f0
    }
}

impl Device {
    fn open() -> Result<Self, String> {
        let software = match env::var("FRUSTUM_LIVE_RENDERER").as_deref() {
            Ok("cpu") => return Ok(Self::Cpu),
            Ok("wgpu") => true,
            Ok("auto" | "") | Err(_) => false,
            Ok(_) => return Err("Expected FRUSTUM_LIVE_RENDERER=auto, wgpu or cpu".into()),
        };
        let renderer = tokio::runtime::Handle::current().block_on(Renderer::new(software))?;
        eprintln!("Live screenshots using wgpu on {}", renderer.adapter_name());
        Ok(Self::Wgpu(Box::new(renderer)))
    }

    fn draw(&mut self, frame: Frame<'_>, deadline: Instant) -> Result<Option<Vec<u8>>, String> {
        if matches!(self, Self::Uninitialized) {
            *self = Self::open()?;
        }
        let Self::Wgpu(renderer) = self else {
            return Ok(None);
        };
        let scene = frame.scene.iter().map(|t| {
            let (kind, bits) = surface(t.part);
            Triangle {
                points: t.points,
                normal: t.normal,
                rgb: t.rgb,
                kind,
                finish: finish(kind, bits),
            }
        });
        let view = View {
            origin: frame.origin,
            width: frame.width,
            height: frame.height,
            eye: frame.eye,
            target: frame.target,
            vertical_fov: frame.vertical_fov,
            pixels_per_stud: frame.pixels_per_stud,
        };
        renderer.render(view, scene, deadline).map(Some)
    }
}

pub fn render(snapshot: Snapshot, deadline: Instant) -> Result<Value, String> {
    snapshot.render(deadline, |frame| {
        let mut device = DEVICE.try_lock().ok()?;
        // Some driver failures surface as wgpu validation panics. Disable
        // a failed backend and reuse the exact same snapshot for CPU fallback.
        let result = catch_unwind(AssertUnwindSafe(|| device.draw(frame, deadline)))
            .unwrap_or_else(|_| Err("wgpu device failure".into()));
        match result {
            Ok(rgb) => rgb,
            Err(_) if Instant::now() >= deadline => None,
            Err(error) => {
                *device = Device::Cpu;
                eprintln!("Live screenshots using CPU renderer: {error}");
                None
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use frustum_mcp::live_render::BOX;
    use frustum_renderer::{is_transparent, packed_material};

    #[test]
    fn plastic_and_special_finishes_share_the_browser_encoding() {
        let plastic = (7 << 14) | (3 << 4) | 8;
        assert_eq!(finish(BOX, plastic), -1.25);
        let high_ior = (7 << 14) | (7 << 4) | 8;
        assert!((-28.17..-28.15).contains(&finish(BOX, high_ior)));
        assert_eq!(finish(PLATE, high_ior), packed_material(high_ior | 1 << 17));
        for bits in [
            plastic | (1 << 7),
            plastic | (3 << 8),
            plastic | (2 << 11),
            4 << 14,
        ] {
            assert_eq!(finish(BOX, bits), packed_material(bits));
            let plate = finish(PLATE, bits);
            assert_eq!(plate, packed_material(bits | (1 << 17)));
            assert_eq!(is_transparent(plate), bits >> 11 != 56);
        }
    }
}
