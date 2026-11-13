//! Collects `scripts/base/**` into a generated table of (path, bytes) so the executable carries the game's
//! script sources and can run from a folder that only has the original's `.dso` files. std only.

use std::path::{Path, PathBuf};

fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        if p.is_dir() {
            walk(&p, root, out);
        } else if let Ok(rel) = p.strip_prefix(root) {
            let rel = rel.to_string_lossy().replace('\\', "/");
            if rel.ends_with(".cs") || rel.ends_with(".gui") {
                out.push((rel, p.clone()));
            }
        }
    }
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let base = manifest.join("scripts").join("base");
    println!("cargo:rerun-if-changed=scripts/base");
    println!("cargo:rerun-if-changed=build.rs");
    let mut files = Vec::new();
    walk(&base, &base, &mut files);
    let mut src = String::from("/// (path relative to the game folder, source) of every built-in script.\npub const BASE_SCRIPTS: &[(&str, &[u8])] = &[\n");
    for (rel, p) in &files {
        println!("cargo:rerun-if-changed={}", p.display());
        src.push_str(&format!("    ({:?}, include_bytes!({:?})),\n", rel, p.to_string_lossy()));
    }
    src.push_str("];\n");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("base_scripts.rs");
    std::fs::write(out, src).unwrap();
}
