//! XChaCha20-Poly1305 sealing, written against the RustCrypto `chacha20poly1305` 0.10 API.

use crate::{b64, CryptoError, AAD_PREFIX, TOKEN_PREFIX};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, OsRng, Payload};
use chacha20poly1305::{Key as CcKey, XChaCha20Poly1305, XNonce};
use zeroize::{Zeroize, ZeroizeOnDrop};

const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
/// Fixed, public salt: it only has to make our derived keys differ from any other
/// Argon2id use of the same passphrase. Keys from a *high-entropy* secret should be
/// supplied with [`Key::from_hex`] instead of a passphrase.
const KDF_SALT: &[u8] = b"orbz-rs/v2/encrypt-key";

/// 256-bit secret key, wiped on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Key([u8; 32]);

impl Key {
    pub fn from_bytes(b: [u8; 32]) -> Key {
        Key(b)
    }

    /// 64 hex characters (case-insensitive, surrounding whitespace ignored).
    pub fn from_hex(s: &str) -> Result<Key, CryptoError> {
        let s = s.trim();
        if s.len() != 64 || !s.is_ascii() {
            return Err(CryptoError::Key("expected 64 hex characters".into()));
        }
        let mut out = [0u8; 32];
        for (i, pair) in s.as_bytes().chunks(2).enumerate() {
            let hi = (pair[0] as char).to_digit(16);
            let lo = (pair[1] as char).to_digit(16);
            match (hi, lo) {
                (Some(h), Some(l)) => out[i] = (h * 16 + l) as u8,
                _ => return Err(CryptoError::Key("non-hex character in key".into())),
            }
        }
        Ok(Key(out))
    }

    /// Argon2id (m = 19 MiB, t = 2, p = 1: the OWASP minimum profile) over the passphrase.
    pub fn from_passphrase(pass: &str) -> Result<Key, CryptoError> {
        if pass.is_empty() {
            return Err(CryptoError::Key("empty passphrase".into()));
        }
        let params = Params::new(19 * 1024, 2, 1, Some(32)).map_err(|e| CryptoError::Key(e.to_string()))?;
        let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
        let mut out = [0u8; 32];
        argon
            .hash_password_into(pass.as_bytes(), KDF_SALT, &mut out)
            .map_err(|e| CryptoError::Key(e.to_string()))?;
        Ok(Key(out))
    }

    /// `ORBZ_KEY` (hex) wins; otherwise `ORBZ_PASSPHRASE`.
    pub fn from_env() -> Result<Key, CryptoError> {
        if let Ok(h) = std::env::var("ORBZ_KEY") {
            return Key::from_hex(&h);
        }
        if let Ok(p) = std::env::var("ORBZ_PASSPHRASE") {
            return Key::from_passphrase(&p);
        }
        Err(CryptoError::Key("set ORBZ_KEY (64 hex chars) or ORBZ_PASSPHRASE".into()))
    }
}

fn aad(context: &str) -> Vec<u8> {
    let mut v = Vec::with_capacity(AAD_PREFIX.len() + context.len());
    v.extend_from_slice(AAD_PREFIX.as_bytes());
    v.extend_from_slice(context.as_bytes());
    v
}

/// Encrypt and authenticate `plaintext`; returns `nonce || ciphertext || tag`.
pub fn seal(key: &Key, plaintext: &[u8], context: &str) -> Result<Vec<u8>, CryptoError> {
    let cipher = XChaCha20Poly1305::new(CcKey::from_slice(&key.0));
    let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
    let ct = cipher
        .encrypt(&nonce, Payload { msg: plaintext, aad: &aad(context) })
        .map_err(|_| CryptoError::Auth)?;
    let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Inverse of [`seal`].
pub fn open(key: &Key, sealed: &[u8], context: &str) -> Result<Vec<u8>, CryptoError> {
    if sealed.len() < NONCE_LEN + TAG_LEN {
        return Err(CryptoError::Malformed);
    }
    let (nonce, ct) = sealed.split_at(NONCE_LEN);
    let cipher = XChaCha20Poly1305::new(CcKey::from_slice(&key.0));
    cipher
        .decrypt(XNonce::from_slice(nonce), Payload { msg: ct, aad: &aad(context) })
        .map_err(|_| CryptoError::Auth)
}

/// Script-level helper: UTF-8 string in, `OZ2.` token out.
pub fn encrypt_string(key: &Key, plaintext: &str, context: &str) -> Result<String, CryptoError> {
    let sealed = seal(key, plaintext.as_bytes(), context)?;
    Ok(format!("{}{}", TOKEN_PREFIX, b64::encode(&sealed)))
}

/// Script-level helper: `OZ2.` token in, UTF-8 string out.
pub fn decrypt_string(key: &Key, token: &str, context: &str) -> Result<String, CryptoError> {
    let body = token.trim().strip_prefix(TOKEN_PREFIX).ok_or(CryptoError::Malformed)?;
    let sealed = b64::decode(body).ok_or(CryptoError::Malformed)?;
    let pt = open(key, &sealed, context)?;
    String::from_utf8(pt).map_err(|_| CryptoError::Malformed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> Key {
        Key::from_hex(&"00112233445566778899aabbccddeeff".repeat(2)).unwrap()
    }

    #[test]
    fn roundtrip() {
        let t = encrypt_string(&key(), "validate^bob^hunter2", "rank/req").unwrap();
        assert!(t.starts_with("OZ2."));
        assert!(t.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-' || c == b'_'));
        assert_eq!(decrypt_string(&key(), &t, "rank/req").unwrap(), "validate^bob^hunter2");
    }

    #[test]
    fn nonces_are_fresh() {
        let a = encrypt_string(&key(), "x", "c").unwrap();
        let b = encrypt_string(&key(), "x", "c").unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn context_and_key_binding() {
        let t = encrypt_string(&key(), "msg", "rank/req").unwrap();
        assert_eq!(decrypt_string(&key(), &t, "rank/resp"), Err(CryptoError::Auth));
        let other = Key::from_hex(&"ff".repeat(32)).unwrap();
        assert_eq!(decrypt_string(&other, &t, "rank/req"), Err(CryptoError::Auth));
    }

    #[test]
    fn tamper_detected() {
        let t = encrypt_string(&key(), "msg", "c").unwrap();
        let mut bytes = t.into_bytes();
        let last = bytes.len() - 2;
        bytes[last] = if bytes[last] == b'A' { b'B' } else { b'A' };
        let t2 = String::from_utf8(bytes).unwrap();
        assert!(decrypt_string(&key(), &t2, "c").is_err());
    }

    #[test]
    fn malformed() {
        assert_eq!(decrypt_string(&key(), "nope", "c"), Err(CryptoError::Malformed));
        assert_eq!(decrypt_string(&key(), "OZ2.AAAA", "c"), Err(CryptoError::Malformed));
    }

    #[test]
    fn key_parsing() {
        assert!(Key::from_hex("zz").is_err());
        assert!(Key::from_hex(&"g".repeat(64)).is_err());
        assert!(Key::from_passphrase("").is_err());
        let a = Key::from_passphrase("correct horse").unwrap();
        let b = Key::from_passphrase("correct horse").unwrap();
        assert_eq!(a.0, b.0);
    }
}
