//! The canvas: content control, dialog stack, waking/sleeping, per-frame animation.

use crate::ctl::*;
use crate::layout;
use crate::profile::{profile_of, Profile};
use crate::state::{AlphaAnim, Gui, MoveAnim};
use crate::text;
use std::rc::Rc;
use torquescript::{Interp, ObjId, Value};

pub fn gui(it: &Interp) -> Rc<Gui> {
    it.ext_get::<Gui>().expect("orbz_gui::install() was not called")
}

/// Text of a control after applying its profile's auto-sizing rules (`GuiTextCtrl::onWake`).
pub fn auto_size_text(it: &mut Interp, g: &Gui, id: ObjId) {
    let Some(pid) = profile_of(it, id) else { return };
    let p = Profile::read(it, pid);
    if !p.auto_w && !p.auto_h {
        return;
    }
    let s = crate::render::control_text(it, id);
    let font = g.0.borrow_mut().res.font(it, &p.font_type, p.font_size);
    let Some(font) = font else { return };
    let (w, h) = extent(it, id);
    let nw = if p.auto_w { text::text_width(&font, &s) } else { w };
    let nh = if p.auto_h { font.height as i32 + 4 + if p.shadow && !p.auto_w { 2 } else { 0 } } else { h };
    if (nw, nh) != (w, h) {
        layout::resize(it, id, position(it, id), (nw, nh));
    }
}

fn init_button_anim(it: &mut Interp, g: &Gui, id: ObjId) {
    let Some(pid) = profile_of(it, id) else { return };
    let p = Profile::read(it, pid);
    let arr = g.0.borrow_mut().res.bitmap_array(it, &p.bitmap);
    let Some((_, cells)) = arr else { return };
    let mut starts = [-1i32; 5];
    let mut ends = [-1i32; 5];
    let mut k = 0usize;
    for (i, c) in cells.iter().enumerate() {
        if k >= 5 {
            break;
        }
        if c.3 == 1 {
            ends[k] = i as i32 - 1;
            k += 1;
        } else if starts[k] == -1 {
            starts[k] = i as i32;
        }
    }
    // a skin with fewer than five delimited groups reuses what it has
    for i in 0..5 {
        if starts[i] < 0 {
            starts[i] = if i > 0 { starts[i - 1].max(0) } else { 0 };
        }
        if ends[i] < starts[i] {
            ends[i] = starts[i];
        }
    }
    if let Some(c) = cells.first() {
        layout::resize(it, id, position(it, id), (c.2, c.3));
    }
    let now = it.sim_time;
    let mut gi = g.0.borrow_mut();
    let n = gi.node(id);
    n.btn.starts = starts;
    n.btn.ends = ends;
    n.btn.ready = true;
    set_state(&mut n.btn, 0, now);
}

pub fn set_state(b: &mut crate::state::ButtonAnim, state: usize, now: u64) {
    b.state = state;
    b.step = 1;
    b.frame = b.starts[state];
    b.last = now;
}

pub fn wake(it: &mut Interp, id: ObjId) {
    let g = gui(it);
    wake_rec(it, &g, id);
}

/// A control added to a control that is already awake wakes up with it (`GuiControl::addObject`).
pub fn wake_added(it: &mut Interp, parent: ObjId, child: ObjId) {
    let g = gui(it);
    let parent_awake = g.0.borrow().nodes.get(&parent).map(|n| n.awake).unwrap_or(false);
    if parent_awake {
        wake_rec(it, &g, child);
        g.0.borrow_mut().repaint = true;
    }
}

fn wake_rec(it: &mut Interp, g: &Gui, id: ObjId) {
    {
        let mut gi = g.0.borrow_mut();
        let n = gi.node(id);
        if n.awake {
            return;
        }
        n.awake = true;
    }
    match kind(it, id) {
        Kind::Text | Kind::Button | Kind::Check => auto_size_text(it, g, id),
        Kind::AnimButton => init_button_anim(it, g, id),
        Kind::AnimBitmap => {
            let auto = it.get_field(id, "autoPlay").as_num() != 0.0;
            let mut gi = g.0.borrow_mut();
            let n = gi.node(id);
            n.abm.dir = 1;
            n.abm.playing = auto;
            n.abm.last = it.sim_time;
            drop(gi);
            // the control takes the size of one frame (scripts leave the extent at its default)
            let bmp = profile_of(it, id).map(|p| Profile::read(it, p).bitmap).unwrap_or_default();
            let cell = g.0.borrow_mut().res.bitmap_array(it, &bmp).and_then(|(_, c)| c.first().map(|c| (c.2, c.3)));
            if let Some((w, h)) = cell {
                layout::resize(it, id, position(it, id), (w, h));
            }
        }
        _ => {}
    }
    it.call_method_opt(id, "onwake", &[]);
    for c in children(it, id) {
        wake_rec(it, g, c);
    }
}

