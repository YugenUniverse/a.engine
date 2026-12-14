use super::*;
use aengine::gpu3d::MeshId;
use aengine::raster::Material;
use aengine::raster::glam::Vec3;
use aengine::world::prelude::{LightSource, MeshDraw};
use serde::{Deserialize, Serialize};

const SIZE: (i32, i32) = (120, 40);

#[derive(Component, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Lantern {
    lit: bool,
    brightness: f32,
    mood: Mood,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
enum Mood {
    #[default]
    Calm,
    Eerie(f32),
}

/// Drives an editor as a person would: mouse and keys, a frame at a time.
struct Bench {
    world: World,
    registry: SceneRegistry,
    camera: Camera3D,
    ed: Editor,
    screen: Grid,
    mouse: Point,
    buttons: [bool; 3],
    crate_: Entity,
    lamp: Entity,
    outsider: Entity,
}

impl Bench {
    /// A crate (a mesh, a lantern) with a lamp under it, a ball, and an
    /// entity of the game's own that isn't in the scene.
    fn new() -> Self {
        let mut world = World::new();
        let mut registry = SceneRegistry::new();
        registry.register_default::<Lantern>("Lantern");
        let crate_ = world
            .spawn((
                Transform::default(),
                Name::new("crate"),
                InScene,
                MeshDraw::new(MeshId::from_index(0), Material::color(Vec3::new(0.6, 0.4, 0.2))),
                Lantern::default(),
            ))
            .id();
        let lamp = world
            .spawn((Transform::from_xyz(0.0, 1.0, 0.0), Name::new("lamp"), ChildOf(crate_), LightSource::default()))
            .id();
        world.spawn((Transform::from_xyz(3.0, 0.0, 0.0), Name::new("ball"), InScene));
        let outsider = world.spawn((Transform::from_xyz(0.0, 20.0, 0.0), Name::new("game camera"))).id();
        let mut b = Self {
            world,
            registry,
            camera: Camera3D::default(),
            ed: Editor::new(),
            screen: Grid::new(SIZE.0, SIZE.1),
            mouse: pt(60, 20),
            buttons: [false; 3],
            crate_,
            lamp,
            outsider,
        };
        b.ed.orbit = Orbit { distance: 8.0, yaw: 0.0, pitch: -0.4, ..Orbit::default() };
        b.step(vec![]);
        b
    }

    fn aspect(&self) -> f32 {
        // Cells twice as tall as wide.
        let v = self.layout().view;
        v.w as f32 / (v.h as f32 * 2.0)
    }

    fn step(&mut self, events: Vec<Event>) {
        let input = EditInput { events, mouse: Some(self.mouse), buttons: self.buttons };
        let aspect = self.aspect();
        let mut s = Scene { world: &mut self.world, registry: &self.registry, camera: &mut self.camera, aspect };
        self.screen.fill(self.screen.rect(), Cell::new(' ', Rgba::WHITE, Rgba::BLACK));
        self.ed.frame(&mut s, &input, &mut self.screen, 1.0 / 60.0);
    }

    /// Runs `f` on the scene as the editor sees it.
    fn with<R>(&mut self, f: impl FnOnce(&mut Editor, &mut Scene) -> R) -> R {
        let aspect = self.aspect();
        let mut s = Scene { world: &mut self.world, registry: &self.registry, camera: &mut self.camera, aspect };
        f(&mut self.ed, &mut s)
    }

    fn layout(&self) -> Layout {
        Layout::new(self.screen.size())
    }

    fn mouse_to(&mut self, p: Point) {
        self.mouse = p;
        let kind = if self.buttons[0] { MouseKind::Drag(MouseButton::Left) } else { MouseKind::Move };
        self.step(vec![Event::Mouse(MouseEvent { pos: p, kind, mods: Mods::empty() })]);
    }

    fn press_at(&mut self, p: Point, button: usize) {
        self.mouse = p;
        self.buttons[button] = true;
        let b = [MouseButton::Left, MouseButton::Right, MouseButton::Middle][button];
        self.step(vec![Event::Mouse(MouseEvent { pos: p, kind: MouseKind::Down(b), mods: Mods::empty() })]);
    }

    fn release(&mut self, button: usize) {
        self.buttons[button] = false;
        let b = [MouseButton::Left, MouseButton::Right, MouseButton::Middle][button];
        let pos = self.mouse;
        self.step(vec![Event::Mouse(MouseEvent { pos, kind: MouseKind::Up(b), mods: Mods::empty() })]);
    }

