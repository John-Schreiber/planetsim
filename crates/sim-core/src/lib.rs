//! Foundation geometry, math, random numbers, noise, map palettes, and units
//! for the `sim` planet simulation.
//!
//! Everything here is pure infrastructure with no simulation state: `DetMath`
//! (`libm` wrappers for cross-platform determinism), the icosahedral geodesic
//! [`mesh`], SplitMix64 [`rng`], 3D gradient [`noise`], the TOML-backed
//! [`palette`], and compile-time/runtime [`units`].

// `uom::unit!` (used in `units`) expands to further `uom` macros by name.
#[macro_use]
extern crate uom;

pub mod dmath;
pub mod mesh;
pub mod noise;
pub mod palette;
pub mod rng;
pub mod units;
