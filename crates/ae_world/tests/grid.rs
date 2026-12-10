//! Grid games in the ECS: index, vision, light, turns, drawing, 3D
//! placement, scenes.

use ae_core::{Array2D, Camera2D, Cell, Grid, Point, Rect, Rgba, pt, rgb};
use ae_world::glam::Vec3;
use ae_world::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum T {
    Floor,
    Wall,
}

impl Tile for T {
    fn opaque(&self) -> bool {
        *self == T::Wall
    }
    fn walkable(&self) -> bool {
        *self == T::Floor
    }
    fn look(&self) -> Cell {
        match self {
            T::Floor => Cell::new('.', rgb(200, 200, 200), rgb(20, 20, 20)),
            T::Wall => Cell::new('#', rgb(180, 160, 120), rgb(60, 50, 40)),
        }
    }
}

/// 20 × 10, walled round, with a wall across x = 10 from y = 1 to 8 (a gap
/// at y = 8 lets you round it).
fn map() -> GridMap<T> {
    GridMap::new(Array2D::from_fn(20, 10, |p| {
        let edge = p.x == 0 || p.y == 0 || p.x == 19 || p.y == 9;
        if edge || (p.x == 10 && p.y < 8) { T::Wall } else { T::Floor }
    }))
}

fn sim() -> Sim {
    let mut sim = Sim::new();
    sim.add_grid::<T>();
    sim.world.insert_resource(map());
    sim
}

#[test]
fn the_index_knows_whats_where() {
    let mut sim = sim();
    let rat = sim.world.spawn((GridPos(pt(3, 3)), BlocksMove)).id();
    let coin = sim.world.spawn(GridPos(pt(3, 3))).id();
    sim.frame(1.0 / 60.0);
    let (index, m) = (sim.world.resource::<GridIndex>(), sim.world.resource::<GridMap<T>>());
    assert_eq!(index.at(pt(3, 3)).len(), 2);
    assert!(index.blocks_move(pt(3, 3)) && !passable(m, index, pt(3, 3)));
    assert!(passable(m, index, pt(4, 3)) && !passable(m, index, pt(10, 3)));

    sim.world.get_mut::<GridPos>(rat).unwrap().0 = pt(4, 3);
    sim.frame(1.0 / 60.0);
    let index = sim.world.resource::<GridIndex>();
    assert_eq!(index.at(pt(3, 3)), &[coin]);
    assert_eq!(index.position(rat), Some(pt(4, 3)));

    // No longer blocking (dead), then gone.
    sim.world.entity_mut(rat).remove::<BlocksMove>();
    sim.frame(1.0 / 60.0);
    assert!(!sim.world.resource::<GridIndex>().blocks_move(pt(4, 3)));
    sim.world.despawn(rat);
    sim.frame(1.0 / 60.0);
    assert_eq!(sim.world.resource::<GridIndex>().len(), 1);
}

#[test]
fn viewers_see_round_walls_and_doors_and_remember() {
    let mut sim = sim();
    let me = sim.world.spawn((GridPos(pt(5, 4)), Viewer::new(30))).id();
    sim.frame(1.0 / 60.0);
    let v = sim.world.get::<Viewer>(me).unwrap();
    assert!(v.sees(pt(8, 4)) && v.sees(pt(10, 4)), "up to and including the wall");
    assert!(!v.sees(pt(14, 4)), "not behind it");

    // A door (blocks sight) in front of me.
    let door = sim.world.spawn((GridPos(pt(7, 4)), BlocksSight)).id();
    sim.frame(1.0 / 60.0);
    let v = sim.world.get::<Viewer>(me).unwrap();
    assert!(v.sees(pt(7, 4)) && !v.sees(pt(8, 4)));
    assert!(v.has_seen(pt(8, 4)), "remembered");
    sim.world.despawn(door);
    sim.frame(1.0 / 60.0);
    assert!(sim.world.get::<Viewer>(me).unwrap().sees(pt(8, 4)));

    // Knocking a hole in the wall: the map changed, views follow.
    sim.world.resource_mut::<GridMap<T>>().set(pt(10, 4), T::Floor);
    sim.frame(1.0 / 60.0);
    assert!(sim.world.get::<Viewer>(me).unwrap().sees(pt(14, 4)));
}

#[derive(Component)]
struct Walker;

fn walk_right(map: Res<GridMap<T>>, index: Res<GridIndex>, mut q: Query<&mut GridPos, With<Walker>>) {
    for mut p in &mut q {
        let next = p.0 + pt(1, 0);
        if passable(&map, &index, next) {
            p.0 = next;
        }
    }
}

