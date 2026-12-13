//! Baseline statistics: the numbers a rewritten world must match or beat
//! (replan step 0a, `docs/replan-human-scale.md`).
//!
//! The definitions here know nothing about the grid. They read plain
//! per-sample slices (value, area), a drainage description (each sample's
//! receiver and the distance to it) and per-region lineage densities. They
//! were written against the icosphere and now read `sim-space`'s leaves
//! unchanged (0c). Only [`world`] reads the [`World`](crate::World); it is
//! the one file to rewrite when the representation changes.
//!
//! The numbers and their tolerances are data: the fixture
//! (`crates/sim/tests/fixtures/baseline-0.1.toml`) is written by
//! `cargo ex baseline -- stats` and read by `tests/baseline.rs`. The
//! thresholds the definitions use (what counts as a river, a major basin, a
//! widespread lineage) and the tolerance rules are in
//! `crates/sim/tests/fixtures/baseline-defs.toml`.
//!
//! All reductions are serial, in sample order, so a statistic is the same
//! on every run and machine.

pub mod fixture;
pub mod pulse;
pub mod world;

use std::collections::BTreeMap;

/// Named statistics, `group.name` → value (for example
/// `hypsometry.land_fraction`).
pub type Stats = BTreeMap<String, f64>;

/// What the definitions need from the defs file.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct Defs {
    pub run: RunDefs,
    pub thresholds: Thresholds,
    pub pulse: PulseDefs,
    /// Which statistics are kept as series over the run (life over time).
    pub series: Vec<String>,
    /// Tolerance rules for world statistics, longest matching prefix wins.
    #[serde(rename = "rule")]
    pub rules: Vec<fixture::Rule>,
    /// Relative tolerance on performance numbers ("match or beat").
    pub perf_rel_tol: f64,
}

impl Defs {
    pub fn parse(text: &str) -> Result<Defs, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }
}

#[derive(Clone, Debug, serde::Deserialize)]
pub struct RunDefs {
    pub level: u32,
    pub seeds: Vec<u32>,
    /// Length of the run, Myr.
    pub myr: f64,
    /// Step length, years.
    pub dt_yr: f64,
    /// Series sample spacing, Myr.
    pub checkpoint_myr: f64,
}

#[derive(Clone, Debug, serde::Deserialize)]
pub struct Thresholds {
    /// Land above this height counts as high (Earth: ~11 % above 2 km).
    pub high_land_m: f64,
    /// A land sample carrying at least this discharge is on a river, m³/yr.
    pub river_min_discharge_m3_yr: f64,
    /// A drainage basin at least this large is major, km².
    pub major_basin_km2: f64,
    /// A river at least this long is long, km.
    pub long_river_km: f64,
    /// A lineage whose range covers at least this share of the planet's
    /// regions (by area) is widespread.
    pub widespread_share: f64,
}

#[derive(Clone, Debug, serde::Deserialize)]
pub struct PulseDefs {
    /// Age of the world the pulse and step-time series start from, Myr.
    pub world_myr: f64,
    /// Steps stepped before measuring.
    pub warmup_steps: usize,
    /// Steps measured (a multiple of every loop period, so each period
    /// falls on an exact frequency bin).
    pub steps: usize,
    /// Steps measured on a fresh world (step time only).
    pub fresh_steps: usize,
    /// Loop periods in steps whose spectral peaks are recorded: gyres
    /// (every 3rd climate update), coasts (every 5th), plates (step_yr / dt).
    pub loop_periods: Vec<usize>,
    /// How many of the strongest periods to list.
    pub top: usize,
}

/// Per-sample surface fields. Every slice has one entry per sample.
pub struct Surface<'a> {
    pub area_m2: &'a [f64],
    /// Height above the sea-level datum, m.
    pub elevation_m: &'a [f64],
    pub sea_level_m: f64,
    pub continental: &'a [bool],
    /// Crust age, Myr (read on oceanic samples).
    pub crust_age_myr: &'a [f64],
    /// Speed of the crust at the sample, m/yr.
    pub plate_speed_m_yr: &'a [f64],
    pub plates_active: usize,
    pub temperature_c: &'a [f64],
    /// Annual mean temperature below which a sample is ice-covered (the
    /// fixture's definition of `climate.ice_fraction`).
    pub ice_temp_c: f64,
    /// Glacier ice thickness per sample, m (empty: none), and the
    /// thickness that counts as covered: `climate.glacier_fraction`, the
    /// cryosphere's definition, recorded beside the old one (port plan
    /// decision 10).
    pub glacier_m: &'a [f64],
    pub glacier_cover_m: f64,
    pub precip_m_yr: &'a [f64],
    /// Vegetation cover, 0–1.
    pub vegetation: &'a [f64],
}

