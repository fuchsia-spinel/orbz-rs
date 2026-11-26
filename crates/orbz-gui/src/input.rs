//! Pointer and keyboard input: hit testing, hover/press tracking, button clicks, window dragging,
//! text editing and key accelerators.

use crate::canvas::{gui, set_state};
use crate::ctl::*;
use crate::layout;
use crate::natives::click;
use crate::profile::{profile_of, Profile};
use crate::state::Inner;
use crate::text;
use orbz_gfx::Rect;
use torquescript::{Interp, ObjId, Value};

#[derive(Clone, Debug, Default)]
pub struct Key {
    /// engine key name: "a", "return", "escape", "f1", "up", "space", "tab", ...
    pub name: String,
    pub down: bool,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// the character the key produces, if any
    pub ch: Option<char>,
}

fn profile_modal(it: &Interp, id: ObjId) -> bool {
    match profile_of(it, id) {
        Some(p) => flag(it, p, "modal", true),
        None => true,
    }
}

fn find_hit(it: &Interp, g: &Inner, ctrl: ObjId, pt: Pt) -> ObjId {
    if kind(it, ctrl) == Kind::Scroll {
        // the bars belong to the scroll control; content is only reachable inside the view
        if let Some(n) = g.nodes.get(&ctrl) {
            if pt.0 >= n.bars.view.0 || pt.1 >= n.bars.view.1 {
                return ctrl;
            }
        }
    }
    for c in children(it, ctrl).into_iter().rev() {
        if !visible(it, c) {
            continue;
        }
        let (p, e) = (position(it, c), extent(it, c));
        if Rect::new(p.0, p.1, e.0, e.1).contains(pt.0, pt.1) {
            let hit = find_hit(it, g, c, (pt.0 - p.0, pt.1 - p.1));
            if profile_modal(it, hit) {
                return hit;
            }
        }
    }
    ctrl
}

fn layers(g: &Inner) -> Vec<ObjId> {
    let mut d = g.dialogs.clone();
    d.sort_by_key(|x| x.1);
    let mut v: Vec<ObjId> = d.into_iter().map(|x| x.0).collect();
    if let Some(c) = g.content {
        v.insert(0, c);
    }
    v
}

pub fn hit_test(it: &Interp, g: &Inner, p: Pt) -> Option<ObjId> {
    let ls = layers(g);
    for (i, root) in ls.iter().enumerate().rev() {
        if !it.objects.contains_key(root) || !visible(it, *root) {
            continue;
        }
        let rp = position(it, *root);
        let hit = find_hit(it, g, *root, (p.0 - rp.0, p.1 - rp.1));
        if hit != *root || profile_modal(it, *root) || i == 0 {
            return Some(hit);
        }
    }
    None
}

fn local_point(it: &Interp, id: ObjId, p: Pt) -> Pt {
    let o = layout::global_position(it, id);
    (p.0 - o.0, p.1 - o.1)
}

fn call(it: &mut Interp, id: ObjId, name: &str, args: &[Value]) {
    it.call_method_opt(id, name, args);
}

fn enter(it: &mut Interp, id: ObjId) {
    let g = gui(it);
    let now = it.sim_time;
    {
        let mut gi = g.0.borrow_mut();
        let n = gi.node(id);
        n.hover = true;
        if kind(it, id) == Kind::AnimButton && n.btn.ready && n.btn.state != 1 {
            set_state(&mut n.btn, 1, now);
        }
        gi.repaint = true;
    }
    call(it, id, "onmouseenter", &[]);
}

fn leave(it: &mut Interp, id: ObjId) {
    let g = gui(it);
    let now = it.sim_time;
    {
        let mut gi = g.0.borrow_mut();
        let n = gi.node(id);
        n.hover = false;
        if kind(it, id) == Kind::AnimButton && n.btn.ready {
            if n.btn.state != 1 {
                set_state(&mut n.btn, 1, now);
                n.btn.frame = n.btn.ends[1];
            }
            n.btn.step = -1;
        }
        gi.repaint = true;
    }
    call(it, id, "onmouseleave", &[]);
}

