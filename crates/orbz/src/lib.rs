//! Orbz Rust port: the engine runtime that hosts the original game scripts.
//!
//! * [`state`] – the per-interpreter engine state stored in `Interp::user`
//! * [`crypto`] – `encrypt()` / `decrypt()` / `encryptLegacy()` console functions
//! * [`netobj`] – `HTTPObject` / `TCPObject` console methods on top of `orbz-net`
//! * [`app`] – command line, script roots and the main loop

pub mod app;
pub mod browse;
pub mod coursehash;
pub mod crypto;
pub mod display;
pub mod frontend;
pub mod netobj;
pub mod state;
pub mod sys;
pub mod hitch;
#[cfg(unix)]
pub mod sdlwin;
#[cfg(windows)]
pub mod win;
#[cfg(windows)]
pub mod winconsole;

/// Embedded replacement scripts (shadow the files of the same path in the game's script tree).
/// Scripts appended to a file of the game when it is loaded (the original stays untouched on disk).
pub const EXTENSIONS: &[(&str, &str)] = &[
    ("fps/client/ui/soloDlg.gui", include_str!("../scripts/ext/courses.cs")),
    ("fps/client/ui/mainMenuDlg.gui", include_str!("../scripts/ext/mainMenu.cs")),
];

/// Registers the [`EXTENSIONS`]: each becomes an overlay of "original file + extension". Call once the roots are set.
pub fn extend_originals(it: &mut Interp) {
    for (path, ext) in EXTENSIONS {
        let orig: Option<String> = match it.find_file(path).and_then(|p| std::fs::read(p).ok()) {
            Some(orig) => Some(orig.iter().map(|&b| b as char).collect()),
            None => it.fallback_source(path),
        };
        if let Some(mut s) = orig {
            s.push_str("\n");
            s.push_str(ext);
            it.add_overlay(path, &s);
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/base_scripts.rs"));

pub const PATCHED_SCRIPTS: &[(&str, &str)] = &[("fps/rankServer.cs", include_str!("../scripts/fps/rankServer.cs"))];

use torquescript::Interp;

/// Wire the Orbz-specific console functions into an interpreter.
pub fn install(it: &mut Interp, net: netobj::NetOptions, crypto: crypto::CryptoState) {
    state::init(it, net, crypto);
    register_all(it);
}

/// Register the console functions and embedded scripts (engine state must already be set).
pub fn register_all(it: &mut Interp) {
    crypto::register(it);
    netobj::register(it);
    browse::register(it);
    coursehash::register(it);
    sys::register(it);
    for (path, src) in PATCHED_SCRIPTS {
        it.add_overlay(path, src);
    }
    // the game's own scripts, used for any file the folder doesn't have as source (the original ships most of them compiled)
    for (path, src) in BASE_SCRIPTS {
        it.add_fallback(path, src);
    }
}
