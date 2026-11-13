//! Script-visible cryptography.
//!
//! | function | behaviour |
//! |---|---|
//! | `encrypt(data [, context])` | `OZ2.` token (XChaCha20-Poly1305); `""` if no key is configured |
//! | `decrypt(token [, context])` | plaintext, or `""` if the token is malformed / forged / for another context |
//! | `encryptLegacy(data)` / `decryptLegacy(data)` | the original bit-flip obfuscation (symmetric), for talking to old servers |
//! | `cryptoReady()` | `1` if a key is available |
//!
//! Failure is always an empty string, never plaintext: scripts must treat `""` as
//! "could not protect this".

use crate::state::state;
use std::collections::HashSet;
use torquescript::{Interp, Value};

pub trait Cipher {
    fn seal(&self, plaintext: &str, context: &str) -> Result<String, String>;
    fn open(&self, token: &str, context: &str) -> Result<String, String>;
}

#[cfg(feature = "aead")]
pub struct AeadCipher(pub orbz_crypto::Key);

#[cfg(feature = "aead")]
impl Cipher for AeadCipher {
    fn seal(&self, plaintext: &str, context: &str) -> Result<String, String> {
        orbz_crypto::encrypt_string(&self.0, plaintext, context).map_err(|e| e.to_string())
    }
    fn open(&self, token: &str, context: &str) -> Result<String, String> {
        orbz_crypto::decrypt_string(&self.0, token, context).map_err(|e| e.to_string())
    }
}

pub type CipherFactory = Box<dyn FnMut() -> Result<Box<dyn Cipher>, String>>;

pub struct CryptoState {
    cipher: Option<Box<dyn Cipher>>,
    factory: Option<CipherFactory>,
    reported: HashSet<String>,
}

impl CryptoState {
    /// Key is loaded lazily on first use by `factory`.
    pub fn lazy(factory: CipherFactory) -> CryptoState {
        CryptoState { cipher: None, factory: Some(factory), reported: HashSet::new() }
    }
    pub fn with_cipher(c: Box<dyn Cipher>) -> CryptoState {
        CryptoState { cipher: Some(c), factory: None, reported: HashSet::new() }
    }
    pub fn none() -> CryptoState {
        CryptoState { cipher: None, factory: None, reported: HashSet::new() }
    }

    fn cipher(&mut self) -> Result<&dyn Cipher, String> {
        if self.cipher.is_none() {
            let f = self.factory.as_mut().ok_or_else(|| "no encryption key configured".to_string())?;
            self.cipher = Some(f()?);
        }
        Ok(self.cipher.as_deref().unwrap())
    }

    pub fn seal(&mut self, plaintext: &str, context: &str) -> Result<String, String> {
        self.cipher()?.seal(plaintext, context)
    }
    pub fn open(&mut self, token: &str, context: &str) -> Result<String, String> {
        self.cipher()?.open(token, context)
    }
    pub fn ready(&mut self) -> bool {
        self.cipher().is_ok()
    }
    /// True the first time `msg` is seen (so repeated identical failures are logged once).
    fn first_report(&mut self, msg: &str) -> bool {
        self.reported.insert(msg.to_string())
    }
}

#[cfg(feature = "aead")]
pub mod keys {
    use super::*;
    use orbz_crypto::Key;
    use std::path::{Path, PathBuf};

    /// Where the key may come from, in priority order.
    #[derive(Default, Clone)]
    pub struct KeySource {
        /// `--key-file`
        pub file: Option<PathBuf>,
    }

    /// `--key-file`, `ORBZ_KEY` (64 hex), `ORBZ_KEY_FILE`, `ORBZ_PASSPHRASE` (Argon2id).
    pub fn load(src: &KeySource) -> Result<Key, String> {
        if let Some(f) = &src.file {
            return from_file(f);
        }
        if let Ok(h) = std::env::var("ORBZ_KEY") {
            return Key::from_hex(&h).map_err(|e| format!("ORBZ_KEY: {}", e));
        }
        if let Ok(f) = std::env::var("ORBZ_KEY_FILE") {
            return from_file(Path::new(&f));
        }
        if let Ok(p) = std::env::var("ORBZ_PASSPHRASE") {
            return Key::from_passphrase(&p).map_err(|e| format!("ORBZ_PASSPHRASE: {}", e));
        }
        Err("no encryption key: set ORBZ_KEY (64 hex chars), ORBZ_KEY_FILE or ORBZ_PASSPHRASE, or pass --key-file".into())
    }

    fn from_file(p: &Path) -> Result<Key, String> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(m) = std::fs::metadata(p) {
                if m.permissions().mode() & 0o077 != 0 {
                    eprintln!("warning: key file {} is accessible by other users (chmod 600 it)", p.display());
                }
            }
        }
        let text = std::fs::read_to_string(p).map_err(|e| format!("key file {}: {}", p.display(), e))?;
        Key::from_hex(&text).map_err(|e| format!("key file {}: {}", p.display(), e))
    }

    pub fn state(src: KeySource) -> CryptoState {
        CryptoState::lazy(Box::new(move || load(&src).map(|k| Box::new(AeadCipher(k)) as Box<dyn Cipher>)))
    }
}

fn arg(a: &[Value], i: usize) -> String {
    a.get(i).map(|v| v.as_string()).unwrap_or_default()
}

pub fn register(it: &mut Interp) {
    it.register_fn("encrypt", |it, a| {
        let (data, ctx) = (arg(a, 0), if a.len() > 1 { arg(a, 1) } else { "default".to_string() });
        let r = state(it).crypto.seal(&data, &ctx);
        match r {
            Ok(t) => Value::from(t),
            Err(e) => {
                report(it, "encrypt", &e);
                Value::empty()
            }
        }
    });
    it.register_fn("decrypt", |it, a| {
        let (data, ctx) = (arg(a, 0), if a.len() > 1 { arg(a, 1) } else { "default".to_string() });
        let r = state(it).crypto.open(&data, &ctx);
        match r {
            Ok(t) => Value::from(t),
            Err(e) => {
                report(it, "decrypt", &e);
                Value::empty()
            }
        }
    });
    for name in ["encryptlegacy", "decryptlegacy"] {
        it.register_fn(name, |_, a| Value::from(orbz_crypto::legacy::transform_str(&arg(a, 0))));
    }
    it.register_fn("cryptoready", |it, _| Value::from(state(it).crypto.ready()));
}

fn report(it: &mut Interp, what: &str, err: &str) {
    // key problems are logged once; per-message failures (forged data) every time
    let key_problem = err.contains("key");
    let show = if key_problem { state(it).crypto.first_report(err) } else { true };
    if show {
        it.error(&format!("{}(): {}", what, err));
    }
}
