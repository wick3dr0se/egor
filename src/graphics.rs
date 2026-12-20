#[cfg(feature = "text")]
use egor_render::text::TextSystem;
use egor_render::{
    ClipRect, MemoryHints, Msaa, Renderer, Shader, ShaderId, Space, Texture, TextureFilter,
    TextureFormat, TextureRegion, Uniform,
    batch::{BatchKey, BatchList, GeometryBatch},
    target::{OffscreenTarget, RenderTarget},
};
use glam::{Mat4, Vec2, vec3};

use crate::primitives::PathBuilder;
#[cfg(feature = "text")]
use crate::text::{TextBuilder, TextSpan};
use crate::{
    camera::Camera,
    color::Color,
    math::Rect,
    primitives::{PolygonBuilder, PolylineBuilder, RectangleBuilder},
};

/// How a fixed logical [`View`] fits the window
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewMode {
    /// Fill the window, ignoring aspect ratio
    Stretch,
    /// Fit the whole view inside the window, adding bars where needed
    #[default]
    Letterbox,
    /// Fill the window, cropping overflow
    Crop,
}

/// A fixed logical view fitted into the window
///
/// Drawing coordinates and [`Graphics::screen_size`] use [`View::size`] while the
/// view is active. Window input stays in window logical points; convert with
/// [`Graphics::window_to_view`] and [`Graphics::view_to_window`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Logical view size in points, clamped to at least 1 when created or installed
    pub size: Vec2,
    /// How the view fits the window
    pub mode: ViewMode,
    /// Offset added to view coordinates before fitting, in view units
    pub origin: Vec2,
}

impl View {
    /// A view of `width` x `height` logical points, letterboxed by default
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            size: Self::clamp_size(Vec2::new(width, height)),
            mode: ViewMode::Letterbox,
            origin: Vec2::ZERO,
        }
    }

    /// Keep view dimensions positive and finite
    pub(crate) fn clamp_size(size: Vec2) -> Vec2 {
        fn positive(value: f32) -> f32 {
            if value.is_finite() && value > 0.0 {
                value.max(1.0)
            } else {
                1.0
            }
        }
        Vec2::new(positive(size.x), positive(size.y))
    }

    /// Set how the view fits the window
    pub fn mode(mut self, mode: ViewMode) -> Self {
        self.mode = mode;
        self
    }

    /// Offset view coordinates before fitting
    pub fn origin(mut self, origin: impl Into<Vec2>) -> Self {
        self.origin = origin.into();
        self
    }
}

/// Physical view-to-window mapping shared by clipping and glyph rasterization
#[derive(Clone, Copy, Debug)]
pub(crate) struct ViewTransform {
    /// Physical pixels per view unit
    pub(crate) scale: Vec2,
    /// Physical pixel offset
    pub(crate) offset: Vec2,
}

impl ViewTransform {
    /// Identity view transform at the given physical scale
    #[cfg(test)]
    pub(crate) fn uniform(scale: f32) -> Self {
        Self {
            scale: Vec2::splat(scale),
            offset: Vec2::ZERO,
        }
    }

    /// Physical pixels per view unit, used to rasterize glyphs sharp
    #[cfg(feature = "text")]
    pub(crate) fn dpi(self) -> f32 {
        self.scale.x.max(self.scale.y)
    }

    /// Map a view-space rect to an integer scissor rect
    pub(crate) fn clip(self, rect: Rect) -> ClipRect {
        let x = (rect.position.x * self.scale.x + self.offset.x)
            .max(0.0)
            .floor();
        let y = (rect.position.y * self.scale.y + self.offset.y)
            .max(0.0)
            .floor();
        let right = ((rect.position.x + rect.size.x) * self.scale.x + self.offset.x)
            .max(0.0)
            .ceil();
        let bottom = ((rect.position.y + rect.size.y) * self.scale.y + self.offset.y)
            .max(0.0)
            .ceil();
        ClipRect::new(
            x as u32,
            y as u32,
            (right - x).max(0.0) as u32,
            (bottom - y).max(0.0) as u32,
        )
    }
}

