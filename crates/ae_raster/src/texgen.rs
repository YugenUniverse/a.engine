//! Procedural textures that tile: stone bricks, rough rock, bark, mottled
//! ground. Through the ASCII converter, a surface's texture is what makes
//! its glyphs vary cell to cell (a flat color gives every cell the same
//! letter); these give walls, rocks and trunks the light-to-dark grain that
//! turns into `wmdbp$#@` mixed with `rcv:`.
//!
//! Each returns a grey-to-white texture (multiply by the material color);
//! detail is strong on purpose: the converter averages it per cell.

use glam::Vec4;

use crate::Texture;

/// A hash of a lattice point to 0..1.
fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h =
        (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263) ^ seed.wrapping_mul(2_246_822_519);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    (h ^ (h >> 16)) as f32 / u32::MAX as f32
}

/// Value noise that tiles with period `period` (in lattice cells).
fn noise(x: f32, y: f32, period: i32, seed: u32) -> f32 {
    let (xi, yi) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - xi as f32, y - yi as f32);
    let s = |v: f32| v * v * (3.0 - 2.0 * v);
    let at = |i: i32, j: i32| hash(i.rem_euclid(period), j.rem_euclid(period), seed);
    let (a, b, c, d) = (at(xi, yi), at(xi + 1, yi), at(xi, yi + 1), at(xi + 1, yi + 1));
    let (u, v) = (s(fx), s(fy));
    a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v
}

/// Fractal noise, tiling over a `size` texture with `cells` lattice cells
/// at the coarsest octave.
fn fbm(x: usize, y: usize, size: usize, cells: i32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut total, mut period) = (0.0, 1.0, 0.0, cells);
    // (A size of 0, from a tiny texture, would make the lattice infinite.)
    let size = size.max(1);
    for o in 0..octaves {
        let k = period as f32 / size as f32;
        sum += amp * noise(x as f32 * k, y as f32 * k, period, seed + o);
        total += amp;
        amp *= 0.5;
        period *= 2;
    }
    sum / total
}

fn grey(v: f32) -> Vec4 {
    let v = v.clamp(0.0, 1.0);
    Vec4::new(v, v, v, 1.0)
}

/// Stone bricks in running bond: `rows` courses per tile, each brick its
/// own shade, chipped edges, dark mortar, grainy faces, a few cracks.
pub fn bricks(size: usize, rows: usize, seed: u32) -> Texture {
    // (At least a pixel a course: more rows than pixels would underflow.)
    let course = (size / rows.max(1)).max(1);
    let brick_w = course * 2;
    Texture::from_fn(size, size, |x, y| {
        let row = y / course.max(1);
        let shift = if row % 2 == 1 { brick_w / 2 } else { 0 };
        let bx = (x + shift) % size;
        let col = bx / brick_w.max(1);
        let (ix, iy) = (bx % brick_w.max(1), y % course.max(1));
        // Mortar, its edge roughened by noise so bricks look chipped.
        let rough = fbm(x, y, size, 16, 2, seed + 7) * 2.5;
        let edge = (ix as f32).min((brick_w - 1 - ix) as f32).min((iy as f32).min((course - 1 - iy) as f32));
        if edge < 1.0 + rough {
            return grey(0.08 + 0.06 * hash(x as i32, y as i32, seed));
        }
        let shade = 0.55 + 0.35 * hash(col as i32, row as i32, seed + 1);
        let grain = fbm(x, y, size, 8, 4, seed + 2);
        let crack = (fbm(x, y, size, 4, 3, seed + 3) - 0.5).abs() < 0.012;
        let v = shade * (0.65 + 0.55 * grain) - if crack { 0.35 } else { 0.0 };
        grey(v)
    })
}

/// Rough rock: large lumps, pits and fine grain.
pub fn rock(size: usize, seed: u32) -> Texture {
    Texture::from_fn(size, size, |x, y| {
        let lumps = fbm(x, y, size, 4, 5, seed);
        let pits = if fbm(x, y, size, 16, 2, seed + 9) > 0.72 { 0.45 } else { 1.0 };
        grey((0.25 + 0.9 * lumps * lumps) * pits)
    })
}

