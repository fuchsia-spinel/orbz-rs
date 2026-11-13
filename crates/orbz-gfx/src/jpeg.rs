//! Baseline / extended-sequential Huffman JPEG decoder (grayscale and YCbCr, any sampling factors,
//! restart intervals). Progressive and arithmetic-coded files are rejected with an error.

use crate::image::{err, Image, ImageError, MAX_PIXELS};

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43,
    36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Clone, Default)]
struct HuffTable {
    // canonical decoding tables (JPEG spec F.2.2.3)
    mincode: [i32; 17],
    maxcode: [i32; 18],
    valptr: [i32; 17],
    vals: Vec<u8>,
    present: bool,
}

impl HuffTable {
    fn build(counts: &[u8; 16], vals: Vec<u8>) -> HuffTable {
        let mut t = HuffTable { vals, present: true, ..Default::default() };
        let mut code = 0i32;
        let mut k = 0i32;
        for l in 1..=16 {
            t.valptr[l] = k;
            t.mincode[l] = code;
            code += counts[l - 1] as i32;
            k += counts[l - 1] as i32;
            t.maxcode[l] = if counts[l - 1] > 0 { code - 1 } else { -1 };
            code <<= 1;
        }
        t.maxcode[17] = i32::MAX;
        t
    }
}

struct Comp {
    id: u8,
    h: usize,
    v: usize,
    tq: usize,
    td: usize,
    ta: usize,
    // decoded plane, padded to whole MCUs
    pw: usize,
    ph: usize,
    plane: Vec<u8>,
    pred: i32,
}

struct BitReader<'a> {
    d: &'a [u8],
    pos: usize,
    buf: u32,
    n: u32,
    marker: Option<u8>,
}

impl<'a> BitReader<'a> {
    fn bit(&mut self) -> Result<i32, ImageError> {
        if self.n == 0 {
            let b = if self.marker.is_some() || self.pos >= self.d.len() {
                0
            } else {
                let b = self.d[self.pos];
                self.pos += 1;
                if b == 0xff {
                    let nb = *self.d.get(self.pos).unwrap_or(&0xd9);
                    if nb == 0 {
                        self.pos += 1;
                        0xff
                    } else {
                        self.marker = Some(nb);
                        self.pos -= 1;
                        0
                    }
                } else {
                    b
                }
            };
            self.buf = b as u32;
            self.n = 8;
        }
        self.n -= 1;
        Ok(((self.buf >> self.n) & 1) as i32)
    }
    fn bits(&mut self, k: u32) -> Result<i32, ImageError> {
        let mut v = 0;
        for _ in 0..k {
            v = (v << 1) | self.bit()?;
        }
        Ok(v)
    }
    fn decode(&mut self, t: &HuffTable) -> Result<u8, ImageError> {
        let mut code = 0i32;
        for l in 1..=16usize {
            code = (code << 1) | self.bit()?;
            if t.maxcode[l] >= 0 && code <= t.maxcode[l] && code >= t.mincode[l] {
                let idx = t.valptr[l] + code - t.mincode[l];
                return t.vals.get(idx as usize).copied().ok_or_else(|| ImageError("bad JPEG huffman index".into()));
            }
        }
        err("bad JPEG huffman code")
    }
    fn restart(&mut self) {
        self.n = 0;
        // skip to and past the RSTn marker
        while self.pos + 1 < self.d.len() {
            if self.d[self.pos] == 0xff && (0xd0..=0xd7).contains(&self.d[self.pos + 1]) {
                self.pos += 2;
                break;
            }
            self.pos += 1;
        }
        self.marker = None;
    }
}

fn extend(v: i32, t: u32) -> i32 {
    if t == 0 {
        0
    } else if v < (1 << (t - 1)) {
        v - (1 << t) + 1
    } else {
        v
    }
}

