//! Band 3 → Band 0 limit surface (`docs/layer1-plan.md` §2 Step 2d,
//! `docs/band1-spec.md` §4.2, `docs/port-plan-0d0e.md` §5).
//!
//! Evaluates a camera-independent stack of power-of-two wavelength octaves
//! from `2^13 m` (8,192 m, band 3) down to `2^-1 m` (0.5 m, band 0) on a
//! split world-metre domain `(int_m: [i32; 3], frac_m: [f32; 3])`.
//!
//! - **Split domain (2a):** each tile's centre is split in `f64` into integer
//!   metres and a sub-metre fraction; vertices add `delta_up * radius_m` in
//!   `f32`. Power-of-two octave wavelengths divide `int_m` by exact bit shifts,
//!   keeping sub-millimetre parity between Rust and WGSL even on 20,000 km
//!   planets at 1.7 m eye height.
//! - **Octave fade (`bands.toml [blend]`):** each octave of wavelength `λ`
//!   fades in smoothly over `λ / v_spacing_m ∈ [OCTAVE_FADE_LO, OCTAVE_FADE_HI]`
//!   (4–8 morphed vertex spacings). At `v_spacing_m = 0` every octave is at
//!   full weight: the camera-independent **limit surface**.
//! - **Adaptive leaf spacing (`port-plan-0d0e.md` §5):** the coarse end of
//!   the stack fades smoothly with `leaf_spacing_m` so 1 km refined leaves and
//!   72 km coarse leaves have neither a wavelength gap nor doubled relief, and
//!   a refinement pass under a walker moves eye-height ground by no more than
//!   it moves the leaf.

use sim_core::dmath::DetMath;

use crate::detail::pcg3;
use crate::scene::SceneInputs;

// ---------------------------------------------------------------- constants

/// Octave fade window in morphed vertex spacings (`bands.toml [blend] octave_fade`).
pub const OCTAVE_FADE_LO: f32 = 4.0;
pub const OCTAVE_FADE_HI: f32 = 8.0;

/// Coarse-end fade window in multiples of local sim leaf spacing: octaves
/// shorter than `LEAF_FADE_LO * leaf_spacing_m` are at full weight, fading
/// smoothly to zero by `LEAF_FADE_HI * leaf_spacing_m`.
pub const LEAF_FADE_LO: f32 = 0.5;
pub const LEAF_FADE_HI: f32 = 1.5;

/// Coarsest and finest power-of-two octave exponents (`λ = 2^k` metres):
/// `k = 13` (8,192 m, band 3) down to `k = -1` (0.5 m, band 0) = 15 octaves.
pub const HEIGHT_OCTAVE_MAX_EXP: i32 = 13;
pub const HEIGHT_OCTAVE_MIN_EXP: i32 = -1;
pub const HEIGHT_OCTAVE_COUNT: usize = (HEIGHT_OCTAVE_MAX_EXP - HEIGHT_OCTAVE_MIN_EXP + 1) as usize;

/// Overall amplitude gain converting self-affine reference roughness at
/// `HEIGHT_REF_WAVELENGTH_M` (1 km) into per-octave metre displacement.
/// Tuned so real 15°–35° hills, valleys, and rock faces appear at 1× true
/// scale without needing 15× planetary relief exaggeration
/// (`docs/slopes-at-true-scale.md`).
pub const HEIGHT_AMP_GAIN: f32 = 0.35;

/// Maximum dimensionless roughness ratio (`roughness_m / leaf_spacing_m`) so
/// steep cliffs never blow up fine octaves.
pub const HEIGHT_ROUGH_RATIO_MAX: f32 = 0.35;

/// Hurst exponent `H` for the self-similar band 3→0 relief spectrum
/// (`amp(λ) ∝ λ^H`, Earth topography ≈ 0.75–0.85).
pub const HEIGHT_HURST: f32 = 0.78;

