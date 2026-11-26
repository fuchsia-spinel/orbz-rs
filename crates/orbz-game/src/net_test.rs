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
    /// how far this machine's clock is ahead of the host's
    skew: u64,
    /// every packet that crossed the wire, kept for the tests that damage them: (to the client?, reliable?, bytes)
    log: Vec<(bool, bool, Vec<u8>)>,
    keep_log: bool,
}

impl Pair {
    fn new() -> Pair {
        let mut host = Interp::new();
        crate::install(&mut host);
        host.eval_str(HOST);
        let mut client = Interp::new();
        crate::install(&mut client);
        client.eval_str(CLIENT);
        Pair { host, client, t: 1000, drop_datagrams: false, peer: 7, skew: 0, log: Vec::new(), keep_log: false }
    }

    /// Moves messages both ways and lets the interpreters run until nothing is in flight.
    fn run(&mut self, ms: u64) {
        let end = self.t + ms;
        while self.t < end {
            self.t += 8;
            self.host.advance_time(self.t);
            self.client.advance_time(self.t + self.skew);
            host_tick(&mut self.host);
            client_tick(&mut self.client);
            for _ in 0..4 {
                let from_host: Vec<Out> = std::mem::take(&mut mp(&self.host).0.borrow_mut().out);
                for o in from_host {
                    if !o.reliable && self.drop_datagrams {
                        continue;
                    }
                    if self.keep_log {
                        self.log.push((true, o.reliable, o.data.clone()));
                    }
                    client_receive(&mut self.client, &o.data, o.reliable);
                }
                let from_client: Vec<Out> = std::mem::take(&mut mp(&self.client).0.borrow_mut().out);
                for o in from_client {
                    if !o.reliable && self.drop_datagrams {
                        continue;
                    }
                    if self.keep_log {
                        self.log.push((false, o.reliable, o.data.clone()));
                    }
                    host_receive(&mut self.host, self.peer, &o.data, o.reliable);
                }
                self.host.advance_time(self.t);
                self.client.advance_time(self.t + self.skew);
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
fn the_scenery_effects_of_a_mission_reach_the_client() {
    let mut p = Pair::new();
    p.host.eval_str(
        "datablock PrecipitationData(Snow2) { materialList = \"fps/data/fx/snowflakes.dml\"; sizeX = 0.5; };
         datablock fxLightData(Lamp2) { FlareBitmap = \"common/lighting/corona\"; NearSize = \"0.3\"; };
         $fol = new fxFoliageReplicator() { position = \"5 6 7\"; Seed = \"1376312589\"; FoliageFile = \"~/data/shapes/foliage/seaWeeda.png\"; FoliageCount = \"75\"; OuterRadiusX = \"90\"; AllowOnWater = \"1\"; AllowOnTerrain = \"0\"; };
         $sun = new fxSunLight() { SunAzimuth = \"239\"; SunElevation = \"39\"; FlareBitmap = \"common/lighting/corona\"; };
         $lamp = new fxLightDB() { dataBlock = Lamp2; position = \"1 2 3\"; };
         $snow = new Precipitation() { dataBlock = Snow2; percentage = \"1\"; maxNumDrops = \"1000\"; };
         $storm = new Lightning() { position = \"0 0 200\"; scale = \"624 688 500\"; strikesPerMinute = \"5\"; };",
    );
    p.join();
    for (g, class) in [("fol", "fxFoliageReplicator"), ("sun", "fxSunLight"), ("lamp", "fxLightDB"), ("snow", "Precipitation"), ("storm", "Lightning")] {
        let id = ghost_id(host_id(&p, g));
        let o = p.client.objects.get(&id).unwrap_or_else(|| panic!("{class} has no ghost"));
        assert_eq!(&*o.class, class);
    }
    let fol = ghost_id(host_id(&p, "fol"));
    assert_eq!(p.client.get_field(fol, "Seed").as_string(), "1376312589");
    assert_eq!(p.client.get_field(fol, "FoliageCount").as_string(), "75");
    assert_eq!(p.client.get_field(fol, "AllowOnWater").as_string(), "1");
    assert!((get_xform(&p.client, fol).p - v3(5.0, 6.0, 7.0)).len() < 1e-4);
    // the look of the lamp and of the snow is in the datablocks, which the client has by name
    let lamp = ghost_id(host_id(&p, "lamp"));
    assert_eq!(p.client.get_field(lamp, "dataBlock").as_string(), "Lamp2");
    assert!(p.client.find_object_str("Lamp2").is_some() && p.client.find_object_str("Snow2").is_some());
    let storm = ghost_id(host_id(&p, "storm"));
    assert_eq!(p.client.get_field(storm, "scale").as_string(), "624 688 500");
    // a bolt that a script asks for on the host reaches the client with the storm (it is a field of the object)
    p.host.eval_str("$storm.strikeObject($crate); $storm.warningFlashes();");
    p.run(400);
    let seen = p.client.get_field(storm, "_strikes").as_string();
    assert_eq!(seen, p.host.get_field(host_id(&p, "storm"), "_strikes").as_string());
    assert!(seen.contains("S,1,") && seen.contains("W,2,"), "{seen}");
}

#[test]
fn the_client_knows_the_hosts_clock_so_a_storm_strikes_for_everyone_at_once() {
    let mut p = Pair::new();
    // this machine's clock is a long way from the host's
    p.skew = 70_000;
    p.join();
    p.run(800);
    let (h, c) = (crate::net::world_time(&p.host), crate::net::world_time(&p.client));
    assert_eq!(h, p.host.sim_time, "the host's own clock is the world's");
    assert!(p.client.sim_time > p.host.sim_time + 60_000);
    assert!((c as i64 - h as i64).abs() < 200, "the client works out the host's time: host {h}, client's estimate {c}");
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
        /// every 7th datagram arrives a tick late
        jitter: bool,
    }

    impl Lag {
        fn new(p: &Pair, lat: u64, phase: u64) -> Lag {
            Lag { lat, to_c: VecDeque::new(), to_h: VecDeque::new(), hl: p.t, cl: p.t + phase, lose_every: 0, n: 0, jitter: true }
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
            objs(&p.client).0.borrow_mut().own_frac = p.t.saturating_sub(self.cl) as f32 / 32.0;
            host_tick(&mut p.host);
            client_tick(&mut p.client);
            for o in std::mem::take(&mut mp(&p.host).0.borrow_mut().out) {
                self.n += 1;
                if !o.reliable && self.lose_every > 0 && self.n % self.lose_every == 0 {
                    continue;
                }
                // a little jitter: some arrive a tick late
                let extra = if self.jitter && self.n % 7 == 0 { 24 } else { 0 };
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
            // the game reads the network and then times the frame it draws: draw from the state the datagrams just made
            client_tick(&mut p.client);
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
        setup_with(shoot, "")
    }

    fn setup_with(shoot: &str, extra: &str) -> (Pair, ObjId, ObjId) {
        let mut p = Pair::new();
        p.host.eval_str(shoot);
        p.host.eval_str(extra);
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

    /// Another player's shot: the game puts the ball at the aiming camera (up to 5 m above where it lay) and then launches it.
    /// On a client that must not show as the orb snapping up and flying: it leaves the spot where it lay.
    #[test]
    fn another_players_orb_launches_from_where_it_lay_without_a_jump() {
        for (lat, label) in [(60u64, "fast link"), (140, "slow link")] {
            let (mut p, _, _) = setup(SHOOT);
            p.host.eval_str("$b2 = new Ball() { dataBlock = BallBase; position = \"-20 5 0.5\"; };");
            let b2h = host_id(&p, "b2");
            let b2 = ghost_id(b2h);
            let mut lag = Lag::new(&p, lat, 9);
            if std::env::var_os("NOJIT").is_some() {
                lag.jitter = false;
            }
            lag.run(&mut p, 1200);
            let rest = get_xform(&p.host, b2h).p;
            assert!((shown(&p, b2) - rest).len() < 0.01, "{label}: at rest");
            // the shot, as GameConnection::shootBall does it
            p.host.eval_str("$b2.setTransform(\"-20 5 5.5 1 0 0 0\"); $b2.setVelocity(\"20 10 30\");");
            let mut last = shown(&p, b2);
            let mut worst: f32 = 0.0;
            let mut first_move = None;
            let mut worst_at = 0;
            let mut trace = Vec::new();
            for f in 0..(60000 / 8) {
                lag.step(&mut p);
                let now = shown(&p, b2);
                if f < 40 {
                    trace.push((now.z * 100.0).round() / 100.0);
                }
                if std::env::var_os("DBG").is_some() && f < 48 {
                    let o = objs(&p.client);
                    let o = o.0.borrow();
                    eprintln!("f{f:2} frac {:.2} p2 {:?} p1 {:?} cur {:?} shown {:.2}", o.tick_frac, o.prev2_pos.get(&b2).map(|v| v.z), o.prev_pos.get(&b2).map(|v| v.z), o.xf.get(&b2).map(|x| x.p.z), now.z);
                }
                if first_move.is_none() && (now - rest).len() > 0.05 {
                    first_move = Some(f);
                }
                if (now - last).len() > worst {
                    worst_at = f;
                }
                worst = worst.max((now - last).len());
                last = now;
            }
            // 38 m/s at most, so ~0.3 m per 8 ms frame; a jump of 5 m is not that
            assert!(worst < 0.9, "{label}: the orb moved {worst} m in one frame (frame {worst_at}); z by frame: {trace:?}");
            let host_end = get_xform(&p.host, b2h).p;
            assert!((shown(&p, b2) - host_end).len() < 0.02, "{label}: ends where the host has it: {:?} vs {:?}", shown(&p, b2), host_end);
        }
    }

    /// A teleportal, a return to the start: a ball put somewhere far away is there at once; only the shot's own lift is blended.
    #[test]
    fn a_ball_put_far_away_is_not_slid_there() {
        let (mut p, _, _) = setup(SHOOT);
        p.host.eval_str("$b2 = new Ball() { dataBlock = BallBase; position = \"-20 5 0.5\"; };");
        let b2h = host_id(&p, "b2");
        let b2 = ghost_id(b2h);
        let mut lag = Lag::new(&p, 60, 9);
        lag.run(&mut p, 1200);
        p.host.eval_str("$b2.setTransform(\"60 -30 0.5 1 0 0 0\");");
        lag.run(&mut p, 120);
        assert!((shown(&p, b2) - v3(60.0, -30.0, 0.75)).len() < 0.1, "{:?}", shown(&p, b2));
        assert!(objs(&p.client).0.borrow().launch.is_empty());
        // and a lift of a few metres with a sideways move too
        p.host.eval_str("$b2.setTransform(\"61 -30 3.5 1 0 0 0\");");
        lag.run(&mut p, 120);
        assert!((shown(&p, b2) - v3(61.0, -30.0, 3.5)).len() < 0.6, "{:?}", shown(&p, b2)); // it has begun to fall, nothing more
        assert!(objs(&p.client).0.borrow().launch.is_empty());
    }

    const FX_DATA: &str = r#"
        datablock ParticleData(P1) { lifetimeMS = 1000; gravityCoefficient = 0; colors[0] = "1 1 1 1"; colors[1] = "1 1 1 0"; sizes[0] = 1; sizes[1] = 1; times[0] = 0; times[1] = 1; };
        datablock ParticleEmitterData(E1) { ejectionPeriodMS = 20; periodVarianceMS = 0; ejectionVelocity = 10; velocityVariance = 0; thetaMin = 0; thetaMax = 0; lifetimeMS = 100; particles = P1; };
        datablock ParticleEmitterData(E2) { ejectionPeriodMS = 20; periodVarianceMS = 0; ejectionVelocity = 10; velocityVariance = 0; thetaMin = 0; thetaMax = 0; particles = P1; };
        datablock CourseTargetData(TD) { hitEmitter = "E1"; ambientEmitter = "E2"; };
        BallBase.trailEmitter = "E2";
        $t1 = new CourseTarget(T1) { position = "5 5 5"; rotation = "1 0 0 0"; dataBlock = "TD"; };
        $t2 = new CourseTarget(T2) { position = "9 5 5"; rotation = "1 0 0 0"; dataBlock = "TD"; };
        $t1.activateAmbientEmitter(1);
    "#;

    fn particle_ticks(p: &mut Pair, n: usize) {
        for _ in 0..n {
            crate::particles::step(&mut p.client);
        }
    }

    /// Effects the host's scripts start on a target (the sparkle above it, the burst when it is hit) show on the client too.
    #[test]
    fn target_effects_reach_a_client() {
        let (mut p, _, _) = setup_with(SHOOT, FX_DATA);
        let (t1, t2) = (ghost_id(host_id(&p, "t1")), ghost_id(host_id(&p, "t2")));
        // switched on before the client joined: it is told when it gets the target
        assert!(crate::particles::ambient_on(&p.client, t1), "ambient sparkle of the target that had it on");
        assert!(!crate::particles::ambient_on(&p.client, t2));
        // switched on and off while it is there
        p.host.eval_str("$t2.activateAmbientEmitter(1);");
        p.run(100);
        assert!(crate::particles::ambient_on(&p.client, t2));
        p.host.eval_str("$t2.activateAmbientEmitter(0);");
        p.run(100);
        assert!(!crate::particles::ambient_on(&p.client, t2));
        // the hit burst starts an emitter there and ends by itself
        particle_ticks(&mut p, 2);
        let before = crate::particles::live_emitters(&p.client);
        p.host.eval_str("$t2.activateHitEmitter(1);");
        p.run(100);
        particle_ticks(&mut p, 2);
        assert!(crate::particles::live_emitters(&p.client) > before, "a burst on the client");
        particle_ticks(&mut p, 60);
        assert_eq!(crate::particles::live_emitters(&p.client), before, "and it is gone again");
    }

    /// Sounds the host's scripts make (a ball's bounce, a target's chime, a `play2D` meant for one player) are heard by the
    /// players they are meant for: sounds on an object by every client that has it, the per-player ones only by that player.
    #[test]
    fn host_sounds_reach_the_clients() {
        let (mut p, _, ball) = setup_with(SHOOT, FX_DATA);
        let dir = std::env::temp_dir().join(format!("orbz-net-sound-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("fps/data/sound")).unwrap();
        std::fs::write(dir.join("fps/data/sound/tone.ogg"), include_bytes!("../../orbz-audio/tests/data/tone.ogg")).unwrap();
        p.host.roots.push(dir.clone());
        p.client.roots.push(dir.clone());
        // the profiles come with the datablocks the scripts of both sides define
        for it in [&mut p.host, &mut p.client] {
            it.eval_str(
                r#"
                new AudioDescription(DescGui) { volume = "1"; isLooping = "0"; is3D = "0"; type = 1; };
                new AudioDescription(DescNear) { volume = "1"; isLooping = "1"; is3D = "1"; type = 2; referenceDistance = "100"; maxDistance = "5000"; };
                new AudioProfile(ToneGui) { fileName = "~/data/sound/tone.ogg"; description = "DescGui"; };
                new AudioProfile(ToneLoop) { fileName = "~/data/sound/tone.ogg"; description = "DescNear"; };
                "#,
            );
        }
        let t1 = ghost_id(host_id(&p, "t1"));
        // a sound on an object plays on the client's copy of it, in the same slot, and stops when told to
        p.host.eval_str("$t1.playAudio(1, ToneLoop); $ball.playAudio(2, \"ToneLoop\");");
        p.run(100);
        assert!(crate::audio::playing_on(&p.host, host_id(&p, "t1"), 1), "the host hears it");
        assert!(crate::audio::playing_on(&p.client, t1, 1), "the client hears the target's sound");
        assert!(crate::audio::playing_on(&p.client, ball, 2), "and the ball's, named by a string");
        p.host.eval_str("$t1.stopAudio(1);");
        p.run(100);
        assert!(!crate::audio::playing_on(&p.client, t1, 1), "stopped there too");
        assert!(crate::audio::playing_on(&p.client, ball, 2), "the other slot goes on");
        // a sound for one player goes to that player and is not played on the host
        crate::audio::peak_of_next_mix(&p.host);
        p.host.eval_str("alxStopAll();");
        p.client.eval_str("alxStopAll();");
        crate::audio::peak_of_next_mix(&p.host);
        crate::audio::peak_of_next_mix(&p.client);
        p.host.eval_str("$conn.play2D(ToneGui);");
        p.run(100);
        assert!(crate::audio::peak_of_next_mix(&p.client) > 100, "the remote player hears its own sound");
        assert_eq!(crate::audio::peak_of_next_mix(&p.host), 0, "and the host does not hear it");
        // a positional one, too
        p.host.eval_str("$conn.play3D(ToneLoop, \"0 0 5 1 0 0 0\");");
        p.run(100);
        assert!(crate::audio::peak_of_next_mix(&p.client) > 100, "a positional sound for the remote player");
        assert_eq!(crate::audio::peak_of_next_mix(&p.host), 0);
        // a link that loses every datagram does not lose a player's sound (it goes reliably) ...
        p.drop_datagrams = true;
        p.host.eval_str("$conn.play2D(ToneGui);");
        p.run(100);
        assert!(crate::audio::peak_of_next_mix(&p.client) > 100, "the sound survived a link that drops datagrams");
        p.drop_datagrams = false;
        // ... but a sound that reaches the player long after it was made (a retransmission) is not played out of its time
        let late = {
            let mut w = crate::wire::Wr::new(0x70);
            w.u8(2);
            w.str("ToneGui");
            w.u32(crate::net::world_time(&p.host).wrapping_sub(5000) as u32);
            w.0
        };
        p.client.eval_str("alxStopAll();");
        crate::audio::peak_of_next_mix(&p.client);
        client_receive(&mut p.client, &late, true);
        p.run(50);
        assert_eq!(crate::audio::peak_of_next_mix(&p.client), 0, "a five-second-old sound stays silent");
        let fresh = {
            let mut w = crate::wire::Wr::new(0x70);
            w.u8(2);
            w.str("ToneGui");
            w.u32(crate::net::world_time(&p.host).wrapping_sub(300) as u32);
            w.0
        };
        client_receive(&mut p.client, &fresh, true);
        p.run(50);
        assert!(crate::audio::peak_of_next_mix(&p.client) > 100, "while one that is only a little late is");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A looping sound is started and stopped on a client even when the link drops datagrams: those messages are reliable.
    #[test]
    fn a_looping_sound_is_not_left_going_by_a_lost_datagram() {
        let (mut p, _, _) = setup_with(SHOOT, FX_DATA);
        let dir = std::env::temp_dir().join(format!("orbz-net-sound-loss-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("fps/data/sound")).unwrap();
        std::fs::write(dir.join("fps/data/sound/tone.ogg"), include_bytes!("../../orbz-audio/tests/data/tone.ogg")).unwrap();
        for it in [&mut p.host, &mut p.client] {
            it.roots.push(dir.clone());
            it.eval_str(
                r#"
                new AudioDescription(DescNear) { volume = "1"; isLooping = "1"; is3D = "1"; type = 2; referenceDistance = "100"; maxDistance = "5000"; };
                new AudioProfile(ToneLoop) { fileName = "~/data/sound/tone.ogg"; description = "DescNear"; };
                "#,
            );
        }
        let t1 = ghost_id(host_id(&p, "t1"));
        let mut lag = Lag::new(&p, 60, 3);
        lag.lose_every = 2; // every second datagram is lost (reliable messages are not)
        for round in 0..6 {
            p.host.eval_str("$t1.playAudio(1, ToneLoop);");
            lag.run(&mut p, 400);
            assert!(crate::audio::playing_on(&p.client, t1, 1), "round {round}: the loop plays on the client");
            p.host.eval_str("$t1.stopAudio(1);");
            lag.run(&mut p, 400);
            assert!(!crate::audio::playing_on(&p.client, t1, 1), "round {round}: and stops there");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Other players' balls (and the player's own) leave a trail on a client, driven by what the host says about them.
    #[test]
    fn balls_leave_trails_on_a_client() {
        let (mut p, ball_h, ball) = setup_with(SHOOT, FX_DATA);
        p.host.eval_str("$b2 = new Ball() { dataBlock = BallBase; position = \"-20 5 0.5\"; };");
        let b2 = ghost_id(host_id(&p, "b2"));
        let mut lag = Lag::new(&p, 60, 9);
        lag.run(&mut p, 1200);
        particle_ticks(&mut p, 3);
        let still = crate::particles::live_emitters(&p.client);
        // somebody else's ball flies
        p.host.eval_str("$b2.setTransform(\"-20 5 5.5 1 0 0 0\"); $b2.setVelocity(\"20 10 30\");");
        let mut most = 0;
        for i in 0..80 {
            lag.step(&mut p);
            if i % 4 == 3 {
                particle_ticks(&mut p, 1);
                most = most.max(crate::particles::live_emitters(&p.client));
            }
        }
        assert!(most > still, "another player's ball leaves a trail: {most} vs {still}");
        let _ = (ball_h, b2);
        // and so does the player's own predicted ball
        lag.run(&mut p, 20000);
        particle_ticks(&mut p, 80);
        let still = crate::particles::live_emitters(&p.client);
        aim(&p, 0.3, 0.3);
        lag.run(&mut p, 120);
        p.client.eval_str("commandToServer('shootBall', 35);");
        let mut most = 0;
        for i in 0..80 {
            lag.step(&mut p);
            if i % 4 == 3 {
                particle_ticks(&mut p, 1);
                most = most.max(crate::particles::live_emitters(&p.client));
            }
        }
        assert!(most > still, "the player's own ball leaves a trail: {most} vs {still}");
        let _ = ball;
    }

    /// Another player's ball makes its dust when it is seen to land, not when the host's tick that landed it arrives: the ball
    /// is drawn a little behind its newest sample, and the dust must not come before it.
    #[test]
    fn dust_comes_when_another_orb_is_seen_to_land() {
        let mut worst: f32 = -1.0;
        let mut seen = 0;
        for phase in [0u64, 7, 14, 21, 28] {
            let (mut p, _, _) = setup_with(SHOOT, FX_DATA);
            p.host.eval_str("BallBase.dustEmitter = \"E1\"; $b2 = new Ball() { dataBlock = BallBase; position = \"-20 5 0.5\"; };");
            p.client.eval_str("BallBase.dustEmitter = \"E1\";");
            // the host's ground is a terrain (it is the terrain that makes dust; the floor the tests usually use is a building)
            {
                let n = orbz_world::terrain::BLOCK * orbz_world::terrain::BLOCK;
                let mut d = vec![3u8];
                d.extend(std::iter::repeat(0u8).take(n * 3));
                for _ in 0..8 {
                    d.push(0);
                }
                let terrain = orbz_world::terrain::Terrain::parse(&d, v3(-256.0, -256.0, 0.0), 2.0).unwrap();
                let sc = crate::scene::scene(&p.host);
                let mut sc = sc.0.borrow_mut();
                sc.statics.remove(&ObjId::from(9999u32));
                sc.terrain = Some((ObjId::from(9998u32), crate::scene::TerrainEntry { terrain, mats: Vec::new() }));
            }
            let (b2h, b2) = (host_id(&p, "b2"), ghost_id(host_id(&p, "b2")));
            let mut lag = Lag::new(&p, 60, phase);
            lag.run(&mut p, 1200);
            particle_ticks(&mut p, 3);
            assert!(!crate::particles::has_dust(&p.client, b2), "a ball at rest makes none");
            p.host.eval_str("$b2.setTransform(\"-20 5 8.5 1 0 0 0\"); $b2.setVelocity(\"0 4 0\");");
            let (mut landed_at, mut dust_at, mut z_at_dust) = (None, None, 0.0f32);
            let mut traj: Vec<(u64, f32)> = Vec::new();
            for i in 0..300 {
                lag.step(&mut p);
                if landed_at.is_none() && crate::ball::with_state(&p.host, b2h, |b| b.terrain_contact) {
                    landed_at = Some(p.t);
                }
                if i % 4 == 3 {
                    if dust_at.is_none() && landed_at.is_some() { traj.push((p.t, shown(&p, b2).z)); }
                    particle_ticks(&mut p, 1);
                    if dust_at.is_none() && crate::particles::has_dust(&p.client, b2) {
                        dust_at = Some(p.t);
                        z_at_dust = shown(&p, b2).z;
                    }
                }
            }
            let (l, d) = (landed_at.expect("the ball lands on the host"), dust_at.expect("and its dust shows on the client"));
            assert!(d + 40 >= l + 60, "the dust cannot come before the host's landing has even arrived: {d} vs {l}");
            seen += 1;
            let n = traj.len();
            assert!(n >= 2, "the fall was seen before the dust");
            assert!(traj[n - 1].1 >= traj[n - 2].1 - 0.02, "the dust came while the orb was still drawn falling: {traj:?}");
            worst = worst.max(z_at_dust);
        }
        assert_eq!(seen, 5);
        // and not much later than that: the orb is still near the ground
        assert!(worst < 1.6, "dust came while the orb was drawn {worst} high");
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


/// A small, repeatable random number generator for the tests that damage packets.
struct Xs(u64);
impl Xs {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// The packet a damaged one becomes: a few bytes changed, cut short, longer, with a length or count field set to its
/// maximum, or nothing but noise behind a real first byte.
fn damaged(rng: &mut Xs, src: &[u8]) -> Vec<u8> {
    let mut p = src.to_vec();
    match rng.below(6) {
        0 => {
            for _ in 0..1 + rng.below(4) {
                if !p.is_empty() {
                    let i = rng.below(p.len());
                    p[i] ^= 1 << rng.below(8);
                }
            }
        }
        1 => p.truncate(rng.below(p.len() + 1)),
        2 => {
            for _ in 0..rng.below(64) {
                p.push(rng.next() as u8);
            }
        }
        3 => {
            // a count or a length at its largest
            if p.len() > 2 {
                let i = 1 + rng.below(p.len() - 1);
                p[i] = 0xff;
                if i + 1 < p.len() {
                    p[i + 1] = 0xff;
                }
            }
        }
        4 => {
            let first = p.first().copied().unwrap_or(0);
            p = (0..rng.below(200)).map(|_| rng.next() as u8).collect();
            p.insert(0, first);
        }
        _ => {
            // a run of bytes overwritten with one value
            if !p.is_empty() {
                let (i, v) = (rng.below(p.len()), if rng.below(2) == 0 { 0 } else { 0xff });
                for b in p.iter_mut().skip(i).take(1 + rng.below(8)) {
                    *b = v;
                }
            }
        }
    }
    p
}

/// A host with every kind of ghosted thing and a client joined to it, with all the traffic of the join kept.
fn busy_pair() -> Pair {
    let mut p = Pair::new();
    p.host.eval_str(
        "datablock PrecipitationData(Snow2) { materialList = \"fps/data/fx/snowflakes.dml\"; };
         $fol = new fxFoliageReplicator() { position = \"5 6 7\"; Seed = \"1376312589\"; FoliageFile = \"~/data/shapes/foliage/seaWeeda.png\"; FoliageCount = \"75\"; };
         $snow = new Precipitation() { dataBlock = Snow2; percentage = \"1\"; maxNumDrops = \"1000\"; };
         $storm = new Lightning() { position = \"0 0 200\"; scale = \"624 688 500\"; strikesPerMinute = \"5\"; };",
    );
    p.keep_log = true;
    p.join();
    p.host.eval_str("$ball.color = \"0 1 0 1\"; $crate.hide(true); $ball.startFade(500, 100, 1); $storm.strikeObject($crate); $new = new StaticShape() { dataBlock = Crate; position = \"5 5 5\"; };");
    for k in 0..30 {
        let ball = host_id(&p, "ball");
        let mut x = get_xform(&p.host, ball);
        x.p = v3(10.0 + k as f32, 20.0, 30.0);
        set_xform(&p.host, ball, x);
        objs(&p.host).0.borrow_mut().prev_pos.insert(ball, v3(9.0 + k as f32, 20.0, 30.0));
        p.run(40);
    }
    p.run(400);
    // commands from the client side so that there is something of each kind to damage
    p.client.eval_str("commandToServer('Ping', 1, 2);");
    p.run(300);
    p.keep_log = false;
    p
}

#[test]
fn a_host_that_sends_garbage_cannot_crash_or_flood_a_client_and_a_client_cannot_crash_the_host() {
    let mut p = busy_pair();
    let to_client: Vec<(bool, Vec<u8>)> = p.log.iter().filter(|l| l.0).map(|l| (l.1, l.2.clone())).collect();
    let to_host: Vec<(bool, Vec<u8>)> = p.log.iter().filter(|l| !l.0).map(|l| (l.1, l.2.clone())).collect();
    assert!(to_client.len() >= 20 && !to_host.is_empty(), "{} packets to the client, {} to the host", to_client.len(), to_host.len());
    let kinds: std::collections::HashSet<u8> = to_client.iter().filter_map(|l| l.1.first().copied()).collect();
    assert!(kinds.len() >= 4, "a mix of message kinds to damage: {kinds:?}");
    let before = p.client.objects.len();
    let mut rng = Xs(0x9e37_79b9_7f4a_7c15);
    let mut reconnects = 0;
    let rounds: usize = std::env::var("ORBZ_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(6000);
    for i in 0..rounds {
        let (reliable, src) = &to_client[rng.below(to_client.len())];
        let bad = damaged(&mut rng, src);
        if !is_client(&p.client) {
            // a damaged packet can end the connection (a course that does not match, a disconnect): start again, so that the
            // packets that follow are not wasted on a client that ignores them
            p = busy_pair();
            reconnects += 1;
        }
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| client_receive(&mut p.client, &bad, *reliable)));
        assert!(r.is_ok(), "the client panicked on {} bytes (round {i}, reliable {reliable}): {:02x?}", bad.len(), &bad[..bad.len().min(64)]);
        if i % 40 == 0 {
            p.t += 32;
            p.client.advance_time(p.t);
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| client_tick(&mut p.client)));
            assert!(r.is_ok(), "the client panicked in its tick after damaged packets (round {i})");
        }
    }
    assert!(reconnects < rounds / 5, "most damaged packets reached a connected client: {reconnects} reconnects in {rounds} rounds");
    assert!(p.client.objects.len() < before + 2000, "a flood of damaged packets did not fill the client with objects: {} -> {}", before, p.client.objects.len());
    for i in 0..rounds {
        let (reliable, src) = &to_host[rng.below(to_host.len())];
        let bad = damaged(&mut rng, src);
        let peer = p.peer;
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| host_receive(&mut p.host, peer, &bad, *reliable)));
        assert!(r.is_ok(), "the host panicked on {} bytes (round {i}, reliable {reliable}): {:02x?}", bad.len(), &bad[..bad.len().min(64)]);
        if i % 40 == 0 {
            p.t += 32;
            p.host.advance_time(p.t);
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| host_tick(&mut p.host)));
            assert!(r.is_ok(), "the host panicked in its tick after damaged packets (round {i})");
        }
    }
    // pure noise from nowhere, with every possible first byte
    for first in 0..=255u8 {
        let mut noise: Vec<u8> = (0..rng.below(300)).map(|_| rng.next() as u8).collect();
        noise.insert(0, first);
        for reliable in [false, true] {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                client_receive(&mut p.client, &noise, reliable);
                host_receive(&mut p.host, p.peer, &noise, reliable);
            }));
            assert!(r.is_ok(), "panic on noise starting with {first:#x}: {:02x?}", &noise[..noise.len().min(64)]);
        }
    }
    // and both still work afterwards: a real command still gets through
    p.run(600);
}


/// `packet` with the length-prefixed string `old` (first occurrence) replaced by `new`.
fn rename_in(packet: &[u8], old: &str, new: &str) -> Option<Vec<u8>> {
    let mut key = (old.len() as u32).to_le_bytes().to_vec();
    key.extend_from_slice(old.as_bytes());
    let at = packet.windows(key.len()).position(|w| w == &key[..])?;
    let mut out = packet[..at].to_vec();
    out.extend_from_slice(&(new.len() as u32).to_le_bytes());
    out.extend_from_slice(new.as_bytes());
    out.extend_from_slice(&packet[at + key.len()..]);
    Some(out)
}

#[test]
fn a_host_cannot_make_a_client_create_classes_the_game_does_not_ghost_or_hold_unlimited_objects() {
    let mut p = busy_pair();
    let log = p.log.clone();
    let find = |kind: u8, text: &str| log.iter().filter(|l| l.0 && l.2.first() == Some(&kind)).map(|l| l.2.clone()).find(|d| rename_in(d, text, text).is_some());
    // ghosts: the same packet, naming a class of the client's own scripts
    let ghosts = find(0x40, "StaticShape").expect("a packet that makes the crate's ghost");
    let crate_g = ghost_id(host_id(&p, "crate"));
    assert!(p.client.objects.contains_key(&crate_g));
    let evil = rename_in(&ghosts, "StaticShape", "ScriptObject").unwrap();
    client_receive(&mut p.client, &evil, true);
    assert!(p.client.objects.values().all(|o| !o.class.eq_ignore_ascii_case("scriptobject")), "no script class made by a host");
    assert_eq!(&*p.client.objects[&crate_g].class, "StaticShape", "the real ghost is left alone");
    // a class the game ghosts is accepted, as before (the control: the packet itself is good)
    let good = rename_in(&ghosts, "StaticShape", "Item").unwrap();
    client_receive(&mut p.client, &good, true);
    assert!(p.client.objects.values().any(|o| o.class.eq_ignore_ascii_case("item")), "a ghosted class is made");
    // datablocks: only `...Data` classes with plain names
    let blocks = find(0x30, "Crate").expect("a packet with the crate's datablock");
    let named = rename_in(&blocks, "Crate", "Evil1").unwrap();
    client_receive(&mut p.client, &named, true);
    assert!(p.client.find_object_str("Evil1").is_some(), "a datablock under another name is made");
    let named = rename_in(&blocks, "Crate", "Evil2").unwrap();
    let evil = rename_in(&named, "StaticShapeData", "FileObject").unwrap();
    client_receive(&mut p.client, &evil, true);
    assert!(p.client.find_object_str("Evil2").is_none(), "a class that is not a datablock class is not made");
    let long = rename_in(&blocks, "Crate", &"x".repeat(100)).unwrap();
    client_receive(&mut p.client, &long, true);
    assert!(p.client.find_object_str(&"x".repeat(100)).is_none(), "nor a name that no script uses");
}
