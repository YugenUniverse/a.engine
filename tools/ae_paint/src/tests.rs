use super::*;
use aengine::core::Playback;

const SIZE: (i32, i32) = (120, 40);

/// Drives an editor as a person would: mouse and keys, a frame at a time.
struct Bench {
    ed: Editor,
    screen: Grid,
    mouse: Point,
    buttons: [bool; 3],
}

impl Bench {
    fn new(w: i32, h: i32) -> Self {
        let mut b =
            Self { ed: Editor::new(w, h), screen: Grid::new(SIZE.0, SIZE.1), mouse: pt(60, 20), buttons: [false; 3] };
        b.step(vec![]);
        b
    }

    fn step(&mut self, events: Vec<Event>) {
        let input = PaintInput { events, mouse: Some(self.mouse), buttons: self.buttons };
        self.ed.frame(&input, &mut self.screen, 1.0 / 60.0);
    }

    fn layout(&self) -> Layout {
        Layout::new(self.screen.size())
    }

    /// The screen cell showing doc cell `p`.
    fn at(&self, p: Point) -> Point {
        p - self.ed.view.unwrap() + self.layout().canvas.pos()
    }

    fn mouse_to(&mut self, screen: Point, mods: Mods) {
        self.mouse = screen;
        let kind = if self.buttons.iter().any(|&b| b) { MouseKind::Drag(MouseButton::Left) } else { MouseKind::Move };
        self.step(vec![Event::Mouse(MouseEvent { pos: screen, kind, mods })]);
    }

    fn press_at(&mut self, screen: Point, button: usize, mods: Mods) {
        self.mouse = screen;
        self.buttons[button] = true;
        let b = [MouseButton::Left, MouseButton::Right, MouseButton::Middle][button];
        self.step(vec![Event::Mouse(MouseEvent { pos: screen, kind: MouseKind::Down(b), mods })]);
    }

    fn release(&mut self, button: usize) {
        self.buttons[button] = false;
        let b = [MouseButton::Left, MouseButton::Right, MouseButton::Middle][button];
        let pos = self.mouse;
        self.step(vec![Event::Mouse(MouseEvent { pos, kind: MouseKind::Up(b), mods: Mods::empty() })]);
    }

    fn click(&mut self, screen: Point, button: usize) {
        self.press_at(screen, button, Mods::empty());
        self.release(button);
    }

    /// Drags on the art from doc cell `a` to `b` (through the cells between).
    fn drag(&mut self, a: Point, b: Point, button: usize, mods: Mods) {
        let (sa, sb) = (self.at(a), self.at(b));
        self.press_at(sa, button, mods);
        for p in line(sa, sb).into_iter().skip(1) {
            self.mouse_to(p, mods);
        }
        self.release(button);
    }

    fn key(&mut self, key: Key, mods: Mods) {
        self.step(vec![Event::Key(KeyEvent { key, mods, state: KeyState::Pressed })]);
    }

    fn keys(&mut self, text: &str) {
        for c in text.chars() {
            self.key(Key::Char(c), Mods::empty());
        }
    }

    fn ctrl(&mut self, c: char) {
        self.key(Key::Char(c), Mods::CTRL);
    }

    fn cell(&self, p: Point) -> Cell {
        *self.ed.layer_grid().get(p).unwrap()
    }

    /// The art as text (without the empty rows under it).
    fn text(&self) -> String {
        let t = self.ed.doc.flatten(self.ed.frame).to_text();
        format!("{}\n", t.trim_end_matches('\n'))
    }
}

#[test]
fn the_pencil_draws_erases_and_undoes() {
    let mut b = Bench::new(20, 6);
    b.drag(pt(1, 1), pt(5, 1), 0, Mods::empty());
    assert_eq!(b.text().lines().nth(1).unwrap(), " █████");
    assert!(b.ed.dirty);
    b.drag(pt(2, 1), pt(3, 1), 1, Mods::empty());
    assert_eq!(b.text().lines().nth(1).unwrap(), " █  ██");
    b.ctrl('z');
    assert_eq!(b.text().lines().nth(1).unwrap(), " █████");
    b.ctrl('z');
    assert_eq!(b.text().trim(), "");
    b.ctrl('y');
    b.ctrl('y');
    assert_eq!(b.text().lines().nth(1).unwrap(), " █  ██");
    // The screen shows it, in the canvas.
    let s = b.at(pt(1, 1));
    assert_eq!(b.screen.get(s).unwrap().glyph, '█');
}

