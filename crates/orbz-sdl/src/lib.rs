//! SDL2, opened at run time with `dlopen`: nothing links against it, so the binary builds without SDL's headers or libraries
//! and starts without them (the caller falls back to headless / software / silent). It is the window, input, sound and
//! OpenGL-context layer on macOS and Linux; Windows has its own (`orbz::win`).
//!
//! Only the handful of entry points the game uses are declared, by hand, from SDL 2.0's stable ABI.

#![allow(non_camel_case_types, clippy::missing_safety_doc)]

use std::ffi::{c_char, c_int, c_void};

pub mod keys;

pub type Window = *mut c_void;
pub type Surface = *mut c_void;
pub type Cursor = *mut c_void;
pub type GlContext = *mut c_void;

// ------------------------------------------------------------------------------ constants
pub const INIT_AUDIO: u32 = 0x10;
pub const INIT_VIDEO: u32 = 0x20;
pub const INIT_EVENTS: u32 = 0x4000;

pub const WINDOW_FULLSCREEN_DESKTOP: u32 = 0x1001;
pub const WINDOW_OPENGL: u32 = 0x2;
pub const WINDOW_SHOWN: u32 = 0x4;
pub const WINDOW_HIDDEN: u32 = 0x8;
pub const WINDOWPOS_CENTERED: c_int = 0x2FFF_0000;
pub const WINDOWPOS_UNDEFINED: c_int = 0x1FFF_0000;

pub const RENDERER_ACCELERATED: u32 = 2;
/// bytes R, G, B, A in memory on a little-endian machine, which is how the game's pictures are laid out
pub const PIXELFORMAT_ABGR8888: u32 = 0x1676_2004;
pub const AUDIO_S16SYS: u16 = 0x8010;

pub const GL_RED_SIZE: c_int = 0;
pub const GL_DEPTH_SIZE: c_int = 6;
pub const GL_CONTEXT_MAJOR_VERSION: c_int = 17;
pub const GL_CONTEXT_MINOR_VERSION: c_int = 18;
pub const GL_CONTEXT_PROFILE_MASK: c_int = 21;
pub const GL_CONTEXT_PROFILE_COMPATIBILITY: c_int = 2;

pub const EV_QUIT: u32 = 0x100;
pub const EV_WINDOW: u32 = 0x200;
pub const EV_KEYDOWN: u32 = 0x300;
pub const EV_KEYUP: u32 = 0x301;
pub const EV_TEXTINPUT: u32 = 0x303;
pub const EV_MOUSEMOTION: u32 = 0x400;
pub const EV_MOUSEBUTTONDOWN: u32 = 0x401;
pub const EV_MOUSEBUTTONUP: u32 = 0x402;
pub const EV_MOUSEWHEEL: u32 = 0x403;

/// `SDL_AudioSpec`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AudioSpec {
    pub freq: c_int,
    pub format: u16,
    pub channels: u8,
    pub silence: u8,
    pub samples: u16,
    pub padding: u16,
    pub size: u32,
    pub callback: Option<unsafe extern "C" fn(*mut c_void, *mut u8, c_int)>,
    pub userdata: *mut c_void,
}

/// `SDL_DisplayMode`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DisplayMode {
    pub format: u32,
    pub w: c_int,
    pub h: c_int,
    pub refresh_rate: c_int,
    pub driverdata: *mut c_void,
}

/// The start of `SDL_Surface` (the layout is fixed in SDL 2): enough to reach a window surface's pixels.
#[repr(C)]
pub struct SurfaceRaw {
    pub flags: u32,
    pub format: *mut c_void,
    pub w: c_int,
    pub h: c_int,
    pub pitch: c_int,
    pub pixels: *mut c_void,
}

/// `SDL_Rect`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: c_int,
    pub y: c_int,
    pub w: c_int,
    pub h: c_int,
}

/// `SDL_Event`: a 56-byte union read through the accessors below.
#[repr(C, align(8))]
pub struct Event {
    pub raw: [u8; 56],
}

