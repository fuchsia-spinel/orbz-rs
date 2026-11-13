//! Standard primitives in plain `std` Rust, for the game's network transport: ChaCha20-Poly1305 (RFC 8439), X25519
//! (RFC 7748), HMAC-SHA256 / HKDF (RFC 2104 / 5869).
//!
//! They exist so the transport can be built and tested without downloading crates. Every function is checked against
//! `pyca/cryptography` on fixed and random vectors (`tests/prim_vectors.txt`, made by `tests/make_vectors.py`). They are
//! not audited and make only basic efforts to run in constant time (no secret-dependent branches or table lookups in
//! ChaCha20, Poly1305 or the X25519 ladder); if you prefer audited crates, `chacha20poly1305` and `x25519-dalek` offer the
//! same interfaces and can replace this module without touching the protocol built on it.

use crate::sha256::Sha256;

// ------------------------------------------------------------------------------------------------------ randomness
/// Fills `buf` from the operating system's generator. Panics only when the OS offers none (it does not happen on
/// Linux, macOS or Windows).
pub fn random_bytes(buf: &mut [u8]) {
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        extern "system" {
            fn BCryptGenRandom(h: *mut std::ffi::c_void, buf: *mut u8, len: u32, flags: u32) -> i32;
        }
        // BCRYPT_USE_SYSTEM_PREFERRED_RNG = 2
        let st = unsafe { BCryptGenRandom(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32, 2) };
        assert!(st >= 0, "BCryptGenRandom failed");
    }
    #[cfg(not(windows))]
    {
        use std::io::Read;
        std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(buf)).expect("no operating system random source");
    }
}

pub fn random_array<const N: usize>() -> [u8; N] {
    let mut a = [0u8; N];
    random_bytes(&mut a);
    a
}

/// Equality that does not stop at the first difference.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut d = 0u8;
    for (x, y) in a.iter().zip(b) {
        d |= x ^ y;
    }
    d == 0
}

// ------------------------------------------------------------------------------------------------------ ChaCha20
#[inline(always)]
fn qr(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(7);
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

pub fn chacha20_block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let mut s = [0u32; 16];
    s[0] = 0x6170_7865;
    s[1] = 0x3320_646e;
    s[2] = 0x7962_2d32;
    s[3] = 0x6b20_6574;
    for i in 0..8 {
        s[4 + i] = le32(&key[i * 4..]);
    }
    s[12] = counter;
    for i in 0..3 {
        s[13 + i] = le32(&nonce[i * 4..]);
    }
    let init = s;
    for _ in 0..10 {
        qr(&mut s, 0, 4, 8, 12);
        qr(&mut s, 1, 5, 9, 13);
        qr(&mut s, 2, 6, 10, 14);
        qr(&mut s, 3, 7, 11, 15);
        qr(&mut s, 0, 5, 10, 15);
        qr(&mut s, 1, 6, 11, 12);
        qr(&mut s, 2, 7, 8, 13);
        qr(&mut s, 3, 4, 9, 14);
    }
    let mut out = [0u8; 64];
    for i in 0..16 {
        out[i * 4..i * 4 + 4].copy_from_slice(&s[i].wrapping_add(init[i]).to_le_bytes());
    }
    out
}

/// XORs the key stream starting at block `counter` into `data`.
pub fn chacha20_xor(key: &[u8; 32], counter: u32, nonce: &[u8; 12], data: &mut [u8]) {
    let mut ctr = counter;
    for chunk in data.chunks_mut(64) {
        let ks = chacha20_block(key, ctr, nonce);
        for (d, k) in chunk.iter_mut().zip(ks.iter()) {
            *d ^= k;
        }
        ctr = ctr.wrapping_add(1);
    }
}

// ------------------------------------------------------------------------------------------------------ Poly1305
pub struct Poly1305 {
    r: [u32; 5],
    h: [u32; 5],
    pad: [u32; 4],
    buf: [u8; 16],
    n: usize,
}

impl Poly1305 {
    pub fn new(key: &[u8; 32]) -> Poly1305 {
        let r = [
            le32(&key[0..]) & 0x3ff_ffff,
            (le32(&key[3..]) >> 2) & 0x3ff_ff03,
            (le32(&key[6..]) >> 4) & 0x3ff_c0ff,
            (le32(&key[9..]) >> 6) & 0x3f0_3fff,
            (le32(&key[12..]) >> 8) & 0x00f_ffff,
        ];
        let pad = [le32(&key[16..]), le32(&key[20..]), le32(&key[24..]), le32(&key[28..])];
        Poly1305 { r, h: [0; 5], pad, buf: [0; 16], n: 0 }
    }