#[test]
fn shapes_preview_as_dragged_and_boxes_join() {
    let mut b = Bench::new(20, 8);
    b.keys("l");
    b.press_at(b.at(pt(0, 0)), 0, Mods::empty());
    b.mouse_to(b.at(pt(6, 0)), Mods::empty());
    b.mouse_to(b.at(pt(3, 0)), Mods::empty());
    b.release(0);
    assert_eq!(b.text().lines().next().unwrap(), "████", "the line followed the mouse back");
    b.ctrl('z');
    // Rect: outline; shift: filled.
    b.keys("r");
    b.drag(pt(0, 0), pt(3, 2), 0, Mods::empty());
    assert_eq!(b.text(), "████\n█  █\n████\n");
    b.ctrl('z');
    b.drag(pt(0, 0), pt(3, 2), 0, Mods::SHIFT);
    assert_eq!(b.text(), "████\n████\n████\n");
    b.ctrl('z');
    // Two boxes sharing a side join into one drawing.
    b.keys("b");
    b.drag(pt(0, 0), pt(4, 2), 0, Mods::empty());
    b.drag(pt(4, 0), pt(8, 2), 0, Mods::empty());
    assert_eq!(b.text(), "┌───┬───┐\n│   │   │\n└───┴───┘\n");
    // b again: the next style.
    b.keys("b");
    assert_eq!(b.ed.box_style, BoxStyle::Rounded);
}

#[test]
fn fill_and_what_the_brush_paints() {
    let mut b = Bench::new(10, 4);
    b.keys("r");
    b.drag(pt(0, 0), pt(4, 3), 0, Mods::empty());
    // Fill inside with '.', in a new colour.
    b.keys("f");
    b.ed.brush.glyph = '.';
    b.ed.brush.fg = rgb(255, 0, 0);
    b.click(b.at(pt(2, 1)), 0);
    assert_eq!(b.text(), "█████\n█...█\n█...█\n█████\n");
    // Colour only (glyph off): the border turns green and stays █.
    b.keys("1");
    b.ed.brush.fg = rgb(0, 255, 0);
    b.click(b.at(pt(0, 0)), 0);
    assert_eq!(b.cell(pt(0, 0)).glyph, '█');
    assert_eq!(b.cell(pt(4, 3)).fg, rgb(0, 255, 0), "the whole ring: it's joined");
    assert_eq!(b.cell(pt(1, 1)).fg, rgb(255, 0, 0));
    // The background too, when on.
    b.keys("3");
    b.ed.brush.bg = rgb(0, 0, 80);
    b.click(b.at(pt(1, 1)), 0);
    assert_eq!(b.cell(pt(2, 2)).bg, rgb(0, 0, 80));
    // Pick (alt-click): the brush takes a cell.
    b.press_at(b.at(pt(0, 0)), 0, Mods::ALT);
    b.release(0);
    assert_eq!((b.ed.brush.glyph, b.ed.brush.fg), ('█', rgb(0, 255, 0)));
}

#[test]
fn text_types_and_undoes_at_once() {
    let mut b = Bench::new(20, 4);
    b.keys("t");
    b.click(b.at(pt(2, 1)), 0);
    b.keys("hi there");
    b.key(Key::Enter, Mods::empty());
    b.keys("ok!x");
    b.key(Key::Backspace, Mods::empty());
    b.key(Key::Escape, Mods::empty());
    assert_eq!(b.text(), "\n  hi there\n  ok!\n");
    // Typing letters didn't switch tools (t, i, r are tool keys).
    assert_eq!(b.ed.tool, Tool::Text);
    b.ctrl('z');
    assert_eq!(b.text().trim(), "");
}

