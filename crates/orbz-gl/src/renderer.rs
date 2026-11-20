use crate::gl::*;
use orbz_world::raster::*;
use orbz_world::terrain::Terrain;
use std::collections::HashMap;
use std::ffi::{c_void, CString};

const VERT: &str = "#version 120
attribute vec3 a_pos;
attribute vec2 a_uv;
attribute vec2 a_uv2;
attribute vec3 a_l;
uniform vec4 u_proj;
varying vec2 v_uv;
varying vec2 v_uv2;
varying vec3 v_l;
varying float v_z;
varying vec3 v_p;
void main() {
    v_p = a_pos;
    gl_Position = vec4(a_pos.x * u_proj.x, -a_pos.z * u_proj.y, u_proj.z * a_pos.y + u_proj.w, a_pos.y);
    v_uv = a_uv;
    v_uv2 = a_uv2;
    v_l = a_l;
    v_z = a_pos.y;
}
";

/// The vertex shader for retained meshes: positions are in the mesh's own space and become view space here, from the
/// camera and the object's placement. Rows of `u_m`: the rotation with the translation in w, then the scale and a flag
/// (w): lit objects carry their vertex normal in `a_l` and are lit with the frame's light, world-space geometry
/// carries its light.
const VERT_RETAINED: &str = "#version 120
attribute vec3 a_pos;
attribute vec2 a_uv;
attribute vec2 a_uv2;
attribute vec3 a_l;
uniform vec4 u_proj;
uniform vec3 u_cam;
uniform vec3 u_right;
uniform vec3 u_fwd;
uniform vec3 u_up;
uniform vec4 u_m[4];
uniform vec3 u_ldir;
uniform vec3 u_lcol;
uniform vec3 u_lamb;
varying vec2 v_uv;
varying vec2 v_uv2;
varying vec3 v_l;
varying float v_z;
varying vec3 v_p;
void main() {
    vec3 q = a_pos * u_m[3].xyz;
    vec3 w = vec3(dot(u_m[0].xyz, q) + u_m[0].w, dot(u_m[1].xyz, q) + u_m[1].w, dot(u_m[2].xyz, q) + u_m[2].w);
    vec3 d = w - u_cam;
    vec3 p = vec3(dot(d, u_right), dot(d, u_fwd), dot(d, u_up));
    gl_Position = vec4(p.x * u_proj.x, -p.z * u_proj.y, u_proj.z * p.y + u_proj.w, p.y);
    v_uv = a_uv;
    v_uv2 = a_uv2;
    if (u_m[3].w > 0.5) {
        vec3 n = normalize(vec3(dot(u_m[0].xyz, a_l), dot(u_m[1].xyz, a_l), dot(u_m[2].xyz, a_l)));
        float k = max(dot(-u_ldir, n), 0.0);
        v_l = min(u_lamb + u_lcol * (k * 0.8), vec3(1.0));
    } else {
        v_l = a_l;
    }
    v_z = p.y;
    v_p = p;
}
";

/// Shared tail of the fragment shaders: alpha test, vertex light, fog, output alpha.
const FINISH: &str = "
uniform int u_mode;      // 0 opaque, 1 cutout, 2 alpha, 3 additive, 4 constant alpha, 5 alpha * constant, 6 additive * constant, 7 cloud (alpha * constant * vertex light, unlit), 8 water (constant * per-vertex opacity from uv2.x)
uniform float u_alpha;
uniform vec4 u_fog;      // near, far, enabled
uniform vec3 u_fogc;
uniform vec4 u_lp[4];    // lamps in view space: position, radius
uniform vec4 u_lc[4];    // lamps: the colour they add
uniform int u_nl;        // lamps in use
varying vec2 v_uv;
varying vec2 v_uv2;
varying vec3 v_l;
varying float v_z;
varying vec3 v_p;
vec4 finish(vec3 texel, float a) {
    if (u_mode == 1 && a < 0.5) discard;
    if ((u_mode == 2 || u_mode == 3) && a < 0.002) discard;
    if (u_mode == 8) {
        a = u_alpha * v_uv2.x;
        if (a < 0.002) discard;
    }
    if (u_mode == 7) {
        a *= u_alpha * v_l.r;
        if (a < 0.002) discard;
        return vec4(texel, a);
    }
    if (u_mode >= 5 && u_mode < 8) a *= u_alpha;
    if (u_mode >= 5 && u_mode < 8 && a < 0.002) discard;
    vec3 lit = v_l;
    if (u_mode <= 2) {
        // lamps add light to the surfaces within their reach (the same falloff as the software renderer)
        for (int i = 0; i < 4; i++) {
            if (i < u_nl) {
                float t = clamp(1.0 - distance(v_p, u_lp[i].xyz) / u_lp[i].w, 0.0, 1.0);
                lit += u_lc[i].rgb * (t * t * (3.0 - 2.0 * t));
            }
        }
    }
    lit = min(lit, max(v_l, vec3(1.0)));
    vec3 rgb = texel * lit;
    if (u_fog.z > 0.5) {
        float t = clamp((v_z - u_fog.x) / (u_fog.y - u_fog.x), 0.0, 1.0);
        float k = 1.0 - (1.0 - t) * (1.0 - t);
        // light that is added to the picture fades out in the haze instead of turning into the haze colour
        rgb = (u_mode == 3 || u_mode == 6) ? rgb * (1.0 - k) : mix(rgb, u_fogc, k);
    }
    return vec4(rgb, u_mode == 0 || u_mode == 1 ? 1.0 : (u_mode == 4 ? u_alpha : a));
}
";

const FRAG_TEX: &str = "
uniform sampler2D u_tex;
void main() {
    vec4 t = texture2D(u_tex, v_uv);
    gl_FragColor = finish(t.rgb, t.a);
}
";

/// The terrain material blend of the software shader: bilinear alpha maps pick the weight of each
/// of up to eight tiled materials; the first material always has at least 1/255.
const FRAG_TERRAIN: &str = "
uniform sampler2D u_t0;
uniform sampler2D u_t1;
uniform sampler2D u_t2;
uniform sampler2D u_t3;
uniform sampler2D u_t4;
uniform sampler2D u_t5;
uniform sampler2D u_t6;
uniform sampler2D u_t7;
uniform sampler2D u_a0;
uniform sampler2D u_a1;
uniform int u_n;
void main() {
    vec2 ac = (v_uv2 + 0.5) / 256.0;
    vec4 a0 = texture2D(u_a0, ac);
    vec4 a1 = texture2D(u_a1, ac);
    vec3 acc = texture2D(u_t0, v_uv).rgb * max(a0.x, 1.0 / 255.0);
    float tot = max(a0.x, 1.0 / 255.0);
    if (u_n > 1) { acc += texture2D(u_t1, v_uv).rgb * a0.y; tot += a0.y; }
    if (u_n > 2) { acc += texture2D(u_t2, v_uv).rgb * a0.z; tot += a0.z; }
    if (u_n > 3) { acc += texture2D(u_t3, v_uv).rgb * a0.w; tot += a0.w; }
    if (u_n > 4) { acc += texture2D(u_t4, v_uv).rgb * a1.x; tot += a1.x; }
    if (u_n > 5) { acc += texture2D(u_t5, v_uv).rgb * a1.y; tot += a1.y; }
    if (u_n > 6) { acc += texture2D(u_t6, v_uv).rgb * a1.z; tot += a1.z; }
    if (u_n > 7) { acc += texture2D(u_t7, v_uv).rgb * a1.w; tot += a1.w; }
    gl_FragColor = finish(acc / tot, 1.0);
}
";

