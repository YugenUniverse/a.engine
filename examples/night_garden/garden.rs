//! The game's rules, step by step: the figure moving, the fox and the
//! wolf, blows and bites, quests and deeds, what is heard, what is said.

use super::*;

impl Garden {
    pub(crate) fn new() -> Self {
        let wolf_model = shade_wolf();
        let land = Heightmap::from_fn(Vec2::new(0.0, -6.0), 120.0, 481, land);
        let start = land.ground(TRAIL[0].x, TRAIL[0].y);
        // The opening shot: the whole valley from high up, gliding in.
        let mut camera = Follow::new(Orbit {
            distance: SHOTS[0] * 1.3,
            pitch: -0.3,
            yaw: -0.35,
            min_distance: 1.2,
            max_distance: 60.0,
            ..Orbit::default()
        });
        camera.offset = Vec3::Y * 0.8;
        camera.lag = 0.35;
        camera.zoom_lag = 2.5;
        camera.track(start, None);
        camera.snap();
        camera.zoom_to(SHOTS[1]);
        let body = folk("man.glb", &[("ranger_man.glb", rust)], "hair_parted.glb", Vec3::new(0.42, 0.27, 0.16));
        let walk_speed = body.stride(WALK).speed.max(0.1);
        let run_speed = body.stride(clips::RUN).speed.max(0.1);
        let mut body = body;
        body.mark_footsteps(WALK);
        body.mark_footsteps(clips::RUN);
        let mut player = Player::new();
        player.play(&body, 0, IDLE_CLIP, Play::default());
        let World3 { sim, walker, keeper, ground, rubble, fox, posts } = build_world(&land, start);
        let fox = Fox::new(fox);
        let wren = wren_folk();
        let mut wren_player = Player::new();
        wren_player.play(&wren, 0, IDLE_CLIP, Play::default());
        let keeper = Keeper {
            entity: keeper,
            model: wren,
            player: wren_player,
            facing: Vec3::new(-KEEPER_SPOT.x, 0.0, -KEEPER_SPOT.y).normalize(),
            turn: 0.0,
            rest: 0.0,
        };
        Self {
            sim,
            walker,
            ground,
            rubble,
            fox,
            keeper,
            posts,
            wolf: None,
            wolf_eyes: eye_spots(&wolf_model),
            wolf_model,
            quest: Quest::Unasked,
            talk: None,
            speech: aengine::ui::Speech::new(),
            talk_ui: aengine::ui::Ui::new(screens::talk_theme()),
            talk_layer: Grid::transparent(1, 1),
            hero: Hero::new(),
            hitstop: 0.0,
            lit: [0.0; 4],
            sparks_at: Vec::new(),
            embers_at: Vec::new(),
            note: None,
            pops: Vec::new(),
            letters: true,
            fine: 2,
            style: aengine::raster::Style {
                exposure: 1.0,
                auto_exposure: Some(Default::default()),
                ..aengine::raster::Style::letters()
            },
            scene: None,
            error: None,
            body,
            walk_speed,
            run_speed,
            figure: Figure {
                pos: start,
                facing: Vec3::new(0.3, 0.0, -1.0).normalize(),
                speed: 0.0,
                next: 1,
                top: WALK_SPEED,
                turn: 0.0,
                rest: 0.0,
            },
            player,
            footfalls: Vec::new(),
            view: View::Follow,
            eyes: FirstPerson::new(start, 0.0),
            iso: Isometric::new(start, 14.0),
            flyover: flyover(&land),
            fly_t: 0.0,
            shake: Shake::default(),
            land,
            camera,
            drag: None,
            input: controls(),
            story: screens::Story::new(),
            trail: false,
            cinematic: false,
            debug: std::env::var_os("NG_DEBUG").is_some(),
            clock: 0.0,
            title_layer: None,
            dark: 0.0,
            was_title: false,
            show: None,
            show_from: (0.0, 0.0, 0.0),
            card: None,
            blend: Default::default(),
            drawn: None,
            drawn_t: 0.0,
            shot: 1,
            shot_t: 0.0,
            lift: 0.0,
            grass_on: true,
            bloom: true,
            fog: true,
            scale: None,
            auto: DynamicScale::new(60.0),
            paused: false,
            shader_note: None,
            cues: Vec::new(),
            sounds: None,
            contacts: Default::default(),
            sound_note: None,
            t: 0.0,
        }
    }

