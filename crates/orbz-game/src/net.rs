//! Playing over a network: the host's server streams the game to remote clients, which run no game logic of their own.
//!
//! Until now client and server shared one interpreter and talked through a message queue ([`crate::conn`]). Here the
//! two halves are separate processes, and this module is what runs between them. It only produces and consumes byte
//! messages ([`Out`]); the application moves them over the encrypted link (`orbz-net`).
//!
//! # What crosses the wire
//!
//! * **Commands.** `commandToClient` / `commandToServer` carry a tag and strings, as before. A command from a client also
//!   carries the direction it is aiming in, so a shot is fired along the view the player saw when pressing the button.
//! * **Datablocks.** The mission's datablocks (class, name, fields), sent when the client asks for them
//!   (`transmitDataBlocks`).
//! * **Ghosts.** The scene objects a client has to draw (class, datablock name, fields) and what the host's scene keeps
//!   beside them: transform, visibility, fade, skin, a ball's rolling and its name. New and removed objects and changed
//!   fields arrive reliably; transforms are sent every physics tick as datagrams and, because a datagram can be lost,
//!   again in full twice a second on the reliable stream. A ghost is a real object in the client's table under the id
//!   `GHOST_BASE + host id`, with no script behind it: the client's renderer, radar, names and sounds see it like any
//!   other, but no game rule ever runs on it.
//! * **The camera.** The camera that is the player's view is host-owned (mode, target, distance), except for the
//!   direction it points, which the player's mouse sets: the client sends it (about 60 times a second at most) and the
//!   host applies it, so the view never waits for a round trip. When a script on the host points the camera somewhere
//!   (`aimFrom`, `setTransform`) the host says so with a new "epoch" and ignores older aim until the client has caught up.
//!
//! The client trusts nothing about layout from the host (every length is checked and every id looked up) and the host
//! trusts nothing from the client: command tags and argument counts and sizes are bounded, and commands are rate limited.

use crate::ball;
use crate::conn;
use crate::objs::*;
use crate::wire::{Rd, Wr};
use orbz_world::math::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use torquescript::{Interp, ObjId, Value};

/// Ghost ids start here (the interpreter's own counters stay far below).
pub const GHOST_BASE: ObjId = 0x4000_0000;
pub const PROTOCOL: u32 = 5;

pub mod predict;
pub const fn ghost_id(host: ObjId) -> ObjId {
    // an id that came off the wire can be anything: wrap rather than panic in a build that checks overflow
    GHOST_BASE.wrapping_add(host)
}
pub fn is_ghost(id: ObjId) -> bool {
    id >= GHOST_BASE
}

// message kinds
const S_ACCEPT: u8 = 0x01;
const S_REJECT: u8 = 0x02;
const S_CMD: u8 = 0x20;
const S_DATABLOCKS: u8 = 0x30;
const S_COURSE: u8 = 0x31;
const S_GHOSTS_NEW: u8 = 0x40;
const S_GHOSTS_DEL: u8 = 0x41;
const S_FIELDS: u8 = 0x42;
const S_PROPS: u8 = 0x43;
const S_MOVES_FULL: u8 = 0x44;
const S_MOVES: u8 = 0x50;
/// A ghost that has had no per-tick datagram for this long takes the host's periodic full snapshot (a lost-datagram repair).
const FULL_REPAIR_AFTER_MS: u64 = 300;
const S_CAM: u8 = 0x60;
const S_CAM_FORCE: u8 = 0x61;
const S_CONTROL: u8 = 0x62;
const S_OWNBALL: u8 = 0x63;
/// A sound: first byte what (see `SND_*`). Object sounds are sent only to clients that have the object as a ghost, reliably (a
/// lost stop would leave a loop going); the per-player ones (`play2D`/`play3D`) to that one player as datagrams: a lost
/// one-shot is not worth a resend.
const S_SOUND: u8 = 0x70;
const SND_PLAY_ON: u8 = 0; // id, slot, profile name
const SND_STOP_ON: u8 = 1; // id, slot
const SND_PLAY_2D: u8 = 2; // profile name, host time
const SND_PLAY_3D: u8 = 3; // profile name, x y z, host time
/// a sound for one player that arrives this much later than it was made is not played (it would be a sound from the past)
const SOUND_STALE_MS: u64 = 1500;
/// A target's emitter switched on or off by the host's scripts: id, then what (see `FX_*`).
const S_FX: u8 = 0x71;
const FX_AMBIENT_ON: u8 = 1;
const FX_AMBIENT_OFF: u8 = 2;
const FX_HIT_ON: u8 = 3;
const FX_HIT_OFF: u8 = 4;
const C_CMD: u8 = 0x10;
const C_AIM: u8 = 0x11;

/// A message for the transport. On the client `peer` is 0.
pub struct Out {
    pub peer: u32,
    pub reliable: bool,
    pub data: Vec<u8>,
}

/// Classes a client draws or listens to (everything else on the host stays on the host).
const GHOSTED: &[&str] = &[
    "terrainblock", "interiorinstance", "sky", "waterblock", "tsstatic", "coursetarget", "sun", "staticshape", "item", "ball", "particleemitternode",
    "audioemitter", "missionarea",
    // what the mission puts in the scene besides shapes: grass and weeds, sun and lamp flares, snow, storms
    "fxfoliagereplicator", "fxsunlight", "fxlightdb", "fxlight", "precipitation", "lightning",
];
const MAX_DATAGRAM_MOVES: usize = 14;
/// the transport refuses unreliable messages over 1000 bytes: the records of one datagram stay under this
const DATAGRAM_MOVES_BYTES: usize = 900;
const FULL_EVERY_MS: u64 = 500;
const FIELD_CHECK_EVERY_MS: u64 = 125;
const AIM_EVERY_MS: u64 = 16;
const AIM_REFRESH_MS: u64 = 250;
const MAX_CMD_ARGS: usize = 24;
const MAX_ARG_LEN: usize = 4096;
/// The most objects a host can have this machine hold at once (a real mission has a few thousand).
const MAX_OBJECTS: usize = 40_000;
const CMDS_PER_SECOND: f64 = 400.0;

// ------------------------------------------------------------------------------------------------------ state
pub struct Mp(pub RefCell<MpInner>);

#[derive(Default)]
pub struct MpInner {
    pub out: Vec<Out>,
    // ---- hosting
    /// emitter switches the scripts made since the last sync, for every client (see `note_fx`)
    fx: Vec<(ObjId, u8)>,
    /// `playAudio`/`stopAudio` calls the scripts made since the last sync: object, slot, profile name (None to stop)
    sounds: Vec<(ObjId, i64, Option<String>)>,
    peers: HashMap<u32, HostPeer>,
    conn_peer: HashMap<ObjId, u32>,
    move_seq: u32,
    last_full: u64,
    last_fields: u64,
    /// peers the transport should close, with the reason code
    pub to_close: Vec<(u32, u8)>,
    /// the player left the remote game: the transport should close its link
    pub close_link: bool,
    // ---- joined to a remote host
    pub client: Option<ClientSide>,
}

/// None when the game layer is not installed (an interpreter that only runs the networking scripts).
pub fn try_mp(it: &Interp) -> Option<Rc<Mp>> {
    it.ext_get::<Mp>()
}

pub fn mp(it: &Interp) -> Rc<Mp> {
    if let Some(m) = it.ext_get::<Mp>() {
        return m;
    }
    panic!("orbz-game not installed")
}

pub fn install(it: &mut Interp) {
    it.ext_insert(Rc::new(Mp(RefCell::new(MpInner::default()))));
    predict::install(it);
}

struct HostPeer {
    conn: ObjId,
    ghosting: bool,
    ghosts: HashMap<ObjId, GhostRec>,
    control_sent: Option<ObjId>,
    own_sent: Option<ObjId>,
    cam_sent: Option<CamRec>,
    /// the camera direction the host last wrote from the client's input (or the client was last told)
    cam_ref: Option<(f32, f32)>,
    aim: (f32, f32),
    epoch: u32,
    last_aim_seq: u32,
    tokens: f64,
    tokens_at: u64,
}

struct GhostRec {
    fields_hash: u64,
    mv: MoveRec,
    props: Props,
    /// has been seen to move: its transform is worth re-sending
    moved: bool,
}

#[derive(Clone, PartialEq, Debug)]
struct MoveRec {
    xf: Xform,
    prev: Option<V3>,
    spin: Option<SpinRec>,
    ball: Option<BallRec>,
}

