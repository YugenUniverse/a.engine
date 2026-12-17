//! A small, fast, seedable random number generator (PCG32).
//! Same seed, same sequence on every platform: replays and shared seeds work.

/// PCG32 (O'Neill), XSH-RR variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rng {
    state: u64,
    inc: u64,
}

impl Rng {
    /// From a seed: the same seed, the same numbers.
    pub fn new(seed: u64) -> Self {
        let mut r = Rng { state: 0, inc: (0xda3e39cb94b95bdb_u64 << 1) | 1 };
        r.next_u32();
        r.state = r.state.wrapping_add(seed);
        r.next_u32();
        r
    }

    /// A seed from the clock, for "random" runs. (Mixed, so every bit
    /// varies: a browser's clock counts whole milliseconds.)
    pub fn time_seed() -> u64 {
        let t = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x5eed);
        // splitmix64
        let mut z = t.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// The next number.
    pub fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.state = old.wrapping_mul(6364136223846793005).wrapping_add(self.inc);
        let xorshifted = (((old >> 18) ^ old) >> 27) as u32;
        xorshifted.rotate_right((old >> 59) as u32)
    }

    /// Uniform in `[lo, hi)`. Returns `lo` if the range is empty.
    pub fn range(&mut self, lo: i32, hi: i32) -> i32 {
        if hi <= lo {
            return lo;
        }
        let span = (hi as i64 - lo as i64) as u64;
        // In i64: an offset into a span wider than i32::MAX doesn't fit an i32.
        (lo as i64 + ((self.next_u32() as u64 * span) >> 32) as i64) as i32
    }

    /// Uniform in `[0, 1)`.
    pub fn f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1u32 << 24) as f32
    }

    /// Uniform in `[lo, hi)`.
    pub fn range_f32(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f32()
    }

    /// True with probability `p`.
    pub fn chance(&mut self, p: f32) -> bool {
        self.f32() < p
    }

    /// `n` dice with `sides` sides, summed (e.g. `roll(2, 6)` for 2d6).
    pub fn roll(&mut self, n: i32, sides: i32) -> i32 {
        (0..n).map(|_| self.range(1, sides + 1)).sum()
    }

    /// One of `items` at random (`None` if empty).
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        if items.is_empty() { None } else { Some(&items[self.range(0, items.len() as i32) as usize]) }
    }

    /// Puts `items` in random order.
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.range(0, i as i32 + 1) as usize;
            items.swap(i, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_and_in_range() {
        let (mut a, mut b) = (Rng::new(42), Rng::new(42));
        for _ in 0..100 {
            assert_eq!(a.next_u32(), b.next_u32());
        }
        let mut r = Rng::new(7);
        let mut seen = [false; 6];
        for _ in 0..1000 {
            let v = r.range(-3, 3);
            assert!((-3..3).contains(&v));
            seen[(v + 3) as usize] = true;
            let f = r.f32();
            assert!((0.0..1.0).contains(&f));
        }
        assert!(seen.iter().all(|&s| s));
        assert_eq!(r.range(5, 5), 5);
        assert_ne!(Rng::new(1).next_u32(), Rng::new(2).next_u32());
    }

    #[test]
    fn the_widest_ranges_dont_overflow() {
        let mut r = Rng::new(3);
        for _ in 0..1000 {
            let v = r.range(i32::MIN, i32::MAX);
            assert!(v < i32::MAX);
            let v = r.range(-5, i32::MAX);
            assert!(v >= -5);
        }
    }
}
