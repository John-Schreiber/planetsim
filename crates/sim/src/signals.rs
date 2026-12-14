//! Stored-refinement signals (0d plan §3.3).
//!
//! One source of truth: every signal referenced by `refinement.toml` is
//! registered here by id (`SIGNALS`) and computed in physical units (m, km,
//! m³/s) that do not change when a leaf splits.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::LazyLock;

use rayon::prelude::*;
use sim_space::{RefineConfig, Space, Transfer};

use crate::dmath::DetMath;
use crate::geom::{length, sub};
use crate::tectonics::Boundary;
use crate::units::SECONDS_PER_YEAR;
use crate::world::World;

/// Registered signal ids, in index order. Every criterion in `refinement.toml`
/// binds to an index in this table.
pub const SIGNALS: [&str; 8] = [
    "core:relief",
    "core:discharge",
    "core:coast_distance",
    "core:boundary_distance",
    "core:ice",
    "core:ice_margin",
    "core:glaciated",
    "core:mark_count",
];

pub const SIG_RELIEF: usize = 0;
pub const SIG_DISCHARGE: usize = 1;
pub const SIG_COAST_DISTANCE: usize = 2;
pub const SIG_BOUNDARY_DISTANCE: usize = 3;
pub const SIG_ICE: usize = 4;
pub const SIG_ICE_MARGIN: usize = 5;
pub const SIG_GLACIATED: usize = 6;
pub const SIG_MARK_COUNT: usize = 7;

/// Physical window radius for local relief, km.
pub const RELIEF_WINDOW_KM: f64 = 40.0;
/// Maximum Dijkstra reach for `coast_distance`, km (beyond this, returns
/// `COAST_CAP_KM`; must exceed `refinement.toml`'s `coast` `coarsen_above` = 75 km).
const COAST_CAP_KM: f64 = 100.0;
/// Maximum Dijkstra reach for `boundary_distance`, km (beyond this, returns
/// `BOUNDARY_CAP_KM`; must exceed `refinement.toml`'s `plate_boundary` `coarsen_above` = 150 km).
const BOUNDARY_CAP_KM: f64 = 180.0;

static CONFIG: LazyLock<(RefineConfig, Vec<usize>)> = LazyLock::new(|| {
    let cfg = RefineConfig::load().unwrap_or_else(|e| panic!("refinement.toml: {e}"));
    let binding = cfg.bind(&SIGNALS).unwrap_or_else(|e| panic!("refinement.toml signal binding failed: {}", e.join("; ")));
    (cfg, binding)
});

/// The loaded `refinement.toml` table.
pub fn config() -> &'static RefineConfig {
    &CONFIG.0
}

/// Criterion → [`SIGNALS`] index binding for [`config`].
pub fn binding() -> &'static [usize] {
    &CONFIG.1
}

/// Great-circle distance in km between two unit vectors.
#[inline]
fn dist_km(a: [f64; 3], b: [f64; 3], radius_km: f64) -> f64 {
    2.0 * (length(sub(a, b)) * 0.5).min(1.0).asin_d() * radius_km
}

