use egor::{
    app::{App, AppConfig, FrameContext},
    math::{Vec2, vec2},
    render::{Color, Graphics, TextBuilder},
};

/// A color from sRGB bytes, since `Color` takes linear components
fn srgb(hex: u32) -> Color {
    let channel = |byte: u8| {
        let s = byte as f32 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    let [r, g, b] = [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8].map(channel);
    Color::new([r, g, b, 1.0])
}

/// Builds one rich text line from colored spans
fn rich<'a>(
    gfx: &'a mut Graphics<'_>,
    spans: &[(&'a str, Color)],
    size: f32,
    wrap: Option<f32>,
) -> TextBuilder<'a, 'a> {
    let text = gfx.spans(spans.iter().copied()).size(size);
    match wrap {
        Some(width) => text.wrap(width),
        None => text,
    }
}

/// Draws a focused rule tooltip and returns the panel size it needed
fn tooltip(
    gfx: &mut Graphics,
    center: Vec2,
    parts: &[(&str, Color)],
    size: f32,
    wrap: Option<f32>,
) -> Vec2 {
    let text_size = rich(gfx, parts, size, wrap).measure();
    let padding = vec2(16.0, 12.0);
    let panel = text_size + padding * 2.0;
    let at = center - panel * 0.5;

    gfx.rect()
        .at(at + vec2(4.0, 5.0))
        .size(panel)
        .color(Color::new([0.0, 0.0, 0.0, 0.38]));
    gfx.rect().at(at).size(panel).color(srgb(0xC07A32));
    gfx.rect()
        .at(at + vec2(1.5, 1.5))
        .size(panel - vec2(3.0, 3.0))
        .color(srgb(0x12151D));

    rich(gfx, parts, size, wrap).at(at + padding);
    panel
}

fn main() {
    let text = srgb(0xD8D3C8);
    let value = srgb(0xFF605B);
    let stat = srgb(0xFFA33C);

    let rule = [
        ("If you have ", text),
        ("5", value),
        (" or fewer items, your items have ", text),
        ("+10%", value),
        (" ", text),
        ("Crit Chance", stat),
        (".", text),
    ];

    let long_rule = [
        ("If you have ", text),
        ("5", value),
        (" or fewer items, your items have ", text),
        ("+10%", value),
        (" ", text),
        ("Crit Chance", stat),
        (" and ", text),
        ("+5%", value),
        (" ", text),
        ("Attack Speed", stat),
        (".", text),
    ];

    App::new(AppConfig {
        title: "Egor Tooltip Demo".into(),
        width: Some(960),
        height: Some(640),
        ..Default::default()
    })
    .run(move |FrameContext { gfx, .. }| {
        let size = gfx.screen_size();
        gfx.clear(srgb(0x080A11));

        let padding = vec2(16.0, 12.0);
        let main_panel = rich(gfx, &rule, 17.0, None).measure() + padding * 2.0;
        let wrapped_panel = rich(gfx, &long_rule, 15.0, Some(300.0)).measure() + padding * 2.0;
        let gap = 28.0;
        let top = (size.y - main_panel.y - gap - wrapped_panel.y) * 0.5;

        tooltip(
            gfx,
            vec2(size.x * 0.5, top + main_panel.y * 0.5),
            &rule,
            17.0,
            None,
        );
        tooltip(
            gfx,
            vec2(
                size.x * 0.5,
                top + main_panel.y + gap + wrapped_panel.y * 0.5,
            ),
            &long_rule,
            15.0,
            Some(300.0),
        );
    });
}
