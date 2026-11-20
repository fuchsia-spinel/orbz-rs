//! Script-facing audio: `alxPlay` and friends, sounds attached to objects (`playAudio`), connection
//! sounds (`play2D`/`play3D`), the ambient `AudioEmitter`s of a mission and the listener that follows
//! the camera. The decoding and mixing live in `orbz-audio`.

use crate::objs::{cam_eye, render_xform};
use crate::scene;
use orbz_audio::{Audio, Handle, Spatial, VoiceSpec};
use orbz_world::math::V3;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use torquescript::{Interp, ObjId, Value};

pub struct AudioState {
    pub audio: Audio,
    /// sound per (object, slot) started by `playAudio`
    slots: RefCell<HashMap<(ObjId, i64), Handle>>,
    /// positional sounds that follow an object
    attached: RefCell<Vec<(Handle, ObjId)>>,
    /// looping voice per `AudioEmitter` object (0 when its file could not be played)
    emitters: RefCell<HashMap<ObjId, Handle>>,
    last_scan: Cell<u64>,
    /// `ORBZ_AUDIO_RAW`: with no output device, the mix is written to this file (16-bit stereo, 44.1 kHz) as the clock advances
    capture: RefCell<Option<(std::fs::File, u64)>>,
}

fn st(it: &Interp) -> Rc<AudioState> {
    it.ext_get::<AudioState>().expect("audio not installed")
}

/// A sound a profile (or emitter) describes.
struct Sound {
    path: PathBuf,
    spec: VoiceSpec,
    is_3d: bool,
    reference: f32,
    max: f32,
}

fn num(a: &[Value], i: usize) -> f64 {
    a.get(i).map(|v| v.as_num()).unwrap_or(0.0)
}

fn nonempty(v: Value) -> Option<String> {
    let s = v.as_string();
    if s.trim().is_empty() {
        None
    } else {
        Some(s)
    }
}

fn float_field(it: &Interp, id: Option<ObjId>, key: &str, default: f32) -> f32 {
    id.and_then(|i| nonempty(it.get_field(i, key))).and_then(|s| s.trim().parse::<f32>().ok()).unwrap_or(default)
}

fn parse_v3(s: &str) -> Option<V3> {
    let n: Vec<f32> = s.split_whitespace().filter_map(|t| t.parse().ok()).collect();
    if n.len() >= 3 {
        Some(V3 { x: n[0], y: n[1], z: n[2] })
    } else {
        None
    }
}

/// Disk path of a sound file named as the scripts name it (`~/data/sound/x.ogg`, extension optional).
fn resolve(it: &Interp, name: &str) -> Option<PathBuf> {
    let mut n = name.trim().replace('\\', "/");
    if let Some(r) = n.strip_prefix("~/").or_else(|| n.strip_prefix("./")) {
        n = format!("fps/{r}");
    }
    for cand in [n.clone(), format!("{n}.ogg")] {
        if let Some(p) = it.find_file(&cand) {
            return Some(p);
        }
    }
    if std::env::var_os("ORBZ_DEBUG").is_some() {
        eprintln!("audio: cannot find {name}");
    }
    None
}

/// Reads the description fields (an `AudioDescription` object) into a spec.
fn describe_with(it: &Interp, path: PathBuf, desc: Option<ObjId>) -> Sound {
    let is_3d = float_field(it, desc, "is3d", 0.0) != 0.0;
    Sound {
        path,
        spec: VoiceSpec {
            class: float_field(it, desc, "type", 0.0).max(0.0) as usize,
            volume: float_field(it, desc, "volume", 1.0),
            looping: float_field(it, desc, "islooping", 0.0) != 0.0,
            spatial: None,
        },
        is_3d,
        reference: float_field(it, desc, "referencedistance", 1.0),
        max: float_field(it, desc, "maxdistance", 100.0),
    }
}

/// An `AudioProfile` datablock (by name or id) as a sound.
fn profile_sound(it: &Interp, prof: &Value) -> Option<Sound> {
    let id = it.find_object(prof)?;
    let file = nonempty(it.get_field(id, "filename"))?;
    let path = resolve(it, &file)?;
    let desc = it.find_object(&it.get_field(id, "description"));
    Some(describe_with(it, path, desc))
}

fn start(it: &Interp, snd: &Sound, pos: Option<V3>) -> Handle {
    let mut spec = snd.spec;
    if snd.is_3d {
        if let Some(p) = pos {
            spec.spatial = Some(Spatial { pos: [p.x, p.y, p.z], ref_dist: snd.reference, max_dist: snd.max });
        }
    }
    let h = st(it).audio.play_file(&snd.path, spec);
    if std::env::var_os("ORBZ_AUDIO_LOG").is_some() {
        eprintln!("audio: t={} play {} -> {} class {} vol {} loop {} 3d {:?}", it.sim_time, snd.path.display(), h, spec.class, spec.volume, spec.looping, spec.spatial.map(|s| (s.pos, s.ref_dist, s.max_dist)));
    }
    h
}

