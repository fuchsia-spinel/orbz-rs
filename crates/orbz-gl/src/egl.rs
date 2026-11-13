//! Context creation through EGL (Linux and other Unix systems): an off-screen desktop-GL context
//! on a pbuffer, or surfaceless when the driver offers no pbuffers. The libraries are opened at
//! run time, so the binary starts (and falls back to the software renderer) on machines without
//! them.

use crate::gl::Gl;
use std::ffi::{c_char, c_int, c_void, CString};
use std::ptr::null_mut;

extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(h: *mut c_void, name: *const c_char) -> *mut c_void;
}
const RTLD_NOW: c_int = 2;
const RTLD_GLOBAL: c_int = 0x100;

fn open(names: &[&str]) -> *mut c_void {
    for n in names {
        let c = CString::new(*n).unwrap();
        // SAFETY: plain dlopen of a NUL-terminated library name.
        let h = unsafe { dlopen(c.as_ptr(), RTLD_NOW | RTLD_GLOBAL) };
        if !h.is_null() {
            return h;
        }
    }
    null_mut()
}

fn sym(h: *mut c_void, name: &str) -> *mut c_void {
    let c = CString::new(name).unwrap();
    // SAFETY: dlsym on a handle returned by dlopen.
    unsafe { dlsym(h, c.as_ptr()) }
}

type Dpy = *mut c_void;
const EGL_NONE: i32 = 0x3038;
const EGL_SURFACE_TYPE: i32 = 0x3033;
const EGL_PBUFFER_BIT: i32 = 0x1;
const EGL_RENDERABLE_TYPE: i32 = 0x3040;
const EGL_OPENGL_BIT: i32 = 0x8;
const EGL_RED_SIZE: i32 = 0x3024;
const EGL_GREEN_SIZE: i32 = 0x3023;
const EGL_BLUE_SIZE: i32 = 0x3022;
const EGL_OPENGL_API: u32 = 0x30A2;
const EGL_WIDTH: i32 = 0x3057;
const EGL_HEIGHT: i32 = 0x3056;
const EGL_CONTEXT_MAJOR_VERSION: i32 = 0x3098;
const EGL_CONTEXT_MINOR_VERSION: i32 = 0x30FB;
const EGL_PLATFORM_SURFACELESS_MESA: u32 = 0x31DD;

/// A current GL context and its function table.
pub struct Context {
    pub gl: Gl,
    pub description: String,
}

