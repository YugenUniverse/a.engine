//! [`Sim`]: a world and the schedules that run it each frame.

use bevy_ecs::message::Message;
use bevy_ecs::prelude::*;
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
/// Messages (`Sim::add_message`) last two frames, so readers in either
/// schedule see every one once.
pub struct Sim {
    pub world: World,
    pub startup: Schedule,
    pub fixed: Schedule,
    pub update: Schedule,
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

    pub fn with_time(time: Time) -> Self {
        let mut world = World::new();
        world.insert_resource(time);
        let mut post = Schedule::default();
        post.add_systems((crate::ground::stand_on_ground, transform::propagate, crate::spatial::index_spatial).chain());
        let mut remember = Schedule::default();
        remember.add_systems(transform::remember_previous);
        Self {
            world,
            startup: Schedule::default(),
            fixed: Schedule::default(),
            update: Schedule::default(),
            post,
            remember,
            messages: Vec::new(),
            started: false,
        }
    }

    pub fn add_startup<M>(&mut self, systems: impl IntoScheduleConfigs<ScheduleSystem, M>) -> &mut Self {
        self.startup.add_systems(systems);
        self
    }

    pub fn add_fixed<M>(&mut self, systems: impl IntoScheduleConfigs<ScheduleSystem, M>) -> &mut Self {
        self.fixed.add_systems(systems);
        self
    }

    pub fn add_update<M>(&mut self, systems: impl IntoScheduleConfigs<ScheduleSystem, M>) -> &mut Self {
        self.update.add_systems(systems);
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

    pub fn time(&self) -> &Time {
        self.world.resource::<Time>()
    }

    pub fn time_mut(&mut self) -> Mut<'_, Time> {
        self.world.resource_mut::<Time>()
    }

    /// Run one frame, `real` seconds after the last.
    pub fn frame(&mut self, real: f32) {
        if !self.started {
            self.started = true;
            self.startup.run(&mut self.world);
            // What startup spawned gets its world transforms before the
            // first step reads them.
            self.post.run(&mut self.world);
        }
        let steps = self.world.resource_mut::<Time>().advance(real);
        for _ in 0..steps {
            self.remember.run(&mut self.world);
            self.world.resource_mut::<Time>().enter_fixed();
            self.fixed.run(&mut self.world);
            self.world.resource_mut::<Time>().leave_fixed();
        }
        self.update.run(&mut self.world);
        self.post.run(&mut self.world);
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
