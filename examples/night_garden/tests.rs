use super::*;

/// On its own the figure walks its whole trail round, through the
/// ruin, with the physics in the way where the stones are.
#[test]
fn the_walker_does_its_round() {
    let mut g = Garden::new();
    // (The figure walks its trail by itself, as after o.)
    g.trail = true;
    let (mut visited, mut stuck, mut last) = (vec![false; TRAIL.len()], 0.0f32, g.figure.pos);
    // The camera around the ruin: how it moves in for the stones.
    g.set_shot(1);
    let (mut was, mut biggest, mut jumps) = (g.camera.distance(), 0.0f32, 0);
    // The fox following: how far behind, how long out of reach.
    // (It starts by the fire, the figure down in the meadow: counted
    // from when it first catches up.)
    let (mut fox_far, mut fox_lost, mut fox_moved, mut caught) = (0.0f32, 0, 0.0f32, None);
    let fox0 = g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation;
    for f in 0..60 * 150 {
        g.advance(1.0 / 60.0, Vec3::ZERO);
        let fox = g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation;
        fox_moved = fox_moved.max(fox.distance(fox0));
        if caught.is_none() && fox.distance(g.figure.pos) < 2.4 {
            caught = Some(f as f32 / 60.0);
        }
        if caught.is_some() {
            fox_far = fox_far.max(fox.distance(g.figure.pos));
        }
        fox_lost +=
            (g.sim.world.get::<NavAgent>(g.fox.entity).unwrap().status == aengine::nav::NavStatus::NoPath) as usize;
        let d = g.camera.distance();
        if f > 120 {
            biggest = biggest.max(was - d);
            jumps += (was - d > 0.25) as usize;
        }
        was = d;
        visited[g.figure.next] = true;
        if f % 60 == 59 {
            // Stuck: under 0.3 m in a second.
            stuck = if g.figure.pos.distance(last) < 0.3 { stuck + 1.0 } else { 0.0 };
            assert!(stuck < 3.0, "stuck at {:?} heading for trail point {}", g.figure.pos, g.figure.next);
            last = g.figure.pos;
        }
        let p = g.figure.pos;
        assert!((p.y - g.land.height_at(p.x, p.z)).abs() < 0.4, "on the ground (or the paving): {p:?}");
    }
    assert!(visited.iter().all(|v| *v), "went round: {visited:?}");
    eprintln!("fox: caught up at {caught:?} s, then furthest behind {fox_far:.1} m, {fox_lost} frames without a way");
    assert!(caught.is_some_and(|t| t < 30.0), "the fox reaches the figure: {caught:?}");
    assert!(fox_moved > 10.0, "the fox follows down the trail: {fox_moved:.1} m");
    assert!(fox_far < 6.0, "and keeps up: {fox_far:.1} m behind at most");
    assert!(fox_lost < 60, "always finding a way: {fox_lost} frames lost");
    eprintln!("camera: biggest pull-in in one frame {biggest:.2} m, {jumps} frames over 0.25 m");
    assert!(jumps == 0, "the camera ramps in for stones, it doesn't jump: {jumps} jumps, biggest {biggest:.2} m");
}

/// Walked by hand off the trail, out across the meadow and round, the
/// fox keeps up (the user lost it there when the walkable grid covered
/// only the trail and the ruin).
#[test]
fn the_fox_follows_into_the_meadow() {
    let mut g = Garden::new();
    // (The figure walks its trail by itself, as after o.)
    g.trail = true;
    // Up to the ruin first, until the fox has noticed the figure.
    let mut t = 0;
    while g.sim.world.get::<Perception>(g.fox.entity).unwrap().of(g.walker).is_none() {
        g.advance(1.0 / 60.0, Vec3::ZERO);
        t += 1;
        assert!(t < 60 * 40, "the fox notices the figure coming up the trail");
    }
    eprintln!("meadow: noticed after {:.1} s", t as f32 / 60.0);
    let dirs =
        [Vec3::new(-1.0, 0.0, 0.3), Vec3::new(-0.2, 0.0, 1.0), Vec3::new(1.0, 0.0, 0.6), Vec3::new(0.3, 0.0, -1.0)];
    let mut far = 0.0f32;
    let start = g.figure.pos;
    for f in 0..60 * 48 {
        g.advance(1.0 / 60.0, dirs[f / (60 * 12)].normalize());
        let fox = g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation;
        if f > 60 * 6 {
            far = far.max(fox.distance(g.figure.pos));
        }
    }
    eprintln!("meadow: fox at most {far:.1} m behind, figure ended at {:?}", g.figure.pos);
    assert!(g.figure.pos.distance(start) > 8.0, "went off");
    assert!(far < 5.0, "the fox keeps up across the meadow: {far:.1} m behind at most");
    // Trotting after, its paws are heard (on the grass).
    let paws = g.cues.iter().filter(|c| matches!(c, sound::Cue::Paw { big: false, surface: "grass", .. })).count();
    assert!(paws >= 20, "the fox's paws: {paws}");
}

/// The fox's choices: it follows the figure walking up, rests beside
/// it when it stops, sniffs about once it has stood a while, and
/// follows again when it walks off.
#[test]
fn controls_rebind_on_the_controls_screen() {
    use aengine::core::{KeyEvent, KeyState, Mods, PadEvent};
    struct Probe<'a>(&'a mut Garden, &'a mut Vec<(u64, bool, bool)>);
    impl Game for Probe<'_> {
        fn update(&mut self, ctx: &mut Ctx) {
            self.0.update(ctx);
            self.1.push((ctx.frame(), self.0.trail, self.0.story.open()));
        }
        fn draw(&mut self, _: &Ctx, _: &mut Grid) {}
    }
    let key = |k| Event::press(k);
    let pad = |b| Event::Pad(PadEvent::Down(b));
    let mut g = Garden::new();
    // Jump is the fifth row: k opens, down ×4, enter, then the pad's
    // north button (the trail's) becomes jump's pad button; esc closes.
    let mut b = aengine::render::headless::Headless::new(40)
        .with_event(2, key(Key::Char('k')))
        .with_event(4, key(Key::Down))
        .with_event(5, key(Key::Down))
        .with_event(6, key(Key::Down))
        .with_event(7, key(Key::Down))
        .with_event(9, key(Key::Enter))
        .with_event(11, pad(PadButton::North))
        .with_event(13, Event::Key(KeyEvent { key: Key::Escape, mods: Mods::empty(), state: KeyState::Pressed }))
        .with_event(16, key(Key::Char('o')))
        .with_event(20, pad(PadButton::North));
    let mut log = Vec::new();
    let cfg = Config { cols: 80, rows: 30, fps: 1000, ..Default::default() };
    aengine::run_with(&cfg, Probe(&mut g, &mut log), &mut b).unwrap();
    // (The backend's frame n is the game's frame n + 1.)
    let open = |f: u64| log.iter().find(|l| l.0 == f + 1).unwrap().2;
    assert!(!open(1) && open(2) && open(12) && !open(13), "opened on k, closed on esc");
    assert_eq!(g.input.bindings("play", Act::Jump), [Binding::Key(Key::Char(' ')), Binding::Pad(PadButton::North)]);
    assert_eq!(g.input.bindings("play", Act::Trail), [Binding::Key(Key::Char('o'))], "taken from the trail");
    // o sends the figure down the trail; the north button now jumps
    // (taking the figure back) and no longer toggles the trail.
    let trail = |f: u64| log.iter().find(|l| l.0 == f + 1).unwrap().1;
    assert!(!trail(15) && trail(16) && trail(19) && !trail(20), "o, then the north button");
    // The screen lists each action with what's bound to it.
    let mut b = aengine::render::headless::Headless::new(4).with_event(1, key(Key::Char('k')));
    let mut log = Vec::new();
    aengine::run_with(&cfg, Probe(&mut g, &mut log), &mut b).unwrap();
    let text = g.story.overlay.to_text();
    if std::env::var_os("NG_PRINT").is_some() {
        eprintln!("{text}");
    }
    assert!(text.contains("jump") && text.contains("key:space  pad:north"), "{text}");
    assert!(text.contains("walk forward") && text.contains("key:w  key:up  axis:left_y+"), "{text}");
}

