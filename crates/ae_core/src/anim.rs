//! Animations: grid frames, each shown its own time, named ranges (tags:
//! "walk", "attack") played once, looping or back and forth, and events
//! on frames ("step" on the frame a foot lands) for the game to hear.
//!
//! An [`Animation`] holds the frames; an [`AnimPlayer`] plays one tag of it
//! and says which frame shows and which events were passed. The same
//! animation plays in a grid game, a UI or in 3D as a billboard.

use crate::grid::Grid;

/// How a tag plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Playback {
    /// To its last frame, and stays there.
    Once,
    #[default]
    /// From its first frame to its last, over and over.
    Loop,
    /// To the end and back, over and over.
    PingPong,
}

/// A frame: its grid and how long it shows (s).
#[derive(Clone, Debug, PartialEq)]
pub struct AnimFrame {
    /// What it shows.
    pub grid: Grid,
    /// Seconds on screen.
    pub duration: f32,
}

/// A named range of frames (`from..=to`) and how it plays.
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    /// Its name ("walk"), to play it by.
    pub name: String,
    /// Its first frame.
    pub from: usize,
    /// Its last frame (included).
    pub to: usize,
    /// How it plays.
    pub playback: Playback,
}

/// Something that happens when a frame shows ("step", "swing").
#[derive(Clone, Debug, PartialEq)]
pub struct FrameEvent {
    /// The frame it happens on.
    pub frame: usize,
    /// Its name, handed to the game.
    pub name: String,
}

/// Frames, tags and events.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Animation {
    /// The frames, in order.
    pub frames: Vec<AnimFrame>,
    /// Named frame ranges.
    pub tags: Vec<Tag>,
    /// Named moments on frames.
    pub events: Vec<FrameEvent>,
}

impl Animation {
    /// No frames.
    pub fn new() -> Self {
        Self::default()
    }

    /// Grids shown `fps` a second, one looping tag "all" over them.
    pub fn from_grids(grids: Vec<Grid>, fps: f32) -> Self {
        let d = 1.0 / fps.max(0.001);
        let n = grids.len();
        let mut a =
            Self { frames: grids.into_iter().map(|grid| AnimFrame { grid, duration: d }).collect(), ..Self::default() };
        if n > 0 {
            a.tags.push(Tag { name: "all".into(), from: 0, to: n - 1, playback: Playback::Loop });
        }
        a
    }

    /// Adds a tag.
    pub fn with_tag(mut self, name: &str, from: usize, to: usize, playback: Playback) -> Self {
        self.tags.push(Tag { name: name.into(), from, to, playback });
        self
    }

    /// Adds an event on a frame.
    pub fn with_event(mut self, frame: usize, name: &str) -> Self {
        self.events.push(FrameEvent { frame, name: name.into() });
        self
    }

    /// The tag called `name`.
    pub fn tag(&self, name: &str) -> Option<&Tag> {
        self.tags.iter().find(|t| t.name == name)
    }

    /// Seconds to play `tag` through once (there and back for ping-pong,
    /// without showing the ends twice).
    pub fn duration(&self, tag: &str) -> f32 {
        let Some(t) = self.tag(tag) else { return 0.0 };
        let d = |i: usize| self.frames.get(i).map_or(0.0, |f| f.duration);
        let there: f32 = (t.from..=t.to).map(d).sum();
        match t.playback {
            Playback::PingPong if t.to > t.from => there + (t.from + 1..t.to).map(d).sum::<f32>(),
            _ => there,
        }
    }

    /// The events on frame `i`.
    pub fn events_on(&self, i: usize) -> impl Iterator<Item = &str> {
        self.events.iter().filter(move |e| e.frame == i).map(|e| e.name.as_str())
    }

    /// The grid of frame `i` (None past the end).
    pub fn grid(&self, i: usize) -> Option<&Grid> {
        self.frames.get(i).map(|f| &f.grid)
    }
}

/// Plays a tag of an [`Animation`]: which frame shows, the events passed.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimPlayer {
    from: usize,
    to: usize,
    playback: Playback,
    frame: usize,
    /// Seconds into the frame.
    time: f32,
    forward: bool,
    done: bool,
    /// The first frame's events have been told (they are, with the first
    /// update after starting a tag).
    told_first: bool,
    /// 1 is as authored; 2 twice as fast.
    pub speed: f32,
    /// The tag playing.
    pub tag: String,
}

impl Default for AnimPlayer {
    fn default() -> Self {
        Self {
            from: 0,
            to: 0,
            playback: Playback::Loop,
            frame: 0,
            time: 0.0,
            forward: true,
            done: false,
            told_first: false,
            speed: 1.0,
            tag: String::new(),
        }
    }
}

impl AnimPlayer {
    /// Ready to play `tag` from its first frame (the whole animation, looping,
    /// when it has no such tag).
    pub fn new(anim: &Animation, tag: &str) -> Self {
        let mut p = Self::default();
        p.play(anim, tag);
        p
    }

    /// Plays `tag` from its start (already playing it: goes on).
    pub fn play(&mut self, anim: &Animation, tag: &str) {
        if self.tag == tag && !self.tag.is_empty() {
            return;
        }
        self.restart(anim, tag);
    }

    /// Plays `tag` from its start, even when it's playing.
    pub fn restart(&mut self, anim: &Animation, tag: &str) {
        let last = anim.frames.len().saturating_sub(1);
        let (from, to, playback) = match anim.tag(tag) {
            Some(t) => (t.from.min(last), t.to.min(last).max(t.from.min(last)), t.playback),
            None => (0, last, Playback::Loop),
        };
        *self = Self { from, to, playback, frame: from, speed: self.speed, tag: tag.to_string(), ..Self::default() };
    }

