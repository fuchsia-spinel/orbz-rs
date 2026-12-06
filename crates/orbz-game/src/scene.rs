//! The 3D scene: built from the mission objects in the shared object table and drawn into the
//! game view control.

use crate::conn;
use crate::objs::*;
use orbz_gfx::{decode, Image, Rect, Surface};
use orbz_world::dif::Dif;
use orbz_world::dts::{self, Dts, ShapeTri};
use orbz_world::interior::*;
use orbz_world::math::*;
use orbz_world::raster::*;
use orbz_world::sky::{CloudLayer, SkyBox};
use orbz_world::terrain::{Light, Terrain, TerrainShader};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use torquescript::{Interp, ObjId, Value};

pub struct TerrainEntry {
    pub terrain: Terrain,
    pub mats: Vec<Rc<Texture>>,
}

thread_local! {
    /// seconds spent in: [building the world batch, hardware render + readback, copy into the frame]
    static PROF: std::cell::Cell<[f64; 3]> = const { std::cell::Cell::new([0.0; 3]) };
}

/// Takes (and resets) the seconds spent in the stages of the 3D view since the last call.
pub fn prof_take() -> [f64; 3] {
    PROF.with(|p| p.replace([0.0; 3]))
}

fn prof_add(i: usize, s: f64) {
    PROF.with(|p| {
        let mut v = p.get();
        v[i] += s;
        p.set(v);
    });
}

#[derive(Default)]
pub struct SceneInner {
    pub terrain: Option<(ObjId, TerrainEntry)>,
    pub interiors: HashMap<ObjId, InteriorInstance>,
    pub sky: Option<(ObjId, SkyBox)>,
    pub fog: Option<Fog>,
    pub light: Option<Light>,
    /// what the baked shadows were computed for: (interior count, terrain id)
    pub shadow_sig: Option<(usize, u64)>,
    /// the bake of the shadows, when it is spread over several frames
    shadow_job: Option<ShadowJob>,
    /// `prepare`: whether the last pass finished, and the object count it saw
    prep_done: bool,
    prep_len: usize,
    /// the terrain the hardware renderer was last warmed up for (once per mission)
    warm_key: Option<u64>,
    /// warm-up frames drawn for that mission so far, and the turn (degrees) the one being drawn looks at
    warm_stage: u32,
    warm_yaw: f32,
    /// textures already handed to the graphics card by the warm-up
    warm_tex: usize,
    pub meshes: HashMap<String, Option<Rc<InteriorMesh>>>,
    pub textures: HashMap<String, Option<Rc<Texture>>>,
    pub renderer: Option<Renderer>,
    /// hardware renderer, when one could be created (the software rasterizer is the fallback)
    pub gpu: Option<Box<dyn GpuBackend>>,
    pub gpu_pixels: Vec<u8>,
    /// software rasterizer only: the 3D view is drawn at this fraction of the screen size (and scaled up)
    /// when the frame is too slow; follows the measured raster time
    pub scale: f32,
    pub raster_ms: f32,
    /// hardware renderer: consecutive frames that were too slow / had room to spare (the picture size changes only after a run)
    pub slow_run: u32,
    pub fast_run: u32,
    pub missing: Vec<String>,
    pub visible_distance: f32,
    pub last_draw: HashMap<ObjId, u64>,
    pub wake_pending: Vec<ObjId>,
    pub shapes: HashMap<String, Option<Rc<ShapeMesh>>>,
    /// shapes posed by an animation: (file, sequence, phase step) -> mesh
    pub posed: HashMap<String, HashMap<(usize, u32), Rc<ShapeMesh>>>,
    /// what each object draws, found from its datablock once (checked against the datablock's name every frame)
    prop_cache: HashMap<ObjId, Rc<PropEntry>>,
    /// camera and screen rectangle of the last 3D view (the name HUD projects with them)
    pub last_view: Option<(Camera, Rect)>,
    pub water: Vec<WaterSurface>,
    /// collision geometry of `TSStatic` shapes (their `Collision-N` detail), in world space
    pub statics: HashMap<ObjId, StaticCollider>,
    /// the course targets in `statics` that are triggers, not obstacles (the teleportals): the ball does not bounce off their hull,
    /// it only scores a touch when it runs into the outside of it (see `ball::hull_touch`)
    pub triggers: std::collections::HashSet<ObjId>,
    col_shapes: HashMap<String, Rc<Vec<ShapeTri>>>,
}

/// A static shape's collision triangles in world space.
pub struct StaticCollider {
    pub tris: Vec<([V3; 3], V3)>,
    pub center: V3,
    pub radius: f32,
    /// a course target (star, power-up): the ball bounces off it, the camera does not
    pub target: bool,
}

/// A `WaterBlock`'s visible surface.
pub struct WaterSurface {
    pub id: ObjId,
    pub min: V3,
    pub max: V3,
    pub texture: Option<Rc<Texture>>,
    pub opacity: f32,
    pub flow_angle: f32,
    pub flow_rate: f32,
    pub wave: f32,
    /// foam texture drawn over the shallows
    pub shore: Option<Rc<Texture>>,
    /// the sky as the surface reflects it (`envMapOverTexture`) and how strongly
    pub env_over: Option<Rc<Texture>>,
    pub env_intensity: f32,
    /// `DepthGradient`: the surface is `min_alpha` where the water is shallow and `max_alpha` from `shore_depth` metres down
    pub depth_gradient: bool,
    pub min_alpha: f32,
    pub max_alpha: f32,
    pub shore_depth: f32,
    /// the body of the water as one colour (the surface texture, the shore texture and the sky mixed the way the
    /// original looks), used when the surface texture is flat; `None` keeps the texture and the reflection layer
    pub body: Option<Rc<Texture>>,
}

pub struct ShapeMesh {
    pub tris: Vec<ShapeTri>,
    /// the parsed shape, for posing its animations
    pub dts: Option<Rc<Dts>>,
    pub textures: Vec<Option<Rc<Texture>>>,
    /// per material: 0 opaque, 1 translucent (texture alpha), 2 additive
    pub blend: Vec<u8>,
    pub radius: f32,
    /// largest distance of any vertex from the shape origin
    pub extent: f32,
    /// coarser versions of the same shape, finest first, with the error each one adds; empty when the shape has one level
    pub levels: Vec<ShapeLevel>,
    /// the opaque triangles as meshes the hardware renderer keeps, built on the first draw
    parts: std::cell::OnceCell<ShapeParts>,
}

/// A shape's coarser level of detail.
pub struct ShapeLevel {
    /// the most this level strays from the finest one, in shape units
    pub error: f32,
    pub mesh: Rc<ShapeMesh>,
}

/// Which level of detail a shape is drawn with: `tolerance` is the error in pixels the player accepts (`$pref::TS::screenError`:
/// 16 low, 9 medium, 2 high); zero or less turns level of detail off, so every shape is drawn at its finest.
pub const DEFAULT_SCREEN_ERROR: f32 = 2.0;

/// The screen-error setting from the console variable: unset means the original's default, zero or less means off.
pub fn screen_error_pref(it: &Interp) -> f32 {
    let v = it.get_global("pref::TS::screenError");
    let s = v.as_string();
    if s.trim().is_empty() {
        return DEFAULT_SCREEN_ERROR;
    }
    let f = v.as_num() as f32;
    if f.is_finite() { f.clamp(0.0, 256.0) } else { DEFAULT_SCREEN_ERROR }
}

/// The view's horizontal field of view in degrees when the player has not set one (`$pref::Player::defaultFov`'s default).
pub const DEFAULT_FOV: f32 = 90.0;
/// The narrowest and widest field of view drawn, whatever a script asks for. The zoom is 45, the Quality option 75 to 110.
pub const MIN_FOV: f32 = 20.0;
pub const MAX_FOV: f32 = 140.0;

fn clamp_fov(deg: f64) -> f32 {
    let f = deg as f32;
    if f.is_finite() && f > 0.0 { f.clamp(MIN_FOV, MAX_FOV) } else { DEFAULT_FOV }
}

/// The field of view to draw the 3D view with, in degrees: `$cameraFov`, which `setDefaultFov` and `setFov` (the zoom) set
/// and which also scales the mouse. Unset, zero or junk means the original's 90.
pub fn fov_pref(it: &Interp) -> f32 {
    let v = it.get_global("cameraFov");
    if v.as_string().trim().is_empty() {
        return DEFAULT_FOV;
    }
    clamp_fov(v.as_num())
}

/// A shape's triangles split for drawing: the opaque ones (a material's triangles with full alpha) as retained meshes in
/// object space, and the indices of the rest (translucent, additive, partly visible), which are drawn one by one.
struct ShapeParts {
    /// (material, blend, mesh); material -1 is the fallback texture; the blend is `Opaque` or `AdditiveK`
    groups: Vec<(i32, Blend, std::sync::Arc<StaticMesh>)>,
    rest: Vec<u32>,
}

impl ShapeMesh {
    pub fn new(tris: Vec<ShapeTri>, dts: Option<Rc<Dts>>, textures: Vec<Option<Rc<Texture>>>, blend: Vec<u8>, radius: f32, extent: f32) -> ShapeMesh {
        ShapeMesh { tris, dts, textures, blend, radius, extent, levels: Vec::new(), parts: std::cell::OnceCell::new() }
    }

    pub fn with_levels(mut self, levels: Vec<ShapeLevel>) -> ShapeMesh {
        self.levels = levels;
        self
    }

    /// The version of this shape to draw `dist` metres from the eye at `scale` times its size, on a screen `focal` pixels
    /// from the eye: the coarsest level whose worst error still shows as no more than `tolerance` pixels. `tolerance` of
    /// zero or less (level of detail off) always gives the finest.
    pub fn pick(&self, dist: f32, scale: f32, focal: f32, tolerance: f32) -> &ShapeMesh {
        if tolerance <= 0.0 || self.levels.is_empty() {
            return self;
        }
        let px_per_unit = scale.abs() * focal / dist.max(0.05);
        for l in self.levels.iter().rev() {
            if l.error * px_per_unit <= tolerance {
                return &l.mesh;
            }
        }
        self
    }

    fn texture_of(&self, material: i32) -> Option<&Texture> {
        match self.textures.get(material.max(0) as usize) {
            Some(Some(tx)) if material >= 0 => Some(tx.as_ref()),
            _ => None,
        }
    }

    fn parts(&self) -> &ShapeParts {
        self.parts.get_or_init(|| {
            // (material, 0 = opaque or the additive strength 1..=255)
            let mut groups: std::collections::BTreeMap<(i32, u8), Vec<Vertex>> = Default::default();
            let mut rest = Vec::new();
            for (i, t) in self.tris.iter().enumerate() {
                let mode = self.blend.get(t.material.max(0) as usize).copied().unwrap_or(0);
                let kind = match mode {
                    0 if t.alpha >= 0.99 => 0u8,
                    2 if t.alpha * 255.0 >= 1.0 => (t.alpha.min(1.0) * 255.0) as u8,
                    _ => {
                        rest.push(i as u32);
                        continue;
                    }
                };
                let material = if self.texture_of(t.material).is_some() { t.material } else { -1 };
                let g = groups.entry((material, kind)).or_default();
                for k in 0..3 {
                    // the vertex normal travels in the light slot of an object-space mesh
                    g.push(vert(t.p[k], t.uv[k].0, t.uv[k].1, [t.n[k].x, t.n[k].y, t.n[k].z]));
                }
            }
            ShapeParts { groups: groups.into_iter().map(|((m, k), v)| (m, if k == 0 { Blend::Opaque } else { Blend::AdditiveK(k) }, StaticMesh::new(v))).collect(), rest }
        })
    }
}

pub struct Scene(pub RefCell<SceneInner>);

pub fn scene(it: &Interp) -> Rc<Scene> {
    it.ext_get::<Scene>().expect("orbz-game not installed")
}