    /// Move the world on by `dt`: the figure walks `dir` (or its trail
    /// when idle), the camera follows.
    pub(crate) fn advance(&mut self, dt: f32, mut dir: Vec3) {
        // A blow's weight: the world stands still a moment.
        if self.hitstop > 0.0 {
            self.hitstop -= dt;
            return;
        }
        for p in &mut self.pops {
            p.age += dt;
        }
        self.pops.retain(|p| p.age < POP_LIFE);
        self.hero.flash = (self.hero.flash - dt).max(0.0);
        self.hero.reel = (self.hero.reel - dt).max(0.0);
        if let Some(d) = self.hero.down.as_mut() {
            *d += dt;
            if *d >= DOWN {
                self.wake();
            }
        }
        // Talking, down or reeling from a bite, the figure stands.
        let busy = self.talk.is_some() || !self.hero.up() || self.hero.reel > 0.0;
        if busy {
            dir = Vec3::ZERO;
            self.trail = false;
        } else if dir.length_squared() > 1e-4 {
            self.trail = false;
            // (A stick pushed part way walks slower.)
            dir = dir.clamp_length_max(1.0);
        }
        // (Not with the wolf about: the figure doesn't wander into it.)
        let auto = self.trail && self.wolf.as_ref().is_none_or(|w| !w.alive());
        if auto {
            dir = self.figure.autopilot();
        }
        let near = self.wolf.as_ref().is_some_and(|w| {
            w.alive()
                && self.sim.world.get::<Transform>(w.entity).unwrap().translation.distance(self.figure.pos)
                    < ALERT_RANGE
        });
        self.figure.top = if near { ALERT_SPEED } else { WALK_SPEED };
        let mut v = self.figure.walk(dir, dt);
        if self.hero.swing.is_some() {
            v *= 0.35; // (a step into the swing, not a stroll)
        }
        self.sim.world.get_mut::<CharacterMove>(self.walker).unwrap().velocity = v;
        // The wolf decides from what it knows of the figure.
        let mut bite = None;
        if let Some(w) = &mut self.wolf {
            let at = self.sim.world.get::<Transform>(w.entity).unwrap().translation;
            let known = self.sim.world.get::<Perception>(w.entity).unwrap().of(self.walker).map(|k| k.at);
            let hero = self.hero.up().then_some(self.figure.pos);
            let was = w.doing();
            let out = w.think(at, known, hero, dt);
            // It growls as it crouches to spring, and the spring whooshes.
            match (was, w.doing()) {
                (a, WolfDo::Crouch) if a != WolfDo::Crouch => self.cues.push(sound::Cue::Growl { at }),
                (a, WolfDo::Strike) if a != WolfDo::Strike => self.cues.push(sound::Cue::Lunge { at }),
                (WolfDo::Prowl, WolfDo::Hunt) => self.cues.push(sound::Cue::Growl { at }),
                _ => {}
            }
            let mut agent = self.sim.world.get_mut::<NavAgent>(w.entity).unwrap();
            agent.goal = if w.alive() { out.goal } else { None };
            agent.speed = out.speed;
            self.sim.world.get_mut::<CharacterMove>(w.entity).unwrap().shove(out.shove);
            self.sim.world.get_mut::<Senses>(w.entity).unwrap().look = w.facing;
            bite = out.bite;
        }
        if let Some(from) = bite {
            self.bitten(from);
        }
        // The fox decides what to do from what it sees and hears.
        let fox_at = self.sim.world.get::<Transform>(self.fox.entity).unwrap().translation;
        let known = self.sim.world.get::<Perception>(self.fox.entity).unwrap().of(self.walker).copied();
        let home = self.land.ground(RUIN.x, RUIN.y) + FOX_SPOT;
        let (goal, speed) = self.fox.think(known, fox_at, &self.figure, home, self.talk.is_some(), dt);
        let mut agent = self.sim.world.get_mut::<NavAgent>(self.fox.entity).unwrap();
        agent.goal = goal;
        agent.speed = speed;
        self.sim.world.get_mut::<Senses>(self.fox.entity).unwrap().look = self.fox.look;
        let phys = self.sim.world.resource::<Physics>();
        let before: Vec<Vec3> = self.rubble.iter().map(|&(e, _)| phys.velocity(e).unwrap_or(Vec3::ZERO)).collect();
        self.sim.frame(dt);
        self.knocks(&before);
        let st = *self.sim.world.get::<CharacterState>(self.fox.entity).unwrap();
        if self.fox.update(st.velocity, dt) > 0 {
            let at = self.sim.world.get::<Transform>(self.fox.entity).unwrap().translation;
            let surface = self.surface_at(at, self.fox.entity);
            self.cues.push(sound::Cue::Paw { at, big: false, surface });
        }
        if let Some(w) = &mut self.wolf {
            let st = *self.sim.world.get::<CharacterState>(w.entity).unwrap();
            let paws = w.animate(&self.wolf_model, st.velocity, dt);
            let (e, at) = (w.entity, self.sim.world.get::<Transform>(w.entity).unwrap().translation);
            if paws > 0 {
                let surface = self.surface_at(at, e);
                self.cues.push(sound::Cue::Paw { at, big: true, surface });
            }
            let Some(w) = &mut self.wolf else { unreachable!() };
            if w.gone() {
                // It comes apart in sparks.
                let at = self.sim.world.get::<Transform>(w.entity).unwrap().translation;
                self.embers_at.push(at + Vec3::Y * 0.4);
                self.cues.push(sound::Cue::Embers { at: at + Vec3::Y * 0.4 });
                self.sim.world.despawn(w.entity);
                self.wolf = None;
            }
        }
        // Wren watches the fire, or whoever comes near.
        let wren = self.sim.world.get::<Transform>(self.keeper.entity).unwrap().translation;
        let fire = self.land.ground(RUIN.x, RUIN.y);
        let look = if self.figure.pos.distance(wren) < 4.0 { self.figure.pos } else { fire };
        if let Some(d) = Vec3::new(look.x - wren.x, 0.0, look.z - wren.z).try_normalize() {
            let k = 1.0 - (-dt * 3.0).exp();
            let was = self.keeper.facing;
            self.keeper.facing = (self.keeper.facing + (d - self.keeper.facing) * k).normalize_or(d);
            self.keeper.turn = was.angle_between(self.keeper.facing) / dt.max(1e-4);
        }
        // Talking, she talks with her hands.
        let kp = &mut self.keeper;
        stand(&mut kp.player, &kp.model, kp.turn, &mut kp.rest, self.talk.is_some(), dt);
        self.keeper.player.update(&self.keeper.model, dt);
        // The lanterns, lit one after another once Wren has had her say:
        // the camera turns out over the meadow to watch (`show`), then the
        // ending card.
        if self.quest == Quest::Done && self.talk.is_none() && self.show.is_none() && self.lit.iter().any(|&l| l < 1.0)
        {
            self.show = Some(0.0);
            self.show_from = (self.camera.orbit.yaw, self.camera.orbit.pitch, self.camera.goal_distance);
            self.say_tr("note.lit");
        }
        let show = self.show.map(|s| s + dt);
        self.show = show;
        if show.is_some_and(|s| s > SHOW_LEAD + 4.0 / 0.8 + SHOW_TAIL) && self.lit == [1.0; 4] && self.card.is_none() {
            self.card = Some(Card { t: 0.0, out: None });
        }
        // Once the card covers the screen, the camera is back behind the
        // figure as it was (at once: nobody sees it move).
        if self.show.is_some() && self.card.as_ref().is_some_and(|c| c.t >= 1.0) {
            self.show = None;
            (self.camera.orbit.yaw, self.camera.orbit.pitch) = (self.show_from.0, self.show_from.1);
            self.camera.zoom_to(self.show_from.2);
            self.camera.track(self.figure.pos, None);
            self.camera.snap();
        }
        if show.is_some_and(|s| s > SHOW_LEAD)
            && let Some(i) = self.lit.iter().position(|&l| l < 1.0)
        {
            if self.lit[i] == 0.0 {
                let p = POSTS[i];
                let at = self.land.ground(p.x, p.y) + Vec3::Y * 1.9;
                self.pops.push(Pop::new(at, "lit", rgb(255, 214, 120)));
                self.cues.push(sound::Cue::Lit { at: at - Vec3::Y * 0.4 });
            }
            self.lit[i] = (self.lit[i] + dt * 0.8).min(1.0);
        }
        if let Some(g) = self.sim.world.get::<GlobalTransform>(self.walker) {
            self.figure.pos = g.translation();
        }
        // How fast it really goes over the ground (against a pillar: not).
        let st = *self.sim.world.get::<CharacterState>(self.walker).unwrap();
        // A hard landing shakes the camera (a jump on the flat barely).
        if let Some(v) = st.landed {
            if v > 3.0 {
                self.cues.push(sound::Cue::Land { at: self.figure.pos });
            }
            self.shake.add(((v - 2.5) / 8.0).clamp(0.0, 0.7));
            self.eyes.land(v);
        }
        self.shake.update(dt);
        self.eyes.update(self.figure.pos, st.velocity, st.grounded, dt);
        self.iso.track(self.figure.pos);
        self.iso.update(dt);
        self.fly_t += dt;
        // The lantern's swing: the blow lands partway through.
        if let Some(t) = self.hero.swing.as_mut() {
            *t += dt;
            let t = *t;
            if !self.hero.landed && t >= SWING_HIT {
                self.hero.landed = true;
                self.strike();
            }
            if t >= SWING {
                self.hero.swing = None;
            }
        }
        // Walking past a slow amble, standing below a slower one (apart, so
        // it doesn't flicker at the edge); the walk runs with the ground,
        // feet planted at any speed.
        let speed = Vec2::new(st.velocity.x, st.velocity.z).length().min(self.figure.speed);
        let now = self.player.current(0).map(|(c, _)| c);
        let walking = now == Some(WALK) || now == Some(clips::RUN);
        let rate = (speed / self.walk_speed).max(0.35);
        // Running above a brisk walk (apart both ways, as for standing).
        let run = speed > if now == Some(clips::RUN) { 1.5 } else { 1.8 };
        if !self.hero.up() {
            // Down: the knees go, onto its back (and it lies there).
            if now != Some(clips::FALL) {
                self.player.play(&self.body, 0, clips::FALL, Play::default().fade(0.1).once());
            }
        } else if self.hero.swing.is_some() || (now == Some(clips::HIT) && !self.player.finished(0, &self.body)) {
            // (The swing, or a flinch, plays out.)
        } else if now == Some(clips::ATTACK) || now == Some(clips::HIT) || now == Some(clips::FALL) {
            if now != Some(IDLE_CLIP) {
                self.player.play(&self.body, 0, IDLE_CLIP, Play::default().fade(0.25));
            }
        } else if walking && speed < 0.12 * WALK_SPEED {
            self.player.play(&self.body, 0, IDLE_CLIP, Play::default().fade(0.4));
            self.figure.rest = 0.0;
        } else if !walking && speed <= 0.25 * WALK_SPEED {
            // Standing: stepping round as it turns, a fidget now and then.
            stand(&mut self.player, &self.body, self.figure.turn, &mut self.figure.rest, false, dt);
        } else if walking || speed > 0.25 * WALK_SPEED {
            // (Only the rate changes while it walks on.)
            if run {
                // (The folk's run is paced for ~6 m/s; the figure hurries at
                // 2.6, so it plays slower, feet still with the ground.)
                let pace = (speed / self.run_speed).clamp(0.3, 1.6);
                self.player.play(&self.body, 0, clips::RUN, Play::default().fade(0.25).speed(pace));
            } else {
                self.player.play(&self.body, 0, WALK, Play::default().fade(0.3).speed(rate));
            }
        }
        let step = self.player.update(&self.body, dt);
        let feet: Vec<usize> =
            step.events.iter().filter(|e| e.name == "footstep" && e.weight > 0.5).filter_map(|e| e.node).collect();
        if !feet.is_empty() {
            let world = self.player.pose(&self.body).world(&self.body);
            let place = Mat4::from_translation(self.figure.pos)
                * Mat4::from_rotation_y(self.figure.facing.x.atan2(self.figure.facing.z));
            let falls: Vec<Vec3> = feet.iter().map(|&f| place.transform_point3(world[f].w_axis.truncate())).collect();
            // Footsteps carry about 7 m: the fox hears the figure behind it.
            for &at in &falls {
                let surface = surface_of(&self.sim.world, at, self.walker);
                self.cues.push(sound::Cue::Step { at, surface });
            }
            let mut noises = self.sim.world.resource_mut::<aengine::world::bevy_ecs::message::Messages<Noise>>();
            for &at in &falls {
                noises.write(Noise { at, loudness: 7.0, source: Some(self.walker) });
            }
            self.footfalls.extend(falls);
        }

        if self.cinematic && self.t - self.shot_t > 9.0 {
            self.set_shot((self.shot + 1) % SHOTS.len());
        }
        // On its own the camera swings behind the figure as it walks; by
        // hand (keys or drag) it stays where it's put.
        let moving = (speed > 0.2).then_some(self.figure.facing);
        if let Some(s) = self.show {
            // The ending: over the meadow from the ruin's side, looking down
            // at the lanterns as they light. Cut to in the dark of a dip to
            // black (`SHOW_CUT`: a swing would fly through the stones).
            let mid = POSTS.iter().copied().sum::<Vec2>() / POSTS.len() as f32;
            let from = (mid - RUIN).normalize();
            if s >= SHOW_CUT {
                (self.camera.orbit.yaw, self.camera.orbit.pitch) = (from.x.atan2(-from.y), -0.62);
                self.camera.turn = 0.0;
                self.camera.zoom_to(12.0);
                self.camera.track(self.land.ground(mid.x, mid.y) + Vec3::Y, None);
                if s - dt < SHOW_CUT {
                    self.camera.snap();
                }
            }
        } else {
            self.camera.turn = if auto && self.drag.is_none() { 0.25 } else { 0.0 };
            self.camera.track(self.figure.pos, moving);
        }
        self.camera.update(dt);
        // Out of the stone: balls cast from the looked-at point back toward
        // the camera.
        let mut cam = aengine::raster::Camera3D::default();
        self.camera.orbit.apply(&mut cam);
        let target = self.camera.orbit.target;
        let back = cam.position - target;
        // A ball the camera's size (never inside the stone) and a wide one
        // (sees a pillar coming from the side, so the camera ramps in).
        let mut skip = vec![self.walker, self.fox.entity, self.keeper.entity, self.ground];
        skip.extend(self.wolf.as_ref().map(|w| w.entity));
        skip.extend(&self.posts);
        let phys = self.sim.world.resource::<Physics>();
        let reach = self.camera.clear_reach();
        let free = |radius: f32| {
            // The hill itself is handled by rising over it (below).
            // (Nor do the characters or the thin lantern posts stop it.)
            phys.sphere_cast(target, back, radius, reach, &skip).map(|h| (h.distance - 0.1).max(0.0))
        };
        let (near, wide) = (free(0.25), free(self.camera.clear_width));
        self.camera.keep_clear(near, wide, dt);
        // Rise over hills between the camera and the figure: quickly up,
        // slowly back down.
        let mut cam = aengine::raster::Camera3D::default();
        self.camera.apply(&mut cam);
        let target = self.camera.orbit.target;
        let need = (clear_height(&self.land, target, cam.position, 0.35) - cam.position.y).max(0.0);
        let lag = if need > self.lift { 0.12 } else { 0.8 };
        self.lift += (need - self.lift) * (1.0 - (-dt / lag).exp());
    }

