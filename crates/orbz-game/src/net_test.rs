//! A host and a client interpreter joined by an in-memory wire: the whole join handshake, ghosts, camera and commands.

use crate::net::*;
use crate::objs::*;
use orbz_world::math::*;
use torquescript::{Interp, ObjId};

const HOST: &str = r#"
new SimGroup(ClientGroup);
datablock StaticShapeData(Crate) { shapeFile = "fps/data/shapes/crate.dts"; };
datablock BallData(BallBase) { shapeFile = "fps/data/shapes/ball.dts"; };
function GameConnection::onConnect(%c, %name, %id, %rank) {
    $joined = %name @ "/" @ %id @ "/" @ %rank;
    commandToClient(%c, 'Hello', %name, "second");
    %c.loadMission();
}
function GameConnection::loadMission(%this) { commandToClient(%this, 'MissionStartPhase1', 1); }
function serverCmdMissionStartPhase1Ack(%c, %seq) { %c.transmitDataBlocks(%seq); }
function GameConnection::onDataBlocksDone(%this, %s) { commandToClient(%this, 'MissionStartPhase2', %s); }
function serverCmdMissionStartPhase2Ack(%c, %seq) { %c.activateGhosting(); }
function GameConnection::onGhostAlwaysObjectsReceived(%c) { commandToClient(%c, 'MissionStartPhase3', 1); }
function serverCmdPing(%c, %a, %b) { $ping = %a @ "/" @ %b @ "/" @ %c; commandToClient(%c, 'Pong', %a); }
function GameConnection::onDrop(%c, %x) { $dropped = %c; }
$crate = new StaticShape() { dataBlock = Crate; position = "1 2 3"; rotation = "0 0 1 90"; };
$ball = new Ball() { dataBlock = BallBase; position = "10 20 30"; color = "1 0 0 1"; };
$ball.setShapeName("Ann");
$other = new BallCamera() { };
"#;

const CLIENT: &str = r#"
function clientCmdHello(%n, %m) { $hello = %n @ "+" @ %m; }
function clientCmdMissionStartPhase1(%s) { commandToServer('MissionStartPhase1Ack', %s); }
function clientCmdMissionStartPhase2(%s) { commandToServer('MissionStartPhase2Ack', %s); }
function clientCmdMissionStartPhase3(%s) { $phase3 = 1; }
function clientCmdPong(%a) { $pong = %a; }
function GameConnection::onConnectionAccepted(%this) { $accepted = 1; }
function GameConnection::initialControlSet(%this) { $controlSet = $controlSet + 1; }
function onConnectRequestRejected(%m) { $rejected = %m; }
"#;

struct Pair {
    host: Interp,
    client: Interp,
    t: u64,
    drop_datagrams: bool,
    peer: u32,
}

impl Pair {
    fn new() -> Pair {
        let mut host = Interp::new();
        crate::install(&mut host);
        host.eval_str(HOST);
        let mut client = Interp::new();
        crate::install(&mut client);
        client.eval_str(CLIENT);
        Pair { host, client, t: 1000, drop_datagrams: false, peer: 7 }
    }

    /// Moves messages both ways and lets the interpreters run until nothing is in flight.
    fn run(&mut self, ms: u64) {
        let end = self.t + ms;
        while self.t < end {
            self.t += 8;
            self.host.advance_time(self.t);
            self.client.advance_time(self.t);
            host_tick(&mut self.host);
            client_tick(&mut self.client);
            for _ in 0..4 {
                let from_host: Vec<Out> = std::mem::take(&mut mp(&self.host).0.borrow_mut().out);
                for o in from_host {
                    if !o.reliable && self.drop_datagrams {
                        continue;
                    }
                    client_receive(&mut self.client, &o.data, o.reliable);
                }
                let from_client: Vec<Out> = std::mem::take(&mut mp(&self.client).0.borrow_mut().out);
                for o in from_client {
                    if !o.reliable && self.drop_datagrams {
                        continue;
                    }
                    host_receive(&mut self.host, self.peer, &o.data, o.reliable);
                }
                self.host.advance_time(self.t);
                self.client.advance_time(self.t);
            }
        }
    }

