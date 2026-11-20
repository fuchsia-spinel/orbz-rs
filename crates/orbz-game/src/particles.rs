//! Particle emitters in the running game: reads the `ParticleData` / `ParticleEmitterData` /
//! `SplashData` datablocks, owns the live emitters (ball trails, dust and bubbles, splashes, target
//! hit and ambient effects, `ParticleEmitterNode` objects) and turns their particles into quads for
//! the 3D view.

use crate::ball::{self, TICK_MS};
use crate::objs::*;
use crate::scene;
use orbz_world::math::*;
use orbz_world::particles::*;
use orbz_world::raster::{Batch, Blend, Camera, Texture, Vertex};
use orbz_world::raster::vert;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use torquescript::{Interp, ObjId, Value};

/// What an emitter belongs to.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Key {
    BallTrail(ObjId),
    BallTrail2(ObjId),
    BallBubbles(ObjId),
    BallDust(ObjId),
    Node(ObjId),
    TargetAmbient(ObjId),
    TargetHit(ObjId),
}

/// `SplashData` ring settings: rings leave the point of impact `freq` times a second for `life_ms`, each
/// growing for `ring_life` seconds.
#[derive(Clone)]
struct RingParams {
    segs: usize,
    freq: f32,
    ring_life: f32,
    life_ms: f32,
    vel: f32,
    accel: f32,
    start: f32,
    width: f32,
    height: f32,
    wrap: f32,
    times: [f32; 4],
    colors: [[f32; 4]; 4],
}

struct Ring {
    at: V3,
    born: u64,
    p: RingParams,
    tex: Option<Rc<Texture>>,
}

impl RingParams {
    fn read(it: &Interp, sp: ObjId) -> RingParams {
        let f = |k: &str, d: f32| num(it, sp, k).unwrap_or(d);
        let mut p = RingParams {
            segs: f("numSegments", 10.0).clamp(3.0, 64.0) as usize,
            freq: f("ejectionFreq", 5.0).max(0.1),
            ring_life: f("ringLifetime", 1.0).max(0.05),
            life_ms: f("lifetimeMS", 1000.0),
            vel: f("velocity", 3.0),
            accel: f("acceleration", 0.0),
            start: f("startRadius", 0.0),
            width: f("width", 4.0),
            height: f("height", 0.0),
            wrap: f("texWrap", 1.0).max(0.1),
            times: [0.0, 0.33, 0.66, 1.0],
            colors: [[1.0, 1.0, 1.0, 1.0]; 4],
        };
        for i in 0..4 {
            if let Some(c) = color(it, sp, &format!("colors_{}", i)) {
                p.colors[i] = c;
            }
            if let Some(t) = num(it, sp, &format!("times_{}", i)) {
                p.times[i] = t;
            }
        }
        p
    }

    /// Colour at a fraction of the ring's life.
    fn colour(&self, t: f32) -> [f32; 4] {
        let t = t.clamp(0.0, 1.0);
        for i in 0..3 {
            if t <= self.times[i + 1] || i == 2 {
                let span = (self.times[i + 1] - self.times[i]).max(1e-4);
                let k = ((t - self.times[i]) / span).clamp(0.0, 1.0);
                return std::array::from_fn(|c| self.colors[i][c] + (self.colors[i + 1][c] - self.colors[i][c]) * k);
            }
        }
        self.colors[3]
    }

    fn lifetime_ms(&self) -> f32 {
        self.life_ms + self.ring_life * 1000.0
    }
}