impl Event {
    pub fn new() -> Event {
        Event { raw: [0; 56] }
    }
    fn u32_at(&self, o: usize) -> u32 {
        u32::from_ne_bytes([self.raw[o], self.raw[o + 1], self.raw[o + 2], self.raw[o + 3]])
    }
    fn i32_at(&self, o: usize) -> i32 {
        self.u32_at(o) as i32
    }
    pub fn kind(&self) -> u32 {
        self.u32_at(0)
    }
    /// `SDL_KeyboardEvent`: the key code (`keysym.sym`)
    pub fn key_sym(&self) -> i32 {
        self.i32_at(20)
    }
    /// `SDL_KeyboardEvent`: non-zero for an auto-repeat
    pub fn key_repeat(&self) -> bool {
        self.raw[13] != 0
    }
    /// `SDL_TextInputEvent`: the typed text (UTF-8)
    pub fn text(&self) -> String {
        let t = &self.raw[12..44];
        let n = t.iter().position(|&b| b == 0).unwrap_or(t.len());
        String::from_utf8_lossy(&t[..n]).into_owned()
    }
    /// `SDL_MouseMotionEvent`: position and movement since the last one
    pub fn motion(&self) -> (i32, i32, i32, i32) {
        (self.i32_at(20), self.i32_at(24), self.i32_at(28), self.i32_at(32))
    }
    /// `SDL_MouseButtonEvent`: (button 1 = left, 2 = middle, 3 = right)
    pub fn button(&self) -> u8 {
        self.raw[16]
    }
    /// `SDL_MouseWheelEvent`: vertical movement in notches (positive away from the user)
    pub fn wheel_y(&self) -> i32 {
        self.i32_at(20)
    }
    /// `SDL_WindowEvent`: the event id
    pub fn window_event(&self) -> u8 {
        self.raw[12]
    }
}

impl Default for Event {
    fn default() -> Self {
        Event::new()
    }
}

// ------------------------------------------------------------------------------ the library
macro_rules! sdl_api {
    ($($field:ident : $name:literal => fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        /// The SDL entry points, resolved by name.
        pub struct Sdl {
            $(pub $field: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }
        impl Sdl {
            fn resolve(lib: *mut c_void) -> Result<Sdl, String> {
                Ok(Sdl {
                    $($field: {
                        let p = sym(lib, $name);
                        if p.is_null() {
                            return Err(format!("the SDL2 library has no {}", $name));
                        }
                        // SAFETY: the symbol is SDL's function of that name; the declared signature is SDL 2's.
                        unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($arg),*) $(-> $ret)?>(p) }
                    },)*
                })
            }
        }
    };
}

sdl_api! {
    init_sub_system: "SDL_InitSubSystem" => fn(u32) -> c_int;
    get_error: "SDL_GetError" => fn() -> *const c_char;
    set_hint: "SDL_SetHint" => fn(*const c_char, *const c_char) -> c_int;
    create_window: "SDL_CreateWindow" => fn(*const c_char, c_int, c_int, c_int, c_int, u32) -> Window;
    destroy_window: "SDL_DestroyWindow" => fn(Window);
    set_window_title: "SDL_SetWindowTitle" => fn(Window, *const c_char);
    set_window_size: "SDL_SetWindowSize" => fn(Window, c_int, c_int);
    set_window_position: "SDL_SetWindowPosition" => fn(Window, c_int, c_int);
    set_window_fullscreen: "SDL_SetWindowFullscreen" => fn(Window, u32) -> c_int;
    get_window_size: "SDL_GetWindowSize" => fn(Window, *mut c_int, *mut c_int);
    raise_window: "SDL_RaiseWindow" => fn(Window);
    get_window_flags: "SDL_GetWindowFlags" => fn(Window) -> u32;
    poll_event: "SDL_PollEvent" => fn(*mut Event) -> c_int;
    get_window_surface: "SDL_GetWindowSurface" => fn(Window) -> Surface;
    update_window_surface: "SDL_UpdateWindowSurface" => fn(Window) -> c_int;
    upper_blit_scaled: "SDL_UpperBlitScaled" => fn(Surface, *const Rect, Surface, *mut Rect) -> c_int;
    fill_rect: "SDL_FillRect" => fn(Surface, *const Rect, u32) -> c_int;
    set_relative_mouse_mode: "SDL_SetRelativeMouseMode" => fn(c_int) -> c_int;
    show_cursor: "SDL_ShowCursor" => fn(c_int) -> c_int;
    set_cursor: "SDL_SetCursor" => fn(Cursor);
    create_color_cursor: "SDL_CreateColorCursor" => fn(Surface, c_int, c_int) -> Cursor;
    create_rgb_surface_with_format_from: "SDL_CreateRGBSurfaceWithFormatFrom" => fn(*mut c_void, c_int, c_int, c_int, c_int, u32) -> Surface;
    free_surface: "SDL_FreeSurface" => fn(Surface);
    get_desktop_display_mode: "SDL_GetDesktopDisplayMode" => fn(c_int, *mut DisplayMode) -> c_int;
    get_window_display_index: "SDL_GetWindowDisplayIndex" => fn(Window) -> c_int;
    start_text_input: "SDL_StartTextInput" => fn();
    gl_set_attribute: "SDL_GL_SetAttribute" => fn(c_int, c_int) -> c_int;
    gl_create_context: "SDL_GL_CreateContext" => fn(Window) -> GlContext;
    gl_make_current: "SDL_GL_MakeCurrent" => fn(Window, GlContext) -> c_int;
    gl_get_proc_address: "SDL_GL_GetProcAddress" => fn(*const c_char) -> *mut c_void;
    open_audio_device: "SDL_OpenAudioDevice" => fn(*const c_char, c_int, *const AudioSpec, *mut AudioSpec, c_int) -> u32;
    close_audio_device: "SDL_CloseAudioDevice" => fn(u32);
    pause_audio_device: "SDL_PauseAudioDevice" => fn(u32, c_int);
}