    fn join(&mut self) -> ObjId {
        let hello = hello_message("", "Ann", "12", "3", "");
        let conn = host_accept(&mut self.host, self.peer, &hello, "1.2.3.4:5", |_| Identity::Verified { id: 12, rank: 3, name: "Ann".into() }).unwrap();
        self.run(600);
        conn
    }

    fn g(it: &Interp, n: &str) -> String {
        it.get_global(n).as_string()
    }
}

fn host_id(p: &Pair, name: &str) -> ObjId {
    p.host.get_global(name).as_num() as ObjId
}

#[test]
fn a_client_joins_and_the_mission_arrives() {
    let mut p = Pair::new();
    let conn = p.join();
    assert_eq!(Pair::g(&p.host, "joined"), "Ann/12/3");
    assert_eq!(p.host.get_field(conn, "address").as_string(), "1.2.3.4:5");
    assert_eq!(p.host.call_method(conn, "isLocal", &[]).as_num(), 0.0);
    // the commands arrived in order, and the three phases went through
    assert_eq!(Pair::g(&p.client, "accepted"), "1");
    assert_eq!(Pair::g(&p.client, "hello"), "Ann+second");
    assert_eq!(Pair::g(&p.client, "phase3"), "1");
    // datablocks
    let db = p.client.find_object_str("Crate").expect("datablock Crate");
    assert!(p.client.objects[&db].datablock);
    assert_eq!(p.client.get_field(db, "shapeFile").as_string(), "fps/data/shapes/crate.dts");
    // ghosts
    let crate_id = ghost_id(host_id(&p, "crate"));
    let o = &p.client.objects[&crate_id];
    assert_eq!(&*o.class, "StaticShape");
    assert_eq!(p.client.get_field(crate_id, "dataBlock").as_string(), "Crate");
    let x = get_xform(&p.client, crate_id);
    assert!((x.p - v3(1.0, 2.0, 3.0)).len() < 1e-4);
    let hx = get_xform(&p.host, host_id(&p, "crate"));
    assert!((0..3).all(|i| (x.col(i) - hx.col(i)).len() < 1e-6), "same rotation as on the host: {:?} {:?}", x.m, hx.m);
    assert!(x.col(0).y.abs() > 0.9, "and it is a quarter turn");
    let ball = ghost_id(host_id(&p, "ball"));
    assert_eq!(p.client.get_field(ball, "color").as_string(), "1 0 0 1");
    assert_eq!(crate::ball::shape_name(&p.client, ball), "Ann");
    // the camera that is nobody's view is not sent
    assert!(!p.client.objects.contains_key(&ghost_id(host_id(&p, "other"))));
    // nothing from the host's tables leaked onto ids the client uses itself
    assert!(p.client.objects.keys().filter(|i| !is_ghost(**i)).all(|i| *i < GHOST_BASE));
}

#[test]
fn moves_flags_fields_and_deletions_follow_the_host() {
    let mut p = Pair::new();
    p.join();
    let ball_h = host_id(&p, "ball");
    let ball = ghost_id(ball_h);
    // a roll: the datagram path
    let mut x = get_xform(&p.host, ball_h);
    x.p = v3(11.0, 22.0, 33.0);
    set_xform(&p.host, ball_h, x);
    objs(&p.host).0.borrow_mut().prev_pos.insert(ball_h, v3(10.0, 20.0, 30.0));
    p.run(100);
    assert!((get_xform(&p.client, ball).p - v3(11.0, 22.0, 33.0)).len() < 1e-4);
    assert_eq!(objs(&p.client).0.borrow().prev_pos.get(&ball).copied(), Some(v3(10.0, 20.0, 30.0)));
    // datagrams lost: the full update on the reliable stream catches up
    p.drop_datagrams = true;
    x.p = v3(50.0, 60.0, 70.0);
    set_xform(&p.host, ball_h, x);
    p.run(100);
    assert!((get_xform(&p.client, ball).p - v3(11.0, 22.0, 33.0)).len() < 1e-4, "still the old place");
    p.run(700);
    assert!((get_xform(&p.client, ball).p - v3(50.0, 60.0, 70.0)).len() < 1e-4, "repaired by the periodic full update");
    p.drop_datagrams = false;
    // hide, fade, skin, name
    p.host.eval_str("$crate.hide(true); $ball.startFade(500, 100, 1); $crate.setSkinName(\"red\"); $ball.setShapeName(\"Bob\");");
    p.run(100);
    let crate_id = ghost_id(host_id(&p, "crate"));
    let tbl = objs(&p.client);
    assert!(tbl.0.borrow().hidden.contains(&crate_id));
    assert!(tbl.0.borrow().fades.contains_key(&ball));
    assert_eq!(tbl.0.borrow().skins.get(&crate_id).map(|s| s.as_str()), Some("red"));
    assert_eq!(crate::ball::shape_name(&p.client, ball), "Bob");
    p.host.eval_str("$crate.hide(false);");
    p.run(100);
    assert!(!tbl.0.borrow().hidden.contains(&crate_id));
    // a field changed by a script
    p.host.eval_str("$ball.color = \"0 1 0 1\";");
    p.run(300);
    assert_eq!(p.client.get_field(ball, "color").as_string(), "0 1 0 1");
    // a new object, then its deletion
    p.host.eval_str("$new = new StaticShape() { dataBlock = Crate; position = \"5 5 5\"; };");
    p.run(100);
    let nid = ghost_id(host_id(&p, "new"));
    assert!(p.client.objects.contains_key(&nid));
    p.host.eval_str("$new.delete();");
    p.run(100);
    assert!(!p.client.objects.contains_key(&nid));
    assert!(!objs(&p.client).0.borrow().xf.contains_key(&nid), "its tables are cleaned too");
}

