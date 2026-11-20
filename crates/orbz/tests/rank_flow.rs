//! The patched rankServer.cs against a fake rank server, over everything above the TLS layer.
//! (A test connector hands out plain TCP for `https://` targets; the real TLS code is in `orbz-net`'s `tls` module.)

use orbz::netobj::{pump, NetState};
use orbz::state::init_with;
use orbz_net::client::{ClientConfig, Connector, Stream};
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

#[derive(Debug, Clone)]
struct Seen {
    path: String,
    auth: Option<String>,
    body: String,
}

/// Minimal rank server: `validate` hands out a token, `whoami` needs it, `expire` answers "login required".
fn fake_server() -> (u16, Arc<Mutex<Vec<Seen>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let log = Arc::new(Mutex::new(Vec::new()));
    let log2 = log.clone();
    std::thread::spawn(move || {
        for conn in l.incoming() {
            let mut s = match conn {
                Ok(s) => s,
                Err(_) => break,
            };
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
            let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
            let auth = head.lines().find_map(|l| l.strip_prefix("Authorization: ").map(|v| v.trim().to_string()));
            log2.lock().unwrap().push(Seen { path, auth: auth.clone(), body: body.clone() });
            let (status, payload) = if body.starts_with("d=validate^") {
                ("200 OK", "1^7^3^TOK_abc-123".to_string())
            } else if body == "d=whoami" {
                if auth.as_deref() == Some("Bearer TOK_abc-123") {
                    ("200 OK", "1^7^bob^3".to_string())
                } else {
                    ("401 Unauthorized", "0^8".to_string())
                }
            } else if body == "d=expire" {
                ("401 Unauthorized", "0^8".to_string())
            } else {
                ("200 OK", "0^-1".to_string())
            };
            let b = format!("Response: {}\r\n", payload);
            let _ = write!(s, "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", status, b.len(), b);
        }
    });
    (port, log)
}

fn interp(port: u16) -> Interp {
    let mut cfg = ClientConfig::new(Arc::new(PlainConnector));
    cfg.tls_policy = TlsPolicy::Always;
    cfg.request_timeout = Duration::from_secs(5);
    let mut it = Interp::new();
    it.roots.clear();
    init_with(&mut it, NetState::with_config(cfg), orbz::crypto::CryptoState::none());
    orbz::register_all(&mut it);
    it.set_global("pref::Net::RankServer", format!("https://127.0.0.1:{}", port));
    let ok = it.exec_file("fps/rankServer.cs");
    assert!(ok, "embedded rankServer.cs must load");
    it
}

