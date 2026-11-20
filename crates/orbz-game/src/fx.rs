//! Scene effects a mission places: foliage replicators (`fxFoliageReplicator`), sun and point-light flares (`fxSunLight`,
//! `fxLightDB`, `fxLight`), snowfall (`Precipitation`) and storms (`Lightning`). All of them are camera-facing sprites drawn
//! after the particles; nothing here changes how the ball moves, so a client draws them from the same fields the host has.
//!
//! The foliage is placed the way the original does it (seeded, within the replicator's ellipse, retried up to `FoliageRetries`
//! times) but on the terrain height map only; the exact blades will not match the original's because that used the engine's
//! own random generator. Storms and snow are timed from the simulation clock.

use crate::objs::*;
use crate::scene::SceneInner;
use orbz_world::math::*;
use orbz_world::raster::{vert, Batch, Blend, Camera, Lamp, Texture};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use torquescript::{Interp, ObjId, Value};

pub struct Fx(pub RefCell<Inner>);

#[derive(Default)]
pub struct Inner {
    /// the effect objects of the mission and what they are (looked for again when the object count changes)
    objs: Vec<(ObjId, Kind)>,
    scanned_len: usize,
    foliage: HashMap<ObjId, Option<Rc<Patch>>>,
    /// when a placement was last tried for an object that could not be placed yet
    retry_at: HashMap<ObjId, u64>,
    /// the last strike heard from each storm
    strike_seen: HashMap<ObjId, u64>,
    /// strikes that scripts asked for and that have already been announced (crack and thunder)
    forced_seen: std::collections::HashSet<(ObjId, u64)>,
    thunder: Vec<(u64, V3, usize)>,
    dot: Option<Rc<Texture>>,
    /// a thin streak, bright at its lower end (rain)
    streak: Option<Rc<Texture>>,
    /// a ring that widens and fades (a raindrop's splash)
    ring: Option<Rc<Texture>>,
    /// the lamps of the last `collect` that light the scene (`LightOn`)
    lamps: Vec<Lamp>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Foliage,
    SunLight,
    Light,
    Snow,
    Storm,
}

fn kind_of(class: &str) -> Option<Kind> {
    Some(match class.to_ascii_lowercase().as_str() {
        "fxfoliagereplicator" => Kind::Foliage,
        "fxsunlight" => Kind::SunLight,
        "fxlightdb" | "fxlight" => Kind::Light,
        "precipitation" => Kind::Snow,
        "lightning" => Kind::Storm,
        _ => return None,
    })
}

/// How a sprite is blended.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    /// alpha test (foliage in full view)
    Cutout,
    Alpha,
    Additive,
}

/// One thing to draw: a quad with the texture's top edge on `corners[0]`-`corners[3]`.
pub struct Sprite {
    pub tex: Rc<Texture>,
    pub corners: [V3; 4],
    pub rgb: [f32; 3],
    pub alpha: f32,
    pub mode: Mode,
    /// left, right, top, bottom of the part of the picture the sprite shows (0..1)
    pub uv: [f32; 4],
    /// shown at full strength however thick the haze is (a storm's bolts, the sun)
    pub no_fog: bool,
}

/// Where a replicator's blades stand, found once.
pub struct Patch {
    tex: Rc<Texture>,
    centre: V3,
    reach: f32,
    blades: Vec<Blade>,
    view_distance: f32,
    fade_out: f32,
    sway: f32,
    sway_side: f32,
    /// `SwayMagFront`: how far the tip nods towards and away from the viewer (shows as the blade getting shorter and longer)
    sway_front: f32,
    /// `SwaySync`: every blade sways in step
    sway_sync: bool,
    /// the light pulse: brightness between the two luminances over `light_time` seconds (`LightOn`; `LightSync` in step)
    pulse: Option<(f32, f32, f32, bool)>,
    /// blades nearer than `ViewClosest` are not drawn and fade in over `FadeInRegion` metres
    view_closest: f32,
    fade_in: f32,
    flip_u: bool,
}

struct Blade {
    p: V3,
    w: f32,
    h: f32,
    flip: bool,
    phase: f32,
    period: f32,
}

// ------------------------------------------------------------------------------------------------ small helpers

