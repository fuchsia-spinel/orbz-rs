//! A small software triangle rasterizer: perspective-correct texturing, depth buffer, vertex
//! lighting, linear fog and near-plane clipping.

use crate::math::*;
use crate::terrain::Light;
use orbz_gfx::Image;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub p: V3,
    pub u: f32,
    pub v: f32,
    /// second coordinate pair (the terrain shader keeps square coordinates here)
    pub u2: f32,
    pub v2: f32,
    /// per-vertex light (multiplies the texel); 1.0 = unlit texel
    pub l: [f32; 3],
}

pub fn vert(p: V3, u: f32, v: f32, l: [f32; 3]) -> Vertex {
    Vertex { p, u, v, u2: 0.0, v2: 0.0, l }
}


/// Geometry that does not change from frame to frame: terrain chunks, interior cells, the shapes' meshes.
/// A hardware renderer uploads it once and draws it again every frame from a camera and a transform; the software
/// rasterizer only has the world-space vertices ready (no lighting or transform work to repeat).
///
/// `verts` holds three vertices per triangle. A mesh drawn with [`Batch::draw_static`] is in world space with its
/// light in `l`; one drawn with [`Batch::draw_object`] is in object space and `l` holds the vertex normal, which is
/// lit with the batch's light after the object's rotation.
pub struct StaticMesh {
    pub id: u64,
    pub verts: Vec<Vertex>,
    /// bounding sphere of `verts`
    pub center: V3,
    pub radius: f32,
}

static DEAD_MESHES: Mutex<Vec<u64>> = Mutex::new(Vec::new());

impl StaticMesh {
    pub fn new(verts: Vec<Vertex>) -> Arc<StaticMesh> {
        let (mut lo, mut hi) = (v3(f32::MAX, f32::MAX, f32::MAX), v3(f32::MIN, f32::MIN, f32::MIN));
        for v in &verts {
            lo = v3(lo.x.min(v.p.x), lo.y.min(v.p.y), lo.z.min(v.p.z));
            hi = v3(hi.x.max(v.p.x), hi.y.max(v.p.y), hi.z.max(v.p.z));
        }
        let (center, radius) = if verts.is_empty() {
            (V3::ZERO, 0.0)
        } else {
            let c = (lo + hi) * 0.5;
            (c, verts.iter().map(|v| (v.p - c).len()).fold(0.0f32, f32::max))
        };
        Arc::new(StaticMesh { id: next_id(), verts, center, radius })
    }

    pub fn triangles(&self) -> usize {
        self.verts.len() / 3
    }
}

impl Drop for StaticMesh {
    fn drop(&mut self) {
        if let Ok(mut d) = DEAD_MESHES.lock() {
            d.push(self.id);
        }
    }
}

/// Ids of the meshes dropped since the last call, so a renderer can free what it uploaded for them.
pub fn take_dead_meshes() -> Vec<u64> {
    DEAD_MESHES.lock().map(|mut d| std::mem::take(&mut *d)).unwrap_or_default()
}

/// A retained mesh recorded for the hardware renderer.
#[derive(Clone)]
pub struct RetainedDraw<'a> {
    pub mesh: Arc<StaticMesh>,
    pub shader: &'a dyn Shader,
    /// `Opaque`, `Cutout` or `AdditiveK` (light that adds to what is behind it)
    pub blend: Blend,
    /// `Some((placement, scale))` for an object-space mesh that is lit on the GPU; `None` for world-space geometry
    pub model: Option<(Xform, V3)>,
    /// which triangles are front faces (the GPU culls the others)
    pub facing: Facing,
}

/// Source of texel colours for a triangle. Shaders are shared between the rasterizer's threads.
pub trait Shader: Sync {
    /// Texture size in texels (for mip selection) and number of mip levels.
    fn size(&self) -> (f32, f32);
    fn levels(&self) -> usize;
    fn has_alpha(&self) -> bool {
        false
    }
    fn sample(&self, level: usize, u: f32, v: f32, u2: f32, v2: f32) -> [u8; 4];
    /// What a GPU backend needs to reproduce this shader.
    fn gpu(&self) -> GpuSrc<'_> {
        GpuSrc::None
    }
}

/// The resources behind a [`Shader`], for the hardware renderer.
pub enum GpuSrc<'a> {
    None,
    Tex(&'a Texture),
    /// terrain: the block (alpha maps) and its material textures
    Terrain(&'a crate::terrain::Terrain, &'a [&'a Texture]),
}

/// A hardware renderer (OpenGL) that draws a recorded [`Batch`] and returns its pixels.
pub trait GpuBackend {
    /// Render the batch (recorded in GPU mode) into `out` as RGBA8, top row first, `b.w * b.h` pixels.
    fn render(&mut self, b: &Batch, out: &mut Vec<u8>) -> Result<(), String>;
    /// Like `render`, but writes straight into `dst`, `h` rows of `row_pixels` pixels (>= `b.w`) each.
    fn render_to(&mut self, b: &Batch, dst: &mut [u8], row_pixels: usize) -> Result<(), String> {
        let mut tmp = Vec::new();
        self.render(b, &mut tmp)?;
        for y in 0..b.h {
            dst[y * row_pixels * 4..(y * row_pixels + b.w) * 4].copy_from_slice(&tmp[y * b.w * 4..(y + 1) * b.w * 4]);
        }
        Ok(())
    }
    /// Human readable description (driver / device).
    fn describe(&self) -> String;
    /// Pipelined readback: the returned picture is the previous frame's, but the CPU no longer waits for the GPU.
    fn set_async_readback(&mut self, _on: bool) {}
    /// Hands textures to the graphics card ahead of the frame that first draws them (a few at a time, during loading).
    fn preload(&mut self, _textures: &[&Texture]) {}
}

/// A world-space triangle recorded for the GPU.
#[derive(Clone, Copy)]
pub struct GpuTri<'a> {
    pub shader: &'a dyn Shader,
    pub blend: Blend,
    /// camera space (x right, y depth, z up)
    pub v: [Vertex; 3],
}

static NEXT_TEXTURE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
pub fn next_id() -> u64 {
    NEXT_TEXTURE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Offset that turns `floor` into a plain integer cast for the texture coordinates we meet.
pub const FLOOR_BIAS: f32 = 65536.0;

impl Shader for Texture {
    fn size(&self) -> (f32, f32) {
        (self.w() as f32, self.h() as f32)
    }
    fn levels(&self) -> usize {
        self.mips.len()
    }
    fn has_alpha(&self) -> bool {
        self.has_alpha
    }
    fn gpu(&self) -> GpuSrc<'_> {
        GpuSrc::Tex(self)
    }
    #[inline]
    fn sample(&self, level: usize, u: f32, v: f32, _u2: f32, _v2: f32) -> [u8; 4] {
        let mip = &self.mips[level];
        let (mw, mh) = (mip.w as i32, mip.h as i32);
        let fu = u * mw as f32 + FLOOR_BIAS;
        let fv = v * mh as f32 + FLOOR_BIAS;
        let (tx, ty) = if (mw & (mw - 1)) == 0 && (mh & (mh - 1)) == 0 {
            ((fu as i32 & (mw - 1)) as usize, (fv as i32 & (mh - 1)) as usize)
        } else {
            ((fu as i32).rem_euclid(mw) as usize, (fv as i32).rem_euclid(mh) as usize)
        };
        mip.get(tx, ty)
    }
}

/// An image with a mip chain.
#[derive(Debug)]
pub struct Texture {
    pub mips: Vec<Image>,
    pub has_alpha: bool,
    /// unique per texture, so a GPU backend can cache uploads
    pub id: u64,
}

impl Texture {
    pub fn new(img: Image) -> Texture {
        let has_alpha = img.has_alpha();
        let mut mips = vec![img];
        loop {
            let last = mips.last().unwrap();
            if last.w <= 1 && last.h <= 1 {
                break;
            }
            let (nw, nh) = ((last.w / 2).max(1), (last.h / 2).max(1));
            let mut n = Image::new(nw, nh);
            for y in 0..nh {
                for x in 0..nw {
                    let mut acc = [0u32; 4];
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let p = last.get((x * 2 + dx).min(last.w - 1), (y * 2 + dy).min(last.h - 1));
                        for k in 0..4 {
                            acc[k] += p[k] as u32;
                        }
                    }
                    n.set(x, y, [(acc[0] / 4) as u8, (acc[1] / 4) as u8, (acc[2] / 4) as u8, (acc[3] / 4) as u8]);
                }
            }
            mips.push(n);
        }
        Texture { mips, has_alpha, id: next_id() }
    }
    pub fn solid(rgba: [u8; 4]) -> Texture {
        Texture::new(Image::filled(2, 2, rgba))
    }
    pub fn w(&self) -> usize {
        self.mips[0].w
    }
    pub fn h(&self) -> usize {
        self.mips[0].h
    }
}