    fn block(&mut self, m: &[u8], hibit: u32) {
        let [r0, r1, r2, r3, r4] = self.r;
        let (s1, s2, s3, s4) = (r1 * 5, r2 * 5, r3 * 5, r4 * 5);
        let mut h = self.h;
        h[0] += le32(&m[0..]) & 0x3ff_ffff;
        h[1] += (le32(&m[3..]) >> 2) & 0x3ff_ffff;
        h[2] += (le32(&m[6..]) >> 4) & 0x3ff_ffff;
        h[3] += (le32(&m[9..]) >> 6) & 0x3ff_ffff;
        h[4] += (le32(&m[12..]) >> 8) | hibit;
        let m64 = |a: u32, b: u32| a as u64 * b as u64;
        let d0 = m64(h[0], r0) + m64(h[1], s4) + m64(h[2], s3) + m64(h[3], s2) + m64(h[4], s1);
        let mut d1 = m64(h[0], r1) + m64(h[1], r0) + m64(h[2], s4) + m64(h[3], s3) + m64(h[4], s2);
        let mut d2 = m64(h[0], r2) + m64(h[1], r1) + m64(h[2], r0) + m64(h[3], s4) + m64(h[4], s3);
        let mut d3 = m64(h[0], r3) + m64(h[1], r2) + m64(h[2], r1) + m64(h[3], r0) + m64(h[4], s4);
        let mut d4 = m64(h[0], r4) + m64(h[1], r3) + m64(h[2], r2) + m64(h[3], r1) + m64(h[4], r0);
        let mut c = (d0 >> 26) as u32;
        h[0] = d0 as u32 & 0x3ff_ffff;
        d1 += c as u64;
        c = (d1 >> 26) as u32;
        h[1] = d1 as u32 & 0x3ff_ffff;
        d2 += c as u64;
        c = (d2 >> 26) as u32;
        h[2] = d2 as u32 & 0x3ff_ffff;
        d3 += c as u64;
        c = (d3 >> 26) as u32;
        h[3] = d3 as u32 & 0x3ff_ffff;
        d4 += c as u64;
        c = (d4 >> 26) as u32;
        h[4] = d4 as u32 & 0x3ff_ffff;
        h[0] += c * 5;
        c = h[0] >> 26;
        h[0] &= 0x3ff_ffff;
        h[1] += c;
        self.h = h;
    }

    pub fn update(&mut self, mut data: &[u8]) {
        if self.n > 0 {
            let take = (16 - self.n).min(data.len());
            self.buf[self.n..self.n + take].copy_from_slice(&data[..take]);
            self.n += take;
            data = &data[take..];
            if self.n < 16 {
                return;
            }
            let b = self.buf;
            self.block(&b, 1 << 24);
            self.n = 0;
        }
        while data.len() >= 16 {
            self.block(&data[..16], 1 << 24);
            data = &data[16..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.n = data.len();
        }
    }

    pub fn finalize(mut self) -> [u8; 16] {
        if self.n > 0 {
            let mut b = [0u8; 16];
            b[..self.n].copy_from_slice(&self.buf[..self.n]);
            b[self.n] = 1;
            self.block(&b, 0);
        }
        let mut h = self.h;
        let mut c = h[1] >> 26;
        h[1] &= 0x3ff_ffff;
        h[2] += c;
        c = h[2] >> 26;
        h[2] &= 0x3ff_ffff;
        h[3] += c;
        c = h[3] >> 26;
        h[3] &= 0x3ff_ffff;
        h[4] += c;
        c = h[4] >> 26;
        h[4] &= 0x3ff_ffff;
        h[0] += c * 5;
        c = h[0] >> 26;
        h[0] &= 0x3ff_ffff;
        h[1] += c;
        // h + 5 - 2^130: pick it when h >= p
        let mut g = [0u32; 5];
        g[0] = h[0] + 5;
        c = g[0] >> 26;
        g[0] &= 0x3ff_ffff;
        for i in 1..4 {
            g[i] = h[i] + c;
            c = g[i] >> 26;
            g[i] &= 0x3ff_ffff;
        }
        g[4] = h[4].wrapping_add(c).wrapping_sub(1 << 26);
        let mask = (g[4] >> 31).wrapping_sub(1);
        for i in 0..5 {
            h[i] = (h[i] & !mask) | (g[i] & mask);
        }
        let h0 = h[0] | (h[1] << 26);
        let h1 = (h[1] >> 6) | (h[2] << 20);
        let h2 = (h[2] >> 12) | (h[3] << 14);
        let h3 = (h[3] >> 18) | (h[4] << 8);
        let mut f = h0 as u64 + self.pad[0] as u64;
        let o0 = f as u32;
        f = h1 as u64 + self.pad[1] as u64 + (f >> 32);
        let o1 = f as u32;
        f = h2 as u64 + self.pad[2] as u64 + (f >> 32);
        let o2 = f as u32;
        f = h3 as u64 + self.pad[3] as u64 + (f >> 32);
        let o3 = f as u32;
        let mut out = [0u8; 16];
        out[0..4].copy_from_slice(&o0.to_le_bytes());
        out[4..8].copy_from_slice(&o1.to_le_bytes());
        out[8..12].copy_from_slice(&o2.to_le_bytes());
        out[12..16].copy_from_slice(&o3.to_le_bytes());
        out
    }
}

pub fn poly1305(key: &[u8; 32], msg: &[u8]) -> [u8; 16] {
    let mut p = Poly1305::new(key);
    p.update(msg);
    p.finalize()
}

// ------------------------------------------------------------------------------------------------------ AEAD
fn aead_tag(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], ct: &[u8]) -> [u8; 16] {
    let block0 = chacha20_block(key, 0, nonce);
    let mut pk = [0u8; 32];
    pk.copy_from_slice(&block0[..32]);
    let mut p = Poly1305::new(&pk);
    let zeros = [0u8; 16];
    p.update(aad);
    p.update(&zeros[..(16 - aad.len() % 16) % 16]);
    p.update(ct);
    p.update(&zeros[..(16 - ct.len() % 16) % 16]);
    p.update(&(aad.len() as u64).to_le_bytes());
    p.update(&(ct.len() as u64).to_le_bytes());
    p.finalize()
}