/// A cheap well-mixed hash of two numbers into 0..1.
fn rnd(a: u64, b: u64) -> f32 {
    let mut x = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_add(0x7F4A_7C15).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

fn text(it: &Interp, id: ObjId, name: &str) -> String {
    it.get_field(id, name).as_string()
}

fn num(it: &Interp, id: ObjId, name: &str, default: f32) -> f32 {
    let s = text(it, id, name);
    let s = s.trim();
    if s.is_empty() {
        default
    } else {
        s.parse().unwrap_or(default)
    }
}

/// A field of the object, or of its datablock when the object has none (an `fxLightDB` carries its looks in one).
fn dbnum(it: &Interp, id: ObjId, name: &str, default: f32) -> f32 {
    if !text(it, id, name).trim().is_empty() {
        return num(it, id, name, default);
    }
    match it.find_object(&Value::from(text(it, id, "dataBlock").as_str())) {
        Some(db) => num(it, db, name, default),
        None => default,
    }
}

fn dbtext(it: &Interp, id: ObjId, name: &str) -> String {
    let own = text(it, id, name);
    if !own.trim().is_empty() {
        return own;
    }
    match it.find_object(&Value::from(text(it, id, "dataBlock").as_str())) {
        Some(db) => text(it, db, name),
        None => String::new(),
    }
}

fn colour(s: &str) -> [f32; 3] {
    let n: Vec<f32> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    if n.len() >= 3 {
        [n[0].clamp(0.0, 1.0), n[1].clamp(0.0, 1.0), n[2].clamp(0.0, 1.0)]
    } else {
        [1.0; 3]
    }
}

fn texture(it: &Interp, inner: &mut SceneInner, path: &str) -> Option<Rc<Texture>> {
    let path = path.trim().trim_matches('"');
    if path.is_empty() {
        return None;
    }
    // `~/data/...` is the mod folder; the extension may be there or not
    let full = crate::scene::static_shape_file(it, path);
    let bare = full.rsplit_once('.').filter(|(_, e)| e.len() <= 4 && !e.contains('/')).map(|(a, _)| a.to_string());
    crate::scene::load_texture_path(it, inner, &full).or_else(|| bare.and_then(|b| crate::scene::load_texture_path(it, inner, &b)))
}

/// The first texture a `.dml` material list names, as a path next to the list.
fn dml_texture(it: &Interp, inner: &mut SceneInner, dml: &str) -> Option<Rc<Texture>> {
    let dml = dml.trim();
    let stem = dml.strip_suffix(".dml").unwrap_or(dml);
    if let Some(p) = it.find_file(dml) {
        if let Ok(s) = std::fs::read_to_string(p) {
            let dir = dml.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            for line in s.lines() {
                let name = line.trim().trim_end_matches('\0');
                if !name.is_empty() && !name.starts_with("//") {
                    let name = name.strip_suffix(".png").or_else(|| name.strip_suffix(".jpg")).unwrap_or(name);
                    if let Some(t) = texture(it, inner, &format!("{}/{}", dir, name)) {
                        return Some(t);
                    }
                }
            }
        }
    }
    texture(it, inner, stem)
}

fn corners(centre: V3, right: V3, up: V3) -> [V3; 4] {
    [centre - right + up, centre - right - up, centre + right - up, centre + right + up]
}

// ------------------------------------------------------------------------------------------------ foliage

fn place(it: &Interp, inner: &mut SceneInner, id: ObjId) -> Option<Patch> {
    inner.terrain.as_ref()?;
    let file = text(it, id, "FoliageFile");
    let tex = {
        // the mission names the picture with its extension, in whatever letter case
        let t = texture(it, inner, &file);
        t.or_else(|| texture(it, inner, file.trim().rsplit_once('.').map(|(a, _)| a).unwrap_or(&file)))?
    };
    let terrain = inner.terrain.as_ref().map(|(_, t)| &t.terrain)?;
    let centre = get_xform(it, id).p;
    let seed = text(it, id, "Seed").trim().parse::<f64>().unwrap_or(1.0) as i64 as u64;
    let count = (num(it, id, "FoliageCount", 100.0).max(0.0) as usize).min(2000);
    let retries = (num(it, id, "FoliageRetries", 100.0).max(1.0) as u64).min(400);
    let (ix, iy) = (num(it, id, "InnerRadiusX", 0.0).max(0.0), num(it, id, "InnerRadiusY", 0.0).max(0.0));
    let (ox, oy) = (num(it, id, "OuterRadiusX", 50.0).max(0.1), num(it, id, "OuterRadiusY", 50.0).max(0.1));
    let (min_w, max_w) = (num(it, id, "MinWidth", 1.0), num(it, id, "MaxWidth", 1.0).max(0.1));
    let (min_h, max_h) = (num(it, id, "MinHeight", 1.0), num(it, id, "MaxHeight", 1.0).max(0.1));
    let fix_aspect = num(it, id, "FixAspectRatio", 1.0) != 0.0;
    let fix_max = num(it, id, "FixSizeToMax", 0.0) != 0.0;
    let off_z = num(it, id, "OffsetZ", 0.0);
    let flip = num(it, id, "RandomFlip", 1.0) != 0.0;
    let on_terrain = num(it, id, "AllowOnTerrain", 1.0) != 0.0;
    let on_water = num(it, id, "AllowOnWater", 0.0) != 0.0;
    let slope_max = num(it, id, "AllowedTerrainSlope", 90.0).clamp(0.0, 180.0);
    let aspect = tex.mips[0].h as f32 / tex.mips[0].w.max(1) as f32;
    let mut blades = Vec::with_capacity(count);
    for n in 0..count as u64 {
        for retry in 0..retries {
            let k = (n << 16) ^ retry;
            // a point of the ellipse that is not in the inner one
            let a = rnd(seed, k * 4) * std::f32::consts::TAU;
            let r = rnd(seed, k * 4 + 1).sqrt();
            let (dx, dy) = (a.cos() * r * ox, a.sin() * r * oy);
            if ix > 0.0 && iy > 0.0 && (dx / ix).powi(2) + (dy / iy).powi(2) < 1.0 {
                continue;
            }
            let (x, y) = (centre.x + dx, centre.y + dy);
            let Some(z) = terrain.height_at(x, y) else { continue };
            // the block's volume is only a slab at the surface; the sea bed is anything below the surface inside its outline
            let under = inner.water.iter().any(|w| x >= w.min.x && x <= w.max.x && y >= w.min.y && y <= w.max.y && z < w.max.z);
            // seaweed stands on the sea bed (water allowed, terrain not); grass on dry ground
            let ok = if under { on_water } else { on_terrain };
            if !ok {
                continue;
            }
            let e = 1.0;
            let (zx, zy) = (terrain.height_at(x + e, y).unwrap_or(z) - z, terrain.height_at(x, y + e).unwrap_or(z) - z);
            if (zx * zx + zy * zy).sqrt().atan().to_degrees() > slope_max {
                continue;
            }
            let (w, h) = {
                let (w0, h0) = (rnd(seed, k * 4 + 2), rnd(seed, k * 4 + 3));
                let w = if fix_max { max_w } else { min_w + (max_w - min_w) * w0 };
                let h = if fix_aspect { w * aspect } else if fix_max { max_h } else { min_h + (max_h - min_h) * h0 };
                (w, h)
            };
            blades.push(Blade {
                p: v3(x, y, z + off_z),
                w,
                h,
                flip: flip && rnd(seed, k * 4 + 5) < 0.5,
                phase: rnd(seed, k * 4 + 6) * std::f32::consts::TAU,
                period: 1.0,
            });
            break;
        }
    }
    if std::env::var_os("ORBZ_DEBUG").is_some() {
        eprintln!("fx: foliage {} placed {} of {} (centre {:?}, ground {:?}, water {})", text(it, id, "FoliageFile"), blades.len(), count, centre, terrain_h(inner, centre.x, centre.y), inner.water.len());
    }
    let (t0, t1) = (num(it, id, "MinSwayTime", 3.0).max(0.5), num(it, id, "MaxSwayTime", 10.0).max(0.5));
    for (i, b) in blades.iter_mut().enumerate() {
        b.period = t0 + (t1 - t0).max(0.0) * rnd(seed, i as u64 + 977);
    }
    Some(Patch {
        tex,
        centre,
        reach: ox.max(oy) + max_h.max(max_w),
        blades,
        view_distance: num(it, id, "ViewDistance", 100.0),
        fade_out: num(it, id, "FadeOutRegion", 1.0).max(1.0),
        sway: if num(it, id, "SwayOn", 0.0) != 0.0 { 1.0 } else { 0.0 },
        sway_side: num(it, id, "SwayMagSide", 0.5),
        sway_front: num(it, id, "SwayMagFront", 0.5).clamp(0.0, 3.0),
        sway_sync: num(it, id, "SwaySync", 0.0) != 0.0,
        pulse: if num(it, id, "LightOn", 0.0) != 0.0 {
            let (lo, hi) = (num(it, id, "MinLuminance", 0.7).clamp(0.0, 1.5), num(it, id, "MaxLuminance", 1.0).clamp(0.0, 1.5));
            Some((lo.min(hi), lo.max(hi), num(it, id, "lightTime", 5.0).max(0.2), num(it, id, "LightSync", 0.0) != 0.0))
        } else {
            None
        },
        view_closest: num(it, id, "ViewClosest", 1.0).max(0.0),
        fade_in: num(it, id, "FadeInRegion", 10.0).max(0.0),
        flip_u: flip,
    })
}

fn terrain_h(inner: &SceneInner, x: f32, y: f32) -> Option<f32> {
    inner.terrain.as_ref().and_then(|(_, t)| t.terrain.height_at(x, y))
}

fn foliage_sprites(p: &Patch, cam: &Camera, now: u64, out: &mut Vec<Sprite>) {
    let eye = cam.xf.p;
    let (dx, dy) = (p.centre.x - eye.x, p.centre.y - eye.y);
    if ((dx * dx + dy * dy).sqrt() - p.reach).max(0.0) > p.view_distance {
        return;
    }
    let t = now as f32 / 1000.0;
    for b in &p.blades {
        let (bx, by) = (b.p.x - eye.x, b.p.y - eye.y);
        let d2 = bx * bx + by * by;
        if d2 > p.view_distance * p.view_distance {
            continue;
        }
        let d = d2.sqrt().max(0.01);
        if d < p.view_closest {
            continue;
        }
        // the blade turns to face the viewer around the vertical
        let right = v3(by / d, -bx / d, 0.0) * (b.w * 0.5);
        let phase = if p.sway_sync { 0.0 } else { b.phase };
        let wave = t * std::f32::consts::TAU / b.period + phase;
        let lean = right.norm() * (p.sway * p.sway_side * 0.5 * wave.sin());
        // sideways the tip swings across the picture; towards and away from the viewer it only looks shorter or longer
        let nod = 1.0 - p.sway * p.sway_front * 0.08 * (0.5 + 0.5 * (wave * 0.8 + 1.7).sin());
        let up = v3(0.0, 0.0, b.h * nod);
        let base = b.p;
        let mut alpha = ((p.view_distance - d) / p.fade_out).clamp(0.0, 1.0);
        if p.fade_in > 0.0 {
            alpha *= ((d - p.view_closest) / p.fade_in).clamp(0.0, 1.0);
        }
        if alpha <= 0.0 {
            continue;
        }
        let lum = match p.pulse {
            Some((lo, hi, time, sync)) => {
                let ph = if sync { 0.0 } else { b.phase * 1.3 };
                lo + (hi - lo) * (0.5 + 0.5 * (t * std::f32::consts::TAU / time + ph).sin())
            }
            None => 0.92,
        };
        let c = [base - right + up + lean, base - right, base + right, base + right + up + lean];
        out.push(Sprite {
            tex: p.tex.clone(),
            corners: c,
            rgb: [lum; 3],
            alpha,
            mode: if alpha >= 0.99 { Mode::Cutout } else { Mode::Alpha },
            uv: if b.flip && p.flip_u { [1.0, 0.0, 0.0, 1.0] } else { [0.0, 1.0, 0.0, 1.0] },
            no_fog: false,
        });
    }
}

// ------------------------------------------------------------------------------------------------ flares

fn sun_flare(it: &Interp, inner: &mut SceneInner, id: ObjId, cam: &Camera, out: &mut Vec<Sprite>) {
    if num(it, id, "Enable", 1.0) == 0.0 {
        return;
    }
    let Some(tex) = texture(it, inner, &text(it, id, "FlareBitmap")) else { return };
    let (az, el) = (num(it, id, "SunAzimuth", 0.0).to_radians(), num(it, id, "SunElevation", 45.0).to_radians());
    let dir = v3(az.sin() * el.cos(), az.cos() * el.cos(), el.sin());
    if el < 0.0 {
        return;
    }
    // as far away as the haze lets a light show through (added light fades out in fog): the flare is a sprite at that distance
    let dist = match inner.fog.as_ref() {
        Some(fg) => (fg.near + 0.163 * (fg.far - fg.near)).clamp(cam.near + 1.0, cam.far * 0.9),
        None => cam.far * 0.9,
    };
    let centre = cam.xf.p + dir * dist;
    let size = dist * 0.07 * num(it, id, "FlareSize", 1.0).clamp(0.2, 8.0);
    let rgb = colour(&text(it, id, "FlareColour"));
    // the original blends the corona over the sky at full strength where its picture is bright, so the setting is scaled up
    let k = (num(it, id, "Brightness", 0.5) * 2.0).clamp(0.4, 1.0);
    let (right, up) = (cam.xf.col(0), cam.xf.col(2));
    out.push(Sprite { tex, corners: corners(centre, right * size, up * size), rgb, alpha: k, mode: Mode::Additive, uv: [0.0, 1.0, 0.0, 1.0], no_fog: false });
}

/// The light a lamp adds to what is around it (`LightOn`): the datablock's colour, as strong as its `Brightness` says (the
/// missions use 50 and 200, which only means "full"), out to `radius` metres. None when it is off or out of sight.
fn lamp(it: &Interp, id: ObjId, cam: &Camera) -> Option<Lamp> {
    if dbnum(it, id, "Enable", 1.0) == 0.0 || dbnum(it, id, "LightOn", 0.0) == 0.0 {
        return None;
    }
    let r = dbnum(it, id, "radius", 0.0);
    if r < 0.5 {
        return None;
    }
    let p = get_xform(it, id).p;
    if (p - cam.xf.p).len() - r > cam.far {
        return None;
    }
    let strength = (dbnum(it, id, "Brightness", 1.0) / 20.0).clamp(0.05, 1.0) * 0.9;
    let c = colour(&dbtext(it, id, "Colour"));
    Some(Lamp { p, r, col: [c[0] * strength, c[1] * strength, c[2] * strength] })
}

/// The lamps of the last view that was collected.
pub fn lamps(it: &Interp) -> Vec<Lamp> {
    it.ext_get::<Fx>().map(|fx| fx.0.borrow().lamps.clone()).unwrap_or_default()
}

fn light_flare(it: &Interp, inner: &mut SceneInner, id: ObjId, cam: &Camera, out: &mut Vec<Sprite>) {
    if dbnum(it, id, "Enable", 1.0) == 0.0 || dbnum(it, id, "FlareOn", 1.0) == 0.0 {
        return;
    }
    let Some(tex) = texture(it, inner, &dbtext(it, id, "FlareBitmap")) else { return };
    let p = get_xform(it, id).p;
    let eye = cam.xf.p;
    let d = (p - eye).len();
    if d < 1.0 {
        return;
    }
    let (near_d, far_d) = (dbnum(it, id, "NearDistance", 1.0), dbnum(it, id, "FarDistance", 500.0).max(1.1));
    if d > far_d * 2.0 {
        return;
    }
    let t = ((d - near_d) / (far_d - near_d).max(1.0)).clamp(0.0, 1.0);
    let size = if dbnum(it, id, "ConstantSizeOn", 0.0) != 0.0 {
        dbnum(it, id, "ConstantSize", 1.0)
    } else {
        dbnum(it, id, "NearSize", 0.3) * (1.0 - t) + dbnum(it, id, "FarSize", 0.8) * t
    };
    // the sizes are screen sizes in the original: they grow with the distance so the glow stays a few pixels wide
    let world = (size * 3.0).max(d * 0.006 * size.max(0.3) * 4.0);
    let rgb = colour(&dbtext(it, id, "FlareColour"));
    let fade = (1.0 - ((d - far_d) / far_d).clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let (right, up) = (cam.xf.col(0), cam.xf.col(2));
    out.push(Sprite { tex, corners: corners(p, right * world, up * world), rgb, alpha: 0.9 * fade, mode: Mode::Additive, uv: [0.0, 1.0, 0.0, 1.0], no_fog: false });
}

// ------------------------------------------------------------------------------------------------ snow

fn snow(it: &Interp, inner: &mut SceneInner, id: ObjId, cam: &Camera, now: u64, streak: Option<Rc<Texture>>, out: &mut Vec<Sprite>) {
    // `type` 1 is the snow of the game's own datablock; type 0 (or a datablock that says so) is rain: fast thin streaks
    let kind = dbtext(it, id, "type");
    let rain = kind.trim() == "0" || kind.trim().eq_ignore_ascii_case("rain");
    if rain {
        return rain_drops(it, id, cam, now, streak, out);
    }
    let dml = dbtext(it, id, "materialList");
    let Some(tex) = dml_texture(it, inner, &dml) else { return };
    let amount = (num(it, id, "percentage", 1.0).clamp(0.0, 1.0) * num(it, id, "maxNumDrops", 1000.0)).min(900.0) as usize;
    let size = dbnum(it, id, "sizeX", 0.5).clamp(0.05, 3.0);
    let (v0, v1) = (num(it, id, "minVelocity", 1.0), num(it, id, "maxVelocity", 1.5).max(0.1));
    let rgb = colour(&text(it, id, "color1"));
    // a box round the camera that the flakes wrap through; they stay where they are in the world
    let (r, h) = (45.0f32, 30.0f32);
    let t = now as f32 / 1000.0;
    let eye = cam.xf.p;
    let (right, up) = (cam.xf.col(0), cam.xf.col(2));
    let seed = id as u64;
    // `offsetSpeed` is a steady wind: the whole fall drifts sideways by that many metres a second
    let drift = num(it, id, "offsetSpeed", 0.0).clamp(-5.0, 5.0) * t / (2.0 * r);
    for i in 0..amount as u64 {
        let (x0, y0, z0) = (rnd(seed, i * 3), rnd(seed, i * 3 + 1), rnd(seed, i * 3 + 2));
        let speed = (v0 + (v1 - v0) * rnd(seed, i + 99_991)) * 2.2;
        let sway = (t * 0.7 + z0 * 40.0).sin() * 0.6;
        let wrap = |v: f32, centre: f32, span: f32| ((v * span - centre).rem_euclid(span)) - span * 0.5 + centre;
        let x = wrap(x0 + drift, eye.x, 2.0 * r) + sway;
        let y = wrap(y0, eye.y, 2.0 * r);
        let z = (z0 * h - t * speed - (eye.z - h * 0.35)).rem_euclid(h) + (eye.z - h * 0.35);
        let p = v3(x, y, z);
        let d = (p - eye).len();
        if d < cam.near + 0.3 || d > r {
            continue;
        }
        let fade = (1.0 - d / r).clamp(0.0, 1.0).sqrt();
        // the picture holds the flake in 4 x 4 cells (all alike but for a slight turn); each flake uses one
        let cell = (rnd(seed, i + 7) * 16.0) as usize % 16;
        let (cx, cy) = ((cell % 4) as f32 * 0.25, (cell / 4) as f32 * 0.25);
        out.push(Sprite { tex: tex.clone(), corners: corners(p, right * size * 0.5, up * size * 0.5), rgb, alpha: 0.85 * fade, mode: Mode::Alpha, uv: [cx, cx + 0.25, cy, cy + 0.25], no_fog: false });
    }
}

/// Rain: the same box round the camera as the snow, but the drops fall fast and are drawn as streaks along their fall.
fn rain_drops(it: &Interp, id: ObjId, cam: &Camera, now: u64, streak: Option<Rc<Texture>>, out: &mut Vec<Sprite>) {
    let Some(tex) = streak else { return };
    let amount = (num(it, id, "percentage", 1.0).clamp(0.0, 1.0) * num(it, id, "maxNumDrops", 1000.0)).min(1200.0) as usize;
    let (v0, v1) = (num(it, id, "minVelocity", 1.0), num(it, id, "maxVelocity", 1.5).max(0.1));
    let rgb = {
        let c = colour(&text(it, id, "color1"));
        [c[0] * 0.8, c[1] * 0.85, c[2]]
    };
    let wind = num(it, id, "offsetSpeed", 0.0).clamp(-3.0, 3.0) * 0.15;
    let (r, h) = (40.0f32, 30.0f32);
    let t = now as f32 / 1000.0;
    let eye = cam.xf.p;
    let seed = id as u64 ^ 0x5eed;
    let fall = v3(wind, 0.0, -1.0).norm();
    for i in 0..amount as u64 {
        let (x0, y0, z0) = (rnd(seed, i * 3), rnd(seed, i * 3 + 1), rnd(seed, i * 3 + 2));
        let speed = (v0 + (v1 - v0) * rnd(seed, i + 99_991)) * 20.0;
        let wrap = |v: f32, centre: f32, span: f32| ((v * span - centre).rem_euclid(span)) - span * 0.5 + centre;
        let z = (z0 * h - t * speed - (eye.z - h * 0.35)).rem_euclid(h) + (eye.z - h * 0.35);
        let p = v3(wrap(x0, eye.x, 2.0 * r) + wind * (z - eye.z), wrap(y0, eye.y, 2.0 * r), z);
        let d = (p - eye).len();
        if d < cam.near + 0.5 || d > r {
            continue;
        }
        let len = 0.5 + speed * 0.02;
        let tail = p - fall * len;
        let side = fall.cross(eye - p).norm() * 0.025;
        if side.len() == 0.0 {
            continue;
        }
        out.push(Sprite { tex: tex.clone(), corners: [tail - side, p - side, p + side, tail + side], rgb, alpha: 0.6 * (1.0 - d / r).clamp(0.0, 1.0).sqrt(), mode: Mode::Alpha, uv: [0.0, 1.0, 0.0, 1.0], no_fog: false });
    }
}

/// Where drops or flakes land: each spot near the camera on the terrain has its own rhythm, and for a moment after each
/// landing shows a splash. Rain makes a flat ring that widens and fades; snow a small soft puff that rises and fades.
/// Both are drawn only where the terrain gives a ground and only close by, as that is all anyone sees.
fn splashes(it: &Interp, inner: &SceneInner, id: ObjId, cam: &Camera, now: u64, ring: Option<Rc<Texture>>, dot: Option<Rc<Texture>>, out: &mut Vec<Sprite>) {
    if num(it, id, "splashes", 1.0) == 0.0 {
        return;
    }
    let kind = dbtext(it, id, "type");
    let rain = kind.trim() == "0" || kind.trim().eq_ignore_ascii_case("rain");
    let Some(tex) = (if rain { ring } else { dot }) else { return };
    let amount = (num(it, id, "percentage", 1.0).clamp(0.0, 1.0) * num(it, id, "maxNumDrops", 1000.0) * if rain { 0.12 } else { 0.05 }).min(140.0) as u64;
    let eye = cam.xf.p;
    let reach = 26.0f32;
    let t = now as f32 / 1000.0;
    let seed = id as u64 ^ 0x5b1a;
    let wrap = |v: f32, centre: f32, span: f32| ((v * span - centre).rem_euclid(span)) - span * 0.5 + centre;
    let (right, up) = (cam.xf.col(0), cam.xf.col(2));
    let rgb = {
        let c = colour(&text(it, id, "color1"));
        if rain { [c[0] * 0.8, c[1] * 0.85, c[2]] } else { c }
    };
    let size = if rain { 0.55 } else { 0.35 };
    let life = if rain { 0.28f32 } else { 0.9 };
    for i in 0..amount {
        let (x, y) = (wrap(rnd(seed, i * 4), eye.x, 2.0 * reach), wrap(rnd(seed, i * 4 + 1), eye.y, 2.0 * reach));
        // the spot's rhythm: a splash every `period` seconds, lasting `life`
        let period = life + 0.2 + rnd(seed, i * 4 + 2) * if rain { 0.9 } else { 2.5 };
        let age = (t + rnd(seed, i * 4 + 3) * period).rem_euclid(period);
        if age > life {
            continue;
        }
        if (x - eye.x).hypot(y - eye.y) > reach {
            continue;
        }
        let Some(mut z) = terrain_h(inner, x, y) else { continue };
        // over water the drops land on its surface
        if let Some(w) = inner.water.iter().find(|w| x >= w.min.x && x <= w.max.x && y >= w.min.y && y <= w.max.y && z < w.max.z) {
            z = w.max.z;
        }
        let k = age / life;
        let p = v3(x, y, z + 0.06);
        let d = (p - eye).len();
        if d < cam.near + 0.5 {
            continue;
        }
        let fade = (1.0 - k) * (1.0 - d / (reach * 1.1)).clamp(0.0, 1.0);
        if rain {
            let r = size * (0.25 + 0.75 * k);
            out.push(Sprite { tex: tex.clone(), corners: [p + v3(-r, -r, 0.0), p + v3(r, -r, 0.0), p + v3(r, r, 0.0), p + v3(-r, r, 0.0)], rgb, alpha: 0.55 * fade, mode: Mode::Alpha, uv: [0.0, 1.0, 0.0, 1.0], no_fog: false });
        } else {
            let c = p + v3(0.0, 0.0, 0.1 + 0.25 * k);
            let r = size * (0.5 + 0.5 * k);
            out.push(Sprite { tex: tex.clone(), corners: corners(c, right * r, up * r), rgb, alpha: 0.5 * fade, mode: Mode::Alpha, uv: [0.0, 1.0, 0.0, 1.0], no_fog: false });
        }
    }
}

/// A ring with a soft edge, for the splash of a raindrop.
fn ring_texture() -> Rc<Texture> {
    let n = 32usize;
    let mut img = orbz_gfx::Image::new(n, n);
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = ((x as f32 + 0.5) / n as f32 * 2.0 - 1.0, (y as f32 + 0.5) / n as f32 * 2.0 - 1.0);
            let r = (dx * dx + dy * dy).sqrt();
            let a = (1.0 - ((r - 0.78).abs() / 0.17)).clamp(0.0, 1.0);
            img.set(x, y, [235, 240, 255, (a * 255.0) as u8]);
        }
    }
    Rc::new(Texture::new(img))
}

