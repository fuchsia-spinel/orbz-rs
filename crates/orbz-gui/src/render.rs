//! Drawing the control tree onto a software surface.

use crate::ctl::*;
use crate::layout;
use crate::profile::{profile_of, Justify, Profile};
use crate::state::{Gui, Inner};
use crate::text;
use orbz_gfx::{Color, Image, Rect, Surface};
use std::rc::Rc;
use torquescript::{Interp, ObjId};

fn with_alpha(c: Color, a: f32) -> Color {
    Color::rgba(c.r, c.g, c.b, (c.a as f32 * a).round().clamp(0.0, 255.0) as u8)
}

/// Draw the whole canvas: content control, dialogs by layer, cursor.
pub fn render(it: &Interp, gui: &Gui, surf: &mut Surface) {
    let mut g = gui.0.borrow_mut();
    surf.restore_clip(Rect::new(0, 0, surf.width(), surf.height()));
    // a 3D view that painted the whole canvas last frame makes the clear to black wasted work
    if !g.covered_last {
        surf.fill_rect(Rect::new(0, 0, surf.width(), surf.height()), Color::BLACK);
    }
    g.covered = false;
    let mut order: Vec<ObjId> = Vec::new();
    if let Some(c) = g.content {
        order.push(c);
    }
    let mut dlgs = g.dialogs.clone();
    dlgs.sort_by_key(|d| d.1); // stable: later pushes stay above earlier ones of the same layer
    order.extend(dlgs.iter().map(|d| d.0));
    for id in order {
        if it.objects.contains_key(&id) {
            render_ctrl(it, &mut g, surf, id, (0, 0));
        }
    }
    g.covered_last = g.covered;
    if g.cursor_on && g.soft_cursor {
        draw_cursor(it, &mut g, surf);
    }
}

/// The pointer image the canvas currently shows: (cache key, image, hotspot). `None` image means the
/// plain fallback arrow is used.
pub fn cursor_sprite(it: &Interp, gui: &Gui) -> Option<(String, Rc<Image>, Pt)> {
    let mut g = gui.0.borrow_mut();
    let canvas = g.canvas?;
    let name = field(it, canvas, "cursor_name");
    let c = it.find_object_str(&name)?;
    let hot = pair(it, c, "hotspot", (0, 0));
    let bm = field(it, c, "bitmap");
    let img = g.res.image(it, &bm).or_else(|| g.res.image(it, &field(it, c, "bitmapname")))?;
    Some((format!("{}|{}", name, bm), img, hot))
}

fn draw_cursor(it: &Interp, g: &mut Inner, surf: &mut Surface) {
    let Some(canvas) = g.canvas else { return };
    let cur = it.find_object_str(&field(it, canvas, "cursor_name"));
    let (pos, hot, img) = match cur {
        Some(c) => {
            let hot = pair(it, c, "hotspot", (0, 0));
            let img = g.res.image(it, &field(it, c, "bitmap")).or_else(|| g.res.image(it, &field(it, c, "bitmapname")));
            (g.cursor_pos, hot, img)
        }
        None => (g.cursor_pos, (0, 0), None),
    };
    match img {
        Some(i) => surf.draw_image(&i, pos.0 - hot.0, pos.1 - hot.1),
        None => {
            // plain arrow so the pointer is always visible
            for k in 0..10 {
                surf.fill_rect(Rect::new(pos.0, pos.1 + k, (k / 2 + 1).min(6), 1), Color::WHITE);
            }
        }
    }
}