    /// The frame showing.
    pub fn frame(&self) -> usize {
        self.frame
    }

    /// The grid showing.
    pub fn grid<'a>(&self, anim: &'a Animation) -> Option<&'a Grid> {
        anim.grid(self.frame)
    }

    /// A `Once` tag reached its end.
    pub fn finished(&self) -> bool {
        self.done
    }

    /// On by `dt` seconds; returns the events of the frames entered (the
    /// first frame's with the first update after the tag starts).
    pub fn update<'a>(&mut self, anim: &'a Animation, dt: f32) -> Vec<&'a str> {
        let mut out = Vec::new();
        if self.done || anim.frames.is_empty() {
            return out;
        }
        if !self.told_first {
            self.told_first = true;
            out.extend(anim.events_on(self.frame));
        }
        self.time += dt * self.speed;
        // (At most a full lap of frames per update: a long pause doesn't
        // spin through hundreds.)
        for _ in 0..=(self.to - self.from + 1) * 2 {
            let d = anim.frames.get(self.frame).map_or(0.0, |f| f.duration).max(1e-4);
            if self.time < d {
                break;
            }
            self.time -= d;
            if !self.step() {
                self.done = true;
                self.time = 0.0;
                break;
            }
            out.extend(anim.events_on(self.frame));
        }
        out
    }

    /// To the next frame by the playback; false at the end of a `Once`.
    fn step(&mut self) -> bool {
        if self.from == self.to {
            return self.playback != Playback::Once;
        }
        match self.playback {
            Playback::Once if self.frame >= self.to => false,
            Playback::Once => {
                self.frame += 1;
                true
            }
            Playback::Loop => {
                self.frame = if self.frame >= self.to { self.from } else { self.frame + 1 };
                true
            }
            Playback::PingPong => {
                if self.forward && self.frame >= self.to {
                    self.forward = false;
                } else if !self.forward && self.frame <= self.from {
                    self.forward = true;
                }
                if self.forward {
                    self.frame += 1;
                } else {
                    self.frame -= 1;
                }
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Rgba, pt};

    fn anim() -> Animation {
        let grids = (0..4)
            .map(|i| {
                let mut g = Grid::new(1, 1);
                g.put(pt(0, 0), char::from(b'0' + i), Rgba::WHITE, Rgba::BLACK);
                g
            })
            .collect();
        Animation::from_grids(grids, 10.0)
            .with_tag("walk", 0, 3, Playback::Loop)
            .with_tag("swing", 1, 3, Playback::Once)
            .with_tag("breathe", 0, 2, Playback::PingPong)
            .with_event(2, "step")
    }

    fn frames(p: &mut AnimPlayer, a: &Animation, n: usize) -> Vec<usize> {
        (0..n)
            .map(|_| {
                p.update(a, 0.1);
                p.frame()
            })
            .collect()
    }

    #[test]
    fn tags_loop_once_and_ping_pong() {
        let a = anim();
        let mut p = AnimPlayer::new(&a, "walk");
        assert_eq!(frames(&mut p, &a, 6), [1, 2, 3, 0, 1, 2]);
        let mut p = AnimPlayer::new(&a, "swing");
        assert_eq!(p.frame(), 1);
        assert_eq!(frames(&mut p, &a, 4), [2, 3, 3, 3]);
        assert!(p.finished());
        let mut p = AnimPlayer::new(&a, "breathe");
        assert_eq!(frames(&mut p, &a, 6), [1, 2, 1, 0, 1, 2]);
        assert!((a.duration("walk") - 0.4).abs() < 1e-5);
        assert!((a.duration("breathe") - 0.4).abs() < 1e-5, "0 1 2 1");
        assert_eq!(p.grid(&a).unwrap().get(pt(0, 0)).unwrap().glyph, '2');
    }

    #[test]
    fn events_fire_on_the_frames_entered() {
        let a = anim();
        let mut p = AnimPlayer::new(&a, "walk");
        let mut heard = Vec::new();
        for _ in 0..8 {
            heard.extend(p.update(&a, 0.1));
        }
        assert_eq!(heard, ["step", "step"], "once a lap");
        // A big step passes the frame and still says so.
        let mut p = AnimPlayer::new(&a, "walk");
        assert_eq!(p.update(&a, 0.35), ["step"]);
        assert_eq!(p.frame(), 3);
        // Twice as fast; playing the same tag again goes on.
        p.speed = 2.0;
        p.update(&a, 0.05);
        assert_eq!(p.frame(), 0);
        p.play(&a, "walk");
        assert_eq!(p.frame(), 0);
        p.restart(&a, "swing");
        assert_eq!(p.frame(), 1);
    }

    #[test]
    fn the_first_frames_events_are_told_too() {
        // A swing's whoosh on its first frame: heard once, when it starts.
        let a = anim().with_event(1, "whoosh");
        let mut p = AnimPlayer::new(&a, "swing");
        assert_eq!(p.update(&a, 0.01), ["whoosh"]);
        let mut heard = Vec::new();
        for _ in 0..6 {
            heard.extend(p.update(&a, 0.1));
        }
        assert_eq!(heard, ["step"], "not again: {heard:?}");
        // Restarting tells it again; playing on doesn't.
        p.restart(&a, "swing");
        assert_eq!(p.update(&a, 0.01), ["whoosh"]);
        p.play(&a, "swing");
        assert!(p.update(&a, 0.01).is_empty());
    }
}
