//! Two interpreters in one process: a host that listens and a client that `connect()`s to it by address, over real UDP on
//! loopback with the encrypted link between them (no master server involved). Covers the glue between the browser
//! natives and the game's replication: host key lookup and pinning, the hello, rejection, ghosts and commands.

use orbz::netobj::{pump, NetState};
use orbz::state::init_with;
use std::time::{Duration, Instant};
use torquescript::Interp;

const HOST: &str = r#"
new SimGroup(ClientGroup);
datablock StaticShapeData(Crate) { shapeFile = "fps/data/shapes/crate.dts"; };
function GameConnection::onConnect(%c, %name, %id, %rank) {
    $joined = %name @ "/" @ %id @ "/" @ %rank;
    commandToClient(%c, 'Hello', %name);
    %c.transmitDataBlocks(1);
}
function GameConnection::onDataBlocksDone(%this, %s) { %this.activateGhosting(); }
function serverCmdPing(%c, %a) { $ping = %a; commandToClient(%c, 'Pong', %a); }
function GameConnection::onDrop(%c, %x) { $dropped = 1; }
$crate = new StaticShape() { dataBlock = Crate; position = "1 2 3"; };
"#;

const CLIENT: &str = r#"
function clientCmdHello(%n) { $hello = %n; }
function clientCmdPong(%a) { $pong = %a; }
function GameConnection::onConnectionAccepted(%this) { $accepted = 1; }
function onConnectRequestRejected(%m) { $rejected = %m; }
function disconnectedCleanup() { $cleanup = 1; }
function showConnectionMessage(%m, %c) { $connmsg = %m; }
function GameConnection::onConnectionDropped(%this, %m) { $droppedByHost = 1; }
"#;

fn game(script: &str) -> Interp {
    let mut it = Interp::new();
    it.roots.clear();
    init_with(&mut it, NetState::new(orbz::netobj::NetOptions::default()), orbz::crypto::CryptoState::none());
    orbz_game::install(&mut it);
    orbz::register_all(&mut it);
    it.eval_str(script);
    it
}

fn free_udp_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn run(a: &mut Interp, b: &mut Interp, secs: u64, mut done: impl FnMut(&mut Interp, &mut Interp) -> bool) -> bool {
    let t0 = Instant::now();
    let mut t = a.sim_time.max(b.sim_time);
    while t0.elapsed() < Duration::from_secs(secs) {
        for it in [&mut *a, &mut *b] {
            pump(it);
            it.advance_time(t);
            orbz_game::tick(it);
        }
        t += 10;
        if done(a, b) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

fn host(pw: &str, max: f64) -> (Interp, u16) {
    let mut h = game(HOST);
    let port = free_udp_port();
    h.set_global("Pref::Server::Password", pw);
    h.set_global("Pref::Server::MaxPlayers", max);
    h.set_global("Pref::Server::Name", "Loop");
    assert_eq!(h.eval_str(&format!("return setNetPort({});", port)).as_num(), 1.0);
    h.eval_str("allowConnections(1);");
    (h, port)
}

#[test]
fn a_client_joins_a_host_by_address_and_the_game_replicates() {
    let (mut h, port) = host("", 4.0);
    let mut c = game(CLIENT);
    c.eval_str(&format!("connect(\"IP:127.0.0.1:{}\", \"\", \"Ann\", \"12\", \"3\");", port));
    assert!(run(&mut h, &mut c, 15, |_, c| c.get_global("hello").as_string() == "Ann"), "no hello: {}", c.get_global("connmsg").as_string());
    // nobody vouches for a client that came straight to the host's address: it is a guest whatever it claimed (12, rank 3)
    assert_eq!(h.get_global("joined").as_string(), "Ann//0");
    assert_eq!(c.get_global("accepted").as_string(), "1");
    // the crate arrived as a ghost with the host's datablock
    assert!(run(&mut h, &mut c, 10, |_, c| c.find_object_str("Crate").is_some() && c.get_global("cleanup").as_string().is_empty()));
    // commands both ways
    c.eval_str("commandToServer('Ping', 42);");
    assert!(run(&mut h, &mut c, 5, |_, c| c.get_global("pong").as_string() == "42"));
    assert_eq!(h.get_global("ping").as_string(), "42");
    // the host's key was pinned on first use
    assert_eq!(c.get_global(&format!("pref::KnownHost_127_0_0_1_{}", port)).as_string().len(), 64);

    // the client leaves: the host notices
    c.eval_str("ServerConnection.delete();");
    assert!(run(&mut h, &mut c, 5, |h, _| h.get_global("dropped").as_string() == "1"), "the host never noticed the client leaving");
}

#[test]
fn a_wrong_password_and_a_full_server_are_refused_with_their_reasons() {
    let (mut h, port) = host("secret", 4.0);
    let mut c = game(CLIENT);
    c.eval_str(&format!("connect(\"IP:127.0.0.1:{}\", \"nope\", \"Ann\", \"12\", \"3\");", port));
    assert!(run(&mut h, &mut c, 15, |_, c| !c.get_global("rejected").as_string().is_empty()), "no rejection");
    assert_eq!(c.get_global("rejected").as_string(), "CHR_PASSWORD");
    assert_eq!(h.get_global("joined").as_string(), "", "the host must not have run onConnect");

    let (mut h2, port2) = host("", 1.0);
    h2.set_global("Server::PlayerCount", 1.0);
    let mut c2 = game(CLIENT);
    c2.eval_str(&format!("connect(\"IP:127.0.0.1:{}\", \"\", \"Bob\", \"1\", \"0\");", port2));
    assert!(run(&mut h2, &mut c2, 15, |_, c| !c.get_global("rejected").as_string().is_empty()));
    assert_eq!(c2.get_global("rejected").as_string(), "CR_SERVERFULL");
}

#[test]
fn a_host_whose_key_changed_is_not_trusted() {
    let (mut h, port) = host("", 4.0);
    let mut c = game(CLIENT);
    c.eval_str(&format!("connect(\"IP:127.0.0.1:{}\", \"\", \"Ann\", \"12\", \"3\");", port));
    assert!(run(&mut h, &mut c, 15, |_, c| c.get_global("accepted").as_string() == "1"));
    drop(h);
    c.eval_str("ServerConnection.delete();");
    let mut idle = game("");
    run(&mut c, &mut idle, 1, |_, _| false);

    // another host takes over the same address with a key of its own
    std::thread::sleep(Duration::from_millis(300));
    let mut h2 = game(HOST);
    h2.set_global("Pref::Server::MaxPlayers", 4.0);
    assert_eq!(h2.eval_str(&format!("return setNetPort({});", port)).as_num(), 1.0);
    h2.eval_str("allowConnections(1);");
    c.set_global("connmsg", "");
    c.eval_str(&format!("connect(\"IP:127.0.0.1:{}\", \"\", \"Ann\", \"12\", \"3\");", port));
    assert!(run(&mut h2, &mut c, 15, |_, c| !c.get_global("connmsg").as_string().is_empty()));
    assert!(c.get_global("connmsg").as_string().contains("security key"), "{}", c.get_global("connmsg").as_string());
    assert_eq!(h2.get_global("joined").as_string(), "");
}
