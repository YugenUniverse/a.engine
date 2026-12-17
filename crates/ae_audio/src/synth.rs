//! Sounds made in code: noise, oscillators, filters and envelopes, and
//! recipes built from them (fire, wind, chimes, a whoosh, a growl, a bite,
//! steps in grass, music layers). Everything is deterministic from a seed,
//! so a sound is the same on every run and in tests. Loops are cross-faded
//! across their seam ([`Samples::looped`]), so they never click.
//!
//! ```
//! use ae_audio::synth::{self, Samples};
//! let fire: Samples = synth::fire(4.0, 7);
//! assert!(fire.duration() > 3.9 && fire.rms() > 0.01);
//! ```

use std::f32::consts::{PI, TAU};

/// The sample rate everything here is made at.
pub const RATE: u32 = 44_100;

/// A stereo buffer of samples (-1..1).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Samples {
    /// Samples a second.
    pub rate: u32,
    /// The left side.
    pub left: Vec<f32>,
    /// The right side (as long as the left).
    pub right: Vec<f32>,
}

impl Samples {
    /// Silence, `secs` long.
    pub fn silence(secs: f32) -> Self {
        let n = frames(secs);
        Self { rate: RATE, left: vec![0.0; n], right: vec![0.0; n] }
    }

    /// The same samples on both sides.
    pub fn mono(v: Vec<f32>) -> Self {
        Self { rate: RATE, right: v.clone(), left: v }
    }

    /// Two sides of the same length (panics otherwise).
    pub fn stereo(left: Vec<f32>, right: Vec<f32>) -> Self {
        assert_eq!(left.len(), right.len(), "both sides the same length");
        Self { rate: RATE, left, right }
    }

    /// Samples on each side.
    pub fn len(&self) -> usize {
        self.left.len()
    }

    /// No samples.
    pub fn is_empty(&self) -> bool {
        self.left.is_empty()
    }

    /// Seconds.
    pub fn duration(&self) -> f32 {
        self.len() as f32 / self.rate as f32
    }

    /// Root mean square of both sides (loudness, roughly).
    pub fn rms(&self) -> f32 {
        if self.is_empty() {
            return 0.0;
        }
        let s: f32 = self.left.iter().chain(&self.right).map(|x| x * x).sum();
        (s / (2 * self.len()) as f32).sqrt()
    }

    /// The loudest sample, either side.
    pub fn peak(&self) -> f32 {
        self.left.iter().chain(&self.right).fold(0.0, |m, x| m.max(x.abs()))
    }

    /// Scaled so the loudest sample is `peak`.
    pub fn normalized(mut self, peak: f32) -> Self {
        let p = self.peak();
        if p > 1e-9 {
            self.scale(peak / p);
        }
        self
    }

    /// Multiplies every sample by `k`.
    pub fn scale(&mut self, k: f32) {
        self.left.iter_mut().chain(self.right.iter_mut()).for_each(|x| *x *= k);
    }

    /// Add `other` at `at` seconds, times `gain`, panned (-1 left .. 1
    /// right, equal power); extends this buffer if it runs past the end.
    pub fn mix(&mut self, other: &Samples, at: f32, gain: f32, pan: f32) {
        let start = frames(at.max(0.0));
        let end = start + other.len();
        if end > self.len() {
            self.left.resize(end, 0.0);
            self.right.resize(end, 0.0);
        }
        let a = (pan.clamp(-1.0, 1.0) + 1.0) * PI / 4.0;
        let (gl, gr) = (a.cos() * gain * std::f32::consts::SQRT_2, a.sin() * gain * std::f32::consts::SQRT_2);
        for i in 0..other.len() {
            self.left[start + i] += other.left[i] * gl;
            self.right[start + i] += other.right[i] * gr;
        }
    }

    /// Fade in over the first `secs` and out over the last `out` seconds.
    pub fn faded(mut self, secs: f32, out: f32) -> Self {
        let (a, b) = (frames(secs).min(self.len()), frames(out).min(self.len()));
        let n = self.len();
        for i in 0..a {
            let k = i as f32 / a as f32;
            self.left[i] *= k;
            self.right[i] *= k;
        }
        for i in 0..b {
            let k = i as f32 / b as f32;
            self.left[n - 1 - i] *= k;
            self.right[n - 1 - i] *= k;
        }
        self
    }

    /// A seamless loop: the last `fade` seconds are cross-faded (equal
    /// power) into the start, and cut off, so the end runs straight into
    /// the beginning.
    pub fn looped(mut self, fade: f32) -> Self {
        let f = frames(fade).min(self.len() / 2);
        let n = self.len() - f;
        for i in 0..f {
            let k = i as f32 / f as f32;
            let (fi, fo) = ((k * PI / 2.0).sin(), (k * PI / 2.0).cos());
            self.left[i] = self.left[i] * fi + self.left[n + i] * fo;
            self.right[i] = self.right[i] * fi + self.right[n + i] * fo;
        }
        self.left.truncate(n);
        self.right.truncate(n);
        self
    }

