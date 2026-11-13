//! Headless smoke test: run the game's script entry point (`main.cs`) with the
//! engine natives that exist so far. Usage:
//!   run_main <script-root>... -- [game args]
use torquescript::{Interp, Value};

fn main() {
    let mut roots = Vec::new();
    let mut rest = Vec::new();
    let mut in_args = false;
    for a in std::env::args().skip(1) {
        if a == "--" { in_args = true; continue; }
        if in_args { rest.push(a) } else { roots.push(a) }
    }
    let mut it = Interp::new();
    it.roots.clear();
    for r in roots { it.add_root(r); }
    it.set_global("Game::argc", (rest.len() + 1) as f64);
    it.set_global("Game::argv0", "orbz.exe");
    for (i, a) in rest.iter().enumerate() { it.set_global(&format!("Game::argv{}", i + 1), a.as_str()); }
    it.exec_file("main.cs");
    // let scheduled events run for a few simulated seconds
    for t in (0..=10).map(|s| s * 1000) { it.advance_time(t); if it.quit { break } }
    let _ = Value::default();
}