/// Height range (m) within [`RELIEF_WINDOW_KM`] around leaf `i`.
/// When all immediate neighbours sit further than `RELIEF_WINDOW_KM` (coarse
/// leaves), scales `|h[j] - h[i]|` by `RELIEF_WINDOW_KM / d_ij` so a constant
/// slope produces the same physical relief before and after a split.
pub fn relief_at(space: &Space, elev: &[f64], i: usize, radius_km: f64) -> f64 {
    let h0 = elev[i];
    let p0 = space.sample_pos(i);
    let mut lo = h0;
    let mut hi = h0;
    let mut any_in_window = false;
    let mut scaled_max = 0.0f64;

    // Small local BFS within RELIEF_WINDOW_KM (capped at 64 visited leaves for safety).
    let mut stack = [0usize; 64];
    let mut visited = [0usize; 64];
    let mut sp = 0usize;
    let mut nv = 1usize;
    visited[0] = i;

    for nb in space.neighbours(i) {
        let j = nb.leaf as usize;
        let d = nb.dist * radius_km;
        if d <= RELIEF_WINDOW_KM {
            any_in_window = true;
            let hj = elev[j];
            lo = lo.min(hj);
            hi = hi.max(hj);
            if nv < 64 {
                visited[nv] = j;
                nv += 1;
                if sp < 64 {
                    stack[sp] = j;
                    sp += 1;
                }
            }
        } else if d > 0.0 {
            let s = (elev[j] - h0).abs() * (RELIEF_WINDOW_KM / d);
            scaled_max = scaled_max.max(s);
        }
    }

    while sp > 0 && nv < 64 {
        sp -= 1;
        let u = stack[sp];
        for nb in space.neighbours(u) {
            let v = nb.leaf as usize;
            if visited[..nv].contains(&v) {
                continue;
            }
            let d = dist_km(p0, space.sample_pos(v), radius_km);
            if d <= RELIEF_WINDOW_KM {
                let hv = elev[v];
                lo = lo.min(hv);
                hi = hi.max(hv);
                if nv < 64 {
                    visited[nv] = v;
                    nv += 1;
                    if sp < 64 {
                        stack[sp] = v;
                        sp += 1;
                    }
                }
            }
        }
    }

    if any_in_window { (hi - lo).max(scaled_max) } else { scaled_max }
}

/// Bounded multi-source Dijkstra in km from `sources` on `space`, capped at `cap_km`.
/// When `cap_filter` is `Some((center, cos_r))`, skips nodes outside that
/// spherical cap (bit-identical for any target leaf whose distance to the cap
/// boundary is at least `cap_km`).
fn bounded_distance_km(
    space: &Space,
    sources: &[usize],
    radius_km: f64,
    cap_km: f64,
    cap_filter: Option<([f64; 3], f64)>,
) -> Vec<f64> {
    let n = space.len();
    let mut dist = vec![cap_km; n];
    if sources.is_empty() {
        return dist;
    }
    let in_cap = |u: usize| match cap_filter {
        None => true,
        Some((c, cos_r)) => {
            let p = space.sample_pos(u);
            p[0] * c[0] + p[1] * c[1] + p[2] * c[2] >= cos_r
        }
    };
    let mut heap = BinaryHeap::new();
    for &s in sources {
        if in_cap(s) {
            dist[s] = 0.0;
            heap.push(Reverse((0u64, s as u32)));
        }
    }
    while let Some(Reverse((bits, u))) = heap.pop() {
        let du = f64::from_bits(bits);
        if du > dist[u as usize] {
            continue;
        }
        for nb in space.neighbours(u as usize) {
            let v = nb.leaf as usize;
            let dv = du + nb.dist * radius_km;
            if dv < dist[v] && in_cap(v) {
                dist[v] = dv;
                heap.push(Reverse((dv.to_bits(), v as u32)));
            }
        }
    }
    dist
}

/// Spherical bounding cap `(unit_center, max_angle_rad)` enclosing `leaves`.
fn bounding_cap(space: &Space, leaves: &[usize]) -> Option<([f64; 3], f64)> {
    if leaves.is_empty() {
        return None;
    }
    let mut sum = [0.0; 3];
    for &i in leaves {
        let p = space.sample_pos(i);
        sum[0] += p[0];
        sum[1] += p[1];
        sum[2] += p[2];
    }
    let len = (sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2]).sqrt();
    if len < 1e-6 {
        return None;
    }
    let c = [sum[0] / len, sum[1] / len, sum[2] / len];
    let mut min_dot = 1.0f64;
    for &i in leaves {
        let p = space.sample_pos(i);
        let d = (p[0] * c[0] + p[1] * c[1] + p[2] * c[2]).clamp(-1.0, 1.0);
        min_dot = min_dot.min(d);
    }
    Some((c, min_dot.acos_d()))
}