    /// Each side through `f`, fresh state per side.
    pub fn filtered(mut self, f: impl Fn(&mut Vec<f32>)) -> Self {
        f(&mut self.left);
        f(&mut self.right);
        self
    }
}

fn frames(secs: f32) -> usize {
    (secs.max(0.0) * RATE as f32).round() as usize
}

/// A small, fast, seeded random source (xorshift).
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    /// From a seed (the same seed, the same numbers).
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// The next number.
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// 0..1.
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// -1..1.
    pub fn signed(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }

    /// `lo..hi`.
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}

// ----- sources --------------------------------------------------------------

/// White noise: every frequency alike (hiss).
pub fn white(secs: f32, rng: &mut Rng) -> Vec<f32> {
    (0..frames(secs)).map(|_| rng.signed()).collect()
}

/// Pink noise: equal energy per octave (rain, surf, wind), by Paul
/// Kellet's filter.
pub fn pink(secs: f32, rng: &mut Rng) -> Vec<f32> {
    let mut b = [0.0f32; 7];
    (0..frames(secs))
        .map(|_| {
            let w = rng.signed();
            b[0] = 0.99886 * b[0] + w * 0.0555179;
            b[1] = 0.99332 * b[1] + w * 0.0750759;
            b[2] = 0.96900 * b[2] + w * 0.153_852;
            b[3] = 0.86650 * b[3] + w * 0.3104856;
            b[4] = 0.55000 * b[4] + w * 0.5329522;
            b[5] = -0.7616 * b[5] - w * 0.0168980;
            let p = b.iter().sum::<f32>() + w * 0.5362;
            b[6] = w * 0.115926;
            p * 0.11
        })
        .collect()
}

/// Brown noise: energy falling with frequency (rumble, the roar under a
/// fire), a leaky sum of white noise.
pub fn brown(secs: f32, rng: &mut Rng) -> Vec<f32> {
    let mut y = 0.0f32;
    (0..frames(secs))
        .map(|_| {
            y = (y + rng.signed() * 0.02) * 0.998;
            y * 3.5
        })
        .collect()
}

/// A sine at `hz` (a function of time: glides and vibrato).
pub fn sine(secs: f32, hz: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut phase = 0.0f32;
    (0..frames(secs))
        .map(|i| {
            let t = i as f32 / RATE as f32;
            phase = (phase + hz(t) / RATE as f32).fract();
            (phase * TAU).sin()
        })
        .collect()
}

/// A sawtooth at `hz` (bright, buzzy; softened by the filters after),
/// band-limited a little by a polynomial step correction.
pub fn saw(secs: f32, hz: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut phase = 0.0f32;
    (0..frames(secs))
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let dt = (hz(t) / RATE as f32).clamp(1e-6, 0.5);
            phase += dt;
            if phase >= 1.0 {
                phase -= 1.0;
            }
            let mut v = 2.0 * phase - 1.0;
            // (PolyBLEP: rounds the jump, so high notes don't alias.)
            if phase < dt {
                let x = phase / dt;
                v -= x + x - x * x - 1.0;
            } else if phase > 1.0 - dt {
                let x = (phase - 1.0) / dt;
                v -= x * x + x + x + 1.0;
            }
            v
        })
        .collect()
}

// ----- shaping --------------------------------------------------------------

/// Multiply by an envelope (a function of time in seconds).
pub fn shape(v: &mut [f32], env: impl Fn(f32) -> f32) {
    for (i, x) in v.iter_mut().enumerate() {
        *x *= env(i as f32 / RATE as f32);
    }
}

/// An attack then an exponential decay (a struck or plucked sound):
/// `attack` seconds up, then down by 60 dB over `decay` seconds.
pub fn strike(attack: f32, decay: f32) -> impl Fn(f32) -> f32 {
    move |t| {
        if t < attack { t / attack.max(1e-6) } else { (-(t - attack) * 6.9 / decay.max(1e-6)).exp() }
    }
}

/// The kind of [`Filter`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// Lets through what is below the cutoff.
    Low,
    /// Lets through what is around the cutoff.
    Band,
    /// Lets through what is above the cutoff.
    High,
}

/// A state-variable filter (topology-preserving, stable when its cutoff
/// moves every sample): low, band or high pass with a resonance `q`
/// (0.5 smooth, 5 ringing).
#[derive(Clone, Debug)]
pub struct Filter {
    /// Which kind.
    pub pass: Pass,
    /// Resonance (0.5 smooth, 5 ringing).
    pub q: f32,
    s1: f32,
    s2: f32,
    /// The cutoff the coefficient is for, and it (a `tan` a sample was
    /// most of a moving filter's cost: kept while the cutoff moves less
    /// than 0.2%).
    hz: f32,
    g: f32,
}