fn load_texture(it: &Interp, inner: &mut SceneInner, dir: &str, name: &str) -> Option<Rc<Texture>> {
    let key = format!("{}/{}", dir, name).to_ascii_lowercase();
    if let Some(t) = inner.textures.get(&key) {
        return t.clone();
    }
    let mut found = None;
    for ext in ["", ".png", ".jpg", ".jpeg", ".bmp"] {
        if let Some(p) = it.find_file(&format!("{}/{}{}", dir, name, ext)) {
            if let Ok(bytes) = std::fs::read(&p) {
                match decode(&bytes) {
                    Ok(img) => {
                        found = Some(Rc::new(Texture::new(img)));
                        break;
                    }
                    Err(e) => {
                        if std::env::var_os("ORBZ_DEBUG").is_some() {
                            eprintln!("scene: cannot decode {}: {}", p.display(), e);
                        }
                    }
                }
            }
        }
    }
    if found.is_none() {
        inner.missing.push(format!("texture {}/{}", dir, name));
    }
    inner.textures.insert(key, found.clone());
    found
}

/// Reads the textures of the particle and splash datablocks now rather than when the first dust cloud, trail or splash
/// appears (the first shot used to pay for the file read and decode). True when all are loaded or `deadline` has not passed.
fn preload_effect_textures(it: &Interp, deadline: std::time::Instant) -> bool {
    let mut paths: Vec<String> = Vec::new();
    let mut ids: Vec<ObjId> = it.objects.iter().filter(|(_, o)| o.datablock).map(|(id, _)| *id).collect();
    ids.sort_unstable();
    for id in ids {
        let Some(o) = it.objects.get(&id) else { continue };
        let class = o.class.to_ascii_lowercase();
        if !(class.contains("particle") || class.contains("splash")) {
            continue;
        }
        for field in ["textureName", "texture"] {
            let t = it.get_field(id, field).as_string();
            if !t.trim().is_empty() {
                paths.push(t.trim().to_string());
            }
        }
    }
    for p in paths {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        // already cached ones return at once
        texture_by_path(it, &p);
    }
    true
}

/// Like [`texture_by_path`] for code that already holds the scene (the extension may be given or left off).
pub(crate) fn load_texture_path(it: &Interp, inner: &mut SceneInner, path: &str) -> Option<Rc<Texture>> {
    let path = path.trim().trim_start_matches('/');
    let (dir, name) = path.rsplit_once('/').map(|(d, n)| (d.to_string(), n.to_string())).unwrap_or((String::new(), path.to_string()));
    load_texture(it, inner, &dir, &name)
}

/// A texture by its path without extension (`fps/data/textures/particles/dust1`).
pub fn texture_by_path(it: &Interp, path: &str) -> Option<Rc<Texture>> {
    let sc = scene(it);
    let mut inner = sc.0.borrow_mut();
    let (dir, name) = path.rsplit_once('/').map(|(d, n)| (d.to_string(), n.to_string())).unwrap_or((String::new(), path.to_string()));
    load_texture(it, &mut inner, &dir, &name)
}

fn parse_color(s: &str) -> [f32; 3] {
    let f = floats(s);
    [*f.first().unwrap_or(&1.0), *f.get(1).unwrap_or(&1.0), *f.get(2).unwrap_or(&1.0)]
}

/// The coarser levels of `dts` in `pose` that are worth drawing: measured, and with fewer triangles than the level before.
fn build_levels(dts: &Dts, pose: &dts::Pose, finest: usize, textures: &[Option<Rc<Texture>>], blend: &[u8], radius: f32, extent: f32) -> Vec<ShapeLevel> {
    let mut out: Vec<ShapeLevel> = Vec::new();
    let (mut tris_before, mut err_before) = (finest, 0.0f32);
    for (error, od) in dts.visible_levels().into_iter().skip(1) {
        if error < 0.0 {
            continue;
        }
        let tris = dts.triangles_level(pose, od);
        if tris.is_empty() || tris.len() >= tris_before {
            continue;
        }
        // a coarser level is never trusted to be closer than the finer one before it
        let error = error.max(err_before);
        tris_before = tris.len();
        err_before = error;
        out.push(ShapeLevel { error, mesh: Rc::new(ShapeMesh::new(tris, None, textures.to_vec(), blend.to_vec(), radius, extent)) });
    }
    out
}

fn load_shape(it: &Interp, inner: &mut SceneInner, file: &str) -> Option<Rc<ShapeMesh>> {
    let key = file.to_ascii_lowercase();
    if let Some(s) = inner.shapes.get(&key) {
        return s.clone();
    }
    let dir = file.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
    let parsed = it.find_file(file).and_then(|p| std::fs::read(p).ok()).and_then(|b| Dts::parse(&b).map_err(|e| eprintln!("shape {}: {}", file, e)).ok());
    let out = parsed.map(|d| {
        let textures: Vec<Option<Rc<Texture>>> = d.materials.iter().map(|m| load_texture(it, inner, &dir, m)).collect();
        let tris = d.triangles();
        let extent = tris.iter().flat_map(|t| t.p.iter()).map(|p| p.len()).fold(0.0f32, f32::max);
        let radius = d.radius;
        if std::env::var("ORBZ_DEBUG_MAT").is_ok() {
            eprintln!("shape {} materials {:?} flags {:?}", file, d.materials, d.material_flags);
        }
        let blend: Vec<u8> = d.material_flags.iter().map(|f| if f & 8 != 0 { 2 } else if f & 4 != 0 { 1 } else { 0 }).collect();
        let levels = build_levels(&d, &d.default_pose(), tris.len(), &textures, &blend, radius, extent);
        Rc::new(ShapeMesh::new(tris, Some(Rc::new(d)), textures, blend, radius, extent).with_levels(levels))
    });
    if out.is_none() {
        inner.missing.push(format!("shape {}", file));
    }
    inner.shapes.insert(key, out.clone());
    out
}

/// The shape with its `base.*` materials replaced by `<skin>.*` (Torque's skin naming); materials the
/// skin does not cover keep the base texture.
fn skinned(it: &Interp, inner: &mut SceneInner, file: &str, sh: &Rc<ShapeMesh>, skin: &str) -> Rc<ShapeMesh> {
    let key = format!("{}#{}", file, skin).to_ascii_lowercase();
    if let Some(Some(s)) = inner.shapes.get(&key) {
        return s.clone();
    }
    let Some(dts) = sh.dts.as_ref() else { return sh.clone() };
    let dir = file.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
    let textures: Vec<Option<Rc<Texture>>> = dts
        .materials
        .iter()
        .enumerate()
        .map(|(i, m)| match m.get(..5) {
            Some(p) if p.eq_ignore_ascii_case("base.") => load_texture(it, inner, &dir, &format!("{}.{}", skin, &m[5..])).or_else(|| sh.textures.get(i).cloned().flatten()),
            _ => sh.textures.get(i).cloned().flatten(),
        })
        .collect();
    let levels = sh.levels.iter().map(|l| ShapeLevel { error: l.error, mesh: Rc::new(ShapeMesh::new(l.mesh.tris.clone(), None, textures.clone(), sh.blend.clone(), sh.radius, sh.extent)) }).collect();
    let out = Rc::new(ShapeMesh::new(sh.tris.clone(), sh.dts.clone(), textures, sh.blend.clone(), sh.radius, sh.extent).with_levels(levels));
    inner.shapes.insert(key, Some(out.clone()));
    out
}

/// Phase steps per animation cycle: poses are cached per step, which is finer than a frame.
const POSE_STEPS: u32 = 128;

/// The shape in the pose its looping `thread` has reached `ms` after the object appeared. Poses are
/// built once per step and kept.
fn animated(inner: &mut SceneInner, sh: &Rc<ShapeMesh>, file: &str, thread: &str, ms: u64) -> Rc<ShapeMesh> {
    let Some(dts) = sh.dts.as_ref() else { return sh.clone() };
    let Some(seq) = dts.find_sequence(thread) else { return sh.clone() };
    let q = &dts.sequences[seq];
    if q.duration <= 0.0 || q.num_keyframes <= 1 {
        return sh.clone();
    }
    let phase = ms as f32 / 1000.0 / q.duration;
    let phase = if q.cyclic() { phase - phase.floor() } else { phase.min(1.0) };
    let step = ((phase * POSE_STEPS as f32) as u32).min(POSE_STEPS);
    let key = (seq, step);
    // looked up by the file's name as it comes (no allocation per object per frame); the names of one shape differ at most in case
    if let Some(m) = inner.posed.get(file).and_then(|p| p.get(&key)) {
        return m.clone();
    }
    let pose = dts.pose(seq, step as f32 / POSE_STEPS as f32);
    let tris = dts.triangles_posed(&pose);
    let levels = build_levels(dts, &pose, tris.len(), &sh.textures, &sh.blend, sh.radius, sh.extent);
    let m = Rc::new(ShapeMesh::new(tris, None, sh.textures.clone(), sh.blend.clone(), sh.radius, sh.extent).with_levels(levels));
    inner.posed.entry(file.to_string()).or_default().insert(key, m.clone());
    m
}

/// What an object draws: the shape file and ambient thread its datablock names.
struct PropEntry {
    /// the object's `dataBlock` (or a static's `shapeName`) as it was when this was worked out
    sig: String,
    file: String,
    thread: String,
    /// the shape, once it has loaded
    base: Option<Rc<ShapeMesh>>,
    /// when this was worked out (sim time); objects that draw nothing are looked at again only every half second
    at: u64,
}

/// Bring the scene in line with the mission objects.
pub fn sync(it: &Interp) {
    sync_until(it, None);
}

/// Builds what the mission's objects need (terrain, interiors, sky, hulls) and bakes the sun's shadows, a few milliseconds per call:
/// the scene used to be built all at once on the first frame that drew it, a stall of several hundred milliseconds. Returns true
/// when everything is built. Called every frame while the mission loads, it finishes behind the loading screen.
pub fn prepare(it: &Interp, budget: std::time::Duration) -> bool {
    let n = it.objects.len();
    {
        // nothing to do until objects have been added since the last complete build
        let sc = scene(it);
        let inner = sc.0.borrow();
        if inner.prep_done && inner.prep_len == n {
            return true;
        }
    }
    let deadline = std::time::Instant::now() + budget;
    let done = sync_until(it, Some(deadline)) && preload_effect_textures(it, deadline);
    let sc = scene(it);
    let mut inner = sc.0.borrow_mut();
    inner.prep_done = done;
    inner.prep_len = n;
    done
}

