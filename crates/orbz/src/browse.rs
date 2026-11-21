//! Server browsing and hosting: the console functions the menus use to list games and to announce one.
//!
//! * `queryMasterServer(...)` asks the master server (HTTPS, signed in) for the listed games, then pings every one of
//!   them over UDP ([`orbz_net::query`]) for its name, players and ping. `queryLanServers(...)` does the same for
//!   games answering a broadcast. The results are read with `getServerCount()` / `setServerInfo(i)` (which fills
//!   `$ServerInfo::*`), and the script is told with `onServerQueryStatus("done" | "error", message, 0)`.
//! * `setNetPort(port)`, `allowConnections(1)`, `startHeartbeat()` / `stopHeartbeat()`, `refreshMasterServerList()`:
//!   a hosting game answers the UDP queries from the master and browsers (so it must be reachable on that UDP port)
//!   and tells the master it exists with `heartbeat^port` every two minutes (`unlist^port` when it stops).
//!   What the queries answer is read from the script globals every half second.
//!
//! * Behind a router: the hosting socket also speaks the NAT protocol ([`orbz_net::nat`]). The heartbeat tells the master
//!   the mapping its router gave that socket (the master learns it over UDP), the browser shows the master's details
//!   for hosts that do not answer a direct ping, and `connect(address, ...)` asks the master to broker a hole
//!   punch (or relay) to the host. See `docs/NETWORKING.md`.
//!
//! The master server never sees plain HTTP: everything goes through the same TLS-only `NetState` as the rank
//! server and carries the session token, so only signed-in players can list or announce games.

use crate::state::state;
use orbz_game::net::Identity;
use orbz_net::client::fetch;
use orbz_net::link::{prologue, Hub, HubEvent, HubHandle, Link, LinkEvent, Route};
use orbz_net::nat::{Client as NatClient, HostAgent, Path as NatPath};
use orbz_net::secure::{Close, HostKey};
use orbz_net::query::{discover_lan, probe, HostInfo, Probed, Responder, PROTOCOL_VERSION, STATUS_DEDICATED, STATUS_PASSWORDED};
use orbz_net::{Method, RequestSpec, Target, TlsPolicy};
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use torquescript::{Interp, Value};

const HEARTBEAT_EVERY: Duration = Duration::from_secs(120);
const PROBE_TIMEOUT: Duration = Duration::from_millis(2500);
/// With the master's own details for every host, a direct ping only adds the real ping time: wait less for it.
const PROBE_TIMEOUT_WITH_DETAILS: Duration = Duration::from_millis(1200);
const NAT_BIND_TIMEOUT: Duration = Duration::from_secs(4);
const NAT_PUNCH_TIMEOUT: Duration = Duration::from_secs(10);
/// Most servers one query will ping.
const MAX_SERVERS: usize = 200;

enum Done {
    Ok(Vec<Probed>),
    Err(String),
}

struct Heartbeat {
    stop: Arc<AtomicBool>,
    /// set to make the thread beat now (a player joined or left, a new mission): the master then re-reads the game's details
    wake: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Heartbeat {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // the thread sends the `unlist` and ends by itself; do not make the game wait for the network
        drop(self.thread.take());
    }
}

/// What a `connect()` attempt through the master ended with.
enum Joined {
    /// A path is open: the host's key, the NAT token (none for a direct path), and for a direct path its address, whose
    /// key is only trusted if it is the one seen the first time.
    Open { path: NatPath, key: Option<[u8; 32]>, token: Option<u64>, direct: Option<SocketAddr>, ticket: String },
    Failed { timed_out: bool, message: String },
}

impl BrowseState {
    /// The hosting game's NAT agent (for tests and the game transport).
    pub fn hub_for_tests(&self) -> Option<&HubHandle> {
        self.hub.as_ref()
    }
    pub fn link_for_tests(&self) -> Option<&Link> {
        self.link.as_ref()
    }
    pub fn ticket_key_for_tests(&self) -> Option<[u8; 32]> {
        self.ticket_key.lock().ok().and_then(|k| *k)
    }
    pub fn results_for_tests(&mut self) -> &mut Vec<Probed> {
        &mut self.results
    }
    pub fn agent_for_tests(&self) -> Option<Arc<HostAgent>> {
        self.agent.clone()
    }
}

pub struct BrowseState {
    tx: Sender<(u64, Done)>,
    rx: Receiver<(u64, Done)>,
    generation: u64,
    query_running: bool,
    cancel: Arc<AtomicBool>,
    results: Vec<Probed>,
    // ---- hosting
    port: u16,
    accepting: bool,
    info: Arc<Mutex<HostInfo>>,
    responder: Option<Responder>,
    heartbeat: Option<Heartbeat>,
    last_info_update: u64,
    agent: Option<Arc<HostAgent>>,
    join_tx: Sender<Joined>,
    join_rx: Receiver<Joined>,
    joining: bool,
    /// The host's side of encrypted game connections, while hosting.
    hub: Option<HubHandle>,
    /// The client's encrypted connection to the host it joined.
    link: Option<Link>,
    /// What `connect()` asked for, sent to the host with the handshake.
    hello: [String; 4],
    /// The key the master gave this host for checking the join tickets of the players it brokers (see `orbz_net::ticket`).
    ticket_key: Arc<Mutex<Option<[u8; 32]>>>,
    /// the master's clock minus this machine's, in seconds, from the last `ticketkey` reply (None: the master did not say)
    clock_offset: Arc<Mutex<Option<i64>>>,
    /// Players being turned away: their rejection gets a moment to arrive before the link is closed.
    close_later: Vec<(u32, Instant)>,
}

impl Default for BrowseState {
    fn default() -> Self {
        let (tx, rx) = channel();
        let (join_tx, join_rx) = channel();
        BrowseState {
            tx,
            rx,
            generation: 0,
            query_running: false,
            cancel: Arc::new(AtomicBool::new(false)),
            results: Vec::new(),
            port: 0,
            accepting: false,
            info: Arc::new(Mutex::new(HostInfo::default())),
            responder: None,
            heartbeat: None,
            last_info_update: 0,
            agent: None,
            join_tx,
            join_rx,
            joining: false,
            hub: None,
            link: None,
            hello: Default::default(),
            ticket_key: Arc::new(Mutex::new(None)),
            clock_offset: Arc::new(Mutex::new(None)),
            close_later: Vec::new(),
        }
    }
}

fn num(a: &[Value], i: usize, default: f64) -> f64 {
    a.get(i).map(|v| v.as_num()).unwrap_or(default)
}

