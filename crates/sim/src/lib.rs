//! Planet simulation core: geometry, climate, landscape evolution, plate
//! tectonics, and life. No rendering engine or scripting lives here.

pub use sim_core::{dmath, geom, noise, palette, rng, units};
pub use sim_detail::detail;

pub mod baseline;
pub mod bench;
pub mod biospheres;
pub mod bodies;
pub mod changes;
pub mod climate;
pub mod coast;
pub mod bedding;
pub mod columns;
pub mod crust;
pub mod cryosphere;
pub mod erosion;
pub mod evolution;
pub mod fields;
pub mod game;
pub mod geochem;
pub mod ground;
pub mod grid;
pub mod gyre;
pub mod impacts;
pub mod isostasy;
pub mod knobs;
pub mod landforms;
pub mod milestones;
pub mod names;
pub mod prof;
pub mod raster;
pub mod realms;
pub mod refine;
pub mod render;
pub mod routing;
pub mod scenario;
pub mod schedule;
pub mod signals;
pub mod snapshot;
pub mod tectonics;
pub mod traits;
pub mod wetlands;
pub mod world;

pub use world::{Params, Stats, World};
