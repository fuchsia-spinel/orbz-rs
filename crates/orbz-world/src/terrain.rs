//! Terrain blocks (`.ter` version 3): a 256x256 height field with up to eight blended materials.
//!
//! Layout: u8 version; 65536 u16 heights (11.5 fixed point); 65536 u8 square flags (bit 7 is the editor's "modified" mark, not a hole; bit 3 would be empty);
//! eight length-prefixed material names; one 256x256 u8 alpha map per non-empty name; then the
//! editor's texture/height script strings (ignored).

use crate::math::*;
use crate::raster::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub const BLOCK: usize = 256;
const CHUNK: usize = 8;

pub struct Terrain {
    pub heights: Vec<u16>,
    pub flags: Vec<u8>,
    pub material_names: Vec<String>,
    /// alpha maps for the non-empty materials, in order
    pub alphas: Vec<Vec<u8>>,
    /// the same maps interleaved per square (one cache line fetch gives every layer)
    pub packed: Vec<[u8; 8]>,
    pub origin: V3,
    pub square: f32,
    /// squares per material tile
    pub tile_squares: f32,
    /// unique per block, so a GPU backend can cache the alpha maps
    pub id: u64,
    /// scales the distances at which the level of detail drops (1 = normal)
    pub lod_scale: f32,
    /// baked sunlight per grid point (255 = lit); empty until `bake_shadows` runs
    pub shadow: Vec<u8>,
    /// the highest point of the block
    pub top: f32,
    /// chunk meshes already built, by chunk, detail step and the neighbours' steps (they stay valid while the
    /// heights, the light and the baked shadows do)
    cache: Mutex<HashMap<ChunkKey, Arc<StaticMesh>>>,
}

type ChunkKey = (u16, u16, u8, [u8; 4]);
/// More cached chunk meshes than this and the cache starts over (a camera flying about builds each detail level once).
const CACHE_LIMIT: usize = 8000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// direction the light travels
    pub dir: V3,
    pub color: [f32; 3],
    pub ambient: [f32; 3],
}

impl Terrain {
    pub fn parse(d: &[u8], origin: V3, square: f32) -> Result<Terrain, String> {
        let n = BLOCK * BLOCK;
        if d.len() < 1 + n * 3 || d[0] != 3 {
            return Err(format!("unsupported terrain file (version {}, {} bytes)", d.first().copied().unwrap_or(0), d.len()));
        }
        let mut o = 1;
        let heights: Vec<u16> = d[o..o + n * 2].chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        o += n * 2;
        let flags = d[o..o + n].to_vec();
        o += n;
        let mut names = Vec::new();
        for _ in 0..8 {
            let l = *d.get(o).ok_or("truncated material list")? as usize;
            let s = d.get(o + 1..o + 1 + l).ok_or("truncated material name")?;
            names.push(String::from_utf8_lossy(s).to_string());
            o += 1 + l;
        }
        let used = names.iter().filter(|s| !s.is_empty()).count();
        let mut alphas = Vec::new();
        for _ in 0..used {
            alphas.push(d.get(o..o + n).ok_or("truncated alpha map")?.to_vec());
            o += n;
        }
        let mut packed = vec![[0u8; 8]; n];
        for (l, map) in alphas.iter().enumerate().take(8) {
            for (i, a) in map.iter().enumerate() {
                packed[i][l] = *a;
            }
        }
        let top = origin.z + heights.iter().copied().max().unwrap_or(0) as f32 * (1.0 / 32.0);
        Ok(Terrain { top, heights, flags, material_names: names.into_iter().filter(|s| !s.is_empty()).collect(), alphas, packed, origin, square, tile_squares: 8.0, id: next_id(), lod_scale: 1.0, shadow: Vec::new(), cache: Mutex::new(HashMap::new()) })
    }

    #[inline]
    fn hi(&self, x: i32, y: i32) -> f32 {
        let i = ((y as usize) & 255) * BLOCK + ((x as usize) & 255);
        self.heights[i] as f32 * (1.0 / 32.0)
    }

    pub fn size(&self) -> f32 {
        BLOCK as f32 * self.square
    }

