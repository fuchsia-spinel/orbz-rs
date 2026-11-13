//! Parsing of the `addr` argument of `HTTPObject.get/post`.
//!
//! The original engine accepted `host:port` (default port 80) and sent plain HTTP.
//! We additionally accept `http://host[:port]` and `https://host[:port]`, and in
//! [`TlsPolicy::Auto`] mode a bare `host:443` also means TLS.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsPolicy {
    /// `https://` or bare port 443 => TLS, everything else plain.
    Auto,
    /// Every connection uses TLS (an `http://` address is rejected).
    Always,
    /// Never use TLS (an `https://` address is rejected).
    Never,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: u16,
    pub tls: bool,
}

impl Target {
    pub fn parse(addr: &str, policy: TlsPolicy) -> Result<Target, String> {
        let a = addr.trim();
        let lower = a.to_ascii_lowercase();
        let (scheme, rest) = if lower.starts_with("https://") {
            (Some(true), &a[8..])
        } else if lower.starts_with("http://") {
            (Some(false), &a[7..])
        } else if lower.contains("://") {
            return Err("unsupported scheme".into());
        } else {
            (None, a)
        };
        // drop any path component: the request URI is a separate argument
        let hostport = rest.split('/').next().unwrap_or("");
        if hostport.is_empty() {
            return Err("empty host".into());
        }
        let (host, port_s): (&str, Option<&str>) = if let Some(r) = hostport.strip_prefix('[') {
            let end = r.find(']').ok_or("unterminated [ in address")?;
            let after = &r[end + 1..];
            let p = if after.is_empty() {
                None
            } else {
                Some(after.strip_prefix(':').ok_or("junk after ]")?)
            };
            (&r[..end], p)
        } else {
            match hostport.matches(':').count() {
                0 => (hostport, None),
                1 => {
                    let (h, p) = hostport.split_once(':').unwrap();
                    (h, Some(p))
                }
                _ => return Err("IPv6 literals must be written [::1]:port".into()),
            }
        };
        validate_host(host)?;
        let default_port = if scheme == Some(true) { 443 } else { 80 };
        let port = match port_s {
            None => default_port,
            Some(p) => match p.parse::<u16>() {
                Ok(n) if n != 0 => n,
                _ => return Err(format!("bad port '{}'", p)),
            },
        };
        let tls = match policy {
            TlsPolicy::Always => {
                if scheme == Some(false) {
                    return Err("http:// address while TLS is mandatory".into());
                }
                true
            }
            TlsPolicy::Never => {
                if scheme == Some(true) {
                    return Err("https:// address while TLS is disabled".into());
                }
                false
            }
            TlsPolicy::Auto => scheme == Some(true) || (scheme.is_none() && port == 443),
        };
        Ok(Target { host: host.to_string(), port, tls })
    }

    /// Value for the `Host:` header.
    pub fn host_header(&self) -> String {
        let h = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        let default = if self.tls { 443 } else { 80 };
        if self.port == default {
            h
        } else {
            format!("{}:{}", h, self.port)
        }
    }
}

fn validate_host(h: &str) -> Result<(), String> {
    if h.is_empty() || h.len() > 253 {
        return Err("bad host length".into());
    }
    // letters, digits, '-', '.', '_' and ':' (IPv6). Nothing that could end a header line.
    if !h.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_' | b':')) {
        return Err("invalid character in host".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use TlsPolicy::*;

    #[test]
    fn plain_and_default_ports() {
        let t = Target::parse("ors.21-6.com:80", Auto).unwrap();
        assert_eq!((t.host.as_str(), t.port, t.tls), ("ors.21-6.com", 80, false));
        let t = Target::parse("example.org", Auto).unwrap();
        assert_eq!((t.port, t.tls), (80, false));
        assert_eq!(t.host_header(), "example.org");
    }

    #[test]
    fn tls_detection() {
        assert!(Target::parse("https://example.org", Auto).unwrap().tls);
        assert_eq!(Target::parse("https://example.org", Auto).unwrap().port, 443);
        assert!(Target::parse("example.org:443", Auto).unwrap().tls);
        assert!(!Target::parse("http://example.org:443", Auto).unwrap().tls);
        assert!(Target::parse("example.org:8443", Always).unwrap().tls);
        assert!(Target::parse("http://example.org", Always).is_err());
        assert!(Target::parse("https://example.org", Never).is_err());
        assert!(!Target::parse("example.org:443", Never).unwrap().tls);
    }

    #[test]
    fn host_header_forms() {
        assert_eq!(Target::parse("https://a.b:8443/x", Auto).unwrap().host_header(), "a.b:8443");
        assert_eq!(Target::parse("[::1]:8080", Auto).unwrap().host_header(), "[::1]:8080");
        assert_eq!(Target::parse("https://a.b", Auto).unwrap().host_header(), "a.b");
    }

    #[test]
    fn rejects_garbage() {
        for bad in ["", "ftp://x", "a b:80", "host:0", "host:99999", "host:abc", "a\r\nX: y", "::1", "[::1", "http://"] {
            assert!(Target::parse(bad, Auto).is_err(), "{:?} should fail", bad);
        }
    }
}
