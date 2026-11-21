//! Tree-walking TorqueScript interpreter and the console/object model it runs on.

use crate::ast::*;
use crate::lexer::AssignKind;
use crate::parser::parse_script;
use crate::value::{fmt_num, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub type ObjId = u32;
pub type NativeFn = Rc<dyn Fn(&mut Interp, Option<ObjId>, &[Value]) -> Value>;

#[derive(Clone)]
pub enum Callable {
    Script(Rc<FuncDef>),
    Native(NativeFn),
}

#[derive(Default)]
struct FuncEntry {
    base: Option<Callable>,
    overlays: Vec<(Rc<str>, Callable)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Info,
    Warn,
    Error,
}

pub struct SimObject {
    pub id: ObjId,
    pub class: Rc<str>,
    pub name: Option<Rc<str>>,
    pub fields: HashMap<String, Value>,
    pub children: Vec<ObjId>,
    pub group: Option<ObjId>,
    pub datablock: bool,
    pub parent_db: Option<ObjId>,
}

struct Frame {
    locals: HashMap<String, Value>,
    /// lower-case name of the running function (empty for file/top level)
    #[allow(dead_code)]
    fn_name: String,
    /// remaining callables for `Parent::`
    chain: Vec<Callable>,
    /// script file the running code was *defined* in (drives `~/` and `./`)
    file: String,
}

pub enum Flow {
    Normal,
    Break,
    Continue,
    Return(Value),
}

struct Event {
    id: u32,
    target: Option<ObjId>,
    func: String,
    args: Vec<Value>,
}

struct Package {
    funcs: Vec<Rc<FuncDef>>,
    active: bool,
}

const DATABLOCK_ID_FIRST: ObjId = 3;
const DYNAMIC_ID_FIRST: ObjId = 1024;
const MAX_DEPTH: usize = 400;

thread_local! {
    /// Files looked up since the last [`take_file_trace`], when tracing is on (a debugging aid for finding what a slow frame loaded).
    static FILE_TRACE: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

/// Starts or stops recording the files the game looks up.
pub fn trace_files(on: bool) {
    FILE_TRACE.with(|t| *t.borrow_mut() = if on { Some(Vec::new()) } else { None });
}

/// The files looked up since the last call (up to 64).
pub fn take_file_trace() -> Vec<String> {
    FILE_TRACE.with(|t| t.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default())
}

pub struct Interp {
    pub globals: HashMap<String, Value>,
    pub objects: HashMap<ObjId, SimObject>,
    /// Name dictionary. Like the original engine, duplicate names are allowed:
    /// the newest object shadows older ones and removal restores them.
    names: HashMap<String, Vec<ObjId>>,
    next_obj: ObjId,
    next_db: ObjId,
    funcs: HashMap<(String, String), FuncEntry>,
    packages: HashMap<String, Package>,
    frames: Vec<Frame>,
    events: BTreeMap<(u64, u64), Event>,
    event_index: HashMap<u32, (u64, u64)>,
    next_event: u32,
    event_seq: u64,
    pub sim_time: u64,
    pub tags: Vec<String>,
    pub roots: Vec<PathBuf>,
    script_stack: Vec<String>,
    rng: u64,
    pub quit: bool,
    sink: Box<dyn FnMut(Level, &str)>,
    /// Opaque slot for the embedding application.
    pub user: Option<Box<dyn std::any::Any>>,
    /// Silently ignore unknown methods on objects whose class is an engine
    /// class we do not model (rendering, GUI, sound...).
    pub lenient_engine_classes: bool,
    pub trace_missing: bool,
    pub mod_paths: Vec<String>,
    /// In-memory script files that take precedence over anything found under `roots`
    /// (key: lower-case path relative to the root, `/` separators).
    pub overlay: HashMap<String, Rc<str>>,
    /// Built-in script sources, used only when no file of that name is found in any root.
    pub fallback: HashMap<String, &'static [u8]>,
    /// Typed extension slots for engine subsystems (GUI, renderer, ...). Entries are shared handles so
    /// a native can keep using its subsystem while it calls back into script code.
    ext: HashMap<std::any::TypeId, Rc<dyn std::any::Any>>,
    /// Called for every script field assignment on an object; may rewrite the value (the GUI uses
    /// this to expand `./` and `~/` in filename fields at the moment the script sets them).
    pub field_filter: Option<Rc<dyn Fn(&Interp, ObjId, &str, Value) -> Value>>,
}

fn lc(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// Parent class in the (partial) engine class hierarchy.
pub fn engine_parent(class_lc: &str) -> Option<&'static str> {
    Some(match class_lc {
        "simobject" => return None,
        "simset" | "scriptobject" | "simdatablock" | "netobject" | "guicontrolprofile" | "guicursor" | "actionmap"
        | "fileobject" | "tcpobject" | "messagevector" | "simdatablockgroup" => "simobject",
        "simgroup" => "simset",
        "scriptgroup" => "simgroup",
        "httpobject" => "tcpobject",
        "netconnection" => "simgroup",
        "gameconnection" => "netconnection",
        "aiconnection" => "gameconnection",
        "sceneobject" | "scopealwaysshape" => "netobject",
        "gamebase" => "sceneobject",
        "shapebase" | "staticshape" | "item" | "trigger" | "camera" | "lightbase" => "gamebase",
        "ball" | "player" | "vehicle" | "projectile" => "shapebase",
        "wheeledvehicle" => "vehicle",
        "terrainblock" | "sky" | "sun" | "interiorinstance" | "precipitation" | "particleemitternode" | "waterblock"
        | "missionarea" | "fxlight" | "lightning" | "explosion" | "debris" | "fxfoliagereplicator" | "fxshapereplicator" => "sceneobject",
        "coursetarget" => "staticshape",
        "ballcamera" => "camera",
        "dynamicshape" => "staticshape",
        "guicanvas" => "guicontrol",
        "guicontrol" => "simgroup",
        "guibuttonbasectrl" | "guiwindowctrl" | "guitexteditctrl" | "guipopupmenuctrl" => "guitextctrl",
        "guibuttonctrl" | "guianimatedbuttonctrl" | "guicheckboxctrl" | "guiradioctrl" => "guibuttonbasectrl",
        "guimltexteditctrl" => "guimltextctrl",
        "guitextlistctrl" => "guiarrayctrl",
        "guicontrollistpopup" => "guipopupmenuctrl",
        "guianimatedbitmapctrl" => "guibitmapctrl",
        c if c.ends_with("data") => "simdatablock",
        c if c.starts_with("gui") => "guicontrol",
        _ => return None,
    })
}

impl Default for Interp {
    fn default() -> Self {
        Self::new()
    }
}

impl Interp {
    pub fn new() -> Interp {
        let mut it = Interp {
            globals: HashMap::new(),
            objects: HashMap::new(),
            names: HashMap::new(),
            next_obj: DYNAMIC_ID_FIRST,
            next_db: DATABLOCK_ID_FIRST,
            funcs: HashMap::new(),
            packages: HashMap::new(),
            frames: vec![Frame { locals: HashMap::new(), fn_name: String::new(), chain: Vec::new(), file: String::new() }],
            events: BTreeMap::new(),
            event_index: HashMap::new(),
            next_event: 1,
            event_seq: 0,
            sim_time: 0,
            tags: Vec::new(),
            roots: vec![PathBuf::from(".")],
            script_stack: Vec::new(),
            rng: 0x9E3779B97F4A7C15,
            quit: false,
            sink: Box::new(|lvl, msg| match lvl {
                Level::Info => println!("{}", msg),
                Level::Warn => println!("warning: {}", msg),
                Level::Error => eprintln!("error: {}", msg),
            }),
            user: None,
            lenient_engine_classes: true,
            trace_missing: false,
            mod_paths: Vec::new(),
            overlay: HashMap::new(),
            fallback: HashMap::new(),
            ext: HashMap::new(),
            field_filter: None,
        };
        crate::natives::register_all(&mut it);
        crate::natives::init_sim(&mut it);
        it
    }

    // ------------------------------------------------------------------ extensions

    pub fn ext_insert<T: 'static>(&mut self, v: Rc<T>) {
        self.ext.insert(std::any::TypeId::of::<T>(), v);
    }

    pub fn ext_get<T: 'static>(&self) -> Option<Rc<T>> {
        self.ext.get(&std::any::TypeId::of::<T>()).cloned().and_then(|a| a.downcast::<T>().ok())
    }

    fn filter_field(&self, id: ObjId, key: &str, v: Value) -> Value {
        match &self.field_filter {
            Some(f) => f(self, id, key, v),
            None => v,
        }
    }

    // ------------------------------------------------------------------ console

    pub fn set_sink(&mut self, f: Box<dyn FnMut(Level, &str)>) {
        self.sink = f;
    }
    pub fn log(&mut self, level: Level, msg: &str) {
        (self.sink)(level, msg);
    }
    pub fn echo(&mut self, msg: &str) {
        self.log(Level::Info, msg);
    }
    pub fn warn(&mut self, msg: &str) {
        self.log(Level::Warn, msg);
    }
    pub fn error(&mut self, msg: &str) {
        self.log(Level::Error, msg);
    }

    // ---------------------------------------------------------------- variables

    pub fn set_global(&mut self, name: &str, v: impl Into<Value>) {
        self.globals.insert(lc(name.trim_start_matches('$')), v.into());
    }
    pub fn get_global(&self, name: &str) -> Value {
        self.globals.get(&lc(name.trim_start_matches('$'))).cloned().unwrap_or_default()
    }

    fn var_key(&mut self, v: &VarRef) -> String {
        if v.index.is_empty() {
            return v.name.to_string();
        }
        let mut k = v.name.to_string();
        for (i, e) in v.index.iter().enumerate() {
            if i > 0 {
                k.push('_');
            }
            let iv = self.eval(e);
            k.push_str(&lc(&iv.as_string()));
        }
        k
    }

    fn get_var(&mut self, v: &VarRef) -> Value {
        let k = self.var_key(v);
        if v.global {
            self.globals.get(&k).cloned().unwrap_or_default()
        } else {
            self.frames.last().unwrap().locals.get(&k).cloned().unwrap_or_default()
        }
    }

    /// Set a local variable in the innermost frame (used by natives such as `nextToken`).
    pub fn set_local(&mut self, name: &str, v: impl Into<Value>) {
        let k = lc(name);
        self.frames.last_mut().unwrap().locals.insert(k, v.into());
    }

    fn set_var_key(&mut self, global: bool, k: String, val: Value) {
        if global {
            self.globals.insert(k, val);
        } else {
            self.frames.last_mut().unwrap().locals.insert(k, val);
        }
    }

    // ------------------------------------------------------------------ objects

    pub fn find_object(&self, v: &Value) -> Option<ObjId> {
        match v {
            Value::Num(n) => {
                let id = *n as ObjId;
                if *n >= 0.0 && self.objects.contains_key(&id) {
                    Some(id)
                } else {
                    None
                }
            }
            Value::Str(s) => self.find_object_str(s),
        }
    }

    pub fn find_object_str(&self, s: &str) -> Option<ObjId> {
        let t = s.trim();
        if t.is_empty() {
            return None;
        }
        if t.bytes().all(|c| c.is_ascii_digit()) {
            if let Ok(id) = t.parse::<ObjId>() {
                return self.objects.get(&id).map(|o| o.id);
            }
        }
        if t.contains('/') {
            // "Group/Child/Grandchild": the first element by name, the rest by child name
            let mut parts = t.split('/').filter(|p| !p.is_empty());
            let mut cur = self.names.get(&lc(parts.next()?)).and_then(|v| v.last().copied())?;
            for p in parts {
                let want = lc(p);
                cur = self.objects.get(&cur)?.children.iter().copied().find(|c| self.objects.get(c).and_then(|o| o.name.as_ref()).map(|n| lc(n) == want).unwrap_or(false))?;
            }
            return Some(cur);
        }
        self.names.get(&lc(t)).and_then(|v| v.last().copied())
    }

    pub fn object_name(&self, id: ObjId) -> Option<Rc<str>> {
        self.objects.get(&id).and_then(|o| o.name.clone())
    }

    pub fn engine_chain(&self, class: &str) -> Vec<String> {
        let mut v = Vec::new();
        let mut c = lc(class);
        loop {
            v.push(c.clone());
            match engine_parent(&c) {
                Some(p) => c = p.to_string(),
                None => break,
            }
            if v.len() > 16 {
                break;
            }
        }
        if !v.iter().any(|x| x == "simobject") {
            v.push("simobject".into());
        }
        v
    }

    /// Namespaces searched for a method on `id`, most specific first.
    pub fn object_namespaces(&self, id: ObjId) -> Vec<String> {
        let mut v = Vec::new();
        if let Some(o) = self.objects.get(&id) {
            if let Some(n) = &o.name {
                v.push(lc(n));
            }
            if let Some(p) = o.parent_db.and_then(|p| self.objects.get(&p)).and_then(|p| p.name.clone()) {
                v.push(lc(&p));
            }
            for f in ["class", "superclass"] {
                if let Some(c) = o.fields.get(f) {
                    let c = lc(&c.as_string());
                    if !c.is_empty() && !v.contains(&c) {
                        v.push(c);
                    }
                }
            }
            for c in self.engine_chain(&o.class) {
                if !v.contains(&c) {
                    v.push(c);
                }
            }
        }
        v
    }

    pub fn is_member_of_class(&self, id: ObjId, class: &str) -> bool {
        let c = lc(class);
        self.object_namespaces(id).iter().any(|n| *n == c)
    }

    pub fn class_of(&self, id: ObjId) -> Option<Rc<str>> {
        self.objects.get(&id).map(|o| o.class.clone())
    }

    pub fn get_field(&self, id: ObjId, name: &str) -> Value {
        self.objects.get(&id).and_then(|o| o.fields.get(&lc(name)).cloned()).unwrap_or_default()
    }
    pub fn set_field(&mut self, id: ObjId, name: &str, v: impl Into<Value>) {
        if let Some(o) = self.objects.get_mut(&id) {
            o.fields.insert(lc(name), v.into());
        }
    }

    pub fn group_children(&self, id: ObjId) -> Vec<ObjId> {
        self.objects.get(&id).map(|o| o.children.clone()).unwrap_or_default()
    }

    pub fn add_to_group(&mut self, group: ObjId, child: ObjId) {
        if group == child || !self.objects.contains_key(&group) {
            return;
        }
        if let Some(old) = self.objects.get(&child).and_then(|o| o.group) {
            if let Some(g) = self.objects.get_mut(&old) {
                g.children.retain(|c| *c != child);
            }
        }
        if let Some(g) = self.objects.get_mut(&group) {
            if !g.children.contains(&child) {
                g.children.push(child);
            }
        }
        if let Some(c) = self.objects.get_mut(&child) {
            c.group = Some(group);
        }
    }

    pub fn remove_from_group(&mut self, group: ObjId, child: ObjId) {
        if let Some(g) = self.objects.get_mut(&group) {
            g.children.retain(|c| *c != child);
        }
        if let Some(c) = self.objects.get_mut(&child) {
            if c.group == Some(group) {
                c.group = None;
            }
        }
    }

    /// Create and register a bare object (no script callbacks).
    /// Names of the script functions currently running, innermost last (debugging aid).
    pub fn stack_names(&self) -> Vec<String> {
        self.frames.iter().map(|f| f.fn_name.clone()).filter(|n| !n.is_empty()).collect()
    }

    pub fn create_object(&mut self, class: &str, name: Option<&str>, datablock: bool) -> ObjId {
        let id = if datablock {
            let id = self.next_db;
            self.next_db += 1;
            id
        } else {
            let id = self.next_obj;
            self.next_obj += 1;
            id
        };
        let name_rc = name.filter(|n| !n.is_empty()).map(Rc::from);
        if let Some(n) = &name_rc {
            self.names.entry(lc(n)).or_default().push(id);
        }
        self.objects.insert(
            id,
            SimObject {
                id,
                class: Rc::from(class),
                name: name_rc,
                fields: HashMap::new(),
                children: Vec::new(),
                group: None,
                datablock,
                parent_db: None,
            },
        );
        id
    }

    /// Creates an object under a chosen id (a replica of an object that lives in another interpreter). The id must be
    /// free; the ordinary counters are not touched, so keep such ids outside the ranges they hand out.
    pub fn create_object_with_id(&mut self, id: ObjId, class: &str, name: Option<&str>, datablock: bool) -> Option<ObjId> {
        if self.objects.contains_key(&id) {
            return None;
        }
        let name_rc = name.filter(|n| !n.is_empty()).map(Rc::from);
        if let Some(n) = &name_rc {
            self.names.entry(lc(n)).or_default().push(id);
        }
        self.objects.insert(id, SimObject { id, class: Rc::from(class), name: name_rc, fields: HashMap::new(), children: Vec::new(), group: None, datablock, parent_db: None });
        Some(id)
    }

    /// Removes an object without calling any script (`onRemove`) and without touching its children.
    pub fn remove_object_quietly(&mut self, id: ObjId) {
        if let Some(o) = self.objects.remove(&id) {
            if let Some(n) = &o.name {
                self.unname(n, id);
            }
            if let Some(g) = o.group {
                if let Some(g) = self.objects.get_mut(&g) {
                    g.children.retain(|c| *c != id);
                }
            }
        }
    }

    pub fn set_object_name(&mut self, id: ObjId, name: &str) {
        if let Some(old) = self.objects.get(&id).and_then(|o| o.name.clone()) {
            self.unname(&old, id);
        }
        let n = if name.is_empty() { None } else { Some(Rc::<str>::from(name)) };
        if let Some(n) = &n {
            self.names.entry(lc(n)).or_default().push(id);
        }
        if let Some(o) = self.objects.get_mut(&id) {
            o.name = n;
        }
    }

    fn unname(&mut self, name: &str, id: ObjId) {
        let k = lc(name);
        if let Some(v) = self.names.get_mut(&k) {
            v.retain(|x| *x != id);
            if v.is_empty() {
                self.names.remove(&k);
            }
        }
    }

    pub fn delete_object(&mut self, id: ObjId) {
        if !self.objects.contains_key(&id) {
            return;
        }
        self.call_method_opt(id, "onremove", &[]);
        let kids = self.group_children(id);
        for k in kids {
            self.delete_object(k);
        }
        if let Some(o) = self.objects.remove(&id) {
            if let Some(n) = &o.name {
                self.unname(n, id);
            }
            if let Some(g) = o.group {
                if let Some(g) = self.objects.get_mut(&g) {
                    g.children.retain(|c| *c != id);
                }
            }
        }
    }

    // ---------------------------------------------------------------- functions

    pub fn register_fn(&mut self, name: &str, f: impl Fn(&mut Interp, &[Value]) -> Value + 'static) {
        let nf: NativeFn = Rc::new(move |it, _this, args| f(it, args));
        self.funcs.entry((String::new(), lc(name))).or_default().base = Some(Callable::Native(nf));
    }

    /// Register a native function in a namespace, called as `Ns::name(...)` with no object (`BanList::export(...)`).
    pub fn register_ns_fn(&mut self, ns: &str, name: &str, f: impl Fn(&mut Interp, &[Value]) -> Value + 'static) {
        let nf: NativeFn = Rc::new(move |it, _this, args| f(it, args));
        self.funcs.entry((lc(ns), lc(name))).or_default().base = Some(Callable::Native(nf));
    }

    /// Register a native method; `args[0]` is NOT the object, the object is
    /// passed separately.
    pub fn register_method(&mut self, class: &str, name: &str, f: impl Fn(&mut Interp, ObjId, &[Value]) -> Value + 'static) {
        let nf: NativeFn = Rc::new(move |it, this, args| match this {
            Some(o) => f(it, o, args),
            None => Value::default(),
        });
        self.funcs.entry((lc(class), lc(name))).or_default().base = Some(Callable::Native(nf));
    }

    pub fn has_function(&self, ns: &str, name: &str) -> bool {
        self.funcs
            .get(&(lc(ns), lc(name)))
            .map(|e| e.base.is_some() || !e.overlays.is_empty())
            .unwrap_or(false)
    }

    fn define_function(&mut self, f: Rc<FuncDef>) {
        let e = self.funcs.entry((f.ns.clone(), lc(&f.name))).or_default();
        e.base = Some(Callable::Script(f));
    }

    fn find_chain(&self, namespaces: &[String], name_lc: &str) -> Vec<Callable> {
        let mut out = Vec::new();
        for ns in namespaces {
            if let Some(e) = self.funcs.get(&(ns.clone(), name_lc.to_string())) {
                for (_, c) in e.overlays.iter().rev() {
                    out.push(c.clone());
                }
                if let Some(b) = &e.base {
                    out.push(b.clone());
                }
            }
        }
        out
    }

    pub fn activate_package(&mut self, name: &str) -> bool {
        let key = lc(name);
        let funcs = match self.packages.get_mut(&key) {
            Some(p) if !p.active => {
                p.active = true;
                p.funcs.clone()
            }
            Some(_) => return true,
            None => return false,
        };
        for f in funcs {
            let e = self.funcs.entry((f.ns.clone(), lc(&f.name))).or_default();
            e.overlays.push((Rc::from(key.as_str()), Callable::Script(f)));
        }
        true
    }

    pub fn deactivate_package(&mut self, name: &str) {
        let key = lc(name);
        if let Some(p) = self.packages.get_mut(&key) {
            p.active = false;
        }
        for e in self.funcs.values_mut() {
            e.overlays.retain(|(p, _)| **p != *key);
        }
    }

    fn invoke(&mut self, chain: Vec<Callable>, this: Option<ObjId>, args: &[Value]) -> Value {
        let mut chain = chain;
        if chain.is_empty() {
            return Value::default();
        }
        let first = chain.remove(0);
        match first {
            Callable::Native(f) => f(self, this, args),
            Callable::Script(def) => {
                if self.frames.len() > MAX_DEPTH {
                    self.error("script stack overflow");
                    return Value::default();
                }
                let mut locals = HashMap::new();
                let mut it = args.iter();
                let mut params = def.params.iter();
                if let Some(t) = this {
                    if let Some(p) = params.next() {
                        locals.insert(lc(p), Value::Num(t as f64));
                    }
                }
                for p in params {
                    locals.insert(lc(p), it.next().cloned().unwrap_or_default());
                }
                self.frames.push(Frame { locals, fn_name: lc(&def.name), chain, file: def.file.to_string() });
                let flow = self.exec_block(&def.body);
                self.frames.pop();
                match flow {
                    Flow::Return(v) => v,
                    _ => Value::default(),
                }
            }
        }
    }

    /// Call a global function (or `Ns::name`) by name.
    pub fn call(&mut self, name: &str, args: &[Value]) -> Value {
        let n = lc(name);
        let (ns, fname) = match n.rfind("::") {
            Some(p) => (n[..p].to_string(), n[p + 2..].to_string()),
            None => (String::new(), n.clone()),
        };
        let nss = if ns.is_empty() { vec![String::new()] } else { self.ns_with_ancestors(&ns) };
        let chain = self.find_chain(&nss, &fname);
        if chain.is_empty() {
            self.error(&format!("{}: Unknown command {}.", self.cur_script_name(), name));
            return Value::default();
        }
        self.invoke(chain, None, args)
    }

    fn ns_with_ancestors(&self, ns: &str) -> Vec<String> {
        let mut v = vec![ns.to_string()];
        let mut c = ns.to_string();
        while let Some(p) = engine_parent(&c) {
            v.push(p.to_string());
            c = p.to_string();
        }
        v
    }

    pub fn call_method(&mut self, obj: ObjId, name: &str, args: &[Value]) -> Value {
        match self.call_method_opt(obj, &lc(name), args) {
            Some(v) => v,
            None => {
                let cls = self.class_of(obj).map(|c| c.to_string()).unwrap_or_default();
                let modeled = matches!(
                    lc(&cls).as_str(),
                    "simobject" | "simset" | "simgroup" | "scriptobject" | "scriptgroup" | "fileobject" | "httpobject" | "tcpobject"
                );
                if modeled || !self.lenient_engine_classes || self.trace_missing {
                    let on = self.object_name(obj).map(|n| n.to_string()).unwrap_or_default();
                    self.error(&format!("{}: Unknown command {} on {} ({}).", self.cur_script_name(), name, cls, on));
                }
                Value::default()
            }
        }
    }

    /// Call a method if any function exists for it in the object's namespaces.
    pub fn call_method_opt(&mut self, obj: ObjId, name_lc: &str, args: &[Value]) -> Option<Value> {
        let nss = self.object_namespaces(obj);
        let chain = self.find_chain(&nss, name_lc);
        if chain.is_empty() {
            return None;
        }
        Some(self.invoke(chain, Some(obj), args))
    }

    fn cur_script_name(&self) -> String {
        self.script_stack.last().cloned().unwrap_or_else(|| "<console>".into())
    }

    // -------------------------------------------------------------- files / exec

    pub fn add_root(&mut self, p: impl Into<PathBuf>) {
        self.roots.push(p.into());
    }

    /// Case-insensitive path lookup under the search roots.
    pub fn find_file(&self, rel: &str) -> Option<PathBuf> {
        let found = self.find_file_untraced(rel);
        if found.is_some() {
            FILE_TRACE.with(|t| {
                if let Some(v) = t.borrow_mut().as_mut() {
                    if v.len() < 64 {
                        v.push(rel.to_string());
                    }
                }
            });
        }
        found
    }

    fn find_file_untraced(&self, rel: &str) -> Option<PathBuf> {
        let rel = rel.trim_start_matches("./").replace('\\', "/");
        // names come from missions and, in a game, from the host: nothing outside the game's own folders may be opened
        if rel.split('/').any(|c| c == "..") {
            return None;
        }
        let drive = rel.len() >= 2 && rel.as_bytes()[1] == b':';
        if rel.starts_with('/') || drive {
            // an absolute name (`/x`, or `C:/x` on Windows, where the game's own folders are absolute) that already points into one of the
            // game's folders is good as it is
            let p = PathBuf::from(&rel);
            if self.roots.iter().any(|r| p.starts_with(r)) && p.is_file() {
                return Some(p);
            }
            // a drive name that is not inside them opens nothing
            if drive {
                return None;
            }
        }
        // anything else with a leading slash is relative to the game's folders: the scripts and the scene build names as
        // `dir + "/" + name`, which for a file without a folder (a terrain's materials) is `/name`
        let rel = rel.trim_start_matches('/').to_string();
        for root in &self.roots {
            let direct = root.join(&rel);
            if direct.is_file() {
                return Some(direct);
            }
            let mut cur = root.clone();
            let mut ok = true;
            for comp in rel.split('/').filter(|c| !c.is_empty()) {
                let exact = cur.join(comp);
                if exact.exists() {
                    cur = exact;
                    continue;
                }
                let mut found = None;
                if let Ok(rd) = std::fs::read_dir(&cur) {
                    for e in rd.flatten() {
                        if e.file_name().to_string_lossy().eq_ignore_ascii_case(comp) {
                            found = Some(e.path());
                            break;
                        }
                    }
                }
                match found {
                    Some(p) => cur = p,
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && cur.is_file() {
                return Some(cur);
            }
        }
        None
    }

    /// Where a file the scripts write goes: under the first root, reusing folders and a file that exist in another letter case
    /// (`common/server/x.cs` lands in `Common/Server/` on a case-sensitive file system rather than making a second `common`
    /// folder that would shadow the first).
    pub fn write_path(&self, rel: &str) -> PathBuf {
        let rel = rel.trim_start_matches("./").replace('\\', "/");
        let mut cur = self.roots.first().cloned().unwrap_or_default();
        let mut matching = true;
        // never out of the first folder: `..` and a drive letter are dropped
        for comp in rel.split('/').filter(|c| !c.is_empty() && *c != ".." && !c.ends_with(':')) {
            let exact = cur.join(comp);
            if matching {
                // the spelling that is on disk wins, also on a file system that ignores case (macOS, Windows), where
                // `common` would "exist" as `COMMON` and the path would otherwise come back spelled as asked
                let mut hit: Option<PathBuf> = None;
                if let Ok(rd) = std::fs::read_dir(&cur) {
                    for e in rd.flatten() {
                        let name = e.file_name().to_string_lossy().into_owned();
                        if name == comp {
                            hit = Some(e.path());
                            break;
                        }
                        if hit.is_none() && name.eq_ignore_ascii_case(comp) {
                            hit = Some(e.path());
                        }
                    }
                }
                match hit {
                    Some(p) => {
                        cur = p;
                        continue;
                    }
                    None => matching = false,
                }
            }
            cur = exact;
        }
        cur
    }

    /// Expand `~/` (current mod) and `./` (current script directory).
    pub fn expand_filename(&self, name: &str) -> String {
        let name = name.replace('\\', "/");
        // `~/` and `./` are relative to the file the *running code was defined in*
        // (the engine tracks this per code block), not the file being executed.
        let cur = self
            .frames
            .iter()
            .rev()
            .map(|f| f.file.clone())
            .find(|f| !f.is_empty())
            .or_else(|| self.script_stack.last().cloned())
            .unwrap_or_default();
        if let Some(rest) = name.strip_prefix("~/") {
            let mod_dir = cur.split('/').next().filter(|s| !s.is_empty() && cur.contains('/')).unwrap_or("fps");
            return format!("{}/{}", mod_dir, rest);
        }
        if let Some(rest) = name.strip_prefix("./") {
            let dir = Path::new(&cur).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
            return if dir.is_empty() { rest.to_string() } else { format!("{}/{}", dir, rest) };
        }
        name
    }

    /// Register an embedded script that shadows the on-disk file of the same name.
    pub fn add_overlay(&mut self, rel: &str, src: &str) {
        self.overlay.insert(lc(&rel.replace('\\', "/")), Rc::from(src));
    }

    /// Register a built-in script that is used only when no root has a file of that name.
    pub fn add_fallback(&mut self, rel: &str, src: &'static [u8]) {
        self.fallback.insert(lc(&rel.replace('\\', "/")), src);
    }

    /// The built-in source for `rel`, if there is one.
    pub fn fallback_source(&self, rel: &str) -> Option<String> {
        self.fallback.get(&lc(rel.trim_start_matches("./"))).map(|b| String::from_utf8_lossy(b).into_owned())
    }

    pub fn exec_file(&mut self, name: &str) -> bool {
        let rel = self.expand_filename(name);
        if let Some(src) = self.overlay.get(&lc(rel.trim_start_matches("./"))).cloned() {
            return self.exec_source(&src, &rel);
        }
        let path = match self.find_file(&rel) {
            Some(p) => p,
            None => {
                if let Some(src) = self.fallback_source(&rel) {
                    return self.exec_source(&src, &rel);
                }
                if self.find_file(&format!("{}.dso", rel)).is_some() {
                    self.error(&format!(
                        "{}: only a compiled script (.dso) exists and DSO bytecode is not supported yet",
                        rel
                    ));
                } else {
                    self.error(&format!("Missing file: {}!", rel));
                }
                return false;
            }
        };
        let src = match std::fs::read(&path) {
            Ok(b) => String::from_utf8_lossy(&b).to_string(),
            Err(e) => {
                self.error(&format!("{}: {}", rel, e));
                return false;
            }
        };
        self.exec_source(&src, &rel)
    }

    pub fn exec_source(&mut self, src: &str, file: &str) -> bool {
        let stmts = match parse_script(src, file) {
            Ok(s) => s,
            Err(e) => {
                self.error(&format!("{}: parse error at {}", file, e));
                return false;
            }
        };
        self.script_stack.push(file.to_string());
        self.frames.push(Frame { locals: HashMap::new(), fn_name: String::new(), chain: Vec::new(), file: file.to_string() });
        self.exec_block(&stmts);
        self.frames.pop();
        self.script_stack.pop();
        true
    }

    /// Evaluate source in the *current* frame (like the `eval` console function).
    pub fn eval_str(&mut self, src: &str) -> Value {
        let stmts = match parse_script(src, "<eval>") {
            Ok(s) => s,
            Err(e) => {
                self.error(&format!("eval: parse error at {}", e));
                return Value::default();
            }
        };
        match self.exec_block(&stmts) {
            Flow::Return(v) => v,
            _ => Value::default(),
        }
    }

    // ---------------------------------------------------------------- scheduler

    pub fn schedule(&mut self, delay_ms: u64, target: Option<ObjId>, func: &str, args: Vec<Value>) -> u32 {
        let id = self.next_event;
        self.next_event += 1;
        self.event_seq += 1;
        let key = (self.sim_time + delay_ms, self.event_seq);
        self.events.insert(key, Event { id, target, func: func.to_string(), args });
        self.event_index.insert(id, key);
        id
    }

    pub fn cancel_event(&mut self, id: u32) {
        if let Some(k) = self.event_index.remove(&id) {
            self.events.remove(&k);
        }
    }

    pub fn is_event_pending(&self, id: u32) -> bool {
        self.event_index.contains_key(&id)
    }

    pub fn time_to_next_event(&self) -> Option<u64> {
        self.events.keys().next().map(|(t, _)| t.saturating_sub(self.sim_time))
    }

    /// Advance simulated time and run every event that became due.
    pub fn advance_time(&mut self, to_ms: u64) {
        loop {
            let key = match self.events.keys().next() {
                Some(k) if k.0 <= to_ms => *k,
                _ => break,
            };
            let ev = self.events.remove(&key).unwrap();
            self.event_index.remove(&ev.id);
            if key.0 > self.sim_time {
                self.sim_time = key.0;
            }
            self.publish_sim_time();
            match ev.target {
                Some(t) => {
                    if self.objects.contains_key(&t) {
                        self.call_method(t, &ev.func, &ev.args);
                    }
                }
                None => {
                    let f = ev.func.clone();
                    self.call(&f, &ev.args);
                }
            }
            if self.quit {
                return;
            }
        }
        if to_ms > self.sim_time {
            self.sim_time = to_ms;
        }
        self.publish_sim_time();
    }

    /// `$Sim::Time`: the simulation clock in seconds, as the engine keeps it (scripts measure match durations with it).
    fn publish_sim_time(&mut self) {
        self.globals.insert("sim::time".to_string(), Value::from(self.sim_time as f64 / 1000.0));
    }

    // ------------------------------------------------------------------ random

    pub fn random_u32(&mut self) -> u32 {
        // xorshift64*
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        (x.wrapping_mul(0x2545F4914F6CDD1D) >> 32) as u32
    }
    pub fn seed_random(&mut self, s: u64) {
        self.rng = s.wrapping_mul(0x9E3779B97F4A7C15) | 1;
    }

    // --------------------------------------------------------------- statements

    pub fn exec_block(&mut self, stmts: &[Stmt]) -> Flow {
        for s in stmts {
            match self.exec_stmt(s) {
                Flow::Normal => {}
                other => return other,
            }
        }
        Flow::Normal
    }

    fn exec_stmt(&mut self, s: &Stmt) -> Flow {
        match s {
            Stmt::Expr(e) => {
                self.eval(e);
                Flow::Normal
            }
            Stmt::If(c, t, e) => {
                if self.eval(c).as_bool() {
                    self.exec_block(t)
                } else {
                    self.exec_block(e)
                }
            }
            Stmt::While(c, body) => {
                while self.eval(c).as_bool() {
                    match self.exec_block(body) {
                        Flow::Break => break,
                        Flow::Return(v) => return Flow::Return(v),
                        _ => {}
                    }
                    if self.quit {
                        break;
                    }
                }
                Flow::Normal
            }
            Stmt::For(init, cond, step, body) => {
                if let Some(i) = init {
                    self.eval(i);
                }
                loop {
                    if let Some(c) = cond {
                        if !self.eval(c).as_bool() {
                            break;
                        }
                    }
                    match self.exec_block(body) {
                        Flow::Break => break,
                        Flow::Return(v) => return Flow::Return(v),
                        _ => {}
                    }
                    if let Some(st) = step {
                        self.eval(st);
                    }
                    if self.quit {
                        break;
                    }
                }
                Flow::Normal
            }
            Stmt::Switch { string, subject, cases, default } => {
                let sv = self.eval(subject);
                for c in cases {
                    for l in &c.labels {
                        let lv = self.eval(l);
                        let hit = if *string {
                            sv.as_string().eq_ignore_ascii_case(&lv.as_string())
                        } else {
                            sv.as_num() == lv.as_num()
                        };
                        if hit {
                            return self.exec_block(&c.body);
                        }
                    }
                }
                if let Some(d) = default {
                    return self.exec_block(d);
                }
                Flow::Normal
            }
            Stmt::Return(e) => Flow::Return(match e {
                Some(e) => self.eval(e),
                None => Value::default(),
            }),
            Stmt::Break => Flow::Break,
            Stmt::Continue => Flow::Continue,
            Stmt::Function(f) => {
                self.define_function(f.clone());
                Flow::Normal
            }
            Stmt::Package(name, funcs) => {
                let key = lc(name);
                let was_active = self.packages.get(&key).map(|p| p.active).unwrap_or(false);
                if was_active {
                    self.deactivate_package(name);
                }
                self.packages.insert(key, Package { funcs: funcs.clone(), active: false });
                if was_active {
                    self.activate_package(name);
                }
                Flow::Normal
            }
        }
    }

    // -------------------------------------------------------------- expressions

    fn eval_args(&mut self, args: &[Expr]) -> Vec<Value> {
        args.iter().map(|a| self.eval(a)).collect()
    }

    fn obj_of(&mut self, e: &Expr) -> Option<ObjId> {
        let v = self.eval(e);
        self.find_object(&v)
    }

    fn field_key(&mut self, name: &str, idx: &[Expr]) -> String {
        if idx.is_empty() {
            return name.to_string();
        }
        let mut k = name.to_string();
        for (i, e) in idx.iter().enumerate() {
            if i > 0 {
                k.push('_');
            }
            let iv = self.eval(e);
            k.push_str(&lc(&iv.as_string()));
        }
        k
    }

    pub fn eval(&mut self, e: &Expr) -> Value {
        match e {
            Expr::Num(n) => Value::Num(*n),
            Expr::Str(s) => Value::Str(s.clone()),
            Expr::Tag(s) => {
                let id = self.add_tagged_string(s);
                Value::Str(Rc::from(format!("\u{1}{}", id).as_str()))
            }
            Expr::Ident(s) => Value::Str(s.clone()),
            Expr::Var(v) => self.get_var(v),
            Expr::Field(o, name, idx) => {
                let key = self.field_key(name, idx);
                match self.obj_of(o) {
                    Some(id) => self.objects.get(&id).and_then(|ob| ob.fields.get(&key).cloned()).unwrap_or_default(),
                    None => Value::default(),
                }
            }
            Expr::Call(name, args) => {
                let argv = self.eval_args(args);
                if let Some(rest) = name.strip_prefix("parent::") {
                    let chain = self.frames.last().map(|f| f.chain.clone()).unwrap_or_default();
                    let _ = rest;
                    return self.invoke_parent(chain, &argv);
                }
                self.call_with_this_detect(name, argv)
            }
            Expr::Method(o, name, args) => {
                let ov = self.eval(o);
                let argv = self.eval_args(args);
                match self.find_object(&ov) {
                    Some(id) => self.call_method(id, name, &argv),
                    None => {
                        let what = ov.as_string();
                        self.error(&format!(
                            "{}: Unknown command {}. (object '{}' not found)",
                            self.cur_script_name(),
                            name,
                            what
                        ));
                        Value::default()
                    }
                }
            }
            Expr::Unary(op, x) => {
                let v = self.eval(x);
                match op {
                    UnOp::Neg => Value::Num(-v.as_num()),
                    UnOp::Not => Value::from(!v.as_bool()),
                    UnOp::BitNot => Value::Num((!(v.as_int() as u32)) as f64),
                }
            }
            Expr::Bin(op, l, r) => self.eval_bin(*op, l, r),
            Expr::Ternary(c, a, b) => {
                if self.eval(c).as_bool() {
                    self.eval(a)
                } else {
                    self.eval(b)
                }
            }
            Expr::Assign(lhs, op, rhs) => {
                // evaluate lvalue location first, then rhs (matches the engine for `%a[%i++] = ...`)
                let loc = self.lvalue(lhs);
                let rv = self.eval(rhs);
                let nv = match op {
                    None => rv,
                    Some(k) => {
                        let cur = self.read_lvalue(&loc);
                        apply_assign_op(*k, &cur, &rv)
                    }
                };
                self.write_lvalue(&loc, nv.clone());
                nv
            }
            Expr::IncDec { target, inc, prefix } => {
                let loc = self.lvalue(target);
                let cur = self.read_lvalue(&loc).as_num();
                let nv = if *inc { cur + 1.0 } else { cur - 1.0 };
                self.write_lvalue(&loc, Value::Num(nv));
                Value::Num(if *prefix { nv } else { cur })
            }
            Expr::New(n) => self.eval_new(n),
        }
    }

    fn call_with_this_detect(&mut self, name: &str, argv: Vec<Value>) -> Value {
        let (ns, fname) = match name.rfind("::") {
            Some(p) => (name[..p].to_string(), name[p + 2..].to_string()),
            None => (String::new(), name.to_string()),
        };
        let nss = if ns.is_empty() { vec![String::new()] } else { self.ns_with_ancestors(&ns) };
        let chain = self.find_chain(&nss, &fname);
        if chain.is_empty() {
            self.error(&format!("{}: Unknown command {}.", self.cur_script_name(), name));
            return Value::default();
        }
        // `Ns::fn(%obj, ...)`: when the target is a native method the first
        // argument is the object it operates on.
        if !ns.is_empty() {
            if let Callable::Native(_) = &chain[0] {
                let this = argv.first().and_then(|v| self.find_object(v));
                if let Some(t) = this {
                    return self.invoke(chain, Some(t), &argv[1..]);
                }
            }
        }
        self.invoke(chain, None, &argv)
    }

    fn invoke_parent(&mut self, chain: Vec<Callable>, argv: &[Value]) -> Value {
        if chain.is_empty() {
            return Value::default();
        }
        // Parent:: calls forward all arguments; for methods argv[0] is %this.
        let this = argv.first().and_then(|v| self.find_object(v));
        match (&chain[0], this) {
            (Callable::Native(_), Some(t)) => self.invoke(chain, Some(t), &argv[1..]),
            _ => {
                // script functions bind %this as their first parameter themselves
                self.invoke(chain, None, argv)
            }
        }
    }

    fn eval_bin(&mut self, op: BinOp, l: &Expr, r: &Expr) -> Value {
        match op {
            BinOp::And => {
                let a = self.eval(l).as_bool();
                if !a {
                    return Value::Num(0.0);
                }
                return Value::from(self.eval(r).as_bool());
            }
            BinOp::Or => {
                let a = self.eval(l).as_bool();
                if a {
                    return Value::Num(1.0);
                }
                return Value::from(self.eval(r).as_bool());
            }
            _ => {}
        }
        let a = self.eval(l);
        let b = self.eval(r);
        apply_bin(op, &a, &b)
    }

    fn lvalue(&mut self, e: &Expr) -> LValue {
        match e {
            Expr::Var(v) => {
                let key = self.var_key(v);
                LValue::Var(v.global, key)
            }
            Expr::Field(o, name, idx) => {
                let key = self.field_key(name, idx);
                let ov = self.eval(o);
                match self.find_object(&ov) {
                    Some(id) => LValue::Field(id, key),
                    None => {
                        self.error(&format!(
                            "{}: Unable to find object: '{}' attempting to set field '{}'",
                            self.cur_script_name(),
                            ov.as_string(),
                            name
                        ));
                        LValue::None
                    }
                }
            }
            _ => LValue::None,
        }
    }

    fn read_lvalue(&mut self, l: &LValue) -> Value {
        match l {
            LValue::Var(true, k) => self.globals.get(k).cloned().unwrap_or_default(),
            LValue::Var(false, k) => self.frames.last().unwrap().locals.get(k).cloned().unwrap_or_default(),
            LValue::Field(id, k) => self.objects.get(id).and_then(|o| o.fields.get(k).cloned()).unwrap_or_default(),
            LValue::None => Value::default(),
        }
    }

    fn write_lvalue(&mut self, l: &LValue, v: Value) {
        match l {
            LValue::Var(g, k) => self.set_var_key(*g, k.clone(), v),
            LValue::Field(id, k) => {
                let v = self.filter_field(*id, k, v);
                if let Some(o) = self.objects.get_mut(id) {
                    o.fields.insert(k.clone(), v);
                }
            }
            LValue::None => {}
        }
    }

    // --------------------------------------------------------------- tagged strings

    pub fn add_tagged_string(&mut self, s: &str) -> usize {
        if let Some(i) = self.tags.iter().position(|t| t == s) {
            return i + 1;
        }
        self.tags.push(s.to_string());
        self.tags.len()
    }

    // --------------------------------------------------------------- object creation

    fn eval_new(&mut self, n: &NewObj) -> Value {
        let class = self.eval(&n.class).as_string();
        let name = match &n.name {
            Some(e) => self.eval(e).as_string(),
            None => String::new(),
        };
        let argv = self.eval_args(&n.args);
        // Datablocks may be re-declared with the same class (fields are merged);
        // plain objects with a duplicate name simply shadow the older one.
        let mut reuse = None;
        if n.datablock && !name.is_empty() {
            if let Some(existing) = self.find_object_str(&name) {
                let same = self.objects.get(&existing).map(|o| o.datablock && o.class.eq_ignore_ascii_case(&class)).unwrap_or(false);
                if same {
                    reuse = Some(existing);
                } else {
                    self.error(&format!(
                        "{}: Cannot re-declare data block {} with a different class.",
                        self.cur_script_name(),
                        name
                    ));
                    return Value::default();
                }
            }
        }
        let id = match reuse {
            Some(id) => id,
            None => self.create_object(&class, Some(&name), n.datablock),
        };
        if let Some(parent) = &n.parent {
            match self.find_object_str(parent) {
                Some(pid) => {
                    let fields = self.objects.get(&pid).map(|o| o.fields.clone()).unwrap_or_default();
                    if let Some(o) = self.objects.get_mut(&id) {
                        for (k, v) in fields {
                            o.fields.entry(k).or_insert(v);
                        }
                        o.parent_db = Some(pid);
                    }
                }
                None => {
                    self.error(&format!(
                        "{}: Unable to find parent object {} for {}.",
                        self.cur_script_name(),
                        parent,
                        name
                    ));
                }
            }
        }
        // implicit placement into $instantGroup
        let mut placed_in = None;
        if !n.datablock {
            let ig = self.get_global("instantGroup");
            if let Some(g) = self.find_object(&ig) {
                if g != id {
                    self.add_to_group(g, id);
                    placed_in = Some(g);
                }
            }
        }
        let _ = placed_in;
        // constructor arguments are recorded for natives that want them
        if !argv.is_empty() {
            let joined: Vec<String> = argv.iter().map(|a| a.as_string()).collect();
            self.set_field(id, "__ctor_args", joined.join("\t"));
        }
        // fields, then children
        let saved_ig = self.get_global("instantGroup");
        for item in &n.items {
            match item {
                ObjItem::Field(fname, idx, ve) => {
                    let key = self.field_key(fname, idx);
                    let v = self.eval(ve);
                    let v = self.filter_field(id, &key, v);
                    if let Some(o) = self.objects.get_mut(&id) {
                        o.fields.insert(key, v);
                    }
                }
                ObjItem::Child(Expr::New(c)) => {
                    // children go into this object, not into $instantGroup
                    self.set_global("instantGroup", "");
                    let cv = self.eval_new(c);
                    self.set_global("instantGroup", saved_ig.clone());
                    if let Some(cid) = self.find_object(&cv) {
                        // undo any implicit placement and add to this object
                        self.add_to_group(id, cid);
                    }
                }
                ObjItem::Child(_) => {}
            }
        }
        if n.datablock && reuse.is_none() {
            if let Some(g) = self.find_object_str("DataBlockGroup") {
                self.add_to_group(g, id);
            }
        }
        self.after_create(id, n.datablock);
        Value::Num(id as f64)
    }

    fn after_create(&mut self, id: ObjId, datablock: bool) {
        self.call_method_opt(id, "onadd", &[]);
        if datablock {
            self.call_method_opt(id, "preload", &[]);
        }
    }
}

enum LValue {
    Var(bool, String),
    Field(ObjId, String),
    None,
}

fn apply_assign_op(k: AssignKind, cur: &Value, rhs: &Value) -> Value {
    let op = match k {
        AssignKind::Add => BinOp::Add,
        AssignKind::Sub => BinOp::Sub,
        AssignKind::Mul => BinOp::Mul,
        AssignKind::Div => BinOp::Div,
        AssignKind::Mod => BinOp::Mod,
        AssignKind::And => BinOp::BitAnd,
        AssignKind::Or => BinOp::BitOr,
        AssignKind::Xor => BinOp::BitXor,
        AssignKind::Shl => BinOp::Shl,
        AssignKind::Shr => BinOp::Shr,
        AssignKind::Cat => BinOp::Cat(None),
    };
    apply_bin(op, cur, rhs)
}

pub fn apply_bin(op: BinOp, a: &Value, b: &Value) -> Value {
    let u = |v: &Value| -> u32 { v.as_num() as i64 as u32 };
    match op {
        BinOp::Add => Value::Num(a.as_num() + b.as_num()),
        BinOp::Sub => Value::Num(a.as_num() - b.as_num()),
        BinOp::Mul => Value::Num(a.as_num() * b.as_num()),
        BinOp::Div => {
            let d = b.as_num();
            Value::Num(if d == 0.0 { 0.0 } else { a.as_num() / d })
        }
        BinOp::Mod => {
            let d = b.as_num() as i64 as i32;
            let n = a.as_num() as i64 as i32;
            Value::Num(if d == 0 { 0.0 } else { n.wrapping_rem(d) as f64 })
        }
        BinOp::BitAnd => Value::Num((u(a) & u(b)) as f64),
        BinOp::BitOr => Value::Num((u(a) | u(b)) as f64),
        BinOp::BitXor => Value::Num((u(a) ^ u(b)) as f64),
        BinOp::Shl => Value::Num(u(a).wrapping_shl(u(b)) as f64),
        BinOp::Shr => Value::Num(u(a).wrapping_shr(u(b)) as f64),
        BinOp::Lt => Value::from(a.as_num() < b.as_num()),
        BinOp::Gt => Value::from(a.as_num() > b.as_num()),
        BinOp::Le => Value::from(a.as_num() <= b.as_num()),
        BinOp::Ge => Value::from(a.as_num() >= b.as_num()),
        BinOp::Eq => Value::from(a.as_num() == b.as_num()),
        BinOp::Ne => Value::from(a.as_num() != b.as_num()),
        BinOp::StrEq => Value::from(a.as_string().eq_ignore_ascii_case(&b.as_string())),
        BinOp::StrNe => Value::from(!a.as_string().eq_ignore_ascii_case(&b.as_string())),
        BinOp::Cat(sep) => {
            let mut s = a.as_string();
            if let Some(c) = sep {
                s.push(c);
            }
            s.push_str(&b.as_string());
            Value::from(s)
        }
        BinOp::And => Value::from(a.as_bool() && b.as_bool()),
        BinOp::Or => Value::from(a.as_bool() || b.as_bool()),
    }
}

#[allow(dead_code)]
fn _fmt(n: f64) -> String {
    fmt_num(n)
}
