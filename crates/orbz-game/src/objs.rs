//! Scene object transforms and the camera objects.

use orbz_world::math::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use torquescript::{Interp, ObjId, Value};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CamMode {
    Fly,
    /// orbit around the target object (min / max distance)
    Orbit,
    LookAt,
}

#[derive(Clone, Debug)]
pub struct Cam {
    pub mode: CamMode,
    pub pos: V3,
    pub yaw: f32,
    pub pitch: f32,
    pub target: Option<ObjId>,
    pub look_at: Option<ObjId>,
    pub orbit_offset: Xform,
    pub min_dist: f32,
    pub max_dist: f32,
    pub dist: f32,
    /// position set by setPosition/setTransform that setFlyMode must keep (Torque keeps the transform when the mode changes)
    pub fly_pos: Option<V3>,
}

impl Default for Cam {
    fn default() -> Cam {
        Cam { mode: CamMode::Fly, pos: V3::ZERO, yaw: 0.0, pitch: 0.0, target: None, look_at: None, orbit_offset: Xform::IDENTITY, min_dist: 1.0, max_dist: 12.0, dist: 8.0, fly_pos: None }
    }
}

#[derive(Default)]
pub struct ObjsInner {
    pub xf: HashMap<ObjId, Xform>,
    pub cams: HashMap<ObjId, Cam>,
    pub hidden: std::collections::HashSet<ObjId>,
    /// where a dynamic object (the ball) was one physics tick ago: it is drawn between there and its
    /// current position, as the exe's `interpolateTick` does
    pub prev_pos: HashMap<ObjId, V3>,
    /// where it was two ticks ago (a client keeps this one more sample so it can draw the motion a little late, see `buffered`)
    pub prev2_pos: HashMap<ObjId, V3>,
    /// fraction of a tick that has elapsed since the last physics tick. On a client that draws `buffered` it runs 0..2 instead:
    /// 0..1 is the tick before the last one (prev2 -> prev), 1..2 the last one (prev -> now)
    pub tick_frac: f32,
    /// a client draws the world slightly in the past, between samples it already has, instead of at the newest one: never
    /// extrapolated, so it neither overshoots nor jumps when a datagram is late, and a ball comes to rest smoothly
    pub buffered: bool,
    /// fraction of a tick since the last tick of the client's own prediction (`net::predict`), 0..1
    pub own_frac: f32,
    /// the client's own ball while it is predicted: drawn from the client's own physics, and with the correction that is still
    /// to be absorbed
    pub pred: HashMap<ObjId, PredView>,
    pub fades: HashMap<ObjId, Fade>,
    /// another player's ball that the game has just put at the aiming camera (up to `LAUNCH_LIFT` m above where it lay) to
    /// launch it from there: (how far it was moved, when it showed up). It is drawn rising from where it lay into the flight
    /// instead of snapping, see `launch_offset`.
    pub launch: HashMap<ObjId, (V3, u64)>,
    /// when (client time) a ghost's position last arrived in a per-tick datagram: the host's every-half-second full snapshot is
    /// only there to repair what lost datagrams left behind, and must not undo (or jump) one that is being followed
    pub dg_at: HashMap<ObjId, u64>,
    /// per ghost ball: what the host's physics did on each of its recent ticks (see `BallEvents`)
    pub ball_ev: HashMap<ObjId, BallEvents>,
    /// how far a rolling ball has turned (cosmetic: the exe keeps only the ball's heading)
    pub spin: HashMap<ObjId, Spin>,
    /// when an object was first drawn: its ambient animation starts then
    pub born: HashMap<ObjId, u64>,
    /// `setSkinName`: textures named `base.*` are shown as `<skin>.*`
    pub skins: HashMap<ObjId, String>,
}

/// What the host's physics said happened to a ball on each tick (bit 0: touched ground or a building, 1: crossed the water
/// surface, 2: going in), kept until the drawing has caught up with that tick so its dust and splash come when the ball is
/// seen to land, not when the datagram happened to arrive.
#[derive(Default, Clone, Debug)]
pub struct BallEvents {
    /// number of the newest sample
    pub latest: u32,
    /// the highest sample whose events have been used
    pub used: u32,
    /// (sample, events) of the recent samples that had any
    pub q: std::collections::VecDeque<(u32, u8)>,
}

