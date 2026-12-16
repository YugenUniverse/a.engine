use super::*;
use synth::{Pass, filter};

/// A steady hiss to listen to (looping).
fn hiss() -> Sfx {
    let mut rng = synth::Rng::new(5);
    Sfx::one(Sound::from_samples(&Samples::mono(synth::white(1.0, &mut rng)).normalized(0.5)).looping())
}

fn rms(v: &[f32]) -> f32 {
    (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt()
}

/// Loudness (left, right) of an emitter `at`, the listener at the origin
/// facing -z (ears along x).
fn heard(at: Vec3, occlusion: f32) -> (f32, f32, Samples) {
    let mut a = Audio::offline();
    a.outside.wet = 0.0;
    a.update();
    let mut e = a.emitter(Bus::Effects, at, Spatial { reverb: 0.0, ..Spatial::default() });
    e.play(&hiss());
    e.set_occlusion(occlusion);
    a.render(0.3); // (past the eases)
    let s = a.render(0.5);
    (rms(&s.left), rms(&s.right), s)
}

#[test]
fn sounds_fade_with_distance() {
    let (l1, r1, _) = heard(Vec3::new(0.0, 0.0, -1.0), 0.0);
    let (l2, r2, _) = heard(Vec3::new(0.0, 0.0, -10.0), 0.0);
    let (l3, r3, _) = heard(Vec3::new(0.0, 0.0, -40.0), 0.0);
    assert!(l1 + r1 > (l2 + r2) * 1.5, "near louder than far: {l1} vs {l2}");
    assert!(l3 + r3 < 1e-4, "past `far` silent: {l3}");
}

#[test]
fn sounds_pan_to_their_side() {
    let (l, r, _) = heard(Vec3::new(3.0, 0.0, 0.0), 0.0);
    assert!(r > l * 2.0, "on the right, louder in the right ear: {l} {r}");
    let (l, r, _) = heard(Vec3::new(-3.0, 0.0, 0.0), 0.0);
    assert!(l > r * 2.0, "on the left, the left: {l} {r}");
}

#[test]
fn behind_a_wall_sounds_are_muffled() {
    let bright = |s: &Samples| {
        let mut h = s.left.clone();
        filter(&mut h, Pass::High, 3000.0, 0.7);
        rms(&h) / rms(&s.left).max(1e-9)
    };
    let (lo, ro, open) = heard(Vec3::new(0.0, 0.0, -2.0), 0.0);
    let (lw, rw, wall) = heard(Vec3::new(0.0, 0.0, -2.0), 1.0);
    assert!(lw + rw < (lo + ro) * 0.5, "quieter: {lo} → {lw}");
    assert!(bright(&wall) < bright(&open) * 0.2, "the highs gone: {} → {}", bright(&open), bright(&wall));
}

#[test]
fn reverb_follows_the_listener_from_zone_to_zone() {
    let hall = ReverbZone { center: Vec3::ZERO, radius: 4.0, fade: 2.0, wet: 0.6, size: 0.85, damping: 0.2 };
    let outside = ReverbZone { wet: 0.05, size: 0.4, damping: 0.7, ..hall };
    let inside = reverb_at(&[hall], &outside, Vec3::new(1.0, 0.0, 0.0));
    let edge = reverb_at(&[hall], &outside, Vec3::new(5.0, 0.0, 0.0));
    let out = reverb_at(&[hall], &outside, Vec3::new(9.0, 0.0, 0.0));
    assert!((inside.0 - 0.6).abs() < 1e-5 && (out.0 - 0.05).abs() < 1e-5);
    assert!(edge.0 < inside.0 && edge.0 > out.0, "halfway at the edge: {edge:?}");

    // And heard: a click rings on inside the hall, not out in the open.
    let tail = |at: Vec3| {
        let mut a = Audio::offline();
        a.zones.push(hall);
        a.outside = outside;
        a.set_listener(at, Quat::IDENTITY);
        a.update();
        a.render(0.4);
        let click = Sfx::one(Sound::from_samples(&synth::bite(1)));
        a.play_at(&click, Bus::Effects, at + Vec3::NEG_Z, Spatial::default(), 0.0);
        let s = a.render(1.2);
        rms(&s.left[(0.4 * 44_100.0) as usize..])
    };
    let (rings, dry) = (tail(Vec3::ZERO), tail(Vec3::new(20.0, 0.0, 0.0)));
    assert!(rings > dry * 3.0, "the hall rings on: {rings} vs {dry}");
}

#[test]
fn volumes_and_mute() {
    let level = |v: Volumes| {
        let mut a = Audio::offline();
        a.set_volumes(v);
        a.render(0.2);
        a.play(&hiss(), Bus::Effects, 1.0, 0.0);
        rms(&a.render(0.3).left)
    };
    let full = level(Volumes { master: 1.0, effects: 1.0, ..Volumes::default() });
    let half = level(Volumes { master: 1.0, effects: 0.5, ..Volumes::default() });
    let other = level(Volumes { master: 1.0, effects: 1.0, music: 0.0, ..Volumes::default() });
    let muted = level(Volumes { muted: true, ..Volumes::default() });
    assert!((half / full - 0.5).abs() < 0.05, "the bus at half: {}", half / full);
    assert!((other / full - 1.0).abs() < 0.05, "another bus's volume doesn't touch it");
    assert!(muted < full * 0.01);
    let v = Volumes { music: 0.25, muted: true, ..Volumes::default() };
    assert_eq!(Volumes::from_line(&v.to_line()), v);
}

#[test]
fn takes_vary_and_never_repeat() {
    let sfx = Sfx::made((0..4).map(synth::grass_step)).vary(2.0, 3.0);
    let mut last = usize::MAX;
    let mut seen = [0; 4];
    let mut pitches = Vec::new();
    for _ in 0..200 {
        let (i, p, db) = sfx.pick();
        assert_ne!(i, last, "never the same take twice running");
        assert!(p.abs() <= 2.0 && db.abs() <= 3.0);
        seen[i] += 1;
        last = i;
        pitches.push(p);
    }
    assert!(seen.iter().all(|&n| n > 25), "each take comes up: {seen:?}");
    assert!(pitches.iter().any(|&p| p > 1.0) && pitches.iter().any(|&p| p < -1.0));
}

#[test]
fn music_layers_fade_in_time_together() {
    // Two layers: a low tone and a high one. Calm: only the low; tense:
    // both. Each heard by its band.
    let low = Samples::mono(synth::sine(1.0, |_| 200.0)).normalized(0.4);
    let high = Samples::mono(synth::sine(1.0, |_| 3000.0)).normalized(0.4);
    let music = Music::new(vec![Sound::from_samples(&low), Sound::from_samples(&high)]);
    let mut a = Audio::offline();
    a.set_volumes(Volumes { master: 1.0, music: 1.0, ..Volumes::default() });
    a.play_music(&music, &[1.0, 0.0], 0.0);
    a.render(0.2);
    let band = |s: &Samples| {
        let mut h = s.left.clone();
        filter(&mut h, Pass::High, 1500.0, 0.7);
        rms(&h)
    };
    let calm = a.render(0.3);
    a.set_layers(&[1.0, 1.0], 0.5);
    let fading = a.render(0.25);
    a.render(0.4);
    let tense = a.render(0.3);
    assert!(band(&calm) < 0.01, "calm: no high layer");
    assert!(band(&fading) > band(&calm) && band(&fading) < band(&tense), "it fades in");
    assert!(band(&tense) > 0.15, "tense: the high layer full");
    assert_eq!(a.layers(), &[1.0, 1.0]);
    // A loop of one second keeps going round.
    a.render(1.5);
    assert!(rms(&a.render(0.3).left) > 0.1, "the music loops");
    a.stop_music(0.1);
    a.render(0.3);
    assert!(rms(&a.render(0.2).left) < 1e-4, "stopped");
}

#[test]
fn files_and_generated_sounds_alike() {
    let s = synth::chime(660.0, 0.5);
    let sound = Sound::from_samples(&s);
    assert!((sound.duration() - 0.5).abs() < 0.01);
    assert_eq!(sound.samples(), s);
    assert!(Sound::load("no/such/file.ogg").is_err());
}

#[test]
fn the_cc0_sounds_load() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/sounds/kenney_rpg");
    for name in ["footstep00", "footstep09", "chop", "cloth1", "metalLatch"] {
        let s = Sound::load(format!("{dir}/{name}.ogg")).unwrap();
        assert!(s.duration() > 0.1 && s.duration() < 1.0, "{name}: {}", s.duration());
        assert!(s.samples().rms() > 0.005, "{name} is heard");
    }
}

