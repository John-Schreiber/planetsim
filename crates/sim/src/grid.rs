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
