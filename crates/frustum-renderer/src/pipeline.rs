//! Shared shader and attachment setup for the world and shadow passes.
use super::{
    avatar,
    scene::{Instance, Vertex, LANDSCAPE_STRIDE},
};
use wgpu as w;

pub const DEPTH: w::TextureFormat = w::TextureFormat::Depth24Plus;
pub const SHADOW_SIZE: u32 = 2048;

pub fn texture(
    device: &w::Device,
    label: &str,
    format: w::TextureFormat,
    width: u32,
    height: u32,
    sample_count: u32,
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
        sample_count,
        dimension: w::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

pub struct Targets {
    pub depth: w::TextureView,
    pub color: Option<w::TextureView>,
}

impl Targets {
    pub fn new(device: &w::Device, config: &w::SurfaceConfiguration, samples: u32) -> Self {
        let attachment = |name, format| {
            texture(
                device,
                name,
                format,
                config.width,
                config.height,
                samples,
                w::TextureUsages::RENDER_ATTACHMENT,
            )
            .create_view(&Default::default())
        };
        Self {
            depth: attachment("Scene depth", DEPTH),
            color: (samples > 1).then(|| attachment("MSAA", config.format)),
        }
    }
}

pub struct Pass {
    pub pipeline: w::RenderPipeline,
    pub group: w::BindGroup,
}

pub struct Pipelines {
    pub solid: Pass,
    pub pages: Pass,
    pub landscape: Pass,
    pub people: Pass,
    pub sky: Pass,
    pub shadow: Pass,
    pub label: w::RenderPipeline,
    pub shadow_map: w::TextureView,
    pub samples: u32,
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

impl Pipelines {
    pub fn new(
        device: &w::Device,
        format: w::TextureFormat,
        samples: u32,
        frame: &w::Buffer,
    ) -> Self {
        let shader = device.create_shader_module(w::include_wgsl!("world.wgsl"));
        let bricks = [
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
        let terrain = [w::VertexBufferLayout {
            array_stride: LANDSCAPE_STRIDE as u64,
            step_mode: w::VertexStepMode::Vertex,
            attributes: &w::vertex_attr_array![0 => Sint16x4, 1 => Snorm8x4, 2 => Unorm8x4],
        }];
        let figures = [
            w::VertexBufferLayout {
                array_stride: size_of::<avatar::Vertex>() as u64,
                step_mode: w::VertexStepMode::Vertex,
                attributes: &w::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3],
            },
            w::VertexBufferLayout {
                array_stride: size_of::<crate::avatar::Player>() as u64,
                step_mode: w::VertexStepMode::Instance,
                attributes: &w::vertex_attr_array![3 => Float32x4, 4 => Float32x3, 5 => Float32x3, 6 => Float32x4, 7 => Float32x4, 8 => Float32x2],
            },
        ];
        let labels = [w::VertexBufferLayout {
            array_stride: 20,
            step_mode: w::VertexStepMode::Instance,
            attributes: &w::vertex_attr_array![0 => Float32x3, 1 => Float32x2],
        }];
        let create = |vs, fs: Option<&str>, buffers: &[w::VertexBufferLayout], opaque, blend| {
            let targets = [Some(w::ColorTargetState {
                format,
                blend,
                write_mask: w::ColorWrites::ALL,
            })];
            device.create_render_pipeline(&w::RenderPipelineDescriptor {
                label: Some(vs),
                layout: None,
                vertex: w::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    buffers,
                    compilation_options: Default::default(),
                },
                primitive: w::PrimitiveState {
                    cull_mode: if opaque { Some(w::Face::Back) } else { None },
                    ..Default::default()
                },
                depth_stencil: Some(w::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: opaque,
                    depth_compare: w::CompareFunction::LessEqual,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: w::MultisampleState {
                    count: if fs.is_some() { samples } else { 1 },
                    ..Default::default()
                },
                fragment: fs.map(|name| w::FragmentState {
                    module: &shader,
                    entry_point: Some(name),
                    targets: &targets,
                    compilation_options: Default::default(),
                }),
                multiview: None,
                cache: None,
            })
        };
        let shadow_map = texture(
            device,
            "Sun depth",
            DEPTH,
            SHADOW_SIZE,
            SHADOW_SIZE,
            1,
            w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING,
        )
        .create_view(&Default::default());
        let sampler = device.create_sampler(&w::SamplerDescriptor {
            compare: Some(w::CompareFunction::LessEqual),
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            ..Default::default()
        });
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
                ],
            );
            Pass { pipeline, group }
        };
        Self {
            solid: shaded(create("brick", Some("shade"), &bricks, true, None)),
            pages: simple(create(
                "page_brick",
                Some("page_surface"),
                &bricks,
                true,
                None,
            )),
            landscape: simple(create("terrain", Some("landscape"), &terrain, true, None)),
            people: shaded(create("figure", Some("shade"), &figures, true, None)),
            sky: simple(create("sky", Some("atmosphere"), &[], false, None)),
            shadow: simple(create("shadow_vertex", None, &bricks, true, None)),
            label: create(
                "label",
                Some("lettering"),
                &labels,
                false,
                Some(w::BlendState::ALPHA_BLENDING),
            ),
            shadow_map,
            samples,
        }
    }
}
