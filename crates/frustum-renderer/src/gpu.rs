mod timing;

use self::timing::{Pass, Reporting};
use crate::{
    avatar::{self, Player},
    gait::AvatarGait,
    lighting::{Lighting, RoadLights, DAY},
    page,
    pipeline::{self, Frame, OverlayKind, Pipelines, Targets},
    scene::{
        self, chunk_offset, shadow, terrain,
        visibility::{SolidDraws, Visibility},
        Bounds, Instance, Prepared, Scene, Vertex,
    },
};
use bytemuck::{bytes_of, cast_slice, Zeroable};
use glam::{IVec2, Mat4, Vec3};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, HashMap},
    ops::Range,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc,
    },
};
use wasm_bindgen::prelude::*;
use wgpu::{self as w, util::DeviceExt};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = performance, js_name = now)]
    fn performance_now() -> f64;
}

struct Mesh {
    buffer: w::Buffer,
    vertices: u32,
    shadow: Option<Box<shadow::Ranges>>,
}

#[derive(Clone, Copy, PartialEq)]
enum WorldPass {
    Shadow,
    Solid,
    Overlay(OverlayKind),
}

#[derive(Clone, Copy, PartialEq)]
enum PagePass {
    Opaque,
    Glass,
    Wireframe,
}

/// One instanced vertex stream for a sequence of draws. WebGPU can vary
/// firstInstance while keeping the buffer bound. WebGL 2 needs zero-based
/// instances and a byte offset for each range. Neither path copies data.
struct InstanceBinding<'a> {
    first_instance: bool,
    slot: u32,
    stride: u64,
    bound: Option<(&'a w::Buffer, u64)>,
}

impl<'a> InstanceBinding<'a> {
    fn new<T>(renderer: &Renderer, slot: u32) -> Self {
        Self {
            first_instance: renderer.backend == "webgpu",
            slot,
            stride: size_of::<T>() as u64,
            bound: None,
        }
    }

    fn draw(
        &mut self,
        pass: &mut w::RenderPass,
        buffer: &'a w::Buffer,
        base: u64,
        vertices: Range<u32>,
        instances: Range<u32>,
    ) -> u64 {
        let triangles = (vertices.len() / 3) as u64 * instances.len() as u64;
        if self.first_instance {
            if self.bound != Some((buffer, base)) {
                pass.set_vertex_buffer(self.slot, buffer.slice(base..));
                self.bound = Some((buffer, base));
            }
            pass.draw(vertices, instances);
        } else {
            let start = base + u64::from(instances.start) * self.stride;
            pass.set_vertex_buffer(self.slot, buffer.slice(start..));
            pass.draw(vertices, 0..instances.len() as u32);
        }
        triangles
    }
}

struct Poses {
    mesh: Mesh,
    atlas: w::Texture,
    group: w::BindGroup,
    rows: u32,
    radius: f32,
}

impl Poses {
    fn bind(device: &w::Device, pipeline: &w::RenderPipeline, atlas: &w::Texture) -> w::BindGroup {
        device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("Pose atlas"),
            layout: &pipeline.get_bind_group_layout(1),
            entries: &[w::BindGroupEntry {
                binding: 0,
                resource: w::BindingResource::TextureView(&atlas.create_view(&Default::default())),
            }],
        })
    }
}

struct Overlay {
    kind: OverlayKind,
    enabled: bool,
    pipelines: OnceCell<pipeline::OverlayPipelines>,
    poses: OnceCell<w::BindGroup>,
}

impl Overlay {
    fn new(kind: OverlayKind) -> Self {
        Self {
            kind,
            enabled: false,
            pipelines: OnceCell::new(),
            poses: OnceCell::new(),
        }
    }
}

#[derive(Default)]
struct Triangles {
    camera: u64,
    cached: u64,
    shadow: u64,
    diagnostic: u64,
}

struct Label {
    group: w::BindGroup,
    size: [f32; 2],
}

fn vertex_buffer(device: &w::Device, label: &str, data: &[u8]) -> w::Buffer {
    device.create_buffer_init(&w::util::BufferInitDescriptor {
        label: Some(label),
        contents: data,
        usage: w::BufferUsages::VERTEX,
    })
}

// Reuse chunk, avatar and label buffers as players move.
struct Stream(w::Buffer, Option<Vec<u8>>);

impl Stream {
    fn new(device: &w::Device, size: u64) -> Self {
        Self(
            device.create_buffer(&w::BufferDescriptor {
                label: Some("Dynamic vertices"),
                size,
                usage: w::BufferUsages::VERTEX | w::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            None,
        )
    }

    // Only shared terrain and sprite streams frequently regenerate identical
    // data. Keep chunk buffers free of persistent CPU copies.
    fn cached(device: &w::Device, size: u64) -> Self {
        let mut stream = Self::new(device, size);
        stream.1 = Some(Vec::new());
        stream
    }

    fn upload(&mut self, device: &w::Device, queue: &w::Queue, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if bytes.len() as u64 > self.0.size() {
            self.0 = Self::new(device, bytes.len().next_power_of_two() as u64).0;
        }
        if let Some(previous) = &mut self.1 {
            if previous == bytes {
                return;
            }
            previous.clear();
            previous.extend_from_slice(bytes);
        }
        queue.write_buffer(&self.0, 0, bytes);
    }
}

// The colour and inspection passes share a selection. Shadow casters
// always use the coarse supports and survive camera detail changes.
struct Terrain {
    window: terrain::Window,
    buffer: Stream,
    dirty: bool,
}

impl Terrain {
    fn new(device: &w::Device) -> Self {
        Self {
            window: terrain::Window::default(),
            buffer: Stream::cached(device, 4),
            dirty: false,
        }
    }

    fn update(
        &mut self,
        device: &w::Device,
        queue: &w::Queue,
        chunks: &HashMap<IVec2, Chunk>,
        center: IVec2,
        shadow: bool,
    ) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        self.window.rebuild(
            center,
            chunks.iter().map(|(&key, chunk)| {
                let levels = if shadow {
                    &[][..]
                } else {
                    chunk.levels.as_slice()
                };
                (key, &*chunk.scene.supports, levels)
            }),
        );
        self.buffer
            .upload(device, queue, cast_slice(&self.window.instances));
    }
}

// Keep CPU culling and picking bounds local. GPU positions use the same
// wrapped coordinates as distant pages, so moving the origin costs one uniform.
struct Chunk {
    scene: Scene,
    instances: Stream,
    prepared: Option<Prepared>,
    halo: Option<Vec<Bounds>>,
    levels: [u8; 64],
    dirty: bool,
    walking: bool,
    entering: bool,
}

impl Chunk {
    fn new(device: &w::Device) -> Self {
        Self {
            scene: Scene::default(),
            instances: Stream::new(device, 4),
            prepared: None,
            halo: None,
            levels: [0; 64],
            dirty: false,
            walking: false,
            entering: false,
        }
    }

    fn columns(&self) -> &[Bounds] {
        self.prepared
            .as_ref()
            .map_or(&self.scene.columns, |p| &p.columns)
    }

    fn select(&mut self, levels: &[u8]) -> bool {
        let levels = levels.try_into().unwrap_or([0; 64]);
        if self.levels == levels {
            return false;
        }
        let changed = self.scene.supports.changed(&self.levels, &levels);
        self.levels = levels;
        if !self.dirty {
            self.scene.select(&levels);
        }
        changed
    }

    fn install(&mut self, mut scene: Scene) {
        scene.select(&self.levels);
        self.scene = scene;
        self.dirty = false;
    }

    fn upload(&mut self, device: &w::Device, queue: &w::Queue, mut scene: Scene, origin: Vec3) {
        let instances = take_instances(&mut scene, origin);
        let bytes: &[u8] = cast_slice(&instances);
        // A clean retained chunk has identical solid and glass groups.
        // Changes to neighbouring columns can only affect the water suffix.
        if !self.dirty
            && !scene.water.is_empty()
            && !self.scene.water.is_empty()
            && bytes.len() as u64 <= self.instances.0.size()
        {
            if scene.uploaded_water != self.scene.uploaded_water && !scene.uploaded_water.is_empty()
            {
                queue.write_buffer(
                    &self.instances.0,
                    scene.water[0].start,
                    &scene.uploaded_water,
                );
            }
        } else {
            self.instances.upload(device, queue, bytes);
        }
        self.install(scene);
    }
}

fn take_instances(scene: &mut Scene, origin: Vec3) -> Vec<Instance> {
    let mut instances = std::mem::take(&mut scene.instances);
    for instance in &mut instances {
        instance.offset[0] += origin.x;
        instance.offset[2] += origin.z;
    }
    if let Some(first) = scene.water.first() {
        let bytes: &[u8] = cast_slice(&instances);
        scene
            .uploaded_water
            .extend_from_slice(&bytes[first.start as usize..]);
    }
    instances
}

// One predicted walking window. Only wet chunks whose neighbourhood changes
// need a second buffer. The visible scene keeps using its original one.
struct Prediction {
    center: IVec2,
    incoming: Vec<IVec2>,
    pending: Vec<IVec2>,
    ready: HashMap<IVec2, (Scene, Stream)>,
}

// A corner samples all four plots, including a diagonal neighbour. Only the
// outermost plot on each side contributes. Use the same filter during fallback.
fn water_halo<'a>(key: IVec2, halo: &mut Vec<Bounds>, lookup: impl Fn(IVec2) -> Option<&'a Chunk>) {
    for dz in -1..=1 {
        for dx in -1..=1 {
            let delta = IVec2::new(dx, dz);
            if delta == IVec2::ZERO {
                continue;
            }
            if let Some(other) = lookup(key + delta) {
                let offset = chunk_offset(delta);
                halo.extend(
                    other
                        .columns()
                        .iter()
                        .map(|b| b.translated(offset))
                        .filter(|b| {
                            b.max.x > -8. && b.min.x < 72. && b.max.z > -8. && b.min.z < 72.
                        }),
                );
            }
        }
    }
}

