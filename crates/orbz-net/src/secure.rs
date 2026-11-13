//! An encrypted, reliable game connection over UDP, with no I/O of its own (feed it datagrams and the clock, send what
//! it hands back).
//!
//! # Why not TLS here
//!
//! The master server is reached over HTTPS, but the game itself is UDP: a player behind a home router has to be
//! reachable without opening a port, and that is done by hole punching ([`crate::nat`]). TLS needs a TCP stream, and a
//! host without a certificate has nothing for a client to verify. So the game uses the same kind of design as
//! WireGuard and QUIC: a Noise handshake over X25519 and a ChaCha20-Poly1305 transport.
//!
//! # Handshake: `Noise_NK_25519_ChaChaPoly_SHA256`
//!
//! The client knows the host's static public key (the master publishes it with the game listing, over TLS; on a LAN
//! the first connection is trusted and then remembered). Message 1 carries a fresh ephemeral key and is encrypted to
//! the host's static key; message 2 mixes in the host's ephemeral. Both sides end with two directional keys and the
//! assurance that the other end holds the host's secret (so a man in the middle of the UDP path learns nothing and can
//! not impersonate the host). The NAT session token is part of the prologue, so a handshake is tied to the session the
//! master brokered. The client is *not* authenticated by the handshake; who a player is decided above this layer, as
//! it always was.
//!
//! # Transport
//!
//! Every packet is `kind(1) | packet number(8) | ChaCha20-Poly1305(frames)`, the header being the AAD and the nonce
//! being the packet number, so tampering, truncation and replays are rejected (a 64-packet replay window). Frames:
//! `ACK` (largest number + a 64-bit bitmap), `STREAM` (offset + bytes of the reliable, ordered byte stream), `DATAGRAM`
//! (one unreliable message), `PING`, `CLOSE`.
//!
//! The reliable stream carries length-prefixed messages ([`Session::send_reliable`] / [`Event::Message`]): ordered,
//! retransmitted on loss (fast retransmit after three later packets were acknowledged, or a retransmission timer from
//! a smoothed round-trip time), with a congestion window that grows by slow start and halves on loss, so a 1 MB
//! datablock download does not flood a home connection and an idle game costs one packet a second.
//! Unreliable messages ([`Session::send_unreliable`]) are for things that are replaced by the next update.
//!
//! A silent peer is dropped after [`TIMEOUT`].

use orbz_crypto::prim::{aead_open, aead_seal, hkdf_sha256, random_array, x25519, x25519_dh, X25519_BASE};
use orbz_crypto::sha256::sha256;
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

pub const KIND_HS1: u8 = 1;
pub const KIND_HS2: u8 = 2;
pub const KIND_DATA: u8 = 3;

const PROTOCOL: &[u8; 32] = b"Noise_NK_25519_ChaChaPoly_SHA256";

/// A silent peer is dropped after this long.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// An otherwise idle session sends a ping this often.
pub const KEEPALIVE: Duration = Duration::from_secs(1);

/// Plaintext bytes per packet (the datagram is 25 bytes longer; with the NAT headers it stays under 1280).
const PT_BUDGET: usize = 1200;
/// Stream bytes per frame, leaving room for the ACK frame and a few datagram bytes.
const SEG: usize = 900;
/// Largest unreliable message.
pub const MAX_DATAGRAM: usize = 1000;
/// Largest reliable message.
pub const MAX_MESSAGE: usize = 16 << 20;
/// Most bytes queued for sending on the reliable stream before [`Session::send_reliable`] refuses.
pub const MAX_QUEUE: usize = 64 << 20;
const MAX_REORDER_BUFFER: u64 = 8 << 20;
const INIT_CWND: f32 = 10.0;
const MAX_CWND: f32 = 160.0;
const MAX_BURST: usize = 32;
const MAX_DGRAMS: usize = 128;

// ------------------------------------------------------------------------------------------------------ handshake
fn nonce_for(n: u64) -> [u8; 12] {
    let mut o = [0u8; 12];
    o[4..].copy_from_slice(&n.to_le_bytes());
    o
}

#[derive(Clone)]
struct Symmetric {
    ck: [u8; 32],
    h: [u8; 32],
    k: Option<[u8; 32]>,
    n: u64,
}

impl Symmetric {
    fn new(prologue: &[u8], responder_static: &[u8; 32]) -> Symmetric {
        let mut s = Symmetric { ck: *PROTOCOL, h: *PROTOCOL, k: None, n: 0 };
        s.mix_hash(prologue);
        s.mix_hash(responder_static);
        s
    }
    fn mix_hash(&mut self, d: &[u8]) {
        let mut v = self.h.to_vec();
        v.extend_from_slice(d);
        self.h = sha256(&v);
    }
    fn mix_key(&mut self, ikm: &[u8]) {
        let o = hkdf_sha256(&self.ck, ikm, b"", 64);
        self.ck.copy_from_slice(&o[..32]);
        let mut k = [0u8; 32];
        k.copy_from_slice(&o[32..]);
        self.k = Some(k);
        self.n = 0;
    }
    fn encrypt_and_hash(&mut self, pt: &[u8]) -> Vec<u8> {
        match self.k {
            Some(k) => {
                let ct = aead_seal(&k, &nonce_for(self.n), &self.h, pt);
                self.n += 1;
                self.mix_hash(&ct);
                ct
            }
            None => {
                self.mix_hash(pt);
                pt.to_vec()
            }
        }
    }
    fn decrypt_and_hash(&mut self, ct: &[u8]) -> Option<Vec<u8>> {
        match self.k {
            Some(k) => {
                let pt = aead_open(&k, &nonce_for(self.n), &self.h, ct)?;
                self.n += 1;
                self.mix_hash(ct);
                Some(pt)
            }
            None => {
                self.mix_hash(ct);
                Some(ct.to_vec())
            }
        }
    }
    /// `(initiator->responder key, responder->initiator key)`
    fn split(&self) -> ([u8; 32], [u8; 32]) {
        let o = hkdf_sha256(&self.ck, b"", b"", 64);
        let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
        a.copy_from_slice(&o[..32]);
        b.copy_from_slice(&o[32..]);
        (a, b)
    }
}