/// Renders one frame with no window and returns it as RGBA8 pixels
///
/// Top row first, tightly packed, `width * height * 4` bytes. For tests, thumbnails
/// and hosts with no display; adapters come from the usual wgpu backend selection.
/// `msaa` selects geometry edge sampling; [`Msaa::Off`] matches the default window path.
pub fn render_image(
    width: u32,
    height: u32,
    msaa: Msaa,
    mut draw: impl FnMut(&mut Graphics),
) -> Vec<u8> {
    let format = TextureFormat::Rgba8UnormSrgb;
    let mut renderer = Renderer::headless(width, height, MemoryHints::Performance, msaa);
    let mut batches = BatchList::new(
        GeometryBatch::DEFAULT_MAX_VERTICES,
        GeometryBatch::DEFAULT_MAX_INDICES,
    );
    #[cfg(feature = "text")]
    let mut text = TextSystem::new();
    let mut target = renderer.create_offscreen_target(width, height, format);

    {
        #[cfg(feature = "text")]
        let mut gfx = Graphics::new(
            &mut renderer,
            &mut batches,
            &mut text,
            format,
            width,
            height,
            1.0,
            None,
        );
        #[cfg(not(feature = "text"))]
        let mut gfx = Graphics::new(
            &mut renderer,
            &mut batches,
            format,
            width,
            height,
            1.0,
            None,
        );
        gfx.render_offscreen(&mut target, &mut draw);
    }

    renderer.read_target(&target)
}

/// The overlapping area of two screen-space rects, empty when they do not overlap
fn intersect(a: Rect, b: Rect) -> Rect {
    let min = a.min().max(b.min());
    let max = a.max().min(b.max());
    Rect::new(min, (max - min).max(Vec2::ZERO))
}

/// High-level 2D drawing interface that simplifies the [`Renderer`]
pub struct Graphics<'a> {
    renderer: &'a mut Renderer,
    batches: &'a mut BatchList,
    camera: Camera,
    #[cfg(feature = "text")]
    text_system: &'a mut TextSystem,
    target_format: TextureFormat,
    scale: f32,
    view: Option<View>,
    current_shader: Option<ShaderId>,
    clip: Option<Rect>,
    pub(crate) clear_color: [f64; 4],
}