/// While the figure talks with Wren, the fox comes and sits by: it
/// doesn't sniff about underfoot, and never shoves the figure (it did:
/// metres in twenty seconds).
#[test]
fn the_fox_sits_by_while_the_figure_talks() {
    let mut g = Garden::new();
    put(&mut g, RUIN + KEEPER_SPOT + Vec2::new(1.2, 0.4));
    for _ in 0..120 {
        g.advance(1.0 / 60.0, Vec3::ZERO);
    }
    g.talk_to_wren();
    assert!(g.talk.is_some());
    let start = g.figure.pos;
    let (mut most, mut sat) = (0.0f32, 0.0f32);
    for _ in 0..60 * 30 {
        g.advance(1.0 / 60.0, Vec3::ZERO);
        if g.talk.is_none() {
            g.talk_to_wren();
        }
        most = most.max(g.figure.pos.distance(start));
        sat = sat.max(g.fox.sit);
        assert_ne!(g.fox.doing(), FoxDo::Sniff, "no sniffing about while it talks");
    }
    assert!(most < 0.1, "the figure stays where it stood: moved {most:.2} m");
    assert!(sat > 0.99 && g.fox.sit > 0.99, "the fox sat down by it");
    let fox = g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation;
    assert!(fox.distance(g.figure.pos) < 3.0, "near it");
}

/// Sitting: the paws stay on the ground, the hips come down, the
/// shoulders stay up (front legs straight), the tail lies low.
#[test]
fn the_fox_sits_on_its_haunches() {
    let fox = Fox::new(Garden::new().fox.entity);
    let b = fox.bones.as_ref().expect("the fox's bones");
    let at = |pose: &Pose, i: usize| pose_world(&fox.model, pose)[i].transform_point3(Vec3::ZERO) * FOX_SCALE;
    let stand = fox.player.pose(&fox.model);
    let mut sat = stand.clone();
    fox_sit(&fox.model, b, &mut sat, 1.0);
    let paws = |p: &Pose| {
        let ys: Vec<f32> =
            [b.arms[0][2], b.arms[1][2], b.legs[0][3], b.legs[1][3]].iter().map(|&i| at(p, i).y).collect();
        ys.iter().copied().fold(f32::INFINITY, f32::min)
    };
    assert!((paws(&sat) - paws(&stand)).abs() < 0.005, "paws on the ground");
    assert!(
        at(&sat, b.hip).y < at(&stand, b.hip).y - 0.08,
        "hips down: {} from {}",
        at(&sat, b.hip).y,
        at(&stand, b.hip).y
    );
    assert!(at(&sat, b.neck).y > at(&stand, b.neck).y - 0.03, "shoulders up");
    assert!(at(&sat, b.tail[2]).y < 0.08, "tail on the ground: {}", at(&sat, b.tail[2]).y);
}

/// Put the figure at `p` (on the ground).
fn put(g: &mut Garden, p: Vec2) {
    let at = g.land.ground(p.x, p.y);
    g.sim.world.get_mut::<Transform>(g.walker).unwrap().translation = at;
    g.figure.pos = at;
}

fn wolf_at(g: &Garden) -> Vec3 {
    g.sim.world.get::<Transform>(g.wolf.as_ref().unwrap().entity).unwrap().translation
}

/// Talking to Wren by keys: t opens, enter spells a line out, a number
/// picks; asking about the lanterns and taking the wolf on starts the
/// quest, and the wolf comes out at its den.
/// A blip as the talk opens (no voice under the lines: the babble
/// was tried and not liked).
#[test]
fn a_blip_as_the_talk_opens() {
    let mut g = Garden::new();
    put(&mut g, RUIN + KEEPER_SPOT + Vec2::new(1.2, 0.4));
    g.talk_to_wren();
    assert!(g.cues.contains(&sound::Cue::Blip));
}

#[test]
fn wren_gives_the_quest() {
    struct Probe<'a>(&'a mut Garden);
    impl Game for Probe<'_> {
        fn update(&mut self, ctx: &mut Ctx) {
            self.0.update(ctx);
        }
        fn draw(&mut self, _: &Ctx, _: &mut Grid) {}
    }
    let mut g = Garden::new();
    put(&mut g, RUIN + KEEPER_SPOT + Vec2::new(1.2, 0.4));
    // (Settled there: the figure is drawn between physics steps.)
    for _ in 0..3 {
        g.advance(1.0 / 60.0, Vec3::ZERO);
    }
    let key = |c| Event::press(Key::Char(c));
    let mut b = aengine::render::headless::Headless::new(30)
        .with_event(2, key('t'))
        .with_event(4, Event::press(Key::Enter))
        .with_event(6, key('1'))
        .with_event(8, Event::press(Key::Enter))
        .with_event(10, key('1'))
        .with_event(12, Event::press(Key::Enter))
        .with_event(14, Event::press(Key::Enter));
    let cfg = Config { cols: 80, rows: 30, fps: 1000, ..Default::default() };
    aengine::run_with(&cfg, Probe(&mut g), &mut b).unwrap();
    assert_eq!(g.quest, Quest::Hunting);
    assert!(g.talk.is_none(), "closed");
    assert_eq!(g.shot, 1, "the number keys picked choices, not camera shots");
    let den = g.land.ground(WOLF_DEN.x, WOLF_DEN.y);
    assert!(wolf_at(&g).distance(den) < 1.0, "the wolf is out at its den");
    assert_eq!(g.story.journal.stage("wolf"), Some("asked"), "the journal has it");
    // The box: who speaks, the line, the choices.
    g.quest = Quest::Unasked;
    g.story.vars.set("quest", "unasked");
    let (c, _) = Conversation::start(&g.story.script, "Wren", &mut g.story.vars).unwrap();
    let mut speech = aengine::ui::Speech::new();
    speech.say(c.serial, &c.who, &c.text, &c.choices);
    speech.finish();
    let mut s = Grid::new(100, 30);
    let area = s.rect();
    let mut ui = aengine::ui::Ui::new(screens::talk_theme());
    let mut f = ui.frame(Default::default(), &mut s);
    f.speech(area, aengine::ui::id("talk"), &mut speech);
    f.end();
    let text = s.to_text();
    if std::env::var_os("NG_PRINT").is_some() {
        eprintln!("{text}");
    }
    assert!(text.contains("Wren, the lantern keeper") && text.contains("1. What put them out?"), "{text}");
    assert_eq!(speech.picked(), 0);
}

