//! Software mixer: decoded sounds in, interleaved 16-bit stereo out.
//!
//! The mixer knows nothing about devices or scripts. A device thread (or a test) calls [`Mixer::render`]
//! to pull audio; the game thread starts and stops voices through the same object behind a mutex.

use crate::vorbis::Pcm;
use std::collections::HashSet;
use std::sync::Arc;

/// Output sample rate of the mixer.
pub const OUT_RATE: u32 = 44_100;
/// Number of channel types (the script's `$GuiAudioType` etc. are small integers).
pub const CHANNEL_TYPES: usize = 9;

pub type Handle = u32;

/// Where a positional voice sits and how it falls off (OpenAL "inverse distance clamped").
#[derive(Clone, Copy, Debug)]
pub struct Spatial {
    pub pos: [f32; 3],
    pub ref_dist: f32,
    pub max_dist: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct VoiceSpec {
    /// the channel type (gui, sim, music, voice …) whose volume scales this voice
    pub class: usize,
    pub volume: f32,
    pub looping: bool,
    pub spatial: Option<Spatial>,
}

impl Default for VoiceSpec {
    fn default() -> Self {
        VoiceSpec { class: 0, volume: 1.0, looping: false, spatial: None }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Listener {
    pub pos: [f32; 3],
    /// unit vector pointing to the listener's right
    pub right: [f32; 3],
}

impl Default for Listener {
    fn default() -> Self {
        Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0] }
    }
}

struct Voice {
    handle: Handle,
    pcm: Arc<Pcm>,
    pos: f64,
    step: f64,
    spec: VoiceSpec,
}

pub struct Mixer {
    voices: Vec<Voice>,
    /// handles whose file is still being decoded on a background thread
    pending: HashSet<Handle>,
    next: Handle,
    pub channel_volume: [f32; CHANNEL_TYPES],
    pub master: f32,
    pub listener: Listener,
    acc: Vec<f32>,
}

impl Default for Mixer {
    fn default() -> Self {
        Mixer::new()
    }
}

/// Gain of a positional voice at distance `d`.
pub fn distance_gain(d: f32, reference: f32, max: f32) -> f32 {
    let reference = reference.max(0.01);
    if d > max {
        return 0.0;
    }
    reference / (reference + (d.max(reference) - reference))
}

/// Per-ear gains of a voice: volume, channel and master level, distance falloff and constant-power pan.
fn gains(spec: &VoiceSpec, l: &Listener, channel_volume: &[f32; CHANNEL_TYPES], master: f32) -> (f32, f32) {
    let mut g = spec.volume * channel_volume[spec.class.min(CHANNEL_TYPES - 1)] * master;
    let mut pan = 0.0f32;
    if let Some(s) = &spec.spatial {
        let d = [s.pos[0] - l.pos[0], s.pos[1] - l.pos[1], s.pos[2] - l.pos[2]];
        let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        g *= distance_gain(dist, s.ref_dist, s.max_dist);
        if dist > 1e-3 {
            pan = (d[0] * l.right[0] + d[1] * l.right[1] + d[2] * l.right[2]) / dist;
            // a sound right next to the listener should not slam to one side
            pan *= (dist / s.ref_dist.max(1.0)).min(1.0);
        }
    }
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (g * a.cos() * std::f32::consts::SQRT_2, g * a.sin() * std::f32::consts::SQRT_2)
}

impl Mixer {
    pub fn new() -> Mixer {
        Mixer { voices: Vec::new(), pending: HashSet::new(), next: 1, channel_volume: [1.0; CHANNEL_TYPES], master: 1.0, listener: Listener::default(), acc: Vec::new() }
    }

    /// Reserves a handle without a sound yet (used while a big file decodes in the background).
    pub fn reserve(&mut self) -> Handle {
        let h = self.next;
        self.next = self.next.wrapping_add(1).max(1);
        self.pending.insert(h);
        h
    }

    /// Starts a voice on a handle from [`Mixer::reserve`]; does nothing if the handle was stopped meanwhile.
    pub fn start_reserved(&mut self, h: Handle, pcm: Arc<Pcm>, spec: VoiceSpec) {
        if self.pending.remove(&h) {
            self.push(h, pcm, spec);
        }
    }

    pub fn play(&mut self, pcm: Arc<Pcm>, spec: VoiceSpec) -> Handle {
        let h = self.next;
        self.next = self.next.wrapping_add(1).max(1);
        self.push(h, pcm, spec);
        h
    }

