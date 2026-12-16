use super::*;

fn keys(ks: &[Key]) -> UiInput {
    UiInput::from_events(&ks.iter().map(|&k| Event::press(k)).collect::<Vec<_>>())
}

/// A small settings window: three buttons, a slider, a checkbox.
struct Window {
    volume: f32,
    subtitles: bool,
    pressed: Vec<&'static str>,
}

impl Window {
    fn draw(&mut self, ui: &mut Ui, input: UiInput) -> Grid {
        let mut g = Grid::new(40, 12);
        let mut f = ui.frame(input, &mut g);
        let inner = f.panel(Rect::new(0, 0, 40, 12), "settings");
        let row = |i: i32| Rect::new(inner.x, inner.y + i, inner.w, 1);
        for (i, name) in ["play", "load", "quit"].into_iter().enumerate() {
            if f.button(row(i as i32), id(name), name) {
                self.pressed.push(name);
            }
        }
        f.slider(row(3), id("volume"), "volume", &mut self.volume, 0.0, 1.0, 0.1);
        f.checkbox(row(4), id("subs"), "subtitles", &mut self.subtitles);
        f.end();
        g
    }
}

#[test]
fn focus_moves_through_the_widgets_and_round() {
    let mut ui = Ui::default();
    let mut w = Window { volume: 0.5, subtitles: false, pressed: vec![] };
    w.draw(&mut ui, UiInput::default());
    assert_eq!(ui.focused(), Some(id("play")), "the first widget");
    w.draw(&mut ui, keys(&[Key::Down]));
    assert_eq!(ui.focused(), Some(id("load")));
    w.draw(&mut ui, keys(&[Key::Tab]));
    w.draw(&mut ui, keys(&[Key::Down]));
    assert_eq!(ui.focused(), Some(id("volume")));
    w.draw(&mut ui, keys(&[Key::Down]));
    w.draw(&mut ui, keys(&[Key::Down]));
    assert_eq!(ui.focused(), Some(id("play")), "round past the end");
    w.draw(&mut ui, keys(&[Key::Up]));
    assert_eq!(ui.focused(), Some(id("subs")), "and back round");
}

#[test]
fn widgets_take_the_keys_they_need() {
    let mut ui = Ui::default();
    let mut w = Window { volume: 0.5, subtitles: false, pressed: vec![] };
    w.draw(&mut ui, UiInput::default());
    w.draw(&mut ui, keys(&[Key::Enter]));
    assert_eq!(w.pressed, ["play"], "enter presses the focused button");
    ui.set_focus(id("volume"));
    w.draw(&mut ui, keys(&[Key::Right]));
    assert!((w.volume - 0.6).abs() < 1e-5, "the slider takes right: {}", w.volume);
    assert_eq!(ui.focused(), Some(id("volume")), "and the focus stays");
    for _ in 0..10 {
        w.draw(&mut ui, keys(&[Key::Right]));
    }
    assert_eq!(w.volume, 1.0, "clamped");
    w.draw(&mut ui, keys(&[Key::Down]));
    w.draw(&mut ui, keys(&[Key::Char(' ')]));
    assert!(w.subtitles, "space ticks the box");
    let g = w.draw(&mut ui, UiInput::default());
    let text = g.to_text();
    assert!(text.contains("[x] subtitles") && text.contains("100%"), "{text}");
}

#[test]
fn the_mouse_focuses_and_clicks() {
    let mut ui = Ui::default();
    let mut w = Window { volume: 0.5, subtitles: false, pressed: vec![] };
    w.draw(&mut ui, UiInput::default());
    let at = |x, y| UiInput { mouse: Some(pt(x, y)), ..UiInput::default() };
    // Over "quit" (row 3 of the window: y 3): focused when the mouse moves there.
    w.draw(&mut ui, at(4, 3));
    assert_eq!(ui.focused(), Some(id("quit")));
    // Resting there, the keys still move the focus.
    w.draw(&mut ui, UiInput { down: true, ..at(4, 3) });
    assert_eq!(ui.focused(), Some(id("volume")));
    w.draw(&mut ui, UiInput { click: true, ..at(4, 2) });
    assert_eq!(w.pressed, ["load"], "a click presses");
    // A click on the slider's bar sets it there (the right end: 100%).
    w.draw(&mut ui, UiInput { click: true, ..at(31, 4) });
    assert!(w.volume > 0.9, "{}", w.volume);
}