/// The quads of every ring of one splash that is alive `age` ms after the impact.
fn ring_quads(r: &Ring, age: f32, eye: V3, out: &mut Vec<Quad>) {
    let p = &r.p;
    let n = (p.life_ms / 1000.0 * p.freq).ceil().max(1.0) as usize;
    for k in 0..n {
        let a = age - k as f32 / p.freq * 1000.0;
        if a < 0.0 || a >= p.ring_life * 1000.0 {
            continue;
        }
        let frac = a / (p.ring_life * 1000.0);
        let secs = a / 1000.0;
        let inner = (p.start + p.vel * secs + 0.5 * p.accel * secs * secs).max(p.start.max(0.05));
        let outer = inner + p.width * (0.5 + 0.5 * frac);
        let c = p.colour(frac);
        // the band lies on the water and lifts a little at its outer edge
        let lift = p.height * 0.15;
        let pt = |rad: f32, ang: f32, z: f32| v3(r.at.x + rad * ang.cos(), r.at.y + rad * ang.sin(), r.at.z + 0.03 + z);
        for sgm in 0..p.segs {
            let (a0, a1) = (sgm as f32 / p.segs as f32 * std::f32::consts::TAU, (sgm + 1) as f32 / p.segs as f32 * std::f32::consts::TAU);
            let corners = [pt(inner, a0, 0.0), pt(outer, a0, lift), pt(outer, a1, lift), pt(inner, a1, 0.0)];
            let mid = (corners[0] + corners[2]) * 0.5;
            out.push(Quad {
                depth: (mid - eye).len(),
                tex: r.tex.clone(),
                corners,
                rgb: [c[0], c[1], c[2]],
                alpha: c[3],
                additive: false,
                u: (sgm as f32 / p.segs as f32 * p.wrap, (sgm + 1) as f32 / p.segs as f32 * p.wrap),
            });
        }
    }
}

#[derive(Default)]
pub struct Inner {
    emitters: HashMap<String, Option<Rc<EmitterData>>>,
    particles: HashMap<String, Option<Rc<ParticleData>>>,
    live: HashMap<Key, Emitter>,
    /// water splashes: emitter plus where it sits
    splashes: Vec<(Emitter, Source)>,
    /// the expanding rings of water splashes
    rings: Vec<Ring>,
    /// targets whose ambient emitter a script has switched on
    ambient: HashSet<ObjId>,
    /// per ball: (was under water, time it last left the water)
    water: HashMap<ObjId, (bool, u64)>,
    /// per ghost ball on a client: where it was drawn at the previous tick (its trail follows what is seen, not the newest sample)
    shown: HashMap<ObjId, V3>,
    soft: Option<Rc<Texture>>,
    seed: u32,
}

pub struct Particles(pub RefCell<Inner>);

pub fn particles(it: &Interp) -> Rc<Particles> {
    it.ext_get::<Particles>().expect("particles installed")
}

fn num(it: &Interp, id: ObjId, key: &str) -> Option<f32> {
    let s = it.get_field(id, key).as_string();
    let s = s.trim();
    match s {
        "" => None,
        "true" => Some(1.0),
        "false" => Some(0.0),
        _ => s.parse().ok(),
    }
}

fn color(it: &Interp, id: ObjId, key: &str) -> Option<[f32; 4]> {
    let v = floats(&it.get_field(id, key).as_string());
    (v.len() >= 4).then(|| [v[0], v[1], v[2], v[3]])
}

fn load_particle(it: &Interp, inner: &mut Inner, name: &str) -> Option<Rc<ParticleData>> {
    let key = name.to_ascii_lowercase();
    if let Some(p) = inner.particles.get(&key) {
        return p.clone();
    }
    let made = it.find_object(&Value::from(name)).filter(|id| it.objects.get(id).map(|o| o.datablock).unwrap_or(false)).map(|db| {
        let mut p = ParticleData::default();
        let set = |dst: &mut f32, k: &str| {
            if let Some(v) = num(it, db, k) {
                *dst = v;
            }
        };
        set(&mut p.drag, "dragCoefficient");
        set(&mut p.wind, "windCoefficient");
        set(&mut p.gravity, "gravityCoefficient");
        set(&mut p.inherited_vel, "inheritedVelFactor");
        set(&mut p.constant_accel, "constantAcceleration");
        set(&mut p.lifetime_ms, "lifetimeMS");
        set(&mut p.lifetime_var_ms, "lifetimeVarianceMS");
        set(&mut p.spin_speed, "spinSpeed");
        set(&mut p.spin_min, "spinRandomMin");
        set(&mut p.spin_max, "spinRandomMax");
        p.inv_alpha = num(it, db, "useInvAlpha").unwrap_or(0.0) != 0.0;
        p.use_emitter_colors = num(it, db, "useEmitterColors").unwrap_or(0.0) != 0.0;
        for i in 0..4 {
            if let Some(c) = color(it, db, &format!("colors_{}", i)) {
                p.colors[i] = c;
            }
            set(&mut p.sizes[i], &format!("sizes_{}", i));
            set(&mut p.times[i], &format!("times_{}", i));
        }
        let mut tex = it.get_field(db, "textureName").as_string();
        if tex.trim().is_empty() {
            tex = it.get_field(db, "texture").as_string();
        }
        if !tex.trim().is_empty() {
            p.texture = scene::texture_by_path(it, tex.trim());
        }
        Rc::new(p)
    });
    inner.particles.insert(key, made.clone());
    made
}

