use crate::scene;
use egor::{
    app::FrameContext,
    math::{Rect, vec2},
    render::{CANVAS, ColorLoad, FRAME, FrameHook, PassContext, PassDesc, PassGraph},
};
use wgpu::{
    BindGroupLayout, BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingType, BlendState,
    ColorTargetState, ColorWrites, Device, FilterMode, FragmentState, MultisampleState,
    PipelineLayoutDescriptor, PrimitiveState, RenderPipeline, RenderPipelineDescriptor, Sampler,
    SamplerBindingType, SamplerDescriptor, ShaderModuleDescriptor, ShaderSource, ShaderStages,
    TextureFormat, TextureSampleType, TextureViewDimension, VertexState,
};

const HOOK: &str = include_str!("../shaders/hook.wgsl");
const PASS: &str = "postfx";

struct HookFx {
    format: TextureFormat,
    samples: u32,
    layout: BindGroupLayout,
    pipeline: RenderPipeline,
    sampler: Sampler,
}

pub struct PostHook {
    time: f32,
    gpu: Option<HookFx>,
}

impl PostHook {
    pub fn new() -> Self {
        Self {
            time: 0.0,
            gpu: None,
        }
    }

    fn ensure_gpu(&mut self, device: &Device, format: TextureFormat, samples: u32) {
        if self
            .gpu
            .as_ref()
            .is_some_and(|gpu| gpu.format == format && gpu.samples == samples)
        {
            return;
        }

        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("postfx duo layout"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: false },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::NonFiltering),
                    count: None,
                },
            ],
        });

        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("postfx duo shader"),
            source: ShaderSource::Wgsl(HOOK.into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("postfx duo pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("postfx duo pipeline"),
            layout: Some(&pipeline_layout),
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(ColorTargetState {
                    format,
                    blend: Some(BlendState::REPLACE),
                    write_mask: ColorWrites::ALL,
                })],
            }),
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState {
                count: samples,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });

        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("postfx duo sampler"),
            mag_filter: FilterMode::Nearest,
            min_filter: FilterMode::Nearest,
            ..Default::default()
        });

        self.gpu = Some(HookFx {
            format,
            samples,
            layout,
            pipeline,
            sampler,
        });
    }
}

impl FrameHook for PostHook {
    fn update(&mut self, ctx: &mut FrameContext<'_>) {
        let FrameContext { gfx, timer, .. } = ctx;
        self.time += timer.delta;
        let t = self.time;
        let size = gfx.screen_size();
        let half = vec2(size.x * 0.5, size.y);

        gfx.with_clip(Rect::new(vec2(half.x, 0.), half), |gfx| {
            scene::draw_scene(
                gfx,
                vec2(half.x, 0.),
                half,
                t,
                "with hook",
                "post pass: CANVAS -> FRAME",
            );
        });
    }

    fn passes(&mut self, graph: &mut PassGraph) {
        let clear = graph.clear();
        graph.pass(
            PassDesc::new(PASS)
                .read(CANVAS)
                .color(FRAME, ColorLoad::Clear(clear)),
        );
    }

    fn render(&mut self, pass: &'static str, ctx: &mut PassContext<'_, '_>) {
        if pass != PASS {
            return;
        }

        self.ensure_gpu(ctx.device, ctx.format, ctx.samples);
        let gpu = self.gpu.as_ref().unwrap();
        let input = ctx.input(CANVAS).unwrap();

        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("postfx duo bind group"),
            layout: &gpu.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(input),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&gpu.sampler),
                },
            ],
        });

        ctx.pass.set_pipeline(&gpu.pipeline);
        ctx.pass.set_bind_group(0, &bind, &[]);
        ctx.pass.draw(0..3, 0..1);
    }
}
