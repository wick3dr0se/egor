use egor_render::{
    Space, TextureFilter,
    batch::{BatchKey, BatchList},
    text::{Run, TextSystem},
};
use glam::Vec2;

use crate::{camera::Camera, color::Color, graphics::to_clip_rect, math::Rect};

/// Alignment of text relative to a rectangle or a point
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    TopLeft,
    TopCenter,
    TopRight,
    MiddleLeft,
    MiddleCenter,
    MiddleRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl Align {
    /// Where in the text box the position refers to, from 0 to 1
    fn anchor(self) -> [f32; 2] {
        let x = match self {
            Align::TopLeft | Align::MiddleLeft | Align::BottomLeft => 0.0,
            Align::TopCenter | Align::MiddleCenter | Align::BottomCenter => 0.5,
            Align::TopRight | Align::MiddleRight | Align::BottomRight => 1.0,
        };
        let y = match self {
            Align::TopLeft | Align::TopCenter | Align::TopRight => 0.0,
            Align::MiddleLeft | Align::MiddleCenter | Align::MiddleRight => 0.5,
            Align::BottomLeft | Align::BottomCenter | Align::BottomRight => 1.0,
        };
        [x, y]
    }
}

/// A rect in the shorthand the renderer takes
fn bounds(rect: Rect) -> [f32; 4] {
    [rect.position.x, rect.position.y, rect.size.x, rect.size.y]
}

/// A builder for queuing a single line of text to the [`TextSystem`].
/// The text is uploaded and rendered on the next frame
///
/// # Example
/// ```ignore
/// gfx.text("Hello World").at((100.0, 50.0)).size(24.0).color(Color::WHITE);
/// ```
pub struct TextBuilder<'a, 't> {
    /// Reference to the renderer that will draw this text
    renderer: &'a mut TextSystem,
    /// Batch the glyphs are queued into, in draw order with everything else
    batch: &'a mut BatchList,
    /// The string content to render
    text: &'t str,
    /// Top-left anchor position; may be offset by alignment
    position: Vec2,
    /// Optional bounding rectangle for alignment (origin, size)
    rect: Option<Rect>,
    /// Line height in points; defaults to `size * 1.2`
    line_height: Option<f32>,
    size: f32,
    color: Color,
    /// Font family name used for matching
    family: &'t str,
    weight: u16,
    italic: bool,
    align: Align,
    /// Screen-space rect the text is clipped to
    clip: Option<Rect>,
    /// Space the position and rect are given in
    space: Space,
    /// Camera used to project world positions into pixels
    camera: Camera,
    /// Whether world text grows and shrinks with the camera zoom
    scale_with_zoom: bool,
    /// Draw layer, lower layers are drawn first
    layer: i16,
    /// How the glyph atlas is sampled
    filter: TextureFilter,
    /// Physical pixels per logical point, for rasterizing glyphs sharp
    dpi: f32,
}

impl<'a, 't> TextBuilder<'a, 't> {
    /// Create a new text builder that will push text to the renderer
    ///
    /// A default font family is selected automatically. Use [`Self::font`] to override it
    pub(crate) fn new(
        renderer: &'a mut TextSystem,
        batch: &'a mut BatchList,
        text: &'t str,
        camera: Camera,
        clip: Option<Rect>,
        dpi: f32,
    ) -> Self {
        Self {
            renderer,
            batch,
            text,
            position: Vec2::new(10.0, 10.0),
            rect: None,
            size: 16.0,
            line_height: None,
            dpi,
            color: Color::BLACK,
            family: "Inter",
            weight: 400,
            italic: false,
            align: Align::TopLeft,
            clip,
            space: Space::Screen,
            camera,
            scale_with_zoom: false,
            layer: 0,
            filter: TextureFilter::Nearest,
        }
    }

    /// Set the font family used to render the text
    ///
    /// The family must match a font that has been loaded into the renderer.
    /// If the family cannot be found, a fallback font will be used (Inter)
    pub fn font(mut self, family: &'t str) -> Self {
        self.family = family;
        self
    }