fn render_ctrl(it: &Interp, g: &mut Inner, surf: &mut Surface, id: ObjId, origin: Pt) {
    if !visible(it, id) {
        return;
    }
    let pos = position(it, id);
    let ext = extent(it, id);
    let abs = (origin.0 + pos.0, origin.1 + pos.1);
    let rect = Rect::new(abs.0, abs.1, ext.0, ext.1);
    let saved = surf.clip();
    let k = kind(it, id);
    if k != Kind::Canvas {
        surf.set_clip(rect.intersect(&saved));
        if surf.clip().is_empty() {
            surf.restore_clip(saved);
            return;
        }
    }
    let a = alpha(it, id);
    let prof = profile_of(it, id).map(|p| Profile::read(it, p));
    if let Some(p) = &prof {
        match k {
            Kind::Window | Kind::Bitmap | Kind::AnimButton | Kind::AnimBitmap | Kind::BitmapFont => {}
            _ => {
                // the 3D view overpaints its whole control: clearing it first is wasted work
                let overpainted = g.covered_last && matches!(k, Kind::Control | Kind::Other) && g.custom.is_some();
                if p.opaque && !overpainted {
                    surf.fill_rect(rect, with_alpha(p.fill, a));
                }
                if p.border > 0 {
                    surf.rect_outline(rect, with_alpha(p.border_color, a));
                }
            }
        }
        match k {
            Kind::Bitmap => draw_bitmap(it, g, surf, id, rect, a, p),
            Kind::Window => draw_window(it, g, surf, id, rect, a, p),
            Kind::AnimButton => draw_anim_button(it, g, surf, id, rect, a, p),
            Kind::AnimBitmap => draw_anim_bitmap(it, g, surf, id, rect, a, p),
            Kind::Clock => draw_clock(it, g, surf, id, rect, a, p),
            Kind::BitmapFont => draw_bitmap_font(it, g, surf, id, rect, a, p),
            Kind::Text | Kind::Button => draw_text_ctrl(it, g, surf, id, rect, a, p),
            Kind::TextEdit => draw_text_edit(it, g, surf, id, rect, a, p),
            Kind::Check => draw_check(it, g, surf, id, rect, a, p),
            Kind::MlText => draw_ml(it, g, surf, id, rect, a, p),
            Kind::TextList => draw_text_list(it, g, surf, id, rect, a, p),
            Kind::PopUp => draw_popup(it, g, surf, id, rect, a, p),
            Kind::Progress => draw_progress(it, g, surf, id, rect, a, p),
            _ => {}
        }
    }
    if matches!(k, Kind::Control | Kind::Other) {
        if let Some(h) = g.custom.clone() {
            h(it, surf, g, id, rect);
        }
    }
    if k == Kind::Scroll {
        let bars = g.node(id).bars;
        let view = Rect::new(rect.x, rect.y, bars.view.0, bars.view.1);
        let inner = surf.set_clip(view.intersect(&surf.clip()));
        let _ = inner;
        for c in children(it, id) {
            render_ctrl(it, g, surf, c, abs);
        }
        surf.restore_clip(rect.intersect(&saved));
        if let Some(p) = &prof {
            draw_scroll_bars(it, g, surf, id, rect, a, p);
        }
        surf.restore_clip(saved);
        return;
    }
    for c in children(it, id) {
        render_ctrl(it, g, surf, c, abs);
    }
    surf.restore_clip(saved);
}

/// A check box or radio button's state when it is bound to a variable (`variable = "pref::Player::RegisteredName"`): the
/// variable is the state, not the label. `None` when it has no variable.
pub fn check_state(it: &Interp, id: ObjId) -> Option<bool> {
    let var = field(it, id, "variable");
    if var.is_empty() {
        None
    } else {
        Some(it.get_global(var.trim_start_matches('$')).as_num() != 0.0)
    }
}

pub fn control_text(it: &Interp, id: ObjId) -> String {
    let var = field(it, id, "variable");
    // a button's variable holds its on/off state (1 / 0); only text controls show their variable
    let is_button = matches!(kind(it, id), Kind::Check | Kind::Button | Kind::AnimButton);
    if !var.is_empty() && !is_button {
        return it.get_global(var.trim_start_matches('$')).as_string();
    }
    field(it, id, "text")
}