    fn click(&mut self, p: Point) {
        self.press_at(p, 0);
        self.release(0);
    }

    fn drag(&mut self, a: Point, b: Point) {
        self.press_at(a, 0);
        for p in line(a, b).into_iter().skip(1) {
            self.mouse_to(p);
        }
        self.release(0);
    }

    fn key(&mut self, key: Key, mods: Mods) {
        self.step(vec![Event::Key(KeyEvent { key, mods, state: KeyState::Pressed })]);
    }

    fn ctrl(&mut self, c: char) {
        self.key(Key::Char(c), Mods::CTRL);
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.key(Key::Char(c), Mods::empty());
        }
    }

    fn row(&self, r: Rect, y: i32) -> String {
        (r.x..r.x + r.w).map(|x| self.screen.get(pt(x, y)).map_or(' ', |c| c.glyph)).collect()
    }

    /// The first row of panel `r` holding `text`.
    fn find(&self, r: Rect, text: &str) -> Option<Point> {
        (r.y..r.y + r.h).find_map(|y| {
            let row = self.row(r, y);
            row.find(text).map(|i| pt(r.x + row[..i].chars().count() as i32, y))
        })
    }

    fn lantern(&self) -> Lantern {
        self.world.get::<Lantern>(self.crate_).unwrap().clone()
    }

    fn t(&self, e: Entity) -> Transform {
        *self.world.get::<Transform>(e).unwrap()
    }

    /// The cell of the gizmo's handle for `axis` (0 x, 1 y, 2 z).
    fn handle(&self, axis: usize) -> Point {
        let v = self.layout().view;
        (v.y..v.bottom() + 1)
            .flat_map(|y| (v.x..v.right() + 1).map(move |x| pt(x, y)))
            .find(|&p| self.screen.get(p).is_some_and(|c| c.bg == gizmo::AXIS_COLORS[axis] && c.glyph != ' '))
            .expect("the handle is drawn")
    }
}

#[test]
fn the_hierarchy_lists_the_scene_and_the_inspector_its_parts() {
    let mut b = Bench::new();
    let h = b.layout().hierarchy;
    let crate_row = b.find(h, "crate").expect("the crate is listed");
    let lamp_row = b.find(h, "lamp").expect("the lamp is listed");
    assert_eq!(lamp_row.y, crate_row.y + 1, "under the crate");
    assert_eq!(lamp_row.x, crate_row.x + 2, "indented");
    assert!(b.find(h, "ball").is_some());
    assert!(b.find(h, "game camera").is_none(), "the game's own entity isn't in the scene");
    b.type_text("a");
    assert!(b.find(h, "game camera").is_some(), "a: everything");
    b.type_text("a");

    let i = b.layout().inspector;
    assert!(b.find(i, "nothing selected").is_some());
    b.click(lamp_row);
    assert_eq!(b.ed.selected, Some(b.lamp));
    for part in ["name", "lamp", "Transform", "translation", "LightSource", "range"] {
        assert!(b.find(i, part).is_some(), "the inspector shows {part}");
    }
    // Folding the crate hides the lamp.
    b.click(pt(h.x + 1, crate_row.y));
    assert!(b.find(h, "lamp").is_none(), "folded");
}