pub fn mouse_move(it: &mut Interp, p: Pt) {
    let g = gui(it);
    let (captured, old_hover) = {
        let mut gi = g.0.borrow_mut();
        gi.cursor_pos = p;
        gi.repaint = true;
        (gi.captured, gi.hover)
    };
    if let Some(c) = captured {
        drag(it, c, p);
        return;
    }
    let hit = { hit_test(it, &g.0.borrow(), p) };
    if hit != old_hover {
        if let Some(o) = old_hover {
            if it.objects.contains_key(&o) {
                leave(it, o);
            }
        }
        g.0.borrow_mut().hover = hit;
        if let Some(h) = hit {
            enter(it, h);
        }
    }
    if let Some(h) = hit {
        call(it, h, "onmousemove", &[]);
    }
}

fn drag(it: &mut Interp, id: ObjId, p: Pt) {
    let g = gui(it);
    if kind(it, id) == Kind::Scroll {
        scroll_drag(it, id, p);
    }
    let off = g.0.borrow_mut().node(id).drag;
    if let (Some(off), Kind::Window) = (off, kind(it, id)) {
        let parent_origin = parent(it, id).map(|q| layout::global_position(it, q)).unwrap_or((0, 0));
        let ext = extent(it, id);
        let screen = g.0.borrow().screen;
        let x = (p.0 - parent_origin.0 - off.0).clamp(-(ext.0 - 40), screen.0 - 40);
        let y = (p.1 - parent_origin.1 - off.1).clamp(0, screen.1 - 20);
        set_pair(it, id, "position", (x, y));
        g.0.borrow_mut().repaint = true;
    }
    call(it, id, "onmousedragged", &[]);
}

pub fn mouse_button(it: &mut Interp, down: bool) {
    let g = gui(it);
    let p = g.0.borrow().cursor_pos;
    if down {
        let hit = { hit_test(it, &g.0.borrow(), p) };
        let Some(id) = hit else { return };
        // a click anywhere takes the key focus away from a text field
        let wants_focus = kind(it, id) == Kind::TextEdit;
        {
            let mut gi = g.0.borrow_mut();
            if wants_focus {
                gi.focus = Some(id);
            } else if gi.focus.is_some() {
                gi.focus = None;
            }
            gi.captured = Some(id);
            gi.repaint = true;
        }
        press(it, id, p);
    } else {
        let cap = g.0.borrow_mut().captured.take();
        if let Some(id) = cap {
            if it.objects.contains_key(&id) {
                release(it, id, p);
            }
        }
    }
}

