//! Thread-per-request HTTP client producing Torque-style callback events.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::http::{build_request, HttpEvent, Limits, RequestSpec, ResponseParser};
use crate::target::{Target, TlsPolicy};

pub trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

/// Opens a connected, ready-to-use byte stream (TCP, and TLS if `target.tls`).
pub trait Connector: Send + Sync {
    fn connect(&self, addrs: &[SocketAddr], target: &Target, timeout: Duration, io_poll: Duration) -> Result<Box<dyn Stream>, String>;
}

pub struct DefaultConnector {
    #[cfg(feature = "tls")]
    tls: std::sync::Mutex<Option<Arc<rustls::ClientConfig>>>,
    #[cfg_attr(not(feature = "tls"), allow(dead_code))]
    ca_pem: Option<Vec<u8>>,
}

impl DefaultConnector {
    /// `ca_pem`: optional extra trust anchors (PEM bundle), used only with the `tls` feature.
    pub fn new(ca_pem: Option<Vec<u8>>) -> DefaultConnector {
        DefaultConnector {
            #[cfg(feature = "tls")]
            tls: std::sync::Mutex::new(None),
            ca_pem,
        }
    }

    /// Fail early (at startup) if the CA bundle is unusable.
    #[cfg(feature = "tls")]
    pub fn validate(&self) -> Result<(), String> {
        self.tls_config().map(|_| ())
    }
    #[cfg(not(feature = "tls"))]
    pub fn validate(&self) -> Result<(), String> {
        Ok(())
    }

    #[cfg(feature = "tls")]
    fn tls_config(&self) -> Result<Arc<rustls::ClientConfig>, String> {
        let mut g = self.tls.lock().map_err(|_| "TLS config lock poisoned".to_string())?;
        if let Some(c) = &*g {
            return Ok(c.clone());
        }
        let c = crate::tls::client_config(self.ca_pem.as_deref())?;
        *g = Some(c.clone());
        Ok(c)
    }
}

impl Connector for DefaultConnector {
    fn connect(&self, addrs: &[SocketAddr], target: &Target, timeout: Duration, io_poll: Duration) -> Result<Box<dyn Stream>, String> {
        let mut last = String::from("no addresses");
        for a in addrs {
            match TcpStream::connect_timeout(a, timeout) {
                Ok(tcp) => {
                    let _ = tcp.set_nodelay(true);
                    let _ = tcp.set_read_timeout(Some(io_poll));
                    let _ = tcp.set_write_timeout(Some(timeout));
                    if target.tls {
                        #[cfg(feature = "tls")]
                        {
                            let cfg = self.tls_config()?;
                            return crate::tls::handshake(&cfg, &target.host, tcp).map(|s| Box::new(s) as Box<dyn Stream>);
                        }
                        #[cfg(not(feature = "tls"))]
                        {
                            drop(tcp);
                            // never silently downgrade to plaintext
                            return Err("TLS requested but orbz-net was built without the `tls` feature".into());
                        }
                    }
                    return Ok(Box::new(tcp));
                }
                Err(e) => last = format!("{}: {}", a, e),
            }
        }
        Err(last)
    }
}

pub struct ClientConfig {
    pub tls_policy: TlsPolicy,
    pub connect_timeout: Duration,
    /// Whole-request deadline (connect + send + receive).
    pub request_timeout: Duration,
    pub user_agent: String,
    pub limits: Limits,
    pub connector: Arc<dyn Connector>,
}