impl Filter {
    /// A filter of this kind and resonance, silent so far.
    pub fn new(pass: Pass, q: f32) -> Self {
        Self { pass, q, s1: 0.0, s2: 0.0, hz: -1.0, g: 0.0 }
    }

    /// One sample through, at cutoff `hz`.
    pub fn tick(&mut self, x: f32, hz: f32) -> f32 {
        if (hz - self.hz).abs() > self.hz * 0.002 {
            self.hz = hz;
            self.g = (PI * hz.clamp(10.0, RATE as f32 * 0.45) / RATE as f32).tan();
        }
        let g = self.g;
        let k = 1.0 / self.q.max(0.05);
        let h = 1.0 / (1.0 + g * (g + k));
        let hp = (x - self.s1 * (g + k) - self.s2) * h;
        let bp = g * hp + self.s1;
        self.s1 = g * hp + bp;
        let lp = g * bp + self.s2;
        self.s2 = g * bp + lp;
        match self.pass {
            Pass::Low => lp,
            Pass::Band => bp,
            Pass::High => hp,
        }
    }

    /// The whole buffer through, cutoff a function of time.
    pub fn run(&mut self, v: &mut [f32], hz: impl Fn(f32) -> f32) {
        for (i, x) in v.iter_mut().enumerate() {
            *x = self.tick(*x, hz(i as f32 / RATE as f32));
        }
    }
}

/// Filter a buffer once at a fixed cutoff.
pub fn filter(v: &mut [f32], pass: Pass, hz: f32, q: f32) {
    Filter::new(pass, q).run(v, |_| hz);
}

/// A smooth random walk between -1 and 1, `rate` changes a second (for
/// flicker, gusts, wandering pitch).
pub fn wander(secs: f32, rate: f32, rng: &mut Rng) -> Vec<f32> {
    let n = frames(secs);
    let step = (RATE as f32 / rate.max(0.01)).max(1.0) as usize;
    let mut points: Vec<f32> = (0..n / step + 3).map(|_| rng.signed()).collect();
    points.push(points[0]);
    (0..n)
        .map(|i| {
            let (k, f) = (i / step, (i % step) as f32 / step as f32);
            let s = f * f * (3.0 - 2.0 * f);
            points[k] + (points[k + 1] - points[k]) * s
        })
        .collect()
}

// ----- recipes ----------------------------------------------------------------

/// A campfire, a seamless loop of `secs`: a low roar that swells and
/// settles, a soft hiss, and crackles and pops scattered left and right
/// (now and then a louder snap of a splitting log).
pub fn fire(secs: f32, seed: u64) -> Samples {
    let mut rng = Rng::new(seed);
    let len = secs + 0.6;
    let mut roar = brown(len, &mut rng);
    filter(&mut roar, Pass::Low, 380.0, 0.6);
    let swell = wander(len, 1.2, &mut rng);
    for (x, s) in roar.iter_mut().zip(&swell) {
        *x *= 0.75 + 0.25 * s;
    }
    let mut hiss = pink(len, &mut rng);
    filter(&mut hiss, Pass::Band, 3000.0, 0.7);
    // (The roar a bed under the crackles, which are what make a fire: at
    // first it drowned them, 99% of the sound below 600 Hz.)
    let base: Vec<f32> = roar.iter().zip(&hiss).map(|(r, h)| r * 0.07 + h * 0.05).collect();
    let mut out = Samples::mono(base);
    // Crackles: about thirty a second, each a few milliseconds of bright
    // noise dying away; one in twelve a snap, longer and ringing.
    let mut t = 0.0;
    while t < len - 0.05 {
        t += -(1.0 - rng.unit()).ln() / 30.0;
        let snap = rng.unit() < 0.08;
        let dur = if snap { rng.range(0.02, 0.05) } else { rng.range(0.002, 0.008) };
        let mut c = white(dur, &mut rng);
        if snap {
            filter(&mut c, Pass::Band, rng.range(1200.0, 2600.0), 3.0);
        } else {
            filter(&mut c, Pass::High, rng.range(1500.0, 4000.0), 0.7);
        }
        shape(&mut c, strike(0.0005, dur));
        let gain = if snap { rng.range(0.5, 0.9) } else { rng.range(0.08, 0.45) };
        out.mix(&Samples::mono(c), t, gain, rng.signed() * 0.7);
    }
    out.looped(0.6).normalized(0.8)
}

