use egor::{
    math::{Vec2, vec2},
    render::{Color, Graphics},
};

pub fn background() -> Color {
    Color::new([0.04, 0.05, 0.11, 1.0])
}

pub fn draw_scene(
    gfx: &mut Graphics,
    origin: Vec2,
    size: Vec2,
    t: f32,
    title: &str,
    subtitle: &str,
) {
    let radius = (size.x * 0.16).min(size.y * 0.13);

    gfx.polygon()
        .at(origin + vec2(size.x * 0.22, size.y * 0.58))
        .radius(radius)
        .segments(48)
        .color(Color::new([0.2, 0.65, 1.0, 1.0]));
    gfx.polygon()
        .at(origin + vec2(size.x * 0.5, size.y * 0.57))
        .radius(radius * 1.05)
        .segments(4)
        .rotate(t * 0.45)
        .color(Color::new([1.0, 0.38, 0.55, 1.0]));
    gfx.polygon()
        .at(origin + vec2(size.x * 0.78, size.y * 0.58))
        .radius(radius * 0.85)
        .segments(6)
        .rotate(-t * 0.55)
        .color(Color::new([1.0, 0.78, 0.2, 1.0]));

    gfx.text(title)
        .at(origin + vec2(24.0, 22.0))
        .size(28.0)
        .color(Color::WHITE);
    gfx.text(subtitle)
        .at(origin + vec2(26.0, 58.0))
        .size(14.0)
        .color(Color::new([0.78, 0.84, 0.98, 1.0]));
}
