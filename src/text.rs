use egor_render::{
    Space, TextureFilter,
    batch::{BatchKey, BatchList},
    text::{Run, RunSpan, TextSystem},
};
use glam::Vec2;

use crate::{camera::Camera, color::Color, graphics::ViewTransform, math::Rect};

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

/// A styled span appended to a [`TextBuilder`]
///
/// Styles left unset inherit from the text builder
#[derive(Clone, Copy)]
pub struct TextSpan<'t> {
    text: &'t str,
    color: Option<Color>,
    family: Option<&'t str>,
    size: Option<f32>,
    line_height: Option<f32>,
    weight: Option<u16>,
    italic: Option<bool>,
}

impl<'t> TextSpan<'t> {
    /// Create a span with no overrides, inheriting the text builder's styles
    pub fn new(text: &'t str) -> Self {
        Self {
            text,
            color: None,
            family: None,
            size: None,
            line_height: None,
            weight: None,
            italic: None,
        }
    }

    /// Set the span color
    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// Set the span font family
    pub fn font(mut self, family: &'t str) -> Self {
        self.family = Some(family);
        self
    }

    /// Set the span font size in points
    pub fn size(mut self, size: f32) -> Self {
        self.size = Some(size);
        self
    }

    /// Set the span line height in points
    pub fn line_height(mut self, line_height: f32) -> Self {
        self.line_height = Some(line_height);
        self
    }

    /// Set a specific span font weight (100-900)
    pub fn weight(mut self, weight: u16) -> Self {
        self.weight = Some(weight);
        self
    }

    /// Render the span in bold
    pub fn bold(mut self) -> Self {
        self.weight = Some(700);
        self
    }

    /// Render the span in italic
    pub fn italic(mut self) -> Self {
        self.italic = Some(true);
        self
    }
}

impl<'t> From<&'t str> for TextSpan<'t> {
    fn from(text: &'t str) -> Self {
        Self::new(text)
    }
}

impl<'t> From<(&'t str, Color)> for TextSpan<'t> {
    fn from((text, color): (&'t str, Color)) -> Self {
        Self::new(text).color(color)
    }
}

/// A builder for queuing text to the [`TextSystem`].
///
/// `text` is the first run; [`Self::span`] and [`Self::spans`] append styled runs
/// and [`Self::wrap`] sets a line width.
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
    /// Styled spans appended after `text`, in draw order
    spans: Vec<TextSpan<'t>>,
    /// Maximum line width in points, wrapping when exceeded
    wrap: Option<f32>,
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
    /// Physical pixels per view unit, for rasterizing glyphs sharp
    dpi: f32,
    /// View-to-window mapping used to convert clips
    view: ViewTransform,
    /// False when the builder only measured the text
    draw: bool,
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
        view: ViewTransform,
    ) -> Self {
        Self {
            renderer,
            batch,
            text,
            spans: Vec::new(),
            wrap: None,
            position: Vec2::new(10.0, 10.0),
            rect: None,
            size: 16.0,
            line_height: None,
            dpi: view.dpi(),
            view,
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
            draw: true,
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

    /// Append a styled span after the text, in draw order
    ///
    /// Accepts a [`TextSpan`], `&str` or `(&str, Color)`
    pub fn span<S>(mut self, span: S) -> Self
    where
        S: Into<TextSpan<'t>>,
    {
        self.spans.push(span.into());
        self
    }

    /// Append a group of styled spans after the text, in draw order
    pub fn spans<I>(mut self, spans: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<TextSpan<'t>>,
    {
        self.spans.extend(spans.into_iter().map(Into::into));
        self
    }

    /// Wrap lines wider than `width` points, at word boundaries where possible
    pub fn wrap(mut self, width: f32) -> Self {
        self.wrap = Some(width.max(0.0));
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

    /// Measures the text without drawing it, in logical points
    ///
    /// Uses the current font, size, weight, italic, line height and span styles.
    /// Consumes the builder so nothing is queued when it drops.
    pub fn measure(mut self) -> Vec2 {
        let scale = self.scale();
        let dpi = self.dpi.max(0.1);
        let run = self.run(scale, dpi, Vec2::ZERO, None, 0.0);
        let size = self.renderer.measure(&run);
        self.draw = false;
        Vec2::new(size[0], size[1])
    }

    fn scale(&self) -> f32 {
        match (self.space, self.scale_with_zoom) {
            (Space::World, true) => self.camera.zoom(),
            _ => 1.0,
        }
    }

    /// Builds the renderer run for this builder at the given placement
    fn run(
        &self,
        scale: f32,
        dpi: f32,
        position: Vec2,
        bounds: Option<[f32; 4]>,
        turn: f32,
    ) -> Run<'t> {
        let spans = self
            .spans
            .iter()
            .map(|span| {
                let color = span.color.unwrap_or(self.color);
                let size = span.size.unwrap_or(self.size);
                let line_height = span.line_height.or(self.line_height).unwrap_or(size * 1.2);
                RunSpan {
                    text: span.text,
                    color: color.to_rgba8(),
                    tint: color.components(),
                    family: span.family.unwrap_or(self.family),
                    size: size * scale,
                    line_height: line_height * scale,
                    weight: span.weight.unwrap_or(self.weight),
                    italic: span.italic.unwrap_or(self.italic),
                }
            })
            .collect();
        Run {
            text: self.text,
            spans,
            family: self.family,
            size: self.size * scale,
            line_height: self.line_height.unwrap_or(self.size * 1.2) * scale,
            weight: self.weight,
            italic: self.italic,
            color: self.color.to_rgba8(),
            tint: self.color.components(),
            position: [position.x, position.y],
            bounds,
            wrap: self.wrap,
            anchor: self.align.anchor(),
            turn,
            dpi,
        }
    }
}

impl Drop for TextBuilder<'_, '_> {
    fn drop(&mut self) {
        if !self.draw {
            return;
        }
        // glyphs are laid out in pixels, so world text is projected here
        let scale = self.scale();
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
            clip: self.clip.map(|rect| self.view.clip(rect)),
            space: Space::Screen,
            layer: self.layer,
            filter: self.filter,
        };

        let run = self.run(scale, dpi, position, bounds, turn);
        self.renderer.queue(self.batch, key, &run);
    }
}
