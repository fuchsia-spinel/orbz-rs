//! `HTTPObject` / `TCPObject` console methods on top of `orbz-net`, and the login token.
//!
//! * The engine is **TLS-only**: [`NetState::new`] fixes `TlsPolicy::Always`, so `http://` addresses (and any
//!   plaintext fallback) are refused before a socket is opened. The `tls` feature must be compiled in for
//!   connections to succeed; without it every request fails closed.
//! * The server hands out a session token at login. Scripts give it to the engine with
//!   `setAuthToken(token, serverAddress)`; from then on the engine adds `Authorization: Bearer <token>` to
//!   HTTPObject requests **to that host and port only**, and scripts cannot read the token back. A malicious or
//!   buggy script that points an HTTPObject at another host does not leak it.
//! * Script callbacks match Torque's TCPObject: `onDNSResolved`, `onDNSFailed`, `onConnected`,
//!   `onConnectFailed`, `onLine(line)` (one per body line) and `onDisconnect`. `%obj.httpStatus` holds the
//!   status code, `%obj.netError` the reason for an unclean end.

use crate::state::state;
use orbz_net::client::{spawn_request, ClientConfig, DefaultConnector, NetEvent, NetMsg};
use orbz_net::{Method, RequestSpec, Target, TlsPolicy};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;
use torquescript::{Interp, ObjId, Value};

#[derive(Default, Clone)]
pub struct NetOptions {
    /// Extra trust anchors (PEM bundle) for a private / self-signed server certificate.
    pub ca_pem: Option<Vec<u8>>,
    pub request_timeout: Option<Duration>,
}

struct Inflight {
    obj: ObjId,
    cancel: Arc<AtomicBool>,
}

struct AuthBinding {
    host: String,
    port: u16,
    token: String,
}

/// A plain TCP connector for end-to-end tests against `server/tests/plain_http_master.py`. Only compiled with the
/// `insecure-test-transport` feature, which no build of the game enables, and only used when the environment asks for it.
#[cfg(feature = "insecure-test-transport")]
mod plain {
    use orbz_net::client::{Connector, Stream};
    use orbz_net::Target;
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;

    pub struct PlainConnector;
    impl Connector for PlainConnector {
        fn connect(&self, addrs: &[SocketAddr], _t: &Target, timeout: Duration, poll: Duration) -> Result<Box<dyn Stream>, String> {
            let s = TcpStream::connect_timeout(addrs.first().ok_or("no address")?, timeout).map_err(|e| e.to_string())?;
            s.set_read_timeout(Some(poll)).ok();
            Ok(Box::new(s))
        }
    }
}

pub struct NetState {
    cfg: Arc<ClientConfig>,
    tx: Sender<NetMsg>,
    rx: Receiver<NetMsg>,
    next_id: u64,
    inflight: HashMap<u64, Inflight>,
    by_obj: HashMap<ObjId, u64>,
    auth: Option<AuthBinding>,
}

impl NetState {
    pub fn new(opts: NetOptions) -> NetState {
        #[cfg(feature = "insecure-test-transport")]
        let connector: Arc<dyn orbz_net::client::Connector> = if std::env::var_os("ORBZ_INSECURE_TEST_TRANSPORT").is_some() {
            eprintln!("WARNING: ORBZ_INSECURE_TEST_TRANSPORT is set: the master server is reached over PLAIN HTTP (testing only)");
            Arc::new(plain::PlainConnector)
        } else {
            Arc::new(DefaultConnector::new(opts.ca_pem))
        };
        #[cfg(not(feature = "insecure-test-transport"))]
        let connector: Arc<dyn orbz_net::client::Connector> = Arc::new(DefaultConnector::new(opts.ca_pem));
        let mut cfg = ClientConfig::new(connector);
        cfg.tls_policy = TlsPolicy::Always; // not configurable: the game never speaks plaintext
        if let Some(t) = opts.request_timeout {
            cfg.request_timeout = t;
        }
        Self::with_config(cfg)
    }

    /// For tests that talk to a local plain-HTTP server; the application always uses [`NetState::new`].
    pub fn with_config(cfg: ClientConfig) -> NetState {
        let (tx, rx) = channel();
        NetState { cfg: Arc::new(cfg), tx, rx, next_id: 1, inflight: HashMap::new(), by_obj: HashMap::new(), auth: None }
    }

    pub fn policy(&self) -> TlsPolicy {
        self.cfg.tls_policy
    }

    pub fn has_token(&self) -> bool {
        self.auth.is_some()
    }