    /// Swing the lantern (if not already).
    pub(crate) fn swing(&mut self) {
        if self.hero.up() && self.hero.swing.is_none() && self.talk.is_none() {
            self.hero.swing = Some(0.0);
            self.hero.landed = false;
            self.cues.push(sound::Cue::Swing { at: self.figure.pos + self.figure.facing * 0.5 + Vec3::Y });
            self.trail = false;
            self.player.play(&self.body, 0, clips::ATTACK, Play::default().fade(0.06).once());
        }
    }

    /// The swing's moment: the wolf in reach, in front, takes the blow.
    pub(crate) fn strike(&mut self) {
        let Some(w) = &mut self.wolf else { return };
        if !w.alive() {
            return;
        }
        let at = self.sim.world.get::<Transform>(w.entity).unwrap().translation;
        let d = Vec3::new(at.x - self.figure.pos.x, 0.0, at.z - self.figure.pos.z);
        let ahead = d.normalize_or_zero().dot(self.figure.facing);
        if d.length() > REACH || (ahead < 0.35 && d.length() > 0.8) {
            if d.length() < REACH * 2.0 {
                self.pops.push(Pop::new(
                    self.figure.pos + self.figure.facing * 0.8 + Vec3::Y,
                    "miss",
                    rgb(150, 156, 170),
                ));
            }
            return;
        }
        let shove = w.struck(at, self.figure.pos);
        let dead = !w.alive();
        let (word, color) = if dead { ("down!", rgb(255, 236, 180)) } else { ("hit", rgb(255, 196, 110)) };
        self.pops.push(Pop::new(at + Vec3::Y * 1.0, word, color));
        self.cues.push(sound::Cue::Hit { at: at + Vec3::Y * 0.5, dead });
        self.sim.world.get_mut::<CharacterMove>(w.entity).unwrap().shove(shove);
        self.sparks_at.push(at + Vec3::Y * 0.5 - d.normalize_or_zero() * 0.3);
        self.shake.add(if dead { 0.5 } else { 0.3 });
        self.hitstop = if dead { 0.12 } else { 0.07 };
        if dead {
            self.quest = Quest::Slain;
            self.reach("wolf", "slain");
            self.say_tr("note.wolf_falls");
        }
    }

