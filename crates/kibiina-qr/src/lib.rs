//! Make a QR code (ISO/IEC 18004), for the pairing code and the keeper's link
//! line. It only draws. Reading is left to the camera side (ADR-0053).
//!
//! One error correction level, M (about 15 percent can be lost), which is what
//! a code shown on a screen and read by a cheap camera needs. Text made only of
//! the letters QR packs tightly (digits, capitals and a few marks) takes
//! the alphanumeric mode, anything else the byte mode.
//!
//! The Reed-Solomon code here is error correction, not cryptography: it hides
//! nothing and proves nothing. It is checked module for module against another
//! encoder and read back by two decoders (`check.py` beside this crate).

#![forbid(unsafe_code)]

/// Error correction codewords in each block, level M, by version.
const ECC_PER_BLOCK: [usize; 40] = [
    10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28,
    28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28,
];
/// Error correction blocks, level M, by version.
const BLOCKS: [usize; 40] = [
    1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25,
    26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49,
];
const ALNUM: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";

/// A finished code, without the light margin around it. A reader needs four
/// light modules on every side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Qr {
    size: usize,
    version: u8,
    dark: Vec<bool>,
}

impl Qr {
    /// Modules on one side.
    pub fn size(&self) -> usize {
        self.size
    }

    /// 1 to 40.
    pub fn version(&self) -> u8 {
        self.version
    }

    /// Is this module dark. Outside the code everything is light.
    pub fn dark(&self, x: usize, y: usize) -> bool {
        x < self.size && y < self.size && self.dark[y * self.size + x]
    }

    /// One string for each row, `1` dark and `0` light.
    pub fn rows(&self) -> Vec<String> {
        (0..self.size)
            .map(|y| {
                (0..self.size)
                    .map(|x| if self.dark(x, y) { '1' } else { '0' })
                    .collect()
            })
            .collect()
    }

    /// For a terminal: two rows of modules in each line of half blocks, with
    /// the margin, dark drawn as ink on a light ground whatever the terminal's
    /// own colours are.
    pub fn terminal(&self) -> String {
        const MARGIN: usize = 4;
        let side = self.size + 2 * MARGIN;
        let at =
            |x: usize, y: usize| x >= MARGIN && y >= MARGIN && self.dark(x - MARGIN, y - MARGIN);
        let mut out = String::new();
        for y in (0..side).step_by(2) {
            // Black ink on white, set for each line.
            out.push_str("\x1b[30;107m");
            for x in 0..side {
                let bottom = y + 1 < side && at(x, y + 1);
                out.push(match (at(x, y), bottom) {
                    (true, true) => '\u{2588}',
                    (true, false) => '\u{2580}',
                    (false, true) => '\u{2584}',
                    (false, false) => ' ',
                });
            }
            out.push_str("\x1b[0m\n");
        }
        out
    }
}

/// The smallest code that holds `text`. `None` when it is more than the
/// largest code takes (2,331 bytes).
pub fn encode(text: &str) -> Option<Qr> {
    let bytes = text.as_bytes();
    let alnum = !bytes.is_empty() && bytes.iter().all(|b| ALNUM.contains(b));
    let version = (1..=40u8).find(|v| bits_needed(bytes.len(), alnum, *v) <= data_len(*v) * 8)?;
    let data = codewords(bytes, alnum, version);
    let all = with_correction(&data, version);
    let mut canvas = Canvas::new(version);
    canvas.draw_fixed();
    canvas.draw_data(&all);
    // The mask that leaves the fewest shapes a reader can trip on.
    let best = (0..8u8).min_by_key(|m| {
        canvas.mask(*m);
        canvas.draw_format(*m);
        let score = canvas.penalty();
        canvas.mask(*m);
        score
    })?;
    canvas.mask(best);
    canvas.draw_format(best);
    Some(Qr {
        size: canvas.size,
        version,
        dark: canvas.dark,
    })
}

fn count_bits(alnum: bool, version: u8) -> usize {
    match (alnum, version) {
        (true, 1..=9) => 9,
        (true, 10..=26) => 11,
        (true, _) => 13,
        (false, 1..=9) => 8,
        (false, _) => 16,
    }
}

fn bits_needed(len: usize, alnum: bool, version: u8) -> usize {
    if len >= 1 << count_bits(alnum, version) {
        return usize::MAX;
    }
    let body = if alnum {
        len / 2 * 11 + len % 2 * 6
    } else {
        len * 8
    };
    4 + count_bits(alnum, version) + body
}

