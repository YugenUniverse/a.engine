use super::*;

const WREN: &str = r#"
title: Wren
tags: keeper
---
// Where the quest stands decides what she says.
<<if $quest == "hunting">>
    Wren: It's still out there, {$name}.
    <<stop>>
<<elseif $quest == "done">>
    <<jump Thanks>>
<<endif>>
Wren: Evening, {$name}. The lanterns went out.
-> What put them out?
    Wren: A shade-wolf.
    -> I'll drive it off.
        <<set $quest = "hunting">>
        <<deed hunt>>
        Wren: Thank you.
    -> Not my trouble.
        Wren: The fire will be here.
-> Have you seen my map? <<if $lost_map>>
    Wren: No.
-> Goodnight.
Wren: Mind the fog.
===
title: Thanks
---
Wren: Look at them burn. You've {$blows} blows to your name.
===
"#;

/// Runs a conversation to its end, picking choices by text; returns what
/// was said, offered and commanded, one entry each.
fn play(script: &Script, node: &str, vars: &mut Vars, picks: &[&str]) -> Vec<String> {
    let mut d = script.start(node).unwrap();
    let mut picks = picks.iter();
    let mut out = Vec::new();
    loop {
        match d.next(vars) {
            Step::Line(s) => out.push(format!("{}: {}", s.who.unwrap_or_default(), s.text)),
            Step::Choices(cs) => {
                out.push(format!("[{}]", cs.join(" | ")));
                let want = picks.next().expect("a pick");
                let i = cs.iter().position(|c| c == want).unwrap_or_else(|| panic!("no choice `{want}` in {cs:?}"));
                d.choose(i);
            }
            Step::Command(c, args) => out.push(format!("<{c} {}>", args.join(" "))),
            Step::End => return out,
        }
    }
}

#[test]
fn a_conversation_branches_on_choices() {
    let s = Script::parse(WREN).unwrap();
    let mut vars = Vars::default();
    vars.set("name", "traveller");
    let said = play(&s, "Wren", &mut vars, &["What put them out?", "I'll drive it off."]);
    assert_eq!(
        said,
        [
            "Wren: Evening, traveller. The lanterns went out.",
            "[What put them out? | Goodnight.]",
            "Wren: A shade-wolf.",
            "[I'll drive it off. | Not my trouble.]",
            "<deed hunt>",
            "Wren: Thank you.",
            // (After a choice's lines, on with what follows the choices.)
            "Wren: Mind the fog.",
        ]
    );
    assert_eq!(vars.get("quest"), Value::from("hunting"), "<<set>> kept");
}

#[test]
fn conditions_variables_and_jumps() {
    let s = Script::parse(WREN).unwrap();
    let mut vars = Vars::default();
    vars.set("name", "Ash");
    vars.set("quest", "hunting");
    assert_eq!(play(&s, "Wren", &mut vars, &[]), ["Wren: It's still out there, Ash."], "<<stop>> ends it");
    vars.set("quest", "done");
    vars.set("blows", 4);
    assert_eq!(play(&s, "Wren", &mut vars, &[]), ["Wren: Look at them burn. You've 4 blows to your name."]);
    // A choice offered only when its condition holds.
    vars.set("quest", false);
    vars.set("lost_map", true);
    let said = play(&s, "Wren", &mut vars, &["Have you seen my map?"]);
    assert_eq!(said[1], "[What put them out? | Have you seen my map? | Goodnight.]");
    assert_eq!(said[2], "Wren: No.");
}

#[test]
fn expressions() {
    let mut vars = Vars::default();
    vars.set("gold", 12);
    vars.set("angry", false);
    vars.set("name", "Wren");
    let e = |s: &str| Expr::parse(s).unwrap().eval(&vars);
    assert_eq!(e("$gold >= 10 and not $angry"), Value::Bool(true));
    assert_eq!(e("($gold - 2) * 3 / 2"), Value::Num(15.0));
    assert_eq!(e("1 + 2 * 3"), Value::Num(7.0));
    assert_eq!(e("$name == \"Wren\" || $missing"), Value::Bool(true));
    assert_eq!(e("$missing == 0 && $missing == \"\" && !$missing"), Value::Bool(true), "unset is false, 0, \"\"");
    assert_eq!(e("\"lanterns: \" + $gold"), Value::from("lanterns: 12"));
    assert_eq!(e("-$gold < 0"), Value::Bool(true));
    assert!(Expr::parse("($gold").is_err() && Expr::parse("1 +").is_err() && Expr::parse("1 1").is_err());
}

