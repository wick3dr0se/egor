mod emitters;
mod lightning;

use emitters::{EmitterKind, Emitters};

use egor::{
    app::{
        App, AppConfig, FrameContext,
        egui::{self, Context, Window},
    },
    input::MouseButton,
    math::{Vec2, vec2},
    render::Color,
};
use rand::Rng;
use std::f32::consts::TAU;

const VOID_MOTE_COLORS: [[f32; 3]; 7] = [
    [0.86, 0.74, 1.0],
    [0.98, 0.56, 0.94],
    [0.52, 0.74, 1.0],
    [0.45, 0.95, 0.95],
    [1.0, 0.78, 0.42],
    [1.0, 0.54, 0.34],
    [0.72, 0.52, 1.0],
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum SpawnKind {
    Fire,
    Ice,
    Acid,
    Bolt,
    Void,
}

struct SplitControl {
    every: f32,
    split: u32,
}

struct BoltControl {
    every: f32,
    forks: u32,
}

struct Controls {
    paused: bool,
    auto_spawn: bool,
    spawn_kind: SpawnKind,
    pull: f32,
    shake: f32,
    fire: SplitControl,
    ice: SplitControl,
    acid: SplitControl,
    bolt: BoltControl,
    auto_void: bool,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            paused: false,
            auto_spawn: true,
            spawn_kind: SpawnKind::Fire,
            pull: 1.0,
            shake: 1.0,
            fire: SplitControl {
                every: 1.6,
                split: 6,
            },
            ice: SplitControl {
                every: 1.2,
                split: 3,
            },
            acid: SplitControl {
                every: 2.0,
                split: 3,
            },
            bolt: BoltControl {
                every: 2.0,
                forks: 2,
            },
            auto_void: true,
        }
    }
}

struct Dust {
    pos: Vec2,
    vel: Vec2,
    drift: Vec2,
    depth: f32,
    size: f32,
    color: [f32; 3],
    phase: f32,
}

struct Void {
    pos: Vec2,
    vel: Vec2,
    size: f32,
    phase: f32,
    spin: f32,
    absorbed: f32,
}

impl Void {
    fn horizon(&self) -> f32 {
        (self.size * self.size + self.absorbed).sqrt()
    }

    fn consume(&mut self, radius: f32) {
        self.absorbed += radius * radius;
    }
}

struct Gravity {
    swallowed: Option<usize>,
    strength: f32,
}

fn pull(pos: Vec2, vel: &mut Vec2, voids: &[Void], dt: f32, pull_scale: f32) -> Gravity {
    let mut swallowed = None;
    let mut strength = 0.0_f32;
    for (i, void) in voids.iter().enumerate() {
        let delta = void.pos - pos;
        let dist = delta.length();
        let horizon = void.horizon();
        if dist < horizon {
            swallowed = Some(i);
            strength = 1.0;
            break;
        }
        let capture = horizon * 16.0;
        if dist >= capture {
            continue;
        }
        let s = 1.0 - dist / capture;
        strength = strength.max(s);
        let dir = delta / dist.max(0.001);
        let tangent = vec2(-dir.y, dir.x) * void.spin;
        let accel = horizon * 500_000.0 * pull_scale / (dist * dist + 55.0 * 55.0);

        *vel += dir * accel * dt;
        *vel *= 1.0 - (1.6 * s * dt * pull_scale).min(0.2);

        let tangential = vel.dot(tangent);
        let target = horizon * 6.0 * s * pull_scale;
        *vel += tangent * ((target - tangential) * (dt * 2.2 * s));

        let speed = vel.length();
        let max_speed = horizon * 14.0 + 180.0;
        if speed > max_speed {
            *vel = *vel / speed * max_speed;
        }
    }
    Gravity {
        swallowed,
        strength,
    }
}

struct Shockwave {
    pos: Vec2,
    radius: f32,
    max_radius: f32,
    life: f32,
    max_life: f32,
    thickness: f32,
    color: [f32; 3],
}