    /// Height at a world position (bilinear in the block's local square grid, as a triangulated surface).
    pub fn height_at(&self, wx: f32, wy: f32) -> Option<f32> {
        let gx = (wx - self.origin.x) / self.square;
        let gy = (wy - self.origin.y) / self.square;
        if gx < 0.0 || gy < 0.0 || gx >= BLOCK as f32 || gy >= BLOCK as f32 {
            return None;
        }
        let (x, y) = (gx.floor() as i32, gy.floor() as i32);
        let (fx, fy) = (gx - x as f32, gy - y as f32);
        let (h00, h10, h01, h11) = (self.hi(x, y), self.hi(x + 1, y), self.hi(x, y + 1), self.hi(x + 1, y + 1));
        // the square is split along the (0,0)-(1,1) diagonal... keep it simple: bilinear
        let h = h00 * (1.0 - fx) * (1.0 - fy) + h10 * fx * (1.0 - fy) + h01 * (1.0 - fx) * fy + h11 * fx * fy;
        Some(h + self.origin.z)
    }

    pub fn normal_at_grid(&self, x: i32, y: i32) -> V3 {
        let dx = self.hi(x + 1, y) - self.hi(x - 1, y);
        let dy = self.hi(x, y + 1) - self.hi(x, y - 1);
        v3(-dx / (2.0 * self.square), -dy / (2.0 * self.square), 1.0).norm()
    }

    pub fn is_empty_square(&self, x: i32, y: i32) -> bool {
        self.flags[((y as usize) & 255) * BLOCK + ((x as usize) & 255)] & 0x08 != 0
    }

    /// A grid vertex. `own` is the chunk's step and `nb` the steps of the neighbouring chunks
    /// (west, east, south, north): along an edge shared with a coarser chunk the vertices between
    /// the coarse chunk's vertices lie on its straight edge, so the two meshes meet without cracks.
    fn vertex(&self, x: i32, y: i32, light: &Light, chunk: (i32, i32), own: i32, nb: [i32; 4]) -> Vertex {
        let (x0, y0) = chunk;
        let mut h = self.hi(x, y);
        let snap = |along: i32, coarse: i32, f: &dyn Fn(i32) -> f32| -> Option<f32> {
            let k = along.rem_euclid(coarse);
            if coarse > own && k != 0 {
                let base = along - k;
                let (a, b) = (f(base), f(base + coarse));
                Some(a + (b - a) * (k as f32 / coarse as f32))
            } else {
                None
            }
        };
        if x == x0 {
            h = snap(y, nb[0], &|yy| self.hi(x, yy)).unwrap_or(h);
        } else if x == x0 + CHUNK as i32 {
            h = snap(y, nb[1], &|yy| self.hi(x, yy)).unwrap_or(h);
        }
        if y == y0 {
            h = snap(x, nb[2], &|xx| self.hi(xx, y)).unwrap_or(h);
        } else if y == y0 + CHUNK as i32 {
            h = snap(x, nb[3], &|xx| self.hi(xx, y)).unwrap_or(h);
        }
        let p = v3(self.origin.x + x as f32 * self.square, self.origin.y + y as f32 * self.square, self.origin.z + h);
        let n = self.normal_at_grid(x, y);
        let d = (-light.dir).dot(n).max(0.0) * self.sun_at(x, y);
        let l = [
            (light.ambient[0] + light.color[0] * d).min(1.0),
            (light.ambient[1] + light.color[1] * d).min(1.0),
            (light.ambient[2] + light.color[2] * d).min(1.0),
        ];
        Vertex { p, u: x as f32 / self.tile_squares, v: y as f32 / self.tile_squares, u2: x as f32, v2: y as f32, l }
    }

    /// Detail step of a chunk by its distance from the camera.
    fn step_at(&self, cams: V3, cx: usize, cy: usize) -> i32 {
        let dist = (self.chunk_center(cx, cy) - cams).len() / self.lod_scale;
        if dist < 220.0 {
            1
        } else if dist < 520.0 {
            2
        } else if dist < 1000.0 {
            4
        } else {
            8
        }
    }