// ------------------------------------------------------------------------------ dlopen
#[cfg(unix)]
extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(h: *mut c_void, name: *const c_char) -> *mut c_void;
}

fn sym(lib: *mut c_void, name: &str) -> *mut c_void {
    #[cfg(unix)]
    {
        let c = std::ffi::CString::new(name).unwrap();
        // SAFETY: dlsym on a handle from dlopen, NUL-terminated name
        unsafe { dlsym(lib, c.as_ptr()) }
    }
    #[cfg(not(unix))]
    {
        let _ = (lib, name);
        std::ptr::null_mut()
    }
}

/// Where SDL2 may be: the usual names, next to the program (a copy shipped with the game), and the package managers' folders
/// (macOS does not search Homebrew's by itself).
pub fn library_candidates() -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    if let Ok(p) = std::env::var("ORBZ_SDL_LIBRARY") {
        v.push(p);
    }
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let names: &[&str] = if cfg!(target_os = "macos") {
        &["libSDL2-2.0.0.dylib", "libSDL2.dylib"]
    } else {
        &["libSDL2-2.0.so.0", "libSDL2.so", "libSDL2-2.0.so"]
    };
    if let Some(d) = &exe_dir {
        for n in names {
            v.push(d.join(n).to_string_lossy().into_owned());
        }
        if cfg!(target_os = "macos") {
            v.push(d.join("../Frameworks/libSDL2-2.0.0.dylib").to_string_lossy().into_owned());
            v.push(d.join("../Frameworks/SDL2.framework/SDL2").to_string_lossy().into_owned());
        }
    }
    for n in names {
        v.push((*n).to_string());
    }
    if cfg!(target_os = "macos") {
        for d in ["/opt/homebrew/lib", "/usr/local/lib", "/opt/local/lib"] {
            for n in names {
                v.push(format!("{}/{}", d, n));
            }
        }
        v.push("/Library/Frameworks/SDL2.framework/SDL2".into());
    }
    v
}

static SDL: std::sync::OnceLock<Result<Sdl, String>> = std::sync::OnceLock::new();

/// The SDL library, opened on the first call; the error says why it could not be.
pub fn get() -> Result<&'static Sdl, String> {
    SDL.get_or_init(open).as_ref().map_err(|e| e.clone())
}

fn open() -> Result<Sdl, String> {
    #[cfg(unix)]
    {
        let mut tried = Vec::new();
        for n in library_candidates() {
            let c = std::ffi::CString::new(n.clone()).unwrap();
            // SAFETY: dlopen of a NUL-terminated path or library name
            let h = unsafe { dlopen(c.as_ptr(), 2 /* RTLD_NOW */) };
            if !h.is_null() {
                return Sdl::resolve(h);
            }
            tried.push(n);
        }
        Err("SDL2 is not installed (install the SDL2 runtime library: libsdl2 / sdl2)".into())
    }
    #[cfg(not(unix))]
    {
        Err("this platform has its own window layer".into())
    }
}

impl Sdl {
    /// SDL's last error message.
    pub fn error(&self) -> String {
        // SAFETY: SDL_GetError returns a NUL-terminated string owned by SDL
        unsafe {
            let p = (self.get_error)();
            if p.is_null() {
                String::new()
            } else {
                std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        }
    }
}

/// Starts one SDL subsystem (idempotent: SDL counts the calls).
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// SDL's init and device open/close calls are not safe to run on several threads at once (several interpreters in one process, as
/// the tests have, did exactly that and crashed); take this around them.
pub fn serialized() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn init(flags: u32) -> Result<&'static Sdl, String> {
    let s = get()?;
    let _one_at_a_time = serialized();
    // SAFETY: plain SDL call
    if unsafe { (s.init_sub_system)(flags) } != 0 {
        return Err(format!("SDL_Init: {}", s.error()));
    }
    Ok(s)
}

/// A NUL-terminated copy of `s` for SDL.
pub fn cstr(s: &str) -> std::ffi::CString {
    std::ffi::CString::new(s.replace('\0', "")).unwrap()
}

/// Resolves a GL function through SDL (a GL context must be current).
pub fn gl_proc(name: &str) -> *const c_void {
    let Ok(s) = get() else { return std::ptr::null() };
    let c = cstr(name);
    // SAFETY: valid NUL-terminated name
    unsafe { (s.gl_get_proc_address)(c.as_ptr()) as *const c_void }
}
