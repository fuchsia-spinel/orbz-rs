//! The game connection between a joining client and a hosting game: [`Link`] (client, one worker thread) and [`Hub`]
//! (host, run by the thread that owns the game's UDP socket), both carrying the encrypted [`crate::secure::Session`].
//!
//! The game thread never touches the socket. It exchanges whole messages with the worker through channels / a shared
//! queue: [`Link::send`] / [`Link::poll`] on the client and [`HubHandle`] on the host.
//!
//! A client reaches the host either through a path the master brokered ([`crate::nat`]; the host knows the client by
//! its NAT session token) or straight at the host's address (LAN, or a forwarded port; the host knows it by address).
//! The token or the address kind is bound into the handshake's prologue ([`prologue`]).

use crate::nat::{data_packet, parse_data, HostAgent, Path, DATA};
use crate::secure::{Close, Event, HostKey, Initiator, Session, KIND_DATA, KIND_HS1, KIND_HS2};
use std::collections::{HashMap, VecDeque};
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Most clients one host serves at a time.
pub const MAX_PEERS: usize = 32;
const HANDSHAKES_PER_SECOND: u32 = 40;
const HANDSHAKES_PER_IP_PER_SECOND: u32 = 5;
/// A live session is not replaced by a new handshake from the same address unless it has been silent this long.
const REPLACE_AFTER: Duration = Duration::from_secs(2);
const HS_RESEND: Duration = Duration::from_millis(300);

/// What both sides bind into the handshake: the NAT session token, or "direct".
pub fn prologue(token: Option<u64>) -> Vec<u8> {
    let mut p = b"orbz-game-v1".to_vec();
    match token {
        Some(t) => {
            p.push(b'N');
            p.extend_from_slice(&t.to_le_bytes());
        }
        None => p.push(b'D'),
    }
    p
}

