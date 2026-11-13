//! The executable carries the game's script sources, so it runs from a folder that only has the original's compiled files.

use torquescript::Interp;

#[test]
fn every_built_in_script_parses() {
    assert!(orbz::BASE_SCRIPTS.len() > 100, "the embedded script set looks empty");
    for (path, src) in orbz::BASE_SCRIPTS {
        let text = String::from_utf8_lossy(src);
        if let Err(e) = torquescript::parser::parse_script(&text, path) {
            panic!("{}: {}", path, e);
        }
    }
}

#[test]
fn the_entry_script_and_the_gui_are_there() {
    let have = |p: &str| orbz::BASE_SCRIPTS.iter().any(|(n, _)| *n == p);
    for p in ["main.cs", "fps/main.cs", "common/main.cs", "fps/client/ui/soloDlg.gui", "fps/client/ui/mainMenuGui.gui"] {
        assert!(have(p), "{} is not embedded", p);
    }
}

#[test]
fn disk_source_beats_the_built_in_one_and_built_in_fills_the_gaps() {
    let dir = std::env::temp_dir().join(format!("orbz_builtin_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("fps")).unwrap();
    std::fs::write(dir.join("fps/onlyhere.cs"), "$where = \"disk\";").unwrap();
    let mut it = Interp::new();
    it.roots.clear();
    it.add_root(dir.clone());
    it.add_fallback("fps/onlyhere.cs", b"$where = \"builtin\";");
    it.add_fallback("fps/gap.cs", b"$gap = \"builtin\";");
    assert!(it.exec_file("fps/onlyhere.cs"));
    assert!(it.exec_file("fps/gap.cs"));
    assert_eq!(it.eval_str("return $where;").as_string(), "disk");
    assert_eq!(it.eval_str("return $gap;").as_string(), "builtin");
    assert_eq!(it.eval_str("return isFile(\"fps/gap.cs\");").as_string(), "1");
    assert_eq!(it.eval_str("return isFile(\"fps/nope.cs\");").as_string(), "0");
}
