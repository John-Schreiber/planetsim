//! Upper bounds on the sub-cell relief the vertex shader adds to a cell's
//! height: the displacement of `disp_recipe` (`detail.rs`, coarse planetary
//! relief) plus the split-domain octave stack of `eval_height` (`height.rs`).
//!
//! Tile culling (`app/src/render/bounds.rs`) needs to know how high or low
//! the drawn ground can reach over a tile without evaluating it, so a tile is
//! only dropped when nothing of it can be seen. Everything here is a bound
//! over *all* positions, so it must stay at or above what the two evaluators
//! can return; the tests below check that against the evaluators themselves
//! (random positions, extreme recipes) and recompute the noise limits.
//!
//! The limits of the two gradient noises:
//!
//! - `gnoise_cell` (`height.rs`) draws a random gradient in `[-1, 1]^3` per
//!   lattice corner: its value is `sum_c w_c g_c . d_c` with the weights `w_c`
//!   of the quintic fade, so it is at most `sum_a E(f_a)` with
//!   `E(f) = f (1 - u) + (1 - f) u` (`u` the fade): each axis separately, at
//!   most 1/2 (at `f = 1/2`), so at most **1.5**.
//! - `gnoise` (`detail.rs`) takes one of twelve edge gradients `(+-1, +-1, 0)`
//!   and permutations: the same sum with the two largest components of `d_c`,
//!   at most 1 at the lattice centre and checked on a grid in
//!   [`gnoise12_limit`] (with a margin for the grid).

use std::sync::OnceLock;

use crate::detail::{
    DISP_SCALE, FBM_OCTAVES, GN_GAIN, RECIPE_RIDGE_MEAN, RECIPE_ROCK_GAIN, RECIPE_SOFT, RECIPE_SOFT_AGE,
};
use crate::height::{
    HEIGHT_AMP_GAIN, HEIGHT_HURST, HEIGHT_OCTAVE_MAX_EXP, HEIGHT_OCTAVE_MIN_EXP, HEIGHT_REF_WAVELENGTH_M, HEIGHT_RIDGE_MEAN,
    HEIGHT_RIDGE_SOFT, HEIGHT_RIDGE_SOFT_AGE, HEIGHT_ROUGH_RATIO_MAX, LEAF_FADE_HI, LEAF_FADE_LO,
};

/// `gnoise_cell`'s value limit (see the module notes).
pub const HNOISE_LIMIT: f32 = 1.5;

/// Quintic fade.
fn fade(f: f64) -> f64 {
    f * f * f * (f * (f * 6.0 - 15.0) + 10.0)
}

/// The most `gnoise`'s value can reach: the best of twelve edge gradients at
/// each corner, over the unit cube, found on a grid. The function is
/// piecewise smooth with slope below 8 per unit, so the grid's step bounds
/// the error; `+ 8 * step` makes it a bound.
pub fn gnoise12_limit() -> f32 {
    static LIMIT: OnceLock<f32> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        let n = 96usize;
        let step = 1.0 / n as f64;
        let mut best = 0.0f64;
        for i in 0..=n {
            for j in 0..=n {
                for k in 0..=n {
                    let f = [i as f64 * step, j as f64 * step, k as f64 * step];
                    let u = [fade(f[0]), fade(f[1]), fade(f[2])];
                    let mut sum = 0.0;
                    for c in 0..8usize {
                        let o = [(c & 1) as f64, ((c >> 1) & 1) as f64, ((c >> 2) & 1) as f64];
                        let w = (0..3).map(|a| if o[a] > 0.5 { u[a] } else { 1.0 - u[a] }).product::<f64>();
                        let mut d = [(f[0] - o[0]).abs(), (f[1] - o[1]).abs(), (f[2] - o[2]).abs()];
                        d.sort_by(f64::total_cmp);
                        sum += w * (d[1] + d[2]);
                    }
                    best = best.max(sum);
                }
            }
        }
        (best + 8.0 * step) as f32
    })
}

/// The most `|v|` can reach for a ridged-or-not octave `mix(n, mean - 2 sqrt(n^2 + soft^2), ridge)`
/// with `|n| <= limit`, crest softness between `soft_lo` and `soft_hi`.
fn octave_limit(limit: f32, mean: f32, soft_lo: f32, soft_hi: f32) -> f32 {
    let low = 2.0 * (limit * limit + soft_hi * soft_hi).sqrt() - mean;
    let high = mean - 2.0 * soft_lo;
    limit.max(low).max(high)
}