fn font_for(it: &Interp, g: &mut Inner, p: &Profile) -> Option<Rc<orbz_gfx::Font>> {
    g.res.font(it, &p.font_type, p.font_size)
}

/// Text placed like `GuiControl::renderJustifiedText`.
fn justified(it: &Interp, g: &mut Inner, surf: &mut Surface, rect: Rect, s: &str, p: &Profile, color: Color, shadow_a: f32) {
    let Some(font) = font_for(it, g, p) else { return };
    let tw = text::text_width(&font, s);
    let mut x = match p.justify {
        Justify::Right => rect.w - tw - 1,
        Justify::Center => (rect.w - tw) / 2,
        Justify::Left => 0,
    };
    if rect.w < tw {
        x = 0;
    }
    let y = ((rect.h - font.height as i32 + 2) >> 1).max(0);
    if p.shadow {
        let sc = Color::rgba(0, 0, 0, (color.a as f32 * shadow_a) as u8);
        text::draw(surf, &font, rect.x + x + 2, rect.y + y + 2, s, &[sc; 10], sc);
    }
    text::draw(surf, &font, rect.x + x, rect.y + y, s, &p.font_colors, color);
}

fn draw_text_ctrl(it: &Interp, g: &mut Inner, surf: &mut Surface, id: ObjId, rect: Rect, a: f32, p: &Profile) {
    let s = control_text(it, id);
    let (hover, down) = {
        let n = g.node(id);
        (n.hover, n.down)
    };
    let color = if !active(it, id) { p.font_colors[2] } else if hover || down { p.font_colors[1] } else { p.font_colors[0] };
    let off = if down { 1 } else { 0 };
    let r = Rect::new(rect.x + p.text_offset.0 + off, rect.y + p.text_offset.1 + off, rect.w, rect.h);
    justified(it, g, surf, r, &s, p, with_alpha(color, a), a);
}

fn draw_text_edit(it: &Interp, g: &mut Inner, surf: &mut Surface, id: ObjId, rect: Rect, a: f32, p: &Profile) {
    let mut s = control_text(it, id);
    if flag(it, id, "password", false) {
        s = "*".repeat(s.chars().count());
    }
    let Some(font) = font_for(it, g, p) else { return };
    let focused = g.focus == Some(id);
    let hover = g.node(id).hover;
    let cursor = g.node(id).cursor.min(s.chars().count());
    let color = if !active(it, id) { p.font_colors[2] } else if hover && !focused { p.font_colors[1] } else { p.font_colors[0] };
    let x = rect.x + p.text_offset.0.max(2);
    let y = rect.y + ((rect.h - font.height as i32) >> 1) + p.text_offset.1;
    // scroll the text so the caret stays visible
    let before: String = s.chars().take(cursor).collect();
    let cx = text::text_width(&font, &before);
    let inner_w = rect.w - 4;
    let shift = if cx > inner_w { cx - inner_w } else { 0 };
    text::draw(surf, &font, x - shift, y, &s, &p.font_colors, with_alpha(color, a));
    if focused && (it.sim_time / 500) % 2 == 0 {
        let cr = Rect::new(x - shift + cx, y, 1, font.height as i32);
        surf.fill_rect(cr, with_alpha(p.cursor_color, a));
    }
}

