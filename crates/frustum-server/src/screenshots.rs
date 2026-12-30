//! Live render backend selection. Device creation and readback happen only on
//! the blocking render worker. Neither the simulation nor stdio needs a GPU.
use frustum_mcp::live_render::{Frame, Snapshot};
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
        let scene = frame.scene.iter().map(|t| Triangle {
            points: t.points,
            normal: t.normal,
            rgb: t.rgb,
            kind: t.part,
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