fn text(a: &[Value], i: usize) -> String {
    a.get(i).map(|v| v.as_string()).unwrap_or_default()
}

/// `"IP:1.2.3.4:28000"` (the form `connect()` takes), `"1.2.3.4:28000"` or `"host:28000"`.
pub fn parse_address(s: &str) -> Option<SocketAddr> {
    let s = s.trim();
    let s = s.strip_prefix("IP:").or_else(|| s.strip_prefix("ip:")).unwrap_or(s);
    s.to_socket_addrs().ok()?.next()
}

fn address_string(a: &SocketAddr) -> String {
    format!("IP:{}", a)
}

/// The master's `list` request body for a `queryMasterServer` call.
fn list_query(a: &[Value]) -> String {
    // queryMasterServer(flags, gameType, missionType, minPlayers, maxPlayers, maxBots, regionMask, maxPing, minCPU, filterFlags, clear)
    let g = |i: usize| text(a, i);
    let n = |i: usize, d: f64| num(a, i, d).max(0.0) as u64;
    format!(
        "list^{}^{}^{}^{}^{}^{}^{}^{}^{}",
        g(1),
        g(2),
        n(3, 0.0),
        n(4, 255.0).min(255),
        n(6, 0.0),
        PROTOCOL_VERSION,
        n(9, 0.0) & 0xFF,
        n(5, 255.0).min(255),
        n(8, 0.0).min(65535)
    )
}

/// `1^count^ip^port^...` -> addresses. `0^code` -> an error message.
pub fn parse_list_reply(payload: &str) -> Result<Vec<SocketAddr>, String> {
    let f: Vec<&str> = payload.split('^').collect();
    if f.first() != Some(&"1") {
        return Err(match f.get(1).copied() {
            Some("8") => "you are not signed in".to_string(),
            Some("9") => "too many requests, try again in a minute".to_string(),
            Some(c) => format!("master server error {}", c),
            None => "unexpected reply from the master server".to_string(),
        });
    }
    let count: usize = f.get(1).and_then(|c| c.parse().ok()).ok_or("bad server count")?;
    let mut out = Vec::new();
    for i in 0..count.min(MAX_SERVERS) {
        let (Some(ip), Some(port)) = (f.get(2 + 2 * i), f.get(3 + 2 * i)) else { break };
        let port: u16 = port.parse().map_err(|_| "bad port".to_string())?;
        let ip: std::net::IpAddr = ip.parse().map_err(|_| "bad address".to_string())?;
        out.push(SocketAddr::new(ip, port));
    }
    Ok(out)
}

/// `1^count^(ip^port^nat^name^version^gameType^missionType^missionName^status^players^max^bots^cpu^rtt^info)*` -> the
/// master's view of each listed game. `0^code` -> an error message (`"unsupported"` for a master without `listi`).
pub fn parse_listi_reply(payload: &str) -> Result<Vec<Probed>, String> {
    const FIELDS: usize = 15;
    let f: Vec<&str> = payload.split('^').collect();
    if f.first() != Some(&"1") {
        if f.get(1) == Some(&"-1") {
            return Err("unsupported".into());
        }
        return parse_list_reply(payload).map(|_| Vec::new());
    }
    let count: usize = f.get(1).and_then(|c| c.parse().ok()).ok_or("bad server count")?;
    let mut out = Vec::new();
    // after the entries, a master that knows the hosts' keys adds `k` and one key (hex, or empty) per entry
    let keys: Option<&[&str]> = f.get(2 + count * FIELDS).filter(|m| **m == "k").and_then(|_| f.get(3 + count * FIELDS..3 + count * FIELDS + count));
    for i in 0..count.min(MAX_SERVERS) {
        let Some(e) = f.get(2 + i * FIELDS..2 + (i + 1) * FIELDS) else { break };
        let ip: std::net::IpAddr = e[0].parse().map_err(|_| "bad address".to_string())?;
        let port: u16 = e[1].parse().map_err(|_| "bad port".to_string())?;
        let n = |k: usize| e[k].parse::<u32>().unwrap_or(0);
        let info = HostInfo {
            name: e[3].to_string(),
            version_string: e[4].to_string(),
            game_type: e[5].to_string(),
            mission_type: e[6].to_string(),
            mission_name: e[7].to_string(),
            status: n(8).min(255) as u8,
            players: n(9).min(255) as u8,
            max_players: n(10).min(255) as u8,
            bots: n(11).min(255) as u8,
            cpu: n(12).min(65535) as u16,
            region_mask: 0,
            info: e[14].to_string(),
            guids: Vec::new(),
            host_key: keys.and_then(|k| k.get(i)).and_then(|k| unhex32(k)),
        };
        out.push(Probed {
            addr: SocketAddr::new(ip, port),
            ping_ms: n(13).max(1),
            name: info.name.clone(),
            version_string: info.version_string.clone(),
            protocol: PROTOCOL_VERSION,
            info,
            via_master: e[2] == "1",
            listed_at: Some(SocketAddr::new(ip, port)),
        });
    }
    Ok(out)
}

/// Direct answers win (they carry a real ping); the master's details fill in for hosts that did not answer.
fn merge_probed(listed: Vec<Probed>, direct: Vec<Probed>) -> Vec<Probed> {
    listed
        .into_iter()
        .map(|l| match direct.iter().find(|d| d.addr == l.addr) {
            Some(d) => Probed { via_master: false, listed_at: l.listed_at, ..d.clone() },
            None => Probed { via_master: true, ..l },
        })
        .collect()
}

/// Adds a found game to the browser's list unless it is already there. The same game can arrive under two addresses (the
/// master's listing is its outside address, a LAN search finds its LAN address): the host's key tells them apart from two
/// different games. Of two entries for one game the one that answered us directly is kept (it has a real ping and needs no
/// hole punching), and between two of those the faster one.
fn add_result(results: &mut Vec<Probed>, p: Probed) {
    let same = |r: &Probed| r.addr == p.addr || matches!((r.info.host_key, p.info.host_key), (Some(a), Some(b)) if a == b);
    match results.iter().position(same) {
        None => results.push(p),
        Some(i) => {
            let r = &results[i];
            let listed_at = r.listed_at.or(p.listed_at);
            let better = if r.via_master != p.via_master { r.via_master } else { p.ping_ms < r.ping_ms && r.addr != p.addr };
            if better {
                results[i] = p;
            }
            // whichever answer is kept, the master's address for the game is not lost
            results[i].listed_at = listed_at;
        }
    }
}

