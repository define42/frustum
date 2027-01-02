//! Shared shader and attachment setup for the world and shadow passes.
#[cfg(target_arch = "wasm32")]
use super::{
    avatar,
    scene::{Instance, Vertex, LANDSCAPE_STRIDE},
};
use crate::clouds;
#[cfg(target_arch = "wasm32")]
use std::cell::OnceCell;
use wgpu as w;

// Keep browser and headless uniforms in sync with Frame in world.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Frame {
    pub(super) view_proj: [[f32; 4]; 4],
    pub(super) light: [[f32; 4]; 4],
    pub(super) inverse: [[f32; 4]; 4],
    pub(super) eye: [f32; 4],
    pub(super) foot: [f32; 4],
    pub(super) viewport: [f32; 4],
    pub(super) landscape: [f32; 4],
    pub(super) brick_origin: [f32; 4],
    pub(super) lighting: crate::lighting::Lighting,
    pub(super) liquid: [f32; 4],
    pub(super) road_lights: crate::lighting::RoadLights,
}

pub const DEPTH: w::TextureFormat = w::TextureFormat::Depth24Plus;
pub const SHADOW_SIZE: u32 = if cfg!(target_arch = "wasm32") {
    2048
} else {
    1024
};

pub fn texture(
    device: &w::Device,
    label: &str,
    format: w::TextureFormat,
    width: u32,
    height: u32,
    usage: w::TextureUsages,
) -> w::Texture {
    device.create_texture(&w::TextureDescriptor {
        label: Some(label),
        size: w::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

#[cfg(target_arch = "wasm32")]
pub struct Targets {
    pub depth: w::TextureView,
    pub water: Option<WaterTargets>,
    pub overdraw: OnceCell<OverdrawTarget>,
}

#[cfg(target_arch = "wasm32")]
impl Targets {
    pub fn new(device: &w::Device, config: &w::SurfaceConfiguration) -> Self {
        let depth = texture(
            device,
            "Scene depth",
            DEPTH,
            config.width,
            config.height,
            w::TextureUsages::RENDER_ATTACHMENT,
        )
        .create_view(&Default::default());
        Self {
            depth,
            water: None,
            overdraw: Default::default(),
        }
    }
}

#[cfg(target_arch = "wasm32")]
const COUNTS: w::TextureFormat = w::TextureFormat::R8Unorm;

#[cfg(target_arch = "wasm32")]
pub struct OverdrawTarget {
    pub image: w::TextureView,
    pub group: w::BindGroup,
}

#[cfg(target_arch = "wasm32")]
impl OverdrawTarget {
    pub fn new(
        device: &w::Device,
        config: &w::SurfaceConfiguration,
        frame: &w::Buffer,
        resolve: &w::RenderPipeline,
    ) -> Self {
        let image = texture(
            device,
            "Overdraw layers",
            COUNTS,
            config.width,
            config.height,
            w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING,
        )
        .create_view(&Default::default());
        let group = bindings(
            device,
            resolve,
            &[
                (0, frame.as_entire_binding()),
                (5, w::BindingResource::TextureView(&image)),
            ],
        );
        Self { image, group }
    }
}

/// Alpha carries a bed height or logarithmic camera distance on both backends.
#[cfg(target_arch = "wasm32")]
pub struct WaterTargets {
    pub image: w::TextureView,
    pub copy: Pass,
    pub surface: Pass,
    pub underside: Pass,
    pub enabled: bool,
}

#[cfg(target_arch = "wasm32")]
impl WaterTargets {
    pub fn supports_capture(format: w::TextureFormat) -> bool {
        matches!(
            format.remove_srgb_suffix(),
            w::TextureFormat::Bgra8Unorm | w::TextureFormat::Rgba8Unorm
        )
    }

    pub fn new(
        device: &w::Device,
        config: &w::SurfaceConfiguration,
        pipes: &Pipelines,
        frame: &w::Buffer,
        enabled: bool,
    ) -> Self {
        // Distant water, Explorer and unsupported formats only need a
        // placeholder for the shader binding. Upgrade on the first capture.
        let (width, height, format) = if enabled {
            (config.width, config.height, config.format)
        } else {
            (1, 1, w::TextureFormat::Rgba8Unorm)
        };
        let image = texture(
            device,
            "Scenery for water",
            format,
            width,
            height,
            w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING,
        )
        .create_view(&Default::default());
        let source = (5, w::BindingResource::TextureView(&image));
        let scenery_pass = |pipeline: &w::RenderPipeline| Pass {
            group: bindings(
                device,
                pipeline,
                &[(0, frame.as_entire_binding()), source.clone()],
            ),
            pipeline: pipeline.clone(),
        };
        let copy = scenery_pass(&pipes.copy);
        let underside = scenery_pass(&pipes.underside);
        let surface = Pass {
            group: bindings(
                device,
                &pipes.water,
                &[
                    (0, frame.as_entire_binding()),
                    (1, w::BindingResource::TextureView(&pipes.shadow_map)),
                    (2, w::BindingResource::Sampler(&pipes.shadow_sampler)),
                    source,
                    (6, w::BindingResource::TextureView(&pipes.cloud_map)),
                    (7, w::BindingResource::Sampler(&pipes.cloud_filter)),
                ],
            ),
            pipeline: pipes.water.clone(),
        };
        Self {
            image,
            copy,
            surface,
            underside,
            enabled,
        }
    }
}

#[derive(Clone)]
pub struct Pass {
    pub pipeline: w::RenderPipeline,
    pub group: w::BindGroup,
}

pub struct Pipelines {
    pub solid: Pass,
    #[cfg(target_arch = "wasm32")]
    pub plastic: Pass,
    pub glass: Pass,
    #[cfg(target_arch = "wasm32")]
    pub water: w::RenderPipeline,
    #[cfg(target_arch = "wasm32")]
    pub underside: w::RenderPipeline,
    #[cfg(target_arch = "wasm32")]
    pub copy: w::RenderPipeline,
    #[cfg(target_arch = "wasm32")]
    pub shadow_sampler: w::Sampler,
    #[cfg(target_arch = "wasm32")]
    pub cloud_map: w::TextureView,
    #[cfg(target_arch = "wasm32")]
    pub cloud_filter: w::Sampler,
    #[cfg(target_arch = "wasm32")]
    pub pages: Pass,
    #[cfg(target_arch = "wasm32")]
    pub faces: Pass,
    #[cfg(target_arch = "wasm32")]
    pub landscape: Pass,
    #[cfg(target_arch = "wasm32")]
    pub people: Pass,
    pub sky: Pass,
    pub shadow: Pass,
    #[cfg(target_arch = "wasm32")]
    pub label: w::RenderPipeline,
    #[cfg(target_arch = "wasm32")]
    pub particles: Pass,
    pub shadow_map: w::TextureView,
}

pub fn bindings(
    device: &w::Device,
    pipeline: &w::RenderPipeline,
    resources: &[(u32, w::BindingResource)],
) -> w::BindGroup {
    let entries: Vec<_> = resources
        .iter()
        .map(|(binding, resource)| w::BindGroupEntry {
            binding: *binding,
            resource: resource.clone(),
        })
        .collect();
    device.create_bind_group(&w::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    })
}

#[cfg(not(target_arch = "wasm32"))]
use super::headless::BRICKS;
#[cfg(target_arch = "wasm32")]
const BRICKS: [w::VertexBufferLayout<'static>; 2] = [
    w::VertexBufferLayout {
        array_stride: size_of::<Vertex>() as u64,
        step_mode: w::VertexStepMode::Vertex,
        attributes: &w::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Snorm16x4],
    },
    w::VertexBufferLayout {
        array_stride: size_of::<Instance>() as u64,
        step_mode: w::VertexStepMode::Instance,
        attributes: &w::vertex_attr_array![3 => Float32x3, 4 => Float32x3, 5 => Float32x3, 6 => Float32],
    },
];
#[cfg(target_arch = "wasm32")]
const FACES: [w::VertexBufferLayout<'static>; 1] = [w::VertexBufferLayout {
    array_stride: crate::page::FACE_STRIDE as u64,
    step_mode: w::VertexStepMode::Instance,
    attributes: &w::vertex_attr_array![0 => Sint16x4, 1 => Uint16x2, 2 => Unorm8x4],
}];
#[cfg(target_arch = "wasm32")]
const TERRAIN: [w::VertexBufferLayout<'static>; 1] = [w::VertexBufferLayout {
    array_stride: LANDSCAPE_STRIDE as u64,
    step_mode: w::VertexStepMode::Vertex,
    attributes: &w::vertex_attr_array![0 => Sint16x4, 1 => Snorm8x4, 2 => Unorm8x4],
}];
#[cfg(target_arch = "wasm32")]
const FIGURES: [w::VertexBufferLayout<'static>; 2] = [
    w::VertexBufferLayout {
        array_stride: size_of::<avatar::Vertex>() as u64,
        step_mode: w::VertexStepMode::Vertex,
        attributes: &w::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 9 => Float32],
    },
    w::VertexBufferLayout {
        array_stride: size_of::<crate::avatar::Player>() as u64,
        step_mode: w::VertexStepMode::Instance,
        attributes: &w::vertex_attr_array![3 => Float32x4, 4 => Float32x3, 5 => Float32x3, 6 => Float32x4, 7 => Float32x4, 8 => Float32x2, 10 => Float32, 11 => Float32x2],
    },
];

