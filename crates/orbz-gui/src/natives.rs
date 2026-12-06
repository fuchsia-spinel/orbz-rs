//! Console functions and methods of the GUI classes.

use crate::canvas::*;
use crate::ctl::*;
use crate::layout;
use crate::state::{Gui, Row};
use std::rc::Rc;
use torquescript::{Interp, ObjId, Value};

fn a(args: &[Value], i: usize) -> String {
    args.get(i).map(|v| v.as_string()).unwrap_or_default()
}
fn n(args: &[Value], i: usize) -> f64 {
    args.get(i).map(|v| v.as_num()).unwrap_or(0.0)
}
fn obj(it: &Interp, args: &[Value], i: usize) -> Option<ObjId> {
    args.get(i).and_then(|v| it.find_object(v))
}
fn b(args: &[Value], i: usize) -> bool {
    args.get(i).map(|v| v.as_bool()).unwrap_or(true)
}

fn filter(it: &Interp, id: ObjId, key: &str, v: Value) -> Value {
    if matches!(key, "bitmap" | "bitmapname") {
        if let Value::Str(s) = &v {
            if s.starts_with("./") || s.starts_with("~/") {
                let is_gui_obj = it.objects.get(&id).map(|o| o.class.to_ascii_lowercase().starts_with("gui")).unwrap_or(false);
                if is_gui_obj {
                    return Value::from(it.expand_filename(s));
                }
            }
        }
    }
    v
}

fn set_text(it: &mut Interp, id: ObjId, t: &str) {
    it.set_field(id, "text", t);
    let g = gui(it);
    match kind(it, id) {
        Kind::Text | Kind::Button | Kind::Check => {
            if g.0.borrow().nodes.get(&id).map(|n| n.awake).unwrap_or(false) {
                auto_size_text(it, &g, id);
            }
        }
        _ => {}
    }
    g.0.borrow_mut().repaint = true;
}

