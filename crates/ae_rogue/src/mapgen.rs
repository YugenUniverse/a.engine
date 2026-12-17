//! Map generators. Each returns `Array2D<bool>` where `true` is floor, with
//! a wall border, and every floor cell reachable from every other.

use ae_core::{Array2D, Point, Rect, Rng, pt};

/// A generated dungeon: floor cells plus the rooms (for placing things).
#[derive(Clone, Debug)]
pub struct Dungeon {
    /// `true` where one can walk.
    pub floor: Array2D<bool>,
    /// The rooms carved (empty for caves).
    pub rooms: Vec<Rect>,
}

/// Sizes for [`bsp`].
#[derive(Clone, Copy, Debug)]
pub struct BspOptions {
    /// Smallest partition side (at least 1).
    pub min_leaf: i32,
    /// Smallest room side.
    pub min_room: i32,
    /// Largest room side.
    pub max_room: i32,
}

impl Default for BspOptions {
    fn default() -> Self {
        Self { min_leaf: 9, min_room: 4, max_room: 14 }
    }
}

fn carve_room(floor: &mut Array2D<bool>, r: Rect) {
    for p in r.points() {
        floor.set(p, true);
    }
}

fn carve_corridor(floor: &mut Array2D<bool>, a: Point, b: Point, rng: &mut Rng) {
    let corner = if rng.chance(0.5) { pt(b.x, a.y) } else { pt(a.x, b.y) };
    for (from, to) in [(a, corner), (corner, b)] {
        for p in ae_core::geom::line(from, to) {
            floor.set(p, true);
        }
    }
}

/// Rooms in a binary space partition, joined by L-shaped corridors.
pub fn bsp(w: i32, h: i32, rng: &mut Rng, opts: BspOptions) -> Dungeon {
    let mut floor = Array2D::new(w, h, false);
    let mut rooms = Vec::new();
    // An empty partition could be cut again forever.
    let opts = BspOptions { min_leaf: opts.min_leaf.max(1), ..opts };
    split(Rect::new(1, 1, w - 2, h - 2), rng, &opts, &mut floor, &mut rooms);
    Dungeon { floor, rooms }
}

/// Partition `r`; returns the indices of the rooms made inside it.
fn split(r: Rect, rng: &mut Rng, o: &BspOptions, floor: &mut Array2D<bool>, rooms: &mut Vec<Rect>) -> Vec<usize> {
    let can_v = r.w >= o.min_leaf * 2;
    let can_h = r.h >= o.min_leaf * 2;
    let leaf = (!can_v && !can_h) || (r.w <= o.max_room + 2 && r.h <= o.max_room + 2 && rng.chance(0.25));
    if leaf {
        let rw = rng.range(o.min_room, (r.w - 1).min(o.max_room) + 1).min(r.w - 1).max(1);
        let rh = rng.range(o.min_room, (r.h - 1).min(o.max_room) + 1).min(r.h - 1).max(1);
        let room = Rect::new(r.x + rng.range(0, r.w - rw), r.y + rng.range(0, r.h - rh), rw, rh);
        carve_room(floor, room);
        rooms.push(room);
        return vec![rooms.len() - 1];
    }
    let vertical = match (can_v, can_h) {
        (true, false) => true,
        (false, true) => false,
        _ if r.w as f32 > r.h as f32 * 1.25 => true,
        _ if r.h as f32 > r.w as f32 * 1.25 => false,
        _ => rng.chance(0.5),
    };
    let (a, b) = if vertical {
        let cut = rng.range(o.min_leaf, r.w - o.min_leaf + 1);
        (Rect::new(r.x, r.y, cut, r.h), Rect::new(r.x + cut, r.y, r.w - cut, r.h))
    } else {
        let cut = rng.range(o.min_leaf, r.h - o.min_leaf + 1);
        (Rect::new(r.x, r.y, r.w, cut), Rect::new(r.x, r.y + cut, r.w, r.h - cut))
    };
    let left = split(a, rng, o, floor, rooms);
    let right = split(b, rng, o, floor, rooms);
    // Join the closest pair of rooms across the cut.
    let (i, j) = left
        .iter()
        .flat_map(|&i| right.iter().map(move |&j| (i, j)))
        .min_by_key(|&(i, j)| rooms[i].center().manhattan(rooms[j].center()))
        .unwrap();
    let (ca, cb) = (rooms[i].center(), rooms[j].center());
    carve_corridor(floor, ca, cb, rng);
    left.into_iter().chain(right).collect()
}

/// Cellular-automaton caves. `fill` ≈ 0.45 is a good start; `steps` ≈ 4.
pub fn cave(w: i32, h: i32, rng: &mut Rng, fill: f32, steps: u32) -> Array2D<bool> {
    let border = |p: Point| p.x == 0 || p.y == 0 || p.x == w - 1 || p.y == h - 1;
    let mut floor = Array2D::from_fn(w, h, |p| !border(p) && !rng.chance(fill));
    for step in 0..steps {
        let prev = floor.clone();
        let walls_within = |p: Point, r: i32| {
            let mut n = 0;
            for dy in -r..=r {
                for dx in -r..=r {
                    if !prev.get(pt(p.x + dx, p.y + dy)).copied().unwrap_or(false) {
                        n += 1;
                    }
                }
            }
            n
        };
        floor = Array2D::from_fn(w, h, |p| {
            if border(p) {
                return false;
            }
            let near = walls_within(p, 1);
            // Early steps also open up big empty walls areas into pillars.
            let wall = near >= 5 || (step < 2 && walls_within(p, 2) <= 2);
            !wall
        });
    }
    keep_largest_region(&mut floor);
    floor
}

