//! Coarse views: the tree seen at one level (port plan §8 gap G5,
//! `docs/sim-space.md` §14 "climate on coarse levels").
//!
//! "One tree for all": climate, gyres, life regions and the crust grid
//! solve on an ancestor level of the leaves. [`Space::level_view`] gives
//! the nodes at a level (leaves coarser than it count as themselves) as a
//! [`Space`] of their own, so a coarse solver gets the same geometry,
//! neighbours, stencils and `sample` as the leaves. Each node owns a
//! contiguous run of leaves (Morton order), and values move between the
//! two by restriction (sum, area-weighted mean, max) and prolongation
//! (injection, area split, or smooth `sample`).

use std::ops::Range;

use rayon::prelude::*;

use crate::fields::Kind;
use crate::key::Key;
use crate::space::Space;
use crate::tree::Tree;

/// The nodes of a [`Space`] at one level, with the leaves each one owns.
#[derive(Clone, Debug)]
pub struct CoarseView {
    level: u8,
    space: Space,
    /// Node `n` owns leaves `runs[n] .. runs[n + 1]`.
    runs: Vec<u32>,
    /// The node of each leaf.
    owner: Vec<u32>,
}

impl Space {
    /// The tree seen at `level`: each leaf deeper than `level` is replaced
    /// by its ancestor at `level`; leaves at or above it stay. The nodes
    /// carry the same seed and config, so a node that is also a leaf keeps
    /// its sample exactly.
    pub fn level_view(&self, level: u8) -> CoarseView {
        self.level_view_impl(level, false)
    }

    /// Same as [`Space::level_view`], built serially on the calling thread
    /// (for background refinement builds so rayon cores stay free).
    pub fn level_view_serial(&self, level: u8) -> CoarseView {
        self.level_view_impl(level, true)
    }

    fn level_view_impl(&self, level: u8, serial: bool) -> CoarseView {
        let keys = self.keys();
        let mut nodes: Vec<Key> = Vec::new();
        let mut runs = vec![0u32];
        let mut owner = Vec::with_capacity(keys.len());
        for (i, &k) in keys.iter().enumerate() {
            let a = if k.level() > level { k.ancestor(level) } else { k };
            if nodes.last() != Some(&a) {
                if !nodes.is_empty() {
                    runs.push(i as u32);
                }
                nodes.push(a);
            }
            owner.push((nodes.len() - 1) as u32);
        }
        runs.push(keys.len() as u32);
        let tree = Tree::from_leaves(nodes).expect("ancestors of a complete tree tile the sphere");
        let space = if serial {
            Space::from_tree_serial(tree, self.seed(), self.config())
        } else {
            Space::from_tree(tree, self.seed(), self.config())
        };
        CoarseView { level, space, runs, owner }
    }

    /// Leaf → node index at `level` without building the coarse [`Space`].
    pub fn level_view_owners(&self, level: u8) -> Vec<u32> {
        let keys = self.keys();
        let mut last: Option<Key> = None;
        let mut count = 0u32;
        let mut owner = Vec::with_capacity(keys.len());
        for &k in keys {
            let a = if k.level() > level { k.ancestor(level) } else { k };
            if last != Some(a) {
                last = Some(a);
                count += 1;
            }
            owner.push(count - 1);
        }
        owner
    }

    /// Build a [`CoarseView`] at `level` reusing an already-built uniform
    /// coarse `space` (O(N) key scan, zero geometry work).
    pub fn level_view_with_space(&self, level: u8, coarse: Space) -> CoarseView {
        let keys = self.keys();
        let mut last: Option<Key> = None;
        let mut count = 0u32;
        let mut runs = vec![0u32];
        let mut owner = Vec::with_capacity(keys.len());
        for (i, &k) in keys.iter().enumerate() {
            let a = if k.level() > level { k.ancestor(level) } else { k };
            if last != Some(a) {
                if last.is_some() {
                    runs.push(i as u32);
                }
                last = Some(a);
                count += 1;
            }
            owner.push(count - 1);
        }
        runs.push(keys.len() as u32);
        assert_eq!(count as usize, coarse.len(), "coarse space node count mismatch");
        CoarseView { level, space: coarse, runs, owner }
    }
}