/// What a client needs to run a ball's motion itself from the host's state: see `predict`.
#[derive(Clone, Copy, PartialEq, Debug)]
struct BallRec {
    vel: V3,
    /// frozen 1, sticky 2, heavy 4, buoyant 8, magnetic 16, stopped 32, stuck 64, under water 128
    flags: u8,
    /// the ball's `setVelocity` counter and the ticks it has moved since (see `ball::BallState`)
    impulse: u8,
    k: u32,
    /// what the tick's physics did: bit 0 touched ground or a building, 1 crossed the water surface, 2 and went in; bit 3 is not an
    /// event but state: the ball was fired by an accelerator and flies through stars (`ball::BallState::pierce`)
    events: u8,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct SpinRec {
    prev: Mat3,
    cur: Mat3,
    omega: V3,
}

#[derive(Clone, PartialEq, Debug, Default)]
struct Props {
    hidden: bool,
    /// (start, delay, time, out) in the host's clock
    fade: Option<(u64, u64, u64, bool)>,
    skin: Option<String>,
    name: String,
}

#[derive(Clone, PartialEq, Debug)]
struct CamRec {
    mode: u8,
    pos: V3,
    target: ObjId,
    look_at: ObjId,
    orbit_offset: Xform,
    min_dist: f32,
    max_dist: f32,
    dist: f32,
}

pub struct ClientSide {
    pub server_conn: ObjId,
    pub control: Option<ObjId>,
    ghosts: HashSet<ObjId>,
    last_move_at: u64,
    /// when (client time, ms) the host's latest physics tick is taken to have happened: a smoothed arrival time, see `advance_phase`
    move_phase: Option<(f64, u32, u32)>,
    last_move_seq: u32,
    aim_sent: (f32, f32),
    aim_sent_at: u64,
    aim_seq: u32,
    epoch: u32,
    /// the application should close the link (the player left)
    pub closing: bool,
    host_time: u64,
    host_time_at: u64,
}

// ------------------------------------------------------------------------------------------------------ helpers
fn detag(it: &Interp, v: &Value) -> String {
    let t = v.as_string();
    if let Some(rest) = t.strip_prefix('\u{1}') {
        if let Ok(i) = rest.parse::<usize>() {
            if i >= 1 && i <= it.tags.len() {
                return it.tags[i - 1].clone();
            }
        }
    }
    t
}

/// A command argument on the wire. Tagged strings are numbered per interpreter, so they travel as their text behind a
/// marker byte and are tagged again (with the receiver's own number) on arrival.
fn enc_arg(it: &Interp, v: &Value) -> String {
    let t = v.as_string();
    let plain = detag(it, v);
    let mut s = if plain != t { format!("\u{1}{}", plain) } else { plain };
    if s.len() > MAX_ARG_LEN {
        let mut n = MAX_ARG_LEN;
        while !s.is_char_boundary(n) {
            n -= 1;
        }
        s.truncate(n);
    }
    s
}

fn dec_arg(it: &mut Interp, s: String) -> Value {
    match s.strip_prefix('\u{1}') {
        Some(text) => Value::from(format!("\u{1}{}", it.add_tagged_string(text))),
        None => Value::from(s),
    }
}

fn fnv(h: u64, b: &[u8]) -> u64 {
    let mut h = h;
    for x in b {
        h ^= *x as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

fn fields_hash(it: &Interp, id: ObjId) -> u64 {
    let Some(o) = it.objects.get(&id) else { return 0 };
    let mut sum = 0u64;
    for (k, v) in &o.fields {
        let h = fnv(fnv(0xcbf2_9ce4_8422_2325, k.as_bytes()), &[0xff]);
        sum = sum.wrapping_add(fnv(h, v.as_string().as_bytes()));
    }
    sum
}

fn put_xf(w: &mut Wr, x: &Xform) {
    for r in &x.m {
        for v in r {
            w.f32(*v);
        }
    }
    w.f32(x.p.x);
    w.f32(x.p.y);
    w.f32(x.p.z);
}

fn get_xf(r: &mut Rd) -> Option<Xform> {
    let mut m = [[0f32; 3]; 3];
    for row in m.iter_mut() {
        for v in row.iter_mut() {
            *v = r.f32()?;
        }
    }
    let p = v3(r.f32()?, r.f32()?, r.f32()?);
    Some(Xform { m, p })
}

fn put_v3(w: &mut Wr, v: V3) {
    w.f32(v.x);
    w.f32(v.y);
    w.f32(v.z);
}

fn get_v3(r: &mut Rd) -> Option<V3> {
    Some(v3(r.f32()?, r.f32()?, r.f32()?))
}

fn put_mat(w: &mut Wr, m: &Mat3) {
    for r in m {
        for v in r {
            w.f32(*v);
        }
    }
}

fn get_mat(r: &mut Rd) -> Option<Mat3> {
    let mut m = [[0f32; 3]; 3];
    for row in m.iter_mut() {
        for v in row.iter_mut() {
            *v = r.f32()?;
        }
    }
    Some(m)
}

fn put_move(w: &mut Wr, m: &MoveRec) {
    let flags = (m.prev.is_some() as u8) | ((m.spin.is_some() as u8) << 1) | ((m.ball.is_some() as u8) << 2);
    w.u8(flags);
    put_xf(w, &m.xf);
    if let Some(p) = m.prev {
        put_v3(w, p);
    }
    if let Some(s) = &m.spin {
        put_mat(w, &s.prev);
        put_mat(w, &s.cur);
        put_v3(w, s.omega);
    }
    if let Some(b) = &m.ball {
        put_v3(w, b.vel);
        w.u8(b.flags);
        w.u8(b.impulse);
        w.u32(b.k);
        w.u8(b.events);
    }
}

fn get_move(r: &mut Rd) -> Option<MoveRec> {
    let flags = r.u8()?;
    let xf = get_xf(r)?;
    let prev = if flags & 1 != 0 { Some(get_v3(r)?) } else { None };
    let spin = if flags & 2 != 0 { Some(SpinRec { prev: get_mat(r)?, cur: get_mat(r)?, omega: get_v3(r)? }) } else { None };
    let ball = if flags & 4 != 0 { Some(BallRec { vel: get_v3(r)?, flags: r.u8()?, impulse: r.u8()?, k: r.u32()?, events: r.u8()? }) } else { None };
    Some(MoveRec { xf, prev, spin, ball })
}

fn put_props(w: &mut Wr, p: &Props, host_now: u64) {
    let flags = (p.hidden as u8) | ((p.fade.is_some() as u8) << 1) | ((p.skin.is_some() as u8) << 2);
    w.u8(flags);
    if let Some((start, delay, time, out)) = p.fade {
        w.i64(host_now as i64 - start as i64); // age: the two clocks differ, durations do not
        w.u32(delay as u32);
        w.u32(time as u32);
        w.u8(out as u8);
    }
    if let Some(s) = &p.skin {
        w.str(s);
    }
    w.str(&p.name);
}

struct PropsIn {
    hidden: bool,
    fade: Option<(i64, u64, u64, bool)>,
    skin: Option<String>,
    name: String,
}

fn get_props(r: &mut Rd) -> Option<PropsIn> {
    let flags = r.u8()?;
    let fade = if flags & 2 != 0 { Some((r.i64()?, r.u32()? as u64, r.u32()? as u64, r.u8()? != 0)) } else { None };
    let skin = if flags & 4 != 0 { Some(r.str()?) } else { None };
    Some(PropsIn { hidden: flags & 1 != 0, fade, skin, name: r.str()? })
}

fn move_of(it: &Interp, id: ObjId) -> MoveRec {
    let o = objs(it);
    let b = o.0.borrow();
    MoveRec {
        xf: b.xf.get(&id).copied().unwrap_or_else(|| parse_xform(&it.get_field(id, "position").as_string(), &it.get_field(id, "rotation").as_string())),
        prev: b.prev_pos.get(&id).copied(),
        spin: b.spin.get(&id).map(|s| SpinRec { prev: s.prev, cur: s.cur, omega: s.omega }),
        ball: if is_ball_class(it, id) { Some(ball_rec_of(it, id)) } else { None },
    }
}

fn is_ball_class(it: &Interp, id: ObjId) -> bool {
    it.objects.get(&id).map(|o| o.class.eq_ignore_ascii_case("ball")).unwrap_or(false)
}

fn ball_rec_of(it: &Interp, id: ObjId) -> BallRec {
    ball::with_state(it, id, |s| BallRec {
        vel: s.vel,
        flags: (s.frozen as u8) | ((s.sticky as u8) << 1) | ((s.heavy as u8) << 2) | ((s.buoyant as u8) << 3) | ((s.magnetic as u8) << 4) | ((s.stopped as u8) << 5) | ((s.stuck as u8) << 6) | ((s.under_water as u8) << 7),
        impulse: s.impulse,
        k: s.k,
        events: (s.terrain_contact as u8) | ((s.water_event.is_some() as u8) << 1) | (((s.water_event == Some(true)) as u8) << 2) | ((s.pierce as u8) << 3),
    })
}

fn props_of(it: &Interp, id: ObjId, is_ball: bool) -> Props {
    let o = objs(it);
    let b = o.0.borrow();
    Props {
        hidden: b.hidden.contains(&id),
        fade: b.fades.get(&id).map(|f| (f.start, f.delay, f.time, f.out)),
        skin: b.skins.get(&id).cloned(),
        name: if is_ball { ball::shape_name(it, id) } else { String::new() },
    }
}

fn class_lc(it: &Interp, id: ObjId) -> String {
    it.objects.get(&id).map(|o| o.class.to_ascii_lowercase()).unwrap_or_default()
}

fn is_camera(class: &str) -> bool {
    class == "camera" || class == "ballcamera"
}

fn ghostable(class: &str) -> bool {
    GHOSTED.contains(&class)
}

fn put_fields(w: &mut Wr, it: &Interp, id: ObjId) {
    let Some(o) = it.objects.get(&id) else {
        w.u16(0);
        return;
    };
    let mut kv: Vec<(&String, String)> = Vec::new();
    for (k, v) in &o.fields {
        if k.contains('\u{1}') {
            continue; // an action map's binding table, not a property
        }
        let mut s = v.as_string();
        if k == "datablock" {
            // a datablock is named, never numbered: ids differ between the two sides
            if let Some(db) = it.find_object(v) {
                if let Some(n) = it.objects.get(&db).and_then(|d| d.name.clone()) {
                    s = n.to_string();
                }
            }
        }
        if s.len() <= 16384 {
            kv.push((k, s));
        }
    }
    kv.sort_by(|a, b| a.0.cmp(b.0));
    w.u16(kv.len().min(u16::MAX as usize) as u16);
    for (k, v) in kv.into_iter().take(u16::MAX as usize) {
        w.str(k);
        w.str(&v);
    }
}

fn get_fields(r: &mut Rd) -> Option<Vec<(String, String)>> {
    let n = r.u16()? as usize;
    let mut v = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        v.push((r.str()?, r.str()?));
    }
    Some(v)
}

fn cam_rec(it: &Interp, cam: ObjId) -> Option<CamRec> {
    let o = objs(it);
    let b = o.0.borrow();
    let c = b.cams.get(&cam)?;
    Some(CamRec {
        mode: match c.mode {
            CamMode::Fly => 0,
            CamMode::Orbit => 1,
            CamMode::LookAt => 2,
        },
        pos: c.pos,
        target: c.target.unwrap_or(0),
        look_at: c.look_at.unwrap_or(0),
        orbit_offset: c.orbit_offset,
        min_dist: c.min_dist,
        max_dist: c.max_dist,
        dist: c.dist,
    })
}

// ------------------------------------------------------------------------------------------------------ host
/// A client completed the secure handshake and sent its request: accept or reject it.
/// `Err(code)` is the reason string the client's `onConnectRequestRejected` shows; send it with [`reject_message`].
///
/// `who` decides, from the ticket the client sent (if any), which account this is: [`Identity::Guest`] for a player
/// nobody vouches for (no account id, no rank), [`Identity::Verified`] with what the master signed (the id, rank and name
/// in the hello are then ignored: they are the client's own word), or [`Identity::Refuse`] with a reject code.
pub fn host_accept(it: &mut Interp, peer: u32, hello: &[u8], address: &str, who: impl FnOnce(Option<&str>) -> Identity) -> Result<ObjId, String> {
    let mut r = Rd::new(hello);
    let bad = || "CR_INVALID_CONNECT_PACKET".to_string();
    let proto = r.u32().ok_or_else(bad)?;
    let name = r.str().ok_or_else(bad)?;
    let password = r.str().ok_or_else(bad)?;
    let _claimed_id = r.str().ok_or_else(bad)?;
    let _claimed_rank = r.str().ok_or_else(bad)?;
    let ticket = r.str().filter(|t| !t.is_empty());
    if proto != PROTOCOL {
        return Err("CR_INVALID_PROTOCOL_VERSION".into());
    }
    let need = it.get_global("Pref::Server::Password").as_string();
    if !need.is_empty() && need != password {
        return Err("CHR_PASSWORD".into());
    }
    let max = it.get_global("Pref::Server::MaxPlayers").as_num();
    if max > 0.0 && it.get_global("Server::PlayerCount").as_num() >= max {
        return Err("CR_SERVERFULL".into());
    }
    let (name, id, rank) = match who(ticket.as_deref()) {
        Identity::Guest => (name, String::new(), "0".to_string()),
        Identity::Verified { id, rank, name } => (name, id.to_string(), rank.to_string()),
        Identity::Refuse(code) => return Err(code),
    };
    let conn = it.create_object("GameConnection", None, false);
    if let Some(g) = it.find_object_str("ClientGroup") {
        it.add_to_group(g, conn);
    }
    it.set_field(conn, "address", address);
    {
        let m = mp(it);
        let mut m = m.0.borrow_mut();
        m.conn_peer.insert(conn, peer);
        m.peers.insert(
            peer,
            HostPeer {
                conn,
                ghosting: false,
                ghosts: HashMap::new(),
                control_sent: None,
                own_sent: None,
                cam_sent: None,
                cam_ref: None,
                aim: (0.0, 0.0),
                epoch: 0,
                last_aim_seq: 0,
                tokens: CMDS_PER_SECOND,
                tokens_at: it.sim_time,
            },
        );
        let mut w = Wr::new(S_ACCEPT);
        w.u32(PROTOCOL);
        m.out.push(Out { peer, reliable: true, data: w.0 });
    }
    // the same entry point the local connection uses; its first messages queue behind the accept
    it.call_method_opt(conn, "onconnect", &[Value::from(name), Value::from(id), Value::from(rank)]);
    Ok(conn)
}

/// Who a joining client is, as far as the host can tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identity {
    Guest,
    Verified { id: u64, rank: u32, name: String },
    Refuse(String),
}

pub fn reject_message(code: &str) -> Vec<u8> {
    let mut w = Wr::new(S_REJECT);
    w.str(code);
    w.0
}

/// The link to a client ended (or the client was dropped by a script): run the game's own drop handling.
pub fn host_peer_gone(it: &mut Interp, peer: u32) {
    let conn = mp(it).0.borrow().peers.get(&peer).map(|p| p.conn);
    if let Some(conn) = conn {
        if it.objects.contains_key(&conn) {
            it.call_method(conn, "delete", &[]);
        } else {
            forget_peer(it, conn);
        }
    }
}

fn forget_peer(it: &Interp, conn: ObjId) {
    let m = mp(it);
    let mut m = m.0.borrow_mut();
    if let Some(p) = m.conn_peer.remove(&conn) {
        m.peers.remove(&p);
    }
}

/// Called by `GameConnection::delete` for a remote connection.
pub fn on_conn_deleted(it: &Interp, conn: ObjId) {
    let m = mp(it);
    let mut m = m.0.borrow_mut();
    if let Some(p) = m.conn_peer.remove(&conn) {
        m.peers.remove(&p);
        m.to_close.push((p, 1));
    }
}

pub fn peer_of(it: &Interp, conn: ObjId) -> Option<u32> {
    mp(it).0.borrow().conn_peer.get(&conn).copied()
}

pub fn is_remote_conn(it: &Interp, conn: ObjId) -> bool {
    peer_of(it, conn).is_some()
}

/// `commandToClient` for a remote client.
pub fn send_command(it: &Interp, conn: ObjId, tag: &str, args: &[Value]) {
    let Some(peer) = peer_of(it, conn) else { return };
    let mut w = Wr::new(S_CMD);
    w.str(tag);
    w.u8(args.len().min(MAX_CMD_ARGS) as u8);
    for a in args.iter().take(MAX_CMD_ARGS) {
        w.str(&enc_arg(it, a));
    }
    mp(it).0.borrow_mut().out.push(Out { peer, reliable: true, data: w.0 });
}

/// `transmitDataBlocks` for a remote client: everything the client needs to build the mission's objects.
pub fn send_datablocks(it: &Interp, conn: ObjId) {
    let Some(peer) = peer_of(it, conn) else { return };
    let mut ids: Vec<ObjId> = it.objects.iter().filter(|(_, o)| o.datablock && o.name.is_some()).map(|(i, _)| *i).collect();
    ids.sort_unstable();
    let mut w = Wr::new(S_DATABLOCKS);
    let mut count = 0u16;
    let mut body = Wr(Vec::new());
    let mut chunks: Vec<Vec<u8>> = Vec::new();
    let flush = |w: &mut Wr, body: &mut Wr, count: &mut u16, chunks: &mut Vec<Vec<u8>>| {
        if *count > 0 {
            let mut m = Wr::new(S_DATABLOCKS);
            m.u16(*count);
            m.0.extend_from_slice(&body.0);
            chunks.push(m.0);
            body.0.clear();
            *count = 0;
        }
        let _ = w;
    };
    for id in ids {
        let o = &it.objects[&id];
        body.str(&o.class);
        body.str(o.name.as_deref().unwrap_or(""));
        put_fields(&mut body, it, id);
        count += 1;
        if body.len() > 40_000 || count == u16::MAX {
            flush(&mut w, &mut body, &mut count, &mut chunks);
        }
    }
    flush(&mut w, &mut body, &mut count, &mut chunks);
    let m = mp(it);
    let mut m = m.0.borrow_mut();
    for c in chunks {
        m.out.push(Out { peer, reliable: true, data: c });
    }
}

/// `activateGhosting` for a remote client: from now on it is kept up to date, starting with everything that exists.
pub fn start_ghosting(it: &Interp, conn: ObjId) {
    let m = mp(it);
    let Some(peer) = m.0.borrow().conn_peer.get(&conn).copied() else { return };
    // before the first object: which files the course is made of, so a client that has other ones can say so
    m.0.borrow_mut().out.push(Out { peer, reliable: true, data: course_message(it) });
    if let Some(p) = m.0.borrow_mut().peers.get_mut(&peer) {
        p.ghosting = true;
        p.ghosts.clear();
    }
    host_sync_peer(it, peer, true);
}

// ------------------------------------------------------------------------------------------------------ course files
/// Fields that name a file the client loads from its own disk to draw an object.
const FILE_FIELDS: &[&str] = &["interiorfile", "terrainfile", "shapename", "shapefile", "materiallist"];
const MAX_COURSE_FILES: usize = 2048;

thread_local! {
    /// The host's checksums by path (a course's files do not change while it runs; a missing file is never cached).
    static CRC_CACHE: RefCell<HashMap<String, u32>> = RefCell::new(HashMap::new());
}

fn file_crc(it: &Interp, path: &str, cached: bool) -> Option<u32> {
    if cached {
        if let Some(c) = CRC_CACHE.with(|c| c.borrow().get(path).copied()) {
            return Some(c);
        }
    }
    let bytes = std::fs::read(it.find_file(&it.expand_filename(path))?).ok()?;
    let c = torquescript::natives::crc32(&bytes);
    if cached {
        CRC_CACHE.with(|cache| cache.borrow_mut().insert(path.to_string(), c));
    }
    Some(c)
}

/// A path the host may name and the client will read: relative, inside the game's folders.
pub(crate) fn plausible_path(p: &str) -> bool {
    !p.is_empty() && p.len() <= 256 && !p.starts_with(['/', '\\']) && !p.contains("..") && !p.contains(':') && !p.chars().any(|c| c.is_control())
}

/// `S_COURSE`: `(path, crc)` for every file the ghosted objects load.
fn course_message(it: &Interp) -> Vec<u8> {
    let mut paths: Vec<String> = Vec::new();
    for (id, o) in it.objects.iter() {
        if o.datablock || is_ghost(*id) || !ghostable(&o.class.to_ascii_lowercase()) {
            continue;
        }
        for (k, v) in &o.fields {
            if FILE_FIELDS.contains(&k.to_ascii_lowercase().as_str()) {
                let p = v.as_string();
                if plausible_path(&p) {
                    paths.push(p);
                }
            }
        }
    }
    paths.sort();
    paths.dedup();
    let mut files: Vec<(String, u32)> = paths.into_iter().filter_map(|p| file_crc(it, &p, true).map(|c| (p, c))).collect();
    files.truncate(MAX_COURSE_FILES);
    let mut w = Wr::new(S_COURSE);
    w.u16(files.len() as u16);
    for (p, c) in files {
        w.str(&p);
        w.u32(c);
    }
    w.0
}

/// The files a host named that this machine lacks or has in another version: `(path, missing)`.
fn course_mismatches(it: &Interp, r: &mut Rd) -> Option<Vec<(String, bool)>> {
    let n = r.u16()? as usize;
    if n > MAX_COURSE_FILES {
        return None;
    }
    let mut bad = Vec::new();
    for _ in 0..n {
        let path = r.str()?;
        let crc = r.u32()?;
        if !plausible_path(&path) {
            return None;
        }
        match file_crc(it, &path, false) {
            None => bad.push((path, true)),
            Some(mine) if mine != crc => bad.push((path, false)),
            Some(_) => {}
        }
    }
    Some(bad)
}

/// What the client says when the course it was sent is not the one it has.
pub fn course_problem_text(bad: &[(String, bool)]) -> String {
    let name = |p: &str| p.rsplit(['/', '\\']).next().unwrap_or(p).to_string();
    let (path, missing) = &bad[0];
    let more = if bad.len() > 1 { format!("\n(and {} more)", bad.len() - 1) } else { String::new() };
    if *missing {
        format!("You do not have a file this course needs:\n{}{}\nInstall the course, then join again.", name(path), more)
    } else {
        format!("Your copy of this course's file\n{}{}\ndiffers from the host's.", name(path), more)
    }
}

/// The control object of a remote client changed (`setControlObject`).
pub fn control_changed(it: &Interp, conn: ObjId) {
    if let Some(p) = peer_of(it, conn) {
        host_sync_peer(it, p, false);
    }
}

/// Called every frame on the host after the game tick: moves, new and removed objects, cameras, for every ghosting client.
pub fn host_tick(it: &mut Interp) {
    let ids: Vec<u32> = {
        let m = mp(it);
        let m = m.0.borrow();
        if m.peers.is_empty() {
            return;
        }
        m.peers.keys().copied().collect()
    };
    for &p in &ids {
        host_sync_peer(it, p, false);
    }
    // what the scripts switched on or off on a target since the last sync goes to every client that has that ghost
    let (fx, sounds) = {
        let m = mp(it);
        let mut m = m.0.borrow_mut();
        (std::mem::take(&mut m.fx), std::mem::take(&mut m.sounds))
    };
    if fx.is_empty() && sounds.is_empty() {
        return;
    }
    let m = mp(it);
    let mut m = m.0.borrow_mut();
    let mut out = Vec::new();
    for p in ids {
        let Some(hp) = m.peers.get(&p) else { continue };
        for &(id, kind) in &fx {
            if hp.ghosts.contains_key(&id) {
                let mut w = Wr::new(S_FX);
                w.u32(id);
                w.u8(kind);
                out.push(Out { peer: p, reliable: true, data: w.0 });
            }
        }
        for (id, slot, name) in &sounds {
            if !hp.ghosts.contains_key(id) {
                continue;
            }
            let mut w = Wr::new(S_SOUND);
            match name {
                Some(n) => {
                    w.u8(SND_PLAY_ON);
                    w.u32(*id);
                    w.u8(*slot as u8);
                    w.str(n);
                }
                None => {
                    w.u8(SND_STOP_ON);
                    w.u32(*id);
                    w.u8(*slot as u8);
                }
            }
            // reliable and in order with the other messages: a lost stop would leave a looping sound going for good, and a
            // late play after its stop would start one
            out.push(Out { peer: p, reliable: true, data: w.0 });
        }
    }
    m.out.extend(out);
}

/// The name a client knows an `AudioProfile` datablock by (the scripts pass a name or an id).
fn profile_name(it: &Interp, prof: &Value) -> Option<String> {
    let id = it.find_object(prof)?;
    it.object_name(id).map(|n| n.to_string())
}

/// A script started or stopped (`prof` None) a sound on an object (`playAudio`, `stopAudio`): the clients that have the
/// object as a ghost play it on their copy, since the scripts that make the sounds run only on the host.
pub fn note_sound(it: &Interp, id: ObjId, slot: i64, prof: Option<&Value>) {
    let Some(m) = try_mp(it) else { return };
    if is_ghost(id) || m.0.borrow().peers.is_empty() || !it.objects.get(&id).map(|o| ghostable(&o.class.to_ascii_lowercase())).unwrap_or(false) {
        return;
    }
    let name = match prof {
        Some(p) => match profile_name(it, p) {
            Some(n) => Some(n),
            None => return, // a sound that cannot be found here cannot be found there either
        },
        None => None,
    };
    m.0.borrow_mut().sounds.push((id, slot, name));
}

/// `play2D`/`play3D` on a connection: for a remote player the sound goes to that player's game. False for the host's own
/// player (the caller plays it here).
pub fn send_sound(it: &Interp, conn: ObjId, prof: &Value, pos: Option<[f32; 3]>) -> bool {
    let Some(m) = try_mp(it) else { return false };
    let Some(peer) = m.0.borrow().conn_peer.get(&conn).copied() else { return false };
    if let Some(name) = profile_name(it, prof) {
        let mut w = Wr::new(S_SOUND);
        match pos {
            Some(p) => {
                w.u8(SND_PLAY_3D);
                w.str(&name);
                for v in p {
                    w.f32(v);
                }
            }
            None => {
                w.u8(SND_PLAY_2D);
                w.str(&name);
            }
        }
        w.u32(it.sim_time as u32);
        // reliable, so a lost datagram does not lose the sound (a message the player's score or a power-up depends on); a
        // retransmission that comes too late is dropped by the client (`SOUND_STALE_MS`), so nothing plays out of its time
        m.0.borrow_mut().out.push(Out { peer, reliable: true, data: w.0 });
    }
    true
}

/// A script switched a target's ambient or hit emitter on or off (`CourseTarget::activateAmbientEmitter`,
/// `activateHitEmitter`): the clients' targets are ghosts whose scripts never run, so they are told.
pub fn note_fx(it: &Interp, id: ObjId, ambient: bool, on: bool) {
    let Some(m) = try_mp(it) else { return };
    let mut m = m.0.borrow_mut();
    if m.peers.is_empty() {
        return;
    }
    let kind = match (ambient, on) {
        (true, true) => FX_AMBIENT_ON,
        (true, false) => FX_AMBIENT_OFF,
        (false, true) => FX_HIT_ON,
        (false, false) => FX_HIT_OFF,
    };
    m.fx.push((id, kind));
}

fn control_of(it: &Interp, conn: ObjId) -> Option<ObjId> {
    conn::state(it).0.borrow().control.get(&conn).copied()
}

fn put_new_ghost(w: &mut Wr, it: &Interp, id: ObjId, host_now: u64) {
    let o = &it.objects[&id];
    let class = o.class.to_string();
    w.u32(id);
    w.str(&class);
    put_fields(w, it, id);
    put_move(w, &move_of(it, id));
    put_props(w, &props_of(it, id, class.eq_ignore_ascii_case("ball")), host_now);
}

fn host_sync_peer(it: &Interp, peer: u32, full_snapshot: bool) {
    let m = mp(it);
    let now = it.sim_time;
    let (conn, ghosting) = match m.0.borrow().peers.get(&peer) {
        Some(p) => (p.conn, p.ghosting),
        None => return,
    };
    if !ghosting {
        return;
    }
    let control = control_of(it, conn);
    // ---- who should exist on this client
    let mut want: Vec<ObjId> = it
        .objects
        .iter()
        .filter(|(id, o)| !o.datablock && !is_ghost(**id) && {
            let c = o.class.to_ascii_lowercase();
            ghostable(&c) || (is_camera(&c) && Some(**id) == control)
        })
        .map(|(i, _)| *i)
        .collect();
    want.sort_unstable();
    let mut out: Vec<Out> = Vec::new();
    let mut inner = m.0.borrow_mut();
    let mut seq = inner.move_seq;
    let check_fields = full_snapshot || now >= inner.last_fields + FIELD_CHECK_EVERY_MS;
    let send_full = full_snapshot || now >= inner.last_full + FULL_EVERY_MS;
    let Some(hp) = inner.peers.get_mut(&peer) else { return };

    // new
    let mut news = Wr(Vec::new());
    let mut n_new = 0u16;
    let mut late_fx: Vec<ObjId> = Vec::new();
    let flush_new = |news: &mut Wr, n: &mut u16, out: &mut Vec<Out>| {
        if *n > 0 {
            let mut m = Wr::new(S_GHOSTS_NEW);
            m.u16(*n);
            m.0.extend_from_slice(&news.0);
            out.push(Out { peer, reliable: true, data: m.0 });
            news.0.clear();
            *n = 0;
        }
    };
    let have: HashSet<ObjId> = hp.ghosts.keys().copied().collect();
    for &id in &want {
        if have.contains(&id) {
            continue;
        }
        put_new_ghost(&mut news, it, id, now);
        n_new += 1;
        if crate::particles::ambient_on(it, id) {
            late_fx.push(id);
        }
        let is_ball = class_lc(it, id) == "ball";
        hp.ghosts.insert(id, GhostRec { fields_hash: fields_hash(it, id), mv: move_of(it, id), props: props_of(it, id, is_ball), moved: false });
        if news.len() > 30_000 {
            flush_new(&mut news, &mut n_new, &mut out);
        }
    }
    flush_new(&mut news, &mut n_new, &mut out);
    for id in late_fx {
        let mut w = Wr::new(S_FX);
        w.u32(id);
        w.u8(FX_AMBIENT_ON);
        out.push(Out { peer, reliable: true, data: w.0 });
    }
    // gone
    let want_set: HashSet<ObjId> = want.iter().copied().collect();
    let gone: Vec<ObjId> = hp.ghosts.keys().copied().filter(|i| !want_set.contains(i)).collect();
    if !gone.is_empty() {
        for chunk in gone.chunks(200) {
            let mut w = Wr::new(S_GHOSTS_DEL);
            w.u16(chunk.len() as u16);
            for id in chunk {
                w.u32(*id);
                hp.ghosts.remove(id);
            }
            out.push(Out { peer, reliable: true, data: w.0 });
        }
    }
    // changes
    let mut moves: Vec<(ObjId, MoveRec)> = Vec::new();
    let mut fulls: Vec<(ObjId, MoveRec)> = Vec::new();
    for &id in &want {
        let Some(rec) = hp.ghosts.get_mut(&id) else { continue };
        let is_ball = class_lc(it, id) == "ball";
        if check_fields && have.contains(&id) {
            let h = fields_hash(it, id);
            if h != rec.fields_hash {
                rec.fields_hash = h;
                let mut w = Wr::new(S_FIELDS);
                w.u32(id);
                put_fields(&mut w, it, id);
                out.push(Out { peer, reliable: true, data: w.0 });
            }
        }
        let props = props_of(it, id, is_ball);
        if props != rec.props {
            let mut w = Wr::new(S_PROPS);
            w.u32(id);
            put_props(&mut w, &props, now);
            out.push(Out { peer, reliable: true, data: w.0 });
            rec.props = props;
        }
        if have.contains(&id) {
            let mv = move_of(it, id);
            if mv != rec.mv {
                rec.mv = mv.clone();
                rec.moved = true;
                moves.push((id, mv));
            } else if send_full && rec.moved {
                fulls.push((id, mv));
            }
        }
    }
    // transforms: datagrams, every tick
    // a datagram holds at most MAX_DATAGRAM_MOVES records and stays under what the transport carries (a ball's record is ~160 bytes)
    let mut at = 0;
    while at < moves.len() {
        let mut body = Wr(Vec::new());
        let mut n = 0usize;
        while at + n < moves.len() && n < MAX_DATAGRAM_MOVES {
            let (id, mv) = &moves[at + n];
            let mut rec = Wr(Vec::new());
            rec.u32(*id);
            put_move(&mut rec, mv);
            if n > 0 && body.0.len() + rec.0.len() > DATAGRAM_MOVES_BYTES {
                break;
            }
            body.0.extend_from_slice(&rec.0);
            n += 1;
        }
        at += n;
        seq = seq.wrapping_add(1);
        let mut w = Wr::new(S_MOVES);
        w.u32(seq);
        w.u32(now as u32);
        w.u8(n as u8);
        w.0.extend_from_slice(&body.0);
        out.push(Out { peer, reliable: false, data: w.0 });
    }
    // ... and in full on the reliable stream every half second, for what a lost datagram left behind
    if send_full {
        let all: Vec<(ObjId, MoveRec)> = want.iter().filter(|i| hp.ghosts.get(i).map_or(false, |g| g.moved)).map(|i| (*i, hp.ghosts[i].mv.clone())).collect();
        // with nothing moving there is nothing to repair, but the message also carries the host's clock (a storm's
        // strikes are timed from it), so an empty one still goes
        let empty: [(ObjId, MoveRec); 0] = [];
        let chunks: Vec<&[(ObjId, MoveRec)]> = if all.is_empty() { vec![&empty[..]] } else { all.chunks(40).collect() };
        for chunk in chunks {
            let mut w = Wr::new(S_MOVES_FULL);
            w.u32(now as u32);
            w.u16(chunk.len() as u16);
            for (id, mv) in chunk {
                w.u32(*id);
                put_move(&mut w, mv);
            }
            out.push(Out { peer, reliable: true, data: w.0 });
        }
    }
    let _ = fulls;
    // ---- the view
    if control != hp.control_sent {
        let mut w = Wr::new(S_CONTROL);
        w.u32(control.unwrap_or(0));
        out.push(Out { peer, reliable: true, data: w.0 });
        hp.control_sent = control;
        hp.cam_sent = None;
        hp.cam_ref = None;
    }
    // which ball is this player's: the client may predict it (`predict`)
    let own = it.find_object(&it.get_field(hp.conn, "Ball")).filter(|b| is_ball_class(it, *b));
    if own != hp.own_sent {
        let mut w = Wr::new(S_OWNBALL);
        w.u32(own.unwrap_or(0));
        out.push(Out { peer, reliable: true, data: w.0 });
        hp.own_sent = own;
    }
    if let Some(cam) = control {
        let b = objs(it);
        let mut b = b.0.borrow_mut();
        if let Some(c) = b.cams.get_mut(&cam) {
            // a script pointed the camera: the client has to follow, and its older aim is void
            if let Some(r) = hp.cam_ref {
                if (c.yaw - r.0).abs() > 1e-5 || (c.pitch - r.1).abs() > 1e-5 {
                    hp.epoch = hp.epoch.wrapping_add(1);
                    hp.aim = (c.yaw, c.pitch);
                    let mut w = Wr::new(S_CAM_FORCE);
                    w.u32(hp.epoch);
                    w.f32(c.yaw);
                    w.f32(c.pitch);
                    out.push(Out { peer, reliable: true, data: w.0 });
                }
            } else {
                hp.aim = (c.yaw, c.pitch);
            }
            // the client's aim
            c.yaw = hp.aim.0;
            c.pitch = hp.aim.1;
            hp.cam_ref = Some(hp.aim);
        }
        drop(b);
        if let Some(rec) = cam_rec(it, cam) {
            if hp.cam_sent.as_ref() != Some(&rec) {
                let o = objs(it);
                let (yaw, pitch) = o.0.borrow().cams.get(&cam).map(|c| (c.yaw, c.pitch)).unwrap_or((0.0, 0.0));
                let mut w = Wr::new(S_CAM);
                w.u32(cam);
                w.u32(hp.epoch);
                w.u8(rec.mode);
                put_v3(&mut w, rec.pos);
                w.u32(rec.target);
                w.u32(rec.look_at);
                put_xf(&mut w, &rec.orbit_offset);
                w.f32(rec.min_dist);
                w.f32(rec.max_dist);
                w.f32(rec.dist);
                w.f32(yaw);
                w.f32(pitch);
                out.push(Out { peer, reliable: true, data: w.0 });
                hp.cam_sent = Some(rec);
            }
        }
    }
    if check_fields {
        inner.last_fields = now;
    }
    if send_full {
        inner.last_full = now;
    }
    inner.move_seq = seq;
    inner.out.extend(out);
}

/// A reliable message from a client.
/// `ORBZ_NETLOG=1` prints the commands that cross the wire (a debugging aid).
fn netlog() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("ORBZ_NETLOG").is_some())
}

