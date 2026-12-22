use std::sync::Arc;

use crate::graphics::{Graphics, View};
use egor_render::batch::BatchList;
#[cfg(feature = "text")]
use egor_render::text::TextSystem;

#[cfg(feature = "ui")]
use crate::ui::EguiRenderer;

#[cfg(feature = "ui")]
pub use crate::ui::egui;
#[cfg(target_os = "android")]
pub use egor_app::{ANDROID_APP, AndroidApp};
pub use egor_app::{AppConfig, ControlFlow, FullscreenMode, WindowEvent};

use egor_app::{AppHandler, AppRunner, LogicalSize, Window, input::Input, time::FrameTimer};
use egor_render::{
    MemoryHints, Msaa, Renderer,
    graph::{
        CANVAS, ColorLoad, GraphCache, GraphResources, Name, PassContext, PassDesc, PassGraph,
        PassHandler, ResourceViews,
    },
    target::{Backbuffer, RenderTarget},
};

use crate::hook::FrameHook;

type UpdateFn = dyn FnMut(&mut FrameContext);

enum PassOwner {
    Draw,
    Hook(usize),
}

const DRAW_PASS: Name = "egor.draw";

struct FramePasses<'a> {
    renderer: &'a Renderer,
    batches: &'a mut BatchList,
    hooks: &'a mut [Box<dyn FrameHook>],
    owners: &'a [PassOwner],
}

impl PassHandler for FramePasses<'_> {
    fn render(&mut self, pass_id: usize, pass: &PassDesc, ctx: &mut PassContext<'_, '_>) {
        match self.owners[pass_id] {
            PassOwner::Draw => self.batches.draw(self.renderer, &mut *ctx.pass),
            PassOwner::Hook(index) => self.hooks[index].render(pass.name, ctx),
        }
    }
}

pub struct AppControl<'a> {
    window: &'a Window,
    vsync: bool,
    requested_size: Option<(u32, u32)>,
    requested_vsync: Option<bool>,
    requested_fullscreen: Option<FullscreenMode>,
    exit_requested: &'a mut bool,
}

impl<'a> AppControl<'a> {
    /// Request the window to redraw its contents on the next frame
    pub fn request_redraw(&self) {
        self.window.request_redraw();
    }

    /// The window's current fullscreen mode
    pub fn fullscreen(&self) -> FullscreenMode {
        egor_app::fullscreen_mode(self.window)
    }

    /// The inner size of the window in logical points
    pub fn size(&self) -> (u32, u32) {
        let size = self.window.inner_size();
        let scale = self.window.scale_factor();
        (
            (size.width as f64 / scale) as u32,
            (size.height as f64 / scale) as u32,
        )
    }

    /// Set the inner size of the window in logical points
    pub fn set_size(&mut self, w: u32, h: u32) {
        let _ = self.window.request_inner_size(LogicalSize::new(w, h));
        self.requested_size = Some((w, h));
    }

    /// Request a fullscreen mode change for after this frame
    pub fn set_fullscreen(&mut self, mode: FullscreenMode) {
        self.requested_fullscreen = Some(mode);
    }

    /// Whether vertical sync is on
    pub fn vsync(&self) -> bool {
        self.vsync
    }

    /// Enable or disable vertical sync
    /// When enabled, frame presentation is synchronized to the display's refresh
    /// rate, preventing screen tearing
    pub fn set_vsync(&mut self, on: bool) {
        self.requested_vsync = Some(on);
    }

