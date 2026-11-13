//! The decoder against a small stream made by libvorbis (0.2 s of a 440 Hz sine, mono, 22.05 kHz).

use orbz_audio::vorbis;

#[test]
fn decodes_a_libvorbis_stream() {
    let pcm = vorbis::decode(include_bytes!("data/tone.ogg")).expect("decodes");
    assert_eq!((pcm.channels, pcm.rate), (1, 22050));
    // the stream's own granule position says how long it is
    assert_eq!(pcm.frames(), 4410);
    // a 440 Hz sine crosses zero about 176 times (two per cycle) in 0.2 s
    let s = &pcm.samples;
    let crossings = s.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
    assert!((170..=180).contains(&crossings), "{crossings} zero crossings");
    let peak = s.iter().map(|v| (*v as i32).abs()).max().unwrap();
    assert!(peak > 2000, "peak {peak}");
}

#[test]
fn garbage_is_an_error_not_a_panic() {
    assert!(vorbis::decode(b"not an ogg file at all").is_err());
    let mut d = include_bytes!("data/tone.ogg").to_vec();
    d.truncate(d.len() / 2);
    let _ = vorbis::decode(&d); // may succeed with a short clip or fail, but must not panic
    let mut d = include_bytes!("data/tone.ogg").to_vec();
    for i in (200..d.len()).step_by(7) {
        d[i] ^= 0x5a;
    }
    let _ = vorbis::decode(&d);
}