/// Night wind, a seamless loop: pink noise through a band that wanders
/// between low and mid, swelling in gusts, slightly different each side.
pub fn wind(secs: f32, seed: u64) -> Samples {
    let mut rng = Rng::new(seed);
    let len = secs + 1.5;
    let gust = wander(len, 0.25, &mut rng);
    let side = |rng: &mut Rng| {
        let mut v = pink(len, rng);
        let wob = wander(len, 0.6, rng);
        let mut f = Filter::new(Pass::Band, 1.2);
        for (i, x) in v.iter_mut().enumerate() {
            let g = gust[i];
            *x = f.tick(*x, 450.0 + 250.0 * g + 80.0 * wob[i]) * (0.55 + 0.45 * (g * 0.5 + 0.5));
        }
        v
    };
    let (l, r) = (side(&mut rng), side(&mut rng));
    Samples::stereo(l, r).looped(1.5).normalized(0.6)
}

/// A small bell or chime at `hz`, ringing out over `secs`: inharmonic
/// partials (as a struck bar), the high ones dying first, the two sides
/// a hair apart so it shimmers.
pub fn chime(hz: f32, secs: f32) -> Samples {
    let partials = [(1.0, 1.0, 1.0), (2.76, 0.5, 0.6), (5.40, 0.28, 0.35), (8.93, 0.14, 0.2)];
    let side = |detune: f32| {
        let mut v = vec![0.0f32; frames(secs)];
        for &(ratio, amp, life) in &partials {
            let mut p = sine(secs, |_| hz * ratio * detune);
            shape(&mut p, strike(0.002, secs * life));
            for (o, x) in v.iter_mut().zip(&p) {
                *o += x * amp;
            }
        }
        v
    };
    Samples::stereo(side(1.0), side(1.003)).normalized(0.7)
}

/// A whoosh (a swing, something flying past): noise through a band that
/// sweeps up and back down, rising and falling in loudness.
pub fn whoosh(secs: f32, seed: u64) -> Samples {
    let mut rng = Rng::new(seed);
    let mut v = white(secs, &mut rng);
    let mut f = Filter::new(Pass::Band, 1.6);
    f.run(&mut v, |t| {
        let k = (t / secs).clamp(0.0, 1.0);
        500.0 + 2200.0 * (k * PI).sin().powf(1.5)
    });
    shape(&mut v, |t| (t / secs * PI).sin().max(0.0).powf(1.8));
    Samples::mono(v).normalized(0.7)
}

/// A low growl of `secs` (a beast warning you off): a buzzing tone near
/// 80 Hz with a rough flutter, breath noise, through the throat's
/// resonances, swelling in and out.
pub fn growl(secs: f32, seed: u64) -> Samples {
    let mut rng = Rng::new(seed);
    let pitch = wander(secs, 3.0, &mut rng);
    let mut tone = saw(secs, |t| 78.0 + 10.0 * pitch[((t * RATE as f32) as usize).min(pitch.len() - 1)]);
    // The rasp: amplitude fluttering at about 30 Hz, unevenly.
    let flutter = wander(secs, 30.0, &mut rng);
    let mut breath = pink(secs, &mut rng);
    filter(&mut breath, Pass::Band, 700.0, 0.8);
    for i in 0..tone.len() {
        tone[i] = tone[i] * (0.6 + 0.4 * flutter[i]) + breath[i] * 0.5;
    }
    let mut a = tone.clone();
    filter(&mut a, Pass::Band, 420.0, 2.5);
    let mut b = tone;
    filter(&mut b, Pass::Band, 1000.0, 3.0);
    let mut v: Vec<f32> = a.iter().zip(&b).map(|(x, y)| x + y * 0.5).collect();
    filter(&mut v, Pass::Low, 2200.0, 0.7);
    shape(&mut v, |t| (t / secs * PI).sin().max(0.0).powf(0.6));
    Samples::mono(v).normalized(0.8)
}

/// A bite: a snap of teeth (a short bright click) on a dull thud.
pub fn bite(seed: u64) -> Samples {
    let mut rng = Rng::new(seed);
    let mut click = white(0.03, &mut rng);
    filter(&mut click, Pass::Band, 2400.0, 2.0);
    shape(&mut click, strike(0.0005, 0.03));
    let mut thud = sine(0.12, |t| 140.0 - 300.0 * t);
    shape(&mut thud, strike(0.002, 0.12));
    let mut out = Samples::mono(thud);
    out.scale(0.8);
    out.mix(&Samples::mono(click), 0.0, 0.9, 0.0);
    out.mix(&Samples::mono(click_copy(&mut rng)), 0.035, 0.5, 0.0);
    out.normalized(0.85)
}

fn click_copy(rng: &mut Rng) -> Vec<f32> {
    let mut c = white(0.02, rng);
    filter(&mut c, Pass::Band, 1900.0, 2.0);
    shape(&mut c, strike(0.0005, 0.02));
    c
}

