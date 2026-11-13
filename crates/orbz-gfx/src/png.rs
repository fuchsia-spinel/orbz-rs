//! PNG decoder (all colour types and depths, Adam7) and a simple encoder.

use crate::image::{err, Image, ImageError, MAX_PIXELS};
use crate::inflate::{crc32, zlib_decompress, zlib_store};

pub fn decode(data: &[u8]) -> Result<Image, ImageError> {
    decode_prefix(data).map(|(i, _)| i)
}

/// Decode a PNG at the start of `data`; also returns the number of bytes it occupied.
pub fn decode_prefix(data: &[u8]) -> Result<(Image, usize), ImageError> {
    if data.len() < 8 || data[..8] != [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a] {
        return err("not a PNG");
    }
    let mut pos = 8;
    let (mut w, mut h, mut depth, mut ctype, mut interlace) = (0usize, 0usize, 0u8, 0u8, 0u8);
    let mut have_ihdr = false;
    let mut plte: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    loop {
        if pos + 12 > data.len() {
            return err("truncated PNG");
        }
        let len = u32::from_be_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
        let typ = &data[pos + 4..pos + 8];
        if pos + 12 + len > data.len() {
            return err("truncated PNG chunk");
        }
        let body = &data[pos + 8..pos + 8 + len];
        let crc = u32::from_be_bytes(data[pos + 8 + len..pos + 12 + len].try_into().unwrap());
        if crc32(&data[pos + 4..pos + 8 + len]) != crc {
            return err("PNG chunk CRC mismatch");
        }
        pos += 12 + len;
        match typ {
            b"IHDR" => {
                if len != 13 {
                    return err("bad IHDR");
                }
                w = u32::from_be_bytes(body[0..4].try_into().unwrap()) as usize;
                h = u32::from_be_bytes(body[4..8].try_into().unwrap()) as usize;
                depth = body[8];
                ctype = body[9];
                interlace = body[12];
                have_ihdr = true;
                if w == 0 || h == 0 || w.checked_mul(h).map_or(true, |p| p > MAX_PIXELS) {
                    return err("PNG dimensions out of range");
                }
            }
            b"PLTE" => plte = body.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
            b"tRNS" => trns = body.to_vec(),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
    }
    if !have_ihdr {
        return err("PNG without IHDR");
    }
    let channels = match ctype {
        0 => 1,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => return err("bad PNG colour type"),
    };
    if !matches!((ctype, depth), (0, 1 | 2 | 4 | 8 | 16) | (3, 1 | 2 | 4 | 8) | (2 | 4 | 6, 8 | 16)) {
        return err("unsupported PNG bit depth");
    }
    let bpp_bits = channels * depth as usize;
    let bpp = (bpp_bits + 7) / 8;
    let row_bytes = |pw: usize| (pw * bpp_bits + 7) / 8;
    let passes: Vec<(usize, usize, usize, usize)> = if interlace == 1 {
        vec![(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]
    } else {
        vec![(0, 0, 1, 1)]
    };
    let mut need = 0;
    for &(x0, y0, dx, dy) in &passes {
        let pw = if w > x0 { (w - x0 + dx - 1) / dx } else { 0 };
        let ph = if h > y0 { (h - y0 + dy - 1) / dy } else { 0 };
        if pw > 0 && ph > 0 {
            need += (row_bytes(pw) + 1) * ph;
        }
    }
    let raw = zlib_decompress(&idat, need + 16).map_err(|e| ImageError(format!("PNG: {}", e.0)))?;
    if raw.len() < need {
        return err("PNG image data too short");
    }
    let mut img = Image::new(w, h);
    let mut off = 0;
    for &(x0, y0, dx, dy) in &passes {
        let pw = if w > x0 { (w - x0 + dx - 1) / dx } else { 0 };
        let ph = if h > y0 { (h - y0 + dy - 1) / dy } else { 0 };
        if pw == 0 || ph == 0 {
            continue;
        }
        let rb = row_bytes(pw);
        let mut prev = vec![0u8; rb];
        let mut cur = vec![0u8; rb];
        for py in 0..ph {
            let ft = raw[off];
            cur.copy_from_slice(&raw[off + 1..off + 1 + rb]);
            off += 1 + rb;
            for i in 0..rb {
                let a = if i >= bpp { cur[i - bpp] as i32 } else { 0 };
                let b = prev[i] as i32;
                let c = if i >= bpp { prev[i - bpp] as i32 } else { 0 };
                let add = match ft {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => (a + b) / 2,
                    4 => {
                        let p = a + b - c;
                        let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                        if pa <= pb && pa <= pc {
                            a
                        } else if pb <= pc {
                            b
                        } else {
                            c
                        }
                    }
                    _ => return err("bad PNG filter"),
                };
                cur[i] = (cur[i] as i32 + add) as u8;
            }
            for px in 0..pw {
                let sample = |k: usize| -> u16 {
                    let bit = (px * channels + k) * depth as usize;
                    match depth {
                        8 => cur[bit / 8] as u16,
                        16 => (cur[bit / 8] as u16) << 8 | cur[bit / 8 + 1] as u16,
                        d => ((cur[bit / 8] >> (8 - d as usize - bit % 8)) & ((1 << d) - 1)) as u16,
                    }
                };
                let scale = |v: u16| -> u8 {
                    match depth {
                        16 => (v >> 8) as u8,
                        8 => v as u8,
                        d => (v as u32 * 255 / ((1u32 << d) - 1)) as u8,
                    }
                };
                let rgba = match ctype {
                    0 => {
                        let v = sample(0);
                        let g = scale(v);
                        let a = if trns.len() >= 2 && (trns[0] as u16) << 8 | trns[1] as u16 == v { 0 } else { 255 };
                        [g, g, g, a]
                    }
                    2 => {
                        let (r, g, b) = (sample(0), sample(1), sample(2));
                        let a = if trns.len() >= 6
                            && (trns[0] as u16) << 8 | trns[1] as u16 == r
                            && (trns[2] as u16) << 8 | trns[3] as u16 == g
                            && (trns[4] as u16) << 8 | trns[5] as u16 == b
                        {
                            0
                        } else {
                            255
                        };
                        [scale(r), scale(g), scale(b), a]
                    }
                    3 => {
                        let i = sample(0) as usize;
                        let c = plte.get(i).copied().unwrap_or([0, 0, 0]);
                        [c[0], c[1], c[2], trns.get(i).copied().unwrap_or(255)]
                    }
                    4 => {
                        let g = scale(sample(0));
                        [g, g, g, scale(sample(1))]
                    }
                    _ => [scale(sample(0)), scale(sample(1)), scale(sample(2)), scale(sample(3))],
                };
                img.set(x0 + px * dx, y0 + py * dy, rgba);
            }
            std::mem::swap(&mut prev, &mut cur);
        }
    }
    Ok((img, pos))
}

fn chunk(out: &mut Vec<u8>, typ: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(typ);
    out.extend_from_slice(body);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// Encode as 8-bit RGBA PNG (uncompressed deflate blocks; meant for screenshots and tests).
pub fn encode(img: &Image) -> Vec<u8> {
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(img.w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(img.h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    let mut raw = Vec::with_capacity((img.w * 4 + 1) * img.h);
    for y in 0..img.h {
        raw.push(0);
        raw.extend_from_slice(&img.data[y * img.w * 4..(y + 1) * img.w * 4]);
    }
    chunk(&mut out, b"IDAT", &zlib_store(&raw));
    chunk(&mut out, b"IEND", &[]);
    out
}