fn sync_until(it: &Interp, deadline: Option<std::time::Instant>) -> bool {
    let over = || deadline.map(|d| std::time::Instant::now() >= d).unwrap_or(false);
    let sc = scene(it);
    let mut inner = sc.0.borrow_mut();
    // drop what no longer exists
    inner.interiors.retain(|id, _| it.objects.contains_key(id));
    inner.water.retain(|w| it.objects.contains_key(&w.id));
    inner.statics.retain(|id, _| it.objects.contains_key(id));
    inner.triggers.retain(|id| it.objects.contains_key(id));
    inner.prop_cache.retain(|id, _| it.objects.contains_key(id));
    if let Some((id, _)) = &inner.terrain {
        if !it.objects.contains_key(id) {
            inner.terrain = None;
        }
    }
    if let Some((id, _)) = &inner.sky {
        if !it.objects.contains_key(id) {
            inner.sky = None;
            inner.fog = None;
        }
    }
    let mut ids: Vec<ObjId> = it.objects.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        let Some(o) = it.objects.get(&id) else { continue };
        if o.datablock {
            continue;
        }
        let class = o.class.to_ascii_lowercase();
        let new = match class.as_str() {
            "terrainblock" => inner.terrain.as_ref().map(|t| t.0 != id).unwrap_or(true),
            "interiorinstance" => !inner.interiors.contains_key(&id),
            "sky" => inner.sky.as_ref().map(|s| s.0 != id).unwrap_or(true),
            "waterblock" => !inner.water.iter().any(|w| w.id == id),
            "tsstatic" | "coursetarget" => !inner.statics.contains_key(&id),
            "sun" => inner.light.is_none(),
            _ => false,
        };
        if new && over() {
            return false;
        }
        match class.as_str() {
            "terrainblock" if inner.terrain.as_ref().map(|t| t.0 != id).unwrap_or(true) => {
                let file = it.get_field(id, "terrainFile").as_string();
                let Some(path) = it.find_file(&file) else {
                    inner.missing.push(format!("terrain {}", file));
                    continue;
                };
                let origin = parse_v3(&it.get_field(id, "position").as_string());
                let sq = it.get_field(id, "squareSize").as_num() as f32;
                let Ok(bytes) = std::fs::read(&path) else { continue };
                match Terrain::parse(&bytes, origin, if sq > 0.0 { sq } else { 8.0 }) {
                    Ok(t) => {
                        let mut mats = Vec::new();
                        for m in &t.material_names {
                            let tex = load_texture(it, &mut inner, "", m).unwrap_or_else(|| Rc::new(Texture::solid([255, 0, 255, 255])));
                            mats.push(tex);
                        }
                        inner.terrain = Some((id, TerrainEntry { terrain: t, mats }));
                    }
                    Err(e) => inner.missing.push(format!("terrain {}: {}", file, e)),
                }
            }
            "interiorinstance" if !inner.interiors.contains_key(&id) => {
                let file = it.get_field(id, "interiorFile").as_string();
                let mesh = match inner.meshes.get(&file.to_ascii_lowercase()) {
                    Some(m) => m.clone(),
                    None => {
                        let m = it.find_file(&file).and_then(|p| std::fs::read(p).ok()).and_then(|b| Dif::parse(&b).ok()).and_then(|d| InteriorMesh::from_dif(&d)).map(Rc::new);
                        if m.is_none() {
                            inner.missing.push(format!("interior {}", file));
                        }
                        inner.meshes.insert(file.to_ascii_lowercase(), m.clone());
                        m
                    }
                };
                let Some(mesh) = mesh else { continue };
                let dir = file.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
                let textures: Vec<Option<Rc<Texture>>> = mesh
                    .materials
                    .iter()
                    .map(|m| if is_hidden_material(m) { None } else { load_texture(it, &mut inner, &dir, m.rsplit('/').next().unwrap_or(m)) })
                    .collect();
                inner.interiors.insert(id, InteriorInstance::new(mesh, textures, get_xform(it, id), scale_of(it, id)));
            }
            "sky" if inner.sky.as_ref().map(|s| s.0 != id).unwrap_or(true) => {
                let dml = it.get_field(id, "materialList").as_string();
                let Some(p) = it.find_file(&dml) else {
                    inner.missing.push(format!("sky {}", dml));
                    continue;
                };
                let dir = dml.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
                let names: Vec<String> = std::fs::read_to_string(p).unwrap_or_default().lines().map(|l| l.trim().trim_end_matches('\r').to_string()).filter(|l| !l.is_empty()).collect();
                let mut faces: Vec<Rc<Texture>> = Vec::new();
                for i in 0..6 {
                    let t = names.get(i).and_then(|n| load_texture(it, &mut inner, &dir, n)).unwrap_or_else(|| Rc::new(Texture::solid([128, 160, 255, 255])));
                    faces.push(t);
                }
                let col = parse_color(&it.get_field(id, "SkySolidColor").as_string());
                let fc = parse_color(&it.get_field(id, "fogColor").as_string());
                let vis = it.get_field(id, "visibleDistance").as_num() as f32;
                let fd = it.get_field(id, "fogDistance").as_num() as f32;
                inner.visible_distance = if vis > 0.0 { vis } else { 1000.0 };
                inner.fog = Some(Fog { color: fc, near: if fd > 0.0 { fd } else { inner.visible_distance * 0.6 }, far: inner.visible_distance });
                // the cloud layers are the material list's cloud entries after the box faces
                let mut clouds = Vec::new();
                for (k, n) in names.iter().enumerate().filter(|(_, n)| n.to_ascii_lowercase().starts_with("cloud")).map(|(i, n)| (i, n.clone())).collect::<Vec<_>>().into_iter().take(3).enumerate() {
                    let _ = n.0;
                    if let Some(tex) = load_texture(it, &mut inner, &dir, &n.1) {
                        let fld = |name: &str, d: f32| it.get_field(id, name).as_string().trim().parse::<f32>().unwrap_or(d);
                        let height_per = fld(&format!("cloudHeightPer[{k}]"), 0.3);
                        let speed = fld(&format!("cloudSpeed{}", k + 1), 0.0005) * 10.0;
                        clouds.push(CloudLayer { tex, height_per, speed });
                    }
                }
                let wv: Vec<f32> = it.get_field(id, "windVelocity").as_string().split_whitespace().filter_map(|t| t.parse().ok()).collect();
                let wind = [wv.first().copied().unwrap_or(1.0), wv.get(1).copied().unwrap_or(0.0)];
                let sb = SkyBox { faces: [faces[0].clone(), faces[1].clone(), faces[2].clone(), faces[3].clone(), faces[4].clone(), faces[5].clone()], clear_color: [(col[0] * 255.0) as u8, (col[1] * 255.0) as u8, (col[2] * 255.0) as u8], clouds, wind, visible_distance: inner.visible_distance };
                inner.sky = Some((id, sb));
            }
            "waterblock" if !inner.water.iter().any(|w| w.id == id) => {
                let p = parse_v3(&it.get_field(id, "position").as_string());
                let sc = parse_v3(&it.get_field(id, "scale").as_string());
                let file = it.expand_filename(&it.get_field(id, "surfaceTexture").as_string());
                let (dir, name) = file.rsplit_once('/').map(|(d, n)| (d.to_string(), n.to_string())).unwrap_or((String::new(), file.clone()));
                let texture = load_texture(it, &mut inner, &dir, &name);
                let num = |k: &str, d: f32| {
                    let v = it.get_field(id, k).as_string();
                    v.trim().parse::<f32>().unwrap_or(d)
                };
                let shore_file = it.expand_filename(&it.get_field(id, "ShoreTexture").as_string());
                let shore = if shore_file.is_empty() {
                    None
                } else {
                    let (sd, sn) = shore_file.rsplit_once('/').map(|(d, n)| (d.to_string(), n.to_string())).unwrap_or((String::new(), shore_file.clone()));
                    load_texture(it, &mut inner, &sd, &sn)
                };
                let env_file = it.expand_filename(&it.get_field(id, "envMapOverTexture").as_string());
                let env_over = if env_file.is_empty() {
                    None
                } else {
                    let (ed, en) = env_file.rsplit_once('/').map(|(d, n)| (d.to_string(), n.to_string())).unwrap_or((String::new(), env_file.clone()));
                    // the reflection is the sky's average colour: a mirrored picture of the sky streaks badly on ripples
                    load_texture(it, &mut inner, &ed, &en).map(|t| {
                        let avg = t.mips.last().map(|m| m.get(0, 0)).unwrap_or([150, 190, 255, 255]);
                        Rc::new(Texture::solid([avg[0], avg[1], avg[2], 255]))
                    })
                };
                let opacity = num("surfaceOpacity", 0.75);
                let env_intensity = num("envMapIntensity", 0.5);
                let body = water_body(texture.as_deref(), shore.as_deref(), env_over.as_deref(), env_intensity);
                inner.water.push(WaterSurface {
                    id,
                    min: p,
                    max: p + sc,
                    texture,
                    opacity,
                    flow_angle: num("FlowAngle", 0.0),
                    flow_rate: num("FlowRate", 0.1),
                    wave: num("waveMagnitude", 0.0),
                    shore,
                    env_over,
                    env_intensity,
                    depth_gradient: num("DepthGradient", 0.0) != 0.0,
                    min_alpha: num("MinAlpha", 0.1),
                    max_alpha: num("MaxAlpha", opacity),
                    shore_depth: num("ShoreDepth", 25.0).max(0.5),
                    body,
                });
            }
            "tsstatic" | "coursetarget" if !inner.statics.contains_key(&id) => {
                // buildings, and the star and power-up targets the ball bounces off: their collision hulls. The teleportals have one too: the
                // ball is caught where it touches that hull (the exe's trigger), not within some distance of the middle
                let mut trigger = false;
                let file = if class == "tsstatic" {
                    // mission files say `~/data/shapes/...`: without the expansion the file is not found and the building has no hull
                    static_shape_file(it, &it.get_field(id, "shapeName").as_string())
                } else {
                    let f = it.find_object(&it.get_field(id, "dataBlock")).map(|db| it.get_field(db, "shapeFile").as_string()).unwrap_or_default();
                    let l = f.to_ascii_lowercase();
                    trigger = l.contains("teleportal");
                    if !(l.contains("startarget") || l.contains("powerup.dts") || trigger) {
                        continue;
                    }
                    f
                };
                let key = file.to_ascii_lowercase();
                let shape = match inner.col_shapes.get(&key) {
                    Some(t) => t.clone(),
                    None => {
                        let t = it.find_file(&file).and_then(|p| std::fs::read(p).ok()).and_then(|b| Dts::parse(&b).ok()).map(|d| d.collision_triangles()).unwrap_or_default();
                        let t = Rc::new(t);
                        inner.col_shapes.insert(key, t.clone());
                        t
                    }
                };
                let (xf, sc) = (get_xform(it, id), scale_of(it, id));
                let tris: Vec<([V3; 3], V3)> = shape
                    .iter()
                    .map(|t| {
                        let w = |p: V3| xf.apply(v3(p.x * sc.x, p.y * sc.y, p.z * sc.z));
                        let p = [w(t.p[0]), w(t.p[1]), w(t.p[2])];
                        let n = (p[1] - p[0]).cross(p[2] - p[0]).norm();
                        (p, n)
                    })
                    .collect();
                let (mut lo, mut hi) = (v3(1e30, 1e30, 1e30), v3(-1e30, -1e30, -1e30));
                for (p, _) in &tris {
                    for q in p {
                        lo = v3(lo.x.min(q.x), lo.y.min(q.y), lo.z.min(q.z));
                        hi = v3(hi.x.max(q.x), hi.y.max(q.y), hi.z.max(q.z));
                    }
                }
                let mut tris = tris;
                let (center, radius) = if tris.is_empty() { (V3::ZERO, 0.0) } else { ((lo + hi) * 0.5, (hi - lo).len() * 0.5) };
                // the hulls are convex boxes: face the normals away from the middle whatever the winding
                for (p, n) in tris.iter_mut() {
                    let mid = (p[0] + p[1] + p[2]) * (1.0 / 3.0);
                    if n.dot(mid - center) < 0.0 {
                        *n = *n * -1.0;
                    }
                }
                if std::env::var("ORBZ_PROF").is_ok() {
                    eprintln!("prof: collision hull for {} {} ({} triangles, centre {:?}, radius {:.1})", class, file, tris.len(), center, radius);
                }
                inner.statics.insert(id, StaticCollider { tris, center, radius, target: class == "coursetarget" });
                if trigger {
                    inner.triggers.insert(id);
                }
            }
            "sun" if inner.light.is_none() => {
                let dir = parse_v3(&it.get_field(id, "direction").as_string());
                inner.light = Some(Light { dir: dir.norm(), color: parse_color(&it.get_field(id, "color").as_string()), ambient: parse_color(&it.get_field(id, "ambient").as_string()) });
            }
            _ => {}
        }
    }
    bake_shadows(&mut inner, deadline)
}

