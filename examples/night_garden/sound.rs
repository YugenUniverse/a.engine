//! The garden's sound (`ae_audio`): what the game says happened ([`Cue`]s)
//! played in 3D, the fire and the lit lanterns as places in the world, the
//! wind about you, and music that goes tense when the wolf is near.
//!
//! The steps, blows and the lantern's rattle are recordings (Kenney's CC0
//! RPG pack, assets/sounds); the fire, wind, chimes, whoosh, growl, bite,
//! grass and the music are made in code (`ae_audio::synth`). A step in
//! grass is a recorded step, muffled, under a made rustle of blades.

use aengine::audio::synth::{self, Pass, Samples};
use aengine::audio::{Audio, Bus, Emitter, Footsteps, Music, ReverbZone, Sfx, Sound, Spatial, Speaker, Volumes};
use aengine::raster::glam::{Quat, Vec3};

/// Something the garden heard happen this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cue {
    /// A foot landed, on a surface (`ae_physics::Surface` names: the ruin's
    /// stone, the posts' wood, the trail's dirt, grass).
    Step {
        at: Vec3,
        surface: &'static str,
    },
    /// A paw landed: the fox's, or the wolf's (`big`).
    Paw {
        at: Vec3,
        big: bool,
        surface: &'static str,
    },
    /// A loose stone knocked down (louder the harder: `gain`).
    Knock {
        at: Vec3,
        gain: f32,
    },
    /// A letter of a line spelled out, and who says it.
    Letter {
        c: char,
        who: &'static str,
    },
    /// A hard landing from a jump.
    Land {
        at: Vec3,
    },
    /// The lantern swung.
    Swing {
        at: Vec3,
    },
    /// The blow landed on the wolf (it fell to it: `dead`).
    Hit {
        at: Vec3,
        dead: bool,
    },
    /// The wolf, getting ready to spring.
    Growl {
        at: Vec3,
    },
    /// It springs.
    Lunge {
        at: Vec3,
    },
    /// Its bite landed on the figure.
    Bite {
        at: Vec3,
    },
    /// It came apart in sparks.
    Embers {
        at: Vec3,
    },
    /// A lantern post lit.
    Lit {
        at: Vec3,
    },
    /// The figure went down; woke by the fire.
    Down {
        at: Vec3,
    },
    Wake,
    /// A line of talk, or a choice moved.
    Blip,
}

/// What plays under a line as it spells out (`n` cycles): a soft hummed
/// voice, quiet ticks, or nothing. (A buzzier babble was tried first and
/// not liked.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TalkSound {
    #[default]
    Voice,
    Ticks,
    Off,
}

impl TalkSound {
    pub fn next(self) -> Self {
        match self {
            TalkSound::Voice => TalkSound::Ticks,
            TalkSound::Ticks => TalkSound::Off,
            TalkSound::Off => TalkSound::Voice,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            TalkSound::Voice => "voice",
            TalkSound::Ticks => "ticks",
            TalkSound::Off => "off",
        }
    }
}

/// How the music goes: 0 calm, 1 the wolf at you; `done`: the lanterns
/// lit again (a warmer chord in place of the calm one).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mood {
    pub tension: f32,
    pub done: bool,
}

impl Mood {
    /// The music layers' gains: the calm bed, the tense pulse, the warm bed.
    pub fn mix(self) -> [f32; 3] {
        let t = self.tension.clamp(0.0, 1.0);
        let bed = 1.0 - 0.45 * t;
        if self.done { [0.0, t, bed] } else { [bed, t, 0.0] }
    }
}

const SOUNDS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/sounds/kenney_rpg");
/// Music: 16 beats at 80 a minute (12 s), every layer the same length.
const BPM: f32 = 80.0;
const BEATS: usize = 16;

fn load(name: &str) -> Result<Sound, String> {
    Sound::load(format!("{SOUNDS}/{name}.ogg"))
}

/// A soft, steady tone for a lit lantern: two high sines a fifth apart,
/// shimmering slowly (a seamless loop).
fn lantern_hum(seed: u64) -> Samples {
    let mut rng = synth::Rng::new(seed);
    let secs = 6.0;
    let wob = synth::wander(secs + 1.0, 0.4, &mut rng);
    let hz = synth::note(81.0);
    let mut v = synth::sine(secs + 1.0, |_| hz);
    let fifth = synth::sine(secs + 1.0, |_| hz * 1.5);
    for (i, x) in v.iter_mut().enumerate() {
        *x = (*x + fifth[i] * 0.5) * (0.7 + 0.3 * wob[i]);
    }
    Samples::mono(v).looped(1.0).normalized(0.25)
}

