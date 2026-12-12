//! Landscape evolution: flow routing with lake filling, implicit stream-power
//! incision (Braun & Willett 2013), and hillslope diffusion.

use crate::dmath::DetMath;
use rayon::prelude::*;

use sim_space::Space;

/// Drainage network for the current surface.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Flow {
    /// Steepest-descent receiver of each cell; a cell that drains nowhere
    /// (ocean, or a base cell) is its own receiver.
    pub receiver: Vec<u32>,
    /// Distance to the receiver in meters.
    pub receiver_dist_m: Vec<f64>,
    /// Cells ordered so every receiver comes before its donors.
    pub stack: Vec<u32>,
    /// Surface with depressions filled: `filled - elevation` is lake depth.
    pub filled: Vec<f64>,
    /// Water discharge through each cell, m³/yr (after lake evaporation).
    pub discharge: Vec<f64>,
    /// Discharge that drives erosion and sediment transport: the real
    /// discharge, but never less than the accumulated floor runoff (rare
    /// floods still cut deserts).
    pub erosive_discharge: Vec<f64>,
    /// Fraction of each depression cell under water: inflow ÷ the cell's
    /// open-water evaporation, capped at 1. The rest is dry basin floor
    /// (playa, salt flat).
    pub lake_fraction: Vec<f64>,
    /// `route`'s working buffers (not state).
    #[serde(skip)]
    scratch: RouteScratch,
}

/// Working buffers for `route`, kept between calls so a step doesn't
/// allocate (and fault in) fresh arrays. Not part of the state: never
/// serialized, and a clone starts empty.
#[derive(Default)]
struct RouteScratch {
    closed: Vec<bool>,
    seeds: Vec<(f64, usize)>,
    /// The flood's buckets: the top of each bucket's last-in-first-out
    /// list, and the next cell down from each cell.
    top: Vec<u32>,
    next: Vec<u32>,
    /// Donors of each cell, in index order, as compressed rows.
    donor_start: Vec<u32>,
    fill_at: Vec<u32>,
    donors: Vec<u32>,
    /// The receiver stencil: every leaf's neighbours across an edge or a
    /// corner (D8 on the cube tree), as compressed rows with their arc
    /// distances (radians), built for the space whose leaf keys are
    /// `touch_keys` and rebuilt when the tree changes.
    touch_keys: Vec<sim_space::Key>,
    touch_start: Vec<u32>,
    touch: Vec<(u32, f64)>,
}

impl RouteScratch {
    /// Make the receiver stencil current for `space`.
    fn touch_for(&mut self, space: &Space) {
        if self.touch_keys.as_slice() == space.keys() {
            return;
        }
        let pos = space.samples();
        let rows: Vec<Vec<(u32, f64)>> = (0..space.len())
            .into_par_iter()
            .map(|i| {
                space
                    .touching(i)
                    .into_iter()
                    .map(|j| {
                        let d = crate::geom::length(crate::geom::sub(pos[i], pos[j as usize]));
                        (j, 2.0 * (d * 0.5).min(1.0).asin_d())
                    })
                    .collect()
            })
            .collect();
        self.touch_start.clear();
        self.touch.clear();
        self.touch_start.push(0);
        for r in rows {
            self.touch.extend(r);
            self.touch_start.push(self.touch.len() as u32);
        }
        self.touch_keys.clear();
        self.touch_keys.extend_from_slice(space.keys());
    }
}

impl Clone for RouteScratch {
    fn clone(&self) -> Self {
        RouteScratch::default()
    }
}

impl Flow {
    pub fn new(n: usize) -> Self {
        Flow {
            receiver: (0..n as u32).collect(),
            receiver_dist_m: vec![0.0; n],
            stack: Vec::with_capacity(n),
            filled: vec![0.0; n],
            discharge: vec![0.0; n],
            erosive_discharge: vec![0.0; n],
            lake_fraction: vec![0.0; n],
            scratch: RouteScratch::default(),
        }
    }

    /// Depth of the depression at a cell (0 outside depressions).
    pub fn basin_depth(&self, i: usize, h: &[f64]) -> f64 {
        (self.filled[i] - h[i]).max(0.0)
    }
}

