//! Reaching a game behind a home router without port forwarding: the client half of `server/orbz_server/nat.py`.
//!
//! The master server brokers; the players' own UDP sockets do the rest.
//!
//! * [`Client::bind`] / [`HostAgent`]: the UDP socket a player will use for the game first sends `NAT_BIND` (a random
//!   64-bit nonce) to the master's UDP port, which answers `NAT_BOUND` with the address and port it saw: the router's
//!   mapping for that socket. The nonce is then given to the master over HTTPS (heartbeat for a host, `punch` for a
//!   joining client), so the master can tie the mapping to a signed-in account.
//! * [`Client::punch`] and the host's [`HostAgent::handle`]: the master tells the host (`NAT_PUNCH`, over the hole the
//!   host keeps open to the master) where the client's mapping is, and the client where the host's is. Both then send
//!   `NAT_HELLO` to each other at once; each side's outgoing packet makes its own router accept the other's, and the
//!   first hello that arrives shows the path is open ([`Path::relayed`] = false).
//! * Relay: when the routers cannot be punched (symmetric NAT) and the master offers it, both sides wrap their packets
//!   in `NAT_RELAY` and the master forwards them. Slower and rate-limited by the master, but it always works.
//!
//! Application packets then use [`data_packet`] (type 40); over a relay they travel inside `NAT_RELAY`. What
//! carries the game over such a path is not part of this module.
//!
//! All packets begin with the usual `U8 type, U8 flags, U32 key` header ([`crate::query`]).

use crate::query::{header, parse_header, PacketError, Reader};
#[cfg(test)]
use crate::query::put_cstr;
use std::collections::VecDeque;
use std::io::{self, Read};
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const NAT_BIND: u8 = 30;
pub const NAT_BOUND: u8 = 31;
pub const NAT_PUNCH: u8 = 32;
pub const NAT_HELLO: u8 = 33;
pub const NAT_RELAY: u8 = 34;
pub const DATA: u8 = 40;

/// Largest application payload (the master drops bigger relay packets).
pub const MAX_PAYLOAD: usize = 1380;

const HELLO_HOST: u8 = 1;
const HELLO_CLIENT: u8 = 0;
const HELLO_EVERY: Duration = Duration::from_millis(100);
const RELAY_AFTER: Duration = Duration::from_millis(2500);
const RELAY_EVERY: Duration = Duration::from_millis(250);
const CONFIRMS: usize = 5;
const CONFIRM_GAP: Duration = Duration::from_millis(40);
const BIND_EVERY: Duration = Duration::from_secs(10);
const SESSION_LIFETIME: Duration = Duration::from_secs(10);
const MAX_PENDING: usize = 16;
const MAX_INBOX: usize = 256;

/// A random 64-bit value from the operating system (`/dev/urandom` where there is one, else the std hasher's random keys).
pub fn random_u64() -> u64 {
    let mut b = [0u8; 8];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        if f.read_exact(&mut b).is_ok() {
            return u64::from_le_bytes(b);
        }
    }
    use std::hash::{BuildHasher, Hasher};
    let a = std::collections::hash_map::RandomState::new().build_hasher().finish();
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(a);
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    h.finish() ^ a.rotate_left(17)
}

/// A nonce is never 0 (the master treats 0 as "none").
pub fn new_nonce() -> u64 {
    loop {
        let n = random_u64();
        if n != 0 {
            return n;
        }
    }
}

// ------------------------------------------------------------------------------------------------------ packets
pub fn bind_packet(nonce: u64) -> Vec<u8> {
    let mut o = header(NAT_BIND, 0, 1);
    o.extend_from_slice(&nonce.to_le_bytes());
    o
}

fn parse_addr(r: &mut Reader) -> Result<SocketAddr, PacketError> {
    let ip: IpAddr = r.cstr()?.parse().map_err(|_| PacketError::Short)?;
    Ok(SocketAddr::new(ip, r.u16()?))
}

