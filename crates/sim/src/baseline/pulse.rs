//! Temporal smoothness and the sim-side pulse test (`docs/pace-spec.md` §5;
//! `docs/port-plan-0d0e.md` §3.4).
//!
//! Thresholds live in `crates/sim/data/pulse.toml` (one source of truth shared
//! by `sim` and `app`, loaded via [`PulseConfig`]). Loop periods are derived
//! from `schedule.toml` (and `refinement.toml`) via [`loop_periods`].

use std::ops::Range;

use sim_core::data::{DataError, DataFile, Roots, core_layer_in};
use sim_space::{Key, ScheduleConfig, Space};

use crate::dmath::DetMath;

/// Pulse-test thresholds from `crates/sim/data/pulse.toml` (shared by `sim` and `app`).
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PulseConfig {
    pub field_peak_ratio_max: f64,
    pub cost_peak_ratio_max: f64,
    pub cost_spread_max: f64,
    pub seam_ratio_max: f64,
    pub welch_segment_periods: f64,
    pub band_hz: [f64; 2],
    pub frame_peak_ratio_max: f64,
    pub welch_segment_s: f64,
    pub run_s: f64,
    pub probe_leaves: usize,
    pub clock_cv_max: f64,
    pub frame_spread_max: f64,
    pub pop_ratio: f64,
    pub pop_floor: f64,
    pub hitch_ratio: f64,
    pub holds_max: usize,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPulseFile {
    format: u32,
    pulse: PulseConfig,
}

impl PulseConfig {
    /// The core `pulse.toml` data file.
    pub fn file() -> DataFile {
        sim_core::data_file!("pulse.toml")
    }

    /// Parse and validate a `pulse.toml` text.
    pub fn parse(text: &str) -> Result<PulseConfig, String> {
        let f: RawPulseFile = toml::from_str(text).map_err(|e| e.to_string())?;
        if f.format != 1 {
            return Err(format!("unknown format {}", f.format));
        }
        let p = &f.pulse;
        if !(p.field_peak_ratio_max > 0.0 && p.cost_peak_ratio_max > 0.0 && p.cost_spread_max >= 1.0 && p.seam_ratio_max >= 1.0) {
            return Err("pulse sim thresholds must be positive (spread/seam >= 1)".into());
        }
        if p.welch_segment_periods < 1.0 || !p.welch_segment_periods.is_finite() {
            return Err("welch_segment_periods must be >= 1".into());
        }
        if !(p.band_hz[0] > 0.0 && p.band_hz[1] > p.band_hz[0]) {
            return Err("band_hz must be [lo, hi] with 0 < lo < hi".into());
        }
        Ok(f.pulse)
    }

    /// Load `pulse.toml` (embedded, or dev override).
    pub fn load() -> Result<PulseConfig, DataError> {
        PulseConfig::load_in(sim_core::data::roots())
    }

    /// [`load`](Self::load) under explicit roots (used by `planetsim-check`).
    pub fn load_in(roots: &Roots) -> Result<PulseConfig, DataError> {
        let file = Self::file();
        let layer = core_layer_in(roots, &file)?;
        PulseConfig::parse(&layer.text).map_err(|m| DataError::new(file.name, layer.source.clone(), m))
    }
}

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

fn lcm(a: usize, b: usize) -> usize {
    if a == 0 || b == 0 { 0 } else { (a / gcd(a, b)).saturating_mul(b) }
}

/// Derive all loop periods (in base ticks) from `schedule.toml` (each Rust
/// process cadence > 1 and pairwise LCMs up to `max_period`, plus optional
/// refinement `step_every`). Replaces the hand-synced list in
/// `baseline-defs.toml`.
pub fn loop_periods(cfg: &ScheduleConfig, step_every: Option<u32>, max_period: usize) -> Vec<usize> {
    let mut base: Vec<usize> = cfg
        .processes()
        .filter_map(|id| {
            let s = cfg.spec(&id.name)?;
            if s.runs == sim_space::schedule::Runs::Rust && s.cadence > 1 {
                Some(s.cadence as usize)
            } else {
                None
            }
        })
        .collect();
    if let Some(se) = step_every
        && se > 1
    {
        base.push(se as usize);
    }
    base.sort_unstable();
    base.dedup();
    let mut all = base.clone();
    for i in 0..base.len() {
        for j in (i + 1)..base.len() {
            let l = lcm(base[i], base[j]);
            if l > 1 && l <= max_period {
                all.push(l);
            }
        }
    }
    all.sort_unstable();
    all.dedup();
    all
}

/// The displayed fields at one step, per sample, plus global biomass.
pub struct Frame {
    pub keys: Vec<Key>,
    pub area_m2: Vec<f64>,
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

/// Step-to-step change of each channel (area-weighted over samples). Handles
/// adaptive refinement passes between `prev` and `cur` via a Morton-order
/// containment walk.
pub fn change(prev: &Frame, cur: &Frame, area: &[f64]) -> [f64; 6] {
    let (mut dt, mut ice, mut veg, mut coast, mut relief, mut total) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let mut accum = |i: usize, j: usize, a: f64| {
        total += a;
        dt += (cur.temperature_c[j] - prev.temperature_c[i]).abs() * a;
        if (cur.temperature_c[j] < cur.ice_temp_c) != (prev.temperature_c[i] < prev.ice_temp_c) {
            ice += a;
        }
        veg += (cur.vegetation[j] - prev.vegetation[i]).abs() * a;
        if (cur.elevation_m[j] > cur.sea_level_m) != (prev.elevation_m[i] > prev.sea_level_m) {
            coast += a;
        }
        relief += (cur.elevation_m[j] - prev.elevation_m[i]).abs() * a;
    };
    if prev.keys == cur.keys && area.len() == cur.temperature_c.len() {
        for (i, &a) in area.iter().enumerate() {
            accum(i, i, a);
        }
    } else {
        // Two-pointer Morton containment walk across a tree change.
        let (mut i, mut j) = (0usize, 0usize);
        while i < prev.keys.len() && j < cur.keys.len() {
            let (pk, ck) = (prev.keys[i], cur.keys[j]);
            if pk == ck {
                accum(i, j, cur.area_m2[j]);
                i += 1;
                j += 1;
            } else if pk.contains(ck) {
                accum(i, j, cur.area_m2[j]);
                j += 1;
                if j >= cur.keys.len() || !pk.contains(cur.keys[j]) {
                    i += 1;
                }
            } else if ck.contains(pk) {
                accum(i, j, prev.area_m2[i]);
                i += 1;
                if i >= prev.keys.len() || !ck.contains(prev.keys[i]) {
                    j += 1;
                }
            } else if pk < ck {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    let total = total.max(1e-30);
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

/// Welch power spectral density estimate of `x` with linear detrending per
/// segment, Hann window, and 50 % segment overlap (`docs/pace-spec.md` §5).
/// Returns `seg_len / 2 + 1` bins. Deterministic: uses [`DetMath`] twiddles.
pub fn welch_spectrum(x: &[f64], seg_len: usize) -> Vec<f64> {
    let n = x.len();
    if n < 2 {
        return Vec::new();
    }
    let l = seg_len.clamp(4, n);
    let hop = (l / 2).max(1);
    let win: Vec<f64> = (0..l)
        .map(|t| 0.5 * (1.0 - (std::f64::consts::TAU * t as f64 / l as f64).cos_d()))
        .collect();
    let win_pow: f64 = win.iter().map(|w| w * w).sum::<f64>().max(1e-30);
    let tw: Vec<(f64, f64)> = (0..l)
        .map(|j| {
            let a = std::f64::consts::TAU * j as f64 / l as f64;
            (a.cos_d(), a.sin_d())
        })
        .collect();
    let t_mean = 0.5 * (l - 1) as f64;
    let t_var: f64 = (0..l).map(|t| (t as f64 - t_mean).powi(2)).sum::<f64>().max(1e-30);
    let nbins = l / 2 + 1;
    let mut acc = vec![0.0; nbins];
    let mut segs = 0usize;
    let mut start = 0usize;
    while start + l <= n {
        let seg = &x[start..start + l];
        let mean = seg.iter().sum::<f64>() / l as f64;
        let slope = seg
            .iter()
            .enumerate()
            .map(|(t, &v)| (t as f64 - t_mean) * (v - mean))
            .sum::<f64>()
            / t_var;
        for (k, slot) in acc.iter_mut().enumerate() {
            let (mut re, mut im) = (0.0, 0.0);
            for (t, &v) in seg.iter().enumerate() {
                let y = (v - mean - slope * (t as f64 - t_mean)) * win[t];
                let (c, s) = tw[(k * t) % l];
                re += y * c;
                im -= y * s;
            }
            *slot += (re * re + im * im) / win_pow;
        }
        segs += 1;
        start += hop;
    }
    if segs > 0 {
        for slot in &mut acc {
            *slot /= segs as f64;
        }
    }
    acc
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

/// Power at `period` steps over the background. `n` is the series (or Welch
/// segment) length.
pub fn peak_ratio(power: &[f64], n: usize, period: usize) -> f64 {
    if period == 0 || n == 0 {
        return 0.0;
    }
    let k = (n as f64 / period as f64).round() as usize;
    let bg = background(power);
    match power.get(k) {
        Some(&p) if bg > 0.0 => p / bg,
        Some(&p) if p > 0.0 => f64::INFINITY,
        _ => 0.0,
    }
}

/// Local continuum background around bin `k`: median of flanking bins
/// `[k-5..=k-2]` and `[k+2..=k+5]` (skipping `k` and its Hann-window lobes
/// `k ± 1`), so a smooth red-noise slope (`1/f` climate/vegetation drift) is
/// tracked without being contaminated by a narrowband periodic beat at `k`.
fn local_background(power: &[f64], k: usize) -> f64 {
    let max_k = power.len().saturating_sub(1);
    let mut flank = Vec::with_capacity(8);
    let lo = k.saturating_sub(5).max(1);
    let hi = (k + 5).min(max_k);
    for (j, &p) in power.iter().enumerate().take(hi + 1).skip(lo) {
        if j.abs_diff(k) >= 2 {
            flank.push(p);
        }
    }
    if flank.is_empty() {
        return background(power);
    }
    flank.sort_by(f64::total_cmp);
    flank[flank.len() / 2]
}

/// Maximum narrowband peak ratio over the fundamental `k = round(seg_len / period)`
/// and its harmonics `2k, 3k, ...` up to Nyquist (`seg_len / 2`), normalized
/// against `max(global_median, local_background(k))`.
pub fn harmonic_peak_ratio(power: &[f64], seg_len: usize, period: usize) -> f64 {
    if period == 0 || seg_len == 0 || power.len() <= 1 {
        return 0.0;
    }
    let global_bg = background(power);
    if global_bg <= 0.0 {
        return 0.0;
    }
    let max_k = power.len() - 1;
    let mut best = 0.0f64;
    let mut h = 1usize;
    loop {
        let k = (h as f64 * seg_len as f64 / period as f64).round() as usize;
        if k > max_k {
            break;
        }
        if k >= 1 {
            let bg = global_bg.max(local_background(power, k));
            best = best.max(power[k] / bg);
        }
        h += 1;
    }
    best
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

/// Seam ratio across stagger chunk boundaries: mean `|delta[i] - delta[j]|` on
/// faces `(i, j)` crossing a chunk boundary divided by mean on faces within a
/// chunk (`docs/pace-spec.md` §5.1). Returns `1.0` when `chunks.len() <= 1` or
/// there is no interior change.
pub fn seam_ratio(space: &Space, delta: &[f64], chunks: &[Range<usize>]) -> f64 {
    if chunks.len() <= 1 || delta.len() != space.len() {
        return 1.0;
    }
    let n = space.len();
    let mut owner = vec![u16::MAX; n];
    for (c, r) in chunks.iter().enumerate() {
        let end = r.end.min(n);
        for slot in &mut owner[r.start.min(end)..end] {
            *slot = c as u16;
        }
    }
    let (mut cross_sum, mut cross_n) = (0.0, 0u64);
    let (mut inner_sum, mut inner_n) = (0.0, 0u64);
    for i in 0..n {
        let ci = owner[i];
        if ci == u16::MAX {
            continue;
        }
        let di = delta[i];
        for nb in space.neighbours(i) {
            let j = nb.leaf as usize;
            if j <= i {
                continue;
            }
            let cj = owner[j];
            if cj == u16::MAX {
                continue;
            }
            let dj = delta[j];
            if di == 0.0 && dj == 0.0 {
                continue;
            }
            let diff = (di - dj).abs();
            if ci != cj {
                cross_sum += diff;
                cross_n += 1;
            } else {
                inner_sum += diff;
                inner_n += 1;
            }
        }
    }
    if cross_n == 0 || inner_n == 0 || inner_sum <= 1e-30 {
        return 1.0;
    }
    (cross_sum / cross_n as f64) / (inner_sum / inner_n as f64)
}

/// Result of evaluating a [`super::world::PulseRun`] against [`PulseConfig`].
#[derive(Clone, Debug)]
pub struct PulseReport {
    pub seg_len: usize,
    pub periods: Vec<usize>,
    /// Per change channel: `(name, worst_period, max_welch_ratio)`.
    pub field_peaks: Vec<(String, usize, f64)>,
    /// Step-cost Welch peak: `(worst_period, max_welch_ratio)`.
    pub cost_peak: (usize, f64),
    pub step_median_ms: f64,
    pub step_p99_ms: f64,
    pub cost_spread: f64,
    pub mean_seam_ratio: f64,
    pub failures: Vec<String>,
}

impl PulseReport {
    pub fn passed(&self) -> bool {
        self.failures.is_empty()
    }
}

/// Evaluate a [`super::world::PulseRun`] against `cfg` (`pulse.toml`) at the
/// given `periods` (derived from `schedule.toml`).
pub fn evaluate(run: &super::world::PulseRun, cfg: &PulseConfig, periods: &[usize]) -> PulseReport {
    let n = run.step_ms.len();
    // Size Welch segments to at least `welch_segment_periods` × longest base
    // cadence while ensuring >= 10 overlapping segments (pace-spec §5).
    let max_seg_for_10 = (2 * n / 11).max(4);
    let longest = periods.iter().copied().max().unwrap_or(10);
    let wanted = (cfg.welch_segment_periods * longest as f64).round() as usize;
    let seg_len = wanted.min(max_seg_for_10).clamp(4, n);
    let active_periods: Vec<usize> = periods.iter().copied().filter(|&p| p >= 2 && p * 2 <= seg_len).collect();

    let mut failures = Vec::new();
    let mut field_peaks = Vec::with_capacity(CHANNELS.len());
    for (c, &name) in CHANNELS.iter().enumerate() {
        let series: Vec<f64> = run.changes.iter().map(|x| x[c]).collect();
        let psd = welch_spectrum(&series, seg_len);
        let (mut worst_p, mut worst_r) = (0usize, 0.0f64);
        for &p in &active_periods {
            let r = harmonic_peak_ratio(&psd, seg_len, p);
            if r > worst_r {
                worst_r = r;
                worst_p = p;
            }
        }
        if worst_r > cfg.field_peak_ratio_max {
            failures.push(format!(
                "field {name}: Welch peak ratio {worst_r:.2} at period {worst_p} > max {:.2}",
                cfg.field_peak_ratio_max
            ));
        }
        field_peaks.push((name.to_string(), worst_p, worst_r));
    }

    let cost_psd = welch_spectrum(&run.step_ms, seg_len);
    let (mut cost_p, mut cost_r) = (0usize, 0.0f64);
    for &p in &active_periods {
        let r = harmonic_peak_ratio(&cost_psd, seg_len, p);
        if r > cost_r {
            cost_r = r;
            cost_p = p;
        }
    }
    if cost_r > cfg.cost_peak_ratio_max {
        failures.push(format!(
            "step_ms: Welch peak ratio {cost_r:.2} at period {cost_p} > max {:.2}",
            cfg.cost_peak_ratio_max
        ));
    }

    let step_median_ms = percentile(&run.step_ms, 0.5);
    let step_p99_ms = percentile(&run.step_ms, 0.99);
    let cost_spread = if step_median_ms > 0.0 { step_p99_ms / step_median_ms } else { 0.0 };
    if cost_spread > cfg.cost_spread_max {
        failures.push(format!("step_ms: p99/median {cost_spread:.2} ({step_p99_ms:.1}/{step_median_ms:.1} ms) > max {:.2}", cfg.cost_spread_max));
    }

    let mean_seam_ratio = if run.seam_ratios.is_empty() {
        1.0
    } else {
        run.seam_ratios.iter().sum::<f64>() / run.seam_ratios.len() as f64
    };
    if mean_seam_ratio > cfg.seam_ratio_max {
        failures.push(format!("stagger seam ratio {mean_seam_ratio:.2} > max {:.2}", cfg.seam_ratio_max));
    }

    PulseReport {
        seg_len,
        periods: active_periods,
        field_peaks,
        cost_peak: (cost_p, cost_r),
        step_median_ms,
        step_p99_ms,
        cost_spread,
        mean_seam_ratio,
        failures,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulse_toml_loads_and_validates() {
        let cfg = PulseConfig::load().expect("pulse.toml loads");
        assert_eq!(cfg.field_peak_ratio_max, 6.0);
        assert_eq!(cfg.cost_peak_ratio_max, 6.0);
        assert_eq!(cfg.cost_spread_max, 1.5);
        assert_eq!(cfg.seam_ratio_max, 1.5);
    }

    #[test]
    fn loop_periods_derived_from_schedule() {
        let periods = loop_periods(crate::schedule::config(), Some(crate::signals::config().step_every), 60);
        // Must include climate (2), gyres (3), coast (5), refinement (8), tectonics (10) and their LCMs.
        for p in [2, 3, 5, 6, 8, 10, 15, 30] {
            assert!(periods.contains(&p), "missing period {p} in {periods:?}");
        }
    }

    #[test]
    fn spectrum_and_welch_find_a_period_three_beat() {
        let n = 600;
        let x: Vec<f64> = (0..n).map(|t| if t % 3 == 0 { 1.0 } else { 0.1 } + 0.01 * ((t * 7919) % 13) as f64).collect();
        let p = power_spectrum(&x);
        assert_eq!(p.len(), n / 2 + 1);
        assert!(peak_ratio(&p, n, 3) > 100.0);
        assert!(peak_ratio(&p, n, 10) < 10.0);
        assert_eq!(top_periods(&p, n, 1)[0].0, 3.0);

        let w = welch_spectrum(&x, 60);
        assert!(harmonic_peak_ratio(&w, 60, 3) > 50.0);
        assert!(harmonic_peak_ratio(&w, 60, 10) < 6.0);
    }

    #[test]
    fn seam_ratio_detects_chunk_jump_and_passes_smooth() {
        let space = crate::grid::uniform(3, 1);
        let n = space.len();
        let chunks = vec![0..n / 2, n / 2..n];
        // Smooth constant delta -> seam ratio ~ 1.0.
        let smooth = vec![0.5; n];
        assert!((seam_ratio(&space, &smooth, &chunks) - 1.0).abs() < 1e-12);
        // Step discontinuity at chunk boundary -> seam ratio >> 1.5.
        let mut stepped = vec![0.0; n];
        for (i, v) in stepped.iter_mut().enumerate() {
            *v = if i < n / 2 { 1.0 } else { 0.0 } + 1e-3 * (i % 7) as f64;
        }
        assert!(seam_ratio(&space, &stepped, &chunks) > 5.0);
    }

    #[test]
    fn percentile_nearest_rank() {
        let x: Vec<f64> = (1..=100).map(f64::from).collect();
        assert_eq!(percentile(&x, 0.5), 50.0);
        assert_eq!(percentile(&x, 0.99), 99.0);
        assert_eq!(percentile(&x, 1.0), 100.0);
    }
}