fn press(it: &mut Interp, id: ObjId, p: Pt) {
    let g = gui(it);
    let now = it.sim_time;
    let lp = local_point(it, id, p);
    match kind(it, id) {
        Kind::Button | Kind::AnimButton | Kind::Check => {
            if active(it, id) {
                {
                    let mut gi = g.0.borrow_mut();
                    let n = gi.node(id);
                    n.down = true;
                    if kind(it, id) == Kind::AnimButton && n.btn.ready && n.btn.state != 3 {
                        set_state(&mut n.btn, 3, now);
                    }
                }
                // the control profile's click sound (`soundButtonDown`)
                if let Some(pr) = crate::profile::profile_of(it, id) {
                    let snd = field(it, pr, "soundbuttondown");
                    if !snd.trim().is_empty() {
                        it.call("alxPlay", &[Value::from(snd)]);
                    }
                }
            }
        }
        Kind::Bitmap => {
            // a picture with a `command` can be clicked (the lobby's ready/not-ready icon)
            if !field(it, id, "command").is_empty() {
                g.0.borrow_mut().node(id).down = true;
            }
        }
        Kind::Window => {
            let ext = extent(it, id);
            let title_h = 40.min(ext.1);
            if flag(it, id, "canmove", true) && lp.1 < title_h {
                // caption buttons
                if flag(it, id, "canclose", false) && lp.0 >= ext.0 - 24 && lp.0 < ext.0 - 4 && lp.1 < 28 {
                    let cmd = field(it, id, "closecommand");
                    if !cmd.is_empty() {
                        it.eval_str(&cmd);
                    }
                    g.0.borrow_mut().captured = None;
                    return;
                }
                g.0.borrow_mut().node(id).drag = Some(lp);
            }
        }
        Kind::Scroll => scroll_press(it, id, lp),
        Kind::TextEdit => {
            let idx = text_index_at(it, id, lp.0);
            g.0.borrow_mut().node(id).cursor = idx;
        }
        Kind::TextList => {
            let row_h = list_row_height(it, id);
            let idx = (lp.1 / row_h.max(1)) as usize;
            let picked = {
                let mut gi = g.0.borrow_mut();
                let n = gi.node(id);
                if idx < n.rows.len() && n.rows[idx].active {
                    n.selected = Some(idx);
                    Some((n.rows[idx].id, n.rows[idx].text.clone()))
                } else {
                    None
                }
            };
            if let Some((rid, text)) = picked {
                crate::natives::fire_select(it, id, rid, text);
            }
        }
        _ => {}
    }
    call(it, id, "onmousedown", &[]);
}

fn scroll_press(it: &mut Interp, id: ObjId, lp: Pt) {
    let g = gui(it);
    let ext = extent(it, id);
    let mut gi = g.0.borrow_mut();
    let n = gi.node(id);
    let b = n.bars;
    let ms = crate::widgets::max_scroll(&b);
    let step = 20;
    if b.has_v && lp.0 >= ext.0 - b.thick {
        let h = ext.1 - if b.has_h { b.thick } else { 0 };
        let arrow = b.thick; // arrow cells are square in the skin
        if lp.1 < arrow {
            n.scroll.1 = (n.scroll.1 - step).max(0);
        } else if lp.1 >= h - arrow {
            n.scroll.1 = (n.scroll.1 + step).min(ms.1);
        } else if ms.1 > 0 {
            let track = h - 2 * arrow;
            let len = ((track as i64 * b.view.1 as i64 / b.content.1.max(1) as i64) as i32).max(10).min(track);
            let pos = arrow + ((track - len) as i64 * n.scroll.1 as i64 / ms.1 as i64) as i32;
            if lp.1 >= pos && lp.1 < pos + len {
                n.bar_drag = Some((true, lp.1 - pos));
            } else if lp.1 < pos {
                n.scroll.1 = (n.scroll.1 - b.view.1).max(0);
            } else {
                n.scroll.1 = (n.scroll.1 + b.view.1).min(ms.1);
            }
        }
    } else if b.has_h && lp.1 >= ext.1 - b.thick {
        let w = ext.0 - if b.has_v { b.thick } else { 0 };
        let arrow = b.thick;
        if lp.0 < arrow {
            n.scroll.0 = (n.scroll.0 - step).max(0);
        } else if lp.0 >= w - arrow {
            n.scroll.0 = (n.scroll.0 + step).min(ms.0);
        } else if ms.0 > 0 {
            let track = w - 2 * arrow;
            let len = ((track as i64 * b.view.0 as i64 / b.content.0.max(1) as i64) as i32).max(10).min(track);
            let pos = arrow + ((track - len) as i64 * n.scroll.0 as i64 / ms.0 as i64) as i32;
            if lp.0 >= pos && lp.0 < pos + len {
                n.bar_drag = Some((false, lp.0 - pos));
            } else if lp.0 < pos {
                n.scroll.0 = (n.scroll.0 - b.view.0).max(0);
            } else {
                n.scroll.0 = (n.scroll.0 + b.view.0).min(ms.0);
            }
        }
    }
    gi.repaint = true;
}