struct Program<'a> {
    device: &'a w::Device,
    shader: &'a w::ShaderModule,
    format: w::TextureFormat,
    depth_compare: w::CompareFunction,
}

impl Program<'_> {
    fn create(
        &self,
        vs: &str,
        fs: Option<&str>,
        buffers: &[w::VertexBufferLayout],
        cull_back: bool,
        blend: Option<w::BlendState>,
    ) -> w::RenderPipeline {
        let targets = [Some(w::ColorTargetState {
            format: self.format,
            blend,
            write_mask: w::ColorWrites::ALL,
        })];
        self.device
            .create_render_pipeline(&w::RenderPipelineDescriptor {
                label: Some(vs),
                layout: None,
                vertex: w::VertexState {
                    module: self.shader,
                    entry_point: Some(vs),
                    buffers,
                    compilation_options: Default::default(),
                },
                primitive: w::PrimitiveState {
                    cull_mode: if cull_back { Some(w::Face::Back) } else { None },
                    ..Default::default()
                },
                depth_stencil: Some(w::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: cull_back && blend.is_none(),
                    depth_compare: self.depth_compare,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: w::MultisampleState::default(),
                fragment: fs.map(|name| w::FragmentState {
                    module: self.shader,
                    entry_point: Some(name),
                    targets: &targets,
                    compilation_options: Default::default(),
                }),
                multiview: None,
                cache: None,
            })
    }
}

