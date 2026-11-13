use orbz_gfx::png;
#[test]
fn dump_sheet() {
    let Ok(p) = std::env::var("GFT") else { return };
    let d = std::fs::read(&p).unwrap();
    let n = u32::from_le_bytes(d[12..16].try_into().unwrap()) as usize;
    let mut pos = 16 + n * 9;
    let ns = u32::from_le_bytes(d[pos..pos + 4].try_into().unwrap());
    pos += 4;
    eprintln!("sheets {}", ns);
    for i in 0..ns {
        let (img, used) = png::decode_prefix(&d[pos..]).unwrap();
        eprintln!("sheet {} {}x{} used {} (pos {} of {})", i, img.w, img.h, used, pos, d.len());
        let mut big = orbz_gfx::Image::new(img.w * 3, img.h * 3);
        for y in 0..big.h { for x in 0..big.w { big.set(x, y, img.get(x / 3, y / 3)); } }
        std::fs::write(format!("{}.{}.png", std::env::var("OUT").unwrap(), i), png::encode(&big)).unwrap();
        pos += used;
    }
    eprintln!("trailing {}", d.len() - pos);
}