#[test]
fn select_copy_paste_delete() {
    let mut b = Bench::new(20, 6);
    b.keys("r");
    b.drag(pt(0, 0), pt(2, 1), 0, Mods::empty());
    b.keys("s");
    b.drag(pt(0, 0), pt(2, 1), 0, Mods::empty());
    assert_eq!(b.ed.selection, Some(Rect::new(0, 0, 3, 2)));
    b.ctrl('c');
    b.ctrl('v');
    assert!(b.ed.pasting);
    b.click(b.at(pt(5, 3)), 0);
    b.key(Key::Escape, Mods::empty());
    assert_eq!(b.text(), "███\n███\n\n     ███\n     ███\n");
    b.keys("s");
    b.drag(pt(0, 0), pt(2, 1), 0, Mods::empty());
    b.key(Key::Delete, Mods::empty());
    assert_eq!(b.text(), "\n\n\n     ███\n     ███\n");
}

#[test]
fn glyph_picker_and_palette_by_mouse() {
    let mut b = Bench::new(10, 4);
    let l = b.layout();
    let gi = l.glyphs.inset(1);
    // CP437 page: row 4, column 1 is 'A' (65).
    b.click(pt(gi.x + 2, gi.y + 1 + 4), 0);
    assert_eq!(b.ed.brush.glyph, 'A');
    // The lines page by its tab, then its first glyph.
    b.click(pt(gi.x + 2, gi.y), 0);
    assert_eq!(b.ed.page, 1);
    b.click(pt(gi.x + 1, gi.y + 1), 0);
    assert_eq!(b.ed.brush.glyph, '─');
    // Palette: left the fg, right the bg.
    let ci = l.colors.inset(1);
    b.click(pt(ci.x + 1 + 12, ci.y), 0);
    b.click(pt(ci.x + 1 + 4, ci.y + 1), 1);
    assert_eq!(b.ed.brush.fg, b.ed.palette[12]);
    assert_eq!(b.ed.brush.bg, b.ed.palette[20]);
    // A tool by its button.
    let ti = l.tools.inset(1);
    b.click(pt(ti.x + 9, ti.y), 0);
    assert_eq!(b.ed.tool, Tool::Fill);
    assert!(b.screen.to_text().contains("colours"));
}

#[test]
fn layers_hide_lock_and_reorder() {
    let mut b = Bench::new(10, 3);
    b.drag(pt(0, 0), pt(3, 0), 0, Mods::empty());
    b.ed.add_layer();
    b.ed.brush.glyph = '@';
    b.drag(pt(1, 0), pt(1, 0), 0, Mods::empty());
    assert_eq!(b.text(), "█@██\n");
    // Hide the top layer by its eye.
    let r = b.layout().side.inset(1);
    b.click(pt(r.x, r.y), 0);
    assert!(!b.ed.doc.layers[1].visible);
    assert_eq!(b.text(), "████\n");
    b.click(pt(r.x, r.y), 0);
    // Lock it: no painting.
    b.click(pt(r.x + 1, r.y), 0);
    b.drag(pt(5, 0), pt(5, 0), 0, Mods::empty());
    assert_eq!(b.text(), "█@██\n");
    assert!(b.ed.message().unwrap().contains("locked"));
    // Move it below: the block covers the @ (both opaque glyphs).
    b.ed.move_layer(-1);
    assert_eq!(b.ed.layer, 0);
    assert_eq!(b.text(), "████\n");
    b.ctrl('z');
    assert_eq!(b.text(), "█@██\n");
    assert!(b.screen.to_text().contains("layer 2"));
}

