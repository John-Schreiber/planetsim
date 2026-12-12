//! The app's copy of the world's grid: the sim's [`Space`] (a uniform
//! cube-sphere tree, rebuilt from its level and seed) with the few lookups
//! the readers need (step 9 of `docs/port-plan-0c.md`, §3.18).
//!
//! Every per-cell array the app gets from the sim is indexed by leaf, in
//! the space's Morton order. A "cell" in the app is a leaf; its position
//! is the leaf's jittered sample.
//!
//! - [`Topology::nearest_fast`] is `Space::locate` (the leaf containing the
//!   point: exact, O(1) on a uniform tree).
//! - [`Topology::locate3`] is the kernel's three heaviest leaves at a point,
//!   renormalised (the same rule as `sim::render::fields::Sample::at`), so
//!   the GPU's three-cell blends keep their format.
//! - [`Topology::neighbors`] lists edge neighbours (4 on a uniform tree,
//!   where the icosphere had 5–6).
//!
//! The legacy refined globe mesh (`refine.rs`) needs triangles; a space has
//! none, so it is built over a render-only icosphere ([`render_icosphere`])
//! whose vertices sample the space through `locate3`.

use std::sync::Arc;

use sim::geom::{V3, normalize, triple};
use sim_space::Space;

/// The world's space as the app reads it.
#[derive(Clone)]
pub(crate) struct Topology {
    pub(crate) space: Arc<Space>,
    /// Leaf level of the uniform tree.
    pub(crate) level: u32,
    /// Each leaf's sample position (unit sphere, sim axes).
    pub(crate) pos: Vec<V3>,
    nbr_off: Vec<u32>,
    nbr: Vec<u32>,
    /// Per leaf, the leaves within two edge hops (CSR): every sample whose
    /// kernel can weigh much at a point inside the leaf.
    cand_off: Vec<u32>,
    cand: Vec<u32>,
    spacing: f64,
}

impl Topology {
    /// The uniform space at `level` with sample seed `seed`, as the sim
    /// builds it (`sim::grid::uniform`).
    pub(crate) fn new(level: u32, seed: u64) -> Topology {
        Topology::from_space(sim::grid::uniform(level as u8, seed))
    }

    pub(crate) fn from_space(space: Space) -> Topology {
        let pos = space.samples().to_vec();
        let mut nbr_off = Vec::with_capacity(space.len() + 1);
        let mut nbr = Vec::with_capacity(space.len() * 4);
        nbr_off.push(0);
        for i in 0..space.len() {
            nbr.extend(space.neighbours(i).iter().map(|n| n.leaf));
            nbr_off.push(nbr.len() as u32);
        }
        let lists: Vec<Vec<usize>> = {
            use rayon::prelude::*;
            (0..space.len()).into_par_iter().map(|i| space.within_hops(i, 2)).collect()
        };
        let mut cand_off = Vec::with_capacity(space.len() + 1);
        let mut cand = Vec::with_capacity(space.len() * 13);
        cand_off.push(0);
        for l in &lists {
            cand.extend(l.iter().map(|&j| j as u32));
            cand_off.push(cand.len() as u32);
        }
        let spacing = sim::grid::mean_spacing(&space);
        let level = space.finest_level() as u32;
        Topology { space: Arc::new(space), level, pos, nbr_off, nbr, cand_off, cand, spacing }
    }

    /// The space's sample seed.
    pub(crate) fn seed(&self) -> u64 {
        self.space.seed()
    }

    pub(crate) fn len(&self) -> usize {
        self.pos.len()
    }

    /// Edge neighbours of leaf `i`.
    pub(crate) fn neighbors(&self, i: usize) -> &[u32] {
        &self.nbr[self.nbr_off[i] as usize..self.nbr_off[i + 1] as usize]
    }

    /// Mean distance between neighbouring samples, radians.
    pub(crate) fn mean_spacing(&self) -> f64 {
        self.spacing
    }

    /// The leaf containing direction `p` (sim axes, unit length).
    pub(crate) fn nearest_fast(&self, p: V3) -> u32 {
        self.space.locate(p) as u32
    }

    /// As [`Topology::nearest_fast`]; the hint the icosphere walk needed is
    /// ignored (`locate` is O(1) on a uniform tree).
    pub(crate) fn nearest(&self, p: V3, _hint: u32) -> u32 {
        self.space.locate(p) as u32
    }