    fn push(&mut self, handle: Handle, pcm: Arc<Pcm>, spec: VoiceSpec) {
        if pcm.frames() == 0 || pcm.channels == 0 || pcm.channels > 2 {
            return;
        }
        let step = pcm.rate as f64 / OUT_RATE as f64;
        self.voices.push(Voice { handle, pcm, pos: 0.0, step, spec });
    }

    /// Gives up a handle (a failed background load).
    pub fn cancel(&mut self, h: Handle) {
        self.pending.remove(&h);
    }

    pub fn stop(&mut self, h: Handle) {
        self.pending.remove(&h);
        self.voices.retain(|v| v.handle != h);
    }

    pub fn stop_all(&mut self) {
        self.pending.clear();
        self.voices.clear();
    }

    pub fn is_playing(&self, h: Handle) -> bool {
        h != 0 && (self.pending.contains(&h) || self.voices.iter().any(|v| v.handle == h))
    }

    pub fn voice_count(&self) -> usize {
        self.voices.len()
    }

    /// Moves a positional voice (a sound attached to a moving object).
    pub fn set_position(&mut self, h: Handle, pos: [f32; 3]) {
        if let Some(v) = self.voices.iter_mut().find(|v| v.handle == h) {
            if let Some(s) = v.spec.spatial.as_mut() {
                s.pos = pos;
            }
        }
    }

    pub fn set_channel_volume(&mut self, class: usize, v: f32) {
        if class < CHANNEL_TYPES {
            self.channel_volume[class] = v.clamp(0.0, 1.0);
        }
    }

