//! The window on macOS and Linux: SDL2 (opened at run time, see `orbz-sdl`) gives the window, the keyboard and mouse and the
//! pointer; the finished canvas is copied into the window's own surface (a plain CPU blit), so nothing here competes with the
//! OpenGL context the 3D renderer uses off-screen (SDL's render API would create a GL context of its own). The loop is the one of the Windows layer (`win.rs`): same events to the
//! engine, same video-mode handling, same pacing.

#![cfg(unix)]

use crate::frontend::Frontend;
use crate::netobj;
use orbz_sdl as s;
use std::time::{Duration, Instant};
use torquescript::Interp;

/// Where the canvas is drawn inside the window: the largest rectangle of its aspect ratio, centred.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub ox: i32,
    pub oy: i32,
    pub w: i32,
    pub h: i32,
    /// the window's client area
    pub cw: i32,
    pub ch: i32,
}

pub fn fit_view(canvas: (i32, i32), client: (i32, i32)) -> View {
    let sc = (client.0 as f32 / canvas.0.max(1) as f32).min(client.1 as f32 / canvas.1.max(1) as f32);
    let (w, h) = (((canvas.0 as f32 * sc) as i32).max(1), ((canvas.1 as f32 * sc) as i32).max(1));
    View { ox: (client.0 - w) / 2, oy: (client.1 - h) / 2, w, h, cw: client.0, ch: client.1 }
}

/// A window position (in the window's pixels) to a canvas position.
pub fn to_canvas(v: &View, canvas: (i32, i32), x: i32, y: i32) -> (i32, i32) {
    (((x - v.ox) as i64 * canvas.0 as i64 / v.w.max(1) as i64) as i32, ((y - v.oy) as i64 * canvas.1 as i64 / v.h.max(1) as i64) as i32)
}

struct Win {
    sdl: &'static s::Sdl,
    window: s::Window,
}

impl Win {
    fn client(&self) -> (i32, i32) {
        let (mut w, mut h) = (0, 0);
        // SAFETY: a live window and two valid out-pointers
        unsafe { (self.sdl.get_window_size)(self.window, &mut w, &mut h) };
        (w, h)
    }

    /// Size and refresh rate of the monitor the window is on now (it may have been moved to another one).
    fn monitor(&self) -> Option<((i32, i32), i32)> {
        let mut dm = s::DisplayMode { format: 0, w: 0, h: 0, refresh_rate: 0, driverdata: std::ptr::null_mut() };
        // SAFETY: a live window and a valid out-pointer
        unsafe {
            let i = (self.sdl.get_window_display_index)(self.window);
            if i >= 0 && (self.sdl.get_desktop_display_mode)(i, &mut dm) == 0 && dm.w > 0 {
                return Some(((dm.w, dm.h), dm.refresh_rate));
            }
        }
        None
    }

    /// Window size, position and full-screen state for a mode; returns where the canvas goes.
    fn apply_mode(&mut self, canvas: (i32, i32), fullscreen: bool) -> View {
        // SAFETY: plain SDL calls on our window
        unsafe {
            if fullscreen {
                // a borderless window over the whole display; the canvas is scaled to fit it
                (self.sdl.set_window_fullscreen)(self.window, s::WINDOW_FULLSCREEN_DESKTOP);
            } else {
                (self.sdl.set_window_fullscreen)(self.window, 0);
                (self.sdl.set_window_size)(self.window, canvas.0, canvas.1);
                (self.sdl.set_window_position)(self.window, s::WINDOWPOS_CENTERED, s::WINDOWPOS_CENTERED);
            }
        }
        let c = self.client();
        fit_view(canvas, if fullscreen { c } else { canvas })
    }