struct Prog {
    id: GLuint,
    proj: GLint,
    mode: GLint,
    alpha: GLint,
    fog: GLint,
    fogc: GLint,
    n: GLint,
    /// retained-mesh uniforms (-1 in the other programs)
    cam: GLint,
    basis: [GLint; 3],
    model: GLint,
    light: [GLint; 3],
    /// lamps: view-space positions and radii, colours, how many
    lamp: [GLint; 3],
    /// sampler uniforms: texture, or t0..t7 then a0, a1 for the terrain
    samplers: Vec<GLint>,
}

/// A vertex buffer that retained meshes are appended to.
struct Arena {
    vbo: GLuint,
    cap: usize,
    used: usize,
    /// vertices of meshes still alive; the buffer is freed when it reaches zero
    live: usize,
}

#[derive(Clone, Copy)]
struct Placed {
    arena: usize,
    first: i32,
    count: i32,
}

/// Vertices per arena (a mesh larger than that gets an arena of its own).
const ARENA_VERTS: usize = 1 << 17;

struct Fbo {
    w: usize,
    h: usize,
    fb: GLuint,
    color: GLuint,
    depth: GLuint,
}

/// A run of consecutive triangles that share a texture (or terrain block) and a blend mode.
struct Run {
    first_tri: usize,
    start: i32,
    count: i32,
    mode: i32,
    alpha: f32,
}

pub struct GlRenderer {
    gl: Gl,
    desc: String,
    tex_prog: Prog,
    terrain_prog: Prog,
    /// the same fragment shaders behind the retained-mesh vertex shader
    rtex_prog: Prog,
    rterrain_prog: Prog,
    vbo: GLuint,
    /// retained meshes: big vertex buffers ("arenas") that meshes are placed in once, and where each mesh went
    arenas: Vec<Option<Arena>>,
    placed: HashMap<u64, Placed>,
    textures: HashMap<u64, GLuint>,
    terrains: HashMap<u64, [GLuint; 2]>,
    white: GLuint,
    fbos: Vec<Fbo>,
    verts: Vec<f32>,
    /// asynchronous readback: two pixel-pack buffers used alternately, so the GPU finishes a frame while
    /// the CPU already works on the next one (the picture arrives one frame late)
    async_read: bool,
    /// pixel-pack buffers are available (OpenGL 2.1, or the ARB/EXT extension)
    pbo_ok: bool,
    pbos: [GLuint; 2],
    pbo_dims: (usize, usize),
    pbo_next: usize,
    pbo_ready: bool,
    /// seconds spent issuing draw calls this frame (ORBZ_GLPROF)
    issue_secs: f64,
    /// the texture bound to each unit (0: unknown)
    bound: [GLuint; 10],
    /// this frame's lamps in view space
    lamps: Vec<Lamp>,
}

const FLOATS: usize = 10;

/// Hands the frame's lamps to a program: view-space position and radius, colour, and how many.
///
/// # Safety
/// The GL context must be current and the program in use.
unsafe fn upload_lamps(gl: &Gl, loc: [GLint; 3], lamps: &[Lamp]) {
    let n = lamps.len().min(MAX_LAMPS);
    let (mut pr, mut col) = ([0f32; 16], [0f32; 16]);
    for (i, l) in lamps.iter().take(n).enumerate() {
        pr[i * 4..i * 4 + 4].copy_from_slice(&[l.p.x, l.p.y, l.p.z, l.r.max(0.01)]);
        col[i * 4..i * 4 + 4].copy_from_slice(&[l.col[0], l.col[1], l.col[2], 0.0]);
    }
    (gl.Uniform1i)(loc[2], n as GLint);
    if n > 0 {
        (gl.Uniform4fv)(loc[0], MAX_LAMPS as GLsizei, pr.as_ptr());
        (gl.Uniform4fv)(loc[1], MAX_LAMPS as GLsizei, col.as_ptr());
    }
}

fn cstr(s: &str) -> CString {
    CString::new(s).unwrap()
}

impl GlRenderer {
    pub fn new(gl: Gl, context: String) -> Result<GlRenderer, String> {
        // SAFETY: a GL context is current on this thread (the caller just created it).
        unsafe {
            let s = |e| {
                let p = (gl.GetString)(e);
                if p.is_null() {
                    String::new()
                } else {
                    std::ffi::CStr::from_ptr(p as *const _).to_string_lossy().to_string()
                }
            };
            let desc = format!("{} / {} ({}, {})", s(RENDERER), s(VERSION), s(VENDOR), context);
            let mut units = 0;
            (gl.GetIntegerv)(MAX_TEXTURE_IMAGE_UNITS, &mut units);
            if units < 10 {
                return Err(format!("only {} texture units", units));
            }
            let tex_prog = link(&gl, VERT, &format!("{}{}", FINISH, FRAG_TEX), &["u_tex"])?;
            let names = ["u_t0", "u_t1", "u_t2", "u_t3", "u_t4", "u_t5", "u_t6", "u_t7", "u_a0", "u_a1"];
            let terrain_prog = link(&gl, VERT, &format!("{}{}", FINISH, FRAG_TERRAIN), &names)?;
            let rtex_prog = link(&gl, VERT_RETAINED, &format!("{}{}", FINISH, FRAG_TEX), &["u_tex"])?;
            let rterrain_prog = link(&gl, VERT_RETAINED, &format!("{}{}", FINISH, FRAG_TERRAIN), &names)?;
            let mut vbo = 0;
            (gl.GenBuffers)(1, &mut vbo);
            if let (Some(gen), Some(bind)) = (gl.GenVertexArrays, gl.BindVertexArray) {
                // a core-profile context insists on a vertex array object
                let mut vao = 0;
                gen(1, &mut vao);
                bind(vao);
            }
            let pbo_ok = has_pixel_buffers(&s(VERSION), &s(EXTENSIONS));
            let mut r = GlRenderer { gl, desc, tex_prog, terrain_prog, rtex_prog, rterrain_prog, vbo, arenas: Vec::new(), placed: HashMap::new(), textures: HashMap::new(), terrains: HashMap::new(), white: 0, fbos: Vec::new(), verts: Vec::new(), async_read: false, pbo_ok, pbos: [0; 2], pbo_dims: (0, 0), pbo_next: 0, pbo_ready: false, issue_secs: 0.0, bound: [0; 10], lamps: Vec::new() };
            let white = Texture::solid([255, 255, 255, 255]);
            r.white = r.upload_texture(&white);
            Ok(r)
        }
    }

