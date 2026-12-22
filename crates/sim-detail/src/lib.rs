//! Stateless detail stack below the app (`docs/band0-spec.md`,
//! `docs/band1-spec.md`, `docs/layer1-plan.md`).
//!
//! Depends on `sim-core` and `sim-space` only (no Bevy, no `sim::World`), so
//! the headless checker and contact-sheet examples run the same loaders and
//! Rust twin without compiling the app.

pub mod ctx;
pub mod detail;
pub mod figure_mesh;
pub mod geology;
pub mod height;
pub mod rock_mesh;
pub mod scene;
pub mod tables;

/// Generated WGSL constants for every code constant of the stateless stack
/// (G0 pattern: one source of truth in Rust, prepended by the app before
/// `noise.wgsl` and the globe shaders).
pub fn wgsl_consts() -> String {
    format!("{}\n{}", detail::wgsl_consts(), height::wgsl_consts())
}
