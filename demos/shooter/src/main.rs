mod animation;
mod tilemap;

use rand::Rng;

use egor::{
    app::{App, AppConfig, FrameContext, WindowEvent},
    input::{KeyCode, MouseButton},
    math::{Rect, Vec2, vec2},
    render::{Align, Color, OffscreenTarget, Pivot, Texture},
};

use crate::{animation::SpriteAnim, tilemap::EgorMap};

const PLAYER_RADIUS: f32 = 32.0;
const BULLET_SIZE: Vec2 = vec2(5.0, 10.0);

#[derive(Default)]
struct Resources {
    minimap: Option<OffscreenTarget>,
    player_tex: Option<Texture>,
    enemy_tex: Option<Texture>,
}

struct Bullet {
    pos: Vec2,
    vel: Vec2,
    flash: Option<f32>,
}

struct Entity {
    pos: Vec2,
    radius: f32,
    speed: f32,
    hp: f32,
    flash: f32,
    vel: Vec2,
}

impl Entity {
    fn new(pos: Vec2) -> Self {
        Self {
            pos,
            radius: PLAYER_RADIUS,
            speed: 200.0,
            hp: 100.0,
            flash: 0.0,
            vel: Vec2::ZERO,
        }
    }
}

impl Entity {
    fn hit(&mut self, damage: f32) {
        self.hp = (self.hp - damage).max(0.0);
        self.flash = 0.1;
    }
    fn walk(&mut self, map: &EgorMap, delta: f32) {
        if self.hp > 0.0 {
            self.pos = map.slide(self.pos, self.radius * 0.9, self.vel * self.speed * delta)
        }
    }
}
struct GameState {
    player: Entity,
    player_anim: SpriteAnim,
    enemies: Vec<Entity>,
    enemy_anim: SpriteAnim,
    bullets: Vec<Bullet>,
    wave: usize,
    kills: usize,
    hp: f32,
    fire_cd: f32,
    fire_rate: f32,
    spread: usize,
    game_over: bool,
    ticker: f32,
    spin: f32,
    look: Vec2,
}

impl GameState {
    fn new(map: &EgorMap) -> Self {
        let start = map.spawn("player").unwrap_or_else(|| map.tile_px() * 24.0);
        Self {
            player_anim: SpriteAnim::new(3, 6, 16, 0.15),
            game_over: false,
            player: Entity::new(start),
            enemies: spawn_wave(map, start, 7, (90.0, 170.0), 1.0),
            enemy_anim: SpriteAnim::new(2, 6, 11, 0.15),
            bullets: vec![],
            wave: 1,
            kills: 0,
            hp: 1.0,
            fire_cd: 0.0,
            fire_rate: 2.0,
            spread: 1,
            ticker: 0.0,
            spin: 0.0,
            look: Vec2::ZERO,
        }
    }
    fn bar(&self, fps: u32) -> String {
        format!(
            "WAVE {}      KILLS {}      HP {:.0}      FIRE {:.1}/s      SPREAD {}      FPS {}      WASD MOVE      MOUSE AIM      CLICK FIRE      ",
            self.wave, self.kills, self.player.hp, self.fire_rate, self.spread, fps
        )
    }
}

impl GameState {
    fn update_bullets(&mut self, map: &EgorMap, delta: f32) {
        self.bullets.retain_mut(|b| {
            if let Some(flash) = b.flash.as_mut() {
                *flash = (*flash - delta * 10.0).max(0.0);
                *flash > 0.0
            } else {
                b.pos += b.vel * delta;
                for e in self.enemies.iter_mut() {
                    if e.pos.distance_squared(b.pos) < e.radius * e.radius {
                        e.hit(1.0);
                        b.flash = Some(1.0);
                        break;
                    }
                }

                let offscreen = (b.pos - self.player.pos).length() > 2000.0;
                if offscreen || map.solid_at(b.pos) {
                    b.flash = Some(1.0);
                }
                true
            }
        });
    }
}

fn spawn_wave(
    map: &EgorMap,
    position: Vec2,
    count: usize,
    speed: (f32, f32),
    hp: f32,
) -> Vec<Entity> {
    let mut rng = rand::thread_rng();
    (0..count)
        .filter_map(|_| {
            // check the whole body, not just the center point
            let pos = (0..40).find_map(|_| {
                let a = rng.gen_range(0.0..std::f32::consts::TAU);
                let d = rng.gen_range(220.0..520.0);
                let pos = position + vec2(a.cos(), a.sin()) * d;
                (!map.overlaps_wall(pos, PLAYER_RADIUS - 0.01)).then_some(pos)
            })?;

            Some(Entity {
                pos,
                radius: PLAYER_RADIUS,
                speed: rng.gen_range(speed.0..speed.1),
                hp,
                flash: 0.0,
                vel: Vec2::ZERO,
            })
        })
        .collect()
}