    /// Copies a finished canvas (RGBA bytes) into the window.
    fn present(&mut self, pixels: &[u8], canvas: (i32, i32), view: &mut View) {
        // the window's surface changes with its size (and is replaced by SDL then), so it is fetched for every frame
        // SAFETY: plain SDL calls; the source surface only borrows `pixels` until it is freed below
        unsafe {
            let dst = (self.sdl.get_window_surface)(self.window);
            if dst.is_null() {
                return;
            }
            let c = self.client();
            if (c.0, c.1) != (view.cw, view.ch) {
                // the window was resized by the user or the system
                *view = fit_view(canvas, c);
            }
            let src = (self.sdl.create_rgb_surface_with_format_from)(pixels.as_ptr() as *mut _, canvas.0, canvas.1, 32, canvas.0 * 4, s::PIXELFORMAT_ABGR8888);
            if src.is_null() {
                return;
            }
            if view.w != view.cw || view.h != view.ch {
                (self.sdl.fill_rect)(dst, std::ptr::null(), 0); // bars around a canvas that does not fill the window
            }
            let mut r = s::Rect { x: view.ox, y: view.oy, w: view.w, h: view.h };
            (self.sdl.upper_blit_scaled)(src, std::ptr::null(), dst, &mut r);
            (self.sdl.free_surface)(src);
            if let Some(lut) = crate::display::lut() {
                // brightness: the window's own pixels (what the picture was just scaled into), 32 bits each
                let raw = &*(dst as *const s::SurfaceRaw);
                if !raw.pixels.is_null() && raw.pitch >= raw.w * 4 {
                    for y in 0..raw.h.max(0) as usize {
                        let row = std::slice::from_raw_parts_mut((raw.pixels as *mut u8).add(y * raw.pitch as usize), raw.w as usize * 4);
                        crate::display::apply(row, &lut);
                    }
                }
            }
            (self.sdl.update_window_surface)(self.window);
        }
    }

    fn set_title(&self, t: &str) {
        let c = s::cstr(t);
        // SAFETY: valid window and string
        unsafe { (self.sdl.set_window_title)(self.window, c.as_ptr()) };
    }
}

impl Drop for Win {
    fn drop(&mut self) {
        // SAFETY: created in `open`, released once
        unsafe { (self.sdl.destroy_window)(self.window) };
    }
}

fn open(sdl: &'static s::Sdl, canvas: (i32, i32), fullscreen: bool) -> Result<Win, String> {
    let title = s::cstr("Orbz");
    // SDL would otherwise draw the window surface through an OpenGL context of its own, which fails (a GLX error) beside the
    // one the 3D renderer already has; the plain CPU path has no such problem
    let (hk, hv) = (s::cstr("SDL_FRAMEBUFFER_ACCELERATION"), s::cstr("0"));
    let (qk, qv) = (s::cstr("SDL_RENDER_SCALE_QUALITY"), s::cstr("0"));
    // SAFETY: plain SDL calls; the window is created on the thread that runs the event loop
    unsafe {
        (sdl.set_hint)(hk.as_ptr(), hv.as_ptr());
        (sdl.set_hint)(qk.as_ptr(), qv.as_ptr());
        let flags = s::WINDOW_SHOWN | if fullscreen { s::WINDOW_FULLSCREEN_DESKTOP } else { 0 };
        let window = (sdl.create_window)(title.as_ptr(), s::WINDOWPOS_CENTERED, s::WINDOWPOS_CENTERED, canvas.0, canvas.1, flags);
        if window.is_null() {
            return Err(format!("SDL_CreateWindow: {}", sdl.error()));
        }
        Ok(Win { sdl, window })
    }
}

/// The pointer shapes the game asks for, made into SDL cursors once each.
struct Cursors {
    sdl: &'static s::Sdl,
    made: std::collections::HashMap<String, s::Cursor>,
}

impl Cursors {
    fn get(&mut self, key: String, img: &orbz_gfx::Image, hot: (i32, i32)) -> s::Cursor {
        let sdl = self.sdl;
        *self.made.entry(key).or_insert_with(|| {
            let mut px = img.data.clone();
            // SAFETY: the surface only borrows `px` for the duration of the cursor's creation (SDL copies the pixels)
            unsafe {
                let surf = (sdl.create_rgb_surface_with_format_from)(px.as_mut_ptr() as *mut _, img.w as i32, img.h as i32, 32, img.w as i32 * 4, s::PIXELFORMAT_ABGR8888);
                if surf.is_null() {
                    return std::ptr::null_mut();
                }
                let c = (sdl.create_color_cursor)(surf, hot.0.max(0), hot.1.max(0));
                (sdl.free_surface)(surf);
                c
            }
        })
    }
}