/// Played `k` times as fast (and so higher by as much): linear
/// interpolation, fine for short effects.
fn resample(s: &Samples, k: f32) -> Samples {
    let n = (s.len() as f32 / k) as usize;
    let at = |v: &[f32], i: usize| {
        let x = i as f32 * k;
        let (j, f) = (x as usize, x.fract());
        let a = v.get(j).copied().unwrap_or(0.0);
        a + (v.get(j + 1).copied().unwrap_or(0.0) - a) * f
    };
    Samples::stereo((0..n).map(|i| at(&s.left, i)).collect(), (0..n).map(|i| at(&s.right, i)).collect())
}

/// Paw steps: soft pads, and on stone a faint tap of claws; a small
/// animal's higher and quieter, a big one's lower and louder.
fn paws(big: bool) -> Footsteps {
    let pad = move |i: u64| synth::paw_step(i + big as u64 * 10);
    let claws = move |i: u64| {
        let mut out = pad(i);
        out.mix(&synth::knock(synth::Material::STONE, i + 40), 0.0, 0.25, 0.0);
        let mut c = synth::white(0.01, &mut synth::Rng::new(i));
        synth::filter(&mut c, Pass::High, 4000.0, 0.7);
        synth::shape(&mut c, synth::strike(0.0005, 0.01));
        out.mix(&Samples::mono(c), 0.01, 0.3, 0.0);
        out.normalized(0.5)
    };
    let (pitch, gain) = if big { (-4.0f32, 0.6) } else { (3.0, 0.3) };
    let set = |takes: Vec<Samples>| {
        let k = 2f32.powf(pitch / 12.0);
        Sfx::made(takes.iter().map(|s| resample(s, k))).vary(1.5, 2.0).gain(gain)
    };
    Footsteps::new().with("grass", set((0..4).map(pad).collect())).with("stone", set((0..4).map(claws).collect()))
}

/// The garden's sounds, and what plays them.
pub struct Sounds {
    pub audio: Audio,
    steps: Footsteps,
    fox_paws: Footsteps,
    wolf_paws: Footsteps,
    knock: Sfx,
    /// Under the talk: soft voices (Wren's, anyone else's) or ticks.
    pub talk: TalkSound,
    wren: Speaker,
    other: Speaker,
    tick: Sfx,
    ticked: usize,
    land: Sfx,
    whoosh: Sfx,
    rattle: Sfx,
    hit: Sfx,
    growl: Sfx,
    lunge: Sfx,
    bite: Sfx,
    sizzle: Sfx,
    chime: Sfx,
    blip: Sfx,
    hum: Sfx,
    pub fire: Emitter,
    /// The lit lanterns' hum (one each, started as each lights).
    lanterns: Vec<Emitter>,
    pub mood: Mood,
}

