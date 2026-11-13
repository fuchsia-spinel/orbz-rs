//! BMP decoder: uncompressed 1/4/8/16/24/32 bit (BI_RGB and 32-bit BI_BITFIELDS).

use crate::image::{err, Image, ImageError, MAX_PIXELS};

fn u16le(d: &[u8], o: usize) -> Option<u32> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?) as u32)
}
fn u32le(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?))
}

pub fn decode(d: &[u8]) -> Result<Image, ImageError> {
    let bad = || ImageError("truncated BMP".into());
    let data_off = u32le(d, 10).ok_or_else(bad)? as usize;
    let hsize = u32le(d, 14).ok_or_else(bad)? as usize;
    let (w, h, bpp, comp, ncolors);
    if hsize == 12 {
        w = u16le(d, 18).ok_or_else(bad)? as i64;
        h = u16le(d, 20).ok_or_else(bad)? as i64;
        bpp = u16le(d, 24).ok_or_else(bad)?;
        comp = 0;
        ncolors = 0;
    } else {
        w = u32le(d, 18).ok_or_else(bad)? as i32 as i64;
        h = u32le(d, 22).ok_or_else(bad)? as i32 as i64;
        bpp = u16le(d, 28).ok_or_else(bad)?;
        comp = u32le(d, 30).ok_or_else(bad)?;
        ncolors = u32le(d, 46).ok_or_else(bad)? as usize;
    }
    let top_down = h < 0;
    let (w, h) = (w as usize, h.unsigned_abs() as usize);
    if w == 0 || h == 0 || w.checked_mul(h).map_or(true, |p| p > MAX_PIXELS) {
        return err("BMP dimensions out of range");
    }
    if comp != 0 && !(comp == 3 && bpp == 32) {
        return err("compressed BMP is not supported");
    }
    let pal_off = 14 + hsize;
    let pal_entry = if hsize == 12 { 3 } else { 4 };
    let ncol = if bpp <= 8 { if ncolors == 0 { 1usize << bpp } else { ncolors } } else { 0 };
    let mut pal = Vec::new();
    for i in 0..ncol {
        let o = pal_off + i * pal_entry;
        let p = d.get(o..o + 3).ok_or_else(bad)?;
        pal.push([p[2], p[1], p[0]]);
    }
    let stride = (w * bpp as usize + 31) / 32 * 4;
    let mut img = Image::new(w, h);
    for row in 0..h {
        let y = if top_down { row } else { h - 1 - row };
        let ro = data_off + row * stride;
        let line = d.get(ro..ro + (w * bpp as usize + 7) / 8).ok_or_else(bad)?;
        for x in 0..w {
            let px = match bpp {
                1 | 4 | 8 => {
                    let per = 8 / bpp as usize;
                    let byte = line[x / per];
                    let shift = 8 - bpp as usize * (x % per + 1);
                    let idx = ((byte >> shift) & ((1u16 << bpp) - 1) as u8) as usize;
                    let c = pal.get(idx).copied().unwrap_or([0, 0, 0]);
                    [c[0], c[1], c[2], 255]
                }
                16 => {
                    let v = u16::from_le_bytes([line[x * 2], line[x * 2 + 1]]);
                    let e = |s: u32| (((v >> s) & 31) as u32 * 255 / 31) as u8;
                    [e(10), e(5), e(0), 255]
                }
                24 => [line[x * 3 + 2], line[x * 3 + 1], line[x * 3], 255],
                32 => [line[x * 4 + 2], line[x * 4 + 1], line[x * 4], if comp == 3 { line[x * 4 + 3] } else { 255 }],
                _ => return err("unsupported BMP depth"),
            };
            img.set(x, y, px);
        }
    }
    Ok(img)
}