// The water capture and its depth buffer are a pair. Only the water phase
// varies on a replay. Geometry uploads invalidate the key separately.
#[derive(Default)]
struct Scenery {
    frame: Option<Frame>,
    people: Vec<Player>,
    // Opaque camera geometry only. The sky and copy pass are fullscreen.
    triangles: u64,
}

impl Scenery {
    fn invalidate(&mut self) {
        self.frame = None;
    }

    fn reuse(&mut self, mut frame: Frame, people: &[Player]) -> bool {
        frame.viewport[2] = 0.;
        if self
            .frame
            .as_ref()
            .is_some_and(|last| bytes_of(last) == bytes_of(&frame))
            && cast_slice::<_, u8>(&self.people) == cast_slice::<_, u8>(people)
        {
            return true;
        }
        self.frame = Some(frame);
        self.people.clear();
        self.people.extend_from_slice(people);
        false
    }
}

#[wasm_bindgen]
pub struct Renderer {
    backend: String,
    triangles: Triangles,
    shadow_cpu_ms: f64,
    visibility: Visibility,
    camera_draws: SolidDraws,
    shadow_draws: SolidDraws,
    device: w::Device,
    queue: w::Queue,
    pending: Option<Arc<AtomicU32>>,
    reporting: Option<Reporting>,
    surface: w::Surface<'static>,
    config: w::SurfaceConfiguration,
    pipelines: Pipelines,
    overlays: [Overlay; 4],
    overlay_shader: OnceCell<w::ShaderModule>,
    targets: Targets,
    scenery: Scenery,
    frame: Frame,
    uniform: w::Buffer,
    meshes: Vec<Mesh>,
    camera_cube: Mesh,
    support_meshes: w::Buffer,
    support_ranges: [Range<u32>; 16],
    terrain: Terrain,
    terrain_casters: Terrain,
    bounds: Vec<Bounds>,
    chunks: HashMap<IVec2, Chunk>,
    // Hidden predictions and recently departed walking chunks never enter
    // a draw, pick or shoreline query until explicitly admitted.
    staged: HashMap<IVec2, Chunk>,
    prediction: Option<Prediction>,
    chunked: bool,
    landscape: Option<(w::Buffer, scene::Landscape)>,
    brick_center: IVec2,
    // Iterate pages in signed coordinate order for both glass passes,
    // regardless of the order in which the streaming jobs completed.
    pages: BTreeMap<([i32; 2], Option<usize>), (w::Buffer, page::Page)>,
    shadow_center: Option<Vec3>,
    shadow_extent: f32,
    solar_tick: u32,
    road_lights: RoadLights,
    sun_shadows: bool,
    cloud_shadows: bool,
    poses: Option<Poses>,
    people: Vec<Player>,
    bodies: Stream,
    lost: Arc<AtomicBool>,
    labels: HashMap<u32, Label>,
    nameplates: Vec<[f32; 5]>,
    names: Stream,
    visible_labels: Vec<u32>,
    particles: crate::particles::Particles,
    sprites: Stream,
}

fn error(e: impl std::fmt::Display) -> JsValue {
    JsError::new(&e.to_string()).into()
}

