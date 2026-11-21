//! The UDP "server query" packets: what a hosting game answers (to the master's verification, to LAN browsing and to
//! the browser's ping) and what the browser sends.
//!
//! Every datagram starts with `U8 type, U8 flags, U32 key` (little endian). The key is echoed back verbatim by the
//! answering side. Strings are `U8 length` + bytes (Latin-1, no terminator).
//!
//! * type 10 / 12: the master's details request and the answer. Byte-for-byte the layout `server/orbz_server/packets.py`
//!   expects (checked against that file's output in the tests).
//! * type 14 / 16: ping. The answer carries the version string, the protocol numbers and the server name.
//! * type 18 / 20: game info for the browser (mission, players, status). Torque-shaped; the layout of 14/16 and 18/20 is
//!   this port's own and has not been compared with the original executable.
//!
//! The responder answers nothing else, ignores malformed datagrams and limits each source address, so it cannot be used
//! as a noticeable amplifier (answers are only a few tens of bytes, and 20 per second per address at most).

use std::collections::HashMap;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const INFO_REQUEST: u8 = 10;
pub const INFO_RESPONSE: u8 = 12;
pub const PING_REQUEST: u8 = 14;
pub const PING_RESPONSE: u8 = 16;
pub const GAME_INFO_REQUEST: u8 = 18;
pub const GAME_INFO_RESPONSE: u8 = 20;

/// Value of the engine's version function (0x5342f0 in the executable).
pub const PROTOCOL_VERSION: u32 = 0xD2;

pub const STATUS_DEDICATED: u8 = 0x01;
pub const STATUS_PASSWORDED: u8 = 0x02;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PacketError {
    Short,
    Type(u8),
}

impl std::fmt::Display for PacketError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PacketError::Short => write!(f, "short packet"),
            PacketError::Type(t) => write!(f, "unexpected packet type {}", t),
        }
    }
}

pub fn header(ptype: u8, flags: u8, key: u32) -> Vec<u8> {
    let mut v = vec![ptype, flags];
    v.extend_from_slice(&key.to_le_bytes());
    v
}

pub fn put_cstr(out: &mut Vec<u8>, s: &str) {
    // Latin-1: characters above U+00FF become '?'
    let b: Vec<u8> = s.chars().map(|c| if (c as u32) < 256 { c as u32 as u8 } else { b'?' }).take(255).collect();
    out.push(b.len() as u8);
    out.extend_from_slice(&b);
}

/// A string with a 16-bit length (the player list can be longer than 255 bytes).
pub fn put_lstr(out: &mut Vec<u8>, s: &str) {
    let b: Vec<u8> = s.chars().map(|c| if (c as u32) < 256 { c as u32 as u8 } else { b'?' }).take(2000).collect();
    out.extend_from_slice(&(b.len() as u16).to_le_bytes());
    out.extend_from_slice(&b);
}

