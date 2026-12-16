//! Layers and frames: adding, copying, moving, deleting; frame times,
//! tags and events; playing the animation.

use aengine::core::{AnimFrame, AnimPlayer, Animation, FrameEvent, Playback, Tag};
use aengine::prelude::*;

use crate::{Dialog, Editor, Layout};

impl Editor {
    /// A new transparent layer above the current one.
    pub fn add_layer(&mut self) {
        self.keep_all();
        let at = self.layer + 1;
        let name = format!("layer {}", self.doc.layers.len() + 1);
        self.doc.layers.insert(at, aengine::io::LayerInfo::new(&name));
        let (w, h) = (self.doc.width, self.doc.height);
        for f in &mut self.doc.frames {
            f.layers.insert(at, Grid::transparent(w, h));
        }
        self.layer = at;
    }

    /// A copy of the current layer above it.
    pub fn duplicate_layer(&mut self) {
        self.keep_all();
        let at = self.layer + 1;
        let mut info = self.doc.layers[self.layer].clone();
        info.name = format!("{} copy", info.name);
        self.doc.layers.insert(at, info);
        for f in &mut self.doc.frames {
            let g = f.layers[at - 1].clone();
            f.layers.insert(at, g);
        }
        self.layer = at;
    }

    pub fn delete_layer(&mut self) {
        if self.doc.layers.len() < 2 {
            self.say("the last layer stays");
            return;
        }
        self.keep_all();
        self.doc.layers.remove(self.layer);
        for f in &mut self.doc.frames {
            f.layers.remove(self.layer);
        }
        self.layer = self.layer.min(self.doc.layers.len() - 1);
    }

    /// Moves the current layer up (+1, drawn later) or down (-1).
    pub fn move_layer(&mut self, by: i32) {
        let to = self.layer as i32 + by;
        if to < 0 || to >= self.doc.layers.len() as i32 {
            return;
        }
        self.keep_all();
        let to = to as usize;
        self.doc.layers.swap(self.layer, to);
        for f in &mut self.doc.frames {
            f.layers.swap(self.layer, to);
        }
        self.layer = to;
    }

    pub fn toggle_visible(&mut self, i: usize) {
        if let Some(l) = self.doc.layers.get_mut(i) {
            l.visible = !l.visible;
            self.dirty = true;
        }
    }

    pub fn toggle_locked(&mut self, i: usize) {
        if let Some(l) = self.doc.layers.get_mut(i) {
            l.locked = !l.locked;
            self.dirty = true;
        }
    }

    /// A frame after the current one: a copy of it, or blank; tags that
    /// run on past it grow, events after it move along.
    pub fn add_frame(&mut self, copy: bool) {
        self.keep_all();
        let at = self.frame + 1;
        let mut f = self.doc.frames[self.frame].clone();
        if !copy {
            for g in &mut f.layers {
                g.clear(Cell::TRANSPARENT);
            }
        }
        self.doc.frames.insert(at, f);
        for t in &mut self.doc.tags {
            if t.from >= at {
                t.from += 1;
            }
            if t.to >= at {
                t.to += 1;
            }
        }
        for e in &mut self.doc.events {
            if e.frame >= at {
                e.frame += 1;
            }
        }
        self.frame = at;
    }

    pub fn delete_frame(&mut self) {
        if self.doc.frames.len() < 2 {
            self.say("the last frame stays");
            return;
        }
        self.keep_all();
        let k = self.frame;
        self.doc.frames.remove(k);
        self.doc.events.retain(|e| e.frame != k);
        for e in &mut self.doc.events {
            if e.frame > k {
                e.frame -= 1;
            }
        }
        self.doc.tags.retain_mut(|t| {
            if t.from > k {
                t.from -= 1;
            }
            if t.to >= k && t.to > 0 {
                t.to -= 1;
            }
            !(t.from == k && t.to < k) && t.from <= t.to
        });
        self.frame = k.min(self.doc.frames.len() - 1);
    }

    /// Swaps the current frame with the next (+1) or the one before (-1).
    pub fn move_frame(&mut self, by: i32) {
        let to = self.frame as i32 + by;
        if to < 0 || to >= self.doc.frames.len() as i32 {
            return;
        }
        self.keep_all();
        let (a, b) = (self.frame, to as usize);
        self.doc.frames.swap(a, b);
        for e in &mut self.doc.events {
            if e.frame == a {
                e.frame = b;
            } else if e.frame == b {
                e.frame = a;
            }
        }
        self.frame = b;
    }

    /// The current frame's time, changed by `ms` (at least 10 ms).
    pub fn frame_time(&mut self, ms: i32) {
        let f = &mut self.doc.frames[self.frame];
        f.duration = ((f.duration * 1000.0).round() as i32 + ms).clamp(10, 10_000) as f32 / 1000.0;
        self.dirty = true;
    }

    /// Goes to frame `i` (wrapping).
    pub fn go_frame(&mut self, i: i32) {
        self.end_stroke();
        self.end_text();
        self.frame = i.rem_euclid(self.doc.frames.len() as i32) as usize;
    }

    /// Sets (adds, changes or with an empty name removes) a tag.
    pub fn set_tag(&mut self, index: Option<usize>, name: &str, from: usize, to: usize, playback: Playback) {
        self.keep_all();
        let last = self.doc.frames.len() - 1;
        let (from, to) = (from.min(last), to.min(last).max(from.min(last)));
        let tag = Tag { name: name.trim().into(), from, to, playback };
        match index {
            Some(i) if i < self.doc.tags.len() => {
                if tag.name.is_empty() {
                    self.doc.tags.remove(i);
                } else {
                    self.doc.tags[i] = tag;
                }
            }
            _ if !tag.name.is_empty() => self.doc.tags.push(tag),
            _ => {}
        }
    }