fn streak_texture() -> Rc<Texture> {
    let (w, h) = (4usize, 16usize);
    let mut img = orbz_gfx::Image::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let across = 1.0 - ((x as f32 + 0.5) / w as f32 * 2.0 - 1.0).abs();
            let along = (y as f32 + 0.5) / h as f32;
            img.set(x, y, [235, 240, 255, (across * along * along * 255.0) as u8]);
        }
    }
    Rc::new(Texture::new(img))
}

// ------------------------------------------------------------------------------------------------ lightning

/// The bolts of the storm that are alive now.
fn storm(it: &Interp, st: &mut Inner, inner: &SceneInner, id: ObjId, cam: &Camera, now: u64, out: &mut Vec<Sprite>) {
    // the host's clock, so that every player sees a strike at the same moment (`now` is this machine's)
    let wt = crate::net::world_time(it);
    let Some(dot) = st.dot.clone() else { return };
    let spm = num(it, id, "strikesPerMinute", 6.0).clamp(0.5, 600.0);
    let period = (60_000.0 / spm) as u64;
    const LIFE: u64 = 420;
    let period = period.max(LIFE + 100);
    let k = wt / period;
    let offset = (rnd(id as u64, k) * (period - LIFE) as f32) as u64;
    let start = k * period + offset;
    // strikes that scripts asked for (`strikeObject`, `strikeRandomPoint`) and warning flashes travel in a field of the storm
    let (forced, warns) = script_strikes(it, id);
    for (seq, t0, end) in forced {
        if wt >= t0 && wt < t0 + LIFE {
            let key = (1u64 << 40) + seq;
            let first = st.forced_seen.insert((id, key));
            let top = bolt_top(it, id, key, end);
            strike(it, st, id, cam, now, &dot, key, (wt - t0) as f32 / LIFE as f32, top, end, first, out);
        }
    }
    for t0 in warns {
        // three quick dim flashes, no bolt
        for (n, off) in [0u64, 280, 560].into_iter().enumerate() {
            if wt >= t0 + off && wt < t0 + off + 110 {
                let a = 0.22 * (1.0 - (wt - t0 - off) as f32 / 110.0) * (1.0 - n as f32 * 0.2);
                flash(cam, &dot, a, out);
            }
        }
    }
    if wt < start || wt >= start + LIFE {
        return;
    }
    let age = (wt - start) as f32 / LIFE as f32;
    let centre = get_xform(it, id).p;
    let sc = scale_of(it, id);
    let (ex, ey) = (centre.x + (rnd(id as u64, k * 7 + 1) - 0.5) * sc.x, centre.y + (rnd(id as u64, k * 7 + 2) - 0.5) * sc.y);
    let ground = inner.terrain.as_ref().and_then(|(_, t)| t.terrain.height_at(ex, ey)).unwrap_or(centre.z - sc.z * 0.5);
    let top = bolt_top(it, id, k, v3(ex, ey, ground));
    let mut end = v3(ex, ey, ground);
    // with a chance (`chanceToHitTarget`) the bolt goes for the nearest shape within `strikeRadius` of where it would have landed
    let radius = num(it, id, "strikeRadius", 20.0);
    if rnd(id as u64, k * 7 + 6) < num(it, id, "chanceToHitTarget", 0.0) {
        let mut best: Option<(f32, V3)> = None;
        for (oid, o) in it.objects.iter() {
            if o.datablock || !matches!(o.class.to_ascii_lowercase().as_str(), "staticshape" | "item" | "ball") {
                continue;
            }
            let p = get_xform(it, *oid).p;
            let d = ((p.x - ex).powi(2) + (p.y - ey).powi(2)).sqrt();
            if d <= radius && best.map_or(true, |(bd, _)| d < bd) {
                best = Some((d, p));
            }
        }
        if let Some((_, p)) = best {
            end = p;
        }
    }
    let first = st.strike_seen.get(&id) != Some(&k);
    if first {
        st.strike_seen.insert(id, k);
    }
    strike(it, st, id, cam, now, &dot, k, age, top, end, first, out);
}