fn play_profile(it: &Interp, prof: &Value, pos: Option<V3>) -> Handle {
    match profile_sound(it, prof) {
        Some(s) => start(it, &s, pos),
        None => 0,
    }
}

/// The small `.ogg` files under `dir` (the effects), at most a few levels down.
fn collect_sounds(dir: &std::path::Path, out: &mut Vec<PathBuf>, depth: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        if p.is_dir() {
            if depth < 3 {
                collect_sounds(&p, out, depth + 1);
            }
        } else if p.extension().map(|x| x.eq_ignore_ascii_case("ogg")).unwrap_or(false) && e.metadata().map(|m| m.len() <= 400_000).unwrap_or(false) {
            out.push(p);
        }
    }
}

pub fn install(it: &mut Interp) {
    let audio = if std::env::var_os("ORBZ_NO_SOUND").is_some() { Audio::silent() } else { Audio::new() };
    // decode the effects in the background so that the first play of one is not a hitch (music is big and decodes
    // when it is first needed)
    if audio.has_device() {
        let mut files = Vec::new();
        for root in &it.roots {
            collect_sounds(&root.join("fps").join("data").join("sound"), &mut files, 0);
        }
        audio.preload(files);
    }
    it.ext_insert(Rc::new(AudioState {
        audio,
        slots: RefCell::new(HashMap::new()),
        attached: RefCell::new(Vec::new()),
        emitters: RefCell::new(HashMap::new()),
        last_scan: Cell::new(0),
        capture: RefCell::new(std::env::var_os("ORBZ_AUDIO_RAW").and_then(|p| std::fs::File::create(p).ok()).map(|f| (f, 0))),
    }));

    it.register_fn("OpenALInitDriver", |_, _| Value::from(1.0));
    it.register_fn("OpenALShutdownDriver", |it, _| {
        let s = st(it);
        s.audio.lock().stop_all();
        s.slots.borrow_mut().clear();
        s.attached.borrow_mut().clear();
        s.emitters.borrow_mut().clear();
        Value::default()
    });
    it.register_fn("alxStopAll", |it, _| {
        let s = st(it);
        s.audio.lock().stop_all();
        s.slots.borrow_mut().clear();
        s.attached.borrow_mut().clear();
        // emitters start again on the next scan
        s.emitters.borrow_mut().clear();
        s.last_scan.set(0);
        Value::default()
    });
    it.register_fn("alxStop", |it, a| {
        st(it).audio.lock().stop(num(a, 0) as u32);
        Value::default()
    });
    it.register_fn("alxIsPlaying", |it, a| Value::from(st(it).audio.lock().is_playing(num(a, 0) as u32) as i32 as f64));
    it.register_fn("alxSetChannelVolume", |it, a| {
        st(it).audio.lock().set_channel_volume(num(a, 0).max(0.0) as usize, num(a, 1) as f32);
        Value::default()
    });
    it.register_fn("alxGetChannelVolume", |it, a| {
        let m = st(it).audio.lock().channel_volume.get(num(a, 0).max(0.0) as usize).copied().unwrap_or(1.0);
        Value::from(m as f64)
    });
    // alxListenerf(AL_GAIN_LINEAR, v): the master volume
    it.register_fn("alxListenerf", |it, a| {
        let which = a.first().map(|v| v.as_string()).unwrap_or_default().to_ascii_uppercase();
        if which.contains("GAIN") || which.is_empty() {
            st(it).audio.lock().master = (num(a, 1) as f32).clamp(0.0, 1.0);
        }
        Value::default()
    });
    it.register_fn("alxGetListenerf", |it, _| Value::from(st(it).audio.lock().master as f64));
    // alxPlay(profile [, x, y, z])
    it.register_fn("alxPlay", |it, a| {
        let Some(prof) = a.first() else { return Value::from(0.0) };
        let pos = if a.len() >= 4 { Some(V3 { x: num(a, 1) as f32, y: num(a, 2) as f32, z: num(a, 3) as f32 }) } else { None };
        Value::from(play_profile(it, prof, pos) as f64)
    });

    // sounds attached to an object, one per slot: a new sound in a slot replaces the old one. On a host the clients that
    // have the object as a ghost are told too (their copy of the object plays it).
    it.register_method("SceneObject", "playAudio", |it, this, a| {
        let slot = num(a, 0) as i64;
        crate::net::note_sound(it, this, slot, a.get(1));
        play_on(it, this, slot, a.get(1));
        Value::default()
    });
    it.register_method("SceneObject", "stopAudio", |it, this, a| {
        let slot = num(a, 0) as i64;
        crate::net::note_sound(it, this, slot, None);
        stop_on(it, this, slot);
        Value::default()
    });

    // GameConnection::play2D(profile) / play3D(profile, transform): a sound for that player only, so a remote
    // player's is sent to that player's game instead of being played here
    it.register_method("GameConnection", "play2D", |it, this, a| {
        if let Some(p) = a.first() {
            if crate::net::send_sound(it, this, p, None) {
                return Value::default();
            }
            play_profile(it, p, None);
        }
        Value::default()
    });
    it.register_method("GameConnection", "play3D", |it, this, a| {
        if let Some(p) = a.first() {
            let pos = a.get(1).and_then(|t| parse_v3(&t.as_string()));
            if crate::net::send_sound(it, this, p, pos.map(|v| [v.x, v.y, v.z])) {
                return Value::default();
            }
            play_profile(it, p, pos);
        }
        Value::default()
    });
}

