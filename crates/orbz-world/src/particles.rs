//! Particles: the engine's `ParticleData` / `ParticleEmitterData` semantics (ejection cone,
//! drag/gravity/wind, key-framed colour and size, spin, oriented streaks) as a plain simulation, plus
//! the conversion of live particles into camera-facing quads for the rasterizer.

use crate::math::*;
use crate::raster::Texture;
use std::rc::Rc;

/// Engine gravity (units/s^2), scaled by a particle's `gravityCoefficient`.
pub const GRAVITY: f32 = 9.81;
/// Per emitter, so a runaway datablock can't swamp the frame.
pub const MAX_PARTICLES: usize = 1200;

#[derive(Debug)]
pub struct ParticleData {
    pub drag: f32,
    pub wind: f32,
    pub gravity: f32,
    pub inherited_vel: f32,
    pub constant_accel: f32,
    pub lifetime_ms: f32,
    pub lifetime_var_ms: f32,
    pub spin_speed: f32,
    pub spin_min: f32,
    pub spin_max: f32,
    /// `useInvAlpha`: ordinary alpha blending; otherwise the particle is added to what is behind it
    pub inv_alpha: bool,
    pub colors: [[f32; 4]; 4],
    pub sizes: [f32; 4],
    pub times: [f32; 4],
    pub use_emitter_colors: bool,
    pub texture: Option<Rc<Texture>>,
}

impl Default for ParticleData {
    fn default() -> ParticleData {
        ParticleData {
            drag: 0.0,
            wind: 1.0,
            gravity: 0.0,
            inherited_vel: 0.0,
            constant_accel: 0.0,
            lifetime_ms: 1000.0,
            lifetime_var_ms: 0.0,
            spin_speed: 1.0,
            spin_min: 0.0,
            spin_max: 0.0,
            inv_alpha: false,
            colors: [[1.0; 4]; 4],
            sizes: [1.0; 4],
            times: [0.0, 1.0, 1.0, 1.0],
            use_emitter_colors: false,
            texture: None,
        }
    }
}

impl ParticleData {
    /// Colour and size at normalised age `t` (0..=1): linear between the key frames.
    pub fn key(&self, t: f32, emitter_colors: Option<&[[f32; 4]; 2]>) -> ([f32; 4], f32) {
        let mut colors = self.colors;
        if let (true, Some(ec)) = (self.use_emitter_colors, emitter_colors) {
            colors[0] = ec[0];
            colors[1] = ec[1];
        }
        let mut i = 1;
        while i < 3 && t > self.times[i] {
            i += 1;
        }
        let span = self.times[i] - self.times[i - 1];
        let f = if span > 1e-6 { ((t - self.times[i - 1]) / span).clamp(0.0, 1.0) } else { 1.0 };
        let mut c = [0.0; 4];
        for k in 0..4 {
            c[k] = colors[i - 1][k] + (colors[i][k] - colors[i - 1][k]) * f;
        }
        (c, self.sizes[i - 1] + (self.sizes[i] - self.sizes[i - 1]) * f)
    }
}

#[derive(Debug)]
pub struct EmitterData {
    pub period_ms: f32,
    pub period_var_ms: f32,
    pub velocity: f32,
    pub velocity_var: f32,
    pub offset: f32,
    pub theta_min: f32,
    pub theta_max: f32,
    pub phi_ref_vel: f32,
    pub phi_var: f32,
    /// `overrideAdvances`: a particle born part-way through a step is not advanced by the rest of it
    pub override_advances: bool,
    pub orient: bool,
    pub orient_on_velocity: bool,
    /// emitter lifetime for one-shot bursts (0 = until stopped)
    pub lifetime_ms: f32,
    pub particles: Vec<Rc<ParticleData>>,
}