pub fn sleep(it: &mut Interp, id: ObjId) {
    let g = gui(it);
    sleep_rec(it, &g, id);
}

fn sleep_rec(it: &mut Interp, g: &Gui, id: ObjId) {
    {
        let mut gi = g.0.borrow_mut();
        match gi.nodes.get_mut(&id) {
            Some(n) if n.awake => n.awake = false,
            _ => return,
        }
        if gi.focus == Some(id) {
            gi.focus = None;
        }
        if gi.hover == Some(id) {
            gi.hover = None;
        }
    }
    it.call_method_opt(id, "onsleep", &[]);
    for c in children(it, id) {
        sleep_rec(it, g, c);
    }
}

pub fn set_content(it: &mut Interp, ctrl: Option<ObjId>) {
    let g = gui(it);
    let (old, screen) = {
        let gi = g.0.borrow();
        (gi.content, gi.screen)
    };
    if old == ctrl {
        return;
    }
    if let Some(o) = old {
        if it.objects.contains_key(&o) {
            sleep_rec(it, &g, o);
        }
    }
    g.0.borrow_mut().content = ctrl;
    if let Some(c) = ctrl {
        // wake first: controls such as animated buttons size themselves on wake, and the resize
        // that follows then aligns them correctly
        wake_rec(it, &g, c);
        layout::resize(it, c, (0, 0), screen);
    }
    g.0.borrow_mut().repaint = true;
}

pub fn push_dialog(it: &mut Interp, ctrl: ObjId, layer: i32) {
    let g = gui(it);
    let screen = {
        let gi = g.0.borrow_mut();
        if gi.dialogs.iter().any(|d| d.0 == ctrl) {
            return;
        }
        gi.screen
    };
    wake_rec(it, &g, ctrl);
    layout::resize(it, ctrl, (0, 0), screen);
    let mut gi = g.0.borrow_mut();
    gi.dialogs.push((ctrl, layer));
    gi.repaint = true;
}

pub fn pop_dialog(it: &mut Interp, ctrl: Option<ObjId>) {
    let g = gui(it);
    let victim = {
        let mut gi = g.0.borrow_mut();
        let idx = match ctrl {
            Some(c) => gi.dialogs.iter().position(|d| d.0 == c),
            None => gi.dialogs.iter().enumerate().max_by_key(|(i, d)| (d.1, *i)).map(|(i, _)| i),
        };
        idx.map(|i| gi.dialogs.remove(i).0)
    };
    if let Some(v) = victim {
        sleep_rec(it, &g, v);
        g.0.borrow_mut().repaint = true;
    }
}

pub fn pop_layer(it: &mut Interp, layer: i32) {
    let g = gui(it);
    let victims: Vec<ObjId> = g.0.borrow().dialogs.iter().filter(|d| d.1 == layer).map(|d| d.0).collect();
    for v in victims.into_iter().rev() {
        pop_dialog(it, Some(v));
    }
}

/// Set a control's alpha, and that of everything inside it.
pub fn set_alpha(it: &mut Interp, g: &Gui, id: ObjId, a: f32) {
    it.set_field(id, "alpha", a as f64);
    g.0.borrow_mut().node(id).alpha_anim = None;
    for c in children(it, id) {
        set_alpha(it, g, c, a);
    }
}

pub fn animate_alpha(it: &mut Interp, g: &Gui, id: ObjId, target: f32, delay: u64, duration: u64) {
    let from = alpha(it, id);
    let now = it.sim_time;
    g.0.borrow_mut().node(id).alpha_anim = Some(AlphaAnim { from, target, start: now + delay, duration: duration.max(1) });
    for c in children(it, id) {
        animate_alpha(it, g, c, target, delay, duration);
    }
}

pub fn animate_move(it: &mut Interp, g: &Gui, id: ObjId, to: Pt, delay: u64, duration: u64, resize: bool) {
    let from = if resize { extent(it, id) } else { position(it, id) };
    let now = it.sim_time;
    let a = MoveAnim { from, to, start: now + delay, duration: duration.max(1), resize };
    let mut gi = g.0.borrow_mut();
    let n = gi.node(id);
    if resize {
        n.ext_anim = Some(a);
    } else {
        n.pos_anim = Some(a);
    }
}