/// Which triangles of a draw call are seen from the front: the ones whose screen-space area (y down) is negative or positive,
/// or both (never cull). Terrain and interiors are wound one way, DTS shapes the opposite way (the winding of every
/// triangle of every shape agrees with its vertex normals under this rule, measured on the shipped courses).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Facing {
    Both,
    FrontNeg,
    FrontPos,
}

impl Facing {
    /// The same facing for a mirrored placement (an odd number of negative scale factors turns every triangle around).
    pub fn mirrored(self, mirrored: bool) -> Facing {
        match (self, mirrored) {
            (Facing::FrontNeg, true) => Facing::FrontPos,
            (Facing::FrontPos, true) => Facing::FrontNeg,
            (f, _) => f,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Blend {
    Opaque,
    /// alpha test at 0.5
    Cutout,
    Alpha,
    Additive,
    /// constant opacity (0..=255) over what is behind, ignoring the texel alpha (water)
    Translucent(u8),
    /// like `Translucent`, with the opacity scaled per vertex by the vertex's `u2` (water: shallow edges fade out)
    Water(u8),
    /// texel alpha scaled by a constant (0..=255), blended over what is behind (particles)
    AlphaK(u8),
    /// texel alpha scaled by a constant, added to what is behind (particles)
    AdditiveK(u8),
    /// opaque, but only where nothing has been drawn yet and without writing depth (sky box)
    Background,
    /// like `Background`, but the texel alpha scaled by a constant (0..=255) and by the vertex light's red is blended over the sky, unlit (cloud layers: the vertex light carries the fade towards the horizon)
    BackgroundAlpha(u8),
}

#[derive(Clone, Copy, Debug)]
pub struct Fog {
    pub color: [f32; 3],
    pub near: f32,
    pub far: f32,
}

/// A lamp that lights what the picture shows within `r` metres: the added light is `col` times a soft falloff.
#[derive(Clone, Copy, Debug)]
pub struct Lamp {
    pub p: V3,
    pub r: f32,
    pub col: [f32; 3],
}

/// The most lamps that light one frame (the hardware path has this many uniform slots).
pub const MAX_LAMPS: usize = 4;

/// How much of a lamp's colour reaches a point `d` metres away: full beside it, nothing at `r`, smooth in between.
pub fn lamp_gain(d: f32, r: f32) -> f32 {
    let t = (1.0 - d / r.max(0.01)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub xf: Xform,
    /// horizontal field of view in radians
    pub fov: f32,
    pub near: f32,
    pub far: f32,
}

/// Frame buffers. Draw calls are collected in a [`Batch`] and executed by [`Renderer::execute`].
pub struct Renderer {
    pub w: usize,
    pub h: usize,
    /// RGBA, row-major
    pub color: Vec<u8>,
    pub depth: Vec<f32>,
    pub threads: usize,
    pub tris_drawn: u64,
}

#[derive(Clone, Copy)]
struct CV {
    // camera space: x right, y depth, z up
    x: f32,
    y: f32,
    z: f32,
    u: f32,
    v: f32,
    u2: f32,
    v2: f32,
    l: [f32; 3],
}

/// A triangle after projection: everything the pixel loop needs.
struct Setup {
    sx: [f32; 3],
    sy: [f32; 3],
    iw: [f32; 3],
    uo: [f32; 3],
    vo: [f32; 3],
    u2o: [f32; 3],
    v2o: [f32; 3],
    /// light channels premultiplied by 1/w
    lo: [[f32; 3]; 3],
    min_x: i32,
    max_x: i32,
    min_y: i32,
    max_y: i32,
    level: usize,
}

struct Cmd<'a> {
    shader: &'a dyn Shader,
    blend: Blend,
    s: Setup,
}

/// The draw calls of one frame plus the camera they were issued against.
pub struct Batch<'a> {
    pub w: usize,
    pub h: usize,
    pub cam: Camera,
    pub fog: Option<Fog>,
    pub clear: [u8; 3],
    focal: f32,
    right: V3,
    fwd: V3,
    up: V3,
    cmds: Vec<Cmd<'a>>,
    /// GPU mode: triangles are recorded for a [`GpuBackend`] instead of being set up for the CPU
    pub gpu: bool,
    /// GPU mode: leave the alpha channel of the result at 0 where nothing was drawn (the pixel format of the clear is transparent)
    pub keep_alpha: bool,
    gpu_tris: Vec<GpuTri<'a>>,
    retained: Vec<RetainedDraw<'a>>,
    retained_tris: usize,
    /// the light that object-space meshes are lit with
    pub light: Light,
    /// lamps (world space) that add light to every lit surface they reach, at most [`MAX_LAMPS`]
    lamps: Vec<Lamp>,
    /// cull back faces of opaque geometry (on unless `ORBZ_NOCULL` is set; the scene can switch it)
    pub cull: bool,
    /// the facing in force for the triangles being set up
    facing: Facing,
    /// software mode: triangles dropped as back faces this frame
    pub culled: usize,
}

impl<'a> Batch<'a> {
    pub fn new(w: usize, h: usize, cam: Camera) -> Batch<'a> {
        let mut b = Batch { w, h, cam, fog: None, clear: [0, 0, 0], focal: 1.0, right: V3::ZERO, fwd: V3::ZERO, up: V3::ZERO, cmds: Vec::new(), gpu: false, keep_alpha: false, gpu_tris: Vec::new(), retained: Vec::new(), retained_tris: 0, light: Light { dir: v3(0.5, 0.5, -0.7).norm(), color: [1.0; 3], ambient: [0.4; 3] }, lamps: Vec::new(), cull: std::env::var_os("ORBZ_NOCULL").is_none(), facing: Facing::Both, culled: 0 };
        b.set_camera(cam);
        b
    }

    pub fn set_camera(&mut self, cam: Camera) {
        self.cam = cam;
        self.right = cam.xf.col(0);
        self.fwd = cam.xf.col(1);
        self.up = cam.xf.col(2);
        self.focal = (self.w as f32 * 0.5) / (cam.fov * 0.5).tan();
    }

    pub fn triangles(&self) -> usize {
        self.cmds.len().max(self.gpu_tris.len() + self.retained_tris)
    }

    /// The retained meshes (GPU mode), in submission order.
    pub fn retained(&self) -> &[RetainedDraw<'a>] {
        &self.retained
    }

    /// Lamps that light the surfaces near them this frame (the nearest [`MAX_LAMPS`] are kept; the rest are ignored).
    pub fn set_lamps(&mut self, lamps: &[Lamp]) {
        let eye = self.cam.xf.p;
        let mut v: Vec<Lamp> = lamps.iter().copied().filter(|l| l.r > 0.0 && l.col.iter().any(|c| *c > 0.0)).collect();
        v.sort_by(|a, b| ((a.p - eye).len() - a.r).partial_cmp(&((b.p - eye).len() - b.r)).unwrap_or(std::cmp::Ordering::Equal));
        v.truncate(MAX_LAMPS);
        self.lamps = v;
    }

    /// The lamps in view space (x right, y depth, z up), the space the triangles are in.
    pub fn view_lamps(&self) -> Vec<Lamp> {
        self.lamps.iter().map(|l| Lamp { p: self.to_view(l.p), ..*l }).collect()
    }

    /// Is `l` the light that object-space meshes are drawn with?
    pub fn light_is(&self, l: &Light) -> bool {
        self.light == *l
    }

    /// Draw world-space geometry that stays the same from frame to frame (opaque, or alpha-tested when `cutout`).
    /// Whole meshes outside the view are skipped.
    pub fn draw_static(&mut self, mesh: &Arc<StaticMesh>, shader: &'a dyn Shader, cutout: bool) {
        if mesh.verts.is_empty() || !self.sphere_visible(mesh.center, mesh.radius) {
            return;
        }
        // alpha-tested surfaces (fences, leaves) are often a single card seen from both sides: never culled
        let facing = if cutout || !self.cull { Facing::Both } else { Facing::FrontNeg };
        if self.gpu {
            self.retained_tris += mesh.triangles();
            self.retained.push(RetainedDraw { mesh: mesh.clone(), shader, blend: if cutout { Blend::Cutout } else { Blend::Opaque }, model: None, facing });
            return;
        }
        let blend = if cutout { Blend::Cutout } else { Blend::Opaque };
        self.facing = facing;
        for t in mesh.verts.chunks_exact(3) {
            self.draw_triangle(shader, &t[0], &t[1], &t[2], blend);
        }
        self.facing = Facing::Both;
    }

    /// Draw an object-space mesh (vertex normals in `l`) placed by `xf` and scaled by `sc`, lit with `self.light`.
    /// `blend` is `Opaque` or `AdditiveK`.
    pub fn draw_object(&mut self, mesh: &Arc<StaticMesh>, shader: &'a dyn Shader, xf: &Xform, sc: V3, blend: Blend) {
        if mesh.verts.is_empty() {
            return;
        }
        if !self.sphere_visible(xf.apply(v3(mesh.center.x * sc.x, mesh.center.y * sc.y, mesh.center.z * sc.z)), mesh.radius * sc.x.max(sc.y).max(sc.z)) {
            return;
        }
        let mirrored = sc.x * sc.y * sc.z < 0.0;
        let facing = if blend != Blend::Opaque || !self.cull { Facing::Both } else { Facing::FrontPos.mirrored(mirrored) };
        if self.gpu {
            self.retained_tris += mesh.triangles();
            self.retained.push(RetainedDraw { mesh: mesh.clone(), shader, blend, model: Some((*xf, sc)), facing });
            return;
        }
        let light = self.light;
        let lit = |v: &Vertex| {
            let n = xf.rot(v3(v.l[0], v.l[1], v.l[2])).norm();
            let d = (-light.dir).dot(n).max(0.0);
            let l = [(light.ambient[0] + light.color[0] * d * 0.8).min(1.0), (light.ambient[1] + light.color[1] * d * 0.8).min(1.0), (light.ambient[2] + light.color[2] * d * 0.8).min(1.0)];
            vert(xf.apply(v3(v.p.x * sc.x, v.p.y * sc.y, v.p.z * sc.z)), v.u, v.v, l)
        };
        self.facing = facing;
        for t in mesh.verts.chunks_exact(3) {
            self.draw_triangle(shader, &lit(&t[0]), &lit(&t[1]), &lit(&t[2]), blend);
        }
        self.facing = Facing::Both;
    }

    /// The recorded triangles (GPU mode), in submission order.
    pub fn gpu_triangles(&self) -> &[GpuTri<'a>] {
        &self.gpu_tris
    }

    /// Projection constants shared with the hardware renderer: focal length in pixels.
    pub fn focal(&self) -> f32 {
        self.focal
    }

    /// The camera's right, forward and up vectors (the view space axes) in world space.
    pub fn basis(&self) -> (V3, V3, V3) {
        (self.right, self.fwd, self.up)
    }

    pub fn to_view(&self, p: V3) -> V3 {
        let d = p - self.cam.xf.p;
        v3(d.dot(self.right), d.dot(self.fwd), d.dot(self.up))
    }

    /// World point to screen (x, y, depth); None when behind the camera.
    pub fn project(&self, p: V3) -> Option<(f32, f32, f32)> {
        let c = self.to_view(p);
        if c.y < self.cam.near {
            return None;
        }
        Some((self.w as f32 * 0.5 + self.focal * c.x / c.y, self.h as f32 * 0.5 - self.focal * c.z / c.y, c.y))
    }

    /// Cheap bounding-sphere visibility test.
    pub fn sphere_visible(&self, c: V3, r: f32) -> bool {
        let v = self.to_view(c);
        if v.y + r < self.cam.near || v.y - r > self.cam.far {
            return false;
        }
        let hx = (self.w as f32 * 0.5) / self.focal;
        let hy = (self.h as f32 * 0.5) / self.focal;
        // planes through the camera: |x| <= hx * y
        let n = (1.0 + hx * hx).sqrt();
        if v.x - hx * v.y > r * n || -v.x - hx * v.y > r * n {
            return false;
        }
        let n = (1.0 + hy * hy).sqrt();
        !(v.z - hy * v.y > r * n || -v.z - hy * v.y > r * n)
    }

    pub fn draw_triangle(&mut self, tex: &'a dyn Shader, a: &Vertex, b: &Vertex, c: &Vertex, blend: Blend) {
        let cv = |v: &Vertex, s: &Batch| {
            let p = s.to_view(v.p);
            CV { x: p.x, y: p.y, z: p.z, u: v.u, v: v.v, u2: v.u2, v2: v.v2, l: v.l }
        };
        let tri = [cv(a, self), cv(b, self), cv(c, self)];
        if self.gpu {
            let back = |v: &CV, o: &Vertex| Vertex { p: v3(v.x, v.y, v.z), u: v.u, v: v.v, u2: o.u2, v2: o.v2, l: v.l };
            self.gpu_tris.push(GpuTri { shader: tex, blend, v: [back(&tri[0], a), back(&tri[1], b), back(&tri[2], c)] });
            return;
        }
        self.draw_cv(tex, tri, blend);
    }

    /// A quad as two triangles (a,b,c) and (a,c,d).
    pub fn quad(&mut self, tex: &'a dyn Shader, v: [Vertex; 4], blend: Blend) {
        self.draw_triangle(tex, &v[0], &v[1], &v[2], blend);
        self.draw_triangle(tex, &v[0], &v[2], &v[3], blend);
    }

    fn draw_cv(&mut self, tex: &'a dyn Shader, tri: [CV; 3], blend: Blend) {
        let near = self.cam.near;
        let inside = |v: &CV| v.y >= near;
        let n_in = tri.iter().filter(|v| inside(v)).count();
        if n_in == 0 {
            return;
        }
        if n_in == 3 {
            self.setup(tex, &tri, blend);
            return;
        }
        let lerp = |p: &CV, q: &CV| {
            let t = (near - p.y) / (q.y - p.y);
            CV { x: p.x + (q.x - p.x) * t, y: near, z: p.z + (q.z - p.z) * t, u: p.u + (q.u - p.u) * t, v: p.v + (q.v - p.v) * t, u2: p.u2 + (q.u2 - p.u2) * t, v2: p.v2 + (q.v2 - p.v2) * t, l: [p.l[0] + (q.l[0] - p.l[0]) * t, p.l[1] + (q.l[1] - p.l[1]) * t, p.l[2] + (q.l[2] - p.l[2]) * t] }
        };
        let mut poly: Vec<CV> = Vec::with_capacity(4);
        for i in 0..3 {
            let (p, q) = (&tri[i], &tri[(i + 1) % 3]);
            match (inside(p), inside(q)) {
                (true, true) => poly.push(*q),
                (true, false) => poly.push(lerp(p, q)),
                (false, true) => {
                    poly.push(lerp(q, p));
                    poly.push(*q);
                }
                _ => {}
            }
        }
        for i in 1..poly.len().saturating_sub(1) {
            self.setup(tex, &[poly[0], poly[i], poly[i + 1]], blend);
        }
    }

    fn setup(&mut self, tex: &'a dyn Shader, t: &[CV; 3], blend: Blend) {
        let (w, h) = (self.w as f32, self.h as f32);
        let f = self.focal;
        let mut sx = [0f32; 3];
        let mut sy = [0f32; 3];
        let mut iw = [0f32; 3];
        for i in 0..3 {
            let inv = 1.0 / t[i].y;
            iw[i] = inv;
            sx[i] = w * 0.5 + f * t[i].x * inv;
            sy[i] = h * 0.5 - f * t[i].z * inv;
        }
        let area = (sx[1] - sx[0]) * (sy[2] - sy[0]) - (sx[2] - sx[0]) * (sy[1] - sy[0]);
        if area.abs() < 1e-6 {
            return;
        }
        // back faces: what faces away from the camera cannot be seen on a closed solid
        if (self.facing == Facing::FrontNeg && area > 0.0) || (self.facing == Facing::FrontPos && area < 0.0) {
            self.culled += 1;
            return;
        }
        let min_x = sx.iter().cloned().fold(f32::MAX, f32::min).floor().max(0.0) as i32;
        let max_x = sx.iter().cloned().fold(f32::MIN, f32::max).ceil().min(w - 1.0) as i32;
        let min_y = sy.iter().cloned().fold(f32::MAX, f32::min).floor().max(0.0) as i32;
        let max_y = sy.iter().cloned().fold(f32::MIN, f32::max).ceil().min(h - 1.0) as i32;
        if min_x > max_x || min_y > max_y {
            return;
        }
        // mip level from the texel/pixel ratio at the triangle
        let (tw, th) = tex.size();
        let uv_area = ((t[1].u - t[0].u) * (t[2].v - t[0].v) - (t[2].u - t[0].u) * (t[1].v - t[0].v)).abs() * tw * th;
        let lod = if uv_area > 0.0 { (0.5 * (uv_area / area.abs()).log2()).max(0.0) } else { 0.0 };
        let level = (lod.round() as usize).min(tex.levels() - 1);
        let pm = |a: fn(&CV) -> f32| [a(&t[0]) * iw[0], a(&t[1]) * iw[1], a(&t[2]) * iw[2]];
        let s = Setup {
            sx,
            sy,
            iw,
            uo: pm(|c| c.u),
            vo: pm(|c| c.v),
            u2o: pm(|c| c.u2),
            v2o: pm(|c| c.v2),
            lo: [pm(|c| c.l[0]), pm(|c| c.l[1]), pm(|c| c.l[2])],
            min_x,
            max_x,
            min_y,
            max_y,
            level,
        };
        self.cmds.push(Cmd { shader: tex, blend, s });
    }
}

const BAND_ROWS: usize = 16;

impl Renderer {
    pub fn new(w: usize, h: usize) -> Renderer {
        let threads = std::env::var("ORBZ_THREADS").ok().and_then(|v| v.parse().ok()).unwrap_or_else(|| std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(16));
        Renderer { w, h, color: vec![255; w * h * 4], depth: vec![f32::INFINITY; w * h], threads, tris_drawn: 0 }
    }