/// The client's half of the handshake.
#[derive(Clone)]
pub struct Initiator {
    s: Symmetric,
    e_sk: [u8; 32],
}

impl Initiator {
    /// -> the first handshake datagram. `host_pk` is the host's published static key; `prologue` binds the handshake to
    /// whatever both sides agree on out of band (the NAT session token).
    pub fn start(host_pk: &[u8; 32], prologue: &[u8], payload: &[u8]) -> Option<(Initiator, Vec<u8>)> {
        Initiator::start_with(host_pk, prologue, payload, random_array::<32>())
    }

    /// As [`Initiator::start`] with a chosen ephemeral secret (for test vectors).
    pub fn start_with(host_pk: &[u8; 32], prologue: &[u8], payload: &[u8], e_sk: [u8; 32]) -> Option<(Initiator, Vec<u8>)> {
        let mut s = Symmetric::new(prologue, host_pk);
        let e_pk = x25519(&e_sk, &X25519_BASE);
        s.mix_hash(&e_pk);
        s.mix_key(&x25519_dh(&e_sk, host_pk)?); // es
        let mut msg = vec![KIND_HS1];
        msg.extend_from_slice(&e_pk);
        msg.extend_from_slice(&s.encrypt_and_hash(payload));
        Some((Initiator { s, e_sk }, msg))
    }

    /// Completes the handshake with the host's reply; `None` when it does not verify (wrong host key, tampering).
    pub fn finish(mut self, msg2: &[u8], now: Instant) -> Option<(Session, Vec<u8>)> {
        if msg2.len() < 1 + 32 + 16 || msg2[0] != KIND_HS2 {
            return None;
        }
        let re: [u8; 32] = msg2[1..33].try_into().ok()?;
        self.s.mix_hash(&re);
        self.s.mix_key(&x25519_dh(&self.e_sk, &re)?); // ee
        let payload = self.s.decrypt_and_hash(&msg2[33..])?;
        let (i2r, r2i) = self.s.split();
        Some((Session::new(i2r, r2i, now), payload))
    }
}

/// The host's static key pair, answering handshakes.
pub struct HostKey {
    pub sk: [u8; 32],
    pub pk: [u8; 32],
}

impl HostKey {
    pub fn generate() -> HostKey {
        HostKey::from_secret(random_array::<32>())
    }
    pub fn from_secret(sk: [u8; 32]) -> HostKey {
        HostKey { sk, pk: x25519(&sk, &X25519_BASE) }
    }

    /// Answers a first handshake datagram -> `(reply datagram, session, the client's payload)`.
    pub fn accept(&self, msg1: &[u8], prologue: &[u8], reply_payload: &[u8], now: Instant) -> Option<(Vec<u8>, Session, Vec<u8>)> {
        self.accept_with(msg1, prologue, reply_payload, now, random_array::<32>())
    }

    pub fn accept_with(&self, msg1: &[u8], prologue: &[u8], reply_payload: &[u8], now: Instant, e_sk: [u8; 32]) -> Option<(Vec<u8>, Session, Vec<u8>)> {
        if msg1.len() < 1 + 32 + 16 || msg1[0] != KIND_HS1 {
            return None;
        }
        let mut s = Symmetric::new(prologue, &self.pk);
        let re: [u8; 32] = msg1[1..33].try_into().ok()?;
        s.mix_hash(&re);
        s.mix_key(&x25519_dh(&self.sk, &re)?); // es
        let payload = s.decrypt_and_hash(&msg1[33..])?;
        let e_pk = x25519(&e_sk, &X25519_BASE);
        s.mix_hash(&e_pk);
        s.mix_key(&x25519_dh(&e_sk, &re)?); // ee
        let mut msg2 = vec![KIND_HS2];
        msg2.extend_from_slice(&e_pk);
        msg2.extend_from_slice(&s.encrypt_and_hash(reply_payload));
        let (i2r, r2i) = s.split();
        Some((msg2, Session::new(r2i, i2r, now), payload))
    }
}

// ------------------------------------------------------------------------------------------------------ session
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Close {
    /// We closed it.
    Local(u8),
    /// The peer said goodbye.
    Remote(u8),
    /// Nothing was heard for [`TIMEOUT`].
    Timeout,
    /// The peer broke the protocol.
    Protocol,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Message(Vec<u8>),
    Datagram(Vec<u8>),
    Closed(Close),
}

const F_ACK: u8 = 1;
const F_STREAM: u8 = 2;
const F_DGRAM: u8 = 3;
const F_PING: u8 = 4;
const F_CLOSE: u8 = 5;

struct Sent {
    pn: u64,
    at: Instant,
    segs: Vec<u64>,
}