impl<'a> Graphics<'a> {
    /// Create `Graphics` with [`Renderer`], [`TextSystem`] & [`TextureFormat`]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        renderer: &'a mut Renderer,
        batches: &'a mut BatchList,
        #[cfg(feature = "text")] text_system: &'a mut TextSystem,
        format: TextureFormat,
        w: u32,
        h: u32,
        scale: f32,
        view: Option<View>,
    ) -> Self {
        renderer.set_target_size(w, h);
        let window = Vec2::new(w as f32 / scale, h as f32 / scale);
        let view = view.map(|view| View {
            size: View::clamp_size(view.size),
            ..view
        });
        let view_size = view.map_or(window, |view| view.size);
        let mut camera = Camera::default();
        camera.set_view_size(view_size);
        let clip = view.map(|view| Rect::new(Vec2::ZERO, view.size));
        Self {
            renderer,
            batches,
            camera,
            #[cfg(feature = "text")]
            text_system,
            target_format: format,
            scale,
            view,
            current_shader: None,
            clip,
            clear_color: [0.0, 0.0, 0.0, 1.0],
        }
    }

    /// Window size in logical points before view fitting
    fn window_logical_size(&self) -> Vec2 {
        let (w, h) = self.renderer.target_size();
        Vec2::new(w as f32 / self.scale, h as f32 / self.scale)
    }

    /// Logical window points per view unit and logical window offset
    fn view_mapping(&self) -> (Vec2, Vec2) {
        let window = self.window_logical_size();
        let Some(view) = self.view else {
            return (Vec2::ONE, Vec2::ZERO);
        };
        let size = view.size;
        let (scale, offset) = match view.mode {
            ViewMode::Stretch => (Vec2::new(window.x / size.x, window.y / size.y), Vec2::ZERO),
            ViewMode::Letterbox => {
                let scale = (window.x / size.x).min(window.y / size.y);
                (Vec2::splat(scale), (window - size * scale) * 0.5)
            }
            ViewMode::Crop => {
                let scale = (window.x / size.x).max(window.y / size.y);
                (Vec2::splat(scale), (window - size * scale) * 0.5)
            }
        };
        (scale, offset + view.origin * scale)
    }

    /// Physical view-to-window mapping
    fn view_transform(&self) -> ViewTransform {
        let (scale, offset) = self.view_mapping();
        ViewTransform {
            scale: scale * self.scale,
            offset: offset * self.scale,
        }
    }

    /// Convert a window logical point into view coordinates
    pub fn window_to_view(&self, point: impl Into<Vec2>) -> Vec2 {
        let (scale, offset) = self.view_mapping();
        (point.into() - offset) / scale
    }

    /// Convert a view point into window logical coordinates
    pub fn view_to_window(&self, point: impl Into<Vec2>) -> Vec2 {
        let (scale, offset) = self.view_mapping();
        point.into() * scale + offset
    }

    /// Restricts drawing inside `render_fn` to `rect` (screen space)
    ///
    /// Nested clips intersect, so an inner one only ever shrinks the visible area
    pub fn with_clip(&mut self, rect: Rect, mut render_fn: impl FnMut(&mut Self)) {
        let previous = self.clip;
        self.clip = Some(match previous {
            Some(outer) => intersect(outer, rect),
            None => rect,
        });
        render_fn(self);
        self.clip = previous;
    }

    /// Current clip as an integer [`ClipRect`], if a clip is active
    fn current_clip(&self) -> Option<ClipRect> {
        self.clip.map(|rect| self.view_transform().clip(rect))
    }

    /// The key a shape starts from; its builder overrides texture, space or layer
    fn draw_key(&self) -> BatchKey {
        BatchKey {
            texture: None,
            shader: self.current_shader,
            clip: self.current_clip(),
            space: Space::World,
            layer: 0,
            filter: TextureFilter::Nearest,
        }
    }

    /// Create a target to draw into, then sample it with `texture()`
    ///
    /// The size is fixed once created, since the texture underneath it is; make a new
    /// target to change it
    pub fn create_offscreen(&mut self, width: u32, height: u32) -> OffscreenTarget {
        self.renderer
            .create_offscreen_target(width, height, self.target_format)
    }

    /// Render to an offscreen target
    pub fn render_offscreen(
        &mut self,
        target: &mut OffscreenTarget,
        render_fn: impl FnMut(&mut Graphics),
    ) {
        self.render_offscreen_with_limits(
            target,
            GeometryBatch::DEFAULT_MAX_VERTICES,
            GeometryBatch::DEFAULT_MAX_INDICES,
            render_fn,
        );
    }

    /// Render to an offscreen target using a temporary batch with custom vertex/index buffer limits.
    /// Use this when the default limits are too large for memory-constrained platforms,
    /// or too small for complex offscreen scenes.
    /// For most cases, prefer [`Self::render_offscreen`] which uses sensible defaults
    pub fn render_offscreen_with_limits(
        &mut self,
        target: &mut OffscreenTarget,
        max_verts: usize,
        max_indices: usize,
        mut render_fn: impl FnMut(&mut Graphics),
    ) {
        let (w, h) = target.size();
        let format = target.format();

        // the target hands back last pass's geometry, so this one reuses its allocations
        let mut offscreen_batch = BatchList::with_spare(
            target.take_spare_batches(max_verts, max_indices),
            max_verts,
            max_indices,
        );

        // the closure draws into the target's size, so the frame's comes back after the pass
        let frame_size = self.renderer.target_size();
        let clear = {
            #[cfg(feature = "text")]
            let mut offscreen_gfx = Graphics::new(
                self.renderer,
                &mut offscreen_batch,
                self.text_system,
                format,
                w,
                h,
                1.0,
                None,
            );
            #[cfg(not(feature = "text"))]
            let mut offscreen_gfx =
                Graphics::new(self.renderer, &mut offscreen_batch, format, w, h, 1.0, None);

            render_fn(&mut offscreen_gfx);
            offscreen_gfx.upload_camera();
            offscreen_gfx.clear_color
        };

        // glyphs queued in the closure go up in one upload before the pass
        #[cfg(feature = "text")]
        self.text_system.flush(self.renderer);

        let mut geometry = offscreen_batch.take();

        self.renderer
            .render_offscreen_pass(target, &mut geometry, clear);

        let spares = offscreen_batch.into_spares(geometry);
        target.keep_spare_batches(spares, max_verts, max_indices);
        self.renderer.set_target_size(frame_size.0, frame_size.1);
    }

    pub(crate) fn set_physical_size(&mut self, w: u32, h: u32) {
        self.renderer.set_target_size(w, h);
        self.camera.set_view_size(self.screen_size());
    }

    /// Upload camera matrix to the GPU.
    /// Call after user drawing is complete and before the render pass
    pub(crate) fn upload_camera(&mut self) {
        let size = self.screen_size();
        let window = self.window_logical_size();
        let (scale, offset) = self.view_mapping();
        let sx = scale.x * size.x / window.x;
        let sy = scale.y * size.y / window.y;
        let tx = (scale.x * size.x + 2.0 * offset.x) / window.x - 1.0;
        let ty = 1.0 - (scale.y * size.y + 2.0 * offset.y) / window.y;
        let ndc = Mat4::from_translation(vec3(tx, ty, 0.0)) * Mat4::from_scale(vec3(sx, sy, 1.0));
        let world = ndc * self.camera.view_proj(size);
        let screen = ndc * Camera::default().view_proj(size);
        self.renderer.upload_camera_matrix(world.to_cols_array_2d());
        // Screen-space batches ignore the camera & map pixels directly:
        // a default camera at the same size is exactly the orthographic
        // identity projection we want for UI.
        self.renderer
            .upload_screen_matrix(screen.to_cols_array_2d());
    }

    /// Clear the screen to a color
    pub fn clear(&mut self, color: Color) {
        self.clear_color = color.into();
    }
    /// Current view size in logical points, or the window's logical size without a view
    pub fn screen_size(&self) -> Vec2 {
        self.view
            .map_or_else(|| self.window_logical_size(), |view| view.size)
    }
    /// Physical pixels per logical point, from the window
    pub fn scale_factor(&self) -> f32 {
        self.scale
    }
    /// Mutable access to [`Camera`]
    pub fn camera(&mut self) -> &mut Camera {
        &mut self.camera
    }

    /// Start building a rectangle primitive
    pub fn rect(&mut self) -> RectangleBuilder<'_> {
        RectangleBuilder::new(self.batches, self.draw_key())
    }
    /// Start building an arbitrary polygon primitive, capable of triangles, circles, n-gons
    pub fn polygon(&mut self) -> PolygonBuilder<'_> {
        PolygonBuilder::new(self.batches, self.draw_key())
    }
    /// Start building a polyline (stroked path) primitive
    pub fn polyline(&mut self) -> PolylineBuilder<'_> {
        PolylineBuilder::new(self.batches, self.draw_key())
    }
    /// Start building a straight line primitive between two points
    pub fn line(&mut self, from: impl Into<Vec2>, to: impl Into<Vec2>) -> PolylineBuilder<'_> {
        self.polyline().points(&[from.into(), to.into()])
    }
    /// Start building a vector path (lines + curves) to be filled or stroked
    pub fn path(&mut self) -> PathBuilder<'_> {
        PathBuilder::new(self.batches, self.draw_key())
    }
    /// Load a font from disk into the text system.
    #[cfg(feature = "text")]
    pub fn load_font(&mut self, bytes: &[u8]) -> Option<String> {
        self.text_system.load_font_bytes(bytes)
    }
    /// Draw a line of text
    ///
    /// Text is screen-space by default and clipped by the active clip. Use
    /// `.world()` for world space.
    #[cfg(feature = "text")]
    pub fn text<'t>(&mut self, text: &'t str) -> TextBuilder<'_, 't> {
        // the atlas is allocated when text first asks for it
        self.text_system.ensure_atlas(self.renderer);
        let view = self.view_transform();
        TextBuilder::new(
            self.text_system,
            self.batches,
            text,
            self.camera,
            self.clip,
            view,
        )
    }

    /// Start a text builder from colored spans
    #[cfg(feature = "text")]
    pub fn spans<'t, I>(&mut self, spans: I) -> TextBuilder<'_, 't>
    where
        I: IntoIterator,
        I::Item: Into<TextSpan<'t>>,
    {
        self.text("").spans(spans)
    }

    /// Load a texture from encoded image bytes, such as a PNG
    ///
    /// The texture is released when the returned handle is dropped, so keep it alive
    /// for as long as anything draws with it.
    /// Typically called once during initialization, not per frame.
    pub fn load_texture(&mut self, data: &[u8]) -> Texture {
        self.renderer.add_texture(data)
    }
    /// Load a texture from raw RGBA pixels, with no decoding
    ///
    /// Use this for an atlas slice or pixels generated at runtime.
    pub fn load_texture_raw(&mut self, w: u32, h: u32, data: &[u8]) -> Texture {
        self.renderer.add_texture_raw(w, h, data)
    }
    /// Replace a texture's pixels, keeping its handle valid
    pub fn update_texture(&mut self, texture: &Texture, data: &[u8]) {
        self.renderer.update_texture(texture.id(), data);
    }
    /// Replace a texture's pixels from raw RGBA bytes
    pub fn update_texture_raw(&mut self, texture: &Texture, w: u32, h: u32, data: &[u8]) {
        self.renderer.update_texture_raw(texture.id(), w, h, data);
    }
    /// Write a region of a texture from tightly packed RGBA8 rows, rebuilding its mip chain
    ///
    /// `region` must fit inside the texture and `data` must hold at least
    /// `region.width * region.height * 4` bytes, with `region.width * 4` bytes per row.
    /// Panics if the region is out of bounds or the data is too short.
    pub fn write_texture_region(&mut self, texture: &Texture, region: TextureRegion, data: &[u8]) {
        self.renderer
            .write_texture_region(texture.id(), region, data);
    }

    /// Load a custom shader, binding the given uniform buffers when it draws
    ///
    /// Uniforms are bound after the built-in texture and camera bind groups, in the order given.
    /// Pass an empty slice for a shader that takes none.
    pub fn load_shader(&mut self, wgsl_source: &str, uniforms: &[&Uniform]) -> Shader {
        self.renderer
            .add_shader_with_uniforms(wgsl_source, uniforms)
    }

    /// Create a uniform buffer from raw bytes
    pub fn create_uniform(&mut self, data: &[u8]) -> Uniform {
        self.renderer.add_uniform(data)
    }

    /// Update an existing uniform buffer with raw bytes
    pub fn update_uniform(&mut self, uniform: &Uniform, data: &[u8]) {
        self.renderer.update_uniform(uniform, data);
    }

    /// Execute drawing commands with a custom shader
    ///
    /// The shader is automatically reset to default after the closure drops
    pub fn with_shader(&mut self, shader: &Shader, mut render_fn: impl FnMut(&mut Self)) {
        let previous_shader = self.current_shader;
        self.current_shader = Some(shader.id());
        render_fn(self);
        self.current_shader = previous_shader;
    }
}

