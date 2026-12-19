use std::f32::consts::TAU;

use egor::{
    math::{Vec2, vec2},
    render::{Color, Graphics},
};
use rand::Rng;

use super::{Controls, Shockwave, Void, pull, shockwave};

const MAX_PARTICLES: usize = 29_999;

#[derive(Clone, Copy)]
enum ParticleType {
    Fire,
    Ice,
    Acid,
}

struct Particle {
    pos: Vec2,
    vel: Vec2,
    life: f32,
    max_life: f32,
    size: f32,
    color: [f32; 3],
    particle_type: ParticleType,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EmitterKind {
    Fire,
    Ice,
    Acid,
}

struct EmitterSpec {
    speed: (f32, f32),
    life: (f32, f32),
    size: (f32, f32),
    particle_type: ParticleType,
    burst: (usize, usize),
    particle_speed: (f32, f32),
    particle_life: (f32, f32),
    particle_size: (f32, f32),
    max_particle_life: f32,
    gravity_bias: f32,
    max_depth: u8,
    depth_step: u8,
    child_speed: (f32, f32),
    child_life: (f32, f32),
    child_size: f32,
    shockwave_scale: f32,
    shockwave_color: [f32; 3],
}

impl EmitterKind {
    fn spec(self) -> EmitterSpec {
        match self {
            Self::Fire => EmitterSpec {
                speed: (200.0, 300.0),
                life: (1.2, 1.8),
                size: (20.0, 30.0),
                particle_type: ParticleType::Fire,
                burst: (60, 30),
                particle_speed: (100.0, 400.0),
                particle_life: (0.5, 1.4),
                particle_size: (5.0, 16.0),
                max_particle_life: 1.4,
                gravity_bias: 0.0,
                max_depth: 5,
                depth_step: 3,
                child_speed: (180.0, 280.0),
                child_life: (0.7, 1.2),
                child_size: 0.65,
                shockwave_scale: 4.2,
                shockwave_color: [1.0, 0.55, 0.15],
            },
            Self::Ice => EmitterSpec {
                speed: (220.0, 320.0),
                life: (1.0, 1.6),
                size: (18.0, 28.0),
                particle_type: ParticleType::Ice,
                burst: (60, 30),
                particle_speed: (80.0, 280.0),
                particle_life: (0.7, 1.4),
                particle_size: (5.0, 14.0),
                max_particle_life: 1.4,
                gravity_bias: 0.0,
                max_depth: 4,
                depth_step: 1,
                child_speed: (130.0, 220.0),
                child_life: (0.65, 1.05),
                child_size: 0.58,
                shockwave_scale: 4.0,
                shockwave_color: [0.55, 0.82, 1.0],
            },
            Self::Acid => EmitterSpec {
                speed: (70.0, 140.0),
                life: (1.8, 2.8),
                size: (22.0, 34.0),
                particle_type: ParticleType::Acid,
                burst: (36, 18),
                particle_speed: (40.0, 180.0),
                particle_life: (0.7, 1.6),
                particle_size: (4.0, 11.0),
                max_particle_life: 1.6,
                gravity_bias: 40.0,
                max_depth: 2,
                depth_step: 1,
                child_speed: (40.0, 90.0),
                child_life: (1.0, 1.8),
                child_size: 0.55,
                shockwave_scale: 3.6,
                shockwave_color: [0.40, 1.0, 0.35],
            },
        }
    }

    fn particle_color(self, rng: &mut impl Rng) -> [f32; 3] {
        match self {
            Self::Fire => [1.0, rng.gen_range(0.3..0.9), rng.gen_range(0.0..0.2)],
            Self::Ice => [rng.gen_range(0.6..0.9), rng.gen_range(0.8..1.0), 1.0],
            Self::Acid => [
                rng.gen_range(0.25..0.5),
                rng.gen_range(0.85..1.0),
                rng.gen_range(0.2..0.4),
            ],
        }
    }

