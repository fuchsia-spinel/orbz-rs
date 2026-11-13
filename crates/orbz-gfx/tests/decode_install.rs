//! Decode every image of a game install (set ORBZ_DATA to the install directory; skipped otherwise).
use orbz_gfx::{decode, png};
use std::path::Path;

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                if matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "bmp") {
                    out.push(p);
                }
            }
        }
    }
}

#[test]
fn every_install_image_decodes() {
    let Ok(dir) = std::env::var("ORBZ_DATA") else { return };
    let mut files = Vec::new();
    walk(Path::new(&dir), &mut files);
    assert!(!files.is_empty());
    for f in &files {
        let d = std::fs::read(f).unwrap();
        let img = decode(&d).unwrap_or_else(|e| panic!("{}: {}", f.display(), e));
        assert!(img.w > 0 && img.h > 0 && img.data.len() == img.w * img.h * 4);
    }
    eprintln!("decoded {} images", files.len());
}

#[test]
fn png_roundtrip() {
    let mut img = orbz_gfx::Image::new(5, 3);
    for y in 0..3 {
        for x in 0..5 {
            img.set(x, y, [x as u8 * 50, y as u8 * 90, 7, 255 - x as u8 * 10]);
        }
    }
    let back = decode(&png::encode(&img)).unwrap();
    assert_eq!(back, img);
}
