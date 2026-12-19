use egor::{
    app::{
        App, AppConfig, FrameContext, FullscreenMode, WindowEvent,
        egui::{self, Window},
    },
    math::vec2,
    render::{Color, Graphics},
};

const RESOLUTIONS: &[(u32, u32)] = &[
    (432, 240),
    (960, 540),
    (1024, 576),
    (1280, 720),
    (1600, 900),
    (1920, 1080),
    (2560, 1440),
];

#[derive(Default, Debug, Copy, Clone, PartialEq)]
enum WindowMode {
    #[default]
    Windowed,
    Borderless,
    Exclusive,
}

struct Settings {
    window: WindowMode,
    vsync: bool,
    resolution: (u32, u32),
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            window: Default::default(),
            vsync: Default::default(),
            resolution: RESOLUTIONS[3],
        }
    }
}

fn render_grid<'a>(gfx: &mut Graphics<'a>, bounds: (u32, u32), step: usize, highlight: usize) {
    let primary = Color::WHITE;
    let secondary = Color::new([1.0, 1.0, 1.0, 0.2]);

    for (i, x) in (0..bounds.0).step_by(step).enumerate() {
        let x = x as f32;
        gfx.path()
            .begin(vec2(x, 0.0))
            .line_to(vec2(x, bounds.1 as f32))
            .stroke_color(if i.rem_euclid(highlight) == 0 {
                primary
            } else {
                secondary
            });
    }

    for (i, y) in (0..bounds.1).step_by(step).enumerate() {
        let y = y as f32;
        gfx.path()
            .begin(vec2(0.0, y))
            .line_to(vec2(bounds.0 as f32, y))
            .stroke_color(if i.rem_euclid(highlight) == 0 {
                primary
            } else {
                secondary
            });
    }
}

fn main() {
    let mut settings = Settings::default();

    let config = AppConfig {
        title: "Egor Settings Demo".to_string(),
        min_size: Some(RESOLUTIONS.first().unwrap().to_owned()),
        max_size: Some(RESOLUTIONS.last().unwrap().to_owned()),
        size: Some(settings.resolution),
        ..Default::default()
    };

    App::new(config).vsync(settings.vsync).run(
        move |FrameContext {
                  gfx,
                  input,
                  timer,
                  egui_ctx,
                  app,
                  events,
              }| {
            for event in events.iter() {
                if let WindowEvent::Resized(_physical_size) = event {
                    // TODO handle user resize
                }
            }

            let mouse_pos = gfx.camera().screen_to_world(input.mouse_position().into());

            gfx.clear(Color::BLACK);

            render_grid(gfx, settings.resolution, 16, 5);

            gfx.text(&format!("{mouse_pos:?}"))
                .at(mouse_pos)
                .color(Color::WHITE);

            Window::new("Settings").show(egui_ctx, |ui| {
                ui.label(format!("FPS: {}", timer.fps));
                {
                    let mut selected = settings.window;
                    egui::ComboBox::from_label("Window")
                        .selected_text(format!("{selected:?}"))
                        .show_ui(ui, |ui| {
                            for mode in [
                                WindowMode::Windowed,
                                WindowMode::Borderless,
                                WindowMode::Exclusive,
                            ] {
                                ui.selectable_value(&mut selected, mode, format!("{:?}", mode));
                            }
                        });
                    if selected != settings.window {
                        settings.window = selected;
                        app.set_fullscreen(match settings.window {
                            WindowMode::Windowed => FullscreenMode::Windowed,
                            WindowMode::Borderless => FullscreenMode::Borderless,
                            WindowMode::Exclusive => FullscreenMode::Exclusive {
                                width: settings.resolution.0,
                                height: settings.resolution.1,
                                refresh_rate_millihertz: None,
                            },
                        });
                    }
                }
                {
                    let mut selected = settings.resolution;
                    egui::ComboBox::from_label("Resolution")
                        .selected_text(format!("{selected:?}"))
                        .show_ui(ui, |ui| {
                            for resolution in RESOLUTIONS {
                                ui.selectable_value(
                                    &mut selected,
                                    *resolution,
                                    format!("{:?}", resolution),
                                );
                            }
                        });
                    if selected != settings.resolution {
                        settings.resolution = selected;
                        // NOTE selecting a larger resolution than your screen results in
                        // crashing set_scissor_rect command
                        println!("{:?}", gfx.screen_size());
                        match app.fullscreen() {
                            FullscreenMode::Windowed => {
                                app.set_size(settings.resolution.0, settings.resolution.1);
                            }
                            FullscreenMode::Borderless => {
                                app.set_size(settings.resolution.0, settings.resolution.1);
                            }
                            FullscreenMode::Exclusive {
                                refresh_rate_millihertz,
                                ..
                            } => {
                                app.set_fullscreen(FullscreenMode::Exclusive {
                                    width: settings.resolution.0,
                                    height: settings.resolution.1,
                                    refresh_rate_millihertz,
                                });
                            }
                        }
                    }
                }

                let vsync = ui.checkbox(&mut settings.vsync, "Vsync");
                if vsync.changed() {
                    app.set_vsync(settings.vsync);
                }

                if ui.button("Exit").clicked() {
                    app.exit()
                }
            });
        },
    );
}
