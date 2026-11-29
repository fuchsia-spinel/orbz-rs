//! Client-side prediction and rollback of the player's own ball.
//!
//! The host decides everything, in 32 ms ticks, and tells the client where each ball is. A client that only draws what it is
//! told sees its own shot start a round trip late, and every hiccup of the network as a hiccup of its own ball. So the client
//! runs the same ball physics (`ball::advance`, on the same ghosts of the course) for the one ball that is its own, from the
//! moment it shoots:
//!
//!  * **prediction**: the shot is the aim and the power the client already has; the ball leaves at once, and each of its own ticks
//!    moves it on, with no wait for the host;
//!  * **checking**: every host snapshot of the ball says which tick of the flight it is (`k`, ticks since the last
//!    `setVelocity`) and carries the velocity and flags; the client compares it with what it predicted for that tick;
//!  * **rollback**: when they differ (a power-up, an accelerator, a target the client could not know about, a lost shot), the
//!    client takes the host's state for that tick and runs the physics forward again to the present (replay);
//!  * **no visible jump**: the position the player sees before and after a rollback is the same; the difference is carried as a
//!    correction that melts away in a tenth of a second (a correction too big to hide is a teleport, and is just taken).
//!
//! When the ball is at rest on both sides, the client goes back to drawing the host's samples. Other players' balls are never
//! predicted (they are drawn a little late, between samples; see `objs::ObjsInner::buffered`).
//! `$Pref::Client::Predict = 0` turns all this off.

use super::*;
use crate::ball::BallState;
use std::collections::VecDeque;

/// Ticks to wait for the host to answer a shot (it may refuse one) before the prediction is dropped.
const ACK_TIMEOUT_TICKS: i64 = 30;
/// Ticks without any snapshot after which a prediction is dropped.
const SILENCE_TICKS: u32 = 100;
/// The most ticks a rollback replays (two seconds).
const MAX_REPLAY: i64 = 64;
const POS_TOL: f32 = 0.06;
const VEL_TOL: f32 = 0.4;
/// A correction longer than this is a teleport, not an error to hide.
const SNAP_DIST: f32 = 15.0;
const ERR_TAU_MS: f32 = 90.0;
const HIST: usize = 200;

pub struct Predictor(pub RefCell<Inner>);

#[derive(Default)]
pub struct Inner {
    own: Option<ObjId>,
    /// the newest host snapshot of the own ball
    last: Option<MoveRec>,
    /// the newest snapshot of every ball: the own ball's is known from the start, whichever of the two messages (ghost, owner) came first
    snaps: HashMap<ObjId, MoveRec>,
    pred: Option<Pred>,
    last_frame: u64,
    /// for tests and diagnostics
    pub shots: u32,
    pub rollbacks: u32,
    pub settled: u32,
    /// snapshots compared with what was predicted for their tick
    pub checks: u32,
}

struct Pred {
    id: ObjId,
    st: BallState,
    cur: V3,
    prev: V3,
    /// ticks since the shot
    j: i64,
    /// (position, velocity, at rest) after tick `hist_base + i`
    hist: VecDeque<(V3, V3, bool)>,
    hist_base: i64,
    /// host impulse counters that are not ours (the one before the shot, the ones left behind)
    old_gens: Vec<u8>,
    gen: Option<u8>,
    /// our tick of a host snapshot = its `k` + `off`
    off: i64,
    /// how many of our ticks the host's news is old
    lead: f32,
    lead_known: bool,
    since_snap: u32,
}

pub fn install(it: &mut Interp) {
    it.ext_insert(Rc::new(Predictor(RefCell::new(Inner::default()))));
}

pub fn predictor(it: &Interp) -> Option<Rc<Predictor>> {
    it.ext_get::<Predictor>()
}

fn enabled(it: &Interp) -> bool {
    it.get_global("Pref::Client::Predict").as_string() != "0" && std::env::var_os("ORBZ_NO_PREDICT").is_none()
}

fn state_from(rec: &BallRec) -> BallState {
    let mut st = BallState::default();
    st.vel = rec.vel;
    st.frozen = rec.flags & 1 != 0;
    st.sticky = rec.flags & 2 != 0;
    st.heavy = rec.flags & 4 != 0;
    st.buoyant = rec.flags & 8 != 0;
    st.magnetic = rec.flags & 16 != 0;
    st.stopped = rec.flags & 32 != 0;
    st.stuck = rec.flags & 64 != 0;
    st.under_water = rec.flags & 128 != 0;
    st.pierce = rec.events & 8 != 0;
    st.k = rec.k;
    st.impulse = rec.impulse;
    st
}