fn load_emitter(it: &Interp, inner: &mut Inner, name: &str) -> Option<Rc<EmitterData>> {
    let key = name.to_ascii_lowercase();
    if name.trim().is_empty() {
        return None;
    }
    if let Some(e) = inner.emitters.get(&key) {
        return e.clone();
    }
    let made = it.find_object(&Value::from(name)).filter(|id| it.objects.get(id).map(|o| o.datablock).unwrap_or(false)).map(|db| {
        let mut e = EmitterData::default();
        let set = |dst: &mut f32, k: &str| {
            if let Some(v) = num(it, db, k) {
                *dst = v;
            }
        };
        set(&mut e.period_ms, "ejectionPeriodMS");
        set(&mut e.period_var_ms, "periodVarianceMS");
        set(&mut e.velocity, "ejectionVelocity");
        set(&mut e.velocity_var, "velocityVariance");
        set(&mut e.offset, "ejectionOffset");
        set(&mut e.theta_min, "thetaMin");
        set(&mut e.theta_max, "thetaMax");
        set(&mut e.phi_ref_vel, "phiReferenceVel");
        set(&mut e.phi_var, "phiVariance");
        set(&mut e.lifetime_ms, "lifetimeMS");
        if let Some(v) = num(it, db, "overrideAdvances") {
            e.override_advances = v != 0.0;
        }
        if let Some(v) = num(it, db, "orientParticles") {
            e.orient = v != 0.0;
        }
        if let Some(v) = num(it, db, "orientOnVelocity") {
            e.orient_on_velocity = v != 0.0;
        }
        let list = it.get_field(db, "particles").as_string();
        for n in list.split_whitespace() {
            if let Some(p) = load_particle(it, inner, n) {
                e.particles.push(p);
            }
        }
        Rc::new(e)
    });
    inner.emitters.insert(key, made.clone());
    made
}

fn soft_disc() -> Rc<Texture> {
    // untextured particles: a soft round dot
    let n = 16usize;
    let mut img = orbz_gfx::Image::new(n, n);
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = ((x as f32 + 0.5) / n as f32 * 2.0 - 1.0, (y as f32 + 0.5) / n as f32 * 2.0 - 1.0);
            let a = (1.0 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            img.set(x, y, [255, 255, 255, (a * 255.0) as u8]);
        }
    }
    Rc::new(Texture::new(img))
}

/// One place an emitter is wanted this tick.
struct Want {
    key: Key,
    emitter: String,
    src: Option<Source>,
    colors: Option<[[f32; 4]; 2]>,
}

/// A burst of particles (ball dust).
struct Burst {
    key: Key,
    emitter: String,
    centre: V3,
    radius: f32,
    count: usize,
    vel: V3,
    colors: Option<[[f32; 4]; 2]>,
}

/// Dust colour when the terrain doesn't name one (exe 0x4c8e70).
const DUST: [[f32; 4]; 2] = [[0.46, 0.36, 0.26, 0.4], [0.46, 0.36, 0.26, 0.0]];

fn datablock_of(it: &Interp, id: ObjId) -> Option<ObjId> {
    it.find_object(&it.get_field(id, "dataBlock"))
}