/// Starts `prof` on object `this`, in `slot`, replacing what the slot played (`playAudio`).
pub fn play_on(it: &Interp, this: ObjId, slot: i64, prof: Option<&Value>) {
    let s = st(it);
    let old = s.slots.borrow_mut().remove(&(this, slot));
    if let Some(old) = old {
        s.audio.lock().stop(old);
    }
    let Some(prof) = prof else { return };
    let Some(snd) = profile_sound(it, prof) else { return };
    let pos = render_xform(it, this).p;
    let h = start(it, &snd, Some(pos));
    if h != 0 {
        s.slots.borrow_mut().insert((this, slot), h);
        if snd.is_3d {
            s.attached.borrow_mut().push((h, this));
        }
    }
}

/// `stopAudio`.
pub fn stop_on(it: &Interp, this: ObjId, slot: i64) {
    let s = st(it);
    let old = s.slots.borrow_mut().remove(&(this, slot));
    if let Some(old) = old {
        s.audio.lock().stop(old);
    }
}

/// Whether the sound `playAudio` put in `slot` of `this` is still playing.
#[cfg(test)]
pub fn playing_on(it: &Interp, this: ObjId, slot: i64) -> bool {
    let s = st(it);
    let h = s.slots.borrow().get(&(this, slot)).copied();
    h.map(|h| s.audio.lock().is_playing(h)).unwrap_or(false)
}

/// The loudest sample of the next 2048 frames of the mix (the voices advance as it is read).
#[cfg(test)]
pub fn peak_of_next_mix(it: &Interp) -> i32 {
    let mut buf = vec![0i16; 2 * 2048];
    st(it).audio.lock().render(&mut buf);
    buf.iter().map(|v| (*v as i32).abs()).max().unwrap_or(0)
}

/// A one-shot sound that came over the network for this player (`play2D`/`play3D` on the host).
pub fn play_here(it: &Interp, prof: &Value, pos: Option<[f32; 3]>) {
    play_profile(it, prof, pos.map(|p| V3 { x: p[0], y: p[1], z: p[2] }));
}

/// Once per frame: the listener follows the camera, attached sounds follow their objects and the
/// mission's ambient emitters come and go with their objects.
pub fn tick(it: &mut Interp) {
    let s = st(it);
    if let Some((f, done)) = s.capture.borrow_mut().as_mut() {
        use std::io::Write;
        let want = it.sim_time * 44_100 / 1000;
        while *done < want {
            let n = ((want - *done) as usize).min(4096);
            let mut buf = vec![0i16; n * 2];
            s.audio.lock().render(&mut buf);
            let bytes: Vec<u8> = buf.iter().flat_map(|v| v.to_le_bytes()).collect();
            let _ = f.write_all(&bytes);
            *done += n as u64;
        }
    }
    if let Some(view) = scene::view_object(it) {
        let eye = cam_eye(it, view);
        let r = eye.col(0).norm();
        let mut m = s.audio.lock();
        m.listener.pos = [eye.p.x, eye.p.y, eye.p.z];
        m.listener.right = [r.x, r.y, r.z];
    }
    // sounds that ride on objects
    {
        let mut att = s.attached.borrow_mut();
        if !att.is_empty() {
            let mut m = s.audio.lock();
            att.retain(|(h, o)| {
                if it.objects.contains_key(o) && m.is_playing(*h) {
                    let p = render_xform(it, *o).p;
                    m.set_position(*h, [p.x, p.y, p.z]);
                    true
                } else {
                    false
                }
            });
        }
    }
    // emitters and housekeeping a few times a second
    if it.sim_time.saturating_sub(s.last_scan.get()) < 250 {
        return;
    }
    s.last_scan.set(it.sim_time.max(1));
    {
        let mut slots = s.slots.borrow_mut();
        if !slots.is_empty() {
            let m = s.audio.lock();
            slots.retain(|_, h| m.is_playing(*h));
        }
    }
    let live: Vec<ObjId> = it.objects.iter().filter(|(_, o)| !o.datablock && o.class.eq_ignore_ascii_case("AudioEmitter")).map(|(id, _)| *id).collect();
    let gone: Vec<(ObjId, Handle)> = s.emitters.borrow().iter().filter(|(id, _)| !live.contains(id)).map(|(i, h)| (*i, *h)).collect();
    for (id, h) in gone {
        s.emitters.borrow_mut().remove(&id);
        s.audio.lock().stop(h);
    }
    for id in live {
        if s.emitters.borrow().contains_key(&id) {
            continue;
        }
        let h = start_emitter(it, id);
        s.emitters.borrow_mut().insert(id, h);
    }
}

