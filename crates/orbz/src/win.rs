//! Win32 window: a plain GDI window that shows the software-rendered canvas and feeds input to the
//! engine. Only the system libraries are used (no crates). Windows only.

#![cfg(windows)]

use crate::frontend::Frontend;
use crate::netobj;
use std::cell::RefCell;
use std::time::{Duration, Instant};
use torquescript::Interp;

type Hwnd = isize;

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}
#[repr(C)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}
#[repr(C)]
struct Msg {
    hwnd: Hwnd,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: Point,
    private: u32,
}
#[repr(C)]
struct WndClassW {
    style: u32,
    proc_: unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize,
    cls_extra: i32,
    wnd_extra: i32,
    instance: isize,
    icon: isize,
    cursor: isize,
    background: isize,
    menu: *const u16,
    class_name: *const u16,
}
#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_ppm: i32,
    y_ppm: i32,
    clr_used: u32,
    clr_important: u32,
}

#[link(name = "user32")]
extern "system" {
    fn CreateIconIndirect(info: *const IconInfo) -> isize;
    fn SetCursor(c: isize) -> isize;
    fn RegisterClassW(c: *const WndClassW) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Hwnd, menu: isize, inst: isize, param: *const u8) -> Hwnd;
    fn ShowWindow(h: Hwnd, cmd: i32) -> i32;
    fn PeekMessageW(m: *mut Msg, h: Hwnd, min: u32, max: u32, remove: u32) -> i32;
    fn TranslateMessage(m: *const Msg) -> i32;
    fn DispatchMessageW(m: *const Msg) -> isize;
    fn DefWindowProcW(h: Hwnd, msg: u32, w: usize, l: isize) -> isize;
    fn AdjustWindowRect(r: *mut Rect, style: u32, menu: i32) -> i32;
    fn GetDC(h: Hwnd) -> isize;
    fn ReleaseDC(h: Hwnd, dc: isize) -> i32;
    fn GetCursorPos(p: *mut Point) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn ScreenToClient(h: Hwnd, p: *mut Point) -> i32;
    fn ClientToScreen(h: Hwnd, p: *mut Point) -> i32;
    fn ShowCursor(show: i32) -> i32;
    fn SetCapture(h: Hwnd) -> Hwnd;
    fn ReleaseCapture() -> i32;
    fn DestroyWindow(h: Hwnd) -> i32;
    fn SetWindowTextW(h: Hwnd, t: *const u16) -> i32;
    fn GetForegroundWindow() -> Hwnd;
    fn SetProcessDPIAware() -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn SetWindowLongPtrW(h: Hwnd, index: i32, value: isize) -> isize;
    fn SetWindowPos(h: Hwnd, after: Hwnd, x: i32, y: i32, w: i32, h2: i32, flags: u32) -> i32;
}
#[repr(C)]
struct BitmapV5Header {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_ppm: i32,
    y_ppm: i32,
    clr_used: u32,
    clr_important: u32,
    red_mask: u32,
    green_mask: u32,
    blue_mask: u32,
    alpha_mask: u32,
    cs_type: u32,
    endpoints: [u8; 36],
    gamma: [u32; 3],
    /// intent, profile data, profile size, reserved
    tail: [u32; 4],
}
const _: () = assert!(std::mem::size_of::<BitmapV5Header>() == 124);
#[repr(C)]
struct IconInfo {
    is_icon: i32,
    x_hot: u32,
    y_hot: u32,
    mask: isize,
    color: isize,
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateDIBSection(dc: isize, info: *const std::ffi::c_void, usage: u32, bits: *mut *mut u8, section: isize, offset: u32) -> isize;
    fn CreateCompatibleDC(dc: isize) -> isize;
    fn SelectObject(dc: isize, o: isize) -> isize;
    fn DeleteDC(dc: isize) -> i32;
    fn BitBlt(dst: isize, x: i32, y: i32, w: i32, h: i32, src: isize, sx: i32, sy: i32, rop: u32) -> i32;
    fn StretchBlt(dst: isize, x: i32, y: i32, w: i32, h: i32, src: isize, sx: i32, sy: i32, sw: i32, sh: i32, rop: u32) -> i32;
    fn SetStretchBltMode(dc: isize, mode: i32) -> i32;
    fn CreateBitmap(w: i32, h: i32, planes: u32, bpp: u32, bits: *const u8) -> isize;
    fn DeleteObject(o: isize) -> i32;
    fn GetStockObject(i: i32) -> isize;
    fn GetDeviceCaps(dc: isize, index: i32) -> i32;
    fn StretchDIBits(dc: isize, xd: i32, yd: i32, wd: i32, hd: i32, xs: i32, ys: i32, ws: i32, hs: i32, bits: *const u8, info: *const BitmapInfoHeader, usage: u32, rop: u32) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> isize;
}

