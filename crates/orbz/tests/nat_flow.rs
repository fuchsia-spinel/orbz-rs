//! Hosting and joining through the real Python master (server/orbz_server): the host announces the mapping of its game
//! socket, the master lists it with its details, and `connect()` brokers a path. The master is reached over plain HTTP
//! on loopback (see server/tests/plain_http_master.py); everything else is the code the game runs.
//! Skipped when python3 is not installed. `ORBZ_SERVER_DIR` names the `server` directory if the crate is built elsewhere.

use orbz::netobj::NetState;
use orbz::state::{init_with, state};
use orbz_net::client::{ClientConfig, Connector, Stream};
use orbz_net::link::{HubEvent, Route};
use orbz_net::{Target, TlsPolicy};
use std::io::{BufRead, BufReader};
use std::net::{SocketAddr, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use torquescript::Interp;

struct PlainConnector;
impl Connector for PlainConnector {
    fn connect(&self, addrs: &[SocketAddr], _t: &Target, timeout: Duration, poll: Duration) -> Result<Box<dyn Stream>, String> {
        let s = TcpStream::connect_timeout(&addrs[0], timeout).map_err(|e| e.to_string())?;
        s.set_read_timeout(Some(poll)).ok();
        Ok(Box::new(s))
    }
}

struct Master {
    child: Child,
    http: u16,
    host_tok: String,
    client_tok: String,
}
impl Drop for Master {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}

fn master(extra: &[&str]) -> Option<Master> {
    let dir = std::env::var("ORBZ_SERVER_DIR").unwrap_or_else(|_| format!("{}/../../server", env!("CARGO_MANIFEST_DIR")));
    let script = format!("{}/tests/plain_http_master.py", dir);
    assert!(std::path::Path::new(&script).exists(), "{} not found (set ORBZ_SERVER_DIR)", script);
    let mut child = Command::new("python3").arg(&script).args(extra).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut line = String::new();
    BufReader::new(child.stdout.as_mut()?).read_line(&mut line).ok()?;
    let f: Vec<&str> = line.split_whitespace().collect();
    if f.first() != Some(&"READY") {
        return None;
    }
    Some(Master { http: f[1].parse().ok()?, host_tok: f[3].to_string(), client_tok: f[4].to_string(), child })
}

fn game(m: &Master, token: &str) -> Interp {
    let mut cfg = ClientConfig::new(Arc::new(PlainConnector));
    cfg.tls_policy = TlsPolicy::Always;
    cfg.request_timeout = Duration::from_secs(5);
    let mut it = Interp::new();
    it.roots.clear();
    init_with(&mut it, NetState::with_config(cfg), orbz::crypto::CryptoState::none());
    orbz::register_all(&mut it);
    let server = format!("https://127.0.0.1:{}", m.http);
    it.set_global("pref::Net::RankServer", server.clone());
    it.eval_str(&format!("setAuthToken(\"{}\", \"{}\");", token, server));
    it.eval_str(
        "function onServerQueryStatus(%s, %m, %v) { $status = %s; $msg = %m; $qdone = 1; }
         function disconnectedCleanup() { $cleanup = 1; }
         function showConnectionMessage(%m, %c) { $connmsg = %m; $conndone = 1; }
         function onConnectRequestTimedOut() { $connmsg = \"TIMEOUT\"; $conndone = 1; }",
    );
    it
}

fn spin(it: &mut Interp, secs: u64, mut done: impl FnMut(&mut Interp) -> bool) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(secs) {
        orbz::netobj::pump(it);
        let t = it.sim_time + 10;
        it.advance_time(t);
        if done(it) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

fn free_udp_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn host(m: &Master, name: &str) -> (Interp, u16) {
    let mut it = game(m, &m.host_tok);
    let port = free_udp_port();
    it.set_global("Pref::Server::Name", name);
    it.set_global("Pref::Server::MaxPlayers", 10.0);
    it.set_global("Pref::Server::RegionMask", 2.0);
    it.set_global("Server::GameType", "Orbz");
    it.set_global("Server::MissionType", "Lobby");
    it.set_global("Server::MissionName", "Tutorial Island");
    it.set_global("Server::PlayerCount", 3.0);
    assert_eq!(it.eval_str(&format!("return setNetPort({});", port)).as_num(), 1.0);
    it.eval_str("allowConnections(1); startHeartbeat();");
    (it, port)
}

/// Browse until the master lists one game (the host's heartbeat, the master's verification and its details round trip take a moment).
fn browse_until_listed(c: &mut Interp) {
    let t0 = Instant::now();
    loop {
        c.set_global("qdone", 0.0);
        c.eval_str("queryMasterServer(0, \"Orbz\", \"Any\", 0, 100, 100, 2, 1000, 100, 0, 1);");
        assert!(spin(c, 10, |it| it.get_global("qdone").as_num() != 0.0), "browse timed out");
        assert_eq!(c.get_global("status").as_string(), "done", "{}", c.get_global("msg").as_string());
        if c.eval_str("return getServerCount();").as_num() >= 1.0 {
            return;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "the host never appeared in the master's list");
        std::thread::sleep(Duration::from_millis(300));
    }
}

#[test]
fn a_hosted_game_is_listed_with_its_details_and_a_client_can_open_a_path_to_it() {
    let Some(m) = master(&[]) else {
        eprintln!("python3 not available: skipped");
        return;
    };
    let (mut h, port) = host(&m, "Rusty Host");
    let mut c = game(&m, &m.client_tok);
    browse_until_listed(&mut c);
    c.eval_str("setServerInfo(0);");
    assert_eq!(c.get_global("ServerInfo::Name").as_string(), "Rusty Host");
    assert_eq!(c.get_global("ServerInfo::MissionName").as_string(), "Tutorial Island");
    assert_eq!(c.get_global("ServerInfo::PlayerCount").as_num(), 3.0);
    let addr = c.get_global("ServerInfo::Address").as_string();
    assert_eq!(addr, format!("IP:127.0.0.1:{}", port), "the master lists the mapping it saw for the game socket");
    // a game that answers us directly is joined directly (see the LAN test below); this one is a host behind a router that did not
    // answer, so it is reached over the path the master brokers
    state(&mut c).browse.results_for_tests()[0].via_master = true;

    // the client brokers a path, then opens an encrypted connection over it with the host's key from the master
    c.eval_str(&format!("connect(\"{}\", \"\", \"Player\", 0, 0);", addr));
    let mut hello = None;
    let ok = {
        let t0 = Instant::now();
        loop {
            for it in [&mut c, &mut h] {
                orbz::netobj::pump(it);
                let t = it.sim_time + 10;
                it.advance_time(t);
            }
            for e in state(&mut h).browse.hub_for_tests().expect("hub").poll() {
                if let HubEvent::Connected { hello: x, relayed, route, .. } = e {
                    assert!(!relayed);
                    assert!(matches!(route, Route::Nat(_)), "{:?}", route);
                    hello = Some(x);
                }
            }
            if hello.is_some() {
                break true;
            }
            if t0.elapsed() > Duration::from_secs(20) {
                break false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    assert!(ok, "the host never saw the client: {}", c.get_global("connmsg").as_string());
    let hello = hello.unwrap();
    let mut r = orbz_game::wire::Rd::new(&hello);
    assert_eq!(r.u32(), Some(orbz_game::net::PROTOCOL));
    assert_eq!(r.str().as_deref(), Some("Player"));
    // brokered by the master: the hello carries its signed ticket (password, claimed id, claimed rank, ticket)
    let (_pw, _id, _rank, ticket) = (r.str(), r.str(), r.str(), r.str().unwrap_or_default());
    assert_eq!(ticket.split('.').count(), 5, "no join ticket in the hello: {:?}", ticket);
    // the client's end reports the same
    spin(&mut c, 1, |_| false);
    assert!(state(&mut c).browse.link_for_tests().is_some());

    // stopping the heartbeat unlists the game (by the nonce it was announced with)
    h.eval_str("stopHeartbeat();");
    let t0 = Instant::now();
    loop {
        c.set_global("qdone", 0.0);
        c.eval_str("queryMasterServer(0, \"Orbz\", \"Any\", 0, 100, 100, 2, 1000, 100, 0, 1);");
        spin(&mut c, 10, |it| it.get_global("qdone").as_num() != 0.0);
        if c.eval_str("return getServerCount();").as_num() == 0.0 {
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(10), "still listed after unlist");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// A game found on the LAN (the list has it as it answered us, without the master's listing) is joined straight at that
/// address, with a ticket from the master that names the player: a direct connection with none would make the player a guest and the
/// match would not be ranked.
#[test]
fn a_game_found_on_the_lan_is_joined_directly_with_a_ticket_from_the_master() {
    let Some(m) = master(&[]) else { return };
    let (mut h, port) = host(&m, "Lan Host");
    let mut c = game(&m, &m.client_tok);
    browse_until_listed(&mut c);
    {
        let r = state(&mut c).browse.results_for_tests();
        assert_eq!(r[0].listed_at, Some(format!("127.0.0.1:{}", port).parse().unwrap()));
        // what a LAN-only search leaves: the game as it answered us, with no trace of the master's listing, so the host's key alone has to do
        // (127.0.0.2 would be another address of the same host here, but macOS has only 127.0.0.1 on loopback)
        r[0].listed_at = None;
        assert!(!r[0].via_master);
    }
    c.eval_str("setServerInfo(0);");
    let addr = c.get_global("ServerInfo::Address").as_string();
    assert_eq!(addr, format!("IP:127.0.0.1:{}", port));
    c.eval_str(&format!("connect(\"{}\", \"\", \"Player\", 0, 0);", addr));
    let mut hello = None;
    let t0 = Instant::now();
    while hello.is_none() && t0.elapsed() < Duration::from_secs(20) {
        for it in [&mut c, &mut h] {
            orbz::netobj::pump(it);
            let t = it.sim_time + 10;
            it.advance_time(t);
        }
        for e in state(&mut h).browse.hub_for_tests().expect("hub").poll() {
            if let HubEvent::Connected { hello: x, route, .. } = e {
                assert!(matches!(route, Route::Direct(_)), "went the long way round: {:?}", route);
                hello = Some(x);
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let hello = hello.expect("the host never saw the client");
    let mut r = orbz_game::wire::Rd::new(&hello);
    let _ = (r.u32(), r.str(), r.str(), r.str(), r.str());
    let ticket = r.str().unwrap_or_default();
    assert_eq!(ticket.split('.').count(), 5, "no join ticket in the hello");
    // the host can check it for the direct route (token 0) and it names the player
    let key = state(&mut h).browse.ticket_key_for_tests().expect("the host has the master's key");
    let t = orbz_net::ticket::verify(&key, 0, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(), &ticket).expect("ticket checks out");
    assert_eq!(t.name, "clientacct");
    assert!(orbz_net::ticket::verify(&key, 7, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(), &ticket).is_none());
}

#[test]
fn joining_a_game_that_is_not_listed_says_so() {
    let Some(m) = master(&[]) else { return };
    let mut c = game(&m, &m.client_tok);
    c.set_global("conndone", 0.0);
    c.eval_str("connect(\"IP:127.0.0.1:45678\", \"\", \"Player\", 0, 0);");
    assert!(spin(&mut c, 15, |it| it.get_global("conndone").as_num() != 0.0));
    assert!(c.get_global("connmsg").as_string().contains("no longer listed"), "{}", c.get_global("connmsg").as_string());
    assert_eq!(c.get_global("cleanup").as_num(), 1.0);
}

#[test]
fn joining_without_a_session_says_so() {
    let Some(m) = master(&[]) else { return };
    let mut c = game(&m, "BADTOKEN");
    c.set_global("conndone", 0.0);
    c.eval_str("connect(\"IP:127.0.0.1:45678\", \"\", \"Player\", 0, 0);");
    assert!(spin(&mut c, 15, |it| it.get_global("conndone").as_num() != 0.0));
    assert!(!c.get_global("connmsg").as_string().is_empty());
}