    /// Set the position of the text (top-left corner, or the anchor if one is set)
    pub fn at(mut self, position: impl Into<Vec2>) -> Self {
        self.position = position.into();
        self
    }

    /// Sets a bounding rectangle for the text
    ///
    /// The text will be positioned inside `rect` according to the given
    /// [`Align`] value instead of using a raw point
    ///
    /// `rect.position` is the top-left corner and `rect.size` is its width/height
    pub fn in_rect(mut self, rect: Rect, align: Align) -> Self {
        self.rect = Some(rect);
        self.align = align;
        self
    }

    /// Anchor the text around [`Self::at`] instead of treating it as the top-left.
    /// Ignored when [`Self::in_rect`] is set.
    pub fn anchor(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    /// Draw the text in world space, following the camera
    ///
    /// Size stays constant in pixels unless [`Self::scale_with_zoom`] is set.
    pub fn world(mut self) -> Self {
        self.space = Space::World;
        self
    }

    /// Draw the text in screen space, the default
    pub fn screen(mut self) -> Self {
        self.space = Space::Screen;
        self
    }

    /// Scale world text with the camera zoom, so it keeps its size in world units
    pub fn scale_with_zoom(mut self) -> Self {
        self.scale_with_zoom = true;
        self
    }

    /// Set the draw layer, lower layers are drawn first
    pub fn layer(mut self, layer: i16) -> Self {
        self.layer = layer;
        self
    }

    /// How the glyph atlas is sampled; nearest keeps glyphs sharp, linear smooths a scaled label
    pub fn filter(mut self, filter: TextureFilter) -> Self {
        self.filter = filter;
        self
    }

    /// Set the font size in points
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// Set the line height in points.
    ///
    /// Defaults to `size * 1.2` if not set.
    pub fn line_height(mut self, line_height: f32) -> Self {
        self.line_height = Some(line_height);
        self
    }

    /// Set the text color
    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// Render the text in bold
    pub fn bold(mut self) -> Self {
        self.weight = 700;
        self
    }

    /// Render the text in italic
    pub fn italic(mut self) -> Self {
        self.italic = true;
        self
    }

    /// Set a specific font weight (100-900).
    ///
    /// Overrides [`Self::bold`]. Common values: 400 = normal, 700 = bold.
    pub fn weight(mut self, weight: u16) -> Self {
        self.weight = weight;
        self
    }
}

impl Drop for TextBuilder<'_, '_> {
    fn drop(&mut self) {
        // glyphs are laid out in pixels, so world text is projected here
        let scale = match (self.space, self.scale_with_zoom) {
            (Space::World, true) => self.camera.zoom(),
            _ => 1.0,
        };
        // rasterize at device pixels: a 16 point glyph is 16 points on screen at any dpi
        let dpi = self.dpi.max(0.1);
        // world text turns with the view; screen text stays upright
        let turn = match self.space {
            Space::World => self.camera.rotation(),
            Space::Screen => 0.0,
        };

        let (position, bounds) = match self.space {
            Space::Screen => (self.position, self.rect.map(bounds)),
            Space::World => (
                self.camera.world_to_screen(self.position),
                self.rect.map(|rect| {
                    bounds(Rect::new(
                        self.camera.world_to_screen(rect.position),
                        rect.size * self.camera.zoom(),
                    ))
                }),
            ),
        };

        let key = BatchKey {
            texture: None,
            shader: None,
            clip: self.clip.map(|rect| to_clip_rect(rect, dpi)),
            space: Space::Screen,
            layer: self.layer,
            filter: self.filter,
        };

        let run = Run {
            text: self.text,
            family: self.family,
            size: self.size * scale,
            line_height: self.line_height.unwrap_or(self.size * 1.2) * scale,
            weight: self.weight,
            italic: self.italic,
            color: self.color.to_rgba8(),
            tint: self.color.components(),
            position: [position.x, position.y],
            bounds,
            anchor: self.align.anchor(),
            turn,
            dpi,
        };
        self.renderer.queue(self.batch, key, &run);
    }
}