/// `NAT_BOUND`: the nonce and the mapping the master saw.
pub fn parse_bound(d: &[u8]) -> Result<(u64, SocketAddr), PacketError> {
    let (t, _, _, mut r) = parse_header(d)?;
    if t != NAT_BOUND {
        return Err(PacketError::Type(t));
    }
    let n = r.u64()?;
    Ok((n, parse_addr(&mut r)?))
}

/// `NAT_PUNCH` (master -> host): `(token, client mapping, relay offered)`.
pub fn parse_punch(d: &[u8]) -> Result<(u64, SocketAddr, bool), PacketError> {
    let (t, flags, _, mut r) = parse_header(d)?;
    if t != NAT_PUNCH {
        return Err(PacketError::Type(t));
    }
    let token = r.u64()?;
    Ok((token, parse_addr(&mut r)?, flags & 1 != 0))
}

pub fn hello_packet(token: u64, role: u8) -> Vec<u8> {
    let mut o = header(NAT_HELLO, role, 0);
    o.extend_from_slice(&token.to_le_bytes());
    o
}

/// `(token, role)`; role 0 = joining client, 1 = host.
pub fn parse_hello(d: &[u8]) -> Result<(u64, u8), PacketError> {
    let (t, role, _, mut r) = parse_header(d)?;
    if t != NAT_HELLO {
        return Err(PacketError::Type(t));
    }
    Ok((r.u64()?, role))
}

pub fn relay_packet(token: u64, payload: &[u8]) -> Vec<u8> {
    let mut o = header(NAT_RELAY, 0, 0);
    o.extend_from_slice(&token.to_le_bytes());
    o.extend_from_slice(payload);
    o
}

pub fn parse_relay(d: &[u8]) -> Result<(u64, &[u8]), PacketError> {
    let (t, _, _, mut r) = parse_header(d)?;
    if t != NAT_RELAY {
        return Err(PacketError::Type(t));
    }
    let token = r.u64()?;
    Ok((token, r.rest()))
}

/// An application packet on an open path.
pub fn data_packet(payload: &[u8]) -> Vec<u8> {
    let mut o = header(DATA, 0, 0);
    o.extend_from_slice(&payload[..payload.len().min(MAX_PAYLOAD)]);
    o
}

pub fn parse_data(d: &[u8]) -> Result<&[u8], PacketError> {
    let (t, _, _, mut r) = parse_header(d)?;
    if t != DATA {
        return Err(PacketError::Type(t));
    }
    Ok(r.rest())
}

/// Is this datagram one the NAT code handles?
pub fn is_nat_packet(d: &[u8]) -> bool {
    matches!(d.first(), Some(t) if (NAT_BIND..=NAT_RELAY).contains(t) || *t == DATA)
}

// ------------------------------------------------------------------------------------------------------ path
/// An open path between a host and a client.
pub struct Path {
    pub sock: UdpSocket,
    pub peer: SocketAddr,
    pub master: SocketAddr,
    pub token: u64,
    /// True when packets go through the master.
    pub relayed: bool,
}