fn draw_check(it: &Interp, g: &mut Inner, surf: &mut Surface, id: ObjId, rect: Rect, a: f32, p: &Profile) {
    let alpha = (a * 255.0).round() as u8;
    let (on, hover, down) = {
        let n = g.node(id);
        (n.on, n.hover, n.down)
    };
    let on = check_state(it, id).unwrap_or(on || flag(it, id, "value", false));
    let mut off_x = 0;
    if let Some((img, cells)) = g.res.bitmap_array(it, &p.bitmap) {
        let mut idx = on as usize;
        if !active(it, id) {
            idx = 2;
        } else if hover || down {
            idx += 2;
        }
        if let Some(&c) = cells.get(idx.min(cells.len().saturating_sub(1))) {
            let y = rect.y + (rect.h - c.3) / 2;
            draw_cell(surf, &img, c, rect.x, y, alpha);
            off_x = c.2 + 2;
        }
    }
    let s = control_text(it, id);
    let color = if !active(it, id) { p.font_colors[2] } else if hover || down { p.font_colors[1] } else { p.font_colors[0] };
    let r = Rect::new(rect.x + off_x, rect.y, rect.w - off_x, rect.h);
    justified(it, g, surf, r, &s, p, with_alpha(color, a), a);
}

fn draw_ml(it: &Interp, g: &mut Inner, surf: &mut Surface, id: ObjId, rect: Rect, a: f32, p: &Profile) {
    let Some((_, l)) = g.node(id).ml.clone() else { return };
    let shadow = p.shadow;
    for line in &l.lines {
        for pc in &line.pieces {
            let Some(font) = g.res.font(it, &pc.font.0, pc.font.1) else { continue };
            let y = rect.y + line.y + (line.h - font.height as i32);
            let x = rect.x + pc.x;
            if shadow {
                let sc = Color::rgba(0, 0, 0, (pc.color.a as f32 * a) as u8);
                surf.draw_run(&font, x + 1, y + 1, &text::latin1(&pc.text), sc);
            }
            surf.draw_run(&font, x, y, &text::latin1(&pc.text), with_alpha(pc.color, a));
        }
    }
}

fn draw_text_list(it: &Interp, g: &mut Inner, surf: &mut Surface, id: ObjId, rect: Rect, a: f32, p: &Profile) {
    let Some(font) = font_for(it, g, p) else { return };
    let rh = font.height as i32 + 2;
    let (rows, sel) = {
        let n = g.node(id);
        (n.rows.clone(), n.selected)
    };
    let cols: Vec<i32> = ints(&field(it, id, "columns"));
    let aligns: Vec<i32> = ints(&field(it, id, "columnAligns"));
    let clip_cols = it.get_field(id, "clipColumnText").as_bool();
    let clip = surf.clip();
    for (i, r) in rows.iter().enumerate() {
        let y = rect.y + i as i32 * rh;
        if y + rh < clip.y || y > clip.bottom() {
            continue;
        }
        let row = Rect::new(rect.x, y, rect.w, rh);
        let selected = sel == Some(i);
        if selected {
            surf.fill_rect(row, with_alpha(p.fill_hl, a));
        }
        let color = if !r.active { p.font_colors[2] } else if selected { p.font_colors[3] } else { p.font_colors[0] };
        let ncell = r.text.split('\t').count();
        for (ci, cell) in r.text.split('\t').enumerate() {
            if !cols.is_empty() && ci >= cols.len() {
                continue; // a cell without a column is data for sorting (the lobby's numeric rank), never drawn
            }
            if cols.get(ci).is_some_and(|&c| c < 0) {
                continue; // a negative column offset hides the column (rankList keeps the player id in one)
            }
            let col_x = rect.x + 2 + cols.get(ci).copied().unwrap_or(0);
            // a cell ends where the next column starts (clipColumnText), the last one at the control's edge
            let end = if ci + 1 < ncell && ci + 1 < cols.len() { rect.x + 2 + cols[ci + 1] - 2 } else { rect.right() };
            let mut x = col_x;
            if aligns.get(ci).copied() == Some(2) {
                // right-aligned: flush with the control's right edge, but never left of its own column
                let w = text::text_width(&font, cell);
                x = (rect.right() - 2 - w).max(col_x);
            }
            let old = surf.clip();
            if clip_cols {
                surf.set_clip(old.intersect(&Rect::new(col_x, y, (end - col_x).max(0), rh)));
            }
            text::draw(surf, &font, x, y + 1, cell, &p.font_colors, with_alpha(color, a));
            surf.restore_clip(old);
        }
    }
}

