use wgpu::{CommandEncoder, Queue, SurfaceTexture, TextureView};

/// What happens to a frame once it is submitted
pub enum Presentable {
    /// Hand the swapchain texture back, which is what puts it on screen
    Surface(SurfaceTexture),
    /// Nothing, the result is sampled rather than shown
    Offscreen,
}

impl Presentable {
    fn present(self, queue: &Queue) {
        match self {
            Self::Surface(texture) => queue.present(texture),
            Self::Offscreen => (),
        }
    }
}

pub struct Frame {
    pub view: TextureView,
    pub encoder: CommandEncoder,
    pub(crate) presentable: Presentable,
}

impl Frame {
    pub(crate) fn finish(self, queue: &Queue) {
        queue.submit(Some(self.encoder.finish()));
        self.presentable.present(queue);
    }
}