#[test]
fn the_gizmo_moves_turns_and_scales_and_undo_puts_it_back() {
    let mut b = Bench::new();
    b.ed.selected = Some(b.crate_);
    b.step(vec![]);
    // Along x: drag the x handle further out to the right.
    let x = b.handle(0);
    b.drag(x, x + pt(8, 0));
    let t = b.t(b.crate_);
    assert!(t.translation.x > 0.3, "moved along x: {:?}", t.translation);
    assert!(t.translation.y.abs() < 1e-4 && t.translation.z.abs() < 1e-4, "only along x: {:?}", t.translation);
    assert!(b.ed.dirty);
    // The lamp under it went along.
    let lamp = world_pos(&b.world, b.lamp).unwrap();
    assert!((lamp.x - t.translation.x).abs() < 1e-4);

    b.ctrl('z');
    assert_eq!(b.t(b.crate_), Transform::default(), "undone");
    b.ctrl('y');
    assert_eq!(b.t(b.crate_), t, "redone");
    b.ctrl('z');

    // Nudges: one step each, undone one at a time.
    b.key(Key::PageUp, Mods::empty());
    b.key(Key::PageUp, Mods::SHIFT);
    assert!((b.t(b.crate_).translation.y - 1.1).abs() < 1e-4);
    b.ctrl('z');
    assert!((b.t(b.crate_).translation.y - 0.1).abs() < 1e-4);
    b.ctrl('z');

    // Turn: the y handle turns around y.
    b.type_text("e");
    let y = b.handle(1);
    b.drag(y, y + pt(6, 0));
    let r = b.t(b.crate_).rotation;
    let (axis, angle) = r.to_axis_angle();
    assert!(angle.abs() > 0.1 && axis.y.abs() > 0.99, "turned around y: {axis:?} {angle}");

    // Scale: the x handle stretches x alone.
    b.type_text("r");
    b.step(vec![]);
    let sx = b.handle(0);
    let out = {
        let c = b.with(|_, s| gizmo::to_screen(s, &Layout::new(pt(SIZE.0, SIZE.1)), Vec3::ZERO).unwrap());
        let d = Vec2::new(sx.x as f32 - c.x, sx.y as f32 - c.y).normalize() * 6.0;
        sx + pt(d.x.round() as i32, d.y.round() as i32)
    };
    b.drag(sx, out);
    let s = b.t(b.crate_).scale;
    assert!(s.x > 1.2 && s.y == 1.0 && s.z == 1.0, "stretched along x: {s:?}");
    b.ctrl('z');
    b.ctrl('z');
    assert_eq!(b.t(b.crate_), Transform::default(), "all undone");
}

use aengine::raster::glam::Vec2;

#[test]
fn fields_are_dragged_switched_and_typed() {
    let mut b = Bench::new();
    b.ed.selected = Some(b.crate_);
    b.step(vec![]);
    let i = b.layout().inspector;
    let value_x = i.x + 1 + inspector::VALUE_X;

    // A number dragged: a step a cell.
    let row = b.find(i, "brightness").unwrap();
    b.drag(pt(value_x, row.y), pt(value_x + 4, row.y));
    assert!((b.lantern().brightness - 0.2).abs() < 1e-5, "{:?}", b.lantern());
    b.ctrl('z');
    assert_eq!(b.lantern().brightness, 0.0, "one undo for the whole drag");

    // A number clicked: typed.
    b.click(pt(value_x, row.y));
    assert!(b.ed.inspector.typing());
    b.key(Key::Backspace, Mods::empty());
    b.type_text("2.5");
    b.key(Key::Enter, Mods::empty());
    assert_eq!(b.lantern().brightness, 2.5);

    // A switch clicked.
    let lit = b.find(i, "lit").unwrap();
    b.click(pt(value_x, lit.y));
    assert!(b.lantern().lit);

    // Anything else typed as RON: a variant with a value.
    let mood = b.find(i, "mood").unwrap();
    b.click(pt(value_x, mood.y));
    for _ in 0.."Calm".len() {
        b.key(Key::Backspace, Mods::empty());
    }
    b.type_text("Eerie(0.5)");
    b.key(Key::Enter, Mods::empty());
    assert_eq!(b.lantern().mood, Mood::Eerie(0.5));
    // A mistake changes nothing, and says what's wrong.
    let mood = b.find(i, "mood").unwrap();
    b.click(pt(value_x, mood.y));
    for _ in 0..20 {
        b.key(Key::Backspace, Mods::empty());
    }
    b.type_text("Wobbly");
    b.key(Key::Enter, Mods::empty());
    assert_eq!(b.lantern().mood, Mood::Eerie(0.5));
    assert!(b.ed.message().is_some_and(|m| m.contains("Lantern")), "{:?}", b.ed.message());

    // Undo walks back: the mood, the switch, the typed number.
    b.ctrl('z');
    b.ctrl('z');
    b.ctrl('z');
    assert_eq!(b.lantern(), Lantern::default());

    // The transform's rows: rotation in degrees.
    let rot = b.find(i, "rotation").unwrap();
    b.click(pt(value_x + 1, rot.y));
    for _ in 0..4 {
        b.key(Key::Backspace, Mods::empty());
    }
    b.type_text("90");
    b.key(Key::Enter, Mods::empty());
    let (axis, angle) = b.t(b.crate_).rotation.to_axis_angle();
    assert!(
        (angle - std::f32::consts::FRAC_PI_2).abs() < 1e-4 && axis.y > 0.99,
        "a quarter turn (yaw) {axis:?} {angle}"
    );

    // A group typed whole as RON: fields at their defaults (not shown)
    // set this way.
    let material = b.find(i, "material").unwrap();
    b.click(pt(value_x, material.y));
    let text = b.ed.inspector.edit.as_ref().unwrap().text.clone();
    assert!(text.contains("color"), "{text}");
    for _ in 0..text.chars().count() {
        b.key(Key::Backspace, Mods::empty());
    }
    b.type_text("(color: (0.1, 0.2, 0.3), specular: 0.5)");
    b.key(Key::Enter, Mods::empty());
    let m = b.world.get::<MeshDraw>(b.crate_).unwrap().material;
    assert_eq!((m.color, m.specular), (Vec3::new(0.1, 0.2, 0.3), 0.5), "{:?}", b.ed.message());
    b.ctrl('z');
    assert_eq!(b.world.get::<MeshDraw>(b.crate_).unwrap().material.specular, Material::default().specular);

    // Components removed and added.
    let header = b.find(i, "Lantern").unwrap();
    b.click(pt(i.right() - 1, header.y));
    assert!(b.world.get::<Lantern>(b.crate_).is_none(), "removed");
    b.ctrl('z');
    assert_eq!(b.lantern(), Lantern::default(), "back");
    b.ed.selected = Some(b.lamp);
    b.type_text("+");
    match &b.ed.dialog {
        Some(Dialog::Add { names, .. }) => {
            assert!(names.contains(&"Lantern".to_string()) && !names.contains(&"LightSource".to_string()))
        }
        d => panic!("{d:?}"),
    }
    let k = match &b.ed.dialog {
        Some(Dialog::Add { names, .. }) => names.iter().position(|n| n == "Lantern").unwrap(),
        _ => unreachable!(),
    };
    for _ in 0..k {
        b.key(Key::Down, Mods::empty());
    }
    b.key(Key::Enter, Mods::empty());
    assert!(b.ed.dialog.is_none());
    assert_eq!(b.world.get::<Lantern>(b.lamp), Some(&Lantern::default()), "added");
}