pub const TAG_LEN: usize = 16;

/// ChaCha20-Poly1305 (RFC 8439): `ciphertext || tag`.
pub fn aead_seal(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
    let mut out = plaintext.to_vec();
    chacha20_xor(key, 1, nonce, &mut out);
    let tag = aead_tag(key, nonce, aad, &out);
    out.extend_from_slice(&tag);
    out
}

/// `None` when the tag does not match (wrong key, nonce, aad or tampered data).
pub fn aead_open(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < TAG_LEN {
        return None;
    }
    let (ct, tag) = sealed.split_at(sealed.len() - TAG_LEN);
    if !ct_eq(&aead_tag(key, nonce, aad, ct), tag) {
        return None;
    }
    let mut out = ct.to_vec();
    chacha20_xor(key, 1, nonce, &mut out);
    Some(out)
}

// ------------------------------------------------------------------------------------------------------ HMAC / HKDF
pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&crate::sha256::sha256(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let mut inner = Sha256::new();
    inner.update(&ipad);
    inner.update(msg);
    let ih = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(&opad);
    outer.update(&ih);
    outer.finalize()
}

/// HKDF-Extract then -Expand (RFC 5869) to `len` bytes (at most 255 * 32).
pub fn hkdf_sha256(salt: &[u8], ikm: &[u8], info: &[u8], len: usize) -> Vec<u8> {
    assert!(len <= 255 * 32);
    let prk = hmac_sha256(salt, ikm);
    let mut out = Vec::with_capacity(len);
    let mut t: Vec<u8> = Vec::new();
    let mut i = 1u8;
    while out.len() < len {
        let mut m = t.clone();
        m.extend_from_slice(info);
        m.push(i);
        t = hmac_sha256(&prk, &m).to_vec();
        out.extend_from_slice(&t);
        i += 1;
    }
    out.truncate(len);
    out
}

// ------------------------------------------------------------------------------------------------------ X25519
type Fe = [u64; 5];
const M51: u64 = (1 << 51) - 1;

fn fe_carry(h: Fe) -> Fe {
    let mut h = h;
    let mut c = h[0] >> 51;
    h[0] &= M51;
    h[1] += c;
    c = h[1] >> 51;
    h[1] &= M51;
    h[2] += c;
    c = h[2] >> 51;
    h[2] &= M51;
    h[3] += c;
    c = h[3] >> 51;
    h[3] &= M51;
    h[4] += c;
    c = h[4] >> 51;
    h[4] &= M51;
    h[0] += c * 19;
    c = h[0] >> 51;
    h[0] &= M51;
    h[1] += c;
    h
}