/// Where a bolt that lands at `end` starts: near the cloud's top, somewhere within `boltStartRadius` of straight above.
fn bolt_top(it: &Interp, id: ObjId, k: u64, end: V3) -> V3 {
    let centre = get_xform(it, id).p;
    let sc = scale_of(it, id);
    let reach = num(it, id, "boltStartRadius", 20.0);
    v3(end.x + (rnd(id as u64, k * 7 + 3) - 0.5) * 2.0 * reach, end.y + (rnd(id as u64, k * 7 + 4) - 0.5) * 2.0 * reach, centre.z + sc.z.max(50.0) * 0.5)
}

/// The whole picture lights up for a moment.
fn flash(cam: &Camera, dot: &Rc<Texture>, a: f32, out: &mut Vec<Sprite>) {
    let d = cam.near + 0.1;
    let half = d * (cam.fov * 0.5).tan() * 3.0;
    let (right, up) = (cam.xf.col(0), cam.xf.col(2));
    let c = cam.xf.p + cam.xf.col(1) * d;
    out.push(Sprite { tex: dot.clone(), corners: corners(c, right * half, up * half), rgb: [0.85, 0.9, 1.0], alpha: a, mode: Mode::Additive, uv: [0.5, 0.5, 0.5, 0.5], no_fog: false });
}

/// One bolt in its life (`age` 0..1): the crack and the thunder the first time it is seen, the flash and the zig-zag line.
fn strike(it: &Interp, st: &mut Inner, id: ObjId, cam: &Camera, now: u64, dot: &Rc<Texture>, k: u64, age: f32, top: V3, end: V3, first: bool, out: &mut Vec<Sprite>) {
    // thunder follows the flash, later the farther away it was
    if first {
        if std::env::var_os("ORBZ_DEBUG").is_some() {
            eprintln!("fx: strike at {:?} from {:?}", end, top);
        }
        let delay = ((end - cam.xf.p).len() / 340.0 * 1000.0) as u64;
        st.thunder.push((now + delay.min(6000), end, (rnd(id as u64, k * 7 + 5) * 4.0) as usize));
        // the crack of the strike itself (a sound of the profile named in the datablock)
        st.thunder.push((now, end, usize::MAX));
    }
    // the flash: the whole picture lights up for a moment, more the nearer the strike
    if age < 0.5 {
        let near = (1.0 - (end - cam.xf.p).len() / 900.0).clamp(0.2, 1.0);
        flash(cam, dot, 0.55 * near * (1.0 - age * 2.0).powi(2), out);
    }
    let (c0, c1) = (colour(&text(it, id, "color")), colour(&text(it, id, "fadeColor")));
    let rgb = [c0[0] + (c1[0] - c0[0]) * age, c0[1] + (c1[1] - c0[1]) * age, c0[2] + (c1[2] - c0[2]) * age];
    let alpha = (1.0 - age).powf(1.5);
    let width = (num(it, id, "strikeWidth", 2.0) * 0.35).clamp(0.2, 3.0);
    // a zig-zag path from the cloud to the ground, thinner towards the end of each branch
    let segs = 16;
    let mut pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let f = i as f32 / segs as f32;
        let mut p = top + (end - top) * f;
        if i != 0 && i != segs {
            let jit = (top - end).len() * 0.035;
            p.x += (rnd(id as u64 ^ 0x55, k * 64 + i as u64) - 0.5) * jit;
            p.y += (rnd(id as u64 ^ 0x77, k * 64 + i as u64) - 0.5) * jit;
        }
        pts.push(p);
    }
    let eye = cam.xf.p;
    // the mission can ask for fogged bolts (`useFog`), as the originals do; a storm without the field has none
    let no_fog = num(it, id, "useFog", 0.0) == 0.0;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mid = (a + b) * 0.5;
        let side = (b - a).cross(eye - mid).norm() * (width * 0.5);
        if side.len() == 0.0 {
            continue;
        }
        // a hot core and a wide faint glow
        out.push(Sprite { tex: dot.clone(), corners: [a - side, b - side, b + side, a + side], rgb: [1.0; 3], alpha, mode: Mode::Additive, uv: [0.0, 1.0, 0.0, 1.0], no_fog });
        out.push(Sprite { tex: dot.clone(), corners: [a - side * 4.0, b - side * 4.0, b + side * 4.0, a + side * 4.0], rgb, alpha: alpha * 0.5, mode: Mode::Additive, uv: [0.0, 1.0, 0.0, 1.0], no_fog });
    }
}

