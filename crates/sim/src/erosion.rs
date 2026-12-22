//! Landscape evolution: implicit stream-power incision (Braun & Willett
//! 2013), sediment deposition, threshold slopes and hillslope diffusion, on
//! the drainage network from `routing.rs`.

use crate::dmath::DetMath;
use crate::routing::Flow;
use rayon::prelude::*;

use sim_space::Space;

/// Implicit stream-power incision, E = K q^m S, with n = 1. Unconditionally
/// stable, so time steps of 10–100 kyr are fine. Cells draining to the ocean
/// use sea level as their base level. Cells in lakes are not incised.
pub fn stream_power(h: &mut [f64], flow: &Flow, sea: f64, k: f64, erodibility: &[f64], m: f64, dt: f64) {
    // The incision itself is serial (each cell lowers toward its receiver's
    // new height, in stack order); the discharge powers don't depend on it,
    // so they are computed first, each cell on its own, in parallel.
    let qm: Vec<f64> = flow.erosive_discharge.par_iter().map(|q| q.powf_d(m)).collect();
    for &i in &flow.stack {
        let i = i as usize;
        let r = flow.receiver[i] as usize;
        if r == i {
            continue;
        }
        let base = h[r].max(sea);
        if h[i] <= base {
            continue;
        }
        let k = k * erodibility.get(i).copied().unwrap_or(1.0);
        let f = k * dt * qm[i] / flow.receiver_dist_m[i];
        h[i] = (h[i] + f * base) / (1.0 + f);
    }
}

/// Sediment knobs for `deposit`.
#[derive(Clone, Copy, Debug)]
pub struct Deposition {
    /// Yuan et al. (2019) deposition coefficient G. Deposition rate is
    /// G · Qs / q (m/yr per m/yr of runoff); 0 = pure bedrock incision.
    pub g: f64,
    /// Steepest slope rivers can build by depositing (alluvial fans and
    /// plains), at `reference_spacing_km`.
    pub alluvial_slope: f64,
    /// Grid spacing at which `alluvial_slope` is specified, km.
    pub reference_spacing_km: f64,
    /// Slope scaling exponent (`slope ∝ (dist_km / ref_km)^(-slope_scale_exp)`).
    pub slope_scale_exp: f64,
    /// Marine sediment builds up to this depth below sea level (delta top / shelf).
    pub marine_depth_m: f64,
    /// How far seaward (km) sediment can travel before it is lost to the deep ocean.
    pub marine_reach_km: f64,
    /// Fraction of incoming sediment a lake traps (real lakes: ~0.9–1).
    pub lake_trap: f64,
    /// Water shallower than this is a river flat, not a lake.
    pub lake_min_depth_m: f64,
}

