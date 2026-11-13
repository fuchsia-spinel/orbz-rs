//! Context creation through WGL (Windows): a hidden helper window carries the pixel format, so
//! the renderer works the same whether the game window is shown or not. The frame is read back and
//! presented by the existing GDI path.

use crate::gl::Gl;
use std::ffi::{c_char, c_void, CString};

type Hwnd = isize;
type Hdc = isize;
type Hglrc = isize;
type Hmodule = isize;

#[repr(C)]
struct PixelFormatDescriptor {
    size: u16,
    version: u16,
    flags: u32,
    pixel_type: u8,
    color_bits: u8,
    red_bits: u8,
    red_shift: u8,
    green_bits: u8,
    green_shift: u8,
    blue_bits: u8,
    blue_shift: u8,
    alpha_bits: u8,
    alpha_shift: u8,
    accum_bits: u8,
    accum_red_bits: u8,
    accum_green_bits: u8,
    accum_blue_bits: u8,
    accum_alpha_bits: u8,
    depth_bits: u8,
    stencil_bits: u8,
    aux_buffers: u8,
    layer_type: u8,
    reserved: u8,
    layer_mask: u32,
    visible_mask: u32,
    damage_mask: u32,
}
const _: () = assert!(std::mem::size_of::<PixelFormatDescriptor>() == 40);

const PFD_DRAW_TO_WINDOW: u32 = 0x4;
const PFD_SUPPORT_OPENGL: u32 = 0x20;
const PFD_DOUBLEBUFFER: u32 = 0x1;
const PFD_TYPE_RGBA: u8 = 0;
const WS_POPUP: u32 = 0x8000_0000;

#[cfg_attr(windows, link(name = "user32"))]
extern "system" {
    fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Hwnd, menu: isize, inst: isize, param: *const c_void) -> Hwnd;
    fn GetDC(h: Hwnd) -> Hdc;
}
#[cfg_attr(windows, link(name = "gdi32"))]
extern "system" {
    fn ChoosePixelFormat(dc: Hdc, pfd: *const PixelFormatDescriptor) -> i32;
    fn SetPixelFormat(dc: Hdc, format: i32, pfd: *const PixelFormatDescriptor) -> i32;
}
#[cfg_attr(windows, link(name = "opengl32"))]
extern "system" {
    fn wglCreateContext(dc: Hdc) -> Hglrc;
    fn wglMakeCurrent(dc: Hdc, rc: Hglrc) -> i32;
    fn wglGetProcAddress(name: *const c_char) -> *const c_void;
}
#[cfg_attr(windows, link(name = "kernel32"))]
extern "system" {
    fn LoadLibraryA(name: *const c_char) -> Hmodule;
    fn GetProcAddress(m: Hmodule, name: *const c_char) -> *const c_void;
}

pub struct Context {
    pub gl: Gl,
    pub description: String,
}

pub fn create() -> Result<Context, String> {
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let title: Vec<u16> = "orbz-gl\0".encode_utf16().collect();
    // SAFETY: Win32 calls with valid, NUL-terminated arguments; handles come from the calls before.
    unsafe {
        let hwnd = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), WS_POPUP, 0, 0, 1, 1, 0, 0, 0, std::ptr::null());
        if hwnd == 0 {
            return Err("cannot create the helper window".into());
        }
        let dc = GetDC(hwnd);
        if dc == 0 {
            return Err("GetDC failed".into());
        }
        let pfd = PixelFormatDescriptor {
            size: 40,
            version: 1,
            flags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
            pixel_type: PFD_TYPE_RGBA,
            color_bits: 32,
            red_bits: 0,
            red_shift: 0,
            green_bits: 0,
            green_shift: 0,
            blue_bits: 0,
            blue_shift: 0,
            alpha_bits: 8,
            alpha_shift: 0,
            accum_bits: 0,
            accum_red_bits: 0,
            accum_green_bits: 0,
            accum_blue_bits: 0,
            accum_alpha_bits: 0,
            depth_bits: 24,
            stencil_bits: 0,
            aux_buffers: 0,
            layer_type: 0,
            reserved: 0,
            layer_mask: 0,
            visible_mask: 0,
            damage_mask: 0,
        };
        let fmt = ChoosePixelFormat(dc, &pfd);
        if fmt == 0 || SetPixelFormat(dc, fmt, &pfd) == 0 {
            return Err("no suitable OpenGL pixel format".into());
        }
        let rc = wglCreateContext(dc);
        if rc == 0 || wglMakeCurrent(dc, rc) == 0 {
            return Err("cannot create an OpenGL context".into());
        }
        let lib = LoadLibraryA(b"opengl32.dll\0".as_ptr() as *const c_char);
        let loader = |name: &str| -> *const c_void {
            let c = CString::new(name).unwrap();
            let p = wglGetProcAddress(c.as_ptr());
            // wglGetProcAddress answers 0, 1, 2, 3 or -1 for the OpenGL 1.1 functions: those live in opengl32.dll
            if (p as usize) <= 3 || (p as isize) == -1 {
                GetProcAddress(lib, c.as_ptr())
            } else {
                p
            }
        };
        let gl = Gl::load(&loader)?;
        Ok(Context { gl, description: "WGL".into() })
    }
}