pub fn host_receive(it: &mut Interp, peer: u32, data: &[u8], reliable: bool) {
    let mut r = Rd::new(data);
    let Some(kind) = r.u8() else { return };
    let conn = match mp(it).0.borrow().peers.get(&peer) {
        Some(p) => p.conn,
        None => return,
    };
    match kind {
        C_AIM if !reliable => {
            let (Some(seq), Some(epoch), Some(yaw), Some(pitch)) = (r.u32(), r.u32(), r.f32(), r.f32()) else { return };
            apply_aim(it, peer, seq, epoch, yaw, pitch);
        }
        C_CMD => {
            let (Some(epoch), Some(yaw), Some(pitch)) = (r.u32(), r.f32(), r.f32()) else { return };
            // the aim that goes with the command: apply it before the command runs
            apply_aim(it, peer, u32::MAX, epoch, yaw, pitch);
            let Some(tag) = r.str() else { return };
            let Some(n) = r.u8() else { return };
            if tag.is_empty() || tag.len() > 64 || !tag.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') || n as usize > MAX_CMD_ARGS {
                return;
            }
            let mut args = vec![Value::from(conn as f64)];
            for _ in 0..n {
                let Some(a) = r.str() else { return };
                if a.len() > MAX_ARG_LEN + 1 {
                    return;
                }
                args.push(dec_arg(it, a));
            }
            // a client that floods commands is dropped
            let ok = {
                let m = mp(it);
                let mut m = m.0.borrow_mut();
                match m.peers.get_mut(&peer) {
                    Some(p) => {
                        let dt = it.sim_time.saturating_sub(p.tokens_at) as f64 / 1000.0;
                        p.tokens = (p.tokens + dt * CMDS_PER_SECOND).min(CMDS_PER_SECOND);
                        p.tokens_at = it.sim_time;
                        p.tokens -= 1.0;
                        p.tokens >= 0.0
                    }
                    None => false,
                }
            };
            if !ok {
                let m = mp(it);
                m.0.borrow_mut().to_close.push((peer, 3));
                return;
            }
            if netlog() {
                eprintln!("[net] host got serverCmd{} from peer {} ({} args)", tag, peer, n);
            }
            it.schedule(0, None, &format!("serverCmd{}", tag), args);
        }
        _ => {}
    }
}

