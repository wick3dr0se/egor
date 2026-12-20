use std::collections::HashMap;

use cosmic_text::{
    Attrs, Buffer, CacheKey, Family, FontSystem, Metrics, Shaping, Style, SwashCache, SwashContent,
    SwashImage, Weight, Wrap,
};

use crate::{
    Renderer, Space, Texture, TextureId, TextureRegion,
    batch::{BatchKey, BatchList},
    instance::Instance,
};

/// Side length of the square glyph atlas, in pixels
const ATLAS_SIZE: u32 = 2048;
/// Keeps neighbours from bleeding into each other when the atlas is filtered
const ATLAS_PAD: u32 = 1;
const MAX_POOLED_BUFFERS: usize = 64;

/// Where a glyph sits in the atlas, & the pixels it covers around the pen
#[derive(Clone, Copy)]
struct GlyphSlot {
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    uv: [f32; 4],
}

/// Glyphs live in one RGBA texture: white pixels, coverage in alpha, so text
/// draws through the same pipeline & shader as any other textured quad
struct GlyphAtlas {
    /// Absent until the first glyph, so an app that draws no text allocates nothing
    texture: Option<Texture>,
    pixels: Vec<u8>,
    /// Shelf packer: current pen & the height of the shelf it is filling
    x: u32,
    y: u32,
    row: u32,
    slots: HashMap<CacheKey, GlyphSlot>,
    /// Box touched since the last upload, as (x0, y0, x1, y1)
    dirty: Option<(u32, u32, u32, u32)>,
}

/// Grow a box to include another box
fn expand(
    area: Option<(u32, u32, u32, u32)>,
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
) -> Option<(u32, u32, u32, u32)> {
    Some(match area {
        Some((ax0, ay0, ax1, ay1)) => (ax0.min(x0), ay0.min(y0), ax1.max(x1), ay1.max(y1)),
        None => (x0, y0, x1, y1),
    })
}

impl GlyphAtlas {
    fn new() -> Self {
        Self {
            texture: None,
            pixels: Vec::new(),
            x: 0,
            y: 0,
            row: 0,
            slots: HashMap::new(),
            dirty: None,
        }
    }

    /// Create the atlas on the first glyph & return its texture id
    fn ensure(&mut self, renderer: &mut Renderer) -> TextureId {
        if let Some(texture) = &self.texture {
            return texture.id();
        }

        self.pixels = vec![0; (ATLAS_SIZE * ATLAS_SIZE * 4) as usize];
        // sampled at raster size; mips would cost memory and regen on every glyph flush
        let texture = renderer.add_texture_raw_unmipmapped(ATLAS_SIZE, ATLAS_SIZE, &self.pixels);
        let id = texture.id();
        self.texture = Some(texture);
        id
    }

    /// Reserve a spot, dropping down a shelf when the row is full
    fn allocate(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        if width > ATLAS_SIZE || height > ATLAS_SIZE {
            return None;
        }

        if self.x + width > ATLAS_SIZE {
            self.x = 0;
            self.y += self.row + ATLAS_PAD;
            self.row = 0;
        }

        if self.y + height > ATLAS_SIZE {
            // out of room: start over, the cache refills as text is queued
            self.slots.clear();
            self.x = 0;
            self.y = 0;
            self.row = 0;
        }

        let origin = (self.x, self.y);
        self.x += width + ATLAS_PAD;
        self.row = self.row.max(height);
        Some(origin)
    }