#[test]
fn the_players_view_and_commands() {
    let mut p = Pair::new();
    let conn = p.join();
    p.host.set_global("conn", conn as f64);
    p.host.eval_str("$cam = new BallCamera() { }; $conn.setControlObject($cam); $cam.setTargetObject($ball);");
    p.run(200);
    let cam_h = host_id(&p, "cam");
    let view = client_view(&p.client).expect("a view");
    assert_eq!(view, ghost_id(cam_h));
    assert_eq!(client_view_target(&p.client), Some(ghost_id(host_id(&p, "ball"))));
    assert_eq!(Pair::g(&p.client, "controlSet"), "1");
    assert_eq!(crate::scene::view_object(&p.client), Some(view));
    // the mouse turns the client's camera; the host's follows
    objs(&p.client).0.borrow_mut().cams.get_mut(&view).unwrap().yaw = 1.25;
    objs(&p.client).0.borrow_mut().cams.get_mut(&view).unwrap().pitch = -0.4;
    p.run(100);
    let hc = objs(&p.host).0.borrow().cams.get(&cam_h).cloned().unwrap();
    assert!((hc.yaw - 1.25).abs() < 1e-6 && (hc.pitch + 0.4).abs() < 1e-6);
    // a command carries the aim it was sent with, even when the aim datagram was lost
    p.drop_datagrams = true;
    objs(&p.client).0.borrow_mut().cams.get_mut(&view).unwrap().yaw = 2.0;
    p.client.eval_str("commandToServer('Ping', \"x\", 5);");
    p.run(100);
    p.drop_datagrams = false;
    assert_eq!(Pair::g(&p.host, "ping"), format!("x/5/{}", conn));
    assert!((objs(&p.host).0.borrow().cams.get(&cam_h).unwrap().yaw - 2.0).abs() < 1e-6);
    assert_eq!(Pair::g(&p.client, "pong"), "x");
    // the host turns the camera (a script): the client follows and its older aim no longer counts
    p.host.eval_str("$cam.setTransform(\"0 0 0 0 1 0 0\");");
    let forced = objs(&p.host).0.borrow().cams.get(&cam_h).unwrap().yaw;
    p.run(100);
    assert!((objs(&p.client).0.borrow().cams.get(&view).unwrap().yaw - forced).abs() < 1e-5, "client turned with the host");
    assert!((objs(&p.host).0.borrow().cams.get(&cam_h).unwrap().yaw - forced).abs() < 1e-5, "and the host kept it");
    // orbit settings reach the client
    p.host.eval_str("$cam.setOrbitMode($ball, 0.5, 2, 20, 9);");
    p.run(100);
    let cc = objs(&p.client).0.borrow().cams.get(&view).cloned().unwrap();
    assert_eq!(cc.target, Some(ghost_id(host_id(&p, "ball"))));
}