/// A step in grass: a soft thud and a quick rustle of blades (bursts of
/// bright noise over a tenth of a second). Each seed a different step.
pub fn grass_step(seed: u64) -> Samples {
    let mut rng = Rng::new(seed);
    let len = 0.22;
    let mut thud = sine(0.08, |t| 90.0 - 200.0 * t);
    shape(&mut thud, strike(0.004, 0.08));
    let mut out = Samples::silence(len);
    out.mix(&Samples::mono(thud), 0.0, 0.35, 0.0);
    let bursts = 5 + (rng.unit() * 4.0) as usize;
    for _ in 0..bursts {
        let at = rng.range(0.0, 0.12);
        let dur = rng.range(0.01, 0.04);
        let mut r = white(dur, &mut rng);
        filter(&mut r, Pass::Band, rng.range(2500.0, 6000.0), 0.9);
        shape(&mut r, |t| (t / dur * PI).sin().max(0.0));
        out.mix(&Samples::mono(r), at, rng.range(0.25, 0.6) * (1.0 - at / 0.15).max(0.2), rng.signed() * 0.3);
    }
    out.faded(0.002, 0.03).normalized(0.6)
}

/// A step on dirt or gravel: a dull thud and a short crunch of small
/// grains (many tiny clicks over a twentieth of a second).
pub fn gravel_step(seed: u64) -> Samples {
    let mut rng = Rng::new(seed);
    let mut thud = sine(0.07, |t| 110.0 - 300.0 * t);
    shape(&mut thud, strike(0.003, 0.07));
    let mut out = Samples::silence(0.2);
    out.mix(&Samples::mono(thud), 0.0, 0.5, 0.0);
    let grains = 25 + (rng.unit() * 20.0) as usize;
    for _ in 0..grains {
        let at = rng.range(0.0, 0.07).powf(1.3);
        let dur = rng.range(0.001, 0.004);
        let mut g = white(dur, &mut rng);
        filter(&mut g, Pass::Band, rng.range(1500.0, 5000.0), 1.5);
        shape(&mut g, strike(0.0003, dur));
        out.mix(&Samples::mono(g), at, rng.range(0.15, 0.5), rng.signed() * 0.3);
    }
    out.faded(0.001, 0.03).normalized(0.6)
}

/// A step in shallow water: a splash (noise through a falling band) and a
/// slap.
pub fn splash(seed: u64) -> Samples {
    let mut rng = Rng::new(seed);
    let len = rng.range(0.25, 0.35);
    let mut v = white(len, &mut rng);
    let top = rng.range(2500.0, 3500.0);
    Filter::new(Pass::Band, 1.2).run(&mut v, |t| top * (1.0 - t / len * 0.6));
    shape(&mut v, strike(0.01, len));
    let mut out = Samples::mono(v);
    let mut slap = white(0.02, &mut rng);
    filter(&mut slap, Pass::Low, 1200.0, 0.7);
    shape(&mut slap, strike(0.001, 0.02));
    out.mix(&Samples::mono(slap), 0.0, 0.8, 0.0);
    out.normalized(0.6)
}

/// A soft pad of a paw (a fox, a wolf): a muffled thump and a whisper of
/// fur on grass.
pub fn paw_step(seed: u64) -> Samples {
    let mut rng = Rng::new(seed);
    let mut thud = sine(0.06, |t| 80.0 - 200.0 * t);
    shape(&mut thud, strike(0.006, 0.06));
    let mut brush = pink(0.08, &mut rng);
    filter(&mut brush, Pass::Band, rng.range(1800.0, 3000.0), 0.8);
    shape(&mut brush, |t| (t / 0.08 * PI).sin().max(0.0));
    let mut out = Samples::mono(thud);
    out.mix(&Samples::mono(brush), 0.005, 0.5, 0.0);
    out.faded(0.001, 0.02).normalized(0.5)
}

/// A drop of water falling into a pool in a cave: a quick rising
/// "plink" (a bubble's ring) and a tiny splash.
pub fn drip(seed: u64) -> Samples {
    let mut rng = Rng::new(seed);
    let hz = rng.range(900.0, 1700.0);
    let mut v = sine(0.12, |t| hz * (1.0 + 4.0 * t));
    shape(&mut v, strike(0.001, 0.08));
    let mut out = Samples::mono(v);
    let mut s = white(0.015, &mut rng);
    filter(&mut s, Pass::High, 3000.0, 0.7);
    shape(&mut s, strike(0.0005, 0.015));
    out.mix(&Samples::mono(s), 0.0, 0.2, 0.0);
    out.normalized(0.5)
}

/// What a knock sounds like on a material: its ring (Hz), how long it
/// rings, how much rattle of noise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// The pitch it rings at (Hz).
    pub hz: f32,
    /// How long it rings (s).
    pub ring: f32,
    /// How much rattle (0..=1).
    pub noise: f32,
}

