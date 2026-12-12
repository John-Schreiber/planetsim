//! Pick the space resolution from the machine's speed.
//!
//! Time a full coupled step (erosion, climate and tectonics, amortized over
//! their schedules) on two small meshes. Fit cost ∝ cells^α, predict upward,
//! pick the finest level that fits the budget, then confirm by measuring it.

use crate::dmath::DetMath;
use std::time::Instant;

use crate::world::{Params, World};

#[derive(Clone, Copy, Debug)]
pub struct LevelTiming {
    pub level: u32,
    pub cells: usize,
    pub spacing_km: f64,
    pub ms_per_step: f64,
    /// True when measured, false when extrapolated.
    pub measured: bool,
}

/// Mean wall time per step over enough steps to include every scheduled
/// sub-model at least once.
pub fn time_level(level: u32, params: &Params, dt: f64) -> LevelTiming {
    let mut world = World::new(level, 1, params.clone());
    let steps = (params.climate_every_steps as f64)
        .max((params.tectonics.step_yr / dt).ceil())
        .max(4.0) as usize;
    world.step(dt); // warm caches
    let t = Instant::now();
    for _ in 0..steps {
        world.step(dt);
    }
    LevelTiming {
        level,
        cells: world.space.len(),
        spacing_km: world.spacing_km,
        ms_per_step: t.elapsed().as_secs_f64() * 1e3 / steps as f64,
        measured: true,
    }
}

fn cells_at(level: u32) -> usize {
    10 * 4usize.pow(level) + 2
}

/// Finest level whose step fits `budget_ms`, plus the timings behind the choice.
pub fn choose_level(budget_ms: f64, max_level: u32, params: &Params, dt: f64) -> (u32, Vec<LevelTiming>) {
    let (a, b) = (time_level(4, params, dt), time_level(5, params, dt));
    let alpha = ((b.ms_per_step / a.ms_per_step).ln_d() / (b.cells as f64 / a.cells as f64).ln_d()).clamp(0.8, 1.5);
    let mut table = vec![a, b];
    let mut pick = if b.ms_per_step <= budget_ms { 5 } else { 4 };
    for level in 6..=max_level {
        let predicted = b.ms_per_step * (cells_at(level) as f64 / b.cells as f64).powf_d(alpha);
        table.push(LevelTiming {
            level,
            cells: cells_at(level),
            spacing_km: b.spacing_km / 2f64.powi(level as i32 - 5),
            ms_per_step: predicted,
            measured: false,
        });
        if predicted <= budget_ms {
            pick = level;
        }
    }
    // Confirm the prediction; step down if it was optimistic.
    while pick > 5 {
        let m = time_level(pick, params, dt);
        if let Some(row) = table.iter_mut().find(|r| r.level == pick) {
            *row = m;
        }
        if m.ms_per_step <= budget_ms {
            break;
        }
        pick -= 1;
    }
    (pick, table)
}
