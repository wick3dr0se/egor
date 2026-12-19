use egor::{
    app::{App, AppConfig, FrameContext},
    math::{Rect, Vec2, vec2},
    render::Color,
};

const WORLD: Vec2 = vec2(2400.0, 1600.0);
const MAP_SIZE: Vec2 = vec2(220.0, 160.0);
const MAP_SCALE: f32 = 0.14;

fn main() {
    let landmarks = [
        (vec2(220.0, 180.0), vec2(360.0, 220.0), [0.16, 0.32, 0.40]),
        (vec2(780.0, 120.0), vec2(300.0, 260.0), [0.35, 0.24, 0.16]),
        (vec2(1320.0, 220.0), vec2(420.0, 180.0), [0.18, 0.36, 0.28]),
        (vec2(1920.0, 160.0), vec2(280.0, 300.0), [0.33, 0.18, 0.30]),
        (vec2(260.0, 760.0), vec2(280.0, 320.0), [0.32, 0.28, 0.15]),
        (vec2(1120.0, 700.0), vec2(440.0, 280.0), [0.15, 0.26, 0.36]),
        (vec2(1880.0, 760.0), vec2(320.0, 240.0), [0.26, 0.18, 0.32]),
        (vec2(520.0, 1240.0), vec2(380.0, 200.0), [0.16, 0.34, 0.32]),
        (vec2(1240.0, 1180.0), vec2(300.0, 280.0), [0.38, 0.24, 0.18]),
        (vec2(1980.0, 1220.0), vec2(260.0, 220.0), [0.24, 0.32, 0.20]),
    ];
    let mut time = 0.0_f32;
    let mut zoom = 1.0_f32;

    App::new(AppConfig {
        title: "Egor Minimap Demo".into(),
        size: Some((960, 540)),
        ..Default::default()
    })
    .run(move |ctx| {
        let FrameContext {
            gfx, input, timer, ..
        } = ctx;
        time += timer.delta;
        let scroll = input.mouse_scroll();
        if scroll != 0.0 {
            zoom = (zoom * (1.0 + scroll * 0.1)).clamp(0.6, 2.2);
        }
        let screen = gfx.screen_size();
        let center = WORLD * 0.5;
        // Snap the camera and minimap to physical pixels so thin grid lines keep a
        // fixed coverage pattern instead of crawling between pixels as they move.
        let scale = gfx.scale_factor();
        let snap = |p: Vec2| (p * scale).round() / scale;
        let player = snap(center + vec2((time * 0.31).cos() * 760.0, (time * 0.43).sin() * 430.0));

        gfx.camera().set_zoom(zoom).center(player);
        gfx.clear(Color::new([0.025, 0.035, 0.045, 1.0]));

        let grid = Color::new([0.11, 0.16, 0.20, 0.65]);
        for x in (0..=WORLD.x as i32).step_by(320) {
            gfx.line(vec2(x as f32, 0.0), vec2(x as f32, WORLD.y))
                .thickness(1.5)
                .color(grid);
        }
        for y in (0..=WORLD.y as i32).step_by(320) {
            gfx.line(vec2(0.0, y as f32), vec2(WORLD.x, y as f32))
                .thickness(1.5)
                .color(grid);
        }

        for &(pos, size, rgb) in &landmarks {
            gfx.rect()
                .at(pos)
                .size(size)
                .color(Color::new([rgb[0], rgb[1], rgb[2], 1.0]));
        }

        gfx.polygon()
            .at(player)
            .radius(30.0)
            .segments(24)
            .color(Color::new([0.20, 0.75, 1.0, 0.18]));
        gfx.polygon()
            .at(player)
            .radius(10.0)
            .segments(16)
            .color(Color::new([0.78, 0.96, 1.0, 1.0]));

        let panel = Rect::new(vec2(screen.x - MAP_SIZE.x - 20.0, 20.0), MAP_SIZE);
        gfx.rect()
            .at(panel.position)
            .size(panel.size)
            .color(Color::new([0.015, 0.025, 0.035, 1.0]))
            .screen()
            .layer(20);

        let map_origin = snap(panel.position + panel.size * 0.5 - player * MAP_SCALE);
        gfx.with_clip(panel, |gfx| {
            for x in (0..=WORLD.x as i32).step_by(320) {
                let a = map_origin + vec2(x as f32, 0.0) * MAP_SCALE;
                let b = map_origin + vec2(x as f32, WORLD.y) * MAP_SCALE;
                gfx.line(a, b)
                    .thickness(1.0)
                    .color(Color::new([0.09, 0.14, 0.18, 0.9]))
                    .screen()
                    .layer(21);
            }
            for y in (0..=WORLD.y as i32).step_by(320) {
                let a = map_origin + vec2(0.0, y as f32) * MAP_SCALE;
                let b = map_origin + vec2(WORLD.x, y as f32) * MAP_SCALE;
                gfx.line(a, b)
                    .thickness(1.0)
                    .color(Color::new([0.09, 0.14, 0.18, 0.9]))
                    .screen()
                    .layer(21);
            }
            for &(pos, size, rgb) in &landmarks {
                gfx.rect()
                    .at(map_origin + pos * MAP_SCALE)
                    .size(size * MAP_SCALE)
                    .color(Color::new([rgb[0] * 1.4, rgb[1] * 1.4, rgb[2] * 1.4, 1.0]))
                    .screen()
                    .layer(22);
            }
            gfx.polygon()
                .at(panel.position + panel.size * 0.5)
                .radius(5.0)
                .segments(12)
                .color(Color::new([1.0, 0.88, 0.35, 1.0]))
                .screen()
                .layer(23);
        });

        let p = panel.position;
        let s = panel.size;
        gfx.polyline()
            .points(&[
                p,
                vec2(p.x + s.x, p.y),
                vec2(p.x + s.x, p.y + s.y),
                vec2(p.x, p.y + s.y),
            ])
            .closed(true)
            .thickness(2.0)
            .color(Color::new([0.34, 0.44, 0.54, 1.0]))
            .screen()
            .layer(24);
    });
}
