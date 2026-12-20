use wgpu::{
    BindGroupLayout, BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingType, BlendState,
    BufferBindingType, ColorTargetState, ColorWrites, Device, FragmentState, MultisampleState,
    PipelineLayoutDescriptor, RenderPipeline, RenderPipelineDescriptor, SamplerBindingType,
    ShaderModuleDescriptor, ShaderSource, ShaderStages, TextureFormat, TextureSampleType,
    TextureViewDimension, VertexState, include_wgsl,
};

use crate::{Pending, instance::Instance, uniforms::Uniform, vertex::Vertex};

/// The identity of a shader, used by batching
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ShaderId(u32);

/// A custom pipeline built from WGSL, released when it is dropped
pub struct Shader {
    id: ShaderId,
    freed: Pending<ShaderId>,
}

impl Shader {
    pub(crate) fn new(id: ShaderId, freed: &Pending<ShaderId>) -> Self {
        Self {
            id,
            freed: freed.clone(),
        }
    }

    /// The identity used by draws and batching
    pub fn id(&self) -> ShaderId {
        self.id
    }
}

impl Drop for Shader {
    fn drop(&mut self) {
        // the renderer takes these at the end of the frame, so a draw queued in the
        // same frame still resolves its pipeline
        self.freed.push(self.id);
    }
}

pub(crate) struct CustomPipeline {
    pipeline: RenderPipeline,
    uniforms: Vec<usize>,
}

/// Contains all render pipelines and bind group layouts for [`crate::Renderer`]
///
/// Centralizes GPU pipeline configuration, including:
/// - The main primitive rendering pipeline (textured quads, sprites, shapes)
/// - Texture bind group layout (for sampling textures in shaders)
/// - Camera bind group layout (for view/projection transforms)
pub(crate) struct Pipelines {
    primitive: RenderPipeline,
    custom: Vec<Option<CustomPipeline>>,
    free: Vec<u32>,
    /// Pipelines whose handles were dropped, freed once this frame's draws are submitted
    pending: Pending<ShaderId>,
    texture_layout: BindGroupLayout,
    pub camera_layout: BindGroupLayout,
    samples: u32,
}

impl Pipelines {
    /// Creates all pipelines and bind group layouts for the given device and surface format
    pub fn new(device: &Device, surface_format: TextureFormat, samples: u32) -> Self {
        let texture_layout = create_texture_bind_group_layout(device);
        let camera_layout = create_camera_bind_group_layout(device);

        let primitive = create_primitive_pipeline(
            device,
            surface_format,
            &texture_layout,
            &camera_layout,
            samples,
        );

        Self {
            primitive,
            custom: Vec::new(),
            free: Vec::new(),
            pending: Pending::new(),
            texture_layout,
            camera_layout,
            samples,
        }
    }

    /// Creates a custom shader pipeline from WGSL source
    pub fn add_custom(
        &mut self,
        device: &Device,
        surface_format: TextureFormat,
        wgsl_source: &str,
        uniform_layouts: &[&BindGroupLayout],
        uniforms: &[&Uniform],
    ) -> Shader {
        let pipeline = create_custom_pipeline(
            device,
            surface_format,
            &self.texture_layout,
            &self.camera_layout,
            self.samples,
            uniform_layouts,
            wgsl_source,
        );

        let custom = CustomPipeline {
            pipeline,
            uniforms: uniforms.iter().map(|uniform| uniform.id()).collect(),
        };

        let id = match self.free.pop() {
            Some(slot) => {
                self.custom[slot as usize] = Some(custom);
                ShaderId(slot)
            }
            None => {
                self.custom.push(Some(custom));
                ShaderId((self.custom.len() - 1) as u32)
            }
        };
        Shader::new(id, &self.pending)
    }

    pub fn resolve(&self, shader: Option<ShaderId>) -> (&RenderPipeline, &[usize]) {
        match shader
            .and_then(|shader| self.custom.get(shader.0 as usize))
            .and_then(Option::as_ref)
        {
            Some(custom) => (&custom.pipeline, &custom.uniforms),
            None => (&self.primitive, &[]),
        }
    }