impl Path {
    /// A path straight to `peer` (LAN, or a host with a forwarded port): no master, no token.
    pub fn direct(peer: SocketAddr) -> io::Result<Path> {
        let sock = UdpSocket::bind(if peer.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" })?;
        Ok(Path { sock, peer, master: peer, token: 0, relayed: false })
    }

    pub fn send(&self, payload: &[u8]) -> io::Result<()> {
        let d = data_packet(payload);
        if self.relayed {
            self.sock.send_to(&relay_packet(self.token, &d), self.master)?;
        } else {
            self.sock.send_to(&d, self.peer)?;
        }
        Ok(())
    }

    /// Waits up to the socket's read timeout; `Ok(None)` when nothing arrived or what arrived was not application data.
    pub fn recv(&self, buf: &mut [u8]) -> io::Result<Option<Vec<u8>>> {
        let (n, from) = match self.sock.recv_from(buf) {
            Ok(x) => x,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Ok(None),
            Err(e) => return Err(e),
        };
        let d = &buf[..n];
        if self.relayed {
            if from != self.master {
                return Ok(None);
            }
            return Ok(parse_relay(d).ok().filter(|(t, _)| *t == self.token).and_then(|(_, p)| parse_data(p).ok()).map(|p| p.to_vec()));
        }
        if from != self.peer && from.ip() != self.peer.ip() {
            return Ok(None);
        }
        Ok(parse_data(d).ok().map(|p| p.to_vec()))
    }
}

// ------------------------------------------------------------------------------------------------------ client
/// A bound UDP socket of a player who is about to join a game.
pub struct Client {
    pub sock: UdpSocket,
    pub nonce: u64,
    /// The router's mapping of `sock` as the master saw it.
    pub mapping: SocketAddr,
    pub master: SocketAddr,
}

impl Client {
    /// Sends `NAT_BIND` until the master answers (every 300 ms, up to `timeout`). Blocking: call from a worker thread.
    pub fn bind(master: SocketAddr, timeout: Duration) -> io::Result<Client> {
        let sock = UdpSocket::bind(if master.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" })?;
        sock.set_read_timeout(Some(Duration::from_millis(50)))?;
        let nonce = new_nonce();
        let started = Instant::now();
        let mut last = None::<Instant>;
        let mut buf = [0u8; 512];
        while started.elapsed() < timeout {
            if last.map_or(true, |t| t.elapsed() >= Duration::from_millis(300)) {
                let _ = sock.send_to(&bind_packet(nonce), master);
                last = Some(Instant::now());
            }
            if let Ok((n, from)) = sock.recv_from(&mut buf) {
                if from == master {
                    if let Ok((got, mapping)) = parse_bound(&buf[..n]) {
                        if got == nonce {
                            return Ok(Client { sock, nonce, mapping, master });
                        }
                    }
                }
            }
        }
        Err(io::Error::new(io::ErrorKind::TimedOut, "the master server did not answer on its UDP port"))
    }

    /// Opens the path to the host the master named (`token`, `host` from its `punch` answer). Blocking.
    pub fn punch(self, token: u64, host: SocketAddr, relay_offered: bool, timeout: Duration) -> io::Result<Path> {
        let Client { sock, master, .. } = self;
        sock.set_read_timeout(Some(Duration::from_millis(30)))?;
        let started = Instant::now();
        let (mut last_hello, mut last_relay) = (None::<Instant>, None::<Instant>);
        let mut buf = [0u8; 2048];
        while started.elapsed() < timeout {
            if last_hello.map_or(true, |t| t.elapsed() >= HELLO_EVERY) {
                let _ = sock.send_to(&hello_packet(token, HELLO_CLIENT), host);
                last_hello = Some(Instant::now());
            }
            if relay_offered && started.elapsed() >= RELAY_AFTER && last_relay.map_or(true, |t| t.elapsed() >= RELAY_EVERY) {
                let _ = sock.send_to(&relay_packet(token, &hello_packet(token, HELLO_CLIENT)), master);
                last_relay = Some(Instant::now());
            }
            let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
            let d = &buf[..n];
            match d.first() {
                Some(&NAT_HELLO) => {
                    if let Ok((t, role)) = parse_hello(d) {
                        if t == token && role == HELLO_HOST {
                            // the host's hello opened *its* router; tell it we are here (our earlier hellos may have been
                            // dropped before that), a few times because any of them can be lost
                            for _ in 0..CONFIRMS {
                                let _ = sock.send_to(&hello_packet(token, HELLO_CLIENT), from);
                                std::thread::sleep(CONFIRM_GAP);
                            }
                            return Ok(Path { sock, peer: from, master, token, relayed: false });
                        }
                    }
                }
                Some(&NAT_RELAY) if from == master => {
                    if let Ok((t, inner)) = parse_relay(d) {
                        if t == token && matches!(parse_hello(inner), Ok((tt, HELLO_HOST)) if tt == token) {
                            for _ in 0..CONFIRMS {
                                let _ = sock.send_to(&relay_packet(token, &hello_packet(token, HELLO_CLIENT)), master);
                                std::thread::sleep(CONFIRM_GAP);
                            }
                            return Ok(Path { sock, peer: master, master, token, relayed: true });
                        }
                    }
                }
                _ => {}
            }
        }
        Err(io::Error::new(io::ErrorKind::TimedOut, "no path to the host: its router did not accept the connection"))
    }
}

// ------------------------------------------------------------------------------------------------------ host
/// A client that reached the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Established {
    pub token: u64,
    /// Where application packets go (the master's address when `relayed`).
    pub peer: SocketAddr,
    pub relayed: bool,
}

#[derive(Debug)]
struct Pending {
    token: u64,
    client: SocketAddr,
    relay_offered: bool,
    started: Instant,
    last_hello: Option<Instant>,
    last_relay: Option<Instant>,
    done: bool,
}

#[derive(Default)]
struct HostState {
    master: Option<SocketAddr>,
    mapping: Option<SocketAddr>,
    mapping_changed: bool,
    last_bind: Option<Instant>,
    sessions: Vec<Pending>,
    ready: Vec<Established>,
    /// Established paths by token: where to send, and whether through the master.
    paths: Vec<Established>,
    inbox: VecDeque<(u64, Vec<u8>)>,
}

/// The host's side. The game's UDP socket (the one that answers the queries) feeds every NAT datagram to
/// [`HostAgent::handle`] and calls [`HostAgent::tick`] a few times a second; the heartbeat thread reads
/// [`HostAgent::mapping`] and [`HostAgent::nonce`].
pub struct HostAgent {
    pub nonce: u64,
    st: Mutex<HostState>,
}

impl Default for HostAgent {
    fn default() -> Self {
        HostAgent::new()
    }
}

impl HostAgent {
    pub fn new() -> HostAgent {
        HostAgent { nonce: new_nonce(), st: Mutex::new(HostState::default()) }
    }