    fn split_count(self, depth: u8, controls: &Controls) -> u32 {
        match self {
            Self::Fire => controls.fire.split,
            Self::Ice => {
                if depth == 0 {
                    controls.ice.split
                } else {
                    controls.ice.split.saturating_sub(1).max(1)
                }
            }
            Self::Acid => controls.acid.split,
        }
    }
}

#[derive(Clone, Copy)]
struct Emitter {
    kind: EmitterKind,
    pos: Vec2,
    vel: Vec2,
    life: f32,
    size: f32,
    depth: u8,
    // fire uses phase as its trail timer, ice as rotation and acid as wobble
    phase: f32,
    spin: f32,
}

pub struct Emitters {
    emitters: Vec<Emitter>,
    pending_emitters: Vec<Emitter>,
    particles: Vec<Particle>,
    pending_particles: Vec<Particle>,
}

impl Emitters {
    pub fn new() -> Self {
        Self {
            emitters: Vec::new(),
            pending_emitters: Vec::new(),
            particles: Vec::with_capacity(MAX_PARTICLES),
            pending_particles: Vec::new(),
        }
    }

    pub fn particle_count(&self) -> usize {
        self.particles.len()
    }

    pub fn spawn(&mut self, kind: EmitterKind, rng: &mut impl Rng, pos: Vec2, dir: Vec2) {
        let spec = kind.spec();
        let mut emitter = Emitter {
            kind,
            pos,
            vel: dir * rng_in(rng, spec.speed),
            life: rng_in(rng, spec.life),
            size: rng_in(rng, spec.size),
            depth: 0,
            phase: 0.0,
            spin: 0.0,
        };
        match kind {
            EmitterKind::Fire => {}
            EmitterKind::Ice => {
                emitter.phase = rng.gen_range(0.0..TAU);
                emitter.spin = rng.gen_range(-8.0..8.0);
            }
            EmitterKind::Acid => emitter.phase = rng.gen_range(0.0..TAU),
        }
        self.emitters.push(emitter);
    }

    pub fn update(
        &mut self,
        rng: &mut impl Rng,
        controls: &Controls,
        voids: &mut [Void],
        shockwaves: &mut Vec<Shockwave>,
        dt: f32,
    ) {
        self.pending_emitters.clear();
        self.pending_particles.clear();

        let mut i = 0;
        while i < self.emitters.len() {
            let mut emitter = self.emitters[i];
            let gravity = pull(emitter.pos, &mut emitter.vel, voids, dt, controls.pull);
            if let Some(void) = gravity.swallowed {
                voids[void].consume(emitter.size);
                self.emitters.swap_remove(i);
                continue;
            }
            emitter.life -= dt;
            if emitter.life <= 0.0 {
                self.expire(&emitter, rng, controls, shockwaves);
                self.emitters.swap_remove(i);
                continue;
            }

            emitter.pos += emitter.vel * dt;
            match emitter.kind {
                EmitterKind::Fire => {
                    emitter.phase += dt;
                    if emitter.phase > 0.02 && self.particles.len() < MAX_PARTICLES {
                        emitter.phase = 0.0;
                        self.pending_particles.push(Particle {
                            pos: emitter.pos
                                + vec2(rng.gen_range(-4.0..4.0), rng.gen_range(-4.0..4.0)),
                            vel: -emitter.vel * 0.3
                                + vec2(rng.gen_range(-40.0..40.0), rng.gen_range(-40.0..40.0)),
                            life: 0.5,
                            max_life: 0.5,
                            size: emitter.size * 0.5,
                            color: [1.0, rng.gen_range(0.4..0.7), 0.0],
                            particle_type: ParticleType::Fire,
                        });
                    }
                }
                EmitterKind::Ice => emitter.phase += emitter.spin * dt,
                EmitterKind::Acid => {
                    emitter.vel *= 1.0 - 0.35 * dt;
                    emitter.phase += dt * 3.0;
                }
            }
            self.emitters[i] = emitter;
            i += 1;
        }
    }