/// Modules left for data and correction once the fixed patterns are drawn.
fn raw_modules(version: u8) -> usize {
    let v = usize::from(version);
    let mut n = (16 * v + 128) * v + 64;
    if v >= 2 {
        let align = v / 7 + 2;
        n -= (25 * align - 10) * align - 55;
        if v >= 7 {
            n -= 36;
        }
    }
    n
}

/// Data codewords, level M.
fn data_len(version: u8) -> usize {
    let i = usize::from(version) - 1;
    raw_modules(version) / 8 - ECC_PER_BLOCK[i] * BLOCKS[i]
}

fn push(bits: &mut Vec<bool>, value: usize, count: usize) {
    for i in (0..count).rev() {
        bits.push((value >> i) & 1 == 1);
    }
}

fn codewords(bytes: &[u8], alnum: bool, version: u8) -> Vec<u8> {
    let capacity = data_len(version) * 8;
    let mut bits = Vec::with_capacity(capacity);
    push(&mut bits, if alnum { 2 } else { 4 }, 4);
    push(&mut bits, bytes.len(), count_bits(alnum, version));
    if alnum {
        let value = |b: u8| ALNUM.iter().position(|a| *a == b).unwrap_or(0);
        for pair in bytes.chunks(2) {
            match pair {
                [a, b] => push(&mut bits, value(*a) * 45 + value(*b), 11),
                [a] => push(&mut bits, value(*a), 6),
                _ => {}
            }
        }
    } else {
        for b in bytes {
            push(&mut bits, usize::from(*b), 8);
        }
    }
    let end = 4.min(capacity - bits.len());
    push(&mut bits, 0, end);
    let whole = bits.len().div_ceil(8) * 8;
    bits.resize(whole, false);
    let mut out: Vec<u8> = bits
        .chunks(8)
        .map(|c| c.iter().fold(0u8, |a, b| (a << 1) | u8::from(*b)))
        .collect();
    for pad in [0xEC, 0x11].into_iter().cycle() {
        if out.len() >= capacity / 8 {
            break;
        }
        out.push(pad);
    }
    out
}

/// Multiply in GF(256) with the polynomial QR uses.
fn gf(a: u8, b: u8) -> u8 {
    let (mut r, mut a, mut b) = (0u8, a, b);
    while b != 0 {
        if b & 1 != 0 {
            r ^= a;
        }
        let high = a & 0x80 != 0;
        a <<= 1;
        if high {
            a ^= 0x1D;
        }
        b >>= 1;
    }
    r
}

fn divisor(degree: usize) -> Vec<u8> {
    let mut d = vec![0u8; degree];
    d[degree - 1] = 1;
    let mut root = 1u8;
    for _ in 0..degree {
        for j in 0..degree {
            d[j] = gf(d[j], root);
            if j + 1 < degree {
                d[j] ^= d[j + 1];
            }
        }
        root = gf(root, 2);
    }
    d
}

fn remainder(data: &[u8], divisor: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; divisor.len()];
    for b in data {
        let factor = b ^ r.remove(0);
        r.push(0);
        for (x, d) in r.iter_mut().zip(divisor) {
            *x ^= gf(*d, factor);
        }
    }
    r
}

/// Split into blocks, add each block's correction and weave them together, so
/// that a smudge spreads its damage over all of them.
fn with_correction(data: &[u8], version: u8) -> Vec<u8> {
    let i = usize::from(version) - 1;
    let (blocks, ecc) = (BLOCKS[i], ECC_PER_BLOCK[i]);
    let raw = raw_modules(version) / 8;
    let short = blocks - raw % blocks;
    let short_data = raw / blocks - ecc;
    let div = divisor(ecc);
    let mut parts = Vec::with_capacity(blocks);
    let mut rest = data;
    for b in 0..blocks {
        let (part, tail) = rest.split_at(short_data + usize::from(b >= short));
        parts.push((part, remainder(part, &div)));
        rest = tail;
    }
    let mut out = Vec::with_capacity(raw);
    for at in 0..=short_data {
        out.extend(parts.iter().filter_map(|(d, _)| d.get(at)));
    }
    for at in 0..ecc {
        out.extend(parts.iter().map(|(_, e)| e[at]));
    }
    out
}

struct Canvas {
    size: usize,
    version: u8,
    dark: Vec<bool>,
    /// Part of a fixed pattern: no data, no mask.
    fixed: Vec<bool>,
}

