//! Crypto for the Orbz Rust port.
//!
//! The original `encrypt(data)` console function (reverse engineered from
//! `orbz.exe` at 0x432610) was a per-byte bitwise NOT that left `\n` bytes
//! alone: obfuscation, not encryption. It is kept as [`legacy`] so old
//! recordings/test vectors can still be produced, but the script-visible
//! `encrypt()`/`decrypt()` now use authenticated encryption: see [`seal`].
//!
//! Token format (all printable, safe inside `application/x-www-form-urlencoded`):
//!
//! ```text
//! "OZ2." + base64url_nopad( nonce[24] || ciphertext || tag[16] )
//! ```
//!
//! * cipher: XChaCha20-Poly1305 (192-bit random nonce, so no nonce bookkeeping)
//! * associated data: `"orbz-rs/v2|" + context` – the caller supplies a context
//!   such as `"rank/req"` or `"rank/resp"` so a captured request cannot be
//!   replayed back to the client as a response.

pub mod b64;
pub mod legacy;
pub mod prim;
pub mod sha256;

#[cfg(feature = "aead")]
mod seal;
#[cfg(feature = "aead")]
pub use seal::*;

/// Prefix of every v2 token.
pub const TOKEN_PREFIX: &str = "OZ2.";
/// Domain separation string mixed into the associated data.
pub const AAD_PREFIX: &str = "orbz-rs/v2|";

#[derive(Debug, PartialEq, Eq)]
pub enum CryptoError {
    /// Not an `OZ2.` token or malformed base64.
    Malformed,
    /// Authentication failed: wrong key, wrong context or tampered data.
    Auth,
    /// Key material could not be produced (bad hex, empty passphrase, KDF failure).
    Key(String),
}

impl std::fmt::Display for CryptoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CryptoError::Malformed => write!(f, "malformed token"),
            CryptoError::Auth => write!(f, "authentication failed"),
            CryptoError::Key(m) => write!(f, "key error: {}", m),
        }
    }
}
impl std::error::Error for CryptoError {}