/// The file of a `TSStatic`'s shape. Mission files say `~/data/shapes/...`; `~` is the mod folder (`fps`), whichever script happens
/// to be running when the scene is built (without this the building's collision hull came out empty and the ball flew through it).
pub(crate) fn static_shape_file(it: &Interp, name: &str) -> String {
    let e = it.expand_filename(name);
    match name.strip_prefix("~/") {
        Some(rest) if it.find_file(&e).is_none() => format!("fps/{}", rest),
        _ => e,
    }
}

/// Work in progress of [`bake_shadows`]: the terrain's rows, then the interiors one at a time.
pub struct ShadowJob {
    sig: (usize, u64),
    occ: orbz_world::shadow::Occluders,
    to_sun: V3,
    raw: Vec<u8>,
    row: usize,
    terrain_done: bool,
    todo: Vec<ObjId>,
    spent: std::time::Duration,
}

/// Bakes the sun's shadows into the terrain and the interiors once the mission's objects are all in. With a `deadline` it works
/// until then and picks up where it stopped on the next call; true when the bake is complete.
fn bake_shadows(inner: &mut SceneInner, deadline: Option<std::time::Instant>) -> bool {
    use std::time::Instant;
    if std::env::var_os("ORBZ_NO_SHADOWS").is_some() {
        return true;
    }
    let Some(light) = inner.light.as_ref() else { return true };
    let sig = (inner.interiors.len(), inner.terrain.as_ref().map(|t| t.1.terrain.id).unwrap_or(0));
    if inner.shadow_sig == Some(sig) || (sig.0 == 0 && sig.1 == 0) {
        return true;
    }
    let started = Instant::now();
    let over = || deadline.map(|d| Instant::now() >= d).unwrap_or(false);
    let to_sun = -light.dir;
    let light = Light { dir: light.dir, color: light.color, ambient: light.ambient };
    let mut job = match inner.shadow_job.take() {
        Some(j) if j.sig == sig => j,
        _ => {
            let tris: Vec<[V3; 3]> = inner.interiors.values().flat_map(|i| i.world_triangles()).collect();
            let mut todo: Vec<ObjId> = inner.interiors.keys().copied().collect();
            todo.sort_unstable_by(|a, b| b.cmp(a));
            ShadowJob { sig, occ: orbz_world::shadow::Occluders::new(tris), to_sun, raw: vec![255u8; orbz_world::terrain::BLOCK * orbz_world::terrain::BLOCK], row: 0, terrain_done: false, todo, spent: Default::default() }
        }
    };
    if !job.terrain_done {
        if let Some((_, t)) = inner.terrain.as_mut() {
            while job.row < orbz_world::terrain::BLOCK {
                if over() {
                    job.spent += started.elapsed();
                    inner.shadow_job = Some(job);
                    return false;
                }
                let y1 = (job.row + 8).min(orbz_world::terrain::BLOCK);
                t.terrain.shadow_rows(&job.occ, job.to_sun, &mut job.raw, job.row, y1);
                job.row = y1;
            }
            t.terrain.finish_shadows(&job.raw);
        }
        job.terrain_done = true;
    }
    while let Some(id) = job.todo.last().copied() {
        if over() {
            job.spent += started.elapsed();
            inner.shadow_job = Some(job);
            return false;
        }
        job.todo.pop();
        let sun = orbz_world::shadow::Sun { to_sun: job.to_sun, occluders: &job.occ, terrain: inner.terrain.as_ref().map(|t| &t.1.terrain) };
        if let Some(i) = inner.interiors.get_mut(&id) {
            i.bake(&light, &sun);
        }
    }
    job.spent += started.elapsed();
    inner.shadow_sig = Some(sig);
    if std::env::var_os("ORBZ_DEBUG").is_some() {
        if let (Some(p), Some(t)) = (std::env::var_os("ORBZ_DUMP_SHADOW"), inner.terrain.as_ref()) {
            let mut f = format!("P5 256 256 255\n").into_bytes();
            f.extend_from_slice(&t.1.terrain.shadow);
            let _ = std::fs::write(p, f);
        }
        let dark = inner.terrain.as_ref().map(|t| t.1.terrain.shadow.iter().filter(|&&s| s < 128).count() as f32 / 655.36).unwrap_or(0.0);
        let (src, baked): (usize, usize) = inner.interiors.values().fold((0, 0), |a, i| (a.0 + i.mesh.tris.len(), a.1 + i.baked.as_ref().map(|b| b.len()).unwrap_or(0)));
        eprintln!("shadows: baked {} interiors and the terrain in {:.0} ms of work; terrain {:.1}% in shadow; interior triangles {} -> {}", inner.interiors.len(), job.spent.as_secs_f32() * 1000.0, dark, src, baked);
    }
    true
}

/// Hardware renderer: steps the picture size down when the frames keep taking more than 22 ms to draw and read back
/// (40 frames in a row), and back up when there has been plenty of room for 150 frames and the bigger picture would still fit.
fn gpu_adapt(scale: &mut f32, ms_avg: &mut f32, slow: &mut u32, fast: &mut u32, ms: f32) {
    if std::env::var_os("ORBZ_NOSCALE").is_some() {
        return;
    }
    *ms_avg = if *ms_avg == 0.0 { ms } else { *ms_avg * 0.85 + ms * 0.15 };
    let cur = if *scale <= 0.0 { 1.0 } else { *scale };
    *slow = if *ms_avg > 22.0 { *slow + 1 } else { 0 };
    *fast = if *ms_avg < 6.0 && cur < 1.0 && *ms_avg / (cur * cur) < 12.0 { *fast + 1 } else { 0 };
    if *slow >= 40 && cur > 0.5 {
        *scale = if cur > 0.8 { 0.75 } else { 0.5 };
        *ms_avg = 0.0;
        *slow = 0;
    } else if *fast >= 150 {
        *scale = if cur < 0.6 { 0.75 } else { 1.0 };
        *ms_avg = 0.0;
        *fast = 0;
    }
}

/// The object whose point of view the local player sees.
pub fn view_object(it: &Interp) -> Option<ObjId> {
    if crate::net::is_client(it) {
        return crate::net::client_view(it);
    }
    let st = conn::state(it);
    let c = st.0.borrow();
    let server = c.client_of.keys().next().copied()?;
    c.control.get(&server).copied()
}

/// Draws one frame of the mission, unseen, into a small surface once the scene is built: the graphics driver compiles its
/// shader variants, uploads the textures and meshes the first real frame would need, and the first shot's frame
/// (new shapes, particles, a different blend mode) no longer pays for them. Only with the hardware renderer.
pub fn warm_up(it: &Interp) {
    const DUMMY: ObjId = ObjId::MAX;
    /// the camera looks all around from where it stands: a frame each way
    const TURNS: u32 = 4;
    let stage = {
        let sc = scene(it);
        let mut inner = sc.0.borrow_mut();
        let key = inner.terrain.as_ref().map(|t| t.1.terrain.id).unwrap_or(0);
        if inner.gpu.is_none() || !inner.prep_done || (key == 0 && inner.interiors.is_empty()) {
            return;
        }
        if inner.warm_key != Some(key) {
            inner.warm_key = Some(key);
            inner.warm_stage = 0;
            inner.warm_tex = 0;
        }
        if inner.warm_stage >= TURNS {
            // then the mission's textures, a few at a time, in case the camera has not looked their way
            let mut all: Vec<Rc<Texture>> = inner.textures.values().flatten().cloned().collect();
            all.sort_unstable_by_key(|t| t.id);
            let (from, to) = (inner.warm_tex.min(all.len()), (inner.warm_tex + 4).min(all.len()));
            if from < to {
                let refs: Vec<&Texture> = all[from..to].iter().map(|t| &**t).collect();
                if let Some(g) = inner.gpu.as_mut() {
                    g.preload(&refs);
                }
                inner.warm_tex = to;
            }
            return;
        }
        inner.warm_stage += 1;
        inner.warm_yaw = (inner.warm_stage - 1) as f32 * 360.0 / TURNS as f32;
        inner.warm_stage - 1
    };
    if view_object(it).is_none() {
        // not yet: try this turn again on a later frame
        let sc = scene(it);
        let mut inner = sc.0.borrow_mut();
        inner.warm_stage = stage;
        inner.warm_yaw = 0.0;
        return;
    }
    let t0 = std::time::Instant::now();
    let mut surf = Surface::new(640, 360);
    draw_view(it, &mut surf, DUMMY, Rect::new(0, 0, 640, 360));
    let sc = scene(it);
    let mut inner = sc.0.borrow_mut();
    inner.warm_yaw = 0.0;
    inner.last_draw.remove(&DUMMY);
    inner.wake_pending.retain(|i| *i != DUMMY);
    if std::env::var_os("ORBZ_PROF").is_some() {
        eprintln!("prof: warm-up frame {} {:.0} ms", stage, t0.elapsed().as_secs_f64() * 1000.0);
    }
}

