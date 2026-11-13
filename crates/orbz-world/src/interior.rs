//! Interior instances: a decoded `.dif` turned into drawable, collidable triangles.

use crate::dif::*;
use crate::math::*;
use crate::raster::*;
use crate::shadow::Sun;
use crate::terrain::Light;
use std::cell::OnceCell;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub struct Tri {
    pub p: [V3; 3],
    pub uv: [(f32, f32); 3],
    pub n: V3,
    pub material: u16,
    pub surface: u32,
}

pub struct InteriorMesh {
    pub tris: Vec<Tri>,
    pub materials: Vec<String>,
    pub bounds: (V3, V3),
}

/// Materials the editor uses for markers; never drawn.
pub fn is_hidden_material(name: &str) -> bool {
    let base = name.rsplit('/').next().unwrap_or(name).to_ascii_lowercase();
    matches!(base.as_str(), "null" | "origin" | "trigger" | "forcefield")
}

impl InteriorMesh {
    pub fn from_dif(dif: &Dif) -> Option<InteriorMesh> {
        let it = dif.interiors.first()?;
        let mut tris = Vec::new();
        for (idx, si) in it.triangles() {
            let s = &it.surfaces[si];
            let (n, _) = it.surface_plane(s);
            let tg = it.texgens.get(s.texgen).copied().unwrap_or(([0.0; 4], [0.0; 4]));
            let mk = |i: usize| {
                let p = it.points[i];
                let u = tg.0[0] * p.x + tg.0[1] * p.y + tg.0[2] * p.z + tg.0[3];
                let v = tg.1[0] * p.x + tg.1[1] * p.y + tg.1[2] * p.z + tg.1[3];
                (p, (u, v))
            };
            let (a, b, c) = (mk(idx[0]), mk(idx[1]), mk(idx[2]));
            // keep the winding consistent with the surface normal
            let geo = (b.0 - a.0).cross(c.0 - a.0);
            let (b, c) = if geo.dot(n) < 0.0 { (c, b) } else { (b, c) };
            tris.push(Tri { p: [a.0, b.0, c.0], uv: [a.1, b.1, c.1], n, material: s.texture as u16, surface: si as u32 });
        }
        Some(InteriorMesh { tris, materials: it.materials.clone(), bounds: it.bounds })
    }
}

/// A triangle with its sunlight baked in (positions in the interior's own space).
#[derive(Clone, Copy)]
pub struct BakedTri {
    pub p: [V3; 3],
    pub uv: [(f32, f32); 3],
    pub l: [[f32; 3]; 3],
    pub material: u16,
}

pub struct InteriorInstance {
    pub baked: Option<Vec<BakedTri>>,
    pub mesh: Rc<InteriorMesh>,
    pub textures: Vec<Option<Rc<Texture>>>,
    pub xf: Xform,
    pub scale: V3,
    /// the world-space triangles grouped by material and place, built on the first draw and kept
    cells: OnceCell<Vec<(u16, Arc<StaticMesh>)>>,
}

/// Interior triangles are grouped into cells of about this many metres, so the ones out of view are skipped whole.
const CELL: f32 = 40.0;

impl InteriorInstance {
    pub fn new(mesh: Rc<InteriorMesh>, textures: Vec<Option<Rc<Texture>>>, xf: Xform, scale: V3) -> InteriorInstance {
        InteriorInstance { baked: None, mesh, textures, xf, scale, cells: OnceCell::new() }
    }

    pub fn world_point(&self, p: V3) -> V3 {
        self.xf.apply(v3(p.x * self.scale.x, p.y * self.scale.y, p.z * self.scale.z))
    }

    pub fn center(&self) -> (V3, f32) {
        let (a, b) = self.mesh.bounds;
        let c = self.world_point((a + b) * 0.5);
        let ext = (b - a) * 0.5;
        let r = (ext.x * self.scale.x).hypot(ext.y * self.scale.y).hypot(ext.z * self.scale.z);
        (c, r)
    }

    /// The interior's triangles in world space (for casting shadows).
    pub fn world_triangles(&self) -> Vec<[V3; 3]> {
        let hidden: Vec<bool> = self.mesh.materials.iter().map(|m| is_hidden_material(m)).collect();
        self.mesh.tris.iter().filter(|t| !hidden.get(t.material as usize).copied().unwrap_or(false)).map(|t| [self.world_point(t.p[0]), self.world_point(t.p[1]), self.world_point(t.p[2])]).collect()
    }