/// Single-flow drainage: each sample drains to one receiver. A sample that
/// drains nowhere (sea, or an inland sink) is its own receiver.
pub struct Drainage<'a> {
    pub receiver: &'a [u32],
    pub receiver_dist_m: &'a [f64],
    /// Water passing through each sample, m³/yr.
    pub discharge_m3_yr: &'a [f64],
}

/// Global stocks of the air.
pub struct Air {
    pub co2_ppm: f64,
    pub o2_bar: f64,
    pub ch4_ubar: f64,
}

/// Life on regions: region areas and each lineage's density per region.
pub struct Life<'a> {
    pub region_area: &'a [f64],
    /// Per lineage, density per region.
    pub density: Vec<&'a [f32]>,
    /// Density above which a lineage occupies a region.
    pub occupancy: f64,
    pub alive: usize,
    /// Lineages ever (nodes in the tree of life).
    pub ever: usize,
    pub biomass: f64,
    pub land_biomass: f64,
}

/// Area-weighted quantile of `(value, weight)` pairs: the smallest value at
/// which the cumulative weight reaches `q` of the total. Sorts in place.
/// Empty input gives 0.
pub fn weighted_quantile(pairs: &mut [(f64, f64)], q: f64) -> f64 {
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    sorted_quantile(pairs, q)
}

fn sorted_quantile(pairs: &[(f64, f64)], q: f64) -> f64 {
    let total: f64 = pairs.iter().map(|p| p.1).sum();
    let mut acc = 0.0;
    for &(v, a) in pairs {
        acc += a;
        if acc >= q * total {
            return v;
        }
    }
    pairs.last().map(|p| p.0).unwrap_or(0.0)
}

fn weighted_mean(pairs: &[(f64, f64)]) -> f64 {
    let total: f64 = pairs.iter().map(|p| p.1).sum();
    if total > 0.0 {
        pairs.iter().map(|p| p.0 * p.1).sum::<f64>() / total
    } else {
        0.0
    }
}

fn put(out: &mut Stats, name: &str, v: f64) {
    out.insert(name.to_string(), v);
}

/// Land fraction, land height percentiles, the share of land above
/// `high_land_m`, and the median ocean depth.
pub fn hypsometry(s: &Surface, t: &Thresholds, out: &mut Stats) {
    let sea = s.sea_level_m;
    let n = s.area_m2.len();
    let mut land: Vec<(f64, f64)> =
        (0..n).filter(|&i| s.elevation_m[i] > sea).map(|i| (s.elevation_m[i] - sea, s.area_m2[i])).collect();
    let mut ocean: Vec<(f64, f64)> =
        (0..n).filter(|&i| s.elevation_m[i] <= sea).map(|i| (sea - s.elevation_m[i], s.area_m2[i])).collect();
    land.sort_by(|a, b| a.0.total_cmp(&b.0));
    ocean.sort_by(|a, b| a.0.total_cmp(&b.0));
    let all: f64 = s.area_m2.iter().sum();
    let land_area: f64 = land.iter().map(|p| p.1).sum();
    let high: f64 = land.iter().filter(|p| p.0 > t.high_land_m).map(|p| p.1).sum();
    put(out, "hypsometry.land_fraction", land_area / all);
    put(out, "hypsometry.land_p50_m", sorted_quantile(&land, 0.5));
    put(out, "hypsometry.land_p90_m", sorted_quantile(&land, 0.9));
    put(out, "hypsometry.land_p99_m", sorted_quantile(&land, 0.99));
    put(out, "hypsometry.land_mean_m", weighted_mean(&land));
    put(out, "hypsometry.high_land_share", if land_area > 0.0 { high / land_area } else { 0.0 });
    put(out, "hypsometry.ocean_depth_p50_m", sorted_quantile(&ocean, 0.5));
}

