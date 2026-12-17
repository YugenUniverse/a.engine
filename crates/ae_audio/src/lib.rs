//! a.engine audio, on [kira]: sounds from files or made in code
//! ([`synth`]), effects with variation ([`Sfx`]), mixer buses with volume
//! settings ([`Bus`], [`Volumes`]), music in layers that fade in and out
//! together ([`Music`]), and sound in 3D: a listener, emitters that fade
//! with distance and pan, muffled behind walls (occlusion: a low-pass),
//! and reverb that follows the listener from zone to zone
//! ([`ReverbZone`]).
//!
//! The same code runs live ([`Audio::open`], the sound card) or offline
//! ([`Audio::offline`], rendered on demand: tests, and writing sound to a
//! file).
//!
//! ```
//! use ae_audio::{synth, Audio, Bus, Sfx, Sound, Spatial};
//! use glam::{Quat, Vec3};
//!
//! let mut audio = Audio::offline();
//! let crackle = Sfx::one(Sound::from_samples(&synth::fire(2.0, 1).looped(0.0)).looping());
//! let mut fire = audio.emitter(Bus::Ambience, Vec3::new(0.0, 0.0, -4.0), Spatial::default());
//! fire.play(&crackle);
//! audio.set_listener(Vec3::ZERO, Quat::IDENTITY);
//! let heard = audio.render(0.5);
//! assert!(heard.rms() > 0.001);
//! ```

#![warn(missing_docs)]

pub mod synth;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use glam::{Quat, Vec3};
pub use kira;
use kira::backend::{Backend, DefaultBackend, Renderer};
use kira::clock::{ClockHandle, ClockSpeed};
use kira::effect::filter::{FilterBuilder, FilterHandle};
use kira::effect::reverb::{ReverbBuilder, ReverbHandle};
use kira::listener::ListenerHandle;
use kira::sound::static_sound::{StaticSoundData, StaticSoundHandle, StaticSoundSettings};
use kira::track::{
    SendTrackBuilder, SendTrackHandle, SpatialTrackBuilder, SpatialTrackHandle, TrackBuilder, TrackHandle,
};
use kira::{AudioManager, AudioManagerSettings, Decibels, Easing, Frame, Mix, Panning, PlaybackRate, StartTime, Tween};

pub use synth::Samples;

/// Linear gain (1 = as is, 0 = silent) as decibels (NaN: silent).
pub fn decibels(gain: f32) -> f32 {
    if gain > 0.001 { 20.0 * gain.log10() } else { Decibels::SILENCE.0 }
}

fn tween(secs: f32) -> Tween {
    Tween { duration: Duration::from_secs_f32(secs.max(0.0)), easing: Easing::Linear, ..Tween::default() }
}

// ----- sounds -------------------------------------------------------------------

/// A sound, held in memory (cheap to clone: the samples are shared).
#[derive(Clone)]
pub struct Sound {
    data: StaticSoundData,
}

impl Sound {
    /// Samples made in code (or processed).
    pub fn from_samples(s: &Samples) -> Self {
        let frames: Arc<[Frame]> = s.left.iter().zip(&s.right).map(|(&left, &right)| Frame { left, right }).collect();
        Self {
            data: StaticSoundData {
                sample_rate: s.rate,
                frames,
                settings: StaticSoundSettings::default(),
                slice: None,
            },
        }
    }

