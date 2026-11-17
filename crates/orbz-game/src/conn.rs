//! Local connections: `localConnect`, the command channel and the mission download handshake.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use torquescript::{Interp, ObjId, Value};

#[derive(Default)]
pub struct Conns {
    /// server connection -> client connection
    pub client_of: HashMap<ObjId, ObjId>,
    pub server_of: HashMap<ObjId, ObjId>,
    pub control: HashMap<ObjId, ObjId>,
}

pub struct ConnState(pub RefCell<Conns>);

pub fn state(it: &Interp) -> Rc<ConnState> {
    it.ext_get::<ConnState>().expect("orbz-game not installed")
}

fn detag(it: &Interp, v: &Value) -> String {
    let t = v.as_string();
    if let Some(rest) = t.strip_prefix('\u{1}') {
        if let Ok(i) = rest.parse::<usize>() {
            if i >= 1 && i <= it.tags.len() {
                return it.tags[i - 1].clone();
            }
        }
    }
    t
}

fn arg_obj(it: &Interp, a: &[Value], i: usize) -> Option<ObjId> {
    a.get(i).and_then(|v| it.find_object(v))
}

pub fn install(it: &mut Interp) {
    it.ext_insert(Rc::new(ConnState(RefCell::new(Conns::default()))));

    for name in ["allowConnections", "startHeartbeat", "stopHeartbeat", "setNetPort", "StartFoliageReplication", "pathOnMissionLoadDone"] {
        it.register_fn(name, |_, _| Value::from(1.0));
    }

    // Lighting is baked into the interiors we load; report completion on the next tick.
    it.register_fn("lightScene", |it, a| {
        let cb = a.first().map(|v| v.as_string()).unwrap_or_default();
        if !cb.is_empty() {
            it.schedule(1, None, &cb, Vec::new());
        }
        Value::from(0.0)
    });

    it.register_fn("localConnect", |it, a| {
        let st = state(it);
        if let Some(old) = it.find_object_str("ServerConnection") {
            it.delete_object(old);
        }
        let client = it.create_object("GameConnection", Some("ServerConnection"), false);
        let server = it.create_object("GameConnection", None, false);
        if let Some(g) = it.find_object_str("ClientGroup") {
            it.add_to_group(g, server);
        }
        {
            let mut s = st.0.borrow_mut();
            s.client_of.insert(server, client);
            s.server_of.insert(client, server);
        }
        it.set_field(server, "address", "local");
        it.set_field(client, "address", "local");
        // server side first, as the engine accepts the request before the client hears about it
        let args: Vec<Value> = a.to_vec();
        it.call_method_opt(server, "onconnect", &args);
        it.call_method_opt(client, "onconnectionaccepted", &[]);
        Value::from(1.0)
    });

    // A bot ("Botz"): a connection with no client behind it. The scripts do the rest (`AIConnection::` functions in botz.cs choose
    // targets and shoot; every `isAIControlled()` check skips what only a person needs: loading, camera, messages).
    it.register_fn("aiAddPlayer", |it, a| {
        let name = a.first().map(|v| detag(it, v)).unwrap_or_default();
        let bot = it.create_object("AIConnection", None, false);
        it.set_field(bot, "address", "ai");
        if let Some(g) = it.find_object_str("ClientGroup") {
            it.add_to_group(g, bot);
        }
        // no account (so nothing to look up or post), no rank
        it.call_method_opt(bot, "onconnect", &[Value::from(name), Value::from(""), Value::from(0.0)]);
        Value::from(bot as f64)
    });

    it.register_fn("commandToClient", |it, a| {
        let Some(client) = arg_obj(it, a, 0) else { return Value::default() };
        let tag = detag(it, a.get(1).unwrap_or(&Value::default()));
        let st = state(it);
        let is_local = st.0.borrow().client_of.contains_key(&client);
        let is_remote = !is_local && crate::net::is_remote_conn(it, client);
        if !is_local && !is_remote {
            return Value::default();
        }
        let mut args: Vec<Value> = a[2.min(a.len())..].to_vec();
        // ServerMessage/ChatMessage strings carry %1..%n placeholders; the receiving side shows them filled in
        let at = match tag.as_str() {
            "ServerMessage" => Some(1),
            "ChatMessage" => Some(3),
            _ => None,
        };
        if let Some(i) = at.filter(|i| *i < args.len()) {
            let filled = fill_placeholders(&detag(it, &args[i]), &args[i + 1..].iter().map(|v| detag(it, v)).collect::<Vec<_>>());
            args[i] = Value::from(filled);
        }
        if is_remote {
            crate::net::send_command(it, client, &tag, &args);
            return Value::default();
        }
        it.schedule(0, None, &format!("clientCmd{}", tag), args);
        Value::default()
    });

    it.register_fn("commandToServer", |it, a| {
        let tag = detag(it, a.first().unwrap_or(&Value::default()));
        if crate::net::is_client(it) {
            crate::net::client_command(it, &tag, &a[1.min(a.len())..]);
            return Value::default();
        }
        let st = state(it);
        let server = st.0.borrow().server_of.values().next().copied();
        let Some(server) = server else { return Value::default() };
        let mut args = vec![Value::from(server as f64)];
        args.extend_from_slice(&a[1.min(a.len())..]);
        it.schedule(0, None, &format!("serverCmd{}", tag), args);
        Value::default()
    });

    // ---- GameConnection methods
    it.register_method("GameConnection", "getAddress", |it, this, _| Value::from(it.get_field(this, "address").as_string()));
    it.register_method("GameConnection", "isAIControlled", |it, this, _| Value::from(if is_bot(it, this) { 1.0 } else { 0.0 }));
    it.register_method("GameConnection", "isLocal", |it, this, _| Value::from(if crate::net::is_remote_conn(it, this) { 0.0 } else { 1.0 }));
    for name in ["setMissionCRC", "transmitPaths", "clearPaths", "resetGhosting", "setFirstPerson", "setBlackOut", "setConnectArgs", "setJoinPassword", "setControlCameraFov", "setLagIcon"] {
        it.register_method("GameConnection", name, |_, _, _| Value::default());
    }
    it.register_method("GameConnection", "transmitDataBlocks", |it, this, a| {
        let seq = a.first().cloned().unwrap_or_default();
        crate::net::send_datablocks(it, this);
        it.schedule(1, Some(this), "onDataBlocksDone", vec![seq]);
        Value::default()
    });
    it.register_method("GameConnection", "activateGhosting", |it, this, _| {
        crate::net::start_ghosting(it, this);
        it.schedule(1, Some(this), "onGhostAlwaysObjectsReceived", Vec::new());
        Value::default()
    });
    it.register_method("GameConnection", "setControlObject", |it, this, a| {
        let st = state(it);
        let obj = arg_obj(it, a, 0);
        let server = if st.0.borrow().client_of.contains_key(&this) { this } else { st.0.borrow().server_of.get(&this).copied().unwrap_or(this) };
        let client = st.0.borrow().client_of.get(&server).copied();
        let remote = crate::net::is_remote_conn(it, server);
        {
            let mut s = st.0.borrow_mut();
            match obj {
                Some(o) => {
                    s.control.insert(server, o);
                }
                None => {
                    s.control.remove(&server);
                }
            }
        }
        if let Some(c) = client {
            it.schedule(1, Some(c), "initialControlSet", Vec::new());
        }
        if remote {
            crate::net::control_changed(it, server);
        }
        Value::default()
    });
    it.register_method("GameConnection", "getControlObject", |it, this, _| {
        let st = state(it);
        let server = if st.0.borrow().client_of.contains_key(&this) { this } else { st.0.borrow().server_of.get(&this).copied().unwrap_or(this) };
        let o = st.0.borrow().control.get(&server).copied();
        match o {
            Some(o) => Value::from(o as f64),
            None => Value::from(-1.0),
        }
    });
    it.register_method("GameConnection", "delete", |it, this, _| {
        let st = state(it);
        if crate::net::client_server_conn(it) == Some(this) {
            // leaving a remote game
            crate::net::client_disconnect(it);
            it.delete_object(this);
            return Value::default();
        }
        if crate::net::is_remote_conn(it, this) {
            it.call_method_opt(this, "ondrop", &[Value::from("")]);
            st.0.borrow_mut().control.remove(&this);
            crate::net::on_conn_deleted(it, this);
            it.delete_object(this);
            return Value::default();
        }
        let is_server = st.0.borrow().client_of.contains_key(&this);
        if is_server {
            it.call_method_opt(this, "ondrop", &[Value::from("")]);
            let client = {
                let mut s = st.0.borrow_mut();
                s.control.remove(&this);
                s.client_of.remove(&this)
            };
            if let Some(c) = client {
                st.0.borrow_mut().server_of.remove(&c);
                it.delete_object(c);
            }
        }
        if is_bot(it, this) {
            it.call_method_opt(this, "ondrop", &[Value::from("")]);
        }
        it.delete_object(this);
        Value::default()
    });
}

