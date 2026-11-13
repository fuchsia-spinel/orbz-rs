//! Byte encoding of the game protocol's messages (see [`crate::net`]): little-endian, strings length-prefixed.

pub struct Wr(pub Vec<u8>);

impl Wr {
    pub fn new(kind: u8) -> Wr {
        Wr(vec![kind])
    }
    pub fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    pub fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn i64(&mut self, v: i64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn str(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.0.extend_from_slice(s.as_bytes());
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

/// Reads what [`Wr`] wrote; every accessor returns `None` past the end, so a damaged or hostile message ends the parse.
pub struct Rd<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> Rd<'a> {
    pub fn new(d: &'a [u8]) -> Rd<'a> {
        Rd { d, p: 0 }
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.p.checked_add(n)?;
        let s = self.d.get(self.p..end)?;
        self.p = end;
        Some(s)
    }
    pub fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    pub fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    pub fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub fn i64(&mut self) -> Option<i64> {
        self.take(8).map(|b| i64::from_le_bytes(b.try_into().unwrap()))
    }
    pub fn f32(&mut self) -> Option<f32> {
        self.take(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub fn str(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        if n > (1 << 22) {
            return None;
        }
        self.take(n).map(|b| String::from_utf8_lossy(b).into_owned())
    }
    pub fn remaining(&self) -> usize {
        self.d.len() - self.p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_truncation() {
        let mut w = Wr::new(7);
        w.u16(513);
        w.u32(0xdead_beef);
        w.f32(-1.5);
        w.i64(-42);
        w.str("héllo");
        let mut r = Rd::new(&w.0);
        assert_eq!(r.u8(), Some(7));
        assert_eq!((r.u16(), r.u32(), r.f32(), r.i64()), (Some(513), Some(0xdead_beef), Some(-1.5), Some(-42)));
        assert_eq!(r.str().as_deref(), Some("héllo"));
        assert_eq!(r.remaining(), 0);
        assert_eq!(r.u8(), None);
        for cut in 0..w.0.len() {
            let mut r = Rd::new(&w.0[..cut]);
            let _ = (r.u8(), r.u16(), r.u32(), r.f32(), r.i64(), r.str());
        }
        // a length that points past the end, or is absurd
        assert_eq!(Rd::new(&[255, 255, 255, 255, 1]).str(), None);
        assert_eq!(Rd::new(&[10, 0, 0, 0, 1]).str(), None);
    }
}
