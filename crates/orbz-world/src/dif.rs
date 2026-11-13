//! Interior (`.dif`) files: only the render / collision geometry of the highest detail level is
//! decoded. The container is the Torque interior resource (version 44) and each detail level is
//! an `Interior` (versions 0..=14).

use crate::math::*;

struct R<'a> {
    d: &'a [u8],
    o: usize,
}

type Res<T> = Result<T, String>;

impl<'a> R<'a> {
    fn need(&self, n: usize) -> Res<()> {
        if self.o + n > self.d.len() {
            Err(format!("unexpected end of file at {}", self.o))
        } else {
            Ok(())
        }
    }
    fn u8(&mut self) -> Res<u8> {
        self.need(1)?;
        self.o += 1;
        Ok(self.d[self.o - 1])
    }
    fn u16(&mut self) -> Res<u16> {
        self.need(2)?;
        let v = u16::from_le_bytes([self.d[self.o], self.d[self.o + 1]]);
        self.o += 2;
        Ok(v)
    }
    fn u32(&mut self) -> Res<u32> {
        self.need(4)?;
        let v = u32::from_le_bytes(self.d[self.o..self.o + 4].try_into().unwrap());
        self.o += 4;
        Ok(v)
    }
    fn f32(&mut self) -> Res<f32> {
        Ok(f32::from_bits(self.u32()?))
    }
    fn v3(&mut self) -> Res<V3> {
        Ok(v3(self.f32()?, self.f32()?, self.f32()?))
    }
    fn skip(&mut self, n: usize) -> Res<()> {
        self.need(n)?;
        self.o += n;
        Ok(())
    }
    /// Vector header: element count, plus the "narrow elements" flag some lists carry.
    fn vec_header(&mut self) -> Res<(usize, bool)> {
        let mut n = self.u32()?;
        let mut alt = false;
        if n & 0x8000_0000 != 0 {
            n ^= 0x8000_0000;
            alt = true;
            self.u8()?; // parameter byte
        }
        if n as usize > self.d.len() {
            return Err(format!("implausible vector length {} at {}", n, self.o));
        }
        Ok((n as usize, alt))
    }
    fn string(&mut self) -> Res<String> {
        let l = self.u8()? as usize;
        self.need(l)?;
        let s = String::from_utf8_lossy(&self.d[self.o..self.o + l]).to_string();
        self.o += l;
        Ok(s)
    }
}

#[derive(Clone, Debug)]
pub struct Surface {
    pub winding_start: usize,
    pub winding_count: usize,
    pub plane: usize,
    pub flipped: bool,
    pub texture: usize,
    pub texgen: usize,
    pub flags: u8,
}

#[derive(Clone, Debug)]
pub struct Interior {
    pub version: u32,
    pub detail_level: u32,
    pub bounds: (V3, V3),
    pub normals: Vec<V3>,
    /// (normal index, distance)
    pub planes: Vec<(usize, f32)>,
    pub points: Vec<V3>,
    /// u and v generating planes: coordinate = n . p + d
    pub texgens: Vec<([f32; 4], [f32; 4])>,
    pub materials: Vec<String>,
    pub windings: Vec<u32>,
    pub surfaces: Vec<Surface>,
}

pub struct Dif {
    pub interiors: Vec<Interior>,
}