fn fe_add(a: &Fe, b: &Fe) -> Fe {
    fe_carry([a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3], a[4] + b[4]])
}

fn fe_sub(a: &Fe, b: &Fe) -> Fe {
    // a + 2p - b, limbs stay positive because b's limbs are < 2^52 - 38 after carrying
    fe_carry([
        a[0] + 0xf_ffff_ffff_ffda - b[0],
        a[1] + 0xf_ffff_ffff_fffe - b[1],
        a[2] + 0xf_ffff_ffff_fffe - b[2],
        a[3] + 0xf_ffff_ffff_fffe - b[3],
        a[4] + 0xf_ffff_ffff_fffe - b[4],
    ])
}

fn fe_mul(a: &Fe, b: &Fe) -> Fe {
    let m = |x: u64, y: u64| x as u128 * y as u128;
    let (b0, b1, b2, b3, b4) = (b[0], b[1], b[2], b[3], b[4]);
    let (b1_19, b2_19, b3_19, b4_19) = (b1 * 19, b2 * 19, b3 * 19, b4 * 19);
    let t0 = m(a[0], b0) + m(a[1], b4_19) + m(a[2], b3_19) + m(a[3], b2_19) + m(a[4], b1_19);
    let t1 = m(a[0], b1) + m(a[1], b0) + m(a[2], b4_19) + m(a[3], b3_19) + m(a[4], b2_19);
    let t2 = m(a[0], b2) + m(a[1], b1) + m(a[2], b0) + m(a[3], b4_19) + m(a[4], b3_19);
    let t3 = m(a[0], b3) + m(a[1], b2) + m(a[2], b1) + m(a[3], b0) + m(a[4], b4_19);
    let t4 = m(a[0], b4) + m(a[1], b3) + m(a[2], b2) + m(a[3], b1) + m(a[4], b0);
    let mut r = [0u64; 5];
    let mut c = t0 >> 51;
    r[0] = (t0 as u64) & M51;
    let t1 = t1 + c;
    c = t1 >> 51;
    r[1] = (t1 as u64) & M51;
    let t2 = t2 + c;
    c = t2 >> 51;
    r[2] = (t2 as u64) & M51;
    let t3 = t3 + c;
    c = t3 >> 51;
    r[3] = (t3 as u64) & M51;
    let t4 = t4 + c;
    c = t4 >> 51;
    r[4] = (t4 as u64) & M51;
    r[0] += (c as u64) * 19;
    let c0 = r[0] >> 51;
    r[0] &= M51;
    r[1] += c0;
    r
}

fn fe_sq(a: &Fe) -> Fe {
    fe_mul(a, a)
}

fn fe_mul_small(a: &Fe, k: u64) -> Fe {
    let mut t = [0u128; 5];
    for i in 0..5 {
        t[i] = a[i] as u128 * k as u128;
    }
    let mut r = [0u64; 5];
    let mut c = 0u128;
    for i in 0..5 {
        let v = t[i] + c;
        r[i] = (v as u64) & M51;
        c = v >> 51;
    }
    r[0] += (c as u64) * 19;
    fe_carry(r)
}

fn fe_cswap(swap: u64, a: &mut Fe, b: &mut Fe) {
    let mask = 0u64.wrapping_sub(swap);
    for i in 0..5 {
        let x = mask & (a[i] ^ b[i]);
        a[i] ^= x;
        b[i] ^= x;
    }
}

fn fe_from_bytes(b: &[u8; 32]) -> Fe {
    let le64 = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
    [le64(0) & M51, (le64(6) >> 3) & M51, (le64(12) >> 6) & M51, (le64(19) >> 1) & M51, (le64(24) >> 12) & M51]
}

fn fe_to_bytes(h: &Fe) -> [u8; 32] {
    let mut h = fe_carry(fe_carry(*h));
    // subtract p once if h >= p
    let mut q = (h[0] + 19) >> 51;
    q = (h[1] + q) >> 51;
    q = (h[2] + q) >> 51;
    q = (h[3] + q) >> 51;
    q = (h[4] + q) >> 51;
    h[0] += 19 * q;
    let mut c = h[0] >> 51;
    h[0] &= M51;
    h[1] += c;
    c = h[1] >> 51;
    h[1] &= M51;
    h[2] += c;
    c = h[2] >> 51;
    h[2] &= M51;
    h[3] += c;
    c = h[3] >> 51;
    h[3] &= M51;
    h[4] += c;
    h[4] &= M51;
    let mut out = [0u8; 32];
    let w0 = h[0] | (h[1] << 51);
    let w1 = (h[1] >> 13) | (h[2] << 38);
    let w2 = (h[2] >> 26) | (h[3] << 25);
    let w3 = (h[3] >> 39) | (h[4] << 12);
    out[0..8].copy_from_slice(&w0.to_le_bytes());
    out[8..16].copy_from_slice(&w1.to_le_bytes());
    out[16..24].copy_from_slice(&w2.to_le_bytes());
    out[24..32].copy_from_slice(&w3.to_le_bytes());
    out
}

