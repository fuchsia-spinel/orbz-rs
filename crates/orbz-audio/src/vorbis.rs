//! An Ogg Vorbis I decoder (floor type 1, residue types 0-2), written from the Vorbis I specification.
//! Decodes a whole file to interleaved 16-bit samples.

use std::f32::consts::PI;

/// A decoded sound.
pub struct Pcm {
    pub channels: usize,
    pub rate: u32,
    /// interleaved, `channels` samples per frame
    pub samples: Vec<i16>,
}

impl Pcm {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }
}

type R<T> = Result<T, String>;

// ---------------------------------------------------------------------------------------------------------
// Ogg container

/// Splits an Ogg stream into packets; also returns the granule position of the last page.
fn ogg_packets(data: &[u8]) -> R<(Vec<Vec<u8>>, i64)> {
    let mut packets = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    let mut pos = 0;
    let mut last_granule = -1i64;
    while pos + 27 <= data.len() {
        if &data[pos..pos + 4] != b"OggS" {
            // resynchronize on the next capture pattern
            match data[pos + 1..].windows(4).position(|w| w == b"OggS") {
                Some(p) => {
                    pos += p + 1;
                    continue;
                }
                None => break,
            }
        }
        let granule = i64::from_le_bytes(data[pos + 6..pos + 14].try_into().unwrap());
        let nseg = data[pos + 26] as usize;
        if pos + 27 + nseg > data.len() {
            break;
        }
        let table = &data[pos + 27..pos + 27 + nseg];
        let mut p = pos + 27 + nseg;
        for &l in table {
            let l = l as usize;
            if p + l > data.len() {
                return Err("truncated Ogg page".into());
            }
            cur.extend_from_slice(&data[p..p + l]);
            p += l;
            if l < 255 {
                packets.push(std::mem::take(&mut cur));
            }
        }
        if granule >= 0 {
            last_granule = granule;
        }
        pos = p;
    }
    if !cur.is_empty() {
        packets.push(cur);
    }
    Ok((packets, last_granule))
}

// ---------------------------------------------------------------------------------------------------------
// Bit reader (least significant bit first)

struct Bits<'a> {
    d: &'a [u8],
    pos: usize, // in bits
    eof: bool,
}

impl<'a> Bits<'a> {
    fn new(d: &'a [u8]) -> Self {
        Bits { d, pos: 0, eof: false }
    }
    fn read(&mut self, n: u32) -> u32 {
        let mut v = 0u32;
        let mut got = 0;
        while got < n {
            let byte = self.pos >> 3;
            if byte >= self.d.len() {
                self.eof = true;
                return v;
            }
            let off = (self.pos & 7) as u32;
            let take = (8 - off).min(n - got);
            let bits = ((self.d[byte] >> off) as u32) & ((1u32 << take) - 1);
            v |= bits << got;
            got += take;
            self.pos += take as usize;
        }
        v
    }
    fn bit(&mut self) -> bool {
        self.read(1) == 1
    }
}

fn ilog(mut x: u32) -> u32 {
    let mut n = 0;
    while x > 0 {
        n += 1;
        x >>= 1;
    }
    n
}

// ---------------------------------------------------------------------------------------------------------
// Codebooks

struct Codebook {
    dim: usize,
    /// binary trie: `[child0, child1]`; a value >= 0 is a node index, a value < 0 is `-(entry + 1)`, `i32::MIN` is empty
    tree: Vec<[i32; 2]>,
    /// `entries * dim` values when the book has a lookup table
    vq: Vec<f32>,
    has_vq: bool,
}

fn float32_unpack(x: u32) -> f32 {
    let mant = (x & 0x1f_ffff) as f64;
    let sign = x & 0x8000_0000 != 0;
    let exp = ((x & 0x7fe0_0000) >> 21) as i32;
    let v = mant * 2f64.powi(exp - 788);
    (if sign { -v } else { v }) as f32
}

fn lookup1_values(entries: u32, dim: u32) -> u32 {
    let mut r = (entries as f64).powf(1.0 / dim as f64).floor() as u32;
    // fix rounding of the floating point root
    while (r as u64 + 1).pow(dim) <= entries as u64 {
        r += 1;
    }
    while r > 0 && (r as u64).pow(dim) > entries as u64 {
        r -= 1;
    }
    r
}

