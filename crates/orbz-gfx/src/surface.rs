//! Software 2D drawing surface: clipped fills, bitmap blits (blended, scaled, tinted) and text.

use crate::font::Font;
use crate::image::Image;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = self.right().min(o.right());
        let y1 = self.bottom().min(o.bottom());
        Rect { x: x0, y: y0, w: (x1 - x0).max(0), h: (y1 - y0).max(0) }
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
        Color { r, g, b, a }
    }
    pub const WHITE: Color = Color::rgba(255, 255, 255, 255);
    pub const BLACK: Color = Color::rgba(0, 0, 0, 255);
}

pub struct Surface {
    pub img: Image,
    clip: Rect,
    /// big scaled bitmaps (menu backgrounds) are scaled once and then copied like unscaled ones
    scaled: Vec<ScaledEntry>,
}

struct ScaledEntry {
    key: (usize, usize, [i32; 4], i32, i32, u64),
    img: Image,
}

/// Cheap fingerprint of an image's pixels (guards the cache against a reused allocation).
fn fingerprint(src: &Image) -> u64 {
    let n = src.data.len();
    let mut h = 1469598103934665603u64;
    let step = (n / 61).max(1);
    let mut i = 0;
    while i < n {
        h = (h ^ src.data[i] as u64).wrapping_mul(1099511628211);
        i += step;
    }
    h
}

#[inline]
fn blend(dst: &mut [u8], r: u8, g: u8, b: u8, a: u32) {
    // dst is an opaque framebuffer pixel; a in 0..=255
    if a == 0 {
        return;
    }
    if a >= 255 {
        dst[0] = r;
        dst[1] = g;
        dst[2] = b;
        dst[3] = 255;
        return;
    }
    let ia = 255 - a;
    dst[0] = ((r as u32 * a + dst[0] as u32 * ia + 127) / 255) as u8;
    dst[1] = ((g as u32 * a + dst[1] as u32 * ia + 127) / 255) as u8;
    dst[2] = ((b as u32 * a + dst[2] as u32 * ia + 127) / 255) as u8;
    dst[3] = 255;
}

impl Surface {
    pub fn new(w: usize, h: usize) -> Surface {
        let mut img = Image::filled(w, h, [0, 0, 0, 255]);
        img.data.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        Surface { img, clip: Rect::new(0, 0, w as i32, h as i32), scaled: Vec::new() }
    }
    pub fn width(&self) -> i32 {
        self.img.w as i32
    }
    pub fn height(&self) -> i32 {
        self.img.h as i32
    }
    pub fn clip(&self) -> Rect {
        self.clip
    }
    /// Set the clip rectangle (intersected with the surface); returns the previous one.
    pub fn set_clip(&mut self, r: Rect) -> Rect {
        let old = self.clip;
        self.clip = r.intersect(&Rect::new(0, 0, self.width(), self.height()));
        old
    }
    pub fn restore_clip(&mut self, r: Rect) {
        self.clip = r;
    }

