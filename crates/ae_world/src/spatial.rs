//! Where things are: a spatial index of entities by position, for "what's
//! near here" (the lanterns near the player, enemies in range, what a
//! spell hits) without looking at every entity.
//!
//! Mark entities with [`Indexed`] and put a [`SpatialIndex`] in the world:
//! [`crate::Sim`] keeps it up to date after transforms are computed (only
//! what moved is touched; despawned entities leave it).

use std::collections::HashMap;

use ae_raster::glam::{IVec2, Vec2, Vec3};
use bevy_ecs::prelude::*;

use crate::GlobalTransform;

/// Put this entity in the [`SpatialIndex`].
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Indexed;

/// Entities by position on a grid of square cells across the ground
/// (x and z; height is kept for distances).
#[derive(Resource, Clone, Debug)]
pub struct SpatialIndex {
    cell: f32,
    cells: HashMap<IVec2, Vec<Entity>>,
    at: HashMap<Entity, (IVec2, Vec3)>,
}

impl SpatialIndex {
    /// Cells of `cell` metres: about the radius of your usual query.
    pub fn new(cell: f32) -> Self {
        Self { cell: cell.max(1e-3), cells: HashMap::new(), at: HashMap::new() }
    }

    /// Entities in it.
    pub fn len(&self) -> usize {
        self.at.len()
    }

    /// No entities.
    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }

    fn key(&self, p: Vec3) -> IVec2 {
        (Vec2::new(p.x, p.z) / self.cell).floor().as_ivec2()
    }

    /// Put `e` at `p` (moving it if it's there already).
    pub fn insert(&mut self, e: Entity, p: Vec3) {
        let key = self.key(p);
        if let Some((old, _)) = self.at.get(&e).copied()
            && old != key
        {
            self.unlist(e, old);
        }
        if self.at.get(&e).is_none_or(|(k, _)| *k != key) {
            self.cells.entry(key).or_default().push(e);
        }
        self.at.insert(e, (key, p));
    }

    /// Takes `e` out (nothing if absent).
    pub fn remove(&mut self, e: Entity) {
        if let Some((key, _)) = self.at.remove(&e) {
            self.unlist(e, key);
        }
    }

    fn unlist(&mut self, e: Entity, key: IVec2) {
        if let Some(list) = self.cells.get_mut(&key) {
            list.retain(|x| *x != e);
            if list.is_empty() {
                self.cells.remove(&key);
            }
        }
    }

    /// Where `e` was indexed.
    pub fn position(&self, e: Entity) -> Option<Vec3> {
        self.at.get(&e).map(|(_, p)| *p)
    }

    /// Everything within `radius` of `center` (in 3D), nearest first.
    pub fn within(&self, center: Vec3, radius: f32) -> Vec<(Entity, Vec3)> {
        let mut found = Vec::new();
        if radius.is_nan() {
            return found;
        }
        let near = |p: Vec3| p.distance_squared(center) <= radius * radius;
        let lo = self.key(center - Vec3::splat(radius));
        let hi = self.key(center + Vec3::splat(radius));
        let span = |a: i32, b: i32| (b as i64 - a as i64 + 1) as u64;
        if span(lo.x, hi.x).saturating_mul(span(lo.y, hi.y)) > self.cells.len() as u64 {
            // More cells in range than cells with anything in them (a
            // huge radius): look at what there is instead.
            found.extend(self.at.iter().filter(|(_, (_, p))| near(*p)).map(|(&e, &(_, p))| (e, p)));
        } else {
            for z in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    for &e in self.cells.get(&IVec2::new(x, z)).into_iter().flatten() {
                        let p = self.at[&e].1;
                        if near(p) {
                            found.push((e, p));
                        }
                    }
                }
            }
        }
        found.sort_by(|a, b| a.1.distance_squared(center).total_cmp(&b.1.distance_squared(center)));
        found
    }

    /// The `n` nearest within `radius` of `center`.
    pub fn nearest(&self, center: Vec3, radius: f32, n: usize) -> Vec<(Entity, Vec3)> {
        let mut all = self.within(center, radius);
        all.truncate(n);
        all
    }
}

/// Indexed entities that moved or were just marked.
type Moved = (With<Indexed>, Or<(Changed<GlobalTransform>, Added<Indexed>)>);

/// Keeps the [`SpatialIndex`] in step (run by [`crate::Sim`] after
/// transforms; nothing happens without the resource).
pub fn index_spatial(
    index: Option<ResMut<SpatialIndex>>,
    moved: Query<(Entity, &GlobalTransform), Moved>,
    mut gone: RemovedComponents<Indexed>,
) {
    let Some(mut index) = index else { return };
    for e in gone.read() {
        index.remove(e);
    }
    for (e, g) in &moved {
        index.insert(e, g.translation());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A huge radius ("everything in range") is answered from the
    /// entities there are, not by walking billions of empty cells.
    #[test]
    fn a_huge_radius_answers_at_once() {
        let mut world = World::new();
        let (a, b) = (world.spawn_empty().id(), world.spawn_empty().id());
        let mut index = SpatialIndex::new(1.0);
        index.insert(a, Vec3::new(3.0, 0.0, 0.0));
        index.insert(b, Vec3::new(-50.0, 0.0, 20.0));
        let started = std::time::Instant::now();
        let all = index.within(Vec3::ZERO, 1e7);
        assert_eq!(all.iter().map(|e| e.0).collect::<Vec<_>>(), [a, b]);
        assert!(index.within(Vec3::ZERO, f32::INFINITY).len() == 2);
        assert!(index.within(Vec3::ZERO, f32::NAN).is_empty());
        assert!(started.elapsed().as_secs_f32() < 1.0);
        assert_eq!(index.within(Vec3::ZERO, 4.0).len(), 1);
    }
}