/// Open the window and run the game until it quits or the window is closed. `Err` means no window could be made (no SDL, no
/// display): nothing has been drawn and the caller can carry on without one.
pub fn run(it: &mut Interp, entry: &str) -> Result<i32, String> {
    let sdl = s::init(s::INIT_VIDEO | s::INIT_EVENTS)?;
    // the window shows the picture a frame late rather than stalling on the GPU (ORBZ_SYNC_READBACK=1 turns it off)
    orbz_game::scene::set_async_readback(it, std::env::var("ORBZ_SYNC_READBACK").is_err());
    let ds = orbz_gui::display::display(it);
    let mut dm = s::DisplayMode { format: 0, w: 0, h: 0, refresh_rate: 0, driverdata: std::ptr::null_mut() };
    // SAFETY: a valid out-pointer
    let desktop = if unsafe { (sdl.get_desktop_display_mode)(0, &mut dm) } == 0 && dm.w > 0 { (dm.w, dm.h) } else { (1920, 1080) };
    ds.0.borrow_mut().desktop = desktop;
    // the scripts read the saved video mode when they create the canvas
    it.exec_file(entry);
    crate::display::load_prefs(it);
    crate::display::set_refresh_rate(dm.refresh_rate);
    let mode = ds.0.borrow().current.clone();
    ds.0.borrow_mut().pending = false;
    let mut canvas = orbz_gui::canvas::gui(it).0.borrow().screen;
    let mut win = open(sdl, canvas, mode.fullscreen)?;
    if let Some((_, hz)) = win.monitor() {
        crate::display::set_refresh_rate(hz);
    }
    let mut view = win.apply_mode(canvas, mode.fullscreen);
    // SAFETY: plain SDL call
    unsafe { (sdl.start_text_input)() };

    let start = Instant::now();
    let mut fe = Frontend::default();
    let mut surf = orbz_gfx::Surface::new(canvas.0 as usize, canvas.1 as usize);
    let mut cursors = Cursors { sdl, made: Default::default() };
    let mut relative_on = false;
    let mut cursor_visible = true;
    let renderer_name = match orbz_game::scene::gpu_description(it) {
        Some(d) => format!("GPU: {}", d.split(',').next().unwrap_or("")),
        None => "software renderer".to_string(),
    };
    let (mut fps_frames, mut fps_since) = (0u32, Instant::now());
    let perf_log = std::env::var("ORBZ_FPS").is_ok();
    let mut last_abs = (view.cw / 2, view.ch / 2);
    let mut code = 0;
    let mut ev = s::Event::new();
    let mut ph = crate::hitch::Phases::new();
    'main: loop {
        let frame_start = Instant::now();
        ph.begin();
        // the scripts changed the video mode (options dialog, alt-enter)
        if ds.0.borrow().pending {
            let m = {
                let mut d = ds.0.borrow_mut();
                d.pending = false;
                d.current.clone()
            };
            canvas = orbz_gui::canvas::gui(it).0.borrow().screen;
            view = win.apply_mode(canvas, m.fullscreen);
            // the window may sit on another monitor now: its size is what the mode list offers, its rate paces vertical sync
            if let Some((size, hz)) = win.monitor() {
                ds.0.borrow_mut().desktop = size;
                crate::display::set_refresh_rate(hz);
            }
            surf = orbz_gfx::Surface::new(canvas.0 as usize, canvas.1 as usize);
            last_abs = (view.cw / 2, view.ch / 2);
        }
        // SAFETY: plain SDL call
        let focused = unsafe { (sdl.get_window_flags)(win.window) } & 0x200 != 0; // SDL_WINDOW_INPUT_FOCUS
        let relative = !orbz_gui::canvas::gui(it).0.borrow().cursor_on && focused;
        if relative != relative_on {
            // while the game owns the mouse SDL reports movement only, and keeps the pointer inside the window
            // SAFETY: plain SDL call
            unsafe { (sdl.set_relative_mouse_mode)(relative as i32) };
            relative_on = relative;
            last_abs = (view.cw / 2, view.ch / 2);
        }
        // SAFETY: `ev` is a valid event buffer
        while unsafe { (sdl.poll_event)(&mut ev) } != 0 {
            match ev.kind() {
                s::EV_QUIT => {
                    code = 0;
                    break 'main;
                }
                s::EV_WINDOW if ev.window_event() == 14 => {
                    // SDL_WINDOWEVENT_CLOSE
                    code = 0;
                    break 'main;
                }
                s::EV_KEYDOWN | s::EV_KEYUP => {
                    let vk = s::keys::sdl_to_vk(ev.key_sym());
                    if vk != 0 {
                        // the clock is up to date when the key is handled, not as of the last frame (a shot's power depends on it)
                        it.advance_time(start.elapsed().as_millis() as u64);
                        fe.key(it, vk, ev.kind() == s::EV_KEYDOWN);
                    }
                }
                s::EV_TEXTINPUT => {
                    for c in ev.text().chars().filter(|c| !c.is_control()) {
                        fe.text(it, c);
                    }
                }
                s::EV_MOUSEMOTION => {
                    let (x, y, xrel, yrel) = ev.motion();
                    if relative_on {
                        fe.mouse_move(it, to_canvas(&view, canvas, last_abs.0, last_abs.1), (xrel, yrel));
                    } else {
                        let rel = (x - last_abs.0, y - last_abs.1);
                        last_abs = (x, y);
                        fe.mouse_move(it, to_canvas(&view, canvas, x, y), rel);
                    }
                }
                s::EV_MOUSEBUTTONDOWN | s::EV_MOUSEBUTTONUP => {
                    let b = match ev.button() {
                        1 => 0,
                        3 => 1,
                        2 => 2,
                        _ => continue,
                    };
                    // the clock is up to date when the click is handled, not as of the last frame: how long a frame takes (the
                    // window size) must not change what a click does, such as the power a shot gets
                    it.advance_time(start.elapsed().as_millis() as u64);
                    fe.mouse_button(it, b, ev.kind() == s::EV_MOUSEBUTTONDOWN);
                }
                s::EV_MOUSEWHEEL => fe.wheel(it, ev.wheel_y()),
                _ => {}
            }
        }

        ph.mark("window events");
        netobj::pump(it);
        ph.mark("network");
        it.advance_time(start.elapsed().as_millis() as u64);
        ph.mark("scripts");
        orbz_gui::canvas::tick(it);
        ph.mark("gui tick");
        if it.quit {
            break;
        }
        if ds.0.borrow().pending {
            continue; // a script just asked for another mode: switch before drawing
        }
        // the pointer: the game's own picture as a real cursor (it follows the mouse at the display's pace), drawn into the
        // frame only when no cursor can be made
        let gui = orbz_gui::canvas::gui(it);
        let (cur, soft) = if gui.0.borrow().cursor_on && !relative {
            match orbz_gui::render::cursor_sprite(it, &gui) {
                Some((key, img, hot)) => {
                    let c = cursors.get(key, &img, hot);
                    (c, c.is_null())
                }
                None => (std::ptr::null_mut(), true),
            }
        } else {
            (std::ptr::null_mut(), false)
        };
        gui.0.borrow_mut().soft_cursor = soft;
        let want_visible = !cur.is_null();
        if want_visible != cursor_visible {
            // SAFETY: plain SDL call
            unsafe { (sdl.show_cursor)(want_visible as i32) };
            cursor_visible = want_visible;
        }
        if want_visible {
            // SAFETY: a cursor made by SDL
            unsafe { (sdl.set_cursor)(cur) };
        }
        ph.mark("cursor");
        orbz_gui::render::render(it, &gui, &mut surf);
        ph.mark("drawing");
        orbz_game::tick(it);
        ph.mark("game tick");
        win.present(&surf.img.data, canvas, &mut view);
        ph.mark("present");
        ph.end(start.elapsed().as_secs_f64(), "");
        fps_frames += 1;
        if perf_log {
            let whole = frame_start.elapsed();
            let files = torquescript::interp::take_file_trace();
            if whole > Duration::from_millis(45) {
                eprintln!("hitch: {:.0} ms at {:.1} s; files looked up: {}", whole.as_secs_f64() * 1000.0, start.elapsed().as_secs_f64(), if files.is_empty() { "none".to_string() } else { files.join(", ") });
            }
        }
        if fps_since.elapsed() >= Duration::from_secs(1) {
            let t = format!("Orbz - {} - {} fps", renderer_name, fps_frames);
            if perf_log {
                eprintln!("perf: {}", t);
            }
            win.set_title(&t);
            fps_frames = 0;
            fps_since = Instant::now();
        }
        // a frame that came out faster than the display needs waits for the rest of its period (6 ms, or the refresh
        // period of the monitor with vertical sync on)
        let period = crate::display::frame_period();
        let spent = frame_start.elapsed();
        if spent < period {
            std::thread::sleep(period - spent);
        }
    }
    if relative_on {
        // SAFETY: plain SDL call
        unsafe { (sdl.set_relative_mouse_mode)(0) };
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_canvas_is_centred_at_its_own_aspect_ratio() {
        let v = fit_view((1024, 768), (1920, 1080));
        assert_eq!((v.w, v.h), (1440, 1080));
        assert_eq!((v.ox, v.oy), (240, 0));
        let same = fit_view((800, 600), (800, 600));
        assert_eq!((same.ox, same.oy, same.w, same.h), (0, 0, 800, 600));
    }

    #[test]
    fn window_positions_map_back_to_canvas_pixels() {
        let v = fit_view((1024, 768), (1920, 1080));
        assert_eq!(to_canvas(&v, (1024, 768), 240, 0), (0, 0));
        assert_eq!(to_canvas(&v, (1024, 768), 240 + 1440 / 2, 540), (512, 384));
        assert_eq!(to_canvas(&v, (1024, 768), 0, 0).0 < 0, true);
    }
}
