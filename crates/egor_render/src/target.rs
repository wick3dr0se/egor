use wgpu::{
    Adapter, CommandEncoder, CurrentSurfaceTexture, Device, Extent3d, Instance, PresentMode,
    Surface, SurfaceConfiguration, SurfaceTarget, Texture as WgpuTexture, TextureDescriptor,
    TextureDimension, TextureFormat, TextureUsages, TextureView, WindowHandle,
};

use crate::batch::GeometryBatch;
use crate::frame::Presentable;
use crate::texture::{Texture, Textures};

/// Trait for render targets (backbuffers, offscreen textures, etc.)
pub trait RenderTarget {
    fn format(&self) -> TextureFormat;
    fn size(&self) -> (u32, u32);
    /// Returns the view and optionally something that must be presented (swapchain)
    fn acquire(&mut self, device: &Device) -> Option<(TextureView, Presentable)>;
}

/// Renders to the window's backbuffer (swapchain)
pub struct Backbuffer {
    surface: Surface<'static>,
    config: SurfaceConfiguration,
}

impl Backbuffer {
    pub(crate) fn new(
        instance: &Instance,
        adapter: &Adapter,
        device: &Device,
        window: impl Into<SurfaceTarget<'static>> + WindowHandle,
        w: u32,
        h: u32,
        vsync: bool,
    ) -> Self {
        let surface = instance.create_surface(window).unwrap();
        let (w, h) = fit_to_limits(device, w, h);
        let mut config = surface.get_default_config(adapter, w, h).unwrap();
        config.present_mode = present_mode(vsync);
        surface.configure(device, &config);
        Self { surface, config }
    }
}

impl RenderTarget for Backbuffer {
    fn format(&self) -> TextureFormat {
        self.config.format
    }

    fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    fn acquire(&mut self, device: &Device) -> Option<(TextureView, Presentable)> {
        match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(surface_texture) => {
                let view = surface_texture.texture.create_view(&Default::default());
                Some((view, Presentable::Surface(surface_texture)))
            }
            // usable, but wgpu wants a reconfigure, so skip this frame instead
            CurrentSurfaceTexture::Suboptimal(texture) => {
                drop(texture); // configure panics while an acquired texture is alive
                self.resize(device, self.config.width, self.config.height);
                None
            }
            // `Lost` cannot recover on its own; configure recreates the swapchain
            CurrentSurfaceTexture::Lost | CurrentSurfaceTexture::Outdated => {
                self.resize(device, self.config.width, self.config.height);
                None
            }
            // transient, try again next frame
            CurrentSurfaceTexture::Timeout | CurrentSurfaceTexture::Occluded => None,
            CurrentSurfaceTexture::Validation => {
                eprintln!("Surface validation failed, trying again next frame");
                None
            }
        }
    }
}

impl Backbuffer {
    pub fn resize(&mut self, device: &Device, w: u32, h: u32) {
        let (w, h) = fit_to_limits(device, w, h);
        (self.config.width, self.config.height) = (w, h);
        self.surface.configure(device, &self.config);
    }

    pub fn set_vsync(&mut self, device: &Device, on: bool) {
        self.config.present_mode = present_mode(on);
        self.surface.configure(device, &self.config);
    }
}

fn present_mode(vsync: bool) -> PresentMode {
    if vsync {
        PresentMode::Fifo
    } else {
        PresentMode::AutoNoVsync
    }
}

/// A phone screen in physical pixels can be taller than the adapter allows a texture to be
fn fit_to_limits(device: &Device, w: u32, h: u32) -> (u32, u32) {
    let max = device.limits().max_texture_dimension_2d;
    (w.clamp(1, max), h.clamp(1, max))
}

/// Renders to an offscreen texture that can be read back or used as a texture
pub struct OffscreenTarget {
    render_texture: WgpuTexture,
    render_view: TextureView,
    sample_texture: WgpuTexture,
    format: TextureFormat,
    width: u32,
    height: u32,
    /// Geometry from the last pass, kept so the next one reuses its allocations and
    /// buffers instead of building them again
    spare: Vec<GeometryBatch>,
    /// Limits the spare geometry was built with, since a batch caps itself at them
    spare_limits: (usize, usize),
    /// The handle draws sample the target through, dropping it frees the entry
    texture: Texture,
}

impl OffscreenTarget {
    pub(crate) fn new(
        device: &Device,
        textures: &mut Textures,
        width: u32,
        height: u32,
        format: TextureFormat,
    ) -> Self {
        let render_texture = device.create_texture(&TextureDescriptor {
            label: Some("Offscreen Render Texture"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
        });

        let sample_texture = device.create_texture(&TextureDescriptor {
            label: Some("Offscreen Sample Texture"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let render_view = render_texture.create_view(&Default::default());
        let sample_view = sample_texture.create_view(&Default::default());
        let texture_id = textures.insert_offscreen(device, &sample_view);

        Self {
            render_texture,
            render_view,
            sample_texture,
            format,
            width,
            height,
            spare: Vec::new(),
            spare_limits: (0, 0),
            texture: textures.handle(texture_id),
        }
    }

    /// The target's size in physical pixels, fixed when it was created
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Sample what was drawn with `.texture(target.texture())`
    pub fn texture(&self) -> &Texture {
        &self.texture
    }

    /// Geometry kept from the last pass, for a caller drawing with these limits
    pub fn take_spare_batches(
        &mut self,
        max_vertices: usize,
        max_indices: usize,
    ) -> Vec<GeometryBatch> {
        if self.spare_limits == (max_vertices, max_indices) {
            std::mem::take(&mut self.spare)
        } else {
            Vec::new()
        }
    }

    /// Keeps geometry for the next pass, cleared but still holding its buffers
    pub fn keep_spare_batches(
        &mut self,
        mut batches: Vec<GeometryBatch>,
        max_vertices: usize,
        max_indices: usize,
    ) {
        for batch in &mut batches {
            batch.clear();
        }
        self.spare = batches;
        self.spare_limits = (max_vertices, max_indices);
    }

    /// The attachment that draws land in, before the sample copy
    pub(crate) fn attachment(&self) -> &WgpuTexture {
        &self.render_texture
    }

    /// The attachment draws go into, for a caller running its own pass over it
    pub fn render_view(&self) -> &TextureView {
        &self.render_view
    }

    /// Copy render texture into sample texture so it can be sampled
    ///
    /// A caller that drew into [`Self::render_view`] itself needs this before
    /// [`Self::texture`] reads the result, since sampling reads the second texture
    pub fn copy_to_sample(&self, encoder: &mut CommandEncoder) {
        encoder.copy_texture_to_texture(
            self.render_texture.as_image_copy(),
            self.sample_texture.as_image_copy(),
            Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
    }
}

impl RenderTarget for OffscreenTarget {
    fn format(&self) -> TextureFormat {
        self.format
    }

    fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn acquire(&mut self, _: &Device) -> Option<(TextureView, Presentable)> {
        // no presentation needed for offscreen targets
        Some((self.render_view.clone(), Presentable::Offscreen))
    }
}