    /// A sound file (Ogg Vorbis).
    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        let bytes = ae_core::files::read(path).map_err(|e| fail(&e))?;
        StaticSoundData::from_cursor(std::io::Cursor::new(bytes)).map(|data| Self { data }).map_err(|e| fail(&e))
    }

    /// A sound file's bytes (`include_bytes!`).
    pub fn from_bytes(bytes: &'static [u8]) -> Result<Self, String> {
        StaticSoundData::from_cursor(std::io::Cursor::new(bytes)).map(|data| Self { data }).map_err(|e| e.to_string())
    }

    /// Plays round and round (until stopped).
    pub fn looping(mut self) -> Self {
        self.data = self.data.loop_region(..);
        self
    }

    /// Whether it plays round and round.
    pub fn is_looping(&self) -> bool {
        self.data.settings.loop_region.is_some()
    }

    /// Seconds.
    pub fn duration(&self) -> f32 {
        self.data.duration().as_secs_f32()
    }

    /// The samples, to process in code (say, a step muffled for grass).
    pub fn samples(&self) -> Samples {
        let n = self.data.num_frames();
        let frames = (0..n).map(|i| self.data.frame_at_index(i).unwrap_or_default());
        let (left, right) = frames.map(|f| (f.left, f.right)).unzip();
        Samples { rate: self.data.sample_rate, left, right }
    }
}

/// A sound effect: one or more takes of it, picked at random (never the
/// same twice running), each played a little higher or lower and louder
/// or softer, so a sound heard again and again (footsteps, blows) doesn't
/// repeat like a machine.
pub struct Sfx {
    /// The takes, at least one.
    pub sounds: Vec<Sound>,
    /// Gain (1: as recorded).
    pub gain: f32,
    /// Up to this far up or down, at random (semitones).
    pub pitch_spread: f32,
    /// Up to this much louder or softer, at random (decibels).
    pub gain_spread: f32,
    seed: AtomicU64,
    last: AtomicUsize,
}

impl Clone for Sfx {
    fn clone(&self) -> Self {
        Self {
            sounds: self.sounds.clone(),
            gain: self.gain,
            pitch_spread: self.pitch_spread,
            gain_spread: self.gain_spread,
            seed: AtomicU64::new(self.seed.load(Ordering::Relaxed)),
            last: AtomicUsize::new(self.last.load(Ordering::Relaxed)),
        }
    }
}

impl Sfx {
    /// An effect of these takes (at least one), played as recorded. Panics on none.
    pub fn new(sounds: Vec<Sound>) -> Self {
        assert!(!sounds.is_empty(), "an Sfx needs a sound");
        let seed = sounds.len() as u64 * 0x2545_F491_4F6C_DD1D + sounds[0].data.frames.len() as u64;
        Self {
            sounds,
            gain: 1.0,
            pitch_spread: 0.0,
            gain_spread: 0.0,
            seed: AtomicU64::new(seed | 1),
            last: AtomicUsize::new(usize::MAX),
        }
    }

    /// An effect of one take.
    pub fn one(sound: Sound) -> Self {
        Self::new(vec![sound])
    }

    /// From samples made in code, one take per buffer.
    pub fn made(takes: impl IntoIterator<Item = Samples>) -> Self {
        Self::new(takes.into_iter().map(|s| Sound::from_samples(&s)).collect())
    }

    /// The same, at this gain.
    pub fn gain(mut self, gain: f32) -> Self {
        self.gain = gain;
        self
    }

    /// Played up to `semitones` higher or lower and `db` louder or softer.
    pub fn vary(mut self, semitones: f32, db: f32) -> Self {
        self.pitch_spread = semitones;
        self.gain_spread = db;
        self
    }

    fn random(&self) -> f32 {
        let mut x = self.seed.load(Ordering::Relaxed);
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.seed.store(x, Ordering::Relaxed);
        (x >> 40) as f32 / (1u64 << 24) as f32
    }

    /// The next take to play: which one, and its pitch (semitones) and
    /// gain (decibels).
    pub fn pick(&self) -> (usize, f32, f32) {
        let n = self.sounds.len();
        let last = self.last.load(Ordering::Relaxed);
        let mut i = (self.random() * n as f32) as usize % n;
        if n > 1 && i == last {
            i = (i + 1 + (self.random() * (n - 1) as f32) as usize % (n - 1)) % n;
        }
        self.last.store(i, Ordering::Relaxed);
        let pitch = (self.random() * 2.0 - 1.0) * self.pitch_spread;
        let db = decibels(self.gain) + (self.random() * 2.0 - 1.0) * self.gain_spread;
        (i, pitch, db)
    }

