//! The audio object the game holds: a shared mixer, a cache of decoded sounds and (on Windows) a
//! `waveOut` output thread that keeps pulling mixed audio.

use crate::mixer::{Handle, Mixer, VoiceSpec};
use crate::vorbis::{self, Pcm};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Files bigger than this are decoded on a background thread (the music tracks, a few hundred ms of work).
/// Sound files bigger than this decode in the background when first played; decoding even a small ogg takes tens of
/// milliseconds, which would show as a frame hitch.
const BACKGROUND_BYTES: u64 = 32_000;

type Cache = Arc<Mutex<HashMap<PathBuf, Option<Arc<Pcm>>>>>;

pub struct Audio {
    pub mixer: Arc<Mutex<Mixer>>,
    cache: Cache,
    device: Option<Device>,
}

impl Audio {
    /// Opens the default output device; without one (or off Windows) the audio still mixes, silently.
    pub fn new() -> Audio {
        let mixer = Arc::new(Mutex::new(Mixer::new()));
        let device = Device::open(mixer.clone());
        Audio { mixer, cache: Arc::new(Mutex::new(HashMap::new())), device }
    }

    /// An audio object with no output device (tests, `-noSound`).
    pub fn silent() -> Audio {
        Audio { mixer: Arc::new(Mutex::new(Mixer::new())), cache: Arc::new(Mutex::new(HashMap::new())), device: None }
    }