    /// Rasterize a glyph into the atlas, returning where it landed
    fn insert(&mut self, cache_key: CacheKey, image: &SwashImage) -> Option<GlyphSlot> {
        let (width, height) = (image.placement.width, image.placement.height);
        if width == 0 || height == 0 {
            return None;
        }

        let (x, y) = self.allocate(width, height)?;
        let channels = match image.content {
            SwashContent::Color => 4,
            _ => 1,
        };

        for row in 0..height {
            for col in 0..width {
                let src = ((row * width + col) as usize) * channels;
                let dst = ((((y + row) * ATLAS_SIZE) + x + col) * 4) as usize;

                if image.content == SwashContent::Color {
                    self.pixels[dst..dst + 4].copy_from_slice(&image.data[src..src + 4]);
                    continue;
                }

                // a subpixel mask carries a channel per subpixel, green reads best
                let coverage = match image.content {
                    SwashContent::SubpixelMask => image.data[src + 1],
                    _ => image.data[src],
                };
                self.pixels[dst..dst + 4].copy_from_slice(&[255, 255, 255, coverage]);
            }
        }

        self.dirty = expand(self.dirty, x, y, x + width, y + height);

        let slot = GlyphSlot {
            left: image.placement.left,
            top: image.placement.top,
            width,
            height,
            uv: [
                x as f32 / ATLAS_SIZE as f32,
                y as f32 / ATLAS_SIZE as f32,
                (x + width) as f32 / ATLAS_SIZE as f32,
                (y + height) as f32 / ATLAS_SIZE as f32,
            ],
        };
        self.slots.insert(cache_key, slot);
        Some(slot)
    }

    /// Upload the touched box, packed row by row
    fn flush(&mut self, renderer: &mut Renderer) {
        let Some(id) = self.texture.as_ref().map(Texture::id) else {
            return;
        };

        if let Some((x, y, w, h, data)) = self.take_region() {
            let region = TextureRegion {
                x,
                y,
                width: w,
                height: h,
            };
            renderer.write_texture_region(id, region, &data);
        }
    }

    /// Take the box touched since the last upload, packed for one write
    fn take_region(&mut self) -> Option<(u32, u32, u32, u32, Vec<u8>)> {
        let (x0, y0, x1, y1) = self.dirty.take()?;
        let (w, h) = (x1 - x0, y1 - y0);
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for row in y0..y1 {
            let start = ((row * ATLAS_SIZE + x0) * 4) as usize;
            data.extend_from_slice(&self.pixels[start..start + (w * 4) as usize]);
        }
        Some((x0, y0, w, h, data))
    }
}

/// Shapes text & turns it into glyph quads in the caller's batch
pub struct TextSystem {
    font_system: FontSystem,
    swash_cache: SwashCache,
    atlas: GlyphAtlas,
    buffer_pool: Vec<Buffer>,
}

/// A styled span inside a rich text run
pub struct RunSpan<'t> {
    pub text: &'t str,
    /// Color cosmic-text records for the span, in sRGB
    pub color: [u8; 4],
    /// Tint multiplied into each glyph, linear
    pub tint: [f32; 4],
    /// Font family name used for matching
    pub family: &'t str,
    /// Point size, already scaled for the space it is drawn in
    pub size: f32,
    /// Line height in points, already scaled for the space it is drawn in
    pub line_height: f32,
    pub weight: u16,
    pub italic: bool,
}

/// One run of text to shape, in the units the caller draws in
pub struct Run<'t> {
    pub text: &'t str,
    /// Colored spans appended after `text`, in draw order
    pub spans: Vec<RunSpan<'t>>,
    pub family: &'t str,
    /// Point size, already scaled for the space it is drawn in
    pub size: f32,
    pub line_height: f32,
    pub weight: u16,
    pub italic: bool,
    /// Color cosmic-text records for the run, in sRGB
    pub color: [u8; 4],
    /// Tint multiplied into each glyph, linear
    pub tint: [f32; 4],
    /// Where the text box starts, in points, unless `bounds` is set
    pub position: [f32; 2],
    /// Box the text is anchored inside, as x, y, width, height in points
    pub bounds: Option<[f32; 4]>,
    /// Maximum line width in points, wrapping when exceeded
    pub wrap: Option<f32>,
    /// Point inside the text box `position` refers to, from 0 to 1
    pub anchor: [f32; 2],
    /// Rotation around the position, in radians
    pub turn: f32,
    /// Physical pixels per point
    pub dpi: f32,
}

/// Build the cosmic-text attributes for one styled run
fn attrs<'a>(
    family: &'a str,
    color: [u8; 4],
    weight: u16,
    italic: bool,
    metadata: usize,
) -> Attrs<'a> {
    Attrs::new()
        .family(Family::Name(family))
        .color(cosmic_text::Color::rgba(
            color[0], color[1], color[2], color[3],
        ))
        .weight(Weight(weight))
        .style(if italic { Style::Italic } else { Style::Normal })
        .metadata(metadata)
}

