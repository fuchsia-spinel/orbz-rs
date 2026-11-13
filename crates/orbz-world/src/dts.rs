//! `.dts` shapes (Torque shape format, versions 19-25 as shipped with Orbz): node hierarchy in its
//! default pose and the geometry of the largest detail level. Animation data is skipped.

use crate::math::*;

#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub parent: i32,
    /// transform in shape space in the default pose
    pub xf: Xform,
    /// default rotation (quaternion x, y, z, w as stored) and translation relative to the parent
    pub rot: [f32; 4],
    pub trans: V3,
}

/// `Sequence::flags`
pub const SEQ_UNIFORM_SCALE: u32 = 1;
pub const SEQ_ALIGNED_SCALE: u32 = 2;
pub const SEQ_ARBITRARY_SCALE: u32 = 4;
pub const SEQ_BLEND: u32 = 8;
pub const SEQ_CYCLIC: u32 = 16;

/// An animation: keyframes for the nodes (and visibility / morph frame of objects) it names.
#[derive(Clone, Debug, Default)]
pub struct Sequence {
    pub name: String,
    pub flags: u32,
    pub num_keyframes: i32,
    pub duration: f32,
    pub priority: i32,
    base_rot: i32,
    base_trans: i32,
    base_scale: i32,
    base_state: i32,
    /// nodes (by index) that have rotation / translation / scale keys, in key order
    pub rot: Vec<usize>,
    pub trans: Vec<usize>,
    pub scale: Vec<usize>,
    /// objects (by index) with visibility / morph-frame keys
    pub vis: Vec<usize>,
    pub frame: Vec<usize>,
    /// objects with any state keys (vis, frame or material frame): one state per key for each
    pub states: Vec<usize>,
    /// number of image-file-list / decal sets (not played)
    pub ifl: usize,
}

impl Sequence {
    pub fn cyclic(&self) -> bool {
        self.flags & SEQ_CYCLIC != 0
    }
}

/// A pose of the shape: transform of every node and visibility / morph frame of every object.
#[derive(Clone, Debug)]
pub struct Pose {
    pub nodes: Vec<Xform>,
    pub vis: Vec<f32>,
    pub frame: Vec<i32>,
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub verts: Vec<V3>,
    pub norms: Vec<V3>,
    pub tverts: Vec<(f32, f32)>,
    /// triangle list: (a, b, c, material)
    pub tris: Vec<([u32; 3], i32)>,
    pub parent: i32,
    pub vertex_count: usize,
    /// morph frames (the vertex list holds `vertex_count` vertices per frame)
    pub frames: usize,
}

#[derive(Clone, Debug)]
pub struct Object {
    pub name: String,
    pub node: i32,
    pub start_mesh: i32,
    pub num_meshes: i32,
}

#[derive(Clone, Debug)]
pub struct Detail {
    pub name: String,
    pub subshape: i32,
    pub object_detail: i32,
    /// the pixel size at which this level starts to be used (Torque's `size`; negative for collision levels)
    pub size: f32,
    /// the exporter's measure of how far this level strays from the best one (-1 when it was not computed)
    pub average_error: f32,
    pub max_error: f32,
    pub poly_count: i32,
}

#[derive(Debug)]
pub struct Dts {
    pub version: i32,
    pub nodes: Vec<Node>,
    pub objects: Vec<Object>,
    pub details: Vec<Detail>,
    pub meshes: Vec<Option<Mesh>>,
    pub materials: Vec<String>,
    /// TSMaterialList flags per material (translucent = 4, additive = 8, subtractive = 16, self-illuminated = 32)
    pub material_flags: Vec<u32>,
    pub sequences: Vec<Sequence>,
    node_rot_keys: Vec<[i16; 4]>,
    node_trans_keys: Vec<V3>,
    uniform_scales: Vec<f32>,
    aligned_scales: Vec<V3>,
    /// (visibility, morph frame) per object state
    obj_states: Vec<(f32, i32)>,
    pub radius: f32,
    pub bounds: (V3, V3),
    pub center: V3,
}

/// A triangle of the posed shape.
#[derive(Clone, Copy, Debug)]
pub struct ShapeTri {
    pub p: [V3; 3],
    pub n: [V3; 3],
    pub uv: [(f32, f32); 3],
    pub material: i32,
    /// visibility of the object this triangle belongs to (1 = opaque)
    pub alpha: f32,
}

struct Rd<'a> {
    d: &'a [u8],
    pos: usize,
}