    /// Clear the buffers and draw everything in the batch.
    pub fn execute(&mut self, batch: &Batch) {
        assert!(batch.w == self.w && batch.h == self.h, "batch and renderer sizes differ");
        let (w, h) = (self.w, self.h);
        let nbands = (h + BAND_ROWS - 1) / BAND_ROWS;
        // bin the commands into the bands they touch (order within a band is submission order)
        let mut bins: Vec<Vec<u32>> = vec![Vec::new(); nbands];
        for (i, c) in batch.cmds.iter().enumerate() {
            let b0 = c.s.min_y as usize / BAND_ROWS;
            let b1 = (c.s.max_y as usize / BAND_ROWS).min(nbands - 1);
            for b in b0..=b1 {
                bins[b].push(i as u32);
            }
        }
        self.tris_drawn = batch.cmds.len() as u64;
        let clear = batch.clear;
        let fog = batch.fog;
        let lamps = batch.view_lamps();
        let lamp_ctx = if lamps.is_empty() { None } else { Some(LampCtx { lamps, focal: batch.focal, cx: w as f32 * 0.5, cy: h as f32 * 0.5 }) };
        let lamp_ctx = lamp_ctx.as_ref();
        let cmds = &batch.cmds[..];
        let bands: Vec<std::sync::Mutex<Option<(usize, &mut [u8], &mut [f32])>>> = self
            .color
            .chunks_mut(BAND_ROWS * w * 4)
            .zip(self.depth.chunks_mut(BAND_ROWS * w))
            .enumerate()
            .map(|(i, (c, d))| std::sync::Mutex::new(Some((i, c, d))))
            .collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let work = |bins: &Vec<Vec<u32>>| loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if i >= bands.len() {
                break;
            }
            let Some((bi, color, depth)) = bands[i].lock().unwrap().take() else { continue };
            for px in color.chunks_exact_mut(4) {
                px[0] = clear[0];
                px[1] = clear[1];
                px[2] = clear[2];
                px[3] = 255;
            }
            depth.fill(f32::INFINITY);
            let y0 = (bi * BAND_ROWS) as i32;
            let y1 = y0 + (color.len() / (w * 4)) as i32;
            // solid geometry first, then the sky behind it, then blended surfaces over both
            for phase in 0..3 {
                for &ci in &bins[bi] {
                    let c = &cmds[ci as usize];
                    let ph = match c.blend {
                        Blend::Opaque | Blend::Cutout => 0,
                        Blend::Background | Blend::BackgroundAlpha(_) => 1,
                        Blend::Alpha | Blend::Additive | Blend::Translucent(_) | Blend::Water(_) | Blend::AlphaK(_) | Blend::AdditiveK(_) => 2,
                    };
                    if ph == phase {
                        raster_band(c, y0, y1, w, color, depth, fog, lamp_ctx);
                    }
                }
            }
        };
        let n = self.threads.min(nbands).max(1);
        if n == 1 || cmds.len() < 64 {
            work(&bins);
        } else {
            std::thread::scope(|sc| {
                for _ in 1..n {
                    sc.spawn(|| work(&bins));
                }
                work(&bins);
            });
        }
    }

