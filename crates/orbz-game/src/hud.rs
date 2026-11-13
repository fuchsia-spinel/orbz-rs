//! Engine-side HUD controls: the radar, the floating ball names and the rotating 3D model view.
//! Decoded from `GuiRadarCtrl` (exe 0x4d38b0), `GuiShapeNameHud` (0x479920) and
//! `GuiObjectViewCtrl` (0x4d2dc0).

use crate::objs::*;
use crate::scene::{self, ShapeMesh};
use orbz_gfx::{Color, Rect, Surface};
use orbz_gui::state::Inner;
use orbz_world::math::*;
use orbz_world::raster::*;
use orbz_world::terrain::Light;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use torquescript::{Interp, ObjId, Value};

const RADAR_NEAR: f32 = 4.0;
const RADAR_FAR: f32 = 12.0;
/// zoom units per frame while the radar eases to its target zoom (exe 0x6846a0)
const ZOOM_STEP: f32 = 0.25;
const BALL_ICON: &str = "fps/client/ui/orbz/radarBall.png";
const LOCAL_BALL_ICON: &str = "fps/client/ui/orbz/radarLocalBall.png";

struct Radar {
    zoom: f32,
    target: f32,
}

struct ObjView {
    shape: Option<Rc<ShapeMesh>>,
    /// rotation (pitch, roll, yaw) in radians and distance, as set from script
    rot: V3,
    dist: f32,
    offset: V3,
    started: u64,
    renderer: Option<Renderer>,
}

#[derive(Default)]
pub struct HudInner {
    radars: HashMap<ObjId, Radar>,
    views: HashMap<ObjId, ObjView>,
}

pub struct Hud(pub RefCell<HudInner>);

fn hud(it: &Interp) -> Rc<Hud> {
    it.ext_get::<Hud>().expect("hud state")
}

fn v3_arg(a: &[Value], i: usize) -> V3 {
    parse_v3(&a.get(i).map(|v| v.as_string()).unwrap_or_default())
}

pub fn install(it: &mut Interp) {
    it.ext_insert(Rc::new(Hud(RefCell::new(HudInner::default()))));
    for (name, f) in [("toggleZoomFactor", 0), ("resetZoomFactor", 1), ("maxZoomFactor", 2)] {
        it.register_method("GuiRadarCtrl", name, move |it, this, _| {
            let h = hud(it);
            let mut hi = h.0.borrow_mut();
            let r = hi.radars.entry(this).or_insert(Radar { zoom: RADAR_NEAR, target: RADAR_NEAR });
            match f {
                0 => {
                    if r.zoom == RADAR_FAR {
                        r.target = RADAR_NEAR;
                    } else if r.zoom == RADAR_NEAR {
                        r.target = RADAR_FAR;
                    }
                }
                1 => r.target = RADAR_NEAR,
                _ => r.target = RADAR_FAR,
            }
            Value::default()
        });
    }
    // the radar shows the icon a target (or powerup) names
    it.register_method("CourseTarget", "setRadarIcon", |it, this, a| {
        let s = a.first().map(|v| v.as_string()).unwrap_or_default();
        it.set_field(this, "radarIcon", s);
        Value::default()
    });
    it.register_method("GuiObjectViewCtrl", "load", |it, this, a| {
        let file = a.first().map(|v| v.as_string()).unwrap_or_default();
        let h = hud(it);
        let shape = scene::shape_by_file(it, &file);
        let now = it.sim_time;
        let mut hi = h.0.borrow_mut();
        let v = hi.views.entry(this).or_insert_with(|| ObjView { shape: None, rot: V3::ZERO, dist: 4.0, offset: V3::ZERO, started: now, renderer: None });
        v.shape = shape;
        v.started = now;
        Value::default()
    });
    it.register_method("GuiObjectViewCtrl", "clear", |it, this, _| {
        if let Some(v) = hud(it).0.borrow_mut().views.get_mut(&this) {
            v.shape = None;
        }
        Value::default()
    });
    for (name, which) in [("setCameraDistance", 0), ("getCameraDistance", 1), ("setCameraRotation", 2), ("getCameraRotation", 3), ("setModelOffset", 4), ("getModelOffset", 5)] {
        it.register_method("GuiObjectViewCtrl", name, move |it, this, a| {
            let now = it.sim_time;
            let h = hud(it);
            let mut hi = h.0.borrow_mut();
            let v = hi.views.entry(this).or_insert_with(|| ObjView { shape: None, rot: V3::ZERO, dist: 4.0, offset: V3::ZERO, started: now, renderer: None });
            let s = |p: V3| Value::from(format!("{} {} {}", p.x, p.y, p.z));
            match which {
                0 => {
                    v.dist = a.first().map(|x| x.as_num() as f32).unwrap_or(4.0);
                    Value::default()
                }
                1 => Value::from(v.dist as f64),
                2 => {
                    v.rot = v3_arg(a, 0);
                    Value::default()
                }
                3 => s(v.rot),
                4 => {
                    v.offset = v3_arg(a, 0);
                    Value::default()
                }
                _ => s(v.offset),
            }
        });
    }
}