/// Which ball is the player's (the host says so), or none.
pub(super) fn set_own(it: &Interp, own: Option<ObjId>) {
    let Some(p) = predictor(it) else { return };
    let changed = p.0.borrow().own != own;
    if changed {
        drop_pred(it, &p);
        let mut i = p.0.borrow_mut();
        i.own = own;
        i.last = own.and_then(|o| i.snaps.get(&o).cloned());
    }
}

/// Leaving the game, or the ball changing hands: nothing is predicted any more.
pub(super) fn reset(it: &Interp) {
    let Some(p) = predictor(it) else { return };
    drop_pred(it, &p);
    let mut i = p.0.borrow_mut();
    i.own = None;
    i.last = None;
    i.snaps.clear();
}

fn drop_pred(it: &Interp, p: &Predictor) {
    let old = p.0.borrow_mut().pred.take();
    if let Some(pd) = old {
        objs(it).0.borrow_mut().pred.remove(&pd.id);
    }
}

fn write_view(it: &Interp, pd: &Pred) {
    let o = objs(it);
    let mut o = o.0.borrow_mut();
    let mut x = o.xf.get(&pd.id).copied().unwrap_or(Xform::IDENTITY);
    x.p = pd.cur;
    o.xf.insert(pd.id, x);
    o.prev_pos.insert(pd.id, pd.prev);
    o.prev2_pos.remove(&pd.id);
    drop(o);
    // what the ball's trail and dust (particles) read: the ghost carries the predicted ball's state
    ball::with_state(it, pd.id, |b| {
        b.vel = pd.st.vel;
        b.stopped = pd.st.stopped;
        b.frozen = pd.st.frozen;
        b.under_water = pd.st.under_water;
        b.terrain_contact = pd.st.terrain_contact;
        b.water_event = pd.st.water_event;
    });
}

fn view_err(it: &Interp, id: ObjId) -> V3 {
    objs(it).0.borrow().pred.get(&id).map(|p| p.err).unwrap_or(V3::ZERO)
}

fn set_view(it: &Interp, id: ObjId, sim: bool, err: V3) {
    let o = objs(it);
    let mut o = o.0.borrow_mut();
    if sim || err.len() > 1e-4 {
        o.pred.insert(id, PredView { sim, err });
    } else {
        o.pred.remove(&id);
    }
}

/// Where the ball is drawn right now (with the correction).
fn shown(it: &Interp, id: ObjId) -> V3 {
    render_xform(it, id).p
}

/// The player has just pressed the shoot button: the ball leaves now.
pub(super) fn on_shot(it: &Interp, args: &[Value]) {
    // the power as the host receives it: a number written with six digits
    let power: f64 = Value::from(args.first().map(|a| a.as_num()).unwrap_or(50.0)).as_string().parse().unwrap_or(f64::NAN);
    if !enabled(it) || !power.is_finite() {
        return;
    }
    let Some(p) = predictor(it) else { return };
    let (own, last, busy) = {
        let i = p.0.borrow();
        (i.own, i.last.clone(), i.pred.is_some())
    };
    if netlog() {
        eprintln!("[predict] shot: own {:?} last {:?} busy {}", own, last.as_ref().map(|l| l.ball), busy);
    }
    let (Some(own), false) = (own, busy) else { return };
    // a ball that has never moved has not been reported yet: at rest, as every ball starts
    let rec = last.and_then(|l| l.ball).unwrap_or(BallRec { vel: V3::ZERO, flags: 32 | 16, impulse: 0, k: 0, events: 0 });
    let cam = {
        let m = mp(it);
        let m = m.0.borrow();
        match m.client.as_ref().and_then(|c| c.control) {
            Some(c) => c,
            None => return,
        }
    };
    // only from the aiming camera, with the ball at rest
    let aiming = objs(it).0.borrow().cams.get(&cam).map(|c| c.mode == CamMode::Fly).unwrap_or(false);
    let hidden = objs(it).0.borrow().hidden.contains(&own);
    if !aiming || hidden || rec.flags & 32 == 0 || rec.flags & 64 != 0 || !it.objects.contains_key(&own) {
        return;
    }
    // what the host's `shootBall` does: the ball goes to the camera and leaves along its view, `power` metres a second. It goes
    // through script text on the way (a transform and a vector are written out, scaled and read back), and the prediction does
    // the same, so that both end up with the very same velocity: a ball bounces about, and tiny differences grow.
    let eye = cam_eye(it, cam);
    let dir = Xform::from_script(&eye.to_script()).rot(v3(0.0, 1.0, 0.0));
    let scaled = |c: f32| -> f32 {
        let c: f64 = format!("{}", c).parse().unwrap_or(0.0);
        Value::from(c * power).as_string().parse::<f32>().unwrap_or(0.0)
    };
    let vel = v3(scaled(dir.x), scaled(dir.y), scaled(dir.z));
    let mut st = state_from(&rec);
    st.frozen = false;
    st.stopped = false;
    st.stuck = false;
    st.vel = vel;
    st.k = 0;
    let pd = Pred {
        id: own,
        st,
        cur: eye.p,
        prev: eye.p,
        j: 0,
        hist: VecDeque::from(vec![(eye.p, vel, false)]),
        hist_base: 0,
        old_gens: vec![rec.impulse],
        gen: None,
        off: 0,
        lead: 0.0,
        lead_known: false,
        since_snap: 0,
    };
    write_view(it, &pd);
    {
        let o = objs(it);
        let mut o = o.0.borrow_mut();
        o.spin.remove(&own);
        o.pred.insert(own, PredView { sim: true, err: V3::ZERO });
    }
    let mut i = p.0.borrow_mut();
    i.shots += 1;
    i.pred = Some(pd);
}

