mod hook;
mod offscreen;
mod scene;

use crate::{hook::PostHook, offscreen::OffscreenFx};
use egor::{
    app::{App, AppConfig, FrameContext},
    math::vec2,
};

fn main() {
    let mut offscreen = OffscreenFx::new();
    let mut elapsed = 0.0_f32;

    App::new(AppConfig {
        title: "Egor Post-processing Demo".into(),
        size: Some((1040, 560)),
        ..Default::default()
    })
    .with_hook(PostHook::new())
    .run(move |FrameContext { gfx, timer, .. }| {
        elapsed += timer.delta;

        let size = gfx.screen_size();
        let half = vec2(size.x * 0.5, size.y);

        gfx.clear(scene::background());
        offscreen.draw(gfx, half, elapsed);
    });
}
