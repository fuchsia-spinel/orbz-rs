//! An OpenGL context from SDL2 (macOS, and Linux machines without EGL): a hidden window whose context stays current on the
//! creating thread, the renderer draws into its own framebuffer object and never touches the window itself.
//! SDL is opened at run time; without it, or without a display, `create` says why and the caller keeps the software renderer.

use crate::gl::Gl;

pub struct Context {
    pub gl: Gl,
    pub description: String,
}

pub fn create() -> Result<Context, String> {
    let sdl = orbz_sdl::init(orbz_sdl::INIT_VIDEO)?;
    // a legacy 2.1 context accepts the GLSL 1.20 shaders everywhere (on macOS it is the default, and the only one that
    // takes them); a driver that insists on something newer gets the plain default below
    let attempts: [&[(i32, i32)]; 2] = [&[(orbz_sdl::GL_CONTEXT_MAJOR_VERSION, 2), (orbz_sdl::GL_CONTEXT_MINOR_VERSION, 1)], &[]];
    let mut last = String::from("no OpenGL context");
    for attrs in attempts {
        // SAFETY: plain SDL calls with valid arguments, made on the thread that will use the context
        unsafe {
            for (a, v) in attrs {
                (sdl.gl_set_attribute)(*a, *v);
            }
            let title = orbz_sdl::cstr("Orbz GL");
            let win = (sdl.create_window)(title.as_ptr(), 0, 0, 16, 16, orbz_sdl::WINDOW_OPENGL | orbz_sdl::WINDOW_HIDDEN);
            if win.is_null() {
                last = format!("SDL_CreateWindow: {}", sdl.error());
                continue;
            }
            let ctx = (sdl.gl_create_context)(win);
            if ctx.is_null() {
                last = format!("SDL_GL_CreateContext: {}", sdl.error());
                (sdl.destroy_window)(win);
                continue;
            }
            if (sdl.gl_make_current)(win, ctx) != 0 {
                last = format!("SDL_GL_MakeCurrent: {}", sdl.error());
                continue;
            }
            // the window and context live as long as the process
            let loader = |name: &str| orbz_sdl::gl_proc(name);
            let gl = match Gl::load(&loader) {
                Ok(g) => g,
                Err(e) => {
                    last = e;
                    continue;
                }
            };
            return Ok(Context { gl, description: "SDL".to_string() });
        }
    }
    Err(last)
}
