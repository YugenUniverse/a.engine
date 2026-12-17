//! a.engine roguelike toolkit.
//!
//! - [`fov`]: symmetric shadowcasting field of view, with fog-of-war memory.
//! - [`light`]: colored point lights blocked by walls, summed into a light map.
//! - [`path`]: A* and Dijkstra maps (chase, flee, auto-explore).
//! - [`mapgen`]: BSP rooms, cellular-automaton caves, drunkard's walk.
//!
//! Everything works through closures (`opaque(p)`, `cost(p)`), so it fits
//! whatever map representation a game uses.

#![warn(missing_docs)]

pub mod fov;
pub mod light;
pub mod mapgen;
pub mod path;

pub use fov::Fov;
pub use light::{Light, LightMap};
pub use mapgen::{BspOptions, Dungeon};
pub use path::{DijkstraMap, Moves, astar};