fn apply_aim(it: &Interp, peer: u32, seq: u32, epoch: u32, yaw: f32, pitch: f32) {
    if !yaw.is_finite() || !pitch.is_finite() {
        return;
    }
    let m = mp(it);
    let mut m = m.0.borrow_mut();
    let Some(p) = m.peers.get_mut(&peer) else { return };
    if epoch != p.epoch {
        return; // aimed before it heard the host turn the camera
    }
    if seq != u32::MAX {
        // a late datagram: older than one already applied
        if (seq.wrapping_sub(p.last_aim_seq) as i32) <= 0 && p.last_aim_seq != 0 {
            return;
        }
        p.last_aim_seq = seq;
    }
    p.aim = (yaw, pitch.clamp(-1.5, 1.5));
    if let Some(cam) = conn::state(it).0.borrow().control.get(&p.conn).copied() {
        let o = objs(it);
        let mut b = o.0.borrow_mut();
        if let Some(c) = b.cams.get_mut(&cam) {
            c.yaw = p.aim.0;
            c.pitch = p.aim.1;
            p.cam_ref = Some(p.aim);
        }
    }
}

// ------------------------------------------------------------------------------------------------------ client
pub fn is_client(it: &Interp) -> bool {
    try_mp(it).is_some_and(|m| m.0.borrow().client.is_some())
}