/// Plate count and the area-weighted distribution of crust speed.
pub fn plates(s: &Surface, out: &mut Stats) {
    let mut v: Vec<(f64, f64)> =
        s.plate_speed_m_yr.iter().zip(s.area_m2).map(|(&v, &a)| (v * 100.0, a)).collect();
    put(out, "plates.active", s.plates_active as f64);
    put(out, "plates.speed_mean_cm_yr", weighted_mean(&v));
    put(out, "plates.speed_p50_cm_yr", weighted_quantile(&mut v, 0.5));
    put(out, "plates.speed_p90_cm_yr", sorted_quantile(&v, 0.9));
}

/// Ages of oceanic crust (area-weighted).
pub fn ocean_ages(s: &Surface, out: &mut Stats) {
    let mut v: Vec<(f64, f64)> = (0..s.area_m2.len())
        .filter(|&i| !s.continental[i])
        .map(|i| (s.crust_age_myr[i], s.area_m2[i]))
        .collect();
    put(out, "ocean.age_mean_myr", weighted_mean(&v));
    put(out, "ocean.age_p50_myr", weighted_quantile(&mut v, 0.5));
    put(out, "ocean.age_p90_myr", sorted_quantile(&v, 0.9));
    put(out, "ocean.age_max_myr", v.last().map(|p| p.0).unwrap_or(0.0));
}

/// Area-weighted climate means and the air's stocks.
pub fn climate(s: &Surface, air: &Air, out: &mut Stats) {
    let n = s.area_m2.len();
    let sea = s.sea_level_m;
    let all: f64 = s.area_m2.iter().sum();
    let temp: Vec<(f64, f64)> = (0..n).map(|i| (s.temperature_c[i], s.area_m2[i])).collect();
    let ice: f64 = (0..n).filter(|&i| s.temperature_c[i] < s.ice_temp_c).map(|i| s.area_m2[i]).sum();
    let land: Vec<usize> = (0..n).filter(|&i| s.elevation_m[i] > sea).collect();
    let precip: Vec<(f64, f64)> = land.iter().map(|&i| (s.precip_m_yr[i], s.area_m2[i])).collect();
    let veg: Vec<(f64, f64)> = land.iter().map(|&i| (s.vegetation[i], s.area_m2[i])).collect();
    put(out, "climate.temp_mean_c", weighted_mean(&temp));
    put(out, "climate.ice_fraction", ice / all);
    let glacier: f64 = (0..s.glacier_m.len()).filter(|&i| s.glacier_m[i] > s.glacier_cover_m).map(|i| s.area_m2[i]).sum();
    put(out, "climate.glacier_fraction", glacier / all);
    put(out, "climate.co2_ppm", air.co2_ppm);
    put(out, "climate.o2_bar", air.o2_bar);
    put(out, "climate.ch4_ubar", air.ch4_ubar);
    put(out, "climate.land_precip_m_yr", weighted_mean(&precip));
    put(out, "climate.land_vegetation", weighted_mean(&veg));
}

/// Continental crust's share of the surface.
pub fn crust(s: &Surface, out: &mut Stats) {
    let all: f64 = s.area_m2.iter().sum();
    let cont: f64 = (0..s.area_m2.len()).filter(|&i| s.continental[i]).map(|i| s.area_m2[i]).sum();
    put(out, "crust.continental_share", cont / all);
}

/// Each sample's terminal (the sink its water ends in) and its distance
/// along the flow path to that sink, m. Follows receivers with path
/// compression, so it needs no topological order.
pub fn trace_to_sinks(d: &Drainage, is_land: &[bool]) -> (Vec<u32>, Vec<f64>) {
    let n = d.receiver.len();
    const UNKNOWN: u32 = u32::MAX;
    let mut sink = vec![UNKNOWN; n];
    let mut dist = vec![0.0; n];
    let mut path: Vec<usize> = Vec::new();
    for start in 0..n {
        if sink[start] != UNKNOWN {
            continue;
        }
        let mut i = start;
        // Walk down until a known sample or a sink. Water leaves the land
        // at the first sea sample, so a sea sample ends the path.
        loop {
            if sink[i] != UNKNOWN {
                break;
            }
            let r = d.receiver[i] as usize;
            if !is_land[i] || r == i {
                sink[i] = i as u32;
                dist[i] = 0.0;
                break;
            }
            path.push(i);
            if path.len() > n {
                // A receiver cycle: treat the sample as its own sink.
                sink[i] = i as u32;
                break;
            }
            i = r;
        }
        while let Some(j) = path.pop() {
            if sink[j] != UNKNOWN {
                continue;
            }
            let r = d.receiver[j] as usize;
            sink[j] = sink[r];
            dist[j] = d.receiver_dist_m[j] + dist[r];
        }
    }
    (sink, dist)
}