    /// Draw the terrain with distance-based detail.
    pub fn draw<'a>(&'a self, r: &mut Batch<'a>, shader: &'a TerrainShader<'a>, light: &Light) {
        let cams = r.cam.xf.p;
        let chunks = BLOCK / CHUNK;
        // draw nearest first (cheap early-z)
        let mut order: Vec<(f32, usize, usize)> = Vec::new();
        for cy in 0..chunks {
            for cx in 0..chunks {
                // the bounding sphere must hold the chunk's whole height range: a cliff wall (a pit in the middle of a
                // hill) is far taller than the chunk is wide, and a sphere around the middle sample alone loses its foot
                // or its top, so the wall vanished from a camera standing next to it
                let (bc, radius) = self.chunk_bounds(cx, cy);
                if !r.sphere_visible(bc, radius) {
                    continue;
                }
                order.push(((self.chunk_center(cx, cy) - cams).len(), cx, cy));
            }
        }
        order.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let light = *light;
        for (_, cx, cy) in order {
            let step = self.step_at(cams, cx, cy);
            let at = |dx: i32, dy: i32| {
                let (nx, ny) = (cx as i32 + dx, cy as i32 + dy);
                if nx < 0 || ny < 0 || nx >= chunks as i32 || ny >= chunks as i32 {
                    step
                } else {
                    self.step_at(cams, nx as usize, ny as usize)
                }
            };
            let nb = [at(-1, 0), at(1, 0), at(0, -1), at(0, 1)];
            let key: ChunkKey = (cx as u16, cy as u16, step as u8, [nb[0] as u8, nb[1] as u8, nb[2] as u8, nb[3] as u8]);
            let mesh = {
                let mut cache = self.cache.lock().unwrap();
                if cache.len() > CACHE_LIMIT {
                    cache.clear();
                }
                cache.entry(key).or_insert_with(|| self.chunk_mesh(cx, cy, step, nb, &light)).clone()
            };
            r.draw_static(&mesh, shader, false);
        }
    }

    /// The triangles of one chunk at one detail level, world space, lit.
    fn chunk_mesh(&self, cx: usize, cy: usize, step: i32, nb: [i32; 4], light: &Light) -> Arc<StaticMesh> {
        let (x0, y0) = ((cx * CHUNK) as i32, (cy * CHUNK) as i32);
        let mut verts = Vec::with_capacity(CHUNK * CHUNK * 6 / (step * step) as usize);
        let mut y = y0;
        while y < y0 + CHUNK as i32 {
            let mut x = x0;
            while x < x0 + CHUNK as i32 {
                if !self.is_empty_square(x, y) {
                    let v = |xx: i32, yy: i32| self.vertex(xx, yy, light, (x0, y0), step, nb);
                    let (a, b, c, d) = (v(x, y), v(x + step, y), v(x + step, y + step), v(x, y + step));
                    verts.extend_from_slice(&[a, b, c, a, c, d]);
                }
                x += step;
            }
            y += step;
        }
        StaticMesh::new(verts)
    }

    /// Forget the built chunk meshes (after the shadows or the heights changed).
    pub fn clear_cache(&self) {
        self.cache.lock().unwrap().clear();
    }

    /// Bounding sphere (centre, radius) of every triangle a chunk can draw at any level of detail: the box of the chunk's
    /// squares and of the heights at their corners (vertices on a shared edge are snapped between samples of that edge,
    /// which never leaves their range).
    fn chunk_bounds(&self, cx: usize, cy: usize) -> (V3, f32) {
        let (x0, y0) = (cx * CHUNK, cy * CHUNK);
        let (mut lo, mut hi) = (u16::MAX, 0u16);
        for y in y0..=y0 + CHUNK {
            for x in x0..=x0 + CHUNK {
                let h = self.heights[(y & 255) * BLOCK + (x & 255)];
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
        let half = CHUNK as f32 * self.square * 0.5;
        let hz = (hi - lo) as f32 * (1.0 / 64.0);
        let c = v3(
            self.origin.x + x0 as f32 * self.square + half,
            self.origin.y + y0 as f32 * self.square + half,
            self.origin.z + (lo as f32 + hi as f32) * (1.0 / 64.0),
        );
        (c, (2.0 * half * half + hz * hz).sqrt() + 1.0)
    }

    fn chunk_center(&self, cx: usize, cy: usize) -> V3 {
        let x = (cx * CHUNK + CHUNK / 2) as i32;
        let y = (cy * CHUNK + CHUNK / 2) as i32;
        v3(self.origin.x + x as f32 * self.square, self.origin.y + y as f32 * self.square, self.origin.z + self.hi(x, y))
    }
}

pub struct TerrainShader<'a> {
    pub t: &'a Terrain,
    pub mats: Vec<&'a Texture>,
}