/// Reference wavelength (m) at which the Hurst scaling factor equals 1.
pub const HEIGHT_REF_WAVELENGTH_M: f32 = 1000.0;

/// Soft ridge crest parameter and age growth (mirrors `detail.rs`).
pub const HEIGHT_RIDGE_SOFT: f32 = 0.03;
pub const HEIGHT_RIDGE_SOFT_AGE: f32 = 0.06;
pub const HEIGHT_RIDGE_MEAN: f32 = 0.65;

/// Least half-width of a drawn ridge crest, in vertex spacings. The crest's own
/// softness is a share of its wavelength (3 % and up), so in the octaves near
/// the mesh's limit the slope turned over within a fraction of one quad: the
/// crest showed as a thin kinked crease and the shadow edge beside it as saw
/// teeth. Widening it in step with `v_spacing_m` keeps it wide enough for the
/// mesh to carry; the limit surface (`v_spacing_m = 0`) is unchanged.
pub const HEIGHT_CREST_SPACINGS: f32 = 1.5;

/// Erosion damping weight on accumulated slope.
pub const HEIGHT_ERODE_WEIGHT: f32 = 0.35;

/// Generated WGSL constants for `sim_detail::height`, appended by
/// `sim_detail::wgsl_consts()` so Rust and WGSL share one source of truth.
pub fn wgsl_consts() -> String {
    let f = |x: f32| format!("{x:?}");
    let mut s = String::from("// Generated from sim_detail::height (crates/sim-detail/src/height.rs): edit there.\n");
    for (name, val) in [
        ("OCTAVE_FADE_LO", OCTAVE_FADE_LO),
        ("OCTAVE_FADE_HI", OCTAVE_FADE_HI),
        ("LEAF_FADE_LO", LEAF_FADE_LO),
        ("LEAF_FADE_HI", LEAF_FADE_HI),
        ("HEIGHT_AMP_GAIN", HEIGHT_AMP_GAIN),
        ("HEIGHT_ROUGH_RATIO_MAX", HEIGHT_ROUGH_RATIO_MAX),
        ("HEIGHT_HURST", HEIGHT_HURST),
        ("HEIGHT_REF_WAVELENGTH_M", HEIGHT_REF_WAVELENGTH_M),
        ("HEIGHT_RIDGE_SOFT", HEIGHT_RIDGE_SOFT),
        ("HEIGHT_RIDGE_SOFT_AGE", HEIGHT_RIDGE_SOFT_AGE),
        ("HEIGHT_RIDGE_MEAN", HEIGHT_RIDGE_MEAN),
        ("HEIGHT_CREST_SPACINGS", HEIGHT_CREST_SPACINGS),
        ("HEIGHT_ERODE_WEIGHT", HEIGHT_ERODE_WEIGHT),
    ] {
        s += &format!("const {name}: f32 = {};\n", f(val));
    }
    s += &format!("const HEIGHT_OCTAVE_MAX_EXP: i32 = {HEIGHT_OCTAVE_MAX_EXP};\n");
    s += &format!("const HEIGHT_OCTAVE_MIN_EXP: i32 = {HEIGHT_OCTAVE_MIN_EXP};\n");
    s
}

// ------------------------------------------------------------------ types

/// World-metre position split into an exact integer metre origin and a local
/// `f32` offset, invariant across tile origins and LOD levels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SplitPos {
    pub int_m: [i32; 3],
    pub frac_m: [f32; 3],
}

impl SplitPos {
    /// Construct from a unit sphere direction (Bevy axes, `f64`) and planet radius (m).
    #[inline]
    pub fn from_dir_radius(dir: [f64; 3], radius_m: f64) -> Self {
        let mut int_m = [0i32; 3];
        let mut frac_m = [0.0f32; 3];
        for i in 0..3 {
            let m = dir[i] * radius_m;
            let fl = m.floor();
            int_m[i] = fl as i32;
            frac_m[i] = (m - fl) as f32;
        }
        Self { int_m, frac_m }
    }