    /// Where the master listens (its UDP port); until set the agent sends nothing.
    pub fn set_master(&self, master: SocketAddr) {
        if let Ok(mut s) = self.st.lock() {
            if s.master != Some(master) {
                s.master = Some(master);
                s.mapping = None;
                s.last_bind = None;
            }
        }
    }

    /// The mapping the master last reported for the game socket.
    pub fn mapping(&self) -> Option<SocketAddr> {
        self.st.lock().ok().and_then(|s| s.mapping)
    }

    /// True once after the mapping changed (the master must be told: heartbeat again).
    pub fn take_mapping_changed(&self) -> bool {
        self.st.lock().map(|mut s| std::mem::take(&mut s.mapping_changed)).unwrap_or(false)
    }

    /// Clients that have reached the host since the last call.
    pub fn take_established(&self) -> Vec<Established> {
        self.st.lock().map(|mut s| std::mem::take(&mut s.ready)).unwrap_or_default()
    }

    /// Does this established client's path go through the master?
    pub fn is_relayed(&self, token: u64) -> bool {
        self.st.lock().map(|s| s.paths.iter().any(|p| p.token == token && p.relayed)).unwrap_or(false)
    }

    /// Forgets an established client (its connection ended).
    pub fn forget(&self, token: u64) {
        if let Ok(mut s) = self.st.lock() {
            s.paths.retain(|p| p.token != token);
            s.inbox.retain(|(t, _)| *t != token);
        }
    }

    /// Application packets received from established clients: `(token, payload)`.
    pub fn recv(&self) -> Option<(u64, Vec<u8>)> {
        self.st.lock().ok().and_then(|mut s| s.inbox.pop_front())
    }

