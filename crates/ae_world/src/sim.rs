//! [`Sim`]: a world and the schedules that run it each frame.

use bevy_ecs::message::Message;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::SingleThreadedExecutor;
use bevy_ecs::system::ScheduleSystem;

use crate::{Time, transform};

/// A world and its schedules, run in this order by [`Sim::frame`]:
///
/// 1. `startup`, once, before the first frame;
/// 2. `fixed`, as many times as `Time` says (steady-rate simulation:
///    movement, physics, AI), with `Interpolated` transforms remembered
///    before each step;
/// 3. `update`, once (input, cameras, anything per frame);
/// 4. transforms propagated, messages rotated.
///
/// Turn-based games also have `turn`, run by [`Sim::turn`] when a turn
/// passes (the player acted), not by the clock.
///
/// Messages (`Sim::add_message`) last two frames, so readers in either
/// schedule see every one once.
///
/// Systems run one at a time, in the order they were added unless told
/// otherwise; [`Sim::set_parallel`] runs those that touch different data
/// at the same time.
pub struct Sim {
    /// The entities and resources.
    pub world: World,
    /// Run once, before the first frame.
    pub startup: Schedule,
    /// Run each fixed step (the rules, physics).
    pub fixed: Schedule,
    /// Run each frame (drawing, input, what follows the frame rate).
    pub update: Schedule,
    /// Run on each `turn()` (a turn-based game's rules).
    pub turn: Schedule,
    post: Schedule,
    remember: Schedule,
    messages: Vec<fn(&mut World)>,
    started: bool,
}

impl Default for Sim {
    fn default() -> Self {
        Self::new()
    }
}

impl Sim {
    /// Fixed steps at 60 Hz.
    pub fn new() -> Self {
        Self::with_time(Time::default())
    }

    /// A sim with this clock (another fixed step).
    pub fn with_time(time: Time) -> Self {
        let mut world = World::new();
        world.insert_resource(time);
        let mut post = Schedule::default();
        post.add_systems((crate::ground::stand_on_ground, transform::propagate, crate::spatial::index_spatial).chain());
        let mut remember = Schedule::default();
        remember.add_systems(transform::remember_previous);
        let mut sim = Self {
            world,
            startup: Schedule::default(),
            fixed: Schedule::default(),
            update: Schedule::default(),
            turn: Schedule::default(),
            post,
            remember,
            messages: Vec::new(),
            started: false,
        };
        // One at a time unless asked (with bevy's `multi_threaded` feature
        // on, a schedule would otherwise default to parallel).
        sim.set_parallel(false);
        sim
    }

    /// Run systems that touch different data at the same time, on several
    /// threads (with the `parallel` feature; without it this does
    /// nothing). Systems that write what another reads still run one
    /// after the other, but in no set order unless it is declared
    /// (`.chain()`, `.before(…)`, `.after(…)`): declare it where order
    /// matters before turning this on. Off by default.
    pub fn set_parallel(&mut self, on: bool) -> &mut Self {
        let schedules =
            [&mut self.startup, &mut self.fixed, &mut self.update, &mut self.turn, &mut self.post, &mut self.remember];
        for s in schedules {
            #[cfg(feature = "parallel")]
            if on {
                s.set_executor(bevy_ecs::schedule::MultiThreadedExecutor::new());
                continue;
            }
            let _ = on;
            s.set_executor(SingleThreadedExecutor::new());
        }
        self
    }

    /// Adds systems to `startup`.
    pub fn add_startup<M>(&mut self, systems: impl IntoScheduleConfigs<ScheduleSystem, M>) -> &mut Self {
        self.startup.add_systems(systems);
        self
    }

    /// Adds systems to `fixed`.
    pub fn add_fixed<M>(&mut self, systems: impl IntoScheduleConfigs<ScheduleSystem, M>) -> &mut Self {
        self.fixed.add_systems(systems);
        self
    }

