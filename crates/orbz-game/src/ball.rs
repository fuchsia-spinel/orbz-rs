//! Ball physics and the `Ball` console methods.
//!
//! Reimplementation of the exe's `Ball::processTick` (0x4c3750 -> 0x4c3900): every 32 ms it
//! applies forces (0x4c3e20: water drag/lift, gravity `gravityMod * -9.81 * mass`, wind, magnets),
//! sweeps the ball along its velocity in up to three contact steps (0x4c4720) and answers each
//! contact with 0x4c4400: below 4 m/s (8 when heavy) the ball stops and `onStopped` fires,
//! otherwise it bounces with `v += n * ((1 + elasticity) * vn + 0.05)` after removing tangential
//! speed up to `friction * vn`. Collision shape is a sphere standing in for the exe's swept box.

use crate::objs::*;
use crate::scene;
use orbz_world::collide::*;
use orbz_world::math::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use torquescript::{Interp, ObjId, Value};

pub const TICK_MS: u64 = 32;
pub const DT: f32 = 0.032;
const GRAVITY: f32 = 9.81;
/// below this speed (m/s) a contact stops the ball; doubled for a heavy ball (exe 0x685924)
const STOP_SPEED: f32 = 4.0;
pub const BALL_RADIUS: f32 = 0.9;

/// One entry of the exe's good-target list (0x18 bytes: object, sort key, aim vector, can-hit flag).
#[derive(Clone, Debug)]
pub struct Good {
    pub id: ObjId,
    pub key: f32,
    pub aim: V3,
    pub hit: bool,
}

/// Does a ball bounce off the stars and power-ups it scores? When true (the exe's behaviour: every contact whose object is not an
/// item goes through the bounce function) a ball that touches a target scores it and is deflected by it like by any solid. When
/// false a ball scores a target on the first touch and flies on through it at full speed. A ball fired by an accelerator does
/// that whatever this says (`BallState::pierce`). A sticky ball scores and drops either way (the exe zeroes its velocity at any
/// object that is not terrain or interior).
pub const TARGETS_BOUNCE: bool = true;

#[derive(Clone, Debug)]
pub struct BallState {
    pub vel: V3,
    pub frozen: bool,
    pub sticky: bool,
    pub heavy: bool,
    pub buoyant: bool,
    pub under_water: bool,
    pub magnetic: bool,
    /// at rest: no movement until a shot, or until the ground under it disappears
    pub stopped: bool,
    /// stuck to a surface by `sticky`
    pub stuck: bool,
    pub tick: u64,
    pub last_hit: u64,
    pub ground_checked: Option<V3>,
    pub outside: bool,
    pub shape_name: String,
    pub touching: Vec<ObjId>,
    /// candidate shot targets for the bot helpers (findGoodTargets)
    pub good: Vec<Good>,
    /// where the ball was at the end of the last tick (a different position now means a script moved it)
    pub last_pos: Option<V3>,
    /// this tick the ball touched the terrain (dust)
    pub terrain_contact: bool,
    /// this tick the ball entered (true) or left (false) the water (splash)
    pub water_event: Option<bool>,
    /// physics ticks in a row the ball has been in flight (not stopped, not frozen, faster than [`FLIGHT_SPEED`])
    pub flight_ticks: u32,
    /// counts every `setVelocity` (a shot, an accelerator, a bounce pad): a client that predicts its own shot tells the host's
    /// answer apart from the ticks before it by this
    pub impulse: u8,
    /// physics ticks the ball has spent moving since the last `setVelocity`. It stops counting when the ball stops, so a ball at
    /// rest has a steady state to compare (and to send): see `net::predict`
    pub k: u32,
    /// stars and power-ups the ball has scored and is still overlapping: it flies through them (see [`TARGETS_BOUNCE`])
    pub through: Vec<ObjId>,
    /// fired by an accelerator (the Rise Above "super shot transporter"): scores every star it touches and flies on through
    /// them at full speed, whatever [`TARGETS_BOUNCE`] says. Stars only: a power-up still stops and bounces it. Set by `setVelocity` when the ball sits on an accelerator, cleared by
    /// the next `setVelocity` and when the ball stops
    pub pierce: bool,
}

impl Default for BallState {
    fn default() -> BallState {
        BallState {
            vel: V3::ZERO,
            frozen: false,
            sticky: false,
            heavy: false,
            buoyant: false,
            under_water: false,
            magnetic: true,
            stopped: true,
            stuck: false,
            tick: 0,
            last_hit: 0,
            ground_checked: None,
            outside: false,
            shape_name: String::new(),
            touching: Vec::new(),
            good: Vec::new(),
            last_pos: None,
            terrain_contact: false,
            water_event: None,
            flight_ticks: 0,
            impulse: 0,
            k: 0,
            through: Vec::new(),
            pierce: false,
        }
    }
}

pub struct Balls(pub RefCell<HashMap<ObjId, BallState>>);

pub fn balls(it: &Interp) -> Rc<Balls> {
    it.ext_get::<Balls>().expect("ball state")
}

pub fn with_state<R>(it: &Interp, id: ObjId, f: impl FnOnce(&mut BallState) -> R) -> R {
    with(it, id, f)
}

fn with<R>(it: &Interp, id: ObjId, f: impl FnOnce(&mut BallState) -> R) -> R {
    let b = balls(it);
    let mut m = b.0.borrow_mut();
    f(m.entry(id).or_default())
}

pub fn v3s(v: V3) -> Value {
    Value::from(format!("{} {} {}", v.x, v.y, v.z))
}

fn arg_v3(a: &[Value], i: usize) -> V3 {
    parse_v3(&a.get(i).map(|v| v.as_string()).unwrap_or_default())
}

fn is_ball(it: &Interp, id: ObjId) -> bool {
    it.objects.get(&id).map(|o| !o.datablock && o.class.eq_ignore_ascii_case("ball")).unwrap_or(false)
}

pub fn shape_name(it: &Interp, id: ObjId) -> String {
    with(it, id, |b| b.shape_name.clone())
}

fn num_field(it: &Interp, id: ObjId, k: &str, d: f32) -> f32 {
    let s = it.get_field(id, k).as_string();
    s.trim().parse::<f32>().unwrap_or(d)
}

