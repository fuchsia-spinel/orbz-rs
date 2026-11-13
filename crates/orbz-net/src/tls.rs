//! TLS client support: rustls 0.23 with the `ring` provider.
//!
//! * trust anchors: the Mozilla root set from `webpki-roots`, plus any certificates
//!   from an optional PEM bundle (for a private rank server / self-signed lab CA);
//! * protocol versions: rustls' safe defaults (TLS 1.3 and 1.2);
//! * the certificate chain AND the host name are always verified; there is no
//!   "insecure" switch.
//!
//! Written against rustls 0.23 / webpki-roots 0.26 / rustls-pemfile 2.

use std::io;
use std::net::TcpStream;
use std::sync::Arc;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

pub fn client_config(extra_ca_pem: Option<&[u8]>) -> Result<Arc<ClientConfig>, String> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(pem) = extra_ca_pem {
        let mut rd = pem;
        let mut added = 0usize;
        for cert in rustls_pemfile::certs(&mut rd) {
            let cert = cert.map_err(|e| format!("bad CA PEM: {}", e))?;
            roots.add(cert).map_err(|e| format!("bad CA certificate: {}", e))?;
            added += 1;
        }
        if added == 0 {
            return Err("CA file contained no certificates".into());
        }
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("TLS versions: {}", e))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(cfg))
}

pub type TlsStream = StreamOwned<ClientConnection, TcpStream>;

/// Perform the handshake eagerly so failures are reported as connect failures.
pub fn handshake(cfg: &Arc<ClientConfig>, host: &str, mut tcp: TcpStream) -> Result<TlsStream, String> {
    let name = ServerName::try_from(host.to_string()).map_err(|e| format!("bad server name: {}", e))?;
    let mut conn = ClientConnection::new(cfg.clone(), name).map_err(|e| format!("TLS setup: {}", e))?;
    while conn.is_handshaking() {
        conn.complete_io(&mut tcp).map_err(|e| format!("TLS handshake: {}", describe(&e)))?;
    }
    Ok(StreamOwned::new(conn, tcp))
}

fn describe(e: &io::Error) -> String {
    // rustls wraps its errors in io::Error; the inner message is the useful one
    match e.get_ref() {
        Some(inner) => inner.to_string(),
        None => e.to_string(),
    }
}
