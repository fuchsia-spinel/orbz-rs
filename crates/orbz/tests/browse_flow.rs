//! The server browser and hosting functions against a fake master server and a real UDP responder.

use orbz::netobj::{pump, NetState};
use orbz::state::init_with;
use orbz_net::client::{ClientConfig, Connector, Stream};
use orbz_net::query::probe;
use orbz_net::{Target, TlsPolicy};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use torquescript::{Interp, Value};

struct PlainConnector;
impl Connector for PlainConnector {
    fn connect(&self, addrs: &[SocketAddr], _t: &Target, timeout: Duration, poll: Duration) -> Result<Box<dyn Stream>, String> {
        let s = TcpStream::connect_timeout(&addrs[0], timeout).map_err(|e| e.to_string())?;
        s.set_read_timeout(Some(poll)).ok();
        Ok(Box::new(s))
    }
}

/// Fake master: answers `list` with the given payload, records every request (body + auth header).
fn fake_master(list_payload: String) -> (u16, Arc<Mutex<Vec<(String, Option<String>)>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let log = Arc::new(Mutex::new(Vec::new()));
    let log2 = log.clone();
    std::thread::spawn(move || {
        for conn in l.incoming() {
            let Ok(mut s) = conn else { break };
            s.set_read_timeout(Some(Duration::from_secs(5))).ok();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            let (head_end, len) = loop {
                let n = s.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break (0, 0);
                }
                got.extend_from_slice(&buf[..n]);
                if let Some(p) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&got[..p]).to_lowercase();
                    let len = head.lines().find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                    if got.len() >= p + 4 + len {
                        break (p + 4, len);
                    }
                }
            };
            if head_end == 0 {
                continue;
            }
            let head = String::from_utf8_lossy(&got[..head_end]).to_string();
            let body = String::from_utf8_lossy(&got[head_end..head_end + len]).to_string();
            let auth = head.lines().find_map(|l| l.strip_prefix("Authorization: ").map(|v| v.trim().to_string()));
            log2.lock().unwrap().push((body.clone(), auth.clone()));
            let (status, payload) = if auth.as_deref() != Some("Bearer TOK_abc-123") {
                ("401 Unauthorized", "0^8".to_string())
            } else if body.starts_with("d=list^") {
                ("200 OK", list_payload.clone())
            } else if body.starts_with("d=listi^") {
                ("200 OK", "0^-1".to_string()) // a master from before the verbose list
            } else if body.starts_with("d=natinfo") {
                ("200 OK", "0^-1".to_string())
            } else {
                ("200 OK", "1".to_string())
            };
            let b = format!("Response: {}\r\n", payload);
            let _ = write!(s, "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", status, b.len(), b);
        }
    });
    (port, log)
}

fn interp(port: u16, sign_in: bool) -> Interp {
    let mut cfg = ClientConfig::new(Arc::new(PlainConnector));
    cfg.tls_policy = TlsPolicy::Always;
    cfg.request_timeout = Duration::from_secs(5);
    let mut it = Interp::new();
    it.roots.clear();
    init_with(&mut it, NetState::with_config(cfg), orbz::crypto::CryptoState::none());
    orbz::register_all(&mut it);
    let server = format!("https://127.0.0.1:{}", port);
    it.set_global("pref::Net::RankServer", server.clone());
    if sign_in {
        it.eval_str(&format!("setAuthToken(\"TOK_abc-123\", \"{}\");", server));
    }
    it.eval_str(
        "function onServerQueryStatus(%s, %m, %v) { $status = %s; $msg = %m; $done = 1; }",
    );
    it
}

