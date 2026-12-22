use crate::app::FrameContext;
use egor_render::graph::{PassContext, PassGraph};

/// A frame hook that contributes render passes to egor's pass graph
///
/// Implement this for a stateful hook, register it with [`crate::app::App::with_hook`],
/// and declare passes in [`Self::passes`]. The graph orders them around egor's built-in 2D
/// layer and runs the hook's render callback for each pass.
pub trait FrameHook {
    /// Update per frame before the graph is built
    ///
    /// Runs before the app's `run` update closure. Use `ctx.gfx` for 2D overlays or HUD.
    fn update(&mut self, _ctx: &mut FrameContext<'_>) {}

    /// Declare this frame's graph resources and passes
    ///
    /// Called once per frame after update and before graph execution. Add a pass with
    /// its name matching the `pass` argument later passed to [`Self::render`].
    fn passes(&mut self, _graph: &mut PassGraph) {}

    /// Encode one managed pass into the render pass the graph opened
    fn render(&mut self, _pass: &'static str, _ctx: &mut PassContext<'_, '_>) {}
}
