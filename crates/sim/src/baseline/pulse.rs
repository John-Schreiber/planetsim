//! Temporal smoothness: how much the displayed fields change from one step
//! to the next, and at which periods. Today's loops run at different
//! cadences (gyres every 3rd climate update, coasts every 5th, plates every
//! `step_yr`), so the change series has spectral peaks at those periods.
//! The 0.2 pulse test (replan, "Measured, not eyeballed") fails on such
//! peaks; this module records the "before" and is the measure the test can
//! reuse.

use crate::dmath::DetMath;

/// The displayed fields at one step, per sample, plus global biomass.
pub struct Frame {
    pub temperature_c: Vec<f64>,
    pub vegetation: Vec<f64>,
    pub elevation_m: Vec<f64>,
    pub sea_level_m: f64,
    pub ice_temp_c: f64,
    pub biomass: f64,
}

/// Names of the change channels, in the order [`change`] returns them.
pub const CHANNELS: [&str; 6] = [
    // Mean |ΔT| over the planet, K.
    "temperature_k",
    // Share of the planet whose ice state flipped.
    "ice_share",
    // Mean |Δ vegetation cover| over the planet.
    "vegetation",
    // Share of the planet that changed between land and sea.
    "coast_share",
    // Mean |Δ height| over the planet, m.
    "relief_m",
    // |Δ biomass| relative to the previous biomass.
    "biomass_rel",
];

/// Step-to-step change of each channel (area-weighted over samples).
pub fn change(prev: &Frame, cur: &Frame, area: &[f64]) -> [f64; 6] {
    let total: f64 = area.iter().sum();
    let (mut dt, mut ice, mut veg, mut coast, mut relief) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (i, &a) in area.iter().enumerate() {
        dt += (cur.temperature_c[i] - prev.temperature_c[i]).abs() * a;
        if (cur.temperature_c[i] < cur.ice_temp_c) != (prev.temperature_c[i] < prev.ice_temp_c) {
            ice += a;
        }
        veg += (cur.vegetation[i] - prev.vegetation[i]).abs() * a;
        if (cur.elevation_m[i] > cur.sea_level_m) != (prev.elevation_m[i] > prev.sea_level_m) {
            coast += a;
        }
        relief += (cur.elevation_m[i] - prev.elevation_m[i]).abs() * a;
    }
    let bio = if prev.biomass > 0.0 { (cur.biomass - prev.biomass).abs() / prev.biomass } else { 0.0 };
    [dt / total, ice / total, veg / total, coast / total, relief / total, bio]
}

/// Power spectrum of `x` (mean removed): `|X_k|² / n` for `k = 0..=n/2`.
/// A plain DFT with a table of DetMath twiddles, so it is the same on every
/// machine.
pub fn power_spectrum(x: &[f64]) -> Vec<f64> {
    let n = x.len();
    if n == 0 {
        return Vec::new();
    }
    let mean = x.iter().sum::<f64>() / n as f64;
    let tw: Vec<(f64, f64)> = (0..n)
        .map(|j| {
            let a = std::f64::consts::TAU * j as f64 / n as f64;
            (a.cos_d(), a.sin_d())
        })
        .collect();
    (0..=n / 2)
        .map(|k| {
            let (mut re, mut im) = (0.0, 0.0);
            for (t, &v) in x.iter().enumerate() {
                let (c, s) = tw[(k * t) % n];
                re += (v - mean) * c;
                im -= (v - mean) * s;
            }
            (re * re + im * im) / n as f64
        })
        .collect()
}

/// Median power over the bins `k ≥ 1` (the background).
pub fn background(power: &[f64]) -> f64 {
    let mut p: Vec<f64> = power.iter().skip(1).copied().collect();
    if p.is_empty() {
        return 0.0;
    }
    p.sort_by(f64::total_cmp);
    p[p.len() / 2]
}

/// Power at `period` steps over the background. `n` is the series length.
pub fn peak_ratio(power: &[f64], n: usize, period: usize) -> f64 {
    let k = (n as f64 / period as f64).round() as usize;
    let bg = background(power);
    match power.get(k) {
        Some(&p) if bg > 0.0 => p / bg,
        Some(&p) if p > 0.0 => f64::INFINITY,
        _ => 0.0,
    }
}

/// The `count` strongest bins (k ≥ 1) as (period in steps, ratio to the
/// background), strongest first.
pub fn top_periods(power: &[f64], n: usize, count: usize) -> Vec<(f64, f64)> {
    let bg = background(power);
    let mut bins: Vec<(usize, f64)> = power.iter().copied().enumerate().skip(1).collect();
    bins.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    bins.iter()
        .take(count)
        .map(|&(k, p)| (n as f64 / k as f64, if bg > 0.0 { p / bg } else { 0.0 }))
        .collect()
}

/// Percentile of plain values (nearest rank). Empty gives 0.
pub fn percentile(x: &[f64], q: f64) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    let mut v = x.to_vec();
    v.sort_by(f64::total_cmp);
    let r = ((q * v.len() as f64).ceil() as usize).clamp(1, v.len());
    v[r - 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectrum_finds_a_period_three_beat() {
        let n = 600;
        let x: Vec<f64> = (0..n).map(|t| if t % 3 == 0 { 1.0 } else { 0.1 } + 0.01 * ((t * 7919) % 13) as f64).collect();
        let p = power_spectrum(&x);
        assert_eq!(p.len(), n / 2 + 1);
        assert!(peak_ratio(&p, n, 3) > 100.0);
        assert!(peak_ratio(&p, n, 10) < 10.0);
        assert_eq!(top_periods(&p, n, 1)[0].0, 3.0);
    }

    #[test]
    fn percentile_nearest_rank() {
        let x: Vec<f64> = (1..=100).map(f64::from).collect();
        assert_eq!(percentile(&x, 0.5), 50.0);
        assert_eq!(percentile(&x, 0.99), 99.0);
        assert_eq!(percentile(&x, 1.0), 100.0);
    }
}