/// Draws the 3D view into `rect`; true when it painted every pixel of the surface.
pub fn draw_view(it: &Interp, surf: &mut Surface, id: ObjId, rect: Rect) -> bool {
    let t0 = std::time::Instant::now();
    sync(it);
    {
        let sc = scene(it);
        let mut inner = sc.0.borrow_mut();
        let prev = inner.last_draw.insert(id, it.sim_time);
        if prev.map(|p| it.sim_time.saturating_sub(p) > 250).unwrap_or(true) {
            inner.wake_pending.push(id);
        }
    }
    if std::env::var("ORBZ_DEBUG").is_ok() {
        eprintln!("draw_view rect={:?} view={:?}", (rect.x, rect.y, rect.w, rect.h), view_object(it));
    }
    let t_sync = t0.elapsed();
    let Some(view) = view_object(it) else { return false };
    // the orbit camera collides with the world, so it must see the scene unborrowed
    let mut eye = cam_eye(it, view);
    {
        // a warm-up frame looks another way from the same spot
        let yaw = scene(it).0.borrow().warm_yaw;
        if yaw != 0.0 {
            let r = Xform::from_axis_angle(V3::ZERO, v3(0.0, 0.0, 1.0), yaw);
            let p = eye.p;
            eye = r.mul(&eye);
            eye.p = p;
        }
    }
    // debugging: ORBZ_LOOKAT="ex ey ez tx ty tz" puts the camera there
    if let Ok(v) = std::env::var("ORBZ_LOOKAT") {
        let n: Vec<f32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        if n.len() == 6 {
            eye = Xform::look_at(v3(n[0], n[1], n[2]), v3(n[3], n[4], n[5]));
        }
    }
    let t_cam = t0.elapsed();
    let fov = fov_pref(it);
    let sc = scene(it);
    let mut inner = sc.0.borrow_mut();
    let (w, h) = (rect.w.max(1) as usize, rect.h.max(1) as usize);
    let far = if inner.visible_distance > 0.0 { inner.visible_distance } else { 1000.0 };
    let cam = Camera { xf: eye, fov: fov.to_radians(), near: 0.3, far };
    if std::env::var("ORBZ_DEBUG").is_ok() {
        for m in inner.missing.drain(..) {
            eprintln!("scene: missing {}", m);
        }
    }
    // shapes of every object whose datablock names one (and the mission's static shapes)
    let mut props: Vec<(Rc<ShapeMesh>, Xform, V3, f32)> = Vec::new();
    let ids: Vec<ObjId> = it.objects.keys().copied().collect();
    let n_objects = ids.len();
    let mut n_checked = 0usize;
    for id in ids {
        let Some(o) = it.objects.get(&id) else { continue };
        if o.datablock {
            continue;
        }
        if matches!(inner.prop_cache.get(&id), Some(e) if e.file.is_empty() && it.sim_time.saturating_sub(e.at) < 500) {
            continue;
        }
        let is_static = o.class.eq_ignore_ascii_case("TSStatic");
        let sig = it.get_field(id, if is_static { "shapeName" } else { "dataBlock" }).as_string();
        let entry = match inner.prop_cache.get(&id) {
            Some(e) if e.sig == sig && !e.file.is_empty() => e.clone(),
            // an object that draws nothing: unchanged, it is not looked at again for half a second
            Some(e) if e.sig == sig => {
                let e = Rc::new(PropEntry { sig, file: String::new(), thread: String::new(), base: None, at: it.sim_time });
                inner.prop_cache.insert(id, e.clone());
                e
            }
            _ => {
                let mut settled = true;
                let (file, thread) = if is_static {
                    (sig.clone(), String::new())
                } else {
                    match it.find_object(&Value::from(sig.as_str())) {
                        Some(db) => (it.get_field(db, "shapeFile").as_string(), it.get_field(db, "ambientThread").as_string()),
                        None => {
                            // a datablock that is named but not there yet is looked for again next frame
                            settled = sig.is_empty();
                            (String::new(), String::new())
                        }
                    }
                };
                let e = Rc::new(PropEntry { sig, file, thread, base: None, at: it.sim_time });
                if settled {
                    inner.prop_cache.insert(id, e.clone());
                }
                e
            }
        };
        n_checked += 1;
        if entry.file.is_empty() || objs(it).0.borrow().hidden.contains(&id) {
            continue;
        }
        let (file, thread) = (&entry.file, &entry.thread);
        let base = match &entry.base {
            Some(b) => Some(b.clone()),
            None => {
                let b = load_shape(it, &mut inner, file);
                if let Some(b) = &b {
                    let e = Rc::new(PropEntry { sig: entry.sig.clone(), file: entry.file.clone(), thread: entry.thread.clone(), base: Some(b.clone()), at: entry.at });
                    inner.prop_cache.insert(id, e);
                }
                b
            }
        };
        if let Some(mut sh) = base {
            let mut key = file.clone();
            if let Some(skin) = objs(it).0.borrow().skins.get(&id).cloned() {
                sh = skinned(it, &mut inner, file, &sh, &skin);
                key = format!("{}#{}", file, skin);
            }
            if !thread.is_empty() {
                // the ambient thread starts when the object appears
                let born = *objs(it).0.borrow_mut().born.entry(id).or_insert(it.sim_time);
                sh = animated(&mut inner, &sh, &key, thread, it.sim_time.saturating_sub(born));
            }
            let fade = fade_of(it, id);
            if fade <= 0.004 {
                continue;
            }
            props.push((sh, render_xform(it, id), scale_of(it, id), fade));
        }
    }
    let t_props = t0.elapsed();
    let quads = crate::particles::collect(it, &cam);
    let fx_t0 = std::time::Instant::now();
    let sprites = crate::fx::collect(it, &mut inner, &cam);
    let fx_ms = fx_t0.elapsed().as_secs_f64() * 1000.0;
    let tq = std::time::Instant::now();
    let t_particles = t0.elapsed();
    inner.last_view = Some((cam, rect));
    let SceneInner { renderer, gpu, gpu_pixels, scale, raster_ms, slow_run, fast_run, terrain, interiors, sky, fog, light, water, .. } = &mut *inner;
    let use_gpu = gpu.is_some();
    // the software rasterizer draws a smaller picture when it can't keep up, and the picture is scaled up
    // the hardware renderer does too when drawing and reading the picture back takes too long (an old graphics card
    // or bus: reading 11 MB back every frame is slow); that is decided over runs of frames, never by one hitch
    let (rw, rh) = {
        let sc = if *scale <= 0.0 { 1.0 } else { *scale };
        if sc >= 0.999 {
            (w, h)
        } else {
            (((w as f32 * sc) as usize).max(16), ((h as f32 * sc) as usize).max(16))
        }
    };
    if !use_gpu && !matches!(renderer, Some(r) if r.w == rw && r.h == rh) {
        *renderer = Some(Renderer::new(rw, rh));
    }
    let fallback = Texture::solid([200, 200, 200, 255]);
    let default_light = Light { dir: v3(0.5, 0.5, -0.7).norm(), color: [1.0; 3], ambient: [0.4; 3] };
    let l = light.as_ref().unwrap_or(&default_light);
    let tshader = terrain.as_ref().map(|(_, t)| TerrainShader { t: &t.terrain, mats: t.mats.iter().map(|m| m.as_ref()).collect() });
    let mut b = Batch::new(rw, rh, cam);
    b.gpu = use_gpu;
    b.clear = [120, 160, 230];
    b.fog = *fog;
    b.light = *l;
    if std::env::var_os("ORBZ_NOLAMPS").is_none() {
        b.set_lamps(&crate::fx::lamps(it));
    }
    // with the camera under the surface everything is seen through murky water
    let under = water.iter().any(|w| is_underwater(w, cam.xf.p));
    if under {
        b.clear = [UNDERWATER[0] as u8, UNDERWATER[1] as u8, UNDERWATER[2] as u8];
        b.fog = Some(Fog { color: [UNDERWATER[0] / 255.0, UNDERWATER[1] / 255.0, UNDERWATER[2] / 255.0], near: 0.0, far: 70.0 });
    }
    if let (Some(_), Some(ts)) = (terrain.as_ref(), tshader.as_ref()) {
        terrain.as_ref().unwrap().1.terrain.draw(&mut b, ts, l);
    }
    let t1 = std::time::Instant::now();
    let n_terrain = b.triangles();
    for i in interiors.values() {
        i.draw(&mut b, l);
    }
    for wsf in water.iter() {
        draw_water(&mut b, wsf, it.sim_time, &fallback, terrain.as_ref().map(|t| &t.1.terrain));
    }
    let t2 = std::time::Instant::now();
    let n_interiors = b.triangles();
    let d_water = b.gpu_triangles().len();
    // level of detail: judged on the full-size picture, so the software rasterizer's smaller one does not change it
    let tolerance = screen_error_pref(it);
    let focal = (w as f32 * 0.5) / (cam.fov * 0.5).tan().max(0.01);
    let mut n_reduced = 0usize;
    for (shape, xf, sc, fade) in &props {
        let big = sc.x.abs().max(sc.y.abs()).max(sc.z.abs());
        if !b.sphere_visible(xf.p, shape.radius * big) {
            continue;
        }
        // from the nearest point of the shape's bounding sphere, so a large shape does not drop a level while its edge is close
        let dist = ((xf.p - cam.xf.p).len() - shape.radius * big).max(0.05);
        let pick = shape.pick(dist, big, focal, tolerance);
        if !std::ptr::eq(pick, &**shape) {
            n_reduced += 1;
        }
        draw_shape_alpha(&mut b, pick, xf, *sc, l, &fallback, *fade);
    }
    let n_shapes = b.triangles();
    let d_shapes = b.gpu_triangles().len();
    crate::particles::draw(&mut b, &quads);
    let fx_t1 = std::time::Instant::now();
    crate::fx::draw(&mut b, &sprites);
    if std::env::var_os("ORBZ_FXTIME").is_some() && !sprites.is_empty() {
        eprintln!("fxtime: {} sprites, collect {:.2} ms, queue {:.2} ms", sprites.len(), fx_ms, fx_t1.elapsed().as_secs_f64() * 1000.0);
    }
    let n_particles = b.triangles();
    if let (Some((_, sb)), false) = (sky, under) {
        sb.draw(&mut b, it.sim_time);
    }
    let t3 = std::time::Instant::now();
    let n_props = b.triangles();
    let mut done = false;
    let mut full = false;
    if let Some(g) = gpu.as_mut() {
        let (sw, sh) = (surf.width() as usize, surf.height() as usize);
        // a view that lies inside the canvas is read back straight into the canvas: no second copy
        let direct = (rw, rh) == (w, h) && rect.x >= 0 && rect.y >= 0 && rect.x as usize + w <= sw && rect.y as usize + h <= sh;
        let res = if direct {
            let off = (rect.y as usize * sw + rect.x as usize) * 4;
            g.render_to(&b, &mut surf.img.data[off..], sw)
        } else {
            g.render(&b, gpu_pixels)
        };
        match res {
            Ok(()) => {
                let t4 = std::time::Instant::now();
                if !direct {
                    if (rw, rh) == (w, h) {
                        surf.blit_opaque(gpu_pixels, w, h, rect.x, rect.y);
                    } else {
                        let img = Image { w: rw, h: rh, data: std::mem::take(gpu_pixels) };
                        surf.blit_scaled(&img, Rect::new(rect.x, rect.y, w as i32, h as i32));
                        *gpu_pixels = img.data;
                    }
                }
                gpu_adapt(scale, raster_ms, slow_run, fast_run, (t4 - t3).as_secs_f32() * 1000.0);
                done = true;
                full = rect.x <= 0 && rect.y <= 0 && w >= surf.width() as usize && h >= surf.height() as usize;
                prof_add(0, (t3 - t0).as_secs_f64());
                prof_add(1, (t4 - t3).as_secs_f64());
                prof_add(2, t4.elapsed().as_secs_f64());
            }
            Err(e) => {
                eprintln!("orbz: hardware renderer failed ({}); switching to the software rasterizer", e);
                *gpu = None;
            }
        }
    }
    let t4 = std::time::Instant::now();
    if !done {
        if let Some(r) = renderer.as_mut() {
            r.execute(&b);
            if let Ok(path) = std::env::var("ORBZ_DUMP3D") {
                // debugging aid: the latest 3D view, without the interface on top
                let _ = std::fs::write(path, orbz_gfx::png::encode(&r.to_image()));
            }
            if (rw, rh) == (w, h) {
                surf.blit_opaque(&r.color, w, h, rect.x, rect.y);
            } else {
                let img = Image { w: rw, h: rh, data: std::mem::take(&mut r.color) };
                surf.blit_scaled(&img, Rect::new(rect.x, rect.y, w as i32, h as i32));
                r.color = img.data;
            }
        }
        // follow the raster time: step down at once when slow, step back up when there is plenty of room
        let ms = (std::time::Instant::now() - t3).as_secs_f32() * 1000.0;
        *raster_ms = if *raster_ms == 0.0 { ms } else { *raster_ms * 0.85 + ms * 0.15 };
        let cur = if *scale <= 0.0 { 1.0 } else { *scale };
        if std::env::var_os("ORBZ_NOSCALE").is_some() {
            // a debugging aid: always the full picture (the timing-dependent size would make two runs differ)
        } else if *raster_ms > 24.0 && cur > 0.5 {
            *scale = if cur > 0.8 { 0.75 } else { 0.5 };
            *raster_ms = 0.0;
        } else if *raster_ms < 7.0 && cur < 1.0 && ms * (1.0 / (cur * cur)) < 14.0 {
            *scale = if cur < 0.6 { 0.75 } else { 1.0 };
            *raster_ms = 0.0;
        }
    }
    if std::env::var("ORBZ_PROF2").is_ok() {
        eprintln!("prof2: sim_time {}", it.sim_time);
        eprintln!("prof2: {} objects, {} looked at, {} props", n_objects, n_checked, props.len());
        eprintln!("prof2: setup parts: sync {:.2} ms, camera {:.2}, shapes {:.2}, particles {:.2}", t_sync.as_secs_f64() * 1000.0, (t_cam - t_sync).as_secs_f64() * 1000.0, (t_props - t_cam).as_secs_f64() * 1000.0, (t_particles - t_props).as_secs_f64() * 1000.0);
        eprintln!("prof2: dynamic: water {} shapes(translucent etc.) {} rest {}", d_water, d_shapes - d_water, b.gpu_triangles().len() - d_shapes);
        eprintln!("prof2: shapes {} ({} props) particles {} sky {}", n_shapes - n_interiors, props.len(), n_particles - n_shapes, n_props - n_particles);
        let mut by: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
        for (sh, _, _, _) in &props {
            let e = by.entry(format!("{:p}", Rc::as_ptr(sh))).or_default();
            e.0 += 1;
            e.1 = sh.tris.len();
        }
        let mut v: Vec<_> = by.into_iter().collect();
        v.sort_by_key(|(_, (n, t))| std::cmp::Reverse(n * t));
        for (sh, _, _, _) in props.iter().take(60) {
            let mut c = [0usize; 4];
            for t in &sh.tris {
                let mode = sh.blend.get(t.material.max(0) as usize).copied().unwrap_or(0);
                c[if mode != 0 { 1 + (mode as usize - 1).min(1) } else if t.alpha < 0.99 { 3 } else { 0 }] += 1;
            }
            eprintln!("prof2:   {:p}: opaque {} translucent {} additive {} faded {} (blend flags {:?})", Rc::as_ptr(sh), c[0], c[1], c[2], c[3], sh.blend);
        }
        for (k, (n, t)) in v.iter().take(8) {
            eprintln!("prof2:   shape {} x{} objects, {} tris each", k, n, t);
        }
    }
    if std::env::var("ORBZ_PROF").is_ok() {
        let ms = |a: std::time::Instant, b: std::time::Instant| (b - a).as_secs_f64() * 1000.0;
        eprintln!(
            "prof: tris terrain {} interiors+water {} shapes+particles+sky {} | setup {:.1} terrain {:.1} interiors {:.1} shapes+sky {:.1} raster {:.1} blit {:.1} total {:.1} ms ({} tris)",
            n_terrain, n_interiors - n_terrain, n_props - n_interiors, // shapes/particles/sky: see ORBZ_PROF2
            ms(t0, tq), ms(tq, t1), ms(t1, t2), ms(t2, t3), ms(t3, t4), ms(t4, std::time::Instant::now()), ms(t0, std::time::Instant::now()), b.triangles()
        );
        eprintln!("prof: back faces dropped in software mode: {}; shapes at a coarser level: {} (screen error {})", b.culled, n_reduced, tolerance);
    }
    full
}

