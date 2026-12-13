//! Flow routing: priority-flood lake filling, steepest-descent (D8)
//! receivers on the filled surface, discharge and the lakes' water balance.
//! The network feeds erosion (`erosion.rs`) and the rivers drawn by the app.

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

    /// Incrementally remap `touch` across a refinement pass so `touch_for`
    /// stays O(changed) instead of rebuilding all leaves' D8 stencils.
    fn remap_touch(&mut self, remap: &sim_space::Remap, space: &Space, old_to_new: &[u32]) {
        if self.touch_keys.as_slice() != remap.old_keys.as_slice() {
            return;
        }
        use sim_space::Origin;
        let n = space.len();
        let pos = space.samples();
        let mut new_start = Vec::with_capacity(n + 1);
        let mut new_touch = Vec::with_capacity(self.touch.len() + 256);
        new_start.push(0u32);
        for (i, &o) in remap.origin.iter().enumerate() {
            let reused = match o {
                Origin::Same { old } => {
                    let ou = old as usize;
                    let slice = &self.touch[self.touch_start[ou] as usize..self.touch_start[ou + 1] as usize];
                    if slice.iter().all(|&(j, _)| old_to_new[j as usize] != u32::MAX) {
                        for &(j, d) in slice {
                            new_touch.push((old_to_new[j as usize], d));
                        }
                        true
                    } else {
                        false
                    }
                }
                Origin::Child { .. } | Origin::Merged { .. } => false,
            };
            if !reused {
                for j in space.touching(i) {
                    let d = crate::geom::length(crate::geom::sub(pos[i], pos[j as usize]));
                    new_touch.push((j, 2.0 * (d * 0.5).min(1.0).asin_d()));
                }
            }
            new_start.push(new_touch.len() as u32);
        }
        self.touch_start = new_start;
        self.touch = new_touch;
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

    /// Incrementally remap `self` across a refinement pass so the current tick's
    /// erosion has valid drainage before the end-of-tick `route()` runs.
    pub fn remap(&mut self, remap: &sim_space::Remap, space: &Space, elev: &[f64]) {
        use sim_space::Origin;
        let n = remap.origin.len();
        let mut old_to_new = vec![u32::MAX; remap.old_keys.len()];
        for (i, &o) in remap.origin.iter().enumerate() {
            if let Origin::Same { old } = o {
                old_to_new[old as usize] = i as u32;
            }
        }
        self.scratch.remap_touch(remap, space, &old_to_new);
        let mut receiver = vec![0u32; n];
        let mut receiver_dist_m = vec![1.0; n];
        let mut discharge = vec![0.0; n];
        let mut erosive_discharge = vec![0.0; n];
        let mut lake_fraction = vec![0.0; n];
        let mut filled = vec![0.0; n];
        let origin = &remap.origin;
        let old = &*self;
        (
            (receiver.par_iter_mut(), receiver_dist_m.par_iter_mut(), discharge.par_iter_mut()).into_par_iter(),
            (erosive_discharge.par_iter_mut(), lake_fraction.par_iter_mut(), filled.par_iter_mut()).into_par_iter(),
        )
            .into_par_iter()
            .enumerate()
            .for_each(|(i, ((rec, rdist, dis), (edis, lf, fl)))| match origin[i] {
                Origin::Same { old: o } => {
                    let ou = o as usize;
                    let nr = old_to_new[old.receiver[ou] as usize];
                    *rec = if nr != u32::MAX { nr } else { i as u32 };
                    *rdist = old.receiver_dist_m[ou];
                    *dis = old.discharge[ou];
                    *edis = old.erosive_discharge[ou];
                    *lf = old.lake_fraction[ou];
                    *fl = old.filled[ou];
                }
                Origin::Child { parent, .. } => {
                    let pu = parent as usize;
                    *rec = i as u32;
                    *dis = 0.25 * old.discharge[pu];
                    *edis = 0.25 * old.erosive_discharge[pu];
                    *lf = old.lake_fraction[pu];
                    *fl = elev[i];
                }
                Origin::Merged { first } => {
                    let f = first as usize;
                    *rec = i as u32;
                    *dis = old.discharge[f..f + 4].iter().sum();
                    *edis = old.erosive_discharge[f..f + 4].iter().sum();
                    *lf = 0.25 * old.lake_fraction[f..f + 4].iter().sum::<f64>();
                    *fl = elev[i];
                }
            });
        let mut stack: Vec<u32> = (0..n as u32).collect();
        stack.par_sort_unstable_by(|&a, &b| filled[a as usize].total_cmp(&filled[b as usize]).then(a.cmp(&b)));
        self.receiver = receiver;
        self.receiver_dist_m = receiver_dist_m;
        self.discharge = discharge;
        self.erosive_discharge = erosive_discharge;
        self.lake_fraction = lake_fraction;
        self.filled = filled;
        self.stack = stack;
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
}