fn dust_mote(rng: &mut impl Rng, half: Vec2) -> Dust {
    let depth = rng.gen_range(0.15..0.85);
    let tint = rng.gen_range(0.0..1.0);
    let color = if tint < 0.12 {
        [0.80, 0.58, 0.42]
    } else if tint < 0.36 {
        [0.42, 0.64, 0.88]
    } else {
        [0.54, 0.60, 0.70]
    };
    let drift = vec2(rng.gen_range(-5.0..5.0), rng.gen_range(-3.0..3.0)) * (0.4 + depth);
    Dust {
        pos: vec2(
            rng.gen_range(-half.x..half.x),
            rng.gen_range(-half.y..half.y),
        ),
        vel: drift,
        drift,
        depth,
        size: rng.gen_range(0.8..1.6) + depth * 0.7,
        color,
        phase: rng.gen_range(0.0..TAU),
    }
}

fn spawn_dust(dust: &mut Vec<Dust>, rng: &mut impl Rng, screen: Vec2) {
    let half = screen * 0.5 + vec2(64.0, 64.0);
    for _ in 0..280 {
        dust.push(dust_mote(rng, half));
    }
}

fn shockwave(waves: &mut Vec<Shockwave>, pos: Vec2, radius: f32, max_radius: f32, color: [f32; 3]) {
    waves.push(Shockwave {
        pos,
        radius,
        max_radius,
        life: 0.22,
        max_life: 0.22,
        thickness: 2.2,
        color,
    });
}

fn random_span(rng: &mut impl Rng, screen: Vec2) -> (Vec2, Vec2) {
    let a = vec2(
        rng.gen_range(-screen.x * 0.45..screen.x * 0.45),
        rng.gen_range(-screen.y * 0.45..screen.y * 0.45),
    );
    let b = vec2(
        rng.gen_range(-screen.x * 0.45..screen.x * 0.45),
        rng.gen_range(-screen.y * 0.45..screen.y * 0.45),
    );
    (a, b)
}

fn spawn_void(voids: &mut Vec<Void>, rng: &mut impl Rng, pos: Vec2, vel: Vec2) {
    voids.push(Void {
        pos,
        vel,
        size: rng.gen_range(24.0..34.0),
        phase: rng.gen_range(0.0..TAU),
        spin: if rng.gen_bool(0.5) { 1.0 } else { -1.0 },
        absorbed: 0.0,
    });
}

fn settle_voids(voids: &mut Vec<Void>, dt: f32, pull_scale: f32) {
    if dt > 0.0 && pull_scale > 0.0 {
        let snapshot: Vec<(Vec2, f32)> = voids
            .iter()
            .map(|void| (void.pos, void.horizon()))
            .collect();
        for (i, void) in voids.iter_mut().enumerate() {
            let own_horizon = void.horizon();
            for (j, &(pos, horizon)) in snapshot.iter().enumerate() {
                if i == j || horizon <= own_horizon {
                    continue;
                }
                let delta = pos - void.pos;
                let dist = delta.length();
                let capture = horizon * 4.0;
                if dist >= capture {
                    continue;
                }
                let s = 1.0 - dist / capture;
                let accel = horizon * 320_000.0 * pull_scale / (dist * dist + 70.0 * 70.0);
                let dir = delta / dist.max(0.001);
                void.vel += dir * accel * dt;
                void.vel *= 1.0 - (1.4 * s * dt * pull_scale).min(0.2);
                let speed = void.vel.length();
                let max_speed = own_horizon * 14.0 + 180.0;
                if speed > max_speed {
                    void.vel = void.vel / speed * max_speed;
                }
            }
        }
    }

    let mut i = 0;
    while i < voids.len() {
        let mut j = i + 1;
        let mut removed_i = false;
        while j < voids.len() {
            let hi = voids[i].horizon();
            let hj = voids[j].horizon();
            let dist = (voids[j].pos - voids[i].pos).length();
            let (big, small, big_h, small_h) = if hi > hj {
                (i, j, hi, hj)
            } else if hj > hi {
                (j, i, hj, hi)
            } else {
                j += 1;
                continue;
            };
            if dist < big_h {
                voids[big].absorbed += small_h * small_h;
                voids.swap_remove(small);
                if small == i {
                    removed_i = true;
                    break;
                }
                continue;
            }
            j += 1;
        }
        if !removed_i {
            i += 1;
        }
    }
}