    /// Request the app to exit after this frame
    pub fn exit(&mut self) {
        *self.exit_requested = true;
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
    hooks: Vec<Box<dyn FrameHook>>,
    graph_cache: GraphCache,
    config: AppConfig,
    vsync: bool,
    memory_hints: MemoryHints,
    msaa: Msaa,
    view: Option<View>,
    exit_requested: bool,
    #[cfg(feature = "text")]
    text_system: Option<TextSystem>,
    #[cfg(feature = "ui")]
    egui: Option<EguiRenderer>,
    #[cfg(feature = "ui")]
    consumed: bool,
    backbuffer: Option<Backbuffer>,
    batches: BatchList,
}

impl Default for App {
    fn default() -> Self {
        Self::new(AppConfig::default())
    }
}

impl App {
    /// Create a new [`App`] around startup [`AppConfig`]
    ///
    /// Window creation, event loop and presentation settings live in the config; renderer
    /// device settings use the builder methods. [`App::default`] builds one with
    /// [`AppConfig::default`].
    pub fn new(config: AppConfig) -> Self {
        let vsync = config.vsync;
        Self {
            events: Vec::new(),
            update: None,
            hooks: Vec::new(),
            graph_cache: GraphCache::new(),
            config,
            vsync,
            memory_hints: MemoryHints::Performance,
            msaa: Msaa::Off,
            view: None,
            exit_requested: false,
            #[cfg(feature = "text")]
            text_system: None,
            #[cfg(feature = "ui")]
            egui: None,
            #[cfg(feature = "ui")]
            consumed: false,
            backbuffer: None,
            batches: BatchList::default(),
        }
    }

    /// Configure wgpu device memory allocation strategy.
    /// Affects GPU sub-allocation block sizes, useful for mobile or low end devices.
    /// See [`MemoryHints`] for more
    pub fn memory_hints(mut self, hints: MemoryHints) -> Self {
        self.memory_hints = hints;
        self
    }

    /// Set the multisample anti-aliasing used by the renderer and its targets
    ///
    /// Off by default, since MSAA multiplies color bandwidth; shapes render with
    /// one sample per pixel unless this asks for a multisample [`Msaa`] setting.
    pub fn msaa(mut self, msaa: Msaa) -> Self {
        self.msaa = msaa;
        self
    }

    /// Fit a fixed logical [`View`] into the window
    ///
    /// The default is the window's logical size; [`View`] adds stretch, letterbox
    /// and crop modes for a fixed logical resolution.
    pub fn view(mut self, view: View) -> Self {
        self.view = Some(view);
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
    ///
    /// Registered [`FrameHook`]s update before the closure and contribute their passes
    /// to the graph. A hooks-only app passes an empty closure.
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
        self.start();
    }

    /// Attach a frame hook that contributes passes to the render graph
    ///
    /// Can be called more than once; hooks update and register passes in attachment
    /// order. Start the app with [`Self::run`]; hooks run alongside its update closure.
    pub fn with_hook(mut self, hook: impl FrameHook + 'static) -> Self {
        self.hooks.push(Box::new(hook));
        self
    }

    fn start(mut self) {
        let config = std::mem::take(&mut self.config);
        AppRunner::new(self, config).run();
    }