    unsafe fn upload_texture(&self, t: &Texture) -> GLuint {
        let gl = &self.gl;
        let mut id = 0;
        (gl.GenTextures)(1, &mut id);
        (gl.BindTexture)(TEXTURE_2D, id);
        (gl.PixelStorei)(UNPACK_ALIGNMENT, 1);
        for (level, m) in t.mips.iter().enumerate() {
            (gl.TexImage2D)(TEXTURE_2D, level as GLint, RGBA8 as GLint, m.w as GLsizei, m.h as GLsizei, 0, RGBA, UNSIGNED_BYTE, m.data.as_ptr() as *const c_void);
        }
        (gl.TexParameteri)(TEXTURE_2D, TEXTURE_MAX_LEVEL, t.mips.len() as GLint - 1);
        (gl.TexParameteri)(TEXTURE_2D, TEXTURE_MIN_FILTER, if t.mips.len() > 1 { LINEAR_MIPMAP_LINEAR } else { LINEAR });
        (gl.TexParameteri)(TEXTURE_2D, TEXTURE_MAG_FILTER, LINEAR);
        (gl.TexParameteri)(TEXTURE_2D, TEXTURE_WRAP_S, REPEAT);
        (gl.TexParameteri)(TEXTURE_2D, TEXTURE_WRAP_T, REPEAT);
        id
    }

    fn texture(&mut self, t: &Texture) -> GLuint {
        if let Some(id) = self.textures.get(&t.id) {
            return *id;
        }
        if self.textures.len() > 3000 {
            // a long session with many missions: start over rather than grow without bound
            let ids: Vec<GLuint> = self.textures.drain().map(|(_, v)| v).collect();
            // SAFETY: deleting texture names this renderer created
            unsafe { (self.gl.DeleteTextures)(ids.len() as GLsizei, ids.as_ptr()) };
            self.bound = [0; 10];
        }
        // SAFETY: the context is current
        let id = unsafe { self.upload_texture(t) };
        self.bound = [0; 10]; // the upload bound it to whatever unit was active
        if std::env::var("ORBZ_GLPROF").is_ok() {
            eprintln!("gl: uploaded texture {} ({} mips, {}x{})", t.id, t.mips.len(), t.mips[0].w, t.mips[0].h);
        }
        self.textures.insert(t.id, id);
        id
    }

    fn terrain_maps(&mut self, t: &Terrain) -> [GLuint; 2] {
        if let Some(m) = self.terrains.get(&t.id) {
            return *m;
        }
        let n = t.packed.len();
        let mut data = [vec![0u8; n * 4], vec![0u8; n * 4]];
        for (i, p) in t.packed.iter().enumerate() {
            data[0][i * 4..i * 4 + 4].copy_from_slice(&p[0..4]);
            data[1][i * 4..i * 4 + 4].copy_from_slice(&p[4..8]);
        }
        let mut ids = [0; 2];
        // SAFETY: the context is current; the pixel data outlives the calls
        unsafe {
            let gl = &self.gl;
            for k in 0..2 {
                (gl.GenTextures)(1, &mut ids[k]);
                (gl.BindTexture)(TEXTURE_2D, ids[k]);
                (gl.PixelStorei)(UNPACK_ALIGNMENT, 1);
                (gl.TexImage2D)(TEXTURE_2D, 0, RGBA8 as GLint, 256, 256, 0, RGBA, UNSIGNED_BYTE, data[k].as_ptr() as *const c_void);
                (gl.TexParameteri)(TEXTURE_2D, TEXTURE_MAX_LEVEL, 0);
                (gl.TexParameteri)(TEXTURE_2D, TEXTURE_MIN_FILTER, LINEAR);
                (gl.TexParameteri)(TEXTURE_2D, TEXTURE_MAG_FILTER, LINEAR);
                (gl.TexParameteri)(TEXTURE_2D, TEXTURE_WRAP_S, REPEAT);
                (gl.TexParameteri)(TEXTURE_2D, TEXTURE_WRAP_T, REPEAT);
            }
        }
        self.terrains.insert(t.id, ids);
        self.bound = [0; 10];
        ids
    }

    fn fbo(&mut self, w: usize, h: usize) -> Result<usize, String> {
        if let Some(i) = self.fbos.iter().position(|f| f.w == w && f.h == h) {
            return Ok(i);
        }
        if self.fbos.len() >= 4 {
            let f = self.fbos.remove(0);
            // SAFETY: names this renderer created, no longer bound
            unsafe {
                (self.gl.DeleteFramebuffers)(1, &f.fb);
                (self.gl.DeleteRenderbuffers)(2, [f.color, f.depth].as_ptr());
            }
        }
        // SAFETY: the context is current
        unsafe {
            let gl = &self.gl;
            let (mut fb, mut rb) = (0, [0; 2]);
            (gl.GenFramebuffers)(1, &mut fb);
            (gl.GenRenderbuffers)(2, rb.as_mut_ptr());
            (gl.BindRenderbuffer)(RENDERBUFFER, rb[0]);
            (gl.RenderbufferStorage)(RENDERBUFFER, RGBA8, w as GLsizei, h as GLsizei);
            (gl.BindRenderbuffer)(RENDERBUFFER, rb[1]);
            (gl.RenderbufferStorage)(RENDERBUFFER, DEPTH_COMPONENT24, w as GLsizei, h as GLsizei);
            (gl.BindFramebuffer)(FRAMEBUFFER, fb);
            (gl.FramebufferRenderbuffer)(FRAMEBUFFER, COLOR_ATTACHMENT0, RENDERBUFFER, rb[0]);
            (gl.FramebufferRenderbuffer)(FRAMEBUFFER, DEPTH_ATTACHMENT, RENDERBUFFER, rb[1]);
            let st = (gl.CheckFramebufferStatus)(FRAMEBUFFER);
            if st != FRAMEBUFFER_COMPLETE {
                return Err(format!("framebuffer incomplete (0x{:x}) at {}x{}", st, w, h));
            }
            self.fbos.push(Fbo { w, h, fb, color: rb[0], depth: rb[1] });
        }
        Ok(self.fbos.len() - 1)
    }

