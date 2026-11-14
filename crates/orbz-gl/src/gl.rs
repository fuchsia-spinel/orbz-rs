//! The OpenGL entry points the renderer needs, loaded by name through the platform's loader.
//! Nothing here links against a GL library: a context creates the loader closure.

#![allow(non_snake_case, non_upper_case_globals, dead_code)]

use std::ffi::c_void;

pub type GLenum = u32;
pub type GLuint = u32;
pub type GLint = i32;
pub type GLsizei = i32;
pub type GLfloat = f32;
pub type GLbitfield = u32;
pub type GLsizeiptr = isize;
pub type GLintptr = isize;
pub type GLchar = std::os::raw::c_char;

pub const COLOR_BUFFER_BIT: GLbitfield = 0x4000;
pub const DEPTH_BUFFER_BIT: GLbitfield = 0x100;
pub const DEPTH_TEST: GLenum = 0x0B71;
pub const BLEND: GLenum = 0x0BE2;
pub const CULL_FACE: GLenum = 0x0B44;
pub const BACK: GLenum = 0x0405;
pub const CW: GLenum = 0x0900;
pub const CCW: GLenum = 0x0901;
pub const LEQUAL: GLenum = 0x0203;
pub const SRC_ALPHA: GLenum = 0x0302;
pub const ONE_MINUS_SRC_ALPHA: GLenum = 0x0303;
pub const ONE: GLenum = 1;
pub const ZERO: GLenum = 0;
pub const FLOAT: GLenum = 0x1406;
pub const UNSIGNED_BYTE: GLenum = 0x1401;
pub const RGBA: GLenum = 0x1908;
pub const RGBA8: GLenum = 0x8058;
pub const TEXTURE_2D: GLenum = 0x0DE1;
pub const TEXTURE0: GLenum = 0x84C0;
pub const TEXTURE_MIN_FILTER: GLenum = 0x2801;
pub const TEXTURE_MAG_FILTER: GLenum = 0x2800;
pub const TEXTURE_WRAP_S: GLenum = 0x2802;
pub const TEXTURE_WRAP_T: GLenum = 0x2803;
pub const TEXTURE_MAX_LEVEL: GLenum = 0x813D;
pub const LINEAR: GLint = 0x2601;
pub const NEAREST: GLint = 0x2600;
pub const LINEAR_MIPMAP_LINEAR: GLint = 0x2703;
pub const REPEAT: GLint = 0x2901;
pub const ARRAY_BUFFER: GLenum = 0x8892;
pub const STREAM_DRAW: GLenum = 0x88E0;
pub const STATIC_DRAW: GLenum = 0x88E4;
pub const PACK_ROW_LENGTH: GLenum = 0x0D02;
pub const STREAM_READ: GLenum = 0x88E1;
pub const PIXEL_PACK_BUFFER: GLenum = 0x88EB;
pub const READ_ONLY: GLenum = 0x88B8;
pub const TRIANGLES: GLenum = 4;
pub const VERTEX_SHADER: GLenum = 0x8B31;
pub const FRAGMENT_SHADER: GLenum = 0x8B30;
pub const COMPILE_STATUS: GLenum = 0x8B81;
pub const LINK_STATUS: GLenum = 0x8B82;
pub const INFO_LOG_LENGTH: GLenum = 0x8B84;
pub const FRAMEBUFFER: GLenum = 0x8D40;
pub const RENDERBUFFER: GLenum = 0x8D41;
pub const COLOR_ATTACHMENT0: GLenum = 0x8CE0;
pub const DEPTH_ATTACHMENT: GLenum = 0x8D00;
pub const DEPTH_COMPONENT24: GLenum = 0x81A6;
pub const FRAMEBUFFER_COMPLETE: GLenum = 0x8CD5;
pub const PACK_ALIGNMENT: GLenum = 0x0D05;
pub const UNPACK_ALIGNMENT: GLenum = 0x0CF5;
pub const VENDOR: GLenum = 0x1F00;
pub const RENDERER: GLenum = 0x1F01;
pub const VERSION: GLenum = 0x1F02;
pub const EXTENSIONS: GLenum = 0x1F03;
pub const MAX_TEXTURE_IMAGE_UNITS: GLenum = 0x8872;

macro_rules! gl_functions {
    ($( $name:ident ( $($arg:ty),* ) $(-> $ret:ty)? ;)*) => {
        /// Function table. A missing mandatory entry makes [`Gl::load`] fail.
        pub struct Gl {
            $( pub $name: unsafe extern "system" fn($($arg),*) $(-> $ret)?, )*
            pub GenVertexArrays: Option<unsafe extern "system" fn(GLsizei, *mut GLuint)>,
            pub BindVertexArray: Option<unsafe extern "system" fn(GLuint)>,
        }
        impl Gl {
            pub fn load(get: &dyn Fn(&str) -> *const c_void) -> Result<Gl, String> {
                Ok(Gl {
                    $( $name: {
                        let mut p = get(concat!("gl", stringify!($name)));
                        if p.is_null() {
                            // drivers of the OpenGL 2 era (and Apple's legacy 2.1 context) export framebuffer objects and
                            // the like only under their extension names
                            p = get(concat!("gl", stringify!($name), "EXT"));
                        }
                        if p.is_null() {
                            p = get(concat!("gl", stringify!($name), "ARB"));
                        }
                        if p.is_null() {
                            return Err(format!("OpenGL entry point gl{} is missing", stringify!($name)));
                        }
                        // SAFETY: the loader returned the address of the named GL function, whose
                        // signature is the one declared here.
                        unsafe { std::mem::transmute::<*const c_void, unsafe extern "system" fn($($arg),*) $(-> $ret)?>(p) }
                    }, )*
                    GenVertexArrays: {
                        let p = get("glGenVertexArrays");
                        // SAFETY: as above
                        if p.is_null() { None } else { Some(unsafe { std::mem::transmute::<*const c_void, unsafe extern "system" fn(GLsizei, *mut GLuint)>(p) }) }
                    },
                    BindVertexArray: {
                        let p = get("glBindVertexArray");
                        // SAFETY: as above
                        if p.is_null() { None } else { Some(unsafe { std::mem::transmute::<*const c_void, unsafe extern "system" fn(GLuint)>(p) }) }
                    },
                })
            }
        }
    };
}