fn draw_popup(it: &Interp, g: &mut Inner, surf: &mut Surface, id: ObjId, rect: Rect, a: f32, p: &Profile) {
    let (sel, entries) = {
        let n = g.node(id);
        (n.popup_selected, n.popup.clone())
    };
    let label = entries.iter().find(|e| e.0 == sel).map(|e| e.1.clone()).unwrap_or_default();
    surf.fill_rect(rect, with_alpha(p.fill, if p.opaque { a } else { 0.0 }));
    surf.rect_outline(rect, with_alpha(p.border_color, a));
    let r = Rect::new(rect.x + 4, rect.y, rect.w - 20, rect.h);
    justified(it, g, surf, r, &label, p, with_alpha(p.font_colors[0], a), a);
    // drop arrow
    let ax = rect.right() - 14;
    let ay = rect.y + rect.h / 2 - 2;
    for k in 0..5 {
        surf.fill_rect(Rect::new(ax + k, ay + k, 10 - 2 * k, 1), with_alpha(p.font_colors[0], a));
    }
}

fn draw_progress(it: &Interp, _g: &mut Inner, surf: &mut Surface, id: ObjId, rect: Rect, a: f32, p: &Profile) {
    let v = it.get_field(id, "value").as_num().clamp(0.0, 1.0);
    let w = (rect.w as f64 * v) as i32;
    if w > 0 {
        surf.fill_rect(Rect::new(rect.x, rect.y, w, rect.h), with_alpha(p.fill, a));
    }
}

fn draw_scroll_bars(it: &Interp, g: &mut Inner, surf: &mut Surface, id: ObjId, rect: Rect, a: f32, p: &Profile) {
    let alpha = (a * 255.0).round() as u8;
    let (bars, sc) = {
        let n = g.node(id);
        (n.bars, n.scroll)
    };
    let Some((img, cells)) = g.res.bitmap_array(it, &p.bitmap) else { return };
    if cells.len() < 12 {
        return;
    }
    let ms = crate::widgets::max_scroll(&bars);
    let c = |i: usize| cells[i];
    if bars.has_v {
        let x = rect.x + rect.w - bars.thick;
        let h = rect.h - if bars.has_h { bars.thick } else { 0 };
        draw_cell(surf, &img, c(0), x, rect.y, alpha);
        draw_cell(surf, &img, c(1), x, rect.y + h - c(1).3, alpha);
        let track = Rect::new(x, rect.y + c(0).3, bars.thick, h - c(0).3 - c(1).3);
        draw_cell_stretched(surf, &img, c(5), track, alpha, false, true);
        if ms.1 > 0 {
            let (top, mid, bot) = (c(2), c(3), c(4));
            let len = ((track.h as i64 * bars.view.1 as i64 / bars.content.1.max(1) as i64) as i32).max(top.3 + bot.3 + 2).min(track.h);
            let pos = track.y + ((track.h - len) as i64 * sc.1 as i64 / ms.1 as i64) as i32;
            draw_cell(surf, &img, top, x, pos, alpha);
            draw_cell_stretched(surf, &img, mid, Rect::new(x, pos + top.3, bars.thick, len - top.3 - bot.3), alpha, false, true);
            draw_cell(surf, &img, bot, x, pos + len - bot.3, alpha);
        }
    }
    if bars.has_h {
        let y = rect.y + rect.h - bars.thick;
        let w = rect.w - if bars.has_v { bars.thick } else { 0 };
        draw_cell(surf, &img, c(6), rect.x, y, alpha);
        draw_cell(surf, &img, c(7), rect.x + w - c(7).2, y, alpha);
        let track = Rect::new(rect.x + c(6).2, y, w - c(6).2 - c(7).2, bars.thick);
        draw_cell_stretched(surf, &img, c(11), track, alpha, true, false);
        if ms.0 > 0 {
            let (l, mid, r) = (c(8), c(9), c(10));
            let len = ((track.w as i64 * bars.view.0 as i64 / bars.content.0.max(1) as i64) as i32).max(l.2 + r.2 + 2).min(track.w);
            let pos = track.x + ((track.w - len) as i64 * sc.0 as i64 / ms.0 as i64) as i32;
            draw_cell(surf, &img, l, pos, y, alpha);
            draw_cell_stretched(surf, &img, mid, Rect::new(pos + l.2, y, len - l.2 - r.2, bars.thick), alpha, true, false);
            draw_cell(surf, &img, r, pos + len - r.2, y, alpha);
        }
    }
}

