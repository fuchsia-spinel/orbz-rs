use orbz_gfx::{png, Color, Font, Surface};
#[test]
fn render_sample_text() {
    let (Ok(p), Ok(out)) = (std::env::var("GFT"), std::env::var("OUT")) else { return };
    let font = Font::parse(&std::fs::read(&p).unwrap()).unwrap();
    let mut s = Surface::new(420, 60);
    s.fill_rect(orbz_gfx::Rect::new(0, 0, 420, 60), Color::rgba(40, 60, 120, 255));
    s.draw_text(&font, 8, 6, b"The quick brown fox jumps over the lazy dog 0123456789", Color::WHITE);
    s.draw_text(&font, 8, 30, b"ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz", Color::rgba(255, 255, 0, 255));
    std::fs::write(out, png::encode(&s.img)).unwrap();
}
