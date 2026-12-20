use std::sync::OnceLock;

use wgpu::{
    AddressMode, BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout,
    BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingResource, BindingType, Color,
    ColorTargetState, ColorWrites, CommandEncoderDescriptor, Device, Extent3d, FilterMode,
    FragmentState, LoadOp, MipmapFilterMode, Operations, Origin3d, PipelineLayoutDescriptor, Queue,
    RenderPass, RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline,
    RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor,
    ShaderModuleDescriptor, ShaderSource, ShaderStages, StoreOp, TexelCopyBufferLayout,
    TexelCopyTextureInfo, TextureAspect, TextureDescriptor, TextureDimension, TextureFormat,
    TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor, TextureViewDimension,
    VertexState,
};

use crate::{Pending, TextureRegion};

/// How a texture is sampled when a texel does not land on a pixel centre
///
/// Loaded textures carry a mip chain; nearest and linear choose the matching mip filter too
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextureFilter {
    /// Sharp squares, for pixel art and tilesets
    #[default]
    Nearest,
    /// Smooth blends, for photographs and scaled sprites
    Linear,
}

/// The format shared by uploaded textures and the mip generator target
const TEXTURE_FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

/// Number of mip levels for a texture of this size
fn mip_level_count(width: u32, height: u32) -> u32 {
    let max = width.max(height);
    if max == 0 { 1 } else { max.ilog2() + 1 }
}

const MIP_SHADER: &str = r#"
@group(0) @binding(0)
var src_texture: texture_2d<f32>;
@group(0) @binding(1)
var src_sampler: sampler;

struct MipOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> MipOutput {
    let positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let uvs = array<vec2<f32>, 3>(
        vec2<f32>(0.0, 1.0),
        vec2<f32>(2.0, 1.0),
        vec2<f32>(0.0, -1.0),
    );
    var out: MipOutput;
    out.position = vec4<f32>(positions[index], 0.0, 1.0);
    out.uv = uvs[index];
    return out;
}

@fragment
fn fs_main(input: MipOutput) -> @location(0) vec4<f32> {
    return textureSampleLevel(src_texture, src_sampler, input.uv, 0.0);
}
"#;

/// Draws each mip level from the one above it on the GPU
struct MipGenerator {
    pipeline: OnceLock<RenderPipeline>,
}

impl MipGenerator {
    fn new() -> Self {
        Self {
            pipeline: OnceLock::new(),
        }
    }

    fn create_pipeline(device: &Device, layout: &BindGroupLayout) -> RenderPipeline {
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Mipmap Shader"),
            source: ShaderSource::Wgsl(MIP_SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("Mipmap Pipeline Layout"),
            bind_group_layouts: &[Some(layout)],
            immediate_size: 0,
        });
        device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Mipmap Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(ColorTargetState {
                    format: TEXTURE_FORMAT,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    fn generate(
        &self,
        device: &Device,
        queue: &Queue,
        layout: &BindGroupLayout,
        sampler: &Sampler,
        texture: &wgpu::Texture,
    ) {
        let mip_levels = texture.mip_level_count();
        if mip_levels <= 1 {
            return;
        }
        let pipeline = self
            .pipeline
            .get_or_init(|| Self::create_pipeline(device, layout));
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("Mipmap Generation"),
        });
        for level in 1..mip_levels {
            let source = texture.create_view(&TextureViewDescriptor {
                label: Some("Mip Source"),
                base_mip_level: level - 1,
                mip_level_count: Some(1),
                ..Default::default()
            });
            let target = texture.create_view(&TextureViewDescriptor {
                label: Some("Mip Target"),
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            });
            let bind_group = device.create_bind_group(&BindGroupDescriptor {
                label: Some("Mip Bind Group"),
                layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(&source),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(sampler),
                    },
                ],
            });
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("Mipmap Pass"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit(Some(encoder.finish()));
    }
}

/// The samplers every texture can bind, one per filter mode
struct Samplers {
    nearest: Sampler,
    linear: Sampler,
}

impl Samplers {
    fn new(device: &Device) -> Self {
        let sampler = |filter: FilterMode| {
            let mipmap_filter = match filter {
                FilterMode::Nearest => MipmapFilterMode::Nearest,
                FilterMode::Linear => MipmapFilterMode::Linear,
            };
            device.create_sampler(&SamplerDescriptor {
                address_mode_u: AddressMode::ClampToEdge,
                address_mode_v: AddressMode::ClampToEdge,
                mag_filter: filter,
                min_filter: filter,
                mipmap_filter,
                ..Default::default()
            })
        };
        Self {
            nearest: sampler(FilterMode::Nearest),
            linear: sampler(FilterMode::Linear),
        }
    }

