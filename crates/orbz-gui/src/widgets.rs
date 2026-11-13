//! Per-frame layout of the container-like controls: scroll views, markup text and text lists.

use crate::canvas::gui;
use crate::ctl::*;
use crate::mltext;
use crate::profile::{profile_of, Profile};
use crate::state::{Gui, Inner};
use std::rc::Rc;
use torquescript::{Interp, ObjId};

#[derive(Clone, Copy, Debug, Default)]
pub struct Bars {
    /// size of the visible area inside the scroll control
    pub view: Pt,
    pub content: Pt,
    pub has_v: bool,
    pub has_h: bool,
    pub thick: i32,
}

pub const DEFAULT_THICK: i32 = 16;

fn bar_mode(it: &Interp, id: ObjId, k: &str) -> i32 {
    match field(it, id, k).to_ascii_lowercase().as_str() {
        "alwaysoff" => 0,
        "dynamic" => 1,
        _ => 2,
    }
}

pub fn max_scroll(b: &Bars) -> Pt {
    ((b.content.0 - b.view.0).max(0), (b.content.1 - b.view.1).max(0))
}

/// Layout of everything under the visible roots.
pub fn post_layout(it: &mut Interp) {
    let g = gui(it);
    let roots: Vec<ObjId> = {
        let gi = g.0.borrow();
        let mut v: Vec<ObjId> = gi.content.into_iter().collect();
        v.extend(gi.dialogs.iter().map(|d| d.0));
        v
    };
    for r in roots {
        if it.objects.contains_key(&r) {
            walk(it, &g, r);
        }
    }
}

fn walk(it: &mut Interp, g: &Gui, id: ObjId) {
    if !visible(it, id) {
        return;
    }
    match kind(it, id) {
        Kind::Scroll => scroll_layout(it, g, id),
        Kind::MlText => {
            // like the engine, the control grows to fit its text
            let ext = extent(it, id);
            let h = reflow_ml(it, g, id, ext.0);
            if h > 0 && h != ext.1 {
                set_pair(it, id, "extent", (ext.0, h));
                g.0.borrow_mut().repaint = true;
            }
        }
        Kind::TextList => text_list_size(it, g, id, false),
        _ => {}
    }
    for c in children(it, id) {
        walk(it, g, c);
    }
}

/// Compute (and cache) the layout of a markup text control. Returns its height.
pub fn reflow_ml(it: &mut Interp, g: &Gui, id: ObjId, width: i32) -> i32 {
    let text = field(it, id, "text");
    let key = format!("{}|{}", width, text);
    {
        let mut gi = g.0.borrow_mut();
        if let Some((k, l)) = &gi.node(id).ml {
            if *k == key {
                return l.height;
            }
        }
    }
    let Some(pid) = profile_of(it, id) else { return 0 };
    let p = Profile::read(it, pid);
    let mut gi = g.0.borrow_mut();
    let Inner { res, .. } = &mut *gi;
    let l = Rc::new(mltext::layout(it, res, &text, width, &p));
    let h = l.height;
    gi.node(id).ml = Some((key, l));
    gi.repaint = true;
    h
}

pub fn row_height(it: &Interp, g: &Gui, id: ObjId) -> i32 {
    let Some(pid) = profile_of(it, id) else { return 20 };
    let p = Profile::read(it, pid);
    let mut gi = g.0.borrow_mut();
    gi.res.font(it, &p.font_type, p.font_size).map(|f| f.height as i32 + 2).unwrap_or(20)
}

fn text_list_size(it: &mut Interp, g: &Gui, id: ObjId, force: bool) {
    let in_scroll = parent(it, id).map(|p| kind(it, p) == Kind::Scroll).unwrap_or(false);
    let rh = row_height(it, g, id);
    it.set_field(id, "rowheight", rh as f64);
    if !(in_scroll || force) {
        return;
    }
    let n = g.0.borrow_mut().node(id).rows.len() as i32;
    let ext = extent(it, id);
    if ext.1 != n * rh {
        set_pair(it, id, "extent", (ext.0, (n * rh).max(1)));
    }
}

fn scroll_layout(it: &mut Interp, g: &Gui, id: ObjId) {
    let ext = extent(it, id);
    let kids = children(it, id);
    let Some(&content) = kids.first() else { return };
    let (vm, hm) = (bar_mode(it, id, "vscrollbar"), bar_mode(it, id, "hscrollbar"));
    // scroll bar thickness comes from the skin
    let thick = {
        let name = profile_of(it, id).map(|p| Profile::read(it, p).bitmap).unwrap_or_default();
        let mut gi = g.0.borrow_mut();
        match gi.res.bitmap_array(it, &name) {
            Some((_, cells)) if cells.len() > 5 => cells[3].2.max(4),
            _ => DEFAULT_THICK,
        }
    };
    let fit = |it: &mut Interp, w: i32| -> Pt {
        match kind(it, content) {
            Kind::MlText => {
                let h = reflow_ml(it, g, content, w);
                set_pair(it, content, "extent", (w, h.max(1)));
            }
            Kind::TextList => {
                text_list_size(it, g, content, true);
                let e = extent(it, content);
                set_pair(it, content, "extent", (w.max(e.0.min(w)), e.1));
            }
            _ => {}
        }
        extent(it, content)
    };
    let mut has_v = vm == 2;
    let mut has_h = hm == 2;
    let mut view = (ext.0 - if has_v { thick } else { 0 }, ext.1 - if has_h { thick } else { 0 });
    let mut c = fit(it, view.0);
    if vm == 1 && c.1 > view.1 {
        has_v = true;
        view.0 = ext.0 - thick;
        c = fit(it, view.0);
    }
    if hm == 1 && c.0 > view.0 {
        has_h = true;
        view.1 = ext.1 - thick;
        if vm == 1 && !has_v && c.1 > view.1 {
            has_v = true;
            view.0 = ext.0 - thick;
            c = fit(it, view.0);
        }
    }
    if vm == 0 {
        has_v = false;
    }
    if hm == 0 {
        has_h = false;
    }
    let bars = Bars { view, content: c, has_v, has_h, thick };
    let ms = max_scroll(&bars);
    let sc = {
        let mut gi = g.0.borrow_mut();
        let n = gi.node(id);
        n.scroll = (n.scroll.0.clamp(0, ms.0), n.scroll.1.clamp(0, ms.1));
        n.bars = bars;
        n.scroll
    };
    let want = (-sc.0, -sc.1);
    if position(it, content) != want {
        set_pair(it, content, "position", want);
        g.0.borrow_mut().repaint = true;
    }
}