#[test]
fn bad_requests_are_turned_away_and_garbage_is_ignored() {
    let mut p = Pair::new();
    p.host.eval_str("$Pref::Server::Password = \"secret\";");
    assert_eq!(host_accept(&mut p.host, 1, &hello_message("nope", "A", "1", "0", ""), "x:1", |_| Identity::Guest).unwrap_err(), "CHR_PASSWORD");
    assert_eq!(host_accept(&mut p.host, 1, &hello_message("", "A", "1", "0", ""), "x:1", |_| Identity::Guest).unwrap_err(), "CHR_PASSWORD");
    assert_eq!(host_accept(&mut p.host, 1, &[1, 2, 3], "x:1", |_| Identity::Guest).unwrap_err(), "CR_INVALID_CONNECT_PACKET");
    let mut old = hello_message("secret", "A", "1", "0", "");
    old[0] = 99;
    assert_eq!(host_accept(&mut p.host, 1, &old, "x:1", |_| Identity::Guest).unwrap_err(), "CR_INVALID_PROTOCOL_VERSION");
    p.host.eval_str("$Pref::Server::Password = \"\"; $Pref::Server::MaxPlayers = 1; $Server::PlayerCount = 1;");
    assert_eq!(host_accept(&mut p.host, 1, &hello_message("", "A", "1", "0", ""), "x:1", |_| Identity::Guest).unwrap_err(), "CR_SERVERFULL");
    // the client shows the rejection through the game's own handler
    client_receive(&mut p.client, &reject_message("CR_SERVERFULL"), true);
    p.client.advance_time(2000);
    assert_eq!(Pair::g(&p.client, "rejected"), "CR_SERVERFULL");
    // random bytes at both ends never panic and never create a connection
    let mut seed = 12345u64;
    for _ in 0..3000 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let n = (seed >> 60) as usize + 1;
        let mut d: Vec<u8> = (0..n * 9).map(|i| (seed >> (i % 40)) as u8 ^ i as u8).collect();
        if seed & 1 == 0 {
            d[0] = [0x01, 0x02, 0x20, 0x30, 0x40, 0x41, 0x42, 0x43, 0x44, 0x50, 0x60, 0x61, 0x62][(seed >> 8) as usize % 13];
        } else {
            d[0] = [0x10, 0x11][(seed >> 8) as usize % 2];
        }
        client_receive(&mut p.client, &d, seed & 2 == 0);
        host_receive(&mut p.host, 1, &d, seed & 2 == 0);
    }
    assert!(!is_client(&p.client), "garbage is not an acceptance");
}

#[test]
fn leaving_and_dropping_clean_up() {
    let mut p = Pair::new();
    let conn = p.join();
    assert!(is_client(&p.client));
    // the host drops the player (a kick, or the link timing out)
    host_peer_gone(&mut p.host, p.peer);
    assert_eq!(Pair::g(&p.host, "dropped"), conn.to_string());
    assert!(!p.host.objects.contains_key(&conn));
    assert!(peer_of(&p.host, conn).is_none());
    // the client leaves
    let n = p.client.objects.keys().filter(|i| is_ghost(**i)).count();
    assert!(n > 0);
    p.client.eval_str("ServerConnection.delete();");
    assert!(!is_client(&p.client));
    assert!(mp(&p.client).0.borrow().close_link);
    assert_eq!(p.client.objects.keys().filter(|i| is_ghost(**i)).count(), 0);
    assert!(p.client.find_object_str("ServerConnection").is_none());
}

#[test]
fn a_command_flood_gets_the_client_dropped() {
    let mut p = Pair::new();
    p.join();
    for _ in 0..1000 {
        p.client.eval_str("commandToServer('Ping', \"x\", 1);");
    }
    p.run(50);
    assert!(mp(&p.host).0.borrow().to_close.iter().any(|(peer, _)| *peer == p.peer));
    // tags that are not plain identifiers never become function calls
    let mut w = crate::wire::Wr::new(0x10);
    w.u32(0);
    w.f32(0.0);
    w.f32(0.0);
    w.str("Ping;evil()");
    w.u8(0);
    p.host.set_global("ping", "untouched");
    host_receive(&mut p.host, p.peer, &w.0, true);
    p.host.advance_time(p.t + 100);
    assert_eq!(Pair::g(&p.host, "ping"), "untouched");
}