impl<'a> Rd<'a> {
    fn need(&self, n: usize) -> Result<(), String> {
        if self.pos + n > self.d.len() {
            Err(format!("dts: truncated at {}", self.pos))
        } else {
            Ok(())
        }
    }
    fn u8(&mut self) -> Result<u8, String> {
        self.need(1)?;
        self.pos += 1;
        Ok(self.d[self.pos - 1])
    }
    fn u32(&mut self) -> Result<u32, String> {
        self.need(4)?;
        let v = u32::from_le_bytes(self.d[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        Ok(v)
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(self.u32()? as i32)
    }
}

/// Cursor over one of the three packed buffers.
struct Buf32<'a> {
    w: &'a [u8],
    p: usize,
}
impl<'a> Buf32<'a> {
    fn get(&mut self) -> Result<i32, String> {
        let i = self.p * 4;
        if i + 4 > self.w.len() {
            return Err("dts: 32-bit buffer underrun".into());
        }
        self.p += 1;
        Ok(i32::from_le_bytes(self.w[i..i + 4].try_into().unwrap()))
    }
    fn getf(&mut self) -> Result<f32, String> {
        Ok(f32::from_bits(self.get()? as u32))
    }
    fn skip(&mut self, n: i32) -> Result<(), String> {
        if n < 0 || (self.p + n as usize) * 4 > self.w.len() {
            return Err("dts: bad 32-bit skip".into());
        }
        self.p += n as usize;
        Ok(())
    }
}
struct Buf16<'a> {
    w: &'a [u8],
    p: usize,
}
impl<'a> Buf16<'a> {
    fn get(&mut self) -> Result<i16, String> {
        let i = self.p * 2;
        if i + 2 > self.w.len() {
            return Err("dts: 16-bit buffer underrun".into());
        }
        self.p += 1;
        Ok(i16::from_le_bytes([self.w[i], self.w[i + 1]]))
    }
    fn skip(&mut self, n: i32) -> Result<(), String> {
        if n < 0 || (self.p + n as usize) * 2 > self.w.len() {
            return Err("dts: bad 16-bit skip".into());
        }
        self.p += n as usize;
        Ok(())
    }
}
struct Buf8<'a> {
    w: &'a [u8],
    p: usize,
}
impl<'a> Buf8<'a> {
    fn get(&mut self) -> Result<u8, String> {
        if self.p >= self.w.len() {
            return Err("dts: 8-bit buffer underrun".into());
        }
        self.p += 1;
        Ok(self.w[self.p - 1])
    }
    fn skip(&mut self, n: i32) -> Result<(), String> {
        if n < 0 || self.p + n as usize > self.w.len() {
            return Err("dts: bad 8-bit skip".into());
        }
        self.p += n as usize;
        Ok(())
    }
}

struct Alloc<'a> {
    b32: Buf32<'a>,
    b16: Buf16<'a>,
    b8: Buf8<'a>,
    guard: (i32, i16, u8),
}

impl<'a> Alloc<'a> {
    fn check_guard(&mut self) -> Result<(), String> {
        let a = self.b32.get()?;
        let b = self.b16.get()?;
        let c = self.b8.get()?;
        if a != self.guard.0 || b != self.guard.1 || c != self.guard.2 {
            return Err(format!("dts: guard mismatch (got {} {} {}, want {} {} {})", a, b, c, self.guard.0, self.guard.1, self.guard.2));
        }
        self.guard.0 += 1;
        self.guard.1 += 1;
        self.guard.2 = self.guard.2.wrapping_add(1);
        Ok(())
    }
}

fn quat_to_xform(x: f32, y: f32, z: f32, w: f32, p: V3) -> Xform {
    // the engine's matrix is the transpose of the textbook one: use the conjugate
    let (x, y, z) = (-x, -y, -z);
    if x * x + y * y + z * z < 1e-10 {
        return Xform { m: Xform::IDENTITY.m, p };
    }
    let (xs, ys, zs) = (x * 2.0, y * 2.0, z * 2.0);
    let (wx, wy, wz) = (w * xs, w * ys, w * zs);
    let (xx, xy, xz) = (x * xs, x * ys, x * zs);
    let (yy, yz, zz) = (y * ys, y * zs, z * zs);
    Xform {
        m: [[1.0 - (yy + zz), xy - wz, xz + wy], [xy + wz, 1.0 - (xx + zz), yz - wx], [xz - wy, yz + wx, 1.0 - (xx + yy)]],
        p,
    }
}