fn scroll_drag(it: &mut Interp, id: ObjId, p: Pt) {
    let g = gui(it);
    let lp = local_point(it, id, p);
    let ext = extent(it, id);
    let mut gi = g.0.borrow_mut();
    let n = gi.node(id);
    let (b, Some((vert, grab))) = (n.bars, n.bar_drag) else { return };
    let ms = crate::widgets::max_scroll(&b);
    let arrow = b.thick;
    if vert {
        let h = ext.1 - if b.has_h { b.thick } else { 0 };
        let track = h - 2 * arrow;
        let len = ((track as i64 * b.view.1 as i64 / b.content.1.max(1) as i64) as i32).max(10).min(track);
        let span = (track - len).max(1);
        let pos = (lp.1 - grab - arrow).clamp(0, span);
        n.scroll.1 = (pos as i64 * ms.1 as i64 / span as i64) as i32;
    } else {
        let w = ext.0 - if b.has_v { b.thick } else { 0 };
        let track = w - 2 * arrow;
        let len = ((track as i64 * b.view.0 as i64 / b.content.0.max(1) as i64) as i32).max(10).min(track);
        let span = (track - len).max(1);
        let pos = (lp.0 - grab - arrow).clamp(0, span);
        n.scroll.0 = (pos as i64 * ms.0 as i64 / span as i64) as i32;
    }
    gi.repaint = true;
}

fn release(it: &mut Interp, id: ObjId, p: Pt) {
    let g = gui(it);
    let now = it.sim_time;
    let inside = {
        let ext = extent(it, id);
        let lp = local_point(it, id, p);
        Rect::new(0, 0, ext.0, ext.1).contains(lp.0, lp.1)
    };
    let mut do_click = false;
    {
        let mut gi = g.0.borrow_mut();
        let n = gi.node(id);
        n.drag = None;
        n.bar_drag = None;
        if n.down {
            n.down = false;
            if kind(it, id) == Kind::AnimButton && n.btn.ready {
                if n.btn.state != 3 {
                    set_state(&mut n.btn, 3, now);
                    n.btn.frame = n.btn.ends[3];
                }
                n.btn.step = -1;
            }
            do_click = inside;
        }
        gi.repaint = true;
    }
    call(it, id, "onmouseup", &[]);
    if do_click {
        if kind(it, id) == Kind::Check {
            toggle_check(it, id);
        }
        click(it, id);
    }
    // the pointer may now be over something else
    let p = g.0.borrow().cursor_pos;
    mouse_move(it, p);
}

fn toggle_check(it: &mut Interp, id: ObjId) {
    let g = gui(it);
    let on = {
        let cur = crate::render::check_state(it, id);
        let mut gi = g.0.borrow_mut();
        let n = gi.node(id);
        n.on = !cur.unwrap_or(n.on);
        n.on
    };
    it.set_field(id, "value", on);
    let var = field(it, id, "variable");
    if !var.is_empty() {
        it.set_global(var.trim_start_matches('$'), if on { 1.0 } else { 0.0 });
    }
}

fn list_row_height(it: &Interp, id: ObjId) -> i32 {
    let h = field(it, id, "rowheight");
    h.parse::<f64>().map(|v| v as i32).ok().filter(|v| *v > 0).unwrap_or(20)
}

fn text_index_at(it: &Interp, id: ObjId, x: i32) -> usize {
    let g = gui(it);
    let s = field(it, id, "text");
    let Some(pid) = profile_of(it, id) else { return s.chars().count() };
    let p = Profile::read(it, pid);
    let Some(font) = g.0.borrow_mut().res.font(it, &p.font_type, p.font_size) else { return s.chars().count() };
    let mut acc = p.text_offset.0.max(2);
    for (i, ch) in s.chars().enumerate() {
        let w = font.advance(if (ch as u32) < 256 { ch as u8 } else { b'?' });
        if x < acc + w / 2 {
            return i;
        }
        acc += w;
    }
    s.chars().count()
}