#[test]
fn frames_tags_events_and_playing() {
    let mut b = Bench::new(4, 1);
    b.ed.brush.glyph = '1';
    b.drag(pt(0, 0), pt(0, 0), 0, Mods::empty());
    b.keys("n");
    b.ed.brush.glyph = '2';
    b.drag(pt(0, 0), pt(0, 0), 0, Mods::empty());
    b.keys("n");
    b.ed.brush.glyph = '3';
    b.drag(pt(0, 0), pt(0, 0), 0, Mods::empty());
    assert_eq!(b.ed.doc.frames.len(), 3);
    assert_eq!(b.ed.frame, 2);
    b.keys(",,");
    assert_eq!(b.text(), "1\n");
    // A tag over all three, ping-pong; an event on frame 2.
    b.ed.set_tag(None, "bob", 0, 2, Playback::PingPong);
    b.keys(".");
    b.ed.set_event("step");
    // Space plays it: 1 2 3 2 1 2..., each 0.1 s.
    b.keys(",");
    b.keys(" ");
    let mut seen = String::new();
    for _ in 0..30 {
        b.step(vec![]);
        let g = b.text().chars().next().unwrap();
        if !seen.ends_with(g) {
            seen.push(g);
        }
    }
    assert_eq!(&seen[..5], "12321", "{seen}");
    assert!(b.ed.message().unwrap().contains("step"));
    b.keys(" ");
    assert!(!b.ed.playing);
    // A frame added inside the tag grows it; the event moves along.
    b.ed.frame = 0;
    b.ed.add_frame(false);
    assert_eq!((b.ed.doc.tags[0].from, b.ed.doc.tags[0].to), (0, 3));
    assert_eq!(b.ed.doc.events[0].frame, 2);
    b.ed.delete_frame();
    assert_eq!((b.ed.doc.tags[0].from, b.ed.doc.tags[0].to), (0, 2));
    // The onion skin shows the frame before, faintly.
    b.ed.frame = 1;
    b.ed.onion = true;
    b.ed.layer = 0;
    b.ed.doc.frames[1].layers[0].set(pt(0, 0), Cell::TRANSPARENT);
    b.mouse = pt(0, 0);
    b.step(vec![]);
    let ghost = b.screen.get(b.at(pt(0, 0))).unwrap();
    assert_eq!(ghost.glyph, '1');
    // The timeline names the tag.
    assert!(b.screen.to_text().contains("b───"), "{}", b.screen.to_text());
}