#[test]
fn a_guest_has_no_account_whatever_the_client_claims() {
    let mut p = Pair::new();
    p.host.eval_str("function GameConnection::onConnect(%c, %n, %i, %r) { $got = %n @ \"|\" @ %i @ \"|\" @ %r; }");
    // the client says it is account 12, rank 3
    let hello = hello_message("", "Mallory", "12", "3", "");
    let conn = host_accept(&mut p.host, p.peer, &hello, "1.2.3.4:5", |t| {
        assert_eq!(t, None, "no ticket was sent");
        Identity::Guest
    })
    .unwrap();
    let _ = conn;
    assert_eq!(Pair::g(&p.host, "got"), "Mallory||0");
}

#[test]
fn the_account_comes_from_the_ticket_not_from_the_hello() {
    let mut p = Pair::new();
    p.host.eval_str("function GameConnection::onConnect(%c, %n, %i, %r) { $got = %n @ \"|\" @ %i @ \"|\" @ %r; }");
    let hello = hello_message("", "Mallory", "1", "99", "the.ticket");
    let conn = host_accept(&mut p.host, p.peer, &hello, "1.2.3.4:5", |t| {
        assert_eq!(t, Some("the.ticket"));
        Identity::Verified { id: 77, rank: 4, name: "Real Name".into() }
    })
    .unwrap();
    let _ = conn;
    assert_eq!(Pair::g(&p.host, "got"), "Real Name|77|4");
}

#[test]
fn a_refused_identity_is_rejected_and_makes_no_connection() {
    let mut p = Pair::new();
    let before = p.host.get_global("Server::PlayerCount").as_string();
    let r = host_accept(&mut p.host, p.peer, &hello_message("", "A", "1", "0", "bad"), "x:1", |_| Identity::Refuse("CR_TICKET".into()));
    assert_eq!(r.unwrap_err(), "CR_TICKET");
    assert_eq!(p.host.get_global("Server::PlayerCount").as_string(), before);
    assert!(peer_of(&p.host, ObjId::default()).is_none());
}

// ---- a client that has other course files than the host is told so, before it sees anything
fn course_pair(tag: &str, host_file: &[u8], client_file: Option<&[u8]>) -> Pair {
    let base = std::env::temp_dir().join(format!("orbz_course_{}_{}", std::process::id(), tag));
    let _ = std::fs::remove_dir_all(&base);
    for (side, bytes) in [("host", Some(host_file)), ("client", client_file)] {
        std::fs::create_dir_all(base.join(side).join("fps/data/interiors")).unwrap();
        if let Some(b) = bytes {
            std::fs::write(base.join(side).join("fps/data/interiors/x.dif"), b).unwrap();
        }
    }
    let mut p = Pair::new();
    p.host.roots = vec![base.join("host")];
    p.client.roots = vec![base.join("client")];
    p.host.eval_str("$int = new InteriorInstance() { interiorFile = \"fps/data/interiors/x.dif\"; position = \"0 0 0\"; };");
    p.client.eval_str("function showConnectionMessage(%m, %c) { $connmsg = %m; } function disconnectedCleanup() { $cleanup = 1; }");
    p
}

fn client_has_the_interior(p: &Pair) -> bool {
    p.client.objects.iter().any(|(id, o)| is_ghost(*id) && o.class.eq_ignore_ascii_case("InteriorInstance"))
}

#[test]
fn a_client_with_the_same_course_files_gets_the_course() {
    let mut p = course_pair("same", b"interior v1", Some(b"interior v1"));
    p.join();
    p.run(300);
    assert!(client_has_the_interior(&p));
    assert_eq!(Pair::g(&p.client, "connmsg"), "");
}

#[test]
fn a_client_with_another_version_of_a_course_file_is_told_and_gets_nothing() {
    let mut p = course_pair("differs", b"interior v1", Some(b"interior v2"));
    p.join();
    p.run(300);
    assert!(!client_has_the_interior(&p));
    let m = Pair::g(&p.client, "connmsg");
    assert!(m.contains("x.dif") && m.contains("differs"), "{:?}", m);
    assert_eq!(Pair::g(&p.client, "cleanup"), "1");
    assert!(mp(&p.client).0.borrow().close_link, "the link to the host is closed");
    assert!(!is_client(&p.client));
}