    fn get(&self, filter: TextureFilter) -> &Sampler {
        match filter {
            TextureFilter::Nearest => &self.nearest,
            TextureFilter::Linear => &self.linear,
        }
    }
}

/// The bind layout, samplers and mip generator shared by every uploaded texture
#[derive(Clone, Copy)]
struct TextureContext<'a> {
    layout: &'a BindGroupLayout,
    samplers: &'a Samplers,
    mips: &'a MipGenerator,
}

/// A GPU texture that can be bound in shaders for rendering
///
/// Wraps a `wgpu::Texture` & one bind group per filter mode
pub(crate) struct GpuTexture {
    /// Absent for textures wrapped from an offscreen target's view
    texture: Option<wgpu::Texture>,
    bind_groups: [BindGroup; 2],
    width: u32,
    height: u32,
}

impl GpuTexture {
    fn create_bind_group(
        device: &Device,
        layout: &BindGroupLayout,
        view: &TextureView,
        sampler: &Sampler,
    ) -> BindGroup {
        device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    /// One bind group per filter, so a draw picks the sampler instead of the texture
    fn create_bind_groups(
        device: &Device,
        layout: &BindGroupLayout,
        view: &TextureView,
        samplers: &Samplers,
    ) -> [BindGroup; 2] {
        [TextureFilter::Nearest, TextureFilter::Linear]
            .map(|filter| Self::create_bind_group(device, layout, view, samplers.get(filter)))
    }

    /// Creates a new texture from raw RGBA image data,
    /// uploads the data, & builds a bind group per filter using the layout and samplers
    ///
    /// - `data`: Must be in tightly packed 8-bit RGBA format
    /// - `width`, `height`: Dimensions of the image in pixels
    fn from_bytes(
        device: &Device,
        queue: &Queue,
        context: TextureContext<'_>,
        data: &[u8],
        width: u32,
        height: u32,
        mip_levels: u32,
    ) -> Self {
        let TextureContext {
            layout,
            samplers,
            mips,
        } = context;
        let mut usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
        if mip_levels > 1 {
            usage |= TextureUsages::RENDER_ATTACHMENT;
        }
        let texture = device.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: mip_levels,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TEXTURE_FORMAT,
            usage,
            view_formats: &[],
        });

        queue.write_texture(
            TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            data,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: Some(height),
            },
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        if mip_levels > 1 {
            mips.generate(
                device,
                queue,
                layout,
                samplers.get(TextureFilter::Linear),
                &texture,
            );
        }
        let view = texture.create_view(&Default::default());
        let bind_groups = Self::create_bind_groups(device, layout, &view, samplers);

        Self {
            texture: Some(texture),
            bind_groups,
            width,
            height,
        }
    }

    /// Creates a bindable texture from an existing GPU texture view.
    ///
    /// This does not allocate or upload image data.
    /// It wraps a view produced elsewhere (an offscreen render target)
    /// and builds the bind group required for sampling in shaders
    fn from_view(
        view: &TextureView,
        device: &Device,
        layout: &BindGroupLayout,
        samplers: &Samplers,
        width: u32,
        height: u32,
    ) -> Self {
        Self {
            texture: None,
            bind_groups: Self::create_bind_groups(device, layout, view, samplers),
            width,
            height,
        }
    }

    /// Creates a 1×1 white fallback texture
    ///
    /// Used when no valid texture is provided for a draw call
    fn create_default(device: &Device, queue: &Queue, context: TextureContext<'_>) -> Self {
        Self::from_bytes(device, queue, context, &[255u8, 255, 255, 255], 1, 1, 1)
    }

    /// Binds this texture at the given index in the render pass
    ///
    /// - `index` must match the bind group index used in the pipeline layout
    pub fn bind(&self, pass: &mut RenderPass, index: u32, filter: TextureFilter) {
        let bind_group = match filter {
            TextureFilter::Nearest => &self.bind_groups[0],
            TextureFilter::Linear => &self.bind_groups[1],
        };
        pass.set_bind_group(index, bind_group, &[]);
    }
}

/// A texture handle.
///
/// The generation is bumped when a slot is reused, so an id kept past its texture's
/// drop cannot silently draw whatever took the slot next.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TextureId {
    index: u32,
    generation: u32,
}

