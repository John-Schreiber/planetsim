//! Landscape evolution: flow routing with lake filling, implicit stream-power
//! incision (Braun & Willett 2013), and hillslope diffusion.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use rayon::prelude::*;

use crate::mesh::Mesh;

/// Drainage network for the current surface.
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
    /// Water discharge through each cell, m³/yr.
    pub discharge: Vec<f64>,
}

impl Flow {
    pub fn new(n: usize) -> Self {
        Flow {
            receiver: (0..n as u32).collect(),
            receiver_dist_m: vec![0.0; n],
            stack: Vec::with_capacity(n),
            filled: vec![0.0; n],
            discharge: vec![0.0; n],
        }
    }
}

/// Min-heap entry for the priority flood.
#[derive(Clone, Copy)]
struct Entry {
    key: f64,
    idx: u32,
}
impl PartialEq for Entry {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Entry {}
impl PartialOrd for Entry {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Entry {
    fn cmp(&self, o: &Self) -> Ordering {
        // Reversed: BinaryHeap is a max-heap and we want the lowest first.
        o.key.total_cmp(&self.key).then_with(|| o.idx.cmp(&self.idx))
    }
}

/// Build the drainage network: priority-flood from the coast (filling lakes),
/// pick steepest-descent receivers on the filled surface, accumulate discharge.
/// `fill_eps` is the small rise forced across filled lakes, so every land cell
/// has a strictly lower neighbor to drain into.
pub fn route(mesh: &Mesh, h: &[f64], sea: f64, runoff: &[f64], radius_m: f64, fill_eps: f64, flow: &mut Flow) {
    let n = mesh.len();
    let mut closed = vec![false; n];
    let mut heap = BinaryHeap::new();
    flow.stack.clear();

    for i in 0..n {
        if h[i] <= sea {
            closed[i] = true;
            flow.filled[i] = h[i];
            flow.stack.push(i as u32);
            if mesh.neighbors(i).iter().any(|&j| h[j as usize] > sea) {
                heap.push(Entry { key: sea, idx: i as u32 });
            }
        }
    }
    if flow.stack.is_empty() {
        // No ocean: everything drains to the lowest cell.
        let lo = (0..n).min_by(|&a, &b| h[a].total_cmp(&h[b])).unwrap_or(0);
        closed[lo] = true;
        flow.filled[lo] = h[lo];
        heap.push(Entry { key: h[lo], idx: lo as u32 });
    }

    // Pop order is non-decreasing in `filled`, so pushing land cells to the
    // stack as they are popped puts every receiver before its donors.
    while let Some(Entry { key, idx }) = heap.pop() {
        let c = idx as usize;
        if h[c] > sea {
            flow.stack.push(idx);
        }
        for &j in mesh.neighbors(c) {
            let j = j as usize;
            if !closed[j] {
                closed[j] = true;
                let f = h[j].max(key + fill_eps);
                flow.filled[j] = f;
                heap.push(Entry { key: f, idx: j as u32 });
            }
        }
    }

    let Flow { receiver, receiver_dist_m, filled, discharge, stack } = flow;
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
            let mut best_s = 0.0;
            for (&j, &a) in mesh.neighbors(i).iter().zip(mesh.neighbor_angles(i)) {
                let s = (filled[i] - filled[j as usize]) / a;
                if s > best_s {
                    best_s = s;
                    *r = j;
                    *d = a * radius_m;
                }
            }
        });

    discharge.copy_from_slice(runoff);
    for &i in stack.iter().rev() {
        let r = receiver[i as usize];
        if r != i {
            discharge[r as usize] += discharge[i as usize];
        }
    }
}

/// Implicit stream-power incision, E = K q^m S, with n = 1. Unconditionally
/// stable, so time steps of 10–100 kyr are fine. Cells draining to the ocean
/// use sea level as their base level. Cells in lakes are not incised.
pub fn stream_power(h: &mut [f64], flow: &Flow, sea: f64, k: f64, m: f64, dt: f64) {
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
        let f = k * dt * flow.discharge[i].powf(m) / flow.receiver_dist_m[i];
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
}