#[test]
fn entities_are_made_copied_deleted_and_brought_back() {
    let mut b = Bench::new();
    let roots = |b: &mut Bench| Editor::roots(&mut b.world).len();
    assert_eq!(roots(&mut b), 2);

    b.ed.selected = Some(b.crate_);
    b.ctrl('d');
    assert_eq!(roots(&mut b), 3, "copied");
    let copy = b.ed.selected.unwrap();
    assert_ne!(copy, b.crate_);
    assert_eq!(children(&b.world, copy).len(), 1, "with its lamp");
    assert!((b.t(copy).translation.x - 1.0).abs() < 1e-5, "beside it");

    // Delete the crate (and its lamp), then bring them back.
    b.world.get_mut::<Lantern>(b.crate_).unwrap().brightness = 0.7;
    b.ed.selected = Some(b.crate_);
    b.key(Key::Delete, Mods::empty());
    assert!(b.world.get_entity(b.crate_).is_err() && b.world.get_entity(b.lamp).is_err());
    assert_eq!(roots(&mut b), 2);
    b.ctrl('z');
    assert_eq!(roots(&mut b), 3, "back");
    let back = b.ed.selected.unwrap();
    assert_eq!(b.world.get::<Lantern>(back).unwrap().brightness, 0.7);
    let lamp = children(&b.world, back);
    assert_eq!(lamp.len(), 1);
    assert!(b.world.get::<LightSource>(lamp[0]).is_some());
    assert!(b.world.get::<InScene>(back).is_some(), "still in the scene");

    // Edits made to it before the delete undo on the one brought back.
    b.ed.set_transform(
        &mut Scene { world: &mut b.world, registry: &b.registry, camera: &mut b.camera, aspect: 1.0 },
        back,
        Transform::from_xyz(5.0, 0.0, 0.0),
    );
    b.ctrl('z');
    assert_eq!(b.t(back), Transform::default());
    b.ctrl('z'); // the copy, unmade
    assert_eq!(roots(&mut b), 2);
    b.ctrl('y');
    assert_eq!(roots(&mut b), 3, "remade");

    // New ones: at the orbit's target, or under the selection.
    b.ed.selected = Some(back);
    b.type_text("N");
    let child = b.ed.selected.unwrap();
    assert_eq!(b.world.get::<ChildOf>(child).map(|c| c.parent()), Some(back));
    b.key(Key::Escape, Mods::empty());
    b.type_text("n");
    let root = b.ed.selected.unwrap();
    assert!(b.world.get::<InScene>(root).is_some() && b.world.get::<ChildOf>(root).is_none());

    // Hidden and shown.
    b.type_text("h");
    assert!(b.world.get::<aengine::world::prelude::Hidden>(root).is_some());
    b.ctrl('z');
    assert!(b.world.get::<aengine::world::prelude::Hidden>(root).is_none());

    // Named.
    b.key(Key::F(2), Mods::empty());
    for _ in 0..10 {
        b.key(Key::Backspace, Mods::empty());
    }
    b.type_text("well");
    b.key(Key::Enter, Mods::empty());
    assert_eq!(b.world.get::<Name>(root).map(|n| n.as_str()), Some("well"));
    b.ctrl('z');
    assert_eq!(b.world.get::<Name>(root).map(|n| n.as_str()), Some("entity"));
}