    /// Frees every pipeline a dropped handle queued
    ///
    /// Called after the frame is submitted, so a batch drawn in it still resolves
    pub fn free_pending(&mut self) {
        for id in self.pending.drain() {
            if let Some(slot) = self.custom.get_mut(id.0 as usize) {
                *slot = None;
                self.free.push(id.0);
            }
        }
    }
}

/// Creates the bind group layout for texture sampling
///
/// Defines two bindings:
/// - Binding 0: 2D texture (fragment shader)
/// - Binding 1: Sampler (fragment shader)
fn create_texture_bind_group_layout(device: &Device) -> BindGroupLayout {
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Texture Bind Group Layout"),
        entries: &[
            BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            BindGroupLayoutEntry {
                binding: 1,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Sampler(SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

/// Creates the bind group layout for camera uniforms
///
/// Defines a single binding:
/// - Binding 0: Uniform buffer containing view-projection matrix (vertex shader)
fn create_camera_bind_group_layout(device: &Device) -> BindGroupLayout {
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Camera Bind Group Layout"),
        entries: &[BindGroupLayoutEntry {
            binding: 0,
            visibility: ShaderStages::VERTEX,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    })
}

/// Creates the main rendering pipeline for 2D primitives
///
/// Configured with:
/// - Alpha blending for transparency
/// - Vertex shader transforms using camera uniform
/// - Fragment shader samples from texture
/// - `Vertex` buffer layout from vertex module
fn create_primitive_pipeline(
    device: &Device,
    surface_format: TextureFormat,
    texture_layout: &BindGroupLayout,
    camera_layout: &BindGroupLayout,
    samples: u32,
) -> RenderPipeline {
    let shader = device.create_shader_module(include_wgsl!("../shader.wgsl"));

    let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: Some("Primitive Pipeline Layout"),
        bind_group_layouts: &[Some(texture_layout), Some(camera_layout)],
        immediate_size: 0,
    });

    device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some("Primitive Pipeline"),
        layout: Some(&pipeline_layout),
        vertex: VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(Vertex::desc()), Some(Instance::desc())],
            compilation_options: Default::default(),
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: MultisampleState {
            count: samples,
            ..Default::default()
        },
        fragment: Some(FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(ColorTargetState {
                format: surface_format,
                blend: Some(BlendState::ALPHA_BLENDING),
                write_mask: ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Creates a custom rendering pipeline from user-provided WGSL source
///
/// Configured with the same layout as the primitive pipeline:
/// - Alpha blending for transparency
/// - Vertex shader transforms using camera uniform
/// - Fragment shader samples from texture
/// - `Vertex` buffer layout from vertex module
fn create_custom_pipeline(
    device: &Device,
    surface_format: TextureFormat,
    texture_layout: &BindGroupLayout,
    camera_layout: &BindGroupLayout,
    samples: u32,
    extra_layouts: &[&BindGroupLayout],
    wgsl_source: &str,
) -> RenderPipeline {
    let shader = device.create_shader_module(ShaderModuleDescriptor {
        label: Some("Custom Shader"),
        source: ShaderSource::Wgsl(wgsl_source.into()),
    });

    let mut layouts: Vec<Option<&BindGroupLayout>> =
        vec![Some(texture_layout), Some(camera_layout)];
    layouts.extend(extra_layouts.iter().map(|layout| Some(*layout)));

    let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: Some("Custom Pipeline Layout"),
        bind_group_layouts: &layouts,
        immediate_size: 0,
    });

    device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some("Custom Pipeline"),
        layout: Some(&pipeline_layout),
        vertex: VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(Vertex::desc()), Some(Instance::desc())],
            compilation_options: Default::default(),
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: MultisampleState {
            count: samples,
            ..Default::default()
        },
        fragment: Some(FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(ColorTargetState {
                format: surface_format,
                blend: Some(BlendState::ALPHA_BLENDING),
                write_mask: ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}
