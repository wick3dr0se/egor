use std::sync::Arc;

#[cfg(feature = "text")]
use crate::text::TextSystem;
use crate::{graphics::Graphics, primitives::BatchList};

#[cfg(feature = "ui")]
use crate::ui::EguiRenderer;

#[cfg(feature = "ui")]
pub use crate::ui::egui;
pub use egor_app::WindowEvent;
#[cfg(target_os = "android")]
pub use egor_app::{ANDROID_APP, AndroidApp};

use egor_app::{
    AppConfig, AppHandler, AppRunner, ControlFlow, Fullscreen, LogicalSize, Window, input::Input,
    time::FrameTimer,
};
use egor_render::{
    MemoryHints, Renderer,
    target::{Backbuffer, RenderTarget},
};

type UpdateFn = dyn FnMut(&mut FrameContext);

pub struct AppControl<'a> {
    window: &'a Window,
    requested_size: Option<(u32, u32)>,
    requested_vsync: Option<bool>,
}

impl<'a> AppControl<'a> {
    /// Request the window to redraw its contents on the next frame
    pub fn request_redraw(&self) {
        self.window.request_redraw();
    }

    /// Set the inner size of the window in logical points
    pub fn set_size(&mut self, w: u32, h: u32) {
        let _ = self.window.request_inner_size(LogicalSize::new(w, h));
        self.requested_size = Some((w, h));
    }

    /// Enable or disable borderless fullscreen mode
    pub fn set_fullscreen(&self, enabled: bool) {
        self.window
            .set_fullscreen(enabled.then_some(Fullscreen::Borderless(None)));
    }

    /// Enable or disable vertical sync
    /// When enabled, frame presentation is synchronized to the display's refresh
    /// rate, preventing screen tearing
    pub fn set_vsync(&mut self, on: bool) {
        self.requested_vsync = Some(on);
    }
}

pub struct FrameContext<'a> {
    /// Window events collected since the last frame, in the order they arrived
    pub events: &'a [WindowEvent],
    pub app: AppControl<'a>,
    pub gfx: Graphics<'a>,
    pub input: &'a Input,
    pub timer: &'a FrameTimer,
    #[cfg(feature = "ui")]
    /// egui context for this frame
    ///
    /// Panels take a root `Ui`, so wrap them in [`egui::Context::root_ui`]:
    /// `egui_ctx.root_ui(|ui| CentralPanel::default().show(ui, ..))`
    ///
    /// [`egui::Context::root_ui`]: egui::Context::root_ui
    pub egui_ctx: &'a egui::Context,
}

pub struct App {
    events: Vec<WindowEvent>,
    update: Option<Box<UpdateFn>>,
    config: Option<AppConfig>,
    vsync: bool,
    #[cfg(feature = "text")]
    text_system: Option<TextSystem>,
    #[cfg(feature = "ui")]
    egui: Option<EguiRenderer>,
    #[cfg(feature = "ui")]
    consumed: bool,
    backbuffer: Option<Backbuffer>,
    batches: BatchList,
    memory_hints: MemoryHints,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    /// Create a new [`App`]
    pub fn new() -> Self {
        Self {
            events: Vec::new(),
            update: None,
            config: Some(AppConfig::default()),
            vsync: true,
            #[cfg(feature = "text")]
            text_system: None,
            #[cfg(feature = "ui")]
            egui: None,
            #[cfg(feature = "ui")]
            consumed: false,
            backbuffer: None,
            memory_hints: MemoryHints::Performance,
            batches: BatchList::default(),
        }
    }

    /// Set application title
    pub fn title(mut self, title: &str) -> Self {
        if let Some(c) = self.config.as_mut() {
            c.title = title.into();
        }
        self
    }

    /// Set window size (width, height in pixels)
    pub fn window_size(mut self, width: u32, height: u32) -> Self {
        if let Some(c) = self.config.as_mut() {
            c.width = Some(width);
            c.height = Some(height);
        }
        self
    }

    /// Set the minimum allowed window size (width, height in pixels).
    /// Outside of mobile platforms, the window will not resize below these constraints
    pub fn min_size(mut self, w: u32, h: u32) -> Self {
        if let Some(c) = self.config.as_mut() {
            c.min_size = Some((w, h));
        }
        self
    }

    /// Set the maximum allowed window size (width, height in pixels).
    /// Outside of mobile platforms, the window will not resize above these constraints
    pub fn max_size(mut self, w: u32, h: u32) -> Self {
        if let Some(c) = self.config.as_mut() {
            c.max_size = Some((w, h));
        }
        self
    }

