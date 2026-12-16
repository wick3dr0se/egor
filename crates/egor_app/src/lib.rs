pub mod input;
pub mod time;

use crate::{input::Input, time::FrameTimer};
use std::sync::Arc;
pub use winit::{
    dpi::LogicalSize,
    dpi::PhysicalSize,
    event::WindowEvent,
    event_loop::ControlFlow,
    window::{Fullscreen, Window},
};

#[cfg(target_os = "android")]
use std::sync::OnceLock;
#[cfg(target_os = "android")]
pub use winit::platform::android::activity::AndroidApp;
#[cfg(target_os = "android")]
pub static ANDROID_APP: OnceLock<AndroidApp> = OnceLock::new();

use winit::{
    application::ApplicationHandler,
    event::{ElementState, MouseButton, MouseScrollDelta, Touch, TouchPhase},
    event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy},
    monitor::MonitorHandle,
    window::WindowId,
};

/// How the window fills its monitor
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FullscreenMode {
    /// Normal windowed presentation
    #[default]
    Windowed,
    /// Borderless fullscreen on the current monitor
    Borderless,
    /// Exclusive video mode on the current monitor
    ///
    /// Falls back to borderless fullscreen when the monitor offers no matching mode.
    /// `refresh_rate_millihertz: None` picks the highest refresh rate for the size.
    Exclusive {
        width: u32,
        height: u32,
        refresh_rate_millihertz: Option<u32>,
    },
}

/// Returns the window's current fullscreen mode
pub fn fullscreen_mode(window: &Window) -> FullscreenMode {
    match window.fullscreen() {
        None => FullscreenMode::Windowed,
        Some(Fullscreen::Borderless(_)) => FullscreenMode::Borderless,
        Some(Fullscreen::Exclusive(mode)) => {
            let size = mode.size();
            FullscreenMode::Exclusive {
                width: size.width,
                height: size.height,
                refresh_rate_millihertz: Some(mode.refresh_rate_millihertz()),
            }
        }
    }
}

/// Applies a fullscreen mode to a window using its current monitor
pub fn set_fullscreen(window: &Window, mode: FullscreenMode) {
    let monitor = window
        .current_monitor()
        .or_else(|| window.primary_monitor());
    window.set_fullscreen(fullscreen_for_mode(mode, monitor));
}

fn fullscreen_for_mode(mode: FullscreenMode, monitor: Option<MonitorHandle>) -> Option<Fullscreen> {
    match mode {
        FullscreenMode::Windowed => None,
        FullscreenMode::Borderless => Some(Fullscreen::Borderless(None)),
        FullscreenMode::Exclusive {
            width,
            height,
            refresh_rate_millihertz,
        } => {
            let video_mode = monitor.and_then(|monitor| {
                monitor
                    .video_modes()
                    .filter(|mode| {
                        let size = mode.size();
                        size.width == width
                            && size.height == height
                            && refresh_rate_millihertz
                                .is_none_or(|refresh| mode.refresh_rate_millihertz() == refresh)
                    })
                    .max_by_key(|mode| mode.refresh_rate_millihertz())
            });
            Some(match video_mode {
                Some(mode) => Fullscreen::Exclusive(mode),
                None => Fullscreen::Borderless(None),
            })
        }
    }
}

/// Application creation, window and presentation settings
pub struct AppConfig {
    pub control_flow: ControlFlow,
    pub title: String,
    pub size: Option<(u32, u32)>,
    pub resizable: bool,
    pub maximized: bool,
    pub fullscreen: FullscreenMode,
    pub decorations: bool,
    pub min_size: Option<(u32, u32)>,
    pub max_size: Option<(u32, u32)>,
    /// Whether the window surface starts with vertical sync enabled
    pub vsync: bool,
    /// Whether the first finger down drives the mouse
    ///
    /// On web this also sets `prevent_default` on the canvas, so the browser neither adds its own mouse events nor handles touch gestures such as pinch to zoom
    pub emulate_mouse_from_touch: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            control_flow: ControlFlow::Poll,
            title: "Egor App".to_string(),
            size: None,
            resizable: true,
            maximized: false,
            fullscreen: FullscreenMode::Windowed,
            decorations: true,
            min_size: None,
            max_size: None,
            vsync: true,
            emulate_mouse_from_touch: true,
        }
    }
}

/// Trait defining application behavior
///
/// Implement this for your app logic. Hooks are called during window creation,
/// every frame, on resize, & before quitting
#[allow(async_fn_in_trait)]
pub trait AppHandler<R> {
    /// Called when app is resumed
    fn resumed(&mut self, _window: Arc<Window>, _resource: &mut R) {}
    /// Called when app is suspended (happens for Android in background)
    fn suspended(&mut self) {}
    /// Called for every WindowEvent before default input handling
    fn on_window_event(&mut self, _window: &Window, _event: &WindowEvent) {}