    /// Bakes the sun (with shadows) into the vertices: triangles are split where the shadow changes, so a
    /// shadow edge is resolved to a couple of metres and open surfaces stay coarse. The result is kept
    /// within a small multiple of the original triangle count (every triangle costs time on every frame):
    /// the largest triangles that need splitting are split first, until the budget is used up.
    pub fn bake(&mut self, light: &Light, sun: &Sun) {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;
        const MIN_EDGE: f32 = 3.0;
        const FORCE_EDGE: f32 = 96.0;
        struct Node {
            src: usize,
            p: [V3; 3],
            uv: [(f32, f32); 3],
            w: [V3; 3],
            depth: u32,
            s: [f32; 3],
        }
        let src = self.mesh.tris.len();
        let budget = (src * 8 / 5).max(src + 64);
        let to_sun = -light.dir;
        let mut ctxs: Vec<Option<BakeCtx>> = Vec::with_capacity(src);
        let mut leaves: Vec<BakedTri> = Vec::new();
        let mut nodes: Vec<Node> = Vec::new();
        // (edge length in mm, node index): the longest first
        let mut heap: BinaryHeap<(u32, usize)> = BinaryHeap::new();
        let _ = Reverse(0);
        let edge_of = |w: &[V3; 3]| (w[1] - w[0]).len().max((w[2] - w[1]).len()).max((w[0] - w[2]).len());
        let wants_split = |ctx: &BakeCtx, w: &[V3; 3], s: [f32; 3], depth: u32| {
            let edge = edge_of(w);
            depth < 6 && (edge > FORCE_EDGE || (edge > MIN_EDGE && ctx.varies(w, s, edge)))
        };
        let mut place = |node: Node, ctxs: &Vec<Option<BakeCtx>>, leaves: &mut Vec<BakedTri>, nodes: &mut Vec<Node>, heap: &mut BinaryHeap<(u32, usize)>, mat: u16| {
            let ctx = ctxs[node.src].as_ref().unwrap();
            if wants_split(ctx, &node.w, node.s, node.depth) {
                let key = (edge_of(&node.w) * 1000.0) as u32;
                nodes.push(node);
                heap.push((key, nodes.len() - 1));
            } else {
                leaves.push(BakedTri { p: node.p, uv: node.uv, l: [ctx.colour(node.s[0]), ctx.colour(node.s[1]), ctx.colour(node.s[2])], material: mat });
            }
        };
        for (i, t) in self.mesh.tris.iter().enumerate() {
            if self.textures.get(t.material as usize).map(|x| x.is_none()).unwrap_or(true) {
                ctxs.push(None);
                continue;
            }
            let n = self.xf.rot(v3(t.n.x / self.scale.x.max(1e-6), t.n.y / self.scale.y.max(1e-6), t.n.z / self.scale.z.max(1e-6))).norm();
            let facing = to_sun.dot(n);
            let ctx = BakeCtx { sun, n, facing, light };
            if facing <= 0.0 {
                // turned away from the sun: the ambient light alone, nothing to cast
                let l = ctx.colour(0.0);
                leaves.push(BakedTri { p: t.p, uv: t.uv, l: [l; 3], material: t.material });
                ctxs.push(None);
                continue;
            }
            ctxs.push(Some(ctx));
            let w = [self.world_point(t.p[0]), self.world_point(t.p[1]), self.world_point(t.p[2])];
            let ctx = ctxs[i].as_ref().unwrap();
            let s = [ctx.shade(w[0]), ctx.shade(w[1]), ctx.shade(w[2])];
            place(Node { src: i, p: t.p, uv: t.uv, w, depth: 0, s }, &ctxs, &mut leaves, &mut nodes, &mut heap, t.material);
        }
        while let Some((_, idx)) = heap.pop() {
            if leaves.len() + heap.len() + 4 > budget {
                // out of budget: this one and everything still waiting stays as it is
                heap.push((0, idx));
                break;
            }
            let (p, uv, w, depth, src_i) = {
                let n = &nodes[idx];
                (n.p, n.uv, n.w, n.depth, n.src)
            };
            let mat = self.mesh.tris[src_i].material;
            let mid = |a: usize, b: usize| (w[a] + w[b]) * 0.5;
            let lm = |a: usize, b: usize| (p[a] + p[b]) * 0.5;
            let um = |a: usize, b: usize| ((uv[a].0 + uv[b].0) * 0.5, (uv[a].1 + uv[b].1) * 0.5);
            let (p01, p12, p20) = (lm(0, 1), lm(1, 2), lm(2, 0));
            let (u01, u12, u20) = (um(0, 1), um(1, 2), um(2, 0));
            let (w01, w12, w20) = (mid(0, 1), mid(1, 2), mid(2, 0));
            let ctx = ctxs[src_i].as_ref().unwrap();
            let (s0, s1, s2) = (nodes[idx].s[0], nodes[idx].s[1], nodes[idx].s[2]);
            let (s01, s12, s20) = (ctx.shade(w01), ctx.shade(w12), ctx.shade(w20));
            let d = depth + 1;
            let kids = [
                ([p[0], p01, p20], [uv[0], u01, u20], [w[0], w01, w20], [s0, s01, s20]),
                ([p01, p[1], p12], [u01, uv[1], u12], [w01, w[1], w12], [s01, s1, s12]),
                ([p20, p12, p[2]], [u20, u12, uv[2]], [w20, w12, w[2]], [s20, s12, s2]),
                ([p01, p12, p20], [u01, u12, u20], [w01, w12, w20], [s01, s12, s20]),
            ];
            for (kp, ku, kw, ks) in kids {
                place(Node { src: src_i, p: kp, uv: ku, w: kw, depth: d, s: ks }, &ctxs, &mut leaves, &mut nodes, &mut heap, mat);
            }
        }
        // whatever is still waiting is finished as it stands
        for (_, idx) in heap.into_iter() {
            let n = &nodes[idx];
            let ctx = ctxs[n.src].as_ref().unwrap();
            leaves.push(BakedTri { p: n.p, uv: n.uv, l: [ctx.colour(n.s[0]), ctx.colour(n.s[1]), ctx.colour(n.s[2])], material: self.mesh.tris[n.src].material });
        }
        self.baked = Some(leaves);
        self.cells = OnceCell::new();
    }