/// Advance every emitter by one 32 ms tick. Called right after the ball physics.
pub fn step(it: &mut Interp) {
    let ps = particles(it);
    let mut st = ps.0.borrow_mut();
    let ms = TICK_MS as f32;
    let now = it.sim_time;
    let mut wants: Vec<Want> = Vec::new();
    let mut bursts: Vec<Burst> = Vec::new();
    let mut splashes: Vec<(String, V3, V3)> = Vec::new();
    let mut ring_spawns: Vec<Ring> = Vec::new();
    let hidden = objs(it).0.borrow().hidden.clone();
    let remote = crate::net::is_client(it);
    let ids: Vec<ObjId> = {
        let mut v: Vec<ObjId> = it.objects.keys().copied().collect();
        v.sort_unstable();
        v
    };
    for id in ids {
        let Some(o) = it.objects.get(&id) else { continue };
        if o.datablock {
            continue;
        }
        let class = o.class.to_ascii_lowercase();
        match class.as_str() {
            "ball" => {
                let Some(db) = datablock_of(it, id) else { continue };
                let (vel, stopped, frozen, under, mut contact, mut water_ev) = ball::with_state(it, id, |b| (b.vel, b.stopped, b.frozen, b.under_water, b.terrain_contact, b.water_event));
                let visible = !hidden.contains(&id) && fade_of(it, id) > 0.004;
                let mut pos = get_xform(it, id).p;
                let mut prev = objs(it).0.borrow().prev_pos.get(&id).copied().unwrap_or(pos);
                let followed = objs(it).0.borrow().pred.get(&id).map_or(false, |p| p.sim);
                if remote && !followed {
                    // another player's ball: the host sent its velocity and flags and what its physics did on each tick. The
                    // ball is drawn a little behind the newest sample, so its trail follows where it is drawn and its dust and
                    // splash come when it is seen to land
                    pos = crate::objs::render_xform(it, id).p;
                    prev = match st.shown.get(&id) {
                        Some(p) if (*p - pos).len() < 20.0 => *p,
                        _ => pos,
                    };
                    st.shown.insert(id, pos);
                    let ev = {
                        let o = objs(it);
                        let mut o = o.0.borrow_mut();
                        let (frac, buffered) = (o.tick_frac, o.buffered);
                        match o.ball_ev.get_mut(&id) {
                            Some(e) => {
                                // the drawing is at sample `latest - 2 + floor(frac)` (`frac` runs 0..2 between the three newest)
                                let shown = if buffered { e.latest.wrapping_sub(2).wrapping_add(frac.clamp(0.0, 2.0) as u32) } else { e.latest };
                                e.take_up_to(shown)
                            }
                            None => 0,
                        }
                    };
                    contact = visible && !stopped && !frozen && ev & 1 != 0;
                    water_ev = if ev & 2 != 0 { Some(ev & 4 != 0) } else { None };
                }
                let speed = vel.len();
                let w = st.water.entry(id).or_insert((false, 0));
                if w.0 && !under {
                    w.1 = now;
                }
                w.0 = under;
                let left_at = w.1;
                if visible && !frozen && !stopped && speed > 1e-3 {
                    let src = Source { start: prev, end: pos, axis: (vel * -1.0).norm(), vel };
                    let name = |k: &str| it.get_field(db, k).as_string();
                    wants.push(Want { key: Key::BallTrail(id), emitter: name("trailEmitter"), src: Some(src), colors: None });
                    if !under {
                        wants.push(Want { key: Key::BallTrail2(id), emitter: name("trailEmitter2"), src: Some(src), colors: None });
                    }
                    if under || now.saturating_sub(left_at) < 1000 {
                        wants.push(Want { key: Key::BallBubbles(id), emitter: name("bubbleEmitter"), src: Some(src), colors: None });
                    }
                }
                if visible && contact && speed >= 1.0 {
                    let radius = num(it, db, "dustRadius").unwrap_or(0.25) * (1.0 + speed / 12.0);
                    let name = it.get_field(db, "dustEmitter").as_string();
                    bursts.push(Burst { key: Key::BallDust(id), emitter: name, centre: pos - v3(0.0, 0.0, ball::BALL_RADIUS * 0.8), radius, count: if speed > 6.0 { 2 } else { 1 }, vel, colors: Some(DUST) });
                }
                if visible && water_ev.is_some() {
                    if let Some(sp) = it.find_object(&it.get_field(db, "Splash")) {
                        let surface = ball::water_boxes(it).iter().find(|(lo, hi)| pos.x >= lo.x && pos.x <= hi.x && pos.y >= lo.y && pos.y <= hi.y).map(|(_, hi)| hi.z).unwrap_or(pos.z);
                        let tex = it.get_field(sp, "texture").as_string();
                        let tex = if tex.trim().is_empty() { None } else { scene::texture_by_path(it, tex.trim()) };
                        ring_spawns.push(Ring { at: v3(pos.x, pos.y, surface), born: now, p: RingParams::read(it, sp), tex });
                        for k in 0..4 {
                            let n = it.get_field(sp, &format!("emitter_{}", k)).as_string();
                            if !n.trim().is_empty() {
                                splashes.push((n, v3(pos.x, pos.y, surface), vel));
                            }
                        }
                    }
                }
            }
            "particleemitternode" => {
                if hidden.contains(&id) || num(it, id, "active").map(|a| a == 0.0).unwrap_or(false) {
                    continue;
                }
                let xf = get_xform(it, id);
                let axis = xf.rot(v3(0.0, 0.0, 1.0)).norm();
                let velocity = num(it, id, "velocity").unwrap_or(1.0);
                let mult = datablock_of(it, id).and_then(|db| num(it, db, "timeMultiple")).unwrap_or(1.0);
                let _ = mult;
                wants.push(Want { key: Key::Node(id), emitter: it.get_field(id, "emitter").as_string(), src: Some(Source { start: xf.p, end: xf.p, axis, vel: axis * velocity }), colors: None });
            }
            "coursetarget" => {
                let Some(db) = datablock_of(it, id) else { continue };
                if hidden.contains(&id) {
                    continue;
                }
                let xf = get_xform(it, id);
                let src = Source { start: xf.p, end: xf.p, axis: xf.rot(v3(0.0, 0.0, 1.0)).norm(), vel: V3::ZERO };
                if st.ambient.contains(&id) {
                    wants.push(Want { key: Key::TargetAmbient(id), emitter: it.get_field(db, "ambientEmitter").as_string(), src: Some(src), colors: None });
                }
                if st.live.get(&Key::TargetHit(id)).map(|e| e.life_left.map(|l| l > 0.0).unwrap_or(true)).unwrap_or(false) {
                    wants.push(Want { key: Key::TargetHit(id), emitter: it.get_field(db, "hitEmitter").as_string(), src: Some(src), colors: None });
                }
            }
            _ => {}
        }
    }
    // drop emitters of objects that are gone
    st.live.retain(|k, e| {
        let id = match k {
            Key::BallTrail(i) | Key::BallTrail2(i) | Key::BallBubbles(i) | Key::BallDust(i) | Key::Node(i) | Key::TargetAmbient(i) | Key::TargetHit(i) => *i,
        };
        it.objects.contains_key(&id) || !e.is_empty()
    });
    st.water.retain(|id, _| it.objects.contains_key(id));
    st.shown.retain(|id, _| it.objects.contains_key(id));
    st.ambient.retain(|id| it.objects.contains_key(id));
    // bursts go into their (persistent) emitter before it is stepped
    for b in bursts {
        let Some(data) = load_emitter(it, &mut st, &b.emitter) else { continue };
        st.seed = st.seed.wrapping_add(1);
        let seed = st.seed;
        let e = st.live.entry(b.key).or_insert_with(|| Emitter::new(data, seed));
        e.colors = b.colors;
        e.burst(b.centre, v3(0.0, 0.0, 1.0), b.radius, b.count, b.vel);
    }
    let mut touched: HashSet<Key> = HashSet::new();
    for w in wants {
        let Some(data) = load_emitter(it, &mut st, &w.emitter) else { continue };
        st.seed = st.seed.wrapping_add(1);
        let seed = st.seed;
        let e = st.live.entry(w.key).or_insert_with(|| Emitter::new(data, seed));
        e.colors = w.colors;
        e.step(ms, w.src);
        touched.insert(w.key);
    }
    for (k, e) in st.live.iter_mut() {
        if !touched.contains(k) {
            e.step(ms, None);
        }
    }
    // a hit emitter that has run its course goes away with its particles
    st.live.retain(|k, e| !(matches!(k, Key::TargetHit(_)) && e.finished()));
    st.rings.extend(ring_spawns);
    st.rings.retain(|r| (now.saturating_sub(r.born)) as f32 <= r.p.lifetime_ms());
    // splashes
    for (name, at, vel) in splashes {
        if let Some(data) = load_emitter(it, &mut st, &name) {
            st.seed = st.seed.wrapping_add(1);
            let mut e = Emitter::new(data, st.seed);
            e.life_left = Some(if e.data.lifetime_ms > 0.0 { e.data.lifetime_ms } else { 500.0 });
            st.splashes.push((e, Source { start: at, end: at, axis: v3(0.0, 0.0, 1.0), vel }));
        }
    }
    for (e, s) in st.splashes.iter_mut() {
        e.step(ms, Some(*s));
    }
    st.splashes.retain(|(e, _)| !e.finished());
    if std::env::var("ORBZ_DEBUG_PART").is_ok() {
        let mut v: Vec<String> = st.live.iter().map(|(k, e)| format!("{:?}={}", k, e.len())).collect();
        v.sort();
        eprintln!("particles t={} {} splashes={} rings={}", now, v.join(" "), st.splashes.len(), st.rings.len());
    }
}