fn idct(block: &[i32; 64], out: &mut [u8; 64]) {
    // separable floating-point IDCT; precise enough for 8-bit output
    static COS: std::sync::OnceLock<[[f32; 8]; 8]> = std::sync::OnceLock::new();
    let c = COS.get_or_init(|| {
        let mut t = [[0f32; 8]; 8];
        for (x, row) in t.iter_mut().enumerate() {
            for (u, v) in row.iter_mut().enumerate() {
                let cu = if u == 0 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
                *v = 0.5 * cu * (((2 * x + 1) as f32) * u as f32 * std::f32::consts::PI / 16.0).cos();
            }
        }
        t
    });
    let mut tmp = [0f32; 64];
    for y in 0..8 {
        for x in 0..8 {
            let mut s = 0.0;
            for u in 0..8 {
                s += c[x][u] * block[y * 8 + u] as f32;
            }
            tmp[y * 8 + x] = s;
        }
    }
    for x in 0..8 {
        for y in 0..8 {
            let mut s = 0.0;
            for v in 0..8 {
                s += c[y][v] * tmp[v * 8 + x];
            }
            out[y * 8 + x] = (s + 128.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

pub fn decode(d: &[u8]) -> Result<Image, ImageError> {
    let mut qt = [[0u16; 64]; 4];
    let mut dc: [HuffTable; 4] = Default::default();
    let mut ac: [HuffTable; 4] = Default::default();
    let mut comps: Vec<Comp> = Vec::new();
    let (mut w, mut h) = (0usize, 0usize);
    let mut restart = 0usize;
    let mut pos = 2;
    let mut adobe_transform: Option<u8> = None;
    let mut decoded = false;
    while pos + 4 <= d.len() {
        if d[pos] != 0xff {
            pos += 1;
            continue;
        }
        let m = d[pos + 1];
        if m == 0xff {
            pos += 1;
            continue;
        }
        if m == 0xd8 || m == 0x01 || (0xd0..=0xd7).contains(&m) || m == 0 {
            pos += 2;
            continue;
        }
        if m == 0xd9 {
            break;
        }
        let len = u16::from_be_bytes([d[pos + 2], d[pos + 3]]) as usize;
        if len < 2 || pos + 2 + len > d.len() {
            return err("truncated JPEG segment");
        }
        let seg = &d[pos + 4..pos + 2 + len];
        match m {
            0xdb => {
                let mut s = seg;
                while !s.is_empty() {
                    let (pq, tq) = (s[0] >> 4, (s[0] & 15) as usize);
                    if tq > 3 {
                        return err("bad JPEG quantization table");
                    }
                    let n = if pq == 0 { 64 } else { 128 };
                    if s.len() < 1 + n {
                        return err("truncated JPEG DQT");
                    }
                    for i in 0..64 {
                        qt[tq][ZIGZAG[i]] = if pq == 0 { s[1 + i] as u16 } else { u16::from_be_bytes([s[1 + 2 * i], s[2 + 2 * i]]) };
                    }
                    s = &s[1 + n..];
                }
            }
            0xc4 => {
                let mut s = seg;
                while s.len() >= 17 {
                    let (tc, th) = (s[0] >> 4, (s[0] & 15) as usize);
                    let mut counts = [0u8; 16];
                    counts.copy_from_slice(&s[1..17]);
                    let total: usize = counts.iter().map(|&c| c as usize).sum();
                    if th > 3 || s.len() < 17 + total {
                        return err("bad JPEG DHT");
                    }
                    let t = HuffTable::build(&counts, s[17..17 + total].to_vec());
                    if tc == 0 {
                        dc[th] = t;
                    } else {
                        ac[th] = t;
                    }
                    s = &s[17 + total..];
                }
            }
            0xc0 | 0xc1 => {
                if seg.len() < 6 || seg[0] != 8 {
                    return err("unsupported JPEG precision");
                }
                h = u16::from_be_bytes([seg[1], seg[2]]) as usize;
                w = u16::from_be_bytes([seg[3], seg[4]]) as usize;
                let nc = seg[5] as usize;
                if w == 0 || h == 0 || w * h > MAX_PIXELS || !(nc == 1 || nc == 3 || nc == 4) || seg.len() < 6 + 3 * nc {
                    return err("bad JPEG frame");
                }
                comps.clear();
                for i in 0..nc {
                    let (hh, vv) = ((seg[7 + 3 * i] >> 4) as usize, (seg[7 + 3 * i] & 15) as usize);
                    if hh == 0 || vv == 0 || hh > 4 || vv > 4 || seg[8 + 3 * i] > 3 {
                        return err("bad JPEG sampling factors");
                    }
                    comps.push(Comp { id: seg[6 + 3 * i], h: hh, v: vv, tq: seg[8 + 3 * i] as usize, td: 0, ta: 0, pw: 0, ph: 0, plane: Vec::new(), pred: 0 });
                }
            }
            0xc2 | 0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => return err("progressive/lossless/arithmetic JPEG is not supported"),
            0xdd => {
                if seg.len() >= 2 {
                    restart = u16::from_be_bytes([seg[0], seg[1]]) as usize;
                }
            }
            0xee => {
                if seg.len() >= 12 && &seg[..5] == b"Adobe" {
                    adobe_transform = Some(seg[11]);
                }
            }
            0xda => {
                if comps.is_empty() {
                    return err("JPEG scan before frame");
                }
                let ns = seg[0] as usize;
                if ns != comps.len() || seg.len() < 1 + 2 * ns {
                    return err("only single-scan JPEG is supported");
                }
                for i in 0..ns {
                    let id = seg[1 + 2 * i];
                    let c = comps.iter_mut().find(|c| c.id == id).ok_or_else(|| ImageError("bad JPEG scan component".into()))?;
                    c.td = (seg[2 + 2 * i] >> 4) as usize & 3;
                    c.ta = (seg[2 + 2 * i] & 15) as usize & 3;
                }
                let hmax = comps.iter().map(|c| c.h).max().unwrap();
                let vmax = comps.iter().map(|c| c.v).max().unwrap();
                let mcux = (w + 8 * hmax - 1) / (8 * hmax);
                let mcuy = (h + 8 * vmax - 1) / (8 * vmax);
                for c in comps.iter_mut() {
                    c.pw = mcux * c.h * 8;
                    c.ph = mcuy * c.v * 8;
                    c.plane = vec![0; c.pw * c.ph];
                    c.pred = 0;
                    if !dc[c.td].present || !ac[c.ta].present {
                        return err("JPEG scan uses a missing huffman table");
                    }
                }
                let mut br = BitReader { d, pos: pos + 2 + len, buf: 0, n: 0, marker: None };
                let mut count = 0usize;
                for my in 0..mcuy {
                    for mx in 0..mcux {
                        if restart > 0 && count > 0 && count % restart == 0 {
                            br.restart();
                            for c in comps.iter_mut() {
                                c.pred = 0;
                            }
                        }
                        count += 1;
                        for c in comps.iter_mut() {
                            for by in 0..c.v {
                                for bx in 0..c.h {
                                    let mut blk = [0i32; 64];
                                    let t = br.decode(&dc[c.td])? as u32;
                                    if t > 15 {
                                        return err("bad JPEG DC size");
                                    }
                                    let diff = extend(br.bits(t)?, t);
                                    c.pred += diff;
                                    blk[0] = c.pred * qt[c.tq][0] as i32;
                                    let mut k = 1;
                                    while k < 64 {
                                        let rs = br.decode(&ac[c.ta])?;
                                        let (r, s) = ((rs >> 4) as usize, (rs & 15) as u32);
                                        if s == 0 {
                                            if r == 15 {
                                                k += 16;
                                                continue;
                                            }
                                            break;
                                        }
                                        k += r;
                                        if k > 63 {
                                            return err("bad JPEG AC run");
                                        }
                                        let v = extend(br.bits(s)?, s);
                                        let z = ZIGZAG[k];
                                        blk[z] = v * qt[c.tq][z] as i32;
                                        k += 1;
                                    }
                                    let mut out = [0u8; 64];
                                    idct(&blk, &mut out);
                                    let x0 = (mx * c.h + bx) * 8;
                                    let y0 = (my * c.v + by) * 8;
                                    for yy in 0..8 {
                                        let o = (y0 + yy) * c.pw + x0;
                                        c.plane[o..o + 8].copy_from_slice(&out[yy * 8..yy * 8 + 8]);
                                    }
                                }
                            }
                        }
                    }
                }
                decoded = true;
                break;
            }
            _ => {}
        }
        pos += 2 + len;
    }
    if !decoded {
        return err("JPEG has no image data");
    }
    let hmax = comps.iter().map(|c| c.h).max().unwrap();
    let vmax = comps.iter().map(|c| c.v).max().unwrap();
    let mut img = Image::new(w, h);
    // sample a component plane at full-resolution pixel (x,y), using bilinear interpolation for
    // subsampled planes (centred chroma siting, like libjpeg's "fancy" upsampling)
    let sample = |c: &Comp, x: usize, y: usize| -> f32 {
        if c.h == hmax && c.v == vmax {
            return c.plane[y * c.pw + x] as f32;
        }
        let fx = (x as f32 + 0.5) * c.h as f32 / hmax as f32 - 0.5;
        let fy = (y as f32 + 0.5) * c.v as f32 / vmax as f32 - 0.5;
        let cw = (w * c.h + hmax - 1) / hmax;
        let ch = (h * c.v + vmax - 1) / vmax;
        let x0 = fx.floor().max(0.0) as usize;
        let y0 = fy.floor().max(0.0) as usize;
        let x1 = (x0 + 1).min(cw - 1);
        let y1 = (y0 + 1).min(ch - 1);
        let tx = (fx - x0 as f32).clamp(0.0, 1.0);
        let ty = (fy - y0 as f32).clamp(0.0, 1.0);
        let p = |xx: usize, yy: usize| c.plane[yy * c.pw + xx] as f32;
        (p(x0, y0) * (1.0 - tx) + p(x1, y0) * tx) * (1.0 - ty) + (p(x0, y1) * (1.0 - tx) + p(x1, y1) * tx) * ty
    };
    for y in 0..h {
        for x in 0..w {
            let px = match comps.len() {
                1 => {
                    let g = comps[0].plane[y * comps[0].pw + x];
                    [g, g, g, 255]
                }
                n => {
                    let (a, b, c) = (sample(&comps[0], x, y), sample(&comps[1], x, y), sample(&comps[2], x, y));
                    let ycc = n == 3 || adobe_transform == Some(2);
                    let (r, g, bl) = if ycc {
                        (a + 1.402 * (c - 128.0), a - 0.344136 * (b - 128.0) - 0.714136 * (c - 128.0), a + 1.772 * (b - 128.0))
                    } else {
                        (a, b, c)
                    };
                    [r.round().clamp(0.0, 255.0) as u8, g.round().clamp(0.0, 255.0) as u8, bl.round().clamp(0.0, 255.0) as u8, 255]
                }
            };
            img.set(x, y, px);
        }
    }
    Ok(img)
}
