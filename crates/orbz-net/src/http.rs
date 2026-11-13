//! HTTP/1.1 request builder and an incremental response parser.
//!
//! The parser mirrors what Torque's `HTTPObject` does (see `HTTPObject::processLine`
//! at 0x4a5490 in orbz.exe): it consumes the status line and headers itself,
//! understands `Transfer-Encoding: chunked`, and hands the *body* to the script one
//! line at a time. Unlike the original it is strict about framing and enforces size
//! limits, because the other end is now an untrusted network peer.

use crate::target::Target;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

#[derive(Debug, Clone)]
pub struct RequestSpec {
    pub method: Method,
    /// Request URI path, e.g. `/rs/orbz/pdata_2_1.asp`.
    pub path: String,
    /// Optional query string (without the `?`).
    pub query: Option<String>,
    /// Body for POST (sent as `application/x-www-form-urlencoded`).
    pub body: Vec<u8>,
    /// Extra request headers (e.g. `Authorization`). Framing headers cannot be overridden.
    pub headers: Vec<(String, String)>,
}

fn clean(field: &str, what: &str) -> Result<(), String> {
    // anything that could terminate the request line or smuggle a second request
    if field.bytes().any(|c| c <= b' ' || c == 0x7f) {
        return Err(format!("{} contains whitespace or control characters", what));
    }
    Ok(())
}