/// Quads for every live particle, back to front. The textures stay alive through the quads, so
/// call this before building the batch that draws them.
pub fn collect(it: &Interp, cam: &Camera) -> Vec<Quad> {
    let ps = particles(it);
    let mut st = ps.0.borrow_mut();
    if st.live.is_empty() && st.splashes.is_empty() && st.rings.is_empty() {
        return Vec::new();
    }
    let soft = st.soft.get_or_insert_with(soft_disc).clone();
    let frac = objs(it).0.borrow().tick_frac.clamp(0.0, 1.0) * TICK_MS as f32;
    let (right, up, eye) = (cam.xf.col(0), cam.xf.col(2), cam.xf.p);
    let mut out = Vec::new();
    for e in st.live.values() {
        e.quads(eye, right, up, frac, &mut out);
    }
    for (e, _) in st.splashes.iter() {
        e.quads(eye, right, up, frac, &mut out);
    }
    let now = it.sim_time;
    for r in st.rings.iter() {
        ring_quads(r, now.saturating_sub(r.born) as f32 + frac, eye, &mut out);
    }
    for q in out.iter_mut() {
        if q.tex.is_none() {
            q.tex = Some(soft.clone());
        }
    }
    out.retain(|q| q.depth > cam.near);
    if std::env::var("ORBZ_DEBUG_PART").is_ok() {
        eprintln!("collect: {} quads, camera at {:?}", out.len(), cam.xf.p);
    }
    out.sort_by(|a, b| b.depth.partial_cmp(&a.depth).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// Submit the quads to the batch (they must outlive it).
pub fn draw<'a>(b: &mut Batch<'a>, quads: &'a [Quad]) {
    const UV: [(f32, f32); 4] = [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0)];
    for q in quads {
        let Some(tex) = q.tex.as_ref() else { continue };
        let centre = (q.corners[0] + q.corners[2]) * 0.5;
        let r = (q.corners[0] - centre).len();
        if !b.sphere_visible(centre, r) {
            continue;
        }
        let k = (q.alpha.clamp(0.0, 1.0) * 255.0) as u8;
        let l = [q.rgb[0].clamp(0.0, 1.0), q.rgb[1].clamp(0.0, 1.0), q.rgb[2].clamp(0.0, 1.0)];
        let v: [Vertex; 4] = std::array::from_fn(|i| vert(q.corners[i], q.u.0 + UV[i].0 * (q.u.1 - q.u.0), UV[i].1, l));
        b.quad(tex.as_ref(), v, if q.additive { Blend::AdditiveK(k) } else { Blend::AlphaK(k) });
    }
}

