//! The [`World`] as baseline samples: the one place the baseline reads the
//! world's representation. Since 0c the samples are `sim-space` leaves and
//! the regions are the life regions' level view; the definitions in
//! [`super`] did not change with the port.

use std::time::Instant;

use super::pulse::{self, Frame};
use super::{Air, Defs, Drainage, Life, Stats, Surface};
use crate::geom::length;
use crate::{Params, World};

/// Speed of the crust at each cell, m/yr (its plate's rotation).
pub fn plate_speeds(w: &World) -> Vec<f64> {
    let r = w.params.radius_m;
    (0..w.space.len())
        .map(|i| match w.plates.plates.get(w.crust.plate[i] as usize) {
            Some(p) => length(p.velocity(w.space.sample_pos(i), r)),
            None => 0.0,
        })
        .collect()
}

/// Every baseline statistic of `w`.
pub fn world_stats(w: &World, defs: &Defs) -> Stats {
    let speed = plate_speeds(w);
    let s = Surface {
        area_m2: &w.area_m2,
        elevation_m: w.elevation(),
        sea_level_m: w.params.sea_level_m,
        continental: &w.crust.continental,
        crust_age_myr: &w.crust.age_myr,
        plate_speed_m_yr: &speed,
        plates_active: if w.params.tectonics.plate_count > 0 { w.plates.active_plates() } else { 0 },
        temperature_c: &w.climate.temperature_c,
        ice_temp_c: w.params.climate.ice_temp_c,
        glacier_m: w.ice(),
        glacier_cover_m: w.params.ice.cover_m,
        precip_m_yr: &w.climate.precip_m_yr,
        vegetation: &w.climate.vegetation,
    };
    let d = Drainage {
        receiver: &w.flow.receiver,
        receiver_dist_m: &w.flow.receiver_dist_m,
        discharge_m3_yr: &w.flow.discharge,
    };
    let c = &w.params.climate;
    let air = Air { co2_ppm: c.co2_ppm(), o2_bar: c.o2_bar.get(), ch4_ubar: c.ch4_ubar.get() };
    let t = &w.life.totals;
    let l = Life {
        region_area: w.life.space.areas(),
        density: w.life.lineages.iter().map(|l| l.pop.as_slice()).collect(),
        occupancy: w.params.evolution.occupancy,
        alive: t.alive,
        ever: w.life.tree.len(),
        biomass: t.biomass,
        land_biomass: t.land_biomass,
    };
    super::all(&s, &d, &air, &l, &defs.thresholds)
}

/// One seed's run: statistics at the start, at every checkpoint, and at
/// the end.
pub struct SeedRun {
    pub seed: u32,
    pub start: Stats,
    pub end: Stats,
    /// Checkpoint times, Myr, starting at 0.
    pub series_myr: Vec<f64>,
    pub series: Vec<Stats>,
}

/// Make the world for `seed` with default parameters, run it for
/// `defs.run.myr`, and measure. `at_checkpoint` sees the world at every
/// checkpoint (for progress, or to save it).
pub fn run_seed(defs: &Defs, seed: u32, at_checkpoint: impl FnMut(&World, f64)) -> SeedRun {
    run_seed_with(defs, seed, Params::default(), at_checkpoint)
}

/// [`run_seed`] with given parameters (the port's checks run with plates
/// off, for example).
pub fn run_seed_with(defs: &Defs, seed: u32, params: Params, mut at_checkpoint: impl FnMut(&World, f64)) -> SeedRun {
    let r = &defs.run;
    let mut w = World::new(r.level, seed, params);
    let per = (r.checkpoint_myr * 1e6 / r.dt_yr).round().max(1.0) as usize;
    let total = (r.myr * 1e6 / r.dt_yr).round() as usize;
    let start = world_stats(&w, defs);
    let mut series_myr = vec![0.0];
    let mut series = vec![start.clone()];
    at_checkpoint(&w, 0.0);
    for k in 1..=total {
        w.step(r.dt_yr);
        if k % per == 0 || k == total {
            let myr = k as f64 * r.dt_yr / 1e6;
            series_myr.push(myr);
            series.push(world_stats(&w, defs));
            at_checkpoint(&w, myr);
        }
    }
    let end = series.last().cloned().unwrap_or_default();
    SeedRun { seed, start, end, series_myr, series }
}