#[test]
fn the_scene_saves_and_opens_leaving_the_game_alone() {
    let mut b = Bench::new();
    let path = std::env::temp_dir().join(format!("ae_editor_test_{}.ron", std::process::id()));
    b.world.get_mut::<Transform>(b.lamp).unwrap().translation.y = 2.5;
    b.world.get_mut::<Lantern>(b.crate_).unwrap().mood = Mood::Eerie(1.5);
    b.ed.dirty = true;
    assert!(b.with(|ed, s| ed.save_to(s, path.clone())));
    assert!(!b.ed.dirty);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("crate") && text.contains("Eerie(1.5)") && !text.contains("game camera"), "{text}");

    // Change it, then open the file again: the scene as saved, the game's
    // entity untouched, undo started afresh.
    b.ed.selected = Some(b.crate_);
    b.key(Key::Delete, Mods::empty());
    b.ctrl('o');
    assert!(matches!(b.ed.dialog, Some(Dialog::Open { .. })));
    b.type_text(&path.display().to_string());
    b.key(Key::Enter, Mods::empty());
    assert!(b.ed.dialog.is_none(), "{:?}", b.ed.message());
    assert_eq!(Editor::roots(&mut b.world).len(), 2);
    assert!(b.world.get_entity(b.outsider).is_ok(), "the game's own entity stays");
    let mut q = b.world.query::<(Entity, &Lantern)>();
    let (c, lantern) = q.iter(&b.world).next().map(|(e, l)| (e, l.clone())).unwrap();
    assert_eq!(lantern.mood, Mood::Eerie(1.5));
    assert!((world_pos(&b.world, children(&b.world, c)[0]).unwrap().y - 2.5).abs() < 1e-5);
    b.ctrl('z');
    assert_eq!(b.ed.message(), Some("nothing to undo"));
    std::fs::remove_file(&path).ok();
}

#[test]
fn clicking_in_the_view_picks_what_is_there() {
    let mut b = Bench::new();
    let l = b.layout();
    let ball = b.with(|_, s| gizmo::to_screen(s, &l, Vec3::new(3.0, 0.0, 0.0)).unwrap());
    let at = pt(ball.x.floor() as i32, ball.y.floor() as i32);
    assert!(l.view.contains(at));
    b.click(at);
    assert_eq!(b.world.get::<Name>(b.ed.selected.unwrap()).unwrap().as_str(), "ball");
    // Empty ground: nothing.
    b.click(pt(l.view.x + 2, l.view.y + 2));
    assert_eq!(b.ed.selected, None);
    // The game's own entities aren't picked unless everything is shown.
    let cam = b.with(|_, s| gizmo::to_screen(s, &l, Vec3::new(0.0, 20.0, 0.0)));
    if let Some(cam) = cam.map(|c| pt(c.x as i32, c.y as i32)).filter(|&c| l.view.contains(c)) {
        b.click(cam);
        assert_ne!(b.ed.selected, Some(b.outsider));
    }
    // The orbit: a right drag turns the camera.
    let yaw = b.ed.orbit.yaw;
    b.press_at(pt(60, 20), 1);
    b.mouse = pt(70, 20);
    b.buttons[1] = true;
    b.step(vec![]);
    b.release(1);
    assert!(b.ed.orbit.yaw != yaw, "orbited");
}