impl Dts {
    pub fn parse(data: &[u8]) -> Result<Dts, String> {
        let mut r = Rd { d: data, pos: 0 };
        let ver_word = r.u32()?;
        let version = (ver_word & 0xFF) as i32;
        if !(19..=25).contains(&version) {
            return Err(format!("dts: unsupported version {}", version));
        }
        let size_mem = r.u32()? as usize;
        let start16 = r.u32()? as usize;
        let start8 = r.u32()? as usize;
        let mem_start = r.pos;
        r.need(size_mem * 4)?;
        if start16 > start8 || start8 > size_mem {
            return Err("dts: bad buffer offsets".into());
        }
        let mem = &data[mem_start..mem_start + size_mem * 4];
        r.pos += size_mem * 4;
        let w32 = &mem[..start16 * 4];
        let w16 = &mem[start16 * 4..start8 * 4];
        let w8 = &mem[start8 * 4..];
        // sequences
        let nseq = r.i32()?;
        let mut seqs_raw: Vec<(Sequence, i32, [Vec<u32>; 8])> = Vec::new();
        for _ in 0..nseq {
            // nameIndex, flags, numKeyframes, duration, priority, firstGround, numGround, baseRot,
            // baseTrans, baseScale, baseObjState, baseDecalState, firstTrigger, numTriggers, toolBegin
            let mut h = [0u32; 15];
            for x in h.iter_mut() {
                *x = r.u32()?;
            }
            if version <= 21 {
                return Err("dts: old sequences unsupported".into());
            }
            // rotation, translation, scale, decal, ifl, vis, frame, material frame
            let mut sets: [Vec<u32>; 8] = Default::default();
            for set in sets.iter_mut() {
                let _num_bits = r.u32()?;
                let sz = r.i32()?;
                for _ in 0..sz.max(0) {
                    set.push(r.u32()?);
                }
            }
            let seq = Sequence {
                name: String::new(),
                flags: h[1],
                num_keyframes: h[2] as i32,
                duration: f32::from_bits(h[3]),
                priority: h[4] as i32,
                base_rot: h[7] as i32,
                base_trans: h[8] as i32,
                base_scale: h[9] as i32,
                base_state: h[10] as i32,
                ..Default::default()
            };
            seqs_raw.push((seq, h[0] as i32, sets));
        }
        // material list
        let mver = r.u8()?;
        if mver != 1 {
            return Err(format!("dts: material list version {}", mver));
        }
        let nmat = r.u32()? as usize;
        let mut materials = Vec::new();
        for _ in 0..nmat {
            let len = r.u8()? as usize;
            r.need(len)?;
            let s = String::from_utf8_lossy(&r.d[r.pos..r.pos + len]).to_string();
            r.pos += len;
            let base = s.rsplit(|c| c == '/' || c == '\\').next().unwrap_or(&s).to_string();
            materials.push(base);
        }
        let mut material_flags = Vec::with_capacity(nmat);
        for _ in 0..nmat {
            material_flags.push(r.u32().unwrap_or(0));
        }

        let mut a = Alloc { b32: Buf32 { w: w32, p: 0 }, b16: Buf16 { w: w16, p: 0 }, b8: Buf8 { w: w8, p: 0 }, guard: (0, 0, 0) };
        let num_nodes = a.b32.get()?;
        let num_objects = a.b32.get()?;
        let num_decals = a.b32.get()?;
        let num_sub = a.b32.get()?;
        let num_ifl = a.b32.get()?;
        let (num_rots, num_trans, n_us, n_as, n_arb);
        if version < 22 {
            let t = a.b32.get()? - num_nodes;
            num_rots = t;
            num_trans = t;
            n_us = 0;
            n_as = 0;
            n_arb = 0;
        } else {
            num_rots = a.b32.get()?;
            num_trans = a.b32.get()?;
            n_us = a.b32.get()?;
            n_as = a.b32.get()?;
            n_arb = a.b32.get()?;
        }
        let num_ground = if version > 23 { a.b32.get()? } else { 0 };
        let num_obj_states = a.b32.get()?;
        let num_decal_states = a.b32.get()?;
        let num_triggers = a.b32.get()?;
        let num_details = a.b32.get()?;
        let num_meshes = a.b32.get()?;
        let num_skins = if version < 23 { a.b32.get()? } else { 0 };
        let num_names = a.b32.get()?;
        a.b32.get()?; // smallestVisibleSize
        a.b32.get()?; // smallestVisibleDL
        for v in [num_nodes, num_objects, num_decals, num_sub, num_ifl, num_rots, num_trans, num_ground, num_obj_states, num_decal_states, num_triggers, num_details, num_meshes, num_names] {
            if !(0..1_000_000).contains(&v) {
                return Err("dts: implausible counts".into());
            }
        }
        a.check_guard()?;
        let radius = a.b32.getf()?;
        let _tube = a.b32.getf()?;
        let center = v3(a.b32.getf()?, a.b32.getf()?, a.b32.getf()?);
        let bmin = v3(a.b32.getf()?, a.b32.getf()?, a.b32.getf()?);
        let bmax = v3(a.b32.getf()?, a.b32.getf()?, a.b32.getf()?);
        a.check_guard()?;
        let mut nodes_raw = Vec::new();
        for _ in 0..num_nodes {
            let name = a.b32.get()?;
            let parent = a.b32.get()?;
            for _ in 0..3 {
                a.b32.get()?;
            }
            nodes_raw.push((name, parent));
        }
        a.check_guard()?;
        let mut objs_raw = Vec::new();
        for _ in 0..num_objects {
            let name = a.b32.get()?;
            let nm = a.b32.get()?;
            let start = a.b32.get()?;
            let node = a.b32.get()?;
            a.b32.get()?;
            a.b32.get()?;
            objs_raw.push((name, nm, start, node));
        }
        a.b32.skip(num_skins * 6)?;
        a.check_guard()?;
        a.b32.skip(num_decals * 5)?;
        a.check_guard()?;
        a.b32.skip(num_ifl * 5)?;
        a.check_guard()?;
        a.b32.skip(num_sub * 3)?;
        a.check_guard()?;
        a.b32.skip(num_sub * 3)?;
        a.check_guard()?;
        // default rotations (16-bit) then translations (32-bit)
        let mut rots = Vec::new();
        for _ in 0..num_nodes {
            let q = [a.b16.get()?, a.b16.get()?, a.b16.get()?, a.b16.get()?];
            rots.push(q);
        }
        let mut trans = Vec::new();
        for _ in 0..num_nodes {
            trans.push(v3(a.b32.getf()?, a.b32.getf()?, a.b32.getf()?));
        }
        let mut node_trans_keys = Vec::new();
        for _ in 0..num_trans {
            node_trans_keys.push(v3(a.b32.getf()?, a.b32.getf()?, a.b32.getf()?));
        }
        let mut node_rot_keys = Vec::new();
        for _ in 0..num_rots {
            node_rot_keys.push([a.b16.get()?, a.b16.get()?, a.b16.get()?, a.b16.get()?]);
        }
        a.check_guard()?;
        let mut uniform_scales = Vec::new();
        let mut aligned_scales = Vec::new();
        if version > 21 {
            for _ in 0..n_us {
                uniform_scales.push(a.b32.getf()?);
            }
            for _ in 0..n_as {
                aligned_scales.push(v3(a.b32.getf()?, a.b32.getf()?, a.b32.getf()?));
            }
            a.b32.skip(n_arb * 3)?;
            a.b16.skip(n_arb * 4)?;
            a.check_guard()?;
        }
        if version > 23 {
            a.b32.skip(num_ground * 3)?;
            a.b16.skip(num_ground * 4)?;
            a.check_guard()?;
        }
        let mut obj_states = Vec::new();
        for _ in 0..num_obj_states {
            let vis = a.b32.getf()?;
            let frame = a.b32.get()?;
            a.b32.get()?; // material frame
            obj_states.push((vis, frame));
        }
        a.check_guard()?;
        a.b32.skip(num_decal_states)?;
        a.check_guard()?;
        a.b32.skip(num_triggers * 2)?;
        a.check_guard()?;
        let mut det_raw = Vec::new();
        for _ in 0..num_details {
            let name = a.b32.get()?;
            let sub = a.b32.get()?;
            let od = a.b32.get()?;
            let size = a.b32.getf()?;
            let average_error = a.b32.getf()?;
            let max_error = a.b32.getf()?;
            let poly_count = a.b32.get()?;
            det_raw.push((name, sub, od, size, average_error, max_error, poly_count));
        }
        a.check_guard()?;

        // meshes
        let mut meshes: Vec<Option<Mesh>> = Vec::new();
        let mut verts_by: Vec<Vec<V3>> = Vec::new();
        let mut tverts_by: Vec<Vec<(f32, f32)>> = Vec::new();
        let mut norms_by: Vec<Vec<V3>> = Vec::new();
        for _ in 0..num_meshes {
            let mtype = a.b32.get()?;
            if mtype == 4 {
                meshes.push(None);
                verts_by.push(Vec::new());
                tverts_by.push(Vec::new());
                norms_by.push(Vec::new());
                continue;
            }
            if mtype != 0 && mtype != 3 {
                return Err(format!("dts: mesh type {} not supported", mtype));
            }
            a.check_guard()?;
            let nframes = a.b32.get()?;
            let _nmatframes = a.b32.get()?;
            let parent = a.b32.get()?;
            a.b32.skip(6 + 3 + 1)?;
            let nv = a.b32.get()?;
            if !(0..1_000_000).contains(&nv) {
                return Err("dts: bad vertex count".into());
            }
            let (verts, tverts, norms);
            let own_idx = verts_by.len();
            if parent < 0 {
                let mut v = Vec::with_capacity(nv as usize);
                for _ in 0..nv {
                    v.push(v3(a.b32.getf()?, a.b32.getf()?, a.b32.getf()?));
                }
                verts = v;
                let ntv = a.b32.get()?;
                let mut t = Vec::new();
                for _ in 0..ntv.max(0) {
                    t.push((a.b32.getf()?, a.b32.getf()?));
                }
                tverts = t;
                let mut n = Vec::new();
                if version > 21 {
                    for _ in 0..nv {
                        n.push(v3(a.b32.getf()?, a.b32.getf()?, a.b32.getf()?));
                    }
                    a.b8.skip(nv)?; // encoded normals
                } else {
                    for _ in 0..nv {
                        n.push(v3(a.b32.getf()?, a.b32.getf()?, a.b32.getf()?));
                    }
                }
                norms = n;
            } else {
                let p = parent as usize;
                if p >= own_idx {
                    return Err("dts: bad parent mesh".into());
                }
                a.b32.get()?; // texture vertex count (data comes from the parent)
                verts = verts_by[p].clone();
                tverts = tverts_by[p].clone();
                norms = norms_by[p].clone();
            }
            let nprim = a.b32.get()?;
            if !(0..1_000_000).contains(&nprim) {
                return Err("dts: bad primitive count".into());
            }
            let mut prims = Vec::new();
            for _ in 0..nprim {
                let start = a.b16.get()? as u16 as usize;
                let n = a.b16.get()? as u16 as usize;
                prims.push((start, n, 0i32));
            }
            for p in prims.iter_mut() {
                p.2 = a.b32.get()?;
            }
            let nind = a.b32.get()?;
            if !(0..4_000_000).contains(&nind) {
                return Err("dts: bad index count".into());
            }
            let mut inds = Vec::with_capacity(nind as usize);
            for _ in 0..nind {
                inds.push(a.b16.get()? as u16 as u32);
            }
            let merge = a.b32.get()?;
            a.b16.skip(merge)?;
            let vpf = a.b32.get()?;
            let _flags = a.b32.get()?;
            a.check_guard()?;
            // triangulate
            let mut tris = Vec::new();
            for (start, n, m) in prims {
                let mat = m & 0x0FFF_FFFF;
                let mat = if m & 0x1000_0000 != 0 { -1 } else { mat };
                let ty = (m as u32) & 0xC000_0000;
                if start + n > inds.len() {
                    continue;
                }
                let ix = &inds[start..start + n];
                match ty {
                    0 => {
                        for t in ix.chunks_exact(3) {
                            tris.push(([t[0], t[1], t[2]], mat));
                        }
                    }
                    0x4000_0000 => {
                        for i in 2..ix.len() {
                            if i % 2 == 0 {
                                tris.push(([ix[i - 2], ix[i - 1], ix[i]], mat));
                            } else {
                                tris.push(([ix[i - 1], ix[i - 2], ix[i]], mat));
                            }
                        }
                    }
                    _ => {
                        for i in 2..ix.len() {
                            tris.push(([ix[0], ix[i - 1], ix[i]], mat));
                        }
                    }
                }
            }
            verts_by.push(verts.clone());
            tverts_by.push(tverts.clone());
            norms_by.push(norms.clone());
            meshes.push(Some(Mesh { verts, norms, tverts, tris, parent, vertex_count: vpf.max(0) as usize, frames: nframes.max(1) as usize }));
        }
        a.check_guard()?;
        // names
        let mut names = Vec::new();
        for _ in 0..num_names {
            let mut s = Vec::new();
            loop {
                let c = a.b8.get()?;
                if c == 0 {
                    break;
                }
                s.push(c);
            }
            names.push(String::from_utf8_lossy(&s).to_string());
        }
        let nm = |i: i32| names.get(i.max(0) as usize).cloned().unwrap_or_default();
        // node transforms in the default pose
        let mut nodes: Vec<Node> = Vec::new();
        for i in 0..num_nodes as usize {
            let q = rots[i];
            let qf = [q[0] as f32 / 32767.0, q[1] as f32 / 32767.0, q[2] as f32 / 32767.0, q[3] as f32 / 32767.0];
            let local = quat_to_xform(qf[0], qf[1], qf[2], qf[3], trans[i]);
            let parent = nodes_raw[i].1;
            let xf = if parent >= 0 && (parent as usize) < nodes.len() { nodes[parent as usize].xf.mul(&local) } else { local };
            nodes.push(Node { name: nm(nodes_raw[i].0), parent, xf, rot: qf, trans: trans[i] });
        }
        let bits = |w: &Vec<u32>| -> Vec<usize> { (0..w.len() * 32).filter(|i| w[i / 32] >> (i % 32) & 1 != 0).collect() };
        let sequences = seqs_raw
            .into_iter()
            .map(|(mut q, name, sets)| {
                q.name = nm(name);
                q.rot = bits(&sets[0]);
                q.trans = bits(&sets[1]);
                q.scale = bits(&sets[2]);
                q.vis = bits(&sets[5]);
                q.frame = bits(&sets[6]);
                let mut st: Vec<usize> = q.vis.iter().chain(q.frame.iter()).chain(bits(&sets[7]).iter()).copied().collect();
                st.sort_unstable();
                st.dedup();
                q.states = st;
                q.ifl = bits(&sets[4]).len();
                q
            })
            .collect();
        let objects = objs_raw.iter().map(|o| Object { name: nm(o.0), node: o.3, start_mesh: o.2, num_meshes: o.1 }).collect();
        let details = det_raw.iter().map(|d| Detail { name: nm(d.0), subshape: d.1, object_detail: d.2, size: d.3, average_error: d.4, max_error: d.5, poly_count: d.6 }).collect();
        Ok(Dts { version, nodes, objects, details, meshes, materials, material_flags, sequences, node_rot_keys, node_trans_keys, uniform_scales, aligned_scales, obj_states, radius, bounds: (bmin, bmax), center })
    }

