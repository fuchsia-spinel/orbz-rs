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

#[test]
fn names_that_lead_out_of_the_games_folders_open_nothing_and_writes_stay_inside() {
    let base = std::env::temp_dir().join(format!("orbz_files_{}", std::process::id()));
    let root = base.join("game");
    std::fs::create_dir_all(root.join("fps")).unwrap();
    std::fs::write(root.join("fps/ok.txt"), "x").unwrap();
    std::fs::write(base.join("secret.txt"), "s").unwrap();
    let mut it = Interp::new();
    it.roots.clear();
    it.add_root(root.clone());
    assert!(it.find_file("fps/ok.txt").is_some());
    assert!(it.find_file("./fps/ok.txt").is_some());
    assert!(it.find_file("fps\\ok.txt").is_some(), "a backslash is a separator");
    assert!(it.find_file("../secret.txt").is_none(), "up and out");
    assert!(it.find_file("fps/../../secret.txt").is_none());
    assert!(it.find_file("fps\\..\\..\\secret.txt").is_none());
    assert!(it.find_file(base.join("secret.txt").to_str().unwrap()).is_none(), "an absolute name outside the folders");
    assert!(it.find_file(root.join("fps/ok.txt").to_str().unwrap()).is_some(), "an absolute name that is inside them");
    assert!(it.find_file("C:/Windows/win.ini").is_none());
    // `dir + "/" + name` with no folder is `/name`: a file straight under a games folder (a terrain's material textures)
    std::fs::write(root.join("grass.png"), "x").unwrap();
    assert_eq!(it.find_file("/grass.png"), Some(root.join("grass.png")));
    assert!(it.find_file("/secret.txt").is_none());
    // writes land under the first folder whatever the name says
    let w = it.write_path("../../outside.txt");
    assert!(w.starts_with(&root) && !w.to_string_lossy().contains(".."), "{w:?}");
    let w = it.write_path("C:/x/y.txt");
    assert!(w.starts_with(&root), "{w:?}");
    let _ = std::fs::remove_dir_all(&base);
}
