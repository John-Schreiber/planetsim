//! The seasons on the leaves: temperature amplitude and the timing and
//! strength of the precipitation's yearly cycle (band 0 §3.1,
//! microclimate spec §10).
//!
//! The climate is an annual mean. Its seasons are derived per leaf from
//! physics it already has, so they need no stored state:
//! - **Temperature amplitude** (half the range between the warmest and
//!   the coldest month): the solstice difference of daily-mean insolation
//!   at the leaf's latitude, absorbed (one minus the surface albedo), over
//!   the damping of a heat capacity forced once a year,
//!   `ΔQ (1 − α) / √(B² + (ω C)²)`, with `B` the longwave feedback
//!   (`olr_b`) and `C` a water depth's heat capacity: the ocean's mixed
//!   layer at sea, a thin effective layer on land. Inland the land's
//!   amplitude takes over with distance from the sea, e-folding over
//!   `continentality_km`.
//! - **Precipitation phase and seasonality**: the rain belts follow the
//!   sun. In each hemisphere's summer the ITCZ and the cells shift poleward
//!   by `season_shift_per_obliquity × obliquity`, in its winter as far
//!   equatorward, so a leaf's summer and winter rain factors are the
//!   belts read at those two positions. Seasonality is their normalised
//!   difference; the phase is 0 where summer is wetter (monsoon) and ½
//!   where winter is (Mediterranean). Rain is taken as one cosine through
//!   the year, peaking at the phase.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::f64::consts::PI;

use rayon::prelude::*;

use crate::dmath::DetMath;
use sim_space::Space;

use super::{ClimateParams, SECONDS_PER_YEAR, cell_boundaries, wind::rain_belts};

/// Volumetric heat capacity of water, J/(m³·K) (physical constant).
const WATER_HEAT_CAPACITY_J_M3_K: f64 = 4.18e6;

/// The seasons per leaf.
#[derive(Clone, Default, Debug)]
pub struct Seasons {
    /// Half the yearly range of monthly mean temperature, K.
    pub amplitude_k: Vec<f64>,
    /// Amplitude of the yearly precipitation cycle relative to the mean,
    /// 0 (even) … 1 (all in one season).
    pub precip_seasonality: Vec<f64>,
    /// When precipitation peaks, as a fraction of the year after the
    /// warmest month: 0 summer rain, ½ winter rain.
    pub precip_phase: Vec<f64>,
}

/// Daily-mean top-of-atmosphere insolation at latitude `lat` and solar
/// declination `dec` (radians), W/m².
fn daily_insolation(solar_constant: f64, lat: f64, dec: f64) -> f64 {
    let cos_h0 = -lat.tan_d() * dec.tan_d();
    let h0 = if cos_h0 >= 1.0 {
        0.0
    } else if cos_h0 <= -1.0 {
        PI
    } else {
        cos_h0.acos_d()
    };
    solar_constant / PI * (h0 * lat.sin_d() * dec.sin_d() + lat.cos_d() * dec.cos_d() * h0.sin_d())
}

/// Great-circle distance from each leaf to the nearest sea leaf (radians;
/// 0 at sea), over edge neighbours.
pub fn sea_distance(space: &Space, h: &[f64], sea: f64) -> Vec<f64> {
    let mut d = SeaDistance::default();
    d.get(space, h, sea).to_vec()
}

/// A leaf with no parent: sea, or not reached.
const NONE: u32 = u32::MAX;

/// [`sea_distance`] kept between climate runs and repaired where coasts
/// moved: only the leaves whose shortest path ran through a leaf that left
/// the sea, and those a new sea leaf brings closer, are searched again. The
/// shortest distances are unique, so the result equals a fresh search bit
/// for bit, whatever was cached before.
#[derive(Clone, Default, Debug)]
pub struct SeaDistance {
    sea_mask: Vec<bool>,
    /// Shortest distances (infinite: no sea).
    best: Vec<f64>,
    /// The neighbour each leaf's shortest path comes from.
    parent: Vec<u32>,
    /// `best`, with a world without sea as far as it can be.
    out: Vec<f64>,
}

