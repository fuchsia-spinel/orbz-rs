//! Sphere collision against terrain and interiors.

use crate::interior::InteriorInstance;
use crate::math::*;
use crate::terrain::Terrain;

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub normal: V3,
    pub depth: f32,
}

/// Closest point on triangle abc to p (Ericson, Real-Time Collision Detection).
pub fn closest_on_tri(p: V3, a: V3, b: V3, c: V3) -> V3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }
    let den = 1.0 / (va + vb + vc);
    a + ab * (vb * den) + ac * (vc * den)
}

/// Terrain surface normal at a world position (central differences over one square).
pub fn terrain_normal(t: &Terrain, x: f32, y: f32) -> V3 {
    let s = t.square;
    let h = |x, y| t.height_at(x, y).unwrap_or(0.0);
    let dx = h(x + s * 0.5, y) - h(x - s * 0.5, y);
    let dy = h(x, y + s * 0.5) - h(x, y - s * 0.5);
    v3(-dx / s, -dy / s, 1.0).norm()
}

pub fn sphere_vs_terrain(t: &Terrain, c: V3, r: f32) -> Option<Hit> {
    let h = t.height_at(c.x, c.y)?;
    if c.z - r > h + r * 2.0 + 1.0 {
        return None;
    }
    let n = terrain_normal(t, c.x, c.y);
    // distance from the centre to the tangent plane at the surface point below it
    let d = (c.z - h) * n.z;
    if d < r {
        Some(Hit { normal: n, depth: r - d })
    } else {
        None
    }
}

pub fn sphere_vs_interior(i: &InteriorInstance, c: V3, r: f32, out: &mut Vec<Hit>) {
    let (cen, rad) = i.center();
    if (c - cen).len() > rad + r {
        return;
    }
    let sc = i.scale;
    if (sc.x - 1.0).abs() > 1e-4 || (sc.y - 1.0).abs() > 1e-4 || (sc.z - 1.0).abs() > 1e-4 {
        // non-uniform scale: collide against scaled triangles
    }
    let lc = i.xf.apply_inv(c);
    let lc = v3(lc.x / sc.x, lc.y / sc.y, lc.z / sc.z);
    let lr = r / sc.x.abs().min(sc.y.abs()).min(sc.z.abs()).max(1e-4);
    let (lo, hi) = i.mesh.bounds;
    if lc.x < lo.x - lr || lc.y < lo.y - lr || lc.z < lo.z - lr || lc.x > hi.x + lr || lc.y > hi.y + lr || lc.z > hi.z + lr {
        return;
    }
    for t in &i.mesh.tris {
        let q = closest_on_tri(lc, t.p[0], t.p[1], t.p[2]);
        let d = lc - q;
        let dist = d.len();
        if dist >= lr {
            continue;
        }
        // one-sided: ignore contacts from behind the surface unless we are essentially on it
        let side = d.dot(t.n);
        let n_local = if dist > 1e-5 && side > 0.0 { d * (1.0 / dist) } else if side > -lr * 0.25 { t.n } else { continue };
        let n = i.xf.rot(n_local).norm();
        out.push(Hit { normal: n, depth: (lr - dist) * sc.x.abs().min(sc.y.abs()).min(sc.z.abs()) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closest_point_regions() {
        let (a, b, c) = (v3(0.0, 0.0, 0.0), v3(4.0, 0.0, 0.0), v3(0.0, 4.0, 0.0));
        // above the interior: projects straight down
        let q = closest_on_tri(v3(1.0, 1.0, 3.0), a, b, c);
        assert!((q - v3(1.0, 1.0, 0.0)).len() < 1e-5);
        // beyond a vertex
        assert!((closest_on_tri(v3(-2.0, -2.0, 1.0), a, b, c) - a).len() < 1e-5);
        // beside the hypotenuse
        let q = closest_on_tri(v3(4.0, 4.0, 0.0), a, b, c);
        assert!((q - v3(2.0, 2.0, 0.0)).len() < 1e-4);
        // beside an edge
        let q = closest_on_tri(v3(2.0, -3.0, 0.5), a, b, c);
        assert!((q - v3(2.0, 0.0, 0.0)).len() < 1e-5);
    }
}