#[test]
fn a_client_without_a_course_file_is_told_which_one() {
    let mut p = course_pair("missing", b"interior v1", None);
    p.join();
    p.run(300);
    assert!(!client_has_the_interior(&p));
    let m = Pair::g(&p.client, "connmsg");
    assert!(m.contains("do not have") && m.contains("x.dif"), "{:?}", m);
}

#[test]
fn course_paths_that_would_escape_the_game_folders_are_not_read() {
    assert!(crate::net::plausible_path("fps/data/a.dif"));
    for bad in ["", "/etc/passwd", "\\windows\\x", "../x", "a/../../x", "C:/x", "a\nb"] {
        assert!(!crate::net::plausible_path(bad), "{:?}", bad);
    }
}


// ------------------------------------------------------------------------------------------------ prediction

mod predict_tests {
    use super::*;
    use crate::net::predict::predictor;
    use std::collections::VecDeque;

    /// A link with a delay each way, the host's 32 ms physics and the client's own 32 ms ticks (a few ms out of step).
    struct Lag {
        lat: u64,
        to_c: VecDeque<(u64, Vec<u8>, bool)>,
        to_h: VecDeque<(u64, Vec<u8>, bool)>,
        hl: u64,
        cl: u64,
        /// every n-th datagram to the client is lost (0: none)
        lose_every: u32,
        n: u32,
    }

    impl Lag {
        fn new(p: &Pair, lat: u64, phase: u64) -> Lag {
            Lag { lat, to_c: VecDeque::new(), to_h: VecDeque::new(), hl: p.t, cl: p.t + phase, lose_every: 0, n: 0 }
        }

        fn step(&mut self, p: &mut Pair) {
            p.t += 8;
            p.host.advance_time(p.t);
            p.client.advance_time(p.t);
            while self.hl + 32 <= p.t {
                crate::ball::step(&mut p.host);
                self.hl += 32;
            }
            while self.cl + 32 <= p.t {
                predict_step(&mut p.client);
                self.cl += 32;
            }
            objs(&p.client).0.borrow_mut().own_frac = (p.t - self.cl) as f32 / 32.0;
            host_tick(&mut p.host);
            client_tick(&mut p.client);
            for o in std::mem::take(&mut mp(&p.host).0.borrow_mut().out) {
                self.n += 1;
                if !o.reliable && self.lose_every > 0 && self.n % self.lose_every == 0 {
                    continue;
                }
                // a little jitter: some arrive a tick late
                let extra = if self.n % 7 == 0 { 24 } else { 0 };
                self.to_c.push_back((p.t + self.lat + extra, o.data, o.reliable));
            }
            for o in std::mem::take(&mut mp(&p.client).0.borrow_mut().out) {
                self.to_h.push_back((p.t + self.lat, o.data, o.reliable));
            }
            while self.to_c.front().map_or(false, |f| f.0 <= p.t) {
                let (_, d, r) = self.to_c.pop_front().unwrap();
                client_receive(&mut p.client, &d, r);
            }
            while self.to_h.front().map_or(false, |f| f.0 <= p.t) {
                let (_, d, r) = self.to_h.pop_front().unwrap();
                host_receive(&mut p.host, p.peer, &d, r);
            }
        }

        fn run(&mut self, p: &mut Pair, ms: u64) {
            for _ in 0..ms / 8 {
                self.step(p);
            }
        }
    }

    const SHOOT: &str = r#"
    function serverCmdshootBall(%c, %power) {
        %c.Ball.setTransform(%c.Camera.getTransform());
        %d = MatrixMulVector(%c.Camera.getEyeTransform(), "0 1 0");
        %c.Ball.setVelocity(getWord(%d, 0) * %power SPC getWord(%d, 1) * %power SPC getWord(%d, 2) * %power);
    }
    "#;