    /// Construct from a tile's split origin plus a local `f32` offset in metres.
    #[inline]
    pub fn from_tile_and_offset(tile_int_m: [i32; 3], tile_frac_m: [f32; 3], delta_m: [f32; 3]) -> Self {
        Self {
            int_m: tile_int_m,
            frac_m: [
                tile_frac_m[0] + delta_m[0],
                tile_frac_m[1] + delta_m[1],
                tile_frac_m[2] + delta_m[2],
            ],
        }
    }
}

/// Local terrain parameters feeding the band 3→0 limit surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeightParams {
    /// Local sim leaf spacing (metres, e.g. ~72,000 m at level 7, ~1,200 m at level 13).
    pub leaf_spacing_m: f32,
    /// Sub-cell roughness (metres, 0 over ocean).
    pub roughness_m: f32,
    /// Ridgedness weight `0..=1`.
    pub ridge: f32,
    /// Rockiness `0..=1` (raises fine-octave persistence).
    pub rock: f32,
    /// Terrain age `0..=1` (softens crests and damps fine octaves).
    pub age: f32,
    /// Erosion damping `0..=1`.
    pub erode: f32,
    /// World seed salt.
    pub seed: u32,
}

impl Default for HeightParams {
    fn default() -> Self {
        Self {
            leaf_spacing_m: 1200.0,
            roughness_m: 150.0,
            ridge: 0.45,
            rock: 0.4,
            age: 0.3,
            erode: 0.4,
            seed: 1,
        }
    }
}

impl HeightParams {
    /// Derive [`HeightParams`] from a [`SceneInputs`] preset (for K2 parity and
    /// band 0/1 contact sheets / stand-ins until Layer 2).
    pub fn from_scene(inputs: &SceneInputs, leaf_spacing_m: f32, seed: u32) -> Self {
        let roughness_m = (inputs.relief_m.max(0.0) as f32).max(inputs.slope.max(0.0) as f32 * leaf_spacing_m * 0.25);
        let ridge = (inputs.slope as f32 * 2.5).clamp(0.15, 0.9);
        let rock = (1.0 - (inputs.regolith_m as f32 / 3.0).clamp(0.0, 1.0)).clamp(0.1, 0.95);
        let age = ((inputs.exposure_age_yr.max(1.0).log10_d() as f32 - 2.0) / 5.0).clamp(0.0, 1.0);
        let erode = ((inputs.erosion_rate_m_yr as f32 * 5000.0) + inputs.precipitation_m_yr as f32 * 0.3).clamp(0.0, 1.0);
        Self {
            leaf_spacing_m: leaf_spacing_m.max(100.0),
            roughness_m,
            ridge,
            rock,
            age,
            erode,
            seed,
        }
    }
}

/// Output of [`eval_height`] / [`limit_height`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HeightSample {
    /// Height offset above the coarse leaf surface, in metres.
    pub h_m: f32,
    /// World-space gradient `∂h / ∂(x, y, z)` in m/m (Bevy axes).
    pub grad_m: [f32; 3],
}

// ------------------------------------------------------------ split noise

#[inline]
fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    if b <= a {
        return if x >= b { 1.0 } else { 0.0 };
    }
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Hash an integer lattice corner `(cx, cy, cz)` + octave salt to a pseudo-random
/// gradient vector in `[-1, 1]^3`, matching WGSL `h_grad3`.
#[inline]
fn h_grad3(c: [i32; 3], salt: u32) -> [f32; 3] {
    let h = pcg3([
        (c[0] as u32).wrapping_add(salt.wrapping_mul(0x9e37_79b9)),
        (c[1] as u32).wrapping_add(salt.wrapping_mul(0x85eb_ca6b)),
        (c[2] as u32).wrapping_add(salt.wrapping_mul(0xc2b2_ae35)),
    ]);
    [
        h[0] as f32 * (2.0 / 4294967295.0) - 1.0,
        h[1] as f32 * (2.0 / 4294967295.0) - 1.0,
        h[2] as f32 * (2.0 / 4294967295.0) - 1.0,
    ]
}

