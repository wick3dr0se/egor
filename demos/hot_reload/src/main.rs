use egor::{
    app::{App, AppConfig, FrameContext},
    math::vec2,
    render::Color,
};

fn main() {
    let mut elapsed = 0.0_f32;

    App::new(AppConfig {
        title: "Egor Hot Reload Demo".into(),
        size: Some((800, 600)),
        ..Default::default()
    })
    .run(move |FrameContext { gfx, timer, .. }| {
        elapsed += timer.delta;

        // HOT RELOAD: edit these values and save while the app runs.
        let speed = 2.3;
        let background = Color::new([0.96, 0.94, 0.89, 1.0]);
        let accent = Color::new([0.92, 0.36, 0.18, 1.0]);

        let size = gfx.screen_size();
        gfx.clear(background);

        let track_y = size.y * 0.5;
        let track_x = 70.0;
        let track_w = size.x - 140.0;
        gfx.rect()
            .at(vec2(track_x, track_y))
            .size(vec2(track_w, 6.0))
            .color(Color::new([0.2, 0.2, 0.24, 1.0]));

        let travel = (elapsed * speed).sin().abs();
        gfx.polygon()
            .at(vec2(track_x + travel * track_w, track_y - 42.0))
            .radius(42.0)
            .segments(40)
            .color(accent);
    });
}
