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
    math::{Box2D, Point, point},
    path::{Builder, Path, Winding},
    tessellation::{
        FillTessellator, FillVertex, StrokeOptions, StrokeTessellator, StrokeVertex,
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
/// Expands each line segment into quad (triangle) geometry on `Drop`
pub struct PolylineBuilder<'a> {
    batch: &'a mut BatchList,
    key: BatchKey,
    position: Vec2,
    rotation: f32,
    points: Vec<Vec2>,
    thickness: f32,
    color: Color,
    closed: bool,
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
}

impl Drop for PolylineBuilder<'_> {
    fn drop(&mut self) {
        let n = self.points.len();
        if n < 2 {
            return;
        }

        let rot = Mat2::from_angle(self.rotation);
        let color = self.color.components();
        let segments = if self.closed { n } else { n - 1 };
        let vert_count = segments * 4;
        let idx_count = segments * 6;

        if let Some((verts, indices, mut base)) =
            self.batch.allocate(vert_count, idx_count, self.key)
        {
            let mut vi = 0;
            let mut ii = 0;

            for s in 0..segments {
                let a = self.points[s];
                let b = self.points[(s + 1) % n]; // wraps if closed

                let dir = (b - a).normalize();
                let nrm = vec2(-dir.y, dir.x) * (self.thickness * 0.5);

                let p = [
                    rot * (a + nrm) + self.position,
                    rot * (a - nrm) + self.position,
                    rot * (b - nrm) + self.position,
                    rot * (b + nrm) + self.position,
                ];

                for &pos in &p {
                    verts[vi] = Vertex::new(pos.into(), color, [0.0, 0.0]);
                    vi += 1;
                }

                indices[ii..ii + 6].copy_from_slice(&[
                    base,
                    base + 1,
                    base + 2,
                    base + 2,
                    base + 3,
                    base,
                ]);
                ii += 6;
                base += 4;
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
            Winding::Positive,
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
            .add_rounded_rectangle(&rect, &corners, Winding::Positive);

        self
    }
    /// Adds a circle to the path
    pub fn circle(mut self, radius: f32) -> Self {
        self.finish(false);
        self.builder
            .add_circle(Point::new(0.0, 0.0), radius, Winding::Positive);
        self
    }
}

impl Drop for PathBuilder<'_> {
    fn drop(&mut self) {
        self.finish(false);
        let path = std::mem::take(&mut self.builder).build();
        let mut geometry: VertexBuffers<Vertex, u16> = VertexBuffers::new();

        if let Some(fill_color) = self.fill_color {
            FillTessellator::new()
                .tessellate_path(
                    &path,
                    &Default::default(),
                    &mut BuffersBuilder::new(&mut geometry, |vertex: FillVertex| {
                        let [x, y] = vertex.position().to_array();
                        Vertex::new([x, y], fill_color.components(), [0.0, 0.0])
                    }),
                )
                .unwrap();
        }

        if let Some(stroke_color) = self.stroke_color {
            StrokeTessellator::new()
                .tessellate_path(
                    &path,
                    &StrokeOptions::default().with_line_width(self.thickness),
                    &mut BuffersBuilder::new(&mut geometry, |vertex: StrokeVertex| {
                        let [x, y] = vertex.position().to_array();
                        Vertex::new([x, y], stroke_color.components(), [0.0, 0.0])
                    }),
                )
                .unwrap();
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
        }
    }
}