/// The hello a client sends with its handshake: what `connect(address, password, name, id, rank)` carried, and the
/// master's join `ticket` when it brokered the connection (empty otherwise). A host that can check the ticket takes the
/// account from it; the id and rank here are only the client's claim.
pub fn hello_message(password: &str, name: &str, id: &str, rank: &str, ticket: &str) -> Vec<u8> {
    let mut w = Wr(Vec::new());
    w.u32(PROTOCOL);
    w.str(name);
    w.str(password);
    w.str(id);
    w.str(rank);
    w.str(ticket);
    w.0
}

/// The host accepted us: from now on this interpreter shows the game the host runs.
fn client_accepted(it: &mut Interp) {
    if let Some(old) = it.find_object_str("ServerConnection") {
        it.delete_object(old);
    }
    let conn = it.create_object("GameConnection", Some("ServerConnection"), false);
    it.set_field(conn, "address", "remote");
    {
        let m = mp(it);
        m.0.borrow_mut().client = Some(ClientSide {
            server_conn: conn,
            control: None,
            ghosts: HashSet::new(),
            last_move_at: it.sim_time,
            move_phase: None,
            last_move_seq: 0,
            aim_sent: (f32::NAN, f32::NAN),
            aim_sent_at: 0,
            aim_seq: 0,
            epoch: 0,
            closing: false,
            host_time: 0,
            host_time_at: 0,
        });
    }
    it.call_method_opt(conn, "onconnectionaccepted", &[]);
}

pub fn client_server_conn(it: &Interp) -> Option<ObjId> {
    mp(it).0.borrow().client.as_ref().map(|c| c.server_conn)
}

/// `disconnect()` on a client: ask the transport to hang up and forget the remote world.
pub fn client_disconnect(it: &mut Interp) {
    mp(it).0.borrow_mut().close_link = true;
    client_left(it);
}

/// One of the client's own physics ticks, for the ball it predicts (a no-op when it predicts none).
pub fn predict_step(it: &mut Interp) {
    predict::step(it);
}

/// Leaves the remote game: the ghosts go, and this interpreter is its own server again.
pub fn client_left(it: &mut Interp) {
    predict::reset(it);
    let ghosts: Vec<ObjId> = match mp(it).0.borrow_mut().client.take() {
        Some(c) => c.ghosts.into_iter().collect(),
        None => return,
    };
    for g in ghosts {
        drop_ghost(it, g);
    }
}