    fn data(&self, gain: f32, pan: f32) -> StaticSoundData {
        let (i, pitch, db) = self.pick();
        self.sounds[i]
            .data
            .volume(db + decibels(gain))
            .playback_rate(PlaybackRate(2f64.powf(pitch as f64 / 12.0)))
            .panning(Panning(pan))
    }
}

/// A sound playing: stop it, or change its loudness or pitch as it plays.
pub struct Voice(StaticSoundHandle);

impl Voice {
    /// Stops it, fading out over `fade` seconds.
    pub fn stop(&mut self, fade: f32) {
        self.0.stop(tween(fade));
    }

    /// Changes its gain (1: as played), over `fade` seconds.
    pub fn set_gain(&mut self, gain: f32, fade: f32) {
        self.0.set_volume(decibels(gain), tween(fade));
    }

    /// Playback speed (1: as recorded; 2: an octave up).
    pub fn set_rate(&mut self, rate: f32, fade: f32) {
        self.0.set_playback_rate(PlaybackRate(rate as f64), tween(fade));
    }

    /// Whether it has stopped (played out or stopped).
    pub fn finished(&self) -> bool {
        self.0.state() == kira::sound::PlaybackState::Stopped
    }
}

/// Footstep sounds by what's underfoot (a surface's name: "stone",
/// "grass"...; a physics `Surface`'s). An unknown surface plays the first
/// set.
#[derive(Clone, Default)]
pub struct Footsteps {
    sets: Vec<(&'static str, Sfx)>,
}

impl Footsteps {
    /// No sets yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the steps for `surface`.
    pub fn with(mut self, surface: &'static str, sfx: Sfx) -> Self {
        self.sets.push((surface, sfx));
        self
    }

    /// The set for `surface` (the first one if it has none).
    pub fn get(&self, surface: &str) -> Option<&Sfx> {
        self.sets.iter().find(|(s, _)| *s == surface).or(self.sets.first()).map(|(_, x)| x)
    }

    /// The surfaces with a set, in the order added.
    pub fn surfaces(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.sets.iter().map(|(s, _)| *s)
    }
}

/// How loud a knock is from how fast it hit (m/s): nothing below `soft`,
/// full at `hard`, rising as the square root between (a light tap is still
/// heard).
pub fn impact_gain(speed: f32, soft: f32, hard: f32) -> f32 {
    ((speed - soft) / (hard - soft).max(1e-3)).clamp(0.0, 1.0).sqrt()
}

/// A voice that babbles under text as it spells out (talk without words):
/// a syllable for every other letter, its vowel from the letter, at the
/// speaker's pitch (each speaker sounds like themself; a question rises).
pub struct Speaker {
    syllables: Vec<Sfx>,
    count: usize,
    /// Speaks every this many letters.
    every: usize,
}

impl Speaker {
    /// A voice at `hz` (110 a low voice, 220 a high one); `seed` gives its
    /// manner.
    pub fn new(hz: f32, seed: u64) -> Self {
        let syllables = (0..synth::VOWELS.len())
            .map(|v| Sfx::made((0..3).map(|k| synth::syllable(hz, v, seed * 31 + (v * 3 + k) as u64))).vary(0.8, 1.5))
            .collect();
        Self { syllables, count: 0, every: 2 }
    }

    /// A softer voice: hummed syllables ([`synth::hum`]), every third letter.
    pub fn soft(hz: f32, seed: u64) -> Self {
        let syllables = (0..synth::VOWELS.len())
            .map(|v| Sfx::made((0..3).map(|k| synth::hum(hz, v, seed * 31 + (v * 3 + k) as u64))).vary(0.6, 1.0))
            .collect();
        Self { syllables, count: 0, every: 3 }
    }

