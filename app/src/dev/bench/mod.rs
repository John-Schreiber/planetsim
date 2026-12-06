//! `PLANETSIM_BENCH=1`: a frame benchmark that gives the same numbers twice
//! (docs/gpu-ports.md, item 1). Run it through `scripts/bench-frame.ps1`,
//! which loads a fixed world (`--load`), sizes the window and prints the
//! table.
//!
//! The sim starts paused, the panels are hidden, the sun is held over the
//! camera's shoulder and the camera visits a fixed list of views (`VIEWS`)
//! at sites picked from the world itself (its highest land, and the sea
//! farthest from land), so two builds are compared on the same pictures.
//! Each view settles (near-field rebuild, focus patch, relief easing) and
//! is then measured: frame times (mean, median, 99th percentile) and the
//! GPU time of every render pass, from wgpu timestamp queries through
//! Bevy's `RenderDiagnosticsPlugin`. The globe and the near field draw in
//! the same opaque pass, so some views are repeated with the near field or
//! the focus-patch overlay hidden; the difference is that part's cost.
//!
//! One JSON line per view goes to `out/bench.jsonl`, then the app quits.
//! Viewer-only: the sim is paused throughout and nothing feeds back.

use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

use bevy::prelude::*;

mod frame_diff;
mod runner;
mod views;

pub(crate) use runner::{DiagnosticsPlugin, run};

/// Whether the bench runs (`PLANETSIM_BENCH` set to anything).
pub(crate) fn active() -> bool {
    crate::util::config::AppConfig::get().is_bench()
}

/// Which part the current bench view hides (0 nothing, 1 near field,
/// 2 patch overlay). The near field and the patch set their own visibility
/// every frame, so they ask this rather than the bench overriding them.
static HIDING: AtomicU8 = AtomicU8::new(0);

/// Whether the bench is hiding the near field.
pub(crate) fn hides_near() -> bool {
    HIDING.load(Ordering::Relaxed) == 1
}

/// Whether the bench is hiding the focus-patch overlay.
pub(crate) fn hides_overlay() -> bool {
    HIDING.load(Ordering::Relaxed) == 2
}

/// Cuts in the ground shader (`globe.wgsl`, shared by the globe, the near
/// field and the patch overlay), for pricing its parts. The bench
/// re-registers the shader with these switches when a view asks for a
/// different one (`ablate_shaders`); normal runs build it with `Nothing`,
/// where the guarded branches fold away.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Ablate {
    #[default]
    Nothing,
    /// The ground at its vertex colour, unlit: vertex and raster cost only.
    Flat,
    /// The bump noise (`fbm_recipe`) off.
    NoBump,
}

impl Ablate {
    pub(crate) const ALL: [Ablate; 3] = [Ablate::Nothing, Ablate::Flat, Ablate::NoBump];

    /// The switches as WGSL constants, prepended to globe.wgsl
    /// (`effects::globe_wgsl`): the one definition the shader reads.
    pub(crate) fn wgsl_consts(self) -> String {
        format!(
            "const BENCH_FLAT: bool = {};\nconst BENCH_NO_BUMP: bool = {};\n",
            self == Ablate::Flat,
            self == Ablate::NoBump
        )
    }

    pub(super) fn index(self) -> u8 {
        Ablate::ALL.iter().position(|&a| a == self).unwrap_or(0) as u8
    }
}

/// The ablation the current view wants (`Ablate::index`).
static ABLATE: AtomicU8 = AtomicU8::new(0);

/// Tiles drawn and the CPU time to select them, as the tile code records
/// them each frame (phase 1 of docs/lod-optimization.md; zero until then).
static TILES: AtomicU32 = AtomicU32::new(0);
static TILE_SELECT_NS: AtomicU32 = AtomicU32::new(0);

/// Triangles per mesh asset, from the render world: the main world's copy
/// of a mesh is emptied once it is uploaded.
static MESH_TRIANGLES: std::sync::Mutex<Option<std::collections::HashMap<AssetId<Mesh>, u32>>> = std::sync::Mutex::new(None);

/// For the LoD tiles: record this frame's tile count and selection time,
/// for the bench's `lod` fields.
#[allow(dead_code, reason = "the LoD tiles (phase 1) call this; nothing draws tiles yet")]
pub(crate) fn record_tiles(count: u32, select: std::time::Duration) {
    TILES.store(count, Ordering::Relaxed);
    TILE_SELECT_NS.store(select.as_nanos().min(u32::MAX as u128) as u32, Ordering::Relaxed);
}