/// Rivers and basins. A basin is the land draining to one sink (a sea
/// sample or an inland sink). A river is the land carrying at least
/// `river_min_discharge_m3_yr`; a basin's river length is the longest flow
/// path from one of its river samples to its sink.
pub fn rivers(s: &Surface, d: &Drainage, t: &Thresholds, out: &mut Stats) {
    let n = s.area_m2.len();
    let sea = s.sea_level_m;
    let is_land: Vec<bool> = (0..n).map(|i| s.elevation_m[i] > sea).collect();
    let (sink, dist) = trace_to_sinks(d, &is_land);
    // Per sink: drainage area and longest river path. BTreeMap keeps the
    // order fixed.
    let mut basin_area: BTreeMap<u32, f64> = BTreeMap::new();
    let mut river_len: BTreeMap<u32, f64> = BTreeMap::new();
    let mut land_area = 0.0;
    let mut inland = 0.0;
    for i in 0..n {
        if !is_land[i] {
            continue;
        }
        land_area += s.area_m2[i];
        let k = sink[i];
        *basin_area.entry(k).or_insert(0.0) += s.area_m2[i];
        if is_land[k as usize] {
            inland += s.area_m2[i];
        }
        if d.discharge_m3_yr[i] >= t.river_min_discharge_m3_yr {
            let e = river_len.entry(k).or_insert(0.0);
            *e = e.max(dist[i]);
        }
    }
    let major_m2 = t.major_basin_km2 * 1e6;
    let major = basin_area.values().filter(|&&a| a >= major_m2).count();
    let largest = basin_area.values().fold(0.0f64, |m, &a| m.max(a));
    let mut lens: Vec<(f64, f64)> = river_len.values().map(|&l| (l / 1000.0, 1.0)).collect();
    let long = lens.iter().filter(|p| p.0 >= t.long_river_km).count();
    put(out, "rivers.count", lens.len() as f64);
    put(out, "rivers.long_count", long as f64);
    put(out, "rivers.length_p50_km", weighted_quantile(&mut lens, 0.5));
    put(out, "rivers.length_p90_km", sorted_quantile(&lens, 0.9));
    put(out, "rivers.length_max_km", lens.last().map(|p| p.0).unwrap_or(0.0));
    put(out, "basins.major_count", major as f64);
    put(out, "basins.largest_share", if land_area > 0.0 { largest / land_area } else { 0.0 });
    put(out, "basins.inland_share", if land_area > 0.0 { inland / land_area } else { 0.0 });
}

/// Life: lineage counts, biomass, and how widespread lineages are (the
/// share of the planet's region area each one occupies).
pub fn life(l: &Life, t: &Thresholds, out: &mut Stats) {
    let total: f64 = l.region_area.iter().sum();
    let mut ranges: Vec<(f64, f64)> = l
        .density
        .iter()
        .map(|pop| {
            let a: f64 = pop
                .iter()
                .zip(l.region_area)
                .filter(|&(&p, _)| p as f64 > l.occupancy)
                .map(|(_, &a)| a)
                .sum();
            (if total > 0.0 { a / total } else { 0.0 }, 1.0)
        })
        .collect();
    let widespread = ranges.iter().filter(|r| r.0 >= t.widespread_share).count();
    let count = ranges.len();
    put(out, "life.lineages", count as f64);
    put(out, "life.alive", l.alive as f64);
    put(out, "life.ever", l.ever as f64);
    put(out, "life.biomass", l.biomass);
    put(out, "life.land_biomass", l.land_biomass);
    put(out, "life.range_mean", weighted_mean(&ranges));
    put(out, "life.range_p50", weighted_quantile(&mut ranges, 0.5));
    put(out, "life.range_p90", sorted_quantile(&ranges, 0.9));
    put(out, "life.range_max", ranges.last().map(|p| p.0).unwrap_or(0.0));
    put(out, "life.widespread_share", if count > 0 { widespread as f64 / count as f64 } else { 0.0 });
}