pub fn install(it: &mut Interp) {
    it.ext_insert(Rc::new(Particles(RefCell::new(Inner::default()))));
    it.register_method("CourseTarget", "activateAmbientEmitter", |it, this, a| {
        let on = a.first().map(|v| v.as_num() != 0.0).unwrap_or(true);
        set_ambient(it, this, on);
        crate::net::note_fx(it, this, true, on);
        Value::default()
    });
    it.register_method("CourseTarget", "activateHitEmitter", |it, this, a| {
        let on = a.first().map(|v| v.as_num() != 0.0).unwrap_or(true);
        hit_emitter(it, this, on);
        crate::net::note_fx(it, this, false, on);
        Value::default()
    });
}

/// The target's ambient emitter (the hovering sparkle) on or off.
pub fn set_ambient(it: &Interp, this: ObjId, on: bool) {
    let ps = particles(it);
    let mut st = ps.0.borrow_mut();
    if on {
        st.ambient.insert(this);
    } else {
        st.ambient.remove(&this);
    }
}

/// How many emitters are alive (trails, dust, bursts, ambient sparkles): for tests and the profiler.
pub fn live_emitters(it: &Interp) -> usize {
    particles(it).0.borrow().live.len()
}

/// Whether the ball has a dust emitter running (it exists from the first puff).
#[cfg(test)]
pub fn has_dust(it: &Interp, ball: ObjId) -> bool {
    particles(it).0.borrow().live.contains_key(&Key::BallDust(ball))
}