impl CoarseView {
    /// The level asked for (nodes coarser than it are leaves that were).
    pub fn level(&self) -> u8 {
        self.level
    }

    /// The nodes as a space: geometry, neighbours, stencils, `sample`.
    pub fn space(&self) -> &Space {
        &self.space
    }

    /// Number of nodes.
    pub fn len(&self) -> usize {
        self.space.len()
    }

    pub fn is_empty(&self) -> bool {
        self.space.is_empty()
    }

    /// The leaves node `n` owns (contiguous in index order).
    pub fn leaves(&self, n: usize) -> Range<usize> {
        self.runs[n] as usize..self.runs[n + 1] as usize
    }

    /// The node owning leaf `i`.
    pub fn owner(&self, i: usize) -> usize {
        self.owner[i] as usize
    }

    pub fn owners(&self) -> &[u32] {
        &self.owner
    }

    /// Restriction by kind: stocks sum, intensive fields take the
    /// area-weighted mean over `fine`'s areas (equal values stay exact).
    pub fn restrict(&self, fine: &Space, values: &[f64], kind: Kind) -> Vec<f64> {
        match kind {
            Kind::Stock => self.restrict_sum(values),
            Kind::Intensive => self.restrict_mean(fine, values),
        }
    }

    /// Σ over each node's leaves, in leaf order.
    pub fn restrict_sum(&self, values: &[f64]) -> Vec<f64> {
        (0..self.len()).into_par_iter().map(|n| values[self.leaves(n)].iter().sum()).collect()
    }

    /// Area-weighted mean over each node's leaves; a node whose leaves all
    /// hold one value gets that value bit for bit.
    pub fn restrict_mean(&self, fine: &Space, values: &[f64]) -> Vec<f64> {
        (0..self.len())
            .into_par_iter()
            .map(|n| {
                let r = self.leaves(n);
                let v = &values[r.clone()];
                if v.iter().all(|&x| x == v[0]) {
                    return v[0];
                }
                let (mut num, mut den) = (0.0, 0.0);
                for i in r {
                    num += values[i] * fine.area(i);
                    den += fine.area(i);
                }
                num / den
            })
            .collect()
    }

    /// The largest value over each node's leaves.
    pub fn restrict_max(&self, values: &[f64]) -> Vec<f64> {
        (0..self.len()).into_par_iter().map(|n| values[self.leaves(n)].iter().copied().fold(f64::NEG_INFINITY, f64::max)).collect()
    }

    /// Each leaf takes its node's value (piecewise constant).
    pub fn prolong_inject(&self, coarse: &[f64]) -> Vec<f64> {
        self.owner.iter().map(|&n| coarse[n as usize]).collect()
    }

    /// A stock split over each node's leaves by area; the last leaf takes
    /// the rounding remainder, so every node's total is exact.
    pub fn prolong_split(&self, fine: &Space, coarse: &[f64]) -> Vec<f64> {
        let mut out = vec![0.0; fine.len()];
        for (n, &c) in coarse.iter().enumerate().take(self.len()) {
            let r = self.leaves(n);
            if r.len() == 1 {
                out[r.start] = c;
                continue;
            }
            let total: f64 = r.clone().map(|i| fine.area(i)).sum();
            let mut given = 0.0;
            let last = r.end - 1;
            for (i, slot) in out.iter_mut().enumerate().take(last).skip(r.start) {
                *slot = c * fine.area(i) / total;
                given += *slot;
            }
            out[last] = c - given;
        }
        out
    }

