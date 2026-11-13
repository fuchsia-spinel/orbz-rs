#[test]
fn print_skin_arrays() {
    let Ok(dir) = std::env::var("ORBZ_DATA") else { return };
    for f in std::env::var("SKINS").unwrap_or_default().split(',').filter(|s| !s.is_empty()) {
        let d = std::fs::read(format!("{}/{}", dir, f)).unwrap();
        let img = orbz_gfx::decode(&d).unwrap();
        let a = img.bitmap_array();
        eprintln!("{} {}x{} sep={:?} cells={}", f, img.w, img.h, img.get(0, 0), a.len());
        for (i, r) in a.iter().enumerate() {
            eprintln!("  [{}] x={} y={} w={} h={}", i, r.0, r.1, r.2, r.3);
        }
    }
}