    /// The syllable to play as `c` is spelled out, if any (spaces and
    /// punctuation are pauses; every other letter speaks).
    pub fn letter(&mut self, c: char) -> Option<&Sfx> {
        if !c.is_alphabetic() {
            self.count = 0;
            return None;
        }
        self.count += 1;
        if !(self.count - 1).is_multiple_of(self.every) {
            return None;
        }
        let v = match c.to_ascii_lowercase() {
            'a' | 'h' | 'r' => 0,
            'e' | 'l' | 'n' | 'd' | 't' => 1,
            'i' | 'y' | 's' | 'z' | 'c' => 2,
            'o' | 'w' | 'm' | 'g' | 'k' => 3,
            _ => 4,
        };
        Some(&self.syllables[v])
    }
}

// ----- the mixer ----------------------------------------------------------------

/// The mixer's buses: every sound plays on one, and each has its own
/// volume (all under the master volume).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bus {
    /// Music.
    Music,
    /// Blows, steps, the things that happen.
    Effects,
    /// The world's sound: fire, wind, water.
    Ambience,
    /// Speech, and the blips of talk and menus.
    Voice,
}

impl Bus {
    /// Every bus.
    pub const ALL: [Bus; 4] = [Bus::Music, Bus::Effects, Bus::Ambience, Bus::Voice];

    fn index(self) -> usize {
        self as usize
    }
}

/// Volume settings (linear, 0..1), saved with a game's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volumes {
    /// Everything (0..=1).
    pub master: f32,
    /// The music bus (0..=1, under `master`).
    pub music: f32,
    /// The effects bus.
    pub effects: f32,
    /// The ambience bus.
    pub ambience: f32,
    /// The voice bus.
    pub voice: f32,
    /// Silence everything, keeping the volumes.
    pub muted: bool,
}

impl Default for Volumes {
    fn default() -> Self {
        // (Quiet by default: louder at the player's wish, never a blast at the
        // start. The first defaults, 0.8 master, were too loud.)
        Self { master: 0.5, music: 0.45, effects: 0.8, ambience: 0.7, voice: 0.8, muted: false }
    }
}

impl Volumes {
    /// A bus's volume.
    pub fn of(&self, bus: Bus) -> f32 {
        match bus {
            Bus::Music => self.music,
            Bus::Effects => self.effects,
            Bus::Ambience => self.ambience,
            Bus::Voice => self.voice,
        }
    }

    /// A bus's volume, to change.
    pub fn of_mut(&mut self, bus: Bus) -> &mut f32 {
        match bus {
            Bus::Music => &mut self.music,
            Bus::Effects => &mut self.effects,
            Bus::Ambience => &mut self.ambience,
            Bus::Voice => &mut self.voice,
        }
    }

    /// As one line of `key = value` pairs (a settings file).
    pub fn to_line(&self) -> String {
        format!(
            "master={:.2} music={:.2} effects={:.2} ambience={:.2} voice={:.2} muted={}",
            self.master, self.music, self.effects, self.ambience, self.voice, self.muted
        )
    }

    /// Back from [`Volumes::to_line`] (what's missing or wrong stays at
    /// its default).
    pub fn from_line(line: &str) -> Self {
        let mut v = Self::default();
        for pair in line.split_whitespace() {
            let Some((k, x)) = pair.split_once('=') else { continue };
            let n = x.parse::<f32>().ok().filter(|n| !n.is_nan()).map(|n| n.clamp(0.0, 1.0));
            match (k, n) {
                ("master", Some(n)) => v.master = n,
                ("music", Some(n)) => v.music = n,
                ("effects", Some(n)) => v.effects = n,
                ("ambience", Some(n)) => v.ambience = n,
                ("voice", Some(n)) => v.voice = n,
                ("muted", _) => v.muted = x == "true",
                _ => {}
            }
        }
        v
    }
}

// ----- 3D -----------------------------------------------------------------------

/// How a sound in the world carries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spatial {
    /// Full loudness this near (m)...
    pub near: f32,
    /// ...fading to nothing this far.
    pub far: f32,
    /// How much it pans to the side it's on (0: not at all, 1: fully).
    pub pan: f32,
    /// How much of it goes to the reverb (0..1).
    pub reverb: f32,
}