/// Bound on `|disp_recipe(..).h|` for any position and recipe: at most the
/// octaves' amplitudes (0.5, falling by the gain, at most
/// `RECIPE_ROCK_GAIN`) times the most one octave reaches.
pub fn disp_limit() -> f32 {
    let gain = RECIPE_ROCK_GAIN.max(0.5) as f64;
    let mut amp = 0.5f64;
    let mut sum = 0.0f64;
    for _ in 0..FBM_OCTAVES {
        sum += amp;
        amp *= gain;
    }
    let n = GN_GAIN * gnoise12_limit();
    let v = octave_limit(n, RECIPE_RIDGE_MEAN, RECIPE_SOFT, RECIPE_SOFT + RECIPE_SOFT_AGE);
    (sum * v as f64) as f32
}

/// Hurst exponents tried (the evaluator's `hurst` runs over `HEIGHT_HURST +- 0.06`
/// as `rock` goes 0 to 1).
const HURST_SAMPLES: usize = 13;
/// Leaf spacings tabulated: `LEAF_MIN_M * LEAF_RATIO^i`.
const LEAF_MIN_M: f32 = 100.0;
const LEAF_RATIO: f32 = 1.1;
const LEAF_STEPS: usize = 110;

/// The split-domain stack's bound as a table over leaf spacing: for a leaf
/// spacing and Hurst exponent the stack's reach is `A * min(rough * k, cap)`
/// (rough-independent coefficients), so a lookup is a few multiplies.
pub struct HeightTable {
    /// `[leaf][hurst] = (A, k)`.
    rows: Vec<[(f32, f32); HURST_SAMPLES]>,
}

fn leaf_at(i: usize) -> f32 {
    LEAF_MIN_M * LEAF_RATIO.powi(i as i32)
}

impl HeightTable {
    fn build() -> HeightTable {
        let n = HNOISE_LIMIT;
        let v = octave_limit(n, HEIGHT_RIDGE_MEAN, HEIGHT_RIDGE_SOFT, HEIGHT_RIDGE_SOFT + HEIGHT_RIDGE_SOFT_AGE);
        let rows = (0..LEAF_STEPS)
            .map(|i| {
                let leaf = leaf_at(i);
                let mut row = [(0.0, 0.0); HURST_SAMPLES];
                for (h, slot) in row.iter_mut().enumerate() {
                    let t = h as f32 / (HURST_SAMPLES - 1) as f32;
                    let hurst = (HEIGHT_HURST + 0.06) + ((HEIGHT_HURST - 0.06) - (HEIGHT_HURST + 0.06)) * t;
                    let mut a = 0.0f64;
                    for exp in HEIGHT_OCTAVE_MIN_EXP..=HEIGHT_OCTAVE_MAX_EXP {
                        let lambda = 2f32.powi(exp);
                        let x = ((lambda - LEAF_FADE_LO * leaf) / ((LEAF_FADE_HI - LEAF_FADE_LO) * leaf)).clamp(0.0, 1.0);
                        let w_coarse = 1.0 - x * x * (3.0 - 2.0 * x);
                        let spec = (lambda / HEIGHT_REF_WAVELENGTH_M).powf(hurst);
                        a += (HEIGHT_AMP_GAIN * spec * w_coarse * v) as f64;
                    }
                    let k = (HEIGHT_REF_WAVELENGTH_M / leaf).powf(hurst);
                    *slot = (a as f32, k);
                }
                row
            })
            .collect();
        HeightTable { rows }
    }

    /// Bound on `|eval_height(..).h_m|` for roughness at most `rough_m` and a
    /// leaf spacing anywhere in `leaf_lo_m ..= leaf_hi_m` (m).
    pub fn bound(&self, rough_m: f32, leaf_lo_m: f32, leaf_hi_m: f32) -> f32 {
        if rough_m <= 0.0 {
            return 0.0;
        }
        let idx = |m: f32| ((m.max(LEAF_MIN_M) / LEAF_MIN_M).ln() / LEAF_RATIO.ln()).clamp(0.0, (LEAF_STEPS - 1) as f32);
        let lo = (idx(leaf_lo_m).floor() as usize).saturating_sub(1);
        let hi = ((idx(leaf_hi_m).ceil() as usize) + 1).min(LEAF_STEPS - 1);
        let cap = HEIGHT_ROUGH_RATIO_MAX * HEIGHT_REF_WAVELENGTH_M;
        let mut best = 0.0f32;
        for row in &self.rows[lo..=hi] {
            for &(a, k) in row {
                best = best.max(a * (rough_m * k).min(cap));
            }
        }
        // Between tabulated leaf spacings the coarse fade moves by less.
        best * 1.05
    }
}

