// SPDX-License-Identifier: GPL-3.0-or-later
pub struct Random(u64);
impl Random {
    const MULT: u64 = 0x5deece66d;
    /// Counterpart of Java's no-argument Random constructor for unseeded effects.
    pub fn unseeded() -> Self {
        Self::new(uuid::Uuid::new_v4().as_u64_pair().0 as i64)
    }
    pub fn new(seed: i64) -> Self {
        Self(seed as u64 ^ Self::MULT)
    }
    pub fn next(&mut self, bits: u32) -> u32 {
        self.0 = self.0.wrapping_mul(Self::MULT).wrapping_add(11) & ((1 << 48) - 1);
        (self.0 >> (48 - bits)) as u32
    }
    pub fn next_long(&mut self) -> i64 {
        // Random.nextLong sign-extends the second int before adding it.
        ((self.next(32) as i64) << 32).wrapping_add(self.next(32) as i32 as i64)
    }
    pub fn bounded(&mut self, n: i32) -> i32 {
        if n.count_ones() == 1 {
            return ((n as i64 * self.next(31) as i64) >> 31) as i32;
        }
        loop {
            let bits = self.next(31) as i32;
            let v = bits % n;
            if (bits - v).checked_add(n - 1).is_some() {
                return v;
            }
        }
    }
    pub fn fraction(&mut self) -> f64 {
        (((self.next(26) as u64) << 27) + self.next(27) as u64) as f64 / (1u64 << 53) as f64
    }
}