#[test]
fn bad_scripts_say_where() {
    let e = Script::parse("title: A\n---\n<<if $x>>\nhi\n===\n").unwrap_err();
    assert!(e.message.contains("endif"), "{e}");
    let e = Script::parse("title: A\n---\n<<jump Nowhere>>\n===\n").unwrap_err();
    assert!(e.message.contains("Nowhere"), "{e}");
    let e = Script::parse("title: A\n---\n<<set $x = (1>>\n===\n").unwrap_err();
    assert_eq!(e.line, 3, "{e}");
    let e = Script::parse("hello\n").unwrap_err();
    assert_eq!(e.line, 1);
    assert!(Script::parse("title: A\n---\nhi\n").is_err(), "no ===");
}

#[test]
fn quests_and_the_journal() {
    let q = Quests::parse(
        "quest: wolf\ntitle: The shade-wolf\n- asked: Drive off the wolf.\n- slain: Tell Wren.\n- done!: The lanterns are lit.\n\
         \nquest: map\ntitle: The lost map\n- asked: Find the map.\n",
    )
    .unwrap();
    assert_eq!(q.get("wolf").unwrap().stages.len(), 3);
    let mut j = Journal::default();
    assert!(j.entries(&q).is_empty());
    assert!(j.reach("wolf", "asked"));
    assert!(!j.reach("wolf", "asked"), "once");
    j.reach("map", "asked");
    j.reach("wolf", "slain");
    let e = j.entries(&q);
    assert_eq!(e[0].title, "The shade-wolf", "newest first");
    assert_eq!(e[0].now, "Tell Wren.");
    assert_eq!(e[0].before, ["Drive off the wolf."]);
    j.reach("wolf", "done");
    let e = j.entries(&q);
    assert_eq!(e[0].title, "The lost map", "open quests before finished ones");
    assert!(e[1].done);
    assert_eq!(j.stage("wolf"), Some("done"));
    assert!(Quests::parse("- x: y").is_err());
}

#[test]
fn vars_fill_text() {
    let mut v = Vars::default();
    v.set("n", 3);
    assert_eq!(v.fill("{$n} lanterns, {$who}."), "3 lanterns, false.");
    assert_eq!(v.fill("an open {$brace"), "an open {$brace");
}

#[test]
fn tagged_lines_translate() {
    let src = "title: A\n---\nWren: Evening. #line:a1 #calm\n-> Hello. #line:a2 <<if not $x>>\n    Wren: Hi, {$name}. #line:a3\nWren: Untagged.\n===\n";
    let s = Script::parse(src).unwrap();
    assert_eq!(
        s.lines(),
        [("a1".into(), "Evening.".into()), ("a2".into(), "Hello.".into()), ("a3".into(), "Hi, {$name}.".into())]
    );
    let fr = s.translate(|id| match id {
        "a1" => Some("Bonsoir.".into()),
        "a2" => Some("Salut.".into()),
        "a3" => Some("Salut, {$name}.".into()),
        "who:Wren" => Some("Roitelet".into()),
        _ => None,
    });
    let mut vars = Vars::default();
    vars.set("name", "Ash");
    let mut d = fr.start("A").unwrap();
    let Step::Line(l) = d.next(&mut vars) else { panic!() };
    assert_eq!((l.who.as_deref(), l.text.as_str()), (Some("Roitelet"), "Bonsoir."));
    assert_eq!(l.tags, ["line:a1", "calm"]);
    assert_eq!(d.next(&mut vars), Step::Choices(vec!["Salut.".into()]), "the condition still holds after the tag");
    d.choose(0);
    assert!(matches!(d.next(&mut vars), Step::Line(l) if l.text == "Salut, Ash."));
    assert!(matches!(d.next(&mut vars), Step::Line(l) if l.text == "Untagged."));
}