pub struct Reader<'a> {
    d: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(d: &'a [u8]) -> Reader<'a> {
        Reader { d, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], PacketError> {
        if self.pos + n > self.d.len() {
            return Err(PacketError::Short);
        }
        let s = &self.d[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    pub fn u8(&mut self) -> Result<u8, PacketError> {
        Ok(self.take(1)?[0])
    }
    pub fn u16(&mut self) -> Result<u16, PacketError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    pub fn u32(&mut self) -> Result<u32, PacketError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    pub fn u64(&mut self) -> Result<u64, PacketError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    /// The rest of the datagram.
    pub fn rest(&mut self) -> &'a [u8] {
        let s = &self.d[self.pos..];
        self.pos = self.d.len();
        s
    }
    pub fn cstr(&mut self) -> Result<String, PacketError> {
        let n = self.u8()? as usize;
        Ok(self.take(n)?.iter().map(|&b| b as char).collect())
    }
    pub fn lstr(&mut self) -> Result<String, PacketError> {
        let n = self.u16()? as usize;
        Ok(self.take(n)?.iter().map(|&b| b as char).collect())
    }
}

/// `(type, flags, key, reader after the header)`
pub fn parse_header(d: &[u8]) -> Result<(u8, u8, u32, Reader<'_>), PacketError> {
    if d.len() < 6 {
        return Err(PacketError::Short);
    }
    let mut r = Reader::new(d);
    let t = r.u8()?;
    let f = r.u8()?;
    let k = r.u32()?;
    Ok((t, f, k, r))
}

/// What the master asks a game server for (type 12).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MasterInfo {
    pub game_type: String,
    pub mission_type: String,
    pub max_players: u8,
    pub region_mask: u32,
    pub version: u32,
    pub status: u8,
    pub bots: u8,
    pub cpu: u32,
    pub players: u8,
    pub guids: Vec<u32>,
}

impl MasterInfo {
    pub fn pack(&self, flags: u8, key: u32) -> Vec<u8> {
        let mut o = header(INFO_RESPONSE, flags, key);
        put_cstr(&mut o, &self.game_type);
        put_cstr(&mut o, &self.mission_type);
        o.push(self.max_players);
        o.extend_from_slice(&self.region_mask.to_le_bytes());
        o.extend_from_slice(&self.version.to_le_bytes());
        o.push(self.status);
        o.push(self.bots);
        o.extend_from_slice(&self.cpu.to_le_bytes());
        o.push(self.players);
        for i in 0..self.players as usize {
            o.extend_from_slice(&self.guids.get(i).copied().unwrap_or(0).to_le_bytes());
        }
        o
    }

    pub fn parse(r: &mut Reader) -> Result<MasterInfo, PacketError> {
        let mut i = MasterInfo { game_type: r.cstr()?, mission_type: r.cstr()?, ..Default::default() };
        i.max_players = r.u8()?;
        i.region_mask = r.u32()?;
        i.version = r.u32()?;
        i.status = r.u8()?;
        i.bots = r.u8()?;
        i.cpu = r.u32()?;
        i.players = r.u8()?;
        for _ in 0..i.players {
            i.guids.push(r.u32()?);
        }
        Ok(i)
    }
}

/// What a browser shows about a server.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HostInfo {
    pub name: String,
    pub version_string: String,
    pub game_type: String,
    pub mission_type: String,
    pub mission_name: String,
    pub status: u8,
    pub players: u8,
    pub max_players: u8,
    pub bots: u8,
    pub cpu: u16,
    pub region_mask: u32,
    /// Free text ("Windows", ...), shown as `$ServerInfo::Info`.
    pub info: String,
    pub guids: Vec<u32>,
    /// The public key for encrypted game connections ([`crate::secure`]); sent as a trailer of the game-info answer.
    pub host_key: Option<[u8; 32]>,
}

pub fn ping_request(key: u32) -> Vec<u8> {
    header(PING_REQUEST, 0, key)
}

pub fn game_info_request(key: u32) -> Vec<u8> {
    header(GAME_INFO_REQUEST, 0, key)
}

pub fn master_info_request(key: u32) -> Vec<u8> {
    header(INFO_REQUEST, 0, key)
}

impl HostInfo {
    pub fn ping_response(&self, flags: u8, key: u32) -> Vec<u8> {
        let mut o = header(PING_RESPONSE, flags, key);
        put_cstr(&mut o, &self.version_string);
        o.extend_from_slice(&PROTOCOL_VERSION.to_le_bytes()); // current
        o.extend_from_slice(&PROTOCOL_VERSION.to_le_bytes()); // oldest we accept
        put_cstr(&mut o, &self.name);
        o
    }

    pub fn game_info_response(&self, flags: u8, key: u32) -> Vec<u8> {
        let mut o = header(GAME_INFO_RESPONSE, flags, key);
        put_cstr(&mut o, &self.game_type);
        put_cstr(&mut o, &self.mission_type);
        put_lstr(&mut o, &self.mission_name);
        o.push(self.status);
        o.push(self.players);
        o.push(self.max_players);
        o.push(self.bots);
        o.extend_from_slice(&self.cpu.to_le_bytes());
        put_lstr(&mut o, &self.info);
        if let Some(k) = &self.host_key {
            o.push(b'K');
            o.extend_from_slice(k);
        }
        o
    }