pub fn install(it: &mut Interp, screen: Pt, follow_prefs: bool) {
    it.ext_insert(Rc::new(Gui::new(screen)));
    crate::display::install(it, screen, follow_prefs);
    it.field_filter = Some(Rc::new(filter));

    // ---- canvas
    it.register_fn("createcanvas", |it, args| {
        let title = a(args, 0);
        let g = gui(it);
        if g.0.borrow().canvas.is_some() {
            return Value::from(true);
        }
        let id = it.create_object("GuiCanvas", Some("Canvas"), false);
        it.set_field(id, "title", title);
        crate::display::apply_prefs(it);
        let screen = g.0.borrow().screen;
        set_pair(it, id, "extent", screen);
        g.0.borrow_mut().canvas = Some(id);
        Value::from(true)
    });
    it.register_method("GuiCanvas", "setContent", |it, _, args| {
        let c = obj(it, args, 0);
        set_content(it, c);
        Value::empty()
    });
    // the canvas is a group whose children are the content control followed by the open dialogs;
    // scripts (GuiCanvas::checkCursor) enumerate them with getCount/getObject
    it.register_method("GuiCanvas", "getCount", |it, _, _| {
        let g = gui(it);
        let i = g.0.borrow();
        Value::from(i.content.iter().count() + i.dialogs.len())
    });
    it.register_method("GuiCanvas", "getObject", |it, _, args| {
        let g = gui(it);
        let i = g.0.borrow();
        let k = n(args, 0).max(0.0) as usize;
        let all: Vec<ObjId> = i.content.iter().copied().chain(i.dialogs.iter().map(|d| d.0)).collect();
        all.get(k).map(|c| Value::from(*c as f64)).unwrap_or_else(Value::empty)
    });
    it.register_method("GuiCanvas", "getContent", |it, _, _| gui(it).0.borrow().content.map(|c| Value::from(c as f64)).unwrap_or_else(Value::empty));
    it.register_method("GuiCanvas", "pushDialog", |it, _, args| {
        if let Some(c) = obj(it, args, 0) {
            push_dialog(it, c, n(args, 1) as i32);
        }
        Value::empty()
    });
    it.register_method("GuiCanvas", "popDialog", |it, _, args| {
        let c = obj(it, args, 0);
        pop_dialog(it, c);
        Value::empty()
    });
    it.register_method("GuiCanvas", "popLayer", |it, _, args| {
        pop_layer(it, n(args, 0) as i32);
        Value::empty()
    });
    for (name, on) in [("cursorOn", true), ("showCursor", true), ("cursorOff", false), ("hideCursor", false)] {
        it.register_method("GuiCanvas", name, move |it, _, _| {
            gui(it).0.borrow_mut().cursor_on = on;
            Value::empty()
        });
    }
    it.register_method("GuiCanvas", "isCursorOn", |it, _, _| Value::from(gui(it).0.borrow().cursor_on));
    it.register_method("GuiCanvas", "setCursor", |it, this, args| {
        it.set_field(this, "cursor_name", a(args, 0));
        Value::empty()
    });
    it.register_method("GuiCanvas", "repaint", |it, _, _| {
        gui(it).0.borrow_mut().repaint = true;
        Value::empty()
    });
    it.register_method("GuiCanvas", "renderFront", |_, _, _| Value::empty());
    it.register_method("GuiCanvas", "reset", |_, _, _| Value::empty());
    it.register_method("GuiCanvas", "setCursorPos", |it, _, args| {
        let v: Vec<i32> = if args.len() == 1 { ints(&a(args, 0)) } else { vec![n(args, 0) as i32, n(args, 1) as i32] };
        if v.len() >= 2 {
            gui(it).0.borrow_mut().cursor_pos = (v[0], v[1]);
        }
        Value::empty()
    });
    it.register_method("GuiCanvas", "getCursorPos", |it, _, _| {
        let p = gui(it).0.borrow().cursor_pos;
        Value::from(format!("{} {}", p.0, p.1))
    });
    it.register_fn("getcontrolfromscreen", |_, _| Value::empty());

    // ---- GuiControl
    it.register_method("GuiControl", "setAlpha", |it, this, args| {
        let g = gui(it);
        set_alpha(it, &g, this, n(args, 0) as f32);
        g.0.borrow_mut().repaint = true;
        Value::empty()
    });
    it.register_method("GuiControl", "getAlpha", |it, this, _| Value::from(alpha(it, this) as f64));
    it.register_method("GuiControl", "animateAlpha", |it, this, args| {
        let g = gui(it);
        animate_alpha(it, &g, this, n(args, 0) as f32, n(args, 1).max(0.0) as u64, n(args, 2).max(0.0) as u64);
        Value::empty()
    });
    it.register_method("GuiControl", "animatePosition", |it, this, args| {
        let g = gui(it);
        let to = (n(args, 0) as i32, n(args, 1) as i32);
        let mut dur = n(args, 3).max(0.0);
        if dur == 0.0 {
            let p = position(it, this);
            let d = (((to.0 - p.0).pow(2) + (to.1 - p.1).pow(2)) as f64).sqrt();
            dur = if n(args, 4) > 0.0 { d / n(args, 4) } else { 0.0 };
        }
        animate_move(it, &g, this, to, n(args, 2).max(0.0) as u64, dur as u64, false);
        Value::empty()
    });
    it.register_method("GuiControl", "animateExtent", |it, this, args| {
        let g = gui(it);
        let to = (n(args, 0) as i32, n(args, 1) as i32);
        let mut dur = n(args, 3).max(0.0);
        if dur == 0.0 {
            let p = extent(it, this);
            let d = (((to.0 - p.0).pow(2) + (to.1 - p.1).pow(2)) as f64).sqrt();
            dur = if n(args, 4) > 0.0 { d / n(args, 4) } else { 0.0 };
        }
        animate_move(it, &g, this, to, n(args, 2).max(0.0) as u64, dur as u64, true);
        Value::empty()
    });
    it.register_method("GuiControl", "isActive", |it, this, _| Value::from(active(it, this)));
    it.register_method("GuiControl", "isVisible", |it, this, _| Value::from(visible(it, this)));
    it.register_method("GuiControl", "add", |it, this, args| {
        for v in args {
            if let Some(c) = it.find_object(v) {
                it.add_to_group(this, c);
                wake_added(it, this, c);
            }
        }
        Value::default()
    });
    it.register_method("GuiControl", "isAwake", |it, this, _| Value::from(gui(it).0.borrow().nodes.get(&this).map(|n| n.awake).unwrap_or(false)));
    it.register_method("GuiControl", "setActive", |it, this, args| {
        it.set_field(this, "active", b(args, 0));
        Value::empty()
    });
    it.register_method("GuiControl", "setVisible", |it, this, args| {
        it.set_field(this, "visible", b(args, 0));
        gui(it).0.borrow_mut().repaint = true;
        Value::empty()
    });
    it.register_method("GuiControl", "resize", |it, this, args| {
        layout::resize(it, this, (n(args, 0) as i32, n(args, 1) as i32), (n(args, 2) as i32, n(args, 3) as i32));
        Value::empty()
    });
    it.register_method("GuiControl", "getPosition", |it, this, _| {
        let p = position(it, this);
        Value::from(format!("{} {}", p.0, p.1))
    });
    it.register_method("GuiControl", "getExtent", |it, this, _| {
        let p = extent(it, this);
        Value::from(format!("{} {}", p.0, p.1))
    });
    it.register_method("GuiControl", "getMinExtent", |it, this, _| {
        let p = min_extent(it, this);
        Value::from(format!("{} {}", p.0, p.1))
    });
    it.register_method("GuiControl", "setProfile", |it, this, args| {
        it.set_field(this, "profile", a(args, 0));
        Value::empty()
    });
    it.register_method("GuiControl", "makeFirstResponder", |it, this, args| {
        let g = gui(it);
        g.0.borrow_mut().focus = if b(args, 0) { Some(this) } else { None };
        Value::empty()
    });
    it.register_method("GuiControl", "setValue", |it, this, args| {
        match kind(it, this) {
            Kind::Text | Kind::TextEdit | Kind::Button | Kind::Check | Kind::MlText => set_text(it, this, &a(args, 0)),
            _ => it.set_field(this, "value", a(args, 0)),
        }
        Value::empty()
    });
    it.register_method("GuiControl", "getValue", |it, this, _| match kind(it, this) {
        Kind::Text | Kind::TextEdit | Kind::Button | Kind::Check | Kind::MlText => it.get_field(this, "text"),
        _ => it.get_field(this, "value"),
    });

    // ---- text-like controls
    for class in ["GuiTextCtrl", "GuiButtonBaseCtrl", "GuiMLTextCtrl", "GuiTextEditCtrl", "GuiPopUpMenuCtrl"] {
        it.register_method(class, "setText", |it, this, args| {
            set_text(it, this, &a(args, 0));
            Value::empty()
        });
        it.register_method(class, "getText", |it, this, _| it.get_field(this, "text"));
    }
    it.register_method("GuiMLTextCtrl", "addText", |it, this, args| {
        let t = format!("{}{}", field(it, this, "text"), a(args, 0));
        set_text(it, this, &t);
        Value::empty()
    });
    // lays the text out now, so a script that sizes a window to it right after setText sees the final height
    it.register_method("GuiMLTextCtrl", "forceReflow", |it, this, _| {
        let g = gui(it);
        let ext = extent(it, this);
        let h = crate::widgets::reflow_ml(it, &g, this, ext.0);
        if h > 0 && h != ext.1 {
            set_pair(it, this, "extent", (ext.0, h));
            g.0.borrow_mut().repaint = true;
        }
        Value::empty()
    });
    for m in ["scrollToTag", "scrollToTop", "setCursorPosition"] {
        it.register_method("GuiMLTextCtrl", m, |_, _, _| Value::empty());
    }
    for m in ["scrollToTop", "scrollToBottom"] {
        it.register_method("GuiScrollCtrl", m, |_, _, _| Value::empty());
    }
    it.register_method("GuiTextEditCtrl", "setCursorPos", |it, this, args| {
        gui(it).0.borrow_mut().node(this).cursor = n(args, 0).max(0.0) as usize;
        Value::empty()
    });
    it.register_method("GuiTextEditCtrl", "getCursorPos", |it, this, _| Value::from(gui(it).0.borrow_mut().node(this).cursor as f64));
    it.register_method("GuiButtonBaseCtrl", "performClick", |it, this, _| {
        click(it, this);
        Value::empty()
    });
    it.register_method("GuiBitmapCtrl", "setBitmap", |it, this, args| {
        it.set_field(this, "bitmap", a(args, 0));
        gui(it).0.borrow_mut().repaint = true;
        Value::empty()
    });
    it.register_method("GuiBitmapCtrl", "setValue", |_, _, _| Value::empty());
    for (name, play) in [("play", true), ("stop", false), ("pause", false)] {
        it.register_method("GuiAnimatedBitmapCtrl", name, move |it, this, _| {
            let now = it.sim_time;
            let g = gui(it);
            if !play {
                // stopping at this moment: the frame it stops on is the one for this moment
                crate::canvas::step_anim_bitmap(it, &g, this, now);
            }
            let mut gi = g.0.borrow_mut();
            let nd = gi.node(this);
            nd.abm.playing = play;
            if play {
                nd.abm.last = now;
                nd.abm.acc = 0;
                if nd.abm.dir == 0 {
                    nd.abm.dir = 1;
                }
            }
            Value::empty()
        });
    }
    it.register_method("GuiAnimatedBitmapCtrl", "rewind", |it, this, _| {
        let g = gui(it);
        let mut gi = g.0.borrow_mut();
        let nd = gi.node(this);
        nd.abm.frame = 0;
        nd.abm.dir = 1;
        nd.abm.acc = 0;
        gi.repaint = true;
        Value::empty()
    });
    it.register_method("GuiAnimatedBitmapCtrl", "setFrame", |it, this, args| {
        let f = n(args, 0) as i32;
        let g = gui(it);
        let mut gi = g.0.borrow_mut();
        gi.node(this).abm.frame = f.max(0);
        gi.repaint = true;
        Value::empty()
    });
    // the frame as of this moment: the animation is brought up to the clock first, not left at what the last screen frame drew
    it.register_method("GuiAnimatedBitmapCtrl", "getFrame", |it, this, _| {
        let g = gui(it);
        crate::canvas::step_anim_bitmap(it, &g, this, it.sim_time);
        let f = g.0.borrow_mut().node(this).abm.frame;
        Value::from(f)
    });
    it.register_method("GuiAnimatedBitmapCtrl", "isPlaying", |it, this, _| {
        let g = gui(it);
        crate::canvas::step_anim_bitmap(it, &g, this, it.sim_time);
        let p = g.0.borrow_mut().node(this).abm.playing;
        Value::from(p)
    });
    it.register_method("GuiAnimatedBitmapCtrl", "getTotalFrames", |it, this, _| {
        let bmp = {
            let prof = crate::profile::profile_of(it, this).map(|p| crate::profile::Profile::read(it, p));
            prof.map(|p| p.bitmap).unwrap_or_default()
        };
        let g = gui(it);
        let c = g.0.borrow_mut().res.bitmap_array(it, &bmp).map(|(_, c)| c.len()).unwrap_or(0);
        Value::from(c)
    });
    // ---- clock and bitmap font HUD controls
    it.register_method("GuiClockHud", "reset", |it, this, _| {
        let now = it.sim_time;
        let g = gui(it);
        let mut gi = g.0.borrow_mut();
        let c = &mut gi.node(this).clock;
        c.running = true;
        c.countdown = false;
        c.start = now;
        Value::empty()
    });
    it.register_method("GuiClockHud", "setTime", |it, this, args| {
        let now = it.sim_time;
        let total = (n(args, 0).max(0.0) * 1000.0) as u64;
        let g = gui(it);
        let mut gi = g.0.borrow_mut();
        let c = &mut gi.node(this).clock;
        c.running = true;
        c.countdown = true;
        c.start = now;
        c.total_ms = total;
        Value::empty()
    });
    it.register_method("GuiClockHud", "getTime", |it, this, _| {
        let now = it.sim_time;
        let g = gui(it);
        let mut gi = g.0.borrow_mut();
        let v = crate::render::clock_value(now, &gi.node(this).clock);
        Value::from(v as f64)
    });
    it.register_method("GuiClockHud", "stop", |it, this, _| {
        let now = it.sim_time;
        let g = gui(it);
        let mut gi = g.0.borrow_mut();
        let c = &mut gi.node(this).clock;
        c.shown = crate::render::clock_value(now, c);
        c.running = false;
        Value::empty()
    });
    it.register_method("GuiBitmapFontCtrl", "setText", |it, this, args| {
        let t = a(args, 0);
        it.set_field(this, "text", t.clone());
        // the control is as wide as its text and as tall as a glyph, then re-aligned in its parent
        let bmp = crate::profile::profile_of(it, this).map(|p| crate::profile::Profile::read(it, p).bitmap).unwrap_or_default();
        let g = gui(it);
        let cells = g.0.borrow_mut().res.bitmap_array(it, &bmp).map(|(_, c)| c);
        if let Some(cells) = cells {
            let w: i32 = t.chars().filter_map(crate::render::bitmap_font_cell).filter_map(|i| cells.get(i)).map(|c| c.2).sum();
            let h = cells.first().map(|c| c.3).unwrap_or(0);
            let pos = position(it, this);
            layout::resize(it, this, pos, (w, h));
            if let Some(par) = parent(it, this) {
                let pe = extent(it, par);
                layout::parent_resized(it, this, pe, pe);
            }
        }
        g.0.borrow_mut().repaint = true;
        Value::empty()
    });
    it.register_method("GuiBitmapFontCtrl", "getText", |it, this, _| it.get_field(this, "text"));
    it.register_method("GuiAnimatedButtonCtrl", "setIdle", |it, this, _| {
        let now = it.sim_time;
        let g = gui(it);
        let mut gi = g.0.borrow_mut();
        let nd = gi.node(this);
        if nd.btn.ready {
            set_state(&mut nd.btn, 0, now);
        }
        nd.hover = false;
        nd.down = false;
        Value::empty()
    });

    // ---- pop-up menus
    it.register_method("GuiPopUpMenuCtrl", "add", |it, this, args| {
        let (t, id) = (a(args, 0), n(args, 1) as i32);
        gui(it).0.borrow_mut().node(this).popup.push((id, t));
        Value::empty()
    });
    it.register_method("GuiPopUpMenuCtrl", "clear", |it, this, _| {
        let g = gui(it);
        let mut gi = g.0.borrow_mut();
        let nd = gi.node(this);
        nd.popup.clear();
        nd.popup_selected = -1;
        Value::empty()
    });
    it.register_method("GuiPopUpMenuCtrl", "size", |it, this, _| Value::from(gui(it).0.borrow_mut().node(this).popup.len() as f64));
    it.register_method("GuiPopUpMenuCtrl", "setSelected", |it, this, args| {
        let id = n(args, 0) as i32;
        let g = gui(it);
        let t = {
            let mut gi = g.0.borrow_mut();
            let nd = gi.node(this);
            nd.popup_selected = id;
            nd.popup.iter().find(|e| e.0 == id).map(|e| e.1.clone())
        };
        if let Some(t) = t {
            it.set_field(this, "text", t);
        }
        Value::empty()
    });
    it.register_method("GuiPopUpMenuCtrl", "getSelected", |it, this, _| Value::from(gui(it).0.borrow_mut().node(this).popup_selected as f64));
    it.register_method("GuiPopUpMenuCtrl", "getTextById", |it, this, args| {
        let id = n(args, 0) as i32;
        let t = gui(it).0.borrow_mut().node(this).popup.iter().find(|e| e.0 == id).map(|e| e.1.clone()).unwrap_or_default();
        Value::from(t)
    });
    it.register_method("GuiPopUpMenuCtrl", "findText", |it, this, args| {
        let t = a(args, 0);
        let r = gui(it).0.borrow_mut().node(this).popup.iter().find(|e| e.1.eq_ignore_ascii_case(&t)).map(|e| e.0).unwrap_or(-1);
        Value::from(r as f64)
    });
    it.register_method("GuiPopUpMenuCtrl", "getValue", |it, this, _| it.get_field(this, "text"));
    for m in ["sort", "addScheme", "forceOnAction", "forceClose", "setEnumContent", "replaceText"] {
        it.register_method("GuiPopUpMenuCtrl", m, |_, _, _| Value::empty());
    }

    // ---- text lists
    it.register_method("GuiTextListCtrl", "addRow", |it, this, args| {
        let row = Row { id: n(args, 0) as i32, text: a(args, 1), active: true };
        let g = gui(it);
        let mut gi = g.0.borrow_mut();
        let nd = gi.node(this);
        let at = args.get(2).map(|v| v.as_num() as i64).filter(|i| *i >= 0 && (*i as usize) <= nd.rows.len());
        match at {
            Some(i) => nd.rows.insert(i as usize, row),
            None => nd.rows.push(row),
        }
        Value::from((nd.rows.len() - 1) as f64)
    });
    it.register_method("GuiTextListCtrl", "clear", |it, this, _| {
        let g = gui(it);
        let mut gi = g.0.borrow_mut();
        let nd = gi.node(this);
        nd.rows.clear();
        nd.selected = None;
        Value::empty()
    });
    it.register_method("GuiTextListCtrl", "rowCount", |it, this, _| Value::from(gui(it).0.borrow_mut().node(this).rows.len() as f64));
    it.register_method("GuiTextListCtrl", "removeRowById", |it, this, args| {
        let id = n(args, 0) as i32;
        let g = gui(it);
        let mut gi = g.0.borrow_mut();
        let nd = gi.node(this);
        nd.rows.retain(|r| r.id != id);
        nd.selected = None;
        Value::empty()
    });
    it.register_method("GuiTextListCtrl", "removeRow", |it, this, args| {
        let i = n(args, 0) as usize;
        let g = gui(it);
        let mut gi = g.0.borrow_mut();
        let nd = gi.node(this);
        if i < nd.rows.len() {
            nd.rows.remove(i);
        }
        nd.selected = None;
        Value::empty()
    });
    // Selecting a row, by a script or by a click, calls the list's `onSelect(%this, %id, %text)` (GuiTextListCtrl::onCellSelected).
    // Without it the search screen never filled its player and details panels: only `searchHostList::onSelect` does.
    it.register_method("GuiTextListCtrl", "setSelectedById", |it, this, args| {
        let id = n(args, 0) as i32;
        let picked = {
            let g = gui(it);
            let mut gi = g.0.borrow_mut();
            let nd = gi.node(this);
            nd.selected = nd.rows.iter().position(|r| r.id == id);
            nd.selected.map(|i| (nd.rows[i].id, nd.rows[i].text.clone()))
        };
        if let Some((rid, text)) = picked {
            fire_select(it, this, rid, text);
        }
        Value::empty()
    });
    it.register_method("GuiTextListCtrl", "setSelectedRow", |it, this, args| {
        let i = n(args, 0) as usize;
        let picked = {
            let g = gui(it);
            let mut gi = g.0.borrow_mut();
            let nd = gi.node(this);
            nd.selected = if i < nd.rows.len() { Some(i) } else { None };
            nd.selected.map(|i| (nd.rows[i].id, nd.rows[i].text.clone()))
        };
        if let Some((rid, text)) = picked {
            fire_select(it, this, rid, text);
        }
        Value::empty()
    });
    it.register_method("GuiTextListCtrl", "clearSelection", |it, this, _| {
        gui(it).0.borrow_mut().node(this).selected = None;
        Value::empty()
    });
    it.register_method("GuiTextListCtrl", "getSelectedId", |it, this, _| {
        let g = gui(it);
        let mut gi = g.0.borrow_mut();
        let nd = gi.node(this);
        Value::from(nd.selected.and_then(|i| nd.rows.get(i)).map(|r| r.id as f64).unwrap_or(-1.0))
    });
    it.register_method("GuiTextListCtrl", "getRowText", |it, this, args| {
        let i = n(args, 0) as usize;
        Value::from(gui(it).0.borrow_mut().node(this).rows.get(i).map(|r| r.text.clone()).unwrap_or_default())
    });
    it.register_method("GuiTextListCtrl", "getRowTextById", |it, this, args| {
        let id = n(args, 0) as i32;
        Value::from(gui(it).0.borrow_mut().node(this).rows.iter().find(|r| r.id == id).map(|r| r.text.clone()).unwrap_or_default())
    });
    it.register_method("GuiTextListCtrl", "getRowId", |it, this, args| {
        let i = n(args, 0) as usize;
        Value::from(gui(it).0.borrow_mut().node(this).rows.get(i).map(|r| r.id as f64).unwrap_or(-1.0))
    });
    it.register_method("GuiTextListCtrl", "getRowNumById", |it, this, args| {
        let id = n(args, 0) as i32;
        Value::from(gui(it).0.borrow_mut().node(this).rows.iter().position(|r| r.id == id).map(|i| i as f64).unwrap_or(-1.0))
    });
    it.register_method("GuiTextListCtrl", "findTextIndex", |it, this, args| {
        let t = a(args, 0);
        Value::from(gui(it).0.borrow_mut().node(this).rows.iter().position(|r| r.text.eq_ignore_ascii_case(&t)).map(|i| i as f64).unwrap_or(-1.0))
    });
    it.register_method("GuiTextListCtrl", "setRowById", |it, this, args| {
        let (id, t) = (n(args, 0) as i32, a(args, 1));
        if let Some(r) = gui(it).0.borrow_mut().node(this).rows.iter_mut().find(|r| r.id == id) {
            r.text = t;
        }
        Value::empty()
    });
    it.register_method("GuiTextListCtrl", "setRowActive", |it, this, args| {
        let (i, on) = (n(args, 0) as usize, b(args, 1));
        if let Some(r) = gui(it).0.borrow_mut().node(this).rows.get_mut(i) {
            r.active = on;
        }
        Value::empty()
    });
    it.register_method("GuiTextListCtrl", "isRowActive", |it, this, args| {
        let i = n(args, 0) as usize;
        Value::from(gui(it).0.borrow_mut().node(this).rows.get(i).map(|r| r.active).unwrap_or(false))
    });
    for m in ["sort", "sortNumerical"] {
        it.register_method("GuiTextListCtrl", m, |_, _, _| Value::empty());
    }
}

/// Tells a text list's script that a row was selected (the engine's `onSelect(id, text)` callback).
pub(crate) fn fire_select(it: &mut Interp, list: ObjId, id: i32, text: String) {
    it.call_method_opt(list, "onselect", &[Value::from(id as f64), Value::from(text)]);
}

/// What a click on a button does (`GuiControl::onAction`): run its `command` if it has one, otherwise call the script's
/// `onAction` for it (`function qualityVerticalSyncButton::onAction(%this)`). Most of the options screens use the second form.
pub fn click(it: &mut Interp, id: ObjId) {
    let cmd = field(it, id, "command");
    it.call_method_opt(id, "onclick", &[]);
    if !cmd.is_empty() {
        it.set_global("ThisControl", id as f64);
        it.eval_str(&cmd);
    } else {
        it.call_method_opt(id, "onaction", &[]);
    }
}
