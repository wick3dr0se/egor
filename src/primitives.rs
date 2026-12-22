use crate::{color::Color, math::Rect};
use egor_render::{
    Space, Texture, TextureFilter,
    batch::{BatchKey, BatchList},
    instance::Instance,
    vertex::Vertex,
};
use glam::{Mat2, Vec2, vec2};
use lyon::{
    geom::euclid::Point2D,
    math::{Angle, Box2D, Point, point, vector},
    path::{
        Builder, FillRule as LyonFillRule, LineCap as LyonLineCap, LineJoin as LyonLineJoin, Path,
        Winding as LyonWinding,
    },
    tessellation::{
        FillOptions, FillTessellator, FillVertex, StrokeOptions, StrokeTessellator, StrokeVertex,
        geometry_builder::{BuffersBuilder, VertexBuffers},
    },
};

/// Per-corner radii for a rounded path rectangle, in logical points
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BorderRadii {
    pub top_left: f32,
    pub top_right: f32,
    pub bottom_left: f32,
    pub bottom_right: f32,
}

/// How a filled path decides what is inside
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FillRule {
    /// Alternate inside and outside on every crossing
    #[default]
    EvenOdd,
    /// Inside when the winding number is not zero
    NonZero,
}

/// How a stroked path joins two segments
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineJoin {
    /// Extend the edges until they meet, up to the miter limit
    #[default]
    Miter,
    /// Like miter, clipping the tip at the miter limit
    MiterClip,
    /// Round the corner
    Round,
    /// Cut the corner flat
    Bevel,
}

/// How a stroked path ends
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineCap {
    /// Stop at the endpoint
    #[default]
    Butt,
    /// Extend by half the stroke width
    Square,
    /// Extend by a half circle
    Round,
}

/// Direction closed path primitives are wound
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Winding {
    /// Positive winding
    #[default]
    Positive,
    /// Negative winding, for cutting holes under [`FillRule::NonZero`]
    Negative,
}

impl From<Winding> for LyonWinding {
    fn from(value: Winding) -> Self {
        match value {
            Winding::Positive => LyonWinding::Positive,
            Winding::Negative => LyonWinding::Negative,
        }
    }
}

impl From<FillRule> for LyonFillRule {
    fn from(value: FillRule) -> Self {
        match value {
            FillRule::EvenOdd => LyonFillRule::EvenOdd,
            FillRule::NonZero => LyonFillRule::NonZero,
        }
    }
}

impl From<LineJoin> for LyonLineJoin {
    fn from(value: LineJoin) -> Self {
        match value {
            LineJoin::Miter => LyonLineJoin::Miter,
            LineJoin::MiterClip => LyonLineJoin::MiterClip,
            LineJoin::Round => LyonLineJoin::Round,
            LineJoin::Bevel => LyonLineJoin::Bevel,
        }
    }
}

impl From<LineCap> for LyonLineCap {
    fn from(value: LineCap) -> Self {
        match value {
            LineCap::Butt => LyonLineCap::Butt,
            LineCap::Square => LyonLineCap::Square,
            LineCap::Round => LyonLineCap::Round,
        }
    }
}

const MIN_THICKNESS: f32 = 0.001;

/// The point a rectangle rotates around
#[derive(Clone, Copy, Default)]
pub enum Pivot {
    #[default]
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
    Center,
}

impl From<Pivot> for Vec2 {
    fn from(value: Pivot) -> Self {
        match value {
            Pivot::TopLeft => Vec2::NEG_ONE,
            Pivot::TopRight => Vec2::new(1., -1.),
            Pivot::BottomRight => Vec2::ONE,
            Pivot::BottomLeft => Vec2::new(-1., 1.),
            Pivot::Center => Vec2::ZERO,
        }
    }
}

/// Builder for (textured) rectangles, drawn on `Drop`
pub struct RectangleBuilder<'a> {
    batch: &'a mut BatchList,
    key: BatchKey,
    pivot: Vec2,
    position: Vec2,
    size: Vec2,
    angle: f32,
    color: Color,
    uvs: [f32; 4],
}