fn spawn_bullets(from: Vec2, dir: Vec2, count: usize) -> Vec<Bullet> {
    let angle = dir.angle_to(Vec2::X);
    let spread = (count as f32 - 1.0) * 0.1;
    let half = (count as f32 - 1.0) / 2.0;

    (0..count)
        .map(|i| {
            let offset = (i as f32 - half) * spread / half.max(1.0);
            let a = angle + offset;
            Bullet {
                pos: from,
                vel: Vec2::from_angle(-a) * 500.0,
                flash: None,
            }
        })
        .collect()
}

fn main() {
    let mut map = EgorMap::new(include_str!("../assets/map.json"));

    let mut state = GameState::new(&map);

    let mut res = Resources::default();

    let app = App::new(AppConfig {
        title: "Egor Shooter Demo".into(),
        ..AppConfig::default()
    });

    app.run(
        move |FrameContext {
                  gfx,
                  input,
                  timer,
                  events,
                  ..
              }| {
            for event in events.iter() {
                if event == &WindowEvent::CloseRequested {
                    println!("Quitting already? Don't be a sore loser");
                    println!("Final Wave: {}", state.wave);
                    println!("Killed {} zombies", state.kills);
                    state.game_over = true;
                }
            }

            if res.minimap.is_none() {
                map.load_tileset(gfx, include_bytes!("../assets/tiles.png"), "tiles.png");
                res.player_tex = Some(gfx.load_texture(include_bytes!("../assets/soldier.png")));
                res.enemy_tex = Some(gfx.load_texture(include_bytes!("../assets/zombie.png")));
                res.minimap = Some(gfx.create_offscreen(200, 200));
                return;
            }

            let screen_size = gfx.screen_size();

            // Broadcast style HUD: a clipped ticker, so long text stays in its bar
            state.ticker += timer.delta * 90.0;
            let bar = Rect::new(vec2(0.0, screen_size.y - 52.0), vec2(screen_size.x, 52.0));
            let f = state.player.flash;
            gfx.rect()
                .at(bar.position)
                .size(bar.size)
                .color(Color::new([0.05 + f, 0.06 - f, 0.09 - f, 0.92]))
                .layer(50)
                .screen();

            let line = state.bar(timer.fps);
            let span = 1300.0;
            let offset = state.ticker % span;
            gfx.with_clip(bar, |gfx| {
                for i in 0..2 {
                    gfx.text(&line)
                        .at(vec2(i as f32 * span - offset, bar.position.y + 17.0))
                        .size(18.0)
                        .color(Color::new([0.72, 0.83, 1.0, 1.0]))
                        .layer(51)
                        .screen();
                }
            });

            if state.game_over {
                if input.key_pressed(KeyCode::Space) {
                    state = GameState::new(&map);
                }
                gfx.text("GAME OVER")
                    .layer(100)
                    .color(Color::RED)
                    .size(32.0)
                    .bold()
                    .in_rect(Rect::new(Vec2::ZERO, screen_size), Align::MiddleCenter);
                gfx.text("SPACE TO RESTART")
                    .layer(100)
                    .color(Color::RED)
                    .size(24.0)
                    .bold()
                    .in_rect(
                        Rect::new(Vec2::ZERO + vec2(0.0, 48.0), screen_size),
                        Align::MiddleCenter,
                    );
                return;
            }

            let cursor: Vec2 = input.mouse_position().into();

            // shift the camera toward the cursor for a look ahead
            let lead = ((cursor - screen_size * 0.5) * 0.14).clamp_length_max(80.0);
            state.look += (lead - state.look) * (1.0 - (-6.0 * timer.delta).exp());
            // aim with the rotation currently on screen
            gfx.camera()
                .set_zoom(1.6)
                .center(state.player.pos + state.look)
                .set_rotation(state.spin);

            // cursor to world, with the rotation applied
            let aim = gfx.camera().screen_to_world(cursor);
            let aim_dir = (aim - state.player.pos).try_normalize().unwrap_or(Vec2::Y);

            // cursor position drives the lean, aim depends on rotation and would feed back
            let lean = (cursor.x / screen_size.x - 0.5) * 0.20;
            state.spin += (lean - state.spin) * (1.0 - (-8.0 * timer.delta).exp());
            gfx.camera().set_rotation(state.spin);

            gfx.clear(Color::new([0.01 + state.player.flash * 5.0, 0.0, 0.0, 1.0]));
            map.render(gfx);

            // World text follows the camera and stays a constant pixel size, anchored
            // bottom-center so it sits above the player rather than starting at them.
            gfx.text("player")
                .at(state.player.pos - vec2(0.0, 20.0))
                .anchor(Align::BottomCenter)
                .size(14.0)
                .color(Color::BLACK)
                .layer(10)
                .world();

            state.fire_cd -= timer.delta;
            if input.mouse_held(MouseButton::Left) && state.fire_cd <= 0.0 {
                state.bullets.extend(spawn_bullets(
                    state.player.pos + aim_dir * PLAYER_RADIUS + aim_dir.perp() * 5.0,
                    aim_dir,
                    state.spread,
                ));
                state.fire_cd = 1.0 / state.fire_rate;
                state.spin -= aim_dir.x * 0.02;
            }
            {
                // apply movement
                for e in state.enemies.iter_mut() {
                    let to_player = state.player.pos - e.pos;
                    e.vel = to_player.normalize_or_zero();
                    e.walk(&map, timer.delta);
                    if to_player.length() < PLAYER_RADIUS {
                        state.player.hit(1.0);
                        if state.player.hp <= 0.0 {
                            state.game_over = true;
                        }
                    }
                    e.flash = (e.flash - timer.delta).max(0.0);
                }
                let dx = input.keys_held(&[KeyCode::KeyD, KeyCode::ArrowRight]) as i8
                    - input.keys_held(&[KeyCode::KeyA, KeyCode::ArrowLeft]) as i8;
                let dy = input.keys_held(&[KeyCode::KeyS, KeyCode::ArrowDown]) as i8
                    - input.keys_held(&[KeyCode::KeyW, KeyCode::ArrowUp]) as i8;
                state.player.vel = vec2(dx as f32, dy as f32).normalize_or_zero();
                state.player.walk(&map, timer.delta);
                state.player.flash = (state.player.flash - timer.delta).max(0.0);
            }
            {
                // hits
                state.update_bullets(&map, timer.delta);
                let enemies_before = state.enemies.len();
                state.enemies.retain(|e| e.hp > 0.0 || e.flash > 0.0);
                state.kills += enemies_before - state.enemies.len();
                if state.enemies.is_empty() {
                    state.wave += 1;
                    if state.wave.is_multiple_of(3) {
                        state.hp *= 1.1;
                        state.spread = (state.spread + 1).min(20);
                    }
                    state.fire_rate += 0.1;
                    state.enemies = spawn_wave(
                        &map,
                        state.player.pos,
                        (state.wave + 2) * 3,
                        (
                            90. + state.wave as f32 * 3.0,
                            170. + state.wave as f32 * 3.0,
                        ),
                        state.hp,
                    );
                }
            }
            for b in state.bullets.iter() {
                let (angle, color) = b
                    .flash
                    .map(|f| (f * 12345.0, Color::new([1., 1., f, 1.])))
                    .unwrap_or((b.vel.to_angle(), Color::new([1., 1., 0., 1.])));
                gfx.rect()
                    .at(b.pos)
                    .size(BULLET_SIZE)
                    .angle(angle)
                    .color(color);
            }

            state.enemy_anim.update(timer.delta);
            for e in &mut state.enemies {
                gfx.rect()
                    .at(e.pos)
                    .pivot(Pivot::Center)
                    .angle(e.vel.to_angle())
                    .texture(&res.enemy_tex)
                    .color(if e.flash > 0.0 {
                        Color::RED
                    } else {
                        Color::WHITE
                    })
                    .uv(state.enemy_anim.uv());
            }

            gfx.rect()
                .at(state.player.pos)
                .pivot(Pivot::Center)
                .angle(aim_dir.to_angle())
                .color(if state.player.flash > 0.0 {
                    Color::RED
                } else {
                    Color::WHITE
                })
                .texture(&res.player_tex)
                .uv(if state.player.vel.length_squared() > 0.1 {
                    state.player_anim.update(timer.delta * 2.0);
                    state.player_anim.uv()
                } else {
                    state.player_anim.frame_uv(0)
                });

            if let Some(minimap) = &mut res.minimap {
                gfx.render_offscreen(minimap, |gfx| {
                    gfx.clear(Color::BLACK);

                    // fit the whole map into the target, whose size the camera holds
                    let size = gfx.screen_size();
                    let (mw, mh) = map.dimensions();
                    let (tw, th) = map.tile_size();
                    gfx.camera()
                        .set_zoom(size.x / (mw as f32 * tw).max(mh as f32 * th))
                        .center(vec2(mw as f32 * tw, mh as f32 * th) * 0.5);
                    map.render(gfx);

                    for e in &state.enemies {
                        gfx.rect()
                            .at(e.pos - Vec2::splat(48.0))
                            .color(Color::RED)
                            .size(Vec2::splat(96.0));
                    }

                    gfx.rect()
                        .at(state.player.pos)
                        .pivot(Pivot::Center)
                        .color(Color::GREEN);

                    for b in &state.bullets {
                        gfx.rect()
                            .at(b.pos)
                            .pivot(Pivot::Center)
                            .size(Vec2::splat(16.0))
                            .color(Color::WHITE);
                    }
                });
                gfx.rect()
                    .at(vec2(screen_size.x - 210.0, 10.0))
                    .size(vec2(200.0, 200.0))
                    .texture(minimap.texture())
                    .screen();
            }
        },
    )
}