impl ClientConfig {
    pub fn new(connector: Arc<dyn Connector>) -> ClientConfig {
        ClientConfig {
            tls_policy: TlsPolicy::Auto,
            connect_timeout: Duration::from_secs(8),
            request_timeout: Duration::from_secs(30),
            user_agent: "Torque/1.0 (orbz-rs)".into(),
            limits: Limits::default(),
            connector,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetEvent {
    DnsResolved,
    DnsFailed(String),
    Connected,
    ConnectFailed(String),
    Status(u16),
    Line(String),
    /// End of the exchange; `Some(reason)` if it did not finish cleanly.
    Disconnected(Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetMsg {
    pub id: u64,
    pub ev: NetEvent,
}

/// Start a request on its own thread. Events arrive on `tx` tagged with `id`.
/// Setting the returned flag abandons the request silently.
pub fn spawn_request(id: u64, cfg: Arc<ClientConfig>, addr: String, req: RequestSpec, tx: Sender<NetMsg>) -> Arc<AtomicBool> {
    let cancel = Arc::new(AtomicBool::new(false));
    let c2 = cancel.clone();
    let spawned = std::thread::Builder::new().name(format!("orbz-http-{}", id)).spawn({
        let tx = tx.clone();
        move || run(id, &cfg, &addr, &req, &tx, &c2)
    });
    if spawned.is_err() {
        let _ = tx.send(NetMsg { id, ev: NetEvent::DnsFailed("cannot start network thread".into()) });
    }
    cancel
}

const POLL: Duration = Duration::from_millis(250);

fn run(id: u64, cfg: &ClientConfig, addr: &str, req: &RequestSpec, tx: &Sender<NetMsg>, cancel: &AtomicBool) {
    let send = |ev: NetEvent| tx.send(NetMsg { id, ev }).is_ok();
    let deadline = Instant::now() + cfg.request_timeout;

    let target = match Target::parse(addr, cfg.tls_policy) {
        Ok(t) => t,
        Err(e) => {
            send(NetEvent::DnsFailed(e));
            return;
        }
    };
    let request = match build_request(&target, req, &cfg.user_agent) {
        Ok(r) => r,
        Err(e) => {
            send(NetEvent::ConnectFailed(e));
            return;
        }
    };
    let addrs: Vec<SocketAddr> = match (target.host.as_str(), target.port).to_socket_addrs() {
        Ok(a) => a.collect(),
        Err(e) => {
            send(NetEvent::DnsFailed(e.to_string()));
            return;
        }
    };
    if addrs.is_empty() {
        send(NetEvent::DnsFailed("no addresses".into()));
        return;
    }
    if cancel.load(Ordering::Relaxed) || !send(NetEvent::DnsResolved) {
        return;
    }
    let mut stream = match cfg.connector.connect(&addrs, &target, cfg.connect_timeout, POLL) {
        Ok(s) => s,
        Err(e) => {
            send(NetEvent::ConnectFailed(e));
            return;
        }
    };
    if cancel.load(Ordering::Relaxed) || !send(NetEvent::Connected) {
        return;
    }
    if let Err(e) = stream.write_all(&request).and_then(|_| stream.flush()) {
        send(NetEvent::Disconnected(Some(format!("send failed: {}", e))));
        return;
    }

    let mut parser = ResponseParser::new(cfg.limits);
    let mut events = Vec::new();
    let mut buf = [0u8; 8192];
    let mut status_sent = false; // reserved: lets callers distinguish "no response" from "empty body"
    let result: Result<(), String> = loop {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        if Instant::now() >= deadline {
            break Err("timed out".into());
        }
        match stream.read(&mut buf) {
            Ok(0) => break parser.finish(&mut events).map_err(|e| e.to_string()),
            Ok(n) => match parser.feed(&buf[..n], &mut events) {
                Ok(true) => {
                    if !flush(&mut events, &mut status_sent, &send) {
                        return;
                    }
                    break Ok(());
                }
                Ok(false) => {}
                Err(e) => {
                    let _ = flush(&mut events, &mut status_sent, &send);
                    break Err(e.to_string());
                }
            },
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => {}
            // peers that drop the TLS connection without close_notify surface as UnexpectedEof;
            // the parser decides whether the message was complete
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break parser.finish(&mut events).map_err(|e| e.to_string()),
            Err(e) => break Err(e.to_string()),
        }
        if !flush(&mut events, &mut status_sent, &send) {
            return;
        }
    };
    if !flush(&mut events, &mut status_sent, &send) {
        return;
    }
    send(NetEvent::Disconnected(result.err()));
}

fn flush(events: &mut Vec<HttpEvent>, status_sent: &mut bool, send: &dyn Fn(NetEvent) -> bool) -> bool {
    for e in events.drain(..) {
        let ok = match e {
            HttpEvent::Status { code, .. } => {
                *status_sent = true;
                send(NetEvent::Status(code))
            }
            HttpEvent::Header { .. } => true, // Torque's HTTPObject does not expose headers
            HttpEvent::Line(l) => send(NetEvent::Line(l)),
        };
        if !ok {
            return false;
        }
    }
    true
}

/// Result of [`fetch`].
#[derive(Debug, Default)]
pub struct Fetched {
    pub status: u16,
    pub lines: Vec<String>,
}

/// Blocking helper (used by tests and tools): run one request to completion.
pub fn fetch(cfg: Arc<ClientConfig>, addr: &str, req: RequestSpec) -> Result<Fetched, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let _cancel = spawn_request(0, cfg, addr.to_string(), req, tx);
    let mut out = Fetched::default();
    for m in rx {
        match m.ev {
            NetEvent::DnsResolved | NetEvent::Connected => {}
            NetEvent::DnsFailed(e) => return Err(format!("dns: {}", e)),
            NetEvent::ConnectFailed(e) => return Err(format!("connect: {}", e)),
            NetEvent::Status(c) => out.status = c,
            NetEvent::Line(l) => out.lines.push(l),
            NetEvent::Disconnected(None) => return Ok(out),
            NetEvent::Disconnected(Some(e)) => return Err(e),
        }
    }
    Err("worker vanished".into())
}