    /// Copy the colour buffer into an RGBA image buffer of the same size.
    pub fn copy_to(&self, dst: &mut [u8]) {
        dst[..self.color.len()].copy_from_slice(&self.color);
    }

    /// The colour buffer as an RGBA image.
    pub fn to_image(&self) -> Image {
        let mut img = Image::new(self.w, self.h);
        img.data.copy_from_slice(&self.color);
        img
    }
}

struct LampCtx {
    lamps: Vec<Lamp>,
    focal: f32,
    cx: f32,
    cy: f32,
}

fn raster_band(c: &Cmd, y0: i32, y1: i32, w: usize, color: &mut [u8], depth: &mut [f32], fog: Option<Fog>, lamp_ctx: Option<&LampCtx>) {
    let s = &c.s;
    let (sx, sy) = (&s.sx, &s.sy);
    // the edge functions are evaluated in double precision: single precision is only good to about
    // a thousandth of a pixel there, enough to open gaps between triangles that share an edge
    let sxd = [sx[0] as f64, sx[1] as f64, sx[2] as f64];
    let syd = [sy[0] as f64, sy[1] as f64, sy[2] as f64];
    let ia = 1.0 / ((sxd[1] - sxd[0]) * (syd[2] - syd[0]) - (sxd[2] - sxd[0]) * (syd[1] - syd[0]));
    // edge functions w0, w1 (w2 = 1 - w0 - w1) as a + b*x at pixel centres, for a row at y
    let b0 = (syd[1] - syd[2]) * ia;
    let b1 = (syd[2] - syd[0]) * ia;
    let b2 = -b0 - b1;
    let c0 = (sxd[1] * syd[2] - sxd[2] * syd[1]) * ia;
    let c1 = (sxd[2] * syd[0] - sxd[0] * syd[2]) * ia;
    let d0 = (sxd[2] - sxd[1]) * ia;
    let d1 = (sxd[0] - sxd[2]) * ia;
    let (b0f, b1f, b2f) = (b0 as f32, b1 as f32, b2 as f32);
    // per-pixel increments of the interpolated attributes
    let inc = |a: &[f32; 3]| b0f * a[0] + b1f * a[1] + b2f * a[2];
    let (d_iw, d_u, d_v, d_u2, d_v2) = (inc(&s.iw), inc(&s.uo), inc(&s.vo), inc(&s.u2o), inc(&s.v2o));
    let d_l = [inc(&s.lo[0]), inc(&s.lo[1]), inc(&s.lo[2])];
    let blend = c.blend;
    let shader = c.shader;
    let level = s.level;
    let rows = (s.min_y.max(y0))..=(s.max_y.min(y1 - 1));
    for py in rows {
        let y = py as f64 + 0.5;
        let a0 = c0 + y * d0;
        let a1 = c1 + y * d1;
        let a2 = 1.0 - a0 - a1;
        // x interval where all three weights are >= 0
        let (mut lo, mut hi) = (s.min_x as f64 + 0.5, s.max_x as f64 + 0.5);
        let mut empty = false;
        for (a, b) in [(a0, b0), (a1, b1), (a2, b2)] {
            // a little slack (a thousandth of a pixel) so two triangles sharing an edge overlap by
            // rounding error instead of leaving a pixel that neither of them covers
            if b.abs() < 1e-12 {
                if a < -1e-5 {
                    empty = true;
                }
            } else if b > 0.0 {
                lo = lo.max(-a / b - 2e-3);
            } else {
                hi = hi.min(-a / b + 2e-3);
            }
        }
        if empty || lo > hi {
            continue;
        }
        let xs = ((lo - 0.5).ceil() as i32).max(s.min_x);
        let xe = ((hi - 0.5).floor() as i32).min(s.max_x);
        if xs > xe {
            continue;
        }
        let x = xs as f64 + 0.5;
        let w0 = (a0 + b0 * x) as f32;
        let w1 = (a1 + b1 * x) as f32;
        let w2 = (a2 + b2 * x) as f32;
        let mix = |a: &[f32; 3]| w0 * a[0] + w1 * a[1] + w2 * a[2];
        let mut iwp = mix(&s.iw);
        let mut up = mix(&s.uo);
        let mut vp = mix(&s.vo);
        let mut u2p = mix(&s.u2o);
        let mut v2p = mix(&s.v2o);
        let mut lp = [mix(&s.lo[0]), mix(&s.lo[1]), mix(&s.lo[2])];
        let row = (py - y0) as usize * w;
        for px in xs..=xe {
            let cur = (iwp, up, vp, u2p, v2p, lp);
            iwp += d_iw;
            up += d_u;
            vp += d_v;
            u2p += d_u2;
            v2p += d_v2;
            lp[0] += d_l[0];
            lp[1] += d_l[1];
            lp[2] += d_l[2];
            let (iw_p, u_w, v_w, u2_w, v2_w, l_w) = cur;
            if iw_p <= 0.0 {
                continue;
            }
            let di = row + px as usize;
            let z = 1.0 / iw_p;
            let dz = depth[di];
            if matches!(blend, Blend::Background | Blend::BackgroundAlpha(_)) {
                if dz != f32::INFINITY {
                    continue;
                }
            } else if z >= dz {
                continue;
            }
            let tp = shader.sample(level, u_w * z, v_w * z, u2_w * z, v2_w * z);
            let a = tp[3];
            match blend {
                Blend::Opaque | Blend::Background => {}
                Blend::Cutout => {
                    if a < 128 {
                        continue;
                    }
                }
                Blend::Alpha | Blend::Additive | Blend::BackgroundAlpha(_) => {
                    if a == 0 {
                        continue;
                    }
                }
                Blend::AlphaK(k) | Blend::AdditiveK(k) => {
                    if (a as u32 * k as u32) < 128 {
                        continue;
                    }
                }
                Blend::Translucent(_) | Blend::Water(_) => {}
            }
            let mut lit = [l_w[0] * z, l_w[1] * z, l_w[2] * z];
            let lit0 = lit;
            if let (Some(lc), Blend::Opaque | Blend::Cutout | Blend::Alpha) = (lamp_ctx, blend) {
                // the point this pixel shows, in view space; every lamp within reach adds its colour
                let (vx, vz) = ((px as f32 + 0.5 - lc.cx) / lc.focal * z, (lc.cy - (py as f32 + 0.5)) / lc.focal * z);
                for l in &lc.lamps {
                    let (dx, dy, dz) = (vx - l.p.x, z - l.p.y, vz - l.p.z);
                    let d2 = dx * dx + dy * dy + dz * dz;
                    if d2 < l.r * l.r {
                        let g = lamp_gain(d2.sqrt(), l.r);
                        lit[0] += l.col[0] * g;
                        lit[1] += l.col[1] * g;
                        lit[2] += l.col[2] * g;
                    }
                }
                // like any lit surface, a lamp can bring a surface up to its own colour and no further
                for i in 0..3 {
                    lit[i] = lit[i].min(lit0[i].max(1.0));
                }
            }
            let mut rgb = if matches!(blend, Blend::BackgroundAlpha(_)) { [tp[0] as f32, tp[1] as f32, tp[2] as f32] } else { [tp[0] as f32 * lit[0], tp[1] as f32 * lit[1], tp[2] as f32 * lit[2]] };
            if let Some(fg) = fog {
                if !matches!(blend, Blend::Background | Blend::BackgroundAlpha(_)) {
                    // Torque's haze curve: nothing before `near`, then a quick ease-out up to solid at `far`
                    let t = ((z - fg.near) / (fg.far - fg.near)).clamp(0.0, 1.0);
                    let k = 1.0 - (1.0 - t) * (1.0 - t);
                    if k > 0.0 {
                        // light that is added to the picture fades out in the haze instead of turning into the haze colour
                        let add = matches!(blend, Blend::Additive | Blend::AdditiveK(_));
                        for i in 0..3 {
                            rgb[i] = if add { rgb[i] * (1.0 - k) } else { rgb[i] * (1.0 - k) + fg.color[i] * 255.0 * k };
                        }
                    }
                }
            }
            let dst = &mut color[di * 4..di * 4 + 4];
            match blend {
                Blend::Opaque | Blend::Cutout => {
                    dst[0] = rgb[0].clamp(0.0, 255.0) as u8;
                    dst[1] = rgb[1].clamp(0.0, 255.0) as u8;
                    dst[2] = rgb[2].clamp(0.0, 255.0) as u8;
                    depth[di] = z;
                }
                Blend::Background => {
                    dst[0] = rgb[0].clamp(0.0, 255.0) as u8;
                    dst[1] = rgb[1].clamp(0.0, 255.0) as u8;
                    dst[2] = rgb[2].clamp(0.0, 255.0) as u8;
                }
                Blend::BackgroundAlpha(k) => {
                    let al = a as f32 * k as f32 / 65025.0 * (l_w[0] * z).clamp(0.0, 1.0);
                    for i in 0..3 {
                        dst[i] = (rgb[i] * al + dst[i] as f32 * (1.0 - al)).clamp(0.0, 255.0) as u8;
                    }
                }
                Blend::Alpha => {
                    let al = a as f32 / 255.0;
                    for i in 0..3 {
                        dst[i] = (rgb[i] * al + dst[i] as f32 * (1.0 - al)).clamp(0.0, 255.0) as u8;
                    }
                }
                Blend::Additive => {
                    let al = a as f32 / 255.0;
                    for i in 0..3 {
                        dst[i] = (dst[i] as f32 + rgb[i] * al).clamp(0.0, 255.0) as u8;
                    }
                }
                Blend::Translucent(k) => {
                    let al = k as f32 / 255.0;
                    for i in 0..3 {
                        dst[i] = (rgb[i] * al + dst[i] as f32 * (1.0 - al)).clamp(0.0, 255.0) as u8;
                    }
                }
                Blend::Water(k) => {
                    let al = (k as f32 / 255.0 * u2_w * z).clamp(0.0, 1.0);
                    if al > 0.002 {
                        for i in 0..3 {
                            dst[i] = (rgb[i] * al + dst[i] as f32 * (1.0 - al)).clamp(0.0, 255.0) as u8;
                        }
                    }
                }
                Blend::AlphaK(k) => {
                    let al = a as f32 / 255.0 * k as f32 / 255.0;
                    for i in 0..3 {
                        dst[i] = (rgb[i] * al + dst[i] as f32 * (1.0 - al)).clamp(0.0, 255.0) as u8;
                    }
                }
                Blend::AdditiveK(k) => {
                    let al = a as f32 / 255.0 * k as f32 / 255.0;
                    for i in 0..3 {
                        dst[i] = (dst[i] as f32 + rgb[i] * al).clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam() -> Camera {
        Camera { xf: Xform::from_axis_angle(V3::ZERO, v3(0.0, 0.0, 1.0), 0.0), fov: 90f32.to_radians(), near: 0.1, far: 100.0 }
    }

    fn px(r: &Renderer, x: usize, y: usize) -> [u8; 3] {
        let i = (y * r.w + x) * 4;
        [r.color[i], r.color[i + 1], r.color[i + 2]]
    }

    #[test]
    fn background_fills_only_uncovered_pixels_whatever_the_submission_order() {
        let red = Texture::solid([255, 0, 0, 255]);
        let green = Texture::solid([0, 255, 0, 255]);
        let mut b = Batch::new(64, 64, cam());
        let l = [1.0; 3];
        // the sky is submitted first on purpose
        b.quad(&green, [vert(v3(-50.0, 10.0, 50.0), 0.0, 0.0, l), vert(v3(50.0, 10.0, 50.0), 1.0, 0.0, l), vert(v3(50.0, 10.0, -50.0), 1.0, 1.0, l), vert(v3(-50.0, 10.0, -50.0), 0.0, 1.0, l)], Blend::Background);
        b.quad(&red, [vert(v3(-2.0, 5.0, 2.0), 0.0, 0.0, l), vert(v3(2.0, 5.0, 2.0), 1.0, 0.0, l), vert(v3(2.0, 5.0, -2.0), 1.0, 1.0, l), vert(v3(-2.0, 5.0, -2.0), 0.0, 1.0, l)], Blend::Opaque);
        let mut r = Renderer::new(64, 64);
        r.execute(&b);
        assert_eq!(px(&r, 32, 32), [255, 0, 0]);
        assert_eq!(px(&r, 2, 2), [0, 255, 0]);
    }

    #[test]
    fn threaded_and_single_threaded_output_agree() {
        let t = Texture::solid([10, 200, 90, 255]);
        let mut b = Batch::new(96, 80, cam());
        let l = [0.8; 3];
        for i in 0..200 {
            let f = i as f32 * 0.13;
            b.draw_triangle(&t, &vert(v3(f.sin() * 8.0, 6.0 + f.cos() * 2.0, f.cos() * 5.0), 0.0, 0.0, l), &vert(v3(f.cos() * 7.0, 9.0, 3.0), 1.0, 0.0, l), &vert(v3(0.0, 7.0, f.sin() * 6.0), 0.0, 1.0, l), Blend::Opaque);
        }
        let mut one = Renderer::new(96, 80);
        one.threads = 1;
        one.execute(&b);
        let mut many = Renderer::new(96, 80);
        many.threads = 4;
        many.execute(&b);
        assert_eq!(one.color, many.color);
    }

    #[test]
    fn a_retained_object_is_drawn_like_the_same_triangles_one_by_one() {
        // an object-space triangle strip with normals, placed rotated and scaled
        let tex = Texture::solid([200, 120, 60, 255]);
        let n = [0.0, -1.0, 0.0];
        let mesh = StaticMesh::new(vec![
            vert(v3(-1.0, 0.0, -1.0), 0.0, 0.0, n),
            vert(v3(0.0, 0.0, 1.0), 0.5, 1.0, n),
            vert(v3(1.0, 0.0, -1.0), 1.0, 0.0, n),
        ]);
        let xf = Xform::from_axis_angle(v3(0.0, 8.0, 0.0), v3(0.0, 0.0, 1.0), 25.0);
        let sc = v3(2.0, 1.0, 1.5);
        let light = Light { dir: v3(0.3, 0.6, -0.5).norm(), color: [1.0, 0.9, 0.8], ambient: [0.2, 0.25, 0.3] };
        let mut a = Batch::new(96, 80, cam());
        a.light = light;
        a.clear = [0, 0, 0];
        a.draw_object(&mesh, &tex, &xf, sc, Blend::Opaque);
        let mut b = Batch::new(96, 80, cam());
        b.clear = [0, 0, 0];
        let lit = |v: &Vertex| {
            let nn = xf.rot(v3(v.l[0], v.l[1], v.l[2])).norm();
            let d = (-light.dir).dot(nn).max(0.0);
            let l = [(light.ambient[0] + light.color[0] * d * 0.8).min(1.0), (light.ambient[1] + light.color[1] * d * 0.8).min(1.0), (light.ambient[2] + light.color[2] * d * 0.8).min(1.0)];
            vert(xf.apply(v3(v.p.x * sc.x, v.p.y * sc.y, v.p.z * sc.z)), v.u, v.v, l)
        };
        b.draw_triangle(&tex, &lit(&mesh.verts[0]), &lit(&mesh.verts[1]), &lit(&mesh.verts[2]), Blend::Opaque);
        let (mut ra, mut rb) = (Renderer::new(96, 80), Renderer::new(96, 80));
        ra.execute(&a);
        rb.execute(&b);
        assert_eq!(ra.color, rb.color);
        assert!(ra.color.chunks_exact(4).any(|p| p[0] != 0));
    }

    #[test]
    fn a_lamp_lights_the_surface_near_it_up_to_its_own_colour_and_leaves_the_rest_alone() {
        let tex = Texture::solid([200, 200, 200, 255]);
        let dim = [0.3; 3];
        // a wall 10 m ahead, 40 m wide, dimly lit
        fn wall<'a>(b: &mut Batch<'a>, tex: &'a Texture, dim: [f32; 3]) {
            b.quad(tex, [vert(v3(-20.0, 10.0, 10.0), 0.0, 0.0, dim), vert(v3(20.0, 10.0, 10.0), 1.0, 0.0, dim), vert(v3(20.0, 10.0, -10.0), 1.0, 1.0, dim), vert(v3(-20.0, 10.0, -10.0), 0.0, 1.0, dim)], Blend::Opaque);
        }
        let mut plain = Batch::new(128, 64, cam());
        wall(&mut plain, &tex, dim);
        let mut lit = Batch::new(128, 64, cam());
        // a white lamp 4 m in front of the wall, 5 m left of the middle, reaching 8 m
        lit.set_lamps(&[Lamp { p: v3(-5.0, 6.0, 0.0), r: 8.0, col: [1.0; 3] }]);
        wall(&mut lit, &tex, dim);
        let (mut a, mut b) = (Renderer::new(128, 64), Renderer::new(128, 64));
        a.execute(&plain);
        b.execute(&lit);
        let at = |r: &Renderer, x: usize| r.color[(32 * 128 + x) * 4];
        let base = at(&a, 64);
        assert_eq!(base, (200.0f32 * 0.3) as u8);
        // the wall point nearest the lamp is x = -5 m: 128 px for 20 m at y = 10 means 6.4 px/m... find it by brightness
        let (best, _) = (0..128).map(|x| (x, at(&b, x))).max_by_key(|(_, v)| *v).unwrap();
        assert!(at(&b, best) > base + 60, "the lamp brightens the wall beside it: {} against {}", at(&b, best), base);
        assert!(at(&b, best) <= 200, "never brighter than the surface's own colour: {}", at(&b, best));
        assert!(best < 64, "on the lamp's side of the picture");
        assert_eq!(at(&b, 127), at(&a, 127), "out of reach nothing changes");
        // the lamp is the same whichever way the camera turns: only what it reaches is lit
        let mut off = Batch::new(128, 64, cam());
        off.set_lamps(&[Lamp { p: v3(-5.0, 6.0, 0.0), r: 8.0, col: [0.0; 3] }]);
        wall(&mut off, &tex, dim);
        let mut c = Renderer::new(128, 64);
        c.execute(&off);
        assert_eq!(a.color, c.color, "a lamp with no colour is no lamp");
    }

    #[test]
    fn only_the_nearest_lamps_are_kept() {
        let mut b = Batch::new(16, 16, cam());
        let lamps: Vec<Lamp> = (0..10).map(|i| Lamp { p: v3(0.0, 10.0 + i as f32 * 20.0, 0.0), r: 5.0, col: [1.0; 3] }).collect();
        b.set_lamps(&lamps);
        let v = b.view_lamps();
        assert_eq!(v.len(), MAX_LAMPS);
        assert!(v.iter().all(|l| l.p.y < 10.0 + MAX_LAMPS as f32 * 20.0), "the nearest ones, in view space");
        assert!(lamp_gain(0.0, 8.0) > 0.99 && lamp_gain(8.0, 8.0) == 0.0 && lamp_gain(4.0, 8.0) > 0.4 && lamp_gain(4.0, 8.0) < 0.6);
    }

    fn lit_pixels(r: &Renderer) -> usize {
        r.color.chunks_exact(4).filter(|p| p[0] != 0 || p[1] != 0 || p[2] != 0).count()
    }

    fn run(b: &Batch) -> Renderer {
        let mut r = Renderer::new(64, 64);
        r.execute(b);
        r
    }

    #[test]
    fn world_triangles_wound_the_wrong_way_are_dropped_unless_culling_is_off_or_they_are_cut_outs() {
        let tex = Texture::solid([200, 200, 200, 255]);
        let l = [1.0; 3];
        let (a, b_, c) = (vert(v3(-2.0, 6.0, -2.0), 0.0, 0.0, l), vert(v3(2.0, 6.0, -2.0), 1.0, 0.0, l), vert(v3(0.0, 6.0, 2.0), 0.5, 1.0, l));
        // BL, BR, top is counter-clockwise on screen: the front of a world surface
        let tri = StaticMesh::new(vec![a, b_, c]);
        let rev = StaticMesh::new(vec![a, c, b_]);
        let mut front = Batch::new(64, 64, cam());
        front.draw_static(&tri, &tex, false);
        assert!(lit_pixels(&run(&front)) > 100, "the front face is drawn");
        assert_eq!(front.culled, 0);
        let mut back = Batch::new(64, 64, cam());
        back.draw_static(&rev, &tex, false);
        assert_eq!(lit_pixels(&run(&back)), 0, "the back face is dropped");
        assert_eq!(back.culled, 1);
        let mut cut = Batch::new(64, 64, cam());
        cut.draw_static(&rev, &tex, true);
        assert!(lit_pixels(&run(&cut)) > 100, "alpha-tested geometry is two-sided");
        let mut off = Batch::new(64, 64, cam());
        off.cull = false;
        off.draw_static(&rev, &tex, false);
        assert!(lit_pixels(&run(&off)) > 100, "culling switched off draws it");
    }

    #[test]
    fn shapes_are_front_clockwise_and_a_mirrored_scale_turns_the_rule_around() {
        let tex = Texture::solid([200, 200, 200, 255]);
        let n = [0.0, -1.0, 0.0];
        // clockwise on screen: bottom-left, top, bottom-right
        let cw = StaticMesh::new(vec![vert(v3(-1.0, 0.0, -1.0), 0.0, 0.0, n), vert(v3(0.0, 0.0, 1.0), 0.5, 1.0, n), vert(v3(1.0, 0.0, -1.0), 1.0, 0.0, n)]);
        let ccw = StaticMesh::new(vec![cw.verts[0], cw.verts[2], cw.verts[1]]);
        let xf = Xform::from_axis_angle(v3(0.0, 8.0, 0.0), v3(0.0, 0.0, 1.0), 0.0);
        let shown = |m: &std::sync::Arc<StaticMesh>, sc: V3, blend: Blend| {
            let mut b = Batch::new(64, 64, cam());
            b.draw_object(m, &tex, &xf, sc, blend);
            lit_pixels(&run(&b))
        };
        for sc in [v3(2.0, 2.0, 2.0), v3(-2.0, 2.0, 2.0), v3(2.0, 2.0, -2.0), v3(-2.0, 2.0, -2.0)] {
            // a mirrored placement mirrors the picture too, so it still counts as facing the camera
            assert!(shown(&cw, sc, Blend::Opaque) > 100, "{sc:?}: the front-facing shape is kept");
            assert_eq!(shown(&ccw, sc, Blend::Opaque), 0, "{sc:?}: the back-facing shape is dropped");
        }
        // blended shapes (ghosts, glass, shadows) are seen from both sides
        assert!(shown(&ccw, v3(2.0, 2.0, 2.0), Blend::AdditiveK(128)) > 100);
    }

    #[test]
    fn added_light_fades_out_in_fog_instead_of_taking_the_fog_colour() {
        let tex = Texture::solid([255, 255, 255, 255]);
        let l = [1.0; 3];
        let quad_at = |y: f32| [vert(v3(-3.0, y, -3.0), 0.0, 0.0, l), vert(v3(-3.0, y, 3.0), 0.0, 1.0, l), vert(v3(3.0, y, 3.0), 1.0, 1.0, l), vert(v3(3.0, y, -3.0), 1.0, 0.0, l)];
        let fog = Some(Fog { color: [0.0, 0.5, 1.0], near: 5.0, far: 50.0 });
        let centre = |r: &Renderer| {
            let i = (32 * r.w + 32) * 4;
            [r.color[i], r.color[i + 1], r.color[i + 2]]
        };
        let draw = |y: f32, blend: Blend| {
            let mut b = Batch::new(64, 64, cam());
            b.fog = fog;
            b.quad(&tex, quad_at(y), blend);
            centre(&run(&b))
        };
        // far inside the haze a light adds nothing (it does not add the blue of the haze either) ...
        let far = draw(48.0, Blend::AdditiveK(255));
        assert!(far[0] < 6 && far[1] < 6 && far[2] < 6, "{far:?}");
        // ... near it adds in full, and a solid surface still turns into haze
        let near = draw(3.0, Blend::AdditiveK(255));
        assert!(near.iter().all(|c| *c > 240), "{near:?}");
        let solid = draw(48.0, Blend::Opaque);
        assert!(solid[2] > 200 && solid[0] < 40, "{solid:?}");
    }

    #[test]
    fn retained_meshes_out_of_view_are_skipped_and_freed_when_dropped() {
        let tex = Texture::solid([255, 255, 255, 255]);
        let mesh = StaticMesh::new(vec![vert(v3(-1.0, -30.0, 0.0), 0.0, 0.0, [1.0; 3]), vert(v3(1.0, -30.0, 0.0), 0.0, 0.0, [1.0; 3]), vert(v3(0.0, -30.0, 1.0), 0.0, 0.0, [1.0; 3])]);
        let mut b = Batch::new(64, 64, cam());
        b.gpu = true;
        b.draw_static(&mesh, &tex, false);
        assert!(b.retained().is_empty(), "a mesh behind the camera was recorded");
        let id = mesh.id;
        drop(mesh);
        assert!(take_dead_meshes().contains(&id));
    }
}