/// Builds a rectangle with configurable position, size, color, pivot, rotation, & texture
impl<'a> RectangleBuilder<'a> {
    /// Draw in screen space, ignoring the camera
    pub fn screen(mut self) -> Self {
        self.key.space = Space::Screen;
        self
    }

    /// Draw in world space, following the camera (the default)
    pub fn world(mut self) -> Self {
        self.key.space = Space::World;
        self
    }

    /// Draw on a layer, lower layers first
    pub fn layer(mut self, layer: i16) -> Self {
        self.key.layer = layer;
        self
    }

    pub(crate) fn new(batch: &'a mut BatchList, key: BatchKey) -> Self {
        Self {
            batch,
            key,
            pivot: Pivot::default().into(),
            position: Vec2::ZERO,
            size: vec2(64.0, 64.0),
            angle: 0.0,
            color: Color::WHITE,
            uvs: [0.0, 0.0, 1.0, 1.0],
        }
    }
    /// Sets the position & size from a [`Rect`].
    pub fn with(self, rect: &Rect) -> Self {
        self.at(rect.position).size(rect.size).pivot(Pivot::TopLeft)
    }
    /// Sets the pivot point of the rectangle as a ratio.  
    /// Defaults to the top-left corner [`Pivot::TopLeft`]  
    /// Pass pivots like [`Pivot::Center`], [`Pivot::BottomRight`] etc,  
    /// or pass a [`Vec2`] that will get scaled by the rectangle's size,  
    /// with the center being at [`Vec2::ZERO`] and top-left at [`Vec2::NEG_ONE`]  
    pub fn pivot(mut self, pivot: impl Into<Vec2>) -> Self {
        self.pivot = pivot.into();
        self
    }
    /// Sets the world-space position of the rectangle
    pub fn at(mut self, position: impl Into<Vec2>) -> Self {
        self.position = position.into();
        self
    }
    /// Sets the size of the rectangle
    pub fn size(mut self, size: Vec2) -> Self {
        self.size = size;
        self
    }
    /// Sets the color of the rectangle
    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }
    /// Sets angle (in radians) around the rectangle's pivot
    /// 0 radians points up (positive Y), increasing clockwise
    pub fn angle(mut self, angle: f32) -> Self {
        self.angle = angle + std::f32::consts::FRAC_PI_2;
        self
    }
    /// The texture this draw samples, or solid white without one
    ///
    /// Takes a `&Texture` or an `Option<&Texture>`, so an optional texture passes
    /// straight through; an offscreen target's `texture()` is one of these
    pub fn texture(mut self, texture: impl Into<Option<&'a Texture>>) -> Self {
        self.key.texture = texture.into().map(Texture::id);
        self
    }
    /// How the texture is sampled; nearest keeps pixels sharp, linear smooths them
    pub fn filter(mut self, filter: TextureFilter) -> Self {
        self.key.filter = filter;
        self
    }
    /// Custom UV coordinates as (u0, v0, u1, v1).
    /// Defaults to full texture coverage [0, 0, 1, 1]
    pub fn uv(mut self, coords: [f32; 4]) -> Self {
        self.uvs = coords;
        self
    }
}

impl Drop for RectangleBuilder<'_> {
    fn drop(&mut self) {
        let matrix = Mat2::from_angle(self.angle) * Mat2::from_diagonal(self.size);
        let center = self.position + matrix * self.pivot * -0.5;
        let color = self.color.components();

        self.batch.push_instance(
            Instance::new(matrix.to_cols_array(), center.to_array(), color, self.uvs),
            self.key,
        );
    }
}

/// Builder for polygons, triangles, circles, n-gons. Drawn on `Drop`
pub struct PolygonBuilder<'a> {
    batch: &'a mut BatchList,
    key: BatchKey,
    position: Vec2,
    rotation: f32,
    radius: f32,
    segments: usize,
    color: Color,
}