impl Default for TextSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl TextSystem {
    pub fn new() -> Self {
        let mut font_system = FontSystem::new();
        // system fonts vary by machine & are absent on wasm, so embed one
        font_system
            .db_mut()
            .load_font_data(include_bytes!("inter-v19-latin-regular.ttf").to_vec());

        Self {
            font_system,
            swash_cache: SwashCache::new(),
            atlas: GlyphAtlas::new(),
            buffer_pool: Vec::new(),
        }
    }

    pub fn load_font_bytes(&mut self, bytes: &[u8]) -> Option<String> {
        self.font_system.db_mut().load_font_data(bytes.to_vec());
        let face = self.font_system.db().faces().last()?;
        let family = face.families.first()?.0.clone();
        Some(family)
    }

    /// Create the glyph atlas on first use
    pub fn ensure_atlas(&mut self, renderer: &mut Renderer) {
        self.atlas.ensure(renderer);
    }

    /// Upload any glyphs rasterized since the last call
    pub fn flush(&mut self, renderer: &mut Renderer) {
        self.atlas.flush(renderer);
    }

    /// Shapes `run` and queues a quad per glyph into `batch`
    ///
    /// Sizes and positions arrive in points and the glyphs are laid out in pixels,
    /// so the quads come back in points and draw through the screen matrix
    pub fn queue(&mut self, batch: &mut BatchList, mut key: BatchKey, run: &Run<'_>) {
        let Some(texture) = self.atlas.texture.as_ref().map(Texture::id) else {
            return;
        };
        key.texture = Some(texture);
        key.space = Space::Screen;

        let dpi = run.dpi.max(0.1);
        let (sin, cos) = run.turn.sin_cos();
        let spin = |v: [f32; 2]| [cos * v[0] - sin * v[1], sin * v[0] + cos * v[1]];

        let (buffer, [text_w, text_h]) = self.shape(run);

        // the anchor names a point in the text box; inside a box it takes up what is left over
        let origin = match run.bounds {
            Some([x, y, w, h]) => [
                x + (w - text_w) * run.anchor[0],
                y + (h - text_h) * run.anchor[1],
            ],
            None => {
                let offset = spin([-text_w * run.anchor[0], -text_h * run.anchor[1]]);
                [run.position[0] + offset[0], run.position[1] + offset[1]]
            }
        };

        let TextSystem {
            font_system,
            swash_cache,
            atlas,
            ..
        } = self;

        for layout in buffer.layout_runs() {
            for glyph in layout.glyphs.iter() {
                let physical = glyph.physical((origin[0] * dpi, origin[1] * dpi), 1.0);

                let slot = match atlas.slots.get(&physical.cache_key).copied() {
                    Some(slot) => slot,
                    None => {
                        let Some(image) = swash_cache
                            .get_image(font_system, physical.cache_key)
                            .as_ref()
                        else {
                            continue;
                        };
                        match atlas.insert(physical.cache_key, image) {
                            Some(slot) => slot,
                            None => continue,
                        }
                    }
                };

                let (w, h) = (slot.width as f32 / dpi, slot.height as f32 / dpi);
                // the glyph's box starts at the pen, offset by its placement
                let x = (physical.x + slot.left) as f32 / dpi;
                let y = (layout.line_y.round() + physical.y as f32 - slot.top as f32) / dpi;

                // place the glyph, then rotate it around the text position
                let placed = spin([x - origin[0], y - origin[1]]);
                let center = spin([w * 0.5, h * 0.5]);
                let placed = [origin[0] + placed[0], origin[1] + placed[1]];

                let tint = if glyph.metadata == 0 {
                    run.tint
                } else {
                    run.spans
                        .get(glyph.metadata - 1)
                        .map_or(run.tint, |span| span.tint)
                };
                batch.push_instance(
                    Instance::new(
                        [cos * w, sin * w, -sin * h, cos * h],
                        [placed[0] + center[0], placed[1] + center[1]],
                        tint,
                        slot.uv,
                    ),
                    key,
                );
            }
        }

        self.recycle(buffer);
    }

