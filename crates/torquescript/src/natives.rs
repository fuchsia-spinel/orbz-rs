//! Built-in console functions and `SimObject`/`SimGroup` methods.
//!
//! These cover the parts of the Torque console that are independent of
//! rendering, audio and networking. Engine-specific functions (the
//! functions registered by `orbz.exe`) live in the `orbz` crate.

use crate::interp::{Interp, Level, ObjId};
use crate::value::{fmt_num, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;

const WS: &str = " \t\n";
const FIELD_SEP: &str = "\t\n";
const REC_SEP: &str = "\n";

fn s(v: &[Value], i: usize) -> String {
    v.get(i).map(|x| x.as_string()).unwrap_or_default()
}
fn n(v: &[Value], i: usize) -> f64 {
    v.get(i).map(|x| x.as_num()).unwrap_or(0.0)
}
fn has(v: &[Value], i: usize) -> bool {
    v.len() > i
}

fn split_tokens<'a>(text: &'a str, seps: &str) -> Vec<&'a str> {
    text.split(|c| seps.contains(c)).filter(|t| !t.is_empty()).collect()
}

fn join_tokens(t: &[&str], sep: char) -> String {
    t.join(&sep.to_string())
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for i in 0..256u32 {
        let mut c = i;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB88320 ^ (c >> 1) } else { c >> 1 };
        }
        table[i as usize] = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for b in data {
        crc = table[((crc ^ *b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

/// Torque `FindMatch`-style wildcard: `*` matches any run of characters
/// (including `/`), `?` matches one character. Case-insensitive.
pub fn wildcard(pat: &str, text: &str) -> bool {
    let p: Vec<char> = pat.to_ascii_lowercase().chars().collect();
    let t: Vec<char> = text.to_ascii_lowercase().chars().collect();
    let (mut pi, mut ti, mut star, mut mark) = (0usize, 0usize, usize::MAX, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = pi;
            mark = ti;
            pi += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

pub fn collapse_escape(src: &str) -> String {
    let mut out = String::new();
    let mut it = src.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some('x') => {
                let mut v = 0u32;
                for _ in 0..2 {
                    if let Some(d) = it.peek().and_then(|c| c.to_digit(16)) {
                        v = v * 16 + d;
                        it.next();
                    }
                }
                out.push(char::from_u32(v).unwrap_or('?'));
            }
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
}

pub fn expand_escape(src: &str) -> String {
    let mut out = String::new();
    for c in src.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

struct FileState {
    lines: Vec<String>,
    pos: usize,
    write: Option<std::fs::File>,
}

thread_local! {
    static FILES: RefCell<HashMap<ObjId, FileState>> = RefCell::new(HashMap::new());
    static FIND: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn walk(dir: &std::path::Path, base: &std::path::Path, out: &mut Vec<String>, depth: usize) {
    if depth > 12 {
        return;
    }
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            if p.is_dir() {
                walk(&p, base, out, depth + 1);
            } else if let Ok(rel) = p.strip_prefix(base) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

fn set_named_var(it: &mut Interp, name: &str, v: Value) {
    if let Some(g) = name.strip_prefix('$') {
        it.set_global(g, v);
    } else {
        let _ = (name, &v);
        // local in the *caller's* frame: natives do not push frames
        it.set_local(name.trim_start_matches('%'), v);
    }
}

/// Objects the engine creates itself before any script runs (`Sim::init`).
pub fn init_sim(it: &mut Interp) {
    for (class, name) in [
        ("SimGroup", "RootGroup"),
        ("SimSet", "ActiveActionMapSet"),
        ("ActionMap", "GlobalActionMap"),
        ("SimDataBlockGroup", "DataBlockGroup"),
        ("SimGroup", "ServerGroup"),
        ("SimGroup", "ClientGroup"),
    ] {
        if it.find_object_str(name).is_none() {
            let id = it.create_object(class, Some(name), false);
            if let Some(root) = it.find_object_str("RootGroup") {
                if root != id {
                    it.add_to_group(root, id);
                }
            }
        }
    }
}

pub fn register_all(it: &mut Interp) {
    register_console(it);
    register_actionmap(it);
    register_strings(it);
    register_math(it);
    register_files(it);
    register_objects(it);
    register_stubs(it);
}

fn register_console(it: &mut Interp) {
    it.register_fn("echo", |it, a| {
        let m: String = a.iter().map(|v| v.as_string()).collect();
        it.echo(&m);
        Value::default()
    });
    it.register_fn("warn", |it, a| {
        let m: String = a.iter().map(|v| v.as_string()).collect();
        it.warn(&m);
        Value::default()
    });
    it.register_fn("error", |it, a| {
        let m: String = a.iter().map(|v| v.as_string()).collect();
        it.error(&m);
        Value::default()
    });
    it.register_fn("call", |it, a| {
        if a.is_empty() {
            return Value::default();
        }
        let name = s(a, 0);
        it.call(&name, &a[1..])
    });
    it.register_fn("eval", |it, a| it.eval_str(&s(a, 0)));
    it.register_fn("exec", |it, a| Value::from(it.exec_file(&s(a, 0))));
    it.register_fn("compile", |_, _| Value::Num(1.0));
    // the ban list belongs to dedicated servers, which this port does not have: saving it is a no-op
    it.register_ns_fn("BanList", "export", |_, _| Value::Num(1.0));
    it.register_ns_fn("BanList", "add", |_, _| Value::default());
    it.register_ns_fn("BanList", "removeBan", |_, _| Value::default());
    it.register_fn("quit", |it, _| {
        it.quit = true;
        Value::default()
    });
    it.register_fn("isobject", |it, a| Value::from(a.first().and_then(|v| it.find_object(v)).is_some()));
    it.register_fn("nametoid", |it, a| match it.find_object_str(&s(a, 0)) {
        Some(id) => Value::from(id),
        None => Value::Num(-1.0),
    });
    it.register_fn("getsimtime", |it, _| Value::Num(it.sim_time as f64));
    it.register_fn("getrealtime", |_, _| {
        let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        Value::Num((d.as_millis() % 4_000_000_000) as f64)
    });
    it.register_fn("schedule", |it, a| {
        if a.len() < 3 {
            it.error("schedule(time, refobject, command, <arg1...argN>)");
            return Value::Num(0.0);
        }
        let delay = n(a, 0).max(0.0) as u64;
        let target = it.find_object(&a[1]);
        let refobj_given = !a[1].as_string().is_empty() && a[1].as_num() != 0.0 || target.is_some();
        let func = s(a, 2);
        let args = a[3..].to_vec();
        if refobj_given && target.is_none() {
            return Value::Num(0.0);
        }
        Value::from(it.schedule(delay, target, &func, args))
    });
    it.register_fn("cancel", |it, a| {
        it.cancel_event(n(a, 0) as u32);
        Value::default()
    });
    it.register_fn("iseventpending", |it, a| Value::from(it.is_event_pending(n(a, 0) as u32)));
    it.register_fn("activatepackage", |it, a| {
        let name = s(a, 0);
        if !it.activate_package(&name) {
            it.error(&format!("activatePackage: package {} not found", name));
        }
        Value::default()
    });
    it.register_fn("deactivatepackage", |it, a| {
        it.deactivate_package(&s(a, 0));
        Value::default()
    });
    it.register_fn("export", |it, a| {
        let pat = s(a, 0).trim_start_matches('$').to_string();
        let file = it.expand_filename(&s(a, 1));
        let append = has(a, 2) && a[2].as_bool();
        let mut keys: Vec<(&String, &Value)> = it.globals.iter().filter(|(k, _)| wildcard(&pat, k)).collect();
        keys.sort_by(|a, b| a.0.cmp(b.0));
        let mut out = String::new();
        for (k, v) in keys {
            out.push_str(&format!("${} = \"{}\";\r\n", k, expand_escape(&v.as_string())));
        }
        let path = it.write_path(&file);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let res = std::fs::OpenOptions::new().create(true).write(true).append(append).truncate(!append).open(&path);
        match res.and_then(|mut f| f.write_all(out.as_bytes())) {
            Ok(_) => Value::Num(1.0),
            Err(e) => {
                it.error(&format!("export: {}: {}", file, e));
                Value::Num(0.0)
            }
        }
    });
    it.register_fn("addtaggedstring", |it, a| Value::from(format!("\u{1}{}", it.add_tagged_string(&s(a, 0)))));
    it.register_fn("removetaggedstring", |_, _| Value::default());
    let detag = |it: &mut Interp, a: &[Value]| {
        let t = s(a, 0);
        if let Some(rest) = t.strip_prefix('\u{1}') {
            if let Ok(i) = rest.parse::<usize>() {
                if i >= 1 && i <= it.tags.len() {
                    return Value::from(it.tags[i - 1].clone());
                }
            }
        }
        Value::from(t)
    };
    it.register_fn("detag", detag);
    it.register_fn("gettaggedstring", detag);
    it.register_fn("setlogmode", |it, a| {
        it.set_global("Con::LogMode", n(a, 0));
        Value::default()
    });
    it.register_fn("getlogmode", |it, _| it.get_global("Con::LogMode"));
    it.register_fn("enablewinconsole", |_, _| Value::default());
    it.register_fn("getversionstring", |_, _| Value::from("2.10"));
    it.register_fn("getversionnumber", |_, _| Value::Num(210.0));
    it.register_fn("getcompiletimestring", |_, _| Value::from("orbz-rs"));
    it.register_fn("getpublisherstring", |_, _| Value::from(""));
    it.register_fn("trace", |_, _| Value::default());
    it.register_fn("setmodpaths", |it, a| {
        it.mod_paths = s(a, 0).split(';').filter(|p| !p.is_empty()).map(|p| p.to_string()).collect();
        Value::default()
    });
    it.register_fn("getmodpaths", |it, _| Value::from(it.mod_paths.join(";")));
    it.register_fn("dumpconsolefunctions", |_, _| Value::default());
    it.register_fn("isfunction", |it, a| {
        let name = s(a, 0).to_ascii_lowercase();
        let (ns, f) = match name.rfind("::") {
            Some(p) => (name[..p].to_string(), name[p + 2..].to_string()),
            None => (String::new(), name),
        };
        Value::from(it.has_function(&ns, &f))
    });
}

fn register_strings(it: &mut Interp) {
    it.register_fn("strlen", |_, a| Value::from(s(a, 0).chars().count()));
    it.register_fn("strpos", |_, a| {
        let h = s(a, 0);
        let nd = s(a, 1);
        let start = n(a, 2).max(0.0) as usize;
        let hb: Vec<char> = h.chars().collect();
        if start > hb.len() {
            return Value::Num(-1.0);
        }
        let tail: String = hb[start..].iter().collect();
        match tail.find(&nd) {
            Some(i) => Value::from(start + tail[..i].chars().count()),
            None => Value::Num(-1.0),
        }
    });
    it.register_fn("strstr", |_, a| {
        let h = s(a, 0);
        match h.find(&s(a, 1)) {
            Some(i) => Value::from(h[..i].chars().count()),
            None => Value::Num(-1.0),
        }
    });
    it.register_fn("strcmp", |_, a| Value::from(match s(a, 0).cmp(&s(a, 1)) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }));
    it.register_fn("stricmp", |_, a| Value::from(match s(a, 0).to_lowercase().cmp(&s(a, 1).to_lowercase()) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }));
    it.register_fn("strlwr", |_, a| Value::from(s(a, 0).to_lowercase()));
    it.register_fn("strupr", |_, a| Value::from(s(a, 0).to_uppercase()));
    it.register_fn("strreplace", |_, a| {
        let from = s(a, 1);
        if from.is_empty() {
            return Value::from(s(a, 0));
        }
        Value::from(s(a, 0).replace(&from, &s(a, 2)))
    });
    it.register_fn("trim", |_, a| Value::from(s(a, 0).trim_matches(|c| c == ' ' || c == '\t' || c == '\n' || c == '\r').to_string()));
    it.register_fn("ltrim", |_, a| Value::from(s(a, 0).trim_start().to_string()));
    it.register_fn("rtrim", |_, a| Value::from(s(a, 0).trim_end().to_string()));
    it.register_fn("striptrailingspaces", |_, a| Value::from(s(a, 0).trim_end_matches(' ').to_string()));
    it.register_fn("stripchars", |_, a| {
        let chars = s(a, 1);
        Value::from(s(a, 0).chars().filter(|c| !chars.contains(*c)).collect::<String>())
    });
    it.register_fn("getsubstr", |_, a| {
        let t: Vec<char> = s(a, 0).chars().collect();
        let start = n(a, 1).max(0.0) as usize;
        let len = n(a, 2).max(0.0) as usize;
        if start >= t.len() {
            return Value::default();
        }
        Value::from(t[start..(start + len).min(t.len())].iter().collect::<String>())
    });
    it.register_fn("collapseescape", |_, a| Value::from(collapse_escape(&s(a, 0))));
    it.register_fn("expandescape", |_, a| Value::from(expand_escape(&s(a, 0))));
    it.register_fn("firstword", |_, a| Value::from(split_tokens(&s(a, 0), WS).first().copied().unwrap_or("").to_string()));
    it.register_fn("restwords", |_, a| {
        let t = s(a, 0);
        let w = split_tokens(&t, WS);
        Value::from(if w.len() > 1 { join_tokens(&w[1..], ' ') } else { String::new() })
    });
    // getSection(text, index, set): fields separated by ONE delimiter char from `set` (empty fields are kept),
    // as in FUN_0042fa00 of orbz.exe.
    it.register_fn("getsection", |_, a| {
        let text: Vec<char> = s(a, 0).chars().collect();
        let set: Vec<char> = s(a, 2).chars().collect();
        let mut idx = n(a, 1).max(0.0) as usize;
        let mut p = 0usize;
        while idx > 0 {
            idx -= 1;
            if p >= text.len() {
                return Value::empty();
            }
            let sz = text[p..].iter().position(|c| set.contains(c)).unwrap_or(text.len() - p);
            if p + sz >= text.len() {
                return Value::empty();
            }
            p += sz + 1;
        }
        let end = text[p.min(text.len())..].iter().position(|c| set.contains(c)).map(|e| p + e).unwrap_or(text.len());
        Value::from(text[p.min(text.len())..end].iter().collect::<String>())
    });
    it.register_fn("getword", |_, a| {
        let t = s(a, 0);
        let w = split_tokens(&t, WS);
        Value::from(w.get(n(a, 1).max(0.0) as usize).copied().unwrap_or("").to_string())
    });
    it.register_fn("getwords", |_, a| {
        let t = s(a, 0);
        let w = split_tokens(&t, WS);
        let st = n(a, 1).max(0.0) as usize;
        let en = if has(a, 2) { n(a, 2).max(0.0) as usize } else { w.len().saturating_sub(1) };
        if st >= w.len() || en < st {
            return Value::default();
        }
        Value::from(join_tokens(&w[st..=en.min(w.len() - 1)], ' '))
    });
    it.register_fn("getwordcount", |_, a| Value::from(split_tokens(&s(a, 0), WS).len()));
    it.register_fn("setword", |_, a| {
        let t = s(a, 0);
        let mut w: Vec<String> = split_tokens(&t, WS).iter().map(|x| x.to_string()).collect();
        let i = n(a, 1).max(0.0) as usize;
        while w.len() <= i {
            w.push(String::new());
        }
        w[i] = s(a, 2);
        Value::from(w.join(" "))
    });
    it.register_fn("removeword", |_, a| {
        let t = s(a, 0);
        let mut w: Vec<&str> = split_tokens(&t, WS);
        let i = n(a, 1).max(0.0) as usize;
        if i < w.len() {
            w.remove(i);
        }
        Value::from(join_tokens(&w, ' '))
    });
    // fields (tab/newline separated) and records (newline separated)
    for (prefix, seps, sepc) in [("field", FIELD_SEP, '\t'), ("record", REC_SEP, '\n')] {
        it.register_fn(&format!("get{}", prefix), move |_, a| {
            let t = s(a, 0);
            let w: Vec<&str> = t.split(|c| seps.contains(c)).collect();
            Value::from(w.get(n(a, 1).max(0.0) as usize).copied().unwrap_or("").to_string())
        });
        it.register_fn(&format!("get{}s", prefix), move |_, a| {
            let t = s(a, 0);
            let w: Vec<&str> = t.split(|c| seps.contains(c)).collect();
            let st = n(a, 1).max(0.0) as usize;
            let en = if has(a, 2) { n(a, 2).max(0.0) as usize } else { w.len().saturating_sub(1) };
            if st >= w.len() || en < st {
                return Value::default();
            }
            Value::from(join_tokens(&w[st..=en.min(w.len() - 1)], sepc))
        });
        it.register_fn(&format!("get{}count", prefix), move |_, a| {
            let t = s(a, 0);
            if t.is_empty() {
                return Value::Num(0.0);
            }
            Value::from(t.split(|c| seps.contains(c)).count())
        });
        it.register_fn(&format!("set{}", prefix), move |_, a| {
            let t = s(a, 0);
            let mut w: Vec<String> = t.split(|c| seps.contains(c)).map(|x| x.to_string()).collect();
            let i = n(a, 1).max(0.0) as usize;
            while w.len() <= i {
                w.push(String::new());
            }
            w[i] = s(a, 2);
            Value::from(w.join(&sepc.to_string()))
        });
        it.register_fn(&format!("remove{}", prefix), move |_, a| {
            let t = s(a, 0);
            let mut w: Vec<&str> = t.split(|c| seps.contains(c)).collect();
            let i = n(a, 1).max(0.0) as usize;
            if i < w.len() {
                w.remove(i);
            }
            Value::from(join_tokens(&w, sepc))
        });
    }
    // nextToken(str, tokenVar, delim): returns the rest, stores the first token in tokenVar
    it.register_fn("nexttoken", |it, a| {
        let t = s(a, 0);
        let var = s(a, 1);
        let delim = s(a, 2);
        let t = t.trim_start_matches(|c| delim.contains(c));
        match t.find(|c| delim.contains(c)) {
            Some(i) => {
                set_named_var(it, &var, Value::from(t[..i].to_string()));
                let rest = t[i..].trim_start_matches(|c| delim.contains(c));
                Value::from(rest.to_string())
            }
            None => {
                set_named_var(it, &var, Value::from(t.to_string()));
                Value::default()
            }
        }
    });
    it.register_fn("filtersearchstring", |_, a| Value::from(s(a, 0)));
}

fn register_math(it: &mut Interp) {
    macro_rules! m1 {
        ($name:expr, $f:expr) => {
            it.register_fn($name, |_, a| Value::Num(($f)(n(a, 0))));
        };
    }
    m1!("mfloor", f64::floor);
    m1!("mceil", f64::ceil);
    m1!("mabs", f64::abs);
    m1!("msqrt", f64::sqrt);
    m1!("msin", f64::sin);
    m1!("mcos", f64::cos);
    m1!("mtan", f64::tan);
    m1!("masin", f64::asin);
    m1!("macos", f64::acos);
    m1!("matan", f64::atan);
    m1!("mlog", f64::ln);
    m1!("mdegtorad", f64::to_radians);
    m1!("mradtodeg", f64::to_degrees);
    it.register_fn("mpow", |_, a| Value::Num(n(a, 0).powf(n(a, 1))));
    it.register_fn("mmod", |_, a| {
        let d = n(a, 1) as i64;
        Value::Num(if d == 0 { 0.0 } else { ((n(a, 0) as i64) % d) as f64 })
    });
    it.register_fn("mround", |_, a| Value::Num(n(a, 0).round()));
    it.register_fn("mclamp", |_, a| Value::Num(n(a, 0).max(n(a, 1)).min(n(a, 2))));
    it.register_fn("mpi", |_, _| Value::Num(std::f64::consts::PI));
    it.register_fn("getrandom", |it, a| {
        let r = it.random_u32() as f64 / 4294967296.0;
        match a.len() {
            0 => Value::Num(r),
            1 => Value::Num((r * (n(a, 0) + 1.0)).floor()),
            _ => {
                let (lo, hi) = (n(a, 0), n(a, 1));
                Value::Num((lo + r * (hi - lo + 1.0)).floor())
            }
        }
    });
    it.register_fn("setrandomseed", |it, a| {
        it.seed_random(n(a, 0) as u64);
        Value::default()
    });
    // getGaussianRandom([mean [, sigma [, min [, max]]]]): a normal sample
    // mean + sigma*z, clamped to [min, max] when those are given.
    it.register_fn("getgaussianrandom", |it, a| {
        let u1 = (it.random_u32() as f64 + 1.0) / 4294967297.0;
        let u2 = it.random_u32() as f64 / 4294967296.0;
        let z = (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos();
        let mean = if a.is_empty() { 0.0 } else { n(a, 0) };
        let sigma = if a.len() < 2 { 1.0 } else { n(a, 1) };
        let mut v = mean + sigma * z;
        if a.len() >= 4 {
            let (lo, hi) = (n(a, 2), n(a, 3));
            if lo <= hi {
                v = v.max(lo).min(hi);
            }
        }
        Value::Num(v)
    });
    // vectors (space separated floats)
    fn vec3(v: &Value) -> [f64; 3] {
        let t = v.as_string();
        let w = split_tokens(&t, WS);
        let g = |i: usize| w.get(i).map(|x| crate::value::str_to_num(x)).unwrap_or(0.0);
        [g(0), g(1), g(2)]
    }
    fn fv(v: [f64; 3]) -> Value {
        Value::from(format!("{} {} {}", fmt_num(v[0]), fmt_num(v[1]), fmt_num(v[2])))
    }
    it.register_fn("vectoradd", |_, a| {
        let (x, y) = (vec3(&a[0]), vec3(&a[1]));
        fv([x[0] + y[0], x[1] + y[1], x[2] + y[2]])
    });
    it.register_fn("vectorsub", |_, a| {
        let (x, y) = (vec3(&a[0]), vec3(&a[1]));
        fv([x[0] - y[0], x[1] - y[1], x[2] - y[2]])
    });
    it.register_fn("vectorscale", |_, a| {
        let x = vec3(&a[0]);
        let k = n(a, 1);
        fv([x[0] * k, x[1] * k, x[2] * k])
    });
    it.register_fn("vectorlen", |_, a| {
        let x = vec3(&a[0]);
        Value::Num((x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt())
    });
    it.register_fn("vectordist", |_, a| {
        let (x, y) = (vec3(&a[0]), vec3(&a[1]));
        Value::Num(((x[0] - y[0]).powi(2) + (x[1] - y[1]).powi(2) + (x[2] - y[2]).powi(2)).sqrt())
    });
    it.register_fn("vectornormalize", |_, a| {
        let x = vec3(&a[0]);
        let l = (x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt();
        if l == 0.0 {
            fv([0.0, 0.0, 0.0])
        } else {
            fv([x[0] / l, x[1] / l, x[2] / l])
        }
    });
    it.register_fn("vectordot", |_, a| {
        let (x, y) = (vec3(&a[0]), vec3(&a[1]));
        Value::Num(x[0] * y[0] + x[1] * y[1] + x[2] * y[2])
    });
    it.register_fn("vectorcross", |_, a| {
        let (x, y) = (vec3(&a[0]), vec3(&a[1]));
        fv([x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]])
    });
}

fn register_files(it: &mut Interp) {
    it.register_fn("isfile", |it, a| {
        let p = it.expand_filename(&s(a, 0));
        Value::from(it.overlay.contains_key(&p.trim_start_matches("./").to_ascii_lowercase())
            || it.find_file(&p).is_some()
            || it.fallback.contains_key(&p.trim_start_matches("./").to_ascii_lowercase()))
    });
    it.register_fn("iswriteablefilename", |it, a| {
        let p = it.expand_filename(&s(a, 0));
        let path = it.write_path(&p);
        let ok = path.parent().map(|d| d.exists() || std::fs::create_dir_all(d).is_ok()).unwrap_or(false);
        Value::from(ok && !path.is_dir())
    });
    it.register_fn("expandfilename", |it, a| Value::from(it.expand_filename(&s(a, 0))));
    it.register_fn("filebase", |_, a| {
        let p = s(a, 0).replace('\\', "/");
        let f = p.rsplit('/').next().unwrap_or("");
        Value::from(match f.rfind('.') {
            Some(i) => f[..i].to_string(),
            None => f.to_string(),
        })
    });
    it.register_fn("filename", |_, a| Value::from(s(a, 0).replace('\\', "/").rsplit('/').next().unwrap_or("").to_string()));
    it.register_fn("filepath", |_, a| {
        let p = s(a, 0).replace('\\', "/");
        Value::from(match p.rfind('/') {
            Some(i) => p[..i].to_string(),
            None => String::new(),
        })
    });
    it.register_fn("fileext", |_, a| {
        let p = s(a, 0);
        let f = p.rsplit(['/', '\\']).next().unwrap_or("");
        Value::from(match f.rfind('.') {
            Some(i) => f[i..].to_string(),
            None => String::new(),
        })
    });
    it.register_fn("getfilecrc", |it, a| {
        let p = it.expand_filename(&s(a, 0));
        match it.find_file(&p).and_then(|f| std::fs::read(f).ok()) {
            Some(b) => Value::Num(crc32(&b) as f64),
            None => Value::Num(-1.0),
        }
    });
    it.register_fn("deletefile", |it, a| {
        let p = it.expand_filename(&s(a, 0));
        let path = it.write_path(&p);
        Value::from(std::fs::remove_file(path).is_ok())
    });
    it.register_fn("findfirstfile", |it, a| {
        let pat = it.expand_filename(&s(a, 0));
        let mut all = Vec::new();
        for r in it.roots.clone() {
            walk(&r, &r, &mut all, 0);
        }
        let mut hits: Vec<String> = all.into_iter().filter(|f| wildcard(&pat, f)).collect();
        hits.sort();
        hits.dedup();
        hits.reverse(); // pop() from the end yields ascending order
        let first = hits.pop().unwrap_or_default();
        FIND.with(|f| *f.borrow_mut() = hits);
        Value::from(first)
    });
    it.register_fn("findnextfile", |_, _| Value::from(FIND.with(|f| f.borrow_mut().pop().unwrap_or_default())));
    it.register_fn("getfilecount", |it, a| {
        let pat = it.expand_filename(&s(a, 0));
        let mut all = Vec::new();
        for r in it.roots.clone() {
            walk(&r, &r, &mut all, 0);
        }
        Value::from(all.iter().filter(|f| wildcard(&pat, f)).count())
    });

    // FileObject
    it.register_method("FileObject", "openForRead", |it, o, a| {
        let p = it.expand_filename(&s(a, 0));
        match it.find_file(&p).and_then(|f| std::fs::read(f).ok()) {
            Some(b) => {
                let text = String::from_utf8_lossy(&b).to_string();
                let lines = text.lines().map(|l| l.to_string()).collect();
                FILES.with(|f| f.borrow_mut().insert(o, FileState { lines, pos: 0, write: None }));
                Value::Num(1.0)
            }
            None => Value::Num(0.0),
        }
    });
    for (name, append) in [("openForWrite", false), ("openForAppend", true)] {
        it.register_method("FileObject", name, move |it, o, a| {
            let p = it.expand_filename(&s(a, 0));
            let path = it.write_path(&p);
            if let Some(d) = path.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            match std::fs::OpenOptions::new().create(true).write(true).append(append).truncate(!append).open(path) {
                Ok(f) => {
                    FILES.with(|m| m.borrow_mut().insert(o, FileState { lines: vec![], pos: 0, write: Some(f) }));
                    Value::Num(1.0)
                }
                Err(_) => Value::Num(0.0),
            }
        });
    }
    it.register_method("FileObject", "readLine", |_, o, _| {
        Value::from(FILES.with(|m| {
            let mut m = m.borrow_mut();
            match m.get_mut(&o) {
                Some(f) if f.pos < f.lines.len() => {
                    f.pos += 1;
                    f.lines[f.pos - 1].clone()
                }
                _ => String::new(),
            }
        }))
    });
    it.register_method("FileObject", "isEOF", |_, o, _| {
        Value::from(FILES.with(|m| m.borrow().get(&o).map(|f| f.pos >= f.lines.len()).unwrap_or(true)))
    });
    it.register_method("FileObject", "writeLine", |_, o, a| {
        FILES.with(|m| {
            if let Some(FileState { write: Some(f), .. }) = m.borrow_mut().get_mut(&o) {
                let _ = writeln!(f, "{}", s(a, 0));
            }
        });
        Value::default()
    });
    it.register_method("FileObject", "close", |_, o, _| {
        FILES.with(|m| m.borrow_mut().remove(&o));
        Value::default()
    });
}

fn register_objects(it: &mut Interp) {
    it.register_method("SimObject", "getName", |it, o, _| Value::from(it.object_name(o).map(|n| n.to_string()).unwrap_or_default()));
    it.register_method("SimObject", "getId", |_, o, _| Value::from(o));
    it.register_method("SimObject", "getClassName", |it, o, _| Value::from(it.class_of(o).map(|c| c.to_string()).unwrap_or_default()));
    it.register_method("SimObject", "getGroup", |it, o, _| Value::from(it.objects.get(&o).and_then(|x| x.group).unwrap_or(0)));
    it.register_method("SimObject", "setName", |it, o, a| {
        it.set_object_name(o, &s(a, 0));
        Value::default()
    });
    it.register_method("SimObject", "delete", |it, o, _| {
        it.delete_object(o);
        Value::default()
    });
    it.register_method("SimObject", "isMemberOfClass", |it, o, a| Value::from(it.is_member_of_class(o, &s(a, 0))));
    it.register_method("SimObject", "getFieldValue", |it, o, a| it.get_field(o, &s(a, 0)));
    it.register_method("SimObject", "setFieldValue", |it, o, a| {
        it.set_field(o, &s(a, 0), a.get(1).cloned().unwrap_or_default());
        Value::Num(1.0)
    });
    it.register_method("SimObject", "schedule", |it, o, a| {
        if a.len() < 2 {
            return Value::Num(0.0);
        }
        let delay = n(a, 0).max(0.0) as u64;
        Value::from(it.schedule(delay, Some(o), &s(a, 1), a[2..].to_vec()))
    });
    it.register_method("SimObject", "dump", |it, o, _| {
        let mut lines = Vec::new();
        if let Some(ob) = it.objects.get(&o) {
            lines.push(format!("Object {} ({}) class {}", o, ob.name.as_deref().unwrap_or(""), ob.class));
            let mut f: Vec<_> = ob.fields.iter().collect();
            f.sort_by(|a, b| a.0.cmp(b.0));
            for (k, v) in f {
                lines.push(format!("  {} = \"{}\"", k, v.as_string()));
            }
        }
        for l in lines {
            it.echo(&l);
        }
        Value::default()
    });
    // groups / sets
    it.register_method("SimSet", "add", |it, o, a| {
        for v in a {
            if let Some(c) = it.find_object(v) {
                it.add_to_group(o, c);
            }
        }
        Value::default()
    });
    it.register_method("SimSet", "remove", |it, o, a| {
        for v in a {
            if let Some(c) = it.find_object(v) {
                it.remove_from_group(o, c);
            }
        }
        Value::default()
    });
    it.register_method("SimSet", "getCount", |it, o, _| Value::from(it.group_children(o).len()));
    it.register_method("SimSet", "getObject", |it, o, a| {
        Value::from(it.group_children(o).get(n(a, 0).max(0.0) as usize).copied().unwrap_or(0))
    });
    it.register_method("SimSet", "isMember", |it, o, a| {
        Value::from(a.first().and_then(|v| it.find_object(v)).map(|c| it.group_children(o).contains(&c)).unwrap_or(false))
    });
    it.register_method("SimSet", "clear", |it, o, _| {
        for c in it.group_children(o) {
            it.remove_from_group(o, c);
        }
        Value::default()
    });
    it.register_method("SimSet", "deleteAll", |it, o, _| {
        for c in it.group_children(o) {
            it.delete_object(c);
        }
        Value::default()
    });
    it.register_method("SimSet", "listObjects", |it, o, _| {
        for c in it.group_children(o) {
            let line = format!("{} {}", c, it.class_of(c).unwrap_or_else(|| "".into()));
            it.echo(&line);
        }
        Value::default()
    });
    it.register_method("SimSet", "getFullPath", |it, o, _| {
        let mut parts = vec![];
        let mut cur = Some(o);
        while let Some(c) = cur {
            parts.push(it.object_name(c).map(|n| n.to_string()).unwrap_or_default());
            cur = it.objects.get(&c).and_then(|x| x.group);
        }
        parts.reverse();
        Value::from(parts.join("/"))
    });
    it.register_fn("findobject", |it, a| match it.find_object_str(&s(a, 0)) {
        Some(id) => Value::from(id),
        None => Value::default(),
    });
    it.register_fn("getdatablockgroup", |it, _| {
        Value::from(it.find_object_str("DataBlockGroup").unwrap_or(0))
    });
    it.register_fn("deletedatablocks", |it, _| {
        let ids: Vec<ObjId> = it.objects.values().filter(|o| o.datablock).map(|o| o.id).collect();
        for id in ids {
            it.delete_object(id);
        }
        Value::default()
    });
}

/// `ActionMap` bindings are recorded on the object; the input layer reads them.
fn register_actionmap(it: &mut Interp) {
    it.register_method("ActionMap", "bind", |it, o, a| {
        // bind(device, action, [modifier(s)...], command)
        if a.len() < 3 {
            it.error("ActionMap.bind(device, action, [modifier, spec], command)");
            return Value::Num(0.0);
        }
        let key = format!("bind\u{1}{}\u{1}{}", s(a, 0), s(a, 1)).to_ascii_lowercase();
        let rest: Vec<String> = a[2..].iter().map(|v| v.as_string()).collect();
        it.set_field(o, &key, rest.join("\t"));
        Value::Num(1.0)
    });
    it.register_method("ActionMap", "bindCmd", |it, o, a| {
        let key = format!("bindcmd\u{1}{}\u{1}{}", s(a, 0), s(a, 1)).to_ascii_lowercase();
        it.set_field(o, &key, format!("{}\t{}", s(a, 2), s(a, 3)));
        Value::Num(1.0)
    });
    it.register_method("ActionMap", "unbind", |it, o, a| {
        let k1 = format!("bind\u{1}{}\u{1}{}", s(a, 0), s(a, 1)).to_ascii_lowercase();
        let k2 = format!("bindcmd\u{1}{}\u{1}{}", s(a, 0), s(a, 1)).to_ascii_lowercase();
        if let Some(ob) = it.objects.get_mut(&o) {
            ob.fields.remove(&k1);
            ob.fields.remove(&k2);
        }
        Value::Num(1.0)
    });
    it.register_method("ActionMap", "push", |it, o, _| {
        if let Some(set) = it.find_object_str("ActiveActionMapSet") {
            it.add_to_group(set, o);
        }
        Value::default()
    });
    it.register_method("ActionMap", "pop", |it, o, _| {
        if let Some(set) = it.find_object_str("ActiveActionMapSet") {
            it.remove_from_group(set, o);
        }
        Value::default()
    });
    it.register_method("ActionMap", "getBinding", |it, o, a| it.get_field(o, &format!("bind\u{1}{}", s(a, 0))));
    it.register_method("ActionMap", "getCommand", |_, _, _| Value::default());
    it.register_method("ActionMap", "isInverted", |_, _, _| Value::Num(0.0));
    it.register_method("ActionMap", "getScale", |_, _, _| Value::Num(1.0));
    it.register_method("ActionMap", "getDeadZone", |_, _, _| Value::from("0 0"));
}

/// Hardware / platform functions that have no meaning in a headless build.
/// They exist so scripts keep running; `trace_missing` reports their use.
fn register_stubs(it: &mut Interp) {
    const ZERO: &[&str] = &[
        "OpenALRegisterExtensions", "alxCreateSource",
        "alxSource3f", "alxSourcef", "alxSourcei", "alxGetSource3f", "alxGetSourcef", "alxGetSourcei", "alxGetWaveLen",
        "alListener3f", "alGetListener3f", "alGetListeneri", "activateDirectInput", "deactivateDirectInput",
        "activateKeyboard", "deactivateKeyboard", "enableMouse", "disableMouse", "enableJoystick", "disableJoystick",
        "isJoystickDetected", "getJoystickAxes", "echoInputState", "lockMouse", "videoSetGammaCorrection",
        "setVerticalSync", "setShadowDetailLevel", "setZoomSpeed", "setFov", "setDefaultFov", "setDisplayDevice",
        "setScreenMode", "setOpenGLAnisotropy", "setOpenGLMipReduction", "setOpenGLInteriorMipReduction",
        "setOpenGLSkyMipReduction", "setOpenGLTextureCompressionHint", "setInteriorRenderMode", "showInterior",
        "purgeResources", "clearTextureHolds", "GLEnableMetrics", "GLEnableOutline", "screenShot", "profilerEnable",
        "profilerDump", "FreeMemoryDump", "StartFoliageReplication", "lightScene", "addMaterialMapping",
        "restartPathManager", "isDemoPlaying", "isDemoRecording", "playDemo", "startRecord", "stopRecord",
        "isFreePlayExpired", "isKoreanBuild", "isTimeLimitSupported", "enableTimeLimit", "getTimeRemaining",
        "isPurchaseSupported", "isRegistrationSupported", "isSoloLimitSupported", "isExitGuiSupported",
        "isProductRegistered", "purchaseProduct", "validateAndRegisterShockwaveKey", "ignitionOpen", "ignitionClose",
        "ignitionCancelRegistration", "ignitionRegisterProduct", "ignitionGetRegistrationStatus",
        "toggleZoomFOV", "wakeUpMainMenu", "makeTestTerrain", "getTerrainHeight",
    ];
    for name in ZERO {
        it.register_fn(name, |_, _| Value::Num(0.0));
    }
    for name in ["ignitionGetUserName", "ignitionGetMachineGUID", "alGetString"] {
        it.register_fn(name, |_, _| Value::default());
    }
    it.register_fn("getdesktopresolution", |_, _| Value::from("1024 768 32"));
    it.register_fn("getresolutionlist", |_, _| Value::from("640 480 32\t800 600 32\t1024 768 32"));
    it.register_fn("gotowebpage", |it, a| {
        let m = format!("gotoWebPage: {}", s(a, 0));
        it.echo(&m);
        Value::default()
    });
    it.register_fn("createcanvas", |it, a| {
        if it.find_object_str("Canvas").is_none() {
            let id = it.create_object("GuiCanvas", Some("Canvas"), false);
            it.set_field(id, "title", s(a, 0));
        }
        Value::Num(1.0)
    });
    let _ = Level::Info;
}