    pub fn send(&self, sock: &UdpSocket, token: u64, payload: &[u8]) -> io::Result<()> {
        let (p, master) = {
            let s = self.st.lock().map_err(|_| io::Error::new(io::ErrorKind::Other, "poisoned"))?;
            (s.paths.iter().find(|p| p.token == token).cloned(), s.master)
        };
        let Some(p) = p else { return Err(io::Error::new(io::ErrorKind::NotFound, "no such connection")) };
        let d = data_packet(payload);
        if p.relayed {
            sock.send_to(&relay_packet(token, &d), master.ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no master"))?)?;
        } else {
            sock.send_to(&d, p.peer)?;
        }
        Ok(())
    }

    /// Periodic work: re-send the bind (keeps the router's hole to the master open and notices a new mapping) and
    /// the hellos of sessions still being punched.
    pub fn tick(&self, sock: &UdpSocket) {
        let now = Instant::now();
        let Ok(mut s) = self.st.lock() else { return };
        let Some(master) = s.master else { return };
        if s.last_bind.map_or(true, |t| now.duration_since(t) >= BIND_EVERY || (s.mapping.is_none() && now.duration_since(t) >= Duration::from_millis(500))) {
            let _ = sock.send_to(&bind_packet(self.nonce), master);
            s.last_bind = Some(now);
        }
        s.sessions.retain(|p| !p.done && now.duration_since(p.started) < SESSION_LIFETIME);
        for p in s.sessions.iter_mut() {
            if p.last_hello.map_or(true, |t| now.duration_since(t) >= HELLO_EVERY) {
                let _ = sock.send_to(&hello_packet(p.token, HELLO_HOST), p.client);
                p.last_hello = Some(now);
            }
            if p.relay_offered
                && now.duration_since(p.started) >= RELAY_AFTER
                && p.last_relay.map_or(true, |t| now.duration_since(t) >= RELAY_EVERY)
            {
                let _ = sock.send_to(&relay_packet(p.token, &hello_packet(p.token, HELLO_HOST)), master);
                p.last_relay = Some(now);
            }
        }
    }

    /// Handles one datagram if it is a NAT packet (returns true), else leaves it to the caller.
    pub fn handle(&self, sock: &UdpSocket, d: &[u8], from: SocketAddr) -> bool {
        if !is_nat_packet(d) {
            return false;
        }
        let Ok(mut s) = self.st.lock() else { return true };
        let from_master = s.master == Some(from);
        match d[0] {
            NAT_BOUND if from_master => {
                if let Ok((n, m)) = parse_bound(d) {
                    if n == self.nonce {
                        if s.mapping != Some(m) {
                            s.mapping = Some(m);
                            s.mapping_changed = true;
                        }
                    }
                }
            }
            NAT_PUNCH if from_master => {
                if let Ok((token, client, relay_offered)) = parse_punch(d) {
                    if !s.sessions.iter().any(|p| p.token == token) && s.sessions.len() < MAX_PENDING {
                        // the first hello goes out at once: it is what opens this router for the client's packets
                        let _ = sock.send_to(&hello_packet(token, HELLO_HOST), client);
                        s.sessions.push(Pending { token, client, relay_offered, started: Instant::now(), last_hello: Some(Instant::now()), last_relay: None, done: false });
                    }
                }
            }
            NAT_HELLO => {
                if let Ok((token, HELLO_CLIENT)) = parse_hello(d) {
                    // the token is a secret only the master, this host and that client know: any source address is fine
                    let known = s.sessions.iter().position(|p| p.token == token);
                    let have = s.paths.iter().any(|p| p.token == token);
                    if known.is_some() || have {
                        let _ = sock.send_to(&hello_packet(token, HELLO_HOST), from);
                        if let Some(i) = known {
                            s.sessions[i].done = true;
                        }
                        if !have {
                            let e = Established { token, peer: from, relayed: false };
                            s.paths.push(e.clone());
                            s.ready.push(e);
                        }
                    }
                }
            }
            NAT_RELAY if from_master => {
                if let Ok((token, inner)) = parse_relay(d) {
                    let known = s.sessions.iter().position(|p| p.token == token);
                    let path = s.paths.iter().find(|p| p.token == token).cloned();
                    if matches!(parse_hello(inner), Ok((t, HELLO_CLIENT)) if t == token) {
                        if known.is_some() || path.is_some() {
                            let _ = sock.send_to(&relay_packet(token, &hello_packet(token, HELLO_HOST)), from);
                            if let Some(i) = known {
                                s.sessions[i].done = true;
                            }
                            if path.is_none() {
                                let e = Established { token, peer: from, relayed: true };
                                s.paths.push(e.clone());
                                s.ready.push(e);
                            }
                        }
                    } else if let (Some(p), Ok(payload)) = (path, parse_data(inner)) {
                        if p.relayed && s.inbox.len() < MAX_INBOX {
                            s.inbox.push_back((token, payload.to_vec()));
                        }
                    }
                }
            }
            DATA => {
                if let Ok(payload) = parse_data(d) {
                    // the exact address first; a client whose router moved its port is still found by its IP
                    let p = s.paths.iter().find(|p| !p.relayed && p.peer == from).or_else(|| s.paths.iter().find(|p| !p.relayed && p.peer.ip() == from.ip())).cloned();
                    match p {
                        Some(p) => {
                            if s.inbox.len() < MAX_INBOX {
                                s.inbox.push_back((p.token, payload.to_vec()));
                            }
                        }
                        None => return false, // not a brokered client: a direct connection, the caller's business
                    }
                }
            }
            _ => {}
        }
        true
    }
}

/// `NAT_BIND`/`NAT_BOUND` answered the way the master does, plus the brokering and relay it does, as a model of the
/// real server for tests (`server/orbz_server/nat.py` is the real one; `tests/nat_python.rs` runs both together).
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    pub struct Master {
        pub addr: SocketAddr,
        pub sock: UdpSocket,
        state: Arc<Mutex<(HashMap<u64, SocketAddr>, HashMap<u64, (SocketAddr, SocketAddr)>)>>,
        stop: Arc<AtomicBool>,
    }