impl SeaDistance {
    /// Distances to the sea for heights `h` against `sea`.
    pub fn get(&mut self, space: &Space, h: &[f64], sea: f64) -> &[f64] {
        let n = space.len();
        let mut heap = BinaryHeap::new();
        let (mut joined, mut left) = (Vec::new(), Vec::new());
        if self.sea_mask.len() != n {
            self.sea_mask = vec![false; n];
            self.best = vec![f64::INFINITY; n];
            self.parent = vec![NONE; n];
            self.out = vec![PI; n];
        }
        for (i, (&x, was)) in h.iter().zip(&mut self.sea_mask).enumerate() {
            let is = x <= sea;
            if is != *was {
                *was = is;
                if is { joined.push(i) } else { left.push(i) }
            }
        }
        if joined.is_empty() && left.is_empty() {
            return &self.out;
        }
        // New sea first, so it isn't taken for a child below.
        for &i in &joined {
            self.best[i] = 0.0;
            self.parent[i] = NONE;
            heap.push(Reverse((0u64, i as u32)));
        }
        // Forget every path through a leaf that left the sea.
        let mut lost = left;
        for &i in &lost {
            self.best[i] = f64::INFINITY;
        }
        let mut at = 0;
        while at < lost.len() {
            let i = lost[at];
            at += 1;
            for nb in space.neighbours(i) {
                let j = nb.leaf as usize;
                if self.parent[j] == i as u32 {
                    self.parent[j] = NONE;
                    self.best[j] = f64::INFINITY;
                    lost.push(j);
                }
            }
        }
        // Search into the forgotten area again from around it.
        for &i in &lost {
            self.parent[i] = NONE;
            for nb in space.neighbours(i) {
                let j = nb.leaf as usize;
                if self.best[j].is_finite() {
                    heap.push(Reverse((self.best[j].to_bits(), nb.leaf)));
                }
            }
        }
        // Non-negative floats order like their bit patterns.
        while let Some(Reverse((bits, i))) = heap.pop() {
            let di = f64::from_bits(bits);
            if di > self.best[i as usize] {
                continue;
            }
            for nb in space.neighbours(i as usize) {
                let j = nb.leaf as usize;
                let dj = di + nb.dist;
                if dj < self.best[j] {
                    self.best[j] = dj;
                    self.parent[j] = i;
                    heap.push(Reverse((dj.to_bits(), j as u32)));
                }
            }
        }
        for (o, &d) in self.out.iter_mut().zip(&self.best) {
            *o = if d.is_finite() { d } else { PI };
        }
        &self.out
    }
}

#[cfg(test)]
mod sea_distance_tests {
    use super::*;

    #[test]
    fn a_repaired_search_matches_a_fresh_one() {
        let space = crate::grid::uniform(5, 4);
        let mut h: Vec<f64> = space.samples().iter().map(|p| p[0] + 0.3 * p[1]).collect();
        let mut kept = SeaDistance::default();
        let mut x = 12345u64;
        for step in 0..200 {
            // Sea level wanders and single leaves flip; twice no sea at all.
            let sea = if step % 90 == 89 { -10.0 } else { 0.1 * ((step % 13) as f64 / 13.0) };
            for _ in 0..20 {
                x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let i = (x >> 33) as usize % h.len();
                h[i] = -h[i];
            }
            let fresh = sea_distance(&space, &h, sea);
            let repaired = kept.get(&space, &h, sea);
            assert!(fresh.iter().zip(repaired).all(|(a, b)| a.to_bits() == b.to_bits()), "differs at step {step}");
        }
    }
}

/// The seasons on `space`'s leaves, for surface heights `h` against sea
/// level `sea` and the ITCZ at `itcz_deg`.
pub fn seasons(p: &ClimateParams, space: &Space, h: &[f64], sea: f64, itcz_deg: f64, radius_m: f64) -> Seasons {
    seasons_with(p, space, sea_distance(space, h, sea).as_slice(), itcz_deg, radius_m)
}