pub fn create() -> Result<Context, String> {
    let egl = open(&["libEGL.so.1", "libEGL.so"]);
    if egl.is_null() {
        return Err("libEGL is not installed".into());
    }
    macro_rules! egl_fn {
        ($name:literal, $t:ty) => {{
            let p = sym(egl, $name);
            if p.is_null() {
                return Err(format!("libEGL has no {}", $name));
            }
            // SAFETY: the symbol is the EGL function of that name with the declared signature.
            unsafe { std::mem::transmute::<*mut c_void, $t>(p) }
        }};
    }
    let get_proc: unsafe extern "C" fn(*const c_char) -> *mut c_void = egl_fn!("eglGetProcAddress", unsafe extern "C" fn(*const c_char) -> *mut c_void);
    let get_display: unsafe extern "C" fn(*mut c_void) -> Dpy = egl_fn!("eglGetDisplay", unsafe extern "C" fn(*mut c_void) -> Dpy);
    let initialize: unsafe extern "C" fn(Dpy, *mut i32, *mut i32) -> u32 = egl_fn!("eglInitialize", unsafe extern "C" fn(Dpy, *mut i32, *mut i32) -> u32);
    let bind_api: unsafe extern "C" fn(u32) -> u32 = egl_fn!("eglBindAPI", unsafe extern "C" fn(u32) -> u32);
    let choose: unsafe extern "C" fn(Dpy, *const i32, *mut *mut c_void, i32, *mut i32) -> u32 = egl_fn!("eglChooseConfig", unsafe extern "C" fn(Dpy, *const i32, *mut *mut c_void, i32, *mut i32) -> u32);
    let create_pbuffer: unsafe extern "C" fn(Dpy, *mut c_void, *const i32) -> *mut c_void = egl_fn!("eglCreatePbufferSurface", unsafe extern "C" fn(Dpy, *mut c_void, *const i32) -> *mut c_void);
    let create_context: unsafe extern "C" fn(Dpy, *mut c_void, *mut c_void, *const i32) -> *mut c_void = egl_fn!("eglCreateContext", unsafe extern "C" fn(Dpy, *mut c_void, *mut c_void, *const i32) -> *mut c_void);
    let make_current: unsafe extern "C" fn(Dpy, *mut c_void, *mut c_void, *mut c_void) -> u32 = egl_fn!("eglMakeCurrent", unsafe extern "C" fn(Dpy, *mut c_void, *mut c_void, *mut c_void) -> u32);

    // a display: the surfaceless platform needs neither X nor a GPU node; else whatever EGL picks
    let mut dpy: Dpy = null_mut();
    // SAFETY: calling EGL entry points with valid arguments.
    unsafe {
        let p = get_proc(b"eglGetPlatformDisplayEXT\0".as_ptr() as *const c_char);
        if !p.is_null() {
            let f: unsafe extern "C" fn(u32, *mut c_void, *const i32) -> Dpy = std::mem::transmute(p);
            let attr = [EGL_NONE];
            dpy = f(EGL_PLATFORM_SURFACELESS_MESA, null_mut(), attr.as_ptr());
        }
    }
    let mut candidates: Vec<Dpy> = Vec::new();
    if !dpy.is_null() {
        candidates.push(dpy);
    }
    // SAFETY: EGL_DEFAULT_DISPLAY is a null native display.
    candidates.push(unsafe { get_display(null_mut()) });

    let mut last = "no EGL display".to_string();
    for dpy in candidates {
        if dpy.is_null() {
            continue;
        }
        let (mut maj, mut min) = (0, 0);
        // SAFETY: all pointers are valid for the calls; EGL objects come from the calls before.
        unsafe {
            if initialize(dpy, &mut maj, &mut min) == 0 {
                last = "eglInitialize failed".into();
                continue;
            }
            if bind_api(EGL_OPENGL_API) == 0 {
                last = "EGL has no desktop OpenGL".into();
                continue;
            }
            let attr = [EGL_SURFACE_TYPE, EGL_PBUFFER_BIT, EGL_RENDERABLE_TYPE, EGL_OPENGL_BIT, EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8, EGL_NONE];
            let mut cfg: *mut c_void = null_mut();
            let mut n = 0;
            let have_cfg = choose(dpy, attr.as_ptr(), &mut cfg, 1, &mut n) != 0 && n > 0;
            if !have_cfg {
                last = "no EGL configuration with desktop OpenGL".into();
                continue;
            }
            // a legacy (2.1) context accepts the GLSL 1.20 shaders on every driver; fall back to the default
            let mut ctx = null_mut();
            for attrs in [vec![EGL_CONTEXT_MAJOR_VERSION, 2, EGL_CONTEXT_MINOR_VERSION, 1, EGL_NONE], vec![EGL_NONE]] {
                ctx = create_context(dpy, cfg, null_mut(), attrs.as_ptr());
                if !ctx.is_null() {
                    break;
                }
            }
            if ctx.is_null() {
                last = "eglCreateContext failed".into();
                continue;
            }
            let pb = [EGL_WIDTH, 16, EGL_HEIGHT, 16, EGL_NONE];
            let surf = create_pbuffer(dpy, cfg, pb.as_ptr());
            let ok = (!surf.is_null() && make_current(dpy, surf, surf, ctx) != 0) || make_current(dpy, null_mut(), null_mut(), ctx) != 0;
            if !ok {
                last = "eglMakeCurrent failed".into();
                continue;
            }
        }
        let gl_lib = open(&["libOpenGL.so.0", "libGL.so.1"]);
        let loader = |name: &str| -> *const c_void {
            let c = CString::new(name).unwrap();
            // SAFETY: valid NUL-terminated name.
            let mut p = unsafe { get_proc(c.as_ptr()) } as *const c_void;
            if p.is_null() && !gl_lib.is_null() {
                p = sym(gl_lib, name) as *const c_void;
            }
            p
        };
        let gl = Gl::load(&loader)?;
        return Ok(Context { gl, description: format!("EGL {}.{}", maj, min) });
    }
    Err(last)
}