impl Default for Spatial {
    fn default() -> Self {
        Self { near: 1.5, far: 30.0, pan: 0.7, reverb: 0.7 }
    }
}

/// Muffling at full occlusion: the low-pass cutoff (Hz), and how much
/// quieter (dB).
const OCCLUDED_HZ: f32 = 600.0;
const OPEN_HZ: f32 = 18_000.0;
const OCCLUDED_DB: f32 = -9.0;

/// The cutoff of an emitter's low-pass at occlusion `o` (0: open, 1: behind
/// a wall), even steps in pitch between open and muffled.
pub fn occlusion_cutoff(o: f32) -> f32 {
    let o = o.clamp(0.0, 1.0);
    (OPEN_HZ.ln() + (OCCLUDED_HZ.ln() - OPEN_HZ.ln()) * o).exp()
}

/// A place sounds come from: they fade with distance from the listener,
/// pan to its side, and can be muffled ([`Emitter::set_occlusion`]).
/// Dropped, its sounds stop. Made when the mixer has no room left (more
/// sounds at once than it holds), it is silent: everything it does is
/// nothing ([`Emitter::is_silent`]).
pub struct Emitter {
    track: Option<SpatialTrackHandle>,
    filter: Option<FilterHandle>,
    at: Vec3,
    occlusion: f32,
    gain: f32,
    voices: Vec<Voice>,
}

impl Emitter {
    /// Where it is.
    pub fn position(&self) -> Vec3 {
        self.at
    }

    /// Made without room in the mixer: plays nothing.
    pub fn is_silent(&self) -> bool {
        self.track.is_none()
    }

    /// Moves it (eased over a frame or so, so a moving sound doesn't zip).
    pub fn set_position(&mut self, at: Vec3) {
        self.at = at;
        if let Some(t) = &mut self.track {
            t.set_position(at, tween(0.03));
        }
    }

    /// How muffled it is now (0: clear, 1: fully behind walls).
    pub fn occlusion(&self) -> f32 {
        self.occlusion
    }

    /// How muffled: 0 in the open, 1 behind a wall (a low-pass and a
    /// little quieter). Eased over 0.15 s.
    pub fn set_occlusion(&mut self, o: f32) {
        let o = o.clamp(0.0, 1.0);
        if (o - self.occlusion).abs() < 1e-3 {
            return;
        }
        self.occlusion = o;
        if let Some(f) = &mut self.filter {
            f.set_cutoff(occlusion_cutoff(o) as f64, tween(0.15));
        }
        if let Some(t) = &mut self.track {
            t.set_volume(decibels(self.gain) + OCCLUDED_DB * o, tween(0.15));
        }
    }

    /// Loudness of everything it plays.
    pub fn set_gain(&mut self, gain: f32, fade: f32) {
        self.gain = gain;
        if let Some(t) = &mut self.track {
            t.set_volume(decibels(gain) + OCCLUDED_DB * self.occlusion, tween(fade));
        }
    }

    /// Plays a take from `sfx` here. A looping sound is kept (and stopped
    /// with [`Emitter::stop`]); a one-shot is let go.
    pub fn play(&mut self, sfx: &Sfx) {
        let Some(track) = &mut self.track else { return };
        if let Ok(h) = track.play(sfx.data(1.0, 0.0)) {
            self.voices.retain(|v| !v.finished());
            self.voices.push(Voice(h));
        }
    }

    /// Stops all it's playing.
    pub fn stop(&mut self, fade: f32) {
        for v in &mut self.voices {
            v.stop(fade);
        }
        self.voices.clear();
    }
}

/// A space with its own reverb: inside, sounds ring as they would there
/// (a stone room long and bright, a wood hall shorter and duller); toward
/// the edge it fades into what's around.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReverbZone {
    /// Its middle.
    pub center: Vec3,
    /// Fully inside this near...
    pub radius: f32,
    /// ...fading out over this much further.
    pub fade: f32,
    /// How much reverb (0..1).
    pub wet: f32,
    /// How long it rings (0..1: kira's feedback).
    pub size: f32,
    /// How dull the ringing is (0 bright stone, 1 soft and absorbing).
    pub damping: f32,
}