    pub fn find_sequence(&self, name: &str) -> Option<usize> {
        self.sequences.iter().position(|q| q.name.eq_ignore_ascii_case(name))
    }

    pub fn default_pose(&self) -> Pose {
        Pose { nodes: self.nodes.iter().map(|n| n.xf).collect(), vis: vec![1.0; self.objects.len()], frame: vec![0; self.objects.len()] }
    }

    /// The pose `t` (0..1, a fraction of the duration) into sequence `seq`.
    pub fn pose(&self, seq: usize, t: f32) -> Pose {
        let mut pose = self.default_pose();
        let Some(q) = self.sequences.get(seq) else { return pose };
        let n = q.num_keyframes.max(1);
        let t = if q.cyclic() { t - t.floor() } else { t.clamp(0.0, 1.0) };
        let (k0, k1, f) = if n == 1 {
            (0, 0, 0.0)
        } else if q.cyclic() {
            let pos = t * n as f32;
            let k0 = (pos.floor() as i32).min(n - 1);
            (k0, (k0 + 1) % n, pos - k0 as f32)
        } else {
            let pos = t * (n - 1) as f32;
            let k0 = (pos.floor() as i32).min(n - 1);
            (k0, (k0 + 1).min(n - 1), pos - k0 as f32)
        };
        let nodes = self.nodes.len();
        let mut local_rot: Vec<[f32; 4]> = self.nodes.iter().map(|n| n.rot).collect();
        let mut local_trans: Vec<V3> = self.nodes.iter().map(|n| n.trans).collect();
        let mut local_scale: Vec<Option<V3>> = vec![None; nodes];
        let nrot = q.rot.len() as i32;
        for (j, &node) in q.rot.iter().enumerate() {
            let get = |k: i32| {
                let v = self.node_rot_keys.get((q.base_rot + k * nrot + j as i32).max(0) as usize).copied().unwrap_or([0, 0, 0, 32767]);
                [v[0] as f32 / 32767.0, v[1] as f32 / 32767.0, v[2] as f32 / 32767.0, v[3] as f32 / 32767.0]
            };
            if node < nodes {
                local_rot[node] = nlerp(get(k0), get(k1), f);
            }
        }
        let ntr = q.trans.len() as i32;
        for (j, &node) in q.trans.iter().enumerate() {
            let get = |k: i32| self.node_trans_keys.get((q.base_trans + k * ntr + j as i32).max(0) as usize).copied().unwrap_or(V3::ZERO);
            if node < nodes {
                let (a, b) = (get(k0), get(k1));
                local_trans[node] = a + (b - a) * f;
            }
        }
        let nsc = q.scale.len() as i32;
        for (j, &node) in q.scale.iter().enumerate() {
            let idx = |k: i32| (q.base_scale + k * nsc + j as i32).max(0) as usize;
            let get = |k: i32| -> Option<V3> {
                if q.flags & SEQ_UNIFORM_SCALE != 0 {
                    self.uniform_scales.get(idx(k)).map(|s| v3(*s, *s, *s))
                } else if q.flags & SEQ_ALIGNED_SCALE != 0 {
                    self.aligned_scales.get(idx(k)).copied()
                } else {
                    None
                }
            };
            if let (Some(a), Some(b)) = (get(k0), get(k1)) {
                if node < nodes {
                    local_scale[node] = Some(a + (b - a) * f);
                }
            }
        }
        for i in 0..nodes {
            let r = local_rot[i];
            let mut local = quat_to_xform(r[0], r[1], r[2], r[3], local_trans[i]);
            if let Some(sc) = local_scale[i] {
                for row in 0..3 {
                    local.m[row][0] *= sc.x;
                    local.m[row][1] *= sc.y;
                    local.m[row][2] *= sc.z;
                }
            }
            let parent = self.nodes[i].parent;
            pose.nodes[i] = if parent >= 0 && (parent as usize) < i { pose.nodes[parent as usize].mul(&local) } else { local };
        }
        // object states
        let ns = q.states.len() as i32;
        for (j, &obj) in q.states.iter().enumerate() {
            let get = |k: i32| self.obj_states.get((q.base_state + k * ns + j as i32).max(0) as usize).copied().unwrap_or((1.0, 0));
            let (a, b) = (get(k0), get(k1));
            if obj < pose.vis.len() {
                if q.vis.contains(&obj) {
                    pose.vis[obj] = a.0 + (b.0 - a.0) * f;
                }
                if q.frame.contains(&obj) {
                    pose.frame[obj] = a.1;
                }
            }
        }
        pose
    }

