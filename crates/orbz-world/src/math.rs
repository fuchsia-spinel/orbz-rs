//! Small vector / matrix helpers. Torque conventions: right-handed, +Z up, +Y forward.

use std::ops::{Add, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

pub const fn v3(x: f32, y: f32, z: f32) -> V3 {
    V3 { x, y, z }
}

impl V3 {
    pub const ZERO: V3 = v3(0.0, 0.0, 0.0);
    pub fn dot(self, o: V3) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: V3) -> V3 {
        v3(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }
    pub fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    pub fn norm(self) -> V3 {
        let l = self.len();
        if l > 1e-12 {
            self * (1.0 / l)
        } else {
            self
        }
    }
    pub fn lerp(self, o: V3, t: f32) -> V3 {
        self + (o - self) * t
    }
}
impl Add for V3 {
    type Output = V3;
    fn add(self, o: V3) -> V3 {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl Sub for V3 {
    type Output = V3;
    fn sub(self, o: V3) -> V3 {
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Mul<f32> for V3 {
    type Output = V3;
    fn mul(self, s: f32) -> V3 {
        v3(self.x * s, self.y * s, self.z * s)
    }
}
impl Neg for V3 {
    type Output = V3;
    fn neg(self) -> V3 {
        v3(-self.x, -self.y, -self.z)
    }
}

/// Row-major 3x3 rotation plus translation (object -> world).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Xform {
    pub m: [[f32; 3]; 3],
    pub p: V3,
}

impl Xform {
    pub const IDENTITY: Xform = Xform { m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], p: V3::ZERO };

    /// From a Torque "x y z ax ay az angle(deg)" transform.
    pub fn from_axis_angle(p: V3, axis: V3, deg: f32) -> Xform {
        let a = axis.norm();
        if a.len() < 1e-6 {
            return Xform { p, ..Xform::IDENTITY };
        }
        let (s, c) = deg.to_radians().sin_cos();
        let t = 1.0 - c;
        let m = [
            [t * a.x * a.x + c, t * a.x * a.y - s * a.z, t * a.x * a.z + s * a.y],
            [t * a.x * a.y + s * a.z, t * a.y * a.y + c, t * a.y * a.z - s * a.x],
            [t * a.x * a.z - s * a.y, t * a.y * a.z + s * a.x, t * a.z * a.z + c],
        ];
        Xform { m, p }
    }

    pub fn rot(&self, v: V3) -> V3 {
        v3(
            self.m[0][0] * v.x + self.m[0][1] * v.y + self.m[0][2] * v.z,
            self.m[1][0] * v.x + self.m[1][1] * v.y + self.m[1][2] * v.z,
            self.m[2][0] * v.x + self.m[2][1] * v.y + self.m[2][2] * v.z,
        )
    }
    pub fn rot_inv(&self, v: V3) -> V3 {
        v3(
            self.m[0][0] * v.x + self.m[1][0] * v.y + self.m[2][0] * v.z,
            self.m[0][1] * v.x + self.m[1][1] * v.y + self.m[2][1] * v.z,
            self.m[0][2] * v.x + self.m[1][2] * v.y + self.m[2][2] * v.z,
        )
    }
    pub fn apply(&self, v: V3) -> V3 {
        self.rot(v) + self.p
    }
    pub fn apply_inv(&self, v: V3) -> V3 {
        self.rot_inv(v - self.p)
    }
    pub fn mul(&self, o: &Xform) -> Xform {
        let mut m = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] = (0..3).map(|k| self.m[i][k] * o.m[k][j]).sum();
            }
        }
        Xform { m, p: self.apply(o.p) }
    }
    pub fn col(&self, j: usize) -> V3 {
        v3(self.m[0][j], self.m[1][j], self.m[2][j])
    }
    /// Torque script form: axis and angle in radians (the engine's matrices are the transpose of the
    /// usual convention, so the angle is negated).
    pub fn to_axis_angle(&self) -> (V3, f32) {
        let m = &self.m;
        let tr = m[0][0] + m[1][1] + m[2][2];
        let c = ((tr - 1.0) * 0.5).clamp(-1.0, 1.0);
        let ang = c.acos();
        if ang < 1e-5 {
            return (v3(1.0, 0.0, 0.0), 0.0);
        }
        let axis = if (std::f32::consts::PI - ang) < 1e-3 {
            // 180 degrees: axis from the diagonal
            let x = ((m[0][0] + 1.0) * 0.5).max(0.0).sqrt();
            let y = ((m[1][1] + 1.0) * 0.5).max(0.0).sqrt() * if m[0][1] + m[1][0] < 0.0 { -1.0 } else { 1.0 };
            let z = ((m[2][2] + 1.0) * 0.5).max(0.0).sqrt() * if m[0][2] + m[2][0] < 0.0 { -1.0 } else { 1.0 };
            v3(x, y, z).norm()
        } else {
            v3(m[2][1] - m[1][2], m[0][2] - m[2][0], m[1][0] - m[0][1]).norm()
        };
        (axis, -ang)
    }

    /// From a Torque script transform (radians; position only when there are three numbers).
    pub fn from_script(s: &str) -> Xform {
        let f = floats(s);
        let p = v3(*f.first().unwrap_or(&0.0), *f.get(1).unwrap_or(&0.0), *f.get(2).unwrap_or(&0.0));
        if f.len() >= 7 {
            Xform::from_axis_angle(p, v3(f[3], f[4], f[5]), -f[6].to_degrees())
        } else {
            Xform { p, ..Xform::IDENTITY }
        }
    }

    pub fn to_script(&self) -> String {
        let (a, ang) = self.to_axis_angle();
        format!("{} {} {} {} {} {} {}", self.p.x, self.p.y, self.p.z, a.x, a.y, a.z, ang)
    }

    /// A transform that looks from `eye` towards `target` (object +Y forward, +Z up).
    pub fn look_at(eye: V3, target: V3) -> Xform {
        let f = (target - eye).norm();
        let mut r = f.cross(v3(0.0, 0.0, 1.0));
        if r.len() < 1e-4 {
            r = v3(1.0, 0.0, 0.0);
        }
        let r = r.norm();
        let u = r.cross(f);
        Xform { m: [[r.x, f.x, u.x], [r.y, f.y, u.y], [r.z, f.z, u.z]], p: eye }
    }
}

/// Parse "a b c ..." into floats (missing / bad entries are 0).
pub fn floats(s: &str) -> Vec<f32> {
    s.split_whitespace().map(|t| t.parse::<f32>().unwrap_or(0.0)).collect()
}

pub fn parse_v3(s: &str) -> V3 {
    let f = floats(s);
    v3(*f.first().unwrap_or(&0.0), *f.get(1).unwrap_or(&0.0), *f.get(2).unwrap_or(&0.0))
}

/// "x y z ax ay az angle" (the form `transform` fields use), or position/rotation pairs.
pub fn parse_xform(pos: &str, rot: &str) -> Xform {
    let p = parse_v3(pos);
    let r = floats(rot);
    if r.len() >= 4 {
        // mission files give degrees; the engine's matrices are transposed (see to_axis_angle)
        Xform::from_axis_angle(p, v3(r[0], r[1], r[2]), -r[3])
    } else {
        Xform { p, ..Xform::IDENTITY }
    }
}