    /// A joined client whose player owns `$ball`, resting on a floor, with its camera 30 m up aiming along (yaw, pitch).
    fn setup(shoot: &str) -> (Pair, ObjId, ObjId) {
        let mut p = Pair::new();
        p.host.eval_str(shoot);
        p.host.eval_str("BallBase.friction = 0.35; BallBase.elasticity = 0.55;");
        let floor = |x: f32| {
            let (a, b, c, d) = (v3(-x, -x, 0.0), v3(x, -x, 0.0), v3(x, x, 0.0), v3(-x, x, 0.0));
            vec![([a, b, c], v3(0.0, 0.0, 1.0)), ([a, c, d], v3(0.0, 0.0, 1.0))]
        };
        for it in [&p.host, &p.client] {
            let sc = crate::scene::scene(it);
            sc.0.borrow_mut().statics.insert(ObjId::from(9999u32), crate::scene::StaticCollider { tris: floor(4000.0), center: V3::ZERO, radius: 6000.0, target: false });
        }
        let conn = p.join();
        p.host.set_global("conn", conn as f64);
        p.host.eval_str("$ball.setTransform(\"10 20 0.5 1 0 0 0\"); $cam = new BallCamera() { }; $conn.Ball = $ball; $conn.Camera = $cam; $conn.setControlObject($cam); $cam.setTransform(\"0 0 30 1 0 0 0\");");
        p.run(400);
        let ball_h = host_id(&p, "ball");
        (p, ball_h, ghost_id(ball_h))
    }

    fn aim(p: &Pair, yaw: f32, pitch: f32) {
        let view = client_view(&p.client).expect("a view");
        let o = objs(&p.client);
        let mut o = o.0.borrow_mut();
        let c = o.cams.get_mut(&view).unwrap();
        c.yaw = yaw;
        c.pitch = pitch;
    }

    fn shown(p: &Pair, g: ObjId) -> V3 {
        render_xform(&p.client, g).p
    }

    fn pred_entries(p: &Pair) -> usize {
        objs(&p.client).0.borrow().pred.len()
    }

    #[test]
    fn the_players_ball_leaves_at_once_and_matches_the_host_tick_for_tick() {
        let (mut p, ball_h, ball) = setup(SHOOT);
        let mut lag = Lag::new(&p, 60, 11);
        lag.run(&mut p, 200);
        aim(&p, 0.3, 0.3);
        lag.run(&mut p, 120);
        let rest = get_xform(&p.host, ball_h).p;
        assert!((shown(&p, ball) - rest).len() < 0.01, "at rest before the shot");
        p.client.eval_str("commandToServer('shootBall', 35);");
        lag.run(&mut p, 16);
        // the ball is already away on the client, and the host has not even heard of the shot
        assert!((shown(&p, ball) - rest).len() > 5.0, "the client's ball leaves at once: {:?}", shown(&p, ball));
        assert!((get_xform(&p.host, ball_h).p - rest).len() < 0.01, "the host has not heard yet");
        let mut last = shown(&p, ball);
        let mut worst: f32 = 0.0;
        let mut flew = 0.0f32;
        for _ in 0..(60000 / 8) {
            lag.step(&mut p);
            let now = shown(&p, ball);
            worst = worst.max((now - last).len());
            flew = flew.max(now.z);
            last = now;
        }
        let pr = predictor(&p.client).unwrap();
        let i = pr.0.borrow();
        assert_eq!(i.shots, 1);
        assert!(i.checks > 20, "the host's snapshots were compared with the prediction: {}", i.checks);
        assert_eq!(i.rollbacks, 0, "an undisturbed shot is predicted exactly");
        assert!(i.settled >= 1);
        drop(i);
        assert!(worst < 1.0, "the ball moves smoothly, never more than {worst} m in one 8 ms frame");
        assert!(flew > 20.0, "it really flew: {flew}");
        // and it ends where the host's ball does, with nothing left of the prediction
        let host_end = get_xform(&p.host, ball_h).p;
        assert!((shown(&p, ball) - host_end).len() < 0.02, "{:?} vs {:?}", shown(&p, ball), host_end);
        assert_eq!(pred_entries(&p), 0);
        assert!((host_end - rest).len() > 10.0, "the ball travelled");
    }