    /// Sets the current frame's event (an empty name removes it).
    pub fn set_event(&mut self, name: &str) {
        self.keep_all();
        let k = self.frame;
        self.doc.events.retain(|e| e.frame != k);
        if !name.trim().is_empty() {
            self.doc.events.push(FrameEvent { frame: k, name: name.trim().into() });
            self.doc.events.sort_by_key(|e| e.frame);
        }
    }

    /// Plays from the current frame (the tag it's in, as that tag plays;
    /// else every frame, looping), or stops.
    pub fn toggle_play(&mut self) {
        if self.player.take().is_some() {
            self.playing = false;
            return;
        }
        self.end_stroke();
        self.end_text();
        // (Times, tags and events only: the grids aren't needed to play.)
        let anim = Animation {
            frames: self.doc.frames.iter().map(|f| AnimFrame { grid: Grid::new(1, 1), duration: f.duration }).collect(),
            tags: self.doc.tags.clone(),
            events: self.doc.events.clone(),
        };
        let tag = self.doc.tags.iter().find(|t| (t.from..=t.to).contains(&self.frame)).map(|t| t.name.clone());
        let player = AnimPlayer::new(&anim, tag.as_deref().unwrap_or(""));
        self.frame = player.frame();
        self.player = Some((anim, player));
        self.playing = true;
    }

    /// On by `dt` while playing.
    pub(crate) fn play(&mut self, dt: f32) {
        let Some((anim, player)) = &mut self.player else { return };
        let heard: Vec<String> = player.update(anim, dt).into_iter().map(String::from).collect();
        self.frame = player.frame();
        if player.finished() {
            self.player = None;
            self.playing = false;
        }
        for e in heard {
            self.say(format!("♪ {e}"));
        }
    }

    /// The tag over frame `i`, if any.
    pub fn tag_at(&self, i: usize) -> Option<usize> {
        self.doc.tags.iter().position(|t| (t.from..=t.to).contains(&i))
    }

    /// Opens the tag box for the tag at the current frame (or a new one).
    pub fn edit_tag(&mut self) {
        let d = match self.tag_at(self.frame) {
            Some(i) => {
                let t = &self.doc.tags[i];
                Dialog::Tag {
                    index: Some(i),
                    name: t.name.clone(),
                    from: (t.from + 1).to_string(),
                    to: (t.to + 1).to_string(),
                    playback: t.playback,
                }
            }
            None => Dialog::Tag {
                index: None,
                name: String::new(),
                from: (self.frame + 1).to_string(),
                to: self.doc.frames.len().to_string(),
                playback: Playback::Loop,
            },
        };
        self.dialog = Some(d);
    }

    pub fn edit_event(&mut self) {
        let k = self.frame;
        let name = self.doc.events.iter().find(|e| e.frame == k).map_or(String::new(), |e| e.name.clone());
        self.dialog = Some(Dialog::Event { name });
    }
}

/// A click on the layers panel.
pub fn click_layers(ed: &mut Editor, l: &Layout, m: Point, pressed: [bool; 3]) {
    let r = l.side.inset(1);
    if !r.contains(m) || !(pressed[0] || pressed[1]) {
        return;
    }
    if m.y == r.bottom() {
        if !pressed[0] {
            return;
        }
        match m.x - r.x {
            0..=5 => ed.add_layer(),
            7 => ed.move_layer(1),
            8 => ed.move_layer(-1),
            10 => ed.duplicate_layer(),
            13 => ed.delete_layer(),
            _ => {}
        }
        return;
    }
    let row = (m.y - r.y) as usize;
    let n = ed.doc.layers.len();
    if row >= n {
        return;
    }
    let i = n - 1 - row;
    match m.x - r.x {
        0 => ed.toggle_visible(i),
        1 => ed.toggle_locked(i),
        _ if pressed[1] => {
            ed.layer = i;
            ed.dialog = Some(Dialog::Rename { name: ed.doc.layers[i].name.clone() });
        }
        _ => {
            ed.end_text();
            ed.layer = i;
        }
    }
}

/// A click (or wheel) on the timeline.
pub fn click_timeline(ed: &mut Editor, l: &Layout, m: Point, pressed: [bool; 3], wheel: i32) {
    let r = l.timeline.inset(1);
    if wheel != 0 {
        ed.go_frame(ed.frame as i32 + wheel);
    }
    if !pressed[0] || !r.contains(m) {
        return;
    }
    let (x, y) = (m.x - r.x, m.y - r.y);
    let right = r.right() - 13 - r.x;
    let shift = ed.mods.contains(Mods::SHIFT);
    if x < 8 {
        if y == 0 {
            ed.toggle_play();
        } else {
            ed.onion = !ed.onion;
        }
    } else if x >= right {
        match (y, x - right) {
            (0, 0) => ed.add_frame(false),
            (0, 2) => ed.add_frame(true),
            (0, 4) => ed.delete_frame(),
            (0, 6) => ed.move_frame(-1),
            (0, 8) => ed.move_frame(1),
            (1, 0) => ed.frame_time(if shift { -50 } else { -10 }),
            (1, 11) => ed.frame_time(if shift { 50 } else { 10 }),
            _ => {}
        }
    } else if x >= 9 {
        let per = 4;
        let fits = ((r.right() - 14 - (r.x + 9)) / per).max(1) as usize;
        let first = ed.frame.saturating_sub(fits - 1).min(ed.doc.frames.len().saturating_sub(fits));
        let i = first + ((x - 9) / per) as usize;
        if i < ed.doc.frames.len() {
            ed.go_frame(i as i32);
            if y == 1 {
                ed.edit_tag();
            } else if (x - 9) % per == 3 {
                ed.edit_event();
            }
        }
    }
}