    /// Upload `verts` and draw the runs.
    fn draw_runs(&mut self, tris: &[GpuTri], runs: &[Run], proj: [f32; 4], fog: Option<Fog>) {
        if runs.is_empty() {
            return;
        }
        let t_issue = std::time::Instant::now();
        // SAFETY: the context is current; all names were created by this renderer
        unsafe {
            let gl = &self.gl;
            (gl.BindBuffer)(ARRAY_BUFFER, self.vbo);
            (gl.BufferData)(ARRAY_BUFFER, (self.verts.len() * 4) as GLsizeiptr, self.verts.as_ptr() as *const c_void, STREAM_DRAW);
            let stride = (FLOATS * 4) as GLsizei;
            for (loc, n, off) in [(0u32, 3, 0usize), (1, 2, 3), (2, 2, 5), (3, 3, 7)] {
                (gl.EnableVertexAttribArray)(loc);
                (gl.VertexAttribPointer)(loc, n, FLOAT, 0, stride, (off * 4) as *const c_void);
            }
        }
        // Each draw call changes only what differs from the one before: the program, its constants, the textures that
        // are not already bound to their unit, the mode. (The unit of a sampler never changes, so it is set with the
        // program.)
        let mut current: Option<GLuint> = None;
        let mut cur_mode: Option<i32> = None;
        let mut cur_alpha: Option<u32> = None;
        let mut cur_n: Option<GLint> = None;
        for run in runs {
            let src = tris[run.first_tri].shader.gpu();
            // pick the program and gather the textures
            let terrain = matches!(src, GpuSrc::Terrain(..));
            let (pid, proj_loc, mode_loc, alpha_loc, fog_loc, fogc_loc, n_loc) = {
                let p = if terrain { &self.terrain_prog } else { &self.tex_prog };
                (p.id, p.proj, p.mode, p.alpha, p.fog, p.fogc, p.n)
            };
            let mut units = [0 as GLuint; 10];
            let mut nunits = 0usize;
            let mut terrain_n: GLint = 0;
            match src {
                GpuSrc::Tex(t) => {
                    units[0] = self.texture(t);
                    nunits = 1;
                }
                GpuSrc::Terrain(t, mats) => {
                    let n = mats.len().min(t.alphas.len()).min(8);
                    terrain_n = n as GLint;
                    for i in 0..8 {
                        units[i] = if i < n { self.texture(mats[i]) } else { self.white };
                    }
                    let maps = self.terrain_maps(t);
                    units[8] = maps[0];
                    units[9] = maps[1];
                    nunits = 10;
                }
                GpuSrc::None => continue,
            }
            // SAFETY: the context is current; all names were created by this renderer
            unsafe {
                let gl = &self.gl;
                if current != Some(pid) {
                    (gl.UseProgram)(pid);
                    (gl.Uniform4f)(proj_loc, proj[0], proj[1], proj[2], proj[3]);
                    match fog {
                        Some(f) => {
                            (gl.Uniform4f)(fog_loc, f.near, f.far, 1.0, 0.0);
                            (gl.Uniform3f)(fogc_loc, f.color[0], f.color[1], f.color[2]);
                        }
                        None => {
                            (gl.Uniform4f)(fog_loc, 0.0, 1.0, 0.0, 0.0);
                            (gl.Uniform3f)(fogc_loc, 0.0, 0.0, 0.0);
                        }
                    }
                    let p = if terrain { &self.terrain_prog } else { &self.tex_prog };
                    upload_lamps(gl, p.lamp, &self.lamps);
                    for (i, loc) in p.samplers.iter().enumerate() {
                        (gl.Uniform1i)(*loc, i as GLint);
                    }
                    current = Some(pid);
                    cur_mode = None;
                    cur_alpha = None;
                    cur_n = None;
                }
                for (i, tex) in units[..nunits].iter().enumerate() {
                    if self.bound[i] != *tex {
                        (gl.ActiveTexture)(TEXTURE0 + i as GLenum);
                        (gl.BindTexture)(TEXTURE_2D, *tex);
                        self.bound[i] = *tex;
                    }
                }
                if terrain && cur_n != Some(terrain_n) {
                    (gl.Uniform1i)(n_loc, terrain_n);
                    cur_n = Some(terrain_n);
                }
                if cur_mode != Some(run.mode) {
                    (gl.Uniform1i)(mode_loc, run.mode);
                    cur_mode = Some(run.mode);
                }
                if cur_alpha != Some(run.alpha.to_bits()) {
                    (gl.Uniform1f)(alpha_loc, run.alpha);
                    cur_alpha = Some(run.alpha.to_bits());
                }
                (gl.DrawArrays)(TRIANGLES, run.start, run.count);
            }
        }
        self.issue_secs += t_issue.elapsed().as_secs_f64();
    }

    /// Free what was uploaded for meshes that no longer exist.
    fn free_dead_meshes(&mut self) {
        for id in orbz_world::raster::take_dead_meshes() {
            let Some(pl) = self.placed.remove(&id) else { continue };
            if let Some(Some(a)) = self.arenas.get_mut(pl.arena) {
                a.live = a.live.saturating_sub(pl.count as usize);
                if a.live == 0 {
                    let vbo = a.vbo;
                    self.arenas[pl.arena] = None;
                    // SAFETY: a buffer this renderer created, nothing refers to it any more
                    unsafe { (self.gl.DeleteBuffers)(1, &vbo) };
                }
            }
        }
    }

    /// Where `mesh` is in the vertex buffers; uploads it the first time.
    fn place(&mut self, mesh: &StaticMesh) -> Placed {
        if let Some(p) = self.placed.get(&mesh.id) {
            return *p;
        }
        let n = mesh.verts.len();
        let mut data: Vec<f32> = Vec::with_capacity(n * FLOATS);
        for v in &mesh.verts {
            data.extend_from_slice(&[v.p.x, v.p.y, v.p.z, v.u, v.v, v.u2, v.v2, v.l[0], v.l[1], v.l[2]]);
        }
        // the newest arena with room, else a new one
        let found = self.arenas.iter().rposition(|a| matches!(a, Some(a) if a.cap - a.used >= n));
        // SAFETY: the context is current; the data outlives the calls
        unsafe {
            let gl = &self.gl;
            let ai = match found {
                Some(i) => i,
                None => {
                    let cap = ARENA_VERTS.max(n);
                    let mut vbo = 0;
                    (gl.GenBuffers)(1, &mut vbo);
                    (gl.BindBuffer)(ARRAY_BUFFER, vbo);
                    (gl.BufferData)(ARRAY_BUFFER, (cap * FLOATS * 4) as GLsizeiptr, std::ptr::null(), STATIC_DRAW);
                    let arena = Some(Arena { vbo, cap, used: 0, live: 0 });
                    match self.arenas.iter().position(|a| a.is_none()) {
                        Some(i) => {
                            self.arenas[i] = arena;
                            i
                        }
                        None => {
                            self.arenas.push(arena);
                            self.arenas.len() - 1
                        }
                    }
                }
            };
            let a = self.arenas[ai].as_mut().unwrap();
            (gl.BindBuffer)(ARRAY_BUFFER, a.vbo);
            (gl.BufferSubData)(ARRAY_BUFFER, (a.used * FLOATS * 4) as GLintptr, (n * FLOATS * 4) as GLsizeiptr, data.as_ptr() as *const c_void);
            let p = Placed { arena: ai, first: a.used as i32, count: n as i32 };
            a.used += n;
            a.live += n;
            self.placed.insert(mesh.id, p);
            p
        }
    }

