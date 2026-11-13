//! Sizing and alignment: the engine's `GuiControl::resize` / `parentResized`, with the Orbz
//! `hAlign` / `vAlign` additions (decoded from the executable).

use crate::ctl::*;
use torquescript::{Interp, ObjId, Value};

fn horiz_sizing(s: &str) -> u8 {
    match s.to_ascii_lowercase().as_str() {
        "width" => 1,
        "left" => 2,
        "center" => 3,
        "relative" => 4,
        _ => 0, // right
    }
}
fn vert_sizing(s: &str) -> u8 {
    match s.to_ascii_lowercase().as_str() {
        "height" => 1,
        "top" => 2,
        "center" => 3,
        "relative" => 4,
        _ => 0, // bottom
    }
}
fn h_align(s: &str) -> u8 {
    match s.to_ascii_lowercase().as_str() {
        "center" => 1,
        "right" => 2,
        "width" => 3,
        _ => 0,
    }
}
fn v_align(s: &str) -> u8 {
    match s.to_ascii_lowercase().as_str() {
        "center" => 1,
        "bottom" => 2,
        "height" => 3,
        _ => 0,
    }
}

fn num(it: &Interp, id: ObjId, k: &str) -> i32 {
    it.get_field(id, k).as_num() as i32
}

/// Place and size `id`; children are told about the change (`parentResized`).
pub fn resize(it: &mut Interp, id: ObjId, pos: Pt, ext: Pt) {
    let min = min_extent(it, id);
    let ext = (ext.0.max(min.0), ext.1.max(min.1));
    let old = extent(it, id);
    for c in children(it, id) {
        parent_resized(it, c, old, ext);
    }
    set_pair(it, id, "position", pos);
    set_pair(it, id, "extent", ext);
    it.call_method_opt(id, "onresize", &[Value::from(ext.0 as f64), Value::from(ext.1 as f64)]);
}

/// The control's parent changed from extent `old` to `new`.
pub fn parent_resized(it: &mut Interp, id: ObjId, old: Pt, new: Pt) {
    let (mut x, mut y) = position(it, id);
    let (mut w, mut h) = extent(it, id);
    let hs = horiz_sizing(&field(it, id, "horizsizing"));
    match hs {
        3 => x = (new.0 - w) >> 1,
        1 => w += new.0 - old.0,
        2 => x += new.0 - old.0,
        4 if old.0 != 0 => {
            let nx = (new.0 * x) / old.0;
            w = ((w + x) * new.0) / old.0 - nx;
            x = nx;
        }
        _ => {}
    }
    let vs = vert_sizing(&field(it, id, "vertsizing"));
    match vs {
        3 => y = (new.1 - h) >> 1,
        1 => h += new.1 - old.1,
        2 => y += new.1 - old.1,
        4 if old.1 != 0 => {
            let ny = (new.1 * y) / old.1;
            h = ((h + y) * new.1) / old.1 - ny;
            y = ny;
        }
        _ => {}
    }
    let ha = h_align(&field(it, id, "halign"));
    let hp = num(it, id, "halignpadding");
    match ha {
        1 => x = ((new.0 - w) >> 1) + hp,
        2 => x = (new.0 - hp) - w,
        3 => w = (new.0 - hp) - x,
        _ => {}
    }
    let va = v_align(&field(it, id, "valign"));
    let vp = num(it, id, "valignpadding");
    match va {
        1 => y = ((new.1 - h) >> 1) + vp,
        2 => y = (new.1 - vp) - h,
        3 => h = (new.1 - vp) - y,
        _ => {}
    }
    resize(it, id, (x, y), (w, h));
}

/// Absolute position of a control's top-left corner (sums positions up to the top of its tree).
pub fn global_position(it: &Interp, id: ObjId) -> Pt {
    let mut p = position(it, id);
    let mut cur = parent(it, id);
    while let Some(c) = cur {
        if !is_gui(it, c) || kind(it, c) == Kind::Canvas {
            break;
        }
        let q = position(it, c);
        p = (p.0 + q.0, p.1 + q.1);
        cur = parent(it, c);
    }
    p
}