impl<'a> PolygonBuilder<'a> {
    /// Draw in screen space, ignoring the camera
    pub fn screen(mut self) -> Self {
        self.key.space = Space::Screen;
        self
    }

    /// Draw in world space, following the camera (the default)
    pub fn world(mut self) -> Self {
        self.key.space = Space::World;
        self
    }

    /// Draw on a layer, lower layers first
    pub fn layer(mut self, layer: i16) -> Self {
        self.key.layer = layer;
        self
    }

    pub(crate) fn new(batch: &'a mut BatchList, key: BatchKey) -> Self {
        Self {
            batch,
            key,
            position: Vec2::ZERO,
            rotation: 0.0,
            radius: 10.0,
            segments: 3,
            color: Color::WHITE,
        }
    }
    /// Sets the world-space position of the polygon
    pub fn at(mut self, pos: impl Into<Vec2>) -> Self {
        self.position = pos.into();
        self
    }
    /// Sets rotation in radians around the polygon's origin (default center)
    pub fn rotate(mut self, angle: f32) -> Self {
        self.rotation = angle;
        self
    }
    /// Set radius for a circle or regular n-gon
    pub fn radius(mut self, r: f32) -> Self {
        self.radius = r;
        self
    }
    /// Set number of segments for circles/n-gons
    pub fn segments(mut self, segments: usize) -> Self {
        self.segments = segments.max(3);
        self
    }
    /// Sets the color of the polygon
    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }
}

impl Drop for PolygonBuilder<'_> {
    fn drop(&mut self) {
        let r = self.radius;
        let points: Vec<Vec2> = (0..self.segments)
            .map(|i| {
                let t = i as f32 / self.segments as f32 * std::f32::consts::TAU;
                Vec2::new(t.cos(), t.sin()) * r
            })
            .collect();

        let rot = Mat2::from_angle(self.rotation);
        let center = self.position;
        let color = self.color.components();
        let vert_count = points.len();
        let idx_count = (points.len().saturating_sub(2)) * 3;

        if let Some((verts, indices, base)) = self.batch.allocate(vert_count, idx_count, self.key) {
            for (i, p) in points.iter().enumerate() {
                let world = rot * *p + center;
                verts[i] = Vertex::new(world.into(), color, [0.0, 0.0]);
            }

            for i in 0..points.len().saturating_sub(2) {
                let offset = i * 3;
                indices[offset] = base;
                indices[offset + 1] = base + (i as u16 + 1);
                indices[offset + 2] = base + (i as u16 + 2);
            }
        }
    }
}

/// Builder for stroked paths (polylines)
///
/// The points are stroked as one path on `Drop`, so corners and ends use the
/// configured join and cap styles.
pub struct PolylineBuilder<'a> {
    batch: &'a mut BatchList,
    key: BatchKey,
    position: Vec2,
    rotation: f32,
    points: Vec<Vec2>,
    thickness: f32,
    color: Color,
    closed: bool,
    line_join: LineJoin,
    start_cap: LineCap,
    end_cap: LineCap,
    miter_limit: f32,
    tolerance: f32,
}

impl<'a> PolylineBuilder<'a> {
    /// Draw in screen space, ignoring the camera
    pub fn screen(mut self) -> Self {
        self.key.space = Space::Screen;
        self
    }

    /// Draw in world space, following the camera (the default)
    pub fn world(mut self) -> Self {
        self.key.space = Space::World;
        self
    }

    /// Draw on a layer, lower layers first
    pub fn layer(mut self, layer: i16) -> Self {
        self.key.layer = layer;
        self
    }