/// A random walk that carves until `coverage` of the map is floor.
pub fn drunkard(w: i32, h: i32, rng: &mut Rng, coverage: f32) -> Array2D<bool> {
    let mut floor = Array2D::new(w, h, false);
    let inner = Rect::new(1, 1, w - 2, h - 2);
    // (A map under 3 wide or high has no inside: nothing to carve.)
    let target = ((inner.w.max(0) * inner.h.max(0)) as f32 * coverage.clamp(0.0, 0.9)) as usize;
    let mut p = inner.center();
    let mut count = 0;
    let dirs = [Point::UP, Point::DOWN, Point::LEFT, Point::RIGHT];
    let mut guard = 0usize;
    while count < target && guard < target * 400 {
        guard += 1;
        if !floor[p] {
            floor[p] = true;
            count += 1;
        }
        let next = p + *rng.pick(&dirs).unwrap();
        if inner.contains(next) {
            p = next;
        }
    }
    floor
}

/// Cells reachable from `start` (4-connected) through floor.
pub fn flood(floor: &Array2D<bool>, start: Point) -> Array2D<bool> {
    let mut seen = Array2D::new(floor.width(), floor.height(), false);
    if !floor.get(start).copied().unwrap_or(false) {
        return seen;
    }
    let mut stack = vec![start];
    seen[start] = true;
    while let Some(p) = stack.pop() {
        for d in [Point::UP, Point::DOWN, Point::LEFT, Point::RIGHT] {
            let n = p + d;
            if floor.get(n) == Some(&true) && seen.get(n) == Some(&false) {
                seen[n] = true;
                stack.push(n);
            }
        }
    }
    seen
}

/// Turn every floor region except the biggest into wall. Returns its size.
pub fn keep_largest_region(floor: &mut Array2D<bool>) -> usize {
    let mut best: Option<Array2D<bool>> = None;
    let mut best_n = 0;
    let mut done = Array2D::new(floor.width(), floor.height(), false);
    for p in floor.rect().points() {
        if floor[p] && !done[p] {
            let region = flood(floor, p);
            let n = region.as_slice().iter().filter(|&&b| b).count();
            for (q, &r) in region.iter() {
                if r {
                    done[q] = true;
                }
            }
            if n > best_n {
                best_n = n;
                best = Some(region);
            }
        }
    }
    if let Some(region) = best {
        *floor = region;
    }
    best_n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_connected(floor: &Array2D<bool>) -> bool {
        let Some((start, _)) = floor.iter().find(|(_, f)| **f) else {
            return false;
        };
        let reach = flood(floor, start);
        floor.iter().all(|(p, &f)| !f || reach[p])
    }

    fn border_is_wall(floor: &Array2D<bool>) -> bool {
        let (w, h) = (floor.width(), floor.height());
        floor.iter().all(|(p, &f)| !(f && (p.x == 0 || p.y == 0 || p.x == w - 1 || p.y == h - 1)))
    }

    #[test]
    fn bsp_is_connected() {
        for seed in 0..30 {
            let d = bsp(70, 30, &mut Rng::new(seed), BspOptions::default());
            assert!(d.rooms.len() >= 4, "seed {seed}: {} rooms", d.rooms.len());
            assert!(all_connected(&d.floor), "seed {seed}");
            assert!(border_is_wall(&d.floor), "seed {seed}");
        }
    }

    /// Odd sizes (zero or crossed) still make a connected dungeon inside
    /// its border, instead of recursing forever on empty partitions.
    #[test]
    fn odd_options_still_make_a_dungeon() {
        for (min_leaf, min_room, max_room) in [(0, 0, 0), (-3, 4, 2), (1, 9, 3), (2, 2, 2)] {
            let opts = BspOptions { min_leaf, min_room, max_room };
            for seed in 0..5 {
                let d = bsp(30, 16, &mut Rng::new(seed), opts);
                assert!(!d.rooms.is_empty(), "{opts:?}");
                assert!(all_connected(&d.floor) && border_is_wall(&d.floor), "{opts:?} seed {seed}");
            }
        }
    }

    #[test]
    fn caves_and_walks_are_connected() {
        for seed in 0..15 {
            let c = cave(60, 30, &mut Rng::new(seed), 0.45, 4);
            assert!(all_connected(&c) && border_is_wall(&c), "cave seed {seed}");
            let n = c.as_slice().iter().filter(|&&f| f).count();
            assert!(n > 300, "cave seed {seed} too small: {n}");
            let d = drunkard(60, 30, &mut Rng::new(seed), 0.4);
            assert!(all_connected(&d) && border_is_wall(&d), "walk seed {seed}");
        }
    }
}
