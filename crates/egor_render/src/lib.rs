pub mod batch;
pub mod frame;
pub mod graph;
pub mod instance;
mod pipeline;
pub mod target;
#[cfg(feature = "text")]
pub mod text;
mod texture;
mod uniforms;
pub mod vertex;

pub use wgpu::{Device, Queue, RenderPass, TextureFormat};

/// What the device favors when it allocates memory
///
/// wgpu's own hints also carry a manual allocator configuration, which egor does not
/// expose: two settings cover every case this engine has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemoryHints {
    /// Speed first
    #[default]
    Performance,
    /// Memory first, for large atlases and small devices
    MemoryUsage,
}

impl From<MemoryHints> for wgpu::MemoryHints {
    fn from(hints: MemoryHints) -> Self {
        match hints {
            MemoryHints::Performance => Self::Performance,
            MemoryHints::MemoryUsage => Self::MemoryUsage,
        }
    }
}

/// Multisample anti-aliasing for rendered geometry
///
/// 4x is guaranteed by WebGPU; 2x, 8x and 16x use adapter-specific format
/// features where available and fall back to the highest supported lower count
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Msaa {
    /// One sample per pixel, the default single-sample path
    #[default]
    Off,
    /// Two samples resolved to one
    X2,
    /// Four samples resolved to one
    X4,
    /// Eight samples resolved to one
    X8,
    /// Sixteen samples resolved to one
    X16,
}

impl Msaa {
    pub(crate) fn samples(self) -> u32 {
        match self {
            Self::Off => 1,
            Self::X2 => 2,
            Self::X4 => 4,
            Self::X8 => 8,
            Self::X16 => 16,
        }
    }
}

/// Enable adapter-specific texture format features when the adapter exposes them
fn device_features(adapter: &Adapter) -> wgpu::Features {
    let mut features = wgpu::Features::empty();
    if adapter
        .features()
        .contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES)
    {
        features |= wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
    }
    features
}

/// Whether the device can render and resolve `samples` for `format`
fn supports_msaa(
    adapter: &Adapter,
    device: &wgpu::Device,
    format: TextureFormat,
    samples: u32,
) -> bool {
    if samples <= 1 {
        return true;
    }
    let flags = adapter.get_texture_format_features(format).flags;
    let adapter_specific = device
        .features()
        .contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);
    (samples == 4 || adapter_specific)
        && flags.sample_count_supported(samples)
        && flags.contains(TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE)
}

/// Resolve the requested sample count, falling back to the highest supported lower count
fn resolve_samples(
    adapter: &Adapter,
    device: &wgpu::Device,
    format: TextureFormat,
    msaa: Msaa,
) -> u32 {
    let requested = msaa.samples();
    let mut samples = requested;
    while samples > 1 && !supports_msaa(adapter, device, format, samples) {
        samples /= 2;
    }
    if samples != requested {
        eprintln!(
            "{msaa:?} is not supported for {format:?} on this adapter, using sample count {samples} instead"
        );
    }
    samples
}

use wgpu::{
    Adapter, BindGroup, BindGroupDescriptor, BindGroupEntry, Buffer, BufferDescriptor,
    BufferUsages, COPY_BYTES_PER_ROW_ALIGNMENT, Color, CommandEncoder, CommandEncoderDescriptor,
    DeviceDescriptor, Extent3d, Instance, InstanceDescriptor, LoadOp, MapMode, Operations,
    Origin3d, PollType, RenderPassColorAttachment, RenderPassDescriptor, RequestAdapterOptions,
    StoreOp, SurfaceTarget, TexelCopyBufferInfo, TexelCopyBufferLayout, TexelCopyTextureInfo,
    TextureAspect, TextureFormatFeatureFlags, TextureView, WindowHandle,
    util::{BufferInitDescriptor, DeviceExt, new_instance_with_webgpu_detection},
};

pub use pipeline::{Shader, ShaderId};
pub use texture::{Texture, TextureFilter, TextureId};
pub use uniforms::Uniform;

