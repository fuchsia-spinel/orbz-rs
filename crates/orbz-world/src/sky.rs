//! The sky box: six faces drawn around the camera. Face order and orientation were derived from
//! the edge continuity of the shipped textures (sides 1..4 run clockwise seen from above; the
//! top's bottom edge touches side 1, its right edge side 2).

use crate::math::*;
use crate::raster::*;
use std::rc::Rc;

/// One scrolling cloud layer (`cloud1..3.png`): a plane above the camera, faded out towards the horizon.
pub struct CloudLayer {
    pub tex: Rc<Texture>,
    /// height above the camera as a fraction of the visible distance (`cloudHeightPer`)
    pub height_per: f32,
    /// texture wraps per second along the wind (`cloudSpeed`, scaled)
    pub speed: f32,
}

pub struct SkyBox {
    /// sides 1..4, top, bottom
    pub faces: [Rc<Texture>; 6],
    pub clear_color: [u8; 3],
    pub clouds: Vec<CloudLayer>,
    /// the sky's `windVelocity` (x, y)
    pub wind: [f32; 2],
    pub visible_distance: f32,
}

const E: f32 = 0.0015; // keep samples off the wrap-around

/// Opacity (0..=255) of a cloud-plane cell at distance `d`: full overhead, gone at the horizon.
pub fn cloud_fade(d: f32, radius: f32) -> u8 {
    let t = ((d / radius - 0.25) / 0.75).clamp(0.0, 1.0);
    let k = 1.0 - t * t * (3.0 - 2.0 * t);
    (k * 255.0).round() as u8
}

impl SkyBox {
    /// Queue the six faces. Draw this last: the faces only fill pixels nothing else has covered.
    pub fn draw<'a>(&'a self, r: &mut Batch<'a>, now_ms: u64) {
        r.clear = self.clear_color;
        let c = r.cam.xf.p;
        let s = 100.0;
        let o = |x: f32, y: f32, z: f32| c + v3(x, y, z) * s;
        let l = [1.0f32; 3];
        let uv = |u: f32, v: f32| (E + u * (1.0 - 2.0 * E), E + v * (1.0 - 2.0 * E));
        let q = |tex: &'a Rc<Texture>, r: &mut Batch<'a>, p: [V3; 4]| {
            let (u0, v0) = uv(0.0, 0.0);
            let (u1, v1) = uv(1.0, 1.0);
            r.quad(tex.as_ref(), [vert(p[0], u0, v0, l), vert(p[1], u1, v0, l), vert(p[2], u1, v1, l), vert(p[3], u0, v1, l)], Blend::Background);
        };
        // each side: corners in image order (top-left, top-right, bottom-right, bottom-left)
        // side 1: looks towards -X, right = +Y
        q(&self.faces[0], r, [o(-1.0, -1.0, 1.0), o(-1.0, 1.0, 1.0), o(-1.0, 1.0, -1.0), o(-1.0, -1.0, -1.0)]);
        // side 2: looks towards +Y, right = +X
        q(&self.faces[1], r, [o(-1.0, 1.0, 1.0), o(1.0, 1.0, 1.0), o(1.0, 1.0, -1.0), o(-1.0, 1.0, -1.0)]);
        // side 3: looks towards +X, right = -Y
        q(&self.faces[2], r, [o(1.0, 1.0, 1.0), o(1.0, -1.0, 1.0), o(1.0, -1.0, -1.0), o(1.0, 1.0, -1.0)]);
        // side 4: looks towards -Y, right = -X
        q(&self.faces[3], r, [o(1.0, -1.0, 1.0), o(-1.0, -1.0, 1.0), o(-1.0, -1.0, -1.0), o(1.0, -1.0, -1.0)]);
        // top: u runs along +Y, v along -X (v = 0 at x = +1)
        q(&self.faces[4], r, [o(1.0, -1.0, 1.0), o(1.0, 1.0, 1.0), o(-1.0, 1.0, 1.0), o(-1.0, -1.0, 1.0)]);
        // bottom
        q(&self.faces[5], r, [o(-1.0, -1.0, -1.0), o(-1.0, 1.0, -1.0), o(1.0, 1.0, -1.0), o(1.0, -1.0, -1.0)]);
        self.draw_clouds(r, now_ms);
    }

    /// The cloud layers, blended over the sky where nothing else has been drawn. `now_ms` drives the drift.
    fn draw_clouds<'a>(&'a self, r: &mut Batch<'a>, now_ms: u64) {
        const N: usize = 20;
        let c = r.cam.xf.p;
        let radius = self.visible_distance.max(200.0);
        let tile = radius * 0.7;
        let t = now_ms as f32 * 0.001;
        for (li, layer) in self.clouds.iter().enumerate() {
            let z = c.z + layer.height_per.max(0.05) * radius;
            // each layer drifts a little differently so they slide over one another
            let drift = layer.speed * t;
            let (ou, ov) = (self.wind[0] * drift + li as f32 * 0.37, self.wind[1] * drift + li as f32 * 0.21);
            let step = 2.0 * radius / N as f32;
            let fade = |x: f32, y: f32| cloud_fade(((x - c.x).powi(2) + (y - c.y).powi(2)).sqrt(), radius) as f32 / 255.0;
            let vtx = |i: usize, j: usize| {
                let (x, y) = (c.x - radius + i as f32 * step, c.y - radius + j as f32 * step);
                let f = fade(x, y);
                vert(v3(x, y, z), x / tile + ou, y / tile + ov, [f, f, f])
            };
            for j in 0..N {
                for i in 0..N {
                    let (mx, my) = (c.x - radius + (i as f32 + 0.5) * step, c.y - radius + (j as f32 + 0.5) * step);
                    if fade(mx, my) < 0.02 && fade(mx - step, my - step) < 0.02 && fade(mx + step, my + step) < 0.02 {
                        continue;
                    }
                    if !r.sphere_visible(v3(mx, my, z), step * 0.75) {
                        continue;
                    }
                    r.quad(layer.tex.as_ref(), [vtx(i, j), vtx(i + 1, j), vtx(i + 1, j + 1), vtx(i, j + 1)], Blend::BackgroundAlpha(255));
                }
            }
        }
    }
}
