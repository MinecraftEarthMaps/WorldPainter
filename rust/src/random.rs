// SPDX-License-Identifier: GPL-3.0-or-later
/// System.nanoTime has an arbitrary origin. Choose it only once, so that
/// different processes do not start from the same seed on a coarse clock.
pub fn nano_time() -> u64 {
    use std::{
        sync::LazyLock,
        time::{Instant, SystemTime, UNIX_EPOCH},
    };
    static CLOCK: LazyLock<(Instant, u64)> = LazyLock::new(|| {
        (
            Instant::now(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64,
        )
    });
    CLOCK.1.wrapping_add(CLOCK.0.elapsed().as_nanos() as u64)
}

pub struct Random(u64);
impl Random {
    const MULT: u64 = 0x5deece66d;
    /// Counterpart of Java's no-argument Random constructor for unseeded effects.
    pub fn unseeded() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        // Random.seedUniquifier() advances once per constructor, then
        // Random() XORs that value with a monotonic nanosecond clock.
        static UNIQUE: AtomicU64 = AtomicU64::new(8682522807148012);
        const MULTIPLIER: u64 = 1181783497276652981;
        let mut current = UNIQUE.load(Ordering::SeqCst);
        loop {
            let next = current.wrapping_mul(MULTIPLIER);
            match UNIQUE.compare_exchange(current, next, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return Self::new((next ^ nano_time()) as i64),
                Err(observed) => current = observed,
            }
        }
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