pub struct Session {
    send_key: [u8; 32],
    recv_key: [u8; 32],
    next_pn: u64,
    // receiving
    rx_largest: Option<u64>,
    rx_bits: u64,
    ack_pending: bool,
    recv_off: u64,
    recv_segs: BTreeMap<u64, Vec<u8>>,
    stream_in: Vec<u8>,
    pos: usize,
    events: VecDeque<Event>,
    last_recv: Instant,
    // sending
    out_queue: VecDeque<u8>,
    next_off: u64,
    unacked: BTreeMap<u64, Vec<u8>>,
    retx: VecDeque<u64>,
    inflight: VecDeque<Sent>,
    dgrams: VecDeque<Vec<u8>>,
    last_send: Instant,
    flip: bool,
    // congestion and timing
    cwnd: f32,
    ssthresh: f32,
    recovery_pn: u64,
    largest_acked: Option<u64>,
    srtt: Option<Duration>,
    rttvar: Duration,
    backoff: u32,
    // state
    closing: Option<u8>,
    closed: bool,
    pub stats: Stats,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Stats {
    pub packets_sent: u64,
    pub packets_received: u64,
    pub bytes_sent: u64,
    pub bytes_received: u64,
    pub retransmits: u64,
    pub rejected: u64,
}

impl Session {
    fn new(send_key: [u8; 32], recv_key: [u8; 32], now: Instant) -> Session {
        Session {
            send_key,
            recv_key,
            next_pn: 0,
            rx_largest: None,
            rx_bits: 0,
            ack_pending: false,
            recv_off: 0,
            recv_segs: BTreeMap::new(),
            stream_in: Vec::new(),
            pos: 0,
            events: VecDeque::new(),
            last_recv: now,
            out_queue: VecDeque::new(),
            next_off: 0,
            unacked: BTreeMap::new(),
            retx: VecDeque::new(),
            inflight: VecDeque::new(),
            dgrams: VecDeque::new(),
            last_send: now,
            flip: false,
            cwnd: INIT_CWND,
            ssthresh: MAX_CWND,
            recovery_pn: 0,
            largest_acked: None,
            srtt: None,
            rttvar: Duration::from_millis(0),
            backoff: 1,
            closing: None,
            closed: false,
            stats: Stats::default(),
        }
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// When something was last heard from the peer.
    pub fn last_heard(&self) -> Instant {
        self.last_recv
    }

    /// Smoothed round-trip time, once measured.
    pub fn rtt(&self) -> Option<Duration> {
        self.srtt
    }

    /// Reliable bytes accepted but not yet acknowledged by the peer.
    pub fn queued_bytes(&self) -> usize {
        self.out_queue.len() + self.unacked.values().map(|v| v.len()).sum::<usize>()
    }

    /// Queues a message on the reliable, ordered stream. `false` when the queue is full or the session is closed.
    pub fn send_reliable(&mut self, msg: &[u8]) -> bool {
        if self.closed || self.closing.is_some() || msg.len() > MAX_MESSAGE || self.queued_bytes() + msg.len() > MAX_QUEUE {
            return false;
        }
        self.out_queue.extend((msg.len() as u32).to_le_bytes());
        self.out_queue.extend(msg.iter().copied());
        true
    }

    /// Queues an unreliable message (sent once, in the next packet with room; the oldest are dropped when too many wait).
    pub fn send_unreliable(&mut self, msg: &[u8]) -> bool {
        if self.closed || self.closing.is_some() || msg.len() > MAX_DATAGRAM {
            return false;
        }
        if self.dgrams.len() >= MAX_DGRAMS {
            self.dgrams.pop_front();
        }
        self.dgrams.push_back(msg.to_vec());
        true
    }

    /// Says goodbye (sent by the next [`Session::poll`]).
    pub fn close(&mut self, reason: u8) {
        if self.closing.is_none() && !self.closed {
            self.closing = Some(reason);
        }
    }

    pub fn recv(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    fn rx_rejects(&self, pn: u64) -> bool {
        match self.rx_largest {
            None => false,
            Some(l) => pn <= l && (l - pn >= 64 || (self.rx_bits >> (l - pn)) & 1 == 1),
        }
    }

    fn rx_mark(&mut self, pn: u64) {
        match self.rx_largest {
            None => {
                self.rx_largest = Some(pn);
                self.rx_bits = 1;
            }
            Some(l) if pn > l => {
                let s = pn - l;
                self.rx_bits = if s >= 64 { 0 } else { self.rx_bits << s };
                self.rx_bits |= 1;
                self.rx_largest = Some(pn);
            }
            Some(l) => self.rx_bits |= 1 << (l - pn),
        }
    }

    /// Processes one received transport datagram (anything else, or anything that does not verify, is ignored).
    pub fn handle(&mut self, d: &[u8], now: Instant) {
        if self.closed || d.len() < 1 + 8 + 16 + 1 || d[0] != KIND_DATA {
            return;
        }
        let pn = u64::from_le_bytes(d[1..9].try_into().unwrap());
        if self.rx_rejects(pn) {
            self.stats.rejected += 1;
            return;
        }
        let Some(pt) = aead_open(&self.recv_key, &nonce_for(pn), &d[..9], &d[9..]) else {
            self.stats.rejected += 1;
            return;
        };
        self.rx_mark(pn);
        self.last_recv = now;
        self.stats.packets_received += 1;
        self.stats.bytes_received += d.len() as u64;
        let mut eliciting = false;
        let mut i = 0usize;
        while i < pt.len() {
            let tag = pt[i];
            i += 1;
            match tag {
                F_ACK => {
                    if i + 16 > pt.len() {
                        return self.protocol_error();
                    }
                    let largest = u64::from_le_bytes(pt[i..i + 8].try_into().unwrap());
                    let bits = u64::from_le_bytes(pt[i + 8..i + 16].try_into().unwrap());
                    i += 16;
                    self.on_ack(largest, bits, now);
                }
                F_STREAM => {
                    if i + 10 > pt.len() {
                        return self.protocol_error();
                    }
                    let off = u64::from_le_bytes(pt[i..i + 8].try_into().unwrap());
                    let len = u16::from_le_bytes(pt[i + 8..i + 10].try_into().unwrap()) as usize;
                    i += 10;
                    if i + len > pt.len() {
                        return self.protocol_error();
                    }
                    eliciting = true;
                    self.on_stream(off, &pt[i..i + len]);
                    i += len;
                    if self.closed {
                        return;
                    }
                }
                F_DGRAM => {
                    if i + 2 > pt.len() {
                        return self.protocol_error();
                    }
                    let len = u16::from_le_bytes(pt[i..i + 2].try_into().unwrap()) as usize;
                    i += 2;
                    if i + len > pt.len() {
                        return self.protocol_error();
                    }
                    self.events.push_back(Event::Datagram(pt[i..i + len].to_vec()));
                    i += len;
                }
                F_PING => eliciting = true,
                F_CLOSE => {
                    let reason = pt.get(i).copied().unwrap_or(0);
                    self.closed = true;
                    self.events.push_back(Event::Closed(Close::Remote(reason)));
                    return;
                }
                _ => return self.protocol_error(),
            }
        }
        if eliciting {
            self.ack_pending = true;
        }
    }

    fn protocol_error(&mut self) {
        if !self.closed {
            self.closed = true;
            self.events.push_back(Event::Closed(Close::Protocol));
        }
    }

    fn on_stream(&mut self, off: u64, data: &[u8]) {
        if data.is_empty() || off + data.len() as u64 <= self.recv_off {
            return;
        }
        if off > self.recv_off + MAX_REORDER_BUFFER {
            return;
        }
        let keep = self.recv_segs.get(&off).map_or(0, |v| v.len());
        if data.len() > keep {
            self.recv_segs.insert(off, data.to_vec());
        }
        // deliver everything contiguous
        loop {
            let Some((&k, _)) = self.recv_segs.iter().next() else { break };
            if k > self.recv_off {
                break;
            }
            let seg = self.recv_segs.remove(&k).unwrap();
            let skip = (self.recv_off - k) as usize;
            if skip < seg.len() {
                self.stream_in.extend_from_slice(&seg[skip..]);
                self.recv_off += (seg.len() - skip) as u64;
            }
        }
        // cut messages
        loop {
            let avail = self.stream_in.len() - self.pos;
            if avail < 4 {
                break;
            }
            let len = u32::from_le_bytes(self.stream_in[self.pos..self.pos + 4].try_into().unwrap()) as usize;
            if len > MAX_MESSAGE {
                return self.protocol_error();
            }
            if avail < 4 + len {
                break;
            }
            let m = self.stream_in[self.pos + 4..self.pos + 4 + len].to_vec();
            self.pos += 4 + len;
            self.events.push_back(Event::Message(m));
        }
        if self.pos > 0 && self.pos * 2 >= self.stream_in.len() {
            self.stream_in.drain(..self.pos);
            self.pos = 0;
        }
    }

    fn on_ack(&mut self, largest: u64, bits: u64, now: Instant) {
        let mut acked_any = false;
        let mut i = 0;
        while i < self.inflight.len() {
            let pn = self.inflight[i].pn;
            let acked = pn <= largest && largest - pn < 64 && (bits >> (largest - pn)) & 1 == 1;
            if !acked {
                i += 1;
                continue;
            }
            let s = self.inflight.remove(i).unwrap();
            for off in &s.segs {
                self.unacked.remove(off);
            }
            if pn == largest {
                self.rtt_sample(now.saturating_duration_since(s.at));
            }
            acked_any = true;
            if self.cwnd < self.ssthresh {
                self.cwnd += 1.0;
            } else {
                self.cwnd += 1.0 / self.cwnd;
            }
            self.cwnd = self.cwnd.min(MAX_CWND);
        }
        if acked_any {
            self.backoff = 1;
        }
        self.largest_acked = Some(self.largest_acked.map_or(largest, |l| l.max(largest)));
        // packets three or more behind the newest acknowledged one are given up on
        if let Some(l) = self.largest_acked {
            let mut lost = Vec::new();
            while let Some(f) = self.inflight.front() {
                if f.pn + 3 <= l {
                    lost.push(self.inflight.pop_front().unwrap());
                } else {
                    break;
                }
            }
            for s in lost {
                self.on_lost(s, false);
            }
        }
    }

    fn rtt_sample(&mut self, r: Duration) {
        match self.srtt {
            None => {
                self.srtt = Some(r);
                self.rttvar = r / 2;
            }
            Some(s) => {
                let diff = if s > r { s - r } else { r - s };
                self.rttvar = self.rttvar * 3 / 4 + diff / 4;
                self.srtt = Some(s * 7 / 8 + r / 8);
            }
        }
    }

    fn rto(&self) -> Duration {
        let base = match self.srtt {
            None => Duration::from_millis(300),
            Some(s) => (s + self.rttvar * 4).clamp(Duration::from_millis(120), Duration::from_secs(2)),
        };
        base * self.backoff
    }

    fn on_lost(&mut self, s: Sent, timer: bool) {
        for off in &s.segs {
            if self.unacked.contains_key(off) && !self.retx.contains(off) {
                self.retx.push_back(*off);
                self.stats.retransmits += 1;
            }
        }
        if s.pn >= self.recovery_pn {
            self.ssthresh = (self.cwnd / 2.0).max(2.0);
            self.cwnd = self.ssthresh;
            self.recovery_pn = self.next_pn;
        }
        if timer {
            self.backoff = (self.backoff * 2).min(8);
        }
    }

    fn seal(&mut self, frames: &[u8]) -> (u64, Vec<u8>) {
        let pn = self.next_pn;
        self.next_pn += 1;
        let mut d = Vec::with_capacity(9 + frames.len() + 16);
        d.push(KIND_DATA);
        d.extend_from_slice(&pn.to_le_bytes());
        let sealed = aead_seal(&self.send_key, &nonce_for(pn), &d[..9], frames);
        d.extend_from_slice(&sealed);
        (pn, d)
    }

    /// Everything that is due: acknowledgements, new data, retransmissions, keepalives, goodbye. Call whenever
    /// something was queued or received and at least every ~20 ms; send each returned datagram to the peer.
    pub fn poll(&mut self, now: Instant) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        if self.closed {
            return out;
        }
        if now.saturating_duration_since(self.last_recv) >= TIMEOUT {
            self.closed = true;
            self.events.push_back(Event::Closed(Close::Timeout));
            return out;
        }
        if let Some(reason) = self.closing {
            // goodbye, three times in case one is lost
            for _ in 0..3 {
                let (_, d) = self.seal(&[F_CLOSE, reason]);
                out.push(d);
            }
            self.closed = true;
            self.events.push_back(Event::Closed(Close::Local(reason)));
            return out;
        }
        // timer-based loss
        let rto = self.rto();
        let mut lost = Vec::new();
        while let Some(f) = self.inflight.front() {
            if now.saturating_duration_since(f.at) >= rto {
                lost.push(self.inflight.pop_front().unwrap());
            } else {
                break;
            }
        }
        for s in lost {
            self.on_lost(s, true);
        }

        for _ in 0..MAX_BURST {
            self.flip = !self.flip;
            let mut f: Vec<u8> = Vec::with_capacity(PT_BUDGET);
            let mut segs: Vec<u64> = Vec::new();
            let mut eliciting = false;
            let has_ack = self.ack_pending && self.rx_largest.is_some();
            if has_ack {
                f.push(F_ACK);
                f.extend_from_slice(&self.rx_largest.unwrap().to_le_bytes());
                f.extend_from_slice(&self.rx_bits.to_le_bytes());
            }
            for pass in 0..2 {
                if (pass == 0) == self.flip {
                    // unreliable messages
                    while let Some(d) = self.dgrams.front() {
                        if f.len() + 3 + d.len() > PT_BUDGET {
                            break;
                        }
                        f.push(F_DGRAM);
                        f.extend_from_slice(&(d.len() as u16).to_le_bytes());
                        f.extend_from_slice(d);
                        self.dgrams.pop_front();
                    }
                } else if self.inflight.len() < self.cwnd as usize {
                    // retransmissions, then new data
                    while let Some(&off) = self.retx.front() {
                        let Some(b) = self.unacked.get(&off) else {
                            self.retx.pop_front();
                            continue;
                        };
                        if f.len() + 11 + b.len() > PT_BUDGET {
                            break;
                        }
                        f.push(F_STREAM);
                        f.extend_from_slice(&off.to_le_bytes());
                        f.extend_from_slice(&(b.len() as u16).to_le_bytes());
                        f.extend_from_slice(b);
                        segs.push(off);
                        eliciting = true;
                        self.retx.pop_front();
                    }
                    while !self.out_queue.is_empty() && self.retx.is_empty() && f.len() + 11 + 1 <= PT_BUDGET {
                        let n = self.out_queue.len().min(SEG).min(PT_BUDGET - f.len() - 11);
                        let seg: Vec<u8> = self.out_queue.drain(..n).collect();
                        f.push(F_STREAM);
                        f.extend_from_slice(&self.next_off.to_le_bytes());
                        f.extend_from_slice(&(n as u16).to_le_bytes());
                        f.extend_from_slice(&seg);
                        segs.push(self.next_off);
                        self.unacked.insert(self.next_off, seg);
                        self.next_off += n as u64;
                        eliciting = true;
                        if segs.len() >= 2 {
                            break;
                        }
                    }
                }
            }
            if f.len() == if has_ack { 17 } else { 0 } {
                // nothing to say but (possibly) an acknowledgement: send that, or a keepalive, and stop
                if has_ack {
                    let (_, d) = self.seal(&f);
                    self.finish_packet(d, now, true, &mut out);
                } else if self.inflight.is_empty() && now.saturating_duration_since(self.last_send) >= KEEPALIVE {
                    let (pn, d) = self.seal(&[F_PING]);
                    self.inflight.push_back(Sent { pn, at: now, segs: Vec::new() });
                    self.finish_packet(d, now, false, &mut out);
                }
                break;
            }
            let (pn, d) = self.seal(&f);
            if eliciting {
                self.inflight.push_back(Sent { pn, at: now, segs: segs.clone() });
            }
            self.finish_packet(d, now, has_ack, &mut out);
        }
        out
    }

    fn finish_packet(&mut self, d: Vec<u8>, now: Instant, acked: bool, out: &mut Vec<Vec<u8>>) {
        if acked {
            self.ack_pending = false;
        }
        self.last_send = now;
        self.stats.packets_sent += 1;
        self.stats.bytes_sent += d.len() as u64;
        out.push(d);
    }
}

// ------------------------------------------------------------------------------------------------------ tests
#[cfg(test)]
mod tests {
    use super::*;