/// Carry the rock eroded since `before` downstream as sediment and deposit it.
/// Deposition grows with sediment load and falls with discharge, so rivers
/// drop their load on low gradients, in lakes and at the coast. This makes
/// alluvial plains, lake infill and deltas, and keeps lowlands from being cut
/// as if they were bedrock. Returns the volume lost to the deep ocean (m³).
#[allow(clippy::too_many_arguments)]
pub fn deposit(
    space: &Space,
    h: &mut [f64],
    before: &[f64],
    flow: &Flow,
    area_m2: &[f64],
    radius_m: f64,
    sea: f64,
    dt: f64,
    d: &Deposition,
) -> f64 {
    let n = h.len();
    let ref_km = d.reference_spacing_km.max(1e-6);
    let mut qs = vec![0.0; n]; // m³/yr arriving from upstream
    let mut marine: Vec<(usize, f64, f64)> = Vec::new();
    for &i in flow.stack.iter().rev() {
        let i = i as usize;
        let load = qs[i] + (before[i] - h[i]).max(0.0) * area_m2[i] / dt;
        if load <= 0.0 {
            continue;
        }
        if h[i] <= sea {
            marine.push((i, load, 0.0));
            continue;
        }
        let r = flow.receiver[i] as usize;
        let room = if r == i {
            f64::INFINITY // closed basin: everything settles here
        } else {
            let dist_km = flow.receiver_dist_m[i] / 1000.0;
            let slope = d.alluvial_slope * (dist_km / ref_km).max(1e-6).powf_d(-d.slope_scale_exp);
            let cap = (h[r].max(sea) + slope * flow.receiver_dist_m[i]).max(flow.filled[i]);
            (cap - h[i]).max(0.0)
        };
        // Measure against the surface the drainage network was built on,
        // not the freshly incised bed, or every cutting channel looks like a lake.
        let lake_depth = flow.filled[i] - before[i];
        let rate = if lake_depth > d.lake_min_depth_m {
            // Still water: the lake traps most of what flows in.
            d.lake_trap * load / area_m2[i]
        } else {
            // Scale by ref_width / leaf_width so volume deposited per unit
            // river length (rate · area / dx) is independent of cell width.
            let w_leaf = area_m2[i].sqrt().max(1.0);
            let w_ref = ref_km * 1000.0;
            d.g * (w_ref / w_leaf) * load / flow.erosive_discharge[i].max(1e-9)
        };
        let dz = (rate * dt).min(load * dt / area_m2[i]).min(room);
        h[i] += dz;
        if r != i {
            qs[r] += load - dz * area_m2[i] / dt;
        }
    }

    // Marine: fill toward the delta top, pass the rest to the deepest
    // neighboring ocean cell, out to `marine_reach_km` from the coast.
    let top = sea - d.marine_depth_m;
    let reach_m = d.marine_reach_km.max(0.0) * 1000.0;
    let mut lost = 0.0;
    while !marine.is_empty() {
        let mut next = Vec::new();
        for (c, load, dist_m) in marine {
            let dz = (load * dt / area_m2[c]).min((top - h[c]).max(0.0));
            h[c] += dz;
            let rest = load - dz * area_m2[c] / dt;
            if rest <= 0.0 {
                continue;
            }
            let deeper = space
                .neighbours(c)
                .iter()
                .filter(|nb| h[nb.leaf as usize] < h[c])
                .min_by(|a, b| h[a.leaf as usize].total_cmp(&h[b.leaf as usize]));
            match deeper {
                Some(nb) if dist_m + nb.dist * radius_m <= reach_m => {
                    next.push((nb.leaf as usize, rest, dist_m + nb.dist * radius_m));
                }
                _ => lost += rest * dt,
            }
        }
        marine = next;
    }
    lost
}

/// Landsliding: no land cell may stand more than `s_crit` (slope, m/m) above
/// any neighbor, scaled per face by `(dist_km / reference_spacing_km)^(-scale_exp)`.
/// When `s_crit_leaf` is provided, each land cell uses its own `s_crit` value
/// (e.g., from exposed rock material `sc` blended by rock weight and regolith
/// cover) instead of the global `s_crit_ref`. One pass in stack order (lowest
/// cells first) settles a whole mountain range.
#[allow(clippy::too_many_arguments)]
pub fn threshold_slopes(
    space: &Space,
    h: &mut [f64],
    stack: &[u32],
    sea: f64,
    radius_m: f64,
    s_crit_ref: f64,
    s_crit_leaf: Option<&[f64]>,
    reference_spacing_km: f64,
    scale_exp: f64,
    per_face: &mut Vec<f64>,
) {
    let ref_km = reference_spacing_km.max(1e-6);
    // What each face allows (`s_crit · distance`) doesn't depend on the
    // heights: found for every face in parallel, then the sweep, which does.
    // With per-leaf `s_crit_leaf`, `per_face` stores only the scaled distance
    // factor and the sweep multiplies by the cell's own `s_crit`.
    per_face.resize(space.all_neighbours().len(), 0.0);
    let face_s = if s_crit_leaf.is_some() { 1.0 } else { s_crit_ref };
    per_face.par_iter_mut().zip(space.all_neighbours().par_iter()).for_each(|(allow, nb)| {
        let dist_m = nb.dist * radius_m;
        let dist_km = dist_m / 1000.0;
        let s_crit = face_s * (dist_km / ref_km).max(1e-6).powf_d(-scale_exp);
        *allow = s_crit * dist_m;
    });
    for &i in stack {
        let i = i as usize;
        if h[i] <= sea {
            continue;
        }
        let s_i = s_crit_leaf.map_or(1.0, |s| s.get(i).copied().unwrap_or(s_crit_ref));
        let mut cap = h[i];
        for (nb, &allow) in space.neighbours(i).iter().zip(&per_face[space.neighbour_slots(i)]) {
            cap = cap.min(h[nb.leaf as usize].max(sea) + s_i * allow);
        }
        h[i] = cap;
    }
}