/// A texture, released when it is dropped
///
/// Draws take one of these, so a texture cannot outlive the code that owns it and a
/// stale handle is a compile error rather than a frame drawn with the wrong image.
pub struct Texture {
    id: TextureId,
    freed: Pending<TextureId>,
}

impl Texture {
    pub(crate) fn new(id: TextureId, freed: &Pending<TextureId>) -> Self {
        Self {
            id,
            freed: freed.clone(),
        }
    }

    /// The identity used by draws and batching
    pub fn id(&self) -> TextureId {
        self.id
    }
}

impl Drop for Texture {
    fn drop(&mut self) {
        // the renderer takes these at the end of the frame, so a draw queued in the
        // same frame still resolves its texture
        self.freed.push(self.id);
    }
}

struct Slot {
    texture: Option<GpuTexture>,
    generation: u32,
}

pub(crate) struct Textures {
    layout: BindGroupLayout,
    samplers: Samplers,
    mips: MipGenerator,
    default_texture: GpuTexture,
    slots: Vec<Slot>,
    free: Vec<u32>,
    /// Entries whose handles were dropped, freed once this frame's draws are submitted
    pending: Pending<TextureId>,
}

impl Textures {
    pub fn new(device: &Device, queue: &Queue) -> Self {
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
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
        });

        let samplers = Samplers::new(device);
        let mips = MipGenerator::new();

        let default_texture = GpuTexture::create_default(
            device,
            queue,
            TextureContext {
                layout: &layout,
                samplers: &samplers,
                mips: &mips,
            },
        );

        Self {
            layout,
            samplers,
            mips,
            default_texture,
            slots: Vec::new(),
            free: Vec::new(),
            pending: Pending::new(),
        }
    }

    /// A handle to the entry, which queues the id for freeing when it drops
    pub fn handle(&self, id: TextureId) -> Texture {
        Texture::new(id, &self.pending)
    }

    /// Frees every entry a dropped handle queued
    ///
    /// Called after the frame is submitted, so a batch drawn in it still resolves
    pub fn free_pending(&mut self) {
        for id in self.pending.drain() {
            self.free(id);
        }
    }

    fn decode(data: &[u8]) -> Option<(u32, u32, image::RgbaImage)> {
        match image::load_from_memory(data) {
            Ok(img) => {
                let img = img.to_rgba8();
                let (w, h) = img.dimensions();
                Some((w, h, img))
            }
            Err(error) => {
                #[cfg(feature = "log")]
                log::warn!("texture bytes did not decode: {error}");
                let _ = error; // the caller's fallback is the report when logging is off
                None
            }
        }
    }

    pub fn get(&self, id: Option<TextureId>) -> &GpuTexture {
        id.map_or(&self.default_texture, |id| self.resolve(id))
    }

    fn resolve(&self, id: TextureId) -> &GpuTexture {
        self.slots
            .get(id.index as usize)
            .filter(|slot| slot.generation == id.generation)
            .and_then(|slot| slot.texture.as_ref())
            .unwrap_or_else(|| panic!("texture {id:?} was freed or never existed"))
    }

    fn alloc(&mut self, texture: GpuTexture) -> TextureId {
        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];
            slot.generation = slot.generation.wrapping_add(1);
            slot.texture = Some(texture);
            return TextureId {
                index,
                generation: slot.generation,
            };
        }

        let index = self.slots.len() as u32;
        self.slots.push(Slot {
            texture: Some(texture),
            generation: 0,
        });
        TextureId {
            index,
            generation: 0,
        }
    }

    /// Release a slot so it can be reused, invalidating the handle
    pub fn free(&mut self, id: TextureId) {
        let Some(slot) = self.slots.get_mut(id.index as usize) else {
            return;
        };
        if slot.generation != id.generation {
            return;
        }
        if slot.texture.take().is_some() {
            self.free.push(id.index);
        }
    }

    /// A texture from encoded image bytes, blank when the bytes are not an image
    pub fn insert(&mut self, device: &Device, queue: &Queue, data: &[u8]) -> TextureId {
        let (w, h, img) = Self::decode(data).unwrap_or((1, 1, image::RgbaImage::new(1, 1)));
        self.insert_raw(device, queue, w, h, &img)
    }

    pub fn insert_raw(
        &mut self,
        device: &Device,
        queue: &Queue,
        w: u32,
        h: u32,
        data: &[u8],
    ) -> TextureId {
        self.insert_raw_with_mip_levels(device, queue, w, h, data, mip_level_count(w, h))
    }

    /// Inserts raw pixels without a mip chain, for atlases sampled at raster size
    #[cfg(feature = "text")]
    pub fn insert_raw_unmipmapped(
        &mut self,
        device: &Device,
        queue: &Queue,
        w: u32,
        h: u32,
        data: &[u8],
    ) -> TextureId {
        self.insert_raw_with_mip_levels(device, queue, w, h, data, 1)
    }

    fn insert_raw_with_mip_levels(
        &mut self,
        device: &Device,
        queue: &Queue,
        w: u32,
        h: u32,
        data: &[u8],
        mip_levels: u32,
    ) -> TextureId {
        let texture = GpuTexture::from_bytes(
            device,
            queue,
            TextureContext {
                layout: &self.layout,
                samplers: &self.samplers,
                mips: &self.mips,
            },
            data,
            w,
            h,
            mip_levels,
        );
        self.alloc(texture)
    }

    /// Write a region of an existing texture, rows packed
    ///
    /// `region` must fit inside the texture and `data` must hold at least
    /// `region.width * region.height * 4` bytes, with `region.width * 4` bytes per row.
    /// Zero-width or zero-height regions are ignored; out-of-bounds or short writes panic.
    pub fn write_region(
        &self,
        device: &Device,
        queue: &Queue,
        id: TextureId,
        region: TextureRegion,
        data: &[u8],
    ) {
        let gpu = self.resolve(id);
        let Some(texture) = &gpu.texture else {
            return;
        };
        if region.width == 0 || region.height == 0 {
            return;
        }
        assert!(
            region
                .x
                .checked_add(region.width)
                .is_some_and(|right| right <= gpu.width),
            "texture region exceeds texture width"
        );
        assert!(
            region
                .y
                .checked_add(region.height)
                .is_some_and(|bottom| bottom <= gpu.height),
            "texture region exceeds texture height"
        );
        let required = (region.width as usize)
            .checked_mul(region.height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .expect("texture region size overflow");
        assert!(
            data.len() >= required,
            "texture region data is shorter than width * height * 4"
        );
        queue.write_texture(
            TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: Origin3d {
                    x: region.x,
                    y: region.y,
                    z: 0,
                },
                aspect: TextureAspect::All,
            },
            data,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * region.width),
                rows_per_image: Some(region.height),
            },
            Extent3d {
                width: region.width,
                height: region.height,
                depth_or_array_layers: 1,
            },
        );
        self.mips.generate(
            device,
            queue,
            &self.layout,
            self.samplers.get(TextureFilter::Linear),
            texture,
        );
    }

    /// Replaces an existing texture, leaving it alone when the bytes are not an image
    pub fn replace(&mut self, device: &Device, queue: &Queue, id: TextureId, data: &[u8]) {
        if let Some((w, h, img)) = Self::decode(data) {
            self.replace_raw(device, queue, id, w, h, &img);
        }
    }

    pub fn replace_raw(
        &mut self,
        device: &Device,
        queue: &Queue,
        id: TextureId,
        w: u32,
        h: u32,
        data: &[u8],
    ) {
        let texture = GpuTexture::from_bytes(
            device,
            queue,
            TextureContext {
                layout: &self.layout,
                samplers: &self.samplers,
                mips: &self.mips,
            },
            data,
            w,
            h,
            mip_level_count(w, h),
        );
        self.slots[id.index as usize].texture = Some(texture);
    }

    pub fn insert_offscreen(
        &mut self,
        device: &Device,
        view: &TextureView,
        width: u32,
        height: u32,
    ) -> TextureId {
        let texture =
            GpuTexture::from_view(view, device, &self.layout, &self.samplers, width, height);
        self.alloc(texture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "png")]
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};

    #[test]
    fn bytes_that_are_not_an_image_decode_to_nothing() {
        assert!(Textures::decode(b"<html>not found</html>").is_none());
        assert!(Textures::decode(&[]).is_none());
    }

    #[cfg(feature = "png")]
    #[test]
    fn png_bytes_still_decode() {
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(
                &[255, 0, 0, 255, 0, 255, 0, 255],
                2,
                1,
                ExtendedColorType::Rgba8,
            )
            .unwrap();

        let (w, h, img) = Textures::decode(&png).expect("a valid png should decode");
        assert_eq!((w, h), (2, 1));
        assert_eq!(img.get_pixel(1, 0).0, [0, 255, 0, 255]);
    }
}