    pub(crate) fn new(batch: &'a mut BatchList, key: BatchKey) -> Self {
        Self {
            batch,
            key,
            position: Vec2::ZERO,
            rotation: 0.0,
            points: vec![vec2(0.0, 0.0), vec2(10.0, 0.0)],
            thickness: 1.0,
            color: Color::WHITE,
            closed: false,
            line_join: LineJoin::Miter,
            start_cap: LineCap::Butt,
            end_cap: LineCap::Butt,
            miter_limit: 4.0,
            tolerance: 0.1,
        }
    }
    /// Sets the world-space position of the polyline
    pub fn at(mut self, pos: impl Into<Vec2>) -> Self {
        self.position = pos.into();
        self
    }
    /// Sets rotation in radians around the polyline origin
    pub fn rotate(mut self, angle: f32) -> Self {
        self.rotation = angle;
        self
    }
    /// Sets the points of the polyline
    /// At least two points are required to generate geometry
    pub fn points(mut self, pts: &[Vec2]) -> Self {
        self.points.clear();
        self.points.extend_from_slice(pts);
        self
    }
    /// Sets the stroke thickness in world units
    pub fn thickness(mut self, t: f32) -> Self {
        self.thickness = t.max(MIN_THICKNESS);
        self
    }
    /// Sets the color of the polyline
    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }
    /// When enabled, the last point is connected back to the first
    pub fn closed(mut self, closed: bool) -> Self {
        self.closed = closed;
        self
    }
    /// Sets how corners join
    pub fn line_join(mut self, join: LineJoin) -> Self {
        self.line_join = join;
        self
    }
    /// Sets both stroke caps
    pub fn line_cap(mut self, cap: LineCap) -> Self {
        self.start_cap = cap;
        self.end_cap = cap;
        self
    }
    /// Sets the start cap
    pub fn start_cap(mut self, cap: LineCap) -> Self {
        self.start_cap = cap;
        self
    }
    /// Sets the end cap
    pub fn end_cap(mut self, cap: LineCap) -> Self {
        self.end_cap = cap;
        self
    }
    /// Sets the miter limit, clamped to at least 1
    pub fn miter_limit(mut self, limit: f32) -> Self {
        self.miter_limit = if limit.is_finite() {
            limit.max(1.0)
        } else {
            4.0
        };
        self
    }
    /// Sets the curve flattening tolerance in world units
    pub fn tolerance(mut self, tolerance: f32) -> Self {
        self.tolerance = if tolerance.is_finite() && tolerance > 0.0 {
            tolerance
        } else {
            0.1
        };
        self
    }
}

impl Drop for PolylineBuilder<'_> {
    fn drop(&mut self) {
        if self.points.len() < 2 {
            return;
        }

        let mut builder = Path::builder();
        builder.begin(point(self.points[0].x, self.points[0].y));
        for p in &self.points[1..] {
            builder.line_to(point(p.x, p.y));
        }
        builder.end(self.closed);
        let path = builder.build();

        let options = StrokeOptions::default()
            .with_line_width(self.thickness)
            .with_tolerance(self.tolerance)
            .with_line_join(self.line_join.into())
            .with_start_cap(self.start_cap.into())
            .with_end_cap(self.end_cap.into())
            .with_miter_limit(self.miter_limit);
        let color = self.color.components();
        let mut geometry: VertexBuffers<Vertex, u16> = VertexBuffers::new();
        if let Err(error) = StrokeTessellator::new().tessellate_path(
            &path,
            &options,
            &mut BuffersBuilder::new(&mut geometry, |vertex: StrokeVertex| {
                let [x, y] = vertex.position().to_array();
                Vertex::new([x, y], color, [0.0, 0.0])
            }),
        ) {
            eprintln!("polyline tessellation failed: {error:?}");
            return;
        }

        let rot = Mat2::from_angle(self.rotation);
        let vert_count = geometry.vertices.len();
        let idx_count = geometry.indices.len();
        if let Some((verts, indices, base)) = self.batch.allocate(vert_count, idx_count, self.key) {
            for (vi, mut vo) in geometry.vertices.into_iter().enumerate() {
                let p: Vec2 = vo.position.into();
                vo.position = (rot * p + self.position).to_array();
                verts[vi] = vo;
            }
            for (i, idx) in indices.iter_mut().enumerate().take(idx_count) {
                *idx = base + geometry.indices[i];
            }
        }
    }
}