/// The fight, played the way Wren says: keep back while it closes in
/// and crouches, strike while it stands winded. The wolf goes down in
/// four blows and comes apart; the figure stays up.
#[test]
fn the_wolf_can_be_beaten() {
    let mut g = Garden::new();
    g.deed(Deed::Hunt);
    put(&mut g, WOLF_DEN + Vec2::new(5.0, -2.0));
    let (mut blows, mut bites, mut low) = (0, 0, HERO_HP);
    let mut hp = WOLF_HP;
    for f in 0..60 * 60 {
        let Some(w) = &g.wolf else { break };
        let d = wolf_at(&g) - g.figure.pos;
        let flat = Vec3::new(d.x, 0.0, d.z);
        let dir = match w.doing() {
            // Open: in and swing.
            WolfDo::Winded | WolfDo::Hurt if flat.length() > 1.2 => flat.normalize() * 0.6,
            WolfDo::Winded => {
                g.swing();
                flat.normalize() * 0.05
            }
            // Springing: a step aside out of the lunge's line, just
            // as it comes (watching the crouch).
            WolfDo::Crouch if w.time() > 0.3 => Vec3::new(-flat.z, 0.0, flat.x).normalize(),
            WolfDo::Strike if w.time() < 0.45 => Vec3::new(-flat.z, 0.0, flat.x).normalize(),
            _ => flat.normalize() * 0.05,
        };
        g.advance(1.0 / 60.0, dir);
        if let Some(w) = &g.wolf
            && w.hp < hp
        {
            hp = w.hp;
            blows += 1;
        }
        if g.hero.hp < low {
            low = g.hero.hp;
            bites += 1;
        }
        assert!(g.hero.up(), "kept on its feet (frame {f})");
    }
    eprintln!("fight: {blows} blows, {bites} bites taken");
    assert!(g.wolf.is_none(), "the wolf is gone ({:?})", g.wolf.as_ref().map(|w| (w.doing(), w.hp)));
    assert_eq!(blows, WOLF_HP);
    assert!(bites <= 1, "dodging the lunges works: {bites} bites taken");
    assert_eq!(g.quest, Quest::Slain);
    // And all of it heard: growls before the springs, the lunges, the
    // swings, the blows (the last one fells it), the embers.
    use sound::Cue;
    let count = |f: fn(&Cue) -> bool| g.cues.iter().filter(|c| f(c)).count();
    assert!(count(|c| matches!(c, Cue::Growl { .. })) >= 2);
    assert!(count(|c| matches!(c, Cue::Lunge { .. })) >= 2);
    assert!(count(|c| matches!(c, Cue::Swing { .. })) >= WOLF_HP as usize);
    assert_eq!(count(|c| matches!(c, Cue::Hit { .. })), WOLF_HP as usize);
    assert_eq!(count(|c| matches!(c, Cue::Hit { dead: true, .. })), 1);
    assert_eq!(count(|c| matches!(c, Cue::Embers { .. })), 1);
    assert_eq!(count(|c| matches!(c, Cue::Bite { .. })), bites);
    assert_eq!(g.mood(), sound::Mood { tension: 0.0, done: false }, "calm again");
}

/// Footsteps sound of what they land on (the ruin's paving, the
/// grass), and the music tenses as the wolf comes.
#[test]
fn footsteps_and_the_music_follow_the_ground_and_the_wolf() {
    use sound::Cue;
    let mut g = Garden::new();
    let steps = |g: &mut Garden, from: Vec2, dir: Vec3| {
        put(g, from);
        g.cues.clear();
        for _ in 0..90 {
            g.advance(1.0 / 60.0, dir);
        }
        let stone = g.cues.iter().filter(|c| matches!(c, Cue::Step { surface: "stone", .. })).count();
        let grass = g.cues.iter().filter(|c| matches!(c, Cue::Step { surface: "grass", .. })).count();
        (stone, grass)
    };
    let (stone, grass) = steps(&mut g, RUIN + Vec2::new(-1.8, 0.8), Vec3::X);
    assert!(stone >= 2 && grass == 0, "on the paving: {stone} stone, {grass} grass");
    let (stone, grass) = steps(&mut g, Vec2::new(8.0, 4.0), Vec3::X);
    assert!(grass >= 2 && stone == 0, "in the meadow: {stone} stone, {grass} grass");
    // Along the trail: dirt (from one point toward the next).
    let (a, b) = (TRAIL[1], TRAIL[2]);
    let d = (b - a).normalize();
    steps(&mut g, a, Vec3::new(d.x, 0.0, d.y));
    let dirt = g.cues.iter().filter(|c| matches!(c, Cue::Step { surface: "dirt", .. })).count();
    assert!(dirt >= 2, "on the trail: {dirt} dirt steps");
    let paws =
        |g: &Garden, big: bool| g.cues.iter().filter(|c| matches!(c, Cue::Paw { big: b, .. } if *b == big)).count();
    // A stone dropped from a height knocks as it lands; set down, not.
    let (block, _) = g.rubble[0];
    let at = g.sim.world.get::<Transform>(block).unwrap().translation;
    g.cues.clear();
    for _ in 0..60 {
        g.advance(1.0 / 60.0, Vec3::ZERO);
    }
    assert!(!g.cues.iter().any(|c| matches!(c, Cue::Knock { .. })), "lying still: quiet");
    // (A new stone: the physics moves a dynamic body, not its transform.)
    let drop = g
        .sim
        .world
        .spawn((
            Transform::from_translation(at + Vec3::new(1.5, 1.5, 0.0)),
            Body::Dynamic,
            Collider::cuboid(Vec3::new(0.7, 0.5, 0.5) * 0.3).density(2300.0),
            Surface::STONE,
            ReportContacts,
        ))
        .id();
    g.rubble.push((drop, 0.3));
    for _ in 0..90 {
        g.advance(1.0 / 60.0, Vec3::ZERO);
    }
    let knocks: Vec<f32> =
        g.cues.iter().filter_map(|c| if let Cue::Knock { gain, .. } = c { Some(*gain) } else { None }).collect();
    assert!(!knocks.is_empty() && knocks[0] > 0.3, "it lands with a knock: {knocks:?}");
    assert_eq!(g.mood().tension, 0.0);
    g.deed(Deed::Hunt);
    assert!(g.mood().tension > 0.0 && g.mood().tension < 0.5, "out, far off: uneasy");
    put(&mut g, WOLF_DEN + Vec2::new(3.0, 0.0));
    for _ in 0..60 * 4 {
        g.advance(1.0 / 60.0, Vec3::ZERO);
    }
    assert!(g.mood().tension >= 0.6, "near it: tense ({:?})", g.wolf.as_ref().map(|w| w.doing()));
    assert!(paws(&g, true) >= 2, "the wolf's paws as it comes: {}", paws(&g, true));
    assert_eq!(sound::Mood { tension: 1.0, done: false }.mix(), [0.55, 1.0, 0.0]);
    assert_eq!(sound::Mood { tension: 0.0, done: true }.mix(), [0.0, 0.0, 1.0]);
}

