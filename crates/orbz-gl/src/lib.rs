//! OpenGL backend for the Orbz renderer.
//!
//! `orbz-world` records a frame as a [`Batch`](orbz_world::raster::Batch) of camera-space triangles;
//! [`GlRenderer`] draws them on the GPU into an off-screen framebuffer and reads the pixels back, so
//! the 2D GUI compositor (which works on a software surface) can keep drawing the menus and HUD on top.
//! Only OpenGL 2.1 / GLSL 1.20 is required. The context comes from EGL (or, failing that, an SDL2 window's) on Unix and WGL on Windows;
//! when none can be created the caller keeps using the software rasterizer.

mod gl;
mod renderer;

#[cfg(unix)]
mod egl;
#[cfg(unix)]
mod sdlctx;
#[cfg(any(windows, wgl_check))]
#[allow(dead_code)]
mod wgl;

pub use renderer::GlRenderer;

/// Create a hardware renderer, or say why that is not possible on this machine.
pub fn create() -> Result<GlRenderer, String> {
    #[cfg(windows)]
    {
        let c = wgl::create()?;
        return GlRenderer::new(c.gl, c.description);
    }
    #[cfg(all(unix, not(windows)))]
    {
        // EGL needs no window and works on a server; macOS has none, and some Linux setups only have SDL's GLX/Cocoa route
        // ORBZ_GL_CONTEXT=sdl skips EGL (to try the SDL route on a machine that has both)
        let skip_egl = std::env::var("ORBZ_GL_CONTEXT").map_or(false, |v| v.eq_ignore_ascii_case("sdl"));
        let first = if skip_egl { Err("EGL skipped by ORBZ_GL_CONTEXT".to_string()) } else { egl::create() };
        return match first {
            Ok(c) => GlRenderer::new(c.gl, c.description),
            Err(e_egl) => match sdlctx::create() {
                Ok(c) => GlRenderer::new(c.gl, c.description),
                Err(e_sdl) => Err(format!("{}; {}", e_egl, e_sdl)),
            },
        };
    }
    #[cfg(not(any(unix, windows)))]
    {
        Err("no OpenGL context support on this platform".into())
    }
}