pub fn draw(it: &Interp, surf: &mut Surface, g: &mut Inner, id: ObjId, rect: Rect, class: &str) {
    match class {
        "guiradarctrl" => draw_radar(it, surf, g, id, rect),
        "guishapenamehud" => draw_names(it, surf, g, id, rect),
        "guiobjectviewctrl" => draw_object_view(it, surf, id, rect),
        _ => {}
    }
}

fn local_ball(it: &Interp) -> Option<ObjId> {
    if crate::net::is_client(it) {
        return crate::net::client_view_target(it);
    }
    let st = crate::conn::state(it);
    let c = st.0.borrow();
    let server = c.client_of.keys().next().copied()?;
    it.find_object(&it.get_field(server, "Ball"))
}

fn is_class(it: &Interp, id: ObjId, class: &str) -> bool {
    it.objects.get(&id).map(|o| !o.datablock && o.class.eq_ignore_ascii_case(class)).unwrap_or(false)
}

fn draw_radar(it: &Interp, surf: &mut Surface, g: &mut Inner, id: ObjId, rect: Rect) {
    let Some(view) = scene::view_object(it) else { return };
    let eye = cam_eye(it, view);
    // flat forward and right of the view; "up" on the radar is where the camera looks
    let f = v3(eye.col(1).x, eye.col(1).y, 0.0);
    if f.len() < 1e-4 {
        return;
    }
    let f = f.norm();
    let r = v3(f.y, -f.x, 0.0);
    let zoom = {
        let h = hud(it);
        let mut hi = h.0.borrow_mut();
        let rd = hi.radars.entry(id).or_insert(Radar { zoom: RADAR_NEAR, target: RADAR_NEAR });
        if rd.zoom < rd.target {
            rd.zoom = (rd.zoom + ZOOM_STEP).min(rd.target);
        } else if rd.zoom > rd.target {
            rd.zoom = (rd.zoom - ZOOM_STEP).max(rd.target);
        }
        rd.zoom
    };
    let local = local_ball(it);
    let centre = (rect.x + rect.w / 2, rect.y + rect.h / 2);
    let blip = |g: &mut Inner, surf: &mut Surface, icon: &str, p: V3| {
        let Some(img) = g.res.image(it, icon) else { return };
        let d = p - eye.p;
        let (sx, sy) = (d.dot(r) / zoom, -d.dot(f) / zoom);
        let (x, y) = (centre.0 as f32 + sx - img.w as f32 / 2.0, centre.1 as f32 + sy - img.h as f32 / 2.0);
        surf.draw_image(&img, x.round() as i32, y.round() as i32);
    };
    // balls first, then targets on top of them
    let ids: Vec<ObjId> = {
        let mut v: Vec<ObjId> = it.objects.keys().copied().collect();
        v.sort_unstable();
        v
    };
    for oid in &ids {
        if is_class(it, *oid, "ball") && !objs(it).0.borrow().hidden.contains(oid) {
            let icon = if Some(*oid) == local { LOCAL_BALL_ICON } else { BALL_ICON };
            blip(g, surf, icon, get_xform(it, *oid).p);
        }
    }
    for oid in &ids {
        if is_class(it, *oid, "coursetarget") && !objs(it).0.borrow().hidden.contains(oid) {
            let mut icon = it.get_field(*oid, "radarIcon").as_string();
            if icon.is_empty() {
                if let Some(db) = it.find_object(&it.get_field(*oid, "dataBlock")) {
                    icon = it.get_field(db, "radarIcon").as_string();
                }
            }
            if !icon.is_empty() {
                blip(g, surf, &icon, get_xform(it, *oid).p);
            }
        }
    }
}