/// The displayed fields of `w` for the pulse series.
pub fn frame(w: &World) -> Frame {
    Frame {
        keys: w.space.keys().to_vec(),
        area_m2: w.area_m2.clone(),
        temperature_c: w.climate.temperature_c.clone(),
        vegetation: w.climate.vegetation.clone(),
        elevation_m: w.elevation().to_vec(),
        sea_level_m: w.params.sea_level_m,
        ice_temp_c: w.params.climate.ice_temp_c,
        biomass: w.life.totals.biomass,
    }
}

/// Step-to-step changes and step times over `steps` steps.
pub struct PulseRun {
    pub changes: Vec<[f64; 6]>,
    /// Wall time of each `World::step`, ms.
    pub step_ms: Vec<f64>,
    /// Mean ms per step by phase: crust, surface, isostasy, tectonics,
    /// climate, life, routing (`world::Timings`).
    pub phase_ms: [f64; 7],
    /// Per-tick seam ratio across stagger chunk boundaries (coast scores).
    pub seam_ratios: Vec<f64>,
    pub lineages: usize,
}

pub const PHASES: [&str; 7] = ["crust", "surface", "isostasy", "tectonics", "climate", "life", "routing"];

/// Step `w` `warmup` times, then `steps` times while recording the change
/// of the displayed fields, the wall time of every step, and the stagger seam
/// ratio. Only the step itself is timed.
pub fn pulse_run(w: &mut World, dt_yr: f64, warmup: usize, steps: usize) -> PulseRun {
    for _ in 0..warmup {
        w.step(dt_yr);
    }
    let mut prev = frame(w);
    let mut prev_coast = w.coast.scores.clone();
    let mut changes = Vec::with_capacity(steps);
    let mut step_ms = Vec::with_capacity(steps);
    let mut seam_ratios = Vec::with_capacity(steps);
    let coast_cadence = w
        .schedule
        .id("coast")
        .filter(|&id| w.schedule.stagger(id))
        .map(|id| w.schedule.cadence(id) as usize)
        .unwrap_or(1);
    // `World::step` adds to its timings; start them from zero.
    w.timings = Default::default();
    for _ in 0..steps {
        let t0 = Instant::now();
        w.step(dt_yr);
        step_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        let cur = frame(w);
        changes.push(pulse::change(&prev, &cur, &w.area_m2));
        if coast_cadence > 1 && prev_coast.len() == w.coast.scores.len() && w.coast.scores.len() == w.space.len() {
            let n = w.space.len();
            let delta: Vec<f64> = prev_coast
                .iter()
                .zip(&w.coast.scores)
                .map(|(a, b)| a.iter().zip(b).map(|(x, y)| (*y as f64 - *x as f64).abs()).sum::<f64>())
                .collect();
            let chunks: Vec<std::ops::Range<usize>> = (0..coast_cadence).map(|c| (c * n / coast_cadence)..((c + 1) * n / coast_cadence)).collect();
            seam_ratios.push(pulse::seam_ratio(&w.space, &delta, &chunks));
        }
        prev = cur;
        prev_coast = w.coast.scores.clone();
    }
    let t = w.timings;
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0 / steps.max(1) as f64;
    let phase = [t.crust, t.surface, t.isostasy, t.tectonics, t.climate, t.life, t.routing].map(ms);
    PulseRun { changes, step_ms, phase_ms: phase, seam_ratios, lineages: w.life.lineages.len() }
}