/// [`seasons`] with the distances to the sea given (a [`SeaDistance`]).
pub fn seasons_with(p: &ClimateParams, space: &Space, dist: &[f64], itcz_deg: f64, radius_m: f64) -> Seasons {
    let n = space.len();
    let obliquity = p.obliquity_deg.to_radians();
    let omega = 2.0 * PI / SECONDS_PER_YEAR;
    let damping = |depth_m: f64| {
        let wc = omega * WATER_HEAT_CAPACITY_J_M3_K * depth_m.max(0.0);
        (p.olr_b * p.olr_b + wc * wc).sqrt().max(1e-9)
    };
    let (damp_land, damp_sea) = (damping(p.land_seasonal_depth_m), damping(p.ocean_mixed_layer_m));
    let reach_rad = (p.continentality_km * 1000.0 / radius_m).max(1e-12);
    let bounds = cell_boundaries(p);
    let shift = p.season_shift_per_obliquity * p.obliquity_deg;
    // Tabulate the latitude-only forcing and rain-belt terms at 0.25° spacing
    // (721 entries) so per-leaf evaluation avoids 15+ transcendental calls per
    // leaf while keeping exact per-leaf sea distance.
    const LAT_BINS: usize = 720;
    let mut lut_sea = [0.0f64; LAT_BINS + 1];
    let mut lut_land = [0.0f64; LAT_BINS + 1];
    let mut lut_seas = [0.0f64; LAT_BINS + 1];
    let mut lut_phase = [0.0f64; LAT_BINS + 1];
    for b in 0..=LAT_BINS {
        let lat_deg = -90.0 + 180.0 * (b as f64 / LAT_BINS as f64);
        let lat = lat_deg.to_radians();
        let forcing = 0.5
            * (daily_insolation(p.solar_constant, lat, obliquity) - daily_insolation(p.solar_constant, lat, -obliquity)).abs();
        lut_sea[b] = forcing * (1.0 - p.albedo_ocean) / damp_sea;
        lut_land[b] = forcing * (1.0 - p.albedo_land) / damp_land;
        let hemi = if lat_deg >= 0.0 { 1.0 } else { -1.0 };
        let summer = rain_belts(p, &bounds, (lat_deg - (itcz_deg + hemi * shift)).abs().min(90.0));
        let winter = rain_belts(p, &bounds, (lat_deg - (itcz_deg - hemi * shift)).abs().min(90.0));
        let x = (summer - winter) / (summer + winter).max(1e-12);
        lut_seas[b] = x.abs().min(1.0);
        lut_phase[b] = if x >= 0.0 { 0.0 } else { 0.5 };
    }
    let mut out = Seasons { amplitude_k: vec![0.0; n], precip_seasonality: vec![0.0; n], precip_phase: vec![0.0; n] };
    (out.amplitude_k.par_iter_mut(), out.precip_seasonality.par_iter_mut(), out.precip_phase.par_iter_mut())
        .into_par_iter()
        .enumerate()
        .for_each(|(i, (amp, seas, phase))| {
            let lat_deg = space.sample_pos(i)[2].clamp(-1.0, 1.0).asin_d().to_degrees();
            let pos = ((lat_deg + 90.0) * (LAT_BINS as f64 / 180.0)).clamp(0.0, LAT_BINS as f64);
            let b0 = (pos as usize).min(LAT_BINS - 1);
            let f = pos - b0 as f64;
            let a_sea = lut_sea[b0] + f * (lut_sea[b0 + 1] - lut_sea[b0]);
            let a_land = lut_land[b0] + f * (lut_land[b0 + 1] - lut_land[b0]);
            let maritime = (-dist[i] / reach_rad).exp_d();
            *amp = maritime * a_sea + (1.0 - maritime) * a_land;
            *seas = lut_seas[b0] + f * (lut_seas[b0 + 1] - lut_seas[b0]);
            *phase = if f < 0.5 { lut_phase[b0] } else { lut_phase[b0 + 1] };
        });
    out
}