fn drop_ghost(it: &mut Interp, gid: ObjId) {
    it.remove_object_quietly(gid);
    let o = objs(it);
    let mut b = o.0.borrow_mut();
    b.xf.remove(&gid);
    b.cams.remove(&gid);
    b.hidden.remove(&gid);
    b.prev_pos.remove(&gid);
    b.fades.remove(&gid);
    b.spin.remove(&gid);
    b.born.remove(&gid);
    b.skins.remove(&gid);
    b.pred.remove(&gid);
    b.prev2_pos.remove(&gid);
    b.launch.remove(&gid);
    b.dg_at.remove(&gid);
}

/// `commandToServer` from a remote client.
pub fn client_command(it: &Interp, tag: &str, args: &[Value]) {
    if tag.eq_ignore_ascii_case("shootBall") {
        predict::on_shot(it, args);
    }
    let m = mp(it);
    let mut m = m.0.borrow_mut();
    let Some(c) = m.client.as_ref() else { return };
    let aim = control_aim(it, c).unwrap_or((0.0, 0.0));
    let mut w = Wr::new(C_CMD);
    w.u32(c.epoch);
    w.f32(aim.0);
    w.f32(aim.1);
    w.str(tag);
    w.u8(args.len().min(MAX_CMD_ARGS) as u8);
    for a in args.iter().take(MAX_CMD_ARGS) {
        w.str(&enc_arg(it, a));
    }
    m.out.push(Out { peer: 0, reliable: true, data: w.0 });
}

fn control_aim(it: &Interp, c: &ClientSide) -> Option<(f32, f32)> {
    let cam = c.control?;
    objs(it).0.borrow().cams.get(&cam).map(|c| (c.yaw, c.pitch))
}

/// Once per frame on a client: tell the host where we are looking, and time the ghosts' interpolation.
pub fn client_tick(it: &mut Interp) {
    let now = it.sim_time;
    let m = mp(it);
    let mut m = m.0.borrow_mut();
    let Some(c) = m.client.as_mut() else { return };
    predict::frame(it);
    // drawn `VIEW_DELAY_TICKS` behind the newest datagram, between samples that are already here (see `objs::ObjsInner::buffered`)
    let ph = c.move_phase.map(|(ph, _, _)| ph).unwrap_or(c.last_move_at as f64);
    let frac = ((now as f64 - ph) / ball::TICK_MS as f64 + 2.0 - crate::objs::VIEW_DELAY_TICKS as f64).clamp(0.0, 2.0) as f32;
    {
        let o = objs(it);
        let mut o = o.0.borrow_mut();
        o.tick_frac = frac;
        o.buffered = true;
    }
    let Some(aim) = control_aim(it, c) else { return };
    let changed = aim != c.aim_sent && !(aim.0.is_nan() || aim.1.is_nan());
    if (changed && now >= c.aim_sent_at + AIM_EVERY_MS) || now >= c.aim_sent_at + AIM_REFRESH_MS {
        c.aim_sent = aim;
        c.aim_sent_at = now;
        c.aim_seq = c.aim_seq.wrapping_add(1).max(1);
        let mut w = Wr::new(C_AIM);
        w.u32(c.aim_seq);
        w.u32(c.epoch);
        w.f32(aim.0);
        w.f32(aim.1);
        let (seq, data) = (c.aim_seq, w.0);
        let _ = seq;
        m.out.push(Out { peer: 0, reliable: false, data });
    }
}

/// The ghost the local player's camera follows (their own ball), if any.
pub fn client_view_target(it: &Interp) -> Option<ObjId> {
    let m = mp(it);
    let m = m.0.borrow();
    let cam = m.client.as_ref()?.control?;
    objs(it).0.borrow().cams.get(&cam).and_then(|c| c.target)
}

/// The camera object the local player sees through, on a client.
pub fn client_view(it: &Interp) -> Option<ObjId> {
    mp(it).0.borrow().client.as_ref().and_then(|c| c.control)
}

/// A message from the host.
pub fn client_receive(it: &mut Interp, data: &[u8], reliable: bool) {
    let mut r = Rd::new(data);
    let Some(kind) = r.u8() else { return };
    let connected = is_client(it);
    match kind {
        S_ACCEPT => {
            if !connected && r.u32() == Some(PROTOCOL) {
                client_accepted(it);
            }
        }
        S_REJECT => {
            if !connected {
                let code = r.str().unwrap_or_default();
                it.schedule(0, None, "onConnectRequestRejected", vec![Value::from(code)]);
            }
        }
        _ if !connected => {}
        S_CMD => {
            let Some(tag) = r.str() else { return };
            let Some(n) = r.u8() else { return };
            if tag.len() > 64 || !tag.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') || n as usize > MAX_CMD_ARGS {
                return;
            }
            let mut args = Vec::new();
            for _ in 0..n {
                let Some(a) = r.str() else { return };
                args.push(dec_arg(it, a));
            }
            if netlog() {
                eprintln!("[net] client got clientCmd{} ({} args)", tag, n);
            }
            it.schedule(0, None, &format!("clientCmd{}", tag), args);
        }
        S_COURSE => {
            let Some(bad) = course_mismatches(it, &mut r) else { return };
            if !bad.is_empty() {
                let msg = course_problem_text(&bad);
                client_left(it);
                mp(it).0.borrow_mut().close_link = true;
                it.schedule(0, None, "disconnectedCleanup", vec![]);
                it.schedule(0, None, "showConnectionMessage", vec![Value::from(msg), Value::from("loadMainMenu(true);")]);
            }
        }
        S_DATABLOCKS => apply_datablocks(it, &mut r),
        S_GHOSTS_NEW => apply_ghosts_new(it, &mut r),
        S_GHOSTS_DEL => {
            let Some(n) = r.u16() else { return };
            for _ in 0..n {
                let Some(id) = r.u32() else { return };
                if id >= GHOST_BASE {
                    continue;
                }
                let gid = ghost_id(id);
                if let Some(c) = mp(it).0.borrow_mut().client.as_mut() {
                    c.ghosts.remove(&gid);
                }
                drop_ghost(it, gid);
            }
        }
        S_FIELDS => {
            let (Some(id), Some(f)) = (r.u32(), get_fields(&mut r)) else { return };
            if id < GHOST_BASE {
                set_fields(it, ghost_id(id), f);
            }
        }
        S_PROPS => {
            let (Some(id), Some(p)) = (r.u32(), get_props(&mut r)) else { return };
            if id < GHOST_BASE {
                apply_props(it, ghost_id(id), p);
            }
        }
        S_MOVES_FULL => {
            let (Some(host_time), Some(n)) = (r.u32(), r.u16()) else { return };
            note_host_time(it, host_time as u64);
            for _ in 0..n {
                let (Some(id), Some(mv)) = (r.u32(), get_move(&mut r)) else { return };
                if id < GHOST_BASE {
                    apply_move(it, ghost_id(id), &mv, false);
                }
            }
        }
        S_MOVES => {
            let (Some(seq), Some(host_time), Some(n)) = (r.u32(), r.u32(), r.u8()) else { return };
            let mut recs = Vec::with_capacity(n as usize);
            for _ in 0..n {
                let (Some(id), Some(mv)) = (r.u32(), get_move(&mut r)) else { break };
                recs.push((id, mv));
            }
            {
                let m = mp(it);
                let mut m = m.0.borrow_mut();
                let Some(c) = m.client.as_mut() else { return };
                if c.last_move_seq != 0 && (seq.wrapping_sub(c.last_move_seq) as i32) <= 0 {
                    return; // reordered: an older picture
                }
                c.last_move_seq = seq;
                c.last_move_at = it.sim_time;
                // A datagram of pure placements (a ball put somewhere by a script: no motion in it) is not one of the host's
                // physics ticks: it must not move the tick clock, or every shot would start with the clock a fraction of a
                // tick out (the ball is put at the aiming camera a moment before the tick that launches it) and take
                // seconds to recover. It still takes a number, which is passed over.
                if recs.iter().any(|(_, mv)| mv.prev.is_some()) || recs.is_empty() {
                    c.move_phase = Some(advance_phase(c.move_phase, it.sim_time as f64, host_time, seq));
                } else if let Some(ph) = c.move_phase.as_mut() {
                    ph.2 = seq;
                }
            }
            note_host_time(it, host_time as u64);
            for (id, mv) in recs {
                if id < GHOST_BASE {
                    apply_move(it, ghost_id(id), &mv, true);
                }
            }
        }
        S_CONTROL => {
            let Some(id) = r.u32() else { return };
            let gid = if id == 0 { None } else { Some(ghost_id(id)) };
            let conn = {
                let m = mp(it);
                let mut m = m.0.borrow_mut();
                let Some(c) = m.client.as_mut() else { return };
                c.control = gid;
                c.aim_sent = (f32::NAN, f32::NAN);
                c.server_conn
            };
            it.schedule(1, Some(conn), "initialControlSet", Vec::new());
        }
        S_OWNBALL => {
            let Some(id) = r.u32() else { return };
            predict::set_own(it, if id == 0 || id >= GHOST_BASE { None } else { Some(ghost_id(id)) });
        }
        S_CAM => apply_cam(it, &mut r),
        S_CAM_FORCE => {
            let (Some(epoch), Some(yaw), Some(pitch)) = (r.u32(), r.f32(), r.f32()) else { return };
            let m = mp(it);
            let mut m = m.0.borrow_mut();
            let Some(c) = m.client.as_mut() else { return };
            c.epoch = epoch;
            c.aim_sent = (f32::NAN, f32::NAN);
            if let Some(cam) = c.control {
                let o = objs(it);
                let mut b = o.0.borrow_mut();
                if let Some(cc) = b.cams.get_mut(&cam) {
                    cc.yaw = yaw;
                    cc.pitch = pitch;
                }
            }
        }
        S_SOUND => {
            let Some(kind) = r.u8() else { return };
            match kind {
                SND_PLAY_ON | SND_STOP_ON => {
                    let (Some(id), Some(slot)) = (r.u32(), r.u8()) else { return };
                    if id >= GHOST_BASE {
                        return;
                    }
                    let gid = ghost_id(id);
                    if !it.objects.contains_key(&gid) {
                        return;
                    }
                    if kind == SND_STOP_ON {
                        crate::audio::stop_on(it, gid, slot as i8 as i64);
                    } else if let Some(name) = r.str() {
                        crate::audio::play_on(it, gid, slot as i8 as i64, Some(&Value::from(name.as_str())));
                    }
                }
                SND_PLAY_2D => {
                    if let Some(name) = r.str() {
                        if !sound_is_stale(it, r.u32()) {
                            crate::audio::play_here(it, &Value::from(name.as_str()), None);
                        }
                    }
                }
                SND_PLAY_3D => {
                    let Some(name) = r.str() else { return };
                    let (Some(x), Some(y), Some(z)) = (r.f32(), r.f32(), r.f32()) else { return };
                    if !sound_is_stale(it, r.u32()) {
                        crate::audio::play_here(it, &Value::from(name.as_str()), Some([x, y, z]));
                    }
                }
                _ => {}
            }
        }
        S_FX => {
            let (Some(id), Some(kind)) = (r.u32(), r.u8()) else { return };
            if id >= GHOST_BASE {
                return;
            }
            let gid = ghost_id(id);
            match kind {
                FX_AMBIENT_ON => crate::particles::set_ambient(it, gid, true),
                FX_AMBIENT_OFF => crate::particles::set_ambient(it, gid, false),
                FX_HIT_ON => crate::particles::hit_emitter(it, gid, true),
                FX_HIT_OFF => crate::particles::hit_emitter(it, gid, false),
                _ => {}
            }
        }
        _ => {}
    }
    let _ = reliable;
}