    pub fn set_token(&mut self, token: &str, server: &str) -> Result<(), String> {
        let t = Target::parse(server, self.cfg.tls_policy)?;
        if token.is_empty() || token.len() > 256 || !token.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') {
            return Err("malformed token".into());
        }
        self.auth = Some(AuthBinding { host: t.host.to_ascii_lowercase(), port: t.port, token: token.to_string() });
        Ok(())
    }

    pub fn clear_token(&mut self) {
        self.auth = None;
    }

    fn cancel_obj(&mut self, obj: ObjId) {
        if let Some(id) = self.by_obj.remove(&obj) {
            if let Some(f) = self.inflight.remove(&id) {
                f.cancel.store(true, Ordering::Relaxed);
            }
        }
    }

    /// A request for a background job (server browser, heartbeat) with the session token attached.
    /// Fails if there is no session for that server: the master only talks to signed-in players.
    pub fn authed_request(&self, addr: &str, mut req: RequestSpec) -> Result<(Arc<ClientConfig>, RequestSpec), String> {
        if addr.is_empty() {
            return Err("no server configured ($pref::Net::RankServer or --server)".into());
        }
        let t = Target::parse(addr, self.cfg.tls_policy)?;
        match &self.auth {
            Some(a) if t.tls && t.host.eq_ignore_ascii_case(&a.host) && t.port == a.port => {
                req.headers.push(("Authorization".into(), format!("Bearer {}", a.token)));
                Ok((self.cfg.clone(), req))
            }
            _ => Err("you are not signed in".into()),
        }
    }

    /// Start a request for `obj`, cancelling any request it still has in flight.
    fn start(&mut self, obj: ObjId, addr: &str, mut req: RequestSpec) {
        self.cancel_obj(obj);
        if let (Some(a), Ok(t)) = (&self.auth, Target::parse(addr, self.cfg.tls_policy)) {
            if t.tls && t.host.eq_ignore_ascii_case(&a.host) && t.port == a.port {
                req.headers.push(("Authorization".into(), format!("Bearer {}", a.token)));
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        let cancel = spawn_request(id, self.cfg.clone(), addr.to_string(), req, self.tx.clone());
        self.inflight.insert(id, Inflight { obj, cancel });
        self.by_obj.insert(obj, id);
    }
}

impl Drop for NetState {
    fn drop(&mut self) {
        for f in self.inflight.values() {
            f.cancel.store(true, Ordering::Relaxed);
        }
    }
}

fn arg(a: &[Value], i: usize) -> String {
    a.get(i).map(|v| v.as_string()).unwrap_or_default()
}

fn opt(a: &[Value], i: usize) -> Option<String> {
    a.get(i).map(|v| v.as_string()).filter(|s| !s.is_empty())
}

pub fn register(it: &mut Interp) {
    it.register_method("HTTPObject", "get", |it, obj, a| {
        let req = RequestSpec { method: Method::Get, path: arg(a, 1), query: opt(a, 2), body: Vec::new(), headers: Vec::new() };
        state(it).net.start(obj, &arg(a, 0), req);
        Value::empty()
    });
    it.register_method("HTTPObject", "post", |it, obj, a| {
        let req = RequestSpec {
            method: Method::Post,
            path: arg(a, 1),
            query: opt(a, 3),
            body: arg(a, 2).into_bytes(),
            headers: Vec::new(),
        };
        state(it).net.start(obj, &arg(a, 0), req);
        Value::empty()
    });
    it.register_method("TCPObject", "disconnect", |it, obj, _| {
        state(it).net.cancel_obj(obj);
        Value::empty()
    });
    for m in ["connect", "send", "listen"] {
        it.register_method("TCPObject", m, move |it, _, _| {
            it.error(&format!("TCPObject.{}(): raw sockets are not available in this build (only HTTPObject, over TLS)", m));
            Value::empty()
        });
    }
    it.register_fn("setauthtoken", |it, a| {
        let r = state(it).net.set_token(&arg(a, 0), &arg(a, 1));
        match r {
            Ok(()) => Value::from(true),
            Err(e) => {
                it.error(&format!("setAuthToken(): {}", e));
                Value::from(false)
            }
        }
    });
    it.register_fn("clearauthtoken", |it, _| {
        state(it).net.clear_token();
        Value::empty()
    });
    it.register_fn("hasauthtoken", |it, _| Value::from(state(it).net.has_token()));
}

/// Deliver finished network events to the script objects. Call once per main-loop iteration.
pub fn pump(it: &mut Interp) {
    crate::browse::pump(it);
    loop {
        let msg = match state(it).net.rx.try_recv() {
            Ok(m) => m,
            Err(_) => break,
        };
        let obj = match state(it).net.inflight.get(&msg.id) {
            Some(f) => f.obj,
            None => continue, // cancelled request
        };
        if !it.objects.contains_key(&obj) {
            state(it).net.cancel_obj(obj); // the script deleted the object: drop the request
            continue;
        }
        let terminal = matches!(msg.ev, NetEvent::DnsFailed(_) | NetEvent::ConnectFailed(_) | NetEvent::Disconnected(_));
        if terminal {
            let n = &mut state(it).net;
            n.inflight.remove(&msg.id);
            if n.by_obj.get(&obj) == Some(&msg.id) {
                n.by_obj.remove(&obj);
            }
        }
        let (cb, args): (&str, Vec<Value>) = match msg.ev {
            NetEvent::DnsResolved => ("ondnsresolved", vec![]),
            NetEvent::DnsFailed(e) => {
                it.set_field(obj, "netError", e);
                ("ondnsfailed", vec![])
            }
            NetEvent::Connected => ("onconnected", vec![]),
            NetEvent::ConnectFailed(e) => {
                it.set_field(obj, "netError", e);
                ("onconnectfailed", vec![])
            }
            NetEvent::Status(c) => {
                it.set_field(obj, "httpStatus", c as f64);
                continue;
            }
            NetEvent::Line(l) => ("online", vec![Value::from(l)]),
            NetEvent::Disconnected(e) => {
                if let Some(e) = e {
                    it.set_field(obj, "netError", e);
                }
                ("ondisconnect", vec![])
            }
        };
        it.call_method_opt(obj, cb, &args);
    }
}
