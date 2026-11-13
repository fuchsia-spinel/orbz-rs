//! The display: desktop size, the list of modes the scripts may choose from, and applying
//! `$pref::Video::resolution` / `setScreenMode` to the canvas. The window layer (Win32) reads
//! [`Display::pending`] and resizes the real window to match.

use crate::canvas::gui;
use crate::layout;
use std::cell::RefCell;
use std::rc::Rc;
use torquescript::{Interp, Value};

/// Modes offered in the video options, smallest to largest.
pub const MODES: [(i32, i32); 22] = [
    (640, 480),
    (800, 600),
    (1024, 768),
    (1152, 864),
    (1280, 720),
    (1280, 768),
    (1280, 800),
    (1280, 960),
    (1280, 1024),
    (1360, 768),
    (1366, 768),
    (1440, 900),
    (1600, 900),
    (1600, 1200),
    (1680, 1050),
    (1920, 1080),
    (1920, 1200),
    (2560, 1080),
    (2560, 1440),
    (3440, 1440),
    (3840, 2160),
    (5120, 1440),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Mode {
    pub size: (i32, i32),
    pub fullscreen: bool,
}

pub struct Display {
    /// size of the monitor the window lives on
    pub desktop: (i32, i32),
    /// take the canvas size from `$pref::Video::resolution` (off when `--size` is given)
    pub follow_prefs: bool,
    pub current: Mode,
    /// set when the window has to change to match `current`
    pub pending: bool,
}

pub struct DisplayState(pub RefCell<Display>);

pub fn display(it: &Interp) -> Rc<DisplayState> {
    it.ext_get::<DisplayState>().expect("display installed")
}

/// Modes the scripts see: the standard ones that fit the desktop, and the desktop itself.
pub fn mode_list(desktop: (i32, i32)) -> Vec<(i32, i32)> {
    let mut v: Vec<(i32, i32)> = MODES.iter().copied().filter(|m| m.0 <= desktop.0 && m.1 <= desktop.1).collect();
    if !v.contains(&desktop) {
        v.push(desktop);
    }
    v.sort_by_key(|m| (m.0 * m.1, m.0));
    v
}

/// The size a requested mode really gets: a window must be smaller than the desktop (it has a frame),
/// a full-screen canvas no larger than it.
pub fn fit(desktop: (i32, i32), want: (i32, i32), fullscreen: bool) -> (i32, i32) {
    let want = (want.0.max(320), want.1.max(240));
    if fullscreen {
        return (want.0.min(desktop.0), want.1.min(desktop.1));
    }
    if want.0 < desktop.0 && want.1 < desktop.1 {
        return want;
    }
    mode_list(desktop).into_iter().rev().find(|m| m.0 < desktop.0 && m.1 < desktop.1 && m.0 <= want.0.max(640) && m.1 <= want.1.max(480)).unwrap_or((640, 480))
}

fn pref_mode(it: &Interp) -> ((i32, i32), bool) {
    let f = it.get_global("pref::Video::resolution").as_string();
    let nums: Vec<i32> = f.split_whitespace().filter_map(|t| t.parse().ok()).collect();
    let size = if nums.len() >= 2 { (nums[0], nums[1]) } else { (1024, 768) };
    let fs = it.get_global("pref::Video::fullScreen").as_bool();
    (size, fs)
}

/// Put the canvas at `size` and re-fit what is on it.
pub fn set_screen(it: &mut Interp, size: (i32, i32)) {
    let g = gui(it);
    let (canvas, content) = {
        let mut i = g.0.borrow_mut();
        if i.screen == size {
            return;
        }
        i.screen = size;
        i.repaint = true;
        (i.canvas, i.content)
    };
    if let Some(c) = canvas {
        it.set_field(c, "extent", format!("{} {}", size.0, size.1));
    }
    if let Some(c) = content {
        layout::resize(it, c, (0, 0), size);
    }
}

/// Start-up: apply the saved video preferences when the canvas is created.
pub fn apply_prefs(it: &mut Interp) {
    let ds = display(it);
    if !ds.0.borrow().follow_prefs {
        // `--size`: the canvas keeps its size, and the scripts must be told that size too
        let (size, fs) = { let d = ds.0.borrow(); (d.current.size, d.current.fullscreen) };
        store_pref(it, size, fs);
        return;
    }
    let (want, fs) = pref_mode(it);
    let desktop = ds.0.borrow().desktop;
    let size = fit(desktop, want, fs);
    {
        let mut d = ds.0.borrow_mut();
        d.current = Mode { size, fullscreen: fs };
        d.pending = true;
    }
    gui(it).0.borrow_mut().screen = size;
    store_pref(it, size, fs);
}

/// The scripts lay the HUD out from the preference, so it has to name the size the canvas really has.
fn store_pref(it: &mut Interp, size: (i32, i32), fs: bool) {
    it.set_global("pref::Video::resolution", format!("{} {} 32", size.0, size.1));
    it.set_global("pref::Video::fullScreen", if fs { 1.0 } else { 0.0 });
}

fn request(it: &mut Interp, want: (i32, i32), fs: bool) {
    let ds = display(it);
    let desktop = ds.0.borrow().desktop;
    let size = fit(desktop, want, fs);
    {
        let mut d = ds.0.borrow_mut();
        d.current = Mode { size, fullscreen: fs };
        d.pending = true;
    }
    store_pref(it, size, fs);
    set_screen(it, size);
}

pub fn install(it: &mut Interp, screen: (i32, i32), follow_prefs: bool) {
    let desktop = std::env::var("ORBZ_DESKTOP")
        .ok()
        .and_then(|s| {
            let p: Vec<i32> = s.split(|c| c == 'x' || c == 'X').filter_map(|t| t.trim().parse().ok()).collect();
            (p.len() == 2).then(|| (p[0], p[1]))
        })
        .unwrap_or((1920, 1080));
    it.ext_insert(Rc::new(DisplayState(RefCell::new(Display { desktop, follow_prefs, current: Mode { size: screen, fullscreen: false }, pending: false }))));
    it.register_fn("getdesktopresolution", |it, _| {
        let d = display(it).0.borrow().desktop;
        Value::from(format!("{} {} 32", d.0, d.1))
    });
    it.register_fn("getresolutionlist", |it, _| {
        let d = display(it).0.borrow().desktop;
        Value::from(mode_list(d).iter().map(|m| format!("{} {} 32", m.0, m.1)).collect::<Vec<_>>().join("\t"))
    });
    it.register_fn("isfullscreen", |it, _| Value::from(display(it).0.borrow().current.fullscreen));
    it.register_fn("setscreenmode", |it, a| {
        let n = |i: usize| a.get(i).map(|v| v.as_num() as i32).unwrap_or(0);
        let fs = a.get(3).map(|v| v.as_bool()).unwrap_or(false);
        request(it, (n(0), n(1)), fs);
        Value::from(true)
    });
    it.register_fn("setdisplaydevice", |it, a| {
        let n = |i: usize| a.get(i).map(|v| v.as_num() as i32).unwrap_or(0);
        let fs = a.get(4).map(|v| v.as_bool()).unwrap_or(false);
        request(it, (n(1), n(2)), fs);
        Value::from(true)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_fits_the_desktop_and_ends_with_it() {
        let l = mode_list((2560, 1080));
        assert!(l.contains(&(1920, 1080)) && l.contains(&(1024, 768)));
        assert!(!l.contains(&(2560, 1440)));
        assert_eq!(*l.last().unwrap(), (2560, 1080));
        // an odd desktop is added
        assert!(mode_list((1500, 850)).contains(&(1500, 850)));
    }

    #[test]
    fn windows_stay_inside_the_desktop() {
        assert_eq!(fit((1920, 1080), (1440, 900), false), (1440, 900));
        // as big as the desktop: no room for the frame, so the next size down
        let w = fit((1920, 1080), (1920, 1080), false);
        assert!(w.0 < 1920 && w.1 < 1080, "{:?}", w);
        assert_eq!(fit((1920, 1080), (1920, 1080), true), (1920, 1080));
        assert_eq!(fit((1366, 768), (1920, 1080), true), (1366, 768));
    }
}