gl_functions! {
    Clear(GLbitfield);
    ClearColor(GLfloat, GLfloat, GLfloat, GLfloat);
    ClearDepth(f64);
    Viewport(GLint, GLint, GLsizei, GLsizei);
    Enable(GLenum);
    Disable(GLenum);
    CullFace(GLenum);
    FrontFace(GLenum);
    DepthFunc(GLenum);
    DepthMask(u8);
    ColorMask(u8, u8, u8, u8);
    BlendFunc(GLenum, GLenum);
    GenTextures(GLsizei, *mut GLuint);
    DeleteTextures(GLsizei, *const GLuint);
    BindTexture(GLenum, GLuint);
    ActiveTexture(GLenum);
    TexImage2D(GLenum, GLint, GLint, GLsizei, GLsizei, GLint, GLenum, GLenum, *const c_void);
    TexParameteri(GLenum, GLenum, GLint);
    PixelStorei(GLenum, GLint);
    GenBuffers(GLsizei, *mut GLuint);
    BindBuffer(GLenum, GLuint);
    BufferData(GLenum, GLsizeiptr, *const c_void, GLenum);
    BufferSubData(GLenum, GLintptr, GLsizeiptr, *const c_void);
    DeleteBuffers(GLsizei, *const GLuint);
    MapBuffer(GLenum, GLenum) -> *mut c_void;
    UnmapBuffer(GLenum) -> u8;
    CreateShader(GLenum) -> GLuint;
    ShaderSource(GLuint, GLsizei, *const *const GLchar, *const GLint);
    CompileShader(GLuint);
    GetShaderiv(GLuint, GLenum, *mut GLint);
    GetShaderInfoLog(GLuint, GLsizei, *mut GLsizei, *mut GLchar);
    CreateProgram() -> GLuint;
    AttachShader(GLuint, GLuint);
    BindAttribLocation(GLuint, GLuint, *const GLchar);
    LinkProgram(GLuint);
    GetProgramiv(GLuint, GLenum, *mut GLint);
    GetProgramInfoLog(GLuint, GLsizei, *mut GLsizei, *mut GLchar);
    UseProgram(GLuint);
    GetUniformLocation(GLuint, *const GLchar) -> GLint;
    Uniform1i(GLint, GLint);
    Uniform1f(GLint, GLfloat);
    Uniform3f(GLint, GLfloat, GLfloat, GLfloat);
    Uniform4f(GLint, GLfloat, GLfloat, GLfloat, GLfloat);
    Uniform4fv(GLint, GLsizei, *const GLfloat);
    EnableVertexAttribArray(GLuint);
    VertexAttribPointer(GLuint, GLint, GLenum, u8, GLsizei, *const c_void);
    DrawArrays(GLenum, GLint, GLsizei);
    GenFramebuffers(GLsizei, *mut GLuint);
    BindFramebuffer(GLenum, GLuint);
    GenRenderbuffers(GLsizei, *mut GLuint);
    DeleteFramebuffers(GLsizei, *const GLuint);
    DeleteRenderbuffers(GLsizei, *const GLuint);
    BindRenderbuffer(GLenum, GLuint);
    RenderbufferStorage(GLenum, GLenum, GLsizei, GLsizei);
    FramebufferRenderbuffer(GLenum, GLenum, GLenum, GLuint);
    CheckFramebufferStatus(GLenum) -> GLenum;
    ReadPixels(GLint, GLint, GLsizei, GLsizei, GLenum, GLenum, *mut c_void);
    GetString(GLenum) -> *const u8;
    GetIntegerv(GLenum, *mut GLint);
    Finish();
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "system" fn dummy() {}

    /// A driver that exports the framebuffer functions only under their extension names still loads.
    #[test]
    fn framebuffer_functions_load_under_their_extension_names() {
        let p = dummy as *const c_void;
        let get = |name: &str| -> *const c_void {
            let fbo = name.contains("Framebuffer") || name.contains("Renderbuffer");
            if fbo {
                if name.ends_with("EXT") { p } else { std::ptr::null() }
            } else {
                p
            }
        };
        assert!(Gl::load(&get).is_ok());
    }

    #[test]
    fn a_missing_function_is_still_an_error() {
        let p = dummy as *const c_void;
        let get = |name: &str| -> *const c_void { if name.starts_with("glDrawArrays") { std::ptr::null() } else { p } };
        let e = Gl::load(&get).err().unwrap();
        assert!(e.contains("DrawArrays"), "{}", e);
    }
}