/// The shared table.
pub fn height_table() -> &'static HeightTable {
    static TABLE: OnceLock<HeightTable> = OnceLock::new();
    TABLE.get_or_init(HeightTable::build)
}

/// Bound (m) on how far the vertex shader's sub-cell relief
/// (`ds.h * rough * DISP_SCALE * strength + eval_height`) moves the height,
/// for roughness at most `rough_m` (the cells' blend, before the shader's
/// own `strength` factor), leaf spacing between `leaf_lo_m` and `leaf_hi_m`.
pub fn relief_bound_m(rough_m: f32, leaf_lo_m: f32, leaf_hi_m: f32, strength: f32) -> f32 {
    let r = rough_m.max(0.0) * strength.max(0.0);
    r * DISP_SCALE * disp_limit() + height_table().bound(r, leaf_lo_m, leaf_hi_m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detail::{DISP_BASE, disp_recipe};
    use crate::height::{HeightParams, SplitPos, eval_height};

    /// Small deterministic generator for the checks.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
        }
        fn range(&mut self, a: f64, b: f64) -> f64 {
            a + (b - a) * self.next()
        }
    }

    #[test]
    fn noise_limits_hold_for_the_gradient_sets() {
        // The centre of the cube with the best gradient at every corner is the
        // 12-gradient noise's maximum: value 1.
        let lim = gnoise12_limit();
        assert!((1.0..1.3).contains(&lim), "gnoise12 limit {lim}");
        // The 3-component noise's analytic maximum (module notes): 1.5.
        let e = |f: f64| f * (1.0 - fade(f)) + (1.0 - f) * fade(f);
        let m = (0..=1000).map(|i| e(i as f64 / 1000.0)).fold(0.0f64, f64::max);
        assert!((3.0 * m - HNOISE_LIMIT as f64).abs() < 1e-9, "{}", 3.0 * m);
    }

    #[test]
    fn disp_recipe_stays_inside_its_bound() {
        let limit = disp_limit();
        let mut rng = Rng(7);
        let mut seen = 0.0f32;
        for _ in 0..40_000 {
            let p = [rng.range(-1.0, 1.0) as f32, rng.range(-1.0, 1.0) as f32, rng.range(-1.0, 1.0) as f32];
            let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt().max(1e-3);
            let p = [p[0] / len, p[1] / len, p[2] / len];
            let sp = 10f32.powf(rng.range(-6.0, -2.0) as f32);
            let d = disp_recipe(p, DISP_BASE, sp, rng.next() as f32, rng.next() as f32, rng.next() as f32, rng.next() as f32, 0.0);
            seen = seen.max(d.h.abs());
            assert!(d.h.abs() <= limit, "{} over {limit}", d.h);
        }
        eprintln!("disp_recipe: largest {seen}, bound {limit}");
    }

    #[test]
    fn eval_height_stays_inside_its_bound() {
        let table = height_table();
        let mut rng = Rng(11);
        let mut worst = 0.0f32;
        for i in 0..30_000 {
            let dir = [rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-1.0, 1.0)];
            let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt().max(1e-3);
            let dir = [dir[0] / len, dir[1] / len, dir[2] / len];
            let pos = SplitPos::from_dir_radius(dir, 6_371_000.0);
            let leaf = 10f32.powf(rng.range(2.0, 5.3) as f32);
            let rough = 10f32.powf(rng.range(0.0, 3.8) as f32);
            let p = HeightParams {
                leaf_spacing_m: leaf,
                roughness_m: rough,
                ridge: rng.next() as f32,
                rock: if i % 3 == 0 { 0.0 } else if i % 3 == 1 { 1.0 } else { rng.next() as f32 },
                age: rng.next() as f32,
                erode: rng.next() as f32,
                seed: 0,
            };
            let sp = 10f32.powf(rng.range(-1.0, 3.5) as f32);
            let h = eval_height(pos, p, if i % 5 == 0 { 0.0 } else { sp }).h_m;
            let bound = table.bound(rough, leaf, leaf);
            worst = worst.max(h.abs() / bound.max(1e-6));
            assert!(h.abs() <= bound, "{h} over {bound} (rough {rough}, leaf {leaf})");
        }
        eprintln!("eval_height: largest share of its bound {worst}");
    }
}