/// 3D quintic gradient noise evaluated directly at `(cell: [i32; 3], f: [f32; 3])`
/// with `f ∈ [0, 1)^3`. Returns `[value, d/dx, d/dy, d/dz]` in lattice units.
#[inline]
pub fn gnoise_cell(cell: [i32; 3], f: [f32; 3], salt: u32) -> [f32; 4] {
    let u = [
        f[0] * f[0] * f[0] * (f[0] * (f[0] * 6.0 - 15.0) + 10.0),
        f[1] * f[1] * f[1] * (f[1] * (f[1] * 6.0 - 15.0) + 10.0),
        f[2] * f[2] * f[2] * (f[2] * (f[2] * 6.0 - 15.0) + 10.0),
    ];
    let du = [
        30.0 * f[0] * f[0] * (f[0] * (f[0] - 2.0) + 1.0),
        30.0 * f[1] * f[1] * (f[1] * (f[1] - 2.0) + 1.0),
        30.0 * f[2] * f[2] * (f[2] * (f[2] - 2.0) + 1.0),
    ];
    let mut g = [[0.0f32; 3]; 8];
    let mut v = [0.0f32; 8];
    for idx in 0..8usize {
        let ox = (idx & 1) as i32;
        let oy = ((idx >> 1) & 1) as i32;
        let oz = ((idx >> 2) & 1) as i32;
        let gc = h_grad3([cell[0].wrapping_add(ox), cell[1].wrapping_add(oy), cell[2].wrapping_add(oz)], salt);
        g[idx] = gc;
        v[idx] = gc[0] * (f[0] - ox as f32) + gc[1] * (f[1] - oy as f32) + gc[2] * (f[2] - oz as f32);
    }
    let k0 = v[0];
    let k1 = v[1] - v[0];
    let k2 = v[2] - v[0];
    let k3 = v[4] - v[0];
    let k4 = v[0] - v[1] - v[2] + v[3];
    let k5 = v[0] - v[2] - v[4] + v[6];
    let k6 = v[0] - v[1] - v[4] + v[5];
    let k7 = -v[0] + v[1] + v[2] - v[3] + v[4] - v[5] - v[6] + v[7];
    let val = k0 + k1 * u[0] + k2 * u[1] + k3 * u[2]
        + k4 * u[0] * u[1]
        + k5 * u[1] * u[2]
        + k6 * u[2] * u[0]
        + k7 * u[0] * u[1] * u[2];

    let mut d = [0.0f32; 3];
    for a in 0..3 {
        let g0 = g[0][a];
        let g1 = g[1][a] - g0;
        let g2 = g[2][a] - g0;
        let g3 = g[4][a] - g0;
        let g4 = g0 - g[1][a] - g[2][a] + g[3][a];
        let g5 = g0 - g[2][a] - g[4][a] + g[6][a];
        let g6 = g0 - g[1][a] - g[4][a] + g[5][a];
        let g7 = -g0 + g[1][a] + g[2][a] - g[3][a] + g[4][a] - g[5][a] - g[6][a] + g[7][a];
        d[a] = g0 + g1 * u[0] + g2 * u[1] + g3 * u[2]
            + g4 * u[0] * u[1]
            + g5 * u[1] * u[2]
            + g6 * u[2] * u[0]
            + g7 * u[0] * u[1] * u[2];
    }
    d[0] += du[0] * (k1 + k4 * u[1] + k6 * u[2] + k7 * u[1] * u[2]);
    d[1] += du[1] * (k2 + k5 * u[2] + k4 * u[0] + k7 * u[2] * u[0]);
    d[2] += du[2] * (k3 + k6 * u[0] + k5 * u[1] + k7 * u[0] * u[1]);
    [val, d[0], d[1], d[2]]
}

