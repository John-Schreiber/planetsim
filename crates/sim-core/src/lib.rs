//! Foundation geometry, math, random numbers, noise, map palettes, and units
//! for the `sim` planet simulation.
//!
//! Everything here is pure infrastructure with no simulation state: `DetMath`
//! (`libm` wrappers for cross-platform determinism), the sphere vector helpers
//! [`geom`], SplitMix64 [`rng`], 3D gradient [`noise`], the TOML-backed
//! [`palette`], compile-time/runtime [`units`], and the runtime [`data`]
//! loader every data table reads through.

// `uom::unit!` (used in `units`) expands to further `uom` macros by name.
#[macro_use]
extern crate uom;

pub mod data;
pub mod dmath;
pub mod geom;
pub mod noise;
pub mod palette;
pub mod rng;
pub mod snow;
pub mod units;