/// The payload of a `Response: ...` line.
fn payload_of(got: &orbz_net::client::Fetched) -> Result<String, String> {
    got.lines
        .iter()
        .find_map(|l| l.strip_prefix("Response: "))
        .map(|p| p.trim().to_string())
        .ok_or_else(|| format!("unexpected reply from the master server (HTTP {})", got.status))
}

fn matches_filters(p: &Probed, max_ping: u32, filter_flags: u8) -> bool {
    if max_ping > 0 && p.ping_ms > max_ping {
        return false;
    }
    if filter_flags & 0x80 != 0 && p.protocol != PROTOCOL_VERSION {
        return false;
    }
    if filter_flags & STATUS_DEDICATED != 0 && p.info.status & STATUS_DEDICATED == 0 {
        return false;
    }
    if filter_flags & STATUS_PASSWORDED != 0 && p.info.status & STATUS_PASSWORDED != 0 {
        return false;
    }
    true
}

pub fn register(it: &mut Interp) {
    it.register_fn("querymasterserver", |it, a| {
        let server = it.get_global("pref::Net::RankServer").as_string();
        let st = state(it);
        let clear = num(a, 10, 1.0) != 0.0;
        let max_ping = num(a, 7, 0.0).max(0.0) as u32;
        let flags = (num(a, 9, 0.0).max(0.0) as u64 & 0xFF) as u8;
        let spec = |verb_query: String| RequestSpec { method: Method::Post, path: "/v2/master".into(), query: None, body: format!("d={}", verb_query).into_bytes(), headers: Vec::new() };
        let plain_query = list_query(a);
        let verbose_query = plain_query.replacen("list^", "listi^", 1);
        let (cfg, req) = match st.net.authed_request(&server, spec(verbose_query)) {
            Ok(x) => x,
            Err(e) => {
                it.error(&format!("queryMasterServer(): {}", e));
                it.schedule(0, None, "onServerQueryStatus", vec![Value::from("error"), Value::from(e), Value::from(0.0)]);
                return Value::from(false);
            }
        };
        let plain_req = spec(plain_query);
        let plain_req = st.net.authed_request(&server, plain_req).map(|(_, r)| r).ok();
        let b = &mut st.browse;
        begin(b, clear);
        let (tx, gen, cancel) = (b.tx.clone(), b.generation, b.cancel.clone());
        let spawned = std::thread::Builder::new().name("orbz-master-query".into()).spawn(move || {
            let r = (|| -> Result<Vec<Probed>, String> {
                let payload = payload_of(&fetch(cfg.clone(), &server, req)?)?;
                // the master lists every game with the details it last verified; a master without that verb gets the plain list
                let (listed, addrs, detailed) = match parse_listi_reply(&payload) {
                    Ok(l) => {
                        let addrs: Vec<SocketAddr> = l.iter().map(|p| p.addr).collect();
                        (l, addrs, true)
                    }
                    Err(e) if e == "unsupported" => {
                        let req = plain_req.ok_or("you are not signed in")?;
                        let addrs = parse_list_reply(&payload_of(&fetch(cfg, &server, req)?)?)?;
                        (Vec::new(), addrs, false)
                    }
                    Err(e) => return Err(e),
                };
                if cancel.load(Ordering::Relaxed) {
                    return Ok(Vec::new());
                }
                let direct = probe(&addrs, if detailed { PROBE_TIMEOUT_WITH_DETAILS } else { PROBE_TIMEOUT }).map_err(|e| e.to_string())?;
                let all = if detailed { merge_probed(listed, direct) } else { direct };
                Ok(all.into_iter().filter(|p| matches_filters(p, max_ping, flags)).collect())
            })();
            let _ = tx.send((gen, match r { Ok(v) => Done::Ok(v), Err(e) => Done::Err(e) }));
        });
        if spawned.is_err() {
            b.query_running = false;
            it.schedule(0, None, "onServerQueryStatus", vec![Value::from("error"), Value::from("cannot start network thread"), Value::from(0.0)]);
            return Value::from(false);
        }
        Value::from(true)
    });

    it.register_fn("querylanservers", |it, a| {
        // queryLanServers(port, flags, gameType, missionType, minPlayers, maxPlayers, maxBots, regionMask, maxPing, minCPU, filterFlags, clear)
        let st = state(it);
        let port = num(a, 0, 28000.0) as u16;
        let clear = num(a, 11, 1.0) != 0.0;
        let max_ping = num(a, 8, 0.0).max(0.0) as u32;
        let flags = (num(a, 10, 0.0).max(0.0) as u64 & 0xFF) as u8;
        let b = &mut st.browse;
        begin(b, clear);
        let (tx, gen, cancel) = (b.tx.clone(), b.generation, b.cancel.clone());
        let spawned = std::thread::Builder::new().name("orbz-lan-query".into()).spawn(move || {
            let r = (|| -> Result<Vec<Probed>, String> {
                let addrs = discover_lan(port, Duration::from_millis(1200)).map_err(|e| e.to_string())?;
                if cancel.load(Ordering::Relaxed) {
                    return Ok(Vec::new());
                }
                let found = probe(&addrs, PROBE_TIMEOUT).map_err(|e| e.to_string())?;
                Ok(found.into_iter().filter(|p| matches_filters(p, max_ping, flags)).collect())
            })();
            let _ = tx.send((gen, match r { Ok(v) => Done::Ok(v), Err(e) => Done::Err(e) }));
        });
        if spawned.is_err() {
            b.query_running = false;
            return Value::from(false);
        }
        Value::from(true)
    });

    it.register_fn("cancelserverquery", |it, _| {
        let b = &mut state(it).browse;
        b.cancel.store(true, Ordering::Relaxed);
        b.query_running = false;
        b.generation += 1; // whatever the worker still delivers is stale
        Value::default()
    });

    it.register_fn("getservercount", |it, _| Value::from(state(it).browse.results.len() as f64));

    it.register_fn("setserverinfo", |it, a| {
        let i = num(a, 0, -1.0);
        let Some(p) = (i >= 0.0).then(|| state(it).browse.results.get(i as usize).cloned()).flatten() else {
            return Value::from(false);
        };
        let set = |it: &mut Interp, k: &str, v: Value| it.set_global(&format!("ServerInfo::{}", k), v);
        set(it, "Name", Value::from(p.name.clone()));
        set(it, "GameType", Value::from(p.info.game_type.clone()));
        set(it, "MissionType", Value::from(p.info.mission_type.clone()));
        set(it, "MissionName", Value::from(p.info.mission_name.clone()));
        set(it, "Version", Value::from(p.protocol as f64));
        set(it, "Address", Value::from(address_string(&p.addr)));
        set(it, "Password", Value::from(if p.info.status & STATUS_PASSWORDED != 0 { 1.0 } else { 0.0 }));
        set(it, "Ping", Value::from(p.ping_ms as f64));
        set(it, "PlayerCount", Value::from(p.info.players as f64));
        set(it, "MaxPlayers", Value::from(p.info.max_players as f64));
        set(it, "Info", Value::from(p.info.info.clone()));
        set(it, "CPUSpeed", Value::from(p.info.cpu as f64));
        set(it, "Dedicated", Value::from(if p.info.status & STATUS_DEDICATED != 0 { 1.0 } else { 0.0 }));
        // 1 when the details came from the master (a direct ping got no answer): the ping is only an estimate
        set(it, "ViaMaster", Value::from(if p.via_master { 1.0 } else { 0.0 }));
        Value::from(true)
    });

    // ---- hosting
    it.register_fn("setnetport", |it, a| {
        let port = num(a, 0, 0.0).max(0.0) as u32;
        if port > 65535 {
            return Value::from(false);
        }
        let b = &mut state(it).browse;
        if port == 0 {
            b.port = 0;
            return Value::from(true);
        }
        // is the UDP port free? (the TCP side is checked when connections are accepted)
        match std::net::UdpSocket::bind(("0.0.0.0", port as u16)) {
            Ok(_) => {
                b.port = port as u16;
                Value::from(true)
            }
            Err(_) => Value::from(false),
        }
    });

    it.register_fn("allowconnections", |it, a| {
        let on = num(a, 0, 0.0) != 0.0;
        let key = if on { Some(host_key(it)) } else { None };
        let msg = {
            let b = &mut state(it).browse;
            b.accepting = on;
            if !on {
                b.responder = None; // its thread says goodbye to the players before it ends
                b.agent = None;
                b.hub = None;
                None
            } else if b.responder.is_none() && b.port != 0 {
                let agent = Arc::new(HostAgent::new());
                b.agent = Some(agent.clone());
                let (hub, handle) = Hub::new(key.unwrap());
                b.hub = Some(handle);
                match Responder::spawn_full(&format!("0.0.0.0:{}", b.port), b.info.clone(), Some(agent), Some(hub)) {
                    Ok(r) => {
                        b.responder = Some(r);
                        None
                    }
                    Err(e) => Some(format!("allowConnections(): cannot listen on UDP port {}: {}", b.port, e)),
                }
            } else {
                None
            }
        };
        if let Some(m) = msg {
            it.error(&m);
        }
        if on {
            update_host_info(it);
        }
        Value::default()
    });

    it.register_fn("connect", |it, a| {
        let address = text(a, 0);
        if address.eq_ignore_ascii_case("local") {
            return Value::default(); // the single-player connection is made by localConnect()
        }
        state(it).browse.hello = [text(a, 1), text(a, 2), text(a, 3), text(a, 4)];
        if let Err(e) = start_join(it, &address) {
            it.schedule(0, None, "disconnectedCleanup", vec![]);
            it.schedule(0, None, "showConnectionMessage", vec![Value::from(e), Value::from("loadMainMenu(true);")]);
        }
        Value::default()
    });

    it.register_fn("startheartbeat", |it, _| {
        start_heartbeat(it);
        Value::default()
    });
    it.register_fn("refreshmasterserverlist", |it, _| {
        // a new mission, or somebody joined or left: tell the master at once
        start_heartbeat(it);
        Value::default()
    });
    it.register_fn("stopheartbeat", |it, _| {
        state(it).browse.heartbeat = None;
        Value::default()
    });
}