fn draw_bitmap(it: &Interp, g: &mut Inner, surf: &mut Surface, id: ObjId, rect: Rect, a: f32, p: &Profile) {
    let name = field(it, id, "bitmap");
    let img = g.res.image(it, &name);
    if let Some(img) = &img {
        let tint = Color::rgba(255, 255, 255, 255);
        let alpha = (a * 255.0).round() as u8;
        if flag(it, id, "wrap", false) {
            let (tw, th) = (img.w as i32, img.h as i32);
            let mut y = 0;
            while y < rect.h {
                let mut x = 0;
                while x < rect.w {
                    surf.blit(img, Rect::new(0, 0, tw, th), Rect::new(rect.x + x, rect.y + y, tw, th), tint, alpha, false, false);
                    x += tw;
                }
                y += th;
            }
        } else {
            surf.blit(img, Rect::new(0, 0, img.w as i32, img.h as i32), rect, tint, alpha, false, false);
        }
    }
    if p.border > 0 || img.is_none() {
        surf.rect_outline(rect, with_alpha(p.border_color, a));
    }
}

fn draw_cell(surf: &mut Surface, img: &Image, cell: (i32, i32, i32, i32), x: i32, y: i32, alpha: u8) {
    surf.blit(img, Rect::new(cell.0, cell.1, cell.2, cell.3), Rect::new(x, y, cell.2, cell.3), Color::WHITE, alpha, false, false);
}

/// A cell stretched to `dst`, sampling one pixel inside its edges (as the engine does) to avoid bleeding.
fn draw_cell_stretched(surf: &mut Surface, img: &Image, cell: (i32, i32, i32, i32), dst: Rect, alpha: u8, inset_x: bool, inset_y: bool) {
    let (mut x, mut y, mut w, mut h) = cell;
    if inset_x {
        x += 1;
        w -= 2;
    }
    if inset_y {
        y += 1;
        h -= 2;
    }
    surf.blit(img, Rect::new(x, y, w, h), dst, Color::WHITE, alpha, false, false);
}