fn controls_ui(
    ctx: &Context,
    controls: &mut Controls,
    particles: usize,
    fps: u32,
) -> (bool, Option<Vec2>) {
    let mut clear = false;
    let response = Window::new("Particles")
        .default_pos(egui::pos2(12.0, 12.0))
        .resizable(false)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                let label = if controls.paused { "Play" } else { "Pause" };
                if ui.button(label).clicked() {
                    controls.paused = !controls.paused;
                }
                if ui.button("Clear").clicked() {
                    clear = true;
                }
            });
            ui.checkbox(&mut controls.auto_spawn, "Auto spawn");
            ui.separator();
            ui.label("Left-click canvas to spawn:");
            ui.horizontal(|ui| {
                for (kind, label) in [
                    (SpawnKind::Fire, "Fire"),
                    (SpawnKind::Ice, "Ice"),
                    (SpawnKind::Acid, "Acid"),
                    (SpawnKind::Bolt, "Bolt"),
                    (SpawnKind::Void, "Void"),
                ] {
                    ui.selectable_value(&mut controls.spawn_kind, kind, label);
                }
            });
            ui.separator();
            egui::Grid::new("element_controls")
                .num_columns(3)
                .spacing([8.0, 4.0])
                .show(ui, |ui| {
                    ui.label("Element");
                    ui.label("Spawn interval (s)");
                    ui.label("Split / forks");
                    ui.end_row();
                    ui.label("Fire");
                    ui.add(
                        egui::Slider::new(&mut controls.fire.every, 0.1..=4.0).fixed_decimals(2),
                    );
                    ui.add(egui::Slider::new(&mut controls.fire.split, 0..=12));
                    ui.end_row();
                    ui.label("Ice");
                    ui.add(egui::Slider::new(&mut controls.ice.every, 0.1..=4.0).fixed_decimals(2));
                    ui.add(egui::Slider::new(&mut controls.ice.split, 0..=8));
                    ui.end_row();
                    ui.label("Acid");
                    ui.add(
                        egui::Slider::new(&mut controls.acid.every, 0.1..=4.0).fixed_decimals(2),
                    );
                    ui.add(egui::Slider::new(&mut controls.acid.split, 0..=6));
                    ui.end_row();
                    ui.label("Bolt");
                    ui.add(
                        egui::Slider::new(&mut controls.bolt.every, 0.1..=4.0).fixed_decimals(2),
                    );
                    ui.add(egui::Slider::new(&mut controls.bolt.forks, 0..=4));
                    ui.end_row();
                    ui.checkbox(&mut controls.auto_void, "Void");
                    ui.label("");
                    ui.label("");
                    ui.end_row();
                });
            ui.separator();
            ui.add(egui::Slider::new(&mut controls.pull, 0.0..=2.0).text("Void pull"));
            ui.add(egui::Slider::new(&mut controls.shake, 0.0..=2.0).text("Lightning shake"));
            ui.label(format!("{particles} particles | {fps} fps"));
        });
    let panel = response.map(|inner| inner.response.rect);
    let click = if ctx.input(|i| i.pointer.primary_released()) {
        ctx.input(|i| i.pointer.interact_pos())
            .filter(|pos| !panel.is_some_and(|rect| rect.contains(*pos)))
    } else {
        None
    };
    (clear, click.map(|pos| vec2(pos.x, pos.y)))
}