    // ---- a deterministic lossy network
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn chance(&mut self, p: f64) -> bool {
            (self.next() % 1_000_000) as f64 / 1_000_000.0 < p
        }
    }

    struct Net {
        base: Instant,
        t: Duration,
        rng: Rng,
        loss: f64,
        dup: f64,
        delay: Duration,
        jitter: u64, // ms
        up: Vec<(Duration, Vec<u8>)>,   // client -> host
        down: Vec<(Duration, Vec<u8>)>, // host -> client
        cut: bool,
        tamper: bool,
    }

    impl Net {
        fn new(loss: f64, dup: f64, delay_ms: u64, jitter_ms: u64) -> Net {
            Net { base: Instant::now(), t: Duration::ZERO, rng: Rng(0x9e3779b97f4a7c15), loss, dup, delay: Duration::from_millis(delay_ms), jitter: jitter_ms, up: vec![], down: vec![], cut: false, tamper: false }
        }
        fn now(&self) -> Instant {
            self.base + self.t
        }
        fn put(&mut self, up: bool, d: Vec<u8>) {
            if self.cut || self.rng.chance(self.loss) {
                return;
            }
            let copies = if self.rng.chance(self.dup) { 2 } else { 1 };
            for _ in 0..copies {
                let mut d = d.clone();
                if self.tamper && self.rng.chance(0.3) {
                    let n = d.len();
                    d[(self.rng.next() as usize) % n] ^= 1 << (self.rng.next() % 8);
                }
                let j = if self.jitter > 0 { self.rng.next() % (self.jitter + 1) } else { 0 };
                let at = self.t + self.delay + Duration::from_millis(j);
                if up {
                    self.up.push((at, d));
                } else {
                    self.down.push((at, d));
                }
            }
        }
        /// One 5 ms step: deliver what is due, then let both sessions send.
        fn step(&mut self, c: &mut Session, h: &mut Session) {
            self.t += Duration::from_millis(5);
            let now = self.now();
            let t = self.t;
            let (due, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.up).into_iter().partition(|(at, _)| *at <= t);
            self.up = rest;
            for (_, d) in due {
                h.handle(&d, now);
            }
            let (due, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.down).into_iter().partition(|(at, _)| *at <= t);
            self.down = rest;
            for (_, d) in due {
                c.handle(&d, now);
            }
            for d in c.poll(now) {
                self.put(true, d);
            }
            for d in h.poll(now) {
                self.put(false, d);
            }
        }
    }