/// Every statistic.
pub fn all(s: &Surface, d: &Drainage, air: &Air, l: &Life, t: &Thresholds) -> Stats {
    let mut out = Stats::new();
    hypsometry(s, t, &mut out);
    plates(s, &mut out);
    ocean_ages(s, &mut out);
    climate(s, air, &mut out);
    crust(s, &mut out);
    rivers(s, d, t, &mut out);
    life(l, t, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantile_is_area_weighted() {
        let mut v = vec![(3.0, 1.0), (1.0, 1.0), (2.0, 8.0)];
        assert_eq!(weighted_quantile(&mut v, 0.05), 1.0);
        assert_eq!(weighted_quantile(&mut v, 0.5), 2.0);
        assert_eq!(weighted_quantile(&mut v, 0.95), 3.0);
        assert_eq!(weighted_quantile(&mut [], 0.5), 0.0);
    }

    /// A line of land samples draining to the sea at one end, and an inland
    /// sink beside it.
    #[test]
    fn rivers_and_basins_on_a_hand_built_drainage() {
        // 0 = sea; 1..=4 drain 4 → 3 → 2 → 1 → 0; 5 is an inland sink fed by 6.
        let receiver = [0, 0, 1, 2, 3, 5, 5];
        let dist = [0.0, 100e3, 100e3, 100e3, 100e3, 0.0, 50e3];
        let discharge = [0.0, 40.0, 30.0, 20.0, 10.0, 5.0, 1.0];
        let elevation = [-100.0, 10.0, 20.0, 30.0, 40.0, 5.0, 50.0];
        let area = [1e12; 7];
        let zeros = [0.0; 7];
        let s = Surface {
            area_m2: &area,
            elevation_m: &elevation,
            sea_level_m: 0.0,
            continental: &[false; 7],
            crust_age_myr: &zeros,
            plate_speed_m_yr: &zeros,
            plates_active: 1,
            temperature_c: &zeros,
            ice_temp_c: -10.0,
            glacier_m: &[],
            glacier_cover_m: 1.0,
            precip_m_yr: &zeros,
            vegetation: &zeros,
        };
        let d = Drainage { receiver: &receiver, receiver_dist_m: &dist, discharge_m3_yr: &discharge };
        let t = Thresholds {
            high_land_m: 2000.0,
            river_min_discharge_m3_yr: 15.0,
            major_basin_km2: 3e6,
            long_river_km: 250.0,
            widespread_share: 0.5,
        };
        let mut out = Stats::new();
        rivers(&s, &d, &t, &mut out);
        // River samples 1, 2, 3 (≥ 15); the longest path from 3 is 300 km.
        assert_eq!(out["rivers.count"], 1.0);
        assert_eq!(out["rivers.length_max_km"], 300.0);
        assert_eq!(out["rivers.long_count"], 1.0);
        // Basins: the sea sink (4 samples, 4e6 km²) and the inland one (2).
        assert_eq!(out["basins.major_count"], 1.0);
        assert!((out["basins.inland_share"] - 2.0 / 6.0).abs() < 1e-12);
        assert!((out["basins.largest_share"] - 4.0 / 6.0).abs() < 1e-12);
    }

    #[test]
    fn ranges_are_shares_of_region_area() {
        let area = [1.0, 1.0, 2.0];
        let a = [0.5f32, 0.0, 0.5];
        let b = [0.0f32, 0.5, 0.0];
        let l = Life {
            region_area: &area,
            density: vec![&a, &b],
            occupancy: 1e-3,
            alive: 2,
            ever: 3,
            biomass: 1.0,
            land_biomass: 0.5,
        };
        let t = Thresholds {
            high_land_m: 2000.0,
            river_min_discharge_m3_yr: 1.0,
            major_basin_km2: 1.0,
            long_river_km: 1.0,
            widespread_share: 0.5,
        };
        let mut out = Stats::new();
        life(&l, &t, &mut out);
        assert_eq!(out["life.range_max"], 0.75);
        assert_eq!(out["life.range_p50"], 0.25);
        assert_eq!(out["life.widespread_share"], 0.5);
    }
}
