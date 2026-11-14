//! Sun shadows: the mission's light is baked into the interiors and the terrain when a mission loads,
//! so a pillar darkens the platform behind it and a hill darkens its own far side.

use crate::math::*;
use crate::terrain::{Terrain, BLOCK};

/// Triangles that block the sun, in a 2D grid over the ground plane.
pub struct Occluders {
    tris: Vec<[V3; 3]>,
    min: (f32, f32),
    cell: f32,
    nx: usize,
    ny: usize,
    grid: Vec<Vec<u32>>,
    pub zmax: f32,
}

const CELL: f32 = 16.0;

impl Occluders {
    pub fn new(tris: Vec<[V3; 3]>) -> Occluders {
        let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        let mut zmax = f32::MIN;
        for t in &tris {
            for p in t {
                lo = (lo.0.min(p.x), lo.1.min(p.y));
                hi = (hi.0.max(p.x), hi.1.max(p.y));
                zmax = zmax.max(p.z);
            }
        }
        if tris.is_empty() {
            return Occluders { tris, min: (0.0, 0.0), cell: CELL, nx: 0, ny: 0, grid: Vec::new(), zmax: 0.0 };
        }
        let nx = (((hi.0 - lo.0) / CELL).ceil() as usize + 1).min(512);
        let ny = (((hi.1 - lo.1) / CELL).ceil() as usize + 1).min(512);
        let cell = CELL.max((hi.0 - lo.0) / nx as f32 + 0.01).max((hi.1 - lo.1) / ny as f32 + 0.01);
        let mut o = Occluders { tris, min: lo, cell, nx, ny, grid: vec![Vec::new(); nx * ny], zmax };
        for i in 0..o.tris.len() {
            let t = o.tris[i];
            let (x0, x1) = (t[0].x.min(t[1].x).min(t[2].x), t[0].x.max(t[1].x).max(t[2].x));
            let (y0, y1) = (t[0].y.min(t[1].y).min(t[2].y), t[0].y.max(t[1].y).max(t[2].y));
            let (cx0, cx1) = (o.cx(x0), o.cx(x1));
            let (cy0, cy1) = (o.cy(y0), o.cy(y1));
            for cy in cy0..=cy1 {
                for cx in cx0..=cx1 {
                    o.grid[cy * nx + cx].push(i as u32);
                }
            }
        }
        o
    }

    fn cx(&self, x: f32) -> usize {
        (((x - self.min.0) / self.cell).floor().max(0.0) as usize).min(self.nx.saturating_sub(1))
    }
    fn cy(&self, y: f32) -> usize {
        (((y - self.min.1) / self.cell).floor().max(0.0) as usize).min(self.ny.saturating_sub(1))
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }

    /// Does the ray from `o` along unit `d` hit a triangle within `tmax`?
    pub fn hit(&self, o: V3, d: V3, tmax: f32) -> bool {
        if self.tris.is_empty() {
            return false;
        }
        let tmax = if d.z > 1e-3 { tmax.min((self.zmax - o.z) / d.z) } else { tmax };
        if tmax <= 0.0 {
            return false;
        }
        let mut seen: Vec<u32> = Vec::new();
        let step = self.cell * 0.5;
        let mut t: f32 = 0.0;
        let mut last = usize::MAX;
        loop {
            let t_here = t.min(tmax);
            let p = o + d * t_here;
            if p.x >= self.min.0 - self.cell && p.y >= self.min.1 - self.cell && p.x <= self.min.0 + self.nx as f32 * self.cell + self.cell && p.y <= self.min.1 + self.ny as f32 * self.cell + self.cell {
                let c = self.cy(p.y) * self.nx + self.cx(p.x);
                if c != last {
                    last = c;
                    for &i in &self.grid[c] {
                        if seen.contains(&i) {
                            continue;
                        }
                        seen.push(i);
                        if ray_tri(o, d, &self.tris[i as usize]).map(|t| t <= tmax).unwrap_or(false) {
                            return true;
                        }
                    }
                }
            }
            if t_here >= tmax {
                return false;
            }
            t += step;
        }
    }
}

/// Möller–Trumbore, both sides; the distance along the ray.
fn ray_tri(o: V3, d: V3, t: &[V3; 3]) -> Option<f32> {
    let e1 = t[1] - t[0];
    let e2 = t[2] - t[0];
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let s = o - t[0];
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = d.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let dist = e2.dot(q) * inv;
    if dist > 1e-3 {
        Some(dist)
    } else {
        None
    }
}

/// Everything that can shade a point.
pub struct Sun<'a> {
    /// unit vector from the scene towards the sun
    pub to_sun: V3,
    pub occluders: &'a Occluders,
    pub terrain: Option<&'a Terrain>,
}

const REACH: f32 = 900.0;

impl<'a> Sun<'a> {
    /// Is the sun visible from `p`? (`p` should already be nudged off its own surface.)
    pub fn lit(&self, p: V3) -> bool {
        if let Some(t) = self.terrain {
            // march over the height field
            // above the highest ground there is nothing left to hit
            let reach = if self.to_sun.z > 1e-3 { ((t.top + 0.5 - p.z) / self.to_sun.z).clamp(0.0, REACH) } else { REACH };
            let mut s = 2.0f32;
            while s < reach {
                let q = p + self.to_sun * s;
                if let Some(h) = t.height_at(q.x, q.y) {
                    if q.z < h {
                        return false;
                    }
                }
                s += if s < 60.0 { 2.0 } else { 6.0 };
            }
        }
        !self.occluders.hit(p, self.to_sun, REACH)
    }
}