    fn pair(now: Instant) -> (Session, Session) {
        let host = HostKey::generate();
        let (ini, m1) = Initiator::start(&host.pk, b"tok", b"hello").unwrap();
        let (m2, hs, p1) = host.accept(&m1, b"tok", b"welcome", now).unwrap();
        assert_eq!(p1, b"hello");
        let (cs, p2) = ini.finish(&m2, now).unwrap();
        assert_eq!(p2, b"welcome");
        (cs, hs)
    }

    fn drain(s: &mut Session) -> Vec<Event> {
        std::iter::from_fn(|| s.recv()).collect()
    }

    #[test]
    fn handshake_authenticates_the_host_and_binds_the_prologue() {
        let now = Instant::now();
        let host = HostKey::generate();
        let other = HostKey::generate();
        let (_, m1) = Initiator::start(&host.pk, b"tok", b"").unwrap();
        assert!(other.accept(&m1, b"tok", b"", now).is_none(), "another host cannot read it");
        assert!(host.accept(&m1, b"other token", b"", now).is_none(), "a different prologue fails");
        let mut bad = m1.clone();
        bad[40] ^= 1;
        assert!(host.accept(&bad, b"tok", b"", now).is_none(), "tampered message 1");
        assert!(host.accept(&m1[..20], b"tok", b"", now).is_none());
        let (ini, m1) = Initiator::start(&host.pk, b"tok", b"x").unwrap();
        let (m2, _, _) = host.accept(&m1, b"tok", b"y", now).unwrap();
        let mut bad2 = m2.clone();
        bad2[40] ^= 1;
        assert!(Initiator::start(&host.pk, b"tok", b"x").unwrap().0.finish(&m2, now).is_none(), "reply to a different handshake");
        assert!(ini.finish(&bad2, now).is_none(), "tampered message 2");
        assert!(Initiator::start(&[0u8; 32], b"tok", b"").is_none(), "low-order host key");
    }