    /// Measures the shaped text size in logical points without drawing it
    pub fn measure(&mut self, run: &Run<'_>) -> [f32; 2] {
        let (buffer, size) = self.shape(run);
        self.recycle(buffer);
        size
    }

    /// Shapes a run and returns its buffer with its width and height in points
    fn shape(&mut self, run: &Run<'_>) -> (Buffer, [f32; 2]) {
        let dpi = run.dpi.max(0.1);
        let mut buffer = self.take_buffer(Metrics::new(run.size * dpi, run.line_height * dpi));
        if run.spans.is_empty() {
            let base = attrs(run.family, run.color, run.weight, run.italic, 0);
            buffer.set_text(&mut self.font_system, run.text, &base, Shaping::Basic);
        } else {
            let spans = std::iter::once((
                run.text,
                attrs(run.family, run.color, run.weight, run.italic, 0),
            ))
            .chain(run.spans.iter().enumerate().map(|(i, span)| {
                let attrs = attrs(span.family, span.color, span.weight, span.italic, i + 1)
                    .metrics(Metrics::new(span.size * dpi, span.line_height * dpi));
                (span.text, attrs)
            }));
            let base = attrs(run.family, run.color, run.weight, run.italic, 0);
            buffer.set_rich_text(&mut self.font_system, spans, &base, Shaping::Basic, None);
        }
        buffer.set_size(
            &mut self.font_system,
            run.wrap.map(|width| width * dpi),
            None,
        );
        buffer.set_wrap(
            &mut self.font_system,
            if run.wrap.is_some() {
                Wrap::WordOrGlyph
            } else {
                Wrap::None
            },
        );
        buffer.shape_until_scroll(&mut self.font_system, false);

        let mut text_w: f32 = 0.0;
        let mut text_h: f32 = 0.0;
        for layout in buffer.layout_runs() {
            text_w = text_w.max(layout.line_w);
            text_h += layout.line_height;
        }
        (buffer, [text_w / dpi, text_h / dpi])
    }

    fn recycle(&mut self, buffer: Buffer) {
        if self.buffer_pool.len() < MAX_POOLED_BUFFERS {
            self.buffer_pool.push(buffer);
        }
    }

    /// Takes a buffer from the pool, or creates a new one with the given metrics
    fn take_buffer(&mut self, metrics: Metrics) -> Buffer {
        if let Some(mut buffer) = self.buffer_pool.pop() {
            buffer.set_metrics(&mut self.font_system, metrics);
            buffer
        } else {
            Buffer::new(&mut self.font_system, metrics)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atlas() -> GlyphAtlas {
        GlyphAtlas {
            texture: None,
            pixels: vec![0; (ATLAS_SIZE * ATLAS_SIZE * 4) as usize],
            x: 0,
            y: 0,
            row: 0,
            slots: HashMap::new(),
            dirty: None,
        }
    }

    #[test]
    fn region_covers_every_touched_glyph() {
        let mut atlas = atlas();
        atlas.dirty = expand(atlas.dirty, 10, 20, 20, 30);
        atlas.dirty = expand(atlas.dirty, 5, 40, 8, 44);

        let (x, y, w, h, data) = atlas.take_region().unwrap();
        assert_eq!((x, y, w, h), (5, 20, 15, 24));
        assert_eq!(data.len(), (w * h * 4) as usize);
        assert!(atlas.take_region().is_none(), "the box is taken once");
    }

    #[test]
    fn region_packs_rows_without_the_atlas_stride() {
        let mut atlas = atlas();
        for (x, y, px) in [(1, 1, [1, 1, 1, 1]), (1, 2, [2, 2, 2, 2])] {
            let i = ((y * ATLAS_SIZE + x) * 4) as usize;
            atlas.pixels[i..i + 4].copy_from_slice(&px);
        }
        atlas.dirty = expand(atlas.dirty, 1, 1, 2, 3);

        let (x, y, w, h, data) = atlas.take_region().unwrap();
        assert_eq!((x, y, w, h), (1, 1, 1, 2));
        assert_eq!(data, vec![1, 1, 1, 1, 2, 2, 2, 2]);
    }
}
