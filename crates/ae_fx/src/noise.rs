//! Cheap smooth 1D/2D value noise: flickering torches, wobble, shake.

fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h =
        (x as u32).wrapping_mul(0x8da6b343) ^ (y as u32).wrapping_mul(0xd8163841) ^ seed.wrapping_mul(0xcb1ab31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1e995);
    h ^= h >> 15;
    (h & 0xffffff) as f32 / 0xffffff as f32 * 2.0 - 1.0
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Smooth noise in -1..=1 along one axis.
pub fn noise1(x: f32, seed: u32) -> f32 {
    let i = x.floor();
    let t = smooth(x - i);
    let (a, b) = (hash(i as i32, 0, seed), hash(i as i32 + 1, 0, seed));
    a + (b - a) * t
}

/// Smooth noise in -1..=1 over a plane.
pub fn noise2(x: f32, y: f32, seed: u32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (tx, ty) = (smooth(x - ix), smooth(y - iy));
    let (ix, iy) = (ix as i32, iy as i32);
    let top = hash(ix, iy, seed) + (hash(ix + 1, iy, seed) - hash(ix, iy, seed)) * tx;
    let bot = hash(ix, iy + 1, seed) + (hash(ix + 1, iy + 1, seed) - hash(ix, iy + 1, seed)) * tx;
    top + (bot - top) * ty
}

/// A light flicker multiplier around 1.0 (e.g. torch radius or intensity).
pub fn flicker(time: f32, seed: u32, amount: f32) -> f32 {
    1.0 + amount * (0.7 * noise1(time * 6.0, seed) + 0.3 * noise1(time * 17.0, seed ^ 0x9e37))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_and_continuity() {
        for i in 0..1000 {
            let x = i as f32 * 0.037;
            let v = noise1(x, 1);
            assert!((-1.0..=1.0).contains(&v));
            assert!((noise1(x + 0.001, 1) - v).abs() < 0.01);
            assert!((-1.0..=1.0).contains(&noise2(x, x * 0.5, 2)));
        }
    }
}