pub fn wheel(it: &mut Interp, dy: i32) {
    let g = gui(it);
    let p = g.0.borrow().cursor_pos;
    let hit = { hit_test(it, &g.0.borrow(), p) };
    if let Some(mut c) = hit {
        loop {
            if kind(it, c) == Kind::Scroll {
                let mut gi = g.0.borrow_mut();
                let n = gi.node(c);
                n.scroll.1 = (n.scroll.1 - dy * 20).max(0);
                gi.repaint = true;
                break;
            }
            match parent(it, c) {
                Some(q) if is_gui(it, q) => c = q,
                _ => break,
            }
        }
    }
}

fn accel_matches(spec: &str, k: &Key) -> bool {
    let mut parts: Vec<String> = spec.split(|c| c == ' ' || c == '+' || c == '-').filter(|s| !s.is_empty()).map(|s| s.to_ascii_lowercase()).collect();
    if parts.is_empty() {
        return false;
    }
    let key = parts.pop().unwrap();
    let want = |m: &str| parts.iter().any(|p| p == m);
    key == k.name.to_ascii_lowercase() && want("ctrl") == k.ctrl && want("alt") == k.alt && want("shift") == k.shift
}

fn find_accel(it: &Interp, root: ObjId, k: &Key, out: &mut Option<ObjId>) {
    if out.is_some() || !visible(it, root) {
        return;
    }
    for c in children(it, root).into_iter().rev() {
        find_accel(it, c, k, out);
    }
    if out.is_none() && active(it, root) && accel_matches(&field(it, root, "accelerator"), k) {
        *out = Some(root);
    }
}

/// Ctrl-Shift-U: the game's own `$cheatMode` switch, which lets the challenge list go past the locked
/// entries for this session. It is not a preference, so nothing about it is saved; scores earned in the
/// extra challenges are saved like any other.
pub fn unlock_all_maps(it: &mut Interp) {
    it.set_global("cheatMode", 1.0);
    it.eval_str("echo(\"Cheat: all challenges unlocked for this session\"); if (isObject(soloDlg) && soloDlg.isAwake()) soloDlg.showChallengeDetails();");
}

/// Keyboard event. Returns true when the GUI consumed it.
pub fn key(it: &mut Interp, k: &Key) -> bool {
    let g = gui(it);
    if k.down && k.ctrl && k.shift && !k.alt && k.name.eq_ignore_ascii_case("u") {
        unlock_all_maps(it);
        g.0.borrow_mut().repaint = true;
        return true;
    }
    if k.down {
        let focus = g.0.borrow().focus;
        if let Some(f) = focus {
            if it.objects.contains_key(&f) && kind(it, f) == Kind::TextEdit && edit_key(it, f, k) {
                g.0.borrow_mut().repaint = true;
                return true;
            }
        }
        // accelerators: top dialog first, then lower layers and the content
        let ls = { layers(&g.0.borrow()) };
        for root in ls.into_iter().rev() {
            let mut found = None;
            find_accel(it, root, k, &mut found);
            if let Some(c) = found {
                click(it, c);
                g.0.borrow_mut().repaint = true;
                return true;
            }
            if profile_modal(it, root) && !g.0.borrow().dialogs.is_empty() && Some(root) != g.0.borrow().content {
                break; // a modal dialog hides everything below it
            }
        }
    }
    false
}

