//! End-to-end tests against a throw-away server on 127.0.0.1 (plain HTTP).

use orbz_net::client::{fetch, spawn_request, ClientConfig, DefaultConnector, NetEvent};
use orbz_net::{Method, RequestSpec, TlsPolicy};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

fn cfg() -> Arc<ClientConfig> {
    let mut c = ClientConfig::new(Arc::new(DefaultConnector::new(None)));
    c.request_timeout = Duration::from_secs(5);
    Arc::new(c)
}

/// Accepts one connection, returns the raw request bytes it received through `join`.
fn serve(response: Vec<u8>) -> (String, std::thread::JoinHandle<Vec<u8>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = format!("127.0.0.1:{}", l.local_addr().unwrap().port());
    let h = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = s.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
            if let Some(p) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&got[..p]).to_lowercase();
                let want = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                    .unwrap_or(0);
                if got.len() >= p + 4 + want {
                    break;
                }
            }
        }
        s.write_all(&response).unwrap();
        got
    });
    (addr, h)
}

#[test]
fn post_roundtrip_delivers_body_lines() {
    let (addr, srv) = serve(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nnoise\r\nResponse: OZ2.abc\r\n".to_vec());
    let req = RequestSpec { method: Method::Post, path: "/rs/orbz/pdata_2_1.asp".into(), query: None, body: b"d=OZ2.xyz".to_vec(), headers: vec![] };
    let r = fetch(cfg(), &addr, req).unwrap();
    assert_eq!(r.status, 200);
    assert_eq!(r.lines, vec!["noise", "Response: OZ2.abc"]);
    let got = String::from_utf8(srv.join().unwrap()).unwrap();
    assert!(got.starts_with("POST /rs/orbz/pdata_2_1.asp HTTP/1.1\r\n"));
    assert!(got.contains(&format!("Host: {}\r\n", addr)));
    assert!(got.contains("Content-Length: 9\r\n"));
    assert!(got.ends_with("\r\n\r\nd=OZ2.xyz"));
}

#[test]
fn chunked_get_with_query() {
    let (addr, srv) = serve(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nab\n\r\n2\r\ncd\r\n0\r\n\r\n".to_vec());
    let req = RequestSpec { method: Method::Get, path: "/x".into(), query: Some("a=1".into()), body: vec![], headers: vec![] };
    let r = fetch(cfg(), &addr, req).unwrap();
    assert_eq!(r.lines, vec!["ab", "cd"]);
    assert!(String::from_utf8(srv.join().unwrap()).unwrap().starts_with("GET /x?a=1 HTTP/1.1\r\n"));
}

#[test]
fn event_order_matches_torque_callbacks() {
    let (addr, _srv) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi".to_vec());
    let (tx, rx) = std::sync::mpsc::channel();
    let req = RequestSpec { method: Method::Get, path: "/".into(), query: None, body: vec![], headers: vec![] };
    let _c = spawn_request(7, cfg(), addr, req, tx);
    let evs: Vec<NetEvent> = rx.iter().map(|m| { assert_eq!(m.id, 7); m.ev }).collect();
    assert_eq!(
        evs,
        vec![NetEvent::DnsResolved, NetEvent::Connected, NetEvent::Status(200), NetEvent::Line("hi".into()), NetEvent::Disconnected(None)]
    );
}

#[test]
fn truncated_response_is_an_error_not_success() {
    let (addr, _srv) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\nshort".to_vec());
    let req = RequestSpec { method: Method::Get, path: "/".into(), query: None, body: vec![], headers: vec![] };
    assert!(fetch(cfg(), &addr, req).is_err());
}

#[test]
fn connection_refused_reports_connect_failure() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    drop(l);
    let req = RequestSpec { method: Method::Get, path: "/".into(), query: None, body: vec![], headers: vec![] };
    let e = fetch(cfg(), &format!("127.0.0.1:{}", port), req).unwrap_err();
    assert!(e.starts_with("connect:"), "{}", e);
}

#[test]
fn bad_address_reports_dns_failure() {
    let req = RequestSpec { method: Method::Get, path: "/".into(), query: None, body: vec![], headers: vec![] };
    let e = fetch(cfg(), "bad host:80", req).unwrap_err();
    assert!(e.starts_with("dns:"), "{}", e);
}

#[test]
fn mandatory_tls_refuses_plain_addresses() {
    let mut c = ClientConfig::new(Arc::new(DefaultConnector::new(None)));
    c.tls_policy = TlsPolicy::Always;
    let req = RequestSpec { method: Method::Get, path: "/".into(), query: None, body: vec![], headers: vec![] };
    let e = fetch(Arc::new(c), "http://127.0.0.1:9", req).unwrap_err();
    assert!(e.starts_with("dns:") && e.contains("TLS is mandatory"), "{}", e);
}

#[test]
fn cancelled_request_stays_silent() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = format!("127.0.0.1:{}", l.local_addr().unwrap().port());
    let (tx, rx) = std::sync::mpsc::channel();
    let req = RequestSpec { method: Method::Get, path: "/".into(), query: None, body: vec![], headers: vec![] };
    let cancel = spawn_request(1, cfg(), addr, req, tx);
    // server accepts but never answers
    let _conn = l.accept().unwrap();
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap().ev, NetEvent::DnsResolved);
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap().ev, NetEvent::Connected);
    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    // worker exits without a Disconnected event; channel closes
    assert!(rx.recv_timeout(Duration::from_secs(3)).is_err());
}