/// Twelve monthly (temperature, precipitation) pairs of a leaf, month 0
/// the warmest: the annual means `t_c`, `p_m_yr` with the seasons'
/// amplitude, seasonality and phase. Precipitation is per year (the
/// month's rate); its twelve values average to `p_m_yr`.
pub fn months(t_c: f64, amplitude_k: f64, p_m_yr: f64, seasonality: f64, phase: f64) -> [(f64, f64); 12] {
    std::array::from_fn(|k| {
        let t = (k as f64 + 0.5) / 12.0;
        let temp = t_c + amplitude_k * (2.0 * PI * t).cos_d();
        let rain = p_m_yr * (1.0 + seasonality.clamp(0.0, 1.0) * (2.0 * PI * (t - phase)).cos_d());
        (temp, rain.max(0.0))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continents_swing_more_than_oceans_and_poles_more_than_the_equator() {
        let space = crate::grid::uniform(5, 1);
        let p = ClimateParams::default();
        // One hemisphere land, the other sea.
        let h: Vec<f64> = space.samples().iter().map(|q| if q[0] > 0.0 { 500.0 } else { -3000.0 }).collect();
        let s = seasons(&p, &space, &h, 0.0, 0.0, 6.371e6);
        let at = |lat: f64, land: bool| {
            let mut best = (f64::MAX, 0);
            for (i, q) in space.samples().iter().enumerate() {
                let want_x = if land { 1.0 } else { -1.0 };
                let target = [want_x * lat.to_radians().cos_d(), 0.0, lat.to_radians().sin_d()];
                let d = (q[0] - target[0]).powi(2) + (q[1] - target[1]).powi(2) + (q[2] - target[2]).powi(2);
                if d < best.0 {
                    best = (d, i);
                }
            }
            best.1
        };
        let (land60, sea60, land0) = (at(60.0, true), at(60.0, false), at(2.0, true));
        let a = &s.amplitude_k;
        assert!(a[land60] > 3.0 * a[sea60], "land {} sea {}", a[land60], a[sea60]);
        assert!(a[land60] > 3.0 * a[land0], "60° {} equator {}", a[land60], a[land0]);
        // Earth-like magnitudes: continental interiors swing ~15–35 K, the sea a few.
        assert!((10.0..40.0).contains(&a[land60]), "{}", a[land60]);
        assert!(a[sea60] < 8.0, "{}", a[sea60]);
    }

    #[test]
    fn mediterranean_winter_rain_and_monsoon_summer_rain() {
        let space = crate::grid::uniform(4, 1);
        let p = ClimateParams::default();
        let h = vec![100.0; space.len()];
        let s = seasons(&p, &space, &h, 0.0, 0.0, 6.371e6);
        let near = |lat: f64| {
            (0..space.len())
                .min_by(|&a, &b| {
                    let la = space.sample_pos(a)[2].asin_d().to_degrees();
                    let lb = space.sample_pos(b)[2].asin_d().to_degrees();
                    (la - lat).abs().total_cmp(&(lb - lat).abs())
                })
                .unwrap()
        };
        let (med, monsoon) = (near(36.0), near(12.0));
        assert_eq!(s.precip_phase[med], 0.5, "36° should rain in winter");
        assert_eq!(s.precip_phase[monsoon], 0.0, "12° should rain in summer");
        assert!(s.precip_seasonality[monsoon] > 0.2, "{}", s.precip_seasonality[monsoon]);
        let m = months(10.0, 8.0, 1.0, 0.5, 0.5);
        let mean: f64 = m.iter().map(|x| x.1).sum::<f64>() / 12.0;
        assert!((mean - 1.0).abs() < 1e-12);
        assert!(m[0].0 > m[6].0 && m[0].1 < m[6].1, "warm month dry, cold month wet");
    }

    #[test]
    fn sea_distance_grows_inland() {
        let space = crate::grid::uniform(4, 1);
        let h: Vec<f64> = space.samples().iter().map(|q| if q[2] > 0.0 { 100.0 } else { -100.0 }).collect();
        let d = sea_distance(&space, &h, 0.0);
        let pole = space.locate([0.0, 0.0, 1.0]);
        assert!(d[pole] > 1.2, "{}", d[pole]);
        assert!((0..space.len()).all(|i| (h[i] <= 0.0) == (d[i] == 0.0)));
    }
}
