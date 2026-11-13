//! Bitmap fonts in the engine's `.gft` cache format.
//!
//! Layout (little endian): `u32 version(=1)`, `u32 height`, `u32 baseline`, `u32 numChars`, then
//! `numChars` 9-byte records for the characters 32.. (`u8 sheet, u8 reserved, u8 x, u8 y, u8 w, u8 h,
//! i8 xOrigin, i8 yOrigin, u8 xIncrement`), `u32 numSheets`, that many complete PNG files (8-bit
//! greyscale coverage), and finally a 256-entry `u16` table mapping a character code to its record
//! (0xffff = no glyph).

use crate::image::{err, Image, ImageError};

#[derive(Clone, Copy, Debug, Default)]
pub struct Glyph {
    pub sheet: u8,
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub h: u8,
    pub x_origin: i8,
    pub y_origin: i8,
    pub x_inc: u8,
}

#[derive(Clone, Debug)]
pub struct Font {
    pub height: u32,
    pub baseline: u32,
    first_char: u8,
    glyphs: Vec<Glyph>,
    remap: [u16; 256],
    pub sheets: Vec<Image>,
}

impl Font {
    pub fn parse(d: &[u8]) -> Result<Font, ImageError> {
        let u32at = |o: usize| -> Result<u32, ImageError> {
            d.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).ok_or_else(|| ImageError("truncated font file".into()))
        };
        if u32at(0)? != 1 {
            return err("unsupported font file version");
        }
        let height = u32at(4)?;
        let baseline = u32at(8)?;
        let n = u32at(12)? as usize;
        if n > 256 {
            return err("bad glyph count");
        }
        let mut pos = 16;
        let mut glyphs = Vec::with_capacity(n);
        for _ in 0..n {
            let r = d.get(pos..pos + 9).ok_or_else(|| ImageError("truncated font file".into()))?;
            glyphs.push(Glyph { sheet: r[0], x: r[2], y: r[3], w: r[4], h: r[5], x_origin: r[6] as i8, y_origin: r[7] as i8, x_inc: r[8] });
            pos += 9;
        }
        let ns = u32at(pos)? as usize;
        pos += 4;
        if ns > 16 {
            return err("bad sheet count");
        }
        let mut sheets = Vec::new();
        for _ in 0..ns {
            let (img, used) = crate::png::decode_prefix(d.get(pos..).unwrap_or(&[]))?;
            sheets.push(img);
            pos += used;
        }
        let mut remap = [0xffffu16; 256];
        match d.get(pos..pos + 512) {
            Some(t) => {
                for (i, r) in remap.iter_mut().enumerate() {
                    *r = u16::from_le_bytes([t[2 * i], t[2 * i + 1]]);
                }
            }
            None => {
                for c in 32..32 + n.min(224) {
                    remap[c] = (c - 32) as u16;
                }
            }
        }
        for g in &glyphs {
            if g.sheet as usize >= sheets.len() && (g.w > 0 && g.h > 0) {
                return err("glyph refers to a missing sheet");
            }
        }
        Ok(Font { height, baseline, first_char: 32, glyphs, remap, sheets })
    }

    pub fn glyph(&self, c: u8) -> Option<&Glyph> {
        let i = self.remap[c as usize];
        if i == 0xffff {
            return None;
        }
        self.glyphs.get(i as usize)
    }

    /// Horizontal advance of one character (unknown characters advance like a space).
    pub fn advance(&self, c: u8) -> i32 {
        match c {
            b'\t' => self.advance(b' ') * 3,
            _ => self.glyph(c).or_else(|| self.glyph(b' ')).map(|g| g.x_inc as i32).unwrap_or(0),
        }
    }

    pub fn text_width(&self, s: &[u8]) -> i32 {
        let mut w = 0;
        for &c in s {
            if c < 32 && c != b'\t' {
                continue; // colour codes and control characters occupy no space
            }
            w += self.advance(c);
        }
        w
    }

    pub fn first_char(&self) -> u8 {
        self.first_char
    }
}