#[test]
fn a_list_scrolls_and_hands_on_the_focus_at_its_ends() {
    let mut ui = Ui::default();
    let items: Vec<String> = (0..20).map(|i| format!("item {i}")).collect();
    let mut sel = 0;
    let draw = |ui: &mut Ui, sel: &mut usize, input: UiInput| {
        let mut g = Grid::new(30, 8);
        let mut f = ui.frame(input, &mut g);
        let p = f.list(Rect::new(0, 0, 30, 5), id("list"), &items, sel);
        f.button(Rect::new(0, 6, 10, 1), id("ok"), "ok");
        f.end();
        (p, g.to_text())
    };
    draw(&mut ui, &mut sel, UiInput::default());
    let (_, text) = draw(&mut ui, &mut sel, keys(&[Key::Up]));
    assert_eq!(sel, 0);
    assert_eq!(ui.focused(), Some(id("ok")), "up at the top moves the focus on (round to the last)");
    ui.set_focus(id("list"));
    for _ in 0..7 {
        draw(&mut ui, &mut sel, keys(&[Key::Down]));
    }
    let (p, text2) = draw(&mut ui, &mut sel, keys(&[Key::Enter]));
    assert_eq!(sel, 7);
    assert!(p.chosen);
    assert!(text.contains("item 0") && !text2.contains("item 0") && text2.contains("item 7"), "scrolled:\n{text2}");
    assert!(text2.contains('↑') && text2.contains('↓'));
}

#[test]
fn text_input_types_edits_and_submits() {
    let mut ui = Ui::default();
    let mut name = String::from("Wren");
    let draw = |ui: &mut Ui, name: &mut String, input: UiInput| {
        let mut g = Grid::new(20, 3);
        let mut f = ui.frame(input, &mut g);
        let t = f.text_input(Rect::new(0, 0, 12, 1), id("name"), name);
        f.end();
        (t, g.to_text())
    };
    draw(&mut ui, &mut name, UiInput::default());
    draw(&mut ui, &mut name, keys(&[Key::Backspace, Key::Char('e'), Key::Char('n')]));
    assert_eq!(name, "Wreen", "backspace then letters at the cursor");
    assert!(ui.wants_keyboard(), "a focused text field has the keyboard");
    draw(&mut ui, &mut name, keys(&[Key::Home, Key::Char(' '), Key::Delete]));
    assert_eq!(name, " reen", "home, a space typed (not a press), delete (the W)");
    let (t, text) = draw(&mut ui, &mut name, keys(&[Key::Enter]));
    assert!(t.submitted && !t.changed);
    assert!(text.contains(" reen"));
}

#[test]
fn an_item_grid_moves_in_two_dimensions_and_names_what_is_picked() {
    let mut ui = Ui::default();
    let slot = |g: char, n: &str, c: u32| Some(Slot { glyph: g, color: rgb(255, 200, 80), name: n.into(), count: c });
    let slots = vec![slot('!', "potion", 3), slot('/', "staff", 1), None, slot('$', "gold", 120), None, None];
    let mut sel = 0;
    let draw = |ui: &mut Ui, sel: &mut usize, input: UiInput| {
        let mut g = Grid::new(20, 8);
        let mut f = ui.frame(input, &mut g);
        let p = f.items(Rect::new(1, 1, 12, 4), id("bag"), 3, &slots, sel);
        f.end();
        (p, g.to_text())
    };
    draw(&mut ui, &mut sel, UiInput::default());
    draw(&mut ui, &mut sel, keys(&[Key::Down]));
    assert_eq!(sel, 3, "down a row");
    let (_, text) = draw(&mut ui, &mut sel, keys(&[Key::Right]));
    assert_eq!(sel, 4);
    draw(&mut ui, &mut sel, keys(&[Key::Left]));
    let (_, text2) = draw(&mut ui, &mut sel, UiInput::default());
    assert!(text2.contains("gold"), "the picked item's name as a tooltip:\n{text2}");
    assert!(text2.contains("120") && text.contains("[!]"), "{text}\n{text2}");
}

#[test]
fn themes_change_the_look_not_the_behaviour() {
    let mut a = Ui::new(Theme::amber());
    let mut w = Window { volume: 0.5, subtitles: false, pressed: vec![] };
    let g = w.draw(&mut a, UiInput::default());
    let g = w.draw(&mut a, UiInput::default()).to_text() + &g.to_text();
    assert!(g.contains('╔') && g.contains("> play"), "double frames and > markers:\n{g}");
    let mut p = Ui::new(Theme::plain());
    let g = w.draw(&mut p, UiInput::default()).to_text();
    assert!(g.contains('+') && !g.contains('╭'));
}