impl Sounds {
    /// Opens the sound card and makes the sounds (about a second). `None`
    /// without a sound card (the garden goes on silent).
    pub fn open(fire_at: Vec3, ruin: Vec3, posts: &[Vec3]) -> Result<Self, String> {
        let mut audio = Audio::open()?;
        if let Some(line) = volumes_file().and_then(|p| std::fs::read_to_string(p).ok()) {
            audio.set_volumes(Volumes::from_line(&line));
        }
        // The ruin's ring of stone rings a little; the open meadow barely.
        audio.zones.push(ReverbZone { center: ruin, radius: 4.0, fade: 3.0, wet: 0.32, size: 0.72, damping: 0.35 });
        audio.outside = ReverbZone { wet: 0.06, size: 0.45, damping: 0.7, ..audio.outside };

        let steps: Vec<Sound> = (0..10).map(|i| load(&format!("footstep0{i}"))).collect::<Result<_, _>>()?;
        // Grass: the recorded step muffled, under blades brushing past.
        let grass = steps.iter().enumerate().map(|(i, s)| {
            let mut out = s.samples().filtered(|v| synth::filter(v, Pass::Low, 1400.0, 0.7));
            out.scale(0.55);
            let blades = synth::grass_step(i as u64 + 1);
            out.mix(&blades, 0.0, 0.8, 0.0);
            out.normalized(0.7)
        });
        let step_grass = Sfx::made(grass).vary(1.5, 2.0).gain(0.55);
        // Dirt: the recorded step a little muffled, over a crunch of grit.
        let dirt = steps.iter().enumerate().map(|(i, s)| {
            let mut out = s.samples().filtered(|v| synth::filter(v, Pass::Low, 3000.0, 0.7));
            out.scale(0.6);
            out.mix(&synth::gravel_step(i as u64 + 20), 0.0, 0.6, 0.0);
            out.normalized(0.7)
        });
        let step_dirt = Sfx::made(dirt).vary(1.5, 2.0).gain(0.6);
        // Wood (the posts' bases, little else): the step with a hollow knock.
        let wood = steps.iter().take(4).enumerate().map(|(i, s)| {
            let mut out = s.samples();
            out.mix(&synth::knock(synth::Material::WOOD, i as u64), 0.0, 0.4, 0.0);
            out.normalized(0.7)
        });
        let step_wood = Sfx::made(wood).vary(1.0, 2.0).gain(0.7);
        let step_stone = Sfx::new(steps).vary(1.0, 2.0).gain(0.8);
        let steps = Footsteps::new()
            .with("grass", step_grass)
            .with("stone", step_stone)
            .with("dirt", step_dirt)
            .with("wood", step_wood);
        let (fox_paws, wolf_paws) = (paws(false), paws(true));
        let knock = Sfx::made((0..4).map(|i| synth::knock(synth::Material::STONE, i))).vary(2.0, 1.5);
        let land = Sfx::one(load("dropLeather")?).vary(1.0, 1.0);
        let whoosh = Sfx::made((0..4).map(|i| synth::whoosh(0.32, i))).vary(1.5, 1.5).gain(0.7);
        let rattle = Sfx::new(vec![load("metalLatch")?, load("metalClick")?]).vary(1.0, 2.0).gain(0.35);
        let hit = Sfx::one(load("chop")?).vary(1.0, 1.0);
        let growl = Sfx::made((0..3).map(|i| synth::growl(0.9, i))).vary(1.0, 1.0).gain(0.9);
        let lunge = Sfx::made((0..2).map(|i| synth::whoosh(0.22, 10 + i))).vary(-3.0, 0.0).gain(0.8);
        // A bite: the made snap of teeth on a recorded slice.
        let slices = [load("knifeSlice")?, load("knifeSlice2")?];
        let bite = Sfx::made(slices.iter().enumerate().map(|(i, s)| {
            let mut out = synth::bite(i as u64);
            out.mix(&s.samples(), 0.0, 0.35, 0.0);
            out.normalized(0.9)
        }))
        .vary(1.0, 1.0);
        let sizzle = Sfx::made([synth::sizzle(1.4, 3)]);
        let chime = Sfx::made([synth::chime(synth::note(81.0), 2.5), synth::chime(synth::note(76.0), 2.5)]).gain(0.5);
        let blip = Sfx::made([synth::blip(660.0), synth::blip(740.0), synth::blip(587.0)]).vary(0.5, 1.0).gain(0.35);
        let hum = Sfx::one(Sound::from_samples(&lantern_hum(9)).looping()).gain(0.5);
        let fire_loop = Sfx::one(Sound::from_samples(&synth::fire(8.0, 11)).looping()).gain(0.6);

        let beat = 60.0 / BPM;
        let secs = beat * BEATS as f32;
        let music = Music::new(vec![
            Sound::from_samples(&synth::pad(&[50.0, 57.0, 62.0, 65.0, 69.0], secs, 1)),
            Sound::from_samples(&synth::pulse(38.0, 74.0, BPM, BEATS)),
            Sound::from_samples(&synth::pad(&[50.0, 57.0, 62.0, 66.0, 69.0, 74.0], secs, 2)),
        ]);
        let wind = Sfx::one(Sound::from_samples(&synth::wind(12.0, 5)).looping());
        audio.play(&wind, Bus::Ambience, 0.3, 0.0);
        let mood = Mood::default();
        audio.play_music(&music, &mood.mix(), 4.0);

        let mut fire = audio.emitter(Bus::Ambience, fire_at, Spatial { near: 1.2, far: 22.0, pan: 0.7, reverb: 0.6 });
        fire.play(&fire_loop);
        let lanterns = posts
            .iter()
            .map(|&p| audio.emitter(Bus::Ambience, p, Spatial { near: 0.6, far: 7.0, pan: 0.8, reverb: 0.4 }))
            .collect();
        Ok(Self {
            audio,
            steps,
            fox_paws,
            wolf_paws,
            knock,
            talk: TalkSound::default(),
            wren: Speaker::soft(196.0, 3),
            other: Speaker::soft(120.0, 4),
            tick: Sfx::made((0..4).map(|i| {
                synth::knock(synth::Material::WOOD, 60 + i).filtered(|v| synth::filter(v, Pass::Low, 2500.0, 0.7))
            }))
            .vary(1.5, 2.0)
            .gain(0.12),
            ticked: 0,
            land,
            whoosh,
            rattle,
            hit,
            growl,
            lunge,
            bite,
            sizzle,
            chime,
            blip,
            hum,
            fire,
            lanterns,
            mood,
        })
    }