use crate::{
    batch::{BatchKey, GeometryBatch},
    frame::Frame,
    pipeline::Pipelines,
    target::{OffscreenTarget, RenderTarget},
    texture::Textures,
    uniforms::{CameraUniform, Uniforms},
    vertex::{QUAD_INDICES, QUAD_VERTICES},
};

/// The queue a dropped handle writes its id into, drained once the frame is submitted
///
/// A handle outlives the call that made it, so it needs a queue it can reach on drop
#[derive(Clone)]
pub(crate) struct Pending<T>(std::rc::Rc<std::cell::RefCell<Vec<T>>>);

impl<T> Pending<T> {
    pub(crate) fn new() -> Self {
        Self(Default::default())
    }

    pub(crate) fn drain(&self) -> Vec<T> {
        self.0.borrow_mut().drain(..).collect()
    }

    pub(crate) fn push(&self, id: T) {
        self.0.borrow_mut().push(id);
    }
}

pub(crate) struct Gpu {
    pub instance: Instance,
    pub adapter: Adapter,
    pub device: Device,
    pub queue: Queue,
}

/// Pixels to write into an existing texture
///
/// Coordinates are in texels with a top-left origin, and `data` rows are tightly packed RGBA8:
/// the region must fit inside the texture and hold `width * height * 4` bytes, with
/// `width * 4` bytes per row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Axis-aligned clip rectangle in framebuffer pixels, with a top-left origin.
///
/// Used to restrict a draw call to a sub-region of the target. Coordinates match
/// Egor's screen space (y grows downward from the top-left corner), so a value
/// derived from a screen-space [`crate::Renderer`] draw maps directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl ClipRect {
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// The coordinate space a batch is drawn in.
///
/// - [`Space::World`] applies the frame's camera view-projection, so geometry
///   participates in camera panning & zooming.
/// - [`Space::Screen`] ignores the camera & maps pixels directly to the target,
///   which is what UI and overlays need so they stay put while the world moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Space {
    #[default]
    World,
    Screen,
}

/// Low-level GPU renderer built on `wgpu`
///
/// Handles rendering pipelines, surface configuration, resources (textures, buffers), & drawing
pub struct Renderer {
    gpu: Gpu,
    pipelines: Pipelines,
    quad_vertex_buffer: Buffer,
    quad_index_buffer: Buffer,
    dummy_instance_buffer: Buffer,
    camera_bind_group: BindGroup,
    camera_buffer: Buffer,
    screen_bind_group: BindGroup,
    screen_buffer: Buffer,
    target_size: (u32, u32),
    surface_format: TextureFormat,
    samples: u32,
    uniforms: Uniforms,
    textures: Textures,
}