/// The host's physics ticks are 32 ms apart, but their datagrams arrive when the host's frame happened to end and when this
/// client's frame happened to read them, so arrival times wander by a frame or two. Drawing each tick from its own arrival
/// time makes the ball speed up and stall by that much (visible as jitter even when both run on one PC). This keeps a clock
/// that advances by whole ticks and follows the arrivals only slowly. `phase` is the previous estimate, `arrival` the time the
/// datagram was read; returns the new estimate. A datagram of the same tick (a second chunk) changes nothing; after a long gap
/// (ball at rest, lost packets, a stall) the clock restarts at the arrival.
pub fn advance_phase(phase: Option<(f64, u32, u32)>, arrival: f64, host_time: u32, seq: u32) -> (f64, u32, u32) {
    let tick = ball::TICK_MS as f64;
    let Some((ph, last_ht, last_seq)) = phase else { return (arrival, host_time, seq) };
    if host_time == last_ht {
        return (ph, last_ht, seq); // another chunk of the same tick
    }
    // the datagrams are numbered, one for each tick (a lost one leaves a gap), so the ticks since the last read are known
    // exactly; the host stamps them with its frame time, which is not a multiple of the tick and tells nothing more
    let k = seq.wrapping_sub(last_seq) as i32;
    if k < 1 || k > 6 || (arrival - ph) > 400.0 {
        return (arrival, host_time, seq);
    }
    let expected = ph + k as f64 * tick;
    (expected + 0.08 * (arrival - expected), host_time, seq)
}

/// Whether a sound the host made at `made` (its clock, ms) is too old to play now. A client that has not yet learnt the host's
/// clock plays everything.
fn sound_is_stale(it: &Interp, made: Option<u32>) -> bool {
    let Some(made) = made else { return false };
    let known = try_mp(it).is_some_and(|m| m.0.borrow().client.as_ref().is_some_and(|c| c.host_time_at != 0));
    if !known {
        return false;
    }
    let now = world_time(it) as u32;
    // the difference as a signed 32-bit number, so a wrap of the clock does not matter
    (now.wrapping_sub(made) as i32) as i64 > SOUND_STALE_MS as i64
}

/// The clock the host's scenery runs on (a storm's strikes): the host's own simulation time, as a client estimates it from the
/// ticks it receives, and this machine's time where there is no host.
pub fn world_time(it: &Interp) -> u64 {
    if let Some(m) = try_mp(it) {
        if let Some(c) = m.0.borrow().client.as_ref() {
            if c.host_time_at != 0 {
                return c.host_time + it.sim_time.saturating_sub(c.host_time_at);
            }
        }
    }
    it.sim_time
}

fn note_host_time(it: &Interp, host_time: u64) {
    if let Some(c) = mp(it).0.borrow_mut().client.as_mut() {
        c.host_time = host_time;
        c.host_time_at = it.sim_time;
    }
}

fn apply_datablocks(it: &mut Interp, r: &mut Rd) {
    let Some(n) = r.u16() else { return };
    for _ in 0..n {
        let (Some(class), Some(name), Some(fields)) = (r.str(), r.str(), get_fields(r)) else { return };
        // a datablock is a `...Data` class with a plain name; what else a host names is not made on this machine
        if name.is_empty() || name.len() > 64 || class.len() > 64 || !class.to_ascii_lowercase().ends_with("data") || it.objects.len() >= MAX_OBJECTS {
            continue;
        }
        let id = match it.find_object_str(&name) {
            Some(i) if it.objects.get(&i).map_or(false, |o| o.datablock) => i,
            Some(_) => continue, // something else already has that name
            None => it.create_object(&class, Some(&name), true),
        };
        for (k, v) in fields {
            it.set_field(id, &k, v.as_str());
        }
    }
}

fn set_fields(it: &mut Interp, gid: ObjId, fields: Vec<(String, String)>) {
    if !it.objects.contains_key(&gid) {
        return;
    }
    // what the host no longer has is removed
    let keep: HashSet<String> = fields.iter().map(|(k, _)| k.to_ascii_lowercase()).collect();
    if let Some(o) = it.objects.get_mut(&gid) {
        o.fields.retain(|k, _| keep.contains(k));
    }
    for (k, v) in fields {
        it.set_field(gid, &k, v.as_str());
    }
}

fn apply_ghosts_new(it: &mut Interp, r: &mut Rd) {
    let Some(n) = r.u16() else { return };
    for _ in 0..n {
        let (Some(id), Some(class), Some(fields), Some(mv)) = (r.u32(), r.str(), get_fields(r), get_move(r)) else { return };
        let Some(props) = get_props(r) else { return };
        if id >= GHOST_BASE || class.is_empty() || class.len() > 64 {
            continue;
        }
        // only what the game draws or listens to: a host cannot have this machine make a script's own classes
        let lc = class.to_ascii_lowercase();
        if !(ghostable(&lc) || is_camera(&lc)) || it.objects.len() >= MAX_OBJECTS {
            continue;
        }
        let gid = ghost_id(id);
        if it.objects.contains_key(&gid) {
            drop_ghost(it, gid);
        }
        if it.create_object_with_id(gid, &class, None, false).is_none() {
            continue;
        }
        set_fields(it, gid, fields);
        if let Some(c) = mp(it).0.borrow_mut().client.as_mut() {
            c.ghosts.insert(gid);
        }
        apply_move(it, gid, &mv, false);
        apply_props(it, gid, props);
    }
}

fn apply_move(it: &mut Interp, gid: ObjId, mv: &MoveRec, interpolate: bool) {
    if !it.objects.contains_key(&gid) {
        return;
    }
    // a ghost ball has no physics here, but its trail, dust and splash (particles) read its velocity and flags
    if let Some(br) = mv.ball {
        let predicted = objs(it).0.borrow().pred.get(&gid).is_some_and(|p| p.sim);
        if !predicted {
            ball::with_state(it, gid, |b| {
                b.vel = br.vel;
                b.frozen = br.flags & 1 != 0;
                b.stopped = br.flags & 32 != 0;
                b.under_water = br.flags & 128 != 0;
            });
        }
    }
    if predict::on_snapshot(it, gid, mv) {
        return;
    }
    apply_move_raw(it, gid, mv, interpolate);
}

fn apply_move_raw(it: &mut Interp, gid: ObjId, mv: &MoveRec, interpolate: bool) {
    let o = objs(it);
    let mut b = o.0.borrow_mut();
    // the sample before `prev`: the old `prev` when this datagram continues straight on from the old position (the next tick)
    let old_cur = b.xf.get(&gid).map(|x| x.p);
    let old_prev = b.prev_pos.get(&gid).copied();
    if interpolate {
        b.dg_at.insert(gid, it.sim_time);
    } else if b.dg_at.get(&gid).is_some_and(|t| it.sim_time.saturating_sub(*t) < FULL_REPAIR_AFTER_MS) {
        return; // the datagrams are getting through: this snapshot is older than what the ghost already shows
    }
    // the game puts a ball up at its aiming camera just before launching it: show that as the ball rising, not snapping
    if mv.ball.is_some() && mv.prev.is_none() && interpolate {
        match old_cur {
            Some(from) if crate::objs::is_launch_lift(from, mv.xf.p) => {
                let now = it.sim_time;
                b.launch.insert(gid, (mv.xf.p - from, now));
            }
            _ => {
                b.launch.remove(&gid);
            }
        }
    }
    b.xf.insert(gid, mv.xf);
    if let Some(br) = mv.ball.filter(|_| interpolate && mv.prev.is_some()) {
        b.ball_ev.entry(gid).or_default().push(br.events);
    }
    match mv.prev {
        Some(p) if interpolate => {
            let continues = old_cur.is_some_and(|c| (c - p).len() < 1e-3);
            match (continues, old_prev) {
                (true, Some(op)) => b.prev2_pos.insert(gid, op),
                _ => b.prev2_pos.insert(gid, p),
            };
            b.prev_pos.insert(gid, p);
        }
        _ => {
            b.prev_pos.remove(&gid);
            b.prev2_pos.remove(&gid);
        }
    }
    match mv.spin {
        Some(s) => {
            b.spin.insert(gid, Spin { prev: s.prev, cur: s.cur, omega: s.omega });
        }
        None => {
            b.spin.remove(&gid);
        }
    }
}

fn apply_props(it: &mut Interp, gid: ObjId, p: PropsIn) {
    if !it.objects.contains_key(&gid) {
        return;
    }
    let now = it.sim_time;
    {
        let o = objs(it);
        let mut b = o.0.borrow_mut();
        if p.hidden {
            b.hidden.insert(gid);
        } else {
            b.hidden.remove(&gid);
        }
        match p.fade {
            Some((age, delay, time, out)) => {
                b.fades.insert(gid, Fade { start: (now as i64 - age).max(0) as u64, delay, time, out });
            }
            None => {
                b.fades.remove(&gid);
            }
        }
        match p.skin {
            Some(s) => {
                b.skins.insert(gid, s);
            }
            None => {
                b.skins.remove(&gid);
            }
        }
    }
    if it.objects.get(&gid).map_or(false, |o| o.class.eq_ignore_ascii_case("ball")) {
        ball::with_state(it, gid, |s| s.shape_name = p.name.clone());
    }
}