/// Use `backend` for the 3D view from now on.
pub fn set_gpu(it: &Interp, backend: Box<dyn GpuBackend>) {
    scene(it).0.borrow_mut().gpu = Some(backend);
}

/// Lets the hardware renderer deliver each picture one frame late so the CPU doesn't wait for the GPU.
pub fn set_async_readback(it: &Interp, on: bool) {
    if let Some(g) = scene(it).0.borrow_mut().gpu.as_mut() {
        g.set_async_readback(on);
    }
}

/// Name of the active renderer, for logs and the `getVideoDriverInfo`-style natives.
pub fn renderer_name(it: &Interp) -> String {
    match &scene(it).0.borrow().gpu {
        Some(g) => format!("hardware: {}", g.describe()),
        None => "software rasterizer".to_string(),
    }
}

/// Render a batch (recorded in GPU mode when [`gpu_active`]) with the hardware renderer.
/// Driver/device of the hardware renderer, when one is in use.
pub fn gpu_description(it: &Interp) -> Option<String> {
    scene(it).0.borrow().gpu.as_ref().map(|g| g.describe())
}

pub fn gpu_active(it: &Interp) -> bool {
    scene(it).0.borrow().gpu.is_some()
}

pub fn gpu_render(it: &Interp, b: &Batch, out: &mut Vec<u8>) -> bool {
    let sc = scene(it);
    let mut inner = sc.0.borrow_mut();
    let Some(g) = inner.gpu.as_mut() else { return false };
    match g.render(b, out) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("orbz: hardware renderer failed ({}); switching to the software rasterizer", e);
            inner.gpu = None;
            false
        }
    }
}

pub fn install(it: &mut Interp) {
    it.ext_insert(Rc::new(Scene(RefCell::new(SceneInner::default()))));
    // getTerrainHeight("x y") or getTerrainHeight(x, y): the terrain's height there (0 off the block)
    it.register_fn("getTerrainHeight", |it, a| {
        let nums: Vec<f32> = a.iter().flat_map(|v| v.as_string().split_whitespace().filter_map(|t| t.parse::<f32>().ok()).collect::<Vec<_>>()).collect();
        let sc = scene(it);
        let inner = sc.0.borrow();
        let h = match (&inner.terrain, nums.as_slice()) {
            (Some((_, t)), [x, y, ..]) => t.terrain.height_at(*x, *y).unwrap_or(0.0),
            _ => 0.0,
        };
        Value::from(h as f64)
    });
    // setDefaultFov(degrees): the field of view the player chose (`$pref::Player::defaultFov`); it applies at once unless the
    // zoom is on, which `setFov` already set. setFov(degrees): the view's field of view right now (the zoom). Both set
    // `$cameraFov`, which the view and the mouse sensitivity read
    it.register_fn("setDefaultFov", |it, a| {
        if it.get_global("ZoomOn").as_num() == 0.0 {
            it.set_global("cameraFov", clamp_fov(a.first().map_or(0.0, |v| v.as_num())) as f64);
        }
        Value::empty()
    });
    it.register_fn("setFov", |it, a| {
        it.set_global("cameraFov", clamp_fov(a.first().map_or(0.0, |v| v.as_num())) as f64);
        Value::empty()
    });
    // expand `./` and `~/` in file fields at the moment the script sets them
    let prev = it.field_filter.take();
    it.field_filter = Some(Rc::new(move |it: &Interp, id: ObjId, key: &str, v: Value| {
        let v = match &prev {
            Some(p) => p(it, id, key, v),
            None => v,
        };
        if matches!(key, "interiorfile" | "terrainfile" | "shapefile" | "materiallist" | "filename" | "surfacetexture" | "texture" | "texturename") {
            if let Value::Str(s) = &v {
                if s.starts_with("./") || s.starts_with("~/") {
                    return Value::from(it.expand_filename(s));
                }
            }
        }
        v
    }));
    orbz_gui::set_custom_draw(
        it,
        Rc::new(|it: &Interp, surf: &mut Surface, g: &mut orbz_gui::state::Inner, id: ObjId, rect: Rect| {
            let class = it.class_of(id).map(|c| c.to_ascii_lowercase()).unwrap_or_default();
            if class == "gamets ctrl" || class == "gametsctrl" {
                g.covered |= draw_view(it, surf, id, rect);
            } else {
                crate::hud::draw(it, surf, g, id, rect, &class);
            }
        }),
    );
}

/// Per-frame work that needs the interpreter mutably: engine callbacks raised while drawing.
pub fn tick(it: &mut Interp) {
    let pending: Vec<ObjId> = std::mem::take(&mut scene(it).0.borrow_mut().wake_pending);
    for id in pending {
        // `GuiTSCtrl::onRender` raises onRenderWake once, after the first frame following a wake
        it.schedule(0, Some(id), "onRenderWake", vec![]);
    }
}

/// Transform used to draw an object: its world transform plus any visual-only spin.
fn view_xform(it: &Interp, id: ObjId) -> Xform {
    get_xform(it, id)
}

pub fn draw_shape<'a>(r: &mut Batch<'a>, sh: &'a ShapeMesh, xf: &Xform, sc: V3, light: &Light, fallback: &'a Texture) {
    draw_shape_alpha(r, sh, xf, sc, light, fallback, 1.0)
}

/// Like [`draw_shape`] with the whole shape at `fade` visibility (1 = opaque).
pub fn draw_shape_alpha<'a>(r: &mut Batch<'a>, sh: &'a ShapeMesh, xf: &Xform, sc: V3, light: &Light, fallback: &'a Texture, fade: f32) {
    // the opaque triangles are retained meshes drawn from the object's placement; only fully visible shapes use them
    // (the batch is lit with its own light, which the scene sets to the mission's)
    if fade >= 0.999 && r.light_is(light) {
        let parts = sh.parts();
        for (material, blend, mesh) in &parts.groups {
            let tex: &'a Texture = sh.texture_of(*material).unwrap_or(fallback);
            r.draw_object(mesh, tex, xf, sc, *blend);
        }
        draw_shape_tris(r, sh, parts.rest.iter().map(|&i| &sh.tris[i as usize]), xf, sc, light, fallback, fade);
    } else {
        draw_shape_tris(r, sh, sh.tris.iter(), xf, sc, light, fallback, fade);
    }
}

/// Draws `tris` of `sh` one at a time: opaque geometry first, then translucent and additive materials over it.
fn draw_shape_tris<'a, 'b>(r: &mut Batch<'a>, sh: &'a ShapeMesh, tris: impl Iterator<Item = &'b ShapeTri> + Clone, xf: &Xform, sc: V3, light: &Light, fallback: &'a Texture, fade: f32) {
    for pass in 0..2 {
        for t in tris.clone() {
            let mode = sh.blend.get(t.material.max(0) as usize).copied().unwrap_or(0);
            if (mode != 0) != (pass == 1) {
                continue;
            }
            let a = (t.alpha * fade).clamp(0.0, 1.0);
            if a <= 0.004 {
                continue;
            }
            let blend = match mode {
                1 => Blend::AlphaK((a * 255.0) as u8),
                2 => Blend::AdditiveK((a * 255.0) as u8),
                _ if a >= 0.99 => Blend::Opaque,
                _ => Blend::Translucent((a * 255.0) as u8),
            };
            let tex: &'a Texture = match sh.textures.get(t.material.max(0) as usize) {
                Some(Some(tx)) if t.material >= 0 => tx.as_ref(),
                _ => fallback,
            };
            let vt = |k: usize| {
                let n = xf.rot(t.n[k]).norm();
                let d = (-light.dir).dot(n).max(0.0);
                let l = [
                    (light.ambient[0] + light.color[0] * d * 0.8).min(1.0),
                    (light.ambient[1] + light.color[1] * d * 0.8).min(1.0),
                    (light.ambient[2] + light.color[2] * d * 0.8).min(1.0),
                ];
                let p = t.p[k];
                vert(xf.apply(v3(p.x * sc.x, p.y * sc.y, p.z * sc.z)), t.uv[k].0, t.uv[k].1, l)
            };
            r.draw_triangle(tex, &vt(0), &vt(1), &vt(2), blend);
        }
    }
}

pub fn draw_sphere<'a>(r: &mut Batch<'a>, tex: &'a Texture, c: V3, rad: f32, light: &Light) {
    let (rings, segs) = (8usize, 14usize);
    let pt = |i: usize, j: usize| -> (V3, V3) {
        let th = std::f32::consts::PI * i as f32 / rings as f32;
        let ph = std::f32::consts::TAU * j as f32 / segs as f32;
        let n = v3(th.sin() * ph.cos(), th.sin() * ph.sin(), th.cos());
        (c + n * rad, n)
    };
    let vt = |i: usize, j: usize| {
        let (p, n) = pt(i, j);
        let d = (-light.dir).dot(n).max(0.0);
        let l = [(light.ambient[0] + light.color[0] * d * 0.9).min(1.0), (light.ambient[1] + light.color[1] * d * 0.9).min(1.0), (light.ambient[2] + light.color[2] * d * 0.9).min(1.0)];
        vert(p, 0.5, 0.5, l)
    };
    for i in 0..rings {
        for j in 0..segs {
            let (a, b, cc, d) = (vt(i, j), vt(i + 1, j), vt(i + 1, j + 1), vt(i, j + 1));
            r.draw_triangle(tex, &a, &d, &b, Blend::Opaque);
            r.draw_triangle(tex, &d, &cc, &b, Blend::Opaque);
        }
    }
}

/// Collision size of an object's shape (largest vertex distance, scaled), if it has one.
pub fn object_extent(it: &Interp, id: ObjId) -> Option<f32> {
    let db = it.find_object(&it.get_field(id, "dataBlock"))?;
    let file = it.get_field(db, "shapeFile").as_string();
    if file.is_empty() {
        return None;
    }
    let sc = scene(it);
    let mut inner = sc.0.borrow_mut();
    let sh = load_shape(it, &mut inner, &file)?;
    let s = scale_of(it, id);
    Some(sh.extent * s.x.max(s.y).max(s.z))
}