/// Lake water-balance inputs for `route`.
#[derive(Clone, Copy)]
pub struct LakeBalance<'a> {
    /// Floor runoff per cell for erosion only, m³/yr (not real water).
    pub erosive_floor_m3_yr: &'a [f64],
    /// Open-water evaporation from each cell if it were lake, m³/yr.
    pub evaporation_m3_yr: &'a [f64],
    /// Height resolution of the flood's bucket queue, m.
    pub flood_bucket_m: f64,
    /// Depressions shallower than this are river flats, not lakes.
    pub min_depth_m: f64,
}


/// Build the drainage network: priority-flood from the coast (filling lakes),
/// pick steepest-descent receivers on the filled surface, accumulate discharge.
/// `fill_eps` is the small rise forced across filled lakes, so every land cell
/// has a strictly lower neighbor to drain into.
///
/// Lake water balance: water crossing a depression evaporates from each cell
/// of it. Where inflow runs out the rest of the basin is dry, and a basin
/// whose inflow is all evaporated passes nothing downstream (endorheic, like
/// the Caspian or the Great Basin).
#[allow(clippy::too_many_arguments)]
pub fn route(
    space: &Space,
    h: &[f64],
    sea: f64,
    runoff: &[f64],
    lakes: LakeBalance,
    radius_m: f64,
    fill_eps: f64,
    flow: &mut Flow,
) {
    let n = space.len();
    let Flow { receiver, receiver_dist_m, filled, discharge, erosive_discharge, stack, lake_fraction, scratch } = flow;
    scratch.touch_for(space);
    let RouteScratch { closed, seeds, top, next, donor_start, fill_at, donors, touch_start, touch, .. } = scratch;
    let (touch_start, touch) = (&*touch_start, &*touch);

    // Ocean cells are closed at their own height, and those touching land
    // seed the flood, in index order.
    closed.clear();
    closed.resize(n, false);
    seeds.clear();
    for i in 0..n {
        if h[i] <= sea {
            closed[i] = true;
            filled[i] = h[i];
            if space.adjacent(i).any(|j| h[j] > sea) {
                seeds.push((sea, i));
            }
        }
    }
    if seeds.is_empty() && !closed.iter().any(|&c| c) {
        // No ocean: everything drains to the lowest cell.
        let lo = (0..n).min_by(|&a, &b| h[a].total_cmp(&h[b])).unwrap_or(0);
        closed[lo] = true;
        filled[lo] = h[lo];
        seeds.push((h[lo], lo));
    }

    // Priority flood with a bucket queue (O(1) per cell). Pop order only
    // needs to be approximately lowest-first: every cell's filled level is
    // strictly above the cell it was reached from, whatever the order, so
    // every land cell keeps a strictly lower neighbour to drain into. The
    // downstream order is built exactly from the receivers afterwards.
    // The pop order sets the filled levels, so it is part of the result.
    // Each bucket is a last-in-first-out list threaded through `next` (a
    // cell is pushed at most once): it pops in the same order as a vector
    // per bucket, without allocating one.
    const NONE: u32 = u32::MAX;
    let bucket_m = lakes.flood_bucket_m.max(1e-6);
    let mut base = f64::INFINITY;
    for &(key, _) in seeds.iter() {
        base = base.min(key);
    }
    let bucket_of = |key: f64| ((key - base) / bucket_m).max(0.0) as usize;
    let push = |top: &mut Vec<u32>, next: &mut [u32], key: f64, idx: usize| {
        let b = bucket_of(key);
        if b >= top.len() {
            top.resize(b + 1, NONE);
        }
        next[idx] = top[b];
        top[b] = idx as u32;
    };
    top.clear();
    next.resize(n, NONE);
    for &(key, i) in seeds.iter() {
        push(top, next, key, i);
    }
    let mut cursor = 0;
    while cursor < top.len() {
        let idx = top[cursor];
        if idx == NONE {
            cursor += 1;
            continue;
        }
        let c = idx as usize;
        top[cursor] = next[c];
        let key = filled[c];
        for j in space.adjacent(c) {
            if !closed[j] {
                closed[j] = true;
                let f = h[j].max(key + fill_eps);
                filled[j] = f;
                push(top, next, f, j);
                // Pushes never land below the cursor (keys only rise), but
                // a same-bucket push must be revisited.
            }
        }
    }

    let filled = &*filled;
    receiver
        .par_iter_mut()
        .zip(receiver_dist_m.par_iter_mut())
        .enumerate()
        .for_each(|(i, (r, d))| {
            *r = i as u32;
            *d = 0.0;
            if h[i] <= sea {
                return;
            }
            // Steepest descent over the 8 leaves touching at an edge or a
            // corner (D8): edge-only routing zig-zags on the cube grid.
            let mut best_s = 0.0;
            for &(j, dist) in &touch[touch_start[i] as usize..touch_start[i + 1] as usize] {
                let s = (filled[i] - filled[j as usize]) / dist;
                if s > best_s {
                    best_s = s;
                    *r = j;
                    *d = dist * radius_m;
                }
            }
        });

    // Downstream order: breadth-first from the outlets up the receiver tree,
    // so every receiver comes before its donors. A cell's donors are taken
    // in index order.
    let receiver = &*receiver;
    donor_start.clear();
    donor_start.resize(n + 1, 0);
    for (i, &r) in receiver.iter().enumerate() {
        if r as usize != i {
            donor_start[r as usize + 1] += 1;
        }
    }
    for i in 0..n {
        donor_start[i + 1] += donor_start[i];
    }
    fill_at.clear();
    fill_at.extend_from_slice(donor_start);
    donors.resize(donor_start[n] as usize, 0);
    for (i, &r) in receiver.iter().enumerate() {
        if r as usize != i {
            donors[fill_at[r as usize] as usize] = i as u32;
            fill_at[r as usize] += 1;
        }
    }
    stack.clear();
    stack.extend((0..n as u32).filter(|&i| receiver[i as usize] == i));
    let mut head = 0;
    while head < stack.len() {
        let c = stack[head] as usize;
        head += 1;
        stack.extend_from_slice(&donors[donor_start[c] as usize..donor_start[c + 1] as usize]);
    }

    discharge.copy_from_slice(runoff);
    // Accumulate the erosion floor separately (it is not real water).
    erosive_discharge.copy_from_slice(lakes.erosive_floor_m3_yr);
    for &i in stack.iter().rev() {
        let i = i as usize;
        lake_fraction[i] = 0.0;
        if h[i] > sea && filled[i] - h[i] > lakes.min_depth_m {
            let evap = lakes.evaporation_m3_yr[i];
            lake_fraction[i] = if evap > 0.0 { (discharge[i] / evap).min(1.0) } else if discharge[i] > 0.0 { 1.0 } else { 0.0 };
            discharge[i] = (discharge[i] - evap).max(0.0);
        }
        let r = receiver[i] as usize;
        if r != i {
            discharge[r] += discharge[i];
            erosive_discharge[r] += erosive_discharge[i];
        }
    }
    for (e, &q) in erosive_discharge.iter_mut().zip(discharge.iter()) {
        *e = e.max(q);
    }
}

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

    #[test]
    fn stack_orders_receivers_first() {
        let space = crate::grid::uniform(4, 7);
        let noise = crate::noise::Noise::new(7);
        let h: Vec<f64> = space.samples().iter().map(|&p| 1000.0 * noise.fbm(crate::geom::scale(p, 2.0), 5)).collect();
        let runoff = vec![1.0; space.len()];
        let mut flow = Flow::new(space.len());
        let no_evap = vec![0.0; space.len()];
        let lakes =
            LakeBalance { erosive_floor_m3_yr: &no_evap, evaporation_m3_yr: &no_evap, flood_bucket_m: 1.0, min_depth_m: 1.0 };
        route(&space, &h, 0.0, &runoff, lakes, 6.371e6, 1e-3, &mut flow);

        assert_eq!(flow.stack.len(), space.len());
        let mut seen = vec![false; space.len()];
        for &i in &flow.stack {
            let r = flow.receiver[i as usize];
            assert!(r == i || seen[r as usize], "receiver {r} after donor {i}");
            seen[i as usize] = true;
        }
        // All water ends up in the ocean.
        let land_runoff: f64 = (0..space.len()).filter(|&i| h[i] > 0.0).count() as f64;
        let into_ocean: f64 = (0..space.len())
            .filter(|&i| h[i] <= 0.0)
            .map(|i| flow.discharge[i] - 1.0)
            .sum();
        assert!((land_runoff - into_ocean).abs() < 1e-6);
    }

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