impl BallEvents {
    pub fn push(&mut self, ev: u8) {
        self.latest = self.latest.wrapping_add(1);
        if ev != 0 {
            self.q.push_back((self.latest, ev));
            while self.q.len() > 16 {
                self.q.pop_front();
            }
        }
    }

    /// The events of the samples the drawing has passed since the last call, `shown` being the one it is at.
    pub fn take_up_to(&mut self, shown: u32) -> u8 {
        let mut bits = 0;
        while let Some(&(n, ev)) = self.q.front() {
            if n.wrapping_sub(self.used) as i32 <= 0 {
                self.q.pop_front();
                continue;
            }
            if n.wrapping_sub(shown) as i32 > 0 {
                break;
            }
            bits |= ev;
            self.q.pop_front();
        }
        if shown.wrapping_sub(self.used) as i32 > 0 {
            self.used = shown;
        }
        bits
    }
}

/// How a predicted ball is drawn.
#[derive(Clone, Copy, Debug)]
pub struct PredView {
    /// the ball is moving by the client's own physics (its `xf`/`prev_pos` are the client's); otherwise it follows the host's
    /// samples and only the correction is added
    pub sim: bool,
    /// added to the drawn position; shrinks to nothing, so a correction from the host never shows as a jump
    pub err: V3,
}

/// seconds per physics tick
pub const SPIN_DT: f32 = 0.032;

/// How far behind the newest sample a client draws, in ticks. One tick is what the interpolation itself needs; the other half
/// is the room a late datagram has before the picture would have to wait for it.
pub const VIEW_DELAY_TICKS: f32 = 1.5;

/// The most the game lifts a ball to the aiming camera before a shot (`ball::aim_from`).
pub const LAUNCH_LIFT: f32 = 5.0;
/// How long the lift takes to show, from the moment the flight itself would start to show.
pub const LAUNCH_BLEND_MS: u64 = 160;

/// Is this move a ball put up at its aiming camera: straight up, by something between a hand and `LAUNCH_LIFT`? (A teleportal
/// or a return to the start is a different distance and direction and stays the jump it is.)
pub fn is_launch_lift(from: V3, to: V3) -> bool {
    let d = to - from;
    d.z > 0.2 && d.z <= LAUNCH_LIFT + 0.05 && d.x.abs() < 0.02 && d.y.abs() < 0.02
}

/// What still has to be subtracted from a ball's drawn position because of its launch lift at client time `now`.
pub fn launch_offset(inner: &ObjsInner, id: ObjId, now: u64) -> V3 {
    let Some(&(off, t0)) = inner.launch.get(&id) else { return V3::ZERO };
    // the flight is drawn VIEW_DELAY_TICKS late: the rise starts then
    let start = t0 + (VIEW_DELAY_TICKS * SPIN_DT * 1000.0) as u64;
    let t = (now.saturating_sub(start) as f32 / LAUNCH_BLEND_MS as f32).clamp(0.0, 1.0);
    off * (1.0 - t * t * (3.0 - 2.0 * t))
}

pub type Mat3 = [[f32; 3]; 3];

/// Orientation of a rolling ball at the start of the last physics tick, and its turn rate
/// (axis * radians per second).
#[derive(Clone, Copy, Debug)]
pub struct Spin {
    pub prev: Mat3,
    pub cur: Mat3,
    pub omega: V3,
}

pub const IDENT3: Mat3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// Rotation by `w.len()` radians about the axis `w` (a plain, column-vector rotation matrix).
pub fn rodrigues(w: V3) -> Mat3 {
    let a = w.len();
    if a < 1e-6 {
        return IDENT3;
    }
    let k = w * (1.0 / a);
    let (s, c) = a.sin_cos();
    let t = 1.0 - c;
    [
        [t * k.x * k.x + c, t * k.x * k.y - s * k.z, t * k.x * k.z + s * k.y],
        [t * k.x * k.y + s * k.z, t * k.y * k.y + c, t * k.y * k.z - s * k.x],
        [t * k.x * k.z - s * k.y, t * k.y * k.z + s * k.x, t * k.z * k.z + c],
    ]
}

pub fn mat_mul(a: &Mat3, b: &Mat3) -> Mat3 {
    let mut m = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    m
}