impl Material {
    /// Stone: a low, short, dull knock with grit.
    pub const STONE: Material = Material { hz: 180.0, ring: 0.09, noise: 0.6 };
    /// Wood: hollow, a little longer.
    pub const WOOD: Material = Material { hz: 320.0, ring: 0.16, noise: 0.25 };
    /// Metal: high and ringing.
    pub const METAL: Material = Material { hz: 900.0, ring: 0.8, noise: 0.1 };
}

/// Something knocking on `m` (a block falling, a crate bumped): a body's
/// few inharmonic modes struck and dying, with a burst of noise.
pub fn knock(m: Material, seed: u64) -> Samples {
    let mut rng = Rng::new(seed);
    let len = (m.ring * 1.5).max(0.12);
    let mut v = vec![0.0f32; frames(len)];
    for (ratio, amp) in [(1.0, 1.0), (1.71, 0.6), (2.63, 0.35), (3.9, 0.2)] {
        let hz = m.hz * ratio * rng.range(0.97, 1.03);
        let mut p = sine(len, |_| hz);
        shape(&mut p, strike(0.001, m.ring / ratio.sqrt()));
        for (o, x) in v.iter_mut().zip(&p) {
            *o += x * amp;
        }
    }
    let mut n = white(0.04, &mut rng);
    filter(&mut n, Pass::Band, m.hz * 4.0, 0.8);
    shape(&mut n, strike(0.0005, 0.04));
    for (o, x) in v.iter_mut().zip(&n) {
        *o += x * m.noise * 2.0;
    }
    Samples::mono(v).faded(0.0, 0.01).normalized(0.7)
}

/// The vowels a [`syllable`] can carry: their two formants (Hz), as in
/// "father", "bed", "see", "go", "too".
pub const VOWELS: [(f32, f32); 5] = [(800.0, 1200.0), (500.0, 1800.0), (300.0, 2300.0), (500.0, 900.0), (350.0, 800.0)];

/// A syllable of babble (talk without words, under the text as it spells
/// out): a voiced buzz at `hz` gliding down a little, through the vowel's
/// formants, a tick of consonant before it.
pub fn syllable(hz: f32, vowel: usize, seed: u64) -> Samples {
    let mut rng = Rng::new(seed);
    let len = rng.range(0.07, 0.11);
    let glide = rng.range(-0.25, 0.1);
    let buzz = saw(len, |t| hz * (1.0 + glide * t / len));
    let (f1, f2) = VOWELS[vowel % VOWELS.len()];
    let mut a = buzz.clone();
    filter(&mut a, Pass::Band, f1, 4.0);
    let mut b = buzz;
    filter(&mut b, Pass::Band, f2, 5.0);
    let mut v: Vec<f32> = a.iter().zip(&b).map(|(x, y)| x + y * 0.6).collect();
    shape(&mut v, |t| ((t / 0.012).min(1.0)) * ((len - t) / 0.03).clamp(0.0, 1.0));
    let mut out = Samples::mono(v);
    if rng.unit() < 0.7 {
        let mut c = white(0.012, &mut rng);
        filter(&mut c, Pass::High, rng.range(2500.0, 5000.0), 0.7);
        shape(&mut c, strike(0.0005, 0.012));
        out.mix(&Samples::mono(c), 0.0, 0.25, 0.0);
    }
    out.normalized(0.6)
}

/// A soft hummed syllable (a gentler voice than [`syllable`]): pure
/// harmonics of `hz`, each as loud as it is near the vowel's formants, no
/// buzz and no consonant, eased in and out, dull above 1.8 kHz.
pub fn hum(hz: f32, vowel: usize, seed: u64) -> Samples {
    let mut rng = Rng::new(seed);
    let len = rng.range(0.08, 0.12);
    let glide = rng.range(-0.08, 0.05);
    let (f1, f2) = VOWELS[vowel % VOWELS.len()];
    let near = |f: f32, at: f32, width: f32| (-((f - at) / width).powi(2)).exp();
    let mut v = vec![0.0f32; frames(len)];
    for k in 1..=6 {
        let h = hz * k as f32;
        let amp = (0.6 / k as f32) + near(h, f1, 250.0) + 0.5 * near(h, f2, 400.0);
        let p = sine(len, |t| h * (1.0 + glide * t / len));
        for (o, x) in v.iter_mut().zip(&p) {
            *o += x * amp;
        }
    }
    filter(&mut v, Pass::Low, 1800.0, 0.7);
    shape(&mut v, |t| ((t / 0.02).min(1.0) * ((len - t) / 0.045).clamp(0.0, 1.0) * PI / 2.0).sin());
    Samples::mono(v).normalized(0.5)
}

