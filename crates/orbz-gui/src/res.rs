//! Image and font loading with caches. Names are looked up under the interpreter's search roots.

use orbz_gfx::{decode, Font, Image};
use std::collections::HashMap;
use std::rc::Rc;
use torquescript::Interp;

#[derive(Default)]
pub struct Resources {
    images: HashMap<String, Option<Rc<Image>>>,
    arrays: HashMap<String, Rc<Vec<(i32, i32, i32, i32)>>>,
    fonts: HashMap<(String, i32), Option<Rc<Font>>>,
    pub font_dir: String,
    pub missing: Vec<String>,
}

const EXTS: [&str; 5] = ["", ".png", ".jpg", ".bmp", ".jpeg"];

impl Resources {
    pub fn new() -> Resources {
        Resources { font_dir: "common/ui/cache".into(), ..Default::default() }
    }

    fn note_missing(&mut self, what: String) {
        if !self.missing.contains(&what) {
            self.missing.push(what);
        }
    }

    /// Load an image by script path; the extension may be omitted.
    pub fn image(&mut self, it: &Interp, name: &str) -> Option<Rc<Image>> {
        let key = name.trim().replace('\\', "/").to_ascii_lowercase();
        if key.is_empty() {
            return None;
        }
        if let Some(c) = self.images.get(&key) {
            return c.clone();
        }
        let mut found = None;
        for ext in EXTS {
            let cand = format!("{}{}", name.trim().replace('\\', "/"), ext);
            if let Some(p) = it.find_file(&cand) {
                if let Ok(d) = std::fs::read(&p) {
                    match decode(&d) {
                        Ok(img) => {
                            found = Some(Rc::new(img));
                            break;
                        }
                        Err(_) => continue,
                    }
                }
            }
        }
        if found.is_none() {
            self.note_missing(format!("image {}", name));
        }
        self.images.insert(key, found.clone());
        found
    }

    /// Cells of a skin bitmap (see [`Image::bitmap_array`]).
    pub fn bitmap_array(&mut self, it: &Interp, name: &str) -> Option<(Rc<Image>, Rc<Vec<(i32, i32, i32, i32)>>)> {
        let img = self.image(it, name)?;
        let key = name.trim().replace('\\', "/").to_ascii_lowercase();
        let arr = self.arrays.entry(key).or_insert_with(|| Rc::new(img.bitmap_array())).clone();
        Some((img, arr))
    }

    pub fn font(&mut self, it: &Interp, face: &str, size: i32) -> Option<Rc<Font>> {
        let key = (face.to_ascii_lowercase(), size);
        if let Some(f) = self.fonts.get(&key) {
            return f.clone();
        }
        let dir = self.font_dir.clone();
        let try_load = |this: &Resources, f: &str, s: i32| -> Option<Font> {
            let _ = this;
            let p = it.find_file(&format!("{}/{}_{}.gft", dir, f, s))?;
            Font::parse(&std::fs::read(p).ok()?).ok()
        };
        let mut font = try_load(self, face, size);
        if font.is_none() {
            // nearest available size of the same face, then of Arial
            for f in [face, "Arial"] {
                let mut best: Option<(i32, i32)> = None;
                for s in 4..=72 {
                    if it.find_file(&format!("{}/{}_{}.gft", dir, f, s)).is_some() {
                        let d = (s - size).abs();
                        if best.map_or(true, |b| d < b.0) {
                            best = Some((d, s));
                        }
                    }
                }
                if let Some((_, s)) = best {
                    font = try_load(self, f, s);
                    if font.is_some() {
                        break;
                    }
                }
            }
            if font.is_none() {
                self.note_missing(format!("font {} {}", face, size));
            }
        }
        let font = font.map(Rc::new);
        self.fonts.insert(key, font.clone());
        font
    }
}