    pub fn master_info(&self) -> MasterInfo {
        MasterInfo {
            game_type: self.game_type.clone(),
            mission_type: self.mission_type.clone(),
            max_players: self.max_players,
            region_mask: self.region_mask,
            version: PROTOCOL_VERSION,
            status: self.status,
            bots: self.bots,
            cpu: self.cpu as u32,
            players: self.players,
            guids: self.guids.clone(),
        }
    }
}

/// The answer to a ping: `(version string, protocol, oldest accepted protocol, server name)`.
pub fn parse_ping_response(d: &[u8]) -> Result<(u32, String, u32, u32, String), PacketError> {
    let (t, _f, key, mut r) = parse_header(d)?;
    if t != PING_RESPONSE {
        return Err(PacketError::Type(t));
    }
    let ver = r.cstr()?;
    let cur = r.u32()?;
    let min = r.u32()?;
    let name = r.cstr()?;
    Ok((key, ver, cur, min, name))
}

/// The answer to a game-info request, without the fields only the ping carries.
pub fn parse_game_info_response(d: &[u8]) -> Result<(u32, HostInfo), PacketError> {
    let (t, _f, key, mut r) = parse_header(d)?;
    if t != GAME_INFO_RESPONSE {
        return Err(PacketError::Type(t));
    }
    let mut i = HostInfo { game_type: r.cstr()?, mission_type: r.cstr()?, mission_name: r.lstr()?, ..Default::default() };
    i.status = r.u8()?;
    i.players = r.u8()?;
    i.max_players = r.u8()?;
    i.bots = r.u8()?;
    i.cpu = r.u16()?;
    i.info = r.lstr()?;
    let rest = r.rest();
    if rest.len() >= 33 && rest[0] == b'K' {
        i.host_key = rest[1..33].try_into().ok();
    }
    Ok((key, i))
}

/// Answers query packets on a UDP port from a shared [`HostInfo`]. Stops when dropped.
pub struct Responder {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    pub local_addr: SocketAddr,
}

const PER_ADDRESS_PER_SECOND: u32 = 20;
const MAX_TRACKED_ADDRESSES: usize = 4096;

impl Responder {
    /// `bind` e.g. `"0.0.0.0:28000"`; port 0 picks a free one (see `local_addr`).
    pub fn spawn(bind: &str, info: Arc<Mutex<HostInfo>>) -> io::Result<Responder> {
        Responder::spawn_with(bind, info, None)
    }

    /// As [`Responder::spawn`]; with an agent the same socket also does the NAT traversal ([`crate::nat`]): its packets
    /// go to the agent, and the agent's periodic work runs here.
    pub fn spawn_with(bind: &str, info: Arc<Mutex<HostInfo>>, agent: Option<Arc<crate::nat::HostAgent>>) -> io::Result<Responder> {
        Responder::spawn_full(bind, info, agent, None)
    }