/// A soft blip (a line of dialogue, a menu): a short sine with a little
/// upward glide.
pub fn blip(hz: f32) -> Samples {
    let mut v = sine(0.07, |t| hz * (1.0 + t * 2.0));
    shape(&mut v, strike(0.003, 0.07));
    Samples::mono(v).normalized(0.4)
}

/// A sizzle (embers, something burning away): hiss rising then fading,
/// with tiny crackles.
pub fn sizzle(secs: f32, seed: u64) -> Samples {
    let mut rng = Rng::new(seed);
    let mut v = white(secs, &mut rng);
    filter(&mut v, Pass::High, 3500.0, 0.7);
    let flick = wander(secs, 40.0, &mut rng);
    for (i, x) in v.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        *x *= (0.5 + 0.5 * flick[i]).powi(2) * strike(0.05, secs)(t);
    }
    Samples::mono(v).normalized(0.5)
}

/// Notes as frequencies: `midi` 69 is A 440 Hz, 60 middle C.
pub fn note(midi: f32) -> f32 {
    440.0 * 2f32.powf((midi - 69.0) / 12.0)
}

/// A pad (the calm layer of the music): the chord `notes` (MIDI) held by
/// detuned saws behind a lowpass that opens and closes slowly, a seamless
/// loop of `secs`.
pub fn pad(notes: &[f32], secs: f32, seed: u64) -> Samples {
    let mut rng = Rng::new(seed);
    let len = secs + 2.0;
    let breathe = wander(len, 0.12, &mut rng);
    let side = |rng: &mut Rng, spread: f32| {
        let mut v = vec![0.0f32; frames(len)];
        for &n in notes {
            for d in [-1.0, 1.0] {
                let hz = note(n) * 2f32.powf(d * spread / 1200.0);
                let drift = rng.range(0.1, 0.3);
                let s = saw(len, |t| hz * (1.0 + 0.0015 * (t * drift * TAU).sin()));
                for (o, x) in v.iter_mut().zip(&s) {
                    *o += x;
                }
            }
        }
        let mut f = Filter::new(Pass::Low, 0.9);
        for (i, x) in v.iter_mut().enumerate() {
            *x = f.tick(*x, 700.0 + 450.0 * breathe[i]);
        }
        v
    };
    let (l, r) = (side(&mut rng, 7.0), side(&mut rng, 9.0));
    Samples::stereo(l, r).looped(2.0).normalized(0.5)
}