fn draw_window(it: &Interp, g: &mut Inner, surf: &mut Surface, id: ObjId, rect: Rect, a: f32, p: &Profile) {
    let alpha = (a * 255.0).round() as u8;
    let Some((img, cells)) = g.res.bitmap_array(it, &p.bitmap) else {
        surf.fill_rect(rect, with_alpha(p.fill, a));
        surf.rect_outline(rect, with_alpha(p.border_color, a));
        return;
    };
    if cells.len() < 24 {
        surf.fill_rect(rect, with_alpha(p.fill, a));
        return;
    }
    let r = |i: usize| cells[i];
    let key = true; // the key (focused) window skin; non-key variants start at 15
    let b = if key { 12 } else { 15 };
    let (x, y, w, h) = (rect.x, rect.y, rect.w, rect.h);
    // top row
    draw_cell(surf, &img, r(b), x, y, alpha);
    draw_cell(surf, &img, r(b + 1), x - r(b + 1).2 + w, y, alpha);
    draw_cell_stretched(surf, &img, r(b + 2), Rect::new(x + r(b).2, y, w - r(b + 1).2 - r(b).2, r(b + 2).3), alpha, true, false);
    // left and right edges
    draw_cell_stretched(surf, &img, r(18), Rect::new(x, y + r(b).3, r(18).2, h - r(21).3 - r(b).3), alpha, false, true);
    draw_cell_stretched(surf, &img, r(20), Rect::new(x - r(20).2 + w, y + r(b + 1).3, r(20).2, h - r(23).3 - r(b + 1).3), alpha, false, true);
    // bottom row
    draw_cell(surf, &img, r(21), x, y + h - r(21).3, alpha);
    draw_cell(surf, &img, r(23), x + w - r(23).2, y + h - r(23).3, alpha);
    draw_cell_stretched(surf, &img, r(22), Rect::new(x + r(21).2, y + h - r(22).3, w - r(23).2 - r(21).2, r(22).3), alpha, true, false);
    // centre
    let centre = Rect::new(x + r(12).2, y + r(12).3, w - r(20).2 - r(18).2, h - r(22).3 - r(14).3);
    if !p.opaque {
        surf.blit(&img, Rect::new(r(19).0 + 1, r(19).1 + 1, r(19).2 - 2, r(19).3 - 2), centre, Color::WHITE, alpha, false, false);
    } else {
        surf.fill_rect(centre, with_alpha(p.fill, a));
    }
    // title
    let title = field(it, id, "text");
    if let Some(font) = font_for(it, g, p) {
        let tw = text::text_width(&font, &title);
        let tx = match p.justify {
            Justify::Right => w - tw,
            Justify::Center => (w - tw) / 2,
            Justify::Left => 0,
        };
        let tx = if w < tw { 0 } else { tx };
        text::draw(surf, &font, x + p.text_offset.0 + tx, y + p.text_offset.1, &title, &p.font_colors, with_alpha(p.font_colors[0], a));
    }
    // caption buttons
    let btn = |it: &Interp, k: &str| flag(it, id, k, false);
    let right = x + w;
    if btn(it, "canclose") {
        draw_cell(surf, &img, r(0), right - 20, y + 6, alpha);
    }
    if btn(it, "canminimize") {
        draw_cell(surf, &img, r(3), right - 40, y + 6, alpha);
    }
    if btn(it, "canmaximize") {
        draw_cell(surf, &img, r(9), right - 60, y + 6, alpha);
    }
}

fn draw_anim_bitmap(it: &Interp, g: &mut Inner, surf: &mut Surface, id: ObjId, rect: Rect, a: f32, p: &Profile) {
    let Some((img, cells)) = g.res.bitmap_array(it, &p.bitmap) else { return };
    if cells.is_empty() {
        return;
    }
    let frame = g.node(id).abm.frame.clamp(0, cells.len() as i32 - 1) as usize;
    let cell = cells[frame];
    // the control takes the size of one frame
    let dst = Rect::new(rect.x, rect.y, cell.2, cell.3);
    surf.blit(&img, Rect::new(cell.0, cell.1, cell.2, cell.3), dst, Color::WHITE, (a * 255.0).round() as u8, false, false);
}

fn draw_anim_button(it: &Interp, g: &mut Inner, surf: &mut Surface, id: ObjId, rect: Rect, a: f32, p: &Profile) {
    let alpha = (a * 255.0).round() as u8;
    let Some((img, cells)) = g.res.bitmap_array(it, &p.bitmap) else {
        // no skin: fall back to a flat button so the control is still usable
        surf.fill_rect(rect, with_alpha(p.fill, a));
        surf.rect_outline(rect, with_alpha(p.border_color, a));
        let s = field(it, id, "text");
        justified(it, g, surf, rect, &s, p, with_alpha(p.font_colors[0], a), a);
        return;
    };
    let frame = {
        let n = g.node(id);
        n.btn.frame
    };
    let frame = frame.clamp(0, cells.len() as i32 - 1) as usize;
    let cell = cells[frame];
    surf.blit(&img, Rect::new(cell.0, cell.1, cell.2, cell.3), rect, Color::WHITE, alpha, false, false);
    let s = field(it, id, "text");
    if !s.is_empty() {
        let (hover, down) = {
            let n = g.node(id);
            (n.hover, n.down)
        };
        let color = if !active(it, id) { p.font_colors[2] } else if hover || down { p.font_colors[1] } else { p.font_colors[0] };
        let mut r = Rect::new(rect.x + p.text_offset.0, rect.y + p.text_offset.1, rect.w, rect.h);
        if down {
            r.x += 1;
            r.y += 1;
        }
        justified(it, g, surf, r, &s, p, with_alpha(color, a), a);
    }
}