/// Carry the rock eroded since `before` downstream as sediment and deposit it.
/// Deposition grows with sediment load and falls with discharge, so rivers
/// drop their load on low gradients, in lakes and at the coast. This makes
/// alluvial plains, lake infill and deltas, and keeps lowlands from being cut
/// as if they were bedrock. Returns the volume lost to the deep ocean (m³).
#[allow(clippy::too_many_arguments)]
pub fn deposit(
    mesh: &Mesh,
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
        let rate = d.g * load / flow.discharge[i].max(1e-9);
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
            let deeper = mesh.neighbors(c).iter().map(|&j| j as usize).filter(|&j| h[j] < h[c]).min_by(|&a, &b| h[a].total_cmp(&h[b]));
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
pub fn threshold_slopes(mesh: &Mesh, h: &mut [f64], stack: &[u32], sea: f64, radius_m: f64, s_crit: f64) {
    for &i in stack {
        let i = i as usize;
        if h[i] <= sea {
            continue;
        }
        let mut cap = h[i];
        for (&j, &a) in mesh.neighbors(i).iter().zip(mesh.neighbor_angles(i)) {
            cap = cap.min(h[j as usize].max(sea) + s_crit * a * radius_m);
        }
        h[i] = cap;
    }
}

/// Smooth a field over the mesh with `passes` rounds of neighbor averaging.
/// Approximates how an elastic lithosphere spreads a load over a flexural
/// wavelength (about 50–150 km for typical plates).
pub fn flexural_filter(mesh: &Mesh, field: &mut Vec<f64>, passes: u32, scratch: &mut Vec<f64>) {
    scratch.resize(field.len(), 0.0);
    for _ in 0..passes {
        let src = &*field;
        scratch.par_iter_mut().enumerate().for_each(|(i, out)| {
            let nb = mesh.neighbors(i);
            let s: f64 = nb.iter().map(|&j| src[j as usize]).sum();
            *out = 0.5 * src[i] + 0.5 * s / nb.len() as f64;
        });
        std::mem::swap(field, scratch);
    }
}

/// Linear hillslope diffusion, explicit with automatic sub-stepping. Links
/// where both cells are above `sea` use `kappa` (soil creep). Links touching
/// the sea floor use `kappa_marine`, which is much weaker, so coasts keep
/// their continental slopes.
#[allow(clippy::too_many_arguments)]
pub fn diffuse(
    mesh: &Mesh,
    h: &mut Vec<f64>,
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
    // Ratio of Voronoi edge length to cell spacing on a near-equilateral mesh.
    const W: f64 = 0.577_350_269_189_625_8;
    let n = mesh.len();
    let rate_max = (0..n)
        .map(|i| kmax * W * mesh.neighbors(i).len() as f64 / area_m2[i])
        .fold(0.0, f64::max);
    let substeps = (dt * rate_max / 0.4).ceil().max(1.0);
    let dts = dt / substeps;
    scratch.resize(n, 0.0);
    for _ in 0..substeps as usize {
        let src = &*h;
        scratch.par_iter_mut().enumerate().for_each(|(i, out)| {
            let hi = src[i];
            let s: f64 = mesh
                .neighbors(i)
                .iter()
                .map(|&j| {
                    let hj = src[j as usize];
                    let k = if hi > sea && hj > sea { kappa } else { kappa_marine };
                    k * (hj - hi)
                })
                .sum();
            *out = hi + dts * W * s / area_m2[i];
        });
        std::mem::swap(h, scratch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_orders_receivers_first() {
        let mesh = Mesh::icosphere(4);
        let noise = crate::noise::Noise::new(7);
        let h: Vec<f64> = mesh.pos.iter().map(|&p| 1000.0 * noise.fbm(crate::mesh::scale(p, 2.0), 5)).collect();
        let runoff = vec![1.0; mesh.len()];
        let mut flow = Flow::new(mesh.len());
        route(&mesh, &h, 0.0, &runoff, 6.371e6, 1e-3, &mut flow);

        assert_eq!(flow.stack.len(), mesh.len());
        let mut seen = vec![false; mesh.len()];
        for &i in &flow.stack {
            let r = flow.receiver[i as usize];
            assert!(r == i || seen[r as usize], "receiver {r} after donor {i}");
            seen[i as usize] = true;
        }
        // All water ends up in the ocean.
        let land_runoff: f64 = (0..mesh.len()).filter(|&i| h[i] > 0.0).count() as f64;
        let into_ocean: f64 = (0..mesh.len())
            .filter(|&i| h[i] <= 0.0)
            .map(|i| flow.discharge[i] - 1.0)
            .sum();
        assert!((land_runoff - into_ocean).abs() < 1e-6);
    }
}