    /// Triangles of the highest detail level in the default pose, in shape space.
    pub fn triangles(&self) -> Vec<ShapeTri> {
        self.triangles_posed(&self.default_pose())
    }

    /// Triangles of the highest detail level in `pose`, in shape space. Objects that are invisible in
    /// the pose are left out; a visibility between 0 and 1 is returned in `ShapeTri::alpha`.
    pub fn triangles_posed(&self, pose: &Pose) -> Vec<ShapeTri> {
        let mut best: Option<&Detail> = None;
        for d in &self.details {
            if d.subshape >= 0 && best.map(|b| d.size > b.size).unwrap_or(true) {
                best = Some(d);
            }
        }
        let od = best.map(|d| d.object_detail).unwrap_or(0);
        self.triangles_at(pose, od)
    }

    /// The levels of detail a shape is drawn with, finest first: (error, object detail index). `error` is how far
    /// (in shape units) the level strays from the finest one at worst, or negative when the exporter did not measure it.
    /// Collision levels are not drawn and are left out.
    pub fn visible_levels(&self) -> Vec<(f32, i32)> {
        let mut v: Vec<&Detail> = self.details.iter().filter(|d| d.subshape >= 0 && d.size > 0.0 && !d.name.to_ascii_lowercase().starts_with("collision")).collect();
        v.sort_by(|a, b| b.size.partial_cmp(&a.size).unwrap_or(std::cmp::Ordering::Equal));
        v.iter().enumerate().map(|(i, d)| (if i == 0 { 0.0 } else { d.max_error }, d.object_detail)).collect()
    }