    pub fn fill_rect(&mut self, r: Rect, c: Color) {
        let r = r.intersect(&self.clip);
        if r.is_empty() || c.a == 0 {
            return;
        }
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                let i = (y as usize * self.img.w + x as usize) * 4;
                blend(&mut self.img.data[i..i + 4], c.r, c.g, c.b, c.a as u32);
            }
        }
    }

    pub fn rect_outline(&mut self, r: Rect, c: Color) {
        self.fill_rect(Rect::new(r.x, r.y, r.w, 1), c);
        self.fill_rect(Rect::new(r.x, r.bottom() - 1, r.w, 1), c);
        self.fill_rect(Rect::new(r.x, r.y, 1, r.h), c);
        self.fill_rect(Rect::new(r.right() - 1, r.y, 1, r.h), c);
    }

    pub fn put(&mut self, x: i32, y: i32, c: Color) {
        if self.clip.contains(x, y) {
            let i = (y as usize * self.img.w + x as usize) * 4;
            blend(&mut self.img.data[i..i + 4], c.r, c.g, c.b, c.a as u32);
        }
    }

    /// Draw `src_rect` of `src` at `dst` (same size or scaled), modulated by `tint` (255 = unchanged)
    /// and by `alpha` (0..=255). Scaling is bilinear when the size differs.
    pub fn blit(&mut self, src: &Image, src_rect: Rect, dst: Rect, tint: Color, alpha: u8, flip_x: bool, flip_y: bool) {
        let sr = src_rect.intersect(&Rect::new(0, 0, src.w as i32, src.h as i32));
        if sr.is_empty() || dst.is_empty() {
            return;
        }
        let vis = dst.intersect(&self.clip);
        if vis.is_empty() {
            return;
        }
        let same = sr.w == dst.w && sr.h == dst.h;
        if !same && dst.w as i64 * dst.h as i64 >= 120_000 && !flip_x && !flip_y {
            let key = (src.data.as_ptr() as usize, src.data.len(), [sr.x, sr.y, sr.w, sr.h], dst.w, dst.h, fingerprint(src));
            let idx = match self.scaled.iter().position(|e| e.key == key) {
                Some(i) => i,
                None => {
                    let mut tmp = Surface::new(dst.w as usize, dst.h as usize);
                    tmp.blit_inner(src, sr, Rect::new(0, 0, dst.w, dst.h), Color::WHITE, 255, false, false);
                    if self.scaled.len() >= 12 {
                        self.scaled.remove(0);
                    }
                    self.scaled.push(ScaledEntry { key, img: tmp.img });
                    self.scaled.len() - 1
                }
            };
            let img = std::mem::replace(&mut self.scaled[idx].img, Image { w: 0, h: 0, data: Vec::new() });
            self.blit(&img, Rect::new(0, 0, img.w as i32, img.h as i32), dst, tint, alpha, false, false);
            self.scaled[idx].img = img;
            return;
        }
        self.blit_inner(src, sr, dst, tint, alpha, flip_x, flip_y);
    }

    /// Scale `src` (bilinear) over `dst` without remembering the result (for pictures that change every frame).
    pub fn blit_scaled(&mut self, src: &Image, dst: Rect) {
        self.blit_inner(src, Rect::new(0, 0, src.w as i32, src.h as i32), dst, Color::WHITE, 255, false, false);
    }

    fn blit_inner(&mut self, src: &Image, sr: Rect, dst: Rect, tint: Color, alpha: u8, flip_x: bool, flip_y: bool) {
        let vis = dst.intersect(&self.clip);
        if vis.is_empty() {
            return;
        }
        let same = sr.w == dst.w && sr.h == dst.h;
        let plain = tint.r == 255 && tint.g == 255 && tint.b == 255;
        let k_alpha = alpha as u32 * tint.a as u32 / 255;
        // bilinear sampling positions per destination column, in 8-bit fixed point
        let cols: Vec<(usize, usize, u32)> = if same {
            Vec::new()
        } else {
            (vis.x..vis.right())
                .map(|x| {
                    let px = x - dst.x;
                    let px = if flip_x { dst.w - 1 - px } else { px };
                    let fx = ((px as f32 + 0.5) * sr.w as f32 / dst.w as f32 - 0.5).clamp(0.0, sr.w as f32 - 1.0);
                    let x0 = fx.floor() as i32;
                    let x1 = (x0 + 1).min(sr.w - 1);
                    ((sr.x + x0) as usize, (sr.x + x1) as usize, ((fx - x0 as f32) * 256.0) as u32)
                })
                .collect()
        };
        let sw = src.w;
        for y in vis.y..vis.bottom() {
            let py = y - dst.y;
            let drow = (y as usize * self.img.w + vis.x as usize) * 4;
            let out = &mut self.img.data[drow..drow + vis.w as usize * 4];
            if same {
                let sy = if flip_y { sr.h - 1 - py } else { py };
                let srow = (sr.y + sy) as usize * sw;
                for (i, d) in out.chunks_exact_mut(4).enumerate() {
                    let px = vis.x - dst.x + i as i32;
                    let sx = if flip_x { sr.w - 1 - px } else { px };
                    let si = (srow + (sr.x + sx) as usize) * 4;
                    let p = &src.data[si..si + 4];
                    let a = p[3] as u32 * k_alpha / 255;
                    if plain {
                        blend(d, p[0], p[1], p[2], a);
                    } else {
                        blend(d, (p[0] as u32 * tint.r as u32 / 255) as u8, (p[1] as u32 * tint.g as u32 / 255) as u8, (p[2] as u32 * tint.b as u32 / 255) as u8, a);
                    }
                }
            } else {
                let py = if flip_y { dst.h - 1 - py } else { py };
                let fy = ((py as f32 + 0.5) * sr.h as f32 / dst.h as f32 - 0.5).clamp(0.0, sr.h as f32 - 1.0);
                let y0 = fy.floor() as i32;
                let y1 = (y0 + 1).min(sr.h - 1);
                let ty = ((fy - y0 as f32) * 256.0) as u32;
                let r0 = (sr.y + y0) as usize * sw;
                let r1 = (sr.y + y1) as usize * sw;
                for (d, &(x0, x1, tx)) in out.chunks_exact_mut(4).zip(cols.iter()) {
                    let (i00, i10, i01, i11) = ((r0 + x0) * 4, (r0 + x1) * 4, (r1 + x0) * 4, (r1 + x1) * 4);
                    let mut o = [0u32; 4];
                    for k in 0..4 {
                        let top = src.data[i00 + k] as u32 * (256 - tx) + src.data[i10 + k] as u32 * tx;
                        let bot = src.data[i01 + k] as u32 * (256 - tx) + src.data[i11 + k] as u32 * tx;
                        o[k] = (top * (256 - ty) + bot * ty + 32768) >> 16;
                    }
                    let a = o[3] * k_alpha / 255;
                    if plain {
                        blend(d, o[0] as u8, o[1] as u8, o[2] as u8, a);
                    } else {
                        blend(d, (o[0] * tint.r as u32 / 255) as u8, (o[1] * tint.g as u32 / 255) as u8, (o[2] * tint.b as u32 / 255) as u8, a);
                    }
                }
            }
        }
    }

    /// Copy an opaque RGBA buffer of `w` x `h` pixels to (x, y), honouring the clip rectangle.
    pub fn blit_opaque(&mut self, src: &[u8], w: usize, h: usize, x: i32, y: i32) {
        let vis = Rect::new(x, y, w as i32, h as i32).intersect(&self.clip);
        if vis.is_empty() {
            return;
        }
        let n = vis.w as usize * 4;
        for yy in vis.y..vis.bottom() {
            let so = ((yy - y) as usize * w + (vis.x - x) as usize) * 4;
            let d = (yy as usize * self.img.w + vis.x as usize) * 4;
            self.img.data[d..d + n].copy_from_slice(&src[so..so + n]);
        }
    }

    pub fn draw_image(&mut self, src: &Image, x: i32, y: i32) {
        self.blit(src, Rect::new(0, 0, src.w as i32, src.h as i32), Rect::new(x, y, src.w as i32, src.h as i32), Color::WHITE, 255, false, false);
    }

    /// Draw text with its top-left corner at (x, y); returns the advance. Characters below 32
    /// (other than tab) are skipped; callers handle colour codes themselves via [`Surface::draw_run`].
    pub fn draw_text(&mut self, font: &Font, x: i32, y: i32, text: &[u8], c: Color) -> i32 {
        self.draw_run(font, x, y, text, c)
    }

    pub fn draw_run(&mut self, font: &Font, x: i32, y: i32, text: &[u8], c: Color) -> i32 {
        let mut pen = x;
        for &ch in text {
            if ch < 32 && ch != b'\t' {
                continue;
            }
            if ch == b'\t' {
                pen += font.advance(b'\t');
                continue;
            }
            if let Some(g) = font.glyph(ch) {
                if g.w > 0 && g.h > 0 {
                    if let Some(sheet) = font.sheets.get(g.sheet as usize) {
                        let dx = pen + g.x_origin as i32;
                        let dy = y + font.baseline as i32 - g.y_origin as i32;
                        self.blit_mask(sheet, Rect::new(g.x as i32, g.y as i32, g.w as i32, g.h as i32), dx, dy, c);
                    }
                }
            }
            pen += font.advance(ch);
        }
        pen - x
    }

    /// Blend colour `c` through the red channel of `mask` (glyph coverage).
    fn blit_mask(&mut self, mask: &Image, sr: Rect, dx: i32, dy: i32, c: Color) {
        let dst = Rect::new(dx, dy, sr.w, sr.h).intersect(&self.clip);
        if dst.is_empty() {
            return;
        }
        for y in dst.y..dst.bottom() {
            for x in dst.x..dst.right() {
                let (sx, sy) = (sr.x + x - dx, sr.y + y - dy);
                if sx < 0 || sy < 0 || sx as usize >= mask.w || sy as usize >= mask.h {
                    continue;
                }
                let cov = mask.get(sx as usize, sy as usize)[0] as u32;
                let a = cov * c.a as u32 / 255;
                let i = (y as usize * self.img.w + x as usize) * 4;
                blend(&mut self.img.data[i..i + 4], c.r, c.g, c.b, a);
            }
        }
    }
}