impl Codebook {
    fn parse(b: &mut Bits) -> R<Codebook> {
        if b.read(24) != 0x564342 {
            return Err("bad codebook sync".into());
        }
        let dim = b.read(16) as usize;
        let entries = b.read(24) as usize;
        let mut lens = vec![0u8; entries]; // 0 = unused
        if b.bit() {
            let mut cur = b.read(5) + 1;
            let mut i = 0usize;
            while i < entries {
                let n = b.read(ilog((entries - i) as u32)) as usize;
                if i + n > entries {
                    return Err("bad ordered codebook".into());
                }
                for l in &mut lens[i..i + n] {
                    *l = cur as u8;
                }
                i += n;
                cur += 1;
                if cur > 32 {
                    break;
                }
            }
        } else {
            let sparse = b.bit();
            for l in lens.iter_mut() {
                if sparse {
                    if b.bit() {
                        *l = (b.read(5) + 1) as u8;
                    }
                } else {
                    *l = (b.read(5) + 1) as u8;
                }
            }
        }
                // codeword assignment: each used entry takes the lowest free codeword of its length
        let mut tree: Vec<[i32; 2]> = vec![[i32::MIN; 2]];
        fn insert(tree: &mut Vec<[i32; 2]>, node: usize, depth: u8, len: u8, entry: i32) -> bool {
            for side in 0..2 {
                let c = tree[node][side];
                if depth + 1 == len {
                    if c == i32::MIN {
                        tree[node][side] = -(entry + 1);
                        return true;
                    }
                } else if c == i32::MIN {
                    tree.push([i32::MIN; 2]);
                    let n = tree.len() as i32 - 1;
                    tree[node][side] = n;
                    if insert(tree, n as usize, depth + 1, len, entry) {
                        return true;
                    }
                } else if c >= 0 && insert(tree, c as usize, depth + 1, len, entry) {
                    return true;
                }
            }
            false
        }
        for (e, &l) in lens.iter().enumerate() {
            if l == 0 {
                continue;
            }
            if !insert(&mut tree, 0, 0, l, e as i32) {
                return Err("overspecified codebook".into());
            }
        }
        let ltype = b.read(4);
        let mut vq = Vec::new();
        let mut has_vq = false;
        if ltype == 1 || ltype == 2 {
            let min = float32_unpack(b.read(32));
            let delta = float32_unpack(b.read(32));
            let vbits = b.read(4) + 1;
            let seq = b.bit();
            let nvals = if ltype == 1 { lookup1_values(entries as u32, dim as u32) as usize } else { entries * dim };
            let mut mult = Vec::with_capacity(nvals);
            for _ in 0..nvals {
                mult.push(b.read(vbits) as f32);
            }
            vq = vec![0f32; entries * dim];
            for e in 0..entries {
                let mut last = 0f32;
                let mut div = 1usize;
                for i in 0..dim {
                    let m = if ltype == 1 {
                        let idx = (e / div) % nvals.max(1);
                        div = div.saturating_mul(nvals.max(1));
                        mult[idx]
                    } else {
                        mult[e * dim + i]
                    };
                    let v = m * delta + min + last;
                    if seq {
                        last = v;
                    }
                    vq[e * dim + i] = v;
                }
            }
            has_vq = true;
        } else if ltype != 0 {
            return Err("bad codebook lookup type".into());
        }
                Ok(Codebook { dim, tree, vq, has_vq })
    }