    /// Mixes `out.len() / 2` stereo frames.
    pub fn render(&mut self, out: &mut [i16]) {
        let frames = out.len() / 2;
        self.acc.clear();
        self.acc.resize(frames * 2, 0.0);
        let mut acc = std::mem::take(&mut self.acc);
        let mut finished = Vec::new();
        for (vi, v) in self.voices.iter_mut().enumerate() {
            let spec = v.spec;
            let (gl, gr) = gains(&spec, &self.listener, &self.channel_volume, self.master);
            let pcm = &v.pcm;
            let n = pcm.frames();
            let ch = pcm.channels;
            let sample = |i: usize, c: usize| -> f32 { pcm.samples[i * ch + c.min(ch - 1)] as f32 * (1.0 / 32768.0) };
            let mut done = false;
            for f in 0..frames {
                let i = v.pos as usize;
                if i >= n {
                    if spec.looping {
                        v.pos -= n as f64;
                        continue;
                    }
                    done = true;
                    break;
                }
                let t = (v.pos - i as f64) as f32;
                let j = if i + 1 < n { i + 1 } else if spec.looping { 0 } else { i };
                let l = sample(i, 0) * (1.0 - t) + sample(j, 0) * t;
                let r = if ch == 1 { l } else { sample(i, 1) * (1.0 - t) + sample(j, 1) * t };
                acc[2 * f] += l * gl;
                acc[2 * f + 1] += r * gr;
                v.pos += v.step;
            }
            if !spec.looping && v.pos as usize >= n {
                done = true;
            }
            if done {
                finished.push(vi);
            }
        }
        for vi in finished.into_iter().rev() {
            self.voices.swap_remove(vi);
        }
        for (o, a) in out.iter_mut().zip(acc.iter()) {
            // soft clip keeps a pile-up of sounds from turning into harsh distortion
            let x = *a;
            let y = if x.abs() <= 0.8 { x } else { x.signum() * (0.8 + 0.2 * ((x.abs() - 0.8) / 0.2).tanh()) };
            *o = (y * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
        }
        self.acc = acc;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, secs: f32, freq: f32) -> Arc<Pcm> {
        let n = (rate as f32 * secs) as usize;
        let samples = (0..n).map(|i| ((i as f32 * freq * std::f32::consts::TAU / rate as f32).sin() * 16000.0) as i16).collect();
        Arc::new(Pcm { channels: 1, rate, samples })
    }

    fn peak(buf: &[i16], ch: usize) -> i32 {
        buf.chunks(2).map(|f| (f[ch] as i32).abs()).max().unwrap_or(0)
    }

    #[test]
    fn a_voice_plays_to_its_end_and_is_dropped() {
        let mut m = Mixer::new();
        let h = m.play(tone(22050, 0.1, 440.0), VoiceSpec::default());
        assert!(m.is_playing(h));
        let mut buf = vec![0i16; 2 * 4410 * 2];
        m.render(&mut buf);
        assert!(!m.is_playing(h));
        assert!(peak(&buf[..2 * 4410], 0) > 5000);
        assert_eq!(peak(&buf[2 * 4410 + 2 * 100..], 0), 0, "silence after the sound ends");
    }

    #[test]
    fn resampling_keeps_the_duration() {
        let mut m = Mixer::new();
        m.play(tone(22050, 1.0, 440.0), VoiceSpec::default());
        let mut buf = vec![0i16; 2 * 44100];
        m.render(&mut buf);
        // nothing left: exactly one second of 44.1 kHz output consumed one second of 22.05 kHz input
        assert_eq!(m.voice_count(), 0);
        assert!(peak(&buf[2 * 44000..], 0) > 1000, "still sounding just before the end");
    }

    #[test]
    fn looping_voices_keep_going() {
        let mut m = Mixer::new();
        let h = m.play(tone(44100, 0.05, 440.0), VoiceSpec { looping: true, ..Default::default() });
        let mut buf = vec![0i16; 2 * 44100];
        m.render(&mut buf);
        assert!(m.is_playing(h));
        assert!(peak(&buf[2 * 40000..], 0) > 5000);
        m.stop(h);
        assert!(!m.is_playing(h));
    }

    #[test]
    fn channel_and_master_volume_scale_the_output() {
        let mut m = Mixer::new();
        m.play(tone(44100, 0.2, 440.0), VoiceSpec { class: 2, ..Default::default() });
        let mut full = vec![0i16; 2 * 2000];
        m.render(&mut full);
        let mut m = Mixer::new();
        m.set_channel_volume(2, 0.5);
        m.master = 0.5;
        m.play(tone(44100, 0.2, 440.0), VoiceSpec { class: 2, ..Default::default() });
        let mut quiet = vec![0i16; 2 * 2000];
        m.render(&mut quiet);
        let (a, b) = (peak(&full, 0) as f32, peak(&quiet, 0) as f32);
        assert!((b / a - 0.25).abs() < 0.03, "{a} {b}");
    }

    #[test]
    fn positional_voices_pan_and_fade_with_distance() {
        let mut m = Mixer::new();
        let sp = |x: f32| VoiceSpec { spatial: Some(Spatial { pos: [x, 10.0, 0.0], ref_dist: 10.0, max_dist: 100.0 }), looping: true, ..Default::default() };
        let h = m.play(tone(44100, 0.1, 440.0), sp(30.0));
        let mut buf = vec![0i16; 2 * 2000];
        m.render(&mut buf);
        assert!(peak(&buf, 1) > 3 * peak(&buf, 0), "a source on the right is louder in the right ear");
        m.stop(h);
        m.play(tone(44100, 0.1, 440.0), VoiceSpec { spatial: Some(Spatial { pos: [0.0, 10.0, 0.0], ref_dist: 10.0, max_dist: 100.0 }), looping: true, ..Default::default() });
        let mut near = vec![0i16; 2 * 2000];
        m.render(&mut near);
        m.stop_all();
        m.play(tone(44100, 0.1, 440.0), VoiceSpec { spatial: Some(Spatial { pos: [0.0, 50.0, 0.0], ref_dist: 10.0, max_dist: 100.0 }), looping: true, ..Default::default() });
        let mut far = vec![0i16; 2 * 2000];
        m.render(&mut far);
        let (n, f) = (peak(&near, 0) as f32, peak(&far, 0) as f32);
        assert!((f / n - 0.25).abs() < 0.05, "inverse distance: 10 m reference at 50 m gives a quarter ({n} {f})");
        m.stop_all();
        m.play(tone(44100, 0.1, 440.0), VoiceSpec { spatial: Some(Spatial { pos: [0.0, 500.0, 0.0], ref_dist: 10.0, max_dist: 100.0 }), looping: true, ..Default::default() });
        let mut gone = vec![0i16; 2 * 2000];
        m.render(&mut gone);
        assert_eq!(peak(&gone, 0), 0, "beyond the maximum distance nothing is heard");
    }

    #[test]
    fn reserved_handles_start_when_the_sound_arrives() {
        let mut m = Mixer::new();
        let h = m.reserve();
        assert!(m.is_playing(h));
        m.start_reserved(h, tone(44100, 0.1, 440.0), VoiceSpec::default());
        assert_eq!(m.voice_count(), 1);
        let h2 = m.reserve();
        m.stop(h2);
        m.start_reserved(h2, tone(44100, 0.1, 440.0), VoiceSpec::default());
        assert_eq!(m.voice_count(), 1, "a stopped reservation never starts");
    }
}
