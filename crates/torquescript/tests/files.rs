//! File lookup under the search roots: the game's scripts say `common/ui/foo.png` while a Linux file system may hold `Common/UI/Foo.PNG`.

use std::fs;
use torquescript::Interp;

fn tree(tag: &str, files: &[&str]) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("ts_files_{}_{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for f in files {
        let p = root.join(f);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, b"x").unwrap();
    }
    root
}

#[test]
fn lookup_ignores_case_in_every_path_component() {
    let root = tree("case", &["COMMON/UI/CACHE/Arial_16.GFT", "Fps/Client/Init.cs", "main.CS"]);
    let mut it = Interp::new();
    it.roots.clear();
    it.add_root(root.clone());
    for q in ["common/ui/cache/arial_16.gft", "COMMON/ui/CACHE/Arial_16.gft", "fps/client/init.cs", "FPS\\CLIENT\\INIT.CS", "./main.cs", "Main.cs"] {
        assert!(it.find_file(q).is_some(), "not found: {}", q);
    }
    assert!(it.find_file("common/ui/cache/arial_17.gft").is_none());
    assert!(it.find_file("common/ui/missing/arial_16.gft").is_none());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn writes_reuse_folders_and_files_that_differ_only_in_case() {
    let root = tree("write", &["COMMON/SERVER/Prefs.CS", "Fps/Data/x.txt"]);
    let mut it = Interp::new();
    it.roots.clear();
    it.add_root(root.clone());
    assert_eq!(it.write_path("common/server/prefs.cs"), root.join("COMMON/SERVER/Prefs.CS"));
    assert_eq!(it.write_path("FPS\\data\\new.cs"), root.join("Fps/Data/new.cs"));
    // folders that do not exist are made as spelled, and what lies beneath them is not looked up
    assert_eq!(it.write_path("Brand/New/f.cs"), root.join("Brand/New/f.cs"));
    let _ = fs::remove_dir_all(root);
}
