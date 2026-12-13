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
    /// Steepest slope rivers can build by depositing (alluvial fans and plains).
    pub alluvial_slope: f64,
    /// Marine sediment builds up to this depth below sea level (delta top / shelf).
    pub marine_depth_m: f64,
    /// How many cells seaward sediment can travel before it is lost to the deep ocean.
    pub marine_hops: u32,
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
    sea: f64,
    dt: f64,
    d: &Deposition,
) -> f64 {
    let n = h.len();
    let mut qs = vec![0.0; n]; // m³/yr arriving from upstream
    let mut marine: Vec<(usize, f64)> = Vec::new();
    for &i in flow.stack.iter().rev() {
        let i = i as usize;
        let load = qs[i] + (before[i] - h[i]).max(0.0) * area_m2[i] / dt;
        if load <= 0.0 {
            continue;
        }
        if h[i] <= sea {
            marine.push((i, load));
            continue;
        }
        let r = flow.receiver[i] as usize;
        let room = if r == i {
            f64::INFINITY // closed basin: everything settles here
        } else {
            let cap = (h[r].max(sea) + d.alluvial_slope * flow.receiver_dist_m[i]).max(flow.filled[i]);
            (cap - h[i]).max(0.0)
        };
        // Measure against the surface the drainage network was built on,
        // not the freshly incised bed, or every cutting channel looks like a lake.
        let lake_depth = flow.filled[i] - before[i];
        let rate = if lake_depth > d.lake_min_depth_m {
            // Still water: the lake traps most of what flows in.
            d.lake_trap * load / area_m2[i]
        } else {
            d.g * load / flow.erosive_discharge[i].max(1e-9)
        };
        let dz = (rate * dt).min(load * dt / area_m2[i]).min(room);
        h[i] += dz;
        if r != i {
            qs[r] += load - dz * area_m2[i] / dt;
        }
    }

    // Marine: fill toward the delta top, pass the rest to the deepest
    // neighboring ocean cell, for a limited number of hops.
    let top = sea - d.marine_depth_m;
    let mut lost = 0.0;
    for hop in 0..=d.marine_hops {
        let mut next = Vec::new();
        for (c, load) in marine {
            let dz = (load * dt / area_m2[c]).min((top - h[c]).max(0.0));
            h[c] += dz;
            let rest = load - dz * area_m2[c] / dt;
            if rest <= 0.0 {
                continue;
            }
            let deeper = space.adjacent(c).filter(|&j| h[j] < h[c]).min_by(|&a, &b| h[a].total_cmp(&h[b]));
            match deeper {
                Some(j) if hop < d.marine_hops => next.push((j, rest)),
                _ => lost += rest * dt,
            }
        }
        marine = next;
    }
    lost
}

/// Landsliding: no land cell may stand more than `s_crit` (slope, m/m) above
/// any neighbor. One pass in stack order (lowest cells first) settles a whole
/// mountain range. The critical slope depends on the grid scale; it is far
/// gentler at 60 km than on a real hillside.
pub fn threshold_slopes(space: &Space, h: &mut [f64], stack: &[u32], sea: f64, radius_m: f64, s_crit: f64) {
    for &i in stack {
        let i = i as usize;
        if h[i] <= sea {
            continue;
        }
        let mut cap = h[i];
        for nb in space.neighbours(i) {
            cap = cap.min(h[nb.leaf as usize].max(sea) + s_crit * nb.dist * radius_m);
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
/// finite volumes: across each face the flux is `κ · Δh · length / dist`
/// (true face lengths and sample distances, so no grid shape is assumed),
/// divided by the leaf's area. Faces where both leaves are above `sea` use
/// `kappa` (soil creep); faces touching the sea floor use `kappa_marine`,
/// which is much weaker, so coasts keep their continental slopes. Σ h·area
/// is conserved exactly up to rounding.
#[allow(clippy::too_many_arguments)]
pub fn diffuse(
    space: &Space,
    h: &mut [f64],
    area_m2: &[f64],
    sea: f64,
    kappa: f64,
    kappa_marine: f64,
    dt: f64,
    scratch: &mut Vec<f64>,
) {
    let kmax = kappa.max(kappa_marine);
    if kmax <= 0.0 {
        return;
    }
    let n = space.len();
    let rate_max = (0..n)
        .map(|i| kmax * space.neighbours(i).iter().map(|nb| nb.length / nb.dist).sum::<f64>() / area_m2[i])
        .fold(0.0, f64::max);
    let substeps = (dt * rate_max / 0.4).ceil().max(1.0);
    let dts = dt / substeps;
    scratch.resize(n, 0.0);
    for _ in 0..substeps as usize {
        let src = &*h;
        scratch.par_iter_mut().enumerate().for_each(|(i, out)| {
            let hi = src[i];
            let s: f64 = space
                .neighbours(i)
                .iter()
                .map(|nb| {
                    let hj = src[nb.leaf as usize];
                    let k = if hi > sea && hj > sea { kappa } else { kappa_marine };
                    k * (hj - hi) * nb.length / nb.dist
                })
                .sum();
            *out = hi + dts * s / area_m2[i];
        });
        h.copy_from_slice(scratch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Diffusion by face fluxes conserves Σ h·area (closed tree, no sea).
    #[test]
    fn diffusion_conserves_volume() {
        let space = crate::grid::uniform(4, 3);
        let r = 6.371e6;
        let area: Vec<f64> = space.areas().iter().map(|a| a * r * r).collect();
        let noise = crate::noise::Noise::new(3);
        let mut h: Vec<f64> = space.samples().iter().map(|&p| 2000.0 + 1500.0 * noise.fbm(crate::geom::scale(p, 3.0), 4)).collect();
        let total = |h: &[f64]| h.iter().zip(&area).map(|(h, a)| h * a).sum::<f64>();
        let before = total(&h);
        let spread = |h: &[f64]| h.iter().cloned().fold(f64::MIN, f64::max) - h.iter().cloned().fold(f64::MAX, f64::min);
        let s0 = spread(&h);
        let mut scratch = Vec::new();
        diffuse(&space, &mut h, &area, -1e9, 1e6, 1e6, 1e5, &mut scratch);
        let after = total(&h);
        assert!(((after - before) / before).abs() < 1e-12, "volume {before} -> {after}");
        assert!(spread(&h) < s0, "diffusion should smooth");
    }
}
