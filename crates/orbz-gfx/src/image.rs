//! RGBA8 images and format sniffing.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    /// RGBA, row-major, top row first, straight (non-premultiplied) alpha.
    pub data: Vec<u8>,
}

impl Image {
    pub fn new(w: usize, h: usize) -> Image {
        Image { w, h, data: vec![0; w * h * 4] }
    }
    pub fn filled(w: usize, h: usize, rgba: [u8; 4]) -> Image {
        let mut data = Vec::with_capacity(w * h * 4);
        for _ in 0..w * h {
            data.extend_from_slice(&rgba);
        }
        Image { w, h, data }
    }
    pub fn get(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.w + x) * 4;
        [self.data[i], self.data[i + 1], self.data[i + 2], self.data[i + 3]]
    }
    pub fn set(&mut self, x: usize, y: usize, p: [u8; 4]) {
        let i = (y * self.w + x) * 4;
        self.data[i..i + 4].copy_from_slice(&p);
    }
    /// Copy of the rectangle (clipped to the image).
    pub fn sub(&self, x: usize, y: usize, w: usize, h: usize) -> Image {
        let x1 = (x + w).min(self.w);
        let y1 = (y + h).min(self.h);
        let (x, y) = (x.min(x1), y.min(y1));
        let mut o = Image::new(x1 - x, y1 - y);
        for yy in y..y1 {
            let s = (yy * self.w + x) * 4;
            let d = (yy - y) * o.w * 4;
            o.data[d..d + (x1 - x) * 4].copy_from_slice(&self.data[s..s + (x1 - x) * 4]);
        }
        o
    }
    pub fn has_alpha(&self) -> bool {
        self.data.chunks_exact(4).any(|p| p[3] != 255)
    }
}

#[derive(Debug)]
pub struct ImageError(pub String);

impl std::fmt::Display for ImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ImageError {}

pub(crate) fn err<T>(s: impl Into<String>) -> Result<T, ImageError> {
    Err(ImageError(s.into()))
}

/// Largest image the decoders will allocate (pixels).
pub const MAX_PIXELS: usize = 1 << 26;

/// Decode PNG, JPEG or BMP by content.
pub fn decode(data: &[u8]) -> Result<Image, ImageError> {
    if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        crate::png::decode(data)
    } else if data.starts_with(&[0xff, 0xd8]) {
        crate::jpeg::decode(data)
    } else if data.starts_with(b"BM") {
        crate::bmp::decode(data)
    } else {
        err("unknown image format")
    }
}

impl Image {
    /// Split a skin bitmap into its cells, like the engine's `GuiControlProfile::constructBitmapArray`:
    /// the pixel at (0,0) is the separator colour; rows starting with it are skipped, and in other
    /// rows each run of non-separator pixels starts a cell that extends down to the next separator.
    pub fn bitmap_array(&self) -> Vec<(i32, i32, i32, i32)> {
        let mut out = Vec::new();
        if self.w == 0 || self.h == 0 {
            return out;
        }
        let sep = self.get(0, 0);
        let (w, h) = (self.w, self.h);
        let mut y = 0usize;
        while y < h {
            if self.get(0, y) == sep {
                y += 1;
                continue;
            }
            let row_start = y;
            let mut x = 0usize;
            while x < w {
                if self.get(x, row_start) == sep {
                    x += 1;
                    continue;
                }
                let mut xe = x;
                while xe < w && self.get(xe, row_start) != sep {
                    xe += 1;
                }
                let mut ye = row_start;
                while ye < h && self.get(x, ye) != sep {
                    ye += 1;
                }
                out.push((x as i32, row_start as i32, (xe - x) as i32, (ye - row_start) as i32));
                x = xe;
            }
            while y < h && self.get(0, y) != sep {
                y += 1;
            }
        }
        out
    }
}