fn edit_key(it: &mut Interp, id: ObjId, k: &Key) -> bool {
    let g = gui(it);
    let mut s: Vec<char> = field(it, id, "text").chars().collect();
    let mut cur = g.0.borrow_mut().node(id).cursor.min(s.len());
    let max = {
        let m = ["maxlength", "maxchars"].iter().filter_map(|f| field(it, id, f).parse::<f64>().ok()).find(|v| *v > 0.0);
        m.map(|v| v as usize).unwrap_or(255)
    };
    let mut changed = false;
    match k.name.as_str() {
        "left" => cur = cur.saturating_sub(1),
        "right" => cur = (cur + 1).min(s.len()),
        "home" => cur = 0,
        "end" => cur = s.len(),
        "backspace" => {
            if cur > 0 {
                s.remove(cur - 1);
                cur -= 1;
                changed = true;
            }
        }
        "delete" => {
            if cur < s.len() {
                s.remove(cur);
                changed = true;
            }
        }
        "return" | "numpadenter" => {
            let alt = field(it, id, "altcommand");
            call(it, id, "onreturn", &[]);
            if !alt.is_empty() {
                it.set_global("ThisControl", id as f64); // altCommand strings refer to the control as $ThisControl
                it.eval_str(&alt);
            }
            return true;
        }
        "escape" => {
            let esc = field(it, id, "escapecommand");
            if esc.is_empty() {
                return false;
            }
            it.set_global("ThisControl", id as f64);
            it.eval_str(&esc);
            return true;
        }
        "tab" => return false,
        _ => match k.ch {
            Some(c) if !c.is_control() && !k.ctrl && !k.alt => {
                let numbers_only = profile_of(it, id).map(|p| Profile::read(it, p).number_only).unwrap_or(false);
                if s.len() < max && (!numbers_only || c.is_ascii_digit() || c == '.' || c == '-') {
                    s.insert(cur, c);
                    cur += 1;
                    changed = true;
                }
            }
            _ => return false,
        },
    }
    let text: String = s.into_iter().collect();
    if changed {
        it.set_field(id, "text", text.as_str());
        let var = field(it, id, "variable");
        if !var.is_empty() {
            it.set_global(var.trim_start_matches('$'), text.as_str());
        }
        call(it, id, "onvalidate", &[]);
    }
    g.0.borrow_mut().node(id).cursor = cur;
    true
}

