use crate::scene;
use egor::{
    math::{Vec2, vec2},
    render::{Color, Graphics, OffscreenTarget, Shader},
};

const COMMON: &str = include_str!("../shaders/common.wgsl");
const POST: &str = include_str!("../shaders/post.wgsl");

pub struct OffscreenFx {
    target: Option<OffscreenTarget>,
    shader: Option<Shader>,
}

impl OffscreenFx {
    pub fn new() -> Self {
        Self {
            target: None,
            shader: None,
        }
    }

    pub fn draw(&mut self, gfx: &mut Graphics, size: Vec2, t: f32) {
        let wanted = (size.x as u32, size.y as u32);
        if self
            .target
            .as_ref()
            .is_none_or(|target| target.size() != wanted)
        {
            self.target = Some(gfx.create_offscreen(wanted.0, wanted.1));
        }
        if self.shader.is_none() {
            let source = format!("{COMMON}{POST}");
            self.shader = Some(gfx.load_shader(&source, &[]));
        }

        let target = self.target.as_mut().unwrap();
        gfx.render_offscreen(target, |gfx| {
            gfx.clear(scene::background());
            scene::draw_scene(
                gfx,
                vec2(0., 0.),
                size,
                t,
                "without hook",
                "OffscreenTarget + Shader",
            );
        });

        let shader = self.shader.as_ref().unwrap();
        let texture = target.texture();
        gfx.with_shader(shader, |gfx| {
            gfx.rect()
                .at(vec2(0., 0.))
                .size(size)
                .texture(texture)
                .color(Color::WHITE);
        });
    }
}