impl ReverbZone {
    /// How far inside (1 within the radius, to 0 past the fade).
    pub fn weight(&self, at: Vec3) -> f32 {
        let d = at.distance(self.center);
        if d <= self.radius {
            1.0
        } else {
            let k = (1.0 - (d - self.radius) / self.fade.max(1e-3)).clamp(0.0, 1.0);
            k * k * (3.0 - 2.0 * k)
        }
    }
}

/// The reverb heard at `at`: the open air's (`outside`) blended with the
/// zones it's in.
pub fn reverb_at(zones: &[ReverbZone], outside: &ReverbZone, at: Vec3) -> (f32, f32, f32) {
    let (mut wet, mut size, mut damp) = (0.0, 0.0, 0.0);
    let mut total = 0.0;
    for z in zones {
        let w = z.weight(at);
        wet += z.wet * w;
        size += z.size * w;
        damp += z.damping * w;
        total += w;
    }
    let rest = (1.0 - total).max(0.0);
    let all = total + rest;
    ((wet + outside.wet * rest) / all, (size + outside.size * rest) / all, (damp + outside.damping * rest) / all)
}

// ----- music ------------------------------------------------------------------

/// A piece of music in layers that loop together (all the same length):
/// a calm bed, a tense pulse over it, ... Fade layers in and out as the
/// game goes ([`Audio::set_layers`]); they stay in time.
#[derive(Clone)]
pub struct Music {
    /// The layers, looping (see [`Audio::set_layers`]).
    pub layers: Vec<Sound>,
}

impl Music {
    /// Music of these layers, each made to loop.
    pub fn new(layers: Vec<Sound>) -> Self {
        Self { layers: layers.into_iter().map(Sound::looping).collect() }
    }
}

struct Playing {
    voices: Vec<Voice>,
}

// ----- the engine ---------------------------------------------------------------

/// Renders on demand instead of to the sound card: tests, and writing sound
/// to a file ([`Audio::offline`], [`Audio::render`]).
pub struct Offline {
    renderer: Option<Renderer>,
}

impl Backend for Offline {
    type Settings = ();
    type Error = std::convert::Infallible;

    fn setup(_: (), _: usize) -> Result<(Self, u32), Self::Error> {
        Ok((Self { renderer: None }, synth::RATE))
    }

    fn start(&mut self, renderer: Renderer) -> Result<(), Self::Error> {
        self.renderer = Some(renderer);
        Ok(())
    }
}

/// The audio engine: buses, a listener, reverb, music.
pub struct Audio<B: Backend = DefaultBackend> {
    manager: AudioManager<B>,
    buses: Vec<TrackHandle>,
    listener: ListenerHandle,
    hearing: Vec3,
    reverb: SendTrackHandle,
    reverb_fx: ReverbHandle,
    reverb_now: (f32, f32, f32),
    /// Reverb zones, and the open air's reverb (where no zone is).
    pub zones: Vec<ReverbZone>,
    /// The reverb where no zone is.
    pub outside: ReverbZone,
    volumes: Volumes,
    clock: ClockHandle,
    music: Option<Playing>,
    mix: Vec<f32>,
}

impl Audio<DefaultBackend> {
    /// The sound card. Fails without one (or with `AE_AUDIO=off`): a game
    /// goes on silent.
    pub fn open() -> Result<Self, String> {
        if std::env::var("AE_AUDIO").is_ok_and(|v| v == "off" || v == "0") {
            return Err("audio off (AE_AUDIO)".into());
        }
        Self::with(AudioManagerSettings::default())
    }
}

impl Audio<Offline> {
    /// Rendered on demand ([`Audio::render`]), at [`synth::RATE`].
    pub fn offline() -> Self {
        Self::with(AudioManagerSettings::default()).unwrap_or_else(|_| unreachable!())
    }