impl Canvas {
    fn new(version: u8) -> Self {
        let size = usize::from(version) * 4 + 17;
        Self {
            size,
            version,
            dark: vec![false; size * size],
            fixed: vec![false; size * size],
        }
    }

    fn set(&mut self, x: usize, y: usize, dark: bool) {
        self.dark[y * self.size + x] = dark;
        self.fixed[y * self.size + x] = true;
    }

    fn alignment_positions(&self) -> Vec<usize> {
        let v = usize::from(self.version);
        if v == 1 {
            return Vec::new();
        }
        let n = v / 7 + 2;
        let step = if v == 32 {
            26
        } else {
            (v * 4 + n * 2 + 1) / (n * 2 - 2) * 2
        };
        let mut out: Vec<usize> = (0..n - 1).map(|i| self.size - 7 - i * step).collect();
        out.push(6);
        out.reverse();
        out
    }

    /// A square of rings around a centre; `light` names the rings left light.
    fn rings(&mut self, cx: usize, cy: usize, radius: isize, light: [isize; 2]) {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let (x, y) = (cx as isize + dx, cy as isize + dy);
                if x >= 0 && y >= 0 && (x as usize) < self.size && (y as usize) < self.size {
                    let d = dx.abs().max(dy.abs());
                    self.set(x as usize, y as usize, !light.contains(&d));
                }
            }
        }
    }

    fn draw_fixed(&mut self) {
        let n = self.size;
        for i in 0..n {
            self.set(6, i, i % 2 == 0);
            self.set(i, 6, i % 2 == 0);
        }
        self.rings(3, 3, 4, [2, 4]);
        self.rings(n - 4, 3, 4, [2, 4]);
        self.rings(3, n - 4, 4, [2, 4]);
        let at = self.alignment_positions();
        for (i, y) in at.iter().enumerate() {
            for (j, x) in at.iter().enumerate() {
                let last = at.len() - 1;
                if (i, j) != (0, 0) && (i, j) != (0, last) && (i, j) != (last, 0) {
                    self.rings(*x, *y, 2, [1, 1]);
                }
            }
        }
        // Holds the place; written again once the mask is chosen.
        self.draw_format(0);
        self.draw_version();
    }

    /// Which level and mask, twice, with its own correction.
    fn draw_format(&mut self, mask: u8) {
        // Level M is 00, so the data is the mask alone.
        let data = u32::from(mask);
        let mut rem = data;
        for _ in 0..10 {
            rem = (rem << 1) ^ ((rem >> 9) * 0x537);
        }
        let bits = ((data << 10) | rem) ^ 0x5412;
        let bit = |i: usize| (bits >> i) & 1 != 0;
        let n = self.size;
        for i in 0..=5 {
            self.set(8, i, bit(i));
        }
        self.set(8, 7, bit(6));
        self.set(8, 8, bit(7));
        self.set(7, 8, bit(8));
        for i in 9..15 {
            self.set(14 - i, 8, bit(i));
        }
        for i in 0..8 {
            self.set(n - 1 - i, 8, bit(i));
        }
        for i in 8..15 {
            self.set(8, n - 15 + i, bit(i));
        }
        self.set(8, n - 8, true);
    }

    fn draw_version(&mut self) {
        if self.version < 7 {
            return;
        }
        let v = u32::from(self.version);
        let mut rem = v;
        for _ in 0..12 {
            rem = (rem << 1) ^ ((rem >> 11) * 0x1F25);
        }
        let bits = (v << 12) | rem;
        for i in 0..18 {
            let dark = (bits >> i) & 1 != 0;
            let (a, b) = (self.size - 11 + i % 3, i / 3);
            self.set(a, b, dark);
            self.set(b, a, dark);
        }
    }

    /// Two columns at a time from the right, snaking up and down.
    fn draw_data(&mut self, data: &[u8]) {
        let mut i = 0;
        let mut right = self.size as isize - 1;
        while right >= 1 {
            if right == 6 {
                right = 5;
            }
            let upward = (right + 1) & 2 == 0;
            for step in 0..self.size {
                let y = if upward { self.size - 1 - step } else { step };
                for x in [right as usize, right as usize - 1] {
                    let at = y * self.size + x;
                    if !self.fixed[at] && i < data.len() * 8 {
                        self.dark[at] = (data[i / 8] >> (7 - i % 8)) & 1 != 0;
                        i += 1;
                    }
                }
            }
            right -= 2;
        }
    }

    /// Flip the data modules a mask picks. Twice undoes it.
    fn mask(&mut self, mask: u8) {
        for y in 0..self.size {
            for x in 0..self.size {
                let flip = match mask {
                    0 => (x + y) % 2 == 0,
                    1 => y % 2 == 0,
                    2 => x % 3 == 0,
                    3 => (x + y) % 3 == 0,
                    4 => (x / 3 + y / 2) % 2 == 0,
                    5 => x * y % 2 + x * y % 3 == 0,
                    6 => (x * y % 2 + x * y % 3) % 2 == 0,
                    _ => ((x + y) % 2 + x * y % 3) % 2 == 0,
                };
                let at = y * self.size + x;
                if flip && !self.fixed[at] {
                    self.dark[at] = !self.dark[at];
                }
            }
        }
    }

    /// The standard's score for shapes that confuse a reader. Lower is better.
    fn penalty(&self) -> usize {
        let n = self.size;
        let get = |x: usize, y: usize| self.dark[y * n + x];
        let mut score = 0;
        let mut line = Vec::with_capacity(n + 8);
        for turned in [false, true] {
            for a in 0..n {
                // With the light margin at both ends, where it matters.
                line.clear();
                line.extend([false; 4]);
                line.extend((0..n).map(|b| if turned { get(a, b) } else { get(b, a) }));
                line.extend([false; 4]);
                let mut run = 0;
                let mut last = None;
                for &m in &line[4..4 + n] {
                    run = if last == Some(m) { run + 1 } else { 1 };
                    last = Some(m);
                    if run == 5 {
                        score += 3;
                    } else if run > 5 {
                        score += 1;
                    }
                }
                const LOOKS: [u16; 2] = [0b101_1101_0000, 0b000_0101_1101];
                let mut window = 0u16;
                for (i, &m) in line.iter().enumerate() {
                    window = ((window << 1) | u16::from(m)) & 0x7FF;
                    if i >= 10 && LOOKS.contains(&window) {
                        score += 40;
                    }
                }
            }
        }
        for y in 0..n - 1 {
            for x in 0..n - 1 {
                let c = get(x, y);
                if c == get(x + 1, y) && c == get(x, y + 1) && c == get(x + 1, y + 1) {
                    score += 3;
                }
            }
        }
        let dark = self.dark.iter().filter(|d| **d).count();
        let total = n * n;
        let off = (dark * 20).abs_diff(total * 10);
        score + off.div_ceil(total).saturating_sub(1) * 10
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capacities_are_the_standard_ones() {
        // Level M, from the standard's tables: (version, bytes, alphanumeric).
        for (v, byte, alnum) in [(1, 14, 20), (5, 84, 122), (10, 213, 311), (40, 2331, 3391)] {
            let fits = |len: usize, a: bool| bits_needed(len, a, v) <= data_len(v) * 8;
            assert!(fits(byte, false) && !fits(byte + 1, false), "{v} bytes");
            assert!(fits(alnum, true) && !fits(alnum + 1, true), "{v} letters");
        }
        assert_eq!(encode("A").unwrap().version(), 1);
        assert_eq!(encode(&"x".repeat(2331)).unwrap().version(), 40);
        assert!(encode(&"x".repeat(2332)).is_none());
        assert_eq!(encode("").unwrap().size(), 21);
    }

    #[test]
    fn the_fixed_patterns_are_in_place() {
        let q = encode("KIB1-PAIR-EXAMPLE").unwrap();
        let n = q.size();
        for (cx, cy) in [(3, 3), (n - 4, 3), (3, n - 4)] {
            // Dark centre, light ring, dark ring.
            assert!(q.dark(cx, cy));
            assert!(!q.dark(cx + 2, cy));
            assert!(q.dark(cx + 3, cy));
        }
        assert!(q.dark(8, n - 8));
        let rows = q.rows();
        assert_eq!(rows.len(), n);
        assert!(rows.iter().all(|r| r.len() == n));
        assert!(rows[0].starts_with("1111111"));
        assert_eq!(q.terminal().lines().count(), (n + 8).div_ceil(2));
    }

    #[test]
    fn a_known_correction_example() {
        // The worked example of the standard: version 1-M, "01234567" data
        // codewords and their ten correction codewords.
        let data = [
            0x10, 0x20, 0x0C, 0x56, 0x61, 0x80, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11,
            0xEC, 0x11,
        ];
        assert_eq!(
            remainder(&data, &divisor(10)),
            [0xA5, 0x24, 0xD4, 0xC1, 0xED, 0x36, 0xC7, 0x87, 0x2C, 0x55]
        );
    }
}