/// `startFade(time, delay, out)`: visibility ramps down (out) or up over `time` ms after `delay` ms.
#[derive(Clone, Copy, Debug)]
pub struct Fade {
    pub start: u64,
    pub delay: u64,
    pub time: u64,
    pub out: bool,
}

impl Fade {
    /// Visibility (0 invisible .. 1 opaque) at `now`.
    pub fn value(&self, now: u64) -> f32 {
        let (from, to) = if self.out { (1.0, 0.0) } else { (0.0, 1.0) };
        let t0 = self.start + self.delay;
        if now < t0 {
            return from;
        }
        if self.time == 0 || now >= t0 + self.time {
            return to;
        }
        let f = (now - t0) as f32 / self.time as f32;
        from + (to - from) * f
    }
}

pub struct Objs(pub RefCell<ObjsInner>);

pub fn objs(it: &Interp) -> Rc<Objs> {
    it.ext_get::<Objs>().expect("orbz-game not installed")
}

/// World transform of any scene object: dynamic state first, then the mission file fields.
pub fn get_xform(it: &Interp, id: ObjId) -> Xform {
    if let Some(x) = objs(it).0.borrow().xf.get(&id) {
        return *x;
    }
    parse_xform(&it.get_field(id, "position").as_string(), &it.get_field(id, "rotation").as_string())
}

pub fn set_xform(it: &Interp, id: ObjId, x: Xform) {
    let o = objs(it);
    let mut o = o.0.borrow_mut();
    o.xf.insert(id, x);
    // placed, not moved: nothing to interpolate from
    o.prev_pos.remove(&id);
    o.prev2_pos.remove(&id);
}

/// Transform for drawing: a ball is shown between its last two physics ticks.
pub fn render_xform(it: &Interp, id: ObjId) -> Xform {
    let mut x = get_xform(it, id);
    let o = objs(it);
    let o = o.0.borrow();
    let pv = o.pred.get(&id).copied();
    if let Some(prev) = o.prev_pos.get(&id).filter(|_| pv.map_or(true, |p| !p.sim)) {
        if o.buffered {
            let p0 = o.prev2_pos.get(&id).copied().unwrap_or(*prev);
            let s = o.tick_frac.clamp(0.0, 2.0);
            x.p = if s <= 1.0 { p0 + (*prev - p0) * s } else { *prev + (x.p - *prev) * (s - 1.0) };
        } else {
            x.p = *prev + (x.p - *prev) * o.tick_frac.clamp(0.0, 1.0);
        }
    }
    if let Some(p) = pv.filter(|p| p.sim) {
        // the client's own physics: between its last two ticks, no delay
        let prev = o.prev_pos.get(&id).copied().unwrap_or(x.p);
        x.p = prev + (x.p - prev) * o.own_frac.clamp(0.0, 1.0);
        x.p = x.p + p.err;
    } else if let Some(p) = pv {
        x.p = x.p + p.err;
    }
    if pv.is_none() {
        x.p = x.p - launch_offset(&o, id, it.sim_time);
    }
    if let Some(sp) = o.spin.get(&id) {
        let f = if pv.map_or(false, |p| p.sim) {
            o.own_frac
        } else if o.buffered {
            o.tick_frac - 1.0
        } else {
            o.tick_frac
        };
        let turn = rodrigues(sp.omega * (SPIN_DT * f.clamp(0.0, 1.0)));
        x.m = mat_mul(&mat_mul(&turn, &sp.prev), &x.m);
    }
    x
}

/// Visibility set by `startFade` (1 when never faded).
pub fn fade_of(it: &Interp, id: ObjId) -> f32 {
    objs(it).0.borrow().fades.get(&id).map(|f| f.value(it.sim_time)).unwrap_or(1.0)
}

/// A transform string (`x y z ax ay az angle`) with the numbers of `given` written over the first ones of `current`, as the exe's
/// `sscanf` into the object's own transform does.
pub fn merge_transform(current: &str, given: &str) -> String {
    let mut f = floats(current);
    for (i, g) in floats(given).into_iter().take(7).enumerate() {
        if i < f.len() {
            f[i] = g;
        } else {
            f.push(g);
        }
    }
    f.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" ")
}