    /// The next `secs` of what's heard.
    pub fn render(&mut self, secs: f32) -> Samples {
        let n = (secs * synth::RATE as f32).round() as usize;
        let r = self.manager.backend_mut().renderer.as_mut().expect("started");
        let mut out = Samples { rate: synth::RATE, left: Vec::with_capacity(n), right: Vec::with_capacity(n) };
        let mut buf = vec![0.0f32; 512 * 2];
        let mut left = n;
        while left > 0 {
            let k = left.min(512);
            r.on_start_processing();
            r.process(&mut buf[..k * 2], 2);
            for f in buf[..k * 2].chunks(2) {
                out.left.push(f[0]);
                out.right.push(f[1]);
            }
            left -= k;
        }
        out
    }
}

impl<B: Backend> Audio<B> {
    fn with(settings: AudioManagerSettings<B>) -> Result<Self, String>
    where
        B::Error: std::fmt::Display,
    {
        let mut manager = AudioManager::<B>::new(settings).map_err(|e| e.to_string())?;
        let mut fx = SendTrackBuilder::new();
        let reverb_fx = fx.add_effect(ReverbBuilder::new().mix(Mix::WET).feedback(0.6).damping(0.5));
        let reverb = manager.add_send_track(fx).map_err(|e| e.to_string())?;
        let mut buses = Vec::new();
        for _ in Bus::ALL {
            buses.push(manager.add_sub_track(TrackBuilder::new()).map_err(|e| e.to_string())?);
        }
        let listener = manager.add_listener(Vec3::ZERO, Quat::IDENTITY).map_err(|e| e.to_string())?;
        let mut clock = manager.add_clock(ClockSpeed::TicksPerSecond(1000.0)).map_err(|e| e.to_string())?;
        clock.start();
        let outside = ReverbZone { center: Vec3::ZERO, radius: 0.0, fade: 1.0, wet: 0.08, size: 0.5, damping: 0.6 };
        let mut audio = Self {
            manager,
            buses,
            listener,
            hearing: Vec3::ZERO,
            reverb,
            reverb_fx,
            reverb_now: (-1.0, -1.0, -1.0),
            zones: Vec::new(),
            outside,
            volumes: Volumes::default(),
            clock,
            music: None,
            mix: Vec::new(),
        };
        audio.set_volumes(Volumes::default());
        audio.update();
        Ok(audio)
    }

    /// The volumes as last set.
    pub fn volumes(&self) -> Volumes {
        self.volumes
    }

    /// Volume settings, eased in over a tenth of a second.
    pub fn set_volumes(&mut self, v: Volumes) {
        self.volumes = v;
        let master = if v.muted { Decibels::SILENCE.0 } else { decibels(v.master) };
        self.manager.main_track().set_volume(master, tween(0.1));
        for bus in Bus::ALL {
            self.buses[bus.index()].set_volume(decibels(v.of(bus)), tween(0.1));
        }
    }

    /// A sound not in the world (a blip of talk, a menu, the music), panned
    /// `pan` (-1 left .. 1 right).
    pub fn play(&mut self, sfx: &Sfx, bus: Bus, gain: f32, pan: f32) -> Option<Voice> {
        self.buses[bus.index()].play(sfx.data(gain, pan)).ok().map(Voice)
    }

    /// Where the sound is heard from, and which way it faces (a camera's
    /// rotation: ears along its local x).
    pub fn set_listener(&mut self, at: Vec3, rotation: Quat) {
        self.hearing = at;
        self.listener.set_position(at, tween(0.03));
        self.listener.set_orientation(rotation, tween(0.03));
    }

    /// Where the listener is.
    pub fn listener(&self) -> Vec3 {
        self.hearing
    }

