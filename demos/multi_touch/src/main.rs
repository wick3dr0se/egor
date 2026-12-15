use std::{collections::HashMap, f32::consts::TAU};

use egor::{
    app::{App, AppConfig, FrameContext},
    input::MouseButton,
    math::{Vec2, vec2},
    render::{Align, Color},
};

const TRAIL: usize = 20;
const LIFE: f32 = 1.1;
const BG: Color = Color::new([0.03, 0.04, 0.06, 1.0]);

const PALETTE: [Color; 5] = [
    Color::new([0.36, 0.95, 0.58, 1.0]),
    Color::new([0.36, 0.62, 0.98, 1.0]),
    Color::new([0.86, 0.48, 0.98, 1.0]),
    Color::new([0.98, 0.72, 0.36, 1.0]),
    Color::new([0.98, 0.42, 0.52, 1.0]),
];

fn accent(id: u64) -> Color {
    PALETTE[id as usize % PALETTE.len()]
}

fn fade(color: Color, alpha: f32) -> Color {
    let [r, g, b, _] = color.components();
    Color::new([r, g, b, alpha])
}

fn ring(center: Vec2, radius: f32, segments: usize) -> Vec<Vec2> {
    (0..segments)
        .map(|i| {
            let turn = i as f32 / segments as f32 * TAU;
            center + vec2(turn.cos(), turn.sin()) * radius
        })
        .collect()
}

fn star(center: Vec2, radius: f32, waist: f32, spin: f32, points: usize) -> Vec<Vec2> {
    (0..points * 2)
        .map(|i| {
            let turn = i as f32 / (points * 2) as f32 * TAU + spin;
            let r = if i % 2 == 0 { radius } else { waist };
            center + vec2(turn.cos(), turn.sin()) * r
        })
        .collect()
}

