//! A cursor over the fuzzer's bytes, for targets that build a scenario from
//! them. Reading past the end gives zeros, so every input is a valid program.

pub struct Take<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Take<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    pub fn u8(&mut self) -> u8 {
        let b = self.data.get(self.at).copied().unwrap_or(0);
        self.at = self.at.saturating_add(1);
        b
    }

    pub fn u16(&mut self) -> u16 {
        u16::from_be_bytes([self.u8(), self.u8()])
    }

    pub fn u64(&mut self) -> u64 {
        let mut b = [0u8; 8];
        for x in &mut b {
            *x = self.u8();
        }
        u64::from_be_bytes(b)
    }

    /// Up to `n` bytes, fewer at the end of the input.
    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        let from = self.at.min(self.data.len());
        let to = from.saturating_add(n).min(self.data.len());
        self.at = to;
        self.data[from..to].to_vec()
    }

    /// Everything not yet taken.
    pub fn rest(&mut self) -> Vec<u8> {
        self.bytes(usize::MAX)
    }

    pub fn is_done(&self) -> bool {
        self.at >= self.data.len()
    }
}

/// Damage a valid input a few ways, chosen by `t`. Returns the damaged bytes.
pub fn damage(mut b: Vec<u8>, t: &mut Take, ops: u8) -> Vec<u8> {
    for _ in 0..ops {
        let (op, at, v) = (t.u8(), t.u16(), t.u8());
        if b.is_empty() {
            b.push(v);
            continue;
        }
        let at = usize::from(at) % b.len();
        match op % 5 {
            0 => b[at] ^= 1 << (v % 8),
            1 => b.truncate(at),
            2 => b.insert(at, v),
            3 => {
                b.remove(at);
            }
            _ => b[at] = v,
        }
    }
    b
}