    /// As [`Responder::spawn_with`]; with a hub the same socket also carries the encrypted game connections
    /// ([`crate::link`]): `DATA` packets go to it, and it runs a few times per millisecond-scale tick.
    pub fn spawn_full(
        bind: &str,
        info: Arc<Mutex<HostInfo>>,
        agent: Option<Arc<crate::nat::HostAgent>>,
        hub: Option<crate::link::Hub>,
    ) -> io::Result<Responder> {
        let sock = UdpSocket::bind(bind)?;
        sock.set_read_timeout(Some(Duration::from_millis(if hub.is_some() { 4 } else { 100 })))?;
        let mut hub = hub;
        let local_addr = sock.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let thread = std::thread::Builder::new().name("orbz-query-responder".into()).spawn(move || {
            let mut buf = [0u8; 2048];
            let mut seen: HashMap<std::net::IpAddr, (Instant, u32)> = HashMap::new();
            while !s2.load(Ordering::Relaxed) {
                if let Some(a) = &agent {
                    a.tick(&sock);
                }
                if let Some(h) = hub.as_mut() {
                    // relayed and punched clients' payloads that the agent queued, then the sessions' own work
                    if let Some(a) = &agent {
                        while let Some((token, p)) = a.recv() {
                            h.on_payload(&sock, Some(a), crate::link::Route::Nat(token), &p, Instant::now());
                        }
                    }
                    h.tick(&sock, agent.as_deref(), Instant::now());
                }
                let (n, from) = match sock.recv_from(&mut buf) {
                    Ok(x) => x,
                    Err(_) => continue, // timeout, or e.g. ICMP "port unreachable" echoes on Windows
                };
                if let Some(a) = &agent {
                    if a.handle(&sock, &buf[..n], from) {
                        continue;
                    }
                }
                if let Some(h) = hub.as_mut() {
                    if let Some(p) = crate::link::game_payload(&buf[..n]) {
                        h.on_payload(&sock, agent.as_deref(), crate::link::Route::Direct(from), p, Instant::now());
                        continue;
                    }
                }
                // a request is exactly the 6-byte header: anything longer is not ours
                if n != 6 {
                    continue;
                }
                let now = Instant::now();
                if seen.len() > MAX_TRACKED_ADDRESSES {
                    seen.retain(|_, (t, _)| now.duration_since(*t) < Duration::from_secs(1));
                }
                let e = seen.entry(from.ip()).or_insert((now, 0));
                if now.duration_since(e.0) >= Duration::from_secs(1) {
                    *e = (now, 0);
                }
                e.1 += 1;
                if e.1 > PER_ADDRESS_PER_SECOND {
                    continue;
                }
                let Ok((t, f, key, _)) = parse_header(&buf[..n]) else { continue };
                let reply = {
                    let Ok(info) = info.lock() else { continue };
                    match t {
                        INFO_REQUEST => info.master_info().pack(f, key),
                        PING_REQUEST => info.ping_response(f, key),
                        GAME_INFO_REQUEST => info.game_info_response(f, key),
                        _ => continue,
                    }
                };
                let _ = sock.send_to(&reply, from);
            }
            // the game is shutting down: tell the players
            if let Some(h) = hub.as_mut() {
                h.close_all(1);
                h.tick(&sock, agent.as_deref(), Instant::now());
            }
        })?;
        Ok(Responder { stop, thread: Some(thread), local_addr })
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// What the browser learned about one server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probed {
    pub addr: SocketAddr,
    pub ping_ms: u32,
    pub name: String,
    pub version_string: String,
    pub protocol: u32,
    pub info: HostInfo,
    /// True when the details come from the master server (the host sits behind a router and did not answer a direct
    /// ping): `ping_ms` is then the host's round trip to the master, not ours to the host.
    pub via_master: bool,
    /// The address the master lists this game under, when it does (it can differ from `addr`: a game found on the LAN answers at
    /// its LAN address). Joining through that address lets the master vouch for who is joining.
    pub listed_at: Option<SocketAddr>,
}

/// Pings every address and asks for its game info; waits at most `timeout` in total. Servers that do not answer
/// both are left out. Call from a worker thread.
pub fn probe(addrs: &[SocketAddr], timeout: Duration) -> io::Result<Vec<Probed>> {
    let sock = UdpSocket::bind("0.0.0.0:0")?;
    sock.set_read_timeout(Some(Duration::from_millis(50)))?;
    let started = Instant::now();
    #[derive(Default)]
    struct Slot {
        ping: Option<(u32, String, u32, String)>,
        info: Option<HostInfo>,
    }
    let mut slots: Vec<Slot> = addrs.iter().map(|_| Slot::default()).collect();
    // the key identifies the server (index) and which request it was
    for (i, a) in addrs.iter().enumerate() {
        let _ = sock.send_to(&ping_request(((i as u32) << 1) | 1), a);
        let _ = sock.send_to(&game_info_request((i as u32) << 1), a);
    }
    let mut ping_ms = vec![0u32; addrs.len()];
    let mut buf = [0u8; 4096];
    while started.elapsed() < timeout && slots.iter().any(|s| s.ping.is_none() || s.info.is_none()) {
        let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
        let Ok((t, _, key, _)) = parse_header(&buf[..n]) else { continue };
        let i = (key >> 1) as usize;
        if i >= addrs.len() || addrs[i] != from {
            continue; // not from the server we asked under that key
        }
        match t {
            PING_RESPONSE if key & 1 == 1 => {
                if let Ok((_, ver, cur, _, name)) = parse_ping_response(&buf[..n]) {
                    if slots[i].ping.is_none() {
                        ping_ms[i] = started.elapsed().as_millis().min(9999) as u32;
                        slots[i].ping = Some((cur, ver, 0, name));
                    }
                }
            }
            GAME_INFO_RESPONSE if key & 1 == 0 => {
                if let Ok((_, info)) = parse_game_info_response(&buf[..n]) {
                    slots[i].info.get_or_insert(info);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for (i, s) in slots.into_iter().enumerate() {
        if let (Some((protocol, version_string, _, name)), Some(mut info)) = (s.ping, s.info) {
            info.name = name.clone();
            info.version_string = version_string.clone();
            out.push(Probed { addr: addrs[i], ping_ms: ping_ms[i], name, version_string, protocol, info, via_master: false, listed_at: None });
        }
    }
    Ok(out)
}

/// LAN browsing: broadcast a ping on `port` and collect the addresses that answer within `wait`.
pub fn discover_lan(port: u16, wait: Duration) -> io::Result<Vec<SocketAddr>> {
    let sock = UdpSocket::bind("0.0.0.0:0")?;
    sock.set_broadcast(true)?;
    sock.set_read_timeout(Some(Duration::from_millis(50)))?;
    let _ = sock.send_to(&ping_request(0x4C41_4E00), ("255.255.255.255", port));
    let started = Instant::now();
    let mut found = Vec::new();
    let mut buf = [0u8; 1024];
    while started.elapsed() < wait {
        let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
        if let Ok((key, ..)) = parse_ping_response(&buf[..n]) {
            if key == 0x4C41_4E00 && !found.contains(&from) {
                found.push(from);
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host() -> HostInfo {
        HostInfo {
            name: "Test Server".into(),
            version_string: "Orbz 1.0".into(),
            game_type: "Orbz".into(),
            mission_type: "Solo".into(),
            mission_name: "w0_z1".into(),
            status: STATUS_PASSWORDED,
            players: 2,
            max_players: 8,
            bots: 1,
            cpu: 1500,
            region_mask: 0,
            info: "Windows".into(),
            guids: vec![7, 9],
            host_key: None,
        }
    }

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn master_info_matches_the_python_servers_bytes() {
        // produced by server/orbz_server/packets.py: ServerInfo("Orbz","Solo",8,0,0xD2,1,2,1500,2,[7,9]).pack(0, 0x30004)
        let want = unhex("0c0004000300044f72627a04536f6c6f0800000000d20000000102dc050000020700000009000000");
        let i = MasterInfo {
            game_type: "Orbz".into(),
            mission_type: "Solo".into(),
            max_players: 8,
            region_mask: 0,
            version: 0xD2,
            status: 1,
            bots: 2,
            cpu: 1500,
            players: 2,
            guids: vec![7, 9],
        };
        assert_eq!(i.pack(0, 0x0003_0004), want);
        let (t, _, key, mut r) = parse_header(&want).unwrap();
        assert_eq!((t, key), (INFO_RESPONSE, 0x0003_0004));
        assert_eq!(MasterInfo::parse(&mut r).unwrap(), i);
        assert_eq!(master_info_request(0x1234_5678), unhex("0a0078563412"));
    }

    #[test]
    fn ping_and_game_info_round_trip() {
        let h = host();
        let (key, ver, cur, min, name) = parse_ping_response(&h.ping_response(0, 77)).unwrap();
        assert_eq!((key, ver.as_str(), cur, min, name.as_str()), (77, "Orbz 1.0", PROTOCOL_VERSION, PROTOCOL_VERSION, "Test Server"));
        let mut with_key = h.clone();
        with_key.host_key = Some([0xab; 32]);
        let (_, k) = parse_game_info_response(&with_key.game_info_response(0, 5)).unwrap();
        assert_eq!(k.host_key, Some([0xab; 32]));
        assert_eq!(parse_game_info_response(&h.game_info_response(0, 5)).unwrap().1.host_key, None);
        let (key, i) = parse_game_info_response(&h.game_info_response(0, 78)).unwrap();
        assert_eq!(key, 78);
        assert_eq!((i.mission_name.as_str(), i.players, i.max_players, i.bots, i.cpu, i.status, i.info.as_str()), ("w0_z1", 2, 8, 1, 1500, STATUS_PASSWORDED, "Windows"));
    }

    #[test]
    fn short_or_wrong_packets_are_errors_not_panics() {
        assert!(parse_header(&[1, 2, 3]).is_err());
        let h = host();
        let p = h.game_info_response(0, 1);
        for n in 0..p.len() {
            let _ = parse_game_info_response(&p[..n]);
        }
        assert_eq!(parse_ping_response(&p).unwrap_err(), PacketError::Type(GAME_INFO_RESPONSE));
    }

    #[test]
    fn a_long_player_list_survives() {
        let mut h = host();
        h.mission_name = "Player\t12\n".repeat(60);
        let (_, i) = parse_game_info_response(&h.game_info_response(0, 1)).unwrap();
        assert_eq!(i.mission_name, h.mission_name);
    }

    #[test]
    fn non_latin1_names_do_not_break_the_framing() {
        let mut h = host();
        h.name = "Orb\u{263A}\u{20AC}".into();
        let (_, _, _, _, name) = parse_ping_response(&h.ping_response(0, 1)).unwrap();
        assert_eq!(name, "Orb??");
    }

    #[test]
    fn probe_finds_a_responder_and_measures_the_ping() {
        let info = Arc::new(Mutex::new(host()));
        let r = Responder::spawn("127.0.0.1:0", info.clone()).unwrap();
        let found = probe(&[r.local_addr], Duration::from_secs(2)).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Test Server");
        assert_eq!(found[0].info.mission_name, "w0_z1");
        assert_eq!(found[0].info.players, 2);
        assert!(found[0].ping_ms < 1000);
        // a change in the shared info shows up in the next answer
        info.lock().unwrap().players = 5;
        let found = probe(&[r.local_addr], Duration::from_secs(2)).unwrap();
        assert_eq!(found[0].info.players, 5);
    }

    #[test]
    fn the_master_verification_request_is_answered() {
        let info = Arc::new(Mutex::new(host()));
        let r = Responder::spawn("127.0.0.1:0", info).unwrap();
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        s.send_to(&master_info_request(0xAABB_CCDD), r.local_addr).unwrap();
        let mut b = [0u8; 512];
        let (n, _) = s.recv_from(&mut b).unwrap();
        let (t, _, key, mut rd) = parse_header(&b[..n]).unwrap();
        assert_eq!((t, key), (INFO_RESPONSE, 0xAABB_CCDD));
        let mi = MasterInfo::parse(&mut rd).unwrap();
        assert_eq!((mi.game_type.as_str(), mi.players), ("Orbz", 2));
    }

    #[test]
    fn junk_and_floods_get_no_answer() {
        let info = Arc::new(Mutex::new(host()));
        let r = Responder::spawn("127.0.0.1:0", info).unwrap();
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        // wrong length, unknown type, a master "list" request (6) must not be answered
        s.send_to(&[14, 0, 1, 0, 0, 0, 0], r.local_addr).unwrap();
        s.send_to(&header(6, 0, 1), r.local_addr).unwrap();
        s.send_to(&[1, 2, 3], r.local_addr).unwrap();
        let mut b = [0u8; 512];
        assert!(s.recv_from(&mut b).is_err());
        // a flood: far fewer answers than requests
        for k in 0..200u32 {
            s.send_to(&ping_request(k), r.local_addr).unwrap();
        }
        let mut got = 0;
        while s.recv_from(&mut b).is_ok() {
            got += 1;
        }
        assert!(got <= 25, "answered {} of 200", got);
    }
}