impl Default for EmitterData {
    fn default() -> EmitterData {
        EmitterData {
            period_ms: 100.0,
            period_var_ms: 0.0,
            velocity: 2.0,
            velocity_var: 1.0,
            offset: 0.0,
            theta_min: 0.0,
            theta_max: 90.0,
            phi_ref_vel: 0.0,
            phi_var: 360.0,
            override_advances: true,
            orient: false,
            orient_on_velocity: true,
            lifetime_ms: 0.0,
            particles: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Particle {
    pos: V3,
    vel: V3,
    acc: V3,
    orient: V3,
    age: f32,
    life: f32,
    /// degrees per second
    spin: f32,
    data: usize,
}

/// Where an emitter is, over the step being simulated.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub start: V3,
    pub end: V3,
    /// ejection axis (unit)
    pub axis: V3,
    /// velocity of whatever carries the emitter, for `inheritedVelFactor`
    pub vel: V3,
}

pub struct Emitter {
    pub data: Rc<EmitterData>,
    parts: Vec<Particle>,
    /// ms until the next ejection
    until: f32,
    clock: f32,
    /// ms of life left for a one-shot emitter
    pub life_left: Option<f32>,
    pub wind: V3,
    /// start and end colours, for particles that use the emitter's
    pub colors: Option<[[f32; 4]; 2]>,
    rng: u32,
}

/// A particle ready to draw.
pub struct Quad {
    pub depth: f32,
    pub tex: Option<Rc<Texture>>,
    pub corners: [V3; 4],
    pub rgb: [f32; 3],
    pub alpha: f32,
    pub additive: bool,
    /// texture range along the quad (u0, u1); particles use the whole texture
    pub u: (f32, f32),
}

fn rotate(v: V3, k: V3, deg: f32) -> V3 {
    let a = deg.to_radians();
    let (s, c) = a.sin_cos();
    v * c + k.cross(v) * s + k * (k.dot(v) * (1.0 - c))
}

fn move_particle(p: &mut Particle, ms: f32, wind: V3, pd: &ParticleData) {
    let dt = ms / 1000.0;
    p.age += ms;
    let mut a = p.acc;
    a = a - p.vel * pd.drag;
    a = a - wind * pd.wind;
    a = a + v3(0.0, 0.0, -GRAVITY) * pd.gravity;
    p.vel = p.vel + a * dt;
    p.pos = p.pos + p.vel * dt;
}

impl Emitter {
    pub fn new(data: Rc<EmitterData>, seed: u32) -> Emitter {
        let life_left = (data.lifetime_ms > 0.0).then_some(data.lifetime_ms);
        Emitter { data, parts: Vec::new(), until: 0.0, clock: 0.0, life_left, wind: V3::ZERO, colors: None, rng: seed.wrapping_mul(2654435761).max(1) }
    }

    fn rand(&mut self) -> f32 {
        // xorshift32
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    pub fn len(&self) -> usize {
        self.parts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// True once a one-shot emitter has finished and its last particle has died.
    pub fn finished(&self) -> bool {
        matches!(self.life_left, Some(l) if l <= 0.0) && self.parts.is_empty()
    }

    fn add(&mut self, pos: V3, axis: V3, vel: V3) {
        if self.parts.len() >= MAX_PARTICLES || self.data.particles.is_empty() {
            return;
        }
        let d = self.data.clone();
        let which = ((self.rand() * d.particles.len() as f32) as usize).min(d.particles.len() - 1);
        let pd = d.particles[which].clone();
        let axisx = if axis.z.abs() < 0.999 { axis.cross(v3(0.0, 0.0, 1.0)) } else { axis.cross(v3(1.0, 0.0, 0.0)) }.norm();
        let theta = (d.theta_max - d.theta_min) * self.rand() + d.theta_min;
        let phi = self.clock / 1000.0 * d.phi_ref_vel + self.rand() * d.phi_var;
        let dir = rotate(rotate(axis, axisx, theta), axis, phi).norm();
        let speed = d.velocity + d.velocity_var * 2.0 * self.rand() - d.velocity_var;
        let life = (pd.lifetime_ms + pd.lifetime_var_ms * 2.0 * self.rand() - pd.lifetime_var_ms).max(1.0);
        // exe 0x49b0e0: a random rate between the limits, on top of `spinSpeed`
        let spin = pd.spin_speed + pd.spin_min + (pd.spin_max - pd.spin_min) * self.rand();
        let v = dir * speed + vel * pd.inherited_vel;
        self.parts.push(Particle { pos: pos + dir * d.offset, vel: v, acc: v * pd.constant_accel, orient: dir, age: 0.0, life, spin, data: which });
    }

    fn advance(&mut self, ms: f32) {
        let (wind, d) = (self.wind, self.data.clone());
        for p in self.parts.iter_mut() {
            move_particle(p, ms, wind, &d.particles[p.data]);
        }
        self.parts.retain(|p| p.age < p.life);
    }

    /// Simulate `ms` milliseconds: age the particles, and eject new ones along `src` (if any).
    pub fn step(&mut self, ms: f32, src: Option<Source>) {
        self.advance(ms);
        self.clock += ms;
        let Some(s) = src else { return };
        let active = match self.life_left {
            Some(l) => l > 0.0,
            None => true,
        };
        let ms_active = match self.life_left {
            Some(l) => ms.min(l.max(0.0)),
            None => ms,
        };
        if let Some(l) = self.life_left.as_mut() {
            *l -= ms;
        }
        if !active {
            return;
        }
        let mut t = self.until;
        while t < ms_active {
            let f = if ms > 0.0 { t / ms } else { 0.0 };
            let pos = s.start.lerp(s.end, f);
            let before = self.parts.len();
            self.add(pos, s.axis, s.vel);
            if self.parts.len() > before && !self.data.override_advances && ms - t > 0.0 {
                // the particle has been alive for the rest of the step
                let (wind, d) = (self.wind, self.data.clone());
                let last = self.parts.len() - 1;
                let which = self.parts[last].data;
                move_particle(&mut self.parts[last], ms - t, wind, &d.particles[which]);
            }
            let period = (self.data.period_ms + (self.rand() * 2.0 - 1.0) * self.data.period_var_ms).max(1.0);
            t += period;
        }
        self.until = (t - ms).max(0.0);
    }

    /// Eject `n` particles at once around `centre` (a burst), each at a random spot of the disc of
    /// radius `radius` perpendicular to `axis`.
    pub fn burst(&mut self, centre: V3, axis: V3, radius: f32, n: usize, vel: V3) {
        let axisx = if axis.z.abs() < 0.999 { axis.cross(v3(0.0, 0.0, 1.0)) } else { axis.cross(v3(1.0, 0.0, 0.0)) }.norm();
        let axisy = axis.cross(axisx);
        for _ in 0..n {
            let a = self.rand() * std::f32::consts::TAU;
            let r = self.rand().sqrt() * radius;
            let p = centre + axisx * (a.cos() * r) + axisy * (a.sin() * r);
            self.add(p, axis, vel);
        }
    }

    /// Camera-facing (or streak-oriented) quads for the live particles. `frac_ms` extrapolates the
    /// particles that far past the last step, so motion stays smooth between simulation ticks.
    pub fn quads(&self, cam: V3, right: V3, up: V3, frac_ms: f32, out: &mut Vec<Quad>) {
        let d = &self.data;
        for p in &self.parts {
            let pd = &d.particles[p.data];
            let t = (p.age / p.life).clamp(0.0, 1.0);
            let (c, size) = pd.key(t, self.colors.as_ref());
            if c[3] <= 0.004 || size <= 0.0 {
                continue;
            }
            let pos = p.pos + p.vel * (frac_ms / 1000.0);
            let half = size * 0.5;
            let corners = if d.orient {
                let dir = if d.orient_on_velocity { p.vel } else { p.orient };
                if dir.len() < 1e-4 {
                    continue;
                }
                let to = pos - cam;
                let cross = to.cross(dir);
                if cross.len() < 1e-6 {
                    continue;
                }
                let cross = cross.norm() * half;
                let dir = dir.norm() * half;
                let (s, e) = (pos - dir, pos + dir);
                [s - cross, s + cross, e + cross, e - cross]
            } else {
                let (sn, cs) = (p.spin * (p.age / 1000.0)).to_radians().sin_cos();
                let r = right * cs + up * sn;
                let u = up * cs - right * sn;
                [pos - r * half + u * half, pos - r * half - u * half, pos + r * half - u * half, pos + r * half + u * half]
            };
            out.push(Quad { depth: (pos - cam).dot(up.cross(right)), tex: pd.texture.clone(), corners, rgb: [c[0], c[1], c[2]], alpha: c[3], additive: !pd.inv_alpha, u: (0.0, 1.0) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn simple(vel: f32) -> Rc<EmitterData> {
        let pd = Rc::new(ParticleData { lifetime_ms: 500.0, ..Default::default() });
        Rc::new(EmitterData { period_ms: 10.0, period_var_ms: 0.0, velocity: vel, velocity_var: 0.0, theta_min: 0.0, theta_max: 0.0, particles: vec![pd], ..Default::default() })
    }

    #[test]
    fn emits_at_the_period_and_particles_expire() {
        let mut e = Emitter::new(simple(1.0), 7);
        let s = Source { start: V3::ZERO, end: V3::ZERO, axis: v3(0.0, 0.0, 1.0), vel: V3::ZERO };
        e.step(100.0, Some(s));
        assert!((9..=11).contains(&e.len()), "{}", e.len());
        for _ in 0..20 {
            e.step(100.0, None);
        }
        assert!(e.is_empty());
    }

    #[test]
    fn gravity_pulls_down_and_negative_gravity_rises() {
        let heavy = Rc::new(ParticleData { gravity: 1.0, ..Default::default() });
        let light = Rc::new(ParticleData { gravity: -1.0, ..Default::default() });
        for (pd, sign) in [(heavy, -1.0f32), (light, 1.0)] {
            let ed = Rc::new(EmitterData { period_ms: 1000.0, velocity: 0.0, velocity_var: 0.0, theta_min: 0.0, theta_max: 0.0, particles: vec![pd], ..Default::default() });
            let mut e = Emitter::new(ed, 3);
            e.step(10.0, Some(Source { start: V3::ZERO, end: V3::ZERO, axis: v3(0.0, 0.0, 1.0), vel: V3::ZERO }));
            for _ in 0..50 {
                e.step(10.0, None);
            }
            let mut q = Vec::new();
            e.quads(v3(0.0, -10.0, 0.0), v3(1.0, 0.0, 0.0), v3(0.0, 0.0, 1.0), 0.0, &mut q);
            let z = q[0].corners.iter().map(|c| c.z).sum::<f32>() / 4.0;
            assert!(z * sign > 0.5, "z {} sign {}", z, sign);
        }
    }

    #[test]
    fn colour_and_size_follow_the_key_frames() {
        let pd = ParticleData { colors: [[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 0.5], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 1.0, 0.0]], sizes: [1.0, 2.0, 4.0, 4.0], times: [0.0, 0.5, 1.0, 1.0], ..Default::default() };
        let (c, s) = pd.key(0.0, None);
        assert_eq!((c, s), ([1.0, 0.0, 0.0, 1.0], 1.0));
        let (c, s) = pd.key(0.25, None);
        assert!((c[0] - 0.5).abs() < 1e-5 && (c[1] - 0.5).abs() < 1e-5 && (s - 1.5).abs() < 1e-5);
        let (c, s) = pd.key(1.0, None);
        assert!(c[3].abs() < 1e-5 && (s - 4.0).abs() < 1e-5);
    }

    #[test]
    fn a_burst_stays_inside_its_disc() {
        let mut e = Emitter::new(simple(0.0), 9);
        e.burst(v3(5.0, 5.0, 5.0), v3(0.0, 0.0, 1.0), 2.0, 200, V3::ZERO);
        assert_eq!(e.len(), 200);
        let mut q = Vec::new();
        e.quads(v3(0.0, 0.0, 0.0), v3(1.0, 0.0, 0.0), v3(0.0, 0.0, 1.0), 0.0, &mut q);
        for p in q {
            let c = (p.corners[0] + p.corners[2]) * 0.5;
            assert!((c.z - 5.0).abs() < 1e-3 && ((c.x - 5.0).powi(2) + (c.y - 5.0).powi(2)).sqrt() <= 2.01);
        }
    }

    #[test]
    fn a_one_shot_emitter_stops_after_its_lifetime() {
        let pd = Rc::new(ParticleData { lifetime_ms: 100.0, ..Default::default() });
        let ed = Rc::new(EmitterData { period_ms: 5.0, lifetime_ms: 50.0, particles: vec![pd], ..Default::default() });
        let mut e = Emitter::new(ed, 1);
        let s = Source { start: V3::ZERO, end: V3::ZERO, axis: v3(0.0, 0.0, 1.0), vel: V3::ZERO };
        for _ in 0..10 {
            e.step(32.0, Some(s));
        }
        assert!(e.finished());
    }
}
