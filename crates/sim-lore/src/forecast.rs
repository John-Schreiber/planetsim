//! Free ensemble forecasts.
//!
//! A forecast clones the planet and runs several branches forward, each with
//! its own hidden seed (impacts, mutations, innovations, speciation). The
//! branches never see the real timeline's seed, so the real future is not in
//! the ensemble: forecasts show where the planet is heading and how sure that
//! is, never what will actually happen. Branches can find innovations the
//! real world never does; only their footprint (a split in the fan) shows.

use rayon::prelude::*;

use sim::world::{StepOptions, Timings, World};

/// One sample of the planet's vital signs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Probe {
    pub time_myr: f64,
    pub temp_c: f64,
    /// CO2 mixing ratio, ppm.
    pub co2_ppm: f64,
    pub o2_bar: f64,
    pub sea_level_m: f64,
    pub land_fraction: f64,
    pub biomass: f64,
    pub lineages: f64,
}

/// A forecast series: name, units, whether to plot on a log scale.
#[derive(Clone, Copy, Debug)]
pub struct Series {
    pub name: &'static str,
    pub units: &'static str,
    pub log: bool,
    pub get: fn(&Probe) -> f64,
}

pub const SERIES: [Series; 6] = [
    Series { name: "temp", units: "°C", log: false, get: |p| p.temp_c },
    Series { name: "CO2", units: "ppm", log: true, get: |p| p.co2_ppm },
    Series { name: "O2", units: "bar", log: false, get: |p| p.o2_bar },
    Series { name: "sea level", units: "m", log: false, get: |p| p.sea_level_m },
    Series { name: "biomass", units: "", log: false, get: |p| p.biomass },
    Series { name: "lineages", units: "", log: false, get: |p| p.lineages },
];

/// The forecast's settings. Each is a knob (`ForecastParams::set`), so pace
/// modes can choose them.
#[derive(Clone, Debug)]
pub struct ForecastParams {
    /// Branches per ensemble, at most (see `branches_at`).
    pub branches: usize,
    /// Fewest branches `branches_at` drops to when the game runs fast.
    pub min_branches: usize,
    /// Fresh ensembles wanted while the horizon passes at the achieved
    /// pace; `branches_at` drops branches until one ensemble fits.
    pub ensembles_per_horizon: f64,
    pub horizon_myr: f64,
    /// Sample spacing, Myr.
    pub sample_myr: f64,
    /// Simulation step, years.
    pub dt_yr: f64,
    /// Steps between climate and life updates in the branches. Coarser than
    /// the live planet's: a forecast is an ensemble of guesses, and updating
    /// life every step would make each one several times slower. Kept at 5:
    /// 10 saves ~25 % but moves the fan's median CO2 by 25–50 ppm and O2 by
    /// ~0.015 bar, 5–10 times the spread between two forecast seeds
    /// (perf-baseline.md, 2026-12-05); docs/deprecated/timescales.md T2/T4 are the
    /// owner's.
    pub climate_every_steps: u32,
}

impl Default for ForecastParams {
    fn default() -> Self {
        ForecastParams {
            branches: 6,
            min_branches: 4,
            ensembles_per_horizon: 3.0,
            horizon_myr: 20.0,
            sample_myr: 0.5,
            dt_yr: sim::world::Params::default().step_yr,
            climate_every_steps: 5,
        }
    }
}