    /// Draws the retained meshes of the frame (opaque and alpha-tested): each from its buffer, placed by the camera and
    /// the object's transform in the vertex shader. Returns (meshes drawn, triangles).
    fn draw_retained(&mut self, b: &Batch, proj: [f32; 4], additive: bool) -> (usize, usize) {
        let items = b.retained();
        let mut order: Vec<usize> = (0..items.len()).filter(|&i| matches!(items[i].blend, Blend::AdditiveK(_)) == additive).collect();
        if order.is_empty() {
            return (0, 0);
        }
        let t_issue = std::time::Instant::now();
        // opaque geometry does not depend on order: group by texture so a texture is bound once (stable, so the
        // terrain keeps its nearest-first order)
        order.sort_by_cached_key(|&i| {
            let (kind, tex) = match items[i].shader.gpu() {
                GpuSrc::Tex(t) => (0u8, t.id),
                GpuSrc::Terrain(t, _) => (1, t.id),
                GpuSrc::None => (2, 0),
            };
            let (mode, alpha) = mode_of(items[i].blend);
            (kind, tex, mode, alpha.to_bits(), items[i].facing as u8)
        });
        let (right, fwd, up) = b.basis();
        let cam = b.cam.xf.p;
        let light = b.light;
        let identity: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0];
        let (mut current, mut cur_mode, mut cur_n): (Option<GLuint>, Option<i32>, Option<GLint>) = (None, None, None);
        let mut cur_alpha: Option<u32> = None;
        let mut cur_model: Option<[f32; 16]> = None;
        let mut cur_arena: Option<GLuint> = None;
        let mut cur_facing = Facing::Both;
        let (mut drawn, mut tris) = (0usize, 0usize);
        // SAFETY: the context is current
        unsafe {
            for loc in 0..4u32 {
                (self.gl.EnableVertexAttribArray)(loc);
            }
        }
        for &i in &order {
            let it = &items[i];
            let src = it.shader.gpu();
            let terrain = matches!(src, GpuSrc::Terrain(..));
            let mut units = [0 as GLuint; 10];
            let mut nunits = 0usize;
            let mut terrain_n: GLint = 0;
            match src {
                GpuSrc::Tex(t) => {
                    units[0] = self.texture(t);
                    nunits = 1;
                }
                GpuSrc::Terrain(t, mats) => {
                    let n = mats.len().min(t.alphas.len()).min(8);
                    terrain_n = n as GLint;
                    for k in 0..8 {
                        units[k] = if k < n { self.texture(mats[k]) } else { self.white };
                    }
                    let maps = self.terrain_maps(t);
                    units[8] = maps[0];
                    units[9] = maps[1];
                    nunits = 10;
                }
                GpuSrc::None => continue,
            }
            let pl = self.place(&it.mesh);
            let Some(Some(arena)) = self.arenas.get(pl.arena) else { continue };
            let arena_vbo = arena.vbo;
            let (pid, proj_loc, mode_loc, alpha_loc, fog_loc, fogc_loc, n_loc, cam_loc, basis, model_loc, light_loc) = {
                let p = if terrain { &self.rterrain_prog } else { &self.rtex_prog };
                (p.id, p.proj, p.mode, p.alpha, p.fog, p.fogc, p.n, p.cam, p.basis, p.model, p.light)
            };
            let model: [f32; 16] = match &it.model {
                None => identity,
                Some((xf, sc)) => [
                    xf.m[0][0], xf.m[0][1], xf.m[0][2], xf.p.x, //
                    xf.m[1][0], xf.m[1][1], xf.m[1][2], xf.p.y, //
                    xf.m[2][0], xf.m[2][1], xf.m[2][2], xf.p.z, //
                    sc.x, sc.y, sc.z, 1.0,
                ],
            };
            // SAFETY: the context is current; all names were created by this renderer
            unsafe {
                let gl = &self.gl;
                if current != Some(pid) {
                    (gl.UseProgram)(pid);
                    (gl.Uniform4f)(proj_loc, proj[0], proj[1], proj[2], proj[3]);
                    match b.fog {
                        Some(f) => {
                            (gl.Uniform4f)(fog_loc, f.near, f.far, 1.0, 0.0);
                            (gl.Uniform3f)(fogc_loc, f.color[0], f.color[1], f.color[2]);
                        }
                        None => {
                            (gl.Uniform4f)(fog_loc, 0.0, 1.0, 0.0, 0.0);
                            (gl.Uniform3f)(fogc_loc, 0.0, 0.0, 0.0);
                        }
                    }
                    (gl.Uniform3f)(cam_loc, cam.x, cam.y, cam.z);
                    (gl.Uniform3f)(basis[0], right.x, right.y, right.z);
                    (gl.Uniform3f)(basis[1], fwd.x, fwd.y, fwd.z);
                    (gl.Uniform3f)(basis[2], up.x, up.y, up.z);
                    (gl.Uniform3f)(light_loc[0], light.dir.x, light.dir.y, light.dir.z);
                    (gl.Uniform3f)(light_loc[1], light.color[0], light.color[1], light.color[2]);
                    (gl.Uniform3f)(light_loc[2], light.ambient[0], light.ambient[1], light.ambient[2]);
                    let p = if terrain { &self.rterrain_prog } else { &self.rtex_prog };
                    upload_lamps(gl, p.lamp, &self.lamps);
                    for (k, loc) in p.samplers.iter().enumerate() {
                        (gl.Uniform1i)(*loc, k as GLint);
                    }
                    current = Some(pid);
                    cur_mode = None;
                    cur_n = None;
                    cur_model = None;
                    cur_alpha = None;
                }
                for (k, tex) in units[..nunits].iter().enumerate() {
                    if self.bound[k] != *tex {
                        (gl.ActiveTexture)(TEXTURE0 + k as GLenum);
                        (gl.BindTexture)(TEXTURE_2D, *tex);
                        self.bound[k] = *tex;
                    }
                }
                if terrain && cur_n != Some(terrain_n) {
                    (gl.Uniform1i)(n_loc, terrain_n);
                    cur_n = Some(terrain_n);
                }
                let (mode, alpha) = mode_of(it.blend);
                if cur_mode != Some(mode) {
                    (gl.Uniform1i)(mode_loc, mode);
                    cur_mode = Some(mode);
                }
                if cur_alpha != Some(alpha.to_bits()) {
                    (gl.Uniform1f)(alpha_loc, alpha);
                    cur_alpha = Some(alpha.to_bits());
                }
                if cur_model != Some(model) {
                    (gl.Uniform4fv)(model_loc, 4, model.as_ptr());
                    cur_model = Some(model);
                }
                if cur_arena != Some(arena_vbo) {
                    (gl.BindBuffer)(ARRAY_BUFFER, arena_vbo);
                    let stride = (FLOATS * 4) as GLsizei;
                    for (loc, n, off) in [(0u32, 3, 0usize), (1, 2, 3), (2, 2, 5), (3, 3, 7)] {
                        (gl.VertexAttribPointer)(loc, n, FLOAT, 0, stride, (off * 4) as *const c_void);
                    }
                    cur_arena = Some(arena_vbo);
                }
                if cur_facing != it.facing {
                    // the vertex shader already flips y (clip y = -up), so clip space is our y-down screen space and the
                    // sign of the area is the same in both: a negative screen area is a clockwise triangle
                    match it.facing {
                        Facing::Both => (gl.Disable)(CULL_FACE),
                        f => {
                            if cur_facing == Facing::Both {
                                (gl.Enable)(CULL_FACE);
                                (gl.CullFace)(BACK);
                            }
                            (gl.FrontFace)(if f == Facing::FrontNeg { CW } else { CCW });
                        }
                    }
                    cur_facing = it.facing;
                }
                (gl.DrawArrays)(TRIANGLES, pl.first, pl.count);
            }
            drawn += 1;
            tris += (pl.count / 3) as usize;
        }
        if cur_facing != Facing::Both {
            // SAFETY: the context is current
            unsafe { (self.gl.Disable)(CULL_FACE) };
        }
        self.issue_secs += t_issue.elapsed().as_secs_f64();
        (drawn, tris)
    }

    fn state_for(&self, blend: Blend) {
        // SAFETY: the context is current
        unsafe {
            let gl = &self.gl;
            match blend {
                Blend::Opaque | Blend::Cutout => {
                    (gl.Enable)(DEPTH_TEST);
                    (gl.DepthMask)(1);
                    (gl.Disable)(BLEND);
                }
                Blend::Background => {
                    (gl.Disable)(DEPTH_TEST);
                    (gl.DepthMask)(0);
                    (gl.Disable)(BLEND);
                }
                Blend::BackgroundAlpha(_) => {
                    (gl.Disable)(DEPTH_TEST);
                    (gl.DepthMask)(0);
                    (gl.Enable)(BLEND);
                    (gl.BlendFunc)(SRC_ALPHA, ONE_MINUS_SRC_ALPHA);
                }
                Blend::Alpha | Blend::Translucent(_) | Blend::Water(_) | Blend::AlphaK(_) => {
                    (gl.Enable)(DEPTH_TEST);
                    (gl.DepthMask)(0);
                    (gl.Enable)(BLEND);
                    (gl.BlendFunc)(SRC_ALPHA, ONE_MINUS_SRC_ALPHA);
                }
                Blend::Additive | Blend::AdditiveK(_) => {
                    (gl.Enable)(DEPTH_TEST);
                    (gl.DepthMask)(0);
                    (gl.Enable)(BLEND);
                    (gl.BlendFunc)(SRC_ALPHA, ONE);
                }
            }
        }
    }
}