impl Terrain {
    /// Bakes the sun's shadow into one value per grid point (255 = fully lit), softened over neighbours.
    pub fn bake_shadows(&mut self, occluders: &Occluders, to_sun: V3) {
        let mut raw = vec![255u8; BLOCK * BLOCK];
        self.shadow_rows(occluders, to_sun, &mut raw, 0, BLOCK);
        self.finish_shadows(&raw);
    }

    /// The first stage of [`Terrain::bake_shadows`] for the grid rows `y0..y1`, so a caller can spread the work over frames:
    /// `raw` starts as `BLOCK * BLOCK` bytes of 255 and the rows are filled in any order.
    pub fn shadow_rows(&self, occluders: &Occluders, to_sun: V3, raw: &mut [u8], y0: usize, y1: usize) {
        let sun = Sun { to_sun, occluders, terrain: Some(self) };
        // surface points are nudged up a little so a slope doesn't shade itself
        for y in y0..y1.min(BLOCK) {
            for x in 0..BLOCK {
                let h = self.heights[y * BLOCK + x] as f32 * (1.0 / 32.0);
                let p = v3(self.origin.x + x as f32 * self.square, self.origin.y + y as f32 * self.square, self.origin.z + h + 0.4);
                if !sun.lit(p) {
                    raw[y * BLOCK + x] = 0;
                }
            }
        }
    }

    /// The second stage: softens `raw` over the neighbours and keeps it as the block's baked shadow.
    pub fn finish_shadows(&mut self, raw: &[u8]) {
        let mut out = vec![255u8; BLOCK * BLOCK];
        for y in 0..BLOCK {
            for x in 0..BLOCK {
                let mut s = 0u32;
                let mut n = 0u32;
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let (xx, yy) = (x as i32 + dx, y as i32 + dy);
                        if xx >= 0 && yy >= 0 && (xx as usize) < BLOCK && (yy as usize) < BLOCK {
                            let w = if dx == 0 && dy == 0 { 4 } else if dx == 0 || dy == 0 { 2 } else { 1 };
                            s += raw[yy as usize * BLOCK + xx as usize] as u32 * w;
                            n += w;
                        }
                    }
                }
                out[y * BLOCK + x] = (s / n.max(1)) as u8;
            }
        }
        self.shadow = out;
        self.clear_cache();
    }

    /// The baked sunlight fraction at a grid point (1 when nothing has been baked).
    pub fn sun_at(&self, x: i32, y: i32) -> f32 {
        if self.shadow.is_empty() {
            return 1.0;
        }
        self.shadow[((y as usize) & 255) * BLOCK + ((x as usize) & 255)] as f32 * (1.0 / 255.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// a 4 x 4 wall standing at x = 10 (facing east/west)
    fn wall() -> Occluders {
        let (a, b, c, d) = (v3(10.0, -2.0, 0.0), v3(10.0, 2.0, 0.0), v3(10.0, 2.0, 4.0), v3(10.0, -2.0, 4.0));
        Occluders::new(vec![[a, b, c], [a, c, d]])
    }

    fn flat_block() -> Terrain {
        let n = BLOCK * BLOCK;
        let mut d = vec![3u8];
        d.extend(std::iter::repeat(0u8).take(n * 2));
        d.extend(std::iter::repeat(0u8).take(n));
        for k in 0..8 {
            let name = if k == 0 { "m" } else { "" };
            d.push(name.len() as u8);
            d.extend_from_slice(name.as_bytes());
        }
        d.extend(std::iter::repeat(255u8).take(n));
        Terrain::parse(&d, v3(0.0, 0.0, 0.0), 8.0).unwrap()
    }

    #[test]
    fn a_wall_shades_the_ground_behind_it_but_not_beside_it() {
        let occ = wall();
        // the sun is in the east and 45 degrees up
        let sun = Sun { to_sun: v3(1.0, 0.0, 1.0).norm(), occluders: &occ, terrain: None };
        assert!(!sun.lit(v3(12.0 - 4.0 + 1.5, 0.0, 0.1)), "just west of the wall, in its shadow");
        assert!(sun.lit(v3(20.0, 0.0, 0.1)), "east of the wall the sun arrives");
        assert!(sun.lit(v3(6.0, 8.0, 0.1)), "beside the wall");
        assert!(sun.lit(v3(0.0, 0.0, 6.0)), "above the wall");
    }

    #[test]
    fn no_occluders_means_no_shadow() {
        let occ = Occluders::new(Vec::new());
        assert!(!occ.hit(v3(0.0, 0.0, 0.0), v3(0.0, 0.0, 1.0), 100.0));
    }

    #[test]
    fn a_hill_shades_its_far_side() {
        // a ramp that rises to the east then drops
        let mut t = flat_block();
        for y in 0..BLOCK {
            for x in 0..BLOCK {
                let h = if (100..110).contains(&x) { 60.0 } else { 0.0 };
                t.heights[y * BLOCK + x] = (h * 32.0) as u16;
            }
        }
        t.top = 60.0;
        let occ = Occluders::new(Vec::new());
        // sun in the east, low: the ground just west of the ridge is in shadow, the ground east of it is lit
        t.bake_shadows(&occ, v3(1.0, 0.0, 0.5).norm());
        assert!(t.sun_at(97, 50) < 0.2, "west of the ridge");
        assert!(t.sun_at(130, 50) > 0.9, "east of the ridge");
        let none = flat_block();
        assert_eq!(none.sun_at(3, 3), 1.0, "nothing baked: fully lit");
    }
}