impl ForecastParams {
    /// Set one field by name from text (tools, pace modes).
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        let num = || value.parse::<f64>().map_err(|e| format!("forecast.{key}={value}: {e}"));
        let int = || value.parse::<u32>().map_err(|e| format!("forecast.{key}={value}: {e}"));
        match key {
            "branches" => self.branches = int()? as usize,
            "min_branches" => self.min_branches = int()? as usize,
            "ensembles_per_horizon" => self.ensembles_per_horizon = num()?,
            "horizon_myr" => self.horizon_myr = num()?,
            "sample_myr" => self.sample_myr = num()?,
            "dt_yr" => self.dt_yr = num()?,
            "climate_every_steps" => self.climate_every_steps = int()?,
            _ => return Err(format!("no forecast setting {key}")),
        }
        Ok(())
    }

    /// Branches for the next ensemble at the achieved pace (Myr per wall
    /// second), given the wall time one branch took last time: as many as
    /// fit `ensembles_per_horizon` ensembles into the time the horizon
    /// takes to pass, between `min_branches` and `branches`. The cost is
    /// close to linear in branches on the app's forecast pool (4 threads:
    /// 0.67 s per branch with 4, 0.71 with 6, level 6). Branch `b`'s seed
    /// depends only on `b`, so fewer branches are the first of the full
    /// set, not a different sample.
    pub fn branches_at(&self, pace_myr_s: f64, secs_per_branch: Option<f64>) -> usize {
        let most = self.branches.max(1);
        let least = self.min_branches.clamp(1, most);
        let Some(per) = secs_per_branch.filter(|s| *s > 0.0) else {
            return most;
        };
        if pace_myr_s.is_nan() || pace_myr_s <= 0.0 {
            return most;
        }
        let budget = self.horizon_myr / pace_myr_s / self.ensembles_per_horizon.max(1e-9);
        ((budget / per).floor() as usize).clamp(least, most)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Forecast {
    /// When the branches split from the real timeline.
    pub start_myr: f64,
    /// Samples per branch, starting at `start_myr`.
    pub branches: Vec<Vec<Probe>>,
    /// Per branch, the milestones it reached that the real world had not
    /// yet: (index into `milestones::milestones()`, time in Myr).
    pub milestones: Vec<Vec<(u16, f64)>>,
    /// Per branch, wall time by step phase (`World::timings` accumulated
    /// over the branch's run), for profiling.
    pub timings: Vec<Timings>,
}

/// How likely a milestone is within the forecast: the share of branches
/// that reach it, and the median time they take.
#[derive(Clone, Copy, Debug)]
pub struct MilestoneOdds {
    pub milestone: u16,
    pub share: f64,
    /// Median over the branches that reach it, Myr from the forecast start.
    pub median_wait_myr: f64,
}

/// Extension methods for sampling a [`World`] into a forecast [`Probe`].
pub trait ForecastExt {
    fn probe(&self) -> Probe;
}

impl ForecastExt for World {
    fn probe(&self) -> Probe {
        let c = &self.params.climate;
        let s = self.stats();
        Probe {
            time_myr: self.time_yr / 1e6,
            temp_c: self.climate.global_mean_c,
            co2_ppm: c.co2_ppm(),
            o2_bar: c.o2_bar.get(),
            sea_level_m: s.sea_level_m,
            land_fraction: s.land_fraction,
            biomass: self.life.totals.biomass,
            lineages: self.life.totals.alive as f64,
        }
    }
}

/// One branch's samples, the milestones it reached, and its phase timings.
type BranchRun = (Vec<Probe>, Vec<(u16, f64)>, Timings);

/// Run the ensemble from `world`, in the current rayon pool. `seed` only
/// picks the branches' seeds; it must not come from the world's own random
/// stream.
///
/// The branches and their steps' per-cell loops share the pool, so idle
/// threads steal work from any branch. Measured 2026-12-05 at level 6
/// (`examples/forecast.rs`), that keeps 4 threads busy: the ensemble costs
/// what its branch steps cost run one after another. Giving each branch
/// its own small pool instead was 10 % faster on 16 threads but 20 %
/// slower on the app's 4 (two rounds for six branches), so it was dropped.
/// The pool size never changes the result: the step has no parallel float
/// reductions.
pub fn run(world: &World, p: &ForecastParams, seed: u64) -> Forecast {
    let steps_per_sample = ((p.sample_myr * 1e6 / p.dt_yr).round() as usize).max(1);
    let samples = (p.horizon_myr / p.sample_myr).ceil() as usize;
    let before = world.life.reached.len();
    let runs: Vec<BranchRun> = (0..p.branches)
        .into_par_iter()
        .map(|b| {
            let mut w = world.clone();
            w.freeze_tree();
            // Branches are only measured, never drawn.
            let opts = StepOptions { coast: false, ..StepOptions::default() };
            w.reseed(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(b as u64 + 1));
            // Climate and life every `climate_every_steps` ticks; gyres
            // keep their share of climate updates.
            let s = &mut w.schedule;
            let (cl, life, gy) = (s.id("climate"), s.id("life"), s.id("gyres"));
            if let (Some(cl), Some(life), Some(gy)) = (cl, life, gy) {
                let per = s.cadence(gy) / s.cadence(cl).max(1);
                s.set_cadence(cl, p.climate_every_steps);
                s.set_cadence(life, p.climate_every_steps);
                s.set_cadence(gy, p.climate_every_steps * per.max(1));
            }
            w.timings = Timings::default();
            let mut out = Vec::with_capacity(samples + 1);
            out.push(w.probe());
            for _ in 0..samples {
                for _ in 0..steps_per_sample {
                    w.step_with(p.dt_yr, opts);
                }
                out.push(w.probe());
            }
            let reached = w.life.reached[before..].iter().map(|r| (r.milestone, r.time_myr)).collect();
            (out, reached, w.timings)
        })
        .collect();
    let mut f = Forecast { start_myr: world.time_yr / 1e6, ..Default::default() };
    for (out, reached, t) in runs {
        f.branches.push(out);
        f.milestones.push(reached);
        f.timings.push(t);
    }
    f
}

impl Forecast {
    /// Odds for each milestone some branch reached, likeliest first:
    /// "forests: 4 of 6 futures, in about 12 Myr".
    pub fn milestone_odds(&self) -> Vec<MilestoneOdds> {
        let n = self.milestones.len().max(1) as f64;
        let mut ids: Vec<u16> = self.milestones.iter().flatten().map(|m| m.0).collect();
        ids.sort_unstable();
        ids.dedup();
        let mut odds: Vec<MilestoneOdds> = ids
            .into_iter()
            .map(|id| {
                let mut waits: Vec<f64> = self
                    .milestones
                    .iter()
                    .filter_map(|b| b.iter().find(|m| m.0 == id).map(|m| m.1 - self.start_myr))
                    .collect();
                waits.sort_by(f64::total_cmp);
                MilestoneOdds { milestone: id, share: waits.len() as f64 / n, median_wait_myr: waits[waits.len() / 2] }
            })
            .collect();
        odds.sort_by(|a, b| b.share.total_cmp(&a.share).then(a.median_wait_myr.total_cmp(&b.median_wait_myr)));
        odds
    }

    /// Quantiles across branches at each sample: min, 25 %, median, 75 %, max.
    pub fn bands(&self, get: fn(&Probe) -> f64) -> Vec<(f64, [f64; 5])> {
        let n = self.branches.iter().map(|b| b.len()).min().unwrap_or(0);
        (0..n)
            .map(|i| {
                let mut v: Vec<f64> = self.branches.iter().map(|b| get(&b[i])).collect();
                v.sort_by(f64::total_cmp);
                let q = |f: f64| {
                    let x = f * (v.len() - 1) as f64;
                    let (lo, hi) = (x.floor() as usize, x.ceil() as usize);
                    v[lo] + (v[hi] - v[lo]) * (x - lo as f64)
                };
                (self.branches[0][i].time_myr, [q(0.0), q(0.25), q(0.5), q(0.75), q(1.0)])
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    /// Fewer branches are the first branches of the full ensemble, bit for
    /// bit; the count follows the pace.
    #[test]
    fn fewer_branches_are_a_prefix() {
        let mut w = World::new(5, 3, Params::default());
        for _ in 0..10 {
            w.step(1e5);
        }
        let p = ForecastParams { branches: 3, horizon_myr: 2.0, sample_myr: 1.0, ..Default::default() };
        let full = run(&w, &p, 9);
        let few = run(&w, &ForecastParams { branches: 2, ..p.clone() }, 9);
        for (a, b) in few.branches.iter().zip(&full.branches) {
            let bits = |v: &Vec<Probe>| v.iter().map(|x| (x.temp_c.to_bits(), x.co2_ppm.to_bits(), x.lineages.to_bits())).collect::<Vec<_>>();
            assert_eq!(bits(a), bits(b));
        }
        let d = ForecastParams::default();
        assert_eq!(d.branches_at(0.2, Some(0.7)), 6, "slow pace: all branches");
        assert_eq!(d.branches_at(4.0, Some(0.7)), 4, "fast pace: the fewest");
        assert_eq!(d.branches_at(1.5, Some(0.7)), 6);
        assert_eq!(d.branches_at(2.0, Some(0.7)), 4);
        assert_eq!(d.branches_at(4.0, None), 6, "no timing yet: all");
    }

    use super::*;
    use sim::Params;

    /// Branches start where the world is and spread apart; the real world
    /// is untouched.
    #[test]
    fn ensemble_branches_diverge() {
        let mut w = World::new(5, 5, Params::default());
        w.params.impacts.rate_per_myr = 2.0;
        for _ in 0..20 {
            w.step(1e5);
        }
        let before = w.time_yr;
        let f = run(&w, &ForecastParams { branches: 4, horizon_myr: 4.0, sample_myr: 1.0, ..Default::default() }, 42);
        assert_eq!(w.time_yr, before);
        assert_eq!(f.branches.len(), 4);
        assert!(f.branches.iter().all(|b| b.len() == 5));
        let first: Vec<f64> = f.branches.iter().map(|b| b[0].temp_c).collect();
        assert!(first.windows(2).all(|x| x[0] == x[1]), "branches start together");
        let last = f.bands(|p| p.lineages);
        let (_, q) = last.last().unwrap();
        assert!(q[4] > q[0], "branches never diverged");
        assert_eq!(f.milestones.len(), 4);
        for o in f.milestone_odds() {
            assert!(o.share > 0.0 && o.share <= 1.0 && o.median_wait_myr >= 0.0, "{o:?}");
            assert!(w.life.reached.iter().all(|r| r.milestone != o.milestone), "already reached: {o:?}");
        }
    }
}