/// Split `pos` onto a power-of-two lattice of cell size `2^exp` metres,
/// applying an irrational fractional phase shift per octave so lattice planes
/// never line up across octaves. Exact for any `SplitPos` representation of
/// the same world-metre point.
#[inline]
fn split_for_exp(pos: SplitPos, exp: i32, oct_idx: u32) -> ([i32; 3], [f32; 3]) {
    let shift = [
        ((oct_idx as f32) * 0.317_3).fract(),
        ((oct_idx as f32) * 0.713_1).fract(),
        ((oct_idx as f32) * 0.529_7).fract(),
    ];
    let mut cell = [0i32; 3];
    let mut frac = [0.0f32; 3];
    if exp >= 0 {
        let k = exp as u32;
        let mask = (1i32 << k) - 1;
        let inv = 1.0 / (1u32 << k) as f32;
        for a in 0..3 {
            let base = pos.int_m[a] >> k;
            let rem = (pos.int_m[a] & mask) as f32;
            let q = (rem + pos.frac_m[a]) * inv + shift[a];
            let fl = q.floor();
            cell[a] = base.wrapping_add(fl as i32);
            frac[a] = q - fl;
        }
    } else {
        let m = (-exp) as u32;
        let scale = (1u32 << m) as f32;
        for a in 0..3 {
            let base = pos.int_m[a].wrapping_shl(m);
            let q = pos.frac_m[a] * scale + shift[a];
            let fl = q.floor();
            cell[a] = base.wrapping_add(fl as i32);
            frac[a] = q - fl;
        }
    }
    (cell, frac)
}

/// Evaluate the band 3→0 terrain surface at `pos` for morphed vertex spacing
/// `v_spacing_m` (metres). Pass `v_spacing_m = 0.0` for the camera-independent
/// limit surface ([`limit_height`]).
pub fn eval_height(pos: SplitPos, params: HeightParams, v_spacing_m: f32) -> HeightSample {
    if params.roughness_m <= 0.0 {
        return HeightSample::default();
    }
    let leaf_m = params.leaf_spacing_m.max(100.0);
    let soft = HEIGHT_RIDGE_SOFT + HEIGHT_RIDGE_SOFT_AGE * params.age.max(0.0).sqrt();
    // Rockiness slightly tilts the Hurst spectrum toward finer octaves.
    let hurst = mix(HEIGHT_HURST + 0.06, HEIGHT_HURST - 0.06, params.rock.clamp(0.0, 1.0));
    // Extrapolate local cell roughness from `leaf_m` down to the 1 km reference
    // wavelength using self-affine Hurst scaling (instead of linear `1/leaf_m`),
    // so coarse 36–72 km mountain leaves still carry realistic 15°–35° local
    // valleys and ridges at 1× true scale (`docs/slopes-at-true-scale.md`).
    let rough_ref_m = (params.roughness_m * (HEIGHT_REF_WAVELENGTH_M / leaf_m).powf_d(hurst))
        .clamp(0.0, HEIGHT_ROUGH_RATIO_MAX * HEIGHT_REF_WAVELENGTH_M);
    let mut sum_m = 0.0f32;
    let mut grad_m = [0.0f32; 3];
    let mut acc_slope2 = 0.0f32;

    let mut oct_idx = 0u32;
    let mut exp = HEIGHT_OCTAVE_MAX_EXP;
    while exp >= HEIGHT_OCTAVE_MIN_EXP {
        let lambda = if exp >= 0 { (1u32 << (exp as u32)) as f32 } else { 1.0 / (1u32 << ((-exp) as u32)) as f32 };
        let w_fine = if v_spacing_m > 0.0 {
            smoothstep(OCTAVE_FADE_LO * v_spacing_m, OCTAVE_FADE_HI * v_spacing_m, lambda)
        } else {
            1.0
        };
        if w_fine <= 0.0 {
            break;
        }
        let w_coarse = 1.0 - smoothstep(LEAF_FADE_LO * leaf_m, LEAF_FADE_HI * leaf_m, lambda);
        if w_coarse > 0.0 {
            let (cell, frac) = split_for_exp(pos, exp, oct_idx);
            let salt = params.seed.wrapping_add(oct_idx.wrapping_mul(131));
            let nd = gnoise_cell(cell, frac, salt);
            let inv_lambda = 1.0 / lambda;
            let dn = [nd[1] * inv_lambda, nd[2] * inv_lambda, nd[3] * inv_lambda];
            let crest = HEIGHT_CREST_SPACINGS * v_spacing_m * inv_lambda;
            let an = (nd[0] * nd[0] + soft * soft + crest * crest).sqrt();
            let v = mix(nd[0], HEIGHT_RIDGE_MEAN - 2.0 * an, params.ridge);
            let dv_scale = mix(1.0, -2.0 * (nd[0] / an), params.ridge);
            let dv = [dn[0] * dv_scale, dn[1] * dv_scale, dn[2] * dv_scale];

            // Age-based hillslope diffusion damps shorter wavelengths more strongly.
            let diff_x = HEIGHT_REF_WAVELENGTH_M / lambda.max(0.5);
            let diffuse = (-params.age * 0.015 * diff_x.sqrt()).exp_d().max(0.35);
            let damp = 1.0 / (1.0 + params.erode * HEIGHT_ERODE_WEIGHT * acc_slope2);
            let spec = (lambda / HEIGHT_REF_WAVELENGTH_M).powf_d(hurst);
            let amp_m = HEIGHT_AMP_GAIN * rough_ref_m * spec;
            let w = amp_m * w_fine * w_coarse * diffuse * damp;

            sum_m += w * v;
            grad_m[0] += w * dv[0];
            grad_m[1] += w * dv[1];
            grad_m[2] += w * dv[2];
            let g0 = w * dv[0];
            let g1 = w * dv[1];
            let g2 = w * dv[2];
            acc_slope2 += g0 * g0 + g1 * g1 + g2 * g2;
        }
        oct_idx += 1;
        exp -= 1;
    }

    HeightSample { h_m: sum_m, grad_m }
}

