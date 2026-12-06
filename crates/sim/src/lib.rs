//! Planet simulation core: geometry, climate, landscape evolution, plate
//! tectonics, and life. No rendering engine or scripting lives here.

// `uom::unit!` (used in `units`) expands to further `uom` macros by name.
#[macro_use]
extern crate uom;

pub mod bench;
pub mod biospheres;
pub mod bodies;
pub mod chronicle;
pub mod climate;
pub mod climate_grid;
pub mod coast;
pub mod detail;
pub mod dmath;
pub mod encyclopedia;
pub mod erosion;
pub mod evolution;
pub mod fieldguide;
pub mod forecast;
pub mod game;
pub mod geochem;
pub mod ground;
pub mod gyre;
pub mod impacts;
pub mod knobs;
pub mod landforms;
pub mod look;
pub mod mesh;
pub mod milestones;
pub mod names;
pub mod noise;
pub mod palette;
pub mod patch;
pub mod plate;
pub mod raster;
pub mod render;
pub mod rng;
pub mod scenario;
pub mod snapshot;
pub mod stand;
pub mod tectonics;
pub mod traits;
pub mod units;
pub mod world;

pub use world::{Params, Stats, World};
