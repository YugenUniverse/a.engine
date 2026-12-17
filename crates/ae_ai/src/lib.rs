//! a.engine AI building blocks: what a creature notices, and ways to decide
//! what it does about it.
//!
//! - **Perception** ([`Senses`], [`Perception`], [`Noticeable`], [`Noise`]):
//!   a sight cone (range, field of view, always noticing what's very near),
//!   seen only with a clear line of sight through the physics world;
//!   hearing [`Noise`] messages within their loudness; and memory: what was
//!   seen or heard is remembered where it was last, for a while.
//!   [`add_perception`] runs it after each physics step.
//! - **State machines** ([`Fsm`]): a state, how long it has held, and
//!   whether it was just entered.
//! - **Behavior trees** ([`Bt`], [`BehaviorTree`]): selectors re-check
//!   their priorities every tick (a higher one interrupts a running lower
//!   one), sequences carry on from the running step, actions run over
//!   several ticks.
//! - **Utility scoring** ([`Utility`], [`Curve`]): each choice scores by
//!   multiplying its considerations (curves over the situation), the best
//!   wins, and the current one gets a little momentum so close calls don't
//!   flip back and forth.
//!
//! Each works on its own: a game picks what fits a creature (a rat needs a
//! state machine, a guard a tree, a villager's day a utility list).

#![warn(missing_docs)]

mod bt;
mod fsm;
mod perception;
mod utility;

pub use bt::{BehaviorTree, Bt, Status};
pub use fsm::Fsm;
pub use perception::{Noise, Noticeable, Perception, Senses, Sighting, add_perception, can_see};
pub use utility::{Consider, Curve, Utility, consider};

#[cfg(test)]
mod tests;
