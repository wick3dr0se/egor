use std::cell::RefCell;
use std::rc::Rc;

use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingType, Buffer, BufferBindingType, BufferUsages, Device, Queue,
    ShaderStages,
    util::{BufferInitDescriptor, DeviceExt},
};

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct CameraUniform {
    pub view_proj: [[f32; 4]; 4],
}

impl Default for CameraUniform {
    fn default() -> Self {
        Self {
            view_proj: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }
}

/// A uniform buffer bound to a custom shader, released when it is dropped
pub struct Uniform {
    id: usize,
    freed: Rc<RefCell<Vec<usize>>>,
}

impl Uniform {
    pub(crate) fn new(id: usize, freed: &Rc<RefCell<Vec<usize>>>) -> Self {
        Self {
            id,
            freed: Rc::clone(freed),
        }
    }

    pub(crate) fn id(&self) -> usize {
        self.id
    }
}

impl Drop for Uniform {
    fn drop(&mut self) {
        // the renderer takes these at the end of the frame, so a draw queued in the
        // same frame still binds its uniform
        self.freed.borrow_mut().push(self.id);
    }
}

struct UniformEntry {
    buffer: Buffer,
    bind_group: BindGroup,
}

pub(crate) struct Uniforms {
    layout: BindGroupLayout,
    store: Vec<Option<UniformEntry>>,
    free: Vec<usize>,
    /// Uniforms whose handles were dropped, freed once this frame's draws are submitted
    pending: Rc<RefCell<Vec<usize>>>,
}

impl Uniforms {
    pub fn new(device: &Device) -> Self {
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Shared Uniform Layout"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX_FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        Self {
            layout,
            store: Vec::new(),
            free: Vec::new(),
            pending: Rc::new(RefCell::new(Vec::new())),
        }
    }

    pub fn bind_group(&self, id: usize) -> &BindGroup {
        let entry = self.store[id]
            .as_ref()
            .expect("a uniform was freed while its draws were pending");
        &entry.bind_group
    }

    pub fn layout(&self) -> &BindGroupLayout {
        &self.layout
    }

    pub fn insert(&mut self, device: &Device, data: &[u8]) -> Uniform {
        let buffer = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("User Uniform Buffer"),
            contents: data,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        });

        let bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("Uniform Bind Group"),
            layout: &self.layout,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });

        let entry = UniformEntry { buffer, bind_group };
        let id = match self.free.pop() {
            Some(slot) => {
                self.store[slot] = Some(entry);
                slot
            }
            None => {
                self.store.push(Some(entry));
                self.store.len() - 1
            }
        };
        Uniform::new(id, &self.pending)
    }

    pub fn write(&mut self, queue: &Queue, id: usize, data: &[u8]) {
        let entry = self.store[id]
            .as_ref()
            .expect("a uniform was updated after its handle was dropped");
        queue.write_buffer(&entry.buffer, 0, data);
    }

    /// Frees every uniform a dropped handle queued
    ///
    /// Called after the frame is submitted, so a draw bound in it still resolves
    pub fn free_pending(&mut self) {
        let pending: Vec<usize> = self.pending.borrow_mut().drain(..).collect();
        for id in pending {
            if self
                .store
                .get_mut(id)
                .is_some_and(|slot| slot.take().is_some())
            {
                self.free.push(id);
            }
        }
    }
}
