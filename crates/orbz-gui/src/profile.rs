//! `GuiControlProfile` objects decoded into plain structs.

use crate::ctl::{field, flag, ints};
use orbz_gfx::Color;
use torquescript::{Interp, ObjId};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Justify {
    Left,
    Right,
    Center,
}

#[derive(Clone, Debug)]
pub struct Profile {
    pub id: ObjId,
    pub opaque: bool,
    pub fill: Color,
    pub fill_hl: Color,
    pub fill_na: Color,
    pub border: i32,
    pub border_thickness: i32,
    pub border_color: Color,
    pub border_hl: Color,
    pub border_na: Color,
    pub font_type: String,
    pub font_size: i32,
    /// fontColors[0..9]; [0] = fontColor, [1] = fontColorHL, [2] = NA, [3] = SEL, [4] = Link, [5] = LinkHL
    pub font_colors: [Color; 10],
    pub justify: Justify,
    pub text_offset: (i32, i32),
    pub bitmap: String,
    pub has_bitmap_array: bool,
    pub auto_w: bool,
    pub auto_h: bool,
    pub frame_rate: i32,
    pub shadow: bool,
    pub modal: bool,
    pub can_key_focus: bool,
    pub tab: bool,
    pub cursor_color: Color,
    pub number_only: bool,
    pub mouse_over_selected: bool,
}

pub fn color(s: &str, default: Color) -> Color {
    let v: Vec<f64> = s.split_whitespace().filter_map(|t| t.parse().ok()).collect();
    if v.len() < 3 {
        return default;
    }
    // components are 0..255; values written as fractions (all <= 1.0 with a decimal point) are scaled
    let frac = s.contains('.') && v.iter().all(|c| *c <= 1.0);
    let c = |x: f64| -> u8 { (if frac { x * 255.0 } else { x }).round().clamp(0.0, 255.0) as u8 };
    Color::rgba(c(v[0]), c(v[1]), c(v[2]), if v.len() > 3 { c(v[3]) } else { 255 })
}

impl Profile {
    pub fn read(it: &Interp, id: ObjId) -> Profile {
        let col = |k: &str, d: Color| color(&field(it, id, k), d);
        let font_color = col("fontcolor", Color::rgba(0, 0, 0, 255));
        let mut fc = [font_color; 10];
        fc[1] = col("fontcolorhl", font_color);
        fc[2] = col("fontcolorna", font_color);
        fc[3] = col("fontcolorsel", font_color);
        fc[4] = col("fontcolorlink", font_color);
        fc[5] = col("fontcolorlinkhl", font_color);
        for (i, c) in fc.iter_mut().enumerate().skip(0) {
            let k = format!("fontcolors[{}]", i);
            let s = field(it, id, &k);
            if !s.is_empty() {
                *c = color(&s, *c);
            }
        }
        let justify = match field(it, id, "justify").to_ascii_lowercase().as_str() {
            "right" => Justify::Right,
            "center" => Justify::Center,
            _ => Justify::Left,
        };
        let to = ints(&field(it, id, "textoffset"));
        let fs = field(it, id, "fontsize").parse::<f64>().unwrap_or(14.0) as i32;
        let ft = field(it, id, "fonttype");
        let num = |k: &str, d: i32| field(it, id, k).parse::<f64>().map(|v| v as i32).unwrap_or(d);
        Profile {
            id,
            opaque: flag(it, id, "opaque", false),
            fill: col("fillcolor", Color::rgba(255, 0, 255, 255)),
            fill_hl: col("fillcolorhl", Color::rgba(255, 0, 255, 255)),
            fill_na: col("fillcolorna", Color::rgba(255, 0, 255, 255)),
            border: num("border", 0),
            border_thickness: num("borderthickness", 1).max(1),
            border_color: col("bordercolor", Color::rgba(0, 0, 0, 255)),
            border_hl: col("bordercolorhl", Color::rgba(128, 128, 128, 255)),
            border_na: col("bordercolorna", Color::rgba(64, 64, 64, 255)),
            font_type: if ft.is_empty() { "Arial".into() } else { ft },
            font_size: if fs <= 0 { 14 } else { fs },
            font_colors: fc,
            justify,
            text_offset: if to.len() >= 2 { (to[0], to[1]) } else { (0, 0) },
            bitmap: field(it, id, "bitmap"),
            has_bitmap_array: flag(it, id, "hasbitmaparray", false),
            auto_w: flag(it, id, "autosizewidth", false),
            auto_h: flag(it, id, "autosizeheight", false),
            frame_rate: num("framerate", 10).max(1),
            shadow: flag(it, id, "shadow", false),
            modal: flag(it, id, "modal", true),
            can_key_focus: flag(it, id, "cankeyfocus", false),
            tab: flag(it, id, "tab", false),
            cursor_color: col("cursorcolor", Color::rgba(0, 0, 0, 255)),
            number_only: flag(it, id, "numbersonly", false),
            mouse_over_selected: flag(it, id, "mouseoverselected", false),
        }
    }
}

/// The profile object a control uses (`profile` field, falling back to GuiDefaultProfile).
pub fn profile_of(it: &Interp, ctl: ObjId) -> Option<ObjId> {
    let name = field(it, ctl, "profile");
    if let Some(p) = it.find_object_str(&name) {
        return Some(p);
    }
    // the engine also tries "<ControlClass>Profile" minus "Ctrl" (e.g. GuiTextProfile)
    it.find_object_str("GuiDefaultProfile")
}
