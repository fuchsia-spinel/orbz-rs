//! Markup text (`GuiMLTextCtrl`): `<font:Face:size>`, `<color:RRGGBB>`, `<just:...>`, `<br>`, links,
//! margins and style stacks, laid out with word wrapping.

use crate::profile::Profile;
use crate::res::Resources;
use crate::text;
use orbz_gfx::{Color, Font};
use std::rc::Rc;
use torquescript::Interp;

#[derive(Clone, Debug)]
pub struct Piece {
    pub x: i32,
    pub text: String,
    pub font: (String, i32),
    pub color: Color,
    pub link: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Line {
    pub y: i32,
    pub h: i32,
    pub pieces: Vec<Piece>,
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub lines: Vec<Line>,
    pub height: i32,
}

#[derive(Clone)]
struct Style {
    font: (String, i32),
    color: Color,
    just: i32, // 0 left, 1 right, 2 center
    lmargin: i32,
    rmargin: i32,
    link: Option<String>,
}

struct Builder<'a> {
    res: &'a mut Resources,
    it: &'a Interp,
    width: i32,
    lines: Vec<Line>,
    cur: Vec<(Piece, i32)>, // piece + width
    cur_w: i32,
    cur_just: i32,
    cur_lmargin: i32,
    cur_rmargin: i32,
    y: i32,
    last_h: i32,
}

fn font_of(b: &mut Builder, f: &(String, i32)) -> Option<Rc<Font>> {
    b.res.font(b.it, &f.0, f.1)
}

impl<'a> Builder<'a> {
    fn avail(&self) -> i32 {
        (self.width - self.cur_lmargin - self.cur_rmargin).max(8)
    }

    fn end_line(&mut self, st: &Style) {
        let mut h = 0;
        let pieces: Vec<(Piece, i32)> = std::mem::take(&mut self.cur);
        for (p, _) in &pieces {
            if let Some(f) = font_of(self, &p.font) {
                h = h.max(f.height as i32);
            }
        }
        if h == 0 {
            h = font_of(self, &st.font).map(|f| f.height as i32).unwrap_or(14);
        }
        let used: i32 = pieces.iter().map(|p| p.1).sum();
        let avail = self.avail();
        let off = self.cur_lmargin
            + match self.cur_just {
                1 => (avail - used).max(0),
                2 => ((avail - used) / 2).max(0),
                _ => 0,
            };
        let mut x = off;
        let mut out = Vec::new();
        for (mut p, w) in pieces {
            p.x = x;
            x += w;
            out.push(p);
        }
        self.lines.push(Line { y: self.y, h, pieces: out });
        self.y += h + 2;
        self.last_h = h;
        self.cur_w = 0;
        self.cur_just = st.just;
        self.cur_lmargin = st.lmargin;
        self.cur_rmargin = st.rmargin;
    }

    fn add_word(&mut self, st: &Style, word: &str, is_space: bool) {
        if word.is_empty() {
            return;
        }
        let Some(f) = font_of(self, &st.font) else { return };
        let w = text::text_width(&f, word);
        if self.cur.is_empty() {
            self.cur_just = st.just;
            self.cur_lmargin = st.lmargin;
            self.cur_rmargin = st.rmargin;
            if is_space {
                return; // no leading blanks
            }
        } else if !is_space && self.cur_w + w > self.avail() {
            // trailing space stays harmlessly
            self.end_line(st);
        }
        let color = if st.link.is_some() { st.color } else { st.color };
        self.cur.push((Piece { x: 0, text: word.to_string(), font: st.font.clone(), color, link: st.link.clone() }, w));
        self.cur_w += w;
    }
}

fn hex_color(s: &str, default: Color) -> Color {
    let s = s.trim();
    if s.len() >= 6 && s.chars().take(6).all(|c| c.is_ascii_hexdigit()) {
        let v = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(0);
        let a = if s.len() >= 8 && s.chars().take(8).all(|c| c.is_ascii_hexdigit()) { v(6) } else { 255 };
        Color::rgba(v(0), v(2), v(4), a)
    } else {
        default
    }
}

pub fn layout(it: &Interp, res: &mut Resources, markup: &str, width: i32, p: &Profile) -> Layout {
    let base = Style { font: (p.font_type.clone(), p.font_size), color: p.font_colors[0], just: 0, lmargin: 0, rmargin: 0, link: None };
    let mut st = base.clone();
    let mut stack: Vec<Style> = Vec::new();
    let mut b = Builder { res, it, width: width.max(8), lines: Vec::new(), cur: Vec::new(), cur_w: 0, cur_just: 0, cur_lmargin: 0, cur_rmargin: 0, y: 0, last_h: 0 };
    let chars: Vec<char> = markup.chars().collect();
    let mut word = String::new();
    let mut i = 0;
    macro_rules! flush {
        () => {
            if !word.is_empty() {
                let w = std::mem::take(&mut word);
                b.add_word(&st, &w, false);
            }
        };
    }
    while i < chars.len() {
        let c = chars[i];
        match c {
            '<' => {
                let close = chars[i..].iter().position(|c| *c == '>');
                if let Some(rel) = close {
                    let tag: String = chars[i + 1..i + rel].iter().collect();
                    i += rel + 1;
                    flush!();
                    let (name, arg) = match tag.split_once(':') {
                        Some((n, a)) => (n.to_ascii_lowercase(), a.to_string()),
                        None => (tag.to_ascii_lowercase(), String::new()),
                    };
                    match name.as_str() {
                        "br" | "sbreak" => b.end_line(&st),
                        "font" => {
                            let (face, size) = match arg.rsplit_once(':') {
                                Some((f, s)) => (f.to_string(), s.parse::<i32>().unwrap_or(st.font.1)),
                                None => (arg.clone(), st.font.1),
                            };
                            st.font = (face, size);
                        }
                        "color" => st.color = hex_color(&arg, st.color),
                        "linkcolor" | "linkcolorhl" | "shadowcolor" | "shadow" | "bitmap" | "tab" | "clip" | "/clip" | "rmargin%" | "lmargin%" => {}
                        "just" => {
                            st.just = match arg.to_ascii_lowercase().as_str() {
                                "right" => 1,
                                "center" => 2,
                                _ => 0,
                            }
                        }
                        "lmargin" => st.lmargin = arg.parse().unwrap_or(0),
                        "rmargin" => st.rmargin = arg.parse().unwrap_or(0),
                        "a" => {
                            st.link = Some(arg.clone());
                            st.color = p.font_colors[4];
                        }
                        "/a" => {
                            st.link = None;
                            st.color = base.color;
                        }
                        "spush" => stack.push(st.clone()),
                        "spop" => {
                            if let Some(s) = stack.pop() {
                                st = s;
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
                word.push(c);
            }
            '\n' => {
                flush!();
                b.end_line(&st);
            }
            '\r' => {}
            ' ' | '\t' => {
                flush!();
                b.add_word(&st, " ", true);
            }
            c if (c as u32) < 0x12 => {
                // colour control characters inside markup text just select a colour
                flush!();
                let idx: [i8; 18] = [-1, 0, 1, 2, 3, 4, 5, 6, -1, -1, -1, 7, 8, -1, 9, -1, -1, -1];
                match c as u32 {
                    0x0f => st.color = base.color,
                    n if idx[n as usize] >= 0 => st.color = p.font_colors[idx[n as usize] as usize],
                    _ => {}
                }
            }
            _ => word.push(c),
        }
        i += 1;
    }
    flush!();
    if !b.cur.is_empty() {
        b.end_line(&st);
    }
    let height = (b.y - 2).max(0);
    Layout { lines: b.lines, height }
}