    #[test]
    fn a_slow_lossy_link_still_gives_a_smooth_ball_that_ends_where_the_host_is() {
        let (mut p, ball_h, ball) = setup(SHOOT);
        let mut lag = Lag::new(&p, 130, 17);
        lag.lose_every = 5;
        lag.run(&mut p, 1500);
        aim(&p, 1.0, 0.35);
        lag.run(&mut p, 300);
        p.client.eval_str("commandToServer('shootBall', 45);");
        let mut last = shown(&p, ball);
        let mut worst: f32 = 0.0;
        for _ in 0..(60000 / 8) {
            lag.step(&mut p);
            let now = shown(&p, ball);
            worst = worst.max((now - last).len());
            last = now;
        }
        let pr = predictor(&p.client).unwrap();
        let (rb, checks) = (pr.0.borrow().rollbacks, pr.0.borrow().checks);
        assert!(checks > 20, "{checks}");
        assert!(rb <= 2, "lost datagrams do not make the prediction wrong: {rb} rollbacks");
        assert!(worst < 0.8, "{worst} m in one frame");
        let host_end = get_xform(&p.host, ball_h).p;
        assert!((shown(&p, ball) - host_end).len() < 0.02, "{:?} vs {:?}", shown(&p, ball), host_end);
        assert_eq!(pred_entries(&p), 0);
    }

    #[test]
    fn a_disagreement_is_rolled_back_without_a_jump_and_ends_where_the_host_is() {
        let (mut p, ball_h, ball) = setup(SHOOT);
        let mut lag = Lag::new(&p, 60, 5);
        lag.run(&mut p, 200);
        aim(&p, -0.8, 0.5);
        lag.run(&mut p, 120);
        p.client.eval_str("commandToServer('shootBall', 60);");
        let mut last = shown(&p, ball);
        let mut worst: f32 = 0.0;
        let mut kicked = false;
        for _ in 0..(60000 / 8) {
            lag.step(&mut p);
            // an accelerator, on the host only: the client cannot have predicted it
            if !kicked && crate::ball::with_state(&p.host, ball_h, |s| s.k) >= 12 {
                p.host.eval_str("$ball.setVelocity(\"0 0 45\");");
                kicked = true;
            }
            let now = shown(&p, ball);
            worst = worst.max((now - last).len());
            last = now;
        }
        assert!(kicked);
        let pr = predictor(&p.client).unwrap();
        assert!(pr.0.borrow().rollbacks >= 1, "the client had to roll back");
        assert!(worst < 1.6, "the correction is spread out, never a jump: {worst} m in one frame");
        let host_end = get_xform(&p.host, ball_h).p;
        assert!((shown(&p, ball) - host_end).len() < 0.02, "{:?} vs {:?}", shown(&p, ball), host_end);
        assert_eq!(pred_entries(&p), 0);
    }

    #[test]
    fn a_shot_the_host_refuses_is_dropped_and_the_ball_stays_put() {
        let (mut p, ball_h, ball) = setup("function serverCmdshootBall(%c, %power) { }");
        let mut lag = Lag::new(&p, 60, 3);
        lag.run(&mut p, 200);
        aim(&p, 0.0, 0.4);
        lag.run(&mut p, 120);
        let rest = get_xform(&p.host, ball_h).p;
        p.client.eval_str("commandToServer('shootBall', 70);");
        lag.run(&mut p, 24);
        assert!((shown(&p, ball) - rest).len() > 3.0, "predicted for now");
        lag.run(&mut p, 3000);
        assert!((shown(&p, ball) - rest).len() < 0.02, "back where the host has it: {:?}", shown(&p, ball));
        assert_eq!(pred_entries(&p), 0);
    }

    #[test]
    fn prediction_can_be_turned_off() {
        let (mut p, ball_h, ball) = setup(SHOOT);
        p.client.eval_str("$Pref::Client::Predict = 0;");
        let mut lag = Lag::new(&p, 60, 0);
        lag.run(&mut p, 200);
        aim(&p, 0.3, 0.3);
        lag.run(&mut p, 120);
        let rest = get_xform(&p.host, ball_h).p;
        p.client.eval_str("commandToServer('shootBall', 35);");
        lag.run(&mut p, 16);
        assert!((shown(&p, ball) - rest).len() < 0.5, "nothing moves before the host answers");
        assert_eq!(predictor(&p.client).unwrap().0.borrow().shots, 0);
        lag.run(&mut p, 60000);
        assert!((shown(&p, ball) - get_xform(&p.host, ball_h).p).len() < 0.02);
    }
}