/// Standing there, the figure is bitten down (each bite knocks it
/// back), wakes by the fire mended, and the wolf is back at its den.
#[test]
fn bitten_down_you_wake_by_the_fire() {
    let mut g = Garden::new();
    g.deed(Deed::Hunt);
    put(&mut g, WOLF_DEN + Vec2::new(4.0, 0.0));
    let mut knocked = 0.0f32;
    let mut went_down = None;
    for f in 0..60 * 40 {
        let before = g.figure.pos;
        g.advance(1.0 / 60.0, Vec3::ZERO);
        if g.hero.up() && went_down.is_none() {
            knocked = knocked.max(g.figure.pos.distance(before) * 60.0);
        }
        if went_down.is_none() && !g.hero.up() {
            went_down = Some(f);
        }
        if went_down.is_some() && g.hero.up() {
            break;
        }
    }
    let f = went_down.expect("bitten down");
    eprintln!("down after {:.1} s; knocked back at up to {knocked:.1} m/s", f as f32 / 60.0);
    assert!(knocked > 2.0, "bites knock it back: {knocked}");
    assert!(g.hero.up() && g.hero.hp == HERO_HP, "woke mended");
    let wren = g.sim.world.get::<Transform>(g.keeper.entity).unwrap().translation;
    assert!(g.figure.pos.distance(wren) < 2.0, "by the fire, near Wren");
    let den = g.land.ground(WOLF_DEN.x, WOLF_DEN.y);
    assert!(wolf_at(&g).distance(den) < 1.0 && g.wolf.as_ref().unwrap().hp == WOLF_HP, "the wolf went home");
}

/// The news brought back, the lanterns are lit one after another.
#[test]
fn the_lanterns_are_lit_again() {
    let mut g = Garden::new();
    g.quest = Quest::Slain;
    put(&mut g, RUIN + KEEPER_SPOT + Vec2::new(1.2, 0.4));
    g.talk_to_wren();
    let t = g.talk.as_mut().expect("talking");
    let cmds = t.next(Some(0), &mut g.story.vars);
    assert!(cmds.iter().any(|(c, a)| c == "deed" && a[0] == "thanks"), "{cmds:?}");
    g.commands(cmds);
    assert_eq!(g.quest, Quest::Done);
    assert_eq!(g.story.journal.stage("wolf"), Some("done"));
    // Not while she's still talking.
    g.advance(1.0 / 60.0, Vec3::ZERO);
    assert!(g.lit == [0.0; 4] && g.show.is_none());
    // Done talking: the camera cuts out over the meadow, and they light.
    g.talk = None;
    for _ in 0..(SHOW_LEAD * 60.0) as usize + 2 {
        g.advance(1.0 / 60.0, Vec3::ZERO);
    }
    assert!(g.show.is_some() && g.camera.goal_distance > 10.0, "watching from above");
    assert!(g.lit[0] > 0.0 && g.lit[1] == 0.0, "one after another");
    assert!(g.pops.iter().any(|p| p.text == "lit"), "\"lit\" pops up over it");
    for _ in 0..60 * 6 {
        g.advance(1.0 / 60.0, Vec3::ZERO);
    }
    assert_eq!(g.lit, [1.0; 4]);
    // Then the ending card; once it covers the screen, the camera is
    // back on the figure.
    for _ in 0..(SHOW_TAIL * 60.0) as usize + 2 {
        g.advance(1.0 / 60.0, Vec3::ZERO);
    }
    assert!(g.card.is_some(), "the ending card");
    g.card.as_mut().unwrap().t = 1.0;
    g.advance(1.0 / 60.0, Vec3::ZERO);
    assert!(g.show.is_none() && g.camera.goal_distance < 10.0);
    let lit = g.cues.iter().filter(|c| matches!(c, sound::Cue::Lit { .. })).count();
    assert_eq!(lit, 4, "each lights with a chime");
    assert!(g.mood().done);
    // Talking doesn't let the figure wander off down the trail.
    assert!(!g.trail);
}

/// Runs the garden headless through `events` (frame, event), logging
/// the top screen each frame; returns the log and the last overlay.
fn drive(g: &mut Garden, frames: u32, events: Vec<(u32, Event)>) -> Vec<Screen> {
    struct Probe<'a>(&'a mut Garden, &'a mut Vec<Screen>);
    impl Game for Probe<'_> {
        fn update(&mut self, ctx: &mut Ctx) {
            self.0.update(ctx);
            self.1.push(*self.0.story.screens.top());
        }
        fn draw(&mut self, _: &Ctx, _: &mut Grid) {}
    }
    let mut b = aengine::render::headless::Headless::new(frames);
    for (f, e) in events {
        b = b.with_event(f, e);
    }
    let mut log = Vec::new();
    let cfg = Config { cols: 100, rows: 34, fps: 1000, ..Default::default() };
    aengine::run_with(&cfg, Probe(g, &mut log), &mut b).unwrap();
    log
}