    /// A place in the world sounds come from (on `bus`); a silent one if
    /// the mixer has no room left.
    pub fn emitter(&mut self, bus: Bus, at: Vec3, how: Spatial) -> Emitter {
        let mut b = SpatialTrackBuilder::new()
            .distances((how.near, how.far))
            .spatialization_strength(how.pan)
            .with_send(&self.reverb, decibels(how.reverb));
        let filter = b.add_effect(FilterBuilder::new().cutoff(OPEN_HZ as f64));
        let track = self.buses[bus.index()].add_spatial_sub_track(&self.listener, at, b).ok();
        let filter = track.as_ref().map(|_| filter);
        Emitter { track, filter, at, occlusion: 0.0, gain: 1.0, voices: Vec::new() }
    }

    /// A one-shot at a place in the world, muffled by `occlusion` (0..1).
    pub fn play_at(&mut self, sfx: &Sfx, bus: Bus, at: Vec3, how: Spatial, occlusion: f32) {
        let mut b = SpatialTrackBuilder::new()
            .distances((how.near, how.far))
            .spatialization_strength(how.pan)
            .with_send(&self.reverb, decibels(how.reverb))
            .volume(OCCLUDED_DB * occlusion.clamp(0.0, 1.0))
            .persist_until_sounds_finish(true);
        b.add_effect(FilterBuilder::new().cutoff(occlusion_cutoff(occlusion) as f64));
        // (Dropped at once: the track stays until its sound ends.)
        if let Ok(mut track) = self.buses[bus.index()].add_spatial_sub_track(&self.listener, at, b) {
            let _ = track.play(sfx.data(1.0, 0.0));
        }
    }

    /// The reverb now heard (amount, size, damping), from the zones the
    /// listener is in.
    pub fn reverb(&self) -> (f32, f32, f32) {
        reverb_at(&self.zones, &self.outside, self.hearing)
    }

    /// Once a frame: the reverb follows the listener between zones.
    pub fn update(&mut self) {
        let (wet, size, damp) = self.reverb();
        let (w0, s0, d0) = self.reverb_now;
        if (wet - w0).abs() + (size - s0).abs() + (damp - d0).abs() > 1e-3 {
            self.reverb_now = (wet, size, damp);
            let t = tween(0.3);
            self.reverb.set_volume(decibels(wet * 2.0), t);
            self.reverb_fx.set_feedback(size as f64, t);
            self.reverb_fx.set_damping(damp as f64, t);
        }
    }

    /// Starts a piece of music (fading in over `fade` s, layers at `mix`;
    /// a layer missing from it silent), fading out what was playing.
    pub fn play_music(&mut self, music: &Music, mix: &[f32], fade: f32) {
        self.stop_music(fade);
        // All layers start on the same tick of the clock: in time together.
        let at = StartTime::ClockTime(self.clock.time() + 20);
        let bus = &mut self.buses[Bus::Music.index()];
        let voices = music
            .layers
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let g = mix.get(i).copied().unwrap_or(0.0);
                let data = s.data.volume(decibels(g)).start_time(at).fade_in_tween(Some(tween(fade)));
                bus.play(data).ok().map(Voice)
            })
            .collect();
        self.mix = mix.to_vec();
        self.music = Some(Playing { voices });
    }

    /// Fades the layers of the music to `mix` over `fade` s.
    pub fn set_layers(&mut self, mix: &[f32], fade: f32) {
        let Some(m) = &mut self.music else { return };
        for (i, v) in m.voices.iter_mut().enumerate() {
            let g = mix.get(i).copied().unwrap_or(0.0);
            if self.mix.get(i).is_none_or(|&was| (was - g).abs() > 1e-3) {
                v.set_gain(g, fade);
            }
        }
        self.mix = mix.to_vec();
    }

    /// The layers' gains as last set.
    pub fn layers(&self) -> &[f32] {
        &self.mix
    }

    /// Stops the music, fading out over `fade` seconds.
    pub fn stop_music(&mut self, fade: f32) {
        if let Some(mut m) = self.music.take() {
            for v in &mut m.voices {
                v.stop(fade);
            }
        }
    }

    /// The kira manager, for what this doesn't cover.
    pub fn manager(&mut self) -> &mut AudioManager<B> {
        &mut self.manager
    }
}

#[cfg(test)]
mod tests;