pub fn scale_of(it: &Interp, id: ObjId) -> V3 {
    let f = floats(&it.get_field(id, "scale").as_string());
    if f.len() >= 3 {
        v3(f[0], f[1], f[2])
    } else {
        v3(1.0, 1.0, 1.0)
    }
}

pub fn dir_from_angles(yaw: f32, pitch: f32) -> V3 {
    v3(-yaw.sin() * pitch.cos(), yaw.cos() * pitch.cos(), pitch.sin())
}

pub fn angles_from_dir(d: V3) -> (f32, f32) {
    let d = d.norm();
    ((-d.x).atan2(d.y), d.z.clamp(-1.0, 1.0).asin())
}

/// Eye transform of a camera object.
pub fn cam_eye(it: &Interp, id: ObjId) -> Xform {
    let cam = objs(it).0.borrow().cams.get(&id).cloned().unwrap_or_default();
    match cam.mode {
        CamMode::Fly => Xform::look_at(cam.pos, cam.pos + dir_from_angles(cam.yaw, cam.pitch)),
        CamMode::LookAt => {
            let t = cam.look_at.or(cam.target).map(|o| render_xform(it, o).p).unwrap_or(cam.pos + v3(0.0, 1.0, 0.0));
            Xform::look_at(cam.pos, t)
        }
        CamMode::Orbit => {
            let t = cam.target.map(|o| render_xform(it, o).p).unwrap_or(V3::ZERO);
            let pivot = t + cam.orbit_offset.p;
            let f = dir_from_angles(cam.yaw, cam.pitch);
            let d = cam.dist.clamp(cam.min_dist, cam.max_dist);
            let eye = pivot - f * d;
            Xform::look_at(clip_orbit(it, pivot, eye, cam.min_dist), pivot)
        }
    }
}