#[test]
fn turns_run_when_asked_and_leave_everything_current() {
    let mut sim = sim();
    sim.add_turn(walk_right);
    let w = sim.world.spawn((GridPos(pt(6, 4)), Walker, BlocksMove, Viewer::new(4))).id();
    sim.world.spawn((GridPos(pt(9, 4)), BlocksMove)); // in the way after two steps
    for _ in 0..30 {
        sim.frame(1.0 / 60.0); // frames alone pass no turns
    }
    assert_eq!(sim.world.get::<GridPos>(w).unwrap().0, pt(6, 4));
    for _ in 0..5 {
        sim.turn();
    }
    assert_eq!(sim.world.get::<GridPos>(w).unwrap().0, pt(8, 4));
    // Index and view already moved with it, without a frame.
    assert_eq!(sim.world.resource::<GridIndex>().position(w), Some(pt(8, 4)));
    assert!(!sim.world.get::<Viewer>(w).unwrap().sees(pt(12, 4)));
    assert!(sim.world.get::<Viewer>(w).unwrap().sees(pt(5, 4)));
}

#[test]
fn lights_shine_and_walls_cast_shadow() {
    let mut sim = sim();
    sim.world.insert_resource(GridLighting::new(rgb(10, 10, 10)));
    sim.world.spawn((GridPos(pt(5, 4)), GridLight::new(rgb(255, 200, 150), 8.0)));
    sim.frame(1.0 / 60.0);
    let l = sim.world.resource::<GridLighting>();
    assert!(l.brightness(pt(5, 4)) > 0.7);
    assert!(l.brightness(pt(8, 4)) > l.brightness(pt(16, 4)) + 0.2, "behind the wall stays dark");
    assert!(l.brightness(pt(16, 4)) < 0.1);
}

#[test]
fn draw_grid_shows_what_the_viewer_perceives() {
    let mut sim = sim();
    let me = sim.world.spawn((GridPos(pt(5, 4)), Viewer::new(30), GridGlyph::new('@', Rgba::WHITE).z(10))).id();
    sim.world.spawn((GridPos(pt(6, 4)), GridGlyph::new('$', rgb(255, 220, 0))));
    let hidden_rat = sim.world.spawn((GridPos(pt(14, 4)), GridGlyph::new('r', rgb(200, 100, 50)))).id();
    sim.frame(1.0 / 60.0);
    let mut cam = Camera2D::new(Rect::new(0, 0, 20, 10));
    cam.look_at_tile(pt(10, 5));
    let mut s = Grid::new(20, 10);
    draw_grid::<T>(&mut sim.world, &mut s, &cam, Some(me), &GridStyle::default());
    let glyph = |p: Point| s.get(p).unwrap().glyph;
    assert_eq!((glyph(pt(5, 4)), glyph(pt(6, 4)), glyph(pt(7, 4)), glyph(pt(10, 4))), ('@', '$', '.', '#'));
    assert_eq!(glyph(pt(14, 4)), ' ', "never seen: nothing drawn, the rat neither");

    // Without a viewer: everything.
    let mut s = Grid::new(20, 10);
    draw_grid::<T>(&mut sim.world, &mut s, &cam, None, &GridStyle::default());
    assert_eq!(s.get(pt(14, 4)).unwrap().glyph, 'r');

    // Seen, then out of view: remembered dim, the rat not shown.
    sim.world.get_mut::<GridPos>(me).unwrap().0 = pt(12, 4);
    sim.frame(1.0 / 60.0);
    sim.world.get_mut::<GridPos>(me).unwrap().0 = pt(5, 4);
    sim.frame(1.0 / 60.0);
    let mut s = Grid::new(20, 10);
    draw_grid::<T>(&mut sim.world, &mut s, &cam, Some(me), &GridStyle::default());
    let c = *s.get(pt(14, 4)).unwrap();
    assert_eq!(c.glyph, '.');
    assert!(c.fg.luminance() < T::Floor.look().fg.luminance() * 0.5);
    let _ = hidden_rat;
}

#[test]
fn grid_entities_take_their_place_in_3d() {
    let mut sim = sim();
    sim.world.insert_resource(GridSpace { origin: Vec3::new(-10.0, 0.0, 0.0), ..GridSpace::new(2.0) });
    let e = sim.world.spawn((GridPos(pt(3, 4)), Transform::from_xyz(0.0, 1.5, 0.0))).id();
    sim.frame(1.0 / 60.0);
    let at = sim.world.get::<GlobalTransform>(e).unwrap().translation();
    assert_eq!(at, Vec3::new(-10.0 + 7.0, 1.5, 9.0));
    let space = *sim.world.resource::<GridSpace>();
    assert_eq!(space.cell_at(at), pt(3, 4));

    // A step glides there over a few frames.
    sim.world.get_mut::<GridPos>(e).unwrap().0 = pt(4, 4);
    sim.frame(1.0 / 60.0);
    let x = sim.world.get::<GlobalTransform>(e).unwrap().translation().x;
    assert!(x > -3.0 && x < -1.0, "{x}");
    for _ in 0..60 {
        sim.frame(1.0 / 60.0);
    }
    assert_eq!(sim.world.get::<GlobalTransform>(e).unwrap().translation(), Vec3::new(-1.0, 1.5, 9.0));
}