fn fe_invert(z: &Fe) -> Fe {
    let sqn = |x: &Fe, n: usize| {
        let mut r = *x;
        for _ in 0..n {
            r = fe_sq(&r);
        }
        r
    };
    let t0 = fe_sq(z); // 2
    let t1 = sqn(&t0, 2); // 8
    let t1 = fe_mul(z, &t1); // 9
    let t0 = fe_mul(&t0, &t1); // 11
    let t2 = fe_sq(&t0); // 22
    let t1 = fe_mul(&t1, &t2); // 2^5 - 1
    let t2 = sqn(&t1, 5);
    let t1 = fe_mul(&t2, &t1); // 2^10 - 1
    let t2 = sqn(&t1, 10);
    let t2 = fe_mul(&t2, &t1); // 2^20 - 1
    let t3 = sqn(&t2, 20);
    let t2 = fe_mul(&t3, &t2); // 2^40 - 1
    let t2 = sqn(&t2, 10);
    let t1 = fe_mul(&t2, &t1); // 2^50 - 1
    let t2 = sqn(&t1, 50);
    let t2 = fe_mul(&t2, &t1); // 2^100 - 1
    let t3 = sqn(&t2, 100);
    let t2 = fe_mul(&t3, &t2); // 2^200 - 1
    let t2 = sqn(&t2, 50);
    let t1 = fe_mul(&t2, &t1); // 2^250 - 1
    let t1 = sqn(&t1, 5);
    fe_mul(&t1, &t0) // 2^255 - 21
}

/// X25519 (RFC 7748): scalar multiplication of the u-coordinate `u` by `scalar`.
pub fn x25519(scalar: &[u8; 32], u: &[u8; 32]) -> [u8; 32] {
    let mut k = *scalar;
    k[0] &= 248;
    k[31] &= 127;
    k[31] |= 64;
    let x1 = fe_from_bytes(u);
    let mut x2: Fe = [1, 0, 0, 0, 0];
    let mut z2: Fe = [0; 5];
    let mut x3 = x1;
    let mut z3: Fe = [1, 0, 0, 0, 0];
    let mut swap = 0u64;
    for t in (0..255).rev() {
        let kt = ((k[t / 8] >> (t % 8)) & 1) as u64;
        swap ^= kt;
        fe_cswap(swap, &mut x2, &mut x3);
        fe_cswap(swap, &mut z2, &mut z3);
        swap = kt;
        let a = fe_add(&x2, &z2);
        let aa = fe_sq(&a);
        let b = fe_sub(&x2, &z2);
        let bb = fe_sq(&b);
        let e = fe_sub(&aa, &bb);
        let c = fe_add(&x3, &z3);
        let d = fe_sub(&x3, &z3);
        let da = fe_mul(&d, &a);
        let cb = fe_mul(&c, &b);
        x3 = fe_sq(&fe_add(&da, &cb));
        z3 = fe_mul(&x1, &fe_sq(&fe_sub(&da, &cb)));
        x2 = fe_mul(&aa, &bb);
        z2 = fe_mul(&e, &fe_add(&aa, &fe_mul_small(&e, 121665)));
    }
    fe_cswap(swap, &mut x2, &mut x3);
    fe_cswap(swap, &mut z2, &mut z3);
    fe_to_bytes(&fe_mul(&x2, &fe_invert(&z2)))
}

pub const X25519_BASE: [u8; 32] = {
    let mut b = [0u8; 32];
    b[0] = 9;
    b
};

/// A fresh key pair `(secret, public)`.
pub fn x25519_keypair() -> ([u8; 32], [u8; 32]) {
    let sk = random_array::<32>();
    let pk = x25519(&sk, &X25519_BASE);
    (sk, pk)
}