fn dot_texture() -> Rc<Texture> {
    let n = 16usize;
    let mut img = orbz_gfx::Image::new(n, n);
    for y in 0..n {
        for x in 0..n {
            let dx = (x as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            // soft across the quad (the bolt runs along it), full along it
            let a = (1.0 - dx.abs()).clamp(0.0, 1.0).powf(0.8);
            img.set(x, y, [255, 255, 255, (a * 255.0) as u8]);
        }
    }
    Rc::new(Texture::new(img))
}

// ------------------------------------------------------------------------------------------------ frame

/// Everything the mission's effect objects want drawn for this view.
pub fn collect(it: &Interp, inner: &mut SceneInner, cam: &Camera) -> Vec<Sprite> {
    let fx = it.ext_get::<Fx>();
    let Some(fx) = fx else { return Vec::new() };
    let mut st = fx.0.borrow_mut();
    let now = it.sim_time;
    st.lamps.clear();
    if st.scanned_len != it.objects.len() {
        st.scanned_len = it.objects.len();
        st.objs = it.objects.iter().filter(|(_, o)| !o.datablock).filter_map(|(id, o)| kind_of(&o.class).map(|k| (*id, k))).collect();
        st.objs.sort_by_key(|(id, _)| *id);
        let alive: std::collections::HashSet<ObjId> = st.objs.iter().map(|(i, _)| *i).collect();
        st.foliage.retain(|id, _| alive.contains(id));
        st.strike_seen.retain(|id, _| alive.contains(id));
        st.forced_seen.retain(|(id, _)| alive.contains(id));
    }
    if st.objs.is_empty() {
        return Vec::new();
    }
    if st.dot.is_none() {
        st.dot = Some(dot_texture());
        st.streak = Some(streak_texture());
        st.ring = Some(ring_texture());
    }
    let mut out = Vec::new();
    let mut placed_now = 0;
    let list = st.objs.clone();
    for (id, kind) in list {
        if objs(it).0.borrow().hidden.contains(&id) {
            continue;
        }
        match kind {
            Kind::Foliage => {
                if num(it, id, "HideFoliage", 0.0) != 0.0 {
                    continue;
                }
                if !st.foliage.contains_key(&id) {
                    // the terrain and the textures may not be there yet: look again in half a second
                    if st.retry_at.get(&id).map_or(false, |t| now < *t) {
                        continue;
                    }
                    // a mission can have dozens of replicators: place a few per frame rather than all in the first one
                    if placed_now >= 3 {
                        continue;
                    }
                    placed_now += 1;
                    match place(it, inner, id) {
                        Some(p) => {
                            st.foliage.insert(id, Some(Rc::new(p)));
                        }
                        None => {
                            st.retry_at.insert(id, now + 500);
                            continue;
                        }
                    }
                }
                if let Some(Some(p)) = st.foliage.get(&id).cloned() {
                    foliage_sprites(&p, cam, now, &mut out);
                }
            }
            Kind::SunLight => sun_flare(it, inner, id, cam, &mut out),
            Kind::Light => {
                if let Some(l) = lamp(it, id, cam) {
                    st.lamps.push(l);
                }
                light_flare(it, inner, id, cam, &mut out)
            }
            Kind::Snow => {
                let (streak, ring, dot) = (st.streak.clone(), st.ring.clone(), st.dot.clone());
                splashes(it, inner, id, cam, now, ring, dot, &mut out);
                snow(it, inner, id, cam, now, streak, &mut out)
            }
            Kind::Storm => storm(it, &mut st, inner, id, cam, now, &mut out),
        }
    }
    // thunder that has had time to arrive
    let due: Vec<(u64, V3, usize)> = st.thunder.iter().filter(|(t, _, _)| *t <= now).cloned().collect();
    st.thunder.retain(|(t, _, _)| *t > now);
    drop(st);
    for (_, p, n) in due {
        let name = if n == usize::MAX { "LightningHitSound".to_string() } else { format!("thunderCrash{}", n % 4 + 1) };
        crate::audio::play_here(it, &Value::from(name.as_str()), Some([p.x, p.y, p.z]));
    }
    out
}

/// Submit the sprites to the batch (they must outlive it).
pub fn draw<'a>(b: &mut Batch<'a>, sprites: &'a [Sprite]) {
    const UV: [(f32, f32); 4] = [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0)];
    for s in sprites {
        let centre = (s.corners[0] + s.corners[2]) * 0.5;
        let r = (s.corners[0] - centre).len();
        if !b.sphere_visible(centre, r) {
            continue;
        }
        let k = (s.alpha.clamp(0.0, 1.0) * 255.0) as u8;
        if k == 0 {
            continue;
        }
        let mut l = [s.rgb[0].clamp(0.0, 1.0), s.rgb[1].clamp(0.0, 1.0), s.rgb[2].clamp(0.0, 1.0)];
        if let (true, Some(fg)) = (s.no_fog && s.mode == Mode::Additive, b.fog) {
            // added light fades out in the haze: brighten it by what the haze will take away
            let t = ((b.to_view(centre).y - fg.near) / (fg.far - fg.near).max(1.0)).clamp(0.0, 1.0);
            let gain = 1.0 / (1.0 - (1.0 - (1.0 - t) * (1.0 - t))).max(0.08);
            for c in &mut l {
                *c *= gain;
            }
        }
        let v = std::array::from_fn(|i| vert(s.corners[i], s.uv[0] + UV[i].0 * (s.uv[1] - s.uv[0]), s.uv[2] + UV[i].1 * (s.uv[3] - s.uv[2]), l));
        b.quad(
            s.tex.as_ref(),
            v,
            match s.mode {
                Mode::Cutout => Blend::Cutout,
                Mode::Alpha => Blend::AlphaK(k),
                Mode::Additive => Blend::AdditiveK(k),
            },
        );
    }
}

pub fn install(it: &mut Interp) {
    it.ext_insert(Rc::new(Fx(RefCell::new(Inner::default()))));
    // the storm's script methods: they only write what happened into a field of the storm, which every client gets with the
    // object, so that a bolt a script asks for is seen by everyone at the host's time
    it.register_method("Lightning", "strikeRandomPoint", |it, this, _| {
        let seq = next_seq(it, this);
        let centre = get_xform(it, this).p;
        let sc = scale_of(it, this);
        let (x, y) = (centre.x + (rnd(this as u64 ^ 0x51, seq) - 0.5) * sc.x, centre.y + (rnd(this as u64 ^ 0x52, seq) - 0.5) * sc.y);
        let z = crate::scene::scene(it).0.borrow().terrain.as_ref().and_then(|(_, t)| t.terrain.height_at(x, y)).unwrap_or(centre.z - sc.z * 0.5);
        add_script_strike(it, this, format!("S,{seq},{},{x},{y},{z}", crate::net::world_time(it)));
        Value::empty()
    });
    it.register_method("Lightning", "strikeObject", |it, this, a| {
        let Some(target) = a.first().and_then(|v| it.find_object(v)) else { return Value::empty() };
        let p = get_xform(it, target).p;
        let seq = next_seq(it, this);
        add_script_strike(it, this, format!("S,{seq},{},{},{},{}", crate::net::world_time(it), p.x, p.y, p.z));
        Value::empty()
    });
    it.register_method("Lightning", "warningFlashes", |it, this, _| {
        let seq = next_seq(it, this);
        add_script_strike(it, this, format!("W,{seq},{}", crate::net::world_time(it)));
        Value::empty()
    });
}

fn next_seq(it: &mut Interp, id: ObjId) -> u64 {
    let n = it.get_field(id, "_seq").as_string().trim().parse::<u64>().unwrap_or(0) + 1;
    it.set_field(id, "_seq", n.to_string().as_str());
    n
}

/// Adds an entry to the storm's list of what scripts asked for (the last few seconds' worth are kept).
fn add_script_strike(it: &mut Interp, id: ObjId, entry: String) {
    let wt = crate::net::world_time(it);
    let old = it.get_field(id, "_strikes").as_string();
    let mut keep: Vec<&str> = old
        .split(';')
        .filter(|e| {
            let t: u64 = e.split(',').nth(2).and_then(|t| t.parse().ok()).unwrap_or(0);
            !e.is_empty() && t + 5000 > wt
        })
        .collect();
    keep.push(&entry);
    let from = keep.len().saturating_sub(12);
    let joined = keep[from..].join(";");
    it.set_field(id, "_strikes", joined.as_str());
}

/// What scripts asked of the storm: bolts (sequence number, host time, where they land) and the host times of warning flashes.
fn script_strikes(it: &Interp, id: ObjId) -> (Vec<(u64, u64, V3)>, Vec<u64>) {
    let (mut bolts, mut warns) = (Vec::new(), Vec::new());
    for e in text(it, id, "_strikes").split(';') {
        let f: Vec<&str> = e.split(',').collect();
        match f.as_slice() {
            ["S", seq, t, x, y, z] => {
                if let (Ok(seq), Ok(t), Ok(x), Ok(y), Ok(z)) = (seq.parse(), t.parse(), x.parse::<f32>(), y.parse::<f32>(), z.parse::<f32>()) {
                    bolts.push((seq, t, v3(x, y, z)));
                }
            }
            ["W", _, t] => {
                if let Ok(t) = t.parse() {
                    warns.push(t);
                }
            }
            _ => {}
        }
    }
    (bolts, warns)
}

/// How many effect objects the mission has: for tests.
#[cfg(test)]
pub fn count(it: &Interp) -> usize {
    it.ext_get::<Fx>().map(|f| f.0.borrow().objs.len()).unwrap_or(0)
}