    /// Triangles of one object detail level (an index from [`Dts::visible_levels`]) in `pose`, in shape space.
    pub fn triangles_level(&self, pose: &Pose, object_detail: i32) -> Vec<ShapeTri> {
        self.triangles_at(pose, object_detail)
    }

    /// Triangles of the collision detail levels (`Collision-N`, size -1), in shape space.
    pub fn collision_triangles(&self) -> Vec<ShapeTri> {
        let pose = self.default_pose();
        self.details
            .iter()
            .filter(|d| d.subshape >= 0 && d.name.to_ascii_lowercase().starts_with("collision"))
            .flat_map(|d| self.triangles_at(&pose, d.object_detail))
            .collect()
    }

    fn triangles_at(&self, pose: &Pose, od: i32) -> Vec<ShapeTri> {
        let mut out = Vec::new();
        for (oi, o) in self.objects.iter().enumerate() {
            if o.num_meshes <= 0 || od >= o.num_meshes {
                continue;
            }
            let vis = pose.vis.get(oi).copied().unwrap_or(1.0);
            if vis <= 0.004 {
                continue;
            }
            let Some(Some(m)) = self.meshes.get((o.start_mesh + od) as usize) else { continue };
            let xf = if o.node >= 0 { pose.nodes.get(o.node as usize).copied().unwrap_or(Xform::IDENTITY) } else { Xform::IDENTITY };
            let frame = pose.frame.get(oi).copied().unwrap_or(0).max(0) as usize;
            let off = if m.frames > 1 && m.vertex_count > 0 { frame.min(m.frames - 1) * m.vertex_count } else { 0 };
            for (t, mat) in &m.tris {
                let mut tri = ShapeTri { p: [V3::ZERO; 3], n: [V3::ZERO; 3], uv: [(0.0, 0.0); 3], material: *mat, alpha: vis.min(1.0) };
                let mut ok = true;
                for k in 0..3 {
                    let i = t[k] as usize + off;
                    let Some(v) = m.verts.get(i) else {
                        ok = false;
                        break;
                    };
                    tri.p[k] = xf.apply(*v);
                    tri.n[k] = m.norms.get(i).map(|n| xf.rot(*n)).unwrap_or(v3(0.0, 0.0, 1.0));
                    tri.uv[k] = m.tverts.get(t[k] as usize).copied().unwrap_or((0.0, 0.0));
                }
                if ok {
                    out.push(tri);
                }
            }
        }
        out
    }
}