/// Builder for constructing and submitting a vector path
///
/// Internally this wraps a `lyon::path::Builder` and records path commands
/// (`begin`, `line_to`, `quad_to`, etc). On drop:
///
/// - Any open subpath is automatically ended (non-closed).
/// - The path is tessellated (fill and/or stroke).
/// - World transform (scale → rotation → translation) is applied.
/// - Final vertices/indices are written into the batch.
///
/// `begin()` ends any open subpath first; `end()` and `close()` do nothing with none open.
/// Closed shapes end an open subpath first.
pub struct PathBuilder<'a> {
    batch: &'a mut BatchList,
    key: BatchKey,
    position: Vec2,
    rotation: f32,
    scale: Vec2,
    thickness: f32,
    stroke_color: Option<Color>,
    fill_color: Option<Color>,
    fill_rule: FillRule,
    tolerance: f32,
    handle_intersections: bool,
    line_join: LineJoin,
    start_cap: LineCap,
    end_cap: LineCap,
    miter_limit: f32,
    winding: Winding,
    path_open: bool,
    builder: Builder,
}

impl<'a> PathBuilder<'a> {
    /// Draw in screen space, ignoring the camera
    pub fn screen(mut self) -> Self {
        self.key.space = Space::Screen;
        self
    }

    /// Draw in world space, following the camera (the default)
    pub fn world(mut self) -> Self {
        self.key.space = Space::World;
        self
    }

    /// Draw on a layer, lower layers first
    pub fn layer(mut self, layer: i16) -> Self {
        self.key.layer = layer;
        self
    }

    pub(crate) fn new(batch: &'a mut BatchList, key: BatchKey) -> Self {
        Self {
            batch,
            key,
            position: Vec2::ZERO,
            rotation: 0.0,
            scale: Vec2::ONE,
            thickness: 1.0,
            stroke_color: None,
            fill_color: None,
            fill_rule: FillRule::EvenOdd,
            tolerance: 0.1,
            handle_intersections: true,
            line_join: LineJoin::Miter,
            start_cap: LineCap::Butt,
            end_cap: LineCap::Butt,
            miter_limit: 4.0,
            winding: Winding::Positive,
            path_open: false,
            builder: Path::builder(),
        }
    }

    /// Sets the world-space translation of the path
    pub fn at(mut self, pos: impl Into<Vec2>) -> Self {
        self.position = pos.into();
        self
    }
    /// Sets rotation in radians around the local origin (0,0)
    pub fn rotate(mut self, angle: f32) -> Self {
        self.rotation = angle;
        self
    }
    /// Sets the scale of the path
    ///
    /// Applied to tessellated geometry, so stroke width and round corners scale with it.
    pub fn scale(mut self, scale: Vec2) -> Self {
        self.scale = scale;
        self
    }
    /// Sets the stroke thickness in world units
    pub fn thickness(mut self, t: f32) -> Self {
        self.thickness = t.max(MIN_THICKNESS);
        self
    }
    /// Sets the stroke color of the path
    pub fn stroke_color(mut self, color: Color) -> Self {
        self.stroke_color = Some(color);
        self
    }
    /// Sets the fill color for the path
    pub fn fill_color(mut self, color: Color) -> Self {
        self.fill_color = Some(color);
        self
    }
    /// Sets how overlapping fill regions combine
    pub fn fill_rule(mut self, rule: FillRule) -> Self {
        self.fill_rule = rule;
        self
    }
    /// Sets the flattening tolerance in world units, for fill and stroke
    ///
    /// The path's scale is compensated so the world-space error stays near this value.
    pub fn tolerance(mut self, tolerance: f32) -> Self {
        self.tolerance = if tolerance.is_finite() && tolerance > 0.0 {
            tolerance
        } else {
            0.1
        };
        self
    }
    /// Whether fills resolve self-intersections; false is faster but needs simple paths
    pub fn handle_intersections(mut self, handle: bool) -> Self {
        self.handle_intersections = handle;
        self
    }
    /// Sets how stroke corners join
    pub fn line_join(mut self, join: LineJoin) -> Self {
        self.line_join = join;
        self
    }
    /// Sets both stroke caps
    pub fn line_cap(mut self, cap: LineCap) -> Self {
        self.start_cap = cap;
        self.end_cap = cap;
        self
    }
    /// Sets the start cap
    pub fn start_cap(mut self, cap: LineCap) -> Self {
        self.start_cap = cap;
        self
    }
    /// Sets the end cap
    pub fn end_cap(mut self, cap: LineCap) -> Self {
        self.end_cap = cap;
        self
    }
    /// Sets the miter limit, clamped to at least 1
    pub fn miter_limit(mut self, limit: f32) -> Self {
        self.miter_limit = if limit.is_finite() {
            limit.max(1.0)
        } else {
            4.0
        };
        self
    }
    /// Sets the winding direction of closed primitives added after this call
    pub fn winding(mut self, winding: Winding) -> Self {
        self.winding = winding;
        self
    }