/// A shape by file name, loaded on first use.
pub fn shape_by_file(it: &Interp, file: &str) -> Option<Rc<ShapeMesh>> {
    let sc = scene(it);
    let mut inner = sc.0.borrow_mut();
    load_shape(it, &mut inner, file)
}

/// Grid lines along one axis of the block: fine around `centre`, doubling in size beyond it.
fn water_lines(lo: f32, hi: f32, centre: f32, fine: f32, reach: f32) -> Vec<f32> {
    let mut v = vec![lo, hi];
    let (f0, f1) = ((centre - reach).max(lo), (centre + reach).min(hi));
    if f0 < f1 {
        let n = ((f1 - f0) / fine).ceil().max(1.0) as usize;
        for i in 0..=n {
            v.push(f0 + (f1 - f0) * i as f32 / n as f32);
        }
        let mut step = fine * 2.0;
        let mut x = f1 + step;
        while x < hi {
            v.push(x);
            step *= 2.0;
            x += step;
        }
        let mut step = fine * 2.0;
        let mut x = f0 - step;
        while x > lo {
            v.push(x);
            step *= 2.0;
            x -= step;
        }
    } else {
        let n = 16;
        for i in 0..=n {
            v.push(lo + (hi - lo) * i as f32 / n as f32);
        }
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    v
}

/// A tuning multiplier for the water, from an environment variable (for adjusting the look without a rebuild).
/// The colour the original's water has where it is deep: the shore texture and the sky mixed by the block's
/// `envMapIntensity`. Only for a flat surface texture; a patterned one
/// keeps its pattern and gets the sky as a separate layer. Measured against a screenshot of the original lake
/// (deep water over sand at 90 % opacity: 72,155,209).
fn water_body(surface: Option<&Texture>, shore: Option<&Texture>, sky: Option<&Texture>, env: f32) -> Option<Rc<Texture>> {
    let surface = surface?;
    let sky = sky?;
    // is the surface texture one flat colour?
    let top = &surface.mips[0];
    let mut lo = [255i32; 3];
    let mut hi = [0i32; 3];
    for j in 0..8 {
        for i in 0..8 {
            let p = top.get(i * top.w / 8, j * top.h / 8);
            for c in 0..3 {
                lo[c] = lo[c].min(p[c] as i32);
                hi[c] = hi[c].max(p[c] as i32);
            }
        }
    }
    if std::env::var_os("ORBZ_DEBUG").is_some() {
        eprintln!("water surface texture range lo {:?} hi {:?}", lo, hi);
    }
    if (0..3).any(|c| hi[c] - lo[c] > 24) {
        return None;
    }
    let avg = |t: &Texture| t.mips.last().map(|m| m.get(0, 0)).unwrap_or([128, 128, 128, 255]);
    let (s, sk) = (avg(surface), avg(sky));
    let sh = shore.map(avg).unwrap_or(s);
    let mut c = [0u8; 3];
    for i in 0..3 {
        let w = sh[i] as f32 * (1.0 - env) + sk[i] as f32 * env; // shore texture and sky
        let mixed = s[i] as f32 * 0.1 + w * 0.9; // a little of the surface texture itself
        c[i] = (mixed * 1.04).clamp(0.0, 255.0) as u8;
    }
    Some(Rc::new(Texture::solid([c[0], c[1], c[2], 255])))
}

fn tune(name: &str, default: f32) -> f32 {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

/// The colour of the water seen from below (0..=255).
const UNDERWATER: [f32; 3] = [18.0, 64.0, 92.0];

/// Is `p` inside the water block, below its surface?
pub fn is_underwater(w: &WaterSurface, p: V3) -> bool {
    p.x >= w.min.x && p.x <= w.max.x && p.y >= w.min.y && p.y <= w.max.y && p.z >= w.min.z && p.z < w.max.z
}

/// Height of the waves at a point of the surface (`mag` is the block's `waveMagnitude`).
pub fn wave_height(mag: f32, x: f32, y: f32, now_ms: u64) -> f32 {
    let t = now_ms as f32 * 0.001;
    let amp = (mag * 0.05).min(1.2);
    amp * (0.5 * (x * 0.21 + t * 1.3).sin() + 0.3 * (y * 0.17 - t * 1.1).sin() + 0.2 * ((x + y) * 0.11 + t * 0.7).sin())
}

/// The water surface: a grid fine around the camera and coarse far away, rippled by the waves, with the
/// texture scrolling along the flow.
pub fn draw_water<'a>(b: &mut Batch<'a>, w: &'a WaterSurface, now_ms: u64, fallback: &'a Texture, terrain: Option<&Terrain>) {
    const TILE: f32 = 64.0;
    /// depth (m) over which the foam of the shore texture fades out
    const FOAM: f32 = 6.0;
    let tex: &Texture = w.body.as_deref().or(w.texture.as_deref()).unwrap_or(fallback);
    let z = w.max.z;
    let eye = b.cam.xf.p;
    let xs = water_lines(w.min.x, w.max.x, eye.x, 6.0, 96.0);
    let ys = water_lines(w.min.y, w.max.y, eye.y, 6.0, 96.0);
    let ang = w.flow_angle.to_radians();
    let t = now_ms as f32 * 0.001 * w.flow_rate;
    let (ou, ov) = (ang.cos() * t, ang.sin() * t);
    let amp = (w.wave * 0.05).min(1.2);
    let (op_k, refl_k, foam_k) = (tune("ORBZ_WATER_OPACITY", 1.0), tune("ORBZ_WATER_REFLECT", 1.0), tune("ORBZ_WATER_FOAM", 0.0));
    // how deep the water is at a point (a lot where there is no terrain)
    let depth = |x: f32, y: f32| terrain.and_then(|t| t.height_at(x, y)).map(|h| z - h).unwrap_or(1000.0);
    // the surface keeps its opacity everywhere except the last couple of metres at the shore, where it
    // fades out so the water line is not a hard edge (a depth-long gradient over the sand turns grey)
    let opacity = |d: f32| {
        let a = if w.depth_gradient {
            // the block's own ramp: nearly clear at the shore, `max_alpha` from `shore_depth` down
            w.min_alpha + (w.max_alpha - w.min_alpha) * (d / w.shore_depth).clamp(0.0, 1.0)
        } else {
            w.opacity
        };
        a * op_k
    };
    let vtx = |x: f32, y: f32| {
        let h = wave_height(w.wave, x, y, now_ms);
        // the crests catch more light than the troughs
        let k = if amp > 0.0 { 0.9 + 0.1 * (h / amp).clamp(-1.0, 1.0) } else { 1.0 };
        let mut v = vert(v3(x, y, z + h), x / TILE + ou, y / TILE + ov, [k; 3]);
        v.u2 = opacity(depth(x, y)).clamp(0.0, 1.0);
        v
    };
    let foam_vtx = |x: f32, y: f32| {
        let h = wave_height(w.wave, x, y, now_ms);
        let mut v = vert(v3(x, y, z + h + 0.04), x / 16.0 - ou * 2.0, y / 16.0 - ov * 2.0, [1.0; 3]);
        let d = depth(x, y);
        v.u2 = (0.8 * foam_k * (1.0 - d / FOAM)).clamp(0.0, 0.8);
        v
    };
    // the reflection of the sky: looking along `d` at the flat surface, the mirrored ray leaves at the same
    // angle upwards; it indexes the sky picture like a dome seen from below, and grazing views reflect more
    let refl_vtx = |x: f32, y: f32| {
        let h = wave_height(w.wave, x, y, now_ms);
        let p = v3(x, y, z + h);
        let d = (p - eye).norm();
        let (rx, ry, rz) = (d.x, d.y, d.z.abs());
        let k = 1.0 / (1.0 + rz);
        let fresnel = (1.0 - rz).clamp(0.0, 1.0).powi(2);
        let mut v = vert(p + v3(0.0, 0.0, 0.02), 0.5 + rx * k * 0.5, 0.5 + ry * k * 0.5, [1.0; 3]);
        v.u2 = (opacity(depth(x, y)) * w.env_intensity * refl_k * (0.75 + 0.25 * fresnel)).clamp(0.0, 1.0);
        v
    };
    let mut reflect: Vec<[Vertex; 4]> = Vec::new();
    let mut foam: Vec<[Vertex; 4]> = Vec::new();
    for j in 0..ys.len() - 1 {
        for i in 0..xs.len() - 1 {
            let (x0, x1, y0, y1) = (xs[i], xs[i + 1], ys[j], ys[j + 1]);
            let c = v3((x0 + x1) * 0.5, (y0 + y1) * 0.5, z);
            if !b.sphere_visible(c, (x1 - x0).hypot(y1 - y0) * 0.5 + amp * 2.0) {
                continue;
            }
            let q = [vtx(x0, y0), vtx(x1, y0), vtx(x1, y1), vtx(x0, y1)];
            b.quad(tex, q, Blend::Water(255));
            if w.env_over.is_some() && w.body.is_none() {
                reflect.push([refl_vtx(x0, y0), refl_vtx(x1, y0), refl_vtx(x1, y1), refl_vtx(x0, y1)]);
            }
            if w.shore.is_some() && foam_k > 0.0 && (x1 - x0).max(y1 - y0) <= 24.0 {
                let f = [foam_vtx(x0, y0), foam_vtx(x1, y0), foam_vtx(x1, y1), foam_vtx(x0, y1)];
                if f.iter().any(|v| v.u2 > 0.01) {
                    foam.push(f);
                }
            }
        }
    }
    if let Some(et) = w.env_over.as_deref() {
        for f in reflect {
            b.quad(et, f, Blend::Water(255));
        }
    }
    if let Some(st) = w.shore.as_deref() {
        for f in foam {
            b.quad(st, f, Blend::Water(255));
        }
    }
}

#[cfg(test)]
mod water_tests {
    use super::*;

    fn surface(wave: f32) -> WaterSurface {
        WaterSurface { id: Default::default(), min: v3(-1024.0, -1024.0, -100.0), max: v3(1024.0, 1024.0, 100.0), texture: None, opacity: 0.9, flow_angle: 0.0, flow_rate: 0.1, wave, shore: None, env_over: None, env_intensity: 0.5, depth_gradient: false, min_alpha: 0.1, max_alpha: 0.9, shore_depth: 25.0, body: None }
    }

    #[test]
    fn grid_lines_are_fine_near_the_camera_and_coarse_far_away() {
        let v = water_lines(-1024.0, 1024.0, 0.0, 6.0, 96.0);
        assert_eq!(v[0], -1024.0);
        assert_eq!(*v.last().unwrap(), 1024.0);
        assert!(v.windows(2).all(|w| w[1] > w[0]));
        let near = v.windows(2).filter(|w| w[0] >= -96.0 && w[1] <= 96.0).map(|w| w[1] - w[0]).fold(0.0f32, f32::max);
        assert!(near <= 6.5, "fine cells near the camera ({near})");
        assert!(v.len() < 90, "few lines overall ({})", v.len());
    }

    #[test]
    fn the_camera_is_under_water_only_inside_the_block_and_below_the_surface() {
        let s = surface(0.0);
        assert!(!is_underwater(&s, v3(0.0, 0.0, 150.0)), "above the surface");
        assert!(is_underwater(&s, v3(0.0, 0.0, 50.0)));
        assert!(!is_underwater(&s, v3(5000.0, 0.0, 50.0)), "outside the block");
    }

    #[test]
    fn waves_move_with_time_and_flat_water_stays_flat() {
        assert_eq!(wave_height(0.0, 5.0, 7.0, 1234), 0.0);
        let a = wave_height(2.0, 5.0, 7.0, 0);
        let b = wave_height(2.0, 5.0, 7.0, 700);
        assert!(a != b);
        for i in 0..200 {
            assert!(wave_height(30.0, i as f32 * 3.1, i as f32 * 1.7, i * 97).abs() <= 1.2 + 1e-4);
        }
    }

    #[test]
    fn the_water_surface_draws_rippled_translucent_quads() {
        let fallback = Texture::new(Image::new(4, 4));
        let cam = Camera { xf: Xform::from_axis_angle(v3(0.0, 0.0, 130.0), v3(1.0, 0.0, 0.0), -90.0), fov: 80f32.to_radians(), near: 0.1, far: 3000.0 };
        let count = |wave: f32| {
            let s = surface(wave);
            let mut b = Batch::new(64, 64, cam);
            draw_water(&mut b, &s, 500, &fallback, None);
            b.triangles()
        };
        let n = count(2.0);
        assert!(n > 100, "{n} quads");
        assert_eq!(n, count(0.0));
    }

    /// A beach: the terrain rises out of the water towards +x. The water gets clearer and shows foam
    /// towards the shore, and the picture is written out when `ORBZ_TEST_OUT` names a file.
    #[test]
    fn the_shore_fades_and_foams() {
        let n = orbz_world::terrain::BLOCK * orbz_world::terrain::BLOCK;
        let mut d = vec![3u8];
        for i in 0..n {
            let x = (i % orbz_world::terrain::BLOCK) as f32;
            let h = ((x - 128.0) * 2.0).clamp(-30.0, 30.0) + 30.0; // metres above the block floor, square = 1 m
            d.extend_from_slice(&((h * 32.0) as u16).to_le_bytes());
        }
        d.extend(std::iter::repeat(0u8).take(n));
        for k in 0..8 {
            let name = if k == 0 { "m" } else { "" };
            d.push(name.len() as u8);
            d.extend_from_slice(name.as_bytes());
        }
        d.extend(std::iter::repeat(255u8).take(n));
        let terrain = Terrain::parse(&d, v3(0.0, 0.0, 0.0), 1.0).unwrap();
        let ground = Texture::solid([200, 180, 120, 255]);
        let mut s = surface(2.0);
        s.min = v3(0.0, 0.0, -100.0);
        s.max = v3(256.0, 256.0, 30.0 + 0.0);
        s.texture = Some(Rc::new(Texture::solid([0, 0, 254, 255])));
        s.shore = Some(Rc::new(Texture::solid([0, 175, 254, 255])));
        s.env_over = Some(Rc::new(Texture::solid([110, 165, 244, 255])));
        s.env_intensity = 0.6;
        let fallback = Texture::new(Image::new(4, 4));
        // looking along +y from above the water, the shore on the right
        let cam = Camera { xf: Xform::from_axis_angle(v3(100.0, 40.0, 45.0), v3(1.0, 0.0, 0.0), -25.0), fov: 70f32.to_radians(), near: 0.1, far: 800.0 };
        let mut b = Batch::new(240, 160, cam);
        b.clear = [120, 160, 230];
        let shader = TerrainShader { t: &terrain, mats: vec![&ground] };
        terrain.draw(&mut b, &shader, &Light { dir: v3(0.3, 0.3, -0.9).norm(), color: [1.0; 3], ambient: [0.5; 3] });
        draw_water(&mut b, &s, 0, &fallback, Some(&terrain));
        let mut r = orbz_world::raster::Renderer::new(240, 160);
        r.execute(&b);
        if let Some(p) = std::env::var_os("ORBZ_TEST_OUT") {
            let mut f = b"P6 240 160 255\n".to_vec();
            for px in r.color.chunks_exact(4) {
                f.extend_from_slice(&px[..3]);
            }
            std::fs::write(p, f).unwrap();
        }
        let blue = |x: usize, y: usize| r.color[(y * 240 + x) * 4 + 2] as i32 - r.color[(y * 240 + x) * 4] as i32;
        // far from the shore the water is nearly opaque, so it is bluer than the clearer water by the beach
        let far = (0..160).map(|y| blue(10, y)).max().unwrap();
        assert!(far > 20, "deep water is blue ({far})");
    }
}

#[cfg(test)]
mod lod_tests {
    use super::*;

    fn mesh(n: usize) -> ShapeMesh {
        let t = ShapeTri { p: [v3(0.0, 0.0, 0.0); 3], n: [v3(0.0, 0.0, 1.0); 3], uv: [(0.0, 0.0); 3], material: 0, alpha: 1.0 };
        ShapeMesh::new(vec![t; n], None, Vec::new(), Vec::new(), 1.0, 1.0)
    }

    /// a ball with 900 triangles, a 300 one that is off by 0.05, and a 100 one that is off by 0.4
    fn ball() -> ShapeMesh {
        mesh(900).with_levels(vec![ShapeLevel { error: 0.05, mesh: Rc::new(mesh(300)) }, ShapeLevel { error: 0.4, mesh: Rc::new(mesh(100)) }])
    }

    fn tris(m: &ShapeMesh) -> usize {
        m.tris.len()
    }

    #[test]
    fn near_shapes_keep_every_triangle_and_far_ones_drop_to_the_coarsest_level_that_is_good_enough() {
        let b = ball();
        let focal = 1000.0;
        // error in pixels = error * focal / distance
        assert_eq!(tris(b.pick(3.0, 1.0, focal, 9.0)), 900, "close: even the middle level would show 17 px");
        assert_eq!(tris(b.pick(10.0, 1.0, focal, 9.0)), 300, "the middle level shows 5 px, the coarsest 40");
        assert_eq!(tris(b.pick(60.0, 1.0, focal, 9.0)), 100, "the coarsest shows 6.7 px");
    }

    #[test]
    fn a_larger_tolerance_switches_sooner_and_zero_turns_it_off() {
        let b = ball();
        let focal = 1000.0;
        let at = |d: f32, tol: f32| tris(b.pick(d, 1.0, focal, tol));
        // the far level's error is 400 / distance pixels
        assert_eq!(at(30.0, 16.0), 100, "13 px is within a 16 px tolerance");
        assert_eq!(at(30.0, 9.0), 300, "13 px is too much for 9 px, the middle level (1.7 px) is fine");
        assert_eq!(at(30.0, 2.0), 300, "the middle level is 1.7 px, within 2");
        assert_eq!(at(20.0, 2.0), 900, "2.5 px is too much for 2 px, so the finest level");
        for d in [0.1, 5.0, 30.0, 5000.0] {
            assert_eq!(at(d, 0.0), 900, "level of detail off keeps the finest at {d}");
            assert_eq!(at(d, -3.0), 900);
        }
    }

    #[test]
    fn the_size_of_the_object_counts_and_a_shape_without_levels_is_untouched() {
        let b = ball();
        assert_eq!(tris(b.pick(60.0, 1.0, 1000.0, 9.0)), 100);
        assert_eq!(tris(b.pick(60.0, 4.0, 1000.0, 9.0)), 300, "four times the size shows four times the error");
        assert_eq!(tris(b.pick(60.0, -4.0, 1000.0, 9.0)), 300, "a mirrored scale is just as large");
        let flat = mesh(50);
        assert_eq!(tris(flat.pick(10_000.0, 1.0, 1000.0, 16.0)), 50);
        assert_eq!(tris(b.pick(0.0, 1.0, 1000.0, 9.0)), 900, "no division by zero when the eye is inside it");
    }

    #[test]
    fn the_field_of_view_follows_the_console_variable_and_the_fov_functions() {
        let mut it = Interp::new();
        assert_eq!(fov_pref(&it), DEFAULT_FOV, "unset means the original's 90");
        for (v, want) in [("90", 90.0), ("75", 75.0), ("110", 110.0), ("45", 45.0), ("5", MIN_FOV), ("1e9", MAX_FOV), ("0", DEFAULT_FOV), ("-30", DEFAULT_FOV), ("junk", DEFAULT_FOV)] {
            it.set_global("cameraFov", v);
            assert_eq!(fov_pref(&it), want, "{v}");
        }
        install(&mut it);
        it.eval_str("setDefaultFov(100);");
        assert_eq!(fov_pref(&it), 100.0, "the player's choice applies at once");
        it.eval_str("$ZoomOn = 1; setFov(45);");
        assert_eq!(fov_pref(&it), 45.0, "the zoom narrows it");
        it.eval_str("setDefaultFov(75);");
        assert_eq!(fov_pref(&it), 45.0, "changing the default while zoomed leaves the zoom alone");
        it.eval_str("$ZoomOn = 0; $pref::Player::defaultFov = 75; setFov($pref::Player::defaultFov);");
        assert_eq!(fov_pref(&it), 75.0, "zooming out goes back to the default");
    }

    #[test]
    fn the_setting_reads_the_console_variable() {
        let mut it = Interp::new();
        assert_eq!(screen_error_pref(&it), DEFAULT_SCREEN_ERROR, "unset means the original's default");
        for (v, want) in [("16", 16.0), ("9", 9.0), ("2", 2.0), ("0", 0.0), ("-5", 0.0), ("1e9", 256.0), ("junk", 0.0)] {
            it.set_global("pref::TS::screenError", v);
            assert_eq!(screen_error_pref(&it), want, "{v}");
        }
    }
}

#[cfg(test)]
mod static_shape_tests {
    use super::*;

    #[test]
    fn a_tsstatic_shape_name_with_a_tilde_means_the_mod_folder() {
        let root = std::env::temp_dir().join(format!("orbz_static_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("fps/data/shapes/buildings")).unwrap();
        std::fs::write(root.join("fps/data/shapes/buildings/b.dts"), b"x").unwrap();
        let mut it = Interp::new();
        it.roots.clear();
        it.add_root(root.clone());
        let f = static_shape_file(&it, "~/data/shapes/buildings/b.dts");
        assert_eq!(f, "fps/data/shapes/buildings/b.dts");
        assert!(it.find_file(&f).is_some(), "the file must be found");
        // a name that is already a path is left alone
        assert_eq!(static_shape_file(&it, "fps/data/shapes/buildings/b.dts"), "fps/data/shapes/buildings/b.dts");
        let _ = std::fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod gpu_scale_tests {
    use super::gpu_adapt;

    fn run(scale: &mut f32, avg: &mut f32, slow: &mut u32, fast: &mut u32, ms: f32, frames: usize) {
        for _ in 0..frames {
            gpu_adapt(scale, avg, slow, fast, ms);
        }
    }

    #[test]
    fn one_hitch_never_lowers_the_picture_size() {
        let (mut scale, mut avg, mut slow, mut fast) = (0.0f32, 0.0f32, 0u32, 0u32);
        run(&mut scale, &mut avg, &mut slow, &mut fast, 5.0, 300);
        run(&mut scale, &mut avg, &mut slow, &mut fast, 400.0, 1);
        run(&mut scale, &mut avg, &mut slow, &mut fast, 5.0, 300);
        assert!(scale <= 0.0 || scale >= 1.0, "scale {}", scale);
    }

    #[test]
    fn a_slow_readback_steps_the_size_down_and_room_to_spare_brings_it_back() {
        let (mut scale, mut avg, mut slow, mut fast) = (0.0f32, 0.0f32, 0u32, 0u32);
        run(&mut scale, &mut avg, &mut slow, &mut fast, 30.0, 60);
        assert_eq!(scale, 0.75);
        // 30 ms at full size is about 17 ms at 0.75: still too slow, so it steps down again, but never below half
        run(&mut scale, &mut avg, &mut slow, &mut fast, 30.0, 200);
        assert_eq!(scale, 0.5);
        run(&mut scale, &mut avg, &mut slow, &mut fast, 30.0, 400);
        assert_eq!(scale, 0.5);
        // the card is fast again: back to 0.75, then to the full picture
        run(&mut scale, &mut avg, &mut slow, &mut fast, 2.0, 400);
        assert_eq!(scale, 1.0);
    }

    #[test]
    fn a_fast_card_stays_at_full_size() {
        let (mut scale, mut avg, mut slow, mut fast) = (0.0f32, 0.0f32, 0u32, 0u32);
        run(&mut scale, &mut avg, &mut slow, &mut fast, 6.0, 1000);
        assert_eq!(scale, 0.0);
    }
}