pub fn build_request(t: &Target, r: &RequestSpec, user_agent: &str) -> Result<Vec<u8>, String> {
    clean(&r.path, "request path")?;
    if let Some(q) = &r.query {
        clean(q, "query")?;
    }
    if user_agent.bytes().any(|c| c < b' ' || c == 0x7f) {
        return Err("user agent contains control characters".into());
    }
    let mut uri = if r.path.starts_with('/') { r.path.clone() } else { format!("/{}", r.path) };
    if let Some(q) = r.query.as_deref().filter(|q| !q.is_empty()) {
        uri.push('?');
        uri.push_str(q);
    }
    let mut extra = String::new();
    for (n, v) in &r.headers {
        let ok_name = !n.is_empty() && n.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-');
        let reserved = ["host", "content-length", "content-type", "connection", "transfer-encoding", "user-agent"]
            .iter()
            .any(|h| n.eq_ignore_ascii_case(h));
        if !ok_name || reserved {
            return Err(format!("header name '{}' not allowed", n));
        }
        if v.bytes().any(|c| (c < b' ' && c != b'\t') || c == 0x7f) {
            return Err(format!("header '{}' contains control characters", n));
        }
        extra.push_str(&format!("{}: {}\r\n", n, v));
    }
    let verb = match r.method {
        Method::Get => "GET",
        Method::Post => "POST",
    };
    let mut head = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: {}\r\nAccept: */*\r\nConnection: close\r\n",
        verb,
        uri,
        t.host_header(),
        user_agent
    );
    head.push_str(&extra);
    if r.method == Method::Post {
        head.push_str(&format!(
            "Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n",
            r.body.len()
        ));
    }
    head.push_str("\r\n");
    let mut out = head.into_bytes();
    if r.method == Method::Post {
        out.extend_from_slice(&r.body);
    }
    Ok(out)
}

// ------------------------------------------------------------------ response

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpEvent {
    Status { code: u16, reason: String },
    Header { name: String, value: String },
    /// One line of the (de-chunked) body, without its line terminator.
    Line(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    Malformed(&'static str),
    TooLarge(&'static str),
    /// The connection ended before the message was complete.
    Truncated,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseError::Malformed(m) => write!(f, "malformed HTTP response: {}", m),
            ParseError::TooLarge(m) => write!(f, "HTTP response too large: {}", m),
            ParseError::Truncated => write!(f, "connection closed before the response was complete"),
        }
    }
}
impl std::error::Error for ParseError {}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_header_line: usize,
    pub max_headers: usize,
    pub max_body: usize,
    /// Longest body line delivered to the script; longer ones are split.
    pub max_line: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_header_line: 16 * 1024, max_headers: 100, max_body: 4 * 1024 * 1024, max_line: 64 * 1024 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Body {
    Length(u64),
    Chunked(Chunk),
    UntilEof,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Chunk {
    Size,
    Data(u64),
    DataEnd,
    Trailers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Status,
    Headers,
    Body(Body),
    Done,
}

pub struct ResponseParser {
    lim: Limits,
    state: State,
    partial: Vec<u8>,
    n_headers: usize,
    content_length: Option<u64>,
    chunked: bool,
    body_bytes: usize,
    line: Vec<u8>,
    /// the previous body line was cut at `max_line`; a directly following `\n` ends it
    just_split: bool,
    pub status: u16,
}

impl ResponseParser {
    pub fn new(lim: Limits) -> ResponseParser {
        ResponseParser {
            lim,
            state: State::Status,
            partial: Vec::new(),
            n_headers: 0,
            content_length: None,
            chunked: false,
            body_bytes: 0,
            line: Vec::new(),
            just_split: false,
            status: 0,
        }
    }

    pub fn is_done(&self) -> bool {
        self.state == State::Done
    }

    /// Pull one `\n`-terminated line (terminator and optional `\r` removed) out of `data`.
    fn take_line(&mut self, data: &mut &[u8]) -> Result<Option<Vec<u8>>, ParseError> {
        match data.iter().position(|&b| b == b'\n') {
            Some(p) => {
                self.partial.extend_from_slice(&data[..p]);
                *data = &data[p + 1..];
                let mut l = std::mem::take(&mut self.partial);
                if l.last() == Some(&b'\r') {
                    l.pop();
                }
                if l.len() > self.lim.max_header_line {
                    return Err(ParseError::TooLarge("header line"));
                }
                Ok(Some(l))
            }
            None => {
                self.partial.extend_from_slice(data);
                *data = &[];
                if self.partial.len() > self.lim.max_header_line {
                    return Err(ParseError::TooLarge("header line"));
                }
                Ok(None)
            }
        }
    }

    /// Feed bytes read from the socket. Returns `Ok(true)` once the message is complete.
    pub fn feed(&mut self, mut data: &[u8], out: &mut Vec<HttpEvent>) -> Result<bool, ParseError> {
        while !data.is_empty() && self.state != State::Done {
            match self.state {
                State::Status => {
                    let Some(l) = self.take_line(&mut data)? else { break };
                    if l.is_empty() {
                        continue; // tolerate stray CRLF before the status line
                    }
                    let s = String::from_utf8_lossy(&l).into_owned();
                    let mut it = s.splitn(3, ' ');
                    let ver = it.next().unwrap_or("");
                    if !ver.starts_with("HTTP/1.") {
                        return Err(ParseError::Malformed("status line"));
                    }
                    let code: u16 = it
                        .next()
                        .and_then(|c| if c.len() == 3 { c.parse().ok() } else { None })
                        .ok_or(ParseError::Malformed("status code"))?;
                    self.status = code;
                    self.n_headers = 0;
                    self.content_length = None;
                    self.chunked = false;
                    out.push(HttpEvent::Status { code, reason: it.next().unwrap_or("").to_string() });
                    self.state = State::Headers;
                }
                State::Headers => {
                    let Some(l) = self.take_line(&mut data)? else { break };
                    if l.is_empty() {
                        self.end_of_headers();
                        continue;
                    }
                    self.n_headers += 1;
                    if self.n_headers > self.lim.max_headers {
                        return Err(ParseError::TooLarge("header count"));
                    }
                    let s = String::from_utf8_lossy(&l).into_owned();
                    let (name, value) = s.split_once(':').ok_or(ParseError::Malformed("header"))?;
                    let (name, value) = (name.trim(), value.trim());
                    if name.is_empty() || name.contains(' ') {
                        return Err(ParseError::Malformed("header name"));
                    }
                    if name.eq_ignore_ascii_case("content-length") {
                        let v: u64 = value.parse().map_err(|_| ParseError::Malformed("content-length"))?;
                        if self.content_length.map_or(false, |old| old != v) {
                            return Err(ParseError::Malformed("conflicting content-length"));
                        }
                        self.content_length = Some(v);
                    } else if name.eq_ignore_ascii_case("transfer-encoding") {
                        let v = value.to_ascii_lowercase();
                        if v.split(',').next_back().map(str::trim) == Some("chunked") {
                            self.chunked = true;
                        } else if v != "identity" {
                            return Err(ParseError::Malformed("unsupported transfer-encoding"));
                        }
                    }
                    out.push(HttpEvent::Header { name: name.to_string(), value: value.to_string() });
                }
                State::Body(Body::Length(rem)) => {
                    let n = (rem as usize).min(data.len());
                    self.body(&data[..n], out)?;
                    data = &data[n..];
                    let rem = rem - n as u64;
                    if rem == 0 {
                        self.finish_body(out);
                    } else {
                        self.state = State::Body(Body::Length(rem));
                    }
                }
                State::Body(Body::UntilEof) => {
                    self.body(data, out)?;
                    data = &[];
                }
                State::Body(Body::Chunked(c)) => match c {
                    Chunk::Size => {
                        let Some(l) = self.take_line(&mut data)? else { break };
                        let s = String::from_utf8_lossy(&l).into_owned();
                        let hex = s.split(';').next().unwrap_or("").trim();
                        if hex.is_empty() || hex.len() > 12 {
                            return Err(ParseError::Malformed("chunk size"));
                        }
                        let n = u64::from_str_radix(hex, 16).map_err(|_| ParseError::Malformed("chunk size"))?;
                        self.state = State::Body(Body::Chunked(if n == 0 { Chunk::Trailers } else { Chunk::Data(n) }));
                    }
                    Chunk::Data(rem) => {
                        let n = (rem as usize).min(data.len());
                        self.body(&data[..n], out)?;
                        data = &data[n..];
                        let rem = rem - n as u64;
                        self.state = State::Body(Body::Chunked(if rem == 0 { Chunk::DataEnd } else { Chunk::Data(rem) }));
                    }
                    Chunk::DataEnd => {
                        let Some(l) = self.take_line(&mut data)? else { break };
                        if !l.is_empty() {
                            return Err(ParseError::Malformed("missing CRLF after chunk"));
                        }
                        self.state = State::Body(Body::Chunked(Chunk::Size));
                    }
                    Chunk::Trailers => {
                        let Some(l) = self.take_line(&mut data)? else { break };
                        if l.is_empty() {
                            self.finish_body(out);
                        }
                    }
                },
                State::Done => {}
            }
        }
        // a zero-length body completes without further input
        if let State::Body(Body::Length(0)) = self.state {
            self.finish_body(out);
        }
        Ok(self.state == State::Done)
    }

    fn end_of_headers(&mut self) {
        let code = self.status;
        if (100..200).contains(&code) && code != 101 {
            // interim response: the real one follows
            self.state = State::Status;
            return;
        }
        self.state = if code == 204 || code == 304 || code == 101 {
            State::Body(Body::Length(0))
        } else if self.chunked {
            State::Body(Body::Chunked(Chunk::Size))
        } else if let Some(n) = self.content_length {
            State::Body(Body::Length(n))
        } else {
            State::Body(Body::UntilEof)
        };
    }

    fn body(&mut self, bytes: &[u8], out: &mut Vec<HttpEvent>) -> Result<(), ParseError> {
        self.body_bytes += bytes.len();
        if self.body_bytes > self.lim.max_body {
            return Err(ParseError::TooLarge("body"));
        }
        for &b in bytes {
            if b == b'\n' {
                if self.line.last() == Some(&b'\r') {
                    self.line.pop();
                }
                if !(self.just_split && self.line.is_empty()) {
                    out.push(HttpEvent::Line(String::from_utf8_lossy(&self.line).into_owned()));
                }
                self.line.clear();
                self.just_split = false;
            } else {
                self.just_split = false;
                self.line.push(b);
                if self.line.len() >= self.lim.max_line {
                    out.push(HttpEvent::Line(String::from_utf8_lossy(&self.line).into_owned()));
                    self.line.clear();
                    self.just_split = true;
                }
            }
        }
        Ok(())
    }

    fn flush_line(&mut self, out: &mut Vec<HttpEvent>) {
        if !self.line.is_empty() {
            if self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            out.push(HttpEvent::Line(String::from_utf8_lossy(&self.line).into_owned()));
            self.line.clear();
        }
    }

    fn finish_body(&mut self, out: &mut Vec<HttpEvent>) {
        self.flush_line(out);
        self.state = State::Done;
    }

    /// Signal end-of-stream. `Ok` if the message was complete (or delimited by EOF).
    pub fn finish(&mut self, out: &mut Vec<HttpEvent>) -> Result<(), ParseError> {
        match self.state {
            State::Done => Ok(()),
            State::Body(Body::UntilEof) => {
                self.finish_body(out);
                Ok(())
            }
            _ => {
                self.flush_line(out);
                Err(ParseError::Truncated)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::{Target, TlsPolicy};

    fn lines(ev: &[HttpEvent]) -> Vec<String> {
        ev.iter()
            .filter_map(|e| if let HttpEvent::Line(l) = e { Some(l.clone()) } else { None })
            .collect()
    }

    fn run(chunks: &[&[u8]]) -> (Vec<HttpEvent>, Result<(), ParseError>) {
        let mut p = ResponseParser::new(Limits::default());
        let mut out = Vec::new();
        for c in chunks {
            if let Err(e) = p.feed(c, &mut out) {
                return (out, Err(e));
            }
        }
        let r = p.finish(&mut out);
        (out, r)
    }

    #[test]
    fn request_get_and_post() {
        let t = Target::parse("example.org:8080", TlsPolicy::Auto).unwrap();
        let g = RequestSpec { method: Method::Get, path: "/a".into(), query: Some("x=1".into()), body: vec![], headers: vec![] };
        let s = String::from_utf8(build_request(&t, &g, "Torque/1.0").unwrap()).unwrap();
        assert!(s.starts_with("GET /a?x=1 HTTP/1.1\r\nHost: example.org:8080\r\n"));
        assert!(s.ends_with("\r\n\r\n"));
        let p = RequestSpec { method: Method::Post, path: "rs".into(), query: None, body: b"d=abc".to_vec(), headers: vec![] };
        let s = String::from_utf8(build_request(&t, &p, "Torque/1.0").unwrap()).unwrap();
        assert!(s.starts_with("POST /rs HTTP/1.1\r\n"));
        assert!(s.contains("Content-Length: 5\r\n"));
        assert!(s.ends_with("\r\n\r\nd=abc"));
    }

    #[test]
    fn extra_headers() {
        let t = Target::parse("example.org", TlsPolicy::Auto).unwrap();
        let mk = |h: Vec<(&str, &str)>| RequestSpec {
            method: Method::Get,
            path: "/".into(),
            query: None,
            body: vec![],
            headers: h.into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
        };
        let s = String::from_utf8(build_request(&t, &mk(vec![("Authorization", "Bearer abc")]), "ua").unwrap()).unwrap();
        assert!(s.contains("\r\nAuthorization: Bearer abc\r\n"));
        for bad in [("Host", "evil"), ("content-length", "5"), ("Transfer-Encoding", "chunked"), ("X Y", "z"), ("X", "a\r\nB: c"), ("", "v")] {
            assert!(build_request(&t, &mk(vec![bad]), "ua").is_err(), "{:?}", bad);
        }
    }

    #[test]
    fn request_injection_is_refused() {
        let t = Target::parse("example.org", TlsPolicy::Auto).unwrap();
        for path in ["/a\r\nX: y", "/a b", "/a\0"] {
            let r = RequestSpec { method: Method::Get, path: path.into(), query: None, body: vec![], headers: vec![] };
            assert!(build_request(&t, &r, "ua").is_err(), "{:?}", path);
        }
        let r = RequestSpec { method: Method::Get, path: "/".into(), query: Some("a\nb".into()), body: vec![], headers: vec![] };
        assert!(build_request(&t, &r, "ua").is_err());
    }

    #[test]
    fn content_length_body_lines() {
        let msg = b"HTTP/1.1 200 OK\r\nContent-Length: 18\r\nX: y\r\n\r\nline1\r\nResponse: z";
        let (ev, r) = run(&[msg]);
        assert!(r.is_ok());
        assert_eq!(lines(&ev), vec!["line1", "Response: z"]);
        assert!(matches!(&ev[0], HttpEvent::Status { code: 200, .. }));
        assert!(ev.contains(&HttpEvent::Header { name: "X".into(), value: "y".into() }));
    }

    #[test]
    fn chunked_any_split_equals_whole() {
        let msg: &[u8] = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n6\r\nab\ncd\n\r\n5;ext=1\r\nef\r\ng\r\n0\r\nTrailer: t\r\n\r\n";
        let (whole, r) = run(&[msg]);
        assert!(r.is_ok());
        assert_eq!(lines(&whole), vec!["ab", "cd", "ef", "g"]);
        let bytes: Vec<&[u8]> = msg.chunks(1).collect();
        let (split, r) = run(&bytes);
        assert!(r.is_ok());
        assert_eq!(whole, split);
    }

    #[test]
    fn until_eof_and_204() {
        let (ev, r) = run(&[b"HTTP/1.0 200 OK\r\n\r\nhello\nworld"]);
        assert!(r.is_ok());
        assert_eq!(lines(&ev), vec!["hello", "world"]);
        let mut p = ResponseParser::new(Limits::default());
        let mut out = Vec::new();
        assert!(p.feed(b"HTTP/1.1 204 No Content\r\n\r\n", &mut out).unwrap());
        assert!(lines(&out).is_empty());
    }

    #[test]
    fn interim_100_is_skipped() {
        let (ev, r) = run(&[b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"]);
        assert!(r.is_ok());
        assert_eq!(lines(&ev), vec!["ok"]);
    }

    #[test]
    fn truncation_is_reported() {
        let (_, r) = run(&[b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc"]);
        assert_eq!(r, Err(ParseError::Truncated));
        let (_, r) = run(&[b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nab"]);
        assert_eq!(r, Err(ParseError::Truncated));
        let (_, r) = run(&[b"HTTP/1.1 200 O"]);
        assert_eq!(r, Err(ParseError::Truncated));
    }

    #[test]
    fn framing_attacks_are_rejected() {
        let (_, r) = run(&[b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nx"]);
        assert!(matches!(r, Err(ParseError::Malformed(_))));
        let (_, r) = run(&[b"HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\n"]);
        assert!(matches!(r, Err(ParseError::Malformed(_))));
        let (_, r) = run(&[b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\n"]);
        assert!(matches!(r, Err(ParseError::Malformed(_))));
        let (_, r) = run(&[b"SMTP/1.1 200 OK\r\n"]);
        assert!(matches!(r, Err(ParseError::Malformed(_))));
        let (_, r) = run(&[b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n"]);
        assert!(matches!(r, Err(ParseError::Malformed(_))));
    }

    #[test]
    fn limits_hold() {
        let lim = Limits { max_body: 8, ..Limits::default() };
        let mut p = ResponseParser::new(lim);
        let mut out = Vec::new();
        let r = p.feed(b"HTTP/1.1 200 OK\r\n\r\n0123456789", &mut out);
        assert_eq!(r, Err(ParseError::TooLarge("body")));
        let mut big = b"HTTP/1.1 200 OK\r\nX: ".to_vec();
        big.extend(std::iter::repeat(b'a').take(20_000));
        let mut p = ResponseParser::new(Limits::default());
        assert!(matches!(p.feed(&big, &mut out), Err(ParseError::TooLarge(_))));
        // long body lines are split rather than buffered without bound
        let lim = Limits { max_line: 4, ..Limits::default() };
        let mut p = ResponseParser::new(lim);
        let mut out = Vec::new();
        p.feed(b"HTTP/1.1 200 OK\r\n\r\nabcdefghij\n", &mut out).unwrap();
        assert_eq!(lines(&out), vec!["abcd", "efgh", "ij"]);
    }
}