/// One of the client's own physics ticks (32 ms).
pub fn step(it: &mut Interp) {
    let Some(p) = predictor(it) else { return };
    let mut done = false;
    {
        let mut i = p.0.borrow_mut();
        let Some(pd) = i.pred.as_mut() else { return };
        let mut st = pd.st.clone();
        let mut pos = pd.cur;
        if !ball::simulate(it, pd.id, &mut st, &mut pos, 1, |_, _| {}) {
            done = true;
        } else {
            pd.prev = pd.cur;
            pd.cur = pos;
            pd.st = st;
            pd.j += 1;
            push_hist(pd);
            pd.since_snap += 1;
            write_view(it, pd);
            ball::roll(it, pd.id, &pd.st);
            if (pd.gen.is_none() && pd.j > ACK_TIMEOUT_TICKS) || pd.since_snap > SILENCE_TICKS {
                done = true;
            }
        }
    }
    if done {
        finish(it, &p);
    }
}

fn push_hist(pd: &mut Pred) {
    pd.hist.push_back((pd.cur, pd.st.vel, pd.st.stopped));
    while pd.hist.len() > HIST {
        pd.hist.pop_front();
        pd.hist_base += 1;
    }
}

/// Once per frame: the correction melts away.
pub fn frame(it: &Interp) {
    let now = it.sim_time;
    let Some(p) = predictor(it) else { return };
    let dt = {
        let mut i = p.0.borrow_mut();
        let d = now.saturating_sub(i.last_frame).min(200);
        i.last_frame = now;
        d as f32
    };
    let k = (-dt / ERR_TAU_MS).exp();
    let o = objs(it);
    let mut o = o.0.borrow_mut();
    o.pred.retain(|_, v| {
        v.err = v.err * k;
        v.sim || v.err.len() > 1e-3
    });
}