const WS_CAPTION: u32 = 0x00C0_0000;
const WS_SYSMENU: u32 = 0x0008_0000;
const WS_MINIMIZEBOX: u32 = 0x0002_0000;
const WS_POPUP: u32 = 0x8000_0000;
const GWL_STYLE: i32 = -16;
const SWP_FRAMECHANGED: u32 = 0x0020;
const SWP_SHOWWINDOW: u32 = 0x0040;
const BLACK_BRUSH: i32 = 4;
const CW_USEDEFAULT: i32 = i32::MIN;
const PM_REMOVE: u32 = 1;
const SW_SHOW: i32 = 5;
const SRCCOPY: u32 = 0x00CC_0020;

const WM_DESTROY: u32 = 0x0002;
const WM_SETCURSOR: u32 = 0x0020;
const WM_CLOSE: u32 = 0x0010;
const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_CHAR: u32 = 0x0102;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_SYSKEYUP: u32 = 0x0105;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_MBUTTONDOWN: u32 = 0x0207;
const WM_MBUTTONUP: u32 = 0x0208;
const WM_MOUSEWHEEL: u32 = 0x020A;

#[derive(Debug)]
enum Ev {
    Move(i32, i32),
    Button(u32, bool),
    Wheel(i32),
    Key(u32, bool),
    Char(char),
    Close,
}