/// Convenience used by the text-width helper in tests.
pub fn measure(it: &Interp, id: ObjId, s: &str) -> i32 {
    let g = gui(it);
    let Some(pid) = profile_of(it, id) else { return 0 };
    let p = Profile::read(it, pid);
    let f = g.0.borrow_mut().res.font(it, &p.font_type, p.font_size);
    f.map(|f| text::text_width(&f, s)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_shift_u_switches_on_cheat_mode_and_plain_u_does_not() {
        let mut it = Interp::new();
        crate::install(&mut it, (640, 480), false);
        it.eval_str("$cheatMode = 0;");
        let key = |name: &str, shift: bool, ctrl: bool| Key { name: name.into(), down: true, shift, ctrl, alt: false, ch: None };
        assert!(!key_consumed(&mut it, &key("u", false, false)));
        assert!(!key_consumed(&mut it, &key("u", true, false)));
        assert_eq!(it.get_global("cheatMode").as_num(), 0.0);
        assert!(key_consumed(&mut it, &key("u", true, true)));
        assert_eq!(it.get_global("cheatMode").as_num(), 1.0);
    }

    fn key_consumed(it: &mut Interp, k: &Key) -> bool {
        super::key(it, k)
    }

    fn click_at(it: &mut Interp, x: i32, y: i32) {
        mouse_move(it, (x, y));
        mouse_button(it, true);
        mouse_button(it, false);
    }

    fn screen_with_buttons(it: &mut Interp) {
        crate::install(it, (640, 480), false);
        it.eval_str(
            r#"
            $hits = "";
            new GuiCanvas(Canvas);
            new GuiControl(tDlg) {
                profile = "GuiDefaultProfile"; extent = "640 480";
                new GuiButtonCtrl(tPlain)  { position = "10 10";  extent = "100 30"; };
                new GuiButtonCtrl(tCmd)    { position = "10 60";  extent = "100 30"; command = "$hits = $hits @ \"cmd(\" @ $ThisControl.getName() @ \")\";"; };
                new GuiCheckBoxCtrl(tCheck) { position = "10 110"; extent = "100 30"; variable = "pref::T::Flag"; text = " Online Ranking"; };
            };
            function tPlain::onAction(%this) { $hits = $hits @ "plain "; }
            function tCheck::onAction(%this) { $hits = $hits @ "check=" @ $pref::T::Flag @ " "; }
            $pref::T::Flag = 0;
            Canvas.setContent(tDlg);
            "#,
        );
    }

    #[test]
    fn a_click_runs_the_scripts_onaction_when_the_button_has_no_command_and_the_command_when_it_has_one() {
        let mut it = Interp::new();
        screen_with_buttons(&mut it);
        click_at(&mut it, 50, 25);
        assert_eq!(it.get_global("hits").as_string(), "plain ");
        click_at(&mut it, 50, 75);
        assert_eq!(it.get_global("hits").as_string(), "plain cmd(tCmd)");
    }

    #[test]
    fn a_picture_with_a_command_can_be_clicked_and_a_text_field_runs_its_enter_and_escape_commands() {
        let mut it = Interp::new();
        crate::install(&mut it, (640, 480), false);
        it.eval_str(
            r#"
            $hits = "";
            new GuiCanvas(Canvas);
            new GuiControl(tDlg) {
                profile = "GuiDefaultProfile"; extent = "640 480";
                new GuiBitmapCtrl(tIcon) { profile = "GuiDefaultProfile"; position = "10 10"; extent = "16 16"; command = "$hits = $hits @ \"icon(\" @ $ThisControl.getName() @ \") \";"; };
                new GuiTextEditCtrl(tEdit) { profile = "GuiDefaultProfile"; position = "10 60"; extent = "200 30"; altCommand = "$hits = $hits @ \"enter(\" @ $ThisControl.getValue() @ \") \"; $ThisControl.setValue(\"\");"; escapeCommand = "$hits = $hits @ \"esc \";"; };
            };
            Canvas.setContent(tDlg);
            "#,
        );
        click_at(&mut it, 15, 15);
        assert_eq!(it.get_global("hits").as_string(), "icon(tIcon) ");
        click_at(&mut it, 50, 75);
        for c in "hi".chars() {
            super::key(&mut it, &Key { name: c.to_string(), down: true, ch: Some(c), ctrl: false, alt: false, shift: false });
        }
        super::key(&mut it, &Key { name: "return".into(), down: true, ch: None, ctrl: false, alt: false, shift: false });
        assert_eq!(it.get_global("hits").as_string(), "icon(tIcon) enter(hi) ");
        let id = it.find_object_str("tEdit").unwrap();
        assert_eq!(it.get_field(id, "text").as_string(), "");
        super::key(&mut it, &Key { name: "escape".into(), down: true, ch: None, ctrl: false, alt: false, shift: false });
        assert_eq!(it.get_global("hits").as_string(), "icon(tIcon) enter(hi) esc ");
    }

    #[test]
    fn a_check_box_is_its_variable_and_never_shows_the_one_or_zero() {
        let mut it = Interp::new();
        screen_with_buttons(&mut it);
        let id = it.find_object_str("tCheck").expect("check box");
        assert_eq!(crate::render::check_state(&it, id), Some(false));
        assert_eq!(crate::render::control_text(&it, id), " Online Ranking");
        click_at(&mut it, 50, 125);
        assert_eq!(it.get_global("pref::T::Flag").as_num(), 1.0);
        assert_eq!(crate::render::check_state(&it, id), Some(true));
        assert_eq!(it.get_global("hits").as_string(), "check=1 ");            // onAction runs after the variable changed
        assert_eq!(crate::render::control_text(&it, id), " Online Ranking");
        click_at(&mut it, 50, 125);
        assert_eq!(it.get_global("pref::T::Flag").as_num(), 0.0);
        // the scripts changing the variable moves the tick too
        it.eval_str("$pref::T::Flag = 1;");
        assert_eq!(crate::render::check_state(&it, id), Some(true));
    }
}
