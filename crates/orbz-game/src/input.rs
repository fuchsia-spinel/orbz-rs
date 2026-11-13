//! Input: devices feed `ActionMap` bindings (as the engine's input manager does), and the
//! per-tick movement variables (`$mvYaw`, `$mvPitch`) steer the object the client controls.

use crate::objs::*;
use crate::scene;
use torquescript::{Interp, Value};

/// Deliver one input event. `device` is "keyboard" or "mouse", `action` e.g. "w", "button0", "xaxis".
/// Buttons/keys use 1 (press) and 0 (release); axes use a signed delta.
pub fn event(it: &mut Interp, device: &str, action: &str, value: f64) {
    let Some(set) = it.find_object_str("ActiveActionMapSet") else { return };
    let maps = it.group_children(set);
    let key = format!("{}\u{1}{}", device, action).to_ascii_lowercase();
    // most recently pushed map gets the event first
    for m in maps.into_iter().rev() {
        let bind = it.get_field(m, &format!("bind\u{1}{}", key)).as_string();
        let cmd = it.get_field(m, &format!("bindcmd\u{1}{}", key)).as_string();
        if !bind.is_empty() {
            // the last element is the function name; earlier ones are modifier/scale/deadzone specs
            let func = bind.rsplit('\t').next().unwrap_or("").to_string();
            let mut v = value;
            if bind.contains('\t') {
                let parts: Vec<&str> = bind.split('\t').collect();
                if let Some(i) = parts.iter().position(|p| *p == "S") {
                    if let Some(sc) = parts.get(i + 1).and_then(|x| x.parse::<f64>().ok()) {
                        v *= sc;
                    }
                }
                if parts.iter().any(|p| *p == "I") {
                    v = -v;
                }
            }
            if !func.is_empty() {
                it.call(&func, &[Value::from(v)]);
            }
            return;
        }
        if !cmd.is_empty() {
            let (make, brk) = cmd.split_once('\t').unwrap_or((&cmd, ""));
            let src = if value != 0.0 { make } else { brk };
            if !src.is_empty() {
                it.eval_str(src);
            }
            return;
        }
    }
}

pub fn install(it: &mut Interp) {
    it.set_global("cameraFov", 90.0);
    it.register_fn("orbzInput", |it, a| {
        let dev = a.first().map(|v| v.as_string()).unwrap_or_default();
        let act = a.get(1).map(|v| v.as_string()).unwrap_or_default();
        let val = a.get(2).map(|v| v.as_num()).unwrap_or(1.0);
        event(it, &dev, &act, val);
        Value::default()
    });
}

/// Apply the accumulated mouse movement to the view object, then clear it.
pub fn tick(it: &mut Interp) {
    let yaw = it.get_global("mvYaw").as_num() as f32;
    let pitch = it.get_global("mvPitch").as_num() as f32;
    if yaw == 0.0 && pitch == 0.0 {
        return;
    }
    it.set_global("mvYaw", 0.0);
    it.set_global("mvPitch", 0.0);
    let Some(view) = scene::view_object(it) else { return };
    let o = objs(it);
    let mut b = o.0.borrow_mut();
    if let Some(c) = b.cams.get_mut(&view) {
        c.yaw -= yaw;
        c.pitch = (c.pitch - pitch).clamp(-1.5, 1.5);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interp() -> Interp {
        let mut it = Interp::new();
        crate::install(&mut it);
        it
    }

    #[test]
    fn action_map_dispatch() {
        let mut it = interp();
        it.eval_str("function hit(%v) { $hits = $hits @ %v @ \",\"; } new ActionMap(TestMap); TestMap.bind(keyboard, w, hit); TestMap.bind(mouse, xaxis, \"S\", 0.5, hit); TestMap.push();");
        event(&mut it, "keyboard", "w", 1.0);
        event(&mut it, "keyboard", "w", 0.0);
        event(&mut it, "mouse", "xaxis", 10.0);
        event(&mut it, "keyboard", "unbound", 1.0);
        assert_eq!(it.get_global("hits").as_string(), "1,0,5,");
    }

    #[test]
    fn camera_direction_round_trip() {
        for (y, p) in [(0.0f32, 0.0f32), (1.0, 0.3), (-2.0, -0.7)] {
            let (y2, p2) = angles_from_dir(dir_from_angles(y, p));
            assert!((y - y2).abs() < 1e-4 && (p - p2).abs() < 1e-4);
        }
    }
}