/// Camera-independent limit surface (`v_spacing_m = 0.0`), used by the Rust
/// twin for walking, eye clearance, and picking.
#[inline]
pub fn limit_height(pos: SplitPos, params: HeightParams) -> HeightSample {
    eval_height(pos, params, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::ScenesTable;

    #[test]
    fn split_domain_is_invariant_across_tile_origins() {
        let radius_m = 20_000_000.0_f64; // max-radius planet
        let dir = [0.37_f64, 0.61, 0.700_785_273_817_879_2];
        let norm = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
        let u = [dir[0] / norm, dir[1] / norm, dir[2] / norm];
        let exact = SplitPos::from_dir_radius(u, radius_m);

        // Simulate tile origins shifted by 3 m, 80 m, and 1,500 m.
        let params = HeightParams::default();
        let ref_h = limit_height(exact, params);
        for shift_m in [3.4_f64, 83.7, 1512.25] {
            let mut tile_int = [0i32; 3];
            let mut tile_frac = [0.0f32; 3];
            let mut delta = [0.0f32; 3];
            for a in 0..3 {
                let p_m = u[a] * radius_m;
                let origin_m = p_m - shift_m;
                let fl = origin_m.floor();
                tile_int[a] = fl as i32;
                tile_frac[a] = (origin_m - fl) as f32;
                delta[a] = (p_m - origin_m) as f32;
            }
            let via_tile = SplitPos::from_tile_and_offset(tile_int, tile_frac, delta);
            let h = limit_height(via_tile, params);
            let diff_mm = (h.h_m - ref_h.h_m).abs() * 1000.0;
            assert!(
                diff_mm < 0.1,
                "split-domain drift at shift {shift_m} m: {diff_mm:.4} mm (ref={}, got={})",
                ref_h.h_m,
                h.h_m
            );
            // The slope too, or two tiles would shade their shared edge differently.
            for (g, r) in h.grad_m.iter().zip(ref_h.grad_m) {
                assert!((g - r).abs() < 2e-3, "slope drift at shift {shift_m} m: {g} vs {r}");
            }
        }
    }

    #[test]
    fn octave_fade_converges_smoothly_to_limit_surface() {
        let pos = SplitPos::from_dir_radius([0.2, 0.9, 0.3872983346], 6_371_000.0);
        let params = HeightParams {
            leaf_spacing_m: 1200.0,
            roughness_m: 240.0,
            ridge: 0.6,
            rock: 0.5,
            age: 0.25,
            erode: 0.4,
            seed: 42,
        };
        let lim = limit_height(pos, params);
        // Every octave is at full weight by 0.05 m spacing; crests there are still a little wider (lower) than
        // the limit's (`HEIGHT_CREST_SPACINGS`), by less and less as the spacing shrinks.
        for spacing in [0.05f32, 0.005] {
            let fine = eval_height(pos, params, spacing);
            assert!((fine.h_m - lim.h_m).abs() < spacing, "fine {} != limit {} at {spacing} m", fine.h_m, lim.h_m);
        }

        // Sweeping spacing down from 10 km to 0.05 m has no sudden pop
        // (step bound scales with spacing so coarse 150 m vertices and 0.3 m
        // human-scale vertices are both checked proportionally).
        let mut prev = eval_height(pos, params, 10_000.0).h_m;
        for step in 1..=60 {
            let sp = 10_000.0 * 0.82f32.powi(step);
            let cur = eval_height(pos, params, sp).h_m;
            assert!(cur.is_finite());
            let max_step = (sp * 0.2).max(1.0);
            assert!(
                (cur - prev).abs() < max_step,
                "height pop at spacing {sp} m: {prev} -> {cur} (limit {max_step} m)"
            );
            prev = cur;
        }
    }

    /// The mesh draws the slope linearly between vertices. Midway along an edge it must stay close to the
    /// surface's own slope, or crests show as creases and shadow edges as saw teeth.
    #[test]
    fn ridge_crests_are_wide_enough_for_the_mesh() {
        let params = HeightParams { leaf_spacing_m: 1200.0, roughness_m: 150.0, ridge: 0.85, rock: 0.5, age: 0.0, erode: 0.2, seed: 1 };
        let e1 = [0.8f64, 0.0, -0.6];
        let e2 = [0.0f64, 1.0, 0.0];
        for spacing in [0.3f32, 2.4, 19.2] {
            let slope = |i: f64, j: f64| {
                let (a, b) = (i * spacing as f64, j * spacing as f64);
                let p = [0, 1, 2].map(|k| 3_000_000.0 + e1[k] * a + e2[k] * b);
                let fl = p.map(f64::floor);
                let pos = SplitPos { int_m: fl.map(|x| x as i32), frac_m: [0, 1, 2].map(|k| (p[k] - fl[k]) as f32) };
                let g = eval_height(pos, params, spacing).grad_m;
                [e1, e2].map(|e| (0..3).map(|k| g[k] as f64 * e[k]).sum::<f64>())
            };
            let (mut sum2, mut errs) = (0.0, Vec::new());
            for i in 0..150 {
                for j in 0..150 {
                    let (i, j) = (i as f64, j as f64);
                    let (a, b, m) = (slope(i, j), slope(i + 1.0, j), slope(i + 0.5, j));
                    sum2 += m[0] * m[0] + m[1] * m[1];
                    errs.push((m[0] - 0.5 * (a[0] + b[0])).hypot(m[1] - 0.5 * (a[1] + b[1])));
                }
            }
            let rms = (sum2 / errs.len() as f64).sqrt();
            errs.sort_by(f64::total_cmp);
            let p99 = errs[errs.len() * 99 / 100] / rms;
            let max = errs[errs.len() - 1] / rms;
            // Without the widening: 0.53-0.69 and 0.97-1.36.
            assert!(
                p99 < 0.2 && max < 0.5,
                "spacing {spacing} m: slope midway along an edge is off by {p99:.3} (99th) and {max:.3} (max) of the rms slope {rms:.3}"
            );
        }
    }

    #[test]
    fn true_scale_slopes_are_mountainous_on_coarse_leaves_and_gentle_on_plains() {
        let radius_m = 6_371_000.0_f64;
        let sample_rms_slope = |roughness_m: f32| -> f32 {
            let params = HeightParams {
                leaf_spacing_m: 72_000.0,
                roughness_m,
                ridge: 0.65,
                rock: 0.5,
                age: 0.25,
                erode: 0.35,
                seed: 7,
            };
            let mut sum_s2 = 0.0f64;
            let n = 64usize;
            for i in 0..n {
                let a = i as f64 * 0.137;
                let dir = [a.cos_d() * 0.7, a.sin_d() * 0.7, (1.0 - 0.49f64).sqrt()];
                let pos = SplitPos::from_dir_radius(dir, radius_m);
                let h = limit_height(pos, params);
                let g = h.grad_m;
                let dot_r = g[0] as f64 * dir[0] + g[1] as f64 * dir[1] + g[2] as f64 * dir[2];
                let tx = g[0] as f64 - dot_r * dir[0];
                let ty = g[1] as f64 - dot_r * dir[1];
                let tz = g[2] as f64 - dot_r * dir[2];
                sum_s2 += tx * tx + ty * ty + tz * tz;
            }
            (sum_s2 / n as f64).sqrt() as f32
        };
        let mountain_rms = sample_rms_slope(2000.0);
        let plain_rms = sample_rms_slope(50.0);
        assert!(
            mountain_rms > 0.15,
            "1x mountain RMS slope too flat: {mountain_rms:.3} ({:.1} deg)",
            mountain_rms.atan_d().to_degrees()
        );
        assert!(
            plain_rms < 0.05,
            "1x plain RMS slope too steep: {plain_rms:.3} ({:.1} deg)",
            plain_rms.atan_d().to_degrees()
        );
    }

    #[test]
    fn adaptive_leaf_refinement_bounded_under_walker() {
        // port-plan-0d0e.md §5: a refinement pass under a walker (halving leaf
        // spacing from 2.4 km to 1.2 km) moves eye-height ground by no more than
        // a small fraction of the leaf's relief scale (no gap or doubled relief).
        let pos = SplitPos::from_dir_radius([0.4, 0.7, 0.5916079783], 6_371_000.0);
        let coarse = HeightParams { leaf_spacing_m: 2400.0, roughness_m: 200.0, ..Default::default() };
        let fine = HeightParams { leaf_spacing_m: 1200.0, roughness_m: 100.0, ..Default::default() };
        let h_coarse = limit_height(pos, coarse).h_m;
        let h_fine = limit_height(pos, fine).h_m;
        let delta = (h_coarse - h_fine).abs();
        assert!(delta < 25.0, "refinement jump {delta} m exceeded leaf relief bound");
    }

    #[test]
    fn all_scene_presets_evaluate_finitely() {
        let table = ScenesTable::load().expect("scenes.toml");
        assert_eq!(table.scenes.len(), 12);
        for (i, s) in table.scenes.iter().enumerate() {
            let pos = SplitPos::from_dir_radius([0.3 + 0.01 * i as f64, 0.8, 0.5], 6_371_000.0);
            let p = HeightParams::from_scene(&s.inputs, 1200.0, s.seed as u32);
            let h = limit_height(pos, p);
            assert!(h.h_m.is_finite() && h.grad_m.iter().all(|g| g.is_finite()), "preset {} non-finite", s.id);
        }
    }
}