/// Distance in km from every leaf to the nearest shoreline leaf (land adjacent
/// to sea or sea adjacent to land), capped at [`COAST_CAP_KM`].
pub fn coast_distance_km(space: &Space, elev: &[f64], sea: f64, radius_km: f64) -> Vec<f64> {
    coast_distance_km_in_cap(space, elev, sea, radius_km, None)
}

fn coast_distance_km_in_cap(
    space: &Space,
    elev: &[f64],
    sea: f64,
    radius_km: f64,
    cap: Option<([f64; 3], f64)>,
) -> Vec<f64> {
    let sources: Vec<usize> = (0..space.len())
        .into_par_iter()
        .filter(|&i| {
            if let Some((c, cos_r)) = cap {
                let p = space.sample_pos(i);
                if p[0] * c[0] + p[1] * c[1] + p[2] * c[2] < cos_r {
                    return false;
                }
            }
            let land = elev[i] > sea;
            space.neighbours(i).iter().any(|nb| (elev[nb.leaf as usize] > sea) != land)
        })
        .collect();
    bounded_distance_km(space, &sources, radius_km, COAST_CAP_KM, cap)
}

/// Distance in km on the crust grid to the nearest active plate boundary,
/// capped at [`BOUNDARY_CAP_KM`].
pub fn boundary_distance_grid_km(crust_space: &Space, boundary: &[Boundary], radius_km: f64) -> Vec<f64> {
    boundary_distance_grid_km_in_cap(crust_space, boundary, radius_km, None)
}

fn boundary_distance_grid_km_in_cap(
    crust_space: &Space,
    boundary: &[Boundary],
    radius_km: f64,
    cap: Option<([f64; 3], f64)>,
) -> Vec<f64> {
    let sources: Vec<usize> = boundary
        .iter()
        .enumerate()
        .filter_map(|(n, b)| {
            if *b == Boundary::Interior {
                return None;
            }
            if let Some((c, cos_r)) = cap {
                let p = crust_space.sample_pos(n);
                if p[0] * c[0] + p[1] * c[1] + p[2] * c[2] < cos_r {
                    return None;
                }
            }
            Some(n)
        })
        .collect();
    bounded_distance_km(crust_space, &sources, radius_km, BOUNDARY_CAP_KM, cap)
}

/// Evaluate all registered signals for each leaf index in `leaves`.
pub fn evaluate(world: &World, transfer: &Transfer, leaves: &[usize]) -> Vec<[f64; SIGNALS.len()]> {
    let radius_km = world.params.radius_m / 1000.0;
    let elev = world.elevation();
    let sea = world.params.sea_level_m;
    // Expand the chunk's bounding cap by each Dijkstra reach + a small node-size
    // safety margin so every leaf in `leaves` gets the exact full-planet distance.
    let cap = bounding_cap(&world.space, leaves);
    let expand = |reach_km: f64| -> Option<([f64; 3], f64)> {
        let (c, ang) = cap?;
        let r = ang + (reach_km + 200.0) / radius_km;
        if r >= std::f64::consts::PI { None } else { Some((c, r.cos_d())) }
    };
    let coast_cap = expand(COAST_CAP_KM);
    let bound_cap = expand(BOUNDARY_CAP_KM);
    let (coast_km, bound_grid_km) = rayon::join(
        || coast_distance_km_in_cap(&world.space, elev, sea, radius_km, coast_cap),
        || boundary_distance_grid_km_in_cap(&world.crust_grid.space, &world.plates.boundary, radius_km, bound_cap),
    );
    let discharge = &world.flow.discharge;
    let ice = world.ice();
    let cover_m = world.params.ice.cover_m;
    let vel = &world.cryosphere.velocity;

    leaves
        .par_iter()
        .map(|&i| {
            let relief = relief_at(&world.space, elev, i, radius_km);
            let q_m3_s = discharge.get(i).copied().unwrap_or(0.0) / SECONDS_PER_YEAR;
            let c_km = coast_km[i];
            let b_km = bound_grid_km[transfer.node_of(i)];
            let ice_m = ice[i];
            let speed_m_yr = vel.get(i).map_or(0.0, |v| (v[0] * v[0] + v[1] * v[1]).sqrt());
            let ice_sig = ice_m + 10.0 * speed_m_yr;
            let ice_margin_sig = if ice_m > cover_m { relief + 5.0 * speed_m_yr } else { 0.0 };
            [relief, q_m3_s, c_km, b_km, ice_sig, ice_margin_sig, 0.0, 0.0]
        })
        .collect()
}