    /// True when the last [`Self::on_window_event`] was handled already, so game input skips it
    fn event_consumed(&self) -> bool {
        false
    }
    /// True when the handler asked the event loop to exit after this frame
    fn exit_requested(&self) -> bool {
        false
    }
    /// Called once the window exists; should create & return the resource
    async fn with_resource(&mut self, _window: Arc<Window>) -> R;
    /// Called after the resource is initialized & window is ready
    fn on_ready(&mut self, _window: &Window, _resource: &mut R) {}
    /// Called every frame
    fn frame(&mut self, _window: &Window, _resource: &mut R, _input: &Input, _timer: &FrameTimer) {}
    /// Called on window resize
    fn resize(&mut self, _w: u32, _h: u32, _resource: &mut R) {}
}

/// Generic application entry point
///
/// Manages window creation, input, event loop, & delegating hooks
/// to your `AppHandler`
/// Use `AppRunner::new()` to construct it, then call `.run(...)` to start the loop
pub struct AppRunner<R: 'static, H: AppHandler<R> + 'static> {
    handler: Option<H>,
    resource: Option<R>,
    window: Option<Arc<Window>>,
    proxy: Option<EventLoopProxy<(R, H)>>,
    input: Input,
    timer: FrameTimer,
    config: AppConfig,
    close_requested: bool,
    /// winit never sizes the canvas, only its CSS box, so we keep it and set the
    /// backing store to the device pixel size it reports
    #[cfg(target_arch = "wasm32")]
    canvas: Option<web_sys::HtmlCanvasElement>,
}