/// Bark: vertical ridges with dark furrows (v runs along the trunk).
pub fn bark(size: usize, seed: u32) -> Texture {
    Texture::from_fn(size, size, |x, y| {
        let wobble = fbm(x, y / 4, size, 4, 2, seed) * 6.0;
        let ridge = ((x as f32 + wobble) / size as f32 * 10.0 * std::f32::consts::TAU).sin();
        let grain = fbm(x, y, size, 16, 3, seed + 1);
        grey(0.35 + 0.35 * ridge.max(-0.4) + 0.3 * grain)
    })
}

/// Planks: `boards` horizontal boards per tile, each its own shade, with
/// long grain streaks, dark seams between and the odd knot.
pub fn planks(size: usize, boards: usize, seed: u32) -> Texture {
    let board = (size / boards.max(1)).max(2);
    Texture::from_fn(size, size, |x, y| {
        let row = y / board;
        let iy = y % board;
        if iy == 0 || iy + 1 == board && hash(x as i32 / 7, row as i32, seed + 4) < 0.3 {
            return grey(0.08);
        }
        let shade = 0.55 + 0.35 * hash(row as i32, 0, seed);
        // Grain: noise stretched along the board.
        let grain = fbm(x / 6, y, size / 6, 2, 3, seed + 1 + row as u32);
        let streak = ((y as f32 * 1.7 + grain * 9.0).sin() * 0.5 + 0.5) * 0.35;
        let kx = (hash(row as i32, 1, seed + 2) * size as f32) as i32;
        let knot = {
            let d = ((x as i32 - kx).pow(2) as f32 / 9.0 + (iy as i32 - board as i32 / 2).pow(2) as f32).sqrt();
            if d < 2.5 { 0.4 } else { 1.0 }
        };
        grey(shade * (0.7 + streak) * knot)
    })
}

/// Foliage: clumps of leaves, lit on top, with dark gaps between and a
/// fine speckle of single leaves.
pub fn foliage(size: usize, seed: u32) -> Texture {
    Texture::from_fn(size, size, |x, y| {
        let clumps = fbm(x, y, size, 6, 3, seed);
        let leaf = hash(x as i32 / 2, y as i32 / 2, seed + 3);
        // Lighter toward the top of each clump (its upper edge in v).
        let lift = fbm(x, y + size / 24, size, 6, 3, seed);
        let v = if clumps < 0.42 {
            0.06 + 0.1 * leaf
        } else {
            0.35 + 0.5 * (clumps - lift + 0.5).clamp(0.0, 1.0) * (0.7 + 0.5 * leaf)
        };
        grey(v)
    })
}

/// Mottled ground or moss: soft patches over fine speckle.
pub fn mottle(size: usize, seed: u32) -> Texture {
    Texture::from_fn(size, size, |x, y| {
        let patches = fbm(x, y, size, 3, 3, seed);
        let speck = hash(x as i32, y as i32, seed + 5);
        grey(0.3 + 0.6 * patches + 0.25 * (speck - 0.5))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spread(t: &Texture) -> (f32, f32) {
        let v: Vec<f32> = (0..t.height())
            .flat_map(|y| (0..t.width()).map(move |x| (x, y)))
            .map(|(x, y)| t.texel(x as i64, y as i64).x)
            .collect();
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        let var = v.iter().map(|a| (a - mean).powi(2)).sum::<f32>() / v.len() as f32;
        (mean, var.sqrt())
    }

    #[test]
    fn textures_have_grain_and_tile() {
        for t in [bricks(64, 4, 1), rock(64, 2), bark(64, 3), mottle(64, 4), planks(64, 4, 5), foliage(64, 6)] {
            let (mean, dev) = spread(&t);
            assert!(mean > 0.2 && mean < 0.85, "mean {mean}");
            assert!(dev > 0.08, "enough variation for the converter: {dev}");
            // Tiles: the last column runs into the first like any neighbours.
            let seam: f32 = (0..64).map(|y| (t.texel(63, y).x - t.texel(0, y).x).abs()).sum::<f32>() / 64.0;
            let inner: f32 = (0..64).map(|y| (t.texel(31, y).x - t.texel(32, y).x).abs()).sum::<f32>() / 64.0;
            assert!(seam < inner * 3.0 + 0.1, "seam {seam} vs inner {inner}");
        }
    }

    #[test]
    fn tiny_sizes_dont_panic() {
        for size in [1, 2, 3, 7] {
            for t in [bricks(size, 16, 1), planks(size, 16, 1), rock(size, 1), bark(size, 1), foliage(size, 1)] {
                assert_eq!((t.width(), t.height()), (size, size));
            }
        }
    }
}