thread_local! {
    static QUEUE: RefCell<Vec<Ev>> = const { RefCell::new(Vec::new()) };
    /// the cursor Windows shows over the client area (0 = none); it moves with the mouse by itself,
    /// whatever the frame rate is
    static CURSOR: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

/// A Windows cursor made from the game's pointer image (straight-alpha ARGB), or 0 when Windows refuses.
unsafe fn make_cursor(img: &orbz_gfx::Image, hot: (i32, i32)) -> isize {
    let hdr = BitmapV5Header {
        size: std::mem::size_of::<BitmapV5Header>() as u32,
        width: img.w as i32,
        height: -(img.h as i32),
        planes: 1,
        bit_count: 32,
        compression: 3, // BI_BITFIELDS
        size_image: 0,
        x_ppm: 0,
        y_ppm: 0,
        clr_used: 0,
        clr_important: 0,
        red_mask: 0x00FF_0000,
        green_mask: 0x0000_FF00,
        blue_mask: 0x0000_00FF,
        alpha_mask: 0xFF00_0000,
        cs_type: 0,
        endpoints: [0; 36],
        gamma: [0; 3],
        tail: [0; 4],
    };
    let mut bits: *mut u8 = std::ptr::null_mut();
    let color = CreateDIBSection(0, &hdr as *const BitmapV5Header as *const std::ffi::c_void, 0, &mut bits, 0, 0);
    if color == 0 || bits.is_null() {
        return 0;
    }
    let dst = std::slice::from_raw_parts_mut(bits, img.w * img.h * 4);
    for (d, s) in dst.chunks_exact_mut(4).zip(img.data.chunks_exact(4)) {
        d[0] = s[2];
        d[1] = s[1];
        d[2] = s[0];
        d[3] = s[3];
    }
    let mask_bytes = vec![0u8; (img.w + 15) / 16 * 2 * img.h];
    let mask = CreateBitmap(img.w as i32, img.h as i32, 1, 1, mask_bytes.as_ptr());
    let info = IconInfo { is_icon: 0, x_hot: hot.0.max(0) as u32, y_hot: hot.1.max(0) as u32, mask, color };
    let c = CreateIconIndirect(&info);
    DeleteObject(color);
    DeleteObject(mask);
    c
}

fn push(e: Ev) {
    QUEUE.with(|q| q.borrow_mut().push(e));
}

unsafe extern "system" fn wnd_proc(h: Hwnd, msg: u32, w: usize, l: isize) -> isize {
    match msg {
        WM_CLOSE => {
            push(Ev::Close);
            0
        }
        WM_DESTROY => 0,
        WM_SETCURSOR => {
            if (l & 0xFFFF) == 1 {
                // HTCLIENT: the game's pointer (or none while the mouse drives the camera)
                SetCursor(CURSOR.with(|c| c.get()));
                1
            } else {
                DefWindowProcW(h, msg, w, l)
            }
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            push(Ev::Key(w as u32, true));
            if msg == WM_SYSKEYDOWN {
                0
            } else {
                DefWindowProcW(h, msg, w, l)
            }
        }
        WM_KEYUP | WM_SYSKEYUP => {
            push(Ev::Key(w as u32, false));
            0
        }
        WM_CHAR => {
            if let Some(c) = char::from_u32(w as u32) {
                push(Ev::Char(c));
            }
            0
        }
        WM_MOUSEMOVE => {
            push(Ev::Move((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32));
            0
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            let b = match msg {
                WM_LBUTTONDOWN => 0,
                WM_RBUTTONDOWN => 1,
                _ => 2,
            };
            SetCapture(h);
            push(Ev::Button(b, true));
            0
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
            let b = match msg {
                WM_LBUTTONUP => 0,
                WM_RBUTTONUP => 1,
                _ => 2,
            };
            ReleaseCapture();
            push(Ev::Button(b, false));
            0
        }
        WM_MOUSEWHEEL => {
            push(Ev::Wheel(((w >> 16) & 0xFFFF) as i16 as i32 / 120));
            0
        }
        _ => DefWindowProcW(h, msg, w, l),
    }
}

/// The picture handed to Windows: a DIB section the frame is converted into directly, so presenting it
/// is a plain device-to-device blit.
struct Frame {
    dc: isize,
    bmp: isize,
    old: isize,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl Frame {
    unsafe fn new(w: i32, h: i32) -> Option<Frame> {
        let bi = BitmapInfoHeader { size: std::mem::size_of::<BitmapInfoHeader>() as u32, width: w, height: -h, planes: 1, bit_count: 32, compression: 0, size_image: 0, x_ppm: 0, y_ppm: 0, clr_used: 0, clr_important: 0 };
        let mut bits: *mut u8 = std::ptr::null_mut();
        let bmp = CreateDIBSection(0, &bi as *const BitmapInfoHeader as *const std::ffi::c_void, 0, &mut bits, 0, 0);
        if bmp == 0 || bits.is_null() {
            return None;
        }
        let dc = CreateCompatibleDC(0);
        let old = SelectObject(dc, bmp);
        Some(Frame { dc, bmp, old, bits, w, h })
    }
    fn pixels(&mut self) -> &mut [u8] {
        // SAFETY: the DIB section holds w*h 32-bit pixels for as long as `self` lives
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.w as usize * self.h as usize * 4) }
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        // SAFETY: handles created in `new`
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}

/// RGBA to BGRA, split over the available cores.
/// Colour conversion and the copy to the window run on their own thread: while the game works on the next picture,
/// the finished one is converted and handed to Windows (about 3 ms a frame at 2560x1080 that would otherwise be
/// added to every frame). Two pixel buffers swap places; the one that comes back is drawn into next.
struct Presenter {
    jobs: Option<std::sync::mpsc::SyncSender<PresentJob>>,
    back: std::sync::mpsc::Receiver<Vec<u8>>,
    /// microseconds the thread spent converting and presenting since the last [`Presenter::take_times`]
    times: std::sync::Arc<[std::sync::atomic::AtomicU64; 2]>,
    thread: Option<std::thread::JoinHandle<()>>,
}

struct PresentJob {
    pixels: Vec<u8>,
    canvas: (i32, i32),
    view: View,
}

impl Presenter {
    fn new(hwnd: Hwnd) -> Presenter {
        use std::sync::atomic::{AtomicU64, Ordering};
        let (jobs, rx) = std::sync::mpsc::sync_channel::<PresentJob>(1);
        let (give_back, back) = std::sync::mpsc::channel::<Vec<u8>>();
        let times = std::sync::Arc::new([AtomicU64::new(0), AtomicU64::new(0)]);
        let t = times.clone();
        let thread = std::thread::Builder::new()
            .name("present".into())
            .spawn(move || {
                let mut frame: Option<Frame> = None;
                while let Ok(job) = rx.recv() {
                    let (w, h) = job.canvas;
                    if frame.as_ref().map_or(true, |f| f.w != w || f.h != h) {
                        // SAFETY: Win32 object creation; the Frame never leaves this thread
                        frame = unsafe { Frame::new(w, h) };
                    }
                    if let Some(f) = frame.as_mut() {
                        let t0 = Instant::now();
                        to_bgra(f.pixels(), &job.pixels);
                        if let Some(lut) = crate::display::lut() {
                            // brightness (the scripts' videoSetGammaCorrection); nothing to do at the default
                            crate::display::apply(f.pixels(), &lut);
                        }
                        let t1 = Instant::now();
                        let v = job.view;
                        // SAFETY: the window handle outlives this thread (it is joined before the window is destroyed)
                        unsafe {
                            let dc = GetDC(hwnd);
                            if v.w == w && v.h == h {
                                BitBlt(dc, v.ox, v.oy, v.w, v.h, f.dc, 0, 0, SRCCOPY);
                            } else {
                                SetStretchBltMode(dc, 3); // COLORONCOLOR
                                StretchBlt(dc, v.ox, v.oy, v.w, v.h, f.dc, 0, 0, w, h, SRCCOPY);
                            }
                            ReleaseDC(hwnd, dc);
                        }
                        t[0].fetch_add((t1 - t0).as_micros() as u64, Ordering::Relaxed);
                        t[1].fetch_add(t1.elapsed().as_micros() as u64, Ordering::Relaxed);
                    }
                    if give_back.send(job.pixels).is_err() {
                        break;
                    }
                }
            })
            .ok();
        Presenter { jobs: Some(jobs), back, times, thread }
    }

    /// Hands `pixels` (a finished picture of `canvas` size) over and returns a buffer to draw the next one into.
    fn present(&mut self, pixels: Vec<u8>, canvas: (i32, i32), view: View) -> Vec<u8> {
        let len = pixels.len();
        if let Some(j) = &self.jobs {
            // a full queue means the thread is still on the previous picture: wait for it rather than pile frames up
            let _ = j.send(PresentJob { pixels, canvas, view });
        }
        loop {
            match self.back.try_recv() {
                Ok(b) if b.len() == len => return b,
                Ok(_) => continue, // from before a video mode change
                Err(_) => return vec![0u8; len],
            }
        }
    }

    /// (convert, present) seconds since the last call.
    fn take_times(&self) -> (f64, f64) {
        use std::sync::atomic::Ordering;
        (self.times[0].swap(0, Ordering::Relaxed) as f64 / 1e6, self.times[1].swap(0, Ordering::Relaxed) as f64 / 1e6)
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        self.jobs = None; // ends the thread's loop
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn to_bgra(dst: &mut [u8], src: &[u8]) {
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).clamp(1, 4);
    let chunk = (src.len() / 4 / n + 1) * 4;
    std::thread::scope(|sc| {
        for (d, s) in dst.chunks_mut(chunk).zip(src.chunks(chunk)) {
            sc.spawn(move || {
                for (d, s) in d.chunks_exact_mut(4).zip(s.chunks_exact(4)) {
                    d[0] = s[2];
                    d[1] = s[1];
                    d[2] = s[0];
                    d[3] = 255;
                }
            });
        }
    });
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

const WINDOWED: u32 = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;

/// Where the canvas is drawn inside the window's client area: the largest rectangle of its aspect
/// ratio, centred (full screen at a mode that isn't the monitor's keeps its proportions).
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    ox: i32,
    oy: i32,
    w: i32,
    h: i32,
    /// client area
    cw: i32,
    ch: i32,
}

fn fit_view(canvas: (i32, i32), client: (i32, i32)) -> View {
    let s = (client.0 as f32 / canvas.0 as f32).min(client.1 as f32 / canvas.1 as f32);
    let (w, h) = (((canvas.0 as f32 * s) as i32).max(1), ((canvas.1 as f32 * s) as i32).max(1));
    View { ox: (client.0 - w) / 2, oy: (client.1 - h) / 2, w, h, cw: client.0, ch: client.1 }
}

/// Window position/size for a mode; returns the view of the canvas in it.
unsafe fn apply_window(hwnd: Hwnd, canvas: (i32, i32), fullscreen: bool, desktop: (i32, i32)) -> View {
    if fullscreen {
        // a borderless window over the whole monitor; the canvas is scaled to fit it
        SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_POPUP | 0x1000_0000) as isize);
        SetWindowPos(hwnd, 0, 0, 0, desktop.0, desktop.1, SWP_FRAMECHANGED | SWP_SHOWWINDOW);
        fit_view(canvas, desktop)
    } else {
        SetWindowLongPtrW(hwnd, GWL_STYLE, (WINDOWED | 0x1000_0000) as isize);
        let mut r = Rect { left: 0, top: 0, right: canvas.0, bottom: canvas.1 };
        AdjustWindowRect(&mut r, WINDOWED, 0);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let (x, y) = (((desktop.0 - w) / 2).max(0), ((desktop.1 - h) / 2).max(0));
        SetWindowPos(hwnd, 0, x, y, w, h, SWP_FRAMECHANGED | SWP_SHOWWINDOW);
        fit_view(canvas, canvas)
    }
}

/// Open the window and run the game until it quits or the window is closed.
pub fn run(it: &mut Interp, entry: &str) -> i32 {
    // the window shows the picture a frame late rather than stalling on the GPU (ORBZ_SYNC_READBACK=1 turns it off)
    orbz_game::scene::set_async_readback(it, std::env::var("ORBZ_SYNC_READBACK").is_err());
    unsafe {
        // real pixels, not the scaled size Windows reports to programs that don't declare themselves
        SetProcessDPIAware();
        let desktop = (GetSystemMetrics(0), GetSystemMetrics(1));
        let ds = orbz_gui::display::display(it);
        ds.0.borrow_mut().desktop = desktop;

        let inst = GetModuleHandleW(std::ptr::null());
        let class = wide("OrbzWindow");
        let wc = WndClassW { style: 0, proc_: wnd_proc, cls_extra: 0, wnd_extra: 0, instance: inst, icon: 0, cursor: 0, background: GetStockObject(BLACK_BRUSH), menu: std::ptr::null(), class_name: class.as_ptr() };
        if RegisterClassW(&wc) == 0 {
            eprintln!("orbz: RegisterClassW failed");
            return 1;
        }
        // the scripts read the saved video mode when they create the canvas
        it.exec_file(entry);
        crate::display::load_prefs(it);
        let mode = ds.0.borrow().current.clone();
        ds.0.borrow_mut().pending = false;
        let mut canvas = orbz_gui::canvas::gui(it).0.borrow().screen;
        let title = wide("Orbz");
        let hwnd = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), WINDOWED, CW_USEDEFAULT, CW_USEDEFAULT, canvas.0, canvas.1, 0, 0, inst, std::ptr::null());
        if hwnd == 0 {
            eprintln!("orbz: CreateWindowExW failed");
            return 1;
        }
        let mut view = apply_window(hwnd, canvas, mode.fullscreen, desktop);
        ShowWindow(hwnd, SW_SHOW);
        {
            // the monitor's refresh rate paces the frames when vertical sync is on (VREFRESH = 116)
            let dc = GetDC(hwnd);
            crate::display::set_refresh_rate(GetDeviceCaps(dc, 116));
            ReleaseDC(hwnd, dc);
        }

        let start = Instant::now();
        let mut fe = Frontend::default();
        let mut surf = orbz_gfx::Surface::new(canvas.0 as usize, canvas.1 as usize);
        let mut presenter = Presenter::new(hwnd);
        let mut cursor_hidden = false;
        let mut cursors: std::collections::HashMap<String, isize> = std::collections::HashMap::new();
        let mut last_cursor = -1isize;
        let renderer = match orbz_game::scene::gpu_description(it) {
            Some(d) => format!("GPU: {}", d.split(',').next().unwrap_or("")),
            None => "software renderer".to_string(),
        };
        let (mut fps_frames, mut fps_since) = (0u32, Instant::now());
        // seconds spent per second: [scene+interface, (unused), colour conversion, present]
        let mut prof = [0f64; 4];
        let perf_log = std::env::var("ORBZ_FPS").is_ok();
        if perf_log {
            torquescript::interp::trace_files(true);
        }
        let mut last_abs = (view.cw / 2, view.ch / 2);
        let mut code = 0;
        'main: loop {
            let frame_start = Instant::now();
            // the scripts changed the video mode (options dialog, alt-enter)
            if ds.0.borrow().pending {
                let m = {
                    let mut d = ds.0.borrow_mut();
                    d.pending = false;
                    d.current.clone()
                };
                canvas = orbz_gui::canvas::gui(it).0.borrow().screen;
                view = apply_window(hwnd, canvas, m.fullscreen, desktop);
                surf = orbz_gfx::Surface::new(canvas.0 as usize, canvas.1 as usize);
                last_abs = (view.cw / 2, view.ch / 2);
            }
            // window messages
            let mut m: Msg = std::mem::zeroed();
            while PeekMessageW(&mut m, 0, 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            let events: Vec<Ev> = QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()));
            let relative = !orbz_gui::canvas::gui(it).0.borrow().cursor_on && GetForegroundWindow() == hwnd;
            // window pixels to canvas pixels
            let to_canvas = |x: i32, y: i32| (((x - view.ox) as i64 * canvas.0 as i64 / view.w as i64) as i32, ((y - view.oy) as i64 * canvas.1 as i64 / view.h as i64) as i32);
            for e in events {
                match e {
                    Ev::Close => {
                        code = 0;
                        break 'main;
                    }
                    Ev::Move(x, y) => {
                        if !relative {
                            let rel = (x - last_abs.0, y - last_abs.1);
                            last_abs = (x, y);
                            fe.mouse_move(it, to_canvas(x, y), rel);
                        }
                    }
                    Ev::Button(b, d) => {
                        // the clock is up to date when the click is handled, not as of the last frame (a shot's power depends on it)
                        it.advance_time(start.elapsed().as_millis() as u64);
                        fe.mouse_button(it, b, d)
                    }
                    Ev::Wheel(d) => fe.wheel(it, d),
                    Ev::Key(vk, d) => {
                        it.advance_time(start.elapsed().as_millis() as u64);
                        fe.key(it, vk, d)
                    }
                    Ev::Char(c) => fe.text(it, c),
                }
            }
            // while the game owns the mouse, read the movement from the cursor and re-centre it
            if relative {
                if !cursor_hidden {
                    ShowCursor(0);
                    cursor_hidden = true;
                }
                let mut p = Point { x: 0, y: 0 };
                GetCursorPos(&mut p);
                ScreenToClient(hwnd, &mut p);
                let rel = (p.x - view.cw / 2, p.y - view.ch / 2);
                if rel != (0, 0) {
                    let (cx, cy) = to_canvas(p.x, p.y);
                    fe.mouse_move(it, (cx, cy), rel);
                    let mut c = Point { x: view.cw / 2, y: view.ch / 2 };
                    ClientToScreen(hwnd, &mut c);
                    SetCursorPos(c.x, c.y);
                }
                last_abs = (view.cw / 2, view.ch / 2);
            } else if cursor_hidden {
                ShowCursor(1);
                cursor_hidden = false;
            }

            netobj::pump(it);
            it.advance_time(start.elapsed().as_millis() as u64);
            orbz_gui::canvas::tick(it);
            if it.quit {
                break;
            }
            if ds.0.borrow().pending {
                continue; // a script just asked for another mode: switch before drawing
            }
            // draw
            let gui = orbz_gui::canvas::gui(it);
            // the pointer is a real Windows cursor: it follows the mouse at the display's pace even when
            // a frame takes long; the pointer is only drawn into the frame if Windows can't make one
            let (hcur, soft) = if gui.0.borrow().cursor_on && !relative {
                match orbz_gui::render::cursor_sprite(it, &gui) {
                    Some((key, img, hot)) => {
                        let h = *cursors.entry(key).or_insert_with(|| make_cursor(&img, hot));
                        (h, h == 0)
                    }
                    None => (0, true),
                }
            } else {
                (0, false)
            };
            gui.0.borrow_mut().soft_cursor = soft;
            CURSOR.with(|c| c.set(hcur));
            if hcur != last_cursor {
                SetCursor(hcur);
                last_cursor = hcur;
            }
            let t_a = Instant::now();
            orbz_gui::render::render(it, &gui, &mut surf);
            orbz_game::tick(it);
            let t_b = Instant::now();
            // the finished picture goes to the presenting thread; the next one is drawn into the buffer it returns
            let pixels = std::mem::take(&mut surf.img.data);
            surf.img.data = presenter.present(pixels, canvas, view);
            // time spent waiting for the presenting thread (it should be ~0: it has a whole frame to finish)
            prof[2] += t_b.elapsed().as_secs_f64();
            prof[0] += (t_b - t_a).as_secs_f64();
            fps_frames += 1;
            if perf_log {
                // a frame that took far longer than the others: say what it did (a hitch is what makes a ball seem to
                // leave the camera behind)
                let whole = frame_start.elapsed();
                let files = torquescript::interp::take_file_trace();
                if whole > Duration::from_millis(45) {
                    eprintln!(
                        "hitch: {:.0} ms at {:.1} s (scripts+interface+3D {:.0}, hand-over to the presenting thread {:.0}); files looked up: {}",
                        whole.as_secs_f64() * 1000.0,
                        start.elapsed().as_secs_f64(),
                        (t_b - frame_start).as_secs_f64() * 1000.0,
                        (Instant::now() - t_b).as_secs_f64() * 1000.0,
                        if files.is_empty() { "none".to_string() } else { files.join(", ") }
                    );
                }
            }
            if fps_since.elapsed() >= Duration::from_secs(1) {
                let n = fps_frames.max(1) as f64;
                let sc = orbz_game::scene::prof_take();
                let ms = |v: f64| v * 1000.0 / n;
                let (convert, present) = presenter.take_times();
                let t = wide(&format!(
                    "Orbz - {} - {} fps | per frame ms: world {:.1}, gpu+readback {:.1}, copy {:.1}, interface+tick {:.1}, waiting for present {:.1}, idle {:.1} | 2nd thread: convert {:.1}, present {:.1}",
                    renderer,
                    fps_frames,
                    ms(sc[0]),
                    ms(sc[1]),
                    ms(sc[2]),
                    ms(prof[0] - sc[0] - sc[1] - sc[2]),
                    ms(prof[2]),
                    ms(prof[1]),
                    ms(convert),
                    ms(present)
                ));
                if perf_log {
                    eprintln!("perf: {}", String::from_utf16_lossy(&t[..t.len().saturating_sub(1)]));
                }
                prof = [0.0; 4];
                SetWindowTextW(hwnd, t.as_ptr());
                fps_frames = 0;
                fps_since = Instant::now();
            }
            // no sleeping: Windows rounds a 1 ms sleep up to a whole timer tick (up to ~15 ms), which alone
            // would cap the frame rate; wait only when a frame came out faster than the display needs
            // (6 ms, or the monitor's refresh period with vertical sync on)
            let period = crate::display::frame_period();
            let spent = frame_start.elapsed();
            if spent < period {
                let t_s = Instant::now();
                while frame_start.elapsed() < period {
                    std::hint::spin_loop();
                }
                prof[1] += t_s.elapsed().as_secs_f64();
            }
        }
        if cursor_hidden {
            ShowCursor(1);
        }
        let t = wide("Orbz");
        SetWindowTextW(hwnd, t.as_ptr());
        DestroyWindow(hwnd);
        code
    }
}