fn apply_cam(it: &mut Interp, r: &mut Rd) {
    let (Some(id), Some(epoch), Some(mode), Some(pos)) = (r.u32(), r.u32(), r.u8(), get_v3(r)) else { return };
    let (Some(target), Some(look_at), Some(off)) = (r.u32(), r.u32(), get_xf(r)) else { return };
    let (Some(min_dist), Some(max_dist), Some(dist), Some(yaw), Some(pitch)) = (r.f32(), r.f32(), r.f32(), r.f32(), r.f32()) else { return };
    if id >= GHOST_BASE {
        return;
    }
    let gid = ghost_id(id);
    let first = {
        let o = objs(it);
        let mut b = o.0.borrow_mut();
        let first = !b.cams.contains_key(&gid);
        let c = b.cams.entry(gid).or_default();
        c.mode = match mode {
            1 => CamMode::Orbit,
            2 => CamMode::LookAt,
            _ => CamMode::Fly,
        };
        c.pos = pos;
        c.target = if target == 0 { None } else { Some(ghost_id(target)) };
        c.look_at = if look_at == 0 { None } else { Some(ghost_id(look_at)) };
        c.orbit_offset = off;
        c.min_dist = min_dist;
        c.max_dist = max_dist;
        c.dist = dist;
        // the direction is the player's own, except when the host has just set it or we have never had one
        let m = mp(it);
        let mut m = m.0.borrow_mut();
        let epoch_new = m.client.as_ref().map_or(false, |cl| cl.epoch != epoch);
        if first || epoch_new {
            c.yaw = yaw;
            c.pitch = pitch;
        }
        if let Some(cl) = m.client.as_mut() {
            cl.epoch = epoch;
        }
        first
    };
    let _ = first;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ball rolling at constant speed, drawn by a client whose frames beat against the host's: the host sends one datagram for
    /// each 32 ms tick at the end of the frame that ran it, the client reads it in its first frame after. The drawn speed should
    /// stay constant; `dev` is how far, relative, the per-frame step wanders.
    fn simulate(smooth: bool, seed0: u32) -> f64 {
        let mut seed = seed0;
        let mut rnd = |lo: f64, hi: f64| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            lo + (hi - lo) * ((seed >> 8) as f64 / (1u32 << 24) as f64)
        };
        // host: frames of 14..20 ms; a tick runs when 32 ms are due, the datagram leaves at that frame's end
        let mut sends: Vec<(f64, u32, f64, u32)> = Vec::new(); // (send time, host stamp, position at the tick = tick number, seq)
        let (mut t, mut due, mut k) = (0.0, 32.0, 0u32);
        while t < 4000.0 {
            t += rnd(14.0, 20.0);
            while t >= due {
                k += 1;
                due += 32.0;
                sends.push((t, t as u32, k as f64, k));
            }
        }
        // client: frames of 14..20 ms; datagrams arrive 0.3 ms after they were sent and are read at the next frame
        let (mut ct, mut next) = (0.0, 0usize);
        let (mut phase, mut last_at, mut p0, mut prev, mut cur) = (None, 0.0, 0.0, 0.0, 0.0);
        let mut drawn: Vec<(f64, f64)> = Vec::new();
        while ct < 4000.0 {
            ct += rnd(14.0, 20.0);
            while next < sends.len() && sends[next].0 + 0.3 <= ct {
                let (_, ht, pos, sq) = sends[next];
                p0 = prev;
                prev = cur;
                cur = pos;
                last_at = ct;
                phase = Some(advance_phase(phase, ct, ht, sq));
                next += 1;
            }
            let pos = match (smooth, phase) {
                (true, Some((ph, _, _))) => {
                    let raw = (ct - ph) / 32.0 + 2.0 - crate::objs::VIEW_DELAY_TICKS as f64;
                    let sfrac = raw.clamp(0.0, 2.0);
                    if sfrac <= 1.0 { p0 + (prev - p0) * sfrac } else { prev + (cur - prev) * (sfrac - 1.0) }
                }
                _ => prev + (cur - prev) * ((ct - last_at) / 32.0).clamp(0.0, 1.0),
            };
            drawn.push((ct, pos));
        }
        let speeds: Vec<f64> = drawn.windows(2).skip(40).map(|w| (w[1].1 - w[0].1) / (w[1].0 - w[0].0) * 32.0).collect();
        let mean = speeds.iter().sum::<f64>() / speeds.len() as f64;
        (speeds.iter().map(|s| (s - mean).powi(2)).sum::<f64>() / speeds.len() as f64).sqrt() / mean
    }

    /// A ball that sits, is shot (a tick of 1 unit each for 50 ticks) and stops dead: drawn through the same buffered path as
    /// a client does. It must never move backwards or past where it ends up, and no frame may move it more than a frame's share.
    #[test]
    fn a_shot_ball_starts_and_stops_without_jumping_or_overshooting() {
        for seed0 in 1..=6u32 {
            let mut seed = seed0;
            let mut rnd = |lo: f64, hi: f64| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                lo + (hi - lo) * ((seed >> 8) as f64 / (1u32 << 24) as f64)
            };
            let pos_at = |k: u32| (k.saturating_sub(30)).min(50) as f64; // rests until tick 30, rolls to 50, stops
            let mut sends: Vec<(f64, u32, f64, f64, u32)> = Vec::new(); // (time, stamp, prev, cur, seq)
            let (mut t, mut due, mut k, mut seq) = (0.0, 32.0, 0u32, 0u32);
            while t < 4000.0 {
                t += rnd(14.0, 20.0);
                while t >= due {
                    k += 1;
                    due += 32.0;
                    // a datagram goes out for a tick in which the ball moved or has just stopped (prev != cur)
                    if (29..=81).contains(&k) {
                        seq += 1;
                        sends.push((t, t as u32, pos_at(k - 1), pos_at(k), seq));
                    }
                }
            }
            let (mut ct, mut next) = (0.0, 0usize);
            let (mut phase, mut p0, mut prev, mut cur) = (None, 0.0, 0.0, 0.0);
            let mut last = 0.0f64;
            let mut max_step = 0.0f64;
            while ct < 4000.0 {
                ct += rnd(14.0, 20.0);
                while next < sends.len() && sends[next].0 + 0.3 <= ct {
                    let (_, ht, pv, cu, sq) = sends[next];
                    // the client's own bookkeeping (apply_move): the older sample, when the datagram continues on from the old position
                    let continues = (cur - pv).abs() < 1e-3;
                    p0 = if continues { prev } else { pv };
                    prev = pv;
                    cur = cu;
                    phase = Some(advance_phase(phase, ct, ht, sq));
                    next += 1;
                }
                let pos = match phase {
                    Some((ph, _, _)) => {
                        let sf = ((ct - ph) / 32.0 + 2.0 - crate::objs::VIEW_DELAY_TICKS as f64).clamp(0.0, 2.0);
                        if sf <= 1.0 { p0 + (prev - p0) * sf } else { prev + (cur - prev) * (sf - 1.0) }
                    }
                    None => 0.0,
                };
                assert!(pos >= last - 1e-9, "went backwards at {} ({} -> {})", ct, last, pos);
                assert!(pos <= 50.0 + 1e-9, "overshot: {}", pos);
                max_step = max_step.max(pos - last);
                last = pos;
            }
            assert!((last - 50.0).abs() < 1e-9, "ended at {}", last);
            // a frame is at most 20 ms (0.625 tick), and a burst of late datagrams can make one frame catch up a little
            assert!(max_step < 1.6, "a frame moved the ball {} units (a tick is 1)", max_step);
        }
    }

    #[test]
    fn smoothed_tick_clock_draws_steadier_motion_than_arrival_time() {
        let (mut old, mut new) = (0.0, 0.0);
        for seed in 1..=8 {
            old += simulate(false, seed);
            new += simulate(true, seed);
        }
        eprintln!("relative speed wander: arrival time {:.3}, smoothed {:.3}", old / 8.0, new / 8.0);
        assert!(new < old * 0.25, "arrival {} smoothed {}", old / 8.0, new / 8.0);
    }

    #[test]
    fn tick_clock_ignores_chunks_and_restarts_after_gaps() {
        let st = Some((1000.0, 500u32, 10u32));
        assert_eq!(advance_phase(st, 1010.0, 500, 11), (1000.0, 500, 11)); // another chunk of the same tick
        assert_eq!(advance_phase(st, 99999.0, 9000, 11).0, 99999.0); // a long gap (ball at rest)
        let (p, _, _) = advance_phase(st, 1064.0, 560, 12); // a lost datagram: two ticks
        assert!((p - 1064.0).abs() < 1e-9);
    }

    #[test]
    fn move_and_props_round_trip() {
        let mv = MoveRec {
            xf: Xform::from_axis_angle(v3(1.0, 2.0, 3.0), v3(0.0, 0.0, 1.0), 33.0),
            prev: Some(v3(0.5, 0.25, -1.0)),
            spin: Some(SpinRec { prev: IDENT3, cur: rodrigues(v3(0.1, 0.2, 0.3)), omega: v3(1.0, 0.0, 0.5) }),
            ball: Some(BallRec { vel: v3(1.0, -2.0, 3.0), flags: 0b1010_0101, impulse: 250, k: 70_000, events: 0b101 }),
        };
        let mut w = Wr(Vec::new());
        put_move(&mut w, &mv);
        assert_eq!(get_move(&mut Rd::new(&w.0)), Some(mv.clone()));
        let none = MoveRec { xf: Xform::IDENTITY, prev: None, spin: None, ball: None };
        let mut w = Wr(Vec::new());
        put_move(&mut w, &none);
        assert_eq!(get_move(&mut Rd::new(&w.0)), Some(none));
        let p = Props { hidden: true, fade: Some((1000, 50, 500, true)), skin: Some("red".into()), name: "Anna".into() };
        let mut w = Wr(Vec::new());
        put_props(&mut w, &p, 1400);
        let g = get_props(&mut Rd::new(&w.0)).unwrap();
        assert!(g.hidden);
        assert_eq!(g.fade, Some((400, 50, 500, true)));
        assert_eq!((g.skin.as_deref(), g.name.as_str()), (Some("red"), "Anna"));
        for cut in 0..w.0.len() {
            let _ = get_props(&mut Rd::new(&w.0[..cut]));
        }
    }

    #[test]
    fn ghost_ids_stay_clear_of_the_interpreters_own() {
        assert!(is_ghost(ghost_id(5)) && !is_ghost(70_000));
    }
}