    /// Adds systems to `update`.
    pub fn add_update<M>(&mut self, systems: impl IntoScheduleConfigs<ScheduleSystem, M>) -> &mut Self {
        self.update.add_systems(systems);
        self
    }

    /// Adds systems to `turn`.
    pub fn add_turn<M>(&mut self, systems: impl IntoScheduleConfigs<ScheduleSystem, M>) -> &mut Self {
        self.turn.add_systems(systems);
        self
    }

    /// Run one turn (the `turn` schedule), then bring positions, the grid
    /// index, views and light up to date, so the next turn's rules and
    /// the next frame see its result.
    pub fn turn(&mut self) {
        let _s = ae_profile::span("sim turn");
        self.turn.run(&mut self.world);
        let _p = ae_profile::span("sim post");
        self.post.run(&mut self.world);
    }

    /// A grid game over tiles of type `T` ([`crate::grid`]): keeps the
    /// [`crate::grid::GridIndex`], views, light, particles and placement
    /// in 3D. Insert a `GridMap<T>` (and `GridLighting`, `GridParticles`,
    /// `GridSpace` as wanted).
    pub fn add_grid<T: crate::grid::Tile>(&mut self) -> &mut Self {
        use crate::grid;
        self.world.init_resource::<grid::GridIndex>();
        self.post.add_systems(
            (grid::index_grid, grid::see::<T>, grid::light::<T>).chain().after(crate::ground::stand_on_ground),
        );
        self.post.add_systems(grid::place_in_space.before(transform::propagate));
        self.add_message::<crate::grid_art::SpriteEvent>();
        self.update.add_systems((grid::advance_particles, crate::grid_art::animate_sprites));
        self
    }

    /// Make `M` a message: written with `MessageWriter<M>`, read with
    /// `MessageReader<M>`.
    pub fn add_message<M: Message>(&mut self) -> &mut Self {
        if !self.world.contains_resource::<Messages<M>>() {
            self.world.insert_resource(Messages::<M>::default());
            self.messages.push(|w| w.resource_mut::<Messages<M>>().update());
        }
        self
    }

    /// Play [`crate::render::Animator`]s each frame (the
    /// [`crate::render::animate`] system) and deliver their clip events as
    /// [`crate::render::AnimationEvent`] messages.
    pub fn add_animation(&mut self) -> &mut Self {
        self.add_message::<crate::render::AnimationEvent>();
        self.update.add_systems(crate::render::animate);
        self
    }

    /// The clock.
    pub fn time(&self) -> &Time {
        self.world.resource::<Time>()
    }

    /// The clock, to pause or scale.
    pub fn time_mut(&mut self) -> Mut<'_, Time> {
        self.world.resource_mut::<Time>()
    }

    /// Run one frame, `real` seconds after the last.
    pub fn frame(&mut self, real: f32) {
        let _s = ae_profile::span("sim frame");
        if !self.started {
            self.started = true;
            self.startup.run(&mut self.world);
            // What startup spawned gets its world transforms before the
            // first step reads them.
            self.post.run(&mut self.world);
        }
        let steps = self.world.resource_mut::<Time>().advance(real);
        let fixed = ae_profile::span("sim fixed");
        for _ in 0..steps {
            self.remember.run(&mut self.world);
            self.world.resource_mut::<Time>().enter_fixed();
            self.fixed.run(&mut self.world);
            self.world.resource_mut::<Time>().leave_fixed();
        }
        drop(fixed);
        {
            let _s = ae_profile::span("sim update");
            self.update.run(&mut self.world);
        }
        {
            let _s = ae_profile::span("sim post");
            self.post.run(&mut self.world);
        }
        for update in &self.messages {
            update(&mut self.world);
        }
        // Removed-component events are read by the next frame's systems,
        // then dropped.
        self.world.clear_trackers();
    }

    /// Bring every `GlobalTransform` up to date now (after spawning or
    /// moving things outside the schedules).
    pub fn propagate(&mut self) {
        self.post.run(&mut self.world);
    }
}