    /// Enable or disable window resizing (defaults to true)
    pub fn resizable(mut self, resizable: bool) -> Self {
        if let Some(c) = self.config.as_mut() {
            c.resizable = resizable;
        }
        self
    }

    /// Enable or disable window maximized (defaults to false)
    pub fn maximized(mut self, maximized: bool) -> Self {
        if let Some(c) = self.config.as_mut() {
            c.maximized = maximized;
        }
        self
    }

    /// Enable or disable fullscreen (defaults to false)
    pub fn fullscreen(mut self, fullscreen: bool) -> Self {
        if let Some(c) = self.config.as_mut() {
            c.fullscreen = fullscreen;
        }
        self
    }

    /// Enable or disable window decorations (defaults to true)
    pub fn decorations(mut self, decorations: bool) -> Self {
        if let Some(c) = self.config.as_mut() {
            c.decorations = decorations;
        }
        self
    }

    /// Enable or disable vsync
    pub fn vsync(mut self, enabled: bool) -> Self {
        self.vsync = enabled;
        self
    }

    /// Set the event loop control flow (defaults to [`ControlFlow::Poll`])
    ///
    /// - `ControlFlow::Poll`: continuously redraws (game-style loop)
    /// - `ControlFlow::Wait`: no frames are produced unless
    ///   [`AppControl::request_redraw()`] is called
    ///
    /// When using `Wait`, you are responsible for requesting redraws
    pub fn control_flow(mut self, control_flow: ControlFlow) -> Self {
        if let Some(c) = self.config.as_mut() {
            c.control_flow = control_flow;
        }
        self
    }

    /// Configure wgpu device memory allocation strategy.
    /// Affects GPU sub-allocation block sizes, useful for mobile or low end devices.
    /// See [`MemoryHints`] for more
    pub fn memory_hints(mut self, hints: MemoryHints) -> Self {
        self.memory_hints = hints;
        self
    }

    /// Set the vertex and index buffer limits for the main frame batch.
    /// Defaults to [`egor_render::batch::GeometryBatch::DEFAULT_MAX_VERTICES`] and [`egor_render::batch::GeometryBatch::DEFAULT_MAX_INDICES`].
    /// Reduce these on memory-constrained platforms, or increase for scenes with dense geometry.
    pub fn batch_limits(mut self, max_verts: usize, max_indices: usize) -> Self {
        self.batches = BatchList::new(max_verts, max_indices);
        self
    }

    /// Run the app with a per-frame update closure
    pub fn run(mut self, #[allow(unused_mut)] mut update: impl FnMut(&mut FrameContext) + 'static) {
        #[cfg(all(feature = "hot_reload", not(target_arch = "wasm32")))]
        let update = {
            // patches only arrive from a devserver, so say when there is none
            if std::env::var_os("DIOXUS_DEVSERVER_PORT").is_none() {
                eprintln!("hot_reload: no devserver, run `dx serve --hot-patch`");
            }

            dioxus_devtools::connect_subsecond();

            move |ctx: &mut FrameContext| {
                dioxus_devtools::subsecond::call(|| update(ctx));
            }
        };
        self.update = Some(Box::new(update));

        let config = self.config.take().unwrap();
        AppRunner::new(self, config).run();
    }
}

impl AppHandler<Renderer> for App {
    fn on_window_event(&mut self, _window: &Window, event: &WindowEvent) {
        #[cfg(feature = "ui")]
        {
            self.consumed = false;
            if let Some(egui) = self.egui.as_mut()
                && egui.handle_event(_window, event)
            {
                self.consumed = true;
                return;
            }
        }

        self.events.push(event.clone());
    }

    fn event_consumed(&self) -> bool {
        #[cfg(feature = "ui")]
        {
            self.consumed
        }
        #[cfg(not(feature = "ui"))]
        {
            false
        }
    }

    async fn with_resource(&mut self, window: Arc<Window>) -> Renderer {
        let size = window.inner_size();
        #[cfg(target_os = "ios")]
        eprintln!("[probe] surface seeded from inner_size {size:?}");
        let (w, h) = surface_size(size.width, size.height);
        let renderer = Renderer::new(window.clone(), self.memory_hints).await;
        self.backbuffer = Some(Backbuffer::new(
            renderer.instance(),
            renderer.adapter(),
            renderer.device(),
            window,
            w,
            h,
        ));
        renderer
    }