/// Names float above other balls: within `distanceFade` metres, in front of the camera, with a
/// fade that runs out at the limit.
fn draw_names(it: &Interp, surf: &mut Surface, g: &mut Inner, id: ObjId, rect: Rect) {
    let sc = scene::scene(it);
    let Some((cam, vr)) = sc.0.borrow().last_view else { return };
    let local = local_ball(it);
    let fade = {
        let f = it.get_field(id, "distanceFade").as_num() as f32;
        if f > 0.0 { f } else { 600.0 }
    };
    let voff = {
        let v = it.get_field(id, "verticalOffset").as_string();
        v.trim().parse::<f32>().unwrap_or(1.25)
    };
    let b = Batch::new(vr.w.max(1) as usize, vr.h.max(1) as usize, cam);
    let col = parse_color_rgba(&it.get_field(id, "textColor").as_string());
    for oid in it.objects.keys().copied().collect::<Vec<_>>() {
        if !is_class(it, oid, "ball") || Some(oid) == local {
            continue;
        }
        let name = crate::ball::shape_name(it, oid);
        if name.is_empty() {
            continue;
        }
        let p = get_xform(it, oid).p + v3(0.0, 0.0, voff);
        let dist = (p - cam.xf.p).len();
        if dist >= fade || dist <= 0.0 {
            continue;
        }
        let Some((sx, sy, _)) = b.project(p) else { continue };
        let a = ((fade - dist) / fade).clamp(0.0, 1.0);
        let w = g.text_width(it, id, &name);
        let (x, y) = (vr.x + sx as i32 - w / 2, vr.y + sy as i32);
        let c = Color::rgba(col[0], col[1], col[2], (col[3] as f32 * a) as u8);
        let _ = rect;
        g.draw_text(it, surf, id, Rect::new(x, y, w + 2, 20), &name, Some(c));
    }
}

fn parse_color_rgba(s: &str) -> [u8; 4] {
    let f = floats(s);
    let c = |i: usize| (f.get(i).copied().unwrap_or(1.0).clamp(0.0, 1.0) * 255.0).round() as u8;
    [c(0), c(1), c(2), c(3)]
}

/// A model turning slowly in its own little scene (the lobby's orb preview).
fn draw_object_view(it: &Interp, surf: &mut Surface, id: ObjId, rect: Rect) {
    let h = hud(it);
    let mut hi = h.0.borrow_mut();
    let Some(v) = hi.views.get_mut(&id) else { return };
    let Some(shape) = v.shape.clone() else { return };
    let (w, hgt) = (rect.w.max(1) as usize, rect.h.max(1) as usize);
    // the model turns about 0.3 rad/s (exe: +0.005 rad per frame)
    let spin = (it.sim_time.saturating_sub(v.started)) as f32 * 0.0003;
    let rot = Xform::from_axis_angle(V3::ZERO, v3(0.0, 0.0, 1.0), (v.rot.z + spin).to_degrees());
    // camera looks along +Y at the model centre from `dist` away, tilted by the x rotation
    let pitch = v.rot.x;
    let dir = v3(0.0, pitch.cos(), -pitch.sin());
    let eye = v.offset - dir * v.dist.max(0.1);
    let cam = Camera { xf: Xform::look_at(eye, eye + dir), fov: 0.898, near: 0.1, far: 2100.0 };
    let light = Light { dir: v3(0.3, 0.5, -0.8).norm(), color: [0.9; 3], ambient: [0.5; 3] };
    let fallback = Texture::solid([200, 200, 200, 255]);
    let gpu = scene::gpu_active(it);
    let mut b = Batch::new(w, hgt, cam);
    b.gpu = gpu;
    b.keep_alpha = gpu;
    b.clear = [0, 0, 0];
    let xf = Xform { p: v.offset, ..rot };
    scene::draw_shape(&mut b, &shape, &xf, v3(1.0, 1.0, 1.0), &light, &fallback);
    // only the model is drawn over the dialog: skip pixels nothing was drawn on
    let mut px = Vec::new();
    if gpu && scene::gpu_render(it, &b, &mut px) {
        for y in 0..hgt {
            for x in 0..w {
                let p = &px[(y * w + x) * 4..(y * w + x) * 4 + 4];
                if p[3] > 0 {
                    surf.fill_rect(Rect::new(rect.x + x as i32, rect.y + y as i32, 1, 1), Color::rgba(p[0], p[1], p[2], 255));
                }
            }
        }
        return;
    }
    // the hardware renderer failed on this frame: the batch holds GPU records only, so rebuild it for the CPU
    let mut b = Batch::new(w, hgt, cam);
    b.clear = [0, 0, 0];
    scene::draw_shape(&mut b, &shape, &xf, v3(1.0, 1.0, 1.0), &light, &fallback);
    let r = match &mut v.renderer {
        Some(r) if r.w == w && r.h == hgt => r,
        slot => {
            *slot = Some(Renderer::new(w, hgt));
            slot.as_mut().unwrap()
        }
    };
    r.execute(&b);
    let img = r.to_image();
    for y in 0..hgt {
        for x in 0..w {
            if r.depth[y * w + x].is_finite() {
                let p = img.get(x, y);
                surf.fill_rect(Rect::new(rect.x + x as i32, rect.y + y as i32, 1, 1), Color::rgba(p[0], p[1], p[2], 255));
            }
        }
    }
}