pub fn install(it: &mut Interp) {
    it.ext_insert(Rc::new(Balls(RefCell::new(HashMap::new()))));
    it.register_method("Ball", "freeze", |it, this, a| {
        let f = a.first().map(|v| v.as_num() != 0.0).unwrap_or(true);
        with(it, this, |b| {
            b.frozen = f;
            if f {
                b.vel = V3::ZERO;
            }
        });
        Value::default()
    });
    it.register_method("Ball", "setVelocity", |it, this, a| {
        let v = arg_v3(a, 0);
        let pierce = on_accelerator(it, this);
        with(it, this, |b| {
            b.vel = v;
            b.pierce = pierce;
            b.stopped = false;
            b.stuck = false;
            b.ground_checked = None;
            b.impulse = b.impulse.wrapping_add(1);
            b.k = 0;
        });
        Value::default()
    });
    it.register_method("Ball", "getVelocity", |it, this, _| v3s(with(it, this, |b| b.vel)));
    it.register_method("Ball", "isUnderWater", |it, this, _| Value::from(with(it, this, |b| b.under_water)));
    it.register_method("Ball", "isJustAboveWater", |it, this, _| {
        let p = get_xform(it, this).p;
        let under = with(it, this, |b| b.under_water);
        let w = water_boxes(it);
        // exe 0x4c97f0: a ray five units straight down meets water
        Value::from(!under && w.iter().any(|(lo, hi)| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y && hi.z <= p.z && hi.z >= p.z - 5.0))
    });
    it.register_method("Ball", "isSticky", |it, this, _| Value::from(with(it, this, |b| b.sticky)));
    it.register_method("Ball", "setSticky", |it, this, a| {
        let f = a.first().map(|v| v.as_num() != 0.0).unwrap_or(true);
        with(it, this, |b| {
            b.sticky = f;
            if !f {
                b.stuck = false;
            }
        });
        Value::default()
    });
    it.register_method("Ball", "setHeavy", |it, this, a| {
        let f = a.first().map(|v| v.as_num() != 0.0).unwrap_or(true);
        with(it, this, |b| b.heavy = f);
        Value::default()
    });
    it.register_method("Ball", "setBuoyant", |it, this, a| {
        let f = a.first().map(|v| v.as_num() != 0.0).unwrap_or(true);
        with(it, this, |b| b.buoyant = f);
        Value::default()
    });
    it.register_method("Ball", "setShapeName", |it, this, a| {
        let n = a.first().map(|v| v.as_string()).unwrap_or_default();
        with(it, this, |b| b.shape_name = n);
        Value::default()
    });
    it.register_method("Ball", "getShapeName", |it, this, _| Value::from(with(it, this, |b| b.shape_name.clone())));
    it.register_method("Ball", "applyMagneticForces", |it, this, a| {
        let f = a.first().map(|v| v.as_num() != 0.0).unwrap_or(true);
        with(it, this, |b| b.magnetic = f);
        Value::default()
    });
    for name in ["setCollisionTimeout"] {
        it.register_method("Ball", name, |_, _, _| Value::default());
    }
    // startFade(time, delay, out): the ball fades out (teleportal entry) or back in (exit)
    it.register_method("Ball", "startFade", |it, this, a| {
        let n = |i: usize| a.get(i).map(|v| v.as_num().max(0.0) as u64).unwrap_or(0);
        let out = a.get(2).map(|v| v.as_num() != 0.0).unwrap_or(false);
        let f = Fade { start: it.sim_time, time: n(0), delay: n(1), out };
        objs(it).0.borrow_mut().fades.insert(this, f);
        Value::default()
    });
    install_aiming(it);
    it.register_method("Ball", "getAimFromPosition", |it, this, _| {
        let p = get_xform(it, this).p;
        let sc = scene::scene(it);
        let inner = sc.0.borrow();
        // course targets (a star hovering above where the ball stopped) are not in the way of the camera
        let w = World::new(it, &inner).scenery_only();
        v3s(aim_from(&w, p))
    });
    it.register_method("Ball", "estimateLanding", |it, this, _| {
        // exe 0x4c94c0: run the physics forward until the ball stops; "x y z seconds"
        let p = get_xform(it, this).p;
        let mut st = with(it, this, |b| b.clone());
        let Some(db) = it.find_object(&it.get_field(this, "dataBlock")) else { return Value::from(format!("{} {} {} 0", p.x, p.y, p.z)) };
        let par = Params::read(it, db);
        let sc = scene::scene(it);
        let inner = sc.0.borrow();
        let w = World::new(it, &inner);
        let mut pos = p;
        let mut t = 0.0;
        let mut ev = Vec::new();
        let mut n = 0;
        while !st.stopped && n < 4000 {
            advance(&w, &par, &mut st, &mut pos, &mut ev);
            ev.clear();
            t += DT;
            n += 1;
        }
        Value::from(format!("{} {} {} {}", pos.x, pos.y, pos.z, t))
    });
}



/// Water boxes in the mission: (min corner, max corner) in world space.
pub fn water_boxes(it: &Interp) -> Vec<(V3, V3)> {
    it.objects
        .iter()
        .filter(|(_, o)| !o.datablock && o.class.eq_ignore_ascii_case("waterblock"))
        .map(|(id, _)| {
            let p = parse_v3(&it.get_field(*id, "position").as_string());
            let s = parse_v3(&it.get_field(*id, "scale").as_string());
            (p, p + s)
        })
        .collect()
}

fn mission_area(it: &Interp) -> Option<(f32, f32, f32, f32)> {
    let id = it.objects.iter().find(|(_, o)| !o.datablock && o.class.eq_ignore_ascii_case("missionarea")).map(|(i, _)| *i)?;
    let f = floats(&it.get_field(id, "area").as_string());
    if f.len() >= 4 {
        Some((f[0], f[1], f[2], f[3]))
    } else {
        None
    }
}

/// Datablock values the physics reads (BallData: friction 0x414, elasticity 0x418, gravityMod
/// 0x428; ShapeBaseData mass 0x70).
#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub friction: f32,
    pub elasticity: f32,
    pub gravity_mod: f32,
    pub mass: f32,
}

impl Params {
    pub fn read(it: &Interp, db: ObjId) -> Params {
        Params {
            friction: num_field(it, db, "friction", 0.0),
            elasticity: num_field(it, db, "elasticity", 0.0),
            gravity_mod: num_field(it, db, "gravityMod", 1.0),
            mass: num_field(it, db, "mass", 1.0),
        }
    }
}

/// A course target's magnet: (position, force).
type Magnet = (V3, f32);

/// What the physics collides with.
pub struct World<'a> {
    water: Vec<(V3, V3)>,
    magnets: Vec<Magnet>,
    /// solid course targets: id, centre, radius
    solids: Vec<(ObjId, V3, f32)>,
    /// hidden objects (collected power-ups, stars not in play) have no collision
    hidden: std::collections::HashSet<ObjId>,
    /// the course targets that are stars (`startarget.dts`): the only targets an accelerator shot flies through
    /// (`BallState::pierce`). Power-ups and every other solid still stop and bounce it
    stars: std::collections::HashSet<ObjId>,
    /// ignore course targets (the camera only collides with scenery)
    scenery_only: bool,
    sc: &'a scene::SceneInner,
}