#[test]
fn back_is_left_for_the_window_to_close() {
    let mut ui = Ui::default();
    let mut g = Grid::new(10, 3);
    let mut f = ui.frame(keys(&[Key::Escape]), &mut g);
    f.button(Rect::new(0, 0, 8, 1), id("x"), "x");
    assert!(f.back());
    assert!(!f.back(), "taken once");
}

/// A widget of your own: a colour swatch that takes left and right to
/// change its hue, kept in its own state, in the focus order with the rest.
#[test]
fn widgets_of_your_own_join_the_focus() {
    #[derive(Default)]
    struct Hue(i32);
    let mut ui = Ui::default();
    let draw = |ui: &mut Ui, input: UiInput| {
        let mut g = Grid::new(30, 4);
        let mut f = ui.frame(input, &mut g);
        f.button(Rect::new(0, 0, 10, 1), id("before"), "before");
        let me = f.widget(id("swatch"), Rect::new(0, 1, 10, 1));
        if me.focused {
            if f.take(Nav::Left) {
                f.state::<Hue>(me.id).0 -= 30;
            }
            if f.take(Nav::Right) {
                f.state::<Hue>(me.id).0 += 30;
            }
        }
        let hue = f.state::<Hue>(me.id).0;
        let (fg, bg) = f.highlight(me.rect, me.focused);
        f.grid().print(pt(0, 1), &format!("hue {hue}"), fg, bg);
        f.button(Rect::new(0, 2, 10, 1), id("after"), "after");
        f.end();
        (hue, g.to_text())
    };
    draw(&mut ui, UiInput::default());
    draw(&mut ui, keys(&[Key::Down]));
    assert_eq!(ui.focused(), Some(id("swatch")));
    draw(&mut ui, keys(&[Key::Right]));
    let (hue, text) = draw(&mut ui, keys(&[Key::Right]));
    assert_eq!(hue, 60, "its own state, kept");
    assert!(text.contains("hue 60"));
    assert_eq!(ui.focused(), Some(id("swatch")), "it took left and right");
    draw(&mut ui, keys(&[Key::Down]));
    assert_eq!(ui.focused(), Some(id("after")), "down, which it left, moves on");
}

#[test]
fn widgets_laid_out_your_way() {
    let mut ui = Ui::default();
    let mut g = Grid::new(50, 12);
    let mut speed = 1.0;
    let mut sel = 1;
    let mut pin = String::new();
    let slots = vec![Some(Slot { glyph: '!', color: rgb(255, 0, 0), name: "draught".into(), count: 3 }); 3];
    let mut input = keys(&[Key::Char('4'), Key::Char('x'), Key::Char('2'), Key::Char('7'), Key::Char('9')]);
    input.mouse = None;
    let mut f = ui.frame(input, &mut g);
    // A text field of three digits, shown as dots (focused first).
    let digits = |c: char| c.is_ascii_digit();
    let typed = f.text_input_with(
        Rect::new(0, 0, 10, 1),
        id("pin"),
        &mut pin,
        &TextField { max_len: Some(3), allow: Some(digits), secret: Some('•'), ..TextField::default() },
    );
    assert!(typed.changed);
    // A slider showing its value, its label 8 wide.
    let show = |v: f32| format!("{v:.2}×");
    f.slider_with(
        Rect::new(0, 1, 40, 1),
        id("speed"),
        "speed",
        &mut speed,
        &Slider::new(0.5, 2.0, 0.25).label_width(8).show(&show),
    );
    // Rows of your own.
    f.list_with(Rect::new(0, 3, 20, 3), id("rows"), 3, &mut sel, |g, _, r, row| {
        g.print(pt(r.x, r.y), &format!("{}{}", if row.picked { "*" } else { "-" }, row.index), row.fg, row.bg);
    });
    // Slots 3 × 1, in braces, no counts, names to the right.
    let how = ItemGrid {
        slot_w: 3,
        slot_h: 1,
        open: '{',
        close: '}',
        counts: false,
        names: Some(Place::Right),
        ..ItemGrid::new(3)
    };
    let mut item = 0;
    f.items_with(Rect::new(0, 7, 12, 1), id("bag"), &slots, &mut item, &how);
    f.end();
    assert_eq!(pin, "427", "digits only, three at most");
    let text = g.to_text();
    assert!(text.contains("•••") && !text.contains("427"), "{text}");
    assert!(text.contains("1.00×"), "{text}");
    assert!(text.contains("-0") && text.contains("*1"), "{text}");
    assert!(text.contains("{!}{!}{!}") && !text.contains('3'), "{text}");
}