#[cfg(target_arch = "wasm32")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OverlayKind {
    Mesh,
    Xray,
    Wireframe,
    Overdraw,
}

// Built on first use. Every diagnostic leaves scene depth intact, including
// the captured depth of an earlier water frame.
#[cfg(target_arch = "wasm32")]
pub struct OverlayPipelines {
    pub solid: Pass,
    pub glass: Pass,
    pub water: Pass,
    pub pages: Pass,
    pub faces: Pass,
    pub landscape: Pass,
    pub people: Pass,
    pub resolve: Option<w::RenderPipeline>,
}

#[cfg(target_arch = "wasm32")]
impl OverlayPipelines {
    pub fn new(
        device: &w::Device,
        format: w::TextureFormat,
        frame: &w::Buffer,
        kind: OverlayKind,
        module: &OnceCell<w::ShaderModule>,
    ) -> Self {
        let shader = module.get_or_init(|| {
            device.create_shader_module(w::ShaderModuleDescriptor {
                label: Some("Triangle overlays"),
                source: w::ShaderSource::Wgsl(crate::mesh_shader().into()),
            })
        });
        let (depth_compare, solid, transparent) = match kind {
            OverlayKind::Xray => (
                w::CompareFunction::Greater,
                "hidden_mesh",
                "hidden_transparent",
            ),
            OverlayKind::Mesh => (
                w::CompareFunction::LessEqual,
                "visible_mesh",
                "transparent_mesh",
            ),
            OverlayKind::Wireframe => (w::CompareFunction::Always, "full_wire", "full_wire"),
            OverlayKind::Overdraw => (w::CompareFunction::Always, "count_layer", "count_layer"),
        };
        let mut program = Program {
            device,
            shader,
            format,
            depth_compare,
        };
        let (resolve, blend) = if kind == OverlayKind::Overdraw {
            let resolve = program.create("copy_vertex", Some("overdraw_map"), &[], false, None);
            program.format = COUNTS;
            let add = w::BlendComponent {
                src_factor: w::BlendFactor::One,
                dst_factor: w::BlendFactor::One,
                operation: w::BlendOperation::Add,
            };
            (
                Some(resolve),
                w::BlendState {
                    color: add,
                    alpha: add,
                },
            )
        } else {
            (None, w::BlendState::ALPHA_BLENDING)
        };
        let pass = |vs, fs, buffers: &[w::VertexBufferLayout], cull_back| {
            let pipeline = program.create(
                vs,
                Some(fs),
                buffers,
                cull_back && kind != OverlayKind::Wireframe,
                Some(blend),
            );
            let group = bindings(device, &pipeline, &[(0, frame.as_entire_binding())]);
            Pass { pipeline, group }
        };
        let bricks = pass("mesh_brick", solid, &BRICKS, true);
        Self {
            glass: if solid == transparent {
                bricks.clone()
            } else {
                pass("mesh_brick", transparent, &BRICKS, true)
            },
            solid: bricks,
            water: pass("mesh_water", transparent, &BRICKS, false),
            pages: pass("mesh_page", solid, &BRICKS, true),
            faces: pass("mesh_face", solid, &FACES, true),
            landscape: pass("mesh_land", solid, &TERRAIN, true),
            people: pass("mesh_figure", solid, &FIGURES, true),
            resolve,
        }
    }
}