// ------------------------------------------------------------------------------------------------------ host
pub type PeerId = u32;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Route {
    /// Through a brokered NAT session.
    Nat(u64),
    /// From this address, no master involved.
    Direct(SocketAddr),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubEvent {
    /// A client completed the handshake; `hello` is the payload it sent with it.
    Connected { peer: PeerId, hello: Vec<u8>, relayed: bool, route: Route },
    Message { peer: PeerId, data: Vec<u8> },
    Datagram { peer: PeerId, data: Vec<u8> },
    Closed { peer: PeerId, reason: Close },
}

enum HubCmd {
    Send(PeerId, Vec<u8>),
    SendUnreliable(PeerId, Vec<u8>),
    Close(PeerId, u8),
}

#[derive(Default)]
struct HubIo {
    events: VecDeque<HubEvent>,
    cmds: VecDeque<HubCmd>,
}

/// The game thread's side of a [`Hub`].
#[derive(Clone)]
pub struct HubHandle {
    io: Arc<Mutex<HubIo>>,
    pub public_key: [u8; 32],
}

impl HubHandle {
    /// Everything that happened since the last call.
    pub fn poll(&self) -> Vec<HubEvent> {
        self.io.lock().map(|mut io| io.events.drain(..).collect()).unwrap_or_default()
    }
    pub fn send(&self, peer: PeerId, msg: Vec<u8>) {
        if let Ok(mut io) = self.io.lock() {
            io.cmds.push_back(HubCmd::Send(peer, msg));
        }
    }
    pub fn send_unreliable(&self, peer: PeerId, msg: Vec<u8>) {
        if let Ok(mut io) = self.io.lock() {
            io.cmds.push_back(HubCmd::SendUnreliable(peer, msg));
        }
    }
    pub fn close(&self, peer: PeerId, reason: u8) {
        if let Ok(mut io) = self.io.lock() {
            io.cmds.push_back(HubCmd::Close(peer, reason));
        }
    }
}

struct Peer {
    id: PeerId,
    route: Route,
    session: Session,
    msg1: Vec<u8>,
    msg2: Vec<u8>,
}

/// The host's half: owns the sessions, runs inside the thread that reads the game socket.
pub struct Hub {
    key: HostKey,
    peers: Vec<Peer>,
    io: Arc<Mutex<HubIo>>,
    next_id: PeerId,
    hs_window: (Instant, u32),
    hs_by_ip: HashMap<std::net::IpAddr, (Instant, u32)>,
}

impl Hub {
    pub fn new(key: HostKey) -> (Hub, HubHandle) {
        let io = Arc::new(Mutex::new(HubIo::default()));
        let handle = HubHandle { io: io.clone(), public_key: key.pk };
        (Hub { key, peers: Vec::new(), io, next_id: 1, hs_window: (Instant::now(), 0), hs_by_ip: HashMap::new() }, handle)
    }

    fn emit(&self, e: HubEvent) {
        if let Ok(mut io) = self.io.lock() {
            if io.events.len() < 4096 {
                io.events.push_back(e);
            }
        }
    }

    fn transmit(sock: &UdpSocket, agent: Option<&HostAgent>, route: Route, d: &[u8]) {
        match route {
            Route::Nat(t) => {
                if let Some(a) = agent {
                    let _ = a.send(sock, t, d);
                }
            }
            Route::Direct(addr) => {
                let _ = sock.send_to(&data_packet(d), addr);
            }
        }
    }

    fn handshake_allowed(&mut self, route: Route, now: Instant) -> bool {
        if now.duration_since(self.hs_window.0) >= Duration::from_secs(1) {
            self.hs_window = (now, 0);
        }
        self.hs_window.1 += 1;
        if self.hs_window.1 > HANDSHAKES_PER_SECOND {
            return false;
        }
        if let Route::Direct(a) = route {
            if self.hs_by_ip.len() > 2048 {
                self.hs_by_ip.retain(|_, (t, _)| now.duration_since(*t) < Duration::from_secs(1));
            }
            let e = self.hs_by_ip.entry(a.ip()).or_insert((now, 0));
            if now.duration_since(e.0) >= Duration::from_secs(1) {
                *e = (now, 0);
            }
            e.1 += 1;
            if e.1 > HANDSHAKES_PER_IP_PER_SECOND {
                return false;
            }
        }
        true
    }

    /// One game payload (the inside of a `DATA` packet) from `route`.
    pub fn on_payload(&mut self, sock: &UdpSocket, agent: Option<&HostAgent>, route: Route, payload: &[u8], now: Instant) {
        match payload.first().copied() {
            Some(KIND_DATA) => {
                if let Some(p) = self.peers.iter_mut().find(|p| p.route == route) {
                    p.session.handle(payload, now);
                }
            }
            Some(KIND_HS1) => {
                if let Some(i) = self.peers.iter().position(|p| p.route == route) {
                    if self.peers[i].msg1 == payload {
                        // the client did not get our answer: say it again
                        let m2 = self.peers[i].msg2.clone();
                        Hub::transmit(sock, agent, route, &m2);
                        return;
                    }
                    if now.duration_since(self.peers[i].session.last_heard()) < REPLACE_AFTER {
                        return; // someone (maybe spoofing) tries to take over a live session
                    }
                    let p = self.peers.remove(i);
                    self.emit(HubEvent::Closed { peer: p.id, reason: Close::Timeout });
                }
                if self.peers.len() >= MAX_PEERS || !self.handshake_allowed(route, now) {
                    return;
                }
                let pro = prologue(match route {
                    Route::Nat(t) => Some(t),
                    Route::Direct(_) => None,
                });
                let Some((msg2, session, hello)) = self.key.accept(payload, &pro, b"", now) else { return };
                let id = self.next_id;
                self.next_id += 1;
                Hub::transmit(sock, agent, route, &msg2);
                self.peers.push(Peer { id, route, session, msg1: payload.to_vec(), msg2 });
                let relayed = matches!(route, Route::Nat(t) if agent.map_or(false, |a| a.is_relayed(t)));
                self.emit(HubEvent::Connected { peer: id, hello, relayed, route });
            }
            _ => {}
        }
    }

    /// Queued commands, retransmissions, keepalives, timeouts: call every few milliseconds.
    pub fn tick(&mut self, sock: &UdpSocket, agent: Option<&HostAgent>, now: Instant) {
        let cmds: Vec<HubCmd> = self.io.lock().map(|mut io| io.cmds.drain(..).collect()).unwrap_or_default();
        for c in cmds {
            match c {
                HubCmd::Send(id, m) => {
                    if let Some(p) = self.peers.iter_mut().find(|p| p.id == id) {
                        if !p.session.send_reliable(&m) {
                            p.session.close(2); // the peer is not reading: its queue is full
                        }
                    }
                }
                HubCmd::SendUnreliable(id, m) => {
                    if let Some(p) = self.peers.iter_mut().find(|p| p.id == id) {
                        p.session.send_unreliable(&m);
                    }
                }
                HubCmd::Close(id, r) => {
                    if let Some(p) = self.peers.iter_mut().find(|p| p.id == id) {
                        p.session.close(r);
                    }
                }
            }
        }
        let mut events = Vec::new();
        for p in self.peers.iter_mut() {
            for d in p.session.poll(now) {
                Hub::transmit(sock, agent, p.route, &d);
            }
            while let Some(e) = p.session.recv() {
                events.push(match e {
                    Event::Message(data) => HubEvent::Message { peer: p.id, data },
                    Event::Datagram(data) => HubEvent::Datagram { peer: p.id, data },
                    Event::Closed(reason) => HubEvent::Closed { peer: p.id, reason },
                });
            }
        }
        for e in events {
            self.emit(e);
        }
        let gone: Vec<(PeerId, Route)> = self.peers.iter().filter(|p| p.session.is_closed()).map(|p| (p.id, p.route)).collect();
        if !gone.is_empty() {
            self.peers.retain(|p| !p.session.is_closed());
            if let Some(a) = agent {
                for (_, r) in gone {
                    if let Route::Nat(t) = r {
                        a.forget(t);
                    }
                }
            }
        }
    }

    /// Says goodbye to everybody (the game is shutting down); the next [`Hub::tick`] sends it.
    pub fn close_all(&mut self, reason: u8) {
        for p in self.peers.iter_mut() {
            p.session.close(reason);
        }
    }

    pub fn peer_count(&self) -> usize {
        self.peers.len()
    }
}

/// Is this datagram's first byte a game packet kind? (After the `DATA` header.)
pub fn game_payload(d: &[u8]) -> Option<&[u8]> {
    if d.first() == Some(&DATA) {
        parse_data(d).ok()
    } else {
        None
    }
}

// ------------------------------------------------------------------------------------------------------ client
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkEvent {
    /// The handshake succeeded; the host's reply payload.
    Connected(Vec<u8>),
    Message(Vec<u8>),
    Datagram(Vec<u8>),
    Closed(Close),
    /// The handshake did not complete.
    Failed(String),
}

enum LinkCmd {
    Reliable(Vec<u8>),
    Unreliable(Vec<u8>),
    Close(u8),
}

/// The client's connection to a host, driven by its own thread.
pub struct Link {
    tx: Sender<LinkCmd>,
    rx: Receiver<LinkEvent>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Link {
    /// Starts the handshake over `path`: `host_pk` is the host's published key, `prologue` as for [`prologue`], `hello`
    /// is what the host sees with the new connection (the game's connect request).
    pub fn connect(path: Path, host_pk: [u8; 32], prologue: Vec<u8>, hello: Vec<u8>, timeout: Duration) -> Link {
        let (tx, cmd_rx) = channel();
        let (ev_tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let thread = std::thread::Builder::new()
            .name("orbz-link".into())
            .spawn(move || run_link(path, host_pk, prologue, hello, timeout, cmd_rx, ev_tx, stop2))
            .ok();
        Link { tx, rx, stop, thread }
    }

    pub fn send(&self, msg: Vec<u8>) {
        let _ = self.tx.send(LinkCmd::Reliable(msg));
    }
    pub fn send_unreliable(&self, msg: Vec<u8>) {
        let _ = self.tx.send(LinkCmd::Unreliable(msg));
    }
    pub fn close(&self, reason: u8) {
        let _ = self.tx.send(LinkCmd::Close(reason));
    }
    pub fn poll(&self) -> Vec<LinkEvent> {
        std::iter::from_fn(|| self.rx.try_recv().ok()).collect()
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.tx.send(LinkCmd::Close(0));
        self.stop.store(true, Ordering::Relaxed);
        // the thread says goodbye and ends by itself; the game does not wait for it
        drop(self.thread.take());
    }
}

#[allow(clippy::too_many_arguments)]
fn run_link(path: Path, host_pk: [u8; 32], prologue: Vec<u8>, hello: Vec<u8>, timeout: Duration, cmds: Receiver<LinkCmd>, ev: Sender<LinkEvent>, stop: Arc<AtomicBool>) {
    let _ = path.sock.set_read_timeout(Some(Duration::from_millis(5)));
    let Some((ini, msg1)) = Initiator::start(&host_pk, &prologue, &hello) else {
        let _ = ev.send(LinkEvent::Failed("the host's key is not valid".into()));
        return;
    };
    let mut buf = [0u8; 2048];
    let started = Instant::now();
    let mut last = None::<Instant>;
    let mut session: Option<Session> = None;
    let mut pending_transport: Vec<Vec<u8>> = Vec::new();
    while session.is_none() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        if started.elapsed() >= timeout {
            let _ = ev.send(LinkEvent::Failed("The host did not answer the secure connection request.".into()));
            return;
        }
        if last.map_or(true, |t| t.elapsed() >= HS_RESEND) {
            let _ = path.send(&msg1);
            last = Some(Instant::now());
        }
        match path.recv(&mut buf) {
            Ok(Some(p)) if p.first() == Some(&KIND_HS2) => {
                if let Some((s, reply)) = ini.clone().finish(&p, Instant::now()) {
                    let _ = ev.send(LinkEvent::Connected(reply));
                    session = Some(s);
                } // else: not from the host we looked up (wrong key); keep waiting for the real one
            }
            Ok(Some(p)) if p.first() == Some(&KIND_DATA) && pending_transport.len() < 64 => pending_transport.push(p),
            Ok(_) => {}
            Err(_) => {}
        }
    }
    let mut s = session.unwrap();
    for p in pending_transport {
        s.handle(&p, Instant::now());
    }
    loop {
        let now = Instant::now();
        if stop.load(Ordering::Relaxed) {
            s.close(0);
        }
        while let Ok(c) = cmds.try_recv() {
            match c {
                LinkCmd::Reliable(m) => {
                    if !s.send_reliable(&m) {
                        s.close(2);
                    }
                }
                LinkCmd::Unreliable(m) => {
                    s.send_unreliable(&m);
                }
                LinkCmd::Close(r) => s.close(r),
            }
        }
        for d in s.poll(now) {
            let _ = path.send(&d);
        }
        while let Some(e) = s.recv() {
            let _ = ev.send(match e {
                Event::Message(m) => LinkEvent::Message(m),
                Event::Datagram(m) => LinkEvent::Datagram(m),
                Event::Closed(c) => LinkEvent::Closed(c),
            });
        }
        if s.is_closed() {
            return;
        }
        match path.recv(&mut buf) {
            Ok(Some(p)) => s.handle(&p, Instant::now()),
            Ok(None) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(5)), // e.g. ICMP "unreachable" echoes
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{HostInfo, Responder};

    fn host() -> (Responder, HubHandle, SocketAddr) {
        let (hub, handle) = Hub::new(HostKey::generate());
        let r = Responder::spawn_full("127.0.0.1:0", Arc::new(Mutex::new(HostInfo::default())), None, Some(hub)).unwrap();
        let addr = r.local_addr;
        (r, handle, addr)
    }

    fn direct_path(addr: SocketAddr) -> Path {
        Path { sock: UdpSocket::bind("127.0.0.1:0").unwrap(), peer: addr, master: addr, token: 0, relayed: false }
    }

    fn wait<T>(f: impl FnMut() -> Option<T>) -> T {
        wait_for("a condition", f)
    }

    /// Like `wait`, but a timeout says what was being waited for (the test below has five stages, and "timed out" alone does not
    /// tell a CI log which one stalled).
    fn wait_for<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
        let t0 = Instant::now();
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(t0.elapsed() < Duration::from_secs(20), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_client_connects_and_talks_both_ways() {
        let (_r, hub, addr) = host();
        let link = Link::connect(direct_path(addr), hub.public_key, prologue(None), b"CONNECT^me".to_vec(), Duration::from_secs(5));
        let mut evs = Vec::new();
        let peer = wait_for("the host to see the client connect", || {
            evs.extend(hub.poll());
            evs.iter().find_map(|e| if let HubEvent::Connected { peer, hello, .. } = e { assert_eq!(hello, b"CONNECT^me"); Some(*peer) } else { None })
        });
        wait_for("the client to finish the handshake", || link.poll().into_iter().find(|e| matches!(e, LinkEvent::Connected(_))));
        link.send(b"hello host".to_vec());
        link.send_unreliable(b"pos 1 2 3".to_vec());
        let mut got = Vec::new();
        wait_for("the host to get the client's reliable message and datagram", || {
            got.extend(hub.poll());
            (got.iter().any(|e| matches!(e, HubEvent::Message { data, .. } if data == b"hello host"))
                && got.iter().any(|e| matches!(e, HubEvent::Datagram { data, .. } if data == b"pos 1 2 3")))
            .then_some(())
        });
        hub.send(peer, b"welcome".to_vec());
        let big: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
        hub.send(peer, big.clone());
        let mut msgs = Vec::new();
        wait_for("the client to get the host's two messages (the second is 700 KB)", || {
            for e in link.poll() {
                if let LinkEvent::Message(m) = e {
                    msgs.push(m);
                }
            }
            (msgs.len() == 2).then_some(())
        });
        assert_eq!(msgs[0], b"welcome");
        assert_eq!(msgs[1], big);
        // the client leaves
        link.close(5);
        wait_for("the host to see the client's goodbye", || hub.poll().into_iter().find(|e| matches!(e, HubEvent::Closed { reason: Close::Remote(5), .. })));
    }

    #[test]
    fn the_wrong_host_key_never_connects() {
        let (_r, hub, addr) = host();
        let link = Link::connect(direct_path(addr), [7u8; 32], prologue(None), b"x".to_vec(), Duration::from_millis(900));
        let e = wait(|| link.poll().into_iter().find(|e| matches!(e, LinkEvent::Failed(_))));
        assert!(matches!(e, LinkEvent::Failed(_)));
        assert!(hub.poll().is_empty(), "the host saw no connection");
    }

    #[test]
    fn a_dead_host_fails_and_a_vanished_client_is_dropped() {
        let dead = UdpSocket::bind("127.0.0.1:0").unwrap();
        let link = Link::connect(direct_path(dead.local_addr().unwrap()), [9u8; 32], prologue(None), vec![], Duration::from_millis(700));
        wait(|| link.poll().into_iter().find(|e| matches!(e, LinkEvent::Failed(_))));
        // a client that goes silent: the host's session times out
        let (_r, hub, addr) = host();
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        let path = Path { sock: sock.try_clone().unwrap(), peer: addr, master: addr, token: 0, relayed: false };
        let (ini, m1) = Initiator::start(&hub.public_key, &prologue(None), b"hi").unwrap();
        path.send(&m1).unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut b = [0u8; 2048];
        let got = path.recv(&mut b).unwrap().unwrap();
        assert!(ini.finish(&got, Instant::now()).is_some());
        wait(|| hub.poll().into_iter().find(|e| matches!(e, HubEvent::Connected { .. })));
        // never speaks again; the host gives up after the session timeout
        let t0 = Instant::now();
        wait(|| hub.poll().into_iter().find(|e| matches!(e, HubEvent::Closed { reason: Close::Timeout, .. })));
        assert!(t0.elapsed() >= Duration::from_secs(8));
    }

    #[test]
    fn handshake_floods_and_garbage_do_not_hurt() {
        let (_r, hub, addr) = host();
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        for i in 0..300u32 {
            let mut d = data_packet(&[KIND_HS1]);
            d.extend_from_slice(&[i as u8; 80]);
            sock.send_to(&d, addr).unwrap();
            sock.send_to(&data_packet(&[KIND_DATA, 1, 2, 3]), addr).unwrap();
            sock.send_to(&[40u8; 3], addr).unwrap();
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(hub.poll().is_empty());
        // and a real client still gets in
        let link = Link::connect(direct_path(addr), hub.public_key, prologue(None), b"x".to_vec(), Duration::from_secs(5));
        wait(|| link.poll().into_iter().find(|e| matches!(e, LinkEvent::Connected(_))));
    }

    #[test]
    fn two_clients_are_told_apart() {
        let (_r, hub, addr) = host();
        let a = Link::connect(direct_path(addr), hub.public_key, prologue(None), b"A".to_vec(), Duration::from_secs(5));
        let b = Link::connect(direct_path(addr), hub.public_key, prologue(None), b"B".to_vec(), Duration::from_secs(5));
        let mut peers = HashMap::new();
        wait(|| {
            for e in hub.poll() {
                if let HubEvent::Connected { peer, hello, .. } = e {
                    peers.insert(hello, peer);
                }
            }
            (peers.len() == 2).then_some(())
        });
        hub.send(peers[&b"A".to_vec()], b"for a".to_vec());
        hub.send(peers[&b"B".to_vec()], b"for b".to_vec());
        let (mut ga, mut gb) = (Vec::new(), Vec::new());
        wait(|| {
            ga.extend(a.poll().into_iter().filter_map(|e| if let LinkEvent::Message(m) = e { Some(m) } else { None }));
            gb.extend(b.poll().into_iter().filter_map(|e| if let LinkEvent::Message(m) = e { Some(m) } else { None }));
            (!ga.is_empty() && !gb.is_empty()).then_some(())
        });
        assert_eq!((ga, gb), (vec![b"for a".to_vec()], vec![b"for b".to_vec()]));
    }
}