    impl Master {
        pub fn start(relay: bool) -> Master {
            let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
            sock.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
            let addr = sock.local_addr().unwrap();
            let state = Arc::new(Mutex::new((HashMap::new(), HashMap::new())));
            let stop = Arc::new(AtomicBool::new(false));
            let (s2, st2, stop2) = (sock.try_clone().unwrap(), state.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut buf = [0u8; 2048];
                while !stop2.load(Ordering::Relaxed) {
                    let Ok((n, from)) = s2.recv_from(&mut buf) else { continue };
                    let d = &buf[..n];
                    match d.first() {
                        Some(&NAT_BIND) => {
                            let (_, _, key, mut r) = parse_header(d).unwrap();
                            let nonce = r.u64().unwrap();
                            st2.lock().unwrap().0.insert(nonce, from);
                            let mut o = header(NAT_BOUND, 0, key);
                            o.extend_from_slice(&nonce.to_le_bytes());
                            put_cstr(&mut o, &from.ip().to_string());
                            o.extend_from_slice(&from.port().to_le_bytes());
                            s2.send_to(&o, from).unwrap();
                        }
                        Some(&NAT_RELAY) if relay => {
                            let (token, _) = parse_relay(d).unwrap();
                            let g = st2.lock().unwrap();
                            if let Some(&(h, c)) = g.1.get(&token) {
                                let to = if from == h { c } else if from == c { h } else { continue };
                                s2.send_to(d, to).unwrap();
                            }
                        }
                        _ => {}
                    }
                }
            });
            Master { addr, sock, state, stop }
        }

        /// What the HTTPS `punch` verb does: `(token, host mapping)`.
        pub fn punch(&self, host_nonce: u64, client_nonce: u64, token: u64, offer_relay: bool) -> SocketAddr {
            self.punch_told(host_nonce, client_nonce, token, offer_relay, None)
        }

        /// As `punch`, but the host is told `told` as the client's address (a router that eats the punch).
        pub fn punch_told(&self, host_nonce: u64, client_nonce: u64, token: u64, offer_relay: bool, told: Option<SocketAddr>) -> SocketAddr {
            let mut g = self.state.lock().unwrap();
            let host = g.0[&host_nonce];
            let client = g.0[&client_nonce];
            g.1.insert(token, (host, client));
            let client = told.unwrap_or(client);
            let mut o = header(NAT_PUNCH, offer_relay as u8, 0);
            o.extend_from_slice(&token.to_le_bytes());
            put_cstr(&mut o, &client.ip().to_string());
            o.extend_from_slice(&client.port().to_le_bytes());
            self.sock.send_to(&o, host).unwrap();
            host
        }
    }

