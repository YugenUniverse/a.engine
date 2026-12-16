use super::*;
use aengine::gpu3d::MeshId;
use aengine::raster::Material;
use aengine::raster::glam::Vec3;
use aengine::world::prelude::{LightSource, MeshDraw};
use aengine::world::{CameraKey, CameraTrack, TerrainPatch};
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
        self.press_with(p, button, Mods::empty());
    }

    fn press_with(&mut self, p: Point, button: usize, mods: Mods) {
        self.mouse = p;
        self.buttons[button] = true;
        let b = [MouseButton::Left, MouseButton::Right, MouseButton::Middle][button];
        self.step(vec![Event::Mouse(MouseEvent { pos: p, kind: MouseKind::Down(b), mods })]);
    }

    /// Holds the left button at `p` for `frames` frames (a brush stroke).
    fn hold(&mut self, p: Point, frames: usize, mods: Mods) {
        self.press_with(p, 0, mods);
        for _ in 0..frames {
            self.step(vec![]);
        }
        self.release(0);
    }

    /// A terrain patch in the scene, 12 m wide, flat at 0.
    fn add_patch(&mut self) -> Entity {
        self.world
            .spawn((
                Transform::default(),
                Name::new("ground"),
                InScene,
                TerrainPatch::flat(12.0, 25, Material::default()),
            ))
            .id()
    }

    /// The palette: a post (with a cap under it) standing 0.5 up.
    fn add_palette(&mut self) {
        let mut w = World::new();
        let post = w.spawn((Transform::from_xyz(0.0, 0.5, 0.0), Name::new("post"), Lantern::default())).id();
        w.spawn((Transform::from_xyz(0.0, 0.5, 0.0), Name::new("cap"), ChildOf(post)));
        self.ed.palette = vec![PaletteItem::new("post", self.registry.capture(&w, &[post]))];
    }

    fn view_centre(&self) -> Point {
        let v = self.layout().view;
        pt(v.x + v.w / 2, v.y + v.h / 2)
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

#[test]
fn the_palette_places_things_on_the_ground() {
    let mut b = Bench::new();
    b.add_palette();
    let patch = b.add_patch();
    b.world.get_mut::<TerrainPatch>(patch).unwrap().raise(0.0, 0.0, 6.0, 1.0);
    b.step(vec![]);
    // Placing with nothing chosen says so.
    b.type_text("p");
    b.click(b.view_centre());
    assert!(b.ed.message().is_some_and(|m| m.contains("palette")));
    // Choose in the palette, click on the ground.
    let row = b.find(b.layout().palette, "post").unwrap();
    b.click(row);
    assert_eq!((b.ed.chosen, b.ed.tool), (Some(0), Tool::Place));
    let roots = Editor::roots(&mut b.world).len();
    b.click(b.view_centre());
    assert_eq!(Editor::roots(&mut b.world).len(), roots + 1);
    let post = b.ed.selected.unwrap();
    assert_eq!(b.world.get::<Name>(post).unwrap().as_str(), "post");
    assert_eq!(children(&b.world, post).len(), 1, "with its cap");
    let at = world_pos(&b.world, post).unwrap();
    let ground = ground_height(&mut b.world, at.x, at.z);
    assert!(ground > 0.3, "on the raised ground: {ground}");
    assert!((at.y - ground - 0.5).abs() < 0.02, "standing on it, as the prefab stands: {at:?} {ground}");
    b.ctrl('z');
    assert_eq!(Editor::roots(&mut b.world).len(), roots, "one undo");
}

#[test]
fn brushes_shape_and_paint_the_ground_a_stroke_an_undo() {
    let mut b = Bench::new();
    let patch = b.add_patch();
    b.step(vec![]);
    let centre = b.view_centre();
    let at = b.with(|_, s| build::hit_at(s, &Layout::new(pt(SIZE.0, SIZE.1)), centre)).unwrap();
    let h = |b: &Bench| b.world.get::<TerrainPatch>(patch).unwrap().height_at(at.x, at.z);

    b.type_text("t");
    assert_eq!(b.ed.tool, Tool::Sculpt);
    // The brush's ring shows on the ground under the mouse.
    b.mouse_to(centre);
    let v = b.layout().view;
    let ring = (v.y..=v.bottom()).flat_map(|y| (v.x..=v.right()).map(move |x| pt(x, y)));
    assert!(ring.filter(|&p| b.screen.get(p).is_some_and(|c| c.glyph == '·')).count() > 20, "a ring");
    b.hold(centre, 30, Mods::empty());
    let raised = h(&b);
    assert!(raised > 0.3, "raised: {raised}");
    let far = b.world.get::<TerrainPatch>(patch).unwrap().height_at(at.x + 4.0, at.z);
    assert_eq!(far, 0.0, "only under the brush");
    // The status bar names the brush.
    assert!(b.find(b.layout().status, "[1]raise").is_some());

    b.type_text("2");
    b.hold(centre, 10, Mods::empty());
    assert!(h(&b) < raised, "lowered");
    b.ctrl('z');
    assert!((h(&b) - raised).abs() < 1e-6, "a stroke undoes whole");
    b.type_text("4");
    b.hold(centre + pt(3, 0), 30, Mods::empty());
    b.ctrl('z');
    b.ctrl('z');
    assert_eq!(h(&b), 0.0, "back to flat");
    b.ctrl('y');
    assert!((h(&b) - raised).abs() < 1e-6, "redone");

    // A bigger brush reaches further.
    let r = b.ed.brush.radius;
    b.type_text("]]");
    assert!(b.ed.brush.radius > r);

    // Paint layer 3 under the brush.
    b.type_text("g3");
    assert_eq!((b.ed.tool, b.ed.brush.layer), (Tool::Paint, 2));
    b.hold(centre, 30, Mods::empty());
    let w = b.world.get::<TerrainPatch>(patch).unwrap().weights_at(at.x - 0.0, at.z);
    assert!(w.z > 0.8, "painted: {w:?}");
    b.ctrl('z');
    let w = b.world.get::<TerrainPatch>(patch).unwrap().weights_at(at.x, at.z);
    assert!(w.z < 0.01, "unpainted: {w:?}");
}

#[test]
fn scattering_strews_things_apart_and_clears_them() {
    let mut b = Bench::new();
    b.add_palette();
    b.add_patch();
    b.ed.chosen = Some(0);
    b.step(vec![]);
    let roots = Editor::roots(&mut b.world).len();
    b.type_text("s");
    b.hold(b.view_centre(), 90, Mods::empty());
    let group = Editor::roots(&mut b.world)
        .into_iter()
        .find(|&e| b.world.get::<Name>(e).is_some_and(|n| n.as_str() == "scattered post"))
        .expect("a group for them");
    let posts = children(&b.world, group);
    assert!(posts.len() >= 3, "strewn: {}", posts.len());
    let at: Vec<Vec3> = posts.iter().map(|&e| world_pos(&b.world, e).unwrap()).collect();
    for (i, a) in at.iter().enumerate() {
        assert!((a.y - 0.5 * b.world.get::<Transform>(posts[i]).unwrap().scale.y).abs() < 0.01, "on the ground: {a:?}");
        for c in &at[i + 1..] {
            assert!((a.x - c.x).hypot(a.z - c.z) >= b.ed.brush.spacing * 0.99, "kept apart");
        }
    }
    // Shift clears them; undo brings them back; undo again unmakes all.
    b.hold(b.view_centre(), 2, Mods::SHIFT);
    assert!(children(&b.world, group).len() < posts.len(), "cleared");
    b.ctrl('z');
    assert_eq!(children(&b.world, group).len(), posts.len(), "back");
    b.ctrl('z');
    assert_eq!(Editor::roots(&mut b.world).len(), roots, "the whole stroke, group and all, undone");
    b.ctrl('y');
    assert_eq!(Editor::roots(&mut b.world).len(), roots + 1);
}

#[test]
fn play_then_stop_brings_the_scene_back() {
    let mut b = Bench::new();
    // An edit before play stays undoable after.
    b.ed.selected = Some(b.crate_);
    b.key(Key::PageUp, Mods::empty());
    b.key(Key::F(5), Mods::empty());
    assert!(b.ed.playing());
    assert!(b.find(b.layout().top, "playing").is_some());

    // The game moves things, removes the ball; an edit is made while playing.
    b.world.get_mut::<Transform>(b.crate_).unwrap().translation.x = 9.0;
    let ball = b.world.query::<(Entity, &Name)>().iter(&b.world).find(|(_, n)| n.as_str() == "ball").unwrap().0;
    b.world.despawn(ball);
    b.world.get_mut::<Lantern>(b.crate_).unwrap().lit = true;
    b.ed.selected = Some(b.lamp);
    b.key(Key::Delete, Mods::empty());
    b.world.spawn((Transform::default(), Name::new("spark"), InScene));

    b.key(Key::F(5), Mods::empty());
    assert!(!b.ed.playing());
    let names: Vec<String> =
        Editor::roots(&mut b.world).into_iter().map(|e| b.world.get::<Name>(e).unwrap().as_str().to_string()).collect();
    assert_eq!(names, ["crate", "ball"], "as it was");
    let crate_ = b.ed.selected.unwrap();
    assert_eq!(b.world.get::<Name>(crate_).unwrap().as_str(), "crate", "the selection carried over");
    assert!((b.t(crate_).translation.y - 0.1).abs() < 1e-5 && b.t(crate_).translation.x == 0.0);
    assert!(!b.world.get::<Lantern>(crate_).unwrap().lit);
    assert_eq!(children(&b.world, crate_).len(), 1, "the lamp is back");
    assert!(b.world.get_entity(b.outsider).is_ok(), "the game's own entity untouched");
    b.ctrl('z');
    assert_eq!(b.t(crate_).translation.y, 0.0, "the edit from before play undoes on the entity brought back");
    b.ctrl('z');
    assert_eq!(b.ed.message(), Some("nothing to undo"), "edits made while playing went with it");
}

#[test]
fn camera_keys_are_taken_from_the_view_and_played() {
    let mut b = Bench::new();
    b.ed.orbit = Orbit { distance: 6.0, yaw: 0.3, pitch: -0.3, ..Orbit::default() };
    b.step(vec![]);
    b.type_text("c");
    let k1 = b.ed.selected.unwrap();
    let track = b.world.get::<ChildOf>(k1).unwrap().parent();
    assert!(b.world.get::<CameraTrack>(track).is_some() && b.world.get::<InScene>(track).is_some());
    let first_view = b.camera;
    b.ed.orbit = Orbit { distance: 9.0, yaw: -1.2, pitch: -0.6, ..Orbit::default() };
    b.step(vec![]);
    b.type_text("c");
    let k2 = b.ed.selected.unwrap();
    assert_eq!(b.world.get::<ChildOf>(k2).unwrap().parent(), track, "on the same track");
    assert_eq!(b.world.get::<CameraKey>(k2).unwrap().time, 2.0);
    assert!(b.find(b.layout().hierarchy, "key 2").is_some());

    // Preview: the camera runs the track, from the first view to the last.
    b.type_text("v");
    let at_start = b.camera;
    assert!(
        at_start.position.distance(first_view.position) < 1e-3,
        "{:?} {:?}",
        at_start.position,
        first_view.position
    );
    assert!(b.find(b.layout().top, "track").is_some());
    for _ in 0..60 {
        b.step(vec![]);
    }
    assert!(b.camera.position.distance(first_view.position) > 0.5, "moving");
    for _ in 0..80 {
        b.step(vec![]);
    }
    assert_eq!(b.ed.preview_time(), None, "done at the end");

    // Look through the first key: the view it took.
    b.ed.selected = Some(k1);
    b.type_text("l");
    b.step(vec![]);
    assert!(b.camera.position.distance(first_view.position) < 1e-3);
    assert!(b.camera.forward().dot(first_view.forward()) > 0.9999);

    // Retake key 2 from here; undo puts it back.
    let before = b.t(k2);
    b.ed.selected = Some(k2);
    b.type_text("C");
    assert!(b.t(k2).translation.distance(first_view.position) < 1e-3);
    assert_eq!(b.world.get::<CameraKey>(k2).unwrap().time, 2.0, "its time kept");
    b.ctrl('z');
    assert_eq!(b.t(k2), before);
    // Undo the keys: the second, then the first with its new track.
    b.ctrl('z');
    b.ctrl('z');
    assert!(b.world.get_entity(track).is_err());
}

#[test]
fn the_scene_file_opens_again_when_it_changes_on_disk() {
    let mut b = Bench::new();
    let path = std::env::temp_dir().join(format!("ae_editor_watch_{}.ron", std::process::id()));
    assert!(b.with(|ed, s| ed.save_to(s, path.clone())));
    let wait = |b: &mut Bench| {
        for _ in 0..40 {
            b.step(vec![]);
        }
    };
    let touch = |text: &str| {
        std::fs::write(&path, text).unwrap();
        let f = std::fs::File::options().write(true).open(&path).unwrap();
        f.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
    };
    // Changed elsewhere (a text editor, a script): opened again.
    let text = std::fs::read_to_string(&path).unwrap();
    touch(&text.replace("\"ball\"", "\"globe\""));
    b.ed.selected = Some(b.crate_);
    wait(&mut b);
    assert!(b.ed.message().is_some_and(|m| m.contains("reloaded")), "{:?}", b.ed.message());
    let names: Vec<String> =
        Editor::roots(&mut b.world).into_iter().map(|e| b.world.get::<Name>(e).unwrap().as_str().to_string()).collect();
    assert_eq!(names, ["crate", "globe"]);
    assert_eq!(b.world.get::<Name>(b.ed.selected.unwrap()).unwrap().as_str(), "crate", "still selected");

    // Changed here too: it asks.
    b.ed.dirty = true;
    touch(&text);
    wait(&mut b);
    assert!(b.ed.message().is_some_and(|m| m.contains("ctrl+r")), "{:?}", b.ed.message());
    assert!(b.find(b.layout().hierarchy, "globe").is_some(), "not yet");
    b.ctrl('r');
    assert!(b.find(b.layout().hierarchy, "ball").is_some());
    std::fs::remove_file(&path).ok();
}

/// The game despawns what the editor made or has selected (a script, a
/// level change): undo, redo and the commands on the selection go on
/// without it instead of panicking.
#[test]
fn entities_gone_behind_the_editors_back_are_let_go() {
    let mut b = Bench::new();
    let made = b.with(|ed, s| ed.add_entity(s, false));
    b.with(|ed, s| ed.rename(s, made, "lamp post"));
    b.world.despawn(made);
    b.ctrl('z');
    b.ctrl('z');
    b.ctrl('y');
    b.ctrl('y');
    // A selection gone stale between frames, then the commands on it.
    let ball = b.world.spawn((Transform::default(), Name::new("doomed"), InScene)).id();
    b.ed.selected = Some(ball);
    b.world.despawn(ball);
    b.with(|ed, s| {
        ed.duplicate(s);
        ed.toggle_hidden(s);
        ed.add_entity(s, true);
        ed.delete(s);
    });
    // The mouse off the screen's edges.
    for p in [pt(-5, -5), pt(SIZE.0 + 3, 5), pt(5, SIZE.1 + 9)] {
        b.mouse_to(p);
        b.click(p);
    }
    b.step(vec![]);
}

/// `inf` and `NaN` typed into a number aren't numbers to the editor (Rust
/// reads them as floats): the value stays, and it says so.
#[test]
fn typed_numbers_must_be_finite() {
    let mut b = Bench::new();
    let e = b.crate_;
    b.ed.selected = Some(e);
    for (comp, path, text) in [
        (inspector::TRANSFORM, "scale.0", "inf"),
        (inspector::TRANSFORM, "translation.1", "NaN"),
        ("Lantern", "brightness", "-infinity"),
    ] {
        let before = (b.t(e), b.lantern());
        b.ed.inspector.edit = Some(inspector::Typing {
            comp: comp.into(),
            path: path.into(),
            kind: inspector::Kind::Number,
            text: text.into(),
        });
        b.with(inspector::commit);
        assert_eq!((b.t(e), b.lantern()), before, "{text} into {comp} {path}");
        assert!(b.ed.message().is_some_and(|m| m.contains("not a number")));
    }
}

/// A palette item with nothing in it (an empty prefab file) places and
/// scatters nothing, rather than panicking.
#[test]
fn an_empty_palette_item_does_nothing() {
    let mut b = Bench::new();
    let empty = b.registry.capture(&World::new(), &[]);
    b.ed.palette = vec![PaletteItem::new("nothing", empty)];
    b.ed.chosen = Some(0);
    let before = Editor::roots(&mut b.world).len();
    for tool in [Tool::Place, Tool::Scatter] {
        b.ed.tool = tool;
        let c = b.view_centre();
        b.hold(c, 30, Mods::empty());
    }
    assert!(Editor::roots(&mut b.world).len() <= before + 1, "at most the scatter group");
}

/// However small the window, the view (the game renders into it) is
/// inside the screen and never negative, has room from 40 cells across,
/// and the editor runs there with the mouse about.
#[test]
fn small_screens_keep_a_view() {
    for w in [1, 20, 40, 44, 50, 60, 80] {
        for h in [1, 6, 12, 20] {
            let v = Editor::new().viewport(pt(w, h));
            let inside = v.w >= 0
                && v.h >= 0
                && v.x >= 0
                && v.y >= 0
                && v.right() < w.max(v.x + 1)
                && v.bottom() < h.max(v.y + 1);
            assert!(inside, "{w}×{h}: {v:?}");
            assert!(w < 40 || h < 12 || v.w >= 8, "{w}×{h}: {v:?}");
            let mut b = Bench::new();
            b.screen = Grid::new(w, h);
            for p in [pt(0, 0), pt(w / 2, h / 2), pt(w - 1, h - 1)] {
                b.click(p);
                b.press_at(p, 1);
                b.mouse_to(p + pt(2, 1));
                b.release(1);
            }
        }
    }
}
