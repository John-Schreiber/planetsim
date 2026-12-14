//! The focus patch: a local landscape on its own fine regular grid, carved
//! by rivers, cliffs and slopes through layered rock (phase 1 of "bringing
//! the canyon into the game", docs/rendering-and-lod.md).
//!
//! - [`geology`]: rocks (`data/materials.toml`, re-exported from `sim_detail`): what they are made of, how they
//!   erode and weather, their colour, and the rock at any point.
//! - [`grid`]: the regular grid, its neighbours, and drainage routing.
//! - [`landscape`]: the patch and its time step, with a regolith stock (soil,
//!   sand, scree, alluvium, salt) made from the rock below, moved by creep,
//!   rivers and wind (docs/deprecated/rock-to-ground.md).
//! - [`faults`]: sub-tile faults generated from each cell's deformation, and
//!   the uplift they give the patch (docs/deprecated/tectonic-landforms.md, Part B).
//! - [`karst`]: dissolution, doline sinks and springs (Part C2).
//! - [`shear`]: strike-slip offset by whole-cell shifts (a proof, not wired
//!   into the step).
//!
//! Nothing in the global simulation depends on it yet. `examples/canyon.rs`
//! drives it and draws views, sections and maps. Like the rest of the sim, it
//! is deterministic: platform-independent maths (`DetMath`), and no parallel
//! float reductions.

pub mod faults;
pub use sim_detail::geology;
pub mod grid;
pub mod karst;
pub mod landscape;
pub mod shear;

pub use geology::{Composition, CoreMaterials, Geology, Grain, Props, Setting, canyon_strata, core_materials};
pub use sim_detail::tables::MaterialId;
pub use grid::{Flow, Grid};
pub use landscape::{DryStats, Patch, PatchParams, PatchTimings, REGOLITH_ID, RegMix, SALT_ID, SedStats, Surface, upsample_bilinear};