    impl Drop for Master {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    /// The host's game socket: a thread that feeds the agent like the query responder does.
    fn host_socket(agent: Arc<HostAgent>) -> (UdpSocket, SocketAddr, Arc<std::sync::atomic::AtomicBool>) {
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        sock.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let addr = sock.local_addr().unwrap();
        let s2 = sock.try_clone().unwrap();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let st = stop.clone();
        thread::spawn(move || {
            let mut buf = [0u8; 2048];
            while !st.load(std::sync::atomic::Ordering::Relaxed) {
                if let Ok((n, from)) = s2.recv_from(&mut buf) {
                    agent.handle(&s2, &buf[..n], from);
                }
                agent.tick(&s2);
            }
        });
        (sock, addr, stop)
    }

    fn wait<T>(mut f: impl FnMut() -> Option<T>) -> T {
        let t0 = Instant::now();
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(t0.elapsed() < Duration::from_secs(8), "timed out");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn packets_round_trip() {
        assert_eq!(parse_hello(&hello_packet(0x1122334455667788, 1)).unwrap(), (0x1122334455667788, 1));
        assert_eq!(parse_relay(&relay_packet(5, b"abc")).unwrap(), (5, &b"abc"[..]));
        assert_eq!(parse_data(&data_packet(b"xyz")).unwrap(), b"xyz");
        assert!(parse_hello(&data_packet(b"x")).is_err());
        assert!(parse_bound(&[NAT_BOUND, 0, 0, 0, 0, 0, 1]).is_err());
        assert!(is_nat_packet(&hello_packet(1, 0)) && !is_nat_packet(&[10, 0, 0, 0, 0, 0]));
        assert_eq!(bind_packet(7).len(), 6 + 8);
        assert!(data_packet(&vec![0u8; 5000]).len() <= 6 + MAX_PAYLOAD);
    }

    #[test]
    fn a_bind_learns_the_mapping() {
        let m = fake::Master::start(false);
        let c = Client::bind(m.addr, Duration::from_secs(3)).unwrap();
        assert_eq!(c.mapping, c.sock.local_addr().map(|a| SocketAddr::new("127.0.0.1".parse().unwrap(), a.port())).unwrap());
        assert_ne!(c.nonce, 0);
    }

    #[test]
    fn no_master_means_a_timeout_not_a_hang() {
        let dead = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let e = Client::bind(dead, Duration::from_millis(700)).err().unwrap();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn a_client_punches_through_to_a_host_and_data_flows_both_ways() {
        let m = fake::Master::start(false);
        let agent = Arc::new(HostAgent::new());
        let (hsock, _haddr, stop) = host_socket(agent.clone());
        agent.set_master(m.addr);
        let mapping = wait(|| agent.mapping());
        assert_eq!(mapping.port(), hsock.local_addr().unwrap().port());
        // a heartbeat would follow here (HTTPS); the client binds and the master brokers
        let client = Client::bind(m.addr, Duration::from_secs(3)).unwrap();
        let token = 0xABCDEF0123456789;
        let host = m.punch(agent.nonce, client.nonce, token, true);
        assert_eq!(host, mapping);
        let path = client.punch(token, host, true, Duration::from_secs(5)).unwrap();
        assert!(!path.relayed, "loopback needs no relay");
        let e = wait(|| agent.take_established().into_iter().next());
        assert_eq!((e.token, e.relayed), (token, false));

        path.sock.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        path.send(b"from client").unwrap();
        let (t, p) = wait(|| agent.recv());
        assert_eq!((t, p.as_slice()), (token, &b"from client"[..]));
        agent.send(&hsock, token, b"from host").unwrap();
        let mut buf = [0u8; 2048];
        let got = wait(|| path.recv(&mut buf).unwrap());
        assert_eq!(got, b"from host");
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    #[test]
    fn a_wrong_token_or_stranger_is_not_let_in() {
        let m = fake::Master::start(false);
        let agent = Arc::new(HostAgent::new());
        let (_hsock, haddr, stop) = host_socket(agent.clone());
        agent.set_master(m.addr);
        wait(|| agent.mapping());
        let client = Client::bind(m.addr, Duration::from_secs(3)).unwrap();
        m.punch(agent.nonce, client.nonce, 1234, false);
        // someone guesses at the token
        let x = UdpSocket::bind("127.0.0.1:0").unwrap();
        x.send_to(&hello_packet(999, HELLO_CLIENT), haddr).unwrap();
        // an unsolicited punch notice from a stranger is ignored (only the master's address counts)
        let mut fake_punch = header(NAT_PUNCH, 0, 0);
        fake_punch.extend_from_slice(&5555u64.to_le_bytes());
        put_cstr(&mut fake_punch, "127.0.0.1");
        fake_punch.extend_from_slice(&x.local_addr().unwrap().port().to_le_bytes());
        x.send_to(&fake_punch, haddr).unwrap();
        x.send_to(&hello_packet(5555, HELLO_CLIENT), haddr).unwrap();
        thread::sleep(Duration::from_millis(400));
        assert!(agent.take_established().is_empty());
        let p = client.punch(1234, haddr, false, Duration::from_secs(5)).unwrap();
        assert_eq!(p.token, 1234);
        let e = wait(|| agent.take_established().into_iter().next());
        assert_eq!(e.token, 1234);
        assert!(agent.take_established().is_empty());
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    #[test]
    fn falls_back_to_the_relay_when_the_direct_path_is_closed() {
        let m = fake::Master::start(true);
        let agent = Arc::new(HostAgent::new());
        let (hsock, _haddr, stop) = host_socket(agent.clone());
        agent.set_master(m.addr);
        wait(|| agent.mapping());
        let client = Client::bind(m.addr, Duration::from_secs(3)).unwrap();
        let token = 77;
        // both are told the other is somewhere nothing answers (routers that drop the punch)
        let dead = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        m.punch_told(agent.nonce, client.nonce, token, true, Some(dead));
        let path = client.punch(token, dead, true, Duration::from_secs(8)).unwrap();
        assert!(path.relayed);
        let e = wait(|| agent.take_established().into_iter().next());
        assert!(e.relayed);

        path.send(b"via relay").unwrap();
        let (t, p) = wait(|| agent.recv());
        assert_eq!((t, p.as_slice()), (token, &b"via relay"[..]));
        agent.send(&hsock, token, b"back").unwrap();
        let mut buf = [0u8; 2048];
        assert_eq!(wait(|| path.recv(&mut buf).unwrap()), b"back");
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    #[test]
    fn without_a_relay_offer_a_closed_path_times_out() {
        let m = fake::Master::start(true);
        let client = Client::bind(m.addr, Duration::from_secs(3)).unwrap();
        let dead = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let e = client.punch(1, dead, false, Duration::from_millis(3200)).err().unwrap();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn the_host_keeps_its_hole_to_the_master_open_and_notices_a_new_mapping() {
        let m = fake::Master::start(false);
        let agent = HostAgent::new();
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        agent.tick(&sock); // no master yet: nothing is sent
        sock.set_nonblocking(true).unwrap();
        agent.set_master(m.addr);
        agent.tick(&sock);
        thread::sleep(Duration::from_millis(100));
        assert!(m.sock.local_addr().is_ok());
        // feed the bound answer by hand
        let mut o = header(NAT_BOUND, 0, 1);
        o.extend_from_slice(&agent.nonce.to_le_bytes());
        put_cstr(&mut o, "203.0.113.5");
        o.extend_from_slice(&40000u16.to_le_bytes());
        assert!(agent.handle(&sock, &o, m.addr));
        assert_eq!(agent.mapping(), Some("203.0.113.5:40000".parse().unwrap()));
        assert!(agent.take_mapping_changed());
        assert!(!agent.take_mapping_changed());
        // an answer from anybody else does not count
        let mut o2 = header(NAT_BOUND, 0, 1);
        o2.extend_from_slice(&agent.nonce.to_le_bytes());
        put_cstr(&mut o2, "6.6.6.6");
        o2.extend_from_slice(&1u16.to_le_bytes());
        agent.handle(&sock, &o2, "9.9.9.9:1".parse().unwrap());
        assert_eq!(agent.mapping(), Some("203.0.113.5:40000".parse().unwrap()));
    }
}
