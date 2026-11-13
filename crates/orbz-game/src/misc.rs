//! Small global console functions of the game executable.

use torquescript::{Interp, Value};

/// `strToPlayerName(str)`: strip leading blanks/underscores and characters the name list cannot show,
/// collapse runs of blanks and underscores, at most 16 characters.
pub fn str_to_player_name(s: &str) -> String {
    let mut out = String::new();
    let mut prev_blank = false;
    for c in s.trim_start_matches(|c| c == ' ' || c == '_').chars() {
        if out.chars().count() >= 16 {
            break;
        }
        if (c as u32) < 0x20 || matches!(c, ',' | '.' | '\'' | '`') {
            continue;
        }
        if c == ' ' || c == '_' {
            if prev_blank {
                continue;
            }
            prev_blank = true;
        } else {
            prev_blank = false;
        }
        out.push(c);
    }
    out
}

/// Rotation of `e` radians about x, then y, then z.
pub fn euler_xform(e: orbz_world::math::V3) -> orbz_world::math::Xform {
    let (sx, cx) = e.x.sin_cos();
    let (sy, cy) = e.y.sin_cos();
    let (sz, cz) = e.z.sin_cos();
    // R = Rz * Ry * Rx
    let m = [
        [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx],
        [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx],
        [-sy, cy * sx, cy * cx],
    ];
    orbz_world::math::Xform { m, p: orbz_world::math::V3::ZERO }
}

pub fn install(it: &mut Interp) {
    it.register_fn("MatrixMulVector", |_, a| {
        let x = orbz_world::math::Xform::from_script(&a.first().map(|v| v.as_string()).unwrap_or_default());
        let v = x.rot(orbz_world::math::parse_v3(&a.get(1).map(|v| v.as_string()).unwrap_or_default()));
        Value::from(format!("{} {} {}", v.x, v.y, v.z))
    });
    it.register_fn("MatrixMulPoint", |_, a| {
        let x = orbz_world::math::Xform::from_script(&a.first().map(|v| v.as_string()).unwrap_or_default());
        let v = x.apply(orbz_world::math::parse_v3(&a.get(1).map(|v| v.as_string()).unwrap_or_default()));
        Value::from(format!("{} {} {}", v.x, v.y, v.z))
    });
    // MatrixCreateFromEuler("x y z"): rotation about x, then y, then z (radians), as a transform string
    it.register_fn("MatrixCreateFromEuler", |_, a| {
        let e = orbz_world::math::parse_v3(&a.first().map(|v| v.as_string()).unwrap_or_default());
        Value::from(euler_xform(e).to_script())
    });
    it.register_fn("MatrixMultiply", |_, a| {
        let x = orbz_world::math::Xform::from_script(&a.first().map(|v| v.as_string()).unwrap_or_default());
        let y = orbz_world::math::Xform::from_script(&a.get(1).map(|v| v.as_string()).unwrap_or_default());
        Value::from(x.mul(&y).to_script())
    });
    it.register_fn("strToPlayerName", |_, a| Value::from(str_to_player_name(&a.first().map(|v| v.as_string()).unwrap_or_default())));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn euler_about_z_turns_forward_to_the_left() {
        use orbz_world::math::*;
        let r = euler_xform(v3(0.0, 0.0, std::f32::consts::FRAC_PI_2));
        let v = r.rot(v3(0.0, 1.0, 0.0));
        assert!((v.x + 1.0).abs() < 1e-5 && v.y.abs() < 1e-5, "{:?}", v);
        // round trip through the script form
        let back = Xform::from_script(&r.to_script()).rot(v3(0.0, 1.0, 0.0));
        assert!((back.x + 1.0).abs() < 1e-4, "{:?}", back);
    }

    #[test]
    fn names() {
        assert_eq!(str_to_player_name("  _New  Player"), "New Player");
        assert_eq!(str_to_player_name("a,b.c'd`e"), "abcde");
        assert_eq!(str_to_player_name("abcdefghijklmnopqrstuvwxyz"), "abcdefghijklmnop");
    }
}