fn run_until_done(it: &mut Interp) {
    it.set_global("done", 0.0);
    let t0 = Instant::now();
    while it.get_global("done").as_num() == 0.0 {
        pump(it);
        let t = it.sim_time + 10;
        it.advance_time(t);
        assert!(t0.elapsed() < Duration::from_secs(10), "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn free_udp_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// A hosting interpreter: a server called `name` on a free port, with one player.
fn host(name: &str) -> (Interp, u16) {
    let mut it = Interp::new();
    it.roots.clear();
    init_with(&mut it, NetState::with_config(ClientConfig::new(Arc::new(PlainConnector))), orbz::crypto::CryptoState::none());
    orbz::register_all(&mut it);
    let port = free_udp_port();
    it.set_global("Pref::Server::Name", name);
    it.set_global("Pref::Server::MaxPlayers", 10.0);
    it.set_global("Pref::Server::RegionMask", 2.0);
    it.set_global("Server::GameType", "Orbz");
    it.set_global("Server::MissionType", "Lobby");
    it.set_global("Server::MissionName", "Bob\t3\nAnn\t");
    it.set_global("Server::PlayerCount", 2.0);
    assert_eq!(it.eval_str(&format!("return setNetPort({});", port)).as_num(), 1.0);
    it.eval_str("allowConnections(1);");
    (it, port)
}

#[test]
fn a_hosting_game_answers_queries_with_its_script_state() {
    let (mut it, port) = host("Bob's lobby");
    let addr: SocketAddr = format!("127.0.0.1:{}", port).parse().unwrap();
    let found = probe(&[addr], Duration::from_secs(2)).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "Bob's lobby");
    assert_eq!(found[0].info.mission_type, "Lobby");
    assert_eq!(found[0].info.players, 2);
    assert_eq!(found[0].info.max_players, 10);
    assert_eq!(found[0].info.mission_name, "Bob\t3\nAnn\t");
    // the answer follows the script: a player joins, the mission starts
    it.set_global("Server::PlayerCount", 3.0);
    it.set_global("Server::MissionType", "In Progress");
    let t = it.sim_time + 1000;
    it.advance_time(t);
    pump(&mut it);
    let found = probe(&[addr], Duration::from_secs(2)).unwrap();
    assert_eq!((found[0].info.players, found[0].info.mission_type.as_str()), (3, "In Progress"));
    // and stops answering when the server is shut down
    it.eval_str("allowConnections(0);");
    assert!(probe(&[addr], Duration::from_millis(400)).unwrap().is_empty());
}

#[test]
fn the_browser_lists_what_the_master_names_and_the_servers_answer() {
    let (_h1, p1) = host("Alpha");
    let (_h2, p2) = host("Beta");
    let payload = format!("1^3^127.0.0.1^{}^127.0.0.1^{}^127.0.0.1^{}", p1, p2, free_udp_port()); // the third is dead
    let (mport, log) = fake_master(payload);
    let mut it = interp(mport, true);
    it.eval_str("queryMasterServer(0, \"Orbz\", \"Any\", 0, 100, 100, 2, 1000, 100, 0, 1);");
    run_until_done(&mut it);
    assert_eq!(it.get_global("status").as_string(), "done");
    assert_eq!(it.eval_str("return getServerCount();").as_num(), 2.0);
    let mut names = Vec::new();
    for i in 0..2 {
        it.eval_str(&format!("setServerInfo({});", i));
        names.push(it.get_global("ServerInfo::Name").as_string());
        assert_eq!(it.get_global("ServerInfo::PlayerCount").as_num(), 2.0);
        assert_eq!(it.get_global("ServerInfo::MissionType").as_string(), "Lobby");
        assert!(it.get_global("ServerInfo::Address").as_string().starts_with("IP:127.0.0.1:"));
        assert!(it.get_global("ServerInfo::Ping").as_num() < 1000.0);
    }
    names.sort();
    assert_eq!(names, vec!["Alpha", "Beta"]);
    // the request carried the session token and the filters
    // (a master without the verbose list gets the plain one)
    let log = log.lock().unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!(log[0].0, "d=listi^Orbz^Any^0^100^2^210^0^100^100");
    assert_eq!(log[1].0, "d=list^Orbz^Any^0^100^2^210^0^100^100");
    assert!(log.iter().all(|l| l.1.as_deref() == Some("Bearer TOK_abc-123")));
}

#[test]
fn without_a_session_the_browser_reports_an_error_and_sends_nothing() {
    let (mport, log) = fake_master("1^0".into());
    let mut it = interp(mport, false);
    it.eval_str("queryMasterServer(0, \"Orbz\", \"Any\", 0, 100, 100, 2, 1000, 100, 0, 1);");
    run_until_done(&mut it);
    assert_eq!(it.get_global("status").as_string(), "error");
    assert!(it.get_global("msg").as_string().contains("signed in"));
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn a_master_that_says_not_signed_in_is_an_error() {
    // token the fake master does not accept
    let (mport, _log) = fake_master("1^0".into());
    let mut it = interp(mport, false);
    let server = it.get_global("pref::Net::RankServer").as_string();
    it.eval_str(&format!("setAuthToken(\"WRONG\", \"{}\");", server));
    it.eval_str("queryMasterServer(0, \"Orbz\", \"Any\", 0, 100, 100, 2, 1000, 100, 0, 1);");
    run_until_done(&mut it);
    assert_eq!(it.get_global("status").as_string(), "error");
    assert!(it.get_global("msg").as_string().contains("not signed in"));
}

#[test]
fn cancelling_a_query_drops_its_result() {
    let (_h, p) = host("Alpha");
    let (mport, _log) = fake_master(format!("1^1^127.0.0.1^{}", p));
    let mut it = interp(mport, true);
    it.eval_str("queryMasterServer(0, \"Orbz\", \"Any\", 0, 100, 100, 2, 1000, 100, 0, 1); cancelServerQuery();");
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(800) {
        pump(&mut it);
        let t = it.sim_time + 10;
        it.advance_time(t);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(it.get_global("done").as_num(), 0.0);
    assert_eq!(it.eval_str("return getServerCount();").as_num(), 0.0);
}

#[test]
fn heartbeat_announces_the_port_with_the_token_and_unlists_when_stopped() {
    let (mport, log) = fake_master("1^0".into());
    let mut it = interp(mport, true);
    let port = free_udp_port();
    it.eval_str(&format!("setNetPort({}); allowConnections(1); startHeartbeat();", port));
    let t0 = Instant::now();
    while log.lock().unwrap().len() < 2 && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    // a master without NAT support: the plain address is announced
    assert_eq!(log.lock().unwrap()[0].0, "d=natinfo");
    assert_eq!(log.lock().unwrap()[1].0, format!("d=heartbeat^{}", port));
    assert_eq!(log.lock().unwrap()[1].1.as_deref(), Some("Bearer TOK_abc-123"));
    // then it asks for the key the master signs this listing's join tickets with
    while log.lock().unwrap().len() < 3 && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(log.lock().unwrap()[2].0, format!("d=ticketkey^{}", port));
    it.eval_str("stopHeartbeat();");
    while log.lock().unwrap().len() < 4 && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(log.lock().unwrap()[3].0, format!("d=unlist^{}", port));
    let _ = Value::default();
}

#[test]
fn a_port_in_use_is_refused_so_the_script_tries_the_next() {
    let taken = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let (mut it, _) = host("x");
    assert_eq!(it.eval_str(&format!("return setNetPort({});", port)).as_num(), 0.0);
}

#[test]
fn a_game_that_moves_to_its_lan_address_between_two_passes_is_stored_once() {
    // The search runs the Internet query and then the LAN one; the game's own list merges the two answers for one game into
    // one entry whose address can change in between. The script must not keep both.
    let mut it = Interp::new();
    it.register_fn("getservercount", |it, _| it.get_global("T::n"));
    it.register_fn("setserverinfo", |it, a| {
        let i = a.first().map(|v| v.as_num()).unwrap_or(0.0) as usize;
        let addr = it.get_global(&format!("T::addr{}", i));
        it.set_global("ServerInfo::Address", addr);
        Value::default()
    });
    let (src, _) = (include_str!("../scripts/base/fps/client/scripts/masterServer.cs"), ());
    it.eval_str(src);
    it.eval_str("$masterServer_version = \"Any\"; $masterServer_queryInProgress = 1; $masterServer_count = 0;");
    // first pass: the master's outside address
    it.set_global("T::n", 1.0);
    it.set_global("T::addr0", "IP:203.0.113.5:40000");
    it.eval_str("masterServer_storeResults();");
    assert_eq!(it.get_global("masterServer_count").as_num(), 1.0);
    // second pass: the same game, now under the address that answered on the LAN, and another game
    it.set_global("T::n", 2.0);
    it.set_global("T::addr0", "IP:192.168.1.20:28000");
    it.set_global("T::addr1", "IP:198.51.100.7:28000");
    it.eval_str("masterServer_storeResults();");
    assert_eq!(it.get_global("masterServer_count").as_num(), 2.0);
    assert_eq!(it.get_global("masterServer_address0").as_string(), "IP:192.168.1.20:28000");
    assert_eq!(it.get_global("masterServer_address1").as_string(), "IP:198.51.100.7:28000");
}