    pub fn has_device(&self) -> bool {
        self.device.is_some()
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, Mixer> {
        self.mixer.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn cached(&self, path: &Path) -> Option<Option<Arc<Pcm>>> {
        self.cache.lock().ok()?.get(path).cloned()
    }

    /// Decodes (or fetches from the cache) a sound file.
    pub fn load(&self, path: &Path) -> Option<Arc<Pcm>> {
        if let Some(c) = self.cached(path) {
            return c;
        }
        let pcm = decode_file(path);
        if let Ok(mut c) = self.cache.lock() {
            c.insert(path.to_path_buf(), pcm.clone());
        }
        pcm
    }

    /// Decodes sound files into the cache on a background thread, so their first play needs no decoding.
    pub fn preload(&self, paths: Vec<std::path::PathBuf>) {
        let cache = self.cache.clone();
        let _ = std::thread::Builder::new().name("sound-preload".into()).spawn(move || {
            for p in paths {
                if cache.lock().map(|c| c.contains_key(&p)).unwrap_or(true) {
                    continue;
                }
                let pcm = decode_file(&p);
                if let Ok(mut c) = cache.lock() {
                    c.entry(p).or_insert(pcm);
                }
            }
        });
    }

    /// Starts a sound file and returns its handle (0 when it cannot be played). Small or already decoded
    /// files start at once; big ones decode in the background and start when ready.
    pub fn play_file(&self, path: &Path, spec: VoiceSpec) -> Handle {
        if let Some(c) = self.cached(path) {
            return match c {
                Some(pcm) => self.lock().play(pcm, spec),
                None => 0,
            };
        }
        let big = std::fs::metadata(path).map(|m| m.len() > BACKGROUND_BYTES).unwrap_or(false);
        if !big {
            return match self.load(path) {
                Some(pcm) => self.lock().play(pcm, spec),
                None => 0,
            };
        }
        let h = self.lock().reserve();
        let (mixer, cache, path) = (self.mixer.clone(), self.cache.clone(), path.to_path_buf());
        std::thread::spawn(move || {
            let pcm = decode_file(&path);
            if let Ok(mut c) = cache.lock() {
                c.insert(path, pcm.clone());
            }
            let mut m = mixer.lock().unwrap_or_else(|e| e.into_inner());
            match pcm {
                Some(p) => m.start_reserved(h, p, spec),
                None => m.cancel(h),
            }
        });
        h
    }
}

impl Default for Audio {
    fn default() -> Self {
        Audio::new()
    }
}

fn decode_file(path: &Path) -> Option<Arc<Pcm>> {
    let data = std::fs::read(path).ok()?;
    match vorbis::decode(&data) {
        Ok(p) => Some(Arc::new(p)),
        Err(e) => {
            eprintln!("audio: cannot decode {}: {e}", path.display());
            None
        }
    }
}

/// Keeps the output thread alive; dropping it stops the thread.
pub struct Device {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// closes a device that has no thread of ours (SDL's callback runs on SDL's)
    on_drop: Option<Box<dyn FnOnce() + Send>>,
}

impl Drop for Device {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        if let Some(f) = self.on_drop.take() {
            f();
        }
    }
}

/// macOS and Linux: SDL2's audio, opened at run time (no SDL installed means no sound, not a failure).
#[cfg(not(windows))]
impl Device {
    fn open(mixer: Arc<Mutex<Mixer>>) -> Option<Device> {
        use crate::mixer::OUT_RATE;
        use std::ffi::c_void;

        /// SDL calls this on its audio thread whenever it wants `len` bytes of 16-bit stereo.
        unsafe extern "C" fn fill(user: *mut c_void, stream: *mut u8, len: i32) {
            // SAFETY: `user` is the boxed Arc passed to SDL_OpenAudioDevice, alive until the device is closed
            let mixer = &*(user as *const Arc<Mutex<Mixer>>);
            let samples = (len.max(0) as usize) / 2;
            // SAFETY: SDL hands over a writable buffer of `len` bytes, suitably aligned for 16-bit samples
            let out = std::slice::from_raw_parts_mut(stream as *mut i16, samples);
            match mixer.lock() {
                Ok(mut m) => m.render(out),
                Err(e) => e.into_inner().render(out),
            }
        }

        let sdl = orbz_sdl::init(orbz_sdl::INIT_AUDIO).ok()?;
        let user = Box::into_raw(Box::new(mixer)) as *mut c_void;
        let want = orbz_sdl::AudioSpec { freq: OUT_RATE as i32, format: orbz_sdl::AUDIO_S16SYS, channels: 2, silence: 0, samples: 512, padding: 0, size: 0, callback: Some(fill), userdata: user };
        let mut have = want;
        // SAFETY: valid specs; allowed_changes = 0 makes SDL convert whatever the hardware does to what we asked for
        let dev = {
            let _one_at_a_time = orbz_sdl::serialized();
            unsafe { (sdl.open_audio_device)(std::ptr::null(), 0, &want, &mut have, 0) }
        };
        if dev == 0 {
            // SAFETY: nothing else has the pointer
            drop(unsafe { Box::from_raw(user as *mut Arc<Mutex<Mixer>>) });
            return None;
        }
        // SAFETY: a device id SDL just gave us
        unsafe { (sdl.pause_audio_device)(dev, 0) };
        let user_addr = user as usize;
        let close = move || {
            // SAFETY: closing the device first guarantees the callback no longer runs; then the box is ours again
            unsafe {
                {
                    let _one_at_a_time = orbz_sdl::serialized();
                    (sdl.close_audio_device)(dev);
                }
                drop(Box::from_raw(user_addr as *mut Arc<Mutex<Mixer>>));
            }
        };
        Some(Device { stop: Arc::new(AtomicBool::new(false)), thread: None, on_drop: Some(Box::new(close)) })
    }
}

#[cfg(windows)]
impl Device {
    fn open(mixer: Arc<Mutex<Mixer>>) -> Option<Device> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let s2 = stop.clone();
        let thread = std::thread::Builder::new().name("audio".into()).spawn(move || win::run(mixer, s2, tx)).ok()?;
        if rx.recv().unwrap_or(false) {
            Some(Device { stop, thread: Some(thread), on_drop: None })
        } else {
            let _ = thread.join();
            None
        }
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::mixer::OUT_RATE;
    use std::ffi::c_void;

    #[repr(C, packed)]
    struct WaveFormat {
        tag: u16,
        channels: u16,
        rate: u32,
        bytes_per_sec: u32,
        align: u16,
        bits: u16,
        extra: u16,
    }

    #[repr(C)]
    struct WaveHdr {
        data: *mut u8,
        length: u32,
        recorded: u32,
        user: usize,
        flags: u32,
        loops: u32,
        next: *mut WaveHdr,
        reserved: usize,
    }

    const WAVE_MAPPER: u32 = 0xFFFF_FFFF;
    const WHDR_DONE: u32 = 1;

