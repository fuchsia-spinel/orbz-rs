//! Parse every .cs/.gui under a directory and report failures.
use std::path::Path;
fn walk(d: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(d).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() { walk(&p, out) } else if matches!(p.extension().and_then(|s| s.to_str()), Some("cs") | Some("gui")) { out.push(p) }
    }
}
fn main() {
    let root = std::env::args().nth(1).expect("usage: parse_all <dir>");
    let mut files = Vec::new();
    walk(Path::new(&root), &mut files);
    files.sort();
    let (mut ok, mut bad) = (0, 0);
    for f in &files {
        let src = String::from_utf8_lossy(&std::fs::read(f).unwrap()).to_string();
        match torquescript::parser::parse_script(&src, &f.to_string_lossy()) {
            Ok(_) => ok += 1,
            Err(e) => { bad += 1; println!("FAIL {}: {}", f.display(), e); }
        }
    }
    println!("{} ok, {} failed", ok, bad);
}