// Android expects `android_main()` in the cdylib, so the entry lives here and
// main.rs calls the same function on binary targets, including iOS.
egor::main!(main);
pub fn main() {
    let mut rng = rand::thread_rng();
    let mut controls = Controls::default();
    let mut spawn_timers = [0.0_f32; 4];
    let mut trauma = 0.0_f32;
    let mut clock = 0.0_f32;
    let mut emitters = Emitters::new();
    let mut dust: Vec<Dust> = Vec::new();
    let mut voids: Vec<Void> = vec![Void {
        pos: vec2(-180.0, 50.0),
        vel: vec2(44.0, -9.0),
        size: 30.0,
        phase: 0.0,
        spin: 1.0,
        absorbed: 0.0,
    }];
    let mut shockwaves: Vec<Shockwave> = Vec::new();
    let mut lightning_segs: Vec<lightning::LightningSeg> = Vec::new();

    App::new(AppConfig {
        title: "Egor Particles Demo".into(),
        vsync: false,
        ..Default::default()
    })
    .run(
        move |FrameContext {
                  gfx,
                  input,
                  timer,
                  egui_ctx,
                  ..
              }| {
            let screen = gfx.screen_size();
            let dt = if controls.paused { 0.0 } else { timer.delta };
            clock += dt;
            trauma = (trauma - dt).max(0.0);
            let shake = vec2(
                (clock * 13.0).sin() + (clock * 19.0).sin() * 0.25,
                (clock * 11.0).cos() + (clock * 17.0).cos() * 0.25,
            ) * (trauma * trauma * 16.0);
            gfx.camera().center(shake);

            if dust.is_empty() {
                spawn_dust(&mut dust, &mut rng, screen);
            }
            let half = screen * 0.5 + vec2(64.0, 64.0);
            for mote in &mut dust {
                let pos = mote.pos;
                let gravity = pull(pos, &mut mote.vel, &voids, dt, controls.pull);
                if gravity.swallowed.is_some() {
                    *mote = dust_mote(&mut rng, half);
                    let edge = rng.gen_range(0..4);
                    mote.pos = match edge {
                        0 => vec2(-half.x, rng.gen_range(-half.y..half.y)),
                        1 => vec2(half.x, rng.gen_range(-half.y..half.y)),
                        2 => vec2(rng.gen_range(-half.x..half.x), -half.y),
                        _ => vec2(rng.gen_range(-half.x..half.x), half.y),
                    };
                    mote.vel = -mote.pos.normalize_or_zero() * rng.gen_range(10.0..28.0);
                    mote.drift = mote.vel;
                    continue;
                }
                let relax = if gravity.strength > 0.0 {
                    0.12 * dt
                } else {
                    2.5 * dt
                };
                mote.vel += (mote.drift - mote.vel) * relax.min(1.0);
                mote.pos += mote.vel * dt;
                if mote.pos.x > half.x {
                    mote.pos.x -= half.x * 2.0;
                } else if mote.pos.x < -half.x {
                    mote.pos.x += half.x * 2.0;
                }
                if mote.pos.y > half.y {
                    mote.pos.y -= half.y * 2.0;
                } else if mote.pos.y < -half.y {
                    mote.pos.y += half.y * 2.0;
                }

                let pos = mote.pos + shake * (1.0 - mote.depth);
                let twinkle = 0.55 + 0.45 * (clock * (0.6 + mote.depth * 1.6) + mote.phase).sin();
                let alpha = (0.10 + mote.depth * 0.16) * twinkle;
                gfx.polygon()
                    .segments(6)
                    .at(pos)
                    .radius(mote.size)
                    .color(Color::new([
                        mote.color[0],
                        mote.color[1],
                        mote.color[2],
                        alpha,
                    ]))
                    .layer(-10);
            }

            if controls.auto_spawn {
                let schedules = [
                    (SpawnKind::Fire, controls.fire.every),
                    (SpawnKind::Ice, controls.ice.every),
                    (SpawnKind::Acid, controls.acid.every),
                    (SpawnKind::Bolt, controls.bolt.every),
                ];
                for (index, (kind, every)) in schedules.into_iter().enumerate() {
                    spawn_timers[index] += dt;
                    if spawn_timers[index] < every {
                        continue;
                    }
                    spawn_timers[index] = 0.0;
                    let (a, b) = random_span(&mut rng, screen);
                    let dir = (b - a).normalize_or_zero();
                    match kind {
                        SpawnKind::Fire => emitters.spawn(EmitterKind::Fire, &mut rng, a, dir),
                        SpawnKind::Ice => emitters.spawn(EmitterKind::Ice, &mut rng, b, dir),
                        SpawnKind::Acid => emitters.spawn(EmitterKind::Acid, &mut rng, a, dir),
                        SpawnKind::Bolt => {
                            lightning::spawn(
                                &mut lightning_segs,
                                &mut rng,
                                a,
                                b,
                                0,
                                0,
                                controls.bolt.forks as u8,
                            );
                            trauma = (trauma + 0.6 * controls.shake).min(0.8);
                        }
                        SpawnKind::Void => {}
                    }
                }
            } else {
                spawn_timers = [0.0; 4];
            }

            if controls.auto_void && voids.is_empty() {
                let (_, b) = random_span(&mut rng, screen);
                let pos = b * 0.65;
                let away = pos.normalize_or_zero();
                let vel = away * rng.gen_range(36.0..64.0)
                    + vec2(-away.y, away.x) * rng.gen_range(-22.0..22.0);
                spawn_void(&mut voids, &mut rng, pos, vel);
            }

            emitters.update(&mut rng, &controls, &mut voids, &mut shockwaves, dt);
            emitters.draw(gfx, clock);

            settle_voids(&mut voids, dt, controls.pull);

            let mut i = 0;
            while i < voids.len() {
                let void = &mut voids[i];
                void.pos += void.vel * dt;
                let horizon = void.horizon();
                if void.pos.x.abs() > screen.x * 0.5 + horizon * 2.0
                    || void.pos.y.abs() > screen.y * 0.5 + horizon * 2.0
                {
                    voids.swap_remove(i);
                    continue;
                }
                void.phase += void.spin * dt * 2.6;
                let energy = 1.0 - void.size / horizon;

                let layers = 36;
                for layer in (0..layers).rev() {
                    let t = layer as f32 / (layers - 1) as f32;
                    let fade = 1.0 - t;
                    let radius = horizon * (1.0 + 1.15 * t);
                    let alpha = 0.007 * (0.55 + 0.45 * energy) * (0.35 + 0.65 * fade);
                    let color = Color::new([
                        0.20 + 0.22 * fade,
                        0.04 + 0.11 * fade,
                        0.40 + 0.22 * fade,
                        alpha,
                    ]);
                    gfx.polygon()
                        .segments(32)
                        .at(void.pos)
                        .radius(radius)
                        .color(color);
                }

                gfx.polygon()
                    .segments(40)
                    .at(void.pos)
                    .radius(horizon)
                    .color(Color::new([0.004, 0.002, 0.010, 0.98]));

                // Procedural motes spiral in from the aura and fade inside the rim.
                let hash = |x: f32| (x.sin() * 43_758.547).fract().abs();
                let mote_count = 24 + (energy * 12.0) as usize;
                for n in 0..mote_count {
                    let seed = n as f32 * 7.13 + 1.7;
                    let speed = 0.14 + 0.22 * hash(seed + 1.0);
                    let travel = (clock * speed + hash(seed + 2.0)).fract();
                    let outer = 0.85 + 0.55 * hash(seed + 5.0);
                    let radius = horizon * (1.07 + (1.0 - travel).powf(1.35) * outer);
                    let angle = void.phase * (0.5 + 0.3 * hash(seed + 3.0)) * void.spin
                        + seed * 2.399
                        + travel * (1.8 + 2.4 * hash(seed + 4.0)) * void.spin;
                    let pos = void.pos + vec2(angle.cos(), angle.sin()) * radius;
                    let fade = (0.5 - 0.5 * (travel * TAU).cos()).powf(0.8);
                    let twinkle = 0.72
                        + 0.28
                            * (clock * (7.0 + 7.0 * hash(seed + 6.0)) + hash(seed + 7.0) * TAU)
                                .sin();
                    let alpha =
                        fade * twinkle * (0.28 + 0.32 * energy) * (0.55 + 0.45 * hash(seed + 8.0));
                    let size = (0.9 + 1.5 * hash(seed + 9.0)) * (0.85 + 0.25 * energy);
                    let color = VOID_MOTE_COLORS[(hash(seed + 10.0) * VOID_MOTE_COLORS.len() as f32)
                        as usize
                        % VOID_MOTE_COLORS.len()];
                    gfx.polygon()
                        .segments(6)
                        .at(pos)
                        .radius(size * 2.4)
                        .color(Color::new([
                            color[0] * 0.55,
                            color[1] * 0.55,
                            color[2] * 0.55,
                            alpha * 0.18,
                        ]));
                    gfx.polygon()
                        .segments(6)
                        .at(pos)
                        .radius(size)
                        .color(Color::new([
                            color[0] * 0.8 + 0.2,
                            color[1] * 0.8 + 0.2,
                            color[2] * 0.8 + 0.2,
                            alpha,
                        ]));
                }

                let mut rim = [Vec2::ZERO; 32];
                for (j, pt) in rim.iter_mut().enumerate() {
                    let a = j as f32 / 32.0 * TAU - void.phase * 0.3;
                    let wobble = 1.0 + 0.018 * (a * 4.0 - void.phase).sin();
                    *pt = void.pos + vec2(a.cos(), a.sin()) * (horizon + 1.4) * wobble;
                }
                gfx.polyline()
                    .points(&rim)
                    .closed(true)
                    .thickness(5.0)
                    .color(Color::new([0.62, 0.36, 1.0, 0.10 + 0.06 * energy]));
                gfx.polyline()
                    .points(&rim)
                    .closed(true)
                    .thickness(2.2)
                    .color(Color::new([0.76, 0.58, 1.0, 0.28 + 0.12 * energy]));
                gfx.polyline()
                    .points(&rim)
                    .closed(true)
                    .thickness(1.0)
                    .color(Color::new([0.94, 0.86, 1.0, 0.70 + 0.20 * energy]));

                i += 1;
            }

            let mut i = 0;
            while i < shockwaves.len() {
                let wave = &mut shockwaves[i];
                wave.life -= dt;
                if wave.life <= 0.0 {
                    shockwaves.swap_remove(i);
                    continue;
                }

                let t = 1.0 - wave.life / wave.max_life;
                let ease = 1.0 - (1.0 - t).powi(3);
                let radius = wave.radius + (wave.max_radius - wave.radius) * ease;
                let alpha = (1.0 - t) * (1.0 - t) * 0.55;
                let thickness = wave.thickness * (1.0 - t) + 0.5;
                let phase = wave.pos.x * 0.07 + wave.pos.y * 0.05 + t * 5.0;
                let mut pts = [Vec2::ZERO; 32];
                for (i, pt) in pts.iter_mut().enumerate() {
                    let a = i as f32 / 32.0 * TAU;
                    let wobble = 1.0
                        + 0.045 * (a * 5.0 + phase).sin()
                        + 0.025 * (a * 3.0 - phase * 1.4).cos();
                    *pt = wave.pos + vec2(a.cos(), a.sin()) * radius * wobble;
                }
                gfx.polyline()
                    .points(&pts)
                    .closed(true)
                    .thickness(thickness)
                    .color(Color::new([
                        wave.color[0],
                        wave.color[1],
                        wave.color[2],
                        alpha,
                    ]));
                i += 1;
            }

            emitters.flush();

            lightning::update(&mut lightning_segs, dt, gfx);

            emitters.draw_particles(gfx, &mut voids, dt, controls.pull);

            let (clear, click) = controls_ui(
                egui_ctx,
                &mut controls,
                emitters.particle_count(),
                timer.fps,
            );
            let click = click.or_else(|| {
                input.mouse_released(MouseButton::Left).then(|| {
                    let (mx, my) = input.mouse_position();
                    vec2(mx, my)
                })
            });
            if let Some(point) = click {
                let pos = gfx.camera().screen_to_world(point);
                let angle = rng.gen_range(0.0..TAU);
                let dir = vec2(angle.cos(), angle.sin());
                match controls.spawn_kind {
                    SpawnKind::Fire => emitters.spawn(EmitterKind::Fire, &mut rng, pos, dir),
                    SpawnKind::Ice => emitters.spawn(EmitterKind::Ice, &mut rng, pos, dir),
                    SpawnKind::Acid => emitters.spawn(EmitterKind::Acid, &mut rng, pos, dir),
                    SpawnKind::Bolt => {
                        let end = pos + dir * rng.gen_range(140.0..300.0);
                        lightning::spawn(
                            &mut lightning_segs,
                            &mut rng,
                            pos,
                            end,
                            0,
                            0,
                            controls.bolt.forks as u8,
                        );
                        trauma = (trauma + 0.6 * controls.shake).min(0.8);
                    }
                    SpawnKind::Void => {
                        let vel = dir * rng.gen_range(20.0..45.0);
                        spawn_void(&mut voids, &mut rng, pos, vel);
                    }
                }
            }
            if clear {
                emitters.clear();
                voids.clear();
                shockwaves.clear();
                lightning_segs.clear();
                spawn_timers = [0.0; 4];
            }
        },
    );
}