#[test]
fn files_save_open_and_export() {
    let dir = std::env::temp_dir().join(format!("ae_paint_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut b = Bench::new(12, 4);
    b.keys("b");
    b.drag(pt(0, 0), pt(5, 2), 0, Mods::empty());
    b.keys("n");
    b.ed.set_tag(None, "walk", 0, 1, Playback::Loop);
    // ctrl+s with no file asks where; type a path, enter.
    b.ctrl('s');
    assert!(matches!(b.ed.dialog, Some(Dialog::SaveAs { .. })));
    for _ in 0..12 {
        b.key(Key::Backspace, Mods::empty());
    }
    let path = dir.join("box.aeg");
    for c in path.display().to_string().chars() {
        b.key(Key::Char(c), Mods::empty());
    }
    b.key(Key::Enter, Mods::empty());
    assert!(b.ed.dialog.is_none(), "{:?}", b.ed.message());
    assert!(!b.ed.dirty);
    let back = Editor::open(&path).unwrap();
    assert_eq!(back.doc.frames, b.ed.doc.frames);
    assert_eq!(back.doc.tags, b.ed.doc.tags);
    // Exports keep the .aeg as the file.
    assert!(b.ed.save_to(dir.join("box.gif")));
    assert!(b.ed.save_to(dir.join("box.xp")));
    assert_eq!(b.ed.path.as_deref(), Some(path.as_path()));
    assert!(b.ed.message().unwrap().contains("frame 1 only"));
    // Open by the dialog.
    b.ctrl('o');
    for c in dir.join("box.xp").display().to_string().chars() {
        b.key(Key::Char(c), Mods::empty());
    }
    b.key(Key::Enter, Mods::empty());
    assert_eq!(b.ed.doc.frames.len(), 1);
    assert!(b.text().starts_with("┌────┐"));
    // A canvas size: bigger, the art kept.
    b.ctrl('r');
    b.key(Key::Backspace, Mods::empty());
    b.key(Key::Backspace, Mods::empty());
    b.keys("30");
    b.key(Key::Enter, Mods::empty());
    assert_eq!(b.ed.doc.width, 30);
    assert!(b.text().starts_with("┌────┐"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn quitting_asks_when_not_saved() {
    let mut b = Bench::new(4, 2);
    b.drag(pt(0, 0), pt(0, 0), 0, Mods::empty());
    b.ctrl('q');
    assert!(!b.ed.quit);
    b.ctrl('q');
    assert!(b.ed.quit);
}

#[test]
fn it_draws_at_any_size() {
    for (w, h) in [(80, 24), (40, 16), (200, 60), (10, 5)] {
        let mut ed = Editor::new(64, 32);
        let mut s = Grid::new(w, h);
        let input = PaintInput { mouse: Some(pt(w / 2, h / 2)), ..Default::default() };
        ed.frame(&input, &mut s, 0.016);
        ed.dialog = Some(Dialog::Color { target: ColorTarget::Fg, rgb: [1.0, 2.0, 3.0], hex: "#010203".into() });
        ed.frame(&input, &mut s, 0.016);
    }
    if std::env::var_os("AE_PRINT").is_some() {
        let mut b = Bench::new(40, 16);
        b.keys("b");
        b.drag(pt(2, 2), pt(20, 8), 0, Mods::empty());
        b.ed.add_frame(true);
        b.ed.set_tag(None, "idle", 0, 1, Playback::Loop);
        b.step(vec![]);
        eprintln!("{}", b.screen.to_text());
    }
}

/// Keys that change the frame or layer (or undo) in the middle of a drag
/// end the drag first: the frame or layer gone to isn't painted over
/// with the one the drag began on, and undo puts each back where it was.
#[test]
fn a_drag_ends_when_the_frame_or_layer_changes() {
    for change in [Key::Char('.'), Key::Char('n'), Key::PageUp, Key::Char(' ')] {
        let mut b = Bench::new(20, 10);
        b.keys("l");
        // Frame 1: an `x` at the far corner; frame 2 (and a layer above) blank.
        b.ed.brush.glyph = 'x';
        b.click(b.at(pt(19, 9)), 0);
        b.ed.add_frame(false);
        b.ed.add_layer();
        b.ed.go_frame(0);
        b.ed.layer = 0;
        let frame1 = b.ed.doc.frames[0].clone();
        b.ed.brush.glyph = '#';
        b.press_at(b.at(pt(0, 0)), 0, Mods::empty());
        b.mouse_to(b.at(pt(5, 0)), Mods::empty());
        b.key(change, Mods::empty());
        // (Playing: frames go by.)
        while b.ed.playing && b.ed.frame == 0 {
            b.step(vec![]);
        }
        if b.ed.playing {
            b.ed.toggle_play();
        }
        b.mouse_to(b.at(pt(8, 3)), Mods::empty());
        b.release(0);
        let other = (b.ed.frame, b.ed.layer);
        assert!(other != (0, 0), "{change:?} moved on");
        let drawn = b.ed.doc.frames[0].layers[0].get(pt(5, 0)).unwrap().glyph;
        assert_eq!(drawn, '#', "{change:?}: the line drawn so far stays on frame 1");
        let g = &b.ed.doc.frames[other.0].layers[other.1];
        // (`n` copies the frame, on purpose.)
        let copied = g.get(pt(19, 9)).unwrap().glyph == 'x';
        assert!(change == Key::Char('n') || !copied, "{change:?}: frame 1 copied onto {other:?}");
        assert!(g.get(pt(8, 3)).unwrap().glyph != '#', "{change:?}: the drag went on on {other:?}");
        if b.ed.playing {
            b.ed.toggle_play();
        }
        // Undo (past a frame or layer added after the drag) takes the line
        // off frame 1, and goes no further than the drag.
        for _ in 0..2 {
            if b.ed.doc.frames[0].layers[0] != frame1.layers[0] {
                b.ed.undo();
            }
        }
        assert_eq!(b.ed.doc.frames[0].layers[0], frame1.layers[0], "{change:?}: undo puts frame 1 back");
        assert_eq!(b.ed.doc.layers.len(), 2, "{change:?}: undid no further than the drag");
    }
}