#[doc(hidden)]
impl<R, H: AppHandler<R> + 'static> ApplicationHandler<(R, H)> for AppRunner<R, H> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let (Some(window), Some(resource), Some(handler)) = (
            self.window.clone(),
            self.resource.as_mut(),
            self.handler.as_mut(),
        ) {
            handler.resumed(window, resource);
        }

        // Called when window is ready; initializes the resource async (wasm) or sync (native)
        let Some(proxy) = self.proxy.take() else {
            return;
        };

        let monitor = event_loop
            .primary_monitor()
            .or_else(|| event_loop.available_monitors().next());
        let fullscreen = fullscreen_for_mode(self.config.fullscreen, monitor);

        let mut win_attrs = Window::default_attributes()
            .with_visible(false)
            .with_title(&self.config.title)
            .with_resizable(self.config.resizable)
            .with_maximized(self.config.maximized)
            .with_fullscreen(fullscreen)
            .with_decorations(self.config.decorations);

        if let Some((w, h)) = self.config.size {
            win_attrs = win_attrs.with_inner_size(LogicalSize::new(w as f64, h as f64));
        }
        #[cfg(target_arch = "wasm32")]
        {
            use wasm_bindgen::JsCast;
            use winit::platform::web::WindowAttributesExtWebSys;
            let document = web_sys::window()
                .and_then(|window| window.document())
                .expect("no document");
            // a page can bring its own id="canvas"
            let canvas = document
                .get_element_by_id("canvas")
                .and_then(|element| element.dyn_into::<web_sys::HtmlCanvasElement>().ok())
                .unwrap_or_else(|| {
                    document
                        .create_element("canvas")
                        .expect("failed to create canvas")
                        .dyn_into()
                        .expect("not a canvas")
                });
            self.canvas = Some(canvas.clone());
            // the browser fakes a click from a tap unless the canvas says otherwise
            win_attrs = win_attrs
                .with_canvas(Some(canvas))
                .with_append(true)
                .with_prevent_default(self.config.emulate_mouse_from_touch);
        }

        let window = Arc::new(event_loop.create_window(win_attrs).unwrap());
        self.window = Some(window.clone());

        if let Some((w, h)) = self.config.min_size {
            window.set_min_inner_size(Some(LogicalSize::new(w as f64, h as f64)));
        }
        if let Some((w, h)) = self.config.max_size {
            window.set_max_inner_size(Some(LogicalSize::new(w as f64, h as f64)));
        }

        let mut handler = self.handler.take().unwrap();
        #[cfg(target_arch = "wasm32")]
        {
            wasm_bindgen_futures::spawn_local(async move {
                let resource = handler.with_resource(window).await;
                _ = proxy.send_event((resource, handler));
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let resource = pollster::block_on(handler.with_resource(window));
            _ = proxy.send_event((resource, handler));
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(handler) = self.handler.as_mut() {
            handler.suspended();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        // a tap has to reach whatever a click reaches, egui included
        for synthetic in self.touch_as_mouse(&event).into_iter().flatten() {
            self.dispatch(event_loop, synthetic);
        }

        self.dispatch(event_loop, event);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, (mut resource, mut handler): (R, H)) {
        let Some(window) = &self.window else { return };

        handler.on_ready(window, &mut resource);
        handler.frame(window, &mut resource, &self.input, &self.timer);

        window.set_visible(true);
        if self.close_requested || handler.exit_requested() {
            event_loop.exit();
        } else {
            window.request_redraw();
        }

        self.resource = Some(resource);
        self.handler = Some(handler);
    }

    /// ios drops a redraw asked for inside `RedrawRequested`, so the next frame is asked for here
    #[cfg(target_os = "ios")]
    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

impl<R, H: AppHandler<R> + 'static> AppRunner<R, H> {
    /// Runs one event through the handler, then into `Input`
    fn dispatch(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        if let Some(handler) = &mut self.handler {
            handler.on_window_event(self.window.as_ref().unwrap(), &event);
        }

        // a UI that took the event keeps it out of `Input`
        let consumed = self
            .handler
            .as_ref()
            .is_some_and(AppHandler::event_consumed);

        match event {
            WindowEvent::CloseRequested => {
                // deliver the event to one final frame so the app can clean up
                self.close_requested = true;
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::Focused(false) => self.input.release_all(),
            WindowEvent::RedrawRequested => {
                let Some(window) = &self.window else { return };
                let (Some(resource), Some(handler)) = (&mut self.resource, &mut self.handler)
                else {
                    return;
                };
                let close_requested = self.close_requested;

                self.timer.update();
                handler.frame(window, resource, &self.input, &self.timer);
                self.input.end_frame();

                if close_requested || handler.exit_requested() {
                    event_loop.exit();
                } else {
                    #[cfg(not(target_os = "ios"))]
                    if self.config.control_flow == ControlFlow::Poll {
                        window.request_redraw();
                    }
                }
            }
            WindowEvent::Resized(size) => {
                if size.width == 0 || size.height == 0 {
                    return;
                }

                #[cfg(target_arch = "wasm32")]
                if let Some(canvas) = &self.canvas {
                    canvas.set_width(size.width);
                    canvas.set_height(size.height);
                }

                if let (Some(resource), Some(handler)) =
                    (self.resource.as_mut(), self.handler.as_mut())
                {
                    handler.resize(size.width, size.height, resource);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => self.input.update_key(event, consumed),
            WindowEvent::MouseInput { button, state, .. } => {
                self.input.update_mouse_button(button, state, consumed)
            }
            WindowEvent::CursorMoved { position, .. } => {
                let logical = position.to_logical::<f32>(self.scale_factor());
                self.input.update_cursor(logical.x, logical.y)
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let scale = self.scale_factor() as f32;
                let wheel_delta = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(pos) => pos.y as f32 / scale / 100.0,
                };
                self.input.update_scroll(wheel_delta, consumed);
            }
            WindowEvent::Touch(touch) => {
                let logical = touch.location.to_logical::<f32>(self.scale_factor());
                self.input
                    .update_touch(touch.id, touch.phase, logical.x, logical.y, consumed)
            }
            _ => {}
        }
    }

    fn scale_factor(&self) -> f64 {
        self.window
            .as_ref()
            .map(|window| window.scale_factor())
            .unwrap_or(1.0)
    }

    /// Fingers past the first never move the mouse, and the first one owns it until it lifts
    fn touch_as_mouse(&self, event: &WindowEvent) -> [Option<WindowEvent>; 2] {
        let WindowEvent::Touch(touch) = event else {
            return [None, None];
        };

        touch_as_mouse(
            self.config.emulate_mouse_from_touch,
            self.input.primary_touch(),
            touch,
        )
    }

    /// Creates a new runner with the given handler & configuration
    pub fn new(handler: H, config: AppConfig) -> Self {
        Self {
            handler: Some(handler),
            resource: None,
            window: None,
            proxy: None,
            input: Input::default(),
            timer: FrameTimer::default(),
            config,
            close_requested: false,
            #[cfg(target_arch = "wasm32")]
            canvas: None,
        }
    }

    /// Runs the app’s event loop on the current platform
    ///
    /// Handles Android, WASM and native setups, plus logging and user events
    pub fn run(mut self) {
        let mut event_loop_builder = EventLoop::<(R, H)>::with_user_event();
        #[cfg(target_os = "android")]
        {
            #[cfg(feature = "log")]
            android_logger::init_once(
                android_logger::Config::default().with_max_level(log::LevelFilter::Info),
            );

            use winit::platform::android::EventLoopBuilderExtAndroid;
            let android_app = ANDROID_APP.get().unwrap().clone();
            event_loop_builder.with_android_app(android_app);
        }

        let event_loop = event_loop_builder.build().unwrap();
        // On the web Poll runs winit's postTask loop, which Firefox coalesces with rendering;
        // request_redraw is requestAnimationFrame, so frames follow the display instead.
        let control_flow = match self.config.control_flow {
            #[cfg(target_arch = "wasm32")]
            ControlFlow::Poll => ControlFlow::Wait,
            flow => flow,
        };
        event_loop.set_control_flow(control_flow);
        self.proxy = Some(event_loop.create_proxy());

        #[cfg(target_arch = "wasm32")]
        {
            #[cfg(feature = "log")]
            {
                std::panic::set_hook(Box::new(console_error_panic_hook::hook));
                console_log::init_with_level(log::Level::Error).unwrap();
            }

            use winit::platform::web::EventLoopExtWebSys;
            wasm_bindgen_futures::spawn_local(async move {
                event_loop.spawn_app(self);
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            #[cfg(all(feature = "log", not(target_os = "android")))]
            env_logger::init_from_env(env_logger::Env::default().default_filter_or("error"));

            if let Err(err) = event_loop.run_app(&mut self) {
                eprintln!("event loop: {err}");
            }
        }
    }
}

/// The owning finger becomes a cursor move and a left click, so a tap reaches what a click reaches
fn touch_as_mouse(emulate: bool, primary: Option<u64>, touch: &Touch) -> [Option<WindowEvent>; 2] {
    let owns = match touch.phase {
        TouchPhase::Started => primary.is_none() || primary == Some(touch.id),
        _ => primary == Some(touch.id),
    };

    if !emulate || !owns {
        return [None, None];
    }

    let moved = WindowEvent::CursorMoved {
        device_id: touch.device_id,
        position: touch.location,
    };
    let button = |state| WindowEvent::MouseInput {
        device_id: touch.device_id,
        state,
        button: MouseButton::Left,
    };

    match touch.phase {
        TouchPhase::Started => [Some(moved), Some(button(ElementState::Pressed))],
        TouchPhase::Moved => [Some(moved), None],
        TouchPhase::Ended | TouchPhase::Cancelled => [None, Some(button(ElementState::Released))],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::event::DeviceId;

    fn finger(id: u64, phase: TouchPhase, x: f64, y: f64) -> Touch {
        Touch {
            device_id: DeviceId::dummy(),
            phase,
            location: (x, y).into(),
            force: None,
            id,
        }
    }

    fn is_press(event: &Option<WindowEvent>) -> bool {
        matches!(
            event,
            Some(WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            })
        )
    }

    #[test]
    fn the_first_finger_down_drives_the_mouse() {
        let down = touch_as_mouse(true, None, &finger(1, TouchPhase::Started, 10.0, 20.0));

        assert!(matches!(
            down[0],
            Some(WindowEvent::CursorMoved {
                position,
                ..
            }) if position.x == 10.0 && position.y == 20.0
        ));
        assert!(is_press(&down[1]));

        // a second finger lands where the mouse is not
        let second = touch_as_mouse(true, Some(1), &finger(2, TouchPhase::Started, 30.0, 40.0));
        assert!(second.iter().all(Option::is_none));
    }

    #[test]
    fn only_the_owning_finger_moves_and_releases_the_mouse() {
        let moved = touch_as_mouse(true, Some(1), &finger(1, TouchPhase::Moved, 15.0, 25.0));
        assert!(matches!(moved[0], Some(WindowEvent::CursorMoved { .. })));
        assert!(moved[1].is_none());

        let ended = touch_as_mouse(true, Some(1), &finger(1, TouchPhase::Ended, 15.0, 25.0));
        assert!(ended[0].is_none());
        assert!(matches!(
            ended[1],
            Some(WindowEvent::MouseInput {
                state: ElementState::Released,
                ..
            })
        ));

        let stranger = touch_as_mouse(true, Some(1), &finger(2, TouchPhase::Ended, 0.0, 0.0));
        assert!(stranger.iter().all(Option::is_none));
    }

    #[test]
    fn the_switch_turns_the_emulation_off() {
        let down = touch_as_mouse(false, None, &finger(1, TouchPhase::Started, 10.0, 20.0));

        assert!(down.iter().all(Option::is_none));
    }
}
