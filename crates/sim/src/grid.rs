//! The world's space: how `sim` builds and configures [`sim_space::Space`].
//!
//! Every per-leaf array in the simulation is indexed by leaf, in the
//! space's Morton order. The sampling config comes from `space.toml`
//! (`sim_space::SpaceConfig`), read once through the data loader.

use std::sync::OnceLock;

use sim_space::{Space, SpaceConfig};

/// The sampling config, read once (`space.toml`, embedded or the dev
/// override); the embedded default if the file doesn't load.
pub fn space_config() -> &'static SpaceConfig {
    static CFG: OnceLock<SpaceConfig> = OnceLock::new();
    CFG.get_or_init(|| SpaceConfig::load().unwrap_or_default())
}

/// A uniform space: every leaf at `level` (`6 · 4^level` leaves).
pub fn uniform(level: u8, seed: u64) -> Space {
    Space::uniform(level, seed, space_config())
}

/// A hand-refined space for tests and measurements (0d D1, before stored
/// refinement exists): uniform at `level`, then `rounds` times every leaf
/// whose centre lies within `radius` (radians) of `centre` is split (with
/// the 2:1 closure), so the cap reaches `level + rounds`.
pub fn refined_around(level: u8, seed: u64, centre: sim_core::geom::V3, radius: f64, rounds: u32) -> Space {
    let mut s = uniform(level, seed);
    let c = sim_core::geom::normalize(centre);
    for _ in 0..rounds {
        let near: Vec<bool> =
            (0..s.len()).map(|i| sim_core::geom::length(sim_core::geom::sub(s.centre(i), c)) < 2.0 * (0.5 * radius).sin()).collect();
        s.refine(|i, _| near[i]);
    }
    s
}

/// Mean distance between neighbouring samples, radians (what the old
/// icosphere's `mean_spacing` measured; spacing-scaled knobs read it).
pub fn mean_spacing(space: &Space) -> f64 {
    let (mut sum, mut count) = (0.0, 0usize);
    for i in 0..space.len() {
        for n in space.neighbours(i) {
            sum += n.dist;
            count += 1;
        }
    }
    sum / count.max(1) as f64
}