impl Renderer {
    /// Creates a renderer & initializes GPU state using the window's surface
    ///
    /// Sets up wgpu, pipelines, default texture & camera resources. `msaa` is
    /// fixed for the renderer's lifetime, since every pipeline is built for it.
    pub async fn new(
        window: impl Into<SurfaceTarget<'static>> + WindowHandle,
        memory_hints: MemoryHints,
        msaa: Msaa,
    ) -> Self {
        let instance = new_instance_with_webgpu_detection(
            InstanceDescriptor::new_without_display_handle_from_env(),
        )
        .await;
        let surface = instance.create_surface(window).unwrap();
        let adapter = instance
            .request_adapter(&RequestAdapterOptions {
                // Required for WebGL to prevent selecting a non-presentable device
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .unwrap();

        // metal reports 15 inter-stage shader variables for a simulator device, below the
        // webgpu default of 16, so asking for the defaults fails device creation outright
        #[cfg(target_arch = "wasm32")]
        let required_limits =
            wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
        #[cfg(not(target_arch = "wasm32"))]
        let required_limits = adapter.limits();

        let (device, queue) = adapter
            .request_device(&DeviceDescriptor {
                required_limits,
                required_features: device_features(&adapter),
                memory_hints: memory_hints.into(),
                ..Default::default()
            })
            .await
            .unwrap();

        let surface_config = surface.get_default_config(&adapter, 1, 1).unwrap();
        Self::assemble(
            Gpu {
                instance,
                adapter,
                device,
                queue,
            },
            surface_config.format,
            msaa,
        )
    }

    /// Builds a renderer that never opens a window, for tests and headless hosts
    ///
    /// Frames render into an [`OffscreenTarget`]
    /// and come back through [`Self::read_target`].
    pub fn headless(width: u32, height: u32, memory_hints: MemoryHints, msaa: Msaa) -> Self {
        Self::try_headless(width, height, memory_hints, msaa).expect("no usable adapter")
    }

    /// Builds a headless renderer, or `None` when the platform has no usable adapter
    pub fn try_headless(
        width: u32,
        height: u32,
        memory_hints: MemoryHints,
        msaa: Msaa,
    ) -> Option<Self> {
        pollster::block_on(async {
            let instance = new_instance_with_webgpu_detection(
                InstanceDescriptor::new_without_display_handle_from_env(),
            )
            .await;
            let adapter = instance
                .request_adapter(&RequestAdapterOptions::default())
                .await
                .ok()?;

            let (device, queue) = adapter
                .request_device(&DeviceDescriptor {
                    #[cfg(target_arch = "wasm32")]
                    required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                        .using_resolution(adapter.limits()),
                    required_features: device_features(&adapter),
                    memory_hints: memory_hints.into(),
                    ..Default::default()
                })
                .await
                .ok()?;

            let mut renderer = Self::assemble(
                Gpu {
                    instance,
                    adapter,
                    device,
                    queue,
                },
                TextureFormat::Rgba8UnormSrgb,
                msaa,
            );
            renderer.set_target_size(width, height);
            Some(renderer)
        })
    }

    fn assemble(gpu: Gpu, surface_format: TextureFormat, msaa: Msaa) -> Self {
        #[cfg(feature = "log")]
        {
            let info = gpu.adapter.get_info();
            log::info!(
                "adapter: {} ({:?}, {:?}, driver {})",
                info.name,
                info.backend,
                info.device_type,
                info.driver
            );
        }

        let samples = resolve_samples(&gpu.adapter, &gpu.device, surface_format, msaa);
        let device = &gpu.device;
        let queue = &gpu.queue;
        let pipelines = Pipelines::new(device, surface_format, samples);

        let quad_vertex_buffer = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("Static Unit Quad VB"),
            contents: bytemuck::cast_slice(&QUAD_VERTICES),
            usage: BufferUsages::VERTEX,
        });
        let quad_index_buffer = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("Static Unit Quad IB"),
            contents: bytemuck::cast_slice(&QUAD_INDICES),
            usage: BufferUsages::INDEX,
        });
        let dummy_instance_buffer = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("Dummy Instance Buffer"),
            contents: bytemuck::bytes_of(&instance::Instance::identity()),
            usage: BufferUsages::VERTEX,
        });
        let camera_buffer = device.create_buffer_init(&BufferInitDescriptor {
            label: None,
            contents: bytemuck::bytes_of(&CameraUniform::default()),
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        });

        let camera_bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &pipelines.camera_layout,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });

        // Screen-space counterpart to the world camera. Holds an identity-space
        // orthographic matrix (re-uploaded on resize) so UI/overlay batches can
        // draw in raw pixels while world batches keep the camera transform.
        let screen_buffer = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("Screen Space Uniform"),
            contents: bytemuck::bytes_of(&CameraUniform::default()),
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        });
        let screen_bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("Screen Space Bind Group"),
            layout: &pipelines.camera_layout,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: screen_buffer.as_entire_binding(),
            }],
        });

        let uniforms = Uniforms::new(device);
        let textures = Textures::new(device, queue);

        Renderer {
            gpu,
            pipelines,
            quad_vertex_buffer,
            quad_index_buffer,
            dummy_instance_buffer,
            camera_bind_group,
            camera_buffer,
            screen_bind_group,
            screen_buffer,
            target_size: (1, 1),
            surface_format,
            samples,
            uniforms,
            textures,
        }
    }

    /// Builds the swapchain this renderer draws into on `window`
    ///
    /// The renderer owns the instance & adapter, so a caller never has to reach for them
    pub fn create_backbuffer(
        &self,
        window: impl Into<SurfaceTarget<'static>> + WindowHandle,
        w: u32,
        h: u32,
        vsync: bool,
    ) -> target::Backbuffer {
        target::Backbuffer::new(&self.gpu, window, w, h, vsync, self.samples)
    }
    /// Returns a reference to the underlying wgpu `Device`
    pub fn device(&self) -> &Device {
        &self.gpu.device
    }
    /// Returns a reference to the underlying wgpu `Queue`
    pub fn queue(&self) -> &Queue {
        &self.gpu.queue
    }
    /// The sample count the renderer uses, after any unsupported MSAA fallback
    pub fn samples(&self) -> u32 {
        self.samples
    }

    /// Begins a frame with the given render target
    pub fn begin_frame(&mut self, target: &mut dyn RenderTarget) -> Option<Frame> {
        let (view, resolve, presentable) = target.acquire(&self.gpu.device)?;
        // scissor resets read this, so a raw consumer should not have to tell us
        let (w, h) = target.size();
        self.set_target_size(w, h);
        let encoder = self.gpu.device.create_command_encoder(&Default::default());
        Some(Frame {
            view,
            resolve,
            encoder,
            presentable,
        })
    }

    /// Ends the frame by submitting commands and presenting
    pub fn end_frame(&mut self, frame: Frame) {
        frame.finish(&self.gpu.queue);

        // drops land after the submit, so a texture, pipeline or uniform used by this
        // frame's batches is only released once they have been drawn
        self.textures.free_pending();
        self.pipelines.free_pending();
        self.uniforms.free_pending();
    }

    /// Encodes one pass over an offscreen target and submits it
    ///
    /// An offscreen pass runs inside the frame that asked for it, so it keeps an encoder
    /// of its own instead of the frame's, and it clips against its own size until it ends
    pub fn render_offscreen_pass(
        &mut self,
        target: &mut OffscreenTarget,
        geometry: &mut [(BatchKey, GeometryBatch)],
        clear: [f64; 4],
    ) {
        let previous = self.target_size;
        let (w, h) = target.size();
        self.set_target_size(w, h);

        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = Self::begin_render_pass(
                &mut encoder,
                target.render_view(),
                target.resolve_view(),
                clear,
            );
            for (key, batch) in geometry {
                self.draw_batch(&mut pass, batch, *key);
            }
        }
        target.copy_to_sample(&mut encoder);
        let _ = self.gpu.queue.submit(Some(encoder.finish()));

        self.set_target_size(previous.0, previous.1);
    }

    /// Copies an offscreen target back as RGBA8 rows, top row first
    ///
    /// Each row is tightly packed, so the returned length is `width * height * 4`
    /// whatever the copy alignment was.
    ///
    /// Empty means the device could not hand the copy back, which is a lost device
    /// rather than a target of no size.
    pub fn read_target(&self, target: &OffscreenTarget) -> Vec<u8> {
        let (width, height) = target.size();
        let unpadded = width * 4;
        let padded = unpadded.div_ceil(COPY_BYTES_PER_ROW_ALIGNMENT) * COPY_BYTES_PER_ROW_ALIGNMENT;

        let buffer = self.gpu.device.create_buffer(&BufferDescriptor {
            label: Some("Target Readback"),
            size: u64::from(padded) * u64::from(height),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            TexelCopyTextureInfo {
                texture: target.attachment(),
                mip_level: 0,
                origin: Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.gpu.queue.submit(Some(encoder.finish()));

        let slice = buffer.slice(..);
        slice.map_async(MapMode::Read, |_| {});
        let polled = self.gpu.device.poll(PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        let Ok(Ok(mapped)) = polled.map(|_| slice.get_mapped_range()) else {
            #[cfg(feature = "log")]
            log::warn!("the readback buffer did not map, the device is probably lost");
            return Vec::new();
        };
        let mut pixels = Vec::with_capacity((unpadded * height) as usize);
        for row in 0..height {
            let start = (row * padded) as usize;
            pixels.extend_from_slice(&mapped[start..start + unpadded as usize]);
        }
        drop(mapped);
        buffer.unmap();

        pixels
    }

    /// Begins a render pass with the given encoder, target view and clear color.
    ///
    /// The color travels with the pass, so an offscreen target and the window each
    /// clear to their own color. Pass `Some(resolve)` when `view` is multisampled,
    /// so the samples land in the single-sampled target the caller reads or presents.
    pub fn begin_render_pass<'a>(
        encoder: &'a mut CommandEncoder,
        view: &'a TextureView,
        resolve: Option<&'a TextureView>,
        clear: [f64; 4],
    ) -> RenderPass<'a> {
        encoder.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: resolve,
                ops: Operations {
                    load: LoadOp::Clear(Color {
                        r: clear[0],
                        g: clear[1],
                        b: clear[2],
                        a: clear[3],
                    }),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        })
    }

    /// Draws a geometry batch within an existing render pass
    ///
    /// `clip` restricts drawing to a sub-region of the target (scissor test); pass
    /// `None` to draw to the full target. `space` selects the transform the batch
    /// is drawn with (world camera vs. raw screen pixels).
    pub fn draw_batch(
        &self,
        r_pass: &mut RenderPass<'_>,
        batch: &mut GeometryBatch,
        key: BatchKey,
    ) {
        if batch.is_empty() {
            return;
        }

        batch.upload(&self.gpu.device, &self.gpu.queue);

        let texture = self.textures.get(key.texture);
        texture.bind(r_pass, 0, key.filter);

        let (pipeline, uniforms) = self.pipelines.resolve(key.shader);

        r_pass.set_pipeline(pipeline);

        let camera = match key.space {
            Space::World => &self.camera_bind_group,
            Space::Screen => &self.screen_bind_group,
        };
        r_pass.set_bind_group(1, camera, &[]);

        for (i, &uniform) in uniforms.iter().enumerate() {
            r_pass.set_bind_group((2 + i) as u32, self.uniforms.bind_group(uniform), &[]);
        }

        if let Some(clip) = key.clip
            && (clip.width == 0 || clip.height == 0)
        {
            // nothing survives an empty clip, and a zero-area scissor is invalid
            return;
        }

        self.set_scissor(r_pass, key.clip);

        batch.draw(
            r_pass,
            &self.quad_vertex_buffer,
            &self.quad_index_buffer,
            &self.dummy_instance_buffer,
        );
        batch.clear();
    }

    /// Sets the scissor rect for subsequent draws in the pass.
    ///
    /// `None` resets it to the full target size (tracked via [`Self::set_target_size`]).
    pub fn set_scissor(&self, r_pass: &mut RenderPass<'_>, clip: Option<ClipRect>) {
        let (tw, th) = self.target_size;
        let rect = clip.unwrap_or(ClipRect::new(0, 0, tw.max(1), th.max(1)));
        // Clamp into the target; a zero-area scissor is invalid so keep at least 1px
        let x = rect.x.min(tw);
        let y = rect.y.min(th);
        let width = rect.width.min(tw.saturating_sub(x)).max(1);
        let height = rect.height.min(th.saturating_sub(y)).max(1);
        r_pass.set_scissor_rect(x, y, width, height);
    }

    /// Records the current target size so [`Self::set_scissor`] can reset to full
    pub fn set_target_size(&mut self, width: u32, height: u32) {
        self.target_size = (width, height);
    }

    /// The size of the current target in physical pixels
    pub fn target_size(&self) -> (u32, u32) {
        self.target_size
    }

    /// Uploads the given view-projection matrix to the GPU for use in vertex transforms
    pub fn upload_camera_matrix(&mut self, view_proj: [[f32; 4]; 4]) {
        self.gpu.queue.write_buffer(
            &self.camera_buffer,
            0,
            bytemuck::bytes_of(&CameraUniform { view_proj }),
        );
    }

    /// Uploads the screen-space (pixel-aligned) matrix used by [`Space::Screen`] batches
    pub fn upload_screen_matrix(&mut self, view_proj: [[f32; 4]; 4]) {
        self.gpu.queue.write_buffer(
            &self.screen_buffer,
            0,
            bytemuck::bytes_of(&CameraUniform { view_proj }),
        );
    }

    /// Create an offscreen render target
    pub fn create_offscreen_target(
        &mut self,
        width: u32,
        height: u32,
        format: TextureFormat,
    ) -> OffscreenTarget {
        if !supports_msaa(&self.gpu.adapter, &self.gpu.device, format, self.samples) {
            panic!(
                "{format:?} cannot resolve {}x MSAA on this adapter",
                self.samples
            );
        }
        OffscreenTarget::new(
            &self.gpu.device,
            &mut self.textures,
            width,
            height,
            format,
            self.samples,
        )
    }

    /// Adds a new texture from image bytes with a mip chain, freed when the handle drops
    pub fn add_texture(&mut self, data: &[u8]) -> Texture {
        let id = self
            .textures
            .insert(&self.gpu.device, &self.gpu.queue, data);
        self.textures.handle(id)
    }

    /// Adds a texture from raw RGBA bytes with a mip chain, freed when the handle drops
    pub fn add_texture_raw(&mut self, w: u32, h: u32, data: &[u8]) -> Texture {
        let id = self
            .textures
            .insert_raw(&self.gpu.device, &self.gpu.queue, w, h, data);
        self.textures.handle(id)
    }

    /// Adds a single-level texture for engine atlases sampled at raster size
    #[cfg(feature = "text")]
    pub(crate) fn add_texture_raw_unmipmapped(&mut self, w: u32, h: u32, data: &[u8]) -> Texture {
        let id =
            self.textures
                .insert_raw_unmipmapped(&self.gpu.device, &self.gpu.queue, w, h, data);
        self.textures.handle(id)
    }

    /// Write a region of an existing texture, rows packed, rebuilding its mip chain
    ///
    /// `region` must fit inside the texture and `data` must hold at least
    /// `region.width * region.height * 4` bytes, with `region.width * 4` bytes per row.
    /// Panics if the region is out of bounds or the data is too short.
    pub fn write_texture_region(&self, id: TextureId, region: TextureRegion, data: &[u8]) {
        self.textures
            .write_region(&self.gpu.device, &self.gpu.queue, id, region, data);
    }

    /// Replaces an existing texture with new image data and a new mip chain
    pub fn update_texture(&mut self, id: TextureId, data: &[u8]) {
        self.textures
            .replace(&self.gpu.device, &self.gpu.queue, id, data);
    }

    /// Replaces an existing texture with raw RGBA bytes and a new mip chain
    pub fn update_texture_raw(&mut self, id: TextureId, w: u32, h: u32, data: &[u8]) {
        self.textures
            .replace_raw(&self.gpu.device, &self.gpu.queue, id, w, h, data);
    }

    /// Creates a uniform buffer for a custom shader
    pub fn add_uniform(&mut self, data: &[u8]) -> Uniform {
        self.uniforms.insert(&self.gpu.device, data)
    }

    /// Updates an existing uniform buffer with new data
    pub fn update_uniform(&mut self, uniform: &Uniform, data: &[u8]) {
        self.uniforms.write(&self.gpu.queue, uniform.id(), data);
    }

    /// Creates a custom shader pipeline, binding the given uniform buffers
    ///
    /// Returns the pipeline for use in draw calls
    pub fn add_shader_with_uniforms(&mut self, wgsl_source: &str, uniforms: &[&Uniform]) -> Shader {
        let layouts = vec![self.uniforms.layout(); uniforms.len()];
        self.pipelines.add_custom(
            &self.gpu.device,
            self.surface_format,
            wgsl_source,
            &layouts,
            uniforms,
        )
    }
}