/// The host's snapshot of the player's ball. True when the prediction has dealt with it (it is not drawn from).
pub(super) fn on_snapshot(it: &mut Interp, gid: ObjId, mv: &MoveRec) -> bool {
    let Some(p) = predictor(it) else { return false };
    let Some(rec) = mv.ball else { return false };
    let settle;
    {
        let mut i = p.0.borrow_mut();
        i.snaps.insert(gid, mv.clone());
        if i.own != Some(gid) {
            return false;
        }
        i.last = Some(mv.clone());
        let mut rolled = false;
        let Some(pd) = i.pred.as_mut() else { return false };
        pd.since_snap = 0;
        let mut new_gen = false;
        match pd.gen {
            None => {
                if pd.old_gens.contains(&rec.impulse) {
                    return true; // still the ball at rest before the shot
                }
                pd.gen = Some(rec.impulse);
                pd.off = 0;
            }
            Some(g) if g != rec.impulse => {
                if pd.old_gens.contains(&rec.impulse) {
                    return true; // a late message from before
                }
                pd.old_gens.push(g);
                pd.gen = Some(rec.impulse);
                pd.off = pd.j - pd.lead.round() as i64 - rec.k as i64;
                new_gen = true;
            }
            _ => {}
        }
        let mut j_snap = rec.k as i64 + pd.off;
        if j_snap > pd.j || j_snap < 0 {
            j_snap = j_snap.clamp(0, pd.j);
            pd.off = j_snap - rec.k as i64;
        }
        let obs = (pd.j - j_snap) as f32;
        if pd.lead_known {
            pd.lead = pd.lead * 0.7 + obs * 0.3;
        } else {
            pd.lead = obs;
            pd.lead_known = true;
        }
        let host_stopped = rec.flags & 32 != 0;
        let agrees = !new_gen
            && j_snap >= pd.hist_base
            && pd.hist.get((j_snap - pd.hist_base) as usize).map_or(false, |(hp, hv, hs)| (*hp - mv.xf.p).len() < POS_TOL && (*hv - rec.vel).len() < VEL_TOL && *hs == host_stopped);
        if !agrees {
            if netlog() {
                let h = pd.hist.get((j_snap - pd.hist_base).max(0) as usize).copied();
                eprintln!("[predict] rollback: k {} j_snap {} j {} new_gen {} host {:?} v {:?} stop {} ours {:?}", rec.k, j_snap, pd.j, new_gen, mv.xf.p, rec.vel, host_stopped, h);
            }
            rollback(it, pd, &rec, mv, j_snap);
            rolled = true;
        }
        if rolled {
            i.rollbacks += 1;
        }
        if !new_gen {
            i.checks += 1;
        }
        let pd = i.pred.as_ref().unwrap();
        settle = host_stopped && pd.st.stopped && pd.j >= j_snap;
    }
    if settle {
        finish(it, &p);
        // the host's own sample is the ball now
        return false;
    }
    true
}

/// Takes the host's state for tick `j_snap` and runs the physics forward to the present.
fn rollback(it: &Interp, pd: &mut Pred, rec: &BallRec, mv: &MoveRec, j_snap: i64) {
    let frac = objs(it).0.borrow().own_frac.clamp(0.0, 1.0);
    let old_err = view_err(it, pd.id);
    let shown_before = pd.prev + (pd.cur - pd.prev) * frac + old_err;
    let mut st = state_from(rec);
    let mut pos = mv.xf.p;
    let mut n = pd.j - j_snap;
    let mut at = j_snap;
    if n > MAX_REPLAY {
        at = pd.j - MAX_REPLAY;
        n = MAX_REPLAY;
    }
    // history from the snapshot's tick on is replaced
    if at < pd.hist_base || pd.hist.is_empty() {
        pd.hist.clear();
        pd.hist_base = at;
    } else {
        pd.hist.truncate((at - pd.hist_base) as usize);
    }
    pd.hist.push_back((pos, st.vel, st.stopped));
    let mut prev = mv.prev.unwrap_or(pos);
    let mut last = pos;
    let n = n.max(0) as usize;
    let mut tmp: Vec<(V3, V3, bool)> = Vec::with_capacity(n);
    ball::simulate(it, pd.id, &mut st, &mut pos, n, |s, p| {
        prev = last;
        last = p;
        tmp.push((p, s.vel, s.stopped));
    });
    for h in tmp {
        pd.hist.push_back(h);
    }
    while pd.hist.len() > HIST {
        pd.hist.pop_front();
        pd.hist_base += 1;
    }
    pd.cur = last;
    pd.prev = prev;
    pd.st = st;
    let shown_after = pd.prev + (pd.cur - pd.prev) * frac;
    let mut err = shown_before - shown_after;
    if err.len() > SNAP_DIST {
        err = V3::ZERO;
    }
    write_view(it, pd);
    set_view(it, pd.id, true, err);
}

/// The prediction ends: the ball is drawn from the host's samples again, from where the player sees it.
fn finish(it: &mut Interp, p: &Predictor) {
    let (pd, last) = {
        let mut i = p.0.borrow_mut();
        i.settled += 1;
        (i.pred.take(), i.last.clone())
    };
    let Some(pd) = pd else { return };
    if netlog() {
        eprintln!("[predict] settled after {} ticks (gen {:?})", pd.j, pd.gen);
    }
    let before = shown(it, pd.id);
    set_view(it, pd.id, false, view_err(it, pd.id));
    if let Some(mv) = last {
        apply_move_raw(it, pd.id, &mv, true);
    }
    let err0 = view_err(it, pd.id);
    let base = shown(it, pd.id) - err0;
    let mut err = before - base;
    if err.len() > SNAP_DIST {
        err = V3::ZERO;
    }
    set_view(it, pd.id, false, err);
}