    #[test]
    fn handshake_matches_an_independent_implementation() {
        fn unhex(s: &str) -> Vec<u8> {
            if s == "-" {
                return Vec::new();
            }
            (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
        }
        let now = Instant::now();
        let mut n = 0;
        for line in include_str!("../tests/noise_vectors.txt").lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            let a32 = |i: usize| -> [u8; 32] { unhex(f[i]).try_into().unwrap() };
            let (rs, e_i, e_r) = (a32(1), a32(2), a32(3));
            let (prologue, p1, p2) = (unhex(f[4]), unhex(f[5]), unhex(f[6]));
            let host = HostKey::from_secret(rs);
            let (ini, msg1) = Initiator::start_with(&host.pk, &prologue, &p1, e_i).unwrap();
            assert_eq!(msg1, unhex(f[7]), "message 1 differs: {line}");
            let (msg2, hs, got1) = host.accept_with(&msg1, &prologue, &p2, now, e_r).unwrap();
            assert_eq!(got1, p1);
            assert_eq!(msg2, unhex(f[8]), "message 2 differs: {line}");
            let (cs, got2) = ini.finish(&msg2, now).unwrap();
            assert_eq!(got2, p2);
            assert_eq!(cs.send_key.to_vec(), unhex(f[9]));
            assert_eq!(cs.recv_key.to_vec(), unhex(f[10]));
            assert_eq!(hs.send_key.to_vec(), unhex(f[10]));
            assert_eq!(hs.recv_key.to_vec(), unhex(f[9]));
            n += 1;
        }
        assert!(n >= 40);
    }