    fn on_ready(&mut self, window: &Window, renderer: &mut Renderer) {
        // the atlas claims its texture here, before anything borrows the device
        #[cfg(feature = "text")]
        {
            self.text_system = Some(TextSystem::new());
        }

        let device = renderer.device();
        self.backbuffer
            .as_mut()
            .unwrap()
            .set_vsync(device, self.vsync);
        // egui is the only thing that needs the format
        #[cfg(feature = "ui")]
        {
            let format = self.backbuffer.as_ref().unwrap().format();
            self.egui = Some(EguiRenderer::new(device, format, window));
        }

        let size = window.inner_size();
        let (w, h) = surface_size(size.width, size.height);
        self.resize(w, h, renderer);
    }

    fn frame(
        &mut self,
        _window: &Window,
        renderer: &mut Renderer,
        input: &Input,
        timer: &FrameTimer,
    ) {
        let Some(update) = &mut self.update else {
            return;
        };
        let Some(backbuffer) = &mut self.backbuffer else {
            return;
        };
        let Some(mut frame) = renderer.begin_frame(backbuffer) else {
            return;
        };

        let (w, h) = backbuffer.size();
        let device = renderer.device().clone();
        // the queue is only touched by egui's own pass
        #[cfg(feature = "ui")]
        let queue = renderer.queue().clone();
        let format = backbuffer.format();
        let scale = (_window.scale_factor() as f32).max(0.1);
        #[cfg(feature = "text")]
        let text_system = self.text_system.as_mut().unwrap();

        #[cfg(feature = "ui")]
        let egui_ctx = self.egui.as_mut().unwrap().begin_frame(_window);
        let mut ctx = FrameContext {
            events: &self.events,
            app: AppControl {
                window: _window,
                requested_size: None,
                requested_vsync: None,
            },
            #[cfg(feature = "text")]
            gfx: Graphics::new(
                renderer,
                &mut self.batches,
                text_system,
                format,
                w,
                h,
                scale,
            ),
            #[cfg(not(feature = "text"))]
            gfx: Graphics::new(renderer, &mut self.batches, format, w, h, scale),
            input,
            timer,
            #[cfg(feature = "ui")]
            egui_ctx,
        };
        update(&mut ctx);

        let requested_size = ctx.app.requested_size;
        let requested_vsync = ctx.app.requested_vsync;
        if let Some((w, h)) = requested_size {
            // the request is logical; the target it renders into is physical
            ctx.gfx
                .set_physical_size((w as f32 * scale) as u32, (h as f32 * scale) as u32);
        }

        ctx.gfx.upload_camera();
        let clear = ctx.gfx.clear_color;
        // the frame has read them, and the buffer is reused next frame
        self.events.clear();

        // glyphs queued this frame go up in one upload before the pass
        #[cfg(feature = "text")]
        text_system.flush(renderer);

        {
            let mut r_pass = renderer.begin_render_pass(&mut frame.encoder, &frame.view, clear);

            // Lower layers first; the key only decides what can be merged.
            self.batches.sort_layers();
            for (key, batch) in self.batches.iter_mut() {
                renderer.draw_batch(&mut r_pass, batch, key);
            }
        }

        self.batches.reset();

        #[cfg(feature = "ui")]
        {
            let render_data = self.egui.as_mut().unwrap().end_frame(_window);
            self.egui.as_mut().unwrap().render(
                &device,
                &queue,
                &mut frame.encoder,
                &frame.view,
                w,
                h,
                render_data,
            );
        }

        renderer.end_frame(frame);

        if let Some((rw, rh)) = requested_size {
            self.backbuffer.as_mut().unwrap().resize(&device, rw, rh);
        }
        if let Some(vsync) = requested_vsync {
            self.backbuffer.as_mut().unwrap().set_vsync(&device, vsync);
            self.vsync = vsync;
        }
    }

    fn resize(&mut self, w: u32, h: u32, renderer: &mut Renderer) {
        self.backbuffer
            .as_mut()
            .unwrap()
            .resize(renderer.device(), w, h);
    }

    fn suspended(&mut self) {
        self.backbuffer = None;
    }

    fn resumed(&mut self, window: Arc<Window>, renderer: &mut Renderer) {
        let size = window.inner_size();
        let (w, h) = surface_size(size.width, size.height);
        let device = renderer.device();
        let mut backbuffer = Backbuffer::new(
            renderer.instance(),
            renderer.adapter(),
            device,
            window,
            w,
            h,
        );
        backbuffer.set_vsync(device, self.vsync);
        self.backbuffer = Some(backbuffer);
    }
}

/// wgpu rejects a zero-sized surface, and a canvas reports no size until it is laid out
fn surface_size(w: u32, h: u32) -> (u32, u32) {
    if w == 0 || h == 0 { (800, 600) } else { (w, h) }
}