#[test]
fn tooltips_go_where_asked() {
    let mut ui = Ui::default();
    let mut g = Grid::new(40, 6);
    let mut f = ui.frame(UiInput::default(), &mut g);
    f.button(Rect::new(0, 2, 8, 1), id("b"), "b");
    f.tooltip_at("right of it", Place::Right);
    f.end();
    let row = g.to_text().lines().nth(2).unwrap().to_string();
    assert!(row.contains("b") && row.contains("right of it"), "{row}");
}

#[test]
fn a_dialogue_box_spells_out_and_takes_a_choice() {
    let mut ui = Ui::default();
    let mut s = Speech::new();
    s.say(1, "Wren", "Evening, traveller.", &["Hello.".into(), "Goodbye.".into()]);
    let frame = |ui: &mut Ui, s: &mut Speech, input: UiInput| {
        let mut g = Grid::new(60, 12);
        let mut f = ui.frame(input, &mut g);
        let did = f.speech(Rect::new(0, 0, 60, 12), id("talk"), s);
        f.end();
        (did, g.to_text())
    };
    assert_eq!(s.update(0.13), "Evening");
    let (_, text) = frame(&mut ui, &mut s, UiInput::default());
    assert!(text.contains("Wren") && text.contains("Evening") && !text.contains("traveller"), "{text}");
    assert!(!text.contains("Hello."), "the choices wait for the line");
    assert_eq!(frame(&mut ui, &mut s, keys(&[Key::Enter])).0, SpeechDid::Nothing, "the first press shows it all");
    assert!(s.spelled());
    frame(&mut ui, &mut s, keys(&[Key::Down]));
    assert_eq!(s.picked(), 1);
    let (did, text) = frame(&mut ui, &mut s, UiInput::default());
    assert_eq!(did, SpeechDid::Nothing);
    assert!(text.contains("2. Goodbye.") && text.contains("1. Hello."), "{text}");
    assert_eq!(frame(&mut ui, &mut s, keys(&[Key::Enter])).0, SpeechDid::Chose(1));
    assert_eq!(frame(&mut ui, &mut s, keys(&[Key::Char('1')])).0, SpeechDid::Chose(0), "by number");
    // A new line spells out again; without choices, enter goes on.
    s.say(2, "Wren", "Mind the fog.", &[]);
    assert!(!s.spelled());
    s.finish();
    assert_eq!(frame(&mut ui, &mut s, keys(&[Key::Enter])).0, SpeechDid::Next);
    assert_eq!(frame(&mut ui, &mut s, keys(&[Key::Escape])).0, SpeechDid::Closed);
}

/// A slider over a range given high to low (a "less is more" setting) or
/// with a step of 0 neither panics nor turns its value to NaN.
#[test]
fn odd_slider_ranges_hold() {
    let mut ui = Ui::default();
    let click = |x: i32| UiInput { mouse: Some(pt(x, 0)), click: true, ..UiInput::default() };
    for (min, max, step) in [(1.0, 0.0, 0.1), (0.0, 1.0, 0.0), (0.0, 0.0, 0.1)] {
        let mut v = 0.5;
        for input in [UiInput::default(), keys(&[Key::Right]), click(30), keys(&[Key::Left])] {
            let mut g = Grid::new(40, 1);
            let mut f = ui.frame(input, &mut g);
            f.slider(Rect::new(0, 0, 40, 1), id("s"), "value", &mut v, min, max, step);
            f.end();
            assert!(v.is_finite() && v >= min.min(max) && v <= max.max(min), "{min}..{max} by {step}: {v}");
        }
    }
}

/// A line said again with fewer choices (some no longer on offer) keeps
/// the highlight on one that's there.
#[test]
fn fewer_choices_keep_the_pick_in_range() {
    let mut s = Speech::new();
    let three: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
    s.say(1, "fox", "well?", &three);
    s.finish();
    s.set_pick(2);
    s.say(1, "fox", "well?", &three[..1]);
    assert_eq!(s.picked(), 0);
    let mut ui = Ui::default();
    let mut g = Grid::new(60, 12);
    let mut f = ui.frame(keys(&[Key::Enter]), &mut g);
    let did = f.speech(Rect::new(0, 0, 60, 12), id("talk"), &mut s);
    f.end();
    assert_eq!(did, SpeechDid::Chose(0));
}