impl Shader for TerrainShader<'_> {
    fn gpu(&self) -> GpuSrc<'_> {
        GpuSrc::Terrain(self.t, &self.mats)
    }
    fn size(&self) -> (f32, f32) {
        self.mats.first().map(|m| (m.w() as f32, m.h() as f32)).unwrap_or((256.0, 256.0))
    }
    fn levels(&self) -> usize {
        self.mats.iter().map(|m| m.mips.len()).min().unwrap_or(1)
    }
    #[inline]
    fn sample(&self, level: usize, u: f32, v: f32, u2: f32, v2: f32) -> [u8; 4] {
        let n = self.mats.len().min(self.t.alphas.len()).min(8);
        if n == 0 {
            return [255, 0, 255, 255];
        }
        // bilinear blend weights of the four surrounding alpha samples, 8.8 fixed point
        let (x, y) = ((u2 + 1024.0) as i32 - 1024, (v2 + 1024.0) as i32 - 1024);
        let fxi = ((u2 - x as f32) * 256.0).clamp(0.0, 256.0) as u32;
        let fyi = ((v2 - y as f32) * 256.0).clamp(0.0, 256.0) as u32;
        let (x0, y0) = ((x & 255) as usize, (y & 255) as usize);
        let (x1, y1) = ((x0 + 1) & 255, (y0 + 1) & 255);
        let p = &self.t.packed;
        let (c00, c10, c01, c11) = (&p[y0 * BLOCK + x0], &p[y0 * BLOCK + x1], &p[y1 * BLOCK + x0], &p[y1 * BLOCK + x1]);
        let (w00, w10, w01, w11) = ((256 - fxi) * (256 - fyi), fxi * (256 - fyi), (256 - fxi) * fyi, fxi * fyi);
        let mut acc = [0u64; 3];
        let mut total = 0u64;
        for i in 0..n {
            let mut a = c00[i] as u32 * w00 + c10[i] as u32 * w10 + c01[i] as u32 * w01 + c11[i] as u32 * w11;
            if i == 0 {
                a = a.max(65536);
            }
            if a == 0 {
                continue;
            }
            let m = self.mats[i];
            let tp = m.sample(level.min(m.mips.len() - 1), u, v, 0.0, 0.0);
            let a = a as u64;
            acc[0] += tp[0] as u64 * a;
            acc[1] += tp[1] as u64 * a;
            acc[2] += tp[2] as u64 * a;
            total += a;
        }
        if total == 0 {
            return [0, 0, 0, 255];
        }
        [(acc[0] / total) as u8, (acc[1] / total) as u8, (acc[2] / total) as u8, 255]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bumpy() -> Terrain {
        let n = BLOCK * BLOCK;
        let mut d = vec![3u8];
        for i in 0..n {
            let (x, y) = ((i % BLOCK) as f32, (i / BLOCK) as f32);
            // sharp small-scale relief: a coarse level of detail would sag away from it
            let h = (((x * 1.3).sin() * (y * 0.9).cos() * 2.0) + (x * 0.05).sin() * 6.0 + 20.0) * 32.0;
            d.extend_from_slice(&(h as u16).to_le_bytes());
        }
        d.extend(std::iter::repeat(0u8).take(n));
        for k in 0..8 {
            let name = if k == 0 { "m".to_string() } else { String::new() };
            d.push(name.len() as u8);
            d.extend_from_slice(name.as_bytes());
        }
        d.extend(std::iter::repeat(255u8).take(n));
        Terrain::parse(&d, v3(0.0, 0.0, 0.0), 2.0).unwrap()
    }

    /// Looking straight down at a block whose chunks use different levels of detail there must be no
    /// holes: every pixel is terrain, none is the clear colour.
    fn holes(lod_scale: f32, height: f32, fov_deg: f32) -> usize {
        let mut t = bumpy();
        t.lod_scale = lod_scale;
        let m = Texture::solid([10, 200, 10, 255]);
        let shader = TerrainShader { t: &t, mats: vec![&m] };
        let light = Light { dir: v3(0.0, 0.0, -1.0), color: [1.0; 3], ambient: [0.5; 3] };
        let eye = v3(256.0, 256.0, height);
        let cam = Camera { xf: Xform::look_at(eye, v3(256.0, 256.0, 0.0)), fov: fov_deg.to_radians(), near: 0.5, far: 3000.0 };
        let mut b = Batch::new(240, 240, cam);
        b.clear = [255, 0, 255];
        t.draw(&mut b, &shader, &light);
        let mut r = Renderer::new(240, 240);
        r.execute(&b);
        r.color.chunks_exact(4).filter(|p| p[0] == 255 && p[1] == 0 && p[2] == 255).count()
    }

    #[test]
    fn level_of_detail_borders_have_no_cracks() {
        // fine next to medium
        assert_eq!(holes(1.0, 200.0, 100.0), 0);
        // all four levels at once, steps 1/2/4/8 side by side
        assert_eq!(holes(0.18, 200.0, 100.0), 0);
        assert_eq!(holes(0.1, 250.0, 90.0), 0);
        // uniform detail
        assert_eq!(holes(1.0, 100.0, 40.0), 0);
    }

    /// The terrain files mark squares the editor touched with bit 7 (the same 148 squares in every
    /// level); those are not holes, and drawing them as holes left a see-through, still solid disc.
    #[test]
    fn squares_with_the_editors_modified_mark_are_drawn() {
        let mut t = bumpy();
        for f in t.flags.iter_mut() {
            *f = 0x80;
        }
        assert!(!t.is_empty_square(10, 10));
        let m = Texture::solid([10, 200, 10, 255]);
        let shader = TerrainShader { t: &t, mats: vec![&m] };
        let light = Light { dir: v3(0.0, 0.0, -1.0), color: [1.0; 3], ambient: [0.5; 3] };
        let cam = Camera { xf: Xform::look_at(v3(256.0, 256.0, 200.0), v3(256.0, 256.0, 0.0)), fov: 100f32.to_radians(), near: 0.5, far: 3000.0 };
        let mut b = Batch::new(120, 120, cam);
        b.clear = [255, 0, 255];
        t.draw(&mut b, &shader, &light);
        let mut r = Renderer::new(120, 120);
        r.execute(&b);
        assert_eq!(r.color.chunks_exact(4).filter(|p| p[0] == 255 && p[2] == 255).count(), 0);
    }

    fn count_tris(t: &Terrain, eye: V3, gpu: bool) -> usize {
        let _ = gpu;
        let m = Texture::solid([10, 200, 10, 255]);
        let shader = TerrainShader { t, mats: vec![&m] };
        let light = Light { dir: v3(0.0, 0.0, -1.0), color: [1.0; 3], ambient: [0.5; 3] };
        let cam = Camera { xf: Xform::look_at(eye, v3(256.0, 256.0, 0.0)), fov: 90f32.to_radians(), near: 0.5, far: 3000.0 };
        let mut b = Batch::new(120, 120, cam);
        b.gpu = gpu;
        t.draw(&mut b, &shader, &light);
        b.triangles()
    }

    /// The chunk meshes are built once: the second frame from the same place reuses them, and a frame from a
    /// place with other levels of detail adds only the variants it needs.
    #[test]
    fn chunk_meshes_are_built_once_and_reused() {
        let t = bumpy();
        let cached = |t: &Terrain| t.cache.lock().unwrap().len();
        assert_eq!(cached(&t), 0);
        let a = count_tris(&t, v3(256.0, 256.0, 300.0), true);
        let built = cached(&t);
        assert!(built > 50, "{built}");
        let ids: Vec<u64> = t.cache.lock().unwrap().values().map(|m| m.id).collect();
        let b = count_tris(&t, v3(256.0, 256.0, 300.0), true);
        assert_eq!(a, b);
        assert_eq!(cached(&t), built, "the same view built more meshes");
        let mut again: Vec<u64> = t.cache.lock().unwrap().values().map(|m| m.id).collect();
        let mut ids = ids;
        ids.sort();
        again.sort();
        assert_eq!(ids, again, "a mesh was rebuilt");
        // a different place needs other chunks
        count_tris(&t, v3(60.0, 60.0, 80.0), true);
        assert!(cached(&t) > built);
    }

    /// A frame drawn from cached chunk meshes is the same picture as one drawn from freshly built ones, and the
    /// cache is dropped on request (the dropped meshes are reported so a renderer frees what it uploaded).
    #[test]
    fn cached_chunks_draw_the_same_picture_as_fresh_ones() {
        let t = bumpy();
        let m = Texture::solid([10, 200, 10, 255]);
        let shader = TerrainShader { t: &t, mats: vec![&m] };
        let light = Light { dir: v3(0.3, 0.2, -0.9).norm(), color: [1.0; 3], ambient: [0.4; 3] };
        let frame = || {
            let cam = Camera { xf: Xform::look_at(v3(200.0, 180.0, 120.0), v3(256.0, 256.0, 10.0)), fov: 80f32.to_radians(), near: 0.5, far: 3000.0 };
            let mut b = Batch::new(160, 120, cam);
            b.clear = [0, 0, 0];
            t.draw(&mut b, &shader, &light);
            let mut r = Renderer::new(160, 120);
            r.execute(&b);
            r.color
        };
        let fresh = frame();
        assert!(!t.cache.lock().unwrap().is_empty());
        let cached = frame();
        assert!(fresh == cached, "reusing the chunk meshes changed the picture");
        let _ = take_dead_meshes();
        t.clear_cache();
        assert!(t.cache.lock().unwrap().is_empty());
        assert!(take_dead_meshes().len() > 10);
        assert!(frame() == fresh);
        assert!(fresh.chunks_exact(4).any(|p| p[1] > 100));
    }

    /// A pit in a hill: its wall is taller than the chunk is wide. Looking sideways at the wall from the bottom of the pit must
    /// still draw the chunks that hold it (the culling sphere used to be centred on one height sample and 88 m wide).
    #[test]
    fn a_tall_cliff_is_not_culled_from_beside_it() {
        let mut t = bumpy();
        // flat 100 m plateau with a 150 m deep square pit, 5 squares wide, in chunk (16, 16)
        for y in 0..BLOCK {
            for x in 0..BLOCK {
                let pit = (130..135).contains(&x) && (130..135).contains(&y);
                t.heights[y * BLOCK + x] = ((if pit { 0.0 } else { 150.0 }) * 32.0) as u16;
            }
        }
        t.square = 8.0;
        t.origin = v3(0.0, 0.0, 0.0);
        let (c, r) = t.chunk_bounds(16, 16);
        // the wall's top, its foot and the pit's far corner are all inside the sphere
        for p in [v3(128.0 * 8.0, 128.0 * 8.0, 150.0), v3(133.0 * 8.0, 133.0 * 8.0, 0.0), v3(136.0 * 8.0, 136.0 * 8.0, 150.0)] {
            assert!((p - c).len() <= r, "{p:?} is outside the chunk's bounding sphere ({c:?}, {r})");
        }
        let eye = v3(132.0 * 8.0, 132.0 * 8.0, 5.0);
        let cam = Camera { xf: Xform::look_at(eye, v3(137.0 * 8.0, 132.0 * 8.0, 40.0)), fov: 60f32.to_radians(), near: 0.5, far: 3000.0 };
        let b = Batch::new(120, 120, cam);
        assert!(b.sphere_visible(c, r), "the pit's wall was culled from inside the pit");
    }

    /// Chunks outside the view are not drawn (a camera looking away sees none).
    #[test]
    fn chunks_behind_the_camera_are_culled() {
        let t = bumpy();
        let m = Texture::solid([10, 200, 10, 255]);
        let shader = TerrainShader { t: &t, mats: vec![&m] };
        let light = Light { dir: v3(0.0, 0.0, -1.0), color: [1.0; 3], ambient: [0.5; 3] };
        let eye = v3(256.0, 256.0, 300.0);
        let tris = |target: V3| {
            let cam = Camera { xf: Xform::look_at(eye, target), fov: 60f32.to_radians(), near: 0.5, far: 3000.0 };
            let mut b = Batch::new(120, 120, cam);
            b.gpu = true;
            t.draw(&mut b, &shader, &light);
            b.triangles()
        };
        let down = tris(v3(256.0, 256.0, 0.0));
        let up = tris(v3(256.0, 256.0, 700.0));
        assert!(down > 0);
        assert_eq!(up, 0, "looking at the sky still drew {up} terrain triangles");
    }
}
