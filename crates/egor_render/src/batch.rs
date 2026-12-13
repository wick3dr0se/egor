use wgpu::{
    Buffer, BufferDescriptor, BufferUsages, COPY_BUFFER_ALIGNMENT, Device, IndexFormat, Queue,
    RenderPass,
};

use crate::pipeline::ShaderId;
use crate::texture::{TextureFilter, TextureId};
use crate::{ClipRect, Renderer, Space, instance::Instance, vertex::Vertex};

/// What separates one batch from another: draws sharing all of it merge
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct BatchKey {
    pub texture: Option<TextureId>,
    pub shader: Option<ShaderId>,
    pub clip: Option<ClipRect>,
    pub space: Space,
    /// Lower layers draw first; the key decides what can merge, not the order
    pub layer: i16,
    /// How the texture samples, so one texture can be crisp in one draw and smooth in another
    pub filter: TextureFilter,
}

/// A batch of geometry (vertices + indices) that can be drawn in a single GPU call
///
/// Tracks CPU vertex/index data, lazily uploads GPU buffers and prevents overflowing `u16` indices.
/// Supports two draw paths:
/// - Baked geometry (vertices + indices) for paths, polygons, arbitrary meshes
/// - Instanced drawing (instance buffer) for quads/rects/sprites via a static unit quad
pub struct GeometryBatch {
    vertices: Vec<Vertex>,
    indices: Vec<u16>,
    vertex_buffer: Option<Buffer>,
    index_buffer: Option<Buffer>,
    vertices_dirty: bool,
    indices_dirty: bool,
    instances: Vec<Instance>,
    instance_buffer: Option<Buffer>,
    instances_dirty: bool,
    max_vertices: usize,
    max_indices: usize,
}

impl Default for GeometryBatch {
    fn default() -> Self {
        Self::new(Self::DEFAULT_MAX_VERTICES, Self::DEFAULT_MAX_INDICES)
    }
}

impl GeometryBatch {
    pub const DEFAULT_INDICES_PER_VERT: usize = 6;
    pub const DEFAULT_MAX_VERTICES: usize = u16::MAX as usize;
    pub const DEFAULT_MAX_INDICES: usize =
        Self::DEFAULT_MAX_VERTICES * Self::DEFAULT_INDICES_PER_VERT;

    // Creates a new batch with specified max vert/idx counts
    pub fn new(max_vertices: usize, max_indices: usize) -> Self {
        Self {
            vertices: Vec::with_capacity(max_vertices),
            indices: Vec::with_capacity(max_indices),
            vertex_buffer: None,
            index_buffer: None,
            vertices_dirty: false,
            indices_dirty: false,
            instances: Vec::new(),
            instance_buffer: None,
            instances_dirty: false,
            max_vertices,
            max_indices,
        }
    }

    const INITIAL_INSTANCE_CAPACITY: usize = 1_024;

    // Returns true if adding verts/indices would exceed max allowed
    pub fn would_overflow(&self, vert_count: usize, idx_count: usize) -> bool {
        self.vertices.len() + vert_count > self.max_vertices
            || self.indices.len() + idx_count > self.max_indices
    }

    /// Reserves space for `vert_count` + `idx_count`
    ///
    /// Returns mutable slices to the new ranges and the base vertex offset.
    /// Returns `None` if this would exceed `u16` limits.
    /// Marks buffers dirty
    pub fn try_allocate(
        &mut self,
        vert_count: usize,
        idx_count: usize,
    ) -> Option<(&mut [Vertex], &mut [u16], u16)> {
        if self.would_overflow(vert_count, idx_count) {
            return None;
        }

        let v_start = self.vertices.len();
        let i_start = self.indices.len();

        self.vertices.resize(v_start + vert_count, Vertex::zeroed());
        self.indices.resize(i_start + idx_count, 0);

        self.vertices_dirty = true;
        self.indices_dirty = true;

        Some((
            &mut self.vertices[v_start..],
            &mut self.indices[i_start..],
            v_start as u16,
        ))
    }

    /// Adds vertices/indices, returns false if it would overflow
    pub fn push(&mut self, verts: &[Vertex], indices: &[u16]) -> bool {
        if self.would_overflow(verts.len(), indices.len()) {
            return false;
        }

        let idx_offset = self.vertices.len() as u16;
        self.vertices.extend_from_slice(verts);
        self.indices.extend(indices.iter().map(|i| *i + idx_offset));

        self.vertices_dirty = true;
        self.indices_dirty = true;

        true
    }

    /// Pushes an instance for instanced drawing
    pub fn push_instance(&mut self, instance: Instance) {
        self.instances.push(instance);
        self.instances_dirty = true;
    }

    /// Returns true if there is nothing to draw in either path
    pub(crate) fn is_empty(&self) -> bool {
        self.indices.is_empty() && self.instances.is_empty()
    }