    #[link(name = "winmm")]
    extern "system" {
        fn waveOutOpen(h: *mut *mut c_void, device: u32, fmt: *const WaveFormat, cb: usize, inst: usize, flags: u32) -> u32;
        fn waveOutPrepareHeader(h: *mut c_void, hdr: *mut WaveHdr, size: u32) -> u32;
        fn waveOutUnprepareHeader(h: *mut c_void, hdr: *mut WaveHdr, size: u32) -> u32;
        fn waveOutWrite(h: *mut c_void, hdr: *mut WaveHdr, size: u32) -> u32;
        fn waveOutReset(h: *mut c_void) -> u32;
        fn waveOutClose(h: *mut c_void) -> u32;
    }

    const FRAMES: usize = 512;
    const BUFFERS: usize = 6;

    pub fn run(mixer: Arc<Mutex<Mixer>>, stop: Arc<AtomicBool>, ready: std::sync::mpsc::Sender<bool>) {
        unsafe {
            let fmt = WaveFormat { tag: 1, channels: 2, rate: OUT_RATE, bytes_per_sec: OUT_RATE * 4, align: 4, bits: 16, extra: 0 };
            let mut h: *mut c_void = std::ptr::null_mut();
            if waveOutOpen(&mut h, WAVE_MAPPER, &fmt, 0, 0, 0) != 0 || h.is_null() {
                let _ = ready.send(false);
                return;
            }
            let mut bufs: Vec<Vec<i16>> = (0..BUFFERS).map(|_| vec![0i16; FRAMES * 2]).collect();
            let mut hdrs: Vec<Box<WaveHdr>> = bufs
                .iter_mut()
                .map(|b| Box::new(WaveHdr { data: b.as_mut_ptr() as *mut u8, length: (FRAMES * 4) as u32, recorded: 0, user: 0, flags: 0, loops: 0, next: std::ptr::null_mut(), reserved: 0 }))
                .collect();
            let hdr_size = std::mem::size_of::<WaveHdr>() as u32;
            for hd in hdrs.iter_mut() {
                waveOutPrepareHeader(h, &mut **hd, hdr_size);
            }
            let _ = ready.send(true);
            // `queued[i]` is false until the buffer has been handed to the driver the first time
            let mut queued = [false; BUFFERS];
            while !stop.load(Ordering::SeqCst) {
                for i in 0..BUFFERS {
                    let hd: &mut WaveHdr = &mut hdrs[i];
                    if !queued[i] || std::ptr::read_volatile(&hd.flags) & WHDR_DONE != 0 {
                        {
                            let mut m = mixer.lock().unwrap_or_else(|e| e.into_inner());
                            m.render(&mut bufs[i]);
                        }
                        waveOutWrite(h, hd, hdr_size);
                        queued[i] = true;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
            waveOutReset(h);
            for hd in hdrs.iter_mut() {
                waveOutUnprepareHeader(h, &mut **hd, hdr_size);
            }
            waveOutClose(h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_audio_object_loads_and_mixes_real_files_when_present() {
        let dir = std::env::var("ORBZ_SOUND_DIR").ok();
        let Some(dir) = dir else { return };
        let a = Audio::silent();
        let h = a.play_file(&Path::new(&dir).join("accelerator.ogg"), VoiceSpec::default());
        assert!(h != 0);
        let mut out = vec![0i16; 2 * 4410];
        a.lock().render(&mut out);
        assert!(out.iter().any(|&s| s != 0));
        // a missing file gives handle 0 and plays nothing
        assert_eq!(a.play_file(&Path::new(&dir).join("nope.ogg"), VoiceSpec::default()), 0);
    }

    #[test]
    fn preloaded_files_are_in_the_cache_before_they_are_played() {
        let Some(dir) = std::env::var("ORBZ_SOUND_DIR").ok() else { return };
        let path = Path::new(&dir).join("accelerator.ogg");
        let a = Audio::silent();
        a.preload(vec![path.clone(), Path::new(&dir).join("nope.ogg")]);
        let start = std::time::Instant::now();
        while a.cached(&path).is_none() {
            assert!(start.elapsed().as_secs() < 10, "the preload never finished");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let first = a.cached(&path).unwrap().expect("decoded");
        // loading it now returns the very same decoded data
        assert!(Arc::ptr_eq(&first, &a.load(&path).unwrap()));
        // a file that cannot be decoded is remembered as such, not retried
        while a.cached(&Path::new(&dir).join("nope.ogg")).is_none() {
            assert!(start.elapsed().as_secs() < 10);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}