fn nlerp(a: [f32; 4], b: [f32; 4], f: f32) -> [f32; 4] {
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    let sg = if dot < 0.0 { -1.0 } else { 1.0 };
    let mut r = [0f32; 4];
    for i in 0..4 {
        r[i] = a[i] * (1.0 - f) + b[i] * sg * f;
    }
    let l = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2] + r[3] * r[3]).sqrt();
    if l > 1e-9 {
        for x in r.iter_mut() {
            *x /= l;
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With `DTS_DIR` set, list the animations in every shape under it (a survey aid).
    #[test]
    fn survey() {
        let Ok(dir) = std::env::var("DTS_DIR") else { return };
        let mut stack = vec![std::path::PathBuf::from(dir)];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().map(|x| x == "dts").unwrap_or(false) {
                    match Dts::parse(&std::fs::read(&p).unwrap()) {
                        Ok(s) => {
                            let frames = s.meshes.iter().flatten().filter(|m| m.frames > 1).count();
                            println!("{} v{} nodes={} objs={} morphmeshes={}", p.display(), s.version, s.nodes.len(), s.objects.len(), frames);
                            for (i, o) in s.objects.iter().enumerate() {
                                println!("   obj {} {:?} node={} {:?} meshes={} start={}", i, o.name, o.node, s.nodes.get(o.node.max(0) as usize).map(|n| n.name.clone()), o.num_meshes, o.start_mesh);
                            }
                            println!("   materials {:?} details {:?}", s.materials, s.details.iter().map(|d| (d.name.clone(), d.size, d.average_error, d.max_error, d.poly_count)).collect::<Vec<_>>());
                            for q in &s.sequences {
                                println!("   seq {:?} flags={:#x} keys={} dur={} prio={} rot={} trans={} scale={} vis={} frame={} states={} ifl={}", q.name, q.flags, q.num_keyframes, q.duration, q.priority, q.rot.len(), q.trans.len(), q.scale.len(), q.vis.len(), q.frame.len(), q.states.len(), q.ifl);
                            }
                        }
                        Err(e) => println!("{} ERROR {}", p.display(), e),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod pose_tests {
    use super::*;

    fn quat_z(angle: f32) -> [i16; 4] {
        let (s, c) = ((angle / 2.0).sin(), (angle / 2.0).cos());
        [0, 0, (s * 32767.0) as i16, (c * 32767.0) as i16]
    }

    /// A one-node shape whose only sequence turns the node about z by 0 .. 90 degrees over five
    /// cyclic keys.
    fn spinner() -> Dts {
        let nodes = vec![Node { name: "n".into(), parent: -1, xf: Xform::IDENTITY, rot: [0.0, 0.0, 0.0, 1.0], trans: V3::ZERO }];
        let keys = 5;
        let node_rot_keys: Vec<[i16; 4]> = (0..keys).map(|k| quat_z(std::f32::consts::FRAC_PI_2 * k as f32 / keys as f32)).collect();
        let seq = Sequence { name: "ambient".into(), flags: SEQ_CYCLIC, num_keyframes: keys, duration: 2.0, rot: vec![0], ..Default::default() };
        let mesh = Mesh { verts: vec![v3(1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0)], norms: vec![v3(0.0, 0.0, 1.0); 3], tverts: vec![(0.0, 0.0); 3], tris: vec![([0, 1, 2], 0)], parent: -1, vertex_count: 3, frames: 1 };
        Dts {
            version: 24,
            nodes,
            objects: vec![Object { name: "o".into(), node: 0, start_mesh: 0, num_meshes: 1 }],
            details: vec![Detail { name: "d".into(), subshape: 0, object_detail: 0, size: 1.0, average_error: -1.0, max_error: -1.0, poly_count: 0 }],
            meshes: vec![Some(mesh)],
            materials: vec![],
            material_flags: vec![],
            sequences: vec![seq],
            node_rot_keys,
            node_trans_keys: vec![],
            uniform_scales: vec![],
            aligned_scales: vec![],
            obj_states: vec![],
            radius: 1.0,
            bounds: (V3::ZERO, V3::ZERO),
            center: V3::ZERO,
        }
    }

    #[test]
    fn a_sequence_moves_the_node_and_cycles_back() {
        let d = spinner();
        let at = |t: f32| d.triangles_posed(&d.pose(0, t))[0].p[0];
        // key 0 is the rest pose
        assert!((at(0.0) - v3(1.0, 0.0, 0.0)).len() < 1e-3);
        // halfway between key 2 and 3 of 5: 0.45 * 90 / ... the point has left the x axis
        let mid = at(0.5);
        assert!((mid - v3(1.0, 0.0, 0.0)).len() > 0.1);
        assert!((mid.len() - 1.0).abs() < 1e-3, "rotation keeps the length");
        // a cyclic sequence is back at the start after a whole turn
        assert!((at(1.0) - at(0.0)).len() < 1e-3);
        assert_eq!(d.find_sequence("AMBIENT"), Some(0));
    }
}