/// Advance animations to the interpreter's clock.
pub fn tick(it: &mut Interp) {
    let Some(g) = it.ext_get::<Gui>() else { return };
    let now = it.sim_time;
    let ids: Vec<ObjId> = g.0.borrow().nodes.keys().copied().collect();
    for id in ids {
        if !it.objects.contains_key(&id) {
            g.0.borrow_mut().nodes.remove(&id);
            continue;
        }
        let (aa, pa, ea) = {
            let gi = g.0.borrow();
            let n = &gi.nodes[&id];
            (n.alpha_anim, n.pos_anim, n.ext_anim)
        };
        if let Some(a) = aa {
            if now >= a.start {
                let t = ((now - a.start) as f32 / a.duration as f32).clamp(0.0, 1.0);
                it.set_field(id, "alpha", (a.from + (a.target - a.from) * t) as f64);
                if t >= 1.0 {
                    g.0.borrow_mut().node(id).alpha_anim = None;
                }
                g.0.borrow_mut().repaint = true;
            }
        }
        for (anim, is_ext) in [(pa, false), (ea, true)] {
            if let Some(a) = anim {
                if now >= a.start {
                    let t = ((now - a.start) as f32 / a.duration as f32).clamp(0.0, 1.0);
                    let p = (a.from.0 + ((a.to.0 - a.from.0) as f32 * t) as i32, a.from.1 + ((a.to.1 - a.from.1) as f32 * t) as i32);
                    if is_ext {
                        layout::resize(it, id, position(it, id), p);
                    } else {
                        set_pair(it, id, "position", p);
                    }
                    if t >= 1.0 {
                        let mut gi = g.0.borrow_mut();
                        let n = gi.node(id);
                        if is_ext {
                            n.ext_anim = None;
                        } else {
                            n.pos_anim = None;
                        }
                    }
                    g.0.borrow_mut().repaint = true;
                }
            }
        }
        if kind(it, id) == Kind::AnimBitmap {
            let prof = profile_of(it, id).map(|p| Profile::read(it, p));
            let (rate, bmp) = prof.map(|p| (p.frame_rate.max(1) as u64, p.bitmap)).unwrap_or((10, String::new()));
            let total = {
                let mut gi = g.0.borrow_mut();
                gi.res.bitmap_array(it, &bmp).map(|(_, c)| c.len() as i32).unwrap_or(0)
            };
            let looping = it.get_field(id, "looping").as_num() != 0.0;
            let alternating = it.get_field(id, "alternating").as_num() != 0.0;
            let mut gi = g.0.borrow_mut();
            let n = gi.node(id);
            // Whole frames are taken out of the elapsed time and the remainder is kept. Dropping the remainder (resetting
            // the clock at every step) made the animation slower the lower the screen's frame rate was: the power meter,
            // 25 frames a second, ran at 15 to 24, so the same click timing gave a weaker shot at a high resolution.
            let steps = if n.abm.playing && total > 0 {
                n.abm.acc += now.saturating_sub(n.abm.last) * rate;
                n.abm.last = now;
                let s = (n.abm.acc / 1000) as i32;
                n.abm.acc %= 1000;
                s
            } else {
                0
            };
            if steps > 0 {
                let d = if n.abm.dir == 0 { 1 } else { n.abm.dir };
                let mut f = n.abm.frame + d * steps;
                n.abm.dir = d;
                if f >= total || f < 0 {
                    if alternating {
                        n.abm.dir = -d;
                        f = if f >= total { (total - 2).max(0) } else { 1.min(total - 1) };
                        if !looping && n.abm.dir == 1 {
                            n.abm.playing = false;
                        }
                    } else if looping {
                        f = if f >= total { 0 } else { total - 1 };
                    } else {
                        n.abm.playing = false;
                        f = f.clamp(0, total - 1);
                    }
                }
                n.abm.frame = f;
                gi.repaint = true;
            }
        }
        if kind(it, id) == Kind::AnimButton {
            let rate = profile_of(it, id).map(|p| Profile::read(it, p).frame_rate).unwrap_or(10).max(1) as u64;
            let mut gi = g.0.borrow_mut();
            let n = gi.node(id);
            if n.btn.ready && n.awake && now.saturating_sub(n.btn.last) > 1000 / rate {
                let b = &mut n.btn;
                b.frame += b.step;
                let (s, e) = (b.starts[b.state], b.ends[b.state]);
                if b.frame < s || b.frame > e {
                    let next = match b.state {
                        0 => 0,
                        1 => if b.step != 1 { 0 } else { 2 },
                        2 => 2,
                        3 => if b.step == 1 { 4 } else { 2 },
                        _ => 4,
                    };
                    set_state(b, next, now);
                }
                b.last = now;
                gi.repaint = true;
            }
        }
    }
    crate::widgets::post_layout(it);
}

pub fn value_f(v: &Value) -> f32 {
    v.as_num() as f32
}