    /// Ends an open subpath before another subpath or closed shape is added
    fn finish(&mut self, close: bool) {
        if self.path_open {
            self.builder.end(close);
            self.path_open = false;
        }
    }

    /// Ends any open subpath, then begins a new subpath at the given local coordinate.
    /// Must be called before any `line_to`/`quad_to`/`cubic_to` commands.
    pub fn begin(mut self, p: Vec2) -> Self {
        self.finish(false);
        self.builder.begin(point(p.x, p.y));
        self.path_open = true;
        self
    }
    /// Adds a straight line to the current subpath.
    /// `begin()` must have been called first
    pub fn line_to(mut self, p: Vec2) -> Self {
        assert!(self.path_open, "line_to requires begin()");
        self.builder.line_to(point(p.x, p.y));
        self
    }
    /// Adds a quadratic bezier curve to the current subpath.
    /// `ctrl` is the control point, `to` is the end point.
    /// Requires an open subpath (`begin()` called)
    pub fn quad_to(mut self, ctrl: Vec2, to: Vec2) -> Self {
        assert!(self.path_open, "quad_to requires begin()");
        self.builder
            .quadratic_bezier_to(point(ctrl.x, ctrl.y), point(to.x, to.y));
        self
    }
    /// Adds a cubic bezier curve to the current subpath.
    /// `c1` and `c2` are control points, `to` is the end point.
    /// Requires an open subpath (`begin()` called)
    pub fn cubic_to(mut self, c1: Vec2, c2: Vec2, to: Vec2) -> Self {
        assert!(self.path_open, "cubic_to requires begin()");
        self.builder
            .cubic_bezier_to(point(c1.x, c1.y), point(c2.x, c2.y), point(to.x, to.y));
        self
    }
    /// Closes the current subpath and marks it as closed.
    /// Does nothing when no subpath is open.
    pub fn close(mut self) -> Self {
        self.finish(true);
        self
    }

    /// Ends the current subpath without closing it.
    /// Does nothing when no subpath is open.
    pub fn end(mut self) -> Self {
        self.finish(false);
        self
    }