/// What making sounds in code costs (run with --release --ignored
/// --nocapture): a game makes its set once, at start.
#[test]
#[ignore]
fn synth_cost() {
    let time = |name: &str, f: &dyn Fn() -> Samples| {
        let t = std::time::Instant::now();
        let s = f();
        eprintln!("{name}: {:.1} ms for {:.1} s of sound", t.elapsed().as_secs_f32() * 1000.0, s.duration());
    };
    time("fire 8 s", &|| synth::fire(8.0, 1));
    time("wind 12 s", &|| synth::wind(12.0, 1));
    time("pad 12 s, 5 notes", &|| synth::pad(&[50.0, 57.0, 62.0, 65.0, 69.0], 12.0, 1));
    time("pulse 16 beats", &|| synth::pulse(38.0, 74.0, 80.0, 16));
    time("growl 0.9 s", &|| synth::growl(0.9, 1));
    time("chime 2.5 s", &|| synth::chime(880.0, 2.5));
}

#[test]
fn footsteps_by_surface_and_knocks_by_speed() {
    let steps = Footsteps::new()
        .with("grass", Sfx::made([synth::grass_step(1)]))
        .with("stone", Sfx::made([synth::knock(synth::Material::STONE, 1)]));
    assert_eq!(steps.get("stone").unwrap().sounds[0].duration(), synth::knock(synth::Material::STONE, 1).duration());
    assert_eq!(steps.get("lava").unwrap().sounds[0].duration(), synth::grass_step(1).duration(), "unknown: the first");
    assert_eq!(steps.surfaces().collect::<Vec<_>>(), ["grass", "stone"]);
    assert_eq!(impact_gain(0.5, 1.0, 5.0), 0.0);
    assert!((impact_gain(2.0, 1.0, 5.0) - 0.5).abs() < 1e-6);
    assert_eq!(impact_gain(9.0, 1.0, 5.0), 1.0);
}