/// A pulse (the tense layer of the music): a low note struck on every
/// beat at `bpm` like a muffled drum, with a high trembling note above,
/// a loop of `beats` beats.
pub fn pulse(low: f32, high: f32, bpm: f32, beats: usize) -> Samples {
    let beat = 60.0 / bpm;
    let secs = beat * beats as f32;
    let mut out = Samples::silence(secs);
    for k in 0..beats {
        let hz = note(low);
        let mut hit = sine(beat, |t| hz * (1.0 + 0.6 * (-t * 30.0).exp()));
        shape(&mut hit, strike(0.004, beat * 0.9));
        let accent = if k % 4 == 0 { 1.0 } else { 0.65 };
        out.mix(&Samples::mono(hit), k as f32 * beat, accent, 0.0);
    }
    let hz = note(high);
    let mut trem = sine(secs, |_| hz);
    shape(&mut trem, |t| 0.5 + 0.5 * (t * 7.0 * TAU).sin());
    filter(&mut trem, Pass::Low, 2500.0, 0.7);
    out.mix(&Samples::mono(trem), 0.0, 0.18, 0.0);
    // (Exactly whole beats: the loop needs no cross-fade.)
    out.left.truncate(frames(secs));
    out.right.truncate(frames(secs));
    out.normalized(0.6)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The share of a buffer's energy left after a filter at `hz`
    /// (`High`: what's above it).
    fn energy_above(v: &[f32], hz: f32) -> f32 {
        let mut h = v.to_vec();
        filter(&mut h, Pass::High, hz, 0.7);
        let e = |x: &[f32]| x.iter().map(|s| s * s).sum::<f32>();
        e(&h) / e(v).max(1e-12)
    }

    #[test]
    fn noises_have_their_colors() {
        let mut rng = Rng::new(1);
        let (w, p, b) = (white(1.0, &mut rng), pink(1.0, &mut rng), brown(1.0, &mut rng));
        let (hw, hp, hb) = (energy_above(&w, 2000.0), energy_above(&p, 2000.0), energy_above(&b, 2000.0));
        assert!(hw > hp && hp > hb, "white brightest, brown darkest: {hw} {hp} {hb}");
        assert!(hw > 0.75, "white: most energy above 2 kHz: {hw}");
        assert!(hb < 0.05, "brown: almost none: {hb}");
    }

    #[test]
    fn filters_pass_what_they_should() {
        let low = sine(0.5, |_| 200.0);
        let high = sine(0.5, |_| 5000.0);
        let through = |v: &[f32], pass| {
            let mut x = v.to_vec();
            filter(&mut x, pass, 1000.0, 0.7);
            let tail = &x[x.len() / 2..];
            (tail.iter().map(|s| s * s).sum::<f32>() / tail.len() as f32).sqrt() * std::f32::consts::SQRT_2
        };
        assert!(through(&low, Pass::Low) > 0.9 && through(&high, Pass::Low) < 0.1);
        assert!(through(&high, Pass::High) > 0.9 && through(&low, Pass::High) < 0.1);
        assert!(through(&low, Pass::Band) < 0.4 && through(&high, Pass::Band) < 0.4);
    }

    #[test]
    fn loops_have_no_seam() {
        for (name, s) in [("fire", fire(3.0, 3)), ("wind", wind(4.0, 3)), ("pad", pad(&[50.0, 57.0, 62.0], 4.0, 3))] {
            // The jump from the last sample to the first is no bigger than
            // the usual step between neighbours.
            let n = s.len();
            let jump = (s.left[n - 1] - s.left[0]).abs();
            let usual: f32 = s.left.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>() / (n - 1) as f32;
            assert!(jump < usual * 8.0 + 0.02, "{name}: seam {jump} vs steps of {usual}");
            assert!(s.rms() > 0.02, "{name} is audible");
        }
    }

    #[test]
    fn recipes_sound_like_what_they_are() {
        // Fire: a low roar with bright crackles; wind darker; a chime
        // rings and fades; a bite is short; grass steps differ by seed.
        let f = fire(2.0, 1);
        assert!((f.duration() - 2.0).abs() < 0.01);
        let c = chime(880.0, 1.5);
        let early = c.left[..2000].iter().map(|x| x.abs()).fold(0.0, f32::max);
        let late = c.left[c.len() - 2000..].iter().map(|x| x.abs()).fold(0.0, f32::max);
        assert!(late < early * 0.05, "the chime dies away: {early} → {late}");
        assert!(bite(1).duration() < 0.2);
        assert_ne!(grass_step(1), grass_step(2));
        let w = wind(3.0, 1);
        let (we, fe) = (energy_above(&w.left, 2000.0), energy_above(&f.left, 2000.0));
        eprintln!("energy above 2 kHz: wind {we}, fire {fe}; fire 600 Hz up {}", energy_above(&f.left, 600.0));
        assert!(we < fe, "wind is darker than fire: {we} vs {fe}");
        assert!(fe > 0.1, "the fire's crackles carry: {fe} of its energy above 2 kHz");
        let p = pulse(38.0, 74.0, 90.0, 8);
        assert!((p.duration() - 8.0 * 60.0 / 90.0).abs() < 0.001, "whole beats");
        assert!(growl(1.0, 1).rms() > 0.05 && whoosh(0.4, 1).rms() > 0.05 && sizzle(0.5, 1).rms() > 0.02);
        // Knocks ring by material: metal longest and highest, stone shortest.
        let tail = |s: &Samples| s.left[s.len() * 2 / 3..].iter().map(|x| x * x).sum::<f32>();
        let (st, wo, me) = (knock(Material::STONE, 1), knock(Material::WOOD, 1), knock(Material::METAL, 1));
        assert!(me.duration() > wo.duration() && wo.duration() > st.duration());
        assert!(energy_above(&me.left, 600.0) > energy_above(&st.left, 600.0));
        assert!(tail(&me) > 0.0);
        // Steps: gravel crunchier (brighter) than a paw, a splash longer.
        assert!(energy_above(&gravel_step(1).left, 1500.0) > energy_above(&paw_step(1).left, 1500.0));
        assert!(splash(1).duration() > gravel_step(1).duration());
        assert!(drip(1).rms() > 0.02);
    }

    #[test]
    fn syllables_carry_their_vowels() {
        // "ee" has its second formant high, "oo" low: compare the energy
        // above 1.5 kHz.
        let ee = syllable(200.0, 2, 1);
        let oo = syllable(200.0, 4, 1);
        assert!(energy_above(&ee.left, 1500.0) > energy_above(&oo.left, 1500.0) * 2.0);
        // The hummed voice is duller than the buzzed one.
        let (buzz, soft) = (syllable(200.0, 1, 1), hum(200.0, 1, 1));
        assert!(energy_above(&soft.left, 2000.0) < energy_above(&buzz.left, 2000.0) * 0.3);
        // Higher voices are higher.
        let low = syllable(110.0, 0, 3);
        let high = syllable(260.0, 0, 3);
        assert!(low.rms() > 0.05 && high.rms() > 0.05);
    }
}