impl<'a> World<'a> {
    pub fn new(it: &Interp, sc: &'a scene::SceneInner) -> World<'a> {
        let magnets = it
            .objects
            .iter()
            .filter(|(_, o)| !o.datablock && o.class.eq_ignore_ascii_case("coursetarget"))
            .filter_map(|(id, _)| {
                let own = it.get_field(*id, "magnetForce").as_string();
                let f = if own.trim().is_empty() {
                    it.find_object(&it.get_field(*id, "dataBlock")).map(|db| num_field(it, db, "magnetForce", 0.0)).unwrap_or(0.0)
                } else {
                    own.trim().parse::<f32>().unwrap_or(0.0)
                };
                (f != 0.0).then(|| (get_xform(it, *id).p, f))
            })
            .collect();
        let stars = it
            .objects
            .iter()
            .filter(|(_, o)| !o.datablock && o.class.eq_ignore_ascii_case("coursetarget"))
            .filter(|(id, _)| it.find_object(&it.get_field(**id, "dataBlock")).map_or(false, |db| it.get_field(db, "shapeFile").as_string().to_ascii_lowercase().contains("startarget")))
            .map(|(id, _)| *id)
            .collect();
        World { water: water_boxes(it), magnets, solids: Vec::new(), hidden: objs(it).0.borrow().hidden.clone(), stars, scenery_only: false, sc }
    }

    /// The same world without the course targets, for the camera.
    pub fn scenery_only(mut self) -> Self {
        self.scenery_only = true;
        self
    }

    /// Is this contact source a course target (a star or power-up, with a hull or as a sphere)?
    fn is_target(&self, id: ObjId) -> bool {
        self.solids.iter().any(|s| s.0 == id) || self.sc.statics.get(&id).map_or(false, |c| c.target)
    }

    /// Is this contact source a star (not a power-up)?
    fn is_star(&self, id: ObjId) -> bool {
        self.stars.contains(&id)
    }

    fn in_water(&self, p: V3) -> bool {
        self.water.iter().any(|(lo, hi)| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y && p.z >= lo.z && p.z < hi.z)
    }

    /// Height of the water surface the segment a->b crosses, if any.
    fn crosses_surface(&self, a: V3, b: V3) -> Option<f32> {
        self.water.iter().find_map(|(lo, hi)| {
            let inside = a.x >= lo.x && a.x <= hi.x && a.y >= lo.y && a.y <= hi.y;
            (inside && (a.z - hi.z) * (b.z - hi.z) <= 0.0 && a.z != b.z).then_some(hi.z)
        })
    }

    pub fn contacts(&self, pos: V3, r: f32) -> Vec<(Option<ObjId>, Hit)> {
        let mut hits = Vec::new();
        if let Some((_, t)) = &self.sc.terrain {
            if let Some(hit) = sphere_vs_terrain(&t.terrain, pos, r) {
                hits.push((None, hit));
            }
        }
        for (iid, inst) in self.sc.interiors.iter() {
            let mut v = Vec::new();
            sphere_vs_interior(inst, pos, r, &mut v);
            for hit in v {
                hits.push((Some(*iid), hit));
            }
        }
        for (sid, col) in self.sc.statics.iter() {
            if col.tris.is_empty() || (self.scenery_only && col.target) || self.hidden.contains(sid) || self.sc.triggers.contains(sid) || (pos - col.center).len() > col.radius + r {
                continue;
            }
            for (p, n) in &col.tris {
                let q = closest_on_tri(pos, p[0], p[1], p[2]);
                let d = pos - q;
                let dist = d.len();
                if dist >= r {
                    continue;
                }
                // the collision hulls are closed: only the outside of a face pushes
                let side = d.dot(*n);
                let normal = if dist > 1e-5 && side > 0.0 { d * (1.0 / dist) } else if side > -r * 0.25 { *n } else { continue };
                hits.push((Some(*sid), Hit { normal, depth: r - dist }));
            }
        }
        for (id, c, rad) in &self.solids {
            let d = pos - *c;
            let dist = d.len();
            if dist < r + rad {
                let normal = if dist > 1e-4 { d * (1.0 / dist) } else { v3(0.0, 0.0, 1.0) };
                hits.push((Some(*id), Hit { normal, depth: r + rad - dist }));
            }
        }
        hits
    }

    /// A ray straight down finds something solid within `len` (exe 0x4c3e20 wake-up test).
    fn ground_below(&self, p: V3, len: f32) -> bool {
        if let Some((_, t)) = &self.sc.terrain {
            if let Some(h) = t.terrain.height_at(p.x, p.y) {
                if h >= p.z - len {
                    return true;
                }
            }
        }
        let mut d = 0.0;
        while d <= len {
            if self.sc.interiors.values().any(|i| {
                let mut v = Vec::new();
                sphere_vs_interior(i, p - v3(0.0, 0.0, d), 0.1, &mut v);
                !v.is_empty()
            }) {
                return true;
            }
            d += 0.25;
        }
        false
    }
}

/// Where the aiming camera goes once the ball has stopped (exe 0x4ca330): five units above the ball when
/// that way is clear of scenery, else the ball itself.
pub fn aim_from(w: &World, p: V3) -> V3 {
    for i in 1..=10 {
        if !w.contacts(p + v3(0.0, 0.0, 0.5 * i as f32), BALL_RADIUS).is_empty() {
            return p;
        }
    }
    p + v3(0.0, 0.0, 5.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ev {
    Stopped,
    /// source interior (None = terrain) and whether the previous hit was less than 200 ms ago
    Collision(Option<ObjId>, bool),
    Water(bool),
    FreeFall,
}

/// Is the ball sitting on an accelerator? The script places a ball it launches at the accelerator's transform (`acceleratorHit`)
/// and sets its velocity from there (`acceleratorExit`), so a ball at an accelerator's position when it gets a velocity is being
/// fired by it. An ordinary shot starts away from every accelerator.
fn on_accelerator(it: &Interp, ball: ObjId) -> bool {
    let p = get_xform(it, ball).p;
    it.objects.iter().any(|(id, o)| {
        !o.datablock
            && o.class.eq_ignore_ascii_case("coursetarget")
            && it.find_object(&it.get_field(*id, "dataBlock")).map_or(false, |db| it.get_field(db, "shapeFile").as_string().to_ascii_lowercase().contains("accelerator"))
            && (get_xform(it, *id).p - p).len() < 2.0
    })
}

fn stop(st: &mut BallState, ev: &mut Vec<Ev>) {
    st.pierce = false;
    st.vel = V3::ZERO;
    st.stopped = true;
    ev.push(Ev::Stopped);
}

/// A ball faster than this (m/s) and not at rest is "in flight".
pub const FLIGHT_SPEED: f32 = 8.0;
/// Ticks of flight (about 0.4 s) after which a camera still held in aiming mode has been left behind.
pub const FOLLOW_AFTER_TICKS: u32 = 12;

/// The ball has been in flight for a while: if its owner's camera is still the fixed aiming camera (a script cancelled or never
/// ran the switch to the follow camera, as `GameConnection::switchToFollowCamera` does 100 ms after a shot), put it back on
/// the ball, so a shot is never watched from where it was fired.
fn follow_watchdog(it: &mut Interp, ball: ObjId) {
    let Some(client) = it.find_object(&it.get_field(ball, "client")) else { return };
    let Some(cam) = it.find_object(&it.get_field(client, "Camera")) else { return };
    let fly = objs(it).0.borrow().cams.get(&cam).map_or(false, |c| c.mode == CamMode::Fly);
    let aiming = it.get_field(client, "aiming").as_num() != 0.0;
    if !(fly && aiming) {
        return;
    }
    if std::env::var_os("ORBZ_CAMDBG").is_some() {
        eprintln!("camera: ball {ball} has been in flight for {} ticks and the camera is still aiming: following it", FOLLOW_AFTER_TICKS);
    }
    it.call_method(client, "switchToFollowCamera", &[]);
}

/// One 32 ms tick of one ball: forces, then the contact sweep. Pure apart from `st`, `pos` and `ev`.
pub fn advance(w: &World, p: &Params, st: &mut BallState, pos: &mut V3, ev: &mut Vec<Ev>) {
    st.tick += 1;
    if st.frozen {
        return;
    }
    if !st.stopped {
        st.k = st.k.saturating_add(1);
    }
    let heavy = if st.heavy { 2.0 } else { 1.0 };
    // ---- water (0x4c3e20)
    if w.in_water(*pos) {
        let (drag, lift) = if st.buoyant { (1.5, GRAVITY * p.gravity_mod * if st.heavy { 8.0 } else { 6.0 }) } else { (0.75, GRAVITY * p.gravity_mod * 1.5) };
        if st.buoyant {
            st.stopped = false;
            st.stuck = false;
        }
        st.vel.z += lift * DT;
        st.vel = st.vel - st.vel * (drag * DT);
    }
    if st.buoyant && st.vel.len() < STOP_SPEED * 4.0 {
        if let Some(top) = w.crosses_surface(*pos, *pos + st.vel * DT) {
            // a floating ball comes to rest on the surface
            pos.z = top + 1.0;
            stop(st, ev);
            if st.under_water {
                st.under_water = false;
                ev.push(Ev::Water(false));
            }
            return;
        }
    }
    if !st.stopped || st.stuck {
        // ---- gravity: gravityMod * -9.81 * mass (heavy doubles the mass), exe 0x4c8a70
        st.vel.z -= p.gravity_mod * GRAVITY * p.mass * heavy * DT;
        // ---- magnets (0x4c87b0)
        if st.magnetic {
            for (mp, force) in &w.magnets {
                let d = *pos - *mp;
                let dist = d.len();
                if dist > 200.0 {
                    continue;
                }
                let f = (200.0 - dist) * 0.005 * force;
                if f.abs() < 0.005 || dist < 1e-4 {
                    continue;
                }
                let dir = d * (1.0 / dist);
                st.vel = st.vel + dir * (f * -DT / (p.mass * heavy));
            }
        }
    } else if st.ground_checked != Some(*pos) {
        // a ball at rest starts falling again when nothing is under it any more
        st.ground_checked = Some(*pos);
        if !w.ground_below(*pos, 5.0) {
            st.stopped = false;
            st.vel = V3::ZERO;
            ev.push(Ev::FreeFall);
        }
    }
    if st.stopped {
        return;
    }
    // ---- move and collide (0x4c4720): at most three contacts per tick
    let r = BALL_RADIUS;
    let mut remaining = DT;
    let mut contacts = 0;
    while contacts < 3 {
        let disp = st.vel * remaining;
        let sub = ((disp.len() / (r * 0.5)).ceil() as usize).clamp(1, 64);
        let step = disp * (1.0 / sub as f32);
        let mut found: Option<(Option<ObjId>, V3, f32, f32)> = None;
        for s in 0..sub {
            *pos = *pos + step;
            let mut best: Option<(Option<ObjId>, V3, f32)> = None;
            for (src, hit) in w.contacts(*pos, r) {
                if !st.sticky {
                    // with TARGETS_BOUNCE off every target is flown through; an accelerator shot flies through stars only, a
                    // power-up (or anything else solid) still stops it
                    if let Some(tid) = src.filter(|t| w.is_target(*t) && (!TARGETS_BOUNCE || (st.pierce && w.is_star(*t)))) {
                        // scored on the first touch, then not in the way: no push-out, no bounce
                        if !st.through.contains(&tid) {
                            st.through.push(tid);
                            ev.push(Ev::Collision(src, true));
                        }
                        continue;
                    }
                }
                if hit.depth > 0.0 {
                    *pos = *pos + hit.normal * hit.depth;
                }
                let vn = -st.vel.dot(hit.normal);
                if vn >= 0.0 && best.map(|b| vn > b.2).unwrap_or(true) {
                    best = Some((src, hit.normal, vn));
                }
            }
            if let Some((src, n, vn)) = best {
                found = Some((src, n, vn, (s + 1) as f32 / sub as f32));
                break;
            }
        }
        let Some((src, n, vn, frac)) = found else { break };
        remaining *= 1.0 - frac;
        contacts += 1;
        // ---- contact response (0x4c4400)
        if st.sticky && !st.stuck {
            if src.map_or(false, |s| w.is_target(s)) {
                // a sticky ball never sticks to a star or power-up: it scores (the contact event reaches the script) and
                // drops straight down, and nothing is left holding it in mid-air once the target fades out
                if st.vel.len() >= 2.0 {
                    ev.push(Ev::Collision(src, st.tick.saturating_sub(st.last_hit) < 7));
                    st.last_hit = st.tick;
                }
                st.vel = V3::ZERO;
                break;
            }
            stop(st, ev);
            st.stuck = true;
            break;
        }
        if st.vel.len() < STOP_SPEED * heavy {
            stop(st, ev);
            break;
        }
        let mut vt = st.vel + n * vn;
        let lim = p.friction * vn;
        let l = vt.len();
        if l > 0.0 && lim < l {
            vt = vt * (lim / l);
        }
        let vn2 = (p.elasticity + 1.0) * vn + 0.05;
        st.vel = st.vel + n * vn2 - vt;
        ev.push(Ev::Collision(src, st.tick.saturating_sub(st.last_hit) < 7));
        st.last_hit = st.tick;
        if remaining <= 1e-5 {
            break;
        }
        if contacts == 3 {
            // wedged: the exe gives up on the move
            st.vel = V3::ZERO;
        }
    }
    if !st.through.is_empty() {
        // a target the ball has left behind can be scored again by a later shot
        let touched: Vec<ObjId> = w.contacts(*pos, r).into_iter().filter_map(|(s, _)| s).collect();
        st.through.retain(|t| touched.contains(t));
    }
    // ---- entering or leaving water
    let now = w.in_water(*pos);
    if now != st.under_water {
        st.under_water = now;
        ev.push(Ev::Water(now));
    }
}

/// Does the ball, a sphere of radius `r` that moved from `a` to `b` this tick, run into the outside of a trigger hull (a teleportal's
/// collision mesh)? Like the exe's sweep it only counts a face it moves into: a ball inside the closed hull, or leaving it (a ball a
/// teleportal has just put at its own middle and launched), touches nothing. A ball a script has just placed (`placed`) did not move
/// on its own, so it only has to be on the outside of a face to count as touching it (so that it does not "enter" a moment later).
fn hull_touch(h: &scene::StaticCollider, a: V3, b: V3, r: f32, placed: bool) -> bool {
    if h.tris.is_empty() || segment_dist(a, b, h.center) > h.radius + r {
        return false;
    }
    let seg = b - a;
    let len = seg.len();
    let moving = !placed && len > 1e-4;
    // sample the sweep finely enough that a fast ball (an accelerator's 7 m a tick) cannot step over a face
    let steps = if moving { ((len / (r * 0.5)).ceil() as usize).max(1) } else { 0 };
    for i in 0..=steps {
        let p = if steps == 0 { b } else { a + seg * (i as f32 / steps as f32) };
        for (t, n) in &h.tris {
            let q = closest_on_tri(p, t[0], t[1], t[2]);
            let d = p - q;
            if d.len() >= r || d.dot(*n) <= 0.0 {
                continue; // too far, or behind the face (inside the closed hull)
            }
            if moving && seg.dot(*n) >= 0.0 {
                continue; // moving away from the face
            }
            return true;
        }
    }
    false
}

/// Distance from the point `c` to the segment `a`..`b`.
fn segment_dist(a: V3, b: V3, c: V3) -> f32 {
    let d = b - a;
    let l2 = d.dot(d);
    let t = if l2 > 1e-9 { ((c - a).dot(d) / l2).clamp(0.0, 1.0) } else { 1.0 };
    (c - (a + d * t)).len()
}

/// Star and power-up targets are solid for the ball's sweep (scored on touch, see [`TARGETS_BOUNCE`] for whether they also
/// bounce it); teleportals, magnets and accelerators are triggers the ball passes through.
fn solid_targets(it: &Interp, touch: &[(ObjId, V3, f32)]) -> Vec<(ObjId, V3, f32)> {
    touch
        .iter()
        .filter(|(i, _, _)| {
            it.objects.get(i).map(|o| o.class.eq_ignore_ascii_case("coursetarget")).unwrap_or(false)
                && it.find_object(&it.get_field(*i, "dataBlock")).map(|db| it.get_field(db, "shapeFile").as_string().to_ascii_lowercase()).map(|f| f.contains("startarget") || f.contains("powerup.dts")).unwrap_or(false)
        })
        .map(|(i, c, e)| (*i, *c, e * 0.85))
        .collect()
}

/// Visible items and course targets with their reach: (id, centre, extent).
fn touchables(it: &Interp) -> Vec<(ObjId, V3, f32)> {
    it.objects
        .iter()
        .filter(|(_, o)| !o.datablock && (o.class.eq_ignore_ascii_case("item") || o.class.eq_ignore_ascii_case("coursetarget")))
        .map(|(i, _)| *i)
        .collect::<Vec<_>>()
        .into_iter()
        .filter(|i| !objs(it).0.borrow().hidden.contains(i))
        .filter_map(|i| scene::object_extent(it, i).map(|e| (i, get_xform(it, i).p, e)))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Bot aiming helpers (exe 0x4cbed0 .. 0x4cc9b0, solver 0x4cade0, path check 0x4cb000)

/// Launch direction (unit) and flight time for a shot of `power` m/s that passes through `target`,
/// the exe's closed-form ballistic solution (0x4cade0). `low` picks the flat arc (loft 0).
pub fn aim_solve(from: V3, target: V3, power: f32, accel: f32, low: bool) -> Option<(V3, f32)> {
    let v = if power < 1.0 { 1.0 } else { power };
    let k = accel / (v * v);
    let (dx, dy, dz) = (target.x - from.x, target.y - from.y, target.z - from.z);
    let disc = 1.0 - (2.0 * dz + (dx * dx + dy * dy) * k) * k;
    if disc < 1e-6 {
        return None;
    }
    let s = if disc <= 0.0 { 0.0 } else { disc.sqrt() };
    let z = (if low { 1.0 - s } else { s + 1.0 }) / k;
    if z <= 0.0 {
        return None;
    }
    let len = (dx * dx + dy * dy + z * z).sqrt();
    Some((v3(dx / len, dy / len, z / len), len / v))
}

/// Does the parabola from `from` reach `target` before running into anything else (0x4cb000)?
fn path_clear(w: &World, from: V3, vel: V3, accel: f32, time: f32, target: ObjId, tpos: V3, treach: f32) -> bool {
    let mut t = 0.0f32;
    let speed = vel.len().max(1.0);
    let dt = (0.9 / speed).clamp(0.01, 0.16);
    while t < time + 0.016 {
        t += dt;
        let p = from + vel * t - v3(0.0, 0.0, 0.5 * accel * t * t);
        if (p - tpos).len() < treach + BALL_RADIUS {
            return true;
        }
        if t < 0.1 {
            continue;
        }
        for (src, hit) in w.contacts(p, BALL_RADIUS) {
            if hit.depth > 0.02 && src != Some(target) {
                return false;
            }
        }
    }
    true
}

fn install_aiming(it: &mut Interp) {
    let idx = |a: &[Value], i: usize| a.get(i).map(|v| v.as_int()).unwrap_or(0);
    it.register_method("Ball", "findGoodTargets", |it, this, a| {
        let lo = a.first().map(|v| v.as_num() as f32).unwrap_or(0.0);
        let hi = a.get(1).map(|v| v.as_num() as f32).unwrap_or(0.0);
        let p = get_xform(it, this).p;
        let hidden = objs(it).0.borrow().hidden.clone();
        let list: Vec<Good> = it
            .objects
            .iter()
            .filter(|(i, o)| !o.datablock && o.class.eq_ignore_ascii_case("coursetarget") && **i != this && !hidden.contains(*i))
            .map(|(i, _)| (*i, (get_xform(it, *i).p - p).len()))
            .filter(|(_, d)| *d > lo && *d < hi)
            .map(|(i, _)| Good { id: i, key: 0.0, aim: V3::ZERO, hit: false })
            .collect();
        let n = list.len();
        with(it, this, |b| b.good = list);
        Value::from(n as i64)
    });
    it.register_method("Ball", "getNumGoodTargets", |it, this, _| Value::from(with(it, this, |b| b.good.len()) as i64));
    it.register_method("Ball", "getGoodTarget", move |it, this, a| {
        let i = idx(a, 0);
        let id = with(it, this, |b| usize::try_from(i).ok().and_then(|i| b.good.get(i).map(|g| g.id)));
        id.map(Value::from).unwrap_or(Value::from(0))
    });
    it.register_method("Ball", "releaseGoodTargetsAll", |it, this, _| {
        with(it, this, |b| b.good.clear());
        Value::default()
    });
    it.register_method("Ball", "releaseGoodTargets", move |it, this, a| {
        let n = idx(a, 0);
        with(it, this, |b| {
            let n = if n <= 0 { b.good.len() } else { (n as usize).min(b.good.len()) };
            b.good.drain(..n);
        });
        Value::default()
    });
    it.register_method("Ball", "sortGoodTargets", move |it, this, a| {
        let func = a.get(1).map(|v| v.as_string()).unwrap_or_default();
        if func.is_empty() {
            return Value::default();
        }
        let total = with(it, this, |b| b.good.len());
        let n = match idx(a, 0) {
            0 => total,
            n => (n.max(0) as usize).min(total),
        };
        let ids: Vec<ObjId> = with(it, this, |b| b.good[..n].iter().map(|g| g.id).collect());
        let keys: Vec<f32> = ids.iter().map(|t| it.call(&func, &[Value::from(this), Value::from(*t)]).as_num() as f32).collect();
        with(it, this, |b| {
            for (g, k) in b.good[..n].iter_mut().zip(keys) {
                g.key = k;
            }
            // best score first: the bot script takes the head of the list
            b.good[..n].sort_by(|x, y| y.key.partial_cmp(&x.key).unwrap_or(std::cmp::Ordering::Equal));
        });
        Value::default()
    });
    // getRoughAimTarget(i, power, loft): the closed-form aim only
    it.register_method("Ball", "getRoughAimTarget", move |it, this, a| {
        let i = idx(a, 0);
        let power = a.get(1).map(|v| v.as_num() as f32).unwrap_or(100.0);
        let loft = a.get(2).map(|v| v.as_bool()).unwrap_or(false);
        let zero = Value::from("0 0 0");
        let Some(t) = with(it, this, |b| usize::try_from(i).ok().and_then(|i| b.good.get(i).map(|g| g.id))) else { return zero };
        match aim_for(it, this, t, power, loft) {
            Some((d, _)) => Value::from(format!("{} {} {}", d.x, d.y, d.z)),
            None => zero,
        }
    });
    it.register_method("Ball", "canHitGoodTarget", move |it, this, a| {
        let i = idx(a, 0);
        let power = a.get(1).map(|v| v.as_num() as f32).unwrap_or(100.0);
        let loft = a.get(2).map(|v| v.as_bool()).unwrap_or(false);
        let Some((t, cached)) = with(it, this, |b| usize::try_from(i).ok().and_then(|i| b.good.get(i).map(|g| (g.id, g.hit)))) else { return Value::from(0) };
        if cached {
            return Value::from(1);
        }
        let ok = match aim_for(it, this, t, power, loft) {
            Some((dir, time)) => {
                with(it, this, |b| {
                    if let Some(g) = usize::try_from(i).ok().and_then(|i| b.good.get_mut(i)) {
                        g.aim = dir;
                    }
                });
                let solids = solid_targets(it, &touchables(it));
                let tpos = get_xform(it, t).p;
                let reach = scene::object_extent(it, t).unwrap_or(1.0) * 0.85;
                let from = get_xform(it, this).p;
                let accel = shot_accel(it, this);
                let sc = scene::scene(it);
                let inner = sc.0.borrow();
                let mut w = World::new(it, &inner);
                w.solids = solids;
                path_clear(&w, from, dir * power, accel, time, t, tpos, reach)
            }
            None => false,
        };
        with(it, this, |b| {
            if let Some(g) = usize::try_from(i).ok().and_then(|i| b.good.get_mut(i)) {
                g.hit = ok;
            }
        });
        Value::from(ok)
    });
    it.register_method("Ball", "getAimGoodTarget", move |it, this, a| {
        let i = idx(a, 0);
        let r = with(it, this, |b| usize::try_from(i).ok().and_then(|i| b.good.get(i).map(|g| (g.hit, g.aim))));
        match r {
            Some((true, d)) => Value::from(format!("{} {} {}", d.x, d.y, d.z)),
            Some((false, _)) => Value::from("0 0 0"),
            None => Value::from("0 0 1"),
        }
    });
}

/// Downward acceleration of a ball in flight: mass (doubled when heavy) * gravityMod * 9.81.
fn shot_accel(it: &Interp, ball: ObjId) -> f32 {
    let heavy = if with(it, ball, |b| b.heavy) { 2.0 } else { 1.0 };
    it.find_object(&it.get_field(ball, "dataBlock")).map(|db| Params::read(it, db)).map(|p| p.mass * heavy * p.gravity_mod * GRAVITY).unwrap_or(GRAVITY)
}

fn aim_for(it: &Interp, ball: ObjId, target: ObjId, power: f32, loft: bool) -> Option<(V3, f32)> {
    aim_solve(get_xform(it, ball).p, get_xform(it, target).p, power, shot_accel(it, ball), !loft)
}

struct Pending {
    target: ObjId,
    func: &'static str,
    args: Vec<Value>,
}

/// Advance every ball by one fixed tick.
/// Turn rate of a ball for its velocity: it rolls along its direction of travel (the horizontal
/// part), one turn per circumference, at most `MAX_ROLL` rad/s so a fast shot doesn't strobe.
const MAX_ROLL: f32 = 9.0;

fn roll_rate(vel: V3, stopped: bool) -> V3 {
    let h = v3(vel.x, vel.y, 0.0);
    let speed = h.len();
    if stopped || speed < 0.3 {
        return V3::ZERO;
    }
    // up x velocity: the top of the ball moves forward
    let axis = v3(-h.y, h.x, 0.0) * (1.0 / speed);
    axis * (speed / BALL_RADIUS).min(MAX_ROLL)
}

/// Advance the ball's visible orientation by one tick. This is cosmetic: the exe keeps only the
/// ball's heading, so the physics never looks at it.
pub(crate) fn roll(it: &Interp, id: ObjId, b: &BallState) {
    let omega = if std::env::var("ORBZ_NO_ROLL").is_ok() { V3::ZERO } else { roll_rate(b.vel, b.stopped) };
    let o = objs(it);
    let mut o = o.0.borrow_mut();
    let sp = o.spin.entry(id).or_insert(Spin { prev: IDENT3, cur: IDENT3, omega: V3::ZERO });
    sp.prev = sp.cur;
    sp.cur = mat_mul(&rodrigues(omega * SPIN_DT), &sp.cur);
    sp.omega = omega;
    if std::env::var("ORBZ_DEBUG_ROLL").is_ok() {
        eprintln!("roll ball {} omega {:?} vel {:?}", id, omega, b.vel);
    }
}

/// A frozen ball (in a teleportal, on a pad) holds its orientation.
fn stop_spin(it: &Interp, id: ObjId) {
    let o = objs(it);
    let mut o = o.0.borrow_mut();
    if let Some(sp) = o.spin.get_mut(&id) {
        sp.prev = sp.cur;
        sp.omega = V3::ZERO;
    }
}

/// Runs `ticks` physics ticks of a ball that is not one of the interpreter's own (a client's copy of its ball, to predict it), on
/// the scene and targets as they are now; `each` sees the state and position after every tick. No script is called: only the
/// motion. False when the ball has no datablock.
pub fn simulate(it: &Interp, ball: ObjId, st: &mut BallState, pos: &mut V3, ticks: usize, mut each: impl FnMut(&BallState, V3)) -> bool {
    let Some(db) = it.find_object(&it.get_field(ball, "dataBlock")) else { return false };
    let par = Params::read(it, db);
    let touch = touchables(it);
    let scn = scene::scene(it);
    let sc = scn.0.borrow();
    let solids: Vec<_> = solid_targets(it, &touch).into_iter().filter(|(i, _, _)| sc.statics.get(i).map(|c| c.tris.is_empty()).unwrap_or(true)).collect();
    let mut w = World::new(it, &sc);
    w.solids = solids;
    let mut ev = Vec::new();
    for _ in 0..ticks {
        ev.clear();
        advance(&w, &par, st, pos, &mut ev);
        st.terrain_contact = ev.iter().any(|e| matches!(e, Ev::Collision(None, _)));
        st.water_event = ev.iter().find_map(|e| if let Ev::Water(w) = e { Some(*w) } else { None });
        each(st, *pos);
    }
    true
}

pub fn step(it: &mut Interp) {
    let ids: Vec<ObjId> = it.objects.keys().copied().filter(|i| is_ball(it, *i)).collect();
    if ids.is_empty() {
        return;
    }
    let area = mission_area(it);
    // items and course targets the ball can touch: (id, centre, reach)
    let touch = touchables(it);
    // targets with a collision hull in the scene bounce the ball off that; the others use a sphere
    let all_solid = solid_targets(it, &touch);
    let solids: Vec<_> = {
        let scn = scene::scene(it);
        let sc = scn.0.borrow();
        all_solid.iter().copied().filter(|(i, _, _)| sc.statics.get(i).map(|c| c.tris.is_empty()).unwrap_or(true)).collect()
    };
    let mut calls: Vec<Pending> = Vec::new();
    for id in ids {
        let Some(db) = it.find_object(&it.get_field(id, "dataBlock")) else { continue };
        let par = Params::read(it, db);
        let mut b = with(it, id, |b| b.clone());
        if b.frozen {
            stop_spin(it, id);
            with(it, id, |s| {
                s.terrain_contact = false;
                s.water_event = None;
            });
            continue;
        }
        let mut pos = get_xform(it, id).p;
        let start_pos = pos;
        let mut ev = Vec::new();
        {
            let scn = scene::scene(it);
            let sc = scn.0.borrow();
            let mut w = World::new(it, &sc);
            w.solids = solids.clone();
            advance(&w, &par, &mut b, &mut pos, &mut ev);
        }
        b.terrain_contact = ev.iter().any(|e| matches!(e, Ev::Collision(None, _)));
        b.water_event = ev.iter().find_map(|e| if let Ev::Water(w) = e { Some(*w) } else { None });
        for e in ev {
            match e {
                Ev::Stopped => calls.push(Pending { target: id, func: "onStopped", args: vec![Value::from(id)] }),
                Ev::FreeFall => calls.push(Pending { target: id, func: "onFreeFall", args: vec![] }),
                Ev::Water(inw) => calls.push(Pending { target: id, func: "onWaterCollision", args: vec![Value::from(id), Value::from(inw)] }),
                Ev::Collision(None, rolling) => calls.push(Pending { target: id, func: "onTerrainCollision", args: vec![Value::from(id), Value::from(0), Value::from(rolling), Value::from(6)] }),
                Ev::Collision(Some(iid), rolling) => calls.push(Pending { target: id, func: "onCollision", args: vec![Value::from(id), Value::from(iid), Value::from(rolling)] }),
            }
        }
        // mission area
        if let Some((ax, ay, aw, ah)) = area {
            let outside = pos.x < ax || pos.y < ay || pos.x > ax + aw || pos.y > ay + ah;
            if outside != b.outside {
                b.outside = outside;
                calls.push(Pending { target: id, func: if outside { "onLeaveMissionArea" } else { "onEnterMissionArea" }, args: vec![Value::from(id)] });
            }
        }
        // overlap with items and targets: report each touch once. A ball a script has just placed
        // (teleportal, accelerator, aim reset) starts inside things without having hit them, as in
        // the exe, whose sweep only reports contacts made while moving.
        let moved_by_script = b.last_pos.map(|lp| (lp - start_pos).len() > 1e-3).unwrap_or(false);
        if std::env::var("ORBZ_TOUCH").is_ok() {
            eprintln!("touch: {} touchables, ball at {:?}", touch.len(), pos);
            if touch.is_empty() {
                let cls: Vec<_> = it.objects.iter().filter(|(_, o)| o.class.eq_ignore_ascii_case("coursetarget") || o.class.eq_ignore_ascii_case("item")).map(|(i, o)| (*i, o.datablock, objs(it).0.borrow().hidden.contains(i), scene::object_extent(it, *i))).collect();
                eprintln!("touch: candidates {:?}", cls);
            }
            for (tid, c, reach) in &touch {
                let d = (*c - pos).len();
                if d < 12.0 {
                    eprintln!("touch: ball {:?} -> {} at {:?} dist {:.2} reach {:.2} (hit when < {:.2})", pos, tid, c, d, reach, BALL_RADIUS + reach * 0.85);
                }
            }
        }
        let mut now_touching = Vec::new();
        {
        let scn = scene::scene(it);
        let sc = scn.0.borrow(); // released before anything below can need the scene again
        for (tid, c, reach) in &touch {
            if all_solid.iter().any(|s| s.0 == *tid) {
                continue; // reported by the bounce itself
            }
            // a teleportal is touched where its collision mesh is, exactly as in the exe; the other triggers (accelerators, magnets) are
            // a sphere around their middle. Swept: at 225 m/s (an accelerator's shot) the ball moves 7 m a tick and can jump clean over a trigger
            let hit = match sc.statics.get(tid).filter(|h| sc.triggers.contains(tid) && !h.tris.is_empty()) {
                Some(h) => hull_touch(h, start_pos, pos, BALL_RADIUS, moved_by_script),
                None => {
                    let d = if moved_by_script { (*c - pos).len() } else { segment_dist(start_pos, pos, *c) };
                    d < BALL_RADIUS + reach * 0.85
                }
            };
            if hit {
                now_touching.push(*tid);
                if !b.touching.contains(tid) && !moved_by_script {
                    calls.push(Pending { target: id, func: "onCollision", args: vec![Value::from(id), Value::from(*tid), Value::from(0)] });
                }
            }
        }
        }
        b.touching = now_touching;
        b.last_pos = Some(pos);
        b.flight_ticks = if !b.stopped && b.vel.len() > FLIGHT_SPEED { b.flight_ticks.saturating_add(1) } else { 0 };
        if b.flight_ticks == FOLLOW_AFTER_TICKS {
            calls.push(Pending { target: id, func: "__followWatchdog", args: vec![] });
        }
        // keep the transform in sync
        let mut x = get_xform(it, id);
        x.p = pos;
        set_xform(it, id, x);
        objs(it).0.borrow_mut().prev_pos.insert(id, start_pos);
        roll(it, id, &b);
        with(it, id, |s| *s = b);
    }
    for c in calls {
        if c.func == "__followWatchdog" {
            follow_watchdog(it, c.target);
            continue;
        }
        it.schedule(0, Some(c.target), c.func, c.args);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ball_rolls_forward_and_a_resting_ball_does_not_turn() {
        // moving along +y: the top moves toward +y, i.e. turning about -x
        let w = roll_rate(v3(0.0, 5.0, 3.0), false);
        assert!(w.x < 0.0 && w.y.abs() < 1e-6 && w.z.abs() < 1e-6);
        assert!((w.len() - 5.0 / BALL_RADIUS).abs() < 1e-4);
        assert_eq!(roll_rate(v3(0.0, 100.0, 0.0), false).len(), MAX_ROLL);
        assert_eq!(roll_rate(v3(0.0, 5.0, 0.0), true).len(), 0.0);
        assert_eq!(roll_rate(v3(0.0, 0.0, -20.0), false).len(), 0.0);
    }

    fn world<'a>(sc: &'a scene::SceneInner, water: Vec<(V3, V3)>) -> World<'a> {
        World { water, magnets: vec![], solids: vec![], hidden: Default::default(), stars: Default::default(), scenery_only: false, sc }
    }
    const P: Params = Params { friction: 1.0, elasticity: 0.3, gravity_mod: 1.0, mass: 3.0 };

    #[test]
    fn gravity_is_mass_times_g_per_tick() {
        let sc = scene::SceneInner::default();
        let w = world(&sc, vec![]);
        let mut st = BallState { stopped: false, ..Default::default() };
        let (mut pos, mut ev) = (v3(0.0, 0.0, 100.0), vec![]);
        advance(&w, &P, &mut st, &mut pos, &mut ev);
        assert!((st.vel.z + 9.81 * 3.0 * 0.032).abs() < 1e-5, "{}", st.vel.z);
        st.heavy = true;
        st.vel = V3::ZERO;
        advance(&w, &P, &mut st, &mut pos, &mut ev);
        assert!((st.vel.z + 9.81 * 6.0 * 0.032).abs() < 1e-5);
    }

    #[test]
    fn a_ball_that_touches_a_solid_target_scores_it_and_bounces_only_if_targets_bounce() {
        let sc = scene::SceneInner::default();
        let mut w = world(&sc, vec![]);
        w.solids = vec![(ObjId::from(7u32), v3(0.0, 0.0, 0.0), 1.0)];
        let mut st = BallState { stopped: false, vel: v3(0.0, 0.0, -30.0), ..Default::default() };
        let (mut pos, mut ev) = (v3(0.0, 0.0, 4.0), vec![]);
        for _ in 0..10 {
            advance(&w, &P, &mut st, &mut pos, &mut ev);
        }
        assert!(ev.iter().any(|e| matches!(e, Ev::Collision(Some(_), _))), "{ev:?}");
        if TARGETS_BOUNCE {
            assert!(st.vel.z > 0.0, "ball must be moving away");
        } else {
            assert!(st.vel.z < -30.0, "the ball flies on through the target: {:?}", st.vel);
        }
    }

    #[test]
    fn a_sticky_ball_scores_and_drops_off_a_star_but_sticks_to_the_ground() {
        let sc = scene::SceneInner::default();
        let mut w = world(&sc, vec![]);
        w.solids = vec![(ObjId::from(7u32), v3(0.0, 0.0, 0.0), 1.0)];
        let mut st = BallState { stopped: false, sticky: true, vel: v3(0.0, 0.0, -30.0), ..Default::default() };
        let (mut pos, mut ev) = (v3(0.0, 0.0, 4.0), vec![]);
        for _ in 0..8 {
            advance(&w, &P, &mut st, &mut pos, &mut ev);
        }
        assert!(ev.iter().any(|e| matches!(e, Ev::Collision(Some(7), _))), "the star must see the hit: {ev:?}");
        assert!(!st.stuck && !st.stopped, "a star never holds a sticky ball");
        assert!(st.vel.z <= 0.0, "the ball drops, it does not bounce back");
    }

    #[test]
    fn a_ball_fired_by_an_accelerator_scores_each_star_once_and_flies_on_through_them() {
        let sc = scene::SceneInner::default();
        let mut w = world(&sc, vec![]);
        w.solids = vec![(ObjId::from(7u32), v3(0.0, 0.0, 0.0), 1.0), (ObjId::from(8u32), v3(0.0, 0.0, -6.0), 1.0)];
        w.stars = [ObjId::from(7u32), ObjId::from(8u32)].into_iter().collect();
        let mut st = BallState { stopped: false, pierce: true, vel: v3(0.0, 0.0, -30.0), ..Default::default() };
        let (mut pos, mut ev) = (v3(0.0, 0.0, 4.0), vec![]);
        for _ in 0..12 {
            advance(&w, &P, &mut st, &mut pos, &mut ev);
        }
        let hits: Vec<_> = ev.iter().filter_map(|e| if let Ev::Collision(Some(i), _) = e { Some(*i) } else { None }).collect();
        assert_eq!(hits, vec![7, 8], "each star scores once, in order: {ev:?}");
        assert!(st.vel.z < -30.0, "the ball keeps its speed: {:?}", st.vel);
        assert!(pos.z < -8.0, "and ends up past both stars: {pos:?}");
        assert!(st.through.is_empty(), "nothing is remembered once the ball has left them");
    }

    /// A closed cube of half-size `h` around the origin, faces pointing outwards.
    fn cube_hull(h: f32) -> scene::StaticCollider {
        let mut tris = Vec::new();
        for (axis, sign) in [(0, 1.0f32), (0, -1.0), (1, 1.0), (1, -1.0), (2, 1.0), (2, -1.0)] {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let corner = |a: f32, b: f32| {
                let mut c = [0.0f32; 3];
                c[axis] = sign * h;
                c[u] = a * h;
                c[v] = b * h;
                v3(c[0], c[1], c[2])
            };
            let mut n = [0.0f32; 3];
            n[axis] = sign;
            let n = v3(n[0], n[1], n[2]);
            tris.push(([corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0)], n));
            tris.push(([corner(-1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)], n));
        }
        scene::StaticCollider { tris, center: V3::ZERO, radius: h * 1.8, target: true }
    }

    #[test]
    fn a_teleportal_is_touched_where_its_hull_is_and_only_from_outside() {
        let hull = cube_hull(100.0);
        // falling in from above: not touching 20 m above the top face, touching when the ball reaches it
        assert!(!hull_touch(&hull, v3(0.0, 0.0, 130.0), v3(0.0, 0.0, 121.0), BALL_RADIUS, false));
        assert!(hull_touch(&hull, v3(0.0, 0.0, 103.0), v3(0.0, 0.0, 100.5), BALL_RADIUS, false));
        // a fast ball that steps over the face in one tick is still caught
        assert!(hull_touch(&hull, v3(0.0, 0.0, 104.0), v3(0.0, 0.0, 96.5), BALL_RADIUS, false));
        // inside the closed hull nothing is touched, however near the middle or the wall
        assert!(!hull_touch(&hull, v3(0.0, 0.0, 0.0), v3(0.0, 0.0, 1.0), BALL_RADIUS, false));
        assert!(!hull_touch(&hull, v3(0.0, 0.0, 98.0), v3(0.0, 0.0, 99.5), BALL_RADIUS, false));
        // leaving it (what a ball launched from a teleportal's middle does) is not a touch either
        assert!(!hull_touch(&hull, v3(0.0, 0.0, 99.0), v3(0.0, 0.0, 101.0), BALL_RADIUS, false));
        // rolling past outside, moving away from the face
        assert!(!hull_touch(&hull, v3(0.0, 0.0, 100.8), v3(0.0, 0.0, 103.0), BALL_RADIUS, false));
        // a ball a script has just put on the outside counts as touching (so it does not fire a moment later), one inside does not
        assert!(hull_touch(&hull, v3(0.0, 0.0, 100.5), v3(0.0, 0.0, 100.5), BALL_RADIUS, true));
        assert!(!hull_touch(&hull, v3(0.0, 0.0, 0.0), v3(0.0, 0.0, 0.0), BALL_RADIUS, true));
    }

    #[test]
    fn a_ball_fired_by_an_accelerator_flies_through_stars_but_bounces_off_a_power_up() {
        let sc = scene::SceneInner::default();
        let mut w = world(&sc, vec![]);
        // a star at z = 0, a power-up (not in `stars`) at z = -6
        w.solids = vec![(ObjId::from(7u32), v3(0.0, 0.0, 0.0), 1.0), (ObjId::from(9u32), v3(0.0, 0.0, -6.0), 1.0)];
        w.stars = [ObjId::from(7u32)].into_iter().collect();
        let mut st = BallState { stopped: false, pierce: true, vel: v3(0.0, 0.0, -30.0), ..Default::default() };
        let (mut pos, mut ev) = (v3(0.0, 0.0, 4.0), vec![]);
        for _ in 0..12 {
            advance(&w, &P, &mut st, &mut pos, &mut ev);
        }
        let hits: Vec<_> = ev.iter().filter_map(|e| if let Ev::Collision(Some(i), _) = e { Some(*i) } else { None }).collect();
        assert_eq!(hits.first().copied(), Some(ObjId::from(7u32)), "the star scores first: {ev:?}");
        assert!(hits.contains(&ObjId::from(9u32)), "the power-up is touched and scores: {ev:?}");
        assert!(st.vel.z > 0.0, "but it stops the ball like any solid: {:?}", st.vel);
        assert!(pos.z > -6.0, "the ball did not end up past the power-up: {pos:?}");
    }

    #[test]
    fn a_fast_ball_cannot_jump_over_a_trigger_between_two_ticks() {
        // 225 m/s is 7.2 m a tick; a reach of 3 m is passed within one tick
        let (a, b, c) = (v3(0.0, 0.0, 0.0), v3(0.0, 7.2, 0.0), v3(0.5, 3.6, 0.0));
        assert!(segment_dist(a, b, c) < 0.6);
        assert!((v3(0.5, 3.6, 0.0) - b).len() > 3.0, "the end point alone is too far away to see it");
        assert!((segment_dist(a, a, c) - (c - a).len()).abs() < 1e-5);
    }

    #[test]
    fn aim_solution_lands_on_the_target() {
        let (from, target) = (v3(0.0, 0.0, 10.0), v3(120.0, 50.0, 25.0));
        let accel = 9.81 * 3.0;
        for low in [true, false] {
            let (dir, t) = aim_solve(from, target, 100.0, accel, low).expect("reachable");
            let p = from + dir * 100.0 * t - v3(0.0, 0.0, 0.5 * accel * t * t);
            assert!((p - target).len() < 0.01, "low={low} {:?}", p);
        }
        assert!(aim_solve(from, v3(5000.0, 0.0, 10.0), 20.0, accel, true).is_none());
    }

    #[test]
    fn stopped_ball_without_ground_falls_again() {
        let sc = scene::SceneInner::default();
        let w = world(&sc, vec![]);
        let mut st = BallState::default();
        let (mut pos, mut ev) = (v3(0.0, 0.0, 10.0), vec![]);
        advance(&w, &P, &mut st, &mut pos, &mut ev);
        assert!(!st.stopped);
        assert_eq!(ev, vec![Ev::FreeFall]);
    }

    #[test]
    fn water_pushes_up_and_drags() {
        let sc = scene::SceneInner::default();
        let w = world(&sc, vec![(v3(-10.0, -10.0, -10.0), v3(10.0, 10.0, 0.0))]);
        let mut st = BallState { stopped: false, vel: v3(10.0, 0.0, 0.0), ..Default::default() };
        let (mut pos, mut ev) = (v3(0.0, 0.0, -5.0), vec![]);
        advance(&w, &P, &mut st, &mut pos, &mut ev);
        assert!(st.vel.x < 10.0 * (1.0 - 0.75 * 0.032) + 1e-3 && st.vel.x > 9.5);
        assert!(st.under_water && ev.contains(&Ev::Water(true)));
    }

    #[test]
    fn magnets_pull_and_push_along_the_line_to_them() {
        let sc = scene::SceneInner::default();
        for (force, sign) in [(40.0f32, 1.0f32), (-40.0, -1.0)] {
            let mut w = world(&sc, vec![]);
            w.magnets = vec![(v3(50.0, 0.0, 100.0), force)];
            let mut st = BallState { stopped: false, ..Default::default() };
            let (mut pos, mut ev) = (v3(0.0, 0.0, 100.0), vec![]);
            advance(&w, &P, &mut st, &mut pos, &mut ev);
            // (200 - 50) * 0.005 * 40 = 30 N on a 3 kg ball for one 32 ms tick
            assert!((st.vel.x - sign * 30.0 * 0.032 / 3.0).abs() < 1e-4, "{}", st.vel.x);
            assert!(st.vel.y.abs() < 1e-6);
            // a de-magnetized ball ignores them
            let mut st = BallState { stopped: false, magnetic: false, ..Default::default() };
            let mut pos = v3(0.0, 0.0, 100.0);
            advance(&w, &P, &mut st, &mut pos, &mut ev);
            assert!(st.vel.x.abs() < 1e-6);
        }
    }

    #[test]
    fn ball_bounces_off_the_walls_and_roof_of_a_static_shape() {
        use scene::StaticCollider;
        // a 10 m cube centred on the origin: two triangles per face, normals pointing out
        let mut tris = Vec::new();
        let c = |x: f32, y: f32, z: f32| v3(x * 5.0, y * 5.0, z * 5.0);
        for (n, u, v) in [(v3(1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0)), (v3(0.0, 0.0, 1.0), v3(1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0))] {
            let o = c(n.x, n.y, n.z);
            let (a, b, d, e) = (o + (u * -5.0) + (v * -5.0), o + (u * 5.0) + (v * -5.0), o + (u * 5.0) + (v * 5.0), o + (u * -5.0) + (v * 5.0));
            tris.push(([a, b, d], n));
            tris.push(([a, d, e], n));
        }
        let mut sc = scene::SceneInner::default();
        sc.statics.insert(ObjId::from(9u32), StaticCollider { tris, center: V3::ZERO, radius: 9.0, target: false });
        let w = world(&sc, vec![]);
        // rolling into the +x wall from outside
        let mut st = BallState { stopped: false, vel: v3(-25.0, 0.0, 0.0), ..Default::default() };
        let (mut pos, mut ev) = (v3(12.0, 0.0, 0.0), vec![]);
        for _ in 0..30 {
            advance(&w, &P, &mut st, &mut pos, &mut ev);
        }
        assert!(pos.x > 5.0, "the ball got inside the shape: {:?}", pos);
        assert!(ev.iter().any(|e| matches!(e, Ev::Collision(Some(_), _))), "{ev:?}");
        // falling onto the roof
        let mut st = BallState { stopped: false, vel: v3(0.0, 0.0, -30.0), ..Default::default() };
        let (mut pos, mut ev) = (v3(0.0, 0.0, 14.0), vec![]);
        for _ in 0..30 {
            advance(&w, &P, &mut st, &mut pos, &mut ev);
        }
        assert!(pos.z > 5.0, "fell through the roof: {:?}", pos);
    }

    #[test]
    fn the_camera_world_ignores_course_targets_but_not_buildings() {
        use scene::StaticCollider;
        let face = |z: f32| (([v3(-5.0, -5.0, z), v3(5.0, -5.0, z), v3(0.0, 5.0, z)]), v3(0.0, 0.0, 1.0));
        let mut sc = scene::SceneInner::default();
        sc.statics.insert(ObjId::from(1u32), StaticCollider { tris: vec![face(0.0)], center: V3::ZERO, radius: 8.0, target: true });
        sc.statics.insert(ObjId::from(2u32), StaticCollider { tris: vec![face(0.0)], center: V3::ZERO, radius: 8.0, target: false });
        let p = v3(0.0, 0.0, 0.3);
        let w = world(&sc, vec![]);
        assert_eq!(w.contacts(p, 0.45).len(), 2);
        let w = world(&sc, vec![]).scenery_only();
        assert_eq!(w.contacts(p, 0.45).len(), 1);
    }

    #[test]
    fn the_aiming_camera_rises_above_a_stopped_ball_even_with_a_star_overhead() {
        use scene::StaticCollider;
        // a star-sized hull 3 m above the ball and a roof 20 m up
        let star = vec![([v3(-1.0, -1.0, 3.0), v3(1.0, -1.0, 3.0), v3(0.0, 1.0, 3.0)], v3(0.0, 0.0, -1.0))];
        let mut sc = scene::SceneInner::default();
        sc.statics.insert(ObjId::from(1u32), StaticCollider { tris: star, center: v3(0.0, 0.0, 3.0), radius: 2.0, target: true });
        let p = v3(0.0, 0.0, 0.0);
        let w = world(&sc, vec![]).scenery_only();
        assert_eq!(aim_from(&w, p), v3(0.0, 0.0, 5.0));
        // a building (not a target) overhead does block it: the camera sits at the ball
        let mut sc = scene::SceneInner::default();
        let roof = vec![([v3(-1.0, -1.0, 3.0), v3(1.0, -1.0, 3.0), v3(0.0, 1.0, 3.0)], v3(0.0, 0.0, -1.0))];
        sc.statics.insert(ObjId::from(2u32), StaticCollider { tris: roof, center: v3(0.0, 0.0, 3.0), radius: 2.0, target: false });
        let w = world(&sc, vec![]).scenery_only();
        assert_eq!(aim_from(&w, p), p);
    }
}