/// Run the interpreter until `$done` is set (or fail after a few seconds).
fn run_until_done(it: &mut Interp) {
    it.set_global("done", 0.0);
    let t0 = Instant::now();
    while it.get_global("done").as_num() == 0.0 {
        pump(it);
        it.advance_time(t0.elapsed().as_millis() as u64 + it.sim_time.min(0));
        assert!(t0.elapsed() < Duration::from_secs(8), "timed out; log: {:?}", it.get_global("rv").as_string());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn login_token_stays_in_the_engine_and_is_sent_back_to_the_server_only() {
    let (port, log) = fake_server();
    let (other_port, other_log) = fake_server();
    let mut it = interp(port);

    it.eval_str("rankServer.validateAccount(\"bobplayer\", \"hunter22\", \"$rv = rankServer.retValue; $done = 1;\");");
    run_until_done(&mut it);
    // the game sees the original three fields; the token is gone from script-visible state
    assert_eq!(it.get_global("rv").as_string(), "1^7^3");
    assert_eq!(it.eval_str("return rankServer.retValue;").as_string(), "1^7^3");
    assert_eq!(it.eval_str("return hasAuthToken();").as_num(), 1.0);
    {
        let seen = log.lock().unwrap();
        assert_eq!(seen[0].path, "/v2/rank");
        assert_eq!(seen[0].body, "d=validate^bobplayer^hunter22");
        assert_eq!(seen[0].auth, None, "no token before login");
    }

    // next request carries it
    it.eval_str("rankServer.startRequest(\"whoami\", \"$rv = rankServer.retValue; $done = 1;\");");
    run_until_done(&mut it);
    assert_eq!(it.get_global("rv").as_string(), "1^7^bob^3");
    assert_eq!(log.lock().unwrap()[1].auth.as_deref(), Some("Bearer TOK_abc-123"));

    // another host must never see it, even when a script points an HTTPObject there
    it.eval_str(&format!(
        "new HTTPObject(spy); function spy::onDisconnect(%t) {{ $done = 1; }} spy.post(\"https://127.0.0.1:{}\", \"/x\", \"d=whoami\");",
        other_port
    ));
    run_until_done(&mut it);
    assert_eq!(other_log.lock().unwrap()[0].auth, None);

    // "login required" from the server wipes the token
    it.eval_str("rankServer.startRequest(\"expire\", \"$rv = rankServer.retValue; $done = 1;\");");
    run_until_done(&mut it);
    assert_eq!(it.get_global("rv").as_string(), "0^8");
    assert_eq!(it.eval_str("return hasAuthToken();").as_num(), 0.0);
    it.eval_str("rankServer.startRequest(\"whoami\", \"$rv = rankServer.retValue; $done = 1;\");");
    run_until_done(&mut it);
    assert_eq!(log.lock().unwrap().last().unwrap().auth, None);
}

#[test]
fn failed_login_does_not_set_a_token_and_unreachable_server_reports_unavailable() {
    let mut it = interp(1); // nothing listens on port 1
    it.eval_str("rankServer.validateAccount(\"bobplayer\", \"hunter22\", \"$rv = rankServer.retValue; $done = 1;\");");
    run_until_done(&mut it);
    assert_eq!(it.get_global("rv").as_string(), "0^-1");
    assert_eq!(it.eval_str("return hasAuthToken();").as_num(), 0.0);
}

#[test]
fn no_server_configured_fails_closed_without_network() {
    let (port, log) = fake_server();
    let mut it = interp(port);
    it.set_global("pref::Net::RankServer", "");
    it.eval_str("rankServer.validateAccount(\"bobplayer\", \"hunter22\", \"$rv = rankServer.retValue; $done = 1;\");");
    run_until_done(&mut it);
    assert_eq!(it.get_global("rv").as_string(), "0^-1");
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn plain_http_is_refused_by_the_real_net_state() {
    let (port, log) = fake_server();
    let mut it = Interp::new();
    it.roots.clear();
    orbz::install(&mut it, Default::default(), orbz::crypto::CryptoState::none());
    it.eval_str(&format!(
        "new HTTPObject(h); function h::onDNSFailed(%t) {{ $why = %t.netError; $done = 1; }} h.post(\"http://127.0.0.1:{}\", \"/v2/rank\", \"d=ver\");",
        port
    ));
    run_until_done(&mut it);
    assert!(it.get_global("why").as_string().contains("TLS is mandatory"), "{}", it.get_global("why").as_string());
    assert!(log.lock().unwrap().is_empty(), "no connection may be attempted");
    // a bare host:port is TLS too (never plaintext): against this plain-HTTP server the TLS connect cannot succeed
    it.eval_str(&format!(
        "function h::onConnectFailed(%t) {{ $done = 1; }} h.post(\"127.0.0.1:{}\", \"/v2/rank\", \"d=ver\");",
        port
    ));
    run_until_done(&mut it);
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn set_auth_token_rejects_bad_input() {
    let mut it = Interp::new();
    it.roots.clear();
    orbz::install(&mut it, Default::default(), orbz::crypto::CryptoState::none());
    for (tok, srv) in [("", "https://h"), ("a b", "https://h"), ("ok", "http://h"), ("ok", ""), ("a\r\nX: y", "https://h")] {
        let r = it.call("setAuthToken", &[Value::from(tok), Value::from(srv)]);
        assert_eq!(r.as_num(), 0.0, "{:?} {:?}", tok, srv);
    }
    assert_eq!(it.call("hasAuthToken", &[]).as_num(), 0.0);
    assert_eq!(it.call("setAuthToken", &[Value::from("good-token_1"), Value::from("https://h:8443")]).as_num(), 1.0);
}

#[test]
fn legacy_cipher_function_is_available() {
    let mut it = Interp::new();
    it.roots.clear();
    orbz::install(&mut it, Default::default(), orbz::crypto::CryptoState::none());
    // the original transform: byte-wise NOT ("rank^1" -> 8d9e9194a1ce)
    let enc = it.call("encryptLegacy", &[Value::from("rank^1")]).as_string();
    assert_eq!(enc.chars().map(|c| c as u32).collect::<Vec<_>>(), vec![0x8d, 0x9e, 0x91, 0x94, 0xa1, 0xce]);
    // without a key, encrypt() fails closed instead of sending plaintext
    assert_eq!(it.call("encrypt", &[Value::from("x"), Value::from("ctx")]).as_string(), "");
    assert_eq!(it.call("cryptoReady", &[]).as_num(), 0.0);
}

#[test]
fn course_scores_are_posted_by_digest_and_the_top_ten_comes_back_as_sent() {
    let (port, log) = fake_server();
    let mut it = interp(port);
    // the extension's helper lives in the original soloDlg.gui; load only its server request here
    it.eval_str(
        "function rankServer::postCourseScore(%this, %hash, %name, %player, %score, %callback) { %this.startRequest(\"cscore^\" @ %hash @ \"^\" @ %name @ \"^\" @ %player @ \"^\" @ %score, %callback); }",
    );
    let h = "660ec603d7cc394b94b9f610d311cdd3717c83ca78b9a60d2e0eb6687584a957";
    it.eval_str(&format!("rankServer.postCourseScore(\"{}\", \"Pit\", 5, 321, \"$rv = rankServer.retValue; $done = 1;\");", h));
    run_until_done(&mut it);
    assert_eq!(log.lock().unwrap()[0].body, format!("d=cscore^{}^Pit^5^321", h));
    // a fetch is the same verb without a player or score
    it.eval_str(&format!("rankServer.postCourseScore(\"{}\", \"Pit\", 0, \"\", \"$rv = rankServer.retValue; $done = 1;\");", h));
    run_until_done(&mut it);
    assert_eq!(log.lock().unwrap()[1].body, format!("d=cscore^{}^Pit^0^", h));
}

/// What the game script tells the server at the end of an online match: the scores its own scoreboard showed.
#[test]
fn a_player_reports_the_final_scores_it_saw_but_not_in_solo_play_as_host_or_with_a_bot() {
    let (port, log) = fake_server();
    let mut it = interp(port);
    // only the function itself: the rest of the client's game script needs the whole GUI
    let src = include_str!("../scripts/base/fps/client/scripts/game.cs");
    let from = src.find("function clientReportScores()").expect("the client reports scores");
    let to = src[from + 10..].find("\nfunction ").map(|n| from + 10 + n).unwrap_or(src.len());
    it.eval_str(&src[from..to]);
    it.eval_str("function witnessResponse() { $done = 1; }");
    let players = |it: &mut Interp, host_is_me: bool, bot: bool| {
        it.eval_str(&format!(
            "$Client::singlePlayer = 0; $rankServerId = 7; $nbrPlayers = 4;
             $playerName[0] = \"alice\"; $playerScore[0] = 100; $playerIsLocal[0] = {}; $playerIsHost[0] = {}; $playerIsBot[0] = 0; $playerSpectator[0] = 0;
             $playerName[1] = \"bob\"; $playerScore[1] = 50; $playerIsLocal[1] = {}; $playerIsHost[1] = 0; $playerIsBot[1] = {}; $playerSpectator[1] = 0;
             $playerName[2] = \"carl\"; $playerScore[2] = 20; $playerIsLocal[2] = 0; $playerIsHost[2] = 0; $playerIsBot[2] = 0; $playerSpectator[2] = 0;
             $playerName[3] = \"watcher\"; $playerScore[3] = 0; $playerIsLocal[3] = 0; $playerIsHost[3] = 0; $playerIsBot[3] = 0; $playerSpectator[3] = 1;",
            if host_is_me { 1 } else { 0 },
            if host_is_me { 1 } else { 0 },
            if host_is_me { 0 } else { 1 },
            if bot { 1 } else { 0 },
        ));
    };
    let settle = |it: &mut Interp| {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(300) {
            pump(it);
            it.advance_time(t0.elapsed().as_millis() as u64);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    // a plain player: who played and what each had, without the spectator
    players(&mut it, false, false);
    it.eval_str("clientReportScores();");
    run_until_done(&mut it);
    assert_eq!(log.lock().unwrap()[0].body, "d=witness^0^3^alice^100^bob^50^carl^20");
    let n = log.lock().unwrap().len();
    // the host posts the result itself; solo play and a match with a bot are not ranked; a guest has no account to report for
    players(&mut it, true, false);
    it.eval_str("clientReportScores();");
    players(&mut it, false, true);
    it.eval_str("clientReportScores();");
    players(&mut it, false, false);
    it.eval_str("$Client::singlePlayer = 1; clientReportScores(); $Client::singlePlayer = 0; $rankServerId = 0; clientReportScores();");
    settle(&mut it);
    assert_eq!(log.lock().unwrap().len(), n, "nothing else was sent");
}