    /// The wolf's bite lands (it sprang from `from`).
    pub(crate) fn bitten(&mut self, from: Vec3) {
        if !self.hero.up() {
            return;
        }
        self.hero.hp -= 1;
        self.hero.flash = 0.25;
        self.cues.push(sound::Cue::Bite { at: self.figure.pos + Vec3::Y * 0.8 });
        self.pops.push(Pop::new(self.figure.pos + Vec3::Y * 1.8, "-1", rgb(235, 80, 70)));
        self.hero.reel = 0.35;
        self.hero.swing = None;
        // A flinch, from the top even mid-flinch.
        self.player.play(&self.body, 0, clips::HIT, Play::default().fade(0.05).once().restart());
        let away = Vec3::new(self.figure.pos.x - from.x, 0.0, self.figure.pos.z - from.z).normalize_or_zero();
        self.sim.world.get_mut::<CharacterMove>(self.walker).unwrap().shove(away * 5.0 + Vec3::Y * 2.5);
        self.shake.add(0.45);
        self.hitstop = 0.05;
        if self.hero.hp <= 0 {
            self.hero.down = Some(0.0);
            self.cues.push(sound::Cue::Down { at: self.figure.pos });
            self.say_tr("note.dragged");
        }
    }

    /// The screen's fades: in from black after the title and after `woke`
    /// (up by the fire again); down to black while the figure lies downed;
    /// round the ending card.
    pub(crate) fn fade(&mut self, ctx: &mut Ctx, woke: bool) {
        let title = self.story.screens.has(&Screen::Title);
        if (self.was_title && !title) || woke {
            self.dark = 1.0;
        }
        self.was_title = title;
        self.dark = (self.dark - ctx.dt().min(0.1) / 1.4).max(0.0);
        let falling = self.hero.down.map_or(0.0, |d| smoothstep(DOWN * 0.35, DOWN, d));
        // The ending card: down to black, the card fades in, and out to
        // black again when it's done (then the meadow fades back in).
        let mut card = 0.0;
        if let Some(c) = &mut self.card {
            c.t += ctx.dt().min(0.1);
            card = if c.t < 1.0 { c.t } else { (2.0 - c.t).max(0.0) };
            if c.out.is_none() && c.t > CARD_HOLD {
                c.out = Some(0.0);
            }
            if let Some(o) = &mut c.out {
                *o += ctx.dt().min(0.1);
                card = card.max(*o);
                if *o >= 1.0 {
                    self.card = None;
                    self.dark = 1.0;
                }
            }
        }
        // The ending's dip to black round its cut to the meadow.
        let dip =
            self.show.map_or(0.0, |s| if s < SHOW_CUT { s / SHOW_CUT } else { (1.0 - (s - SHOW_CUT) / 0.8).max(0.0) });
        let k = self.dark.max(falling).max(card).max(dip);
        // (Eased at both ends.)
        let fx = ctx.post_fx().faded(k * k * (3.0 - 2.0 * k));
        if fx != ctx.post_fx() {
            ctx.set_post_fx(fx);
        }
    }