    /// Adds a rectangle to the path
    pub fn rect(mut self, size: Vec2) -> Self {
        self.finish(false);
        self.builder.add_rectangle(
            &Box2D::new(Point2D::new(0.0, 0.0), Point2D::new(size.x, size.y)),
            self.winding.into(),
        );
        self
    }
    /// Adds a rounded rectangle to the path, optionally specifying per-corner radii
    pub fn round_rect(mut self, size: Vec2, radii: Option<BorderRadii>) -> Self {
        self.finish(false);
        let rect = Box2D::new(Point2D::new(0.0, 0.0), Point2D::new(size.x, size.y));
        let radii = radii.unwrap_or_default();
        let corners = lyon::path::builder::BorderRadii {
            top_left: radii.top_left,
            top_right: radii.top_right,
            bottom_left: radii.bottom_left,
            bottom_right: radii.bottom_right,
        };

        self.builder
            .add_rounded_rectangle(&rect, &corners, self.winding.into());

        self
    }
    /// Adds a circle to the path
    pub fn circle(mut self, radius: f32) -> Self {
        self.finish(false);
        self.builder
            .add_circle(Point::new(0.0, 0.0), radius, self.winding.into());
        self
    }
    /// Adds an ellipse centered at the local origin
    pub fn ellipse(mut self, radii: impl Into<Vec2>) -> Self {
        self.finish(false);
        let radii = radii.into();
        self.builder.add_ellipse(
            Point::new(0.0, 0.0),
            vector(radii.x, radii.y),
            Angle::radians(0.0),
            self.winding.into(),
        );
        self
    }
}

impl Drop for PathBuilder<'_> {
    fn drop(&mut self) {
        self.finish(false);
        let path = std::mem::take(&mut self.builder).build();
        let scale = self.scale.x.abs().max(self.scale.y.abs()).max(1e-5);
        let tolerance = self.tolerance / scale;
        let mut geometry: VertexBuffers<Vertex, u16> = VertexBuffers::new();

        if let Some(fill_color) = self.fill_color {
            let options = FillOptions::default()
                .with_tolerance(tolerance)
                .with_fill_rule(self.fill_rule.into())
                .with_intersections(self.handle_intersections);
            let start_v = geometry.vertices.len();
            let start_i = geometry.indices.len();
            if let Err(error) = FillTessellator::new().tessellate_path(
                &path,
                &options,
                &mut BuffersBuilder::new(&mut geometry, |vertex: FillVertex| {
                    let [x, y] = vertex.position().to_array();
                    Vertex::new([x, y], fill_color.components(), [0.0, 0.0])
                }),
            ) {
                geometry.vertices.truncate(start_v);
                geometry.indices.truncate(start_i);
                eprintln!("path fill tessellation failed: {error:?}");
            }
        }

        if let Some(stroke_color) = self.stroke_color {
            let options = StrokeOptions::default()
                .with_line_width(self.thickness)
                .with_tolerance(tolerance)
                .with_line_join(self.line_join.into())
                .with_start_cap(self.start_cap.into())
                .with_end_cap(self.end_cap.into())
                .with_miter_limit(self.miter_limit);
            let start_v = geometry.vertices.len();
            let start_i = geometry.indices.len();
            if let Err(error) = StrokeTessellator::new().tessellate_path(
                &path,
                &options,
                &mut BuffersBuilder::new(&mut geometry, |vertex: StrokeVertex| {
                    let [x, y] = vertex.position().to_array();
                    Vertex::new([x, y], stroke_color.components(), [0.0, 0.0])
                }),
            ) {
                geometry.vertices.truncate(start_v);
                geometry.indices.truncate(start_i);
                eprintln!("path stroke tessellation failed: {error:?}");
            }
        }

        let rot = Mat2::from_angle(self.rotation);
        let vert_count = geometry.vertices.len();
        let idx_count = geometry.indices.len();

        if let Some((verts, indices, base)) = self.batch.allocate(vert_count, idx_count, self.key) {
            for (vi, mut vo) in geometry.vertices.into_iter().enumerate() {
                let mut p: Vec2 = vo.position.into();
                p = rot * (self.scale * p) + self.position;
                vo.position = p.to_array();
                verts[vi] = vo;
            }
            for (i, idx) in indices.iter_mut().enumerate().take(idx_count) {
                *idx = base + geometry.indices[i];
            }
        } else if vert_count > 0 {
            eprintln!("path geometry dropped: batch limits exceeded");
        }
    }
}
