//! The world's horizontal space: an adaptive quadtree on the cube-sphere
//! (step 0b of the replan; design in `docs/sim-space.md`).
//!
//! - [`key`] and [`cube`]: node keys and faces, shared with the CDLOD tiles,
//!   so a sim leaf and a render tile with the same key cover the same patch;
//! - [`tree`] and [`space`]: the linear quadtree with per-leaf geometry
//!   (area, sample point, neighbours with face lengths), refine and coarsen
//!   with 2:1 edge balance;
//! - [`sample`]: jittered samples, `locate` and smooth interpolation
//!   (`sample`, `sample_weights`, `sample_many`);
//! - [`stencil`]: per-leaf gradients, smoothing, discs, rings and the face
//!   iterator;
//! - [`transfer`]: values between two trees on one cube (the leaves and
//!   the crust grid), conserving restriction and limited prolongation;
//! - [`view`]: coarse views (the tree at one level) with restriction and
//!   prolongation;
//! - [`fields`]: one declaration per field (Rust fields and TOML data
//!   fields, namespaced, with the mod permission gate), conserving remap,
//!   tendencies;
//! - [`columns`]: shell layer columns (rock, ocean, air);
//! - [`particles`]: the crust particle store (plate-frame positions,
//!   areas, states, attribute columns) and its binning;
//! - [`schedule`]: the staggered scheduler (`schedule.toml`);
//! - [`refine`]: stored-refinement criteria (`refinement.toml`);
//! - [`config`]: `space.toml` and `shells.toml`;
//! - [`isotropy`]: the routing-direction measurement that picks the jitter.
//!
//! It knows no physics and never depends on `sim`. Everything is
//! deterministic: `DetMath` for transcendental functions, index-ordered
//! iteration, rayon only for maps collected in order, no parallel float
//! reductions.


pub mod columns;
pub mod config;
pub mod cube;
pub mod fields;
pub mod isotropy;
pub mod key;
pub mod particles;
pub mod refine;
pub mod sample;
pub mod schedule;
pub mod space;
pub mod stencil;
pub mod transfer;
pub mod tree;
pub mod view;

pub use config::{ShellId, ShellsConfig, SpaceConfig};
pub use cube::Edge;
pub use key::{Key, MAX_LEVEL};
pub use fields::{Field, FieldDecl, FieldId, FieldSet, Kind, Present, Storage};
pub use refine::RefineConfig;
pub use schedule::{ScheduleConfig, Scheduler};
pub use sample::Stencils;
pub use space::{Neighbour, Origin, Plan, Remap, Space};
pub use transfer::Transfer;
pub use view::CoarseView;