    /// Reads one codeword; `None` when the packet ended or the code is not assigned.
    fn scalar(&self, b: &mut Bits) -> Option<usize> {
        let mut node = 0usize;
        loop {
            let c = self.tree[node][b.read(1) as usize];
            if b.eof {
                return None;
            }
            if c == i32::MIN {
                return None;
            }
            if c < 0 {
                return Some((-(c + 1)) as usize);
            }
            node = c as usize;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------
// Setup header structures

struct Floor1 {
    partition_class: Vec<usize>,
    class_dim: Vec<usize>,
    class_sub: Vec<u32>,
    class_master: Vec<usize>,
    class_books: Vec<Vec<i32>>,
    multiplier: u32,
    xs: Vec<u32>,
    /// indices of xs sorted by value
    order: Vec<usize>,
    low: Vec<usize>,
    high: Vec<usize>,
}

struct Residue {
    kind: u32,
    begin: usize,
    end: usize,
    psize: usize,
    classes: usize,
    classbook: usize,
    books: Vec<[i32; 8]>,
}

struct Mapping {
    submaps: usize,
    coupling: Vec<(usize, usize)>,
    mux: Vec<usize>,
    floor: Vec<usize>,
    residue: Vec<usize>,
}

struct Mode {
    long: bool,
    mapping: usize,
}

struct Setup {
    books: Vec<Codebook>,
    floors: Vec<Floor1>,
    residues: Vec<Residue>,
    mappings: Vec<Mapping>,
    modes: Vec<Mode>,
}

fn parse_setup(data: &[u8], channels: usize) -> R<Setup> {
    let mut b = Bits::new(data);
    if b.read(8) != 5 || (0..6).any(|i| b.read(8) as u8 != b"vorbis"[i]) {
        return Err("not a setup header".into());
    }
    let nb = b.read(8) as usize + 1;
    let mut books = Vec::new();
    for _ in 0..nb {
        books.push(Codebook::parse(&mut b)?);
    }
    let nt = b.read(6) + 1;
    for _ in 0..nt {
        b.read(16);
    }
    let nf = b.read(6) as usize + 1;
    let mut floors = Vec::new();
    for _ in 0..nf {
        if b.read(16) != 1 {
            return Err("only floor type 1 is supported".into());
        }
        let parts = b.read(5) as usize;
        let mut partition_class = Vec::new();
        let mut maxc = 0usize;
        for _ in 0..parts {
            let c = b.read(4) as usize;
            maxc = maxc.max(c);
            partition_class.push(c);
        }
        let mut class_dim = vec![0; maxc + 1];
        let mut class_sub = vec![0; maxc + 1];
        let mut class_master = vec![0; maxc + 1];
        let mut class_books = vec![Vec::new(); maxc + 1];
        for c in 0..=maxc {
            class_dim[c] = b.read(3) as usize + 1;
            class_sub[c] = b.read(2);
            if class_sub[c] > 0 {
                class_master[c] = b.read(8) as usize;
            }
            for _ in 0..(1u32 << class_sub[c]) {
                class_books[c].push(b.read(8) as i32 - 1);
            }
        }
        let multiplier = b.read(2) + 1;
        let rangebits = b.read(4);
        let mut xs = vec![0u32, 1 << rangebits];
        for &c in &partition_class {
            for _ in 0..class_dim[c] {
                xs.push(b.read(rangebits));
            }
        }
        let n = xs.len();
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|&i| xs[i]);
        let mut low = vec![0; n];
        let mut high = vec![0; n];
        for i in 2..n {
            let (mut lo, mut hi) = (0usize, 1usize);
            for j in 0..i {
                if xs[j] < xs[i] && xs[j] >= xs[lo] {
                    lo = j;
                }
                if xs[j] > xs[i] && xs[j] <= xs[hi] {
                    hi = j;
                }
            }
            low[i] = lo;
            high[i] = hi;
        }
                floors.push(Floor1 { partition_class, class_dim, class_sub, class_master, class_books, multiplier, xs, order, low, high });
    }
    let nr = b.read(6) as usize + 1;
    let mut residues = Vec::new();
    for _ in 0..nr {
        let kind = b.read(16);
        if kind > 2 {
            return Err("bad residue type".into());
        }
        let begin = b.read(24) as usize;
        let end = b.read(24) as usize;
        let psize = b.read(24) as usize + 1;
        let classes = b.read(6) as usize + 1;
        let classbook = b.read(8) as usize;
        let mut cascade = Vec::new();
        for _ in 0..classes {
            let low = b.read(3);
            let high = if b.bit() { b.read(5) } else { 0 };
            cascade.push(high << 3 | low);
        }
        let mut rb = Vec::new();
        for c in 0..classes {
            let mut a = [-1i32; 8];
            for (j, slot) in a.iter_mut().enumerate() {
                if cascade[c] & (1 << j) != 0 {
                    *slot = b.read(8) as i32;
                }
            }
            rb.push(a);
        }
        residues.push(Residue { kind, begin, end, psize, classes, classbook, books: rb });
    }
    let nm = b.read(6) as usize + 1;
    let mut mappings = Vec::new();
    for _ in 0..nm {
        if b.read(16) != 0 {
            return Err("bad mapping type".into());
        }
        let submaps = if b.bit() { b.read(4) as usize + 1 } else { 1 };
        let mut coupling = Vec::new();
        if b.bit() {
            let steps = b.read(8) as usize + 1;
            let bits = ilog(channels as u32 - 1);
            for _ in 0..steps {
                let m = b.read(bits) as usize;
                let a = b.read(bits) as usize;
                if m >= channels || a >= channels || m == a {
                    return Err("bad channel coupling".into());
                }
                coupling.push((m, a));
            }
        }
        if b.read(2) != 0 {
            return Err("bad mapping reserved bits".into());
        }
        let mut mux = vec![0usize; channels];
        if submaps > 1 {
            for m in mux.iter_mut() {
                *m = b.read(4) as usize;
            }
        }
        let (mut floor, mut residue) = (Vec::new(), Vec::new());
        for _ in 0..submaps {
            b.read(8);
            floor.push(b.read(8) as usize);
            residue.push(b.read(8) as usize);
        }
        mappings.push(Mapping { submaps, coupling, mux, floor, residue });
    }
    let nmo = b.read(6) as usize + 1;
    let mut modes = Vec::new();
    for _ in 0..nmo {
        let long = b.bit();
        b.read(16);
        b.read(16);
        let mapping = b.read(8) as usize;
        modes.push(Mode { long, mapping });
    }
    if b.eof {
        return Err("setup header too short".into());
    }
    for m in &mappings {
        for &f in &m.floor {
            if f >= floors.len() {
                return Err("bad floor number".into());
            }
        }
        for &r in &m.residue {
            if r >= residues.len() {
                return Err("bad residue number".into());
            }
        }
    }
    for m in &modes {
        if m.mapping >= mappings.len() {
            return Err("bad mapping number".into());
        }
    }
    Ok(Setup { books, floors, residues, mappings, modes })
}

// ---------------------------------------------------------------------------------------------------------
// Transform

struct Fft {
    n: usize,
    cos: Vec<f32>,
    sin: Vec<f32>,
    rev: Vec<u32>,
}

impl Fft {
    fn new(n: usize) -> Fft {
        let bits = n.trailing_zeros();
        let rev = (0..n as u32).map(|i| if bits == 0 { 0 } else { i.reverse_bits() >> (32 - bits) }).collect();
        let cos = (0..n / 2).map(|k| (-2.0 * PI * k as f32 / n as f32).cos()).collect();
        let sin = (0..n / 2).map(|k| (-2.0 * PI * k as f32 / n as f32).sin()).collect();
        Fft { n, cos, sin, rev }
    }
    fn run(&self, re: &mut [f32], im: &mut [f32]) {
        let n = self.n;
        for i in 0..n {
            let j = self.rev[i] as usize;
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            for start in (0..n).step_by(len) {
                for k in 0..half {
                    let (wr, wi) = (self.cos[k * step], self.sin[k * step]);
                    let (a, b) = (start + k, start + k + half);
                    let tr = re[b] * wr - im[b] * wi;
                    let ti = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            len <<= 1;
        }
    }
}

/// Inverse MDCT of one block size: `n/2` coefficients in, `n` samples out.
struct Imdct {
    n: usize,
    fft: Fft,
    tw_re: Vec<f32>,
    tw_im: Vec<f32>,
}

impl Imdct {
    fn new(n: usize) -> Imdct {
        let m = n / 2;
        let h = m / 2;
        let ang = |j: usize| -PI * (8 * j + 1) as f32 / (8 * m) as f32;
        let tw_re = (0..h).map(|j| ang(j).cos()).collect();
        let tw_im = (0..h).map(|j| ang(j).sin()).collect();
        Imdct { n, fft: Fft::new(h), tw_re, tw_im }
    }

    /// DCT-IV of `x` (length m) through an m/2-point complex FFT.
    fn dct4(&self, x: &[f32], out: &mut [f32]) {
        let m = self.n / 2;
        let h = m / 2;
        let mut re = vec![0f32; h];
        let mut im = vec![0f32; h];
        for j in 0..h {
            let (a, b) = (x[2 * j], x[m - 1 - 2 * j]);
            let (c, s) = (self.tw_re[j], self.tw_im[j]);
            re[j] = a * c - b * s;
            im[j] = a * s + b * c;
        }
        self.fft.run(&mut re, &mut im);
        for j in 0..h {
            let (c, s) = (self.tw_re[j], self.tw_im[j]);
            let ur = re[j] * c - im[j] * s;
            let ui = re[j] * s + im[j] * c;
            out[2 * j] = ur;
            out[m - 1 - 2 * j] = -ui;
        }
    }

    fn run(&self, coef: &[f32], out: &mut [f32]) {
        let m = self.n / 2;
        let mut t = vec![0f32; m];
        self.dct4(coef, &mut t);
        for (i, o) in out.iter_mut().enumerate().take(self.n) {
            let mm = i + m / 2;
            *o = if mm < m {
                t[mm]
            } else if mm < 2 * m {
                -t[2 * m - 1 - mm]
            } else {
                -t[mm - 2 * m]
            };
        }
    }
}

fn slope(len: usize) -> Vec<f32> {
    (0..len)
        .map(|i| {
            let s = (PI * (i as f32 + 0.5) / (2 * len) as f32).sin();
            (PI / 2.0 * s * s).sin()
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------------------
// Decoder

const DB_LEN: usize = 256;

fn inverse_db() -> Vec<f32> {
    // the specification's table is geometric from 1.0649863e-07 up to 1.0 (about 0.5457 dB per step)
    let r = (1.0f64 / 1.0649863e-07).powf(1.0 / 255.0);
    (0..DB_LEN).map(|i| (1.0 / r.powi(255 - i as i32)) as f32).collect()
}

struct Decoder {
    channels: usize,
    blocksize: [usize; 2],
    setup: Setup,
    imdct: [Imdct; 2],
    win_short: Vec<f32>,
    win_long: Vec<f32>,
    db: Vec<f32>,
    prev_n: usize,
    prev_right: Vec<Vec<f32>>,
}

impl Decoder {
    fn floor1(&self, b: &mut Bits, f: &Floor1, half: usize) -> Option<Vec<f32>> {
        if !b.bit() {
            return None;
        }
        let range = [256i32, 128, 86, 64][f.multiplier as usize - 1];
        let n = f.xs.len();
        let mut y = vec![0i32; n];
        y[0] = b.read(ilog(range as u32 - 1)) as i32;
        y[1] = b.read(ilog(range as u32 - 1)) as i32;
        let mut off = 2;
        for &c in &f.partition_class {
            let (dim, cbits) = (f.class_dim[c], f.class_sub[c]);
            let csub = (1u32 << cbits) - 1;
            let mut cval = 0u32;
            if cbits > 0 {
                cval = self.setup.books[f.class_master[c]].scalar(b)? as u32;
            }
            for j in 0..dim {
                let book = f.class_books[c][(cval & csub) as usize];
                cval >>= cbits;
                y[off + j] = if book >= 0 { self.setup.books[book as usize].scalar(b)? as i32 } else { 0 };
            }
            off += dim;
        }
                if b.eof {
            return None;
        }
        // amplitude value synthesis
        let mut fy = vec![0i32; n];
        let mut step2 = vec![false; n];
        step2[0] = true;
        step2[1] = true;
        fy[0] = y[0];
        fy[1] = y[1];
        for i in 2..n {
            let (lo, hi) = (f.low[i], f.high[i]);
            let predicted = render_point(f.xs[lo] as i32, fy[lo], f.xs[hi] as i32, fy[hi], f.xs[i] as i32);
            let val = y[i];
            let highroom = range - predicted;
            let lowroom = predicted;
            let room = if highroom < lowroom { highroom * 2 } else { lowroom * 2 };
            if val != 0 {
                step2[lo] = true;
                step2[hi] = true;
                step2[i] = true;
                fy[i] = if val >= room {
                    if highroom > lowroom {
                        val - lowroom + predicted
                    } else {
                        predicted - val + highroom - 1
                    }
                } else if val & 1 == 1 {
                    predicted - ((val + 1) >> 1)
                } else {
                    predicted + (val >> 1)
                };
            } else {
                step2[i] = false;
                fy[i] = predicted;
            }
        }
        let mut floor = vec![0i32; half];
        let mult = f.multiplier as i32;
        let (mut hx, mut hy) = (0i32, 0i32);
        let (mut lx, mut ly) = (0i32, fy[f.order[0]] * mult);
        for &i in f.order.iter().skip(1) {
            if step2[i] {
                hy = fy[i] * mult;
                hx = f.xs[i] as i32;
                render_line(lx, ly, hx, hy, &mut floor);
                lx = hx;
                ly = hy;
            }
        }
        if (hx as usize) < half {
            render_line(hx, hy, half as i32, hy, &mut floor);
        }
        Some(floor.iter().map(|&v| self.db[v.clamp(0, 255) as usize]).collect())
    }

    fn residue(&self, b: &mut Bits, r: &Residue, n_vec: usize, half: usize, skip: &[bool], out: &mut [Vec<f32>]) {
        // type 2 decodes all channels as one interleaved vector
        let kind = r.kind;
        let ch = if kind == 2 { 1 } else { n_vec };
        let size = if kind == 2 { half * n_vec } else { half };
        let end = r.end.min(size);
        let begin = r.begin.min(end);
        let book = &self.setup.books[r.classbook];
                let cw = book.dim.max(1);
        let nparts = (end - begin) / r.psize;
        if nparts == 0 {
            return;
        }
                let mut vecs: Vec<Vec<f32>> = (0..ch).map(|_| vec![0f32; size]).collect();
        let dnd: Vec<bool> = if kind == 2 { vec![skip.iter().all(|&s| s)] } else { skip.to_vec() };
        let mut classes = vec![vec![0usize; nparts + cw]; ch];
        // a packet that ends inside the residue simply carries no further refinement (the encoder cuts it there):
        // what has been decoded so far is kept and the rest stays zero
        'passes: for pass in 0..8 {
                        let mut p = 0;
            while p < nparts {
                if pass == 0 {
                    for c in 0..ch {
                        if dnd[c] {
                            continue;
                        }
                        let Some(mut temp) = book.scalar(b) else { break 'passes };
                        for i in (0..cw).rev() {
                            classes[c][p + i] = temp % r.classes;
                            temp /= r.classes;
                        }
                    }
                }
                let mut i = 0;
                while i < cw && p < nparts {
                    for c in 0..ch {
                        if dnd[c] {
                            continue;
                        }
                        let cls = classes[c][p];
                        let bn = r.books[cls][pass];
                        if bn < 0 {
                            continue;
                        }
                        let cb = &self.setup.books[bn as usize];
                                                if !cb.has_vq {
                            continue;
                        }
                        let off = begin + p * r.psize;
                        if kind == 0 {
                            let step = r.psize / cb.dim;
                            for k in 0..step {
                                let Some(e) = cb.scalar(b) else { break 'passes };
                                for j in 0..cb.dim {
                                    if let Some(v) = vecs[c].get_mut(off + k + j * step) {
                                        *v += cb.vq[e * cb.dim + j];
                                    }
                                }
                            }
                        } else {
                            let mut k = 0;
                            while k < r.psize {
                                let Some(e) = cb.scalar(b) else { break 'passes };
                                for j in 0..cb.dim {
                                    if let Some(v) = vecs[c].get_mut(off + k + j) {
                                        *v += cb.vq[e * cb.dim + j];
                                    }
                                }
                                k += cb.dim;
                            }
                        }
                    }
                    p += 1;
                    i += 1;
                }
            }
        }
                if kind == 2 {
            for c in 0..n_vec {
                for i in 0..half {
                    out[c][i] = vecs[0][i * n_vec + c];
                }
            }
        } else {
            for c in 0..n_vec {
                out[c][..half].copy_from_slice(&vecs[c][..half]);
            }
        }
    }

    /// Decodes one audio packet; returns the finished samples (per channel) it releases.
    fn packet(&mut self, data: &[u8]) -> R<Vec<Vec<f32>>> {
        let mut b = Bits::new(data);
        if b.bit() {
            return Err("not an audio packet".into());
        }
        let mode_bits = ilog(self.setup.modes.len() as u32 - 1);
        let mi = b.read(mode_bits) as usize;
        let mode = self.setup.modes.get(mi).ok_or("bad mode")?;
        let long = mode.long;
        let (prev_long, next_long) = if long { (b.bit(), b.bit()) } else { (false, false) };
        let n = self.blocksize[long as usize];
        let half = n / 2;
        let mapping = &self.setup.mappings[mode.mapping];
        let chn = self.channels;
        // floors
        let mut floors: Vec<Option<Vec<f32>>> = Vec::with_capacity(chn);
        for c in 0..chn {
            let fnum = mapping.floor[mapping.mux[c].min(mapping.submaps - 1)];
            floors.push(self.floor1(&mut b, &self.setup.floors[fnum], half));
        }
                let mut nonzero: Vec<bool> = floors.iter().map(|f| f.is_some()).collect();
        for &(m, a) in &mapping.coupling {
            if nonzero[m] || nonzero[a] {
                nonzero[m] = true;
                nonzero[a] = true;
            }
        }
        let mut spec: Vec<Vec<f32>> = (0..chn).map(|_| vec![0f32; half]).collect();
        for s in 0..mapping.submaps {
            let members: Vec<usize> = (0..chn).filter(|&c| mapping.mux[c] == s).collect();
            if members.is_empty() {
                continue;
            }
            let skip: Vec<bool> = members.iter().map(|&c| !nonzero[c]).collect();
            let mut outs: Vec<Vec<f32>> = (0..members.len()).map(|_| vec![0f32; half]).collect();
            let r = &self.setup.residues[mapping.residue[s]];
            self.residue(&mut b, r, members.len(), half, &skip, &mut outs);
            for (k, &c) in members.iter().enumerate() {
                spec[c] = std::mem::take(&mut outs[k]);
            }
        }
        // inverse channel coupling
        for &(m, a) in mapping.coupling.iter().rev() {
            for i in 0..half {
                let (mv, av) = (spec[m][i], spec[a][i]);
                let (nm, na) = if mv > 0.0 {
                    if av > 0.0 {
                        (mv, mv - av)
                    } else {
                        (mv + av, mv)
                    }
                } else if av > 0.0 {
                    (mv, mv + av)
                } else {
                    (mv - av, mv)
                };
                spec[m][i] = nm;
                spec[a][i] = na;
            }
        }
        // window shape
        let mut window = vec![1f32; n];
        let (bs0, bs1) = (self.blocksize[0], self.blocksize[1]);
        let _ = bs1;
        let left_long = long && prev_long;
        let right_long = long && next_long;
        if left_long || !long {
            let w = if long { &self.win_long } else { &self.win_short };
            window[..half].copy_from_slice(w);
        } else {
            let (lb, le) = (n / 4 - bs0 / 4, n / 4 + bs0 / 4);
            for i in 0..lb {
                window[i] = 0.0;
            }
            window[lb..le].copy_from_slice(&self.win_short);
        }
        if right_long || !long {
            let w = if long { &self.win_long } else { &self.win_short };
            for i in 0..half {
                window[half + i] = w[half - 1 - i];
            }
        } else {
            let (rb, re) = (n * 3 / 4 - bs0 / 4, n * 3 / 4 + bs0 / 4);
            for i in 0..half {
                if half + i >= re {
                    window[half + i] = 0.0;
                } else if half + i >= rb {
                    window[half + i] = self.win_short[bs0 / 2 - 1 - (half + i - rb)];
                }
            }
        }
        // transform
        let mut blocks: Vec<Vec<f32>> = Vec::with_capacity(chn);
        let im = &self.imdct[long as usize];
        for c in 0..chn {
            let mut out = vec![0f32; n];
            if let Some(f) = &floors[c] {
                for i in 0..half {
                    spec[c][i] *= f[i];
                }
            } else if !nonzero[c] {
                spec[c].iter_mut().for_each(|v| *v = 0.0);
            }
            im.run(&spec[c], &mut out);
            for i in 0..n {
                out[i] *= window[i];
            }
            blocks.push(out);
        }
        // overlap-add with the previous block
        let released = if self.prev_n == 0 {
            vec![Vec::new(); chn]
        } else {
            let (pn, start) = (self.prev_n as isize, self.prev_n as isize / 4 - n as isize / 4);
            let l = (self.prev_n / 4 + n / 4) as usize;
            let mut res = Vec::with_capacity(chn);
            for c in 0..chn {
                let mut o = vec![0f32; l];
                for (j, v) in o.iter_mut().enumerate() {
                    let j = j as isize;
                    let mut s = 0.0;
                    if j < pn / 2 {
                        s += self.prev_right[c][j as usize];
                    }
                    let wi = j - start;
                    if wi >= 0 && (wi as usize) < n {
                        s += blocks[c][wi as usize];
                    }
                    *v = s;
                }
                res.push(o);
            }
            res
        };
        self.prev_right = blocks.iter().map(|b| b[half..].to_vec()).collect();
        self.prev_n = n;
        Ok(released)
    }
}

fn render_point(x0: i32, y0: i32, x1: i32, y1: i32, x: i32) -> i32 {
    let dy = y1 - y0;
    let adx = x1 - x0;
    let ady = dy.abs();
    let err = ady * (x - x0);
    let off = err / adx;
    if dy < 0 {
        y0 - off
    } else {
        y0 + off
    }
}

fn render_line(x0: i32, y0: i32, x1: i32, y1: i32, floor: &mut [i32]) {
    let dy = y1 - y0;
    let adx = x1 - x0;
    if adx <= 0 {
        return;
    }
    let base = dy / adx;
    let mut ady = dy.abs() - base.abs() * adx;
    let sy = if dy < 0 { base - 1 } else { base + 1 };
    let mut y = y0;
    let mut err = 0;
    ady = ady.max(0);
    let mut x = x0;
    if (x as usize) < floor.len() {
        floor[x as usize] = y;
    }
    x += 1;
    while x < x1 {
        err += ady;
        if err >= adx {
            err -= adx;
            y += sy;
        } else {
            y += base;
        }
        if (x as usize) < floor.len() {
            floor[x as usize] = y;
        }
        x += 1;
    }
}

/// Decodes an Ogg Vorbis file.
pub fn decode(data: &[u8]) -> R<Pcm> {
    let (packets, granule) = ogg_packets(data)?;
    if packets.len() < 4 {
        return Err("not an Ogg Vorbis stream".into());
    }
    let id = &packets[0];
    if id.len() < 30 || id[0] != 1 || &id[1..7] != b"vorbis" {
        return Err("missing the Vorbis identification header".into());
    }
    let channels = id[11] as usize;
    let rate = u32::from_le_bytes(id[12..16].try_into().unwrap());
    let (b0, b1) = ((id[28] & 15) as u32, (id[28] >> 4) as u32);
    if channels == 0 || !(6..=13).contains(&b0) || !(6..=13).contains(&b1) || b0 > b1 {
        return Err("bad Vorbis identification header".into());
    }
    let blocksize = [1usize << b0, 1usize << b1];
    let setup = parse_setup(&packets[2], channels)?;
        let mut dec = Decoder {
        channels,
        blocksize,
        imdct: [Imdct::new(blocksize[0]), Imdct::new(blocksize[1])],
        win_short: slope(blocksize[0] / 2),
        win_long: slope(blocksize[1] / 2),
        db: inverse_db(),
        setup,
        prev_n: 0,
        prev_right: Vec::new(),
    };
    let mut pcm: Vec<f32> = Vec::new();
    for p in &packets[3..] {
        if p.is_empty() {
            continue;
        }
        match dec.packet(p) {
            Ok(rel) => {
                let l = rel[0].len();
                for i in 0..l {
                    for c in 0..channels {
                        pcm.push(rel[c][i]);
                    }
                }
            }
            Err(_) => continue,
        }
    }
    let mut frames = pcm.len() / channels;
    if granule >= 0 && (granule as usize) < frames {
        frames = granule as usize;
    }
    let samples = pcm[..frames * channels].iter().map(|&v| (v * 32767.0).round().clamp(-32768.0, 32767.0) as i16).collect();
    Ok(Pcm { channels, rate, samples })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imdct_matches_the_definition() {
        let n = 64;
        let im = Imdct::new(n);
        let coef: Vec<f32> = (0..n / 2).map(|i| ((i * 7 + 3) % 11) as f32 - 5.0).collect();
        let mut fast = vec![0f32; n];
        im.run(&coef, &mut fast);
        for (i, f) in fast.iter().enumerate() {
            let mut s = 0f64;
            for (k, c) in coef.iter().enumerate() {
                s += *c as f64 * (2.0 * std::f64::consts::PI / n as f64 * (i as f64 + 0.5 + n as f64 / 4.0) * (k as f64 + 0.5)).cos();
            }
            assert!((s - *f as f64).abs() < 1e-3, "sample {i}: {s} vs {f}");
        }
    }

    #[test]
    fn float_unpack_and_roots() {
        assert_eq!(lookup1_values(81, 4), 3);
        assert_eq!(lookup1_values(80, 4), 2);
        assert_eq!(lookup1_values(1000, 3), 10);
        // 1.0 = mantissa 2^20 * 2^(768 - 788)
        assert!((float32_unpack((1 << 20) | (768 << 21)) - 1.0).abs() < 1e-6);
    }
}
