//! The canvas: content control, dialog stack, waking/sleeping, per-frame animation.

use crate::ctl::*;
use crate::layout;
use crate::profile::{profile_of, Profile};
use crate::state::{AlphaAnim, AnimBmp, Gui, MoveAnim};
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

/// Move an animated bitmap's playback on by `steps` whole frames. The result depends only on the steps, never on how they were
/// split over screen frames: going past an end bounces (alternating) or wraps (looping) by exactly the overshoot.
pub fn anim_advance(a: &mut AnimBmp, steps: i64, total: i32, looping: bool, alternating: bool) {
    if steps <= 0 || total <= 0 {
        return;
    }
    let last = (total - 1) as i64;
    let d = if a.dir == 0 { 1 } else { a.dir };
    if last == 0 {
        a.frame = 0;
        a.dir = d;
        if !looping {
            a.playing = false;
        }
        return;
    }
    if !alternating {
        let f = a.frame as i64 + d as i64 * steps;
        a.dir = d;
        if f > last || f < 0 {
            if looping {
                a.frame = f.rem_euclid(total as i64) as i32;
            } else {
                a.playing = false;
                a.frame = f.clamp(0, last) as i32;
            }
        } else {
            a.frame = f as i32;
        }
        return;
    }
    // alternating: 0, 1, .. last, last-1, .. 1, 0, 1, ..: one lap is `p` steps, `s` is where in the lap the playback is
    let p = 2 * last;
    let s = if d >= 0 { a.frame as i64 } else { (p - a.frame as i64) % p };
    let s2 = s + steps;
    if !looping && s2 > p {
        a.frame = 1.min(last) as i32;
        a.dir = 1;
        a.playing = false;
        return;
    }
    let s2 = s2 % p;
    if s2 <= last {
        a.frame = s2 as i32;
        a.dir = 1;
    } else {
        a.frame = (p - s2) as i32;
        a.dir = -1;
    }
}

/// Bring a `GuiAnimatedBitmapCtrl` up to the time `now`. Whole frames are taken out of the elapsed time and the remainder is kept,
/// so the animation runs at its own rate (the power meter: 25 frames a second) whatever the screen's frame rate is. Called by the
/// per-frame tick and by `getFrame`/`isPlaying`, so a script reads the frame as of this moment, not as of the last screen frame
/// (which made a click at a low frame rate, a high resolution, read an older and so different shot power).
pub fn step_anim_bitmap(it: &Interp, g: &Gui, id: ObjId, now: u64) {
    let prof = profile_of(it, id).map(|p| Profile::read(it, p));
    let (rate, bmp) = prof.map(|p| (p.frame_rate.max(1) as u64, p.bitmap)).unwrap_or((10, String::new()));
    let total = g.0.borrow_mut().res.bitmap_array(it, &bmp).map(|(_, c)| c.len() as i32).unwrap_or(0);
    let looping = it.get_field(id, "looping").as_num() != 0.0;
    let alternating = it.get_field(id, "alternating").as_num() != 0.0;
    let mut gi = g.0.borrow_mut();
    let n = gi.node(id);
    if !n.abm.playing || total <= 0 {
        return;
    }
    n.abm.acc += now.saturating_sub(n.abm.last) * rate;
    n.abm.last = n.abm.last.max(now);
    let steps = n.abm.acc / 1000;
    n.abm.acc %= 1000;
    if steps > 0 {
        anim_advance(&mut n.abm, steps as i64, total, looping, alternating);
        gi.repaint = true;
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
            step_anim_bitmap(it, &g, id, now);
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

#[cfg(test)]
mod anim_tests {
    use super::*;

    fn run(chunks: &[i64], total: i32, looping: bool, alternating: bool) -> (i32, i32, bool) {
        let mut a = AnimBmp { playing: true, dir: 1, ..Default::default() };
        for c in chunks {
            anim_advance(&mut a, *c, total, looping, alternating);
        }
        (a.frame, a.dir, a.playing)
    }

    #[test]
    fn the_meter_position_does_not_depend_on_how_the_steps_were_split_over_screen_frames() {
        // the power meter: looping and alternating. The same elapsed time gives the same frame at 60, 30, 10 or 2 screen frames a second
        for total in [2, 3, 25, 29] {
            for steps in 0..200i64 {
                let one_go = run(&[steps], total, true, true);
                let each = run(&vec![1; steps as usize], total, true, true);
                let halves = run(&[steps / 2, steps - steps / 2], total, true, true);
                assert_eq!(one_go.0, each.0, "total {total} steps {steps}");
                assert_eq!(one_go.0, halves.0, "total {total} steps {steps}");
                assert_eq!(one_go.1, each.1, "total {total} steps {steps}: direction");
            }
        }
    }

    #[test]
    fn the_meter_bounces_between_the_ends_without_repeating_them() {
        let seq: Vec<i32> = (0..10).map(|n| run(&[n], 4, true, true).0).collect();
        assert_eq!(seq, vec![0, 1, 2, 3, 2, 1, 0, 1, 2, 3]);
    }

    #[test]
    fn plain_playback_wraps_or_stops() {
        assert_eq!(run(&[5], 4, true, false).0, 1, "looping wraps by the overshoot");
        let (f, _, playing) = run(&[9], 4, false, false);
        assert_eq!((f, playing), (3, false), "a one-shot stops on its last frame");
    }
}