/// Blades placed by the replicator `id` (None while it cannot be placed): for tests.
#[cfg(test)]
pub fn blades(it: &Interp, id: ObjId) -> Option<Vec<(V3, f32, f32)>> {
    let fx = it.ext_get::<Fx>()?;
    let st = fx.0.borrow();
    let p = st.foliage.get(&id)?.clone()?;
    Some(p.blades.iter().map(|b| (b.p, b.w, b.h)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbz_gfx::Image;

    fn world(tag: &str) -> Interp {
        let base = std::env::temp_dir().join(format!("orbz_fx_{}_{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("fps/data/fx")).unwrap();
        std::fs::create_dir_all(base.join("common/lighting")).unwrap();
        let png = |p: &str, w: usize, h: usize, c: [u8; 4]| std::fs::write(base.join(p), orbz_gfx::png::encode(&Image::filled(w, h, c))).unwrap();
        png("fps/data/fx/grass.png", 8, 16, [0, 200, 0, 255]);
        png("fps/data/fx/flake.png", 16, 16, [255, 255, 255, 255]);
        png("common/lighting/corona.png", 8, 8, [255, 255, 255, 255]);
        std::fs::write(base.join("fps/data/fx/flake.dml"), "flake\r\n").unwrap();
        let mut it = Interp::new();
        crate::install(&mut it);
        it.add_root(base);
        // a flat terrain at height 0
        let n = orbz_world::terrain::BLOCK * orbz_world::terrain::BLOCK;
        let mut d = vec![3u8];
        d.extend(std::iter::repeat(0u8).take(n * 3));
        for _ in 0..8 {
            d.push(0);
        }
        let terrain = orbz_world::terrain::Terrain::parse(&d, v3(-256.0, -256.0, 0.0), 2.0).unwrap();
        crate::scene::scene(&it).0.borrow_mut().terrain = Some((ObjId::from(9998u32), crate::scene::TerrainEntry { terrain, mats: Vec::new() }));
        it.eval_str("datablock PrecipitationData(Snow) { materialList = \"fps/data/fx/flake.dml\"; sizeX = 0.5; };");
        it
    }

    fn cam_at(p: V3, look: V3) -> Camera {
        Camera { xf: Xform::look_at(p, look), fov: 90f32.to_radians(), near: 0.3, far: 1000.0 }
    }

    fn sprites(it: &Interp, cam: &Camera) -> Vec<Sprite> {
        let sc = crate::scene::scene(it);
        let mut inner = sc.0.borrow_mut();
        collect(it, &mut inner, cam)
    }

    const GRASS: &str = "new fxFoliageReplicator(G) { position = \"10 20 0\"; Seed = \"1376312589\"; FoliageFile = \"fps/data/fx/grass.png\"; FoliageCount = \"80\"; FoliageRetries = \"50\"; InnerRadiusX = \"10\"; InnerRadiusY = \"10\"; OuterRadiusX = \"30\"; OuterRadiusY = \"20\"; MinWidth = \"1\"; MaxWidth = \"2\"; MinHeight = \"3\"; MaxHeight = \"5\"; FixAspectRatio = \"0\"; AllowOnTerrain = \"1\"; ViewDistance = \"200\"; FadeOutRegion = \"1\"; };";

    #[test]
    fn foliage_stands_in_its_ring_on_the_ground_and_always_in_the_same_places() {
        let mut it = world("ring");
        it.eval_str(GRASS);
        let g = it.find_object_str("G").unwrap();
        let cam = cam_at(v3(10.0, -20.0, 5.0), v3(10.0, 20.0, 2.0));
        let a = sprites(&it, &cam);
        assert!(!a.is_empty());
        let b1 = blades(&it, g).expect("placed");
        assert_eq!(b1.len(), 80, "the whole count fits on open ground");
        for (p, w, h) in &b1 {
            let (dx, dy) = (p.x - 10.0, p.y - 20.0);
            assert!((dx / 30.0).powi(2) + (dy / 20.0).powi(2) <= 1.0001, "inside the outer ellipse: {p:?}");
            assert!((dx / 10.0).powi(2) + (dy / 10.0).powi(2) >= 0.9999, "outside the inner one: {p:?}");
            assert!(p.z.abs() < 1e-3, "on the ground");
            assert!((1.0..=2.0).contains(w) && (3.0..=5.0).contains(h));
        }
        // the same mission gives the same blades on another machine (the seed decides)
        let mut it2 = world("ring2");
        it2.eval_str(GRASS);
        let g2 = it2.find_object_str("G").unwrap();
        sprites(&it2, &cam);
        assert_eq!(blades(&it2, g2).unwrap().iter().map(|b| (b.0.x, b.0.y)).collect::<Vec<_>>(), b1.iter().map(|b| (b.0.x, b.0.y)).collect::<Vec<_>>());
        // a blade faces the camera and stands on its foot
        for s in &a {
            assert!(s.corners[0].z > s.corners[1].z && (s.corners[1].z - s.corners[2].z).abs() < 1e-3);
            assert_eq!(s.mode, Mode::Cutout);
        }
    }

    #[test]
    fn foliage_respects_its_switches_and_its_view_distance() {
        let mut it = world("sw");
        it.eval_str(&GRASS.replace("AllowOnTerrain = \"1\"", "AllowOnTerrain = \"0\""));
        let cam = cam_at(v3(10.0, -20.0, 5.0), v3(10.0, 20.0, 2.0));
        assert!(sprites(&it, &cam).is_empty(), "weeds that need water do not grow on dry land");
        let g = it.find_object_str("G").unwrap();
        assert_eq!(blades(&it, g).map(|b| b.len()), Some(0));
        let mut it = world("hide");
        it.eval_str(&GRASS.replace("FoliageCount", "HideFoliage = \"1\"; FoliageCount"));
        assert!(sprites(&it, &cam_at(v3(10.0, -20.0, 5.0), v3(10.0, 20.0, 2.0))).is_empty());
        let mut it = world("far");
        it.eval_str(GRASS);
        assert!(sprites(&it, &cam_at(v3(900.0, 900.0, 5.0), v3(10.0, 20.0, 2.0))).is_empty(), "beyond ViewDistance nothing is drawn");
        assert!(!sprites(&it, &cam_at(v3(10.0, -20.0, 5.0), v3(10.0, 20.0, 2.0))).is_empty());
    }

    #[test]
    fn foliage_pulses_nods_and_fades_in_near_the_camera_as_the_mission_says() {
        let cam = cam_at(v3(10.0, -20.0, 5.0), v3(10.0, 20.0, 2.0));
        // the missions' own settings: no pulse (LightOn 0), a nod of 1, nearer than ViewClosest nothing, a fade-in over 10 m
        let mut it = world("ext");
        it.eval_str(&GRASS.replace("FoliageCount", "SwayOn = \"1\"; SwayMagFront = \"1\"; MinSwayTime = \"3\"; MaxSwayTime = \"10\"; ViewClosest = \"20\"; FadeInRegion = \"10\"; MinLuminance = \"0.5\"; MaxLuminance = \"1\"; lightTime = \"4\"; FoliageCount"));
        let a = sprites(&it, &cam);
        assert!(!a.is_empty());
        assert!(a.iter().all(|s| s.rgb == [0.92; 3]), "no pulse while LightOn is 0");
        // everything drawn is at least ViewClosest away, and the first 10 m after it are see-through
        for s in &a {
            let base = (s.corners[1] + s.corners[2]) * 0.5;
            let d = (base.x - cam.xf.p.x).hypot(base.y - cam.xf.p.y);
            assert!(d >= 19.9, "nothing nearer than ViewClosest: {d}");
            if d < 29.0 {
                assert!(s.alpha < 1.0 && s.alpha >= (d - 20.0) / 10.0 - 0.02 && s.alpha <= (d - 20.0) / 10.0 + 0.02, "fading in: {d} {}", s.alpha);
            }
        }
        // the nod changes a blade's height with time
        let h0: Vec<f32> = a.iter().take(5).map(|s| s.corners[0].z - s.corners[1].z).collect();
        it.advance_time(it.sim_time + 1300);
        let h1: Vec<f32> = sprites(&it, &cam).iter().take(5).map(|s| s.corners[0].z - s.corners[1].z).collect();
        assert!(h0.iter().zip(&h1).any(|(x, y)| (x - y).abs() > 0.01), "{h0:?} {h1:?}");
        assert!(h0.iter().chain(&h1).all(|h| *h > 0.0));
        // with the light pulse on, blades vary between the two luminances, in step when synchronised
        let mut it = world("pulse");
        it.eval_str(&GRASS.replace("FoliageCount", "LightOn = \"1\"; LightSync = \"0\"; MinLuminance = \"0.5\"; MaxLuminance = \"1\"; lightTime = \"4\"; FoliageCount"));
        let lums: Vec<f32> = sprites(&it, &cam).iter().map(|s| s.rgb[0]).collect();
        assert!(lums.iter().all(|l| *l >= 0.499 && *l <= 1.001));
        assert!(lums.iter().cloned().fold(f32::MAX, f32::min) < 0.8 && lums.iter().cloned().fold(0.0, f32::max) > 0.8, "blades differ");
        let mut it = world("pulse2");
        it.eval_str(&GRASS.replace("FoliageCount", "LightOn = \"1\"; LightSync = \"1\"; MinLuminance = \"0.5\"; MaxLuminance = \"1\"; lightTime = \"4\"; FoliageCount"));
        let lums: Vec<f32> = sprites(&it, &cam).iter().map(|s| s.rgb[0]).collect();
        assert!(lums.windows(2).all(|w| (w[0] - w[1]).abs() < 1e-4), "in step");
    }

    #[test]
    fn snow_falls_round_the_camera_and_never_more_than_asked() {
        let mut it = world("snow");
        it.eval_str("new Precipitation() { dataBlock = Snow; splashes = \"0\"; percentage = \"0.5\"; maxNumDrops = \"400\"; minVelocity = \"1\"; maxVelocity = \"2\"; color1 = \"1 1 1 1\"; };");
        let cam = cam_at(v3(0.0, 0.0, 20.0), v3(0.0, 50.0, 20.0));
        let a = sprites(&it, &cam);
        assert!(!a.is_empty() && a.len() <= 200, "{} flakes", a.len());
        for s in &a {
            let c = (s.corners[0] + s.corners[2]) * 0.5;
            assert!((c - cam.xf.p).len() <= 45.5, "close to the camera");
            assert_eq!(s.mode, Mode::Alpha);
            assert!(s.uv[1] - s.uv[0] < 0.26, "one cell of the flake sheet");
        }
        // later the flakes are lower
        it.advance_time(it.sim_time + 1000);
        let b = sprites(&it, &cam);
        let mean = |v: &Vec<Sprite>| v.iter().map(|s| s.corners[0].z).sum::<f32>() / v.len() as f32;
        assert!(!b.is_empty());
        assert!((mean(&a) - mean(&b)).abs() < 8.0, "the flakes wrap round the box rather than leaving it");
        assert_ne!(a[0].corners[0].z, b[0].corners[0].z, "and they move");
    }

    #[test]
    fn the_sun_flare_is_in_the_direction_of_the_sun_and_only_while_it_is_up() {
        let mut it = world("sun");
        it.eval_str("new fxSunLight(S) { SunAzimuth = \"90\"; SunElevation = \"30\"; FlareBitmap = \"common/lighting/corona\"; FlareColour = \"1 0.75 0.25 1\"; Brightness = \"0.45\"; FlareSize = \"2\"; };");
        let cam = cam_at(v3(0.0, 0.0, 10.0), v3(100.0, 0.0, 50.0));
        let a = sprites(&it, &cam);
        assert_eq!(a.len(), 1);
        let c = (a[0].corners[0] + a[0].corners[2]) * 0.5 - cam.xf.p;
        let dir = c.norm();
        assert!((dir - v3(0.866, 0.0, 0.5)).len() < 0.01, "east and 30 degrees up: {dir:?}");
        assert_eq!(a[0].mode, Mode::Additive);
        it.eval_str("S.SunElevation = \"-5\";");
        assert!(sprites(&it, &cam).is_empty(), "below the horizon there is no sun");
        it.eval_str("S.SunElevation = \"30\"; S.Enable = \"0\";");
        assert!(sprites(&it, &cam).is_empty(), "switched off");
    }

    #[test]
    fn a_lamp_flare_takes_its_look_from_its_datablock() {
        let mut it = world("lamp");
        it.eval_str("datablock fxLightData(Lamp) { Enable = \"1\"; FlareOn = \"1\"; FlareBitmap = \"common/lighting/corona\"; FlareColour = \"5 5 5 1\"; NearSize = \"0.3\"; FarSize = \"0.8\"; NearDistance = \"1\"; FarDistance = \"500\"; };\nnew fxLightDB(L) { dataBlock = Lamp; position = \"0 50 10\"; };");
        let a = sprites(&it, &cam_at(v3(0.0, 0.0, 10.0), v3(0.0, 50.0, 10.0)));
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].rgb, [1.0, 1.0, 1.0], "a colour over 1 is just full white");
        let c = (a[0].corners[0] + a[0].corners[2]) * 0.5;
        assert!((c - v3(0.0, 50.0, 10.0)).len() < 1e-3);
        it.eval_str("Lamp.FlareOn = \"0\";");
        assert!(sprites(&it, &cam_at(v3(0.0, 0.0, 10.0), v3(0.0, 50.0, 10.0))).is_empty());
    }

    #[test]
    fn a_lamp_that_is_on_lights_its_surroundings_and_one_that_is_off_does_not() {
        let mut it = world("lampon");
        it.eval_str("new fxLight(A) { position = \"0 50 10\"; Enable = \"1\"; LightOn = \"1\"; radius = \"30\"; Brightness = \"200\"; Colour = \"1 0.5 0 1\"; FlareOn = \"0\"; };\nnew fxLight(B) { position = \"5 50 10\"; Enable = \"1\"; LightOn = \"0\"; radius = \"30\"; Brightness = \"200\"; FlareOn = \"0\"; };");
        let cam = cam_at(v3(0.0, 0.0, 10.0), v3(0.0, 50.0, 10.0));
        sprites(&it, &cam);
        let l = lamps(&it);
        assert_eq!(l.len(), 1, "only the lamp that is on");
        assert_eq!(l[0].r, 30.0);
        assert!((l[0].p - v3(0.0, 50.0, 10.0)).len() < 1e-3);
        assert!(l[0].col[0] > 0.8 && (l[0].col[1] - l[0].col[0] * 0.5).abs() < 1e-3 && l[0].col[2] == 0.0, "the colour is the lamp's: {:?}", l[0].col);
        it.eval_str("B.LightOn = \"1\"; A.Enable = \"0\";");
        sprites(&it, &cam);
        assert_eq!(lamps(&it).len(), 1, "switching one off and the other on");
        it.eval_str("B.radius = \"0\";");
        sprites(&it, &cam);
        assert!(lamps(&it).is_empty(), "a lamp without reach adds nothing");
        // a weak lamp is dim, not off
        it.eval_str("B.radius = \"10\"; B.Brightness = \"1\";");
        sprites(&it, &cam);
        let weak = lamps(&it);
        assert!(weak.len() == 1 && weak[0].col[0] > 0.0 && weak[0].col[0] < 0.2);
    }

    #[test]
    fn a_storm_strikes_now_and_then_from_the_cloud_to_the_ground_and_thunder_follows() {
        let mut it = world("storm");
        it.eval_str("new Lightning(St) { position = \"0 0 200\"; scale = \"400 400 300\"; strikesPerMinute = \"60\"; strikeWidth = \"2\"; boltStartRadius = \"20\"; color = \"1 1 0.6 0.8\"; fadeColor = \"0.2 0.2 0.1 1\"; };");
        let cam = cam_at(v3(0.0, -500.0, 100.0), v3(0.0, 0.0, 100.0));
        let (mut lit, mut dark) = (0, 0);
        let mut first: Option<Vec<[V3; 4]>> = None;
        for i in 0..200u64 {
            it.advance_time(10_000 + i * 50);
            let a = sprites(&it, &cam);
            if a.is_empty() {
                dark += 1;
            } else {
                lit += 1;
                assert!(a.iter().all(|s| s.mode == Mode::Additive), "bolts and flashes are light");
                let bolt: Vec<&Sprite> = a.iter().filter(|s| s.no_fog).collect();
                assert!(!bolt.is_empty(), "a storm without `useFog` has bolts that the haze does not take away");
                let top = bolt.iter().map(|s| s.corners.iter().map(|c| c.z).fold(f32::MIN, f32::max)).fold(f32::MIN, f32::max);
                let bottom = bolt.iter().map(|s| s.corners.iter().map(|c| c.z).fold(f32::MAX, f32::min)).fold(f32::MAX, f32::min);
                assert!(top > 300.0 && bottom < 5.0, "from the top of the storm box to the ground: {top} {bottom}");
                first.get_or_insert_with(|| a.iter().map(|s| s.corners).collect());
            }
        }
        // a strike every second and each lives about 0.4 s: about 40% of the frames show one
        assert!(lit > 40 && dark > 40, "lit {lit}, dark {dark}");
        assert!(first.is_some());
        // the same moment gives the same bolt (it comes from the clock and the object, nothing else)
        let mk = || {
            let mut w = world("storm_same");
            w.eval_str("new Lightning(St) { position = \"0 0 200\"; scale = \"400 400 300\"; strikesPerMinute = \"60\"; strikeWidth = \"2\"; boltStartRadius = \"20\"; color = \"1 1 0.6 0.8\"; fadeColor = \"0.2 0.2 0.1 1\"; };");
            w
        };
        let corners_at = |w: &mut Interp, t: u64| {
            w.advance_time(t);
            sprites(w, &cam).iter().map(|s| s.corners).collect::<Vec<_>>()
        };
        let (mut w1, mut w2) = (mk(), mk());
        for t in [10_000u64, 10_100, 10_200, 11_000, 11_200] {
            let (a, b) = (corners_at(&mut w1, t), corners_at(&mut w2, t));
            assert_eq!(a, b, "at {t}");
        }
        // thunder is queued behind each flash, later the farther the strike
        let pending = it.ext_get::<Fx>().unwrap().0.borrow().thunder.len();
        assert!(pending <= 3, "thunder that is due is played and dropped: {pending} waiting");
    }

    const STORM: &str = "new Lightning(St) { position = \"0 0 200\"; scale = \"400 400 300\"; strikesPerMinute = \"60\"; strikeWidth = \"2\"; boltStartRadius = \"20\"; chanceToHitTarget = \"%CHANCE%\"; strikeRadius = \"%RADIUS%\"; color = \"1 1 0.6 0.8\"; fadeColor = \"0.2 0.2 0.1 1\"; %EXTRA% };";

    /// The sprites of the first frame, found by stepping the clock, in which a strike is alive and young.
    fn first_strike(it: &mut Interp, cam: &Camera, age: std::ops::Range<u64>) -> Vec<Sprite> {
        for t in (10_000..20_000u64).step_by(10) {
            it.advance_time(t);
            let a = sprites(it, cam);
            if !a.is_empty() {
                let _ = &age;
                return a;
            }
        }
        panic!("no strike in ten seconds");
    }

    #[test]
    fn a_strike_may_go_for_a_shape_near_where_it_would_have_landed() {
        let cam = cam_at(v3(0.0, -500.0, 100.0), v3(0.0, 0.0, 100.0));
        // find where the unaimed bolt lands, then put a shape beside it
        let mut it = world("aim0");
        it.eval_str(&STORM.replace("%CHANCE%", "0").replace("%RADIUS%", "20").replace("%EXTRA%", ""));
        let plain = first_strike(&mut it, &cam, 0..1);
        let foot = |a: &Vec<Sprite>| a.iter().filter(|s| s.no_fog).flat_map(|s| s.corners.iter().cloned()).fold(v3(0.0, 0.0, 1e9), |m, c| if c.z < m.z { c } else { m });
        let land = foot(&plain);
        let mut it = world("aim1");
        it.eval_str(&STORM.replace("%CHANCE%", "1").replace("%RADIUS%", "20").replace("%EXTRA%", ""));
        it.eval_str(&format!("new StaticShape(T) {{ position = \"{} {} {}\"; }};", land.x + 10.0, land.y, 40.0));
        let aimed = first_strike(&mut it, &cam, 0..1);
        let end = foot(&aimed);
        assert!((end - v3(land.x + 10.0, land.y, 40.0)).len() < 4.0, "the bolt ends on the shape: {end:?} not near {land:?}");
        // out of reach it lands where it would have
        let mut it = world("aim2");
        it.eval_str(&STORM.replace("%CHANCE%", "1").replace("%RADIUS%", "5").replace("%EXTRA%", ""));
        it.eval_str(&format!("new StaticShape(T) {{ position = \"{} {} {}\"; }};", land.x + 10.0, land.y, 40.0));
        let far = first_strike(&mut it, &cam, 0..1);
        assert!((foot(&far) - land).len() < 4.0);
    }

    #[test]
    fn a_strike_lights_the_whole_picture_for_a_moment_and_fog_is_the_missions_choice() {
        let cam = cam_at(v3(0.0, -500.0, 100.0), v3(0.0, 0.0, 100.0));
        let mut it = world("flash");
        it.eval_str(&STORM.replace("%CHANCE%", "0").replace("%RADIUS%", "20").replace("%EXTRA%", "useFog = \"1\";"));
        let a = first_strike(&mut it, &cam, 0..1);
        let flash: Vec<&Sprite> = a.iter().filter(|s| (s.corners[0] - cam.xf.p).len() < 2.0).collect();
        assert_eq!(flash.len(), 1, "one sheet of light in front of the camera");
        assert!(flash[0].alpha > 0.05);
        assert!(a.iter().filter(|s| (s.corners[0] - cam.xf.p).len() >= 2.0).all(|s| !s.no_fog), "a storm with `useFog` has fogged bolts");
        // and the sheet is gone before the bolt is
        let mut gone = false;
        for dt in (0..420).step_by(10) {
            it.advance_time(it.sim_time + 10);
            let _ = dt;
            let b = sprites(&it, &cam);
            if !b.is_empty() && b.iter().all(|s| (s.corners[0] - cam.xf.p).len() >= 2.0) {
                gone = true;
            }
        }
        assert!(gone);
    }

    #[test]
    fn scripts_can_ask_a_storm_for_a_bolt_at_an_object_at_a_random_point_or_a_warning() {
        let mut it = world("forced");
        // one natural strike every two minutes: what is seen in the first seconds is the script's
        it.eval_str("new Lightning(St) { position = \"0 0 200\"; scale = \"400 400 300\"; strikesPerMinute = \"0.5\"; strikeWidth = \"2\"; boltStartRadius = \"20\"; color = \"1 1 0.6 0.8\"; fadeColor = \"0.2 0.2 0.1 1\"; };\nnew StaticShape(T) { position = \"30 40 5\"; };");
        let cam = cam_at(v3(0.0, -300.0, 100.0), v3(0.0, 0.0, 100.0));
        it.advance_time(20_000);
        assert!(sprites(&it, &cam).is_empty(), "quiet");
        it.eval_str("St.strikeObject(T);");
        it.advance_time(20_100);
        let a = sprites(&it, &cam);
        let bolt: Vec<&Sprite> = a.iter().filter(|s| s.no_fog).collect();
        assert!(!bolt.is_empty(), "the bolt the script asked for");
        let low = bolt.iter().flat_map(|s| s.corners.iter()).min_by(|p, q| p.z.partial_cmp(&q.z).unwrap()).unwrap();
        assert!((low.z - 5.0).abs() < 3.0 && (low.x - 30.0).abs() < 10.0 && (low.y - 40.0).abs() < 10.0, "it lands on the object: {low:?}");
        it.advance_time(21_500);
        assert!(sprites(&it, &cam).is_empty(), "and is over after a moment");
        // a random point lands inside the storm's box on the ground
        it.eval_str("St.strikeRandomPoint();");
        it.advance_time(21_600);
        let b = sprites(&it, &cam);
        let low = b.iter().filter(|s| s.no_fog).flat_map(|s| s.corners.iter()).min_by(|p, q| p.z.partial_cmp(&q.z).unwrap()).unwrap();
        assert!(low.x.abs() < 230.0 && low.y.abs() < 230.0 && low.z < 3.0, "{low:?}");
        // a warning is flashes and no bolt
        it.advance_time(30_000);
        it.eval_str("St.warningFlashes();");
        it.advance_time(30_040);
        let w = sprites(&it, &cam);
        assert!(!w.is_empty() && w.iter().all(|s| !s.no_fog), "a flash and nothing else: {}", w.len());
        it.advance_time(30_200);
        assert!(sprites(&it, &cam).is_empty(), "between the flashes it is dark");
        it.advance_time(30_300);
        assert!(!sprites(&it, &cam).is_empty(), "the second flash");
        // it replicates as a field of the object, so a client sees what the host's script asked for
        assert!(it.get_field(it.find_object_str("St").unwrap(), "_strikes").as_string().contains("W,"));
    }

    #[test]
    fn rain_splashes_where_it_lands_and_snow_puffs_and_the_wind_moves_the_snow() {
        let mut it = world("splash");
        it.eval_str("datablock PrecipitationData(Rain) { type = \"0\"; };\nnew Precipitation(R) { dataBlock = Rain; percentage = \"1\"; maxNumDrops = \"1000\"; minVelocity = \"1\"; maxVelocity = \"1.5\"; color1 = \"1 1 1 1\"; };");
        let cam = cam_at(v3(0.0, 0.0, 3.0), v3(0.0, 30.0, 0.0));
        let all = sprites(&it, &cam);
        let flat: Vec<&Sprite> = all.iter().filter(|s| s.corners.iter().all(|c| (c.z - 0.06).abs() < 1e-3)).collect();
        assert!(flat.len() > 5 && flat.len() <= 140, "{} splashes on the ground", flat.len());
        for s in &flat {
            assert_eq!(s.mode, Mode::Alpha);
            let w = (s.corners[0] - s.corners[2]).len();
            assert!(w > 0.1 && w < 2.0, "a splash is a hand's width, not a pool: {w}");
        }
        // the splashes come and go: later it is another set
        it.advance_time(it.sim_time + 500);
        let later: Vec<Sprite> = sprites(&it, &cam).into_iter().filter(|s| s.corners.iter().all(|c| (c.z - 0.06).abs() < 1e-3)).collect();
        let key = |s: &Sprite| ((s.corners[0].x * 100.0) as i32, (s.corners[0].y * 100.0) as i32);
        let set: std::collections::HashSet<_> = flat.iter().map(|s| key(s)).collect();
        assert!(later.iter().any(|s| !set.contains(&key(s))), "new splashes appear");
        assert!(later.iter().any(|s| flat.iter().all(|f| key(f) != key(s))) && !later.is_empty());
        it.eval_str("R.splashes = \"0\";");
        assert!(sprites(&it, &cam).iter().all(|s| !s.corners.iter().all(|c| (c.z - 0.06).abs() < 1e-3)), "switched off");
        // over a pool they land on its surface
        it.eval_str("R.splashes = \"1\";");
        {
            let sc = crate::scene::scene(&it);
            sc.0.borrow_mut().water.push(crate::scene::WaterSurface { id: Default::default(), min: v3(-100.0, -100.0, -5.0), max: v3(100.0, 100.0, 1.5), texture: None, opacity: 0.9, flow_angle: 0.0, flow_rate: 0.1, wave: 0.0, shore: None, env_over: None, env_intensity: 0.5, depth_gradient: false, min_alpha: 0.1, max_alpha: 0.9, shore_depth: 25.0, body: None });
        }
        let on_water = sprites(&it, &cam).iter().filter(|s| s.corners.iter().all(|c| (c.z - 1.56).abs() < 1e-3)).count();
        assert!(on_water > 5, "ripples at the water level: {on_water}");
        // snow: puffs that face the camera, and wind moves the fall sideways
        let mut it = world("splash2");
        it.eval_str("new Precipitation(S) { dataBlock = Snow; percentage = \"1\"; maxNumDrops = \"600\"; minVelocity = \"1\"; maxVelocity = \"1.5\"; color1 = \"1 1 1 1\"; offsetSpeed = \"0\"; };");
        let cam = cam_at(v3(0.0, 0.0, 3.0), v3(0.0, 30.0, 3.0));
        let calm = sprites(&it, &cam);
        it.eval_str("S.offsetSpeed = \"2\";");
        it.advance_time(it.sim_time + 4000);
        let t4 = sprites(&it, &cam);
        it.eval_str("S.offsetSpeed = \"0\";");
        let t4_calm = sprites(&it, &cam);
        let mx = |v: &Vec<Sprite>| v.iter().map(|s| s.corners[0].x).sum::<f32>() / v.len() as f32;
        assert!(!calm.is_empty() && !t4.is_empty() && !t4_calm.is_empty());
        assert!(t4.len() > 0 && t4_calm.len() > 0);
        let first = |v: &Vec<Sprite>| v.iter().find(|s| s.uv[1] - s.uv[0] < 0.26).map(|s| s.corners[0]).unwrap();
        // the same flake with and without the wind has drifted 2 m/s for 4 s (modulo the box)
        let dx = (first(&t4).x - first(&t4_calm).x).rem_euclid(90.0);
        assert!((dx - 8.0).abs() < 0.5 || (dx - 8.0 - 0.0).abs() < 0.5, "drift {dx}");
    }

    #[test]
    fn rain_is_streaks_along_the_fall_and_the_games_snow_is_still_snow() {
        let mut it = world("rain");
        it.eval_str("datablock PrecipitationData(Rain) { type = \"0\"; };\nnew Precipitation() { dataBlock = Rain; splashes = \"0\"; percentage = \"1\"; maxNumDrops = \"300\"; minVelocity = \"1\"; maxVelocity = \"1.5\"; color1 = \"1 1 1 1\"; };");
        let cam = cam_at(v3(0.0, 0.0, 20.0), v3(0.0, 50.0, 20.0));
        let a = sprites(&it, &cam);
        assert!(!a.is_empty() && a.len() <= 300);
        for s in &a {
            let (tail, head) = ((s.corners[0] + s.corners[3]) * 0.5, (s.corners[1] + s.corners[2]) * 0.5);
            assert!(tail.z > head.z, "a drop is a streak with its bright end low");
            assert!((tail - head).len() > 0.4 && (s.corners[0] - s.corners[3]).len() < 0.1, "long and thin");
        }
        it.advance_time(it.sim_time + 100);
        let b = sprites(&it, &cam);
        // rain falls much faster than snow: in 0.1 s a drop has moved a few metres
        let (za, zb) = (a[0].corners[1].z, b[0].corners[1].z);
        assert!((za - zb).abs() > 1.0, "{za} {zb}");
    }
}