/// The orbit camera never ends up inside the ground: the eye is pulled in along the line to the pivot
/// until a camera-sized sphere is clear of terrain and interiors (Torque's `validateEyePoint`).
fn clip_orbit(it: &Interp, pivot: V3, eye: V3, min_dist: f32) -> V3 {
    let t0 = std::time::Instant::now();
    let r = clip_orbit_inner(it, pivot, eye, min_dist);
    if std::env::var_os("ORBZ_CAMDBG").is_some() && t0.elapsed().as_micros() > 2000 {
        eprintln!("camera clip took {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0);
    }
    r
}

fn clip_orbit_inner(it: &Interp, pivot: V3, eye: V3, min_dist: f32) -> V3 {
    let sc = crate::scene::scene(it);
    let Ok(inner) = sc.0.try_borrow() else { return eye };
    let w = crate::ball::World::new(it, &inner).scenery_only();
    let (dir, len) = ((eye - pivot).norm(), (eye - pivot).len());
    const R: f32 = 0.45;
    // never closer than the camera's minimum distance: the pivot is the ball, and scenery touching the
    // ball (a wall it rolls along) must not pull the eye into it
    let floor = min_dist.max(1.5).min(len);
    let mut d = floor;
    let mut last = pivot + dir * floor;
    while d < len {
        d = (d + 0.35).min(len);
        let p = pivot + dir * d;
        let hits = w.contacts(p, R);
        if !hits.is_empty() {
            if std::env::var_os("ORBZ_CAMDBG").is_some() {
                eprintln!("camera clipped at {d:.2}/{len:.2} pivot {pivot:?} by {:?}", hits.iter().map(|(o, h)| (*o, h.depth)).collect::<Vec<_>>());
            }
            return last;
        }
        last = p;
    }
    eye
}

fn cam_mut<R>(it: &Interp, id: ObjId, f: impl FnOnce(&mut Cam) -> R) -> R {
    let o = objs(it);
    let mut b = o.0.borrow_mut();
    f(b.cams.entry(id).or_default())
}

fn obj_arg(it: &Interp, a: &[Value], i: usize) -> Option<ObjId> {
    a.get(i).and_then(|v| it.find_object(v))
}

pub fn install(it: &mut Interp) {
    it.ext_insert(Rc::new(Objs(RefCell::new(ObjsInner::default()))));

    // ---- SceneObject
    it.register_method("SceneObject", "getTransform", |it, this, _| Value::from(get_xform(it, this).to_script()));
    it.register_method("SceneObject", "getPosition", |it, this, _| {
        let p = get_xform(it, this).p;
        Value::from(format!("{} {} {}", p.x, p.y, p.z))
    });
    it.register_method("SceneObject", "setTransform", |it, this, a| {
        // exe 0x5d8720: the object's own transform is where the string starts from, and only the numbers it holds replace it, so
        // `setTransform("")` (a teleportal with no link: `%object.link.getTransform()` is empty) changes nothing, and "x y z" only
        // moves. It used to put the object at the world origin, which for a ball is inside the ground
        let cur = get_xform(it, this).to_script();
        let s = merge_transform(&cur, &a.first().map(|v| v.as_string()).unwrap_or_default());
        set_xform(it, this, Xform::from_script(&s));
        Value::default()
    });
    it.register_method("SceneObject", "getForwardVector", |it, this, _| {
        let f = get_xform(it, this).col(1);
        Value::from(format!("{} {} {}", f.x, f.y, f.z))
    });
    it.register_method("SceneObject", "getScale", |it, this, _| {
        let s = scale_of(it, this);
        Value::from(format!("{} {} {}", s.x, s.y, s.z))
    });
    it.register_method("SceneObject", "setScale", |it, this, a| {
        it.set_field(this, "scale", a.first().cloned().unwrap_or_default());
        Value::default()
    });
    it.register_method("SceneObject", "setSkinName", |it, this, a| {
        let name = a.first().map(|v| v.as_string()).unwrap_or_default();
        let o = objs(it);
        let mut b = o.0.borrow_mut();
        if name.is_empty() || name.eq_ignore_ascii_case("base") {
            b.skins.remove(&this);
        } else {
            b.skins.insert(this, name);
        }
        Value::default()
    });
    it.register_method("SceneObject", "getSkinName", |it, this, _| {
        Value::from(objs(it).0.borrow().skins.get(&this).cloned().unwrap_or_else(|| "base".into()))
    });
    it.register_method("SceneObject", "getEyeTransform", |it, this, _| Value::from(get_xform(it, this).to_script()));
    it.register_method("SceneObject", "getDataBlock", |it, this, _| {
        it.find_object(&it.get_field(this, "dataBlock")).map(Value::from).unwrap_or_default()
    });
    it.register_method("SceneObject", "getType", |it, this, _| Value::from(type_mask(it, this) as f64));
    it.register_method("SceneObject", "hide", |it, this, a| {
        let h = a.first().map(|v| v.as_num() != 0.0).unwrap_or(true);
        if std::env::var("ORBZ_TOUCH").is_ok() {
            eprintln!("hide({}) on {} in {:?}", h, this, it.stack_names());
        }
        let o = objs(it);
        let mut b = o.0.borrow_mut();
        if h {
            b.hidden.insert(this);
        } else {
            b.hidden.remove(&this);
        }
        Value::default()
    });
    it.register_method("SceneObject", "isHidden", |it, this, _| Value::from(objs(it).0.borrow().hidden.contains(&this)));
    for (name, bit) in TYPE_MASKS {
        it.set_global(&format!("TypeMasks::{}", name), (1u64 << bit) as f64);
    }
    it.register_method("NetObject", "scopeToClient", |_, _, _| Value::default());
    it.register_method("NetObject", "clearScopeToClient", |_, _, _| Value::default());
    it.register_method("NetObject", "setScopeAlways", |_, _, _| Value::default());

    // ---- cameras
    it.register_method("Camera", "setTransform", |it, this, a| {
        let x = Xform::from_script(&a.first().map(|v| v.as_string()).unwrap_or_default());
        let (yaw, pitch) = angles_from_dir(x.col(1));
        cam_mut(it, this, |c| {
            c.pos = x.p;
            c.fly_pos = Some(x.p);
            c.yaw = yaw;
            c.pitch = pitch;
        });
        Value::default()
    });
    it.register_method("Camera", "getTransform", |it, this, _| Value::from(cam_eye(it, this).to_script()));
    it.register_method("Camera", "getEyeTransform", |it, this, _| Value::from(cam_eye(it, this).to_script()));
    it.register_method("Camera", "getPosition", |it, this, _| {
        let p = cam_eye(it, this).p;
        Value::from(format!("{} {} {}", p.x, p.y, p.z))
    });
    it.register_method("Camera", "setPosition", |it, this, a| {
        let p = parse_v3(&a.first().map(|v| v.as_string()).unwrap_or_default());
        cam_mut(it, this, |c| {
            c.pos = p;
            c.fly_pos = Some(p);
        });
        Value::default()
    });
    it.register_method("Camera", "setFlyMode", |it, this, _| {
        let eye = cam_eye(it, this);
        let (yaw, pitch) = angles_from_dir(eye.col(1));
        cam_mut(it, this, |c| {
            c.mode = CamMode::Fly;
            c.pos = c.fly_pos.take().unwrap_or(eye.p);
            c.yaw = yaw;
            c.pitch = pitch;
        });
        Value::default()
    });
    it.register_method("Camera", "setOrbitMode", |it, this, a| {
        let off = Xform::from_script(&a.first().map(|v| v.as_string()).unwrap_or_default());
        let (mn, mx) = (a.get(1).map(|v| v.as_num() as f32).unwrap_or(1.0), a.get(2).map(|v| v.as_num() as f32).unwrap_or(12.0));
        cam_mut(it, this, |c| {
            c.fly_pos = None;
            c.mode = CamMode::Orbit;
            c.orbit_offset = off;
            c.min_dist = mn;
            c.max_dist = mx;
            c.dist = (mn + mx) * 0.5;
        });
        Value::default()
    });
    it.register_method("Camera", "isOrbitMode", |it, this, _| Value::from(cam_mut(it, this, |c| c.mode == CamMode::Orbit)));
    it.register_method("Camera", "setLookAtMode", |it, this, a| {
        let t = obj_arg(it, a, 0);
        cam_mut(it, this, |c| {
            c.mode = CamMode::LookAt;
            c.look_at = t;
        });
        Value::default()
    });
    it.register_method("Camera", "setTargetObject", |it, this, a| {
        let t = obj_arg(it, a, 0);
        cam_mut(it, this, |c| c.target = t);
        Value::default()
    });
}

/// `$TypeMasks::*` bit positions (the engine's object-type bits; Orbz adds CourseTarget).
pub const TYPE_MASKS: &[(&str, u32)] = &[
    ("StaticObjectType", 0),
    ("EnvironmentObjectType", 1),
    ("TerrainObjectType", 2),
    ("InteriorObjectType", 3),
    ("WaterObjectType", 4),
    ("TriggerObjectType", 5),
    ("MarkerObjectType", 6),
    ("GameBaseObjectType", 10),
    ("ShapeBaseObjectType", 11),
    ("CameraObjectType", 12),
    ("StaticShapeObjectType", 13),
    ("PlayerObjectType", 14),
    ("ItemObjectType", 15),
    ("VehicleObjectType", 16),
    ("ProjectileObjectType", 18),
    ("CorpseObjectType", 20),
    ("CourseTargetObjectType", 26),
    ("BallObjectType", 27),
];

pub fn type_mask(it: &Interp, id: ObjId) -> u64 {
    let Some(o) = it.objects.get(&id) else { return 0 };
    let bit = |n: &str| -> u64 { TYPE_MASKS.iter().find(|(k, _)| *k == n).map(|(_, b)| 1u64 << b).unwrap_or(0) };
    let base = bit("GameBaseObjectType");
    match o.class.to_ascii_lowercase().as_str() {
        "terrainblock" => bit("TerrainObjectType"),
        "interiorinstance" => bit("InteriorObjectType"),
        "waterblock" => bit("WaterObjectType"),
        "trigger" => bit("TriggerObjectType"),
        "item" => base | bit("ShapeBaseObjectType") | bit("ItemObjectType"),
        "coursetarget" => base | bit("ShapeBaseObjectType") | bit("StaticShapeObjectType") | bit("CourseTargetObjectType"),
        "staticshape" => base | bit("ShapeBaseObjectType") | bit("StaticShapeObjectType"),
        "ball" => base | bit("ShapeBaseObjectType") | bit("BallObjectType"),
        "camera" | "ballcamera" => base | bit("CameraObjectType"),
        "sky" | "sun" => bit("EnvironmentObjectType"),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skin_names_round_trip() {
        let mut it = Interp::new();
        install(&mut it);
        it.exec_source("function t() { %o = new ParticleEmitterNode(); %o.setSkinName(\"high\"); %a = %o.getSkinName(); %o.setSkinName(\"base\"); return %a SPC %o.getSkinName(); }", "t.cs");
        let r = it.call("t", &[]);
        assert_eq!(r.as_string(), "high base");
    }

    #[test]
    fn fade_out_then_in() {
        let out = Fade { start: 1000, delay: 0, time: 500, out: true };
        assert_eq!(out.value(900), 1.0);
        assert!((out.value(1250) - 0.5).abs() < 1e-6);
        assert_eq!(out.value(1500), 0.0);
        assert_eq!(out.value(99999), 0.0);
        let inn = Fade { start: 2000, delay: 100, time: 1000, out: false };
        assert_eq!(inn.value(2050), 0.0);
        assert!((inn.value(2600) - 0.5).abs() < 1e-6);
        assert_eq!(inn.value(3100), 1.0);
    }

    #[test]
    fn rolling_turns_the_ball_smoothly_between_ticks() {
        let mut it = Interp::new();
        it.ext_insert(Rc::new(Objs(RefCell::new(ObjsInner::default()))));
        let id = 3;
        set_xform(&it, id, Xform::IDENTITY);
        // one tick: a quarter turn about +x, starting from rest
        let omega = v3(std::f32::consts::FRAC_PI_2 / SPIN_DT, 0.0, 0.0);
        let cur = rodrigues(omega * SPIN_DT);
        objs(&it).0.borrow_mut().spin.insert(id, Spin { prev: IDENT3, cur, omega });
        objs(&it).0.borrow_mut().tick_frac = 0.0;
        assert!((render_xform(&it, id).rot(v3(0.0, 1.0, 0.0)) - v3(0.0, 1.0, 0.0)).len() < 1e-5);
        objs(&it).0.borrow_mut().tick_frac = 1.0;
        // +y turned a quarter about +x lands on +z
        assert!((render_xform(&it, id).rot(v3(0.0, 1.0, 0.0)) - v3(0.0, 0.0, 1.0)).len() < 1e-5);
        objs(&it).0.borrow_mut().tick_frac = 0.5;
        let h = render_xform(&it, id).rot(v3(0.0, 1.0, 0.0));
        assert!((h.y - 0.70710678).abs() < 1e-4 && (h.z - 0.70710678).abs() < 1e-4);
    }

    #[test]
    fn a_buffered_client_draws_the_motion_late_and_never_past_the_newest_sample() {
        let mut it = Interp::new();
        it.ext_insert(Rc::new(Objs(RefCell::new(ObjsInner::default()))));
        let id = 9;
        set_xform(&it, id, Xform { p: v3(10.0, 0.0, 0.0), ..Xform::IDENTITY });
        {
            let o = objs(&it);
            let mut o = o.0.borrow_mut();
            o.prev_pos.insert(id, v3(6.0, 0.0, 0.0));
            o.prev2_pos.insert(id, v3(2.0, 0.0, 0.0));
            o.buffered = true;
            o.tick_frac = 0.5;
        }
        assert!((render_xform(&it, id).p.x - 4.0).abs() < 1e-6); // halfway through the older tick
        objs(&it).0.borrow_mut().tick_frac = 1.0;
        assert!((render_xform(&it, id).p.x - 6.0).abs() < 1e-6);
        objs(&it).0.borrow_mut().tick_frac = 1.5;
        assert!((render_xform(&it, id).p.x - 8.0).abs() < 1e-6);
        objs(&it).0.borrow_mut().tick_frac = 5.0; // the next datagram is very late: it waits, it does not run on
        assert!((render_xform(&it, id).p.x - 10.0).abs() < 1e-6);
        // a ball that had been at rest has no older sample: it starts moving from where it stood
        objs(&it).0.borrow_mut().prev2_pos.remove(&id);
        objs(&it).0.borrow_mut().tick_frac = 0.5;
        assert!((render_xform(&it, id).p.x - 6.0).abs() < 1e-6);
    }

    #[test]
    fn a_moving_ball_is_drawn_between_its_last_two_ticks() {
        let mut it = Interp::new();
        it.ext_insert(Rc::new(Objs(RefCell::new(ObjsInner::default()))));
        let id = 7;
        set_xform(&it, id, Xform { p: v3(10.0, 0.0, 0.0), ..Xform::IDENTITY });
        // the physics tick moved it from x=8 to x=10
        objs(&it).0.borrow_mut().prev_pos.insert(id, v3(8.0, 0.0, 0.0));
        objs(&it).0.borrow_mut().tick_frac = 0.25;
        assert!((render_xform(&it, id).p.x - 8.5).abs() < 1e-6);
        objs(&it).0.borrow_mut().tick_frac = 1.0;
        assert!((render_xform(&it, id).p.x - 10.0).abs() < 1e-6);
        // placing it (teleport) forgets the old position: no slide
        set_xform(&it, id, Xform { p: v3(100.0, 0.0, 0.0), ..Xform::IDENTITY });
        objs(&it).0.borrow_mut().tick_frac = 0.25;
        assert_eq!(render_xform(&it, id).p.x, 100.0);
    }
}

#[cfg(test)]
mod ball_event_tests {
    use super::BallEvents;

    #[test]
    fn events_come_once_when_the_drawing_gets_to_them() {
        let mut e = BallEvents::default();
        e.push(0);
        e.push(1); // sample 2 touched the ground
        e.push(0);
        e.push(0b110); // sample 4 went into the water
        // drawn at sample 1: nothing yet
        assert_eq!(e.take_up_to(1), 0);
        // at sample 2: the touch, once
        assert_eq!(e.take_up_to(2), 1);
        assert_eq!(e.take_up_to(2), 0);
        // the drawing skipped past 3 and 4 in one go: the water comes
        assert_eq!(e.take_up_to(5), 0b110);
        assert_eq!(e.take_up_to(5), 0);
        // a late datagram carrying an old sample number cannot bring an event back
        let mut e = BallEvents::default();
        for _ in 0..3 {
            e.push(0);
        }
        e.take_up_to(3);
        e.push(1);
        assert_eq!(e.take_up_to(3), 0, "a sample that is not yet drawn waits");
        assert_eq!(e.take_up_to(4), 1);
    }

    #[test]
    fn the_queue_does_not_grow_without_bound() {
        let mut e = BallEvents::default();
        for _ in 0..1000 {
            e.push(1);
        }
        assert!(e.q.len() <= 16);
        // a ball that is never drawn (hidden) still does not pile events up
        assert_eq!(e.take_up_to(e.latest), 1);
        assert!(e.q.is_empty());
    }

    #[test]
    fn sample_numbers_wrap() {
        let mut e = BallEvents { latest: u32::MAX - 1, used: u32::MAX - 1, ..Default::default() };
        e.push(1); // MAX
        e.push(1); // wraps to 0
        assert_eq!(e.take_up_to(u32::MAX), 1);
        assert_eq!(e.take_up_to(0), 1);
    }
}

#[cfg(test)]
mod transform_tests {
    use super::*;
    use orbz_world::math::Xform;

    #[test]
    fn set_transform_keeps_what_the_string_does_not_give() {
        let cur = "10 20 30 0 0 1 0.5";
        // an empty string (a teleportal without a link) leaves the object where it is
        let same = Xform::from_script(&merge_transform(cur, ""));
        let was = Xform::from_script(cur);
        assert!((same.p - was.p).len() < 1e-4 && (same.rot(v3(0.0, 1.0, 0.0)) - was.rot(v3(0.0, 1.0, 0.0))).len() < 1e-4);
        // "x y z" only moves it, the rotation stays
        let moved = Xform::from_script(&merge_transform(cur, "4 5 6"));
        assert!((moved.p - v3(4.0, 5.0, 6.0)).len() < 1e-4);
        assert!((moved.rot(v3(0.0, 1.0, 0.0)) - was.rot(v3(0.0, 1.0, 0.0))).len() < 1e-4);
        // a whole transform replaces everything
        let all = Xform::from_script(&merge_transform(cur, "1 2 3 0 0 1 0"));
        assert!((all.p - v3(1.0, 2.0, 3.0)).len() < 1e-4 && (all.rot(v3(0.0, 1.0, 0.0)) - v3(0.0, 1.0, 0.0)).len() < 1e-4);
    }
}