    fn expire(
        &mut self,
        emitter: &Emitter,
        rng: &mut impl Rng,
        controls: &Controls,
        shockwaves: &mut Vec<Shockwave>,
    ) {
        let spec = emitter.kind.spec();
        let base = if emitter.depth == 0 {
            spec.burst.0
        } else {
            spec.burst.1
        };
        let cap = MAX_PARTICLES.saturating_sub(self.particles.len());
        for _ in 0..base.min(cap) {
            let a = rng.gen_range(0.0..TAU);
            self.pending_particles.push(Particle {
                pos: emitter.pos,
                vel: vec2(a.cos(), a.sin()) * rng_in(rng, spec.particle_speed)
                    + vec2(0.0, spec.gravity_bias),
                life: rng_in(rng, spec.particle_life),
                max_life: spec.max_particle_life,
                size: rng_in(rng, spec.particle_size),
                color: emitter.kind.particle_color(rng),
                particle_type: spec.particle_type,
            });
        }

        if emitter.depth < spec.max_depth {
            let split_count = emitter.kind.split_count(emitter.depth, controls);
            let base_ang = emitter.vel.y.atan2(emitter.vel.x);
            for i in 0..split_count {
                let angle = match emitter.kind {
                    EmitterKind::Fire => {
                        base_ang
                            + (i as f32 - split_count as f32 * 0.5) * 0.4
                            + rng.gen_range(-0.2..0.2)
                    }
                    _ => rng.gen_range(0.0..TAU),
                };
                let (phase, spin) = match emitter.kind {
                    EmitterKind::Fire => (0.0, 0.0),
                    EmitterKind::Ice => (rng.gen_range(0.0..TAU), rng.gen_range(-10.0..10.0)),
                    EmitterKind::Acid => (rng.gen_range(0.0..TAU), 0.0),
                };
                self.pending_emitters.push(Emitter {
                    kind: emitter.kind,
                    pos: emitter.pos,
                    vel: vec2(angle.cos(), angle.sin()) * rng_in(rng, spec.child_speed),
                    life: rng_in(rng, spec.child_life),
                    size: emitter.size * spec.child_size,
                    depth: emitter.depth + spec.depth_step,
                    phase,
                    spin,
                });
            }
        }

        if emitter.depth == 0 {
            shockwave(
                shockwaves,
                emitter.pos,
                emitter.size,
                emitter.size * spec.shockwave_scale,
                spec.shockwave_color,
            );
        }
    }

    pub fn draw(&self, gfx: &mut Graphics, clock: f32) {
        for kind in [EmitterKind::Fire, EmitterKind::Ice, EmitterKind::Acid] {
            for emitter in &self.emitters {
                if emitter.kind == kind {
                    draw_emitter(emitter, gfx, clock);
                }
            }
        }
    }

    pub fn flush(&mut self) {
        self.emitters.append(&mut self.pending_emitters);
        for particle in self.pending_particles.drain(..) {
            if self.particles.len() < MAX_PARTICLES {
                self.particles.push(particle);
            }
        }
    }

    pub fn draw_particles(
        &mut self,
        gfx: &mut Graphics,
        voids: &mut [Void],
        dt: f32,
        pull_scale: f32,
    ) {
        let mut i = 0;
        while i < self.particles.len() {
            let p = &mut self.particles[i];
            p.life -= dt;
            if p.life <= 0.0 {
                self.particles.swap_remove(i);
                continue;
            }
            let t = p.life / p.max_life;
            let pos = p.pos;
            let gravity = pull(pos, &mut p.vel, voids, dt, pull_scale);
            if let Some(void) = gravity.swallowed {
                voids[void].consume(p.size * t);
                self.particles.swap_remove(i);
                continue;
            }

            p.pos += p.vel * dt;
            p.vel *= 0.97;
            if matches!(p.particle_type, ParticleType::Acid) {
                p.vel.y += 110.0 * dt;
            }
            if gravity.strength > 0.05 {
                let tail = p.vel * 0.03;
                gfx.line(p.pos - tail, p.pos)
                    .thickness((p.size * t * 0.5).max(1.0))
                    .color(Color::new([
                        p.color[0],
                        p.color[1],
                        p.color[2],
                        t * 0.45 * gravity.strength,
                    ]));
            }

            match p.particle_type {
                ParticleType::Fire => {
                    gfx.polygon()
                        .segments(10)
                        .at(p.pos)
                        .radius(p.size * t)
                        .color(Color::new([p.color[0], p.color[1], p.color[2], t * 0.8]));
                }
                ParticleType::Ice => {
                    gfx.rect()
                        .at(p.pos)
                        .size(Vec2::splat(p.size * t))
                        .angle(p.life * 3.0)
                        .color(Color::new([p.color[0], p.color[1], p.color[2], t * 0.9]));
                }
                ParticleType::Acid => {
                    gfx.polygon()
                        .segments(6)
                        .at(p.pos)
                        .radius(p.size * t)
                        .color(Color::new([p.color[0], p.color[1], p.color[2], t * 0.85]));
                }
            }
            i += 1;
        }
    }