    #[test]
    fn two_handshakes_give_independent_keys() {
        let now = Instant::now();
        let (mut a, _) = pair(now);
        let (mut b, _) = pair(now);
        a.send_reliable(b"x");
        let d = a.poll(now);
        b.handle(&d[0], now);
        assert!(b.recv().is_none());
    }

    #[test]
    fn messages_arrive_once_and_in_order_over_a_bad_network() {
        let mut net = Net::new(0.15, 0.1, 40, 60);
        let (mut c, mut h) = pair(net.now());
        let mut want_h = Vec::new();
        let mut want_c = Vec::new();
        for i in 0..1500u32 {
            let m: Vec<u8> = (0..(i % 97 + 1)).map(|k| (i as usize + k as usize) as u8).collect();
            c.send_reliable(&m);
            want_h.push(m);
            let m2 = i.to_le_bytes().repeat((i % 5 + 1) as usize);
            h.send_reliable(&m2);
            want_c.push(m2);
        }
        let (mut got_h, mut got_c) = (Vec::new(), Vec::new());
        for _ in 0..6000 {
            net.step(&mut c, &mut h);
            for e in drain(&mut h) {
                if let Event::Message(m) = e {
                    got_h.push(m)
                }
            }
            for e in drain(&mut c) {
                if let Event::Message(m) = e {
                    got_c.push(m)
                }
            }
            if got_h.len() == want_h.len() && got_c.len() == want_c.len() {
                break;
            }
        }
        assert_eq!(got_h, want_h);
        assert_eq!(got_c, want_c);
        assert!(c.stats.retransmits > 0, "the test must actually have lost packets");
    }