fn main() {
    let mut trails: HashMap<u64, Vec<Vec2>> = HashMap::new();
    let mut ripples: Vec<(Vec2, f32)> = Vec::new();
    let mut zoom = 1.0_f32;
    let mut spin = 0.0_f32;
    let mut time = 0.0_f32;
    let mut twist: Option<f32> = None;

    App::new(AppConfig {
        title: "Egor Multi Touch".into(),
        ..Default::default()
    })
    .run(
        move |FrameContext {
                  gfx, input, timer, ..
              }| {
            let dt = timer.delta;
            time += dt;
            gfx.clear(BG);

            let fingers: Vec<(u64, Vec2)> = input
                .touches()
                .filter_map(|id| input.touch_position(id).map(|(x, y)| (id, vec2(x, y))))
                .collect();

            for &(id, pos) in &fingers {
                let trail = trails.entry(id).or_default();
                if trail.last().is_none_or(|last| (*last - pos).length() > 2.0) {
                    trail.push(pos);
                    if trail.len() > TRAIL {
                        trail.remove(0);
                    }
                }
                if input.touch_started(id) {
                    ripples.push((pos, 0.0));
                }
            }
            // a lifted finger takes its ribbon with it
            trails.retain(|id, _| fingers.iter().any(|finger| finger.0 == *id));

            for ripple in &mut ripples {
                ripple.1 += dt;
            }
            ripples.retain(|ripple| ripple.1 < LIFE);

            // two fingers pull the crystal apart and twist it, one finger paints
            let mut target = 1.0 + 0.05 * (time * 1.1).sin();
            if let [(_, a), (_, b), ..] = fingers.as_slice() {
                let span = *b - *a;
                let angle = span.y.atan2(span.x);
                if let Some(last) = twist {
                    let delta = angle - last;
                    spin += delta - (delta / TAU).round() * TAU;
                }
                twist = Some(angle);
                target = (span.length() / 160.0).clamp(0.35, 2.6);
            } else {
                twist = None;
                spin += dt * 0.3;
            }
            zoom += (target - zoom) * (1.0 - (-9.0 * dt).exp());

            let center = match fingers.as_slice() {
                [(_, a), (_, b), ..] => (*a + *b) * 0.5,
                _ => gfx.screen_size() * 0.5,
            };

            for (id, trail) in &trails {
                let color = accent(*id);
                for (step, pair) in trail.windows(2).enumerate() {
                    let t = (step + 1) as f32 / TRAIL as f32;
                    gfx.polyline()
                        .points(pair)
                        .thickness(16.0 + 20.0 * t)
                        .color(fade(color, 0.03 + 0.1 * t))
                        .layer(1)
                        .screen();
                    gfx.polyline()
                        .points(pair)
                        .thickness(2.5 + 9.0 * t)
                        .color(fade(color, 0.12 + 0.75 * t))
                        .layer(2)
                        .screen();
                }
            }

            for (pos, age) in &ripples {
                let left = 1.0 - age / LIFE;
                let points = ring(*pos, 18.0 + age * 240.0, 40);
                gfx.polyline()
                    .points(&points)
                    .closed(true)
                    .thickness(1.0 + 2.0 * left)
                    .color(fade(Color::WHITE, left * 0.5))
                    .layer(3)
                    .screen();
            }

            let radius = 128.0 * zoom;
            for step in 0..12 {
                let start = spin + step as f32 / 12.0 * TAU;
                let arc = [
                    center + vec2(start.cos(), start.sin()) * radius,
                    center + vec2((start + 0.22).cos(), (start + 0.22).sin()) * radius,
                ];
                gfx.polyline()
                    .points(&arc)
                    .thickness(2.0)
                    .color(fade(PALETTE[3], 0.3))
                    .layer(4)
                    .screen();
            }

            let outer = star(center, 96.0 * zoom, 40.0 * zoom, spin, 12);
            let inner = star(center, 54.0 * zoom, 22.0 * zoom, spin, 6);
            gfx.polygon()
                .at(center)
                .radius(96.0 * zoom)
                .segments(48)
                .color(fade(PALETTE[2], 0.05))
                .layer(4)
                .screen();
            gfx.polyline()
                .points(&outer)
                .closed(true)
                .thickness(2.0)
                .color(fade(PALETTE[2], 0.85))
                .layer(5)
                .screen();
            gfx.polyline()
                .points(&inner)
                .closed(true)
                .thickness(1.5)
                .color(fade(PALETTE[1], 0.6))
                .layer(5)
                .screen();
            gfx.polygon()
                .at(center)
                .radius(9.0 * zoom)
                .segments(24)
                .color(fade(PALETTE[2], 0.95))
                .layer(6)
                .screen();

            for &(id, pos) in &fingers {
                let color = accent(id);
                for (halo, alpha) in [(52.0, 0.05), (34.0, 0.1), (19.0, 0.2)] {
                    gfx.polygon()
                        .at(pos)
                        .radius(halo)
                        .segments(32)
                        .color(fade(color, alpha))
                        .layer(6)
                        .screen();
                }
                gfx.polygon()
                    .at(pos)
                    .radius(6.5)
                    .segments(20)
                    .color(Color::WHITE)
                    .layer(7)
                    .screen();
            }

            // the emulated mouse sits on the first finger, so it only shows itself alone
            let (x, y) = input.mouse_position();
            if fingers.is_empty() && (x, y) != (0.0, 0.0) {
                let radius = if input.mouse_held(MouseButton::Left) {
                    18.0
                } else {
                    11.0
                };
                let points = ring(vec2(x, y), radius, 24);
                gfx.polyline()
                    .points(&points)
                    .closed(true)
                    .thickness(1.5)
                    .color(Color::new([1.0, 1.0, 1.0, 0.35]))
                    .layer(7)
                    .screen();
            }

            if fingers.len() > 1 {
                // a fixed readout, so a pinch past the screen edge cannot push it out of view
                gfx.text(&format!("pinch {zoom:.2}x"))
                    .at(vec2(18.0, 24.0))
                    .anchor(Align::TopLeft)
                    .size(13.0)
                    .color(fade(Color::WHITE, 0.6))
                    .layer(8)
                    .screen();
            }

            let height = gfx.screen_size().y;
            gfx.text("drag to paint, pinch and twist with two fingers")
                .at(vec2(18.0, height - 28.0))
                .size(14.0)
                .color(Color::new([0.55, 0.6, 0.72, 1.0]))
                .layer(8)
                .screen();
        },
    );
}