    pub fn draw<'a>(&'a self, r: &mut Batch<'a>, light: &Light) {
        let (c, rad) = self.center();
        if !r.sphere_visible(c, rad) {
            return;
        }
        for (material, mesh) in self.cells.get_or_init(|| self.build_cells(light)) {
            let Some(Some(tex)) = self.textures.get(*material as usize) else { continue };
            r.draw_static(mesh, tex.as_ref(), tex.has_alpha);
        }
    }

    /// The triangles in world space with their light, one mesh per material and `CELL` metre cell.
    fn build_cells(&self, light: &Light) -> Vec<(u16, Arc<StaticMesh>)> {
        let mut by_cell: std::collections::BTreeMap<(u16, i32, i32, i32), Vec<Vertex>> = std::collections::BTreeMap::new();
        let mut add = |material: u16, w: [V3; 3], vs: [Vertex; 3]| {
            let c = (w[0] + w[1] + w[2]) * (1.0 / 3.0);
            let key = (material, (c.x / CELL).floor() as i32, (c.y / CELL).floor() as i32, (c.z / CELL).floor() as i32);
            by_cell.entry(key).or_default().extend_from_slice(&vs);
        };
        if let Some(b) = &self.baked {
            for t in b {
                let w = [self.world_point(t.p[0]), self.world_point(t.p[1]), self.world_point(t.p[2])];
                let v = |i: usize| vert(w[i], t.uv[i].0, t.uv[i].1, t.l[i]);
                add(t.material, w, [v(0), v(1), v(2)]);
            }
        } else {
            for t in &self.mesh.tris {
                let n = self.xf.rot(v3(t.n.x / self.scale.x.max(1e-6), t.n.y / self.scale.y.max(1e-6), t.n.z / self.scale.z.max(1e-6))).norm();
                let d = (-light.dir).dot(n).max(0.0);
                let l = [
                    (light.ambient[0] + light.color[0] * d * 0.8).min(1.0),
                    (light.ambient[1] + light.color[1] * d * 0.8).min(1.0),
                    (light.ambient[2] + light.color[2] * d * 0.8).min(1.0),
                ];
                let w = [self.world_point(t.p[0]), self.world_point(t.p[1]), self.world_point(t.p[2])];
                let v = |i: usize| vert(w[i], t.uv[i].0, t.uv[i].1, l);
                add(t.material, w, [v(0), v(1), v(2)]);
            }
        }
        by_cell.into_iter().map(|((m, ..), verts)| (m, StaticMesh::new(verts))).collect()
    }
}

struct BakeCtx<'a, 'b> {
    sun: &'a Sun<'b>,
    n: V3,
    facing: f32,
    light: &'a Light,
}

