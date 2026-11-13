//! Text layout and drawing with the engine's colour control characters.
//!
//! Control characters: 0x01-0x07, 0x0b, 0x0c, 0x0e select fontColors[0..9] (`\c0`..`\c9`),
//! 0x0f resets to the default colour (`\cr`), 0x10 remembers the current colour (`\cp`) and
//! 0x11 restores it (`\co`).

use orbz_gfx::{Color, Font, Surface};

const COLOR_INDEX: [i8; 18] = [-1, 0, 1, 2, 3, 4, 5, 6, -1, -1, -1, 7, 8, -1, 9, -1, -1, -1];

pub fn text_width(font: &Font, s: &str) -> i32 {
    font.text_width(&latin1(s))
}

pub fn latin1(s: &str) -> Vec<u8> {
    s.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect()
}

/// Draw `s` with its top-left corner at (x, y). Returns the advance.
pub fn draw(surf: &mut Surface, font: &Font, x: i32, y: i32, s: &str, colors: &[Color; 10], default: Color) -> i32 {
    let bytes = latin1(s);
    let mut cur = default;
    let mut saved = default;
    let mut pen = x;
    let mut run_start = 0;
    let flush = |surf: &mut Surface, pen: &mut i32, from: usize, to: usize, cur: Color| {
        if to > from {
            *pen += surf.draw_run(font, *pen, y, &bytes[from..to], cur);
        }
    };
    for i in 0..bytes.len() {
        let c = bytes[i];
        let special = c < 0x12 && c != b'\t';
        if !special {
            continue;
        }
        flush(surf, &mut pen, run_start, i, cur);
        run_start = i + 1;
        match c {
            0x0f => cur = default,
            0x10 => saved = cur,
            0x11 => cur = saved,
            c if (c as usize) < COLOR_INDEX.len() && COLOR_INDEX[c as usize] >= 0 => {
                cur = colors[COLOR_INDEX[c as usize] as usize];
            }
            _ => {}
        }
    }
    flush(surf, &mut pen, run_start, bytes.len(), cur);
    pen - x
}