#[test]
fn grid_components_go_in_scenes() {
    let mut sim = sim();
    let reg = SceneRegistry::new();
    let torch = sim
        .world
        .spawn((
            GridPos(pt(2, 3)),
            GridGlyph::new('!', rgb(255, 160, 40)).bg(rgb(40, 10, 0)).z(2),
            GridLight::new(rgb(255, 140, 60), 6.5).flicker(0.15),
            BlocksSight,
        ))
        .id();
    let text = reg.save(&reg.capture(&sim.world, &[torch])).unwrap();
    assert!(text.contains("#ffa028"), "{text}");
    let back = reg.load(&text).unwrap();
    let mut other = World::new();
    let e = back.spawn(&mut other)[0];
    assert_eq!(other.get::<GridPos>(e), sim.world.get::<GridPos>(torch));
    assert_eq!(other.get::<GridGlyph>(e), sim.world.get::<GridGlyph>(torch));
    assert_eq!(other.get::<GridLight>(e), sim.world.get::<GridLight>(torch));
    assert!(other.get::<BlocksSight>(e).is_some());
}

mod art2d {
    use super::*;
    use ae_world::grid_art::mirrored;
    use ae_world::{Clip, GridArt, GridSlide, GridSprite, SpriteSheet, art, art_bg, draw_grid_art};
    use std::sync::Arc;

    fn tile_art() -> GridArt<T> {
        GridArt::new(pt(4, 2), |g, t| {
            let (glyph, bg) = if t.tile == T::Wall { ('#', rgb(60, 50, 40)) } else { ('.', rgb(20, 20, 20)) };
            g.fill(g.rect(), Cell::new(glyph, Rgba::WHITE, bg));
        })
    }

    fn sheet() -> Arc<SpriteSheet> {
        let man = art(&[" o ", "/|>", "/ \\"], &[], &[('w', Rgba::WHITE)]);
        let step = art(&[" o ", "/|>", " | "], &[], &[('w', Rgba::WHITE)]);
        Arc::new(
            SpriteSheet::new()
                .with("idle", Clip::new(vec![man.clone()], 1.0, pt(1, 2)))
                .with("walk", Clip::new(vec![step], 1.0, pt(1, 2))),
        )
    }

    #[test]
    fn art_and_mirroring() {
        let g = art_bg(&["(o>", " | "], &["sss"], &["  s"], &[('w', Rgba::WHITE), ('s', rgb(200, 150, 120))]);
        assert_eq!(g.get(pt(2, 0)).unwrap().bg, rgb(200, 150, 120));
        assert_eq!(g.get(pt(0, 1)).unwrap().bg.a, 0, "transparent where no background is given");
        let m = mirrored(&g);
        let row: String = (0..3).map(|x| m.get(pt(x, 0)).unwrap().glyph).collect();
        assert_eq!(row, "<o)");
    }

    #[test]
    fn sprites_slide_walk_and_turn() {
        let mut sim = sim();
        let e = sim.world.spawn((GridPos(pt(5, 4)), GridSprite::new(sheet()), GridSlide::default())).id();
        sim.frame(1.0 / 60.0);
        sim.world.get_mut::<GridPos>(e).unwrap().0 = pt(4, 4);
        sim.frame(1.0 / 60.0);
        let slide = sim.world.get::<GridSlide>(e).unwrap().position().unwrap();
        assert!(slide.x < 5.0 && slide.x > 4.0, "{slide}");
        assert!(sim.world.get::<GridSprite>(e).unwrap().left, "turned to face left");
        for _ in 0..60 {
            sim.frame(1.0 / 60.0);
        }
        assert_eq!(sim.world.get::<GridSlide>(e).unwrap().position().unwrap().x, 4.0);
    }

    #[test]
    fn sprites_draw_over_their_tiles_and_the_lower_one_stands_in_front() {
        let mut sim = sim();
        let front = sim.world.spawn((GridPos(pt(5, 8)), GridSprite::new(sheet()))).id();
        sim.world.spawn((GridPos(pt(5, 7)), GridSprite::new(sheet())));
        sim.frame(1.0 / 60.0);
        let mut s = Grid::new(40, 20);
        let focus = ae_world::glam::Vec2::new(5.0, 8.0);
        draw_grid_art::<T>(
            &mut sim.world,
            &mut s,
            Rect::new(0, 0, 40, 20),
            focus,
            &tile_art(),
            None,
            &GridStyle::default(),
        );
        // The focus tile (5, 8) is centered: it spans x 18..21, y 9..10, the
        // feet at (20, 10). The figure is 3 rows: head at y 8, over the tile
        // above.
        let glyph = |x, y| s.get(pt(x, y)).unwrap().glyph;
        assert_eq!((glyph(20, 8), glyph(20, 9), glyph(19, 10)), ('o', '|', '/'));
        // Transparent art lets the floor through; the wall row below stays.
        assert_eq!(glyph(20, 10), '.');
        assert_eq!(glyph(20, 11), '#');
        // The one behind (row 7, feet at y 8): its legs meet the front one's
        // head row; the front one is drawn later and wins where it has art,
        // the legs show where it's transparent.
        assert_eq!((glyph(19, 8), glyph(21, 8)), ('/', '\\'));
        assert_eq!(glyph(20, 6), 'o');
        let _ = front;
    }
}