fn begin(b: &mut BrowseState, clear: bool) {
    b.cancel.store(true, Ordering::Relaxed); // a query still running is replaced
    b.cancel = Arc::new(AtomicBool::new(false));
    b.generation += 1;
    b.query_running = true;
    if clear {
        b.results.clear();
    }
}

/// `natinfo` -> where the master listens for NAT packets.
fn master_udp_address(server: &str, payload: &str) -> Result<SocketAddr, String> {
    let f: Vec<&str> = payload.split('^').collect();
    if f.first() != Some(&"1") {
        return Err(format!("the master server has no NAT support ({})", payload));
    }
    let port: u16 = f.get(1).and_then(|p| p.parse().ok()).ok_or("bad NAT port")?;
    let host = Target::parse(server, TlsPolicy::Always)?.host;
    use std::net::ToSocketAddrs;
    (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .find(|a| a.is_ipv4())
        .ok_or_else(|| "the master server has no IPv4 address".to_string())
}

fn start_heartbeat(it: &mut Interp) {
    let server = it.get_global("pref::Net::RankServer").as_string();
    let port = state(it).browse.port;
    if port == 0 || server.is_empty() {
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let wake = Arc::new(AtomicBool::new(false));
    let st = state(it);
    // already announcing: the next beat (and the master's own refresh) carries the new mission details
    if let Some(h) = &st.browse.heartbeat {
        h.wake.store(true, Ordering::Relaxed);
        return;
    }
    let agent = st.browse.agent.clone();
    let key_slot = st.browse.ticket_key.clone();
    let offset_slot = st.browse.clock_offset.clone();
    let spec = |body: String| RequestSpec { method: Method::Post, path: "/v2/master".into(), query: None, body: body.into_bytes(), headers: Vec::new() };
    let Ok((cfg, base)) = st.net.authed_request(&server, spec(String::new())) else {
        it.error("startHeartbeat(): not signed in to the master server, the game will not be listed");
        return;
    };
    let (server2, stop2, wake2) = (server.clone(), stop.clone(), wake.clone());
    let thread = std::thread::Builder::new().name("orbz-heartbeat".into()).spawn(move || {
        let ask = |body: String| -> Result<String, String> {
            let mut req = base.clone();
            req.body = body.into_bytes();
            payload_of(&fetch(cfg.clone(), &server2, req)?)
        };
        // behind a router the master has to learn the game socket's outside address first (nat.rs on the server)
        let mut nonce = None;
        if let Some(a) = &agent {
            match ask("d=natinfo".into()).and_then(|p| master_udp_address(&server2, &p)) {
                Ok(m) => {
                    a.set_master(m);
                    nonce = Some(a.nonce);
                }
                Err(e) => eprintln!("orbz: NAT traversal off, listing the plain address ({})", e),
            }
        }
        // listed under the plain address by an earlier beat? (the first beat can go out before the router mapping is known)
        let mut listed_plain = false;
        'beats: loop {
            wake2.store(false, Ordering::Relaxed);
            let mut body = format!("d=heartbeat^{}", port);
            if let (Some(a), Some(n)) = (&agent, nonce) {
                let t0 = std::time::Instant::now();
                while a.mapping().is_none() && t0.elapsed() < Duration::from_secs(3) && !stop2.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(100));
                }
                if a.mapping().is_some() {
                    if listed_plain {
                        // the game would be listed twice, once under each address
                        let _ = ask(format!("d=unlist^{}", port));
                        listed_plain = false;
                    }
                    body = format!("d=heartbeat^{}^{:x}", port, n);
                }
            }
            if body.matches('^').count() == 1 {
                listed_plain = true;
            }
            let mut wait = HEARTBEAT_EVERY;
            match ask(body) {
                Ok(p) if p == "0^4" => wait = Duration::from_secs(1), // not bound yet: try again at once
                Ok(p) if p == "1" => {
                    // the key this listing's join tickets are signed with (it changes if the router moves the mapping)
                    let q = match nonce {
                        Some(n) if agent.as_ref().map_or(false, |a| a.mapping().is_some()) => format!("d=ticketkey^{}^{:x}", port, n),
                        _ => format!("d=ticketkey^{}", port),
                    };
                    let reply = ask(q).ok();
                    let body = reply.as_deref().and_then(|p| p.strip_prefix("1^"));
                    let key = body.and_then(|b| unhex32(b.split('^').next().unwrap_or("")));
                    let offset = body.and_then(|b| b.split('^').nth(1)).and_then(|t| t.parse::<i64>().ok()).map(|m| m - unix_now() as i64);
                    if let Ok(mut slot) = key_slot.lock() {
                        *slot = key;
                    }
                    if let Ok(mut slot) = offset_slot.lock() {
                        *slot = offset;
                    }
                }
                Ok(_) | Err(_) => {}
            }
            let mut waited = Duration::ZERO;
            while waited < wait {
                if stop2.load(Ordering::Relaxed) {
                    let unlist = match nonce {
                        Some(n) => format!("d=unlist^{}^{:x}", port, n),
                        None => format!("d=unlist^{}", port),
                    };
                    let _ = ask(unlist);
                    if listed_plain {
                        let _ = ask(format!("d=unlist^{}", port));
                    }
                    return;
                }
                if wake2.load(Ordering::Relaxed) && waited > Duration::from_millis(500) {
                    continue 'beats;
                }
                if agent.as_ref().map_or(false, |a| a.take_mapping_changed()) && waited > Duration::from_secs(1) {
                    continue 'beats; // the router gave the socket a new mapping: say so now
                }
                std::thread::sleep(Duration::from_millis(250));
                waited += Duration::from_millis(250);
            }
        }
    });
    if let Ok(t) = thread {
        st.browse.heartbeat = Some(Heartbeat { stop, wake, thread: Some(t) });
    }
}