    /// Plays what happened, follows the listener (`at`, facing as `rotation`),
    /// muffles the fire behind stone (`occluded`: 0..1) and moves the music
    /// toward `mood`.
    pub fn update(&mut self, cues: &[Cue], at: Vec3, rotation: Quat, occluded: f32, mood: Mood, dt: f32) {
        self.audio.set_listener(at, rotation);
        let near = Spatial { near: 1.0, far: 25.0, pan: 0.7, reverb: 0.6 };
        let a = &mut self.audio;
        for &c in cues {
            match c {
                Cue::Step { at, surface } => {
                    if let Some(sfx) = self.steps.get(surface) {
                        a.play_at(sfx, Bus::Effects, at, near, 0.0);
                    }
                }
                Cue::Paw { at, big, surface } => {
                    let paws = if big { &self.wolf_paws } else { &self.fox_paws };
                    if let Some(sfx) = paws.get(surface) {
                        a.play_at(sfx, Bus::Effects, at, Spatial { far: if big { 18.0 } else { 10.0 }, ..near }, 0.0);
                    }
                }
                Cue::Knock { at, gain } => {
                    let mut sfx = self.knock.clone();
                    sfx.gain = gain;
                    a.play_at(&sfx, Bus::Effects, at, near, 0.0);
                }
                Cue::Letter { c, who } => match self.talk {
                    TalkSound::Voice => {
                        let voice = if who.starts_with("Wren") { &mut self.wren } else { &mut self.other };
                        if let Some(sfx) = voice.letter(c) {
                            a.play(sfx, Bus::Voice, 0.35, 0.0);
                        }
                    }
                    TalkSound::Ticks => {
                        self.ticked += 1;
                        if c.is_alphanumeric() && self.ticked.is_multiple_of(3) {
                            a.play(&self.tick, Bus::Voice, 1.0, 0.0);
                        }
                    }
                    TalkSound::Off => {}
                },
                Cue::Land { at } => a.play_at(&self.land, Bus::Effects, at, near, 0.0),
                Cue::Swing { at } => {
                    a.play_at(&self.whoosh, Bus::Effects, at, near, 0.0);
                    a.play_at(&self.rattle, Bus::Effects, at, near, 0.0);
                }
                Cue::Hit { at, dead } => {
                    a.play_at(&self.hit, Bus::Effects, at, near, 0.0);
                    a.play_at(&self.rattle, Bus::Effects, at, near, 0.0);
                    if dead {
                        a.play_at(&self.growl, Bus::Effects, at, near, 0.0);
                    }
                }
                Cue::Growl { at } => a.play_at(&self.growl, Bus::Effects, at, near, 0.0),
                Cue::Lunge { at } => a.play_at(&self.lunge, Bus::Effects, at, near, 0.0),
                Cue::Bite { at } => a.play_at(&self.bite, Bus::Effects, at, near, 0.0),
                Cue::Embers { at } => a.play_at(&self.sizzle, Bus::Effects, at, near, 0.0),
                Cue::Lit { at } => {
                    a.play_at(&self.chime, Bus::Effects, at, Spatial { far: 40.0, ..near }, 0.0);
                    if let Some(e) = self
                        .lanterns
                        .iter_mut()
                        .min_by(|x, y| x.position().distance(at).total_cmp(&y.position().distance(at)))
                    {
                        e.play(&self.hum);
                    }
                }
                Cue::Down { at } => a.play_at(&self.land, Bus::Effects, at, near, 0.0),
                Cue::Wake => {
                    a.play(&self.chime, Bus::Effects, 0.6, 0.0);
                }
                Cue::Blip => {
                    a.play(&self.blip, Bus::Voice, 1.0, 0.0);
                }
            }
        }
        self.fire.set_occlusion(occluded);
        // The music eases: quickly tense, slowly calm again.
        let k = if mood.tension > self.mood.tension { 1.5 } else { 0.25 };
        self.mood.tension += (mood.tension - self.mood.tension) * (1.0 - (-dt * k).exp());
        self.mood.done = mood.done;
        let mix = self.mood.mix();
        if mix.iter().zip(self.audio.layers()).any(|(m, l)| (m - l).abs() > 0.02) {
            let fade = if self.mood.done { 3.0 } else { 0.25 };
            self.audio.set_layers(&mix, fade);
        }
        self.audio.update();
    }

    /// Volume settings (kept in a file between runs).
    pub fn set_volumes(&mut self, v: Volumes) {
        self.audio.set_volumes(v);
        if let Some(p) = volumes_file() {
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(p, v.to_line());
        }
    }
}

/// Where the volume settings are kept.
fn volumes_file() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))?;
    Some(base.join("aengine").join("night_garden_volumes.txt"))
}