    /// Clears CPU-side geometry and instances, keeps buffer allocations for reuse
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.instances.clear();
        self.vertices_dirty = true;
        self.indices_dirty = true;
        self.instances_dirty = true;
    }

    // Uploads buffers to GPU only if needed
    pub(crate) fn upload(&mut self, device: &Device, queue: &Queue) {
        if !self.vertices_dirty && !self.indices_dirty && !self.instances_dirty {
            return;
        }

        if self.vertices_dirty && !self.vertices.is_empty() {
            if self.vertex_buffer.is_none() {
                self.vertex_buffer = Some(device.create_buffer(&BufferDescriptor {
                    label: Some("GeometryBatch Vertex Buffer"),
                    size: (self.max_vertices * std::mem::size_of::<Vertex>()) as u64,
                    usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            queue.write_buffer(
                self.vertex_buffer.as_ref().unwrap(),
                0,
                bytemuck::cast_slice(&self.vertices),
            );
            self.vertices_dirty = false;
        }

        if self.indices_dirty && !self.indices.is_empty() {
            if self.index_buffer.is_none() {
                self.index_buffer = Some(device.create_buffer(&BufferDescriptor {
                    label: Some("GeometryBatch Index Buffer"),
                    size: (self.max_indices * std::mem::size_of::<u16>()) as u64,
                    usage: BufferUsages::INDEX | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }

            // pad to COPY_BUFFER_ALIGNMENT in-place (avoids heap alloc)
            let byte_len = self.indices.len() * std::mem::size_of::<u16>();
            let needs_padding = !byte_len.is_multiple_of(COPY_BUFFER_ALIGNMENT as usize);
            if needs_padding {
                self.indices.push(0);
            }
            queue.write_buffer(
                self.index_buffer.as_ref().unwrap(),
                0,
                bytemuck::cast_slice(&self.indices),
            );
            if needs_padding {
                self.indices.pop();
            }
            self.indices_dirty = false;
        }

        if self.instances_dirty && !self.instances.is_empty() {
            let required_bytes = (self.instances.len() * std::mem::size_of::<Instance>()) as u64;
            let needs_recreate = self
                .instance_buffer
                .as_ref()
                .is_none_or(|b| b.size() < required_bytes);
            if needs_recreate {
                let alloc = required_bytes.next_power_of_two().max(
                    (Self::INITIAL_INSTANCE_CAPACITY * std::mem::size_of::<Instance>()) as u64,
                );
                self.instance_buffer = Some(device.create_buffer(&BufferDescriptor {
                    label: Some("GeometryBatch Instance Buffer"),
                    size: alloc,
                    usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            queue.write_buffer(
                self.instance_buffer.as_ref().unwrap(),
                0,
                bytemuck::cast_slice(&self.instances),
            );
            self.instances_dirty = false;
        }
    }

    /// Draws baked geometry and/or instanced quads as separate draw calls
    pub(crate) fn draw(
        &self,
        r_pass: &mut RenderPass,
        quad_vb: &Buffer,
        quad_ib: &Buffer,
        dummy_instance: &Buffer,
    ) {
        if !self.instances.is_empty()
            && let Some(instance_buf) = &self.instance_buffer
        {
            r_pass.set_vertex_buffer(0, quad_vb.slice(..));
            r_pass.set_vertex_buffer(1, instance_buf.slice(..));
            r_pass.set_index_buffer(quad_ib.slice(..), IndexFormat::Uint16);
            r_pass.draw_indexed(0..6, 0, 0..self.instances.len() as u32);
        }
        if !self.indices.is_empty()
            && let (Some(vb), Some(ib)) = (&self.vertex_buffer, &self.index_buffer)
        {
            r_pass.set_vertex_buffer(0, vb.slice(..));
            r_pass.set_vertex_buffer(1, dummy_instance.slice(..));
            r_pass.set_index_buffer(ib.slice(..), IndexFormat::Uint16);
            r_pass.draw_indexed(0..self.indices.len() as u32, 0, 0..1);
        }
    }
}

/// One flushed geometry batch, tagged with how it must be drawn:
/// texture, shader, clip rectangle, coordinate space, & geometry.
pub type FlushedBatch = (BatchKey, GeometryBatch);

struct BatchEntry {
    key: BatchKey,
    geometry: GeometryBatch,
}

/// A frame's geometry, grouped by [`BatchKey`]
///
/// The list owns the batching rules so a front end only decides what to draw: a draw
/// joins the last batch when its key matches, and a finished frame's geometry goes back
/// into the pool instead of being rebuilt.
pub struct BatchList {
    batches: Vec<BatchEntry>,
    /// Cleared geometries kept for the next frame, so their allocations and GPU
    /// buffers are reused instead of rebuilt
    spare: Vec<GeometryBatch>,
    max_vertices: usize,
    max_indices: usize,
}

impl Default for BatchList {
    fn default() -> Self {
        Self::new(
            GeometryBatch::DEFAULT_MAX_VERTICES,
            GeometryBatch::DEFAULT_MAX_INDICES,
        )
    }
}

impl BatchList {
    pub fn new(max_vertices: usize, max_indices: usize) -> Self {
        Self {
            batches: Vec::new(),
            spare: Vec::new(),
            max_vertices,
            max_indices,
        }
    }

    /// A list that reuses these geometries before allocating new ones
    pub fn with_spare(spare: Vec<GeometryBatch>, max_vertices: usize, max_indices: usize) -> Self {
        Self {
            batches: Vec::new(),
            spare,
            max_vertices,
            max_indices,
        }
    }

    fn new_entry(&mut self, key: BatchKey) -> BatchEntry {
        let geometry = self
            .spare
            .pop()
            .unwrap_or_else(|| GeometryBatch::new(self.max_vertices, self.max_indices));
        BatchEntry { key, geometry }
    }

    /// Allocates space for vertices & indices in the current batch if it matches
    /// texture + shader + clip + space, otherwise starts a new batch.
    /// Used by paths, polygons, and other baked geometry primitives
    pub fn allocate(
        &mut self,
        vert_count: usize,
        idx_count: usize,
        key: BatchKey,
    ) -> Option<(&mut [Vertex], &mut [u16], u16)> {
        // only reuse last batch if it matches and won't overflow
        if let Some(last) = self.batches.last()
            && last.key == key
            && !last.geometry.would_overflow(vert_count, idx_count)
        {
            return self
                .batches
                .last_mut()
                .unwrap()
                .geometry
                .try_allocate(vert_count, idx_count);
        }

        let entry = self.new_entry(key);
        self.batches.push(entry);
        self.batches
            .last_mut()
            .unwrap()
            .geometry
            .try_allocate(vert_count, idx_count)
    }

    /// Pushes an instance into the current batch if it matches the key,
    /// otherwise starts a new batch. Preserves insertion order.
    pub fn push_instance(&mut self, instance: Instance, key: BatchKey) {
        if let Some(last) = self.batches.last_mut()
            && last.key == key
        {
            last.geometry.push_instance(instance);
            return;
        }

        let mut entry = self.new_entry(key);
        entry.geometry.push_instance(instance);
        self.batches.push(entry);
    }

    /// Moves all batch entries out, consuming their geometry
    ///
    /// The caller owns the geometry after this, so an offscreen pass hands it back with
    /// [`Self::into_spares`] instead of dropping it
    pub fn take(&mut self) -> Vec<FlushedBatch> {
        let mut batches: Vec<FlushedBatch> = std::mem::take(&mut self.batches)
            .into_iter()
            .map(|entry| (entry.key, entry.geometry))
            .collect();
        batches.sort_by_key(|(key, _)| key.layer);
        batches
    }

    /// Collects a flushed pass with anything still pooled, for a caller that keeps the
    /// geometry alive between passes
    pub fn into_spares(self, flushed: Vec<FlushedBatch>) -> Vec<GeometryBatch> {
        let mut spares = self.spare;
        spares.extend(flushed.into_iter().map(|(_, batch)| batch));
        spares
    }

    /// Draws every batch into an open pass, lower layers first
    ///
    /// The caller resets the list once the frame is drawn
    pub fn draw(&mut self, renderer: &Renderer, pass: &mut RenderPass<'_>) {
        // Lower layers first; the key only decides what can be merged
        self.batches.sort_by_key(|entry| entry.key.layer);
        for entry in &mut self.batches {
            renderer.draw_batch(pass, &mut entry.geometry, entry.key);
        }
    }

    /// How many batches the frame has drawn into so far
    pub fn len(&self) -> usize {
        self.batches.len()
    }

    /// Whether there is nothing to draw
    pub fn is_empty(&self) -> bool {
        self.batches.is_empty()
    }

    /// Empties the draw list, keeping each geometry's capacity and buffers for the next
    /// frame. Called at the end of each frame
    pub fn reset(&mut self) {
        for entry in self.batches.drain(..) {
            let mut geometry = entry.geometry;
            geometry.clear();
            self.spare.push(geometry);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain_key() -> BatchKey {
        BatchKey {
            texture: None,
            shader: None,
            clip: None,
            space: Space::World,
            layer: 0,
            filter: TextureFilter::default(),
        }
    }

    #[test]
    fn reset_pools_the_geometry_and_the_next_frame_starts_empty() {
        let mut list = BatchList::default();
        for _ in 0..3 {
            list.allocate(4, 6, plain_key()).unwrap();
        }

        list.reset();

        assert_eq!(
            list.spare.len(),
            1,
            "the geometry was dropped instead of pooled"
        );

        // the pooled geometry is handed back, and it must not remember the last frame
        let (verts, indices, base) = list.allocate(4, 6, plain_key()).unwrap();
        assert_eq!(base, 0, "vertices leaked across reset");
        assert_eq!(verts.len(), 4);
        assert_eq!(indices.len(), 6);
    }
}