#[wasm_bindgen]
impl Renderer {
    pub async fn create(canvas: web_sys::HtmlCanvasElement) -> Result<Self, JsValue> {
        console_error_panic_hook::set_once();
        let instance = w::util::new_instance_with_webgpu_detection(&Default::default()).await;
        let surface = instance
            .create_surface(w::SurfaceTarget::Canvas(canvas))
            .map_err(error)?;
        // A feature must be requested when creating a WebGPU device. Some
        // browsers restrict timestamp access. Retry without it on a fresh
        // adapter if the optional feature was advertised but refused.
        let mut try_timestamps = true;
        let (adapter, device, queue, backend) = loop {
            let adapter = instance
                .request_adapter(&w::RequestAdapterOptions {
                    compatible_surface: Some(&surface),
                    ..Default::default()
                })
                .await
                .map_err(|_| error("No compatible WebGPU or WebGL 2 adapter"))?;
            let webgpu = adapter.get_info().backend == w::Backend::BrowserWebGpu;
            let timers = if webgpu && try_timestamps {
                adapter.features() & w::Features::TIMESTAMP_QUERY
            } else {
                w::Features::empty()
            };
            let requested = adapter
                .request_device(&w::DeviceDescriptor {
                    required_features: timers,
                    required_limits: w::Limits::downlevel_webgl2_defaults()
                        .using_resolution(adapter.limits()),
                    ..Default::default()
                })
                .await;
            match requested {
                Ok((device, queue)) => {
                    break (
                        adapter,
                        device,
                        queue,
                        if webgpu { "webgpu" } else { "webgl2" },
                    )
                }
                Err(_) if !timers.is_empty() => try_timestamps = false,
                Err(e) => return Err(error(e)),
            }
        };
        let mut config = surface
            .get_default_config(&adapter, 1, 1)
            .ok_or_else(|| error("No canvas format"))?;
        // Use the same explicit sRGB transfer on non-sRGB WebGPU and WebGL surfaces.
        if let Some(format) = surface
            .get_capabilities(&adapter)
            .formats
            .into_iter()
            .find(|f| !f.is_srgb())
        {
            config.format = format;
        }
        let uniform = device.create_buffer(&w::BufferDescriptor {
            label: Some("Camera and sun"),
            size: size_of::<Frame>() as u64,
            usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        device.push_error_scope(w::ErrorFilter::Validation);
        let pipelines = Pipelines::new(&device, &queue, config.format, &uniform);
        if let Some(e) = device.pop_error_scope().await {
            return Err(error(e));
        }
        let targets = Targets::new(&device, &config);
        let lost = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&lost);
        device.set_device_lost_callback(move |_, _| flag.store(true, Ordering::Relaxed));
        let (supports, support_ranges) = terrain::meshes();
        let camera_cube = page::camera_cube();
        let mut renderer = Self {
            backend: backend.into(),
            pending: (backend == "webgpu").then(|| Arc::new(AtomicU32::new(0))),
            reporting: None,
            triangles: Triangles::default(),
            shadow_cpu_ms: 0.,
            visibility: Visibility::default(),
            camera_draws: SolidDraws::default(),
            shadow_draws: SolidDraws::default(),
            surface,
            config,
            pipelines,
            overlays: [
                OverlayKind::Mesh,
                OverlayKind::Xray,
                OverlayKind::Wireframe,
                OverlayKind::Overdraw,
            ]
            .map(Overlay::new),
            overlay_shader: OnceCell::new(),
            targets,
            scenery: Scenery::default(),
            uniform,
            frame: Frame::zeroed(),
            meshes: Vec::new(),
            camera_cube: Mesh {
                buffer: vertex_buffer(&device, "Camera box face pairs", cast_slice(&camera_cube)),
                vertices: camera_cube.len() as u32,
                shadow: None,
            },
            support_meshes: vertex_buffer(&device, "Terrain supports", cast_slice(&supports)),
            support_ranges,
            terrain: Terrain::new(&device),
            terrain_casters: Terrain::new(&device),
            bounds: Vec::new(),
            chunks: HashMap::new(),
            staged: HashMap::new(),
            prediction: None,
            chunked: false,
            landscape: None,
            brick_center: IVec2::ZERO,
            pages: BTreeMap::new(),
            lost,
            shadow_center: None,
            shadow_extent: 110.,
            solar_tick: DAY / 4,
            road_lights: RoadLights::default(),
            sun_shadows: true,
            cloud_shadows: true,
            poses: None,
            people: Vec::new(),
            bodies: Stream::new(&device, 4),
            labels: HashMap::new(),
            nameplates: Vec::new(),
            names: Stream::new(&device, 4),
            visible_labels: Vec::new(),
            particles: Default::default(),
            sprites: Stream::cached(&device, 80),
            device,
            queue,
        };
        renderer.update_lighting();
        renderer.add_mesh(scene::cube());
        renderer.brick_center(0, 0);
        Ok(renderer)
    }

    #[wasm_bindgen(getter)]
    pub fn backend(&self) -> String {
        self.backend.clone()
    }

    /// Triangles submitted across all passes of the last successful render.
    #[wasm_bindgen(getter)]
    pub fn triangles(&self) -> f64 {
        let t = &self.triangles;
        (t.camera + t.shadow + t.diagnostic) as f64
    }

    /// Camera draws this frame, including sky, scenery copy and player labels.
    #[wasm_bindgen(getter = cameraTriangles)]
    pub fn camera_triangles(&self) -> f64 {
        self.triangles.camera as f64
    }

    /// Opaque scenery reused by water. Excluded from the submitted total.
    #[wasm_bindgen(getter = cachedTriangles)]
    pub fn cached_triangles(&self) -> f64 {
        self.triangles.cached as f64
    }

    /// Extra draws for inspection, including the overdraw colour pass.
    #[wasm_bindgen(getter = diagnosticTriangles)]
    pub fn diagnostic_triangles(&self) -> f64 {
        self.triangles.diagnostic as f64
    }

    /// Shadow pass contribution to the last successful render, zero on a cache hit.
    #[wasm_bindgen(getter = shadowTriangles)]
    pub fn shadow_triangles(&self) -> f64 {
        self.triangles.shadow as f64
    }

    /// CPU milliseconds encoding the sun depth pass in the latest render attempt.
    #[wasm_bindgen(getter = shadowCpuMs)]
    pub fn shadow_cpu_ms(&self) -> f64 {
        self.shadow_cpu_ms
    }

    /// True when water animation can change the last view, including the seabed.
    #[wasm_bindgen(getter = waterVisible)]
    pub fn water_visible(&self) -> bool {
        self.visibility.animated || (self.visibility.at_waterline && self.frame.liquid[0] == 0.)
    }

    /// Chunk-local sources move only when the streamed window changes.
    #[wasm_bindgen(js_name = particleSources)]
    pub fn particle_sources(&mut self, data: &[f32]) {
        self.particles.replace(data);
    }

    #[wasm_bindgen(getter = particlesVisible)]
    pub fn particles_visible(&self) -> bool {
        !self.particles.visible.is_empty()
    }

    /// WebGL has no asynchronous queue-completion notification.
    #[wasm_bindgen(getter, js_name = framesInFlight)]
    pub fn frames_in_flight(&self) -> u32 {
        self.pending
            .as_ref()
            .map_or(0, |count| count.load(Ordering::Relaxed))
    }

    /// A reporting session is scoped to one visible multiplayer connection.
    #[wasm_bindgen(js_name = setGpuReporting)]
    pub fn set_gpu_reporting(&mut self, enabled: bool) {
        self.reporting = (enabled && self.pending.is_some()).then(|| Reporting::new(&self.device));
    }

    #[wasm_bindgen(getter, js_name = gpuTimestamps)]
    pub fn gpu_timestamps(&self) -> bool {
        self.pending.is_some()
            && self
                .device
                .features()
                .contains(w::Features::TIMESTAMP_QUERY)
    }

    /// Count, total and maximum milliseconds for queue completion, GPU frame,
    /// sun, opaque capture and water composition, in that order.
    #[wasm_bindgen(js_name = takeGpuMetrics)]
    pub fn take_gpu_metrics(&self) -> Vec<f64> {
        self.reporting
            .as_ref()
            .map_or_else(|| vec![0.; 15], Reporting::take)
    }

    /// All water frequencies are integer harmonics of this 128-second cycle.
    #[wasm_bindgen(js_name = waterTime)]
    pub fn water_time(&mut self, seconds: f64) {
        self.particles.seconds = seconds;
        self.frame.viewport[2] = (seconds.rem_euclid(128.) * std::f64::consts::TAU / 128.) as f32;
    }

    /// One day lasts 9,600 ticks. Repeated frames within a tick share the map.
    #[wasm_bindgen(js_name = setSolarTick)]
    pub fn set_solar_tick(&mut self, tick: u32) {
        let tick = tick % DAY;
        if self.solar_tick != tick {
            self.solar_tick = tick;
            self.update_lighting();
        }
    }

    #[wasm_bindgen(js_name = setShadows)]
    pub fn set_shadows(&mut self, sun: bool, clouds: bool) {
        self.sun_shadows = sun;
        self.cloud_shadows = clouds;
        self.update_lighting();
    }

    /// Chunk-relative street and tunnel lamps from the current window.
    #[wasm_bindgen(js_name = setRoadLights)]
    pub fn set_road_lights(&mut self, lamps: &[f32]) {
        self.road_lights = RoadLights::default();
        for (out, &lamp) in self.road_lights.iter_mut().zip(lamps.as_chunks::<4>().0) {
            *out = lamp;
        }
        self.frame.road_lights = self.frame.lighting.road_lights(&self.road_lights);
    }

    /// Trace visible triangles using the scene's existing depth buffer.
    #[wasm_bindgen(js_name = setMeshView)]
    pub fn set_mesh_view(&mut self, enabled: bool) {
        self.set_overlay(OverlayKind::Mesh, enabled);
    }

    /// Show only fragments that lie behind the nearest opaque surface.
    #[wasm_bindgen(js_name = setXray)]
    pub fn set_xray(&mut self, enabled: bool) {
        self.set_overlay(OverlayKind::Xray, enabled);
    }

    /// Outline all camera geometry, restoring back faces on distant boxes.
    #[wasm_bindgen(js_name = setWireframe)]
    pub fn set_wireframe(&mut self, enabled: bool) {
        self.set_overlay(OverlayKind::Wireframe, enabled);
    }

    /// Count camera layers per pixel before depth rejection.
    #[wasm_bindgen(js_name = setOverdraw)]
    pub fn set_overdraw(&mut self, enabled: bool) {
        self.set_overlay(OverlayKind::Overdraw, enabled);
    }

    #[wasm_bindgen(getter)]
    pub fn samples(&self) -> u32 {
        1
    }

    #[wasm_bindgen(getter = renderWidth)]
    pub fn render_width(&self) -> u32 {
        self.config.width
    }

    #[wasm_bindgen(getter = renderHeight)]
    pub fn render_height(&self) -> u32 {
        self.config.height
    }

    #[wasm_bindgen(getter)]
    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    pub fn resize(&mut self, width: u32, height: u32, ratio: f32) {
        let max = self.device.limits().max_texture_dimension_2d;
        let pixels = |n: u32| ((n as f32 * ratio).round() as u32).clamp(1, max);
        self.config.width = pixels(width);
        self.config.height = pixels(height);
        self.frame.viewport[..2].copy_from_slice(&[width as f32, height as f32]);
        self.surface.configure(&self.device, &self.config);
        self.scenery.invalidate();
        self.targets = Targets::new(&self.device, &self.config);
    }

    pub fn mesh(&mut self, data: &[f32]) -> u32 {
        self.add_mesh(crate::bevel::vertices(data))
    }

    #[wasm_bindgen(js_name = terrainDeck)]
    pub fn terrain_deck(&mut self, data: &[f32]) -> u32 {
        self.add_mesh(crate::bevel::terrain_deck(&crate::bevel::vertices(data)))
    }

    #[wasm_bindgen(js_name = staticFigureMesh)]
    pub fn static_figure_mesh(&mut self, data: &[f32]) -> u32 {
        self.add_mesh(crate::bevel::painted_vertices(data))
    }

    /// Each triangle has three XYZ/normal pairs followed by its accent paint or -1.
    pub fn painted_mesh(&mut self, data: &[f32]) -> Result<u32, JsValue> {
        if data.is_empty() || !data.len().is_multiple_of(19) {
            return Err(error("Invalid painted mesh"));
        }
        Ok(self.add_mesh(crate::bevel::painted_vertices(data)))
    }

    /// Replace the visual background independently of local picking and shadows.
    /// An empty mesh restores the shorter fog range while generation catches up.
    pub fn landscape(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        if !bytes.len().is_multiple_of(3 * scene::LANDSCAPE_STRIDE)
            || bytes.len() as u64 > self.device.limits().max_buffer_size
        {
            return Err(error("Invalid landscape mesh"));
        }
        self.scenery.invalidate();
        self.visibility.invalidate_distant();
        self.landscape = (!bytes.is_empty()).then(|| {
            (
                vertex_buffer(&self.device, "Distant landscape", bytes),
                scene::Landscape::build(bytes),
            )
        });
        self.frame.landscape = [0.; 4];
        if self.landscape.is_some() {
            self.frame.landscape[3] = crate::HORIZON;
        }
        Ok(())
    }

    /// Keep the previous mesh aligned across a chunk boundary until its replacement arrives.
    #[wasm_bindgen(js_name = landscapeOffset)]
    pub fn landscape_offset(&mut self, x: i32, z: i32) {
        if self.frame.landscape[0] != x as f32 || self.frame.landscape[2] != z as f32 {
            self.visibility.invalidate_distant();
            self.frame.landscape[0] = x as f32;
            self.frame.landscape[2] = z as f32;
        }
    }

    /// Upload or evict one cached 4 × 4 page, independently of the local scene.
    #[wasm_bindgen(js_name = brickPage)]
    pub fn brick_page(
        &mut self,
        cx: i32,
        cz: i32,
        records: &[f32],
        designs: &[u32],
    ) -> Result<(), JsValue> {
        self.meshed_brick_page(cx, cz, records, designs, &[], None)
    }

    /// Cache remaining brick instances and pre-merged opaque faces together.
    /// Empty inputs evict both streams, including pages containing only faces.
    #[wasm_bindgen(js_name = meshedBrickPage)]
    pub fn meshed_brick_page(
        &mut self,
        cx: i32,
        cz: i32,
        records: &[f32],
        designs: &[u32],
        faces: &[u8],
        cell: Option<usize>,
    ) -> Result<(), JsValue> {
        self.scenery.invalidate();
        self.visibility.invalidate_distant();
        let chunk = IVec2::new(cx, cz);
        if records.is_empty() && faces.is_empty() {
            self.pages.retain(|(key, _), _| *key != chunk.to_array());
            return Ok(());
        }
        let bytes = size_of_val(records) as u64 + faces.len() as u64;
        if bytes > self.device.limits().max_buffer_size {
            return Err(error("Brick page too large"));
        }
        let (page, data) =
            page::Page::build(chunk, records, designs, &self.bounds, faces).map_err(error)?;
        let buffer = vertex_buffer(&self.device, "Brick page", &data);
        let key = chunk.to_array();
        if let Some(i) = cell {
            if i >= page::CELL_COUNT {
                return Err(error("Invalid brick cell"));
            }
            let (_, base) = self
                .pages
                .get_mut(&(key, None))
                .ok_or_else(|| error("Missing brick page"))?;
            base.supersede(i);
        } else {
            self.pages.retain(|(k, _), _| *k != key);
        }
        self.pages.insert((key, cell), (buffer, page));
        Ok(())
    }

    /// Rebase all pages using just the camera uniform. No GPU buffers move.
    #[wasm_bindgen(js_name = brickCenter)]
    pub fn brick_center(&mut self, cx: i32, cz: i32) {
        let center = IVec2::new(cx, cz);
        if self.brick_center != center {
            // GPU origins wrap every 256 chunks. Page visibility uses the
            // unwrapped center, even for a camera-relative local scene.
            self.scenery.invalidate();
            self.visibility.invalidate();
            if self.chunked {
                self.shadow_center = None;
            }
        }
        self.brick_center = center;
        self.frame.brick_origin = page::origin(self.brick_center).extend(page::REACH).into();
        self.frame.brick_origin[1] = f32::from(self.chunked);
    }

    /// Single, camera-relative scene for callers supplying their own geometry.
    pub fn scene(&mut self, records: &[f32], lod: u32) {
        self.chunks.clear();
        self.clear_staged();
        let mut chunk = Chunk::new(&self.device);
        chunk.upload(
            &self.device,
            &self.queue,
            Scene::build(records, &self.bounds, lod == 3),
            Vec3::ZERO,
        );
        self.chunks.insert(IVec2::ZERO, chunk);
        self.chunked = false;
        self.frame.brick_origin[1] = 0.;
        self.scene_lod(lod);
    }

    /// Prepare a predicted walking chunk without changing the visible window.
    /// Dry geometry can already be uploaded at its wrapped world coordinates.
    #[wasm_bindgen(js_name = stageChunk)]
    pub fn stage_chunk(
        &mut self,
        cx: i32,
        cz: i32,
        records: &[f32],
        selectors: &[u32],
        levels: &[u8],
    ) {
        let key = IVec2::new(cx, cz);
        if self
            .prediction
            .as_ref()
            .is_some_and(|p| (p.center - key).abs().max_element() <= 2)
        {
            self.prediction = None;
        }
        let prepared = Prepared::with_selectors(records, &self.bounds, true, selectors);
        let mut chunk = Chunk::new(&self.device);
        chunk.walking = true;
        chunk.levels = levels.try_into().unwrap_or([0; 64]);
        if prepared.has_water() {
            // The final window determines which banks and corners contribute.
            chunk.prepared = Some(prepared);
        } else {
            chunk.upload(
                &self.device,
                &self.queue,
                prepared.finish(&self.bounds, &[]),
                page::origin(key),
            );
        }
        self.staged.insert(key, chunk);
    }

    /// Once the entering strip is staged, warm at most one wet upload per
    /// call. A different target discards the old work without touching play.
    #[wasm_bindgen(js_name = prepareWindow)]
    pub fn prepare_window(&mut self, cx: i32, cz: i32) -> bool {
        let center = IVec2::new(cx, cz);
        let inside = |key: IVec2| (key - center).abs().max_element() <= 2;
        let lookup = |key| {
            if !inside(key) {
                return None;
            }
            self.chunks.get(&key).or_else(|| self.staged.get(&key))
        };
        let mut plan = match self.prediction.take() {
            Some(plan) if plan.center == center => plan,
            _ => {
                let incoming: Vec<_> = self
                    .staged
                    .keys()
                    .copied()
                    .filter(|key| inside(*key) && !self.chunks.contains_key(key))
                    .collect();
                let mut changed = incoming.clone();
                changed.extend(self.chunks.keys().copied().filter(|&key| !inside(key)));
                let pending = self
                    .chunks
                    .keys()
                    .chain(&incoming)
                    .copied()
                    .filter(|&key| {
                        lookup(key)
                            .and_then(|c| c.prepared.as_ref())
                            .is_some_and(Prepared::has_water)
                            && changed.iter().any(|&p| (p - key).abs().max_element() <= 1)
                    })
                    .collect();
                Prediction {
                    center,
                    incoming,
                    pending,
                    ready: HashMap::new(),
                }
            }
        };
        if let Some(key) = plan.pending.pop() {
            let mut halo = Vec::new();
            water_halo(key, &mut halo, lookup);
            let prepared = lookup(key).unwrap().prepared.as_ref().unwrap();
            let mut scene = prepared.finish(&self.bounds, &halo);
            let instances = take_instances(&mut scene, page::origin(key));
            let bytes = cast_slice(&instances);
            let mut buffer = Stream::new(&self.device, bytes.len() as u64);
            buffer.upload(&self.device, &self.queue, bytes);
            plan.ready.insert(key, (scene, buffer));
        }
        let done = plan.pending.is_empty();
        self.prediction = Some(plan);
        done
    }

    /// Admit a prediction or a retained chunk just before sceneWindow.
    #[wasm_bindgen(js_name = useChunk)]
    pub fn use_chunk(&mut self, cx: i32, cz: i32, levels: &[u8]) -> bool {
        let key = IVec2::new(cx, cz);
        let Some(mut chunk) = self.staged.remove(&key) else {
            return false;
        };
        self.begin_chunks();
        chunk.entering = true;
        chunk.dirty = chunk.prepared.is_some();
        chunk.select(levels);
        if self.chunks.insert(key, chunk).is_some() {
            self.prediction = None;
        }
        true
    }

    #[wasm_bindgen(js_name = clearStaged)]
    pub fn clear_staged(&mut self) {
        self.prediction = None;
        self.staged.clear();
    }

    /// Replace new or changed chunks. Wait for the complete set of banks
    /// before deriving shoreline foam and depth for this update.
    #[wasm_bindgen(js_name = sceneChunk)]
    pub fn scene_chunk(
        &mut self,
        cx: i32,
        cz: i32,
        records: &[f32],
        walking: bool,
        selectors: &[u32],
        levels: &[u8],
    ) {
        self.begin_chunks();
        let key = IVec2::new(cx, cz);
        let prepared = Prepared::with_selectors(records, &self.bounds, walking, selectors);
        if let Some(plan) = &mut self.prediction {
            let previous = self.chunks.get(&key).or_else(|| self.staged.get(&key));
            if !previous.is_some_and(|chunk| chunk.columns() == prepared.columns) {
                self.prediction = None;
            } else if (plan.center - key).abs().max_element() <= 2 {
                // A waterfall may appear or disappear at the window boundary.
                // Its own mesh changed, but the surrounding banks did not.
                plan.ready.remove(&key);
                plan.pending.retain(|&p| p != key);
                if prepared.has_water() {
                    plan.pending.push(key);
                }
            }
        }
        self.staged.remove(&key);
        let chunk = self
            .chunks
            .entry(key)
            .or_insert_with(|| Chunk::new(&self.device));
        chunk.walking = walking;
        chunk.levels = levels.try_into().unwrap_or([0; 64]);
        chunk.prepared = Some(prepared);
        chunk.dirty = true;
    }

    /// Only the camera's ranges change. The shadow casters stay fixed.
    #[wasm_bindgen(js_name = sceneDetail)]
    pub fn scene_detail(&mut self, cx: i32, cz: i32, levels: &[u8]) {
        if let Some(chunk) = self.chunks.get_mut(&IVec2::new(cx, cz)) {
            self.scenery.invalidate();
            self.visibility.invalidate();
            self.terrain.dirty |= chunk.select(levels);
        }
    }

    #[wasm_bindgen(js_name = sceneWindow)]
    pub fn scene_window(&mut self, cx: i32, cz: i32, radius: i32, lod: u32) {
        self.brick_center(cx, cz);
        let center = self.brick_center;
        // A missing admission changes the halo even if the center matches.
        let mut prediction = self.prediction.take().filter(|plan| {
            lod == 3
                && radius == 2
                && plan.center == center
                && plan
                    .incoming
                    .iter()
                    .all(|key| self.chunks.contains_key(key))
        });
        let retain = |key: IVec2| lod == 3 && (key - center).abs().max_element() <= 3;
        self.staged.retain(|&key, _| retain(key));
        let mut changed = Vec::new();
        for (key, chunk) in self.chunks.extract_if(|&key, chunk| {
            let leaving = (key - center).abs().max_element() > radius;
            // A retained dry bank can have identical columns but was absent
            // from the previous halo. Its wet neighbours must sample it again.
            if leaving
                || std::mem::take(&mut chunk.entering)
                || (chunk.dirty && chunk.columns() != chunk.scene.columns)
            {
                changed.push(key);
            }
            leaving
        }) {
            if chunk.walking && retain(key) {
                self.staged.entry(key).or_insert(chunk);
            }
        }
        let mut uploads = Vec::new();
        for (&key, chunk) in &self.chunks {
            if let Some(prepared) = &chunk.prepared {
                if chunk.dirty || changed.iter().any(|&p| (p - key).abs().max_element() <= 1) {
                    uploads.push((key, prepared.has_water()));
                }
            }
        }
        let mut halo = Vec::new();
        for (key, water) in uploads {
            if let Some((scene, buffer)) = prediction.as_mut().and_then(|p| p.ready.remove(&key)) {
                let chunk = self.chunks.get_mut(&key).unwrap();
                chunk.instances = buffer;
                chunk.halo = None;
                chunk.install(scene);
                continue;
            }
            halo.clear();
            if water {
                water_halo(key, &mut halo, |p| self.chunks.get(&p));
            }
            let chunk = self.chunks.get_mut(&key).unwrap();
            if !chunk.dirty && chunk.halo.as_deref() == Some(halo.as_slice()) {
                continue;
            }
            if water {
                chunk.halo.get_or_insert_with(Vec::new).clone_from(&halo);
            } else {
                chunk.halo = None;
            }
            let scene = chunk.prepared.as_ref().unwrap().finish(&self.bounds, &halo);
            chunk.upload(&self.device, &self.queue, scene, page::origin(key));
            // Only water needs to be re-emitted when a neighbour changes.
            if !water {
                chunk.prepared = None;
            }
        }
        self.scene_lod(lod);
    }

    /// A sparse volume can contain dry space below the global sea or
    /// a pool with its own surface. The ocean shader stays on its fast path.
    #[wasm_bindgen(js_name = waterVolume)]
    pub fn water_volume(&mut self, mode: u8, top: f32, bottom: f32) {
        self.frame.liquid = [f32::from(mode), top, bottom, 0.];
    }

    pub fn explore(&mut self, focus: &[f32], yaw: f32, pitch: f32, width: f32, height: f32) {
        let bounds = self.local_chunks().flat_map(|(chunk, offset)| {
            let scene = &chunk.scene;
            scene
                .batches
                .iter()
                .chain(&scene.water)
                .chain(&scene.glass)
                .map(move |batch| batch.bounds.translated(offset))
        });
        let (view, eye) =
            scene::explorer_for_bounds(Vec3::from_slice(focus), yaw, pitch, width, height, bounds);
        self.particles.focus = Vec3::from_slice(focus);
        self.camera(view, eye, None);
    }

    pub fn walk(
        &mut self,
        eye: &[f32],
        target: &[f32],
        fov: f32,
        aspect: f32,
        shift: f32,
        foot: &[f32],
    ) {
        let eye = Vec3::from_slice(eye);
        let view = scene::perspective(eye, Vec3::from_slice(target), fov, aspect, shift);
        self.particles.focus = eye;
        self.camera(view, eye, Some(Vec3::from_slice(foot)));
    }

    pub fn pick(&self, x: f32, y: f32) -> Vec<i32> {
        let matrix = Mat4::from_cols_array_2d(&self.frame.view_proj);
        let chunks = self
            .local_chunks()
            .map(|(chunk, offset)| (&chunk.scene, offset));
        scene::pick_chunks(chunks, matrix, x, y)
            .map(Vec::from)
            .unwrap_or_default()
    }

    pub fn pose(&mut self, frame: u32, data: &[f32], rigged: bool) -> Result<(), JsValue> {
        self.scenery.invalidate();
        let stride = if rigged { 10 } else { 9 };
        if data.is_empty()
            || !data.len().is_multiple_of(3 * stride)
            || frame > avatar::POSES as u32
            || (rigged && frame != 0)
        {
            return Err(error("Invalid avatar pose"));
        }
        let count = data.len() / stride;
        if frame == 0 {
            let mesh = Mesh {
                buffer: vertex_buffer(
                    &self.device,
                    "Neutral avatar",
                    cast_slice(&avatar::neutral(data, stride)),
                ),
                vertices: count as u32,
                shadow: None,
            };
            let rows = (2 * count).div_ceil(avatar::WIDTH) as u32;
            let atlas = pipeline::texture(
                &self.device,
                "Shared avatar poses",
                w::TextureFormat::Rgba32Float,
                avatar::WIDTH as u32,
                rows * avatar::POSES as u32,
                w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
            );
            let group = Poses::bind(&self.device, &self.pipelines.people.pipeline, &atlas);
            for overlay in &mut self.overlays {
                overlay.poses.take();
            }
            self.poses = Some(Poses {
                mesh,
                atlas,
                group,
                rows,
                radius: avatar::pose_radius(data, stride),
            });
        } else {
            let poses = self
                .poses
                .as_mut()
                .ok_or_else(|| error("Missing neutral pose"))?;
            if poses.mesh.vertices as usize != count {
                return Err(error("Mismatched avatar poses"));
            }
            poses.radius = poses.radius.max(avatar::pose_radius(data, stride));
            let mut dest = poses.atlas.as_image_copy();
            dest.origin.y = (frame - 1) * poses.rows;
            self.queue.write_texture(
                dest,
                cast_slice(&avatar::texels(data)),
                w::TexelCopyBufferLayout {
                    bytes_per_row: Some(avatar::WIDTH as u32 * 16),
                    ..Default::default()
                },
                w::Extent3d {
                    height: poses.rows,
                    ..poses.atlas.size()
                },
            );
        }
        Ok(())
    }

    /// Draw directly from the persistent pose weights in Wasm memory.
    #[allow(clippy::too_many_arguments)]
    pub fn animated_avatar(
        &mut self,
        id: u32,
        x: f32,
        y: f32,
        z: f32,
        yaw: f32,
        gait: &AvatarGait,
        remote: bool,
    ) {
        self.push_avatar(
            id,
            [x, y, z, yaw],
            &gait.weights,
            remote,
            gait.hip_turn as f32,
            gait.lean,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn avatar(
        &mut self,
        id: u32,
        x: f32,
        y: f32,
        z: f32,
        yaw: f32,
        weights: &[f32],
        remote: bool,
        hip_turn: f32,
    ) {
        self.push_avatar(id, [x, y, z, yaw], weights, remote, hip_turn, 0.);
    }

    pub fn label(&mut self, id: u32, width: u32, height: u32, pixels: &[u8]) {
        // The small 2D text canvas is rasterized at 3x CSS resolution.
        let texture = pipeline::texture(
            &self.device,
            "Player label",
            w::TextureFormat::Rgba8UnormSrgb,
            width * 3,
            height * 3,
            w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
        );
        self.queue.write_texture(
            texture.as_image_copy(),
            pixels,
            w::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 12),
                rows_per_image: None,
            },
            texture.size(),
        );
        let view = texture.create_view(&Default::default());
        let sampler = self.device.create_sampler(&w::SamplerDescriptor {
            min_filter: w::FilterMode::Linear,
            mag_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        let group = pipeline::bindings(
            &self.device,
            &self.pipelines.label,
            &[
                (0, self.uniform.as_entire_binding()),
                (3, w::BindingResource::TextureView(&view)),
                (4, w::BindingResource::Sampler(&sampler)),
            ],
        );
        self.labels.insert(
            id,
            Label {
                group,
                size: [width as f32, height as f32],
            },
        );
    }

    #[wasm_bindgen(js_name = removeLabel)]
    pub fn remove_label(&mut self, id: u32) {
        self.labels.remove(&id);
    }

    pub fn render(&mut self, report: Option<bool>) -> Result<bool, JsValue> {
        self.shadow_cpu_ms = 0.;
        let result = self.draw(report.unwrap_or(true));
        self.people.clear();
        self.visible_labels.clear();
        self.nameplates.clear();
        result
    }
}

impl Renderer {
    fn set_overlay(&mut self, kind: OverlayKind, enabled: bool) {
        // The visible mesh and X-ray can be combined. Each other mode
        // needs the entire image to keep its colours meaningful.
        let exclusive = |kind| matches!(kind, OverlayKind::Wireframe | OverlayKind::Overdraw);
        for overlay in &mut self.overlays {
            if overlay.kind == kind {
                overlay.enabled = enabled;
            } else if enabled && (exclusive(kind) || exclusive(overlay.kind)) {
                overlay.enabled = false;
            }
            if overlay.kind == OverlayKind::Overdraw && !overlay.enabled {
                self.targets.overdraw.take();
            }
        }
    }

    fn push_avatar(
        &mut self,
        id: u32,
        transform: [f32; 4],
        weights: &[f32],
        remote: bool,
        hip_turn: f32,
        lean: f32,
    ) {
        let Some(poses) = &self.poses else { return };
        self.people.push(Player::new(
            id, transform, weights, poses.rows, hip_turn, lean,
        ));
        if remote {
            if let Some(label) = self.labels.get(&id) {
                let [x, y, z, _] = transform;
                let [w, h] = label.size;
                self.nameplates.push([x, y + 6.05, z, w, h]);
                self.visible_labels.push(id);
            }
        }
    }

    fn begin_chunks(&mut self) {
        self.scenery.invalidate();
        self.visibility.invalidate();
        if !self.chunked {
            self.chunks.clear();
            self.chunked = true;
        }
    }

    fn local_chunks(&self) -> impl Iterator<Item = (&Chunk, Vec3)> {
        self.chunks.iter().map(|(&key, chunk)| {
            let offset = if self.chunked {
                chunk_offset(key - self.brick_center)
            } else {
                Vec3::ZERO
            };
            (chunk, offset)
        })
    }

    fn scene_lod(&mut self, lod: u32) {
        self.terrain.dirty = true;
        self.terrain_casters.dirty = true;
        self.scenery.invalidate();
        self.visibility.invalidate();
        self.shadow_extent = match lod {
            0 => 320.,
            1 => 220.,
            _ => 110.,
        };
        // Even a same-window edit can change a caster without changing a column.
        self.shadow_center = None;
    }

    fn update_lighting(&mut self) {
        let light = Lighting::new(self.solar_tick, self.sun_shadows, self.cloud_shadows);
        if self.frame.lighting.sun != light.sun {
            self.shadow_center = None;
        }
        self.frame.lighting = light;
        self.frame.road_lights = light.road_lights(&self.road_lights);
    }

    fn shadow_refresh(&self) -> Option<Vec3> {
        if !self.sun_shadows || self.frame.lighting.cycle[3] <= 0. {
            return None;
        }
        if !self.chunked || self.frame.eye[3] == 0. {
            let center = Vec3::new(32., 0., 32.);
            return (self.shadow_center != Some(center)).then_some(center);
        }
        // A fixed sun can outlast a long walk. At sea level this leaves
        // 110 * 0.92 - 32 = 69 studs around the eye before shadows fade.
        let eye = Vec3::new(self.frame.eye[0], 0., self.frame.eye[2]);
        if self
            .shadow_center
            .is_some_and(|c| c.distance_squared(eye) <= 32. * 32.)
        {
            return None;
        }
        // Snap to the same world grid on both sides of a signed chunk rebase.
        Some((eye / 8. + Vec3::splat(0.5)).floor() * 8.)
    }

    fn add_mesh(&mut self, mut vertices: Vec<Vertex>) -> u32 {
        let index = self.meshes.len() as u32;
        self.bounds.push(Bounds::from_vertices(&vertices));
        let count = vertices.len() as u32;
        let shadow = if index == 0 {
            None
        } else {
            shadow::Ranges::pack(&mut vertices)
        };
        self.meshes.push(Mesh {
            buffer: vertex_buffer(&self.device, "Design", cast_slice(&vertices)),
            vertices: count,
            shadow,
        });
        index
    }

    fn camera(&mut self, view: Mat4, eye: Vec3, foot: Option<Vec3>) {
        self.frame.view_proj = view.to_cols_array_2d();
        self.frame.inverse = view.inverse().to_cols_array_2d();
        self.frame.eye = eye.extend(f32::from(foot.is_some())).into();
        self.frame.foot = foot
            .unwrap_or(-100. * Vec3::Y)
            .extend(f32::from(!self.config.format.is_srgb()))
            .into();
    }

    fn world_pass(
        &self,
        pass: &mut w::RenderPass,
        shader: &pipeline::Pass,
        kind: WorldPass,
    ) -> u64 {
        let (draws, terrain, faces) = if kind == WorldPass::Shadow {
            (
                &self.shadow_draws,
                &self.terrain_casters,
                terrain::BoxFaces::for_light(self.frame.lighting.sun),
            )
        } else {
            (
                &self.camera_draws,
                &self.terrain,
                terrain::BoxFaces::default(),
            )
        };
        pass.set_pipeline(&shader.pipeline);
        pass.set_bind_group(0, &shader.group, &[]);
        let mut triangles = 0;
        let mut instances = InstanceBinding::new::<Instance>(self, 1);
        if !draws.terrain.is_empty() {
            pass.set_vertex_buffer(0, self.support_meshes.slice(..));
        }
        for (mask, range) in &draws.terrain {
            triangles += instances.draw(
                pass,
                &terrain.buffer.0,
                0,
                faces.vertices(&self.support_ranges, *mask),
                range.clone(),
            );
        }
        // The camera cube selects one winding for each axis in perspective.
        // Wireframe deliberately shows both sides. A mirrored chunk can
        // change the buffer for mesh zero, so track the actual binding.
        let shadow = kind == WorldPass::Shadow;
        let camera_boxes = self.frame.eye[3] > 0.
            && !matches!(
                kind,
                WorldPass::Shadow | WorldPass::Overlay(OverlayKind::Wireframe)
            );
        let mut last = (!draws.terrain.is_empty()).then_some(&self.support_meshes);
        let box_range = faces.vertices(&self.support_ranges, 0);
        let mut special = false;
        for (key, span) in &draws.chunks {
            let chunk = &self.chunks[key];
            if kind == WorldPass::Solid && special != chunk.scene.special_opaque {
                special = chunk.scene.special_opaque;
                let active = if special {
                    &self.pipelines.solid
                } else {
                    shader
                };
                pass.set_pipeline(&active.pipeline);
                pass.set_bind_group(0, &active.group, &[]);
            }
            for (id, range) in &draws.batches[span.clone()] {
                let (buffer, vertices) = if shadow && *id == 0 {
                    let range = if chunk.scene.mirrored_boxes {
                        self.support_ranges[0].clone()
                    } else {
                        box_range.clone()
                    };
                    (&self.support_meshes, range)
                } else if camera_boxes && *id == 0 && !chunk.scene.mirrored_boxes {
                    (&self.camera_cube.buffer, 0..self.camera_cube.vertices)
                } else {
                    let mesh = &self.meshes[*id];
                    let vertices = match &mesh.shadow {
                        Some(ranges) if shadow && !chunk.scene.scaled_designs => {
                            ranges.vertices(self.solar_tick, mesh.vertices)
                        }
                        _ => 0..mesh.vertices,
                    };
                    if vertices.is_empty() {
                        continue;
                    }
                    (&mesh.buffer, vertices)
                };
                if last != Some(buffer) {
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    last = Some(buffer);
                }
                triangles += instances.draw(pass, &chunk.instances.0, 0, vertices, range.clone());
            }
        }
        triangles
    }

    fn water_pass(&self, pass: &mut w::RenderPass, shader: &pipeline::Pass) -> u64 {
        pass.set_pipeline(&shader.pipeline);
        pass.set_bind_group(0, &shader.group, &[]);
        // Every water instance draws the first two-sided quad of mesh zero.
        pass.set_vertex_buffer(0, self.meshes[0].buffer.slice(..));
        let mut triangles = 0;
        let mut instances = InstanceBinding::new::<Instance>(self, 1);
        for draw in &self.visibility.water {
            let buffer = &self.chunks[&draw.chunk].instances.0;
            let first = (draw.start / size_of::<Instance>() as u64) as u32;
            triangles += instances.draw(pass, buffer, 0, 0..6, first..first + draw.count);
        }
        triangles
    }

    fn glass_pass(&self, pass: &mut w::RenderPass, shader: &pipeline::Pass) -> u64 {
        if self.visibility.glass.is_empty() {
            return 0;
        }
        pass.set_pipeline(&shader.pipeline);
        pass.set_bind_group(0, &shader.group, &[]);
        let mut triangles = 0;
        let mut last = None;
        let mut instances = InstanceBinding::new::<Instance>(self, 1);
        for draw in &self.visibility.glass {
            let mesh = &self.meshes[draw.mesh];
            if last != Some(draw.mesh) {
                pass.set_vertex_buffer(0, mesh.buffer.slice(..));
                last = Some(draw.mesh);
            }
            let buffer = &self.chunks[&draw.chunk].instances.0;
            let first = (draw.start / size_of::<Instance>() as u64) as u32;
            triangles +=
                instances.draw(pass, buffer, 0, 0..mesh.vertices, first..first + draw.count);
        }
        triangles
    }

    fn page_instances(
        &self,
        pass: &mut w::RenderPass,
        kind: PagePass,
        shader: &pipeline::Pass,
    ) -> u64 {
        pass.set_pipeline(&shader.pipeline);
        pass.set_bind_group(0, &shader.group, &[]);
        let mut triangles = 0;
        let mut last = None;
        let mut instances = InstanceBinding::new::<Instance>(self, 1);
        for (buffer, page) in self.pages.values() {
            for (id, range) in page.bricks(kind == PagePass::Glass) {
                // Full wireframe deliberately shows both sides. Transparent
                // boxes use the ordinary glass shader and keep their mesh.
                let mesh = if id == 0 && kind == PagePass::Opaque {
                    &self.camera_cube
                } else {
                    &self.meshes[id]
                };
                if last != Some(id) {
                    pass.set_vertex_buffer(0, mesh.buffer.slice(..));
                    last = Some(id);
                }
                triangles += instances.draw(pass, buffer, 0, 0..mesh.vertices, range);
            }
        }
        triangles
    }

    fn landscape_pass(&self, pass: &mut w::RenderPass, shader: &pipeline::Pass) -> u64 {
        let Some((buffer, _)) = &self.landscape else {
            return 0;
        };
        let mut triangles = 0;
        pass.set_pipeline(&shader.pipeline);
        pass.set_bind_group(0, &shader.group, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        for range in &self.visibility.landscape {
            triangles += (range.len() / 3) as u64;
            pass.draw(range.clone(), 0..1);
        }
        triangles
    }

    fn page_faces(&self, pass: &mut w::RenderPass, shader: &pipeline::Pass) -> u64 {
        let mut triangles = 0;
        pass.set_pipeline(&shader.pipeline);
        pass.set_bind_group(0, &shader.group, &[]);
        let mut faces = InstanceBinding::new::<[u8; page::FACE_STRIDE]>(self, 0);
        for (buffer, page) in self.pages.values() {
            for range in page.faces() {
                triangles += faces.draw(pass, buffer, page.face_offset, 0..6, range);
            }
        }
        triangles
    }

    fn people_pass(
        &self,
        pass: &mut w::RenderPass,
        shader: &pipeline::Pass,
        overlay: Option<&Overlay>,
    ) -> u64 {
        let Some(poses) = self.poses.as_ref().filter(|_| !self.people.is_empty()) else {
            return 0;
        };
        // Auto layouts give each pipeline its own pose binding.
        let group = match overlay {
            Some(view) => view
                .poses
                .get_or_init(|| Poses::bind(&self.device, &shader.pipeline, &poses.atlas)),
            None => &poses.group,
        };
        pass.set_pipeline(&shader.pipeline);
        pass.set_bind_group(0, &shader.group, &[]);
        pass.set_bind_group(1, group, &[]);
        pass.set_vertex_buffer(0, poses.mesh.buffer.slice(..));
        pass.set_vertex_buffer(1, self.bodies.0.slice(..));
        pass.draw(0..poses.mesh.vertices, 0..self.people.len() as u32);
        u64::from(poses.mesh.vertices / 3) * self.people.len() as u64
    }

    // Replay the same camera geometry over the finished image, before labels.
    // Keep shadow draws, fullscreen effects and staged chunks out of the mesh.
    fn overlay_pass(
        &self,
        pass: &mut w::RenderPass,
        overlay: &Overlay,
        pipes: &pipeline::OverlayPipelines,
    ) -> u64 {
        let mut count = self.world_pass(pass, &pipes.solid, WorldPass::Overlay(overlay.kind));
        count += self.people_pass(pass, &pipes.people, Some(overlay));
        if self.frame.eye[3] > 0. {
            let kind = if overlay.kind == OverlayKind::Wireframe {
                PagePass::Wireframe
            } else {
                PagePass::Opaque
            };
            count += self.page_instances(pass, kind, &pipes.pages);
            count += self.page_faces(pass, &pipes.faces);
            count += self.landscape_pass(pass, &pipes.landscape);
        }
        if !self.visibility.water.is_empty() {
            count += self.water_pass(pass, &pipes.water);
        }
        if self.visibility.distant_glass {
            count += self.page_instances(pass, PagePass::Glass, &pipes.glass);
        }
        // Replay the same cached pane ranges as the blended pass.
        count + self.glass_pass(pass, &pipes.glass)
    }

    fn draw(&mut self, report: bool) -> Result<bool, JsValue> {
        let output = match self.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(w::SurfaceError::Outdated | w::SurfaceError::Lost) => {
                self.surface.configure(&self.device, &self.config);
                return Ok(false);
            }
            Err(w::SurfaceError::Timeout) => return Ok(false),
            Err(e) => return Err(error(e)),
        };
        let view = output.texture.create_view(&Default::default());
        let center = if self.chunked {
            self.brick_center
        } else {
            IVec2::ZERO
        };
        let clip = Mat4::from_cols_array_2d(&self.frame.view_proj);
        self.particles.prepare(
            clip,
            self.frame.lighting.cycle[0],
            self.overlays.iter().any(|o| o.enabled),
        );
        self.sprites.upload(
            &self.device,
            &self.queue,
            cast_slice(&self.particles.visible),
        );
        // Use the final camera for both body submission and the water cache key.
        // Labels are separate screen-space quads and can still be on screen.
        if let Some(poses) = self.poses.as_ref().filter(|_| !self.people.is_empty()) {
            let planes = scene::planes(clip);
            self.people.retain(|p| p.visible(poses.radius, &planes));
        }
        self.terrain
            .update(&self.device, &self.queue, &self.chunks, center, false);
        if self.visibility.update(
            clip,
            self.frame.eye,
            self.chunks.iter().map(|(&key, chunk)| {
                (
                    key,
                    chunk_offset(key - center),
                    &chunk.scene,
                    chunk.levels.as_slice(),
                )
            }),
        ) {
            self.camera_draws.update(
                clip,
                center,
                self.chunks.iter().map(|(&key, c)| (key, &c.scene)),
                &self.terrain.window,
                Some(&self.visibility.walls),
            );
        }
        let [x, _, z, _] = self.frame.landscape;
        self.visibility.update_distant(
            self.pages
                .iter_mut()
                .map(|(&(key, _), (_, page))| (IVec2::from_array(key) - self.brick_center, page)),
            self.landscape
                .as_ref()
                .map(|(_, land)| (land, IVec2::new(x as i32, z as i32))),
        );
        let sheets = !self.visibility.water.is_empty();
        let animated = self.water_visible();
        let capturing = animated
            && self.frame.eye[3] > 0.
            && pipeline::WaterTargets::supports_capture(self.config.format);
        if (sheets || capturing)
            && self
                .targets
                .water
                .as_ref()
                .is_none_or(|w| capturing && !w.enabled)
        {
            self.targets.water = Some(pipeline::WaterTargets::new(
                &self.device,
                &self.config,
                &self.pipelines,
                &self.uniform,
                capturing,
            ));
        }
        let capture = self.targets.water.as_ref().filter(|_| capturing);
        self.frame.viewport[3] = if capturing {
            2.
        } else if sheets && !animated {
            3. // Distant water keeps the captured bed tint without moving light.
        } else {
            f32::from(animated)
        };
        let refresh_shadow = self.shadow_refresh();
        if let Some(shadow_center) = refresh_shadow {
            self.terrain_casters
                .update(&self.device, &self.queue, &self.chunks, center, true);
            self.frame.light = self
                .frame
                .lighting
                .projection(shadow_center, self.shadow_extent);
        }
        self.queue
            .write_buffer(&self.uniform, 0, bytes_of(&self.frame));
        if !capturing || refresh_shadow.is_some() {
            self.scenery.invalidate();
        }
        let reuse = capturing && self.scenery.reuse(self.frame, &self.people);
        if !reuse {
            self.bodies
                .upload(&self.device, &self.queue, cast_slice(&self.people));
        }
        self.names
            .upload(&self.device, &self.queue, cast_slice(&self.nameplates));
        let reporting = self.reporting.as_ref().filter(|_| report);
        let mut sample = reporting.map(Reporting::sample).unwrap_or_default();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let pipelines = &self.pipelines;
        let mut triangles = Triangles::default();
        let mut shadow_cpu_ms = 0.;
        if let Some(shadow_center) = refresh_shadow {
            let start = performance_now();
            self.shadow_draws.update(
                Mat4::from_cols_array_2d(&self.frame.light),
                center,
                self.chunks.iter().map(|(&key, c)| (key, &c.scene)),
                &self.terrain_casters.window,
                None,
            );
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("Sun"),
                timestamp_writes: sample.pass(Pass::Shadow),
                depth_stencil_attachment: Some(depth(&pipelines.shadow_map, w::StoreOp::Store)),
                ..Default::default()
            });
            triangles.shadow = self.world_pass(&mut pass, &pipelines.shadow, WorldPass::Shadow);
            drop(pass); // Finish encoding before reading the clock.
            shadow_cpu_ms = performance_now() - start;
            self.shadow_center = Some(shadow_center);
        }
        {
            let overdraw = self
                .overlays
                .iter()
                .any(|o| o.enabled && o.kind == OverlayKind::Overdraw);
            // On a hit, keep the page visibility lists, opaque colour and
            // depth from the same draw. Blended geometry always draws live.
            // Some WebKit versions clear read-only depth attachments (bug 315092).
            // Explicitly load the opaque depth and keep it for wave-only frames.
            // The composition pipelines still disable depth writes.
            const COMPOSE_DEPTH: w::Operations<f32> = w::Operations {
                load: w::LoadOp::Load,
                store: w::StoreOp::Store,
            };
            let mut pass = if reuse {
                triangles.cached = self.scenery.triangles;
                color_pass(
                    &mut encoder,
                    &self.targets,
                    &view,
                    BACKGROUND,
                    COMPOSE_DEPTH,
                    sample.pass(Pass::Composition),
                )
            } else {
                let mut pass = color_pass(
                    &mut encoder,
                    &self.targets,
                    capture.map_or(&view, |w| &w.image),
                    BACKGROUND,
                    w::Operations {
                        load: w::LoadOp::Clear(1.),
                        store: if capturing || overdraw {
                            w::StoreOp::Store
                        } else {
                            w::StoreOp::Discard
                        },
                    },
                    sample.pass(if capturing { Pass::Opaque } else { Pass::Other }),
                );
                triangles.camera +=
                    self.world_pass(&mut pass, &pipelines.plastic, WorldPass::Solid);
                triangles.camera += self.people_pass(&mut pass, &pipelines.people, None);
                if self.frame.eye[3] > 0. {
                    triangles.camera +=
                        self.page_instances(&mut pass, PagePass::Opaque, &pipelines.pages);
                    triangles.camera += self.page_faces(&mut pass, &pipelines.faces);
                    triangles.camera += self.landscape_pass(&mut pass, &pipelines.landscape);
                    self.scenery.triangles = triangles.camera;
                    pass.set_pipeline(&self.pipelines.sky.pipeline);
                    pass.set_bind_group(0, &self.pipelines.sky.group, &[]);
                    pass.draw(0..3, 0..1);
                    triangles.camera += 1;
                }
                if capturing {
                    drop(pass);
                    // The composition pass only reads depth. Keep it intact
                    // for the next frame, even when no water sheet is visible
                    // while looking down at the seabed.
                    color_pass(
                        &mut encoder,
                        &self.targets,
                        &view,
                        BACKGROUND,
                        COMPOSE_DEPTH,
                        sample.pass(Pass::Composition),
                    )
                } else {
                    pass
                }
            };
            if let Some(water) = &self.targets.water {
                if capturing {
                    pass.set_pipeline(&water.copy.pipeline);
                    pass.set_bind_group(0, &water.copy.group, &[]);
                    pass.draw(0..3, 0..1);
                    triangles.camera += 1;
                }
                if sheets {
                    let shader = if self.visibility.underside_only {
                        &water.underside
                    } else {
                        &water.surface
                    };
                    triangles.camera += self.water_pass(&mut pass, shader);
                }
            }
            if !self.particles.visible.is_empty() {
                let pipe = &self.pipelines.particles;
                pass.set_pipeline(&pipe.pipeline);
                pass.set_bind_group(0, &pipe.group, &[]);
                pass.set_vertex_buffer(0, self.sprites.0.slice(..));
                pass.draw(0..6, 0..self.particles.visible.len() as u32);
                triangles.camera += 2 * self.particles.visible.len() as u64;
            }
            // Blend distant pieces first, then the detailed chunk window.
            if self.visibility.distant_glass {
                triangles.camera +=
                    self.page_instances(&mut pass, PagePass::Glass, &self.pipelines.glass);
            }
            triangles.camera += self.glass_pass(&mut pass, &self.pipelines.glass);
            for overlay in self.overlays.iter().filter(|o| o.enabled) {
                let pipes = overlay.pipelines.get_or_init(|| {
                    pipeline::OverlayPipelines::new(
                        &self.device,
                        self.config.format,
                        &self.uniform,
                        overlay.kind,
                        &self.overlay_shader,
                    )
                });
                if let Some(resolve) = &pipes.resolve {
                    // Sum face coverage in a linear one-channel target. The
                    // colour pass replaces only the display, never the cache.
                    drop(pass);
                    let target = self.targets.overdraw.get_or_init(|| {
                        pipeline::OverdrawTarget::new(
                            &self.device,
                            &self.config,
                            &self.uniform,
                            resolve,
                        )
                    });
                    let mut layers = color_pass(
                        &mut encoder,
                        &self.targets,
                        &target.image,
                        w::Color::BLACK,
                        COMPOSE_DEPTH,
                        sample.pass(Pass::Other),
                    );
                    triangles.diagnostic += self.overlay_pass(&mut layers, overlay, pipes);
                    drop(layers);
                    pass = color_pass(
                        &mut encoder,
                        &self.targets,
                        &view,
                        BACKGROUND,
                        COMPOSE_DEPTH,
                        sample.pass(Pass::Other),
                    );
                    pass.set_pipeline(resolve);
                    pass.set_bind_group(0, &target.group, &[]);
                    pass.draw(0..3, 0..1);
                    triangles.diagnostic += 1;
                } else {
                    triangles.diagnostic += self.overlay_pass(&mut pass, overlay, pipes);
                }
            }
            if !self.visible_labels.is_empty() {
                pass.set_pipeline(&self.pipelines.label);
                let mut labels = InstanceBinding::new::<[f32; 5]>(self, 0);
                for (i, id) in self.visible_labels.iter().enumerate() {
                    if !avatar::label_visible(self.nameplates[i], clip, self.frame.viewport) {
                        continue;
                    }
                    pass.set_bind_group(0, &self.labels[id].group, &[]);
                    let first = i as u32;
                    triangles.camera +=
                        labels.draw(&mut pass, &self.names.0, 0, 0..6, first..first + 1);
                }
            }
        }
        sample.resolve(&mut encoder);
        let command = encoder.finish();
        let completion = reporting.map(Reporting::submitted);
        self.queue.submit([command]);
        output.present();
        if let Some(pending) = &self.pending {
            // Bound outstanding callbacks even if the browser stops resolving
            // them and the client falls back to unpaced submissions.
            if pending.load(Ordering::Relaxed) < 3 {
                let count = Arc::clone(pending);
                count.fetch_add(1, Ordering::Relaxed);
                self.queue.on_submitted_work_done(move || {
                    count.fetch_sub(1, Ordering::Relaxed);
                    if let Some(record) = completion {
                        record();
                    }
                });
            }
        }
        sample.read();
        self.triangles = triangles;
        self.shadow_cpu_ms = shadow_cpu_ms;
        Ok(true)
    }
}

fn depth(view: &w::TextureView, store: w::StoreOp) -> w::RenderPassDepthStencilAttachment<'_> {
    w::RenderPassDepthStencilAttachment {
        view,
        depth_ops: Some(w::Operations {
            load: w::LoadOp::Clear(1.),
            store,
        }),
        stencil_ops: None,
    }
}

const BACKGROUND: w::Color = w::Color {
    r: 0.61,
    g: 0.77,
    b: 0.8,
    a: 1.,
};

fn color_pass<'a>(
    encoder: &'a mut w::CommandEncoder,
    targets: &Targets,
    output: &w::TextureView,
    clear: w::Color,
    depth_ops: w::Operations<f32>,
    timestamp_writes: Option<w::RenderPassTimestampWrites<'_>>,
) -> w::RenderPass<'a> {
    encoder.begin_render_pass(&w::RenderPassDescriptor {
        label: Some("World"),
        timestamp_writes,
        color_attachments: &[Some(w::RenderPassColorAttachment {
            view: output,
            depth_slice: None,
            resolve_target: None,
            ops: w::Operations {
                load: w::LoadOp::Clear(clear),
                store: w::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
            view: &targets.depth,
            depth_ops: Some(depth_ops),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}