    /// Smooth prolongation: the coarse field sampled at each leaf's sample
    /// point (the view's `sample`, so no blocks at node edges). Intensive
    /// fields only; it does not conserve totals.
    pub fn prolong_sample(&self, fine: &Space, coarse: &[f64]) -> Vec<f64> {
        self.space.sample_many(coarse, fine.samples())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SpaceConfig;
    use crate::cube;
    use sim_core::geom::{length, sub};
    use sim_core::rng::Rng;

    fn adaptive() -> Space {
        let mut s = Space::uniform(3, 9, &SpaceConfig::default());
        let p = cube::face_uv_to_dir(4, 0.3, 0.7);
        for _ in 0..2 {
            let near: Vec<bool> = (0..s.len()).map(|i| length(sub(s.centre(i), p)) < 0.5).collect();
            s.refine(|i, _| near[i]);
        }
        s
    }

    #[test]
    fn view_of_a_uniform_space_is_the_uniform_space() {
        let s = Space::uniform(4, 2, &SpaceConfig::default());
        let v = s.level_view(4);
        assert_eq!(v.space().hash(), s.hash());
        let c = s.level_view(2);
        assert_eq!(c.space().hash(), Space::uniform(2, 2, &SpaceConfig::default()).hash());
        assert!((0..c.len()).all(|n| c.leaves(n).len() == 16));
    }

    #[test]
    fn owners_are_ancestors_and_runs_tile() {
        let s = adaptive();
        let v = s.level_view(3);
        assert!(v.space().tree().is_complete());
        assert_eq!(v.len(), 6 * 64);
        let mut covered = 0;
        for n in 0..v.len() {
            let k = v.space().key(n);
            for i in v.leaves(n) {
                assert!(k.contains(s.key(i)));
                assert_eq!(v.owner(i), n);
            }
            covered += v.leaves(n).len();
        }
        assert_eq!(covered, s.len());
        // Area of a node = sum of its leaves' areas.
        for n in 0..v.len() {
            let sum: f64 = v.leaves(n).map(|i| s.area(i)).sum();
            assert!((sum - v.space().area(n)).abs() < 1e-14 * sum.max(1.0));
        }
        // A level finer than some leaves keeps those leaves as nodes.
        let w = s.level_view(4);
        assert!(w.space().keys().iter().any(|k| k.level() == 3));
        assert!(w.space().is_balanced());
    }

    #[test]
    fn restriction_and_prolongation_conserve() {
        let s = adaptive();
        let v = s.level_view(2);
        let mut rng = Rng::new(6);
        let stock: Vec<f64> = (0..s.len()).map(|_| rng.f64()).collect();
        let coarse = v.restrict(&s, &stock, Kind::Stock);
        let (a, b): (f64, f64) = (stock.iter().sum(), coarse.iter().sum());
        assert!((a - b).abs() < 1e-11);
        let back = v.prolong_split(&s, &coarse);
        for n in 0..v.len() {
            let t: f64 = back[v.leaves(n)].iter().sum();
            assert!((t - coarse[n]).abs() <= 4.0 * f64::EPSILON * coarse[n].abs().max(1.0));
        }
        // Intensive: area-weighted totals match, constants stay exact.
        let temp: Vec<f64> = (0..s.len()).map(|_| rng.f64() * 30.0).collect();
        let tc = v.restrict(&s, &temp, Kind::Intensive);
        let fine_total: f64 = (0..s.len()).map(|i| temp[i] * s.area(i)).sum();
        let coarse_total: f64 = (0..v.len()).map(|n| tc[n] * v.space().area(n)).sum();
        assert!((fine_total - coarse_total).abs() < 1e-9 * fine_total);
        let k = vec![7.25; s.len()];
        assert!(v.restrict_mean(&s, &k).iter().all(|&x| x == 7.25));
        assert!(v.prolong_inject(&v.restrict_mean(&s, &k)).iter().all(|&x| x == 7.25));
        let smooth = v.prolong_sample(&s, &vec![7.25; v.len()]);
        assert!(smooth.iter().all(|&x| (x - 7.25).abs() < 1e-13));
        // Max.
        let m = v.restrict_max(&temp);
        for (n, &mx) in m.iter().enumerate() {
            assert!(v.leaves(n).all(|i| temp[i] <= mx) && v.leaves(n).any(|i| temp[i] == mx));
        }
    }
}