fn read_interior(r: &mut R, tgea_surfaces: bool) -> Res<Interior> {
    let version = r.u32()?;
    if version > 14 {
        return Err(format!("unsupported interior version {}", version));
    }
    let detail_level = r.u32()?;
    let _min_pixels = r.u32()?;
    let bmin = r.v3()?;
    let bmax = r.v3()?;
    r.skip(16)?; // bounding sphere
    r.u8()?; // has alarm state
    r.u32()?; // light state entries
    let (n, _) = r.vec_header()?;
    let mut normals = Vec::with_capacity(n);
    for _ in 0..n {
        normals.push(r.v3()?);
    }
    let (n, _) = r.vec_header()?;
    let mut planes = Vec::with_capacity(n);
    for _ in 0..n {
        let ni = r.u16()? as usize;
        let d = r.f32()?;
        planes.push((ni, d));
    }
    let (n, _) = r.vec_header()?;
    let mut points = Vec::with_capacity(n);
    for _ in 0..n {
        points.push(r.v3()?);
    }
    if version != 4 {
        let (n, _) = r.vec_header()?;
        r.skip(n)?; // point visibilities
    }
    let (n, _) = r.vec_header()?;
    let mut texgens = Vec::with_capacity(n);
    for _ in 0..n {
        let mut a = [0f32; 4];
        let mut b = [0f32; 4];
        for k in 0..4 {
            a[k] = r.f32()?;
        }
        for k in 0..4 {
            b[k] = r.f32()?;
        }
        texgens.push((a, b));
    }
    let (n, _) = r.vec_header()?; // BSP nodes
    let node = if version >= 14 { 2 + 4 + 4 } else { 2 + 2 + 2 };
    r.skip(n * node)?;
    let (n, _) = r.vec_header()?; // BSP solid leaves
    r.skip(n * 6)?;
    r.u8()?; // material list version
    let (n, _) = r.vec_header()?;
    let mut materials = Vec::with_capacity(n);
    for _ in 0..n {
        materials.push(r.string()?);
    }
    let (n, alt) = r.vec_header()?;
    let mut windings = Vec::with_capacity(n);
    for _ in 0..n {
        windings.push(if alt { r.u16()? as u32 } else { r.u32()? });
    }
    let (n, _) = r.vec_header()?; // winding indices (start, count)
    r.skip(n * 8)?;
    if version >= 12 {
        let (n, _) = r.vec_header()?; // edges
        r.skip(n * 16)?;
    }
    let (n, _) = r.vec_header()?; // zones
    r.skip(n * if version >= 12 { 2 + 2 + 4 + 4 + 4 + 4 } else { 2 + 2 + 4 + 4 })?;
    let (n, _) = r.vec_header()?; // zone surfaces (u16)
    r.skip(n * 2)?;
    if version >= 12 {
        let (n, _) = r.vec_header()?;
        r.skip(n * 4)?;
    }
    let (n, _) = r.vec_header()?; // zone portal lists (u16)
    r.skip(n * 2)?;
    let (n, _) = r.vec_header()?; // portals
    r.skip(n * 12)?;
    // surfaces
    let (n, _) = r.vec_header()?;
    let mut surfaces = Vec::with_capacity(n);
    for _ in 0..n {
        let winding_start = r.u32()? as usize;
        let winding_count = if version >= 13 { r.u32()? } else { r.u8()? as u32 } as usize;
        let mut plane = r.u16()? as usize;
        let flipped = plane & 0x8000 != 0;
        plane &= 0x7fff;
        let texture = r.u16()? as usize;
        let texgen = r.u32()? as usize;
        let flags = r.u8()?;
        r.u32()?; // fan mask
        r.skip(2 + 4 + 4)?; // light map: final word + two distances
        r.u16()?; // light count
        r.u32()?; // light state info start
        if version >= 13 {
            r.skip(16)?;
        } else {
            r.skip(4)?;
        }
        if tgea_surfaces {
            r.u8()?;
            if (2..=5).contains(&version) {
                r.u32()?;
            }
        }
        if winding_start + winding_count > windings.len() || plane >= planes.len() || texture >= materials.len().max(1) || texgen >= texgens.len().max(1) {
            return Err("surface index out of range".into());
        }
        surfaces.push(Surface { winding_start, winding_count, plane, flipped, texture, texgen, flags });
    }
    Ok(Interior { version, detail_level, bounds: (bmin, bmax), normals, planes, points, texgens, materials, windings, surfaces })
}

impl Dif {
    pub fn parse(d: &[u8]) -> Result<Dif, String> {
        let mut r = R { d, o: 0 };
        let v = r.u32()?;
        if v != 44 {
            return Err(format!("unsupported DIF version {}", v));
        }
        if r.u8()? != 0 {
            // preview bitmap: a PNG stream; skip to its end marker
            let end = [0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82];
            let pos = d[r.o..].windows(8).position(|w| w == end).ok_or("unterminated preview bitmap")?;
            r.o += pos + 8;
        }
        let (count, _) = r.vec_header()?;
        let start = r.o;
        let mut interiors = Vec::new();
        // only the first interior is decoded; the rest of the resource is not needed
        if count > 0 {
            let mut last = None;
            for tgea in [false, true] {
                r.o = start;
                match read_interior(&mut r, tgea) {
                    Ok(i) => {
                        last = Some(Ok(i));
                        break;
                    }
                    Err(e) => last = Some(Err(e)),
                }
            }
            interiors.push(last.unwrap()?);
        }
        Ok(Dif { interiors })
    }
}

impl Interior {
    /// Plane of a surface as (outward normal, distance) with flipping applied.
    pub fn surface_plane(&self, s: &Surface) -> (V3, f32) {
        let (ni, d) = self.planes[s.plane];
        let n = self.normals.get(ni).copied().unwrap_or(v3(0.0, 0.0, 1.0));
        if s.flipped {
            (-n, -d)
        } else {
            (n, d)
        }
    }

    /// Convex polygon of a surface: its distinct vertices ordered counter-clockwise around the normal.
    pub fn surface_polygon(&self, s: &Surface) -> Vec<usize> {
        let mut idx: Vec<usize> = Vec::new();
        for k in 0..s.winding_count {
            let p = self.windings[s.winding_start + k] as usize;
            if p < self.points.len() && !idx.contains(&p) {
                idx.push(p);
            }
        }
        if idx.len() < 3 {
            return idx;
        }
        let (n, _) = self.surface_plane(s);
        let c = idx.iter().fold(V3::ZERO, |a, &i| a + self.points[i]) * (1.0 / idx.len() as f32);
        let a = if n.x.abs() < 0.9 { v3(1.0, 0.0, 0.0) } else { v3(0.0, 1.0, 0.0) };
        let ux = n.cross(a).norm();
        let uy = n.cross(ux);
        idx.sort_by(|&p, &q| {
            let (dp, dq) = (self.points[p] - c, self.points[q] - c);
            let ap = dp.dot(uy).atan2(dp.dot(ux));
            let aq = dq.dot(uy).atan2(dq.dot(ux));
            ap.partial_cmp(&aq).unwrap_or(std::cmp::Ordering::Equal)
        });
        idx
    }

    /// Every surface as a triangle list (indices into `points`), with surface numbers.
    pub fn triangles(&self) -> Vec<([usize; 3], usize)> {
        let mut out = Vec::new();
        for (si, s) in self.surfaces.iter().enumerate() {
            let poly = self.surface_polygon(s);
            for k in 1..poly.len().saturating_sub(1) {
                out.push(([poly[0], poly[k], poly[k + 1]], si));
            }
        }
        out
    }
}
