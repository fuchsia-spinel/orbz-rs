//! The identity of a course. Must give the same digest as `server/orbz_server/coursehash.py` (see its docstring for the
//! definition); the digest is what the master server keys course high scores by, so a modified course has its own board.

use orbz_crypto::sha256::{hex, Sha256};
use std::path::PathBuf;

const MISSING: u64 = u64::MAX;

fn lower(b: &[u8]) -> Vec<u8> {
    b.to_ascii_lowercase()
}

fn word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// `terrainFile = "x"`, `interiorFile = "x"`, `shapeName = "x"` (names matched without case, on a word boundary).
fn references(text: &[u8]) -> Vec<Vec<u8>> {
    const KEYS: [&[u8]; 3] = [b"terrainfile", b"interiorfile", b"shapename"];
    let low = lower(text);
    let mut out = Vec::new();
    for key in KEYS {
        let mut from = 0;
        while let Some(p) = find(&low[from..], key) {
            let at = from + p;
            from = at + key.len();
            if at > 0 && word_byte(low[at - 1]) {
                continue;
            }
            let mut i = at + key.len();
            while i < text.len() && text[i].is_ascii_whitespace() {
                i += 1;
            }
            if text.get(i) != Some(&b'=') {
                continue;
            }
            i += 1;
            while i < text.len() && text[i].is_ascii_whitespace() {
                i += 1;
            }
            if text.get(i) != Some(&b'"') {
                continue;
            }
            i += 1;
            let Some(end) = text[i..].iter().position(|&c| c == b'"') else { continue };
            out.push(text[i..i + end].to_vec());
        }
    }
    out
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

fn trim_ws(b: &[u8]) -> &[u8] {
    let s = b.iter().position(|c| !c.is_ascii_whitespace()).unwrap_or(b.len());
    let e = b.iter().rposition(|c| !c.is_ascii_whitespace()).map(|e| e + 1).unwrap_or(s);
    &b[s..e]
}

fn norm(path: &[u8], mission_dir: &[u8]) -> Vec<u8> {
    let p: Vec<u8> = path.iter().map(|&c| if c == b'\\' { b'/' } else { c }).collect();
    let p = if let Some(rest) = p.strip_prefix(b"~/") {
        [b"fps/".as_slice(), rest].concat()
    } else if let Some(rest) = p.strip_prefix(b"./") {
        if mission_dir.is_empty() {
            rest.to_vec()
        } else {
            [mission_dir, b"/", rest].concat()
        }
    } else {
        p
    };
    lower(&p)
}

fn feed(h: &mut Sha256, path: &[u8], data: Option<&[u8]>) {
    h.update(&(path.len() as u32).to_le_bytes());
    h.update(path);
    match data {
        None => h.update(&MISSING.to_le_bytes()),
        Some(d) => {
            h.update(&(d.len() as u64).to_le_bytes());
            h.update(d);
        }
    }
}

pub struct CourseHash {
    pub hex: String,
    /// referenced files that were not found (such a course cannot post scores on the verified board)
    pub missing: Vec<String>,
}

/// `find` maps a game-relative path (`fps/data/...`) to a file. `None` if the mission file itself is not there.
pub fn course_hash(find_file: &dyn Fn(&str) -> Option<PathBuf>, mission_rel: &str) -> Option<CourseHash> {
    let mission = std::fs::read(find_file(mission_rel)?).ok()?;
    let mission_rel_l = lower(mission_rel.replace('\\', "/").as_bytes());
    let mission_dir: Vec<u8> = match mission_rel_l.iter().rposition(|&c| c == b'/') {
        Some(i) => mission_rel_l[..i].to_vec(),
        None => Vec::new(),
    };
    let mut refs: Vec<Vec<u8>> = references(&mission).iter().map(|r| trim_ws(r)).filter(|r| !r.is_empty()).map(|r| norm(r, &mission_dir)).collect();
    refs.sort();
    refs.dedup();
    let file_name = mission_rel_l.rsplit(|&c| c == b'/').next().unwrap_or(&[]).to_vec();
    let stem_end = if file_name.contains(&b'.') { mission_rel_l.iter().rposition(|&c| c == b'.').unwrap() } else { mission_rel_l.len() };
    let script = [&mission_rel_l[..stem_end], b".cs".as_slice()].concat();

    let mut h = Sha256::new();
    h.update(b"orbz-course-v1\0");
    feed(&mut h, b"mission", Some(&mission));
    let mut missing = Vec::new();
    for r in &refs {
        let name = String::from_utf8_lossy(r).into_owned();
        // file names are Latin-1 in the mission; the lookup needs text
        let lookup: String = r.iter().map(|&c| c as char).collect();
        let data = find_file(&lookup).and_then(|p| std::fs::read(p).ok());
        if data.is_none() {
            missing.push(name);
        }
        feed(&mut h, r, data.as_deref());
    }
    let sl: String = script.iter().map(|&c| c as char).collect();
    if let Some(d) = find_file(&sl).and_then(|p| std::fs::read(p).ok()) {
        feed(&mut h, &script, Some(&d));
    }
    Some(CourseHash { hex: hex(&h.finalize()), missing })
}

/// `getCourseHash("fps/data/missions/x.mis")` -> the 64-hex digest, or "" if the mission is not installed.
/// `getCourseHashMissing(file)` -> the referenced files that are not installed (tab separated), "" if complete.
pub fn register(it: &mut torquescript::Interp) {
    use torquescript::Value;
    it.register_fn("getcoursehash", |it, a| {
        let file = a.first().map(|v| v.as_string()).unwrap_or_default();
        let file = it.expand_filename(&file);
        let r = course_hash(&|p| it.find_file(p), &file);
        Value::from(r.map(|h| h.hex).unwrap_or_default())
    });
    it.register_fn("getcoursehashmissing", |it, a| {
        let file = a.first().map(|v| v.as_string()).unwrap_or_default();
        let file = it.expand_filename(&file);
        Value::from(course_hash(&|p| it.find_file(p), &file).map(|h| h.missing.join("\t")).unwrap_or_default())
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn tree(files: &[(&str, &[u8])]) -> (PathBuf, impl Fn(&str) -> Option<PathBuf>) {
        let dir = std::env::temp_dir().join(format!("orbz-coursehash-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut map = HashMap::new();
        for (name, data) in files {
            let p = dir.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, data).unwrap();
            map.insert(name.to_ascii_lowercase(), p);
        }
        (dir, move |rel: &str| map.get(&rel.to_ascii_lowercase()).cloned())
    }

    const MIS: &[u8] = b"new TerrainBlock(T) {\n   terrainFile = \"./a.ter\";\n};\nnew InteriorInstance() {\n   interiorFile = \"~/data/interiors/House.dif\";\n};\nnew InteriorInstance() {\n   INTERIORFILE=\"~/data/interiors/house.dif\";\n   notinteriorFile = \"~/data/interiors/skipme.dif\";\n};\nnew TSStatic() { shapeName = \"~/data/shapes/tree.dts\"; };\n";

    #[test]
    fn matches_the_python_servers_digest() {
        let (_d, f) = tree(&[
            ("fps/data/missions/a.mis", MIS),
            ("fps/data/missions/a.ter", b"TERRAIN"),
            ("fps/data/interiors/house.dif", b"HOUSE"),
            ("fps/data/shapes/tree.dts", b"TREE"),
            ("fps/data/missions/a.cs", b"echo(1);"),
        ]);
        let h = course_hash(&f, "fps/data/missions/a.mis").unwrap();
        // produced by server/orbz_server/coursehash.py over the same five files
        assert_eq!(h.hex, "509c60afdd09a261c66c8c0fc491f7fcbd8bb3d7f0f948a1c26dee563e9f4531");
        assert!(h.missing.is_empty());
    }

    #[test]
    fn a_changed_or_missing_file_changes_the_digest() {
        let base = [("fps/data/missions/a.mis", MIS), ("fps/data/missions/a.ter", b"TERRAIN".as_slice()), ("fps/data/interiors/house.dif", b"HOUSE"), ("fps/data/shapes/tree.dts", b"TREE")];
        let (_d, f) = tree(&base);
        let a = course_hash(&f, "fps/data/missions/a.mis").unwrap();
        let mut changed = base.to_vec();
        changed[1].1 = b"TERRAIn";
        let (_d2, f2) = tree(&changed);
        assert_ne!(course_hash(&f2, "fps/data/missions/a.mis").unwrap().hex, a.hex);
        let (_d3, f3) = tree(&base[..3]);
        let m = course_hash(&f3, "fps/data/missions/a.mis").unwrap();
        assert_ne!(m.hex, a.hex);
        assert_eq!(m.missing, vec!["fps/data/shapes/tree.dts".to_string()]);
        assert!(course_hash(&f, "fps/data/missions/none.mis").is_none());
    }

    #[test]
    fn the_name_of_the_mission_file_does_not_matter() {
        let base = [("fps/data/missions/a.mis", MIS), ("fps/data/missions/a.ter", b"TERRAIN".as_slice())];
        let (_d, f) = tree(&base);
        let a = course_hash(&f, "fps/data/missions/a.mis").unwrap();
        let moved = [("fps/data/missions/b.mis", MIS), ("fps/data/missions/a.ter", b"TERRAIN".as_slice())];
        let (_d2, f2) = tree(&moved);
        assert_eq!(course_hash(&f2, "fps/data/missions/b.mis").unwrap().hex, a.hex);
    }
}