/// Escape opens the pause menu over the garden (the world stops), its
/// journal opens from it and escape steps back out; j opens the
/// journal straight away.
#[test]
fn the_pause_menu_and_the_journal() {
    let mut g = Garden::new();
    g.deed(Deed::Hunt);
    g.reach("wolf", "asked");
    let key = |k| Event::press(k);
    let log = drive(
        &mut g,
        24,
        vec![
            (2, key(Key::Escape)),
            (4, key(Key::Down)),
            (6, key(Key::Enter)),
            (8, key(Key::Escape)),
            (10, key(Key::Escape)),
            (14, key(Key::Char('j'))),
        ],
    );
    let at = |f: usize| log[f - 1];
    assert_eq!(at(1), Screen::Play);
    assert_eq!(at(3), Screen::Pause, "escape: the pause menu");
    assert_eq!(at(7), Screen::Journal, "down to the journal, enter");
    assert_eq!(at(9), Screen::Pause, "escape: back to the menu");
    assert_eq!(at(11), Screen::Play, "escape: back to the garden");
    assert_eq!(at(15), Screen::Journal, "j: the journal");
    let text = g.story.overlay.to_text();
    if std::env::var_os("NG_PRINT").is_some() {
        eprintln!("{text}");
    }
    assert!(text.contains("journal") && text.contains("The shade-wolf") && text.contains("west meadow"), "{text}");
    assert!(text.contains("from Wren · go to: west meadow"), "the quest's own fields: {text}");
}