impl BakeCtx<'_, '_> {
    /// 1 when the sun reaches the (world-space) point, else 0.
    fn shade(&self, w: V3) -> f32 {
        if self.sun.lit(w + self.n * 0.15) {
            1.0
        } else {
            0.0
        }
    }

    /// Does the sunlight change somewhere over the triangle? Looks at a lattice of points about 3 m apart.
    fn varies(&self, w: &[V3; 3], corners: [f32; 3], edge: f32) -> bool {
        if corners[0] != corners[1] || corners[1] != corners[2] {
            return true;
        }
        let n = ((edge / 3.0).ceil() as usize).clamp(2, 16);
        for i in 0..=n {
            for j in 0..=(n - i) {
                if (i == 0 && j == 0) || (i == n && j == 0) || (i == 0 && j == n) {
                    continue;
                }
                let (a, b) = (i as f32 / n as f32, j as f32 / n as f32);
                let p = w[0] + (w[1] - w[0]) * a + (w[2] - w[0]) * b;
                if self.shade(p) != corners[0] {
                    return true;
                }
            }
        }
        false
    }

    /// Vertex colour for a sunlit fraction (the same lighting formula as an unshadowed surface).
    fn colour(&self, s: f32) -> [f32; 3] {
        let d = self.facing.max(0.0) * s;
        let l = self.light;
        [(l.ambient[0] + l.color[0] * d * 0.8).min(1.0), (l.ambient[1] + l.color[1] * d * 0.8).min(1.0), (l.ambient[2] + l.color[2] * d * 0.8).min(1.0)]
    }
}

#[cfg(test)]
mod bake_tests {
    use super::*;
    use crate::shadow::Occluders;

    fn floor() -> InteriorInstance {
        // a 40 x 40 floor facing up
        let p = |x: f32, y: f32| v3(x, y, 0.0);
        let n = v3(0.0, 0.0, 1.0);
        let tris = vec![
            Tri { p: [p(0.0, 0.0), p(40.0, 0.0), p(40.0, 40.0)], uv: [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)], n, material: 0, surface: 0 },
            Tri { p: [p(0.0, 0.0), p(40.0, 40.0), p(0.0, 40.0)], uv: [(0.0, 0.0), (1.0, 1.0), (0.0, 1.0)], n, material: 0, surface: 0 },
        ];
        let mesh = Rc::new(InteriorMesh { tris, materials: vec!["floor".into()], bounds: (v3(0.0, 0.0, 0.0), v3(40.0, 40.0, 0.0)) });
        InteriorInstance::new(mesh, vec![Some(Rc::new(Texture::solid([200, 200, 200, 255])))], Xform::IDENTITY, v3(1.0, 1.0, 1.0))
    }

    #[test]
    fn a_pillars_shadow_darkens_part_of_the_floor_and_the_rest_stays_coarse() {
        let light = Light { dir: v3(-1.0, 0.0, -1.0).norm(), color: [1.0; 3], ambient: [0.4; 3] };
        // a thin pillar at x = 20, 6 tall: its shadow runs west along the floor to about x = 14
        let pillar = Occluders::new(vec![[v3(20.0, 19.0, 0.0), v3(20.0, 21.0, 0.0), v3(20.0, 20.0, 6.0)], [v3(20.0, 19.0, 0.0), v3(19.0, 20.0, 0.0), v3(20.0, 20.0, 6.0)]]);
        let mut open = floor();
        open.bake(&light, &Sun { to_sun: -light.dir, occluders: &Occluders::new(Vec::new()), terrain: None });
        let mut shaded = floor();
        shaded.bake(&light, &Sun { to_sun: -light.dir, occluders: &pillar, terrain: None });
        let (o, s) = (open.baked.unwrap(), shaded.baked.unwrap());
        let lowest = |b: &[BakedTri]| b.iter().flat_map(|t| t.l.iter().map(|l| l[0])).fold(1.0f32, f32::min);
        let highest = |b: &[BakedTri]| b.iter().flat_map(|t| t.l.iter().map(|l| l[0])).fold(0.0f32, f32::max);
        assert!(lowest(&o) > 0.7, "an open floor is lit everywhere");
        assert!(lowest(&s) < 0.45, "a shadow reaches the ambient level ({})", lowest(&s));
        assert!(highest(&s) > 0.7, "the rest of the floor is still lit");
        assert!(s.len() > o.len() && s.len() <= 66, "triangles are split around the shadow only ({} vs {})", s.len(), o.len());
    }
}