/// Re-exported for the canvas: place a control the way the canvas does when it becomes content.
pub fn fit_to_screen(it: &mut Interp, id: ObjId, screen: Pt) {
    layout::resize(it, id, (0, 0), screen);
}

/// Seconds shown by a clock right now.
pub fn clock_value(now: u64, c: &crate::state::Clock) -> i32 {
    if !c.running {
        return c.shown;
    }
    let elapsed = now.saturating_sub(c.start);
    if c.countdown {
        if elapsed > c.total_ms {
            0
        } else {
            ((c.total_ms - elapsed) / 1000) as i32
        }
    } else {
        (elapsed / 1000) as i32
    }
}

fn draw_clock(it: &Interp, g: &mut Inner, surf: &mut Surface, id: ObjId, rect: Rect, a: f32, p: &Profile) {
    let secs = {
        let n = g.node(id);
        let v = clock_value(it.sim_time, &n.clock);
        n.clock.shown = v;
        v
    };
    let s = format!("{:02}:{:02}", (secs % 3600) / 60, secs % 60);
    justified(it, g, surf, rect, &s, p, with_alpha(p.font_colors[0], a), a);
}

/// Cell of the profile's bitmap array for a character of a bitmap font: printable ASCII in order
/// from the space (exe 0x4d2250: `(c - 0x20)` selects the glyph).
pub fn bitmap_font_cell(c: char) -> Option<usize> {
    ((' '..='~').contains(&c)).then(|| c as usize - 0x20)
}

fn draw_bitmap_font(it: &Interp, g: &mut Inner, surf: &mut Surface, id: ObjId, rect: Rect, a: f32, p: &Profile) {
    let Some((img, cells)) = g.res.bitmap_array(it, &p.bitmap) else { return };
    let s = field(it, id, "text");
    let mut x = rect.x;
    for ch in s.chars() {
        let Some(c) = bitmap_font_cell(ch).and_then(|i| cells.get(i).copied()) else { continue };
        surf.blit(&img, Rect::new(c.0, c.1, c.2, c.3), Rect::new(x, rect.y, c.2, c.3), Color::WHITE, (a * 255.0).round() as u8, false, false);
        x += c.2;
    }
}

impl Inner {
    /// Draw one line of text in the font and colour of `ctrl`'s profile (colour slot 0 unless `color` is given).
    pub fn draw_text(&mut self, it: &Interp, surf: &mut Surface, ctrl: ObjId, rect: Rect, s: &str, color: Option<Color>) {
        let Some(p) = profile_of(it, ctrl).map(|p| Profile::read(it, p)) else { return };
        let c = color.unwrap_or(p.font_colors[0]);
        justified(it, self, surf, rect, s, &p, c, 1.0);
    }

    /// Width in pixels of `s` in `ctrl`'s profile font.
    pub fn text_width(&mut self, it: &Interp, ctrl: ObjId, s: &str) -> i32 {
        let Some(p) = profile_of(it, ctrl).map(|p| Profile::read(it, p)) else { return 0 };
        font_for(it, self, &p).map(|f| text::text_width(&f, s)).unwrap_or(0)
    }
}