/// Whether the connection is a bot (`aiAddPlayer`).
pub fn is_bot(it: &Interp, c: ObjId) -> bool {
    it.objects.get(&c).map(|o| o.class.eq_ignore_ascii_case("AIConnection")).unwrap_or(false)
}

/// Replaces `%1`..`%n` (n up to 13) by the matching argument (empty when missing).
pub fn fill_placeholders(text: &str, args: &[String]) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 1 < b.len() && b[i + 1].is_ascii_digit() {
            let two = if i + 2 < b.len() && b[i + 2].is_ascii_digit() { text[i + 1..i + 3].parse::<usize>().ok() } else { None };
            let (n, len) = match two {
                Some(n) if (1..=13).contains(&n) => (n, 3),
                _ => (text[i + 1..i + 2].parse::<usize>().unwrap_or(0), 2),
            };
            if (1..=13).contains(&n) {
                out.push_str(args.get(n - 1).map(|s| s.as_str()).unwrap_or(""));
                i += len;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod fill_tests {
    use super::fill_placeholders;
    #[test]
    fn placeholders() {
        let a = vec!["Bob".to_string(), "Goober".to_string()];
        assert_eq!(fill_placeholders("%1 activated %2!", &a), "Bob activated Goober!");
        assert_eq!(fill_placeholders("You activated %1!", &a[1..].to_vec()), "You activated Goober!");
        assert_eq!(fill_placeholders("100% sure", &a), "100% sure");
        assert_eq!(fill_placeholders("%1%", &a), "Bob%");
    }
}