/// Smooth a field over the space with `passes` rounds of neighbour averaging.
/// Approximates how an elastic lithosphere spreads a load over a flexural
/// wavelength (about 50–150 km for typical plates).
pub fn flexural_filter(space: &Space, field: &mut Vec<f64>, passes: u32) {
    space.smooth(field, passes);
}

/// Linear hillslope diffusion, explicit with automatic sub-stepping, by
/// finite volumes: across each face the flux is `κ(d) · Δh · length / dist`
/// (true face lengths and sample distances, with `κ` scaled per face by
/// `(dist_km / reference_spacing_km)^scale_exp`, so explicit creep needs one
/// substep even at 1 km spacing), divided by the leaf's area. Faces where both
/// leaves are above `sea` use `kappa_ref` (soil creep); faces touching the sea
/// floor use `kappa_marine_ref`, which is much weaker, so coasts keep their
/// continental slopes. Σ h·area is conserved exactly up to rounding.
#[allow(clippy::too_many_arguments)]
pub fn diffuse(
    space: &Space,
    h: &mut [f64],
    area_m2: &[f64],
    radius_m: f64,
    sea: f64,
    kappa_ref: f64,
    kappa_marine_ref: f64,
    reference_spacing_km: f64,
    scale_exp: f64,
    dt: f64,
    scratch: &mut Vec<f64>,
    per_face: &mut Vec<f64>,
) -> usize {
    let kmax_ref = kappa_ref.max(kappa_marine_ref);
    if kmax_ref <= 0.0 {
        return 0;
    }
    let n = space.len();
    let ref_km = reference_spacing_km.max(1e-6);
    let scale = |dist: f64| -> f64 {
        let dist_km = dist * radius_m / 1000.0;
        (dist_km / ref_km).max(1e-6).powf_d(scale_exp)
    };
    // The creep scale of each face, once (it is the same for every substep).
    per_face.resize(space.all_neighbours().len(), 0.0);
    per_face.par_iter_mut().zip(space.all_neighbours().par_iter()).for_each(|(sc, nb)| *sc = scale(nb.dist));
    let per_face = &*per_face;
    let rate_max = (0..n)
        .into_par_iter()
        .map(|i| {
            kmax_ref
                * space
                    .neighbours(i)
                    .iter()
                    .zip(&per_face[space.neighbour_slots(i)])
                    .map(|(nb, &sc)| sc * nb.length / nb.dist)
                    .sum::<f64>()
                / area_m2[i]
        })
        .reduce(|| 0.0, f64::max);
    let substeps = (dt * rate_max / 0.4).ceil().max(1.0) as usize;
    let dts = dt / substeps as f64;
    scratch.resize(n, 0.0);
    for _ in 0..substeps {
        let src = &*h;
        scratch.par_iter_mut().enumerate().for_each(|(i, out)| {
            let hi = src[i];
            let s: f64 = space
                .neighbours(i)
                .iter()
                .zip(&per_face[space.neighbour_slots(i)])
                .map(|(nb, &sc)| {
                    let hj = src[nb.leaf as usize];
                    let k = if hi > sea && hj > sea { kappa_ref } else { kappa_marine_ref } * sc;
                    k * (hj - hi) * nb.length / nb.dist
                })
                .sum();
            *out = hi + dts * s / area_m2[i];
        });
        h.copy_from_slice(scratch);
    }
    substeps
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Diffusion by face fluxes conserves Σ h·area (closed tree, no sea) on
    /// both uniform and adaptive trees, and needs one substep at 1 km spacing
    /// with default Earth creep knobs.
    #[test]
    fn diffusion_conserves_volume() {
        let space = crate::grid::refined_around(4, 3, [0.3, -0.5, 0.6], 0.6, 2);
        let r = 6.371e6;
        let area: Vec<f64> = space.areas().iter().map(|a| a * r * r).collect();
        let noise = crate::noise::Noise::new(3);
        let mut h: Vec<f64> = space.samples().iter().map(|&p| 2000.0 + 1500.0 * noise.fbm(crate::geom::scale(p, 3.0), 4)).collect();
        let total = |h: &[f64]| h.iter().zip(&area).map(|(h, a)| h * a).sum::<f64>();
        let before = total(&h);
        let spread = |h: &[f64]| h.iter().cloned().fold(f64::MIN, f64::max) - h.iter().cloned().fold(f64::MAX, f64::min);
        let s0 = spread(&h);
        let mut scratch = Vec::new();
        diffuse(&space, &mut h, &area, r, -1e9, 1e6, 1e6, 60.0, 1.0, 1e5, &mut scratch, &mut Vec::new());
        let after = total(&h);
        assert!(((after - before) / before).abs() < 1e-12, "volume {before} -> {after}");
        assert!(spread(&h) < s0, "diffusion should smooth");
    }

    /// With default creep (κ = 20 m²/yr at 60 km, scale_exp = 1), explicit
    /// diffusion stays at 1 substep even on ~1 km leaves (level 13).
    #[test]
    fn explicit_creep_is_one_substep_at_1km() {
        // Refine around leaf 0 from level 5 down to level 13 (~1.1 km leaves).
        let mut space = crate::grid::uniform(5, 1);
        let center = space.sample_pos(0);
        for _ in 0..8 {
            let target = space.locate(center);
            space.refine(|i, _| i == target);
        }
        assert_eq!(space.finest_level(), 13);
        let r = 6.371e6;
        let area: Vec<f64> = space.areas().iter().map(|a| a * r * r).collect();
        let mut h = vec![500.0; space.len()];
        let mut scratch = Vec::new();
        let substeps = diffuse(&space, &mut h, &area, r, 0.0, 20.0, 0.05, 60.0, 1.0, 1e5, &mut scratch, &mut Vec::new());
        assert_eq!(substeps, 1, "expected 1 substep at ~1 km spacing, got {substeps}");
    }

    /// Hard rock (granite: low k, high sc) retains steeper slopes than soft
    /// rock (red shale: high k, low sc) under `threshold_slopes` and
    /// `stream_power`, and both runs are bit-for-bit deterministic.
    #[test]
    fn hard_rock_retains_steeper_slopes_than_soft_rock() {
        use sim_detail::tables::MaterialId;

        let granite = MaterialId::of("core:granite").props();
        let shale = MaterialId::of("core:red_shale").props();
        assert!(granite.k < shale.k, "granite k should be lower than shale k");
        assert!(granite.sc > shale.sc, "granite sc should be higher than shale sc");

        let space = crate::grid::uniform(3, 1);
        let n = space.len();
        let r = 6.371e6;
        let sea = 0.0;
        let s_ref = 0.1;
        let w_rock = 0.5;
        let ref_km = 60.0;
        let scale_exp = 0.5;

        // Place a steep spire at leaf 0 above a sea-level base, tall enough
        // to engage `threshold_slopes` for both rocks on a coarse grid.
        let run = |mat_k: f64, mat_sc: f64| -> (f64, f64) {
            let mut h = vec![0.0; n];
            h[0] = 500_000.0;
            let mut stack: Vec<u32> = (1..n as u32).collect();
            stack.push(0);
            let mut per_face = Vec::new();
            let s_cell = (s_ref + (mat_sc - s_ref) * w_rock).clamp(0.01, 5.0);
            let s_leaf = vec![s_cell; n];
            threshold_slopes(&space, &mut h, &stack, sea, r, s_ref, Some(&s_leaf), ref_km, scale_exp, &mut per_face);
            let after_threshold = h[0];

            let mut flow = Flow::new(n);
            flow.receiver[0] = 1;
            flow.receiver_dist_m.fill(100_000.0);
            flow.stack = stack;
            flow.filled = h.clone();
            flow.erosive_discharge.fill(1e6);
            let erod = vec![mat_k.powf_d(w_rock); n];
            stream_power(&mut h, &flow, sea, 5e-5, &erod, 0.4, 1e5);
            (after_threshold, h[0])
        };

        let (g_thr_a, g_end_a) = run(granite.k, granite.sc);
        let (g_thr_b, g_end_b) = run(granite.k, granite.sc);
        let (s_thr, s_end) = run(shale.k, shale.sc);

        assert_eq!((g_thr_a, g_end_a), (g_thr_b, g_end_b), "erosion must be deterministic");
        assert!(g_thr_a < 500_000.0 && s_thr < 500_000.0, "both rocks should engage threshold_slopes");
        assert!(
            g_thr_a > s_thr,
            "granite threshold height ({g_thr_a}) should exceed shale ({s_thr})"
        );
        assert!(
            g_end_a > s_end,
            "granite final height ({g_end_a}) should exceed shale ({s_end})"
        );
    }
}