/// The game's own functions in conditions, beside the built-ins.
#[test]
fn functions_of_the_game_and_built_in() {
    let src = "title: Gate\n---\n<<if has(\"key\") and hp() >= 3>>\n    Guard: Pass.\n<<elseif visited_count(\"Gate\") > 1>>\n    Guard: You again.\n<<else>>\n    Guard: No key, no entry.\n<<endif>>\n<<set $best = max($best, round(hp() * 1.4))>>\n===\n";
    let s = Script::parse(src).unwrap();
    let mut vars = Vars::default();
    let mut bag = vec!["rope"];
    let run = |vars: &mut Vars, bag: &[&str], hp: f64| {
        let mut host = With(vars, |name: &str, args: &[Value]| match name {
            "has" => Some(Value::Bool(bag.contains(&args[0].to_string().as_str()))),
            "hp" => Some(Value::Num(hp)),
            _ => None,
        });
        let mut d = s.start("Gate").unwrap();
        let Step::Line(l) = d.next(&mut host) else { panic!() };
        while d.next(&mut host) != Step::End {}
        l.text
    };
    assert_eq!(run(&mut vars, &bag, 5.0), "No key, no entry.");
    assert_eq!(vars.visits("Gate"), 1);
    assert_eq!(run(&mut vars, &bag, 5.0), "You again.", "visited_count");
    bag.push("key");
    assert_eq!(run(&mut vars, &bag, 5.0), "Pass.");
    assert_eq!(run(&mut vars, &bag, 2.0), "You again.", "hp() < 3");
    assert_eq!(vars.get("best"), Value::Num(7.0), "max, round");
    // Built-ins with the variables alone; an unknown function is false.
    let e = |x: &str| Expr::parse(x).unwrap().eval(&vars);
    assert_eq!(e("visited(\"Gate\") and not visited(\"Elsewhere\")"), Value::Bool(true));
    assert_eq!(e("floor(2.7) + ceil(0.2) + abs(-1) + min(4, 9)"), Value::Num(8.0));
    assert_eq!(e("nobody_knows(1)"), Value::Bool(false));
    assert!(Expr::parse("max(1, 2").is_err());
}

/// A conversation as shown: a line with the choices after it, commands
/// handed back as they come, a counter for each new line.
#[test]
fn a_conversation_runs_as_shown() {
    let s = Script::parse(WREN).unwrap();
    let mut vars = Vars::default();
    vars.set("name", "Ash");
    let (mut c, cmds) = Conversation::start(&s, "Wren", &mut vars).unwrap();
    assert!(cmds.is_empty());
    assert_eq!(c.text, "Evening, Ash. The lanterns went out.");
    assert_eq!(c.choices, ["What put them out?", "Goodnight."]);
    let first = c.serial;
    c.next(Some(0), &mut vars);
    assert_eq!((c.who.as_str(), c.text.as_str()), ("Wren", "A shade-wolf."));
    assert!(c.serial > first);
    let cmds = c.next(Some(0), &mut vars);
    assert_eq!(cmds, [("deed".to_string(), vec!["hunt".to_string()])]);
    assert_eq!(c.text, "Thank you.");
    assert!(c.choices.is_empty());
    c.next(None, &mut vars);
    assert_eq!(c.text, "Mind the fog.", "on past the choices");
    c.next(None, &mut vars);
    assert!(c.over);
}

#[test]
fn quests_carry_fields_of_the_games_own() {
    let q = Quests::parse(
        "quest: wolf\ntitle: The shade-wolf\ngiver: Wren\nreward: 20\n- asked: Drive it off.\n    marker: -11, 7\n    region: west meadow\n- done!: Lit.\n",
    )
    .unwrap();
    let w = q.get("wolf").unwrap();
    assert_eq!(w.title, "The shade-wolf");
    assert_eq!(w.get("giver"), Some("Wren"));
    assert_eq!(w.get_as::<i32>("reward"), Some(20));
    let asked = w.stage("asked").unwrap();
    assert_eq!(asked.get("marker"), Some("-11, 7"));
    assert_eq!(asked.get("region"), Some("west meadow"));
    assert!(w.stage("done").unwrap().fields.is_empty());
    let mut j = Journal::default();
    j.reach("wolf", "asked");
    let e = &j.entries(&q)[0];
    assert_eq!((e.quest.as_str(), e.stage.as_str()), ("wolf", "asked"), "the entry names them, to look the fields up");
}

/// A node that jumps round without saying anything (to itself, or two
/// nodes to each other while a condition is false) ends the
/// conversation instead of hanging the game.
#[test]
fn a_silent_jump_loop_ends() {
    let text = "title: A\n---\n<<if $ready>>\nready now\n<<endif>>\n<<jump B>>\n===\ntitle: B\n---\n<<jump A>>\n===\n\
         title: C\n---\n<<jump C>>\n===\n";
    for node in ["A", "C"] {
        let mut vars = Vars::default();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut d = Script::parse(text).unwrap().start(node).unwrap();
            let _ = tx.send(d.next(&mut vars));
        });
        let step = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("a silent loop hangs");
        assert_eq!(step, Step::End);
    }
}