/// What the grouping of one triangle needs, worked out once.
struct Prep {
    phase: u8,
    kind: u8,
    tex: u64,
    mode: i32,
    alpha: u32,
}

fn key(t: &GpuTri) -> (u8, u64) {
    match t.shader.gpu() {
        GpuSrc::Tex(x) => (0, x.id),
        GpuSrc::Terrain(x, _) => (1, x.id),
        GpuSrc::None => (2, 0),
    }
}

fn mode_of(b: Blend) -> (i32, f32) {
    match b {
        Blend::Opaque | Blend::Background => (0, 1.0),
        Blend::Cutout => (1, 1.0),
        Blend::Alpha => (2, 1.0),
        Blend::Additive => (3, 1.0),
        Blend::Translucent(k) => (4, k as f32 / 255.0),
        Blend::Water(k) => (8, k as f32 / 255.0),
        Blend::AlphaK(k) => (5, k as f32 / 255.0),
        Blend::BackgroundAlpha(k) => (7, k as f32 / 255.0),
        Blend::AdditiveK(k) => (6, k as f32 / 255.0),
    }
}

fn phase_of(b: Blend) -> usize {
    match b {
        Blend::Background | Blend::BackgroundAlpha(_) => 0,
        Blend::Opaque | Blend::Cutout => 1,
        Blend::Alpha | Blend::Additive | Blend::Translucent(_) | Blend::Water(_) | Blend::AlphaK(_) | Blend::AdditiveK(_) => 2,
    }
}

impl GpuBackend for GlRenderer {
    fn describe(&self) -> String {
        self.desc.clone()
    }

    fn preload(&mut self, textures: &[&Texture]) {
        for t in textures {
            self.texture(t);
        }
    }

    fn set_async_readback(&mut self, on: bool) {
        // without pixel-pack buffers the readback stays the plain, waiting kind
        let on = on && self.pbo_ok;
        self.async_read = on;
    }

    fn render(&mut self, b: &Batch, out: &mut Vec<u8>) -> Result<(), String> {
        out.resize(b.w * b.h * 4, 0);
        self.render_to(b, out, b.w)
    }