    /// The one place a window's surface is built, on the first frame and on every resume after one
    fn window_surface(renderer: &Renderer, window: Arc<Window>, vsync: bool) -> Backbuffer {
        let size = window.inner_size();
        let (w, h) = surface_size(size.width, size.height);
        renderer.create_backbuffer(window, w, h, vsync)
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

    fn exit_requested(&self) -> bool {
        self.exit_requested
    }

    async fn with_resource(&mut self, window: Arc<Window>) -> Renderer {
        let renderer = Renderer::new(window.clone(), self.memory_hints, self.msaa).await;
        self.backbuffer = Some(Self::window_surface(&renderer, window, self.vsync));
        renderer
    }

    fn on_ready(&mut self, window: &Window, renderer: &mut Renderer) {
        // the atlas claims its texture here, before anything borrows the device
        #[cfg(feature = "text")]
        {
            self.text_system = Some(TextSystem::new());
        }

        // egui is the only thing that needs the format
        #[cfg(feature = "ui")]
        {
            let device = renderer.device();
            let format = self.backbuffer.as_ref().unwrap().format();
            self.egui = Some(EguiRenderer::new(device, format, window));
        }

        let size = window.inner_size();
        let (w, h) = surface_size(size.width, size.height);
        self.resize(w, h, renderer);
    }

    fn frame(
        &mut self,
        window: &Window,
        renderer: &mut Renderer,
        input: &Input,
        timer: &FrameTimer,
    ) {
        self.exit_requested = false;
        if self.update.is_none() && self.hooks.is_empty() {
            return;
        }
        let Some(backbuffer) = &mut self.backbuffer else {
            return;
        };
        let Some(mut frame) = renderer.begin_frame(backbuffer) else {
            return;
        };

        let (w, h) = backbuffer.size();
        let device = renderer.device().clone();
        let format = backbuffer.format();
        let samples = renderer.samples();
        let scale = (window.scale_factor() as f32).max(0.1);
        #[cfg(feature = "text")]
        let text_system = self.text_system.as_mut().unwrap();

        #[cfg(feature = "ui")]
        let egui_ctx = self.egui.as_mut().unwrap().begin_frame(window);
        let mut ctx = FrameContext {
            events: &self.events,
            app: AppControl {
                window,
                vsync: self.vsync,
                requested_size: None,
                requested_vsync: None,
                requested_fullscreen: None,
                exit_requested: &mut self.exit_requested,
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
                self.view,
            ),
            #[cfg(not(feature = "text"))]
            gfx: Graphics::new(renderer, &mut self.batches, format, w, h, scale, self.view),
            input,
            timer,
            #[cfg(feature = "ui")]
            egui_ctx,
        };
        for hook in &mut self.hooks {
            hook.update(&mut ctx);
        }
        if let Some(update) = &mut self.update {
            update(&mut ctx);
        }

        let requested_size = ctx.app.requested_size;
        let requested_vsync = ctx.app.requested_vsync;
        let requested_fullscreen = ctx.app.requested_fullscreen;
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

        if self.hooks.is_empty() {
            let mut r_pass = Renderer::begin_render_pass(
                &mut frame.encoder,
                &frame.view,
                frame.resolve.as_ref(),
                clear,
            );
            self.batches.draw(renderer, &mut r_pass);
        } else {
            let mut graph = PassGraph::new(format, (w, h), samples, clear);
            let mut owners = Vec::new();
            for (index, hook) in self.hooks.iter_mut().enumerate() {
                let start = graph.pass_count();
                hook.passes(&mut graph);
                let end = graph.pass_count();
                owners.extend((start..end).map(|_| PassOwner::Hook(index)));
            }
            graph.pass(PassDesc::new(DRAW_PASS).color(CANVAS, ColorLoad::Load));
            owners.push(PassOwner::Draw);

            match graph.compile() {
                Ok(graph) => {
                    self.graph_cache.sync(&device, &graph);
                    let mut resources = GraphResources::new();
                    let frame_views =
                        ResourceViews::external(frame.view.clone(), frame.resolve.clone());
                    for resource in graph.resources() {
                        let views = if resource.external || resource.alias.is_some() {
                            frame_views.clone()
                        } else {
                            self.graph_cache
                                .views(resource.name)
                                .expect("compiled graph resource was not allocated")
                        };
                        resources.insert(resource.name, views);
                    }
                    let mut passes = FramePasses {
                        renderer: &*renderer,
                        batches: &mut self.batches,
                        hooks: &mut self.hooks,
                        owners: &owners,
                    };
                    graph.execute(
                        &device,
                        renderer.queue(),
                        &mut frame.encoder,
                        &resources,
                        &mut passes,
                    );
                }
                Err(error) => {
                    eprintln!("egor graph: {error}");
                    let mut r_pass = Renderer::begin_render_pass(
                        &mut frame.encoder,
                        &frame.view,
                        frame.resolve.as_ref(),
                        clear,
                    );
                    self.batches.draw(renderer, &mut r_pass);
                }
            }
        }

        self.batches.reset();

        #[cfg(feature = "ui")]
        let egui_view = frame.resolved_view().clone();

        #[cfg(feature = "ui")]
        {
            let render_data = self.egui.as_mut().unwrap().end_frame(window);
            self.egui.as_mut().unwrap().render(
                &device,
                renderer.queue(),
                &mut frame.encoder,
                &egui_view,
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
        if let Some(mode) = requested_fullscreen {
            egor_app::set_fullscreen(window, mode);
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
        self.backbuffer = Some(Self::window_surface(renderer, window, self.vsync));
    }
}

/// wgpu rejects a zero-sized surface, and a canvas reports no size until it is laid out
fn surface_size(w: u32, h: u32) -> (u32, u32) {
    if w == 0 || h == 0 { (800, 600) } else { (w, h) }
}