/// Evaluate signals during initial world creation (before plates, climate, and
/// routing exist): computes `relief` and `coast_distance`; other signals sit
/// safely outside their refine thresholds.
pub fn evaluate_initial(space: &Space, elev: &[f64], sea: f64, radius_m: f64) -> Vec<[f64; SIGNALS.len()]> {
    let radius_km = radius_m / 1000.0;
    let coast_km = coast_distance_km(space, elev, sea, radius_km);
    (0..space.len())
        .into_par_iter()
        .map(|i| {
            let relief = relief_at(space, elev, i, radius_km);
            [relief, 0.0, coast_km[i], BOUNDARY_CAP_KM, 0.0, 0.0, 0.0, 0.0]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refinement_toml_binds_all_signals() {
        let cfg = config();
        let b = binding();
        assert_eq!(b.len(), cfg.criteria.len());
        assert_eq!(cfg.max_level, 13);
        assert!(cfg.budget >= 98_304);
    }

    #[test]
    fn relief_is_stable_across_leaf_split() {
        let mut s = Space::uniform(5, 1, &sim_space::SpaceConfig::default());
        let r_km = 6371.0;
        // Linear ramp along x: slope = 20 m/km.
        let ramp = |sp: &Space| -> Vec<f64> { sp.samples().iter().map(|p| p[0] * r_km * 20.0).collect() };
        let h0 = ramp(&s);
        let probe = s.sample_pos(100);
        let r_before = relief_at(&s, &h0, 100, r_km);
        s.refine(|i, _| i == 100);
        let h1 = ramp(&s);
        let idx_after = s.locate(probe);
        let r_after = relief_at(&s, &h1, idx_after, r_km);
        let ratio = r_after / r_before.max(1e-9);
        assert!((0.6..1.6).contains(&ratio), "relief jumped on split: {r_before:.1} -> {r_after:.1}");
    }

    #[test]
    fn ice_criteria_separate_flat_interiors_from_mountain_glaciers() {
        let cfg = config();
        let ice_crit = &cfg.criteria.iter().find(|c| c.2.id == "ice").expect("ice criterion").2;
        let margin_crit = &cfg.criteria.iter().find(|c| c.2.id == "ice_margin").expect("ice_margin criterion").2;
        assert!(ice_crit.max_level >= 8 && ice_crit.max_level <= 9, "flat interior level {}", ice_crit.max_level);
        assert!(margin_crit.max_level >= 11 && margin_crit.max_level <= 13, "glaciated high relief level {}", margin_crit.max_level);
        assert!(margin_crit.priority > ice_crit.priority, "mountain glaciers/margins outrank flat interiors");

        // Flat ice-sheet interior: 2000 m ice, 10 m/yr speed, 80 m relief -> triggers `ice` only.
        let flat_ice = 2000.0 + 10.0 * 10.0;
        let flat_margin = 80.0 + 5.0 * 10.0;
        assert!(flat_ice > ice_crit.refine_above.unwrap());
        assert!(flat_margin < margin_crit.refine_above.unwrap());

        // Mountain glacier: 150 m ice, 40 m/yr speed, 900 m relief -> triggers `ice_margin` (level 13).
        let mtn_margin = 900.0 + 5.0 * 40.0;
        assert!(mtn_margin > margin_crit.refine_above.unwrap());
    }
}