    /// Up again by the fire, mended; the wolf back at its den, mended too.
    pub(crate) fn wake(&mut self) {
        self.hero = Hero::new();
        let spot = RUIN + KEEPER_SPOT + Vec2::new(1.1, 0.6);
        let at = self.land.ground(spot.x, spot.y);
        self.teleport(at);
        // The camera with it at once (in the dark of the fade), not flying
        // back from where it fell.
        self.camera.track(at, None);
        self.camera.snap();
        if let Some(w) = &mut self.wolf {
            self.sim.world.get_mut::<Transform>(w.entity).unwrap().translation = w.den;
            *w = Wolf::new(w.entity, &self.wolf_model, w.den);
        }
        self.cues.push(sound::Cue::Wake);
        self.say_tr("note.wake");
    }

    /// Puts the figure at `at` at once (not sliding there between physics
    /// steps; drawn there before the next one).
    pub(crate) fn teleport(&mut self, at: Vec3) {
        let w = self.walker;
        self.sim.world.get_mut::<Transform>(w).unwrap().translation = at;
        if let Some(mut i) = self.sim.world.get_mut::<Interpolated>(w) {
            i.snap();
        }
        if let Some(mut g) = self.sim.world.get_mut::<GlobalTransform>(w) {
            g.0.w_axis = at.extend(1.0);
        }
        self.figure.pos = at;
    }