// Rendering needs a driver, and CI only has one on Linux
#[cfg(all(test, not(miri)))]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    const W: u32 = 200;
    const H: u32 = 150;

    // a runner with no driver skips these rather than failing
    fn has_adapter() -> bool {
        static AVAILABLE: OnceLock<bool> = OnceLock::new();
        *AVAILABLE.get_or_init(|| {
            let available =
                Renderer::try_headless(1, 1, MemoryHints::Performance, Msaa::Off).is_some();
            if !available {
                eprintln!("no adapter: skipping the pixel tests");
            }
            available
        })
    }

    fn pixel(pixels: &[u8], x: u32, y: u32) -> [u8; 3] {
        let i = ((y * W + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    }

    // edges antialias differently per driver, so only ever sample inside a shape
    fn assert_near(actual: [u8; 3], expected: [u8; 3]) {
        let close = actual
            .iter()
            .zip(expected)
            .all(|(a, b)| (*a as i32 - b as i32).abs() <= 2);
        assert!(close, "got {actual:?}, wanted {expected:?}");
    }

    fn black(pixels: &[u8], x: u32, y: u32) {
        assert_near(pixel(pixels, x, y), [0, 0, 0]);
    }

    fn white(pixels: &[u8], x: u32, y: u32) {
        assert_near(pixel(pixels, x, y), [255, 255, 255]);
    }

    fn ink_center(pixels: &[u8]) -> (f32, f32) {
        let (mut sx, mut sy, mut n) = (0.0f32, 0.0f32, 0.0f32);
        for y in 0..H {
            for x in 0..W {
                if pixel(pixels, x, y)[0] > 128 {
                    sx += x as f32;
                    sy += y as f32;
                    n += 1.0;
                }
            }
        }
        assert!(n > 0.0, "nothing was drawn");
        (sx / n, sy / n)
    }

    #[test]
    fn clips_follow_the_scale() {
        let logical = Rect::new(Vec2::new(10.0, 20.0), Vec2::new(30.0, 40.0));
        let at_one = ViewTransform::uniform(1.0).clip(logical);
        let at_two = ViewTransform::uniform(2.0).clip(logical);
        assert_eq!(
            (at_one.x, at_one.y, at_one.width, at_one.height),
            (10, 20, 30, 40)
        );
        assert_eq!(
            (at_two.x, at_two.y, at_two.width, at_two.height),
            (20, 40, 60, 80)
        );
    }

    #[test]
    fn image_is_the_requested_size() {
        if !has_adapter() {
            return;
        }
        let pixels = render_image(W, H, Msaa::Off, |gfx| gfx.clear(Color::BLACK));
        assert_eq!(pixels.len(), (W * H * 4) as usize);
    }

    #[test]
    fn clear_covers_every_pixel() {
        if !has_adapter() {
            return;
        }
        let pixels = render_image(W, H, Msaa::Off, |gfx| gfx.clear(Color::WHITE));
        for (x, y) in [
            (0, 0),
            (W - 1, 0),
            (0, H - 1),
            (W - 1, H - 1),
            (W / 2, H / 2),
        ] {
            white(&pixels, x, y);
        }
    }

    #[test]
    fn offscreen_clear_does_not_reach_the_main_pass() {
        if !has_adapter() {
            return;
        }
        // a target cleared inside its own pass; the frame itself is never cleared
        let pixels = render_image(W, H, Msaa::Off, |gfx| {
            let mut target = gfx.create_offscreen(32, 32);
            gfx.render_offscreen(&mut target, |gfx| gfx.clear(Color::RED));
        });
        assert_near(pixel(&pixels, W / 2, H / 2), [0, 0, 0]);
    }

    #[test]
    fn draws_of_one_offscreen_target_land_in_one_batch() {
        if !has_adapter() {
            return;
        }
        render_image(W, H, Msaa::Off, |gfx| {
            let mut target = gfx.create_offscreen(32, 32);
            gfx.render_offscreen(&mut target, |gfx| gfx.clear(Color::RED));
            for x in [0.0, 24.0] {
                gfx.rect()
                    .screen()
                    .at(Vec2::new(x, 0.0))
                    .size(Vec2::splat(16.0))
                    .texture(target.texture());
            }
            assert_eq!(
                gfx.batches.len(),
                1,
                "one target split into more than one batch"
            );
        });
    }

    #[test]
    fn offscreen_geometry_does_not_leak_into_the_next_pass() {
        if !has_adapter() {
            return;
        }
        // the second pass clears and draws one centred rect; the first pass's rect in
        // the corner must not come back with the reused geometry
        let pixels = render_image(W, H, Msaa::Off, |gfx| {
            let mut target = gfx.create_offscreen(64, 64);
            let quad = |gfx: &mut Graphics, at: Vec2| {
                gfx.rect()
                    .screen()
                    .at(at)
                    .size(Vec2::splat(16.0))
                    .color(Color::RED);
            };
            gfx.render_offscreen(&mut target, |gfx| {
                gfx.clear(Color::BLACK);
                quad(gfx, Vec2::new(8.0, 8.0));
            });
            gfx.render_offscreen(&mut target, |gfx| {
                gfx.clear(Color::BLACK);
                quad(gfx, Vec2::new(24.0, 24.0));
            });
            gfx.rect()
                .screen()
                .at(Vec2::ZERO)
                .size(Vec2::splat(64.0))
                .texture(target.texture())
                .color(Color::WHITE);

            let kept = target.take_spare_batches(
                GeometryBatch::DEFAULT_MAX_VERTICES,
                GeometryBatch::DEFAULT_MAX_INDICES,
            );
            assert_eq!(kept.len(), 1, "the pass did not keep its geometry");
        });
        assert!(
            pixel(&pixels, 32, 32)[0] > 128,
            "the second pass drew nothing"
        );
        // both corners, so a flipped sample cannot hide a leaked rect
        assert!(
            pixel(&pixels, 16, 16)[0] < 64,
            "the first pass leaked into the second"
        );
        assert!(
            pixel(&pixels, 48, 48)[0] < 64,
            "the first pass leaked into the second"
        );
    }

    #[test]
    fn screen_rect_lands_where_asked() {
        if !has_adapter() {
            return;
        }
        let pixels = render_image(W, H, Msaa::Off, |gfx| {
            gfx.clear(Color::BLACK);
            gfx.rect()
                .screen()
                .at(Vec2::new(20.0, 20.0))
                .size(Vec2::new(60.0, 40.0))
                .color(Color::WHITE);
        });
        white(&pixels, 40, 35);
        black(&pixels, 10, 35);
        black(&pixels, 40, 90);
    }

    #[cfg(feature = "text")]
    #[test]
    fn text_paints_pixels() {
        if !has_adapter() {
            return;
        }
        let pixels = render_image(W, H, Msaa::Off, |gfx| {
            gfx.clear(Color::BLACK);
            gfx.text("egor")
                .at(Vec2::new(20.0, 60.0))
                .size(48.0)
                .color(Color::WHITE);
        });
        let lit = (0..H)
            .flat_map(|y| (0..W).map(move |x| (x, y)))
            .filter(|&(x, y)| pixel(&pixels, x, y)[0] > 128)
            .count();
        assert!(lit > 100, "text left {lit} lit pixels");
    }

    #[test]
    fn draw_order_follows_layer_then_queue() {
        if !has_adapter() {
            return;
        }
        let later_draw = render_image(W, H, Msaa::Off, |gfx| {
            gfx.clear(Color::BLACK);
            gfx.rect()
                .screen()
                .at(Vec2::new(40.0, 40.0))
                .size(Vec2::new(80.0, 80.0))
                .color(Color::WHITE);
            gfx.rect()
                .screen()
                .at(Vec2::new(60.0, 60.0))
                .size(Vec2::new(80.0, 80.0))
                .color(Color::BLACK);
        });
        black(&later_draw, 75, 75);

        let lower_layer = render_image(W, H, Msaa::Off, |gfx| {
            gfx.clear(Color::BLACK);
            gfx.rect()
                .screen()
                .at(Vec2::new(40.0, 40.0))
                .size(Vec2::new(80.0, 80.0))
                .color(Color::WHITE);
            gfx.rect()
                .screen()
                .layer(-1)
                .at(Vec2::new(60.0, 60.0))
                .size(Vec2::new(80.0, 80.0))
                .color(Color::BLACK);
        });
        white(&lower_layer, 75, 75);
    }

    #[test]
    fn clip_keeps_draws_inside() {
        if !has_adapter() {
            return;
        }
        let pixels = render_image(W, H, Msaa::Off, |gfx| {
            gfx.clear(Color::BLACK);
            gfx.with_clip(
                Rect::new(Vec2::new(50.0, 50.0), Vec2::new(60.0, 40.0)),
                |gfx| {
                    gfx.rect()
                        .screen()
                        .at(Vec2::ZERO)
                        .size(Vec2::new(W as f32, H as f32))
                        .color(Color::WHITE);
                },
            );
        });
        white(&pixels, 80, 70);
        black(&pixels, 20, 70);
        black(&pixels, 80, 120);
    }

    #[test]
    fn nested_clips_intersect() {
        if !has_adapter() {
            return;
        }
        let pixels = render_image(W, H, Msaa::Off, |gfx| {
            gfx.clear(Color::BLACK);
            gfx.with_clip(
                Rect::new(Vec2::new(50.0, 50.0), Vec2::new(100.0, 60.0)),
                |gfx| {
                    gfx.with_clip(
                        Rect::new(Vec2::new(100.0, 80.0), Vec2::new(100.0, 60.0)),
                        |gfx| {
                            gfx.rect()
                                .screen()
                                .at(Vec2::ZERO)
                                .size(Vec2::new(W as f32, H as f32))
                                .color(Color::WHITE);
                        },
                    );
                },
            );
        });
        white(&pixels, 120, 95);
        black(&pixels, 60, 60);
        black(&pixels, 180, 120);
        black(&pixels, 20, 20);

        // once the inner block ends the outer clip is in force again
        let restored = render_image(W, H, Msaa::Off, |gfx| {
            gfx.clear(Color::BLACK);
            gfx.with_clip(
                Rect::new(Vec2::new(50.0, 50.0), Vec2::new(100.0, 60.0)),
                |gfx| {
                    gfx.with_clip(
                        Rect::new(Vec2::new(100.0, 80.0), Vec2::new(100.0, 60.0)),
                        |_gfx| {},
                    );
                    gfx.rect()
                        .screen()
                        .at(Vec2::ZERO)
                        .size(Vec2::new(W as f32, H as f32))
                        .color(Color::WHITE);
                },
            );
        });
        white(&restored, 60, 60);
        black(&restored, 180, 120);

        // disjoint clips intersect to nothing, so the draw is dropped rather than clamped
        let empty = render_image(W, H, Msaa::Off, |gfx| {
            gfx.clear(Color::BLACK);
            gfx.with_clip(
                Rect::new(Vec2::new(0.0, 0.0), Vec2::new(40.0, 40.0)),
                |gfx| {
                    gfx.with_clip(
                        Rect::new(Vec2::new(100.0, 100.0), Vec2::new(40.0, 40.0)),
                        |gfx| {
                            gfx.rect()
                                .screen()
                                .at(Vec2::ZERO)
                                .size(Vec2::new(W as f32, H as f32))
                                .color(Color::WHITE);
                        },
                    );
                },
            );
        });
        for (x, y) in [(20, 20), (120, 120), (0, 0), (W - 1, H - 1)] {
            black(&empty, x, y);
        }
    }

    #[test]
    fn rotation_turns_world_draws_about_the_center() {
        if !has_adapter() {
            return;
        }
        let draw = |rotation: f32| {
            render_image(W, H, Msaa::Off, move |gfx| {
                gfx.clear(Color::BLACK);
                gfx.camera().set_rotation(rotation);
                gfx.rect()
                    .at(Vec2::new(50.0, 65.0))
                    .size(Vec2::new(20.0, 20.0))
                    .color(Color::WHITE);
            })
        };

        let (cx, cy) = (W as f32 / 2.0, H as f32 / 2.0);
        let (x0, y0) = ink_center(&draw(0.0));
        let (x1, y1) = ink_center(&draw(std::f32::consts::FRAC_PI_2));

        let radius = ((x0 - cx).powi(2) + (y0 - cy).powi(2)).sqrt();
        let turned = ((x1 - cx).powi(2) + (y1 - cy).powi(2)).sqrt();
        assert!(
            (radius - turned).abs() < 4.0,
            "radius {radius} became {turned}"
        );
        assert!(
            (x0 - cx).abs() > 30.0,
            "the rect did not start beside the center"
        );
        assert!(
            (x1 - cx).abs() < 10.0,
            "a quarter turn left the rect on the x axis"
        );
    }

    #[test]
    fn msaa_blends_rotated_edges() {
        if !has_adapter() {
            return;
        }
        let supported = Renderer::try_headless(1, 1, MemoryHints::Performance, Msaa::X4)
            .is_some_and(|renderer| renderer.samples() == 4);
        if !supported {
            return;
        }
        let draw = |msaa| {
            render_image(W, H, msaa, |gfx| {
                gfx.clear(Color::BLACK);
                gfx.camera().set_rotation(0.4);
                gfx.rect()
                    .at(Vec2::new(W as f32 * 0.5 - 30.0, H as f32 * 0.5 - 20.0))
                    .size(Vec2::new(60.0, 40.0))
                    .color(Color::WHITE);
            })
        };
        let blended = |pixels: &[u8]| {
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 0 && p[0] < 255)
                .count()
        };
        let off = draw(Msaa::Off);
        let on = draw(Msaa::X4);
        assert_eq!(blended(&off), 0, "1x edges are binary");
        assert!(blended(&on) > 0, "4x msaa should blend edge pixels");
        white(&on, W / 2, H / 2);
    }
}
