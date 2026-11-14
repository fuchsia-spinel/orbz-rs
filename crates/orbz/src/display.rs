//! Display settings the scripts change while the game runs: brightness (`videoSetGammaCorrection`) and vertical sync
//! (`setVerticalSync`). Both used to be accepted and ignored. The window layers read them here every frame.
//!
//! * Brightness is applied to the finished picture as it goes to the window (a lookup table over the pixels), so it works the
//!   same on every platform and costs nothing at the neutral setting. The scripts' value runs from 0 to 1 and 0.5 (the game's
//!   default) leaves the picture as it is; 1 is the brightest, 0 the darkest.
//! * Vertical sync here is a frame limiter at the monitor's refresh rate: the window layers present through the operating
//!   system's ordinary window drawing (the 3D renderer works off screen), which has no swap interval to turn on. The limiter
//!   gives the even frame pacing and the lower load that people turn vertical sync on for.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;
use torquescript::{Interp, Value};

static BRIGHTNESS: AtomicU32 = AtomicU32::new(0x3F00_0000); // 0.5
static VSYNC: AtomicBool = AtomicBool::new(false);
static REFRESH: AtomicU32 = AtomicU32::new(60);

/// The brightness the scripts last set (0..=1).
pub fn brightness() -> f32 {
    f32::from_bits(BRIGHTNESS.load(Ordering::Relaxed))
}

pub fn set_brightness(g: f32) {
    let g = if g.is_finite() { g.clamp(0.0, 1.0) } else { 0.5 };
    BRIGHTNESS.store(g.to_bits(), Ordering::Relaxed);
}

/// The power the picture's values are raised to for a brightness: 1 at 0.5, 0.5 (brighter) at 1, 2 (darker) at 0.
pub fn exponent(brightness: f32) -> f32 {
    2f32.powf(2.0 * (0.5 - brightness.clamp(0.0, 1.0)))
}

/// The table for the current brightness, or `None` while it is neutral (nothing to do).
pub fn lut() -> Option<[u8; 256]> {
    lut_for(brightness())
}

pub fn lut_for(brightness: f32) -> Option<[u8; 256]> {
    if (brightness - 0.5).abs() < 0.005 {
        return None;
    }
    let e = exponent(brightness);
    let mut t = [0u8; 256];
    for (i, v) in t.iter_mut().enumerate() {
        *v = (255.0 * (i as f32 / 255.0).powf(e) + 0.5).min(255.0) as u8;
    }
    Some(t)
}

/// Maps every byte of `px` through `lut` (the same table for each colour channel; the table keeps 0 and 255 where they are,
/// so whatever sits in an unused or alpha byte stays valid).
pub fn apply(px: &mut [u8], lut: &[u8; 256]) {
    for b in px.iter_mut() {
        *b = lut[*b as usize];
    }
}

pub fn vsync() -> bool {
    VSYNC.load(Ordering::Relaxed)
}

pub fn set_vsync(on: bool) {
    VSYNC.store(on, Ordering::Relaxed);
}

/// The monitor's refresh rate, as the window layer found it (60 until it says otherwise).
pub fn set_refresh_rate(hz: i32) {
    if (24..=500).contains(&hz) {
        REFRESH.store(hz as u32, Ordering::Relaxed);
    }
}

pub fn refresh_rate() -> u32 {
    REFRESH.load(Ordering::Relaxed)
}

/// The shortest time a frame may take: the display's refresh period with vertical sync on, else the 6 ms of the free-running loop.
pub fn frame_period() -> Duration {
    if vsync() {
        Duration::from_micros(1_000_000 / refresh_rate() as u64)
    } else {
        Duration::from_micros(6_000)
    }
}

/// Registers the script functions and takes the vertical sync setting the scripts saved.
pub fn register(it: &mut Interp) {
    it.register_fn("videosetgammacorrection", |_, a| {
        set_brightness(a.first().map(|v| v.as_num() as f32).unwrap_or(0.5));
        Value::default()
    });
    it.register_fn("setverticalsync", |_, a| {
        set_vsync(a.first().map(|v| v.as_num() != 0.0).unwrap_or(false));
        Value::default()
    });
}

/// Reads the saved preferences (once the scripts have loaded them): vertical sync is on unless `$pref::Video::disableVerticalSync`.
pub fn load_prefs(it: &Interp) {
    let off = it.get_global("pref::Video::disableVerticalSync");
    set_vsync(!off.as_string().trim().is_empty() && off.as_num() == 0.0);
    // the scripts call videoSetGammaCorrection themselves when they create the canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_brightness_changes_nothing() {
        assert!(lut_for(0.5).is_none());
        assert!(lut_for(0.502).is_none());
    }

    #[test]
    fn brighter_raises_and_darker_lowers_the_middle_greys_and_both_keep_black_and_white() {
        let up = lut_for(1.0).unwrap();
        let down = lut_for(0.0).unwrap();
        for t in [&up, &down] {
            assert_eq!((t[0], t[255]), (0, 255));
        }
        assert!(up[128] > 128 && down[128] < 128, "{} {}", up[128], down[128]);
        // the tables only ever move one way
        assert!(up.windows(2).all(|w| w[0] <= w[1]) && down.windows(2).all(|w| w[0] <= w[1]));
        assert!(lut_for(0.7).unwrap()[100] > 100 && lut_for(0.3).unwrap()[100] < 100);
    }

    #[test]
    fn apply_maps_every_byte() {
        let t = lut_for(1.0).unwrap();
        let mut px = vec![0u8, 64, 128, 255];
        apply(&mut px, &t);
        assert_eq!(px, vec![0, t[64], t[128], 255]);
    }

    #[test]
    fn the_frame_period_follows_vertical_sync_and_refresh_rate() {
        set_vsync(false);
        assert_eq!(frame_period(), Duration::from_micros(6_000));
        set_vsync(true);
        set_refresh_rate(60);
        assert_eq!(frame_period(), Duration::from_micros(16_666));
        set_refresh_rate(144);
        assert_eq!(frame_period(), Duration::from_micros(6_944));
        set_refresh_rate(10_000); // nonsense is ignored
        assert_eq!(refresh_rate(), 144);
        set_vsync(false);
    }

    #[test]
    fn the_scripts_set_both_through_their_own_functions() {
        let mut it = Interp::new();
        register(&mut it);
        it.exec_source("videoSetGammaCorrection(0.9); setVerticalSync(1);", "t.cs");
        assert!((brightness() - 0.9).abs() < 1e-6);
        assert!(vsync());
        it.exec_source("videoSetGammaCorrection(0.5); setVerticalSync(0);", "t.cs");
        assert!(!vsync() && lut().is_none());
    }
}