    fn render_to(&mut self, b: &Batch, dst: &mut [u8], row_pixels: usize) -> Result<(), String> {
        let (w, h) = (b.w, b.h);
        if dst.len() < (h.saturating_sub(1) * row_pixels + w) * 4 {
            return Err("destination too small".into());
        }
        let fi = self.fbo(w, h)?;
        let tris = b.gpu_triangles();
        let prof = std::env::var("ORBZ_GLPROF").is_ok();
        let mut nruns = 0usize;
        self.issue_secs = 0.0;
        self.lamps = b.view_lamps();
        let t_start = std::time::Instant::now();
        let focal = b.focal();
        let (near, far) = (b.cam.near.max(0.01), (b.cam.far * 1.1).max(near_min(b.cam.near)));
        let proj = |far: f32| {
            let a = (far + near) / (far - near);
            let bb = -2.0 * far * near / (far - near);
            [2.0 * focal / w as f32, 2.0 * focal / h as f32, a, bb]
        };
        // SAFETY: the context is current
        unsafe {
            let gl = &self.gl;
            (gl.BindFramebuffer)(FRAMEBUFFER, self.fbos[fi].fb);
            (gl.Viewport)(0, 0, w as GLsizei, h as GLsizei);
            (gl.DepthMask)(1);
            (gl.Disable)(BLEND);
            (gl.Disable)(CULL_FACE);
            (gl.DepthFunc)(LEQUAL);
            (gl.ClearColor)(b.clear[0] as f32 / 255.0, b.clear[1] as f32 / 255.0, b.clear[2] as f32 / 255.0, if b.keep_alpha { 0.0 } else { 1.0 });
            (gl.ClearDepth)(1.0);
            (gl.ColorMask)(1, 1, 1, 1);
            (gl.Clear)(COLOR_BUFFER_BIT | DEPTH_BUFFER_BIT);
            // without an alpha channel to keep, the cleared alpha of 1 stays put: no pass over the pixels afterwards
            if !b.keep_alpha {
                (gl.ColorMask)(1, 1, 1, 0);
            }
        }
        // sky first (behind everything, no depth), then solid geometry, then blended surfaces in order.
        // Everything the grouping needs is worked out once per triangle: asking the shader (a virtual call) inside a
        // sort comparator costs about a million calls a frame on a 30,000 triangle course.
        let preps: Vec<Prep> = tris
            .iter()
            .map(|t| {
                let (kind, tex) = key(t);
                let (mode, alpha) = mode_of(t.blend);
                Prep { phase: phase_of(t.blend) as u8, kind, tex, mode, alpha: alpha.to_bits() }
            })
            .collect();
        let t_prep = t_start.elapsed();
        let mut by_phase: [Vec<u32>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        for (i, p) in preps.iter().enumerate() {
            by_phase[p.phase as usize].push(i as u32);
        }
        self.free_dead_meshes();
        let mut retained = (0usize, 0usize);
        for phase in 0..3 {
            if phase == 1 {
                // the retained meshes are opaque: after the sky, before the dynamic triangles
                self.state_for(Blend::Opaque);
                retained = self.draw_retained(b, proj(far), false);
            }
            if phase == 2 {
                // additive retained meshes (the glowing cores of the targets): light adds, so the order against the other
                // blended surfaces does not matter
                self.state_for(Blend::AdditiveK(255));
                let add = self.draw_retained(b, proj(far), true);
                retained = (retained.0 + add.0, retained.1 + add.1);
            }
            let mut order: Vec<u32> = std::mem::take(&mut by_phase[phase]);
            if order.is_empty() {
                continue;
            }
            if phase == 1 {
                // opaque surfaces do not depend on order: batch them by texture (and mode), keeping submission order
                // inside a batch; no sort, a surface usually has the same key as the triangle before it
                let mut index: HashMap<(u8, u64, i32), usize> = HashMap::new();
                let mut groups: Vec<Vec<u32>> = Vec::new();
                let mut last: Option<((u8, u64, i32), usize)> = None;
                for &i in &order {
                    let p = &preps[i as usize];
                    let k = (p.kind, p.tex, p.mode);
                    let g = match last {
                        Some((lk, g)) if lk == k => g,
                        _ => *index.entry(k).or_insert_with(|| {
                            groups.push(Vec::new());
                            groups.len() - 1
                        }),
                    };
                    last = Some((k, g));
                    groups[g].push(i);
                }
                order = groups.concat();
            }
            self.verts.clear();
            self.verts.reserve(order.len() * 3 * FLOATS);
            let mut runs: Vec<Run> = Vec::new();
            let mut last: Option<((u8, u64), i32, u32)> = None;
            for (n, &i) in order.iter().enumerate() {
                let i = i as usize;
                let (t, p) = (&tris[i], &preps[i]);
                let k = ((p.kind, p.tex), p.mode, p.alpha);
                if last != Some(k) {
                    runs.push(Run { first_tri: i, start: (n * 3) as i32, count: 0, mode: p.mode, alpha: f32::from_bits(p.alpha) });
                    last = Some(k);
                }
                runs.last_mut().unwrap().count += 3;
                let [a, b, c] = &t.v;
                self.verts.extend_from_slice(&[
                    a.p.x, a.p.y, a.p.z, a.u, a.v, a.u2, a.v2, a.l[0], a.l[1], a.l[2], //
                    b.p.x, b.p.y, b.p.z, b.u, b.v, b.u2, b.v2, b.l[0], b.l[1], b.l[2], //
                    c.p.x, c.p.y, c.p.z, c.u, c.v, c.u2, c.v2, c.l[0], c.l[1], c.l[2],
                ]);
            }
            nruns += runs.len();
            self.state_for(tris[order[0] as usize].blend);
            // the blend state differs inside phase 2 (alpha / additive): draw each state's runs together
            if phase == 0 {
                // sky faces opaque, cloud layers blended over them: the state changes between those runs
                let mut start = 0;
                while start < runs.len() {
                    let cloud = matches!(tris[runs[start].first_tri].blend, Blend::BackgroundAlpha(_));
                    let mut end = start;
                    while end < runs.len() && matches!(tris[runs[end].first_tri].blend, Blend::BackgroundAlpha(_)) == cloud {
                        end += 1;
                    }
                    self.state_for(tris[runs[start].first_tri].blend);
                    self.draw_runs(tris, &runs[start..end], proj(1.0e5), None);
                    start = end;
                }
            } else if phase == 2 {
                let mut start = 0;
                while start < runs.len() {
                    let blend = tris[runs[start].first_tri].blend;
                    let additive = matches!(blend, Blend::Additive | Blend::AdditiveK(_));
                    let mut end = start;
                    while end < runs.len() && matches!(tris[runs[end].first_tri].blend, Blend::Additive | Blend::AdditiveK(_)) == additive {
                        end += 1;
                    }
                    self.state_for(blend);
                    let slice = &runs[start..end];
                    self.draw_runs(tris, slice, proj(far), b.fog);
                    start = end;
                }
            } else {
                let p = if phase == 0 { proj(1.0e5) } else { proj(far) };
                self.draw_runs(tris, &runs, p, if phase == 0 { None } else { b.fog });
            }
        }
        let t_draw = t_start.elapsed();
        let bytes = w * h * 4;
        // SAFETY: `dst` holds `h` rows of `row_pixels` pixels (checked above); the pixel-pack buffers are sized to match
        unsafe {
            let gl = &self.gl;
            (gl.PixelStorei)(PACK_ALIGNMENT, 1);
            (gl.ColorMask)(1, 1, 1, 1);
            if !self.async_read {
                (gl.PixelStorei)(PACK_ROW_LENGTH, row_pixels as GLint);
                (gl.ReadPixels)(0, 0, w as GLsizei, h as GLsizei, RGBA, UNSIGNED_BYTE, dst.as_mut_ptr() as *mut c_void);
                (gl.PixelStorei)(PACK_ROW_LENGTH, 0);
            } else {
                if self.pbos[0] == 0 {
                    (gl.GenBuffers)(2, self.pbos.as_mut_ptr());
                }
                if self.pbo_dims != (w, h) {
                    for p in self.pbos {
                        (gl.BindBuffer)(PIXEL_PACK_BUFFER, p);
                        (gl.BufferData)(PIXEL_PACK_BUFFER, bytes as GLsizeiptr, std::ptr::null(), STREAM_READ);
                    }
                    self.pbo_dims = (w, h);
                    self.pbo_ready = false;
                }
                let (cur, prev) = (self.pbos[self.pbo_next], self.pbos[1 - self.pbo_next]);
                // start this frame's transfer; it returns at once
                (gl.BindBuffer)(PIXEL_PACK_BUFFER, cur);
                (gl.ReadPixels)(0, 0, w as GLsizei, h as GLsizei, RGBA, UNSIGNED_BYTE, std::ptr::null_mut());
                // take the previous frame's pixels (the very first frame has none: wait for its own)
                let src = if self.pbo_ready { prev } else { cur };
                (gl.BindBuffer)(PIXEL_PACK_BUFFER, src);
                let p = (gl.MapBuffer)(PIXEL_PACK_BUFFER, READ_ONLY) as *const u8;
                if p.is_null() {
                    (gl.BindBuffer)(PIXEL_PACK_BUFFER, 0);
                    return Err("could not map the readback buffer".into());
                }
                if row_pixels == w {
                    std::ptr::copy_nonoverlapping(p, dst.as_mut_ptr(), bytes);
                } else {
                    for y in 0..h {
                        std::ptr::copy_nonoverlapping(p.add(y * w * 4), dst.as_mut_ptr().add(y * row_pixels * 4), w * 4);
                    }
                }
                (gl.UnmapBuffer)(PIXEL_PACK_BUFFER);
                (gl.BindBuffer)(PIXEL_PACK_BUFFER, 0);
                self.pbo_next = 1 - self.pbo_next;
                self.pbo_ready = true;
            }
        }
        if prof {
            let ms = |d: f64| d * 1000.0;
            let (submit, issue, prep) = (t_draw.as_secs_f64(), self.issue_secs, t_prep.as_secs_f64());
            eprintln!(
                "gl: {} retained meshes ({} tris) + {} dynamic tris, {} runs, submit {:.2} ms (per-triangle prep {:.2}, group+vertices {:.2}, draw calls {:.2}), readback {:.2} ms",
                retained.0,
                retained.1,
                tris.len(),
                nruns,
                ms(submit),
                ms(prep),
                ms(submit - prep - issue),
                ms(issue),
                (t_start.elapsed() - t_draw).as_secs_f64() * 1000.0
            );
        }
        Ok(())
    }
}

/// Whether pixel-pack buffers can be used: OpenGL 2.1 and later have them, older drivers may offer them as an extension.
fn has_pixel_buffers(version: &str, extensions: &str) -> bool {
    let mut nums = version.split(|c: char| !c.is_ascii_digit()).filter(|t| !t.is_empty()).map(|t| t.parse::<u32>().unwrap_or(0));
    let (major, minor) = (nums.next().unwrap_or(0), nums.next().unwrap_or(0));
    (major, minor) >= (2, 1) || extensions.split_whitespace().any(|e| e == "GL_ARB_pixel_buffer_object" || e == "GL_EXT_pixel_buffer_object")
}

fn near_min(n: f32) -> f32 {
    n * 10.0
}

unsafe fn compile(gl: &Gl, kind: GLenum, src: &str) -> Result<GLuint, String> {
    let sh = (gl.CreateShader)(kind);
    let c = cstr(src);
    let p = c.as_ptr();
    (gl.ShaderSource)(sh, 1, &p, std::ptr::null());
    (gl.CompileShader)(sh);
    let mut ok = 0;
    (gl.GetShaderiv)(sh, COMPILE_STATUS, &mut ok);
    if ok == 0 {
        let mut len = 0;
        (gl.GetShaderiv)(sh, INFO_LOG_LENGTH, &mut len);
        let mut buf = vec![0u8; len.max(1) as usize];
        (gl.GetShaderInfoLog)(sh, len, std::ptr::null_mut(), buf.as_mut_ptr() as *mut GLchar);
        return Err(format!("shader compile error: {}", String::from_utf8_lossy(&buf).trim_end_matches('\0')));
    }
    Ok(sh)
}

unsafe fn link(gl: &Gl, vert: &str, frag: &str, samplers: &[&str]) -> Result<Prog, String> {
    let vs = compile(gl, VERTEX_SHADER, vert)?;
    let fs = compile(gl, FRAGMENT_SHADER, &format!("#version 120\n{}", frag))?;
    let id = (gl.CreateProgram)();
    (gl.AttachShader)(id, vs);
    (gl.AttachShader)(id, fs);
    for (i, n) in ["a_pos", "a_uv", "a_uv2", "a_l"].iter().enumerate() {
        (gl.BindAttribLocation)(id, i as GLuint, cstr(n).as_ptr());
    }
    (gl.LinkProgram)(id);
    let mut ok = 0;
    (gl.GetProgramiv)(id, LINK_STATUS, &mut ok);
    if ok == 0 {
        let mut len = 0;
        (gl.GetProgramiv)(id, INFO_LOG_LENGTH, &mut len);
        let mut buf = vec![0u8; len.max(1) as usize];
        (gl.GetProgramInfoLog)(id, len, std::ptr::null_mut(), buf.as_mut_ptr() as *mut GLchar);
        return Err(format!("shader link error: {}", String::from_utf8_lossy(&buf).trim_end_matches('\0')));
    }
    let loc = |n: &str| (gl.GetUniformLocation)(id, cstr(n).as_ptr());
    let model = match loc("u_m[0]") {
        -1 => loc("u_m"),
        l => l,
    };
    Ok(Prog {
        id,
        proj: loc("u_proj"),
        mode: loc("u_mode"),
        alpha: loc("u_alpha"),
        fog: loc("u_fog"),
        fogc: loc("u_fogc"),
        n: loc("u_n"),
        cam: loc("u_cam"),
        basis: [loc("u_right"), loc("u_fwd"), loc("u_up")],
        model,
        light: [loc("u_ldir"), loc("u_lcol"), loc("u_lamb")],
        lamp: [
            match loc("u_lp[0]") {
                -1 => loc("u_lp"),
                l => l,
            },
            match loc("u_lc[0]") {
                -1 => loc("u_lc"),
                l => l,
            },
            loc("u_nl"),
        ],
        samplers: samplers.iter().map(|s| loc(s)).collect(),
    })
}

#[cfg(test)]
mod readback_tests {
    use super::has_pixel_buffers;

    #[test]
    fn pixel_buffers_come_with_gl_2_1_or_an_extension() {
        assert!(has_pixel_buffers("2.1 Mesa 7.0", ""));
        assert!(has_pixel_buffers("4.6.0 NVIDIA 535", ""));
        assert!(has_pixel_buffers("3.3 (Core Profile) Mesa 25", ""));
        assert!(has_pixel_buffers("10.0 future", ""));
        assert!(!has_pixel_buffers("2.0 old driver", "GL_ARB_multitexture GL_EXT_bgra"));
        assert!(has_pixel_buffers("2.0 old driver", "GL_ARB_multitexture GL_ARB_pixel_buffer_object"));
        assert!(has_pixel_buffers("1.5", "GL_EXT_pixel_buffer_object"));
        assert!(!has_pixel_buffers("", ""));
    }
}