    pub fn clear(&mut self) {
        self.emitters.clear();
        self.pending_emitters.clear();
        self.particles.clear();
        self.pending_particles.clear();
    }
}

fn rng_in(rng: &mut impl Rng, range: (f32, f32)) -> f32 {
    rng.gen_range(range.0..range.1)
}

fn draw_emitter(emitter: &Emitter, gfx: &mut Graphics, clock: f32) {
    match emitter.kind {
        EmitterKind::Fire => {
            let flicker =
                1.0 + 0.06 * (clock * 18.0 + emitter.pos.x * 0.02 + emitter.pos.y * 0.013).sin();
            let dir = emitter.vel.normalize_or_zero();
            gfx.polygon()
                .segments(20)
                .at(emitter.pos)
                .radius(emitter.size * 1.4 * flicker)
                .color(Color::new([1.0, 0.3, 0.0, 0.24]));
            gfx.polygon()
                .segments(14)
                .at(emitter.pos - dir * emitter.size * 0.55 * flicker)
                .radius(emitter.size * 0.72 * flicker)
                .color(Color::new([1.0, 0.32, 0.05, 0.85]));
            gfx.polygon()
                .segments(16)
                .at(emitter.pos)
                .radius(emitter.size * flicker)
                .color(Color::new([1.0, 0.56, 0.12, 1.0]));
            gfx.polygon()
                .segments(12)
                .at(emitter.pos + dir * emitter.size * 0.16)
                .radius(emitter.size * 0.46)
                .color(Color::new([1.0, 0.92, 0.72, 1.0]));
        }
        EmitterKind::Ice => {
            gfx.rect()
                .at(emitter.pos)
                .size(Vec2::splat(emitter.size * 1.2))
                .angle(emitter.phase)
                .color(Color::new([0.5, 0.7, 1.0, 0.3]));
            gfx.rect()
                .at(emitter.pos)
                .size(Vec2::splat(emitter.size))
                .angle(emitter.phase)
                .color(Color::new([0.7, 0.9, 1.0, 0.9]));
            gfx.rect()
                .at(emitter.pos)
                .size(Vec2::splat(emitter.size * 0.5))
                .angle(emitter.phase)
                .color(Color::new([0.9, 0.95, 1.0, 0.8]));
        }
        EmitterKind::Acid => {
            let fade = (emitter.life / 0.35).min(1.0);
            let size = emitter.size * (1.0 + 0.10 * (emitter.phase * 2.8).sin());

            draw_blob(
                gfx,
                emitter.pos,
                size * 1.3,
                emitter.phase + 1.1,
                Color::new([0.20, 0.95, 0.30, 0.14 * fade]),
            );
            draw_blob(
                gfx,
                emitter.pos,
                size,
                emitter.phase,
                Color::new([0.46, 0.96, 0.34, 0.95 * fade]),
            );
            gfx.polygon()
                .segments(16)
                .at(emitter.pos + vec2(size * 0.12, size * 0.14))
                .radius(size * 0.64)
                .rotate(emitter.phase)
                .color(Color::new([0.04, 0.20, 0.08, 0.65 * fade]));
            gfx.polygon()
                .segments(12)
                .at(emitter.pos + vec2(-size * 0.26, -size * 0.30))
                .radius(size * 0.24)
                .rotate(emitter.phase * 1.5)
                .color(Color::new([0.70, 1.0, 0.45, 0.65 * fade]));
        }
    }
}

fn blob_points(center: Vec2, radius: f32, phase: f32) -> [Vec2; 12] {
    let mut pts = [Vec2::ZERO; 12];
    for (i, p) in pts.iter_mut().enumerate() {
        let a = i as f32 / 12.0 * TAU + phase * 0.35;
        let wobble = 1.0
            + 0.18 * (a * 3.0 + phase).sin()
            + 0.09 * (a * 5.0 - phase * 1.3).cos()
            + 0.06 * (a * 2.0 + phase * 0.7).sin();
        *p = center + vec2(a.cos(), a.sin()) * radius * wobble;
    }
    pts
}

fn draw_blob(gfx: &mut Graphics, center: Vec2, radius: f32, phase: f32, color: Color) {
    let pts = blob_points(center, radius, phase);
    let mut path = gfx.path().fill_color(color).begin(pts[0]);
    for i in 0..12 {
        let p0 = pts[(i + 11) % 12];
        let p1 = pts[i];
        let p2 = pts[(i + 1) % 12];
        let p3 = pts[(i + 2) % 12];
        path = path.cubic_to(p1 + (p2 - p0) / 6.0, p2 - (p3 - p1) / 6.0, p2);
    }
    path.close();
}