pub fn ambient_on(it: &Interp, this: ObjId) -> bool {
    particles(it).0.borrow().ambient.contains(&this)
}

/// The target's hit emitter: a short burst that clears itself (on), or cut short (off).
pub fn hit_emitter(it: &Interp, this: ObjId, on: bool) {
    let ps = particles(it);
    let mut st = ps.0.borrow_mut();
    if !on {
        st.live.remove(&Key::TargetHit(this));
        return;
    }
    let Some(db) = it.find_object(&it.get_field(this, "dataBlock")) else { return };
    let name = it.get_field(db, "hitEmitter").as_string();
    if let Some(data) = load_emitter(it, &mut st, &name) {
        st.seed = st.seed.wrapping_add(1);
        let mut e = Emitter::new(data, st.seed);
        // a hit is a short burst: the emitter's own lifetime, or a third of a second
        e.life_left = Some(if e.data.lifetime_ms > 0.0 { e.data.lifetime_ms } else { 300.0 });
        st.live.insert(Key::TargetHit(this), e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objs;
    use orbz_world::raster::Camera;
    use std::cell::RefCell;

    fn interp() -> Interp {
        let mut it = Interp::new();
        objs::install(&mut it);
        it.ext_insert(Rc::new(scene::Scene(RefCell::new(scene::SceneInner::default()))));
        it.ext_insert(Rc::new(ball::Balls(RefCell::new(HashMap::new()))));
        install(&mut it);
        it
    }

    const DATA: &str = r#"
        datablock ParticleData(P1) { lifetimeMS = 1000; gravityCoefficient = 0; colors[0] = "1 1 1 1"; colors[1] = "1 1 1 0"; sizes[0] = 1; sizes[1] = 1; times[0] = 0; times[1] = 1; };
        datablock ParticleEmitterData(E1) { ejectionPeriodMS = 20; periodVarianceMS = 0; ejectionVelocity = 10; velocityVariance = 0; thetaMin = 0; thetaMax = 0; lifetimeMS = 100; particles = P1; };
        datablock ParticleEmitterData(E2) { ejectionPeriodMS = 20; periodVarianceMS = 0; ejectionVelocity = 10; velocityVariance = 0; thetaMin = 0; thetaMax = 0; particles = P1; };
    "#;

    fn camera() -> Camera {
        Camera { xf: Xform::look_at(v3(0.0, -20.0, 2.0), v3(0.0, 0.0, 2.0)), fov: 90f32.to_radians(), near: 0.3, far: 500.0 }
    }

    #[test]
    fn an_emitter_node_sends_particles_along_its_axis() {
        let mut it = interp();
        assert!(it.exec_source(DATA, "t.cs"));
        it.exec_source(r#"new ParticleEmitterNode(N1) { position = "0 0 0"; rotation = "1 0 0 0"; emitter = "E2"; velocity = "1"; };"#, "t2.cs");
        for _ in 0..10 {
            step(&mut it);
        }
        let quads = collect(&it, &camera());
        assert!(quads.len() >= 10, "{} quads", quads.len());
        // the node's local +z is up: the particles have risen above it
        let mean_z = quads.iter().map(|q| (q.corners[0].z + q.corners[2].z) * 0.5).sum::<f32>() / quads.len() as f32;
        assert!(mean_z > 0.5, "mean height {}", mean_z);
        // a node turned onto its side sends them sideways (along x) instead
        assert!(it.exec_source(r#"N1.setTransform("0 0 0 0 1 0 1.5708");"#, "t3.cs"));
        for _ in 0..20 {
            step(&mut it);
        }
        let quads = collect(&it, &camera());
        let max_x = quads.iter().map(|q| q.corners[0].x.abs()).fold(0.0, f32::max);
        assert!(max_x > 3.0, "max |x| {}", max_x);
    }

    #[test]
    fn a_target_hit_is_a_short_burst_that_clears_itself() {
        let mut it = interp();
        assert!(it.exec_source(DATA, "t.cs"));
        it.exec_source(
            r#"datablock CourseTargetData(TD) { hitEmitter = "E1"; };
               new CourseTarget(T1) { position = "0 0 0"; rotation = "1 0 0 0"; dataBlock = "TD"; };
               T1.activateHitEmitter(1);"#,
            "t4.cs",
        );
        step(&mut it);
        step(&mut it);
        assert!(!collect(&it, &camera()).is_empty(), "burst is visible");
        // 100 ms of emitting, 1000 ms of life, then nothing is left
        for _ in 0..50 {
            step(&mut it);
        }
        assert!(collect(&it, &camera()).is_empty());
        assert!(particles(&it).0.borrow().live.is_empty(), "the finished emitter is dropped");
    }

    #[test]
    fn splash_rings_grow_fade_and_end() {
        let p = RingParams { segs: 12, freq: 10.0, ring_life: 0.7, life_ms: 300.0, vel: 10.0, accel: -3.0, start: 0.0, width: 4.0, height: 2.0, wrap: 5.0, times: [0.0, 0.4, 0.8, 1.0], colors: [[0.7, 0.8, 1.0, 0.0], [0.7, 0.8, 1.0, 0.3], [0.7, 0.8, 1.0, 0.7], [0.7, 0.8, 1.0, 0.0]] };
        let ring = Ring { at: v3(0.0, 0.0, 10.0), born: 0, p, tex: None };
        let eye = v3(0.0, -30.0, 20.0);
        let count = |age: f32| {
            let mut q = Vec::new();
            ring_quads(&ring, age, eye, &mut q);
            q
        };
        // nothing before the splash, a ring of 12 segments just after, several nested rings a little later
        assert_eq!(count(0.0).len(), 12);
        assert!(count(250.0).len() >= 36, "rings are emitted ten times a second");
        // the first ring has grown outwards by 0.4 s and sits on the water
        let q = count(400.0);
        let far = q.iter().flat_map(|q| q.corners).map(|c| (c.x * c.x + c.y * c.y).sqrt()).fold(0.0, f32::max);
        assert!(far > 4.0, "{far}");
        assert!(q.iter().flat_map(|q| q.corners).all(|c| c.z >= 10.0 && c.z < 10.5));
        // texture wraps five times round the circle
        assert!((q.iter().map(|q| q.u.1).fold(0.0, f32::max) - 5.0).abs() < 1e-4);
        // colour fades in and out
        assert!(RingParams::colour(&ring.p, 0.0)[3] < 0.01 && (RingParams::colour(&ring.p, 0.8)[3] - 0.7).abs() < 1e-4 && RingParams::colour(&ring.p, 1.0)[3] < 0.01);
        // everything is over after the emitter's life plus a ring's life
        assert!(count(1100.0).is_empty());
    }

    #[test]
    fn splash_rings_are_visible_from_above_the_water() {
        use orbz_world::raster::Renderer;
        let mut img = orbz_gfx::Image::new(8, 8);
        for y in 0..8 {
            for x in 0..8 {
                img.set(x, y, [255, 255, 255, 255]);
            }
        }
        let tex = Rc::new(Texture::new(img));
        let p = RingParams { segs: 16, freq: 5.0, ring_life: 1.0, life_ms: 100.0, vel: 5.0, accel: 0.0, start: 2.0, width: 3.0, height: 0.0, wrap: 4.0, times: [0.0, 0.3, 0.6, 1.0], colors: [[1.0, 1.0, 1.0, 1.0]; 4] };
        let ring = Ring { at: v3(0.0, 0.0, 0.0), born: 0, p, tex: Some(tex) };
        // camera 12 above the water looking straight down
        let xf = Xform::from_axis_angle(v3(0.0, 0.0, 12.0), v3(1.0, 0.0, 0.0), -90.0);
        let cam = Camera { xf, fov: 70f32.to_radians(), near: 0.1, far: 200.0 };
        let mut quads = Vec::new();
        ring_quads(&ring, 500.0, cam.xf.p, &mut quads);
        assert!(!quads.is_empty());
        let mut b = Batch::new(64, 64, cam);
        b.clear = [0, 0, 0];
        draw(&mut b, &quads);
        let mut r = Renderer::new(64, 64);
        r.execute(&b);
        let lit = |x: usize, y: usize| r.color[(y * 64 + x) * 4] > 20;
        assert!(!lit(32, 32), "the middle of the ring is empty water");
        let n = (0..64 * 64).filter(|i| r.color[i * 4] > 20).count();
        assert!(n > 100, "a ring seen from above shows up ({n} lit pixels)");
    }
}