/// `connect(address, password, name, id, rank)`: opens a path to a listed game through the master (hole punch, or its
/// relay), in a worker thread.
fn start_join(it: &mut Interp, address: &str) -> Result<(), String> {
    let server = it.get_global("pref::Net::RankServer").as_string();
    let target = parse_address(address).ok_or_else(|| format!("bad address {}", address))?;
    let st = state(it);
    // A game the list shows at its LAN address is also listed at the master under another one. A direct connection is nobody's
    // account to the host (it cannot tell who is joining), so such a game is joined through the master, which names the player;
    // the LAN address is the way in only when that fails.
    let entry = st.browse.results.iter().find(|r| r.addr == target);
    let listed = entry.and_then(|r| r.listed_at).filter(|a| *a != target);
    // the host's key, when the game answered us directly (it is reachable here, and the key is what its answer said)
    let lan_key = entry.filter(|r| !r.via_master).and_then(|r| r.info.host_key);
    let spec = |body: String| RequestSpec { method: Method::Post, path: "/v2/master".into(), query: None, body: body.into_bytes(), headers: Vec::new() };
    // without a login there is nobody to broker a path: only a host that can be reached directly will do
    let master = st.net.authed_request(&server, spec(String::new())).ok();
    let b = &mut st.browse;
    if b.joining {
        return Err("already connecting".into());
    }
    b.joining = true;
    b.link = None;
    let tx = b.join_tx.clone();
    let punch_to = listed.unwrap_or(target);
    std::thread::Builder::new()
        .name("orbz-join".into())
        .spawn(move || {
            let fail = |m: String, t: bool| Joined::Failed { timed_out: t, message: m };
            let direct = || -> Result<Joined, Joined> {
                eprintln!("orbz: joining {} directly, nobody vouches for the player (the match will not be ranked)", target);
                // the host's key comes with its answer to a game-info query
                let found = probe(&[target], PROBE_TIMEOUT).map_err(|e| fail(e.to_string(), false))?;
                let key = found.first().ok_or_else(|| fail("The host did not answer.\nIs it running, and is the address right?".into(), true))?.info.host_key;
                let path = NatPath::direct(target).map_err(|e| fail(e.to_string(), false))?;
                Ok(Joined::Open { path, key, token: None, direct: Some(target), ticket: String::new() })
            };
            let r = match master {
                None => direct(),
                Some((cfg, base)) => match (|| -> Result<Joined, Joined> {
                    let ask = |body: String| -> Result<String, Joined> {
                        let mut req = base.clone();
                        req.body = body.into_bytes();
                        let got = fetch(cfg.clone(), &server, req).map_err(|e| fail(e, false))?;
                        payload_of(&got).map_err(|e| fail(e, false))
                    };
                    // A game that answered us directly (on this network, or reachable from outside): connect straight to it, with a ticket from
                    // the master naming this player, if the master lists a game with that host key. A host the master does not know, an
                    // older master, or a host the list had only from the master goes on to the brokered path below.
                    if let Some(key) = lan_key {
                        match ask(format!("d=vouch^{}", hex(&key))) {
                            Ok(reply) if reply.starts_with("1^") && reply.split('^').nth(1).map_or(false, |t| !t.is_empty()) => {
                                let ticket = reply.split('^').nth(1).unwrap_or("").to_string();
                                let path = NatPath::direct(target).map_err(|e| fail(e.to_string(), false))?;
                                eprintln!("orbz: joining {} directly, vouched for by the master", target);
                                return Ok(Joined::Open { path, key: Some(key), token: None, direct: Some(target), ticket });
                            }
                            other => eprintln!("orbz: the master would not vouch for {} ({:?}): going through it instead", target, other.as_ref().map_err(|_| "request failed")),
                        }
                    }
                    let natinfo = ask("d=natinfo".into())?;
                    let master = master_udp_address(&server, &natinfo).map_err(|e| fail(e, false))?;
                    let client = NatClient::bind(master, NAT_BIND_TIMEOUT).map_err(|e| fail(e.to_string(), false))?;
                    let reply = ask(format!("d=punch^{}^{}^{:x}", punch_to.ip(), punch_to.port(), client.nonce))?;
                    let f: Vec<&str> = reply.split('^').collect();
                    if f.first() != Some(&"1") {
                        if f.get(1) == Some(&"1") {
                            // not listed: perhaps a game with a forwarded port that nobody announced
                            return direct().map_err(|_| fail("That game is no longer listed.\nIts host may have left.".into(), false));
                        }
                        return Err(fail(
                            match f.get(1).copied() {
                                Some("4") => "The master server did not see your connection\nto it. Is UDP blocked?".to_string(),
                                Some("8") => "You are not signed in.".to_string(),
                                Some("9") => "Too many connection attempts,\ntry again in a minute.".to_string(),
                                _ => format!("The master server refused the connection ({}).", reply),
                            },
                            false,
                        ));
                    }
                    let token = u64::from_str_radix(f.get(1).copied().unwrap_or(""), 16).map_err(|_| fail("bad reply from the master server".into(), false))?;
                    let host: SocketAddr = format!("{}:{}", f.get(2).copied().unwrap_or(""), f.get(3).copied().unwrap_or(""))
                        .parse()
                        .map_err(|_| fail("bad reply from the master server".into(), false))?;
                    let relay = f.get(4) == Some(&"1");
                    let key = f.get(5).and_then(|k| unhex32(k));
                    let path = client.punch(token, host, relay, NAT_PUNCH_TIMEOUT).map_err(|e| fail(e.to_string(), e.kind() == std::io::ErrorKind::TimedOut))?;
                    let ticket = f.get(6).copied().unwrap_or("").to_string();
                    eprintln!("orbz: joining {} through the master (path {})", punch_to, if relay { "relayed" } else { "punched" });
                    Ok(Joined::Open { path, key, token: Some(token), direct: None, ticket })
                })() {
                    // no way through the master: the LAN address still gets the player in (as a guest, nobody vouches for it)
                    Err(e) if listed.is_some() => {
                        eprintln!("orbz: no way through the master to {}: joining directly as a guest, the match will not be ranked", target);
                        direct().map_err(|_| e)
                    }
                    r => r,
                },
            };
            let _ = tx.send(match r {
                Ok(j) | Err(j) => j,
            });
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn unhex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    let mut o = [0u8; 32];
    for i in 0..32 {
        o[i] = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(o)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

/// This host's long-term key for encrypted game connections: kept in the preferences, made on first use.
fn host_key(it: &mut Interp) -> HostKey {
    if let Some(sk) = unhex32(&it.get_global("pref::Net::HostKey").as_string()) {
        return HostKey::from_secret(sk);
    }
    let k = HostKey::generate();
    it.set_global("pref::Net::HostKey", hex(&k.sk));
    k
}

/// Copies what the running server says about itself into what the UDP queries answer.
fn update_host_info(it: &mut Interp) {
    let g = |it: &Interp, n: &str| it.get_global(n);
    let name = g(it, "Pref::Server::Name").as_string();
    let max = g(it, "Pref::Server::MaxPlayers").as_num();
    let h = HostInfo {
        name,
        version_string: format!("Orbz {}", g(it, "versionString").as_string()),
        game_type: g(it, "Server::GameType").as_string(),
        mission_type: g(it, "Server::MissionType").as_string(),
        mission_name: g(it, "Server::MissionName").as_string(),
        status: (if g(it, "Server::Dedicated").as_num() != 0.0 { STATUS_DEDICATED } else { 0 })
            | (if g(it, "Pref::Server::Password").as_string().is_empty() { 0 } else { STATUS_PASSWORDED }),
        players: g(it, "Server::PlayerCount").as_num().clamp(0.0, 255.0) as u8,
        max_players: max.clamp(0.0, 255.0) as u8,
        bots: g(it, "Server::BotCount").as_num().clamp(0.0, 255.0) as u8,
        // the browser's "minimum CPU" filter: report a plain modern figure (MHz)
        cpu: 2000,
        region_mask: g(it, "Pref::Server::RegionMask").as_num().max(0.0) as u32,
        info: g(it, "Pref::Server::Info").as_string(),
        guids: Vec::new(),
        host_key: state(it).browse.hub.as_ref().map(|h| h.public_key),
    };
    let b = &mut state(it).browse;
    if let Ok(mut cur) = b.info.lock() {
        *cur = h;
    }
}

/// Deliver finished queries and refresh the hosting info. Called from [`crate::netobj::pump`].
pub fn pump(it: &mut Interp) {
    loop {
        let (gen, done) = match state(it).browse.rx.try_recv() {
            Ok(m) => m,
            Err(_) => break,
        };
        let b = &mut state(it).browse;
        if gen != b.generation {
            continue; // cancelled or replaced
        }
        b.query_running = false;
        match done {
            Done::Ok(found) => {
                for p in found {
                    add_result(&mut b.results, p);
                }
                it.schedule(0, None, "onServerQueryStatus", vec![Value::from("done"), Value::from(""), Value::from(0.0)]);
            }
            Done::Err(e) => {
                it.schedule(0, None, "onServerQueryStatus", vec![Value::from("error"), Value::from(e), Value::from(0.0)]);
            }
        }
    }
    while let Ok(j) = state(it).browse.join_rx.try_recv() {
        let b = &mut state(it).browse;
        b.joining = false;
        match j {
            Joined::Open { path, key, token, direct, ticket } => {
                let fail = |it: &mut Interp, m: &str| {
                    it.schedule(0, None, "disconnectedCleanup", vec![]);
                    it.schedule(0, None, "showConnectionMessage", vec![Value::from(m), Value::from("loadMainMenu(true);")]);
                };
                let Some(key) = key else {
                    fail(it, "That host does not take secure connections.\nIt runs an older version of the game.");
                    continue;
                };
                if let Some(addr) = direct {
                    // a host on the network is known by the key it showed the first time
                    let name = format!("pref::KnownHost_{}", addr.to_string().replace(['.', ':', '[', ']'], "_"));
                    let known = it.get_global(&name).as_string();
                    if known.is_empty() {
                        it.set_global(&name, hex(&key));
                    } else if unhex32(&known) != Some(key) {
                        fail(it, "The host's security key has changed\nsince you last joined it.\nSomeone may be impersonating it.");
                        continue;
                    }
                }
                let [pw, name, id, rank] = std::mem::take(&mut state(it).browse.hello);
                let hello = orbz_game::net::hello_message(&pw, &name, &id, &rank, &ticket);
                let link = Link::connect(path, key, prologue(token), hello, Duration::from_secs(8));
                state(it).browse.link = Some(link);
            }
            Joined::Failed { timed_out: true, .. } => {
                it.schedule(0, None, "onConnectRequestTimedOut", vec![]);
            }
            Joined::Failed { message, .. } => {
                it.schedule(0, None, "disconnectedCleanup", vec![]);
                it.schedule(0, None, "showConnectionMessage", vec![Value::from(message), Value::from("loadMainMenu(true);")]);
            }
        }
    }
    pump_game(it);
    let now = it.sim_time;
    let b = &mut state(it).browse;
    if b.accepting && now >= b.last_info_update + 500 {
        b.last_info_update = now;
        update_host_info(it);
    }
}

/// Seconds since the Unix epoch on this machine.
fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The time a ticket's expiry is checked against and the slack to allow: the master's clock (this machine's plus the offset the
/// master told) when known, so a host with a wrong clock still accepts the joins the master brokers; otherwise the host's own.
fn ticket_clock(local_unix: u64, offset: Option<i64>) -> (u64, u64) {
    match offset {
        Some(o) => ((local_unix as i64 + o).max(0) as u64, orbz_net::ticket::SYNCED_SLACK),
        None => (local_unix, orbz_net::ticket::CLOCK_SLACK),
    }
}

/// Moves game messages between the encrypted links and the interpreter: the host's players on one side, the link to the
/// host a joined client sees on the other.
fn pump_game(it: &mut Interp) {
    let Some(mp) = orbz_game::net::try_mp(it) else { return };
    // ---- hosting
    let events = state(it).browse.hub.as_ref().map(|h| h.poll()).unwrap_or_default();
    for e in events {
        match e {
            HubEvent::Connected { peer, hello, route, .. } => {
                let addr = match route {
                    Route::Direct(a) => format!("IP:{}", a),
                    Route::Nat(t) => format!("NAT:{:x}", t),
                };
                let key = state(it).browse.ticket_key.lock().ok().and_then(|k| *k);
                let offset = state(it).browse.clock_offset.lock().ok().and_then(|o| *o);
                let who = |ticket: Option<&str>| match (route, key) {
                    // reached through the master, which can say who this is
                    (Route::Nat(token), Some(key)) => {
                        let (now, slack) = ticket_clock(unix_now(), offset);
                        match ticket.and_then(|t| orbz_net::ticket::verify_with(&key, token, now, t, slack)) {
                            Some(t) => Identity::Verified { id: t.id, rank: t.rank, name: t.name },
                            None => Identity::Refuse("CR_TICKET".into()),
                        }
                    }
                    // a direct connection: a player the master vouched for brings a ticket made for the direct route (session token 0); one
                    // that brings none, or a host the master never gave a key, is nobody's account: a guest
                    (Route::Direct(_), Some(key)) if ticket.is_some() => {
                        let (now, slack) = ticket_clock(unix_now(), offset);
                        match ticket.and_then(|t| orbz_net::ticket::verify_with(&key, 0, now, t, slack)) {
                            Some(t) => Identity::Verified { id: t.id, rank: t.rank, name: t.name },
                            None => Identity::Refuse("CR_TICKET".into()),
                        }
                    }
                    _ => Identity::Guest,
                };
                if let Err(code) = orbz_game::net::host_accept(it, peer, &hello, &addr, who) {
                    let b = &mut state(it).browse;
                    if let Some(h) = &b.hub {
                        h.send(peer, orbz_game::net::reject_message(&code));
                    }
                    b.close_later.push((peer, Instant::now() + Duration::from_millis(600)));
                }
            }
            HubEvent::Message { peer, data } => orbz_game::net::host_receive(it, peer, &data, true),
            HubEvent::Datagram { peer, data } => orbz_game::net::host_receive(it, peer, &data, false),
            HubEvent::Closed { peer, .. } => orbz_game::net::host_peer_gone(it, peer),
        }
    }
    // ---- joined
    let events = state(it).browse.link.as_ref().map(|l| l.poll()).unwrap_or_default();
    for e in events {
        match e {
            LinkEvent::Connected(_) => {}
            LinkEvent::Message(d) => orbz_game::net::client_receive(it, &d, true),
            LinkEvent::Datagram(d) => orbz_game::net::client_receive(it, &d, false),
            LinkEvent::Closed(why) => {
                state(it).browse.link = None;
                if let Some(conn) = orbz_game::net::client_server_conn(it) {
                    let (cb, msg) = match why {
                        Close::Timeout => ("onconnectiontimedout", ""),
                        Close::Protocol => ("onconnectiondropped", "The connection to the server\nwas disturbed."),
                        _ => ("onconnectiondropped", ""),
                    };
                    orbz_game::net::client_left(it);
                    it.call_method_opt(conn, cb, &[Value::from(msg)]);
                }
            }
            LinkEvent::Failed(m) => {
                state(it).browse.link = None;
                it.schedule(0, None, "disconnectedCleanup", vec![]);
                it.schedule(0, None, "showConnectionMessage", vec![Value::from(m), Value::from("loadMainMenu(true);")]);
            }
        }
    }
    // ---- what the game produced this frame
    let (out, close, hang_up) = {
        let mut m = mp.0.borrow_mut();
        (std::mem::take(&mut m.out), std::mem::take(&mut m.to_close), std::mem::take(&mut m.close_link))
    };
    let b = &mut state(it).browse;
    for o in out {
        if o.peer == 0 {
            if let Some(l) = &b.link {
                if o.reliable {
                    l.send(o.data);
                } else {
                    l.send_unreliable(o.data);
                }
            }
        } else if let Some(h) = &b.hub {
            if o.reliable {
                h.send(o.peer, o.data);
            } else {
                h.send_unreliable(o.peer, o.data);
            }
        }
    }
    if let Some(h) = &b.hub {
        for (peer, why) in close {
            h.close(peer, why);
        }
        let now = Instant::now();
        b.close_later.retain(|(peer, at)| {
            if *at <= now {
                h.close(*peer, 4);
                false
            } else {
                true
            }
        });
    }
    if hang_up {
        b.link = None; // its goodbye is sent as it goes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_replies_parse() {
        let a = parse_list_reply("1^2^1.2.3.4^28000^5.6.7.8^28001").unwrap();
        assert_eq!(a, vec!["1.2.3.4:28000".parse().unwrap(), "5.6.7.8:28001".parse().unwrap()]);
        assert_eq!(parse_list_reply("1^0").unwrap(), vec![]);
        assert!(parse_list_reply("0^8").unwrap_err().contains("signed in"));
        assert!(parse_list_reply("1^2^1.2.3.4").unwrap().len() <= 1);
        assert!(parse_list_reply("1^1^not-an-ip^28000").is_err());
        assert!(parse_list_reply("").is_err());
    }

    #[test]
    fn addresses_parse() {
        assert_eq!(parse_address("IP:10.0.0.5:28000"), Some("10.0.0.5:28000".parse().unwrap()));
        assert_eq!(parse_address("10.0.0.5:28000"), Some("10.0.0.5:28000".parse().unwrap()));
        assert_eq!(parse_address("garbage"), None);
    }

    #[test]
    fn the_list_request_is_what_the_master_expects() {
        let a: Vec<Value> = vec![0.0.into(), "Orbz".into(), "Lobby".into(), 0.0.into(), 100.0.into(), 100.0.into(), 2.0.into(), 300.0.into(), 100.0.into(), 128.0.into(), 1.0.into()];
        // list^gameType^missionType^minPlayers^maxPlayers^regionMask^version^filterFlags^maxBots^minCpu
        assert_eq!(list_query(&a), "list^Orbz^Lobby^0^100^2^210^128^100^100");
    }

    fn probed(addr: &str, key: Option<[u8; 32]>, via_master: bool, ping: u32) -> Probed {
        let info = HostInfo { name: "Orbz Server".into(), host_key: key, ..Default::default() };
        Probed { addr: addr.parse().unwrap(), ping_ms: ping, name: info.name.clone(), version_string: String::new(), protocol: PROTOCOL_VERSION, info, via_master, listed_at: if via_master { Some(addr.parse().unwrap()) } else { None } }
    }

    #[test]
    fn a_host_checks_tickets_against_the_masters_clock() {
        // no time from the master: the host's own clock, with the wide slack
        assert_eq!(ticket_clock(1_000_000, None), (1_000_000, orbz_net::ticket::CLOCK_SLACK));
        // the master is two hours ahead: expiry is judged in its time, with little slack
        assert_eq!(ticket_clock(1_000_000, Some(7200)), (1_007_200, orbz_net::ticket::SYNCED_SLACK));
        // and a host that is a day ahead still accepts a fresh ticket (the master made it just now, expiry 300 s on)
        let key = [9u8; 32];
        let master_now = 1_700_000_000u64;
        let body = format!("{}.3.4.70", master_now + 300);
        let mac: String = orbz_net::ticket::mac(&key, 5, &body).iter().map(|b| format!("{:02x}", b)).collect();
        let t = format!("{}.{}", body, mac);
        let host_now = master_now + 86_400;
        let offset = master_now as i64 - host_now as i64;
        let (now, slack) = ticket_clock(host_now, Some(offset));
        assert!(orbz_net::ticket::verify_with(&key, 5, now, &t, slack).is_some());
        // without the offset that host would refuse it
        let (now, slack) = ticket_clock(host_now, None);
        assert!(orbz_net::ticket::verify_with(&key, 5, now, &t, slack).is_none());
        // an old ticket is still refused by a synced host
        let (now, slack) = ticket_clock(host_now, Some(offset));
        assert!(orbz_net::ticket::verify_with(&key, 5, now + 3600, &t, slack).is_none());
    }

    #[test]
    fn one_game_under_two_addresses_is_listed_once() {
        let k = Some([7u8; 32]);
        let mut r = Vec::new();
        // the master's (outside) address first, then the same game found on the LAN
        add_result(&mut r, probed("203.0.113.5:40000", k, true, 80));
        add_result(&mut r, probed("192.168.1.20:28000", k, false, 2));
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].addr, "192.168.1.20:28000".parse().unwrap(), "the direct answer wins");
        // the other way round, and the same address again
        let mut r = Vec::new();
        add_result(&mut r, probed("192.168.1.20:28000", k, false, 2));
        add_result(&mut r, probed("203.0.113.5:40000", k, true, 80));
        add_result(&mut r, probed("192.168.1.20:28000", k, false, 2));
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].addr, "192.168.1.20:28000".parse().unwrap());
        // two direct answers for one game: the faster
        add_result(&mut r, probed("203.0.113.5:40000", k, false, 1));
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].addr, "203.0.113.5:40000".parse().unwrap());
    }

    #[test]
    fn the_masters_address_of_a_game_survives_the_merge_with_its_lan_answer() {
        let k = Some([9u8; 32]);
        for lan_first in [false, true] {
            let mut r = Vec::new();
            let (m, l) = (probed("203.0.113.5:40000", k, true, 80), probed("192.168.1.20:28000", k, false, 2));
            if lan_first {
                add_result(&mut r, l);
                add_result(&mut r, m);
            } else {
                add_result(&mut r, m);
                add_result(&mut r, l);
            }
            assert_eq!(r.len(), 1);
            assert_eq!(r[0].addr, "192.168.1.20:28000".parse().unwrap());
            assert_eq!(r[0].listed_at, Some("203.0.113.5:40000".parse().unwrap()), "lan_first={lan_first}");
        }
        // a game only the LAN knows has none
        let mut r = Vec::new();
        add_result(&mut r, probed("192.168.1.30:28000", None, false, 2));
        assert_eq!(r[0].listed_at, None);
    }

    #[test]
    fn different_keys_or_no_key_stay_separate() {
        let mut r = Vec::new();
        add_result(&mut r, probed("10.0.0.1:28000", Some([1; 32]), false, 5));
        add_result(&mut r, probed("10.0.0.2:28000", Some([2; 32]), false, 5));
        add_result(&mut r, probed("10.0.0.3:28000", None, false, 5));
        add_result(&mut r, probed("10.0.0.4:28000", None, false, 5));
        assert_eq!(r.len(), 4);
    }

    #[test]
    fn the_verbose_list_carries_host_keys_in_a_trailer() {
        let key = "ab".repeat(32);
        let e = |ip: &str| format!("{}^28000^1^Orbz Server^Orbz 2.1^Orbz^Lobby^Tutorial^0^1^10^0^800^30^Windows", ip);
        let reply = format!("1^2^{}^{}^k^{}^", e("1.1.1.1"), e("2.2.2.2"), key);
        let l = parse_listi_reply(&reply).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].info.host_key, unhex32(&key));
        assert_eq!(l[1].info.host_key, None);
        // an older master has no trailer
        let l = parse_listi_reply(&format!("1^1^{}", e("1.1.1.1"))).unwrap();
        assert_eq!(l[0].info.host_key, None);
    }
}