fn start_emitter(it: &Interp, id: ObjId) -> Handle {
    let f = |k: &str| it.get_field(id, k);
    let pos = parse_v3(&f("position").as_string());
    let snd = if f("useprofiledescription").as_bool() {
        // the emitter borrows its settings from a profile
        profile_sound(it, &f("profile"))
    } else {
        nonempty(f("filename")).and_then(|file| resolve(it, &file)).map(|path| Sound {
            path,
            spec: VoiceSpec { class: 2, volume: float_field(it, Some(id), "volume", 1.0), looping: float_field(it, Some(id), "islooping", 1.0) != 0.0, spatial: None },
            is_3d: float_field(it, Some(id), "is3d", 1.0) != 0.0,
            reference: float_field(it, Some(id), "referencedistance", 1.0),
            max: float_field(it, Some(id), "maxdistance", 100.0),
        })
    };
    match snd {
        Some(s) => start(it, &s, pos),
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_play_profiles_through_the_mixer() {
        let dir = std::env::temp_dir().join(format!("orbz-audio-test-{}", std::process::id()));
        let snd = dir.join("fps/data/sound");
        std::fs::create_dir_all(&snd).unwrap();
        std::fs::write(snd.join("tone.ogg"), include_bytes!("../../orbz-audio/tests/data/tone.ogg")).unwrap();
        let mut it = Interp::new();
        it.roots.push(dir.clone());
        crate::install(&mut it);
        it.eval_str(
            r#"
            new AudioDescription(DescGui) { volume = "1"; isLooping = "0"; is3D = "0"; type = 1; };
            new AudioDescription(DescFar) { volume = "1"; isLooping = "0"; is3D = "1"; type = 2; referenceDistance = "10"; maxDistance = "50"; };
            new AudioProfile(ToneGui) { fileName = "~/data/sound/tone.ogg"; description = "DescGui"; };
            new AudioProfile(ToneFar) { fileName = "~/data/sound/tone.ogg"; description = "DescFar"; };
            new AudioProfile(Missing) { fileName = "~/data/sound/nope.ogg"; description = "DescGui"; };
            $a = alxPlay(ToneGui);
            $aPlaying = alxIsPlaying($a);
            $m = alxPlay(Missing);
            $near = alxPlay(ToneFar, 0, 5, 0);
            $far = alxPlay(ToneFar, 0, 400, 0);
            alxSetChannelVolume(1, 0.25);
            $vol = alxGetChannelVolume(1);
            "#,
        );
        let g = |it: &Interp, n: &str| it.get_global(n).as_num();
        assert!(g(&it, "a") > 0.0 && g(&it, "aPlaying") == 1.0);
        assert_eq!(g(&it, "m"), 0.0, "a missing file plays nothing");
        assert!(g(&it, "near") > 0.0);
        assert!((g(&it, "vol") - 0.25).abs() < 1e-6);
        let s = st(&it);
        let mut buf = vec![0i16; 2 * 2048];
        s.audio.lock().render(&mut buf);
        let peak = buf.iter().map(|v| (*v as i32).abs()).max().unwrap();
        assert!(peak > 100, "something is audible ({peak})");
        // the far source is beyond its maximum distance and contributes nothing: stop the others and listen
        it.eval_str("alxStopAll();");
        it.eval_str("$f = alxPlay(ToneFar, 0, 400, 0);");
        let far = g(&it, "f") as u32;
        let mut buf = vec![0i16; 2 * 2048];
        s.audio.lock().render(&mut buf);
        assert!(far > 0 && buf.iter().all(|v| *v == 0), "inaudible beyond the maximum distance");
        it.eval_str("alxStopAll();");
        assert!(!s.audio.lock().is_playing(far));
        let _ = std::fs::remove_dir_all(dir);
    }
}