    #[test]
    fn a_megabyte_of_datablocks_crosses_a_lossy_wan_link() {
        let mut net = Net::new(0.05, 0.02, 40, 10);
        let (mut c, mut h) = pair(net.now());
        let blob: Vec<u8> = (0..1_000_000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
        h.send_reliable(&blob);
        let mut got = None;
        let mut steps = 0;
        while got.is_none() && steps < 20_000 {
            net.step(&mut c, &mut h);
            steps += 1;
            for e in drain(&mut c) {
                if let Event::Message(m) = e {
                    got = Some(m);
                }
            }
        }
        let secs = steps as f64 * 0.005;
        assert_eq!(got.as_deref(), Some(&blob[..]));
        assert!(secs < 25.0, "took {secs}s of simulated time");
        eprintln!("1 MB at 5% loss, 80 ms RTT: {secs:.1}s simulated, {} retransmits, {} packets", h.stats.retransmits, h.stats.packets_sent);
    }

    #[test]
    fn a_megabyte_on_a_clean_link_is_fast() {
        let mut net = Net::new(0.0, 0.0, 20, 0);
        let (mut c, mut h) = pair(net.now());
        let blob = vec![7u8; 1_000_000];
        h.send_reliable(&blob);
        let mut steps = 0;
        let mut done = false;
        while !done && steps < 4000 {
            net.step(&mut c, &mut h);
            steps += 1;
            done = drain(&mut c).iter().any(|e| matches!(e, Event::Message(m) if m.len() == blob.len()));
        }
        assert!(done);
        let secs = steps as f64 * 0.005;
        assert!(secs < 3.0, "{secs}");
        assert_eq!(h.stats.retransmits, 0);
        eprintln!("1 MB clean, 40 ms RTT: {secs:.2}s simulated");
    }

    #[test]
    fn unreliable_messages_are_not_retransmitted_but_arrive_intact() {
        let mut net = Net::new(0.3, 0.0, 20, 5);
        let (mut c, mut h) = pair(net.now());
        let mut got = Vec::new();
        for i in 0..400u32 {
            c.send_unreliable(&i.to_le_bytes());
            for _ in 0..4 {
                net.step(&mut c, &mut h);
            }
            for e in drain(&mut h) {
                if let Event::Datagram(m) = e {
                    got.push(u32::from_le_bytes(m.try_into().unwrap()));
                }
            }
        }
        for _ in 0..100 {
            net.step(&mut c, &mut h);
            for e in drain(&mut h) {
                if let Event::Datagram(m) = e {
                    got.push(u32::from_le_bytes(m.try_into().unwrap()));
                }
            }
        }
        assert!(got.len() > 200 && got.len() < 330, "{}", got.len());
        let mut s = got.clone();
        s.sort();
        s.dedup();
        assert_eq!(s.len(), got.len(), "no duplicates");
        assert!(got.iter().all(|&v| v < 400));
    }

    #[test]
    fn unreliable_traffic_does_not_starve_a_bulk_transfer_and_vice_versa() {
        let mut net = Net::new(0.02, 0.0, 20, 0);
        let (mut c, mut h) = pair(net.now());
        h.send_reliable(&vec![1u8; 400_000]);
        let (mut bulk, mut dg) = (false, 0);
        for i in 0..3000u32 {
            h.send_unreliable(&[i as u8; 400]);
            net.step(&mut c, &mut h);
            for e in drain(&mut c) {
                match e {
                    Event::Message(m) if m.len() == 400_000 => bulk = true,
                    Event::Datagram(_) => dg += 1,
                    _ => {}
                }
            }
        }
        assert!(bulk, "bulk transfer starved");
        assert!(dg > 1500, "datagrams starved: {dg}");
    }

    #[test]
    fn tampered_or_replayed_packets_are_dropped() {
        let now = Instant::now();
        let (mut c, mut h) = pair(now);
        c.send_unreliable(b"once");
        let pk = c.poll(now);
        assert_eq!(pk.len(), 1);
        h.handle(&pk[0], now);
        h.handle(&pk[0], now); // replay
        let ev = drain(&mut h);
        assert_eq!(ev, vec![Event::Datagram(b"once".to_vec())]);
        for i in 0..pk[0].len() {
            let mut bad = pk[0].clone();
            bad[i] ^= 0x80;
            h.handle(&bad, now);
        }
        assert!(drain(&mut h).is_empty());
        assert!(h.stats.rejected >= pk[0].len() as u64);
        // a packet from the other direction does not verify either
        h.send_unreliable(b"x");
        let back = h.poll(now);
        h.handle(&back[0], now);
        assert!(drain(&mut h).is_empty());
        // junk
        h.handle(&[], now);
        h.handle(&[KIND_DATA; 5], now);
        h.handle(&[9u8; 100], now);
        assert!(!h.is_closed());
    }

    #[test]
    fn a_tampering_network_loses_packets_but_never_corrupts_data() {
        let mut net = Net::new(0.0, 0.0, 20, 5);
        net.tamper = true;
        let (mut c, mut h) = pair(net.now());
        let blob: Vec<u8> = (0..50_000u32).map(|i| (i * 7) as u8).collect();
        c.send_reliable(&blob);
        let mut got = None;
        for _ in 0..8000 {
            net.step(&mut c, &mut h);
            for e in drain(&mut h) {
                if let Event::Message(m) = e {
                    got = Some(m);
                }
            }
            if got.is_some() {
                break;
            }
        }
        assert_eq!(got.as_deref(), Some(&blob[..]));
        assert!(h.stats.rejected > 0);
    }

    #[test]
    fn a_silent_peer_times_out_and_an_idle_one_stays_alive() {
        let mut net = Net::new(0.0, 0.0, 20, 0);
        let (mut c, mut h) = pair(net.now());
        for _ in 0..(60_000 / 5) {
            net.step(&mut c, &mut h); // a minute of silence from the application
        }
        assert!(!c.is_closed() && !h.is_closed(), "keepalives keep it open");
        assert!(c.stats.packets_sent < 200, "idle chatter is small: {}", c.stats.packets_sent);
        net.cut = true;
        for _ in 0..(12_000 / 5) {
            net.step(&mut c, &mut h);
        }
        assert!(c.is_closed() && h.is_closed());
        assert!(drain(&mut c).contains(&Event::Closed(Close::Timeout)));
    }

    #[test]
    fn goodbye_reaches_the_peer() {
        let mut net = Net::new(0.2, 0.0, 20, 0);
        let (mut c, mut h) = pair(net.now());
        c.send_reliable(b"bye soon");
        c.close(7);
        for _ in 0..100 {
            net.step(&mut c, &mut h);
        }
        let ev = drain(&mut h);
        assert!(ev.contains(&Event::Closed(Close::Remote(7))), "{ev:?}");
        assert!(!c.send_reliable(b"late"));
    }

    #[test]
    fn oversized_and_malformed_streams_are_refused() {
        let now = Instant::now();
        let (mut c, mut h) = pair(now);
        let mut hdr = Vec::new();
        hdr.extend_from_slice(&(MAX_MESSAGE as u32 + 1).to_le_bytes());
        // forge a stream that announces a huge message, using a session with the right keys
        c.out_queue.extend(hdr);
        for d in c.poll(now) {
            h.handle(&d, now);
        }
        assert!(h.is_closed());
        assert!(drain(&mut h).contains(&Event::Closed(Close::Protocol)));
        assert!(!c.send_unreliable(&vec![0u8; MAX_DATAGRAM + 1]));
    }

    #[test]
    fn rtt_is_measured() {
        let mut net = Net::new(0.0, 0.0, 50, 0);
        let (mut c, mut h) = pair(net.now());
        for i in 0..50 {
            c.send_reliable(&[i; 10]);
            for _ in 0..30 {
                net.step(&mut c, &mut h);
            }
        }
        let r = c.rtt().unwrap();
        assert!(r >= Duration::from_millis(100) && r < Duration::from_millis(125), "{r:?}");
    }
}