/// The title: new game starts; with a save, continue loads it.
#[test]
fn the_title_and_a_save() {
    let dir = std::env::temp_dir().join(format!("ng_save_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = aengine::game::Store::at(&dir, screens::SAVE_VERSION);
    // Into the hunt, hurt, then saved.
    let mut g = Garden::new();
    g.story.store = store.clone();
    g.deed(Deed::Hunt);
    g.reach("wolf", "asked");
    g.hero.hp = 2;
    g.story.vars.set("visits", 1);
    put(&mut g, RUIN + Vec2::new(3.0, 2.0));
    g.save().unwrap();
    let saved = g.saved();
    // A new run: the title has continue first; enter loads the save.
    let mut g = Garden::new();
    g.story.store = store.clone();
    g.story.screens.push(Screen::Title);
    let log = drive(&mut g, 8, vec![(3, Event::press(Key::Enter))]);
    assert_eq!(log[1], Screen::Title);
    assert_eq!(*log.last().unwrap(), Screen::Play, "continue");
    assert_eq!(g.quest, Quest::Hunting);
    assert!(g.wolf.is_some(), "the wolf is out again");
    assert_eq!(g.hero.hp, 2);
    assert_eq!(g.story.journal, saved.journal);
    assert_eq!(g.story.vars.get("visits"), aengine::story::Value::from(1));
    assert!(g.figure.pos.distance(Vec3::from(saved.at)) < 0.5, "{} vs {:?}", g.figure.pos, saved.at);
    // Without a save, new game is first.
    store.delete(screens::SLOT).unwrap();
    let mut g = Garden::new();
    g.story.store = store;
    g.story.screens.push(Screen::Title);
    drive(&mut g, 3, vec![]);
    let text = g.story.overlay.to_text();
    assert!(
        text.contains("three nights ago") && text.contains("•  new game  •") && !text.contains("continue"),
        "{text}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Wren's script asks the game: `visited_count("Wren")` greets you
/// back, and `hp() < max_hp()` while hunting has her mend you
/// (`<<heal>>`).
#[test]
fn wren_greets_you_back_and_mends_you() {
    let mut g = Garden::new();
    put(&mut g, RUIN + KEEPER_SPOT + Vec2::new(1.2, 0.4));
    g.talk_to_wren();
    assert!(g.talk.as_ref().unwrap().text.starts_with("Evening"));
    g.talk = None;
    g.talk_to_wren();
    assert!(g.talk.as_ref().unwrap().text.starts_with("Back again"), "the second time");
    g.talk = None;
    g.deed(Deed::Hunt);
    g.hero.hp = 2;
    g.talk_to_wren();
    let t = g.talk.as_ref().unwrap();
    assert!(t.text.contains("hurt"), "{}", t.text);
    assert_eq!(g.hero.hp, HERO_HP, "mended");
    g.talk = None;
    g.talk_to_wren();
    assert!(g.talk.as_ref().unwrap().text.starts_with("It's still out there"), "not hurt: no mending");
}

/// The controls screen speaks the language too: its words and the
/// actions' names.
#[test]
fn the_controls_in_french() {
    let mut g = Garden::new();
    g.story.strings.set("fr");
    g.story.relang();
    drive(&mut g, 4, vec![(1, Event::press(Key::Char('k')))]);
    let text = g.story.overlay.to_text();
    if std::env::var_os("NG_PRINT").is_some() {
        eprintln!("{text}");
    }
    assert!(text.contains("commandes") && text.contains("frapper avec la lanterne"), "{text}");
    assert!(text.contains("par défaut") && text.contains("key:space"), "{text}");
}

/// The settings, from the pause menu: the language button switches
/// the garden to French at once (the screen, the quest line).
#[test]
fn settings_switch_the_language() {
    let mut g = Garden::new();
    let key = |k| Event::press(k);
    let log = drive(
        &mut g,
        12,
        vec![
            (2, key(Key::Escape)),
            (4, key(Key::Down)),
            (5, key(Key::Down)),
            (7, key(Key::Enter)),
            (9, key(Key::Enter)),
        ],
    );
    assert_eq!(log[8], Screen::Settings);
    assert_eq!(g.story.strings.code(), "fr");
    assert_eq!(g.quest_line(), "parler à Wren près du feu");
    let text = g.story.overlay.to_text();
    if std::env::var_os("NG_PRINT").is_some() {
        eprintln!("{text}");
    }
    assert!(text.contains("réglages") && text.contains("‹ Français ›") && text.contains("[x] herbe"), "{text}");
}

/// In French: the screens, the quest line and Wren herself; every key
/// and every line of hers is translated.
#[test]
fn the_garden_in_french() {
    let mut g = Garden::new();
    assert!(g.story.strings.missing("fr").is_empty(), "untranslated: {:?}", g.story.strings.missing("fr"));
    for (id, _) in g.story.written.lines() {
        let key = format!("line.{id}");
        g.story.strings.set("fr");
        let fr = g.story.strings.find(&key).map(str::to_string);
        g.story.strings.set("en");
        assert!(fr.is_some(), "no French for Wren's {id}");
    }
    g.story.strings.set("fr");
    g.story.relang();
    assert_eq!(g.quest_line(), "parler à Wren près du feu");
    put(&mut g, RUIN + KEEPER_SPOT + Vec2::new(1.2, 0.4));
    g.talk_to_wren();
    let t = g.talk.as_ref().expect("talking");
    assert_eq!(t.who, "Wren, la gardienne des lanternes");
    assert!(t.text.starts_with("Bonsoir, voyageur"), "{}", t.text);
    assert_eq!(t.choices[0], "Qu'est-ce qui les a éteintes ?");
}

/// Blows, misses and bites say so where they happen, and the words
/// float away.
#[test]
fn what_happens_pops_up() {
    let mut g = Garden::new();
    g.deed(Deed::Hunt);
    let at = wolf_at(&g);
    put(&mut g, Vec2::new(at.x, at.z) + Vec2::new(1.0, 0.0));
    g.figure.facing = Vec3::NEG_X;
    g.strike();
    g.figure.facing = Vec3::X;
    g.strike();
    g.bitten(at);
    let words: Vec<&str> = g.pops.iter().map(|p| p.text).collect();
    assert_eq!(words, ["hit", "miss", "-1"]);
    for _ in 0..60 {
        g.advance(1.0 / 60.0, Vec3::ZERO);
    }
    assert!(g.pops.is_empty(), "gone after a moment: {}", g.pops.len());
}

#[test]
fn the_other_views_see_from_good_places() {
    let mut g = Garden::new();
    // The flyover, every 0.1 s round its loop: above the hill and out
    // of every stone, never jumping.
    let phys = g.sim.world.resource::<Physics>();
    let pillar = g.land.ground(pillar_at(0).x, pillar_at(0).y) + Vec3::Y;
    assert!(!phys.overlapping_ball(pillar, 0.5, &[g.ground]).is_empty(), "(the check finds stone)");
    let (mut last, mut lowest, mut fastest) = (None::<Vec3>, f32::MAX, 0.0f32);
    for i in 0..=(g.flyover.duration() * 10.0) as i32 {
        let k = g.flyover.sample(i as f32 * 0.1).unwrap();
        let p = k.position;
        lowest = lowest.min(p.y - g.land.height_at(p.x, p.z));
        let inside = phys.overlapping_ball(p, 0.5, &[g.ground]);
        assert!(inside.is_empty(), "at {:.1} s inside {inside:?} at {p}", i as f32 * 0.1);
        if let Some(l) = last {
            fastest = fastest.max(p.distance(l) / 0.1);
        }
        last = Some(p);
    }
    assert!(lowest > 1.0, "{lowest}");
    assert!(fastest < 3.5, "{fastest} m/s");
    // Through the figure's eyes: walking ahead goes where it looks, the
    // eye at head height.
    g.view = View::Eyes;
    g.eyes.yaw = 1.0;
    let from = g.figure.pos;
    for _ in 0..120 {
        let (_, ahead) = g.eyes.ground_axes();
        g.advance(1.0 / 60.0, ahead);
    }
    let went = g.figure.pos - from;
    let (_, ahead) = g.eyes.ground_axes();
    assert!(went.dot(ahead) > 1.5 && went.dot(ahead) > 4.0 * went.cross(ahead).length(), "{went}");
    let eye = g.eyes.eye_position().y - g.figure.pos.y;
    assert!((1.5..1.7).contains(&eye), "{eye}");
    // The isometric view keeps the figure in the middle.
    g.view = View::Isometric;
    g.iso.snap();
    let mut cam = aengine::raster::Camera3D::default();
    g.iso.apply(&mut cam);
    let p = cam.project(g.figure.pos, 1.6).unwrap();
    assert!(p.x.abs() < 0.01 && p.y.abs() < 0.01, "{p}");
}

/// The isometric view pans smoothly after the walker: no frame moves
/// the picture by a whole letter cell (snapped to the grid it jumped
/// one every 10–11 frames, which read as a shake with every step).
#[test]
fn the_isometric_view_pans_smoothly() {
    let mut g = Garden::new();
    g.view = View::Isometric;
    g.iso.track(g.figure.pos);
    g.iso.snap();
    let mut cam = aengine::raster::Camera3D::default();
    let (cols, rows, aspect) = (296.0, 100.0, 1.64);
    let (mut last, mut biggest, mut went) = (None::<Vec3>, 0.0f32, 0.0f32);
    for _ in 0..240 {
        let (_, ahead) = g.iso.ground_axes();
        g.advance(1.0 / 60.0, ahead);
        g.iso.apply(&mut cam);
        if let Some(l) = last {
            let d = cam.position - l;
            let cells =
                Vec2::new(d.dot(cam.right()) / (g.iso.height * aspect / cols), d.dot(cam.up()) / (g.iso.height / rows));
            biggest = biggest.max(cells.length());
            went += cells.length();
        }
        last = Some(cam.position);
    }
    assert!(went > 10.0, "it panned: {went} cells");
    assert!(biggest < 0.5, "a frame moved {biggest} cells");
}

#[test]
fn the_fox_chooses_what_to_do() {
    let mut g = Garden::new();
    // (The figure walks its trail by itself, as after o.)
    g.trail = true;
    let mut log: Vec<FoxDo> = Vec::new();
    let note = |g: &Garden, log: &mut Vec<FoxDo>| {
        if log.last() != Some(&g.fox.doing()) {
            log.push(g.fox.doing());
        }
    };
    // The trail up until the fox has caught up.
    let mut t = 0;
    while g.fox.doing() != FoxDo::Follow
        || g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation.distance(g.figure.pos) > 2.5
    {
        g.advance(1.0 / 60.0, Vec3::ZERO);
        note(&g, &mut log);
        t += 1;
        assert!(t < 60 * 60, "the fox comes to the figure: {log:?}");
    }
    // Standing still (holding a key's worth of nothing: by hand, so the
    // trail doesn't resume) for 8 s.
    g.trail = false;
    for _ in 0..60 * 8 {
        g.advance(1.0 / 60.0, Vec3::ZERO);
        g.trail = false;
        note(&g, &mut log);
    }
    // Then off down the hill.
    for _ in 0..60 * 5 {
        g.advance(1.0 / 60.0, Vec3::new(1.0, 0.0, 1.0).normalize());
        note(&g, &mut log);
    }
    eprintln!("fox did: {log:?}");
    let after = |a: FoxDo, b: FoxDo| {
        let i = log.iter().position(|&x| x == a);
        i.is_some_and(|i| log[i..].contains(&b))
    };
    assert!(log.contains(&FoxDo::Follow), "follows: {log:?}");
    assert!(after(FoxDo::Follow, FoxDo::Rest), "rests when the figure stops: {log:?}");
    assert!(after(FoxDo::Rest, FoxDo::Sniff), "sniffs about after a while: {log:?}");
    assert_eq!(log.last(), Some(&FoxDo::Follow), "follows again: {log:?}");
}

/// A frame by the fire and the fox, headless at the user's window size:
/// `NG_SHOT=dir cargo test --release --example night_garden snapshot -- --ignored`
/// (`NG_YAW`, `NG_DIST` turn and move the camera).
#[test]
#[ignore]
fn snapshot() {
    let Ok(dir) = std::env::var("NG_SHOT") else { return };
    let ctx = aengine::render::gpu::headless_context().unwrap();
    let mut g = Garden::new();
    g.scene = Some(Scene::new(Gpu3D::with_context(&ctx).unwrap(), &g.land, g.models()).unwrap());
    let env = |k: &str, d: f32| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let fire = g.land.ground(RUIN.x, RUIN.y);
    let fox = fire + FOX_SPOT;
    for _ in 0..30 {
        g.advance(1.0 / 60.0, Vec3::ZERO);
    }
    // `NG_WALK` seconds: the figure walks off from the fire first (the
    // fox follows), and the shot looks at the fox.
    let walk = env("NG_WALK", 0.0);
    let mut fox = fox;
    if walk > 0.0 {
        let to = g.land.ground(RUIN.x, RUIN.y) - g.figure.pos;
        for f in 0..(walk * 60.0) as usize {
            let d = if f < 120 { Vec3::new(to.x, 0.0, to.z) } else { Vec3::new(-1.0, 0.0, 0.4) };
            g.advance(1.0 / 60.0, d.normalize());
        }
        fox = g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation;
    }
    g.camera.orbit.target = (fire + fox) / 2.0 + Vec3::Y * 0.4;
    if walk > 0.0 {
        g.camera.orbit.target = (fox + g.figure.pos) / 2.0 + Vec3::Y * 0.5;
    }
    // `NG_PAINT`: the painted look (no letters), to see shapes.
    if std::env::var("NG_PAINT").is_ok() {
        g.letters = false;
    }
    let (lo, hi) = g.fox.model.bounds();
    eprintln!(
        "fox at {:?}, lift {:.2}, size {:?}, walk {:.2} run {:.2} m/s",
        g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation,
        g.fox.lift,
        (hi - lo) * FOX_SCALE,
        g.fox.walk.1,
        g.fox.run.1
    );
    // `NG_FIGHT`: the wolf out in the meadow, crouching to spring at the
    // figure (`NG_WREN`: at Wren by the fire instead).
    if std::env::var("NG_FIGHT").is_ok() {
        g.deed(Deed::Hunt);
        put(&mut g, WOLF_DEN + Vec2::new(4.0, -1.0));
        for _ in 0..60 * 20 {
            let w = g.wolf.as_ref().unwrap();
            if w.doing() == WolfDo::Crouch && w.time() > 0.3 {
                break;
            }
            let d = wolf_at(&g) - g.figure.pos;
            g.advance(1.0 / 60.0, Vec3::new(d.x, 0.0, d.z).normalize() * 0.02);
        }
        // `NG_END`: then the last blow lands (the wolf falls), and the
        // figure is bitten down too (both lying where they fell).
        if std::env::var("NG_END").is_ok() {
            let at = wolf_at(&g);
            let w = g.wolf.as_mut().unwrap();
            w.hp = 1;
            w.struck(at, g.figure.pos);
            g.hero.hp = 1;
            g.bitten(at);
            for _ in 0..90 {
                g.advance(1.0 / 60.0, Vec3::ZERO);
            }
        }
        g.camera.orbit.target = (wolf_at(&g) + g.figure.pos) / 2.0 + Vec3::Y * 0.5;
    }
    if std::env::var("NG_WREN").is_ok() {
        put(&mut g, RUIN + KEEPER_SPOT + Vec2::new(1.2, 0.4));
        for _ in 0..60 {
            g.advance(1.0 / 60.0, Vec3::ZERO);
        }
        // `NG_TALK`: talking with her.
        if std::env::var("NG_TALK").is_ok() {
            g.talk_to_wren();
            for _ in 0..50 {
                g.advance(1.0 / 60.0, Vec3::ZERO);
            }
        }
        let wren = g.sim.world.get::<Transform>(g.keeper.entity).unwrap().translation;
        g.camera.orbit.target = (wren + g.figure.pos) / 2.0 + Vec3::Y * 0.8;
    }
    // `NG_FACE`: look the figure in the face (`NG_FACE=wren`: Wren).
    if let Ok(who) = std::env::var("NG_FACE") {
        let at = if who == "wren" {
            g.sim.world.get::<Transform>(g.keeper.entity).unwrap().translation + Vec3::Y * 1.38
        } else {
            // (Facing +z, so `NG_YAW` 0 looks it in the face.)
            g.figure.facing = Vec3::Z;
            g.figure.pos + Vec3::Y * 1.5
        };
        g.camera.orbit.target = at;
    }
    // `NG_POST`: look at the first lantern post (`NG_POST=lit`: lit).
    if let Ok(how) = std::env::var("NG_POST") {
        if how == "lit" {
            g.lit = [1.0; 4];
        }
        let p = POSTS[0];
        g.camera.orbit.target = g.land.ground(p.x, p.y) + Vec3::Y * 1.3;
    }
    // `NG_WOLF_CLIP=c:t`: the wolf in clip c, t seconds in.
    if let Ok(v) = std::env::var("NG_WOLF_CLIP") {
        let (c, t) = v.split_once(':').unwrap();
        let w = g.wolf.as_mut().unwrap();
        w.player.play(&g.wolf_model, 0, c.parse().unwrap(), Play::default().once());
        w.player.update(&g.wolf_model, t.parse().unwrap());
    }
    // `NG_WOLF`: look at the wolf itself.
    if std::env::var("NG_WOLF").is_ok() {
        g.camera.orbit.target = wolf_at(&g) + Vec3::Y * 0.3;
    }
    // `NG_SIT`: the fox sat (0..1).
    if let Ok(v) = std::env::var("NG_SIT") {
        g.fox.sit = v.parse().unwrap();
    }
    // `NG_FOX`: look at the fox itself.
    if std::env::var("NG_FOX").is_ok() {
        g.camera.orbit.target = g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation + Vec3::Y * 0.3;
    }
    g.camera.orbit.yaw = env("NG_YAW", 2.3);
    g.camera.orbit.pitch = env("NG_PITCH", -0.15);
    g.camera.orbit.distance = env("NG_DIST", 2.2);
    g.camera.clear = f32::INFINITY;
    g.lift = 0.0;
    g.trail = false;
    g.paused = true;
    if let Ok(v) = std::env::var("NG_SEP") {
        g.style.separation = v.parse().unwrap();
    }
    let view = Rect::new(0, 0, 160, 50);
    // `NG_BLEND=n`: from the follow view into `NG_VIEW`, shot after n
    // frames of the blend (48 frames = all of it).
    let frames = match std::env::var("NG_BLEND") {
        Ok(n) => {
            let _ = g.render(&mut Grid::new(view.w, view.h), view, (1480, 900));
            g.blend.start(g.drawn.unwrap());
            n.parse().unwrap()
        }
        Err(_) => 20,
    };
    // `NG_VIEW`: eyes (looking `NG_YAW`), iso (turned `NG_TURN`
    // quarters), or fly (at `NG_T` seconds).
    match std::env::var("NG_VIEW").as_deref() {
        Ok("eyes") => {
            g.view = View::Eyes;
            g.eyes.yaw = env("NG_YAW", 2.3);
            g.eyes.pitch = env("NG_PITCH", -0.1);
        }
        Ok("iso") => {
            g.view = View::Isometric;
            g.iso.quarter = env("NG_TURN", 0.0) as i32;
            g.iso.goal_height = env("NG_DIST", 14.0);
            g.iso.track(g.figure.pos);
            g.iso.snap();
        }
        Ok("fly") => {
            g.view = View::Flyover;
            g.fly_t = env("NG_T", 0.0);
        }
        _ => {}
    }
    for _ in 0..frames {
        g.t += 1.0 / 60.0;
        let _ = g.render(&mut Grid::new(view.w, view.h), view, (1480, 900));
    }
    let sc = g.scene.as_ref().unwrap();
    sc.r.wait();
    let img = aengine::render::gpu::read_texture(&ctx.device, &ctx.queue, sc.r.layer_texture().unwrap()).unwrap();
    img.save_png(&format!("{dir}/ng_shot.png")).unwrap();
}

/// Frame time headless at 1080p, at full resolution, every lantern lit:
/// `fire` circles the ruin's fire up close (letters fill the screen),
/// `iso` the isometric view over the garden (`AE_BENCH_ONLY` picks one):
/// `cargo test --release --example night_garden frame_time -- --ignored --nocapture`.
#[test]
#[ignore]
fn frame_time() {
    let only = std::env::var("AE_BENCH_ONLY").unwrap_or_default();
    for name in ["fire", "iso"] {
        if !only.is_empty() && !name.contains(only.as_str()) {
            continue;
        }
        let ctx = match aengine::render::gpu::headless_context() {
            Ok(c) => c,
            Err(e) => return eprintln!("skipping Lanterns benchmark: {e}"),
        };
        eprintln!("on {}", ctx.adapter);
        let mut g = Garden::new();
        g.scene = Some(Scene::new(Gpu3D::with_context(&ctx).unwrap(), &g.land, g.models()).unwrap());
        for _ in 0..30 {
            g.advance(1.0 / 60.0, Vec3::ZERO);
        }
        (g.lit, g.scale, g.paused, g.lift, g.trail) = ([1.0; 4], Some(0), true, 0.0, false);
        let fire = g.land.ground(RUIN.x, RUIN.y);
        g.camera.orbit.target = fire + Vec3::Y * 0.6;
        g.camera.orbit.pitch = -0.2;
        g.camera.clear = f32::INFINITY;
        if name == "iso" {
            g.view = View::Isometric;
            g.iso.goal_height = 14.0;
            g.iso.track(g.figure.pos);
            g.iso.snap();
        }
        let view = Rect::new(0, 0, 240, 68);
        let frames = 300;
        let mut start = std::time::Instant::now();
        aengine::profile::set_enabled(true);
        for f in 0..frames + 10 {
            if f == 10 {
                g.scene.as_ref().unwrap().r.wait();
                g.scene.as_mut().unwrap().r.flush_timings();
                aengine::profile::clear();
                start = std::time::Instant::now();
            }
            aengine::profile::frame();
            g.t += 1.0 / 60.0;
            // Round the fire, in close and back out.
            g.camera.orbit.yaw = f as f32 * 0.02;
            g.camera.orbit.distance = 4.0 + 2.0 * (f as f32 * 0.03).sin();
            let _ = g.render(&mut Grid::new(view.w, view.h), view, (1920, 1080));
            if f == frames + 9 {
                eprintln!("  last frame: {:?}", g.scene.as_ref().unwrap().r.stats);
            }
        }
        g.scene.as_ref().unwrap().r.wait();
        let ms = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        g.scene.as_mut().unwrap().r.flush_timings();
        aengine::profile::frame();
        let report = aengine::profile::report(frames + 1);
        aengine::profile::set_enabled(false);
        eprintln!("{name:<5} {ms:5.1} ms ({:3.0} fps)\n  {}", 1000.0 / ms, report.gpu_line());
    }
}

/// Letters in motion: how much of the picture changes from frame to
/// frame in letters, against the painted look in the same motion (what
/// the motion itself changes): standing, a slow pan, walking with the
/// follow camera. `cargo test --release --example night_garden
/// letters_in_motion -- --ignored --nocapture`.
#[test]
#[ignore]
fn letters_in_motion() {
    let ctx = aengine::render::gpu::headless_context().unwrap();
    type Step = fn(&mut Garden, usize) -> Vec3;
    let runs: [(&str, Step); 3] = [
        ("standing", |_, _| Vec3::ZERO),
        ("slow pan", |g, _| {
            g.camera.orbit.yaw += 0.15 / 60.0;
            Vec3::ZERO
        }),
        ("walking", |_, _| Vec3::new(-1.0, 0.0, 0.3).normalize()),
    ];
    for (name, step) in runs {
        let mut churn = [0.0f32; 2];
        for (k, letters) in [true, false].into_iter().enumerate() {
            let mut g = Garden::new();
            g.scene = Some(Scene::new(Gpu3D::with_context(&ctx).unwrap(), &g.land, g.models()).unwrap());
            g.letters = letters;
            let view = Rect::new(0, 0, 160, 50);
            let mut last: Option<Vec<u8>> = None;
            let (mut changed, mut frames) = (0.0, 0);
            for f in 0..70 {
                let d = step(&mut g, f);
                g.advance(1.0 / 60.0, d);
                g.t += 1.0 / 60.0;
                let _ = g.render(&mut Grid::new(view.w, view.h), view, (1480, 900));
                if f < 30 {
                    continue;
                }
                let sc = g.scene.as_ref().unwrap();
                sc.r.wait();
                let img =
                    aengine::render::gpu::read_texture(&ctx.device, &ctx.queue, sc.r.layer_texture().unwrap()).unwrap();
                let luma: Vec<u8> = (0..img.h)
                    .flat_map(|y| (0..img.w).map(move |x| (x, y)))
                    .map(|(x, y)| {
                        let p = img.pixel(x, y);
                        ((p.r as u32 * 2 + p.g as u32 * 5 + p.b as u32) / 8) as u8
                    })
                    .collect();
                if let Some(l) = &last {
                    let n = l.iter().zip(&luma).filter(|(a, b)| a.abs_diff(**b) > 16).count();
                    changed += n as f32 / luma.len() as f32;
                    frames += 1;
                }
                last = Some(luma);
            }
            churn[k] = changed / frames as f32 * 100.0;
        }
        eprintln!("{name:<9} letters {:5.2}% · painted {:5.2}% of pixels change a frame", churn[0], churn[1]);
    }
}