/// Shared secret; `None` when the peer's key is a low-order point (the result would be all zeros).
pub fn x25519_dh(sk: &[u8; 32], peer_pk: &[u8; 32]) -> Option<[u8; 32]> {
    let s = x25519(sk, peer_pk);
    if ct_eq(&s, &[0u8; 32]) {
        None
    } else {
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        if s == "-" {
            return Vec::new();
        }
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
    }
    fn arr<const N: usize>(s: &str) -> [u8; N] {
        unhex(s).try_into().unwrap()
    }

    #[test]
    fn against_pyca_vectors() {
        let mut n = [0usize; 6];
        for line in include_str!("../tests/prim_vectors.txt").lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            match f[0] {
                "chacha" => {
                    // key nonce counter pt ct
                    let mut d = unhex(f[4]);
                    chacha20_xor(&arr(f[1]), f[3].parse().unwrap(), &arr(f[2]), &mut d);
                    assert_eq!(d, unhex(f[5]), "{}", line);
                    n[0] += 1;
                }
                "poly" => {
                    assert_eq!(poly1305(&arr(f[1]), &unhex(f[2])).to_vec(), unhex(f[3]), "{}", line);
                    n[1] += 1;
                }
                "aead" => {
                    let (k, no, aad, pt, sealed) = (arr::<32>(f[1]), arr::<12>(f[2]), unhex(f[3]), unhex(f[4]), unhex(f[5]));
                    assert_eq!(aead_seal(&k, &no, &aad, &pt), sealed, "{}", line);
                    assert_eq!(aead_open(&k, &no, &aad, &sealed).as_deref(), Some(&pt[..]));
                    n[2] += 1;
                }
                "x25519" => {
                    assert_eq!(x25519(&arr(f[1]), &arr(f[2])).to_vec(), unhex(f[3]), "{}", line);
                    n[3] += 1;
                }
                "hmac" => {
                    assert_eq!(hmac_sha256(&unhex(f[1]), &unhex(f[2])).to_vec(), unhex(f[3]), "{}", line);
                    n[4] += 1;
                }
                "hkdf" => {
                    assert_eq!(hkdf_sha256(&unhex(f[1]), &unhex(f[2]), &unhex(f[3]), f[4].parse().unwrap()), unhex(f[5]), "{}", line);
                    n[5] += 1;
                }
                _ => panic!("{}", line),
            }
        }
        assert!(n.iter().all(|&c| c >= 50), "{:?}", n);
    }

    #[test]
    fn rfc_vectors() {
        // RFC 8439 2.8.2
        let key: [u8; 32] = core::array::from_fn(|i| 0x80 + i as u8);
        let nonce = arr::<12>("070000004041424344454647");
        let aad = unhex("50515253c0c1c2c3c4c5c6c7");
        let pt = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
        let sealed = aead_seal(&key, &nonce, &aad, pt);
        assert_eq!(&sealed[sealed.len() - 16..], &unhex("1ae10b594f09e26a7e902ecbd0600691")[..]);
        // RFC 7748 6.1
        let a = arr::<32>("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
        let b = arr::<32>("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
        let pa = x25519(&a, &X25519_BASE);
        assert_eq!(pa.to_vec(), unhex("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a"));
        let shared = x25519(&b, &pa);
        assert_eq!(shared.to_vec(), unhex("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742"));
        // RFC 4231 test case 2
        assert_eq!(hmac_sha256(b"Jefe", b"what do ya want for nothing?").to_vec(), unhex("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"));
    }

    #[test]
    fn tampering_is_detected() {
        let k = [7u8; 32];
        let n = [1u8; 12];
        let mut s = aead_seal(&k, &n, b"hdr", b"hello world");
        assert_eq!(aead_open(&k, &n, b"hdr", &s).unwrap(), b"hello world");
        assert!(aead_open(&k, &n, b"hdX", &s).is_none());
        assert!(aead_open(&k, &[2u8; 12], b"hdr", &s).is_none());
        s[0] ^= 1;
        assert!(aead_open(&k, &n, b"hdr", &s).is_none());
        assert!(aead_open(&k, &n, b"hdr", &s[..10]).is_none());
    }

    #[test]
    fn key_exchange_agrees_and_rejects_low_order_points() {
        let (sa, pa) = x25519_keypair();
        let (sb, pb) = x25519_keypair();
        assert_eq!(x25519_dh(&sa, &pb), x25519_dh(&sb, &pa));
        assert!(x25519_dh(&sa, &[0u8; 32]).is_none());
        let mut one = [0u8; 32];
        one[0] = 1;
        assert!(x25519_dh(&sa, &one).is_none());
    }
}