impl Pipelines {
    pub fn new(
        device: &w::Device,
        queue: &w::Queue,
        format: w::TextureFormat,
        frame: &w::Buffer,
    ) -> Self {
        let shader = device.create_shader_module(w::include_wgsl!("world.wgsl"));
        #[cfg(target_arch = "wasm32")]
        let labels = [w::VertexBufferLayout {
            array_stride: 20,
            step_mode: w::VertexStepMode::Instance,
            attributes: &w::vertex_attr_array![0 => Float32x3, 1 => Float32x2],
        }];
        let program = Program {
            device,
            shader: &shader,
            format,
            depth_compare: w::CompareFunction::LessEqual,
        };
        let create = |vs, fs, buffers: &[w::VertexBufferLayout], cull_back, blend| {
            program.create(vs, fs, buffers, cull_back, blend)
        };
        let shadow_map = texture(
            device,
            "Sun depth",
            DEPTH,
            SHADOW_SIZE,
            SHADOW_SIZE,
            w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING,
        )
        .create_view(&Default::default());
        let sampler = device.create_sampler(&w::SamplerDescriptor {
            compare: Some(w::CompareFunction::LessEqual),
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        // Upload once. The sky, the land and water all sample the same layer.
        let clouds = texture(
            device,
            "Clouds",
            w::TextureFormat::Rgba8Unorm,
            clouds::SIZE,
            clouds::SIZE,
            w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
        );
        queue.write_texture(
            clouds.as_image_copy(),
            &clouds::generate(),
            w::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * clouds::SIZE),
                rows_per_image: None,
            },
            clouds.size(),
        );
        let cloud_map = clouds.create_view(&Default::default());
        let cloud_filter = device.create_sampler(&w::SamplerDescriptor {
            address_mode_u: w::AddressMode::Repeat,
            address_mode_v: w::AddressMode::Repeat,
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        let outdoor = |pipeline| Pass {
            group: bindings(
                device,
                &pipeline,
                &[
                    (0, frame.as_entire_binding()),
                    (6, w::BindingResource::TextureView(&cloud_map)),
                    (7, w::BindingResource::Sampler(&cloud_filter)),
                ],
            ),
            pipeline,
        };
        let simple = |pipeline| Pass {
            group: bindings(device, &pipeline, &[(0, frame.as_entire_binding())]),
            pipeline,
        };
        let shaded = |pipeline| {
            let group = bindings(
                device,
                &pipeline,
                &[
                    (0, frame.as_entire_binding()),
                    (1, w::BindingResource::TextureView(&shadow_map)),
                    (2, w::BindingResource::Sampler(&sampler)),
                    (6, w::BindingResource::TextureView(&cloud_map)),
                    (7, w::BindingResource::Sampler(&cloud_filter)),
                ],
            );
            Pass { pipeline, group }
        };
        Self {
            #[cfg(target_arch = "wasm32")]
            plastic: shaded(create(
                "plastic_brick",
                Some("shade_plastic"),
                &BRICKS,
                true,
                None,
            )),
            solid: shaded(create("brick", Some("shade"), &BRICKS, true, None)),
            // Blend just the facing side of each pane over the finished
            // scene, preserving its depth for other panes and player labels.
            glass: shaded(create(
                "brick",
                Some("shade"),
                &BRICKS,
                true,
                Some(w::BlendState::ALPHA_BLENDING),
            )),
            #[cfg(target_arch = "wasm32")]
            copy: create("copy_vertex", Some("copy_surface"), &[], false, None),
            #[cfg(target_arch = "wasm32")]
            water: create(
                "water_vertex",
                Some("water_surface"),
                &BRICKS,
                false,
                Some(w::BlendState::ALPHA_BLENDING),
            ),
            #[cfg(target_arch = "wasm32")]
            underside: create(
                "water_vertex",
                Some("water_underside"),
                &BRICKS,
                false,
                Some(w::BlendState::ALPHA_BLENDING),
            ),
            #[cfg(target_arch = "wasm32")]
            pages: outdoor(create(
                "page_brick",
                Some("page_surface"),
                &BRICKS,
                true,
                None,
            )),
            #[cfg(target_arch = "wasm32")]
            faces: outdoor(create(
                "page_face",
                Some("page_surface"),
                &FACES,
                true,
                None,
            )),
            #[cfg(target_arch = "wasm32")]
            landscape: outdoor(create("terrain", Some("landscape"), &TERRAIN, true, None)),
            #[cfg(target_arch = "wasm32")]
            people: shaded(create(
                "figure",
                Some("shade_plastic"),
                &FIGURES,
                true,
                None,
            )),
            sky: outdoor(create("sky", Some("atmosphere"), &[], false, None)),
            shadow: simple(create("shadow_vertex", None, &BRICKS, true, None)),
            #[cfg(target_arch = "wasm32")]
            particles: simple(create(
                "particle_vertex",
                Some("particle_color"),
                &[w::VertexBufferLayout {
                    array_stride: 80,
                    step_mode: w::VertexStepMode::Instance,
                    attributes: &w::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4],
                }],
                false,
                Some(w::BlendState::ALPHA_BLENDING),
            )),
            #[cfg(target_arch = "wasm32")]
            label: create(
                "label",
                Some("lettering"),
                &labels,
                false,
                Some(w::BlendState::ALPHA_BLENDING),
            ),
            shadow_map,
            #[cfg(target_arch = "wasm32")]
            shadow_sampler: sampler,
            #[cfg(target_arch = "wasm32")]
            cloud_map,
            #[cfg(target_arch = "wasm32")]
            cloud_filter,
        }
    }
}
