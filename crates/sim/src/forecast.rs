//! Free ensemble forecasts.
//!
//! A forecast clones the planet and runs several branches forward, each with
//! its own hidden seed (impacts, mutations, innovations, speciation). The
//! branches never see the real timeline's seed, so the real future is not in
//! the ensemble: forecasts show where the planet is heading and how sure that
//! is, never what will actually happen. Branches can find innovations the
//! real world never does; only their footprint (a split in the fan) shows.

use rayon::prelude::*;

use crate::world::World;

/// One sample of the planet's vital signs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Probe {
    pub time_myr: f64,
    pub temp_c: f64,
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

#[derive(Clone, Debug)]
pub struct ForecastParams {
    pub branches: usize,
    pub horizon_myr: f64,
    /// Sample spacing, Myr.
    pub sample_myr: f64,
    /// Simulation step, years.
    pub dt_yr: f64,
    /// Steps between climate and life updates in the branches. Coarser than
    /// the live planet's: a forecast is an ensemble of guesses, and updating
    /// life every step would make each one several times slower.
    pub climate_every_steps: u32,
}

impl Default for ForecastParams {
    fn default() -> Self {
        ForecastParams { branches: 6, horizon_myr: 20.0, sample_myr: 0.5, dt_yr: 1e5, climate_every_steps: 5 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Forecast {
    /// When the branches split from the real timeline.
    pub start_myr: f64,
    /// Samples per branch, starting at `start_myr`.
    pub branches: Vec<Vec<Probe>>,
}

impl World {
    pub fn probe(&self) -> Probe {
        let c = &self.params.climate;
        let s = self.stats();
        Probe {
            time_myr: self.time_yr / 1e6,
            temp_c: self.climate.global_mean_c,
            co2_ppm: c.co2_ppm,
            o2_bar: c.o2_bar,
            sea_level_m: s.sea_level_m,
            land_fraction: s.land_fraction,
            biomass: self.life.totals.biomass,
            lineages: self.life.totals.alive as f64,
        }
    }
}

/// Run the ensemble from `world`. `seed` only picks the branches' seeds; it
/// must not come from the world's own random stream.
pub fn run(world: &World, p: &ForecastParams, seed: u64) -> Forecast {
    let steps_per_sample = ((p.sample_myr * 1e6 / p.dt_yr).round() as usize).max(1);
    let samples = (p.horizon_myr / p.sample_myr).ceil() as usize;
    let branches = (0..p.branches)
        .into_par_iter()
        .map(|b| {
            let mut w = world.clone();
            w.reseed(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(b as u64 + 1));
            w.params.climate_every_steps = p.climate_every_steps;
            let mut out = Vec::with_capacity(samples + 1);
            out.push(w.probe());
            for _ in 0..samples {
                for _ in 0..steps_per_sample {
                    w.step(p.dt_yr);
                }
                out.push(w.probe());
            }
            out
        })
        .collect();
    Forecast { start_myr: world.time_yr / 1e6, branches }
}

impl Forecast {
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
    use super::*;
    use crate::Params;

    /// Branches start where the world is and spread apart; the real world
    /// is untouched.
    #[test]
    fn ensemble_branches_diverge() {
        let mut w = World::new(4, 5, Params::default());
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
    }
}