    /// What a choice does.
    pub(crate) fn deed(&mut self, d: Deed) {
        match d {
            Deed::Hunt if self.quest == Quest::Unasked => {
                self.quest = Quest::Hunting;
                let den = self.land.ground(WOLF_DEN.x, WOLF_DEN.y);
                let e = spawn_wolf(&mut self.sim, den);
                self.wolf = Some(Wolf::new(e, &self.wolf_model, den));
            }
            Deed::Thanks => {
                self.quest = Quest::Done;
            }
            _ => {}
        }
    }

    /// What's underfoot at `at` for `who` (see [`surface_of`]).
    pub(crate) fn surface_at(&self, at: Vec3, who: Entity) -> &'static str {
        surface_of(&self.sim.world, at, who)
    }

    /// Loose stones knocking on the ground or each other as they land:
    /// louder the faster they were going (`before`: their velocities
    /// before the physics step).
    pub(crate) fn knocks(&mut self, before: &[Vec3]) {
        let messages = self.sim.world.resource::<aengine::world::bevy_ecs::message::Messages<Contact>>();
        let mut hits = Vec::new();
        for c in self.contacts.read(messages) {
            if !c.started || c.sensor {
                continue;
            }
            for (i, &(e, size)) in self.rubble.iter().enumerate() {
                if c.a == e || c.b == e {
                    let gain = aengine::audio::impact_gain(before[i].length(), 0.6, 4.0) * (size / 0.45).sqrt();
                    if gain > 0.05 {
                        hits.push((e, gain));
                    }
                }
            }
        }
        for (e, gain) in hits {
            let at = self.sim.world.get::<Transform>(e).unwrap().translation;
            self.cues.push(sound::Cue::Knock { at, gain });
        }
    }

    /// How the music should go: tense with the wolf about, more so near
    /// it and when it's after you; warm once the lanterns are lit.
    pub(crate) fn mood(&self) -> sound::Mood {
        let tension = match &self.wolf {
            Some(w) if w.alive() => {
                let at = self.sim.world.get::<Transform>(w.entity).unwrap().translation;
                let near = at.distance(self.figure.pos) < ALERT_RANGE * 1.5;
                match (w.doing(), near) {
                    (WolfDo::Prowl, false) => 0.25,
                    (WolfDo::Prowl, true) => 0.6,
                    (_, true) => 1.0,
                    (_, false) => 0.5,
                }
            }
            _ => 0.0,
        };
        sound::Mood { tension, done: self.quest == Quest::Done }
    }

    /// How hidden the fire is from `ear` (1: stone between them).
    pub(crate) fn fire_hidden(&self, ear: Vec3) -> f32 {
        let fire = self.land.ground(RUIN.x, RUIN.y) + Vec3::Y * 0.3;
        let d = fire - ear;
        let mut skip = vec![self.walker, self.fox.entity, self.keeper.entity, self.ground];
        skip.extend(self.wolf.as_ref().map(|w| w.entity));
        skip.extend(&self.posts);
        let phys = self.sim.world.resource::<Physics>();
        match phys.ray(ear, d.normalize_or_zero(), d.length(), &skip) {
            Some(h) if h.distance < d.length() - 0.4 => 1.0,
            _ => 0.0,
        }
    }

    /// The frame's sound: what was heard happen, from where the figure
    /// stands (ears along the camera's right), and the volume keys.
    pub(crate) fn hear(&mut self, ctx: &Ctx) {
        let menu = self.story.open() || self.story.was_open || self.talk.is_some();
        let step = [('m', 0.0), ('-', -0.1), ('=', 0.1), ('+', 0.1)]
            .into_iter()
            .find(|&(k, _)| !menu && ctx.pressed(Key::Char(k)));
        if let (Some((k, by)), Some(snd)) = (step, self.sounds.as_mut()) {
            let mut v = snd.audio.volumes();
            if k == 'm' {
                v.muted = !v.muted;
            } else {
                v.master = ((v.master + by) * 10.0).round().clamp(0.0, 10.0) / 10.0;
                v.muted = false;
            }
            snd.set_volumes(v);
            let what =
                if v.muted { "sound off".to_string() } else { format!("volume {}%", (v.master * 100.0).round()) };
            self.sound_note = Some((what, self.t));
        }
        // (Works while talking too, to hear the difference.)
        if !self.story.open()
            && ctx.pressed(Key::Char('n'))
            && let Some(snd) = self.sounds.as_mut()
        {
            snd.talk = snd.talk.next();
            self.sound_note = Some((format!("talk sound: {}", snd.talk.name()), self.t));
        }
        let cues = std::mem::take(&mut self.cues);
        if self.sounds.is_none() {
            return;
        }
        let ear = self.figure.pos + Vec3::Y * 1.5;
        let cam = self.drawn.unwrap_or_default();
        let rotation = Quat::from_mat3(&aengine::raster::glam::Mat3::from_cols(cam.right(), cam.up(), -cam.forward()));
        let hidden = self.fire_hidden(ear);
        let mood = self.mood();
        let dt = if self.paused || self.story.frozen() { 0.0 } else { ctx.dt().min(0.1) };
        if let Some(snd) = &mut self.sounds {
            snd.update(&cues, ear, rotation, hidden, mood, dt);
        }
    }

    /// Opens the sound card and starts the garden's sound (silent without
    /// one: says why).
    pub(crate) fn open_sound(&mut self) {
        let fire = self.land.ground(RUIN.x, RUIN.y) + Vec3::Y * 0.3;
        let ruin = self.land.ground(RUIN.x, RUIN.y) + Vec3::Y;
        let posts: Vec<Vec3> = POSTS.iter().map(|p| self.land.ground(p.x, p.y) + Vec3::Y * 1.5).collect();
        match sound::Sounds::open(fire, ruin, &posts) {
            Ok(s) => self.sounds = Some(s),
            Err(e) => {
                eprintln!("night garden: silent: {e}");
                self.sound_note = Some((format!("silent: {e}"), f32::INFINITY));
            }
        }
    }

    pub(crate) fn say(&mut self, text: &str) {
        self.note = Some((text.to_string(), self.t));
    }

    /// What to do next, for the status line.
    pub(crate) fn quest_line(&self) -> &str {
        self.tr(match self.quest {
            Quest::Unasked => "quest.unasked",
            Quest::Hunting => "quest.hunting",
            Quest::Slain => "quest.slain",
            Quest::Done => "quest.done",
        })
    }

    /// Names and health over heads, in the grid's own cells over the 3D
    /// view: the figure's health, Wren (and how to talk to her, near), the
    /// wolf's health once it's out.
    pub(crate) fn labels(&self, s: &mut Grid, view: Rect) {
        let Some(sc) = &self.scene else { return };
        if self.view == View::Eyes || self.view == View::Flyover {
            return self.hearts(s);
        }
        let (r, aspect) = (&sc.r, sc.r.aspect());
        let at = |p: Vec3| -> Option<Point> {
            let ndc = r.camera.project(p, aspect)?;
            let x = view.x + ((ndc.x * 0.5 + 0.5) * view.w as f32) as i32;
            let y = view.y + ((0.5 - ndc.y * 0.5) * view.h as f32) as i32;
            (x >= view.x && x < view.x + view.w && y >= view.y + 3 && y < view.y + view.h).then_some(pt(x, y))
        };
        let pale = rgb(200, 204, 214);
        let bar = |s: &mut Grid, c: Point, hp: i32, max: i32, lit: Rgba| {
            let w = max * 2;
            for i in 0..w {
                let on = i < hp.max(0) * 2;
                let fg = if on { lit } else { rgb(60, 60, 70) };
                s.set(pt(c.x - w / 2 + i, c.y), Cell { glyph: '━', fg, bg: Rgba::BLACK, ..Cell::default() });
            }
        };
        let wren = self.sim.world.get::<Transform>(self.keeper.entity).unwrap().translation;
        if let Some(c) = at(wren + Vec3::Y * 1.85) {
            s.print(pt(c.x - 2, c.y - 1), "Wren", rgb(245, 205, 130), Rgba::BLACK);
            if self.talk.is_none() && self.hero.up() && self.figure.pos.distance(wren) < TALK_RANGE {
                let talk = format!("[#fff]{}[/] talk", self.input.hint("play", Act::Talk, false));
                s.print_markup(pt(c.x - 4, c.y), &talk, pale, Rgba::BLACK);
            }
        }
        if let Some(w) = &self.wolf
            && w.alive()
        {
            let p = self.sim.world.get::<Transform>(w.entity).unwrap().translation;
            if p.distance(self.figure.pos) < 18.0
                && let Some(c) = at(p + Vec3::Y * 1.1)
            {
                s.print(pt(c.x - 5, c.y - 1), "shade-wolf", pale, Rgba::BLACK);
                bar(s, c, w.hp, WOLF_HP, rgb(220, 70, 60));
            }
        }
        // What just happened, floating up and fading (dimmer as it goes).
        for p in &self.pops {
            let u = p.age / POP_LIFE;
            let rise = Vec3::Y * (0.6 * (1.0 - (1.0 - u) * (1.0 - u)));
            if let Some(c) = at(p.at + rise) {
                let k = 1.0 - u * u;
                let fg =
                    Rgba::rgb((p.color.r as f32 * k) as u8, (p.color.g as f32 * k) as u8, (p.color.b as f32 * k) as u8);
                s.print(pt(c.x - p.text.len() as i32 / 2, c.y), p.text, fg, Rgba::BLACK);
            }
        }
        // The figure's own, once it has something to fear.
        if self.quest != Quest::Unasked
            && let Some(c) = at(self.figure.pos + Vec3::Y * 1.95)
        {
            bar(s, c, self.hero.hp, HERO_HP, rgb(90, 200, 120));
        }
    }

    /// Health in a corner (where no head is seen to put it over).
    pub(crate) fn hearts(&self, s: &mut Grid) {
        if self.quest == Quest::Unasked {
            return;
        }
        for i in 0..HERO_HP {
            let fg = if i < self.hero.hp { rgb(90, 200, 120) } else { rgb(60, 60, 70) };
            s.print(pt(2 + i * 3, s.height() - 3), "━━", fg, Rgba::BLACK);
        }
    }

    /// The models the scene uploads: the figure, the fox, Wren, the wolf.
    pub(crate) fn models(&self) -> [&Model; 4] {
        [&self.body, &self.fox.model, &self.keeper.model, &self.wolf_model]
    }

    pub(crate) fn set_shot(&mut self, shot: usize) {
        self.shot = shot;
        self.shot_t = self.t;
        self.camera.zoom_to(SHOTS[shot]);
    }
}