    /// The kernel's three heaviest leaves at `p` and their weights, summing
    /// to 1 (the space's Wendland kernel, `Space::weights`, over the leaves
    /// within two hops of the containing leaf). Fewer than three leaves in
    /// reach repeat the first with weight 0.
    pub(crate) fn locate3(&self, p: V3) -> ([u32; 3], [f32; 3]) {
        use sim::geom::{length, sub};
        let c = self.space.locate(p);
        let radius = self.space.config().kernel_radius;
        let mut top: [(u32, f64); 3] = [(c as u32, 0.0); 3];
        for &j in &self.cand[self.cand_off[c] as usize..self.cand_off[c + 1] as usize] {
            let r = radius * self.space.area(j as usize).sqrt();
            let w = sim_space::sample::wendland(length(sub(p, self.pos[j as usize])) / r);
            if w > top[2].1 {
                top[2] = (j, w);
                if top[2].1 > top[1].1 {
                    top.swap(1, 2);
                    if top[1].1 > top[0].1 {
                        top.swap(0, 1);
                    }
                }
            }
        }
        let total = top[0].1 + top[1].1 + top[2].1;
        if total <= 0.0 {
            return ([c as u32; 3], [1.0, 0.0, 0.0]);
        }
        let tri = [top[0].0, top[1].0, top[2].0];
        (tri, [0, 1, 2].map(|k| (top[k].1 / total) as f32))
    }
}

/// A render-only icosphere at `level`: unit vertex directions (sim axes)
/// and counter-clockwise triangles. Only the legacy refined globe mesh
/// uses it; the sim has no icosphere any more.
pub(crate) fn render_icosphere(level: u32) -> (Vec<V3>, Vec<[u32; 3]>) {
    use std::collections::HashMap;
    let t = (1.0 + 5f64.sqrt()) / 2.0;
    let mut pos: Vec<V3> = [
        [-1.0, t, 0.0],
        [1.0, t, 0.0],
        [-1.0, -t, 0.0],
        [1.0, -t, 0.0],
        [0.0, -1.0, t],
        [0.0, 1.0, t],
        [0.0, -1.0, -t],
        [0.0, 1.0, -t],
        [t, 0.0, -1.0],
        [t, 0.0, 1.0],
        [-t, 0.0, -1.0],
        [-t, 0.0, 1.0],
    ]
    .iter()
    .map(|&p| normalize(p))
    .collect();
    #[rustfmt::skip]
    let mut tris: Vec<[u32; 3]> = vec![
        [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11],
        [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
        [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9],
        [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
    ];
    for tr in &mut tris {
        let [a, b, c] = tr.map(|v| pos[v as usize]);
        if triple(a, b, c) < 0.0 {
            tr.swap(1, 2);
        }
    }
    for _ in 0..level {
        let mut cache: HashMap<(u32, u32), u32> = HashMap::with_capacity(tris.len() * 3 / 2);
        let mut mid = |a: u32, b: u32, pos: &mut Vec<V3>| -> u32 {
            let key = if a < b { (a, b) } else { (b, a) };
            *cache.entry(key).or_insert_with(|| {
                let (pa, pb) = (pos[a as usize], pos[b as usize]);
                pos.push(normalize([pa[0] + pb[0], pa[1] + pb[1], pa[2] + pb[2]]));
                (pos.len() - 1) as u32
            })
        };
        let mut next = Vec::with_capacity(tris.len() * 4);
        for &[a, b, c] in &tris {
            let ab = mid(a, b, &mut pos);
            let bc = mid(b, c, &mut pos);
            let ca = mid(c, a, &mut pos);
            next.extend_from_slice(&[[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
        }
        tris = next;
    }
    (pos, tris)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locate3_weights_sum_to_one_and_include_the_containing_leaf_nearby() {
        let topo = Topology::new(4, 1);
        for &p in topo.pos.iter().step_by(37) {
            let (tri, w) = topo.locate3(p);
            assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-4);
            let c = topo.nearest_fast(p);
            assert!(tri.contains(&c) || topo.neighbors(c as usize).iter().any(|n| tri.contains(n)));
        }
        let (pos, tris) = render_icosphere(2);
        assert_eq!(pos.len(), 162);
        assert_eq!(tris.len(), 320);
    }
}