#[test]
fn a_speaker_babbles_every_other_letter() {
    let mut wren = Speaker::new(200.0, 1);
    let spoken = "Hello, wren.".chars().filter(|&c| wren.letter(c).is_some()).count();
    // "Hello" speaks on H, l, o; "wren" on w, e.
    assert_eq!(spoken, 5);
    let mut a = Audio::offline();
    let mut s = Speaker::new(150.0, 2);
    let sfx = s.letter('a').unwrap().clone();
    a.play(&sfx, Bus::Voice, 1.0, 0.0);
    assert!(rms(&a.render(0.1).left) > 0.01, "heard");
}

/// Many sounds at once (a battle: one-shots in flight, torches all over)
/// never crash the game: past the mixer's room, more emitters are silent.
#[test]
fn running_out_of_tracks_goes_quiet_not_down() {
    let mut a = Audio::offline();
    let s = hiss();
    for i in 0..400 {
        a.play_at(&s, Bus::Effects, Vec3::new(i as f32, 0.0, 0.0), Spatial::default(), 0.0);
    }
    let mut emitters: Vec<Emitter> =
        (0..400).map(|i| a.emitter(Bus::Ambience, Vec3::X * i as f32, Spatial::default())).collect();
    for e in &mut emitters {
        e.play(&s);
        e.set_position(Vec3::ONE);
        e.set_occlusion(0.5);
        e.set_gain(0.5, 0.1);
    }
    assert!(emitters.iter().any(Emitter::is_silent) && !emitters[0].is_silent());
    let heard = a.render(0.1);
    assert!(heard.rms() > 0.0);
}

/// A settings line with nonsense in it keeps the defaults, and a NaN gain
/// is silence (not a NaN volume in the mixer).
#[test]
fn nan_volumes_are_refused() {
    let v = Volumes::from_line("master=NaN music=inf effects=0.3");
    assert_eq!(v.master, Volumes::default().master);
    assert_eq!(v.music, 1.0, "infinity clamps to full");
    assert_eq!(v.effects, 0.3);
    assert_eq!(decibels(f32::NAN), Decibels::SILENCE.0);
}
