//! [`Transfer`]: values between two trees on the same cube, such as the
//! leaves and the crust grid (0d plan §3.1, `docs/port-plan-0d0e.md`).
//!
//! The two trees share keys, so every leaf and every grid node relate by
//! containment: a leaf is the node, lies inside it, or holds several nodes.
//! From that alone:
//!
//! - **restriction** (leaves to grid) is the area-weighted mean of the
//!   leaves inside a node (a node inside a leaf takes the leaf's value);
//! - **prolongation** (grid to leaves) is a limited linear reconstruction
//!   (least-squares gradient over the grid neighbours, Barth–Jespersen
//!   limiter, offsets from the leaves' area-weighted centroid), so
//!   restricting it gives the grid value back and no leaf leaves the range
//!   of its node and the node's neighbours; a leaf holding several nodes
//!   takes their area-weighted mean;
//! - **injection** copies a class (plate id, crust type) from the node that
//!   holds the leaf's sample.
//!
//! Both directions conserve Σ value·area. When the trees are equal the
//! transfer is the identity and every method copies, bit for bit.
//! Deterministic: parallel maps collected in order, sums in index order.

use rayon::prelude::*;
use sim_core::geom::{V3, dot, sub, tangent_frame};

use crate::space::Space;
use crate::tree::Cover;

/// How a leaf relates to the grid.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Link {
    /// The leaf is grid node `n`.
    Same(u32),
    /// The leaf lies inside node `n`; `off` is its sample's offset from the
    /// area-weighted centroid of the node's leaves, in the node's
    /// `(east, north)` frame, radians.
    Inside { n: u32, off: [f64; 2] },
    /// The leaf holds nodes `first .. end`.
    Holds { first: u32, end: u32 },
}

/// How a grid node relates to the leaves.
#[derive(Clone, Copy, Debug, PartialEq)]
enum NodeLink {
    /// The node is leaf `i`, or lies inside it.
    In(u32),
    /// The node holds leaves `first .. end`.
    Holds { first: u32, end: u32 },
}

/// The map between a fine tree's leaves and a grid tree on the same cube.
#[derive(Clone, Debug)]
pub struct Transfer {
    identity: bool,
    leaf_area: Vec<f64>,
    node_area: Vec<f64>,
    link: Vec<Link>,
    node: Vec<NodeLink>,
    /// The node holding each leaf's sample point.
    sample_node: Vec<u32>,
    /// The leaf holding each node's sample point.
    node_leaf: Vec<u32>,
    /// Per node that holds leaves: its least-squares gradient stencil over
    /// its grid neighbours, `(neighbour, weights)`, CSR by `grad_off`.
    grad_off: Vec<u32>,
    grad: Vec<(u32, [f64; 2])>,
}

impl Transfer {
    /// The transfer between `leaves` and `grid` (two complete trees on the
    /// same cube; their seeds and samples may differ).
    pub fn new(leaves: &Space, grid: &Space) -> Transfer {
        Self::new_impl(leaves, grid, false)
    }

    /// Same as [`Transfer::new`], built serially on the calling thread
    /// (bit-identical, for background refinement so rayon cores stay free).
    pub fn new_serial(leaves: &Space, grid: &Space) -> Transfer {
        Self::new_impl(leaves, grid, true)
    }

    fn new_impl(leaves: &Space, grid: &Space, serial: bool) -> Transfer {
        let identity = leaves.keys() == grid.keys();
        if identity {
            let sample_node: Vec<u32> = if serial {
                leaves.samples().iter().map(|&p| grid.locate(p) as u32).collect()
            } else {
                leaves.samples().par_iter().map(|&p| grid.locate(p) as u32).collect()
            };
            let node_leaf: Vec<u32> = if serial {
                grid.samples().iter().map(|&p| leaves.locate(p) as u32).collect()
            } else {
                grid.samples().par_iter().map(|&p| leaves.locate(p) as u32).collect()
            };
            return Transfer {
                identity,
                leaf_area: leaves.areas().to_vec(),
                node_area: grid.areas().to_vec(),
                link: Vec::new(),
                node: Vec::new(),
                sample_node,
                node_leaf,
                grad_off: Vec::new(),
                grad: Vec::new(),
            };
        }

        // Fast O(N) path when `grid` is uniform at `gl` and every leaf is at
        // level >= `gl` (the standard adaptive-leaves <-> uniform-crust-grid case):
        // containment is a single Morton-order linear scan with zero binary searches.
        let gl = grid.key(0).level();
        let grid_uniform = grid.len() == (6usize << (2 * gl as usize)) && grid.keys().iter().all(|k| k.level() == gl);
        let leaves_finer_or_eq = grid_uniform && leaves.keys().iter().all(|k| k.level() >= gl);
        if leaves_finer_or_eq {
            let lkeys = leaves.keys();
            let gkeys = grid.keys();
            let mut node = Vec::with_capacity(grid.len());
            let mut sample_node = vec![0u32; leaves.len()];
            let mut node_leaf = vec![0u32; grid.len()];
            let mut link = Vec::with_capacity(leaves.len());
            let mut i = 0usize;
            for n in 0..grid.len() {
                let gk = gkeys[n];
                let start = i;
                while i < lkeys.len() && gk.contains(lkeys[i]) {
                    sample_node[i] = n as u32;
                    i += 1;
                }
                let end = i;
                if end - start == 1 && lkeys[start] == gk {
                    node.push(NodeLink::In(start as u32));
                    node_leaf[n] = start as u32;
                    link.push(Link::Same(n as u32));
                } else {
                    node.push(NodeLink::Holds { first: start as u32, end: end as u32 });
                    let o = grid.sample_pos(n);
                    // Locate `o` inside `start..end` (tiny contiguous run, typically 4–64 leaves).
                    let target = crate::key::Key::at(o, crate::key::MAX_LEVEL);
                    let run = &lkeys[start..end];
                    let off_idx = run.partition_point(|k| k.end() <= target.bits());
                    node_leaf[n] = (start + off_idx.min(run.len() - 1)) as u32;
                    let (e, nn) = tangent_frame(o);
                    let (mut a, mut cx, mut cy) = (0.0, 0.0, 0.0);
                    for j in start..end {
                        let d = sub(leaves.sample_pos(j), o);
                        let w = leaves.area(j);
                        a += w;
                        cx += w * dot(d, e);
                        cy += w * dot(d, nn);
                    }
                    let c = [cx / a, cy / a];
                    for j in start..end {
                        let d = sub(leaves.sample_pos(j), o);
                        link.push(Link::Inside { n: n as u32, off: [dot(d, e) - c[0], dot(d, nn) - c[1]] });
                    }
                }
            }
            let mut grad_off = Vec::with_capacity(grid.len() + 1);
            let mut grad = Vec::new();
            grad_off.push(0u32);
            for (n, nl) in node.iter().enumerate() {
                if matches!(nl, NodeLink::Holds { .. }) {
                    for (w, nb) in grid.gradient_weights(n).into_iter().zip(grid.neighbours(n)) {
                        grad.push((nb.leaf, w));
                    }
                }
                grad_off.push(grad.len() as u32);
            }
            return Transfer {
                identity: false,
                leaf_area: leaves.areas().to_vec(),
                node_area: grid.areas().to_vec(),
                link,
                node,
                sample_node,
                node_leaf,
                grad_off,
                grad,
            };
        }

        let sample_node: Vec<u32> = if serial {
            leaves.samples().iter().map(|&p| grid.locate(p) as u32).collect()
        } else {
            leaves.samples().par_iter().map(|&p| grid.locate(p) as u32).collect()
        };
        let node_leaf: Vec<u32> = if serial {
            grid.samples().iter().map(|&p| leaves.locate(p) as u32).collect()
        } else {
            grid.samples().par_iter().map(|&p| leaves.locate(p) as u32).collect()
        };
        let make_node = |n: usize| match leaves.tree().cover(grid.key(n)) {
            Cover::Leaf(i) => NodeLink::In(i as u32),
            Cover::Inside(r) => NodeLink::Holds { first: r.start as u32, end: r.end as u32 },
            Cover::Missing => unreachable!("a complete tree covers every node"),
        };
        let node: Vec<NodeLink> = if serial {
            (0..grid.len()).map(make_node).collect()
        } else {
            (0..grid.len()).into_par_iter().map(make_node).collect()
        };
        // Each holding node's centroid: the area-weighted mean of its
        // leaves' samples, projected into the node's tangent frame.
        let make_centroid = |n: usize| match node[n] {
            NodeLink::Holds { first, end } => {
                let o = grid.sample_pos(n);
                let (e, nn) = tangent_frame(o);
                let (mut a, mut cx, mut cy) = (0.0, 0.0, 0.0);
                for i in first as usize..end as usize {
                    let d = sub(leaves.sample_pos(i), o);
                    let w = leaves.area(i);
                    a += w;
                    cx += w * dot(d, e);
                    cy += w * dot(d, nn);
                }
                Some((o, e, nn, [cx / a, cy / a]))
            }
            NodeLink::In(_) => None,
        };
        let centroid: Vec<Option<(V3, V3, V3, [f64; 2])>> = if serial {
            (0..grid.len()).map(make_centroid).collect()
        } else {
            (0..grid.len()).into_par_iter().map(make_centroid).collect()
        };
        let make_link = |i: usize| match grid.tree().cover(leaves.key(i)) {
            Cover::Leaf(n) if grid.key(n) == leaves.key(i) => Link::Same(n as u32),
            Cover::Leaf(n) => {
                let (o, e, nn, c) = centroid[n].expect("a node with a leaf inside holds leaves");
                let d = sub(leaves.sample_pos(i), o);
                Link::Inside { n: n as u32, off: [dot(d, e) - c[0], dot(d, nn) - c[1]] }
            }
            Cover::Inside(r) => Link::Holds { first: r.start as u32, end: r.end as u32 },
            Cover::Missing => unreachable!("a complete tree covers every leaf"),
        };
        let link: Vec<Link> = if serial {
            (0..leaves.len()).map(make_link).collect()
        } else {
            (0..leaves.len()).into_par_iter().map(make_link).collect()
        };
        let mut grad_off = Vec::with_capacity(grid.len() + 1);
        let mut grad = Vec::new();
        grad_off.push(0u32);
        for (n, nl) in node.iter().enumerate() {
            if matches!(nl, NodeLink::Holds { .. }) {
                for (w, nb) in grid.gradient_weights(n).into_iter().zip(grid.neighbours(n)) {
                    grad.push((nb.leaf, w));
                }
            }
            grad_off.push(grad.len() as u32);
        }
        Transfer {
            identity,
            leaf_area: leaves.areas().to_vec(),
            node_area: grid.areas().to_vec(),
            link,
            node,
            sample_node,
            node_leaf,
            grad_off,
            grad,
        }
    }

    /// Whether the two trees are equal (every method then copies).
    pub fn is_identity(&self) -> bool {
        self.identity
    }

    /// Number of leaves.
    pub fn leaves(&self) -> usize {
        self.leaf_area.len()
    }

    /// Number of grid nodes.
    pub fn nodes(&self) -> usize {
        self.node_area.len()
    }

    /// The grid node holding leaf `i`'s sample point.
    pub fn node_of(&self, i: usize) -> usize {
        self.sample_node[i] as usize
    }

    /// The leaf holding grid node `n`'s sample point.
    pub fn leaf_of(&self, n: usize) -> usize {
        self.node_leaf[n] as usize
    }

    /// Area-weighted mean of `leaf` over grid node `n` (single-node `restrict`).
    pub fn restrict_node(&self, n: usize, leaf: &[f64]) -> f64 {
        if self.identity {
            return leaf[n];
        }
        match self.node[n] {
            NodeLink::In(i) => leaf[i as usize],
            NodeLink::Holds { first, end } => {
                let mut num = 0.0;
                for (i, &v) in leaf.iter().enumerate().take(end as usize).skip(first as usize) {
                    num += v * self.leaf_area[i];
                }
                num / self.node_area[n]
            }
        }
    }

    /// Leaves to grid: each node's area-weighted mean of the leaves inside
    /// it, or the value of the leaf it lies in. Conserves Σ value·area.
    pub fn restrict(&self, leaf: &[f64]) -> Vec<f64> {
        assert_eq!(leaf.len(), self.leaves());
        if self.identity {
            return leaf.to_vec();
        }
        (0..self.nodes())
            .into_par_iter()
            .map(|n| match self.node[n] {
                NodeLink::In(i) => leaf[i as usize],
                NodeLink::Holds { first, end } => {
                    let r = first as usize..end as usize;
                    let v = &leaf[r.clone()];
                    if v.iter().all(|&x| x == v[0]) {
                        return v[0];
                    }
                    let mut num = 0.0;
                    for i in r {
                        num += leaf[i] * self.leaf_area[i];
                    }
                    num / self.node_area[n]
                }
            })
            .collect()
    }

    /// Grid to leaves by limited linear reconstruction (see the module
    /// docs). Restricting the result gives `grid` back; a constant stays
    /// exact. Conserves Σ value·area.
    pub fn prolong(&self, grid: &[f64]) -> Vec<f64> {
        assert_eq!(grid.len(), self.nodes());
        if self.identity {
            return grid.to_vec();
        }
        // Per holding node: the limited gradient.
        let slope: Vec<[f64; 2]> = (0..self.nodes())
            .into_par_iter()
            .map(|n| {
                let NodeLink::Holds { first, end } = self.node[n] else { return [0.0; 2] };
                let g0 = grid[n];
                let stencil = &self.grad[self.grad_off[n] as usize..self.grad_off[n + 1] as usize];
                let (mut gx, mut gy, mut lo, mut hi) = (0.0, 0.0, g0, g0);
                for &(j, w) in stencil {
                    let dv = grid[j as usize] - g0;
                    gx += w[0] * dv;
                    gy += w[1] * dv;
                    lo = lo.min(grid[j as usize]);
                    hi = hi.max(grid[j as usize]);
                }
                if hi == lo || !(gx.is_finite() && gy.is_finite()) {
                    return [0.0; 2];
                }
                // Barth–Jespersen: no leaf leaves [lo, hi].
                let mut phi: f64 = 1.0;
                for i in first as usize..end as usize {
                    let Link::Inside { off, .. } = self.link[i] else { continue };
                    let d = gx * off[0] + gy * off[1];
                    if d > 0.0 {
                        phi = phi.min((hi - g0) / d);
                    } else if d < 0.0 {
                        phi = phi.min((lo - g0) / d);
                    }
                }
                let phi = phi.clamp(0.0, 1.0);
                [gx * phi, gy * phi]
            })
            .collect();
        (0..self.leaves())
            .into_par_iter()
            .map(|i| match self.link[i] {
                Link::Same(n) => grid[n as usize],
                Link::Inside { n, off } => {
                    let s = slope[n as usize];
                    if s == [0.0; 2] { grid[n as usize] } else { grid[n as usize] + s[0] * off[0] + s[1] * off[1] }
                }
                Link::Holds { first, end } => {
                    let r = first as usize..end as usize;
                    let v = &grid[r.clone()];
                    if v.iter().all(|&x| x == v[0]) {
                        return v[0];
                    }
                    let mut num = 0.0;
                    for n in r {
                        num += grid[n] * self.node_area[n];
                    }
                    num / self.leaf_area[i]
                }
            })
            .collect()
    }

    /// Grid to leaves without reconstruction: each leaf inside a node takes
    /// the node's value (a leaf holding nodes their area-weighted mean).
    /// Conserves Σ value·area.
    pub fn prolong_flat(&self, grid: &[f64]) -> Vec<f64> {
        assert_eq!(grid.len(), self.nodes());
        if self.identity {
            return grid.to_vec();
        }
        (0..self.leaves())
            .into_par_iter()
            .map(|i| match self.link[i] {
                Link::Same(n) | Link::Inside { n, .. } => grid[n as usize],
                Link::Holds { first, end } => {
                    let mut num = 0.0;
                    for n in first as usize..end as usize {
                        num += grid[n] * self.node_area[n];
                    }
                    num / self.leaf_area[i]
                }
            })
            .collect()
    }

    /// `v` less its area-weighted mean over each grid node, so it adds
    /// nothing to any node's total.
    pub fn mean_free(&self, v: &[f64]) -> Vec<f64> {
        let mean = self.prolong_flat(&self.restrict(v));
        v.iter().zip(&mean).map(|(a, b)| a - b).collect()
    }

    /// Grid to leaves for classes: each leaf takes the value of the node
    /// holding its sample.
    pub fn inject<T: Copy + Send + Sync>(&self, grid: &[T]) -> Vec<T> {
        assert_eq!(grid.len(), self.nodes());
        if self.identity {
            return grid.to_vec();
        }
        self.sample_node.par_iter().map(|&n| grid[n as usize]).collect()
    }

    /// Leaves to grid for classes: each node takes the value of the leaf
    /// holding its sample.
    pub fn pick<T: Copy + Send + Sync>(&self, leaf: &[T]) -> Vec<T> {
        assert_eq!(leaf.len(), self.leaves());
        if self.identity {
            return leaf.to_vec();
        }
        self.node_leaf.par_iter().map(|&i| leaf[i as usize]).collect()
    }

    /// Σ value·area over the leaves (index order).
    pub fn leaf_total(&self, leaf: &[f64]) -> f64 {
        leaf.iter().zip(&self.leaf_area).map(|(v, a)| v * a).sum()
    }

    /// Σ value·area over the grid (index order).
    pub fn grid_total(&self, grid: &[f64]) -> f64 {
        grid.iter().zip(&self.node_area).map(|(v, a)| v * a).sum()
    }

    /// The leaves' departure from the grid: `leaf − prolong(restrict(leaf))`,
    /// zero in the mean over every node (the sub-grid anomaly).
    pub fn anomaly(&self, leaf: &[f64], grid: &[f64]) -> Vec<f64> {
        let smooth = self.prolong(grid);
        leaf.iter().zip(&smooth).map(|(a, b)| a - b).collect()
    }

    /// Fade each leaf's sub-grid anomaly `(leaf - prolong(grid))` by `keep[i]`
    /// in place, subtracting the per-node area-weighted mean of the fade so
    /// every node's total `Σ leaf·area` is unchanged. Skips unrefined
    /// `Link::Same` leaves (where anomaly is zero) with zero large allocations.
    pub fn fade_anomaly(&self, leaf: &mut [f64], grid: &[f64], keep: &[f64]) {
        assert_eq!(leaf.len(), self.leaves());
        assert_eq!(grid.len(), self.nodes());
        assert_eq!(keep.len(), self.leaves());
        if self.identity {
            return;
        }
        // Only holding nodes have sub-grid leaves; compute each holding node's
        // limited gradient and apply the mean-free fade directly to its leaves.
        // Note: holding nodes' leaf ranges `first..end` are disjoint in Morton
        // order, so we collect per-node updates in parallel and scatter or
        // apply per holding node.
        let updates: Vec<(u32, u32, Vec<f64>)> = (0..self.nodes())
            .into_par_iter()
            .filter_map(|n| {
                let NodeLink::Holds { first, end } = self.node[n] else { return None };
                let g0 = grid[n];
                let stencil = &self.grad[self.grad_off[n] as usize..self.grad_off[n + 1] as usize];
                let (mut gx, mut gy, mut lo, mut hi) = (0.0, 0.0, g0, g0);
                for &(j, w) in stencil {
                    let dv = grid[j as usize] - g0;
                    gx += w[0] * dv;
                    gy += w[1] * dv;
                    lo = lo.min(grid[j as usize]);
                    hi = hi.max(grid[j as usize]);
                }
                let slope = if hi == lo || !(gx.is_finite() && gy.is_finite()) {
                    [0.0; 2]
                } else {
                    let mut phi: f64 = 1.0;
                    for i in first as usize..end as usize {
                        let Link::Inside { off, .. } = self.link[i] else { continue };
                        let d = gx * off[0] + gy * off[1];
                        if d > 0.0 {
                            phi = phi.min((hi - g0) / d);
                        } else if d < 0.0 {
                            phi = phi.min((lo - g0) / d);
                        }
                    }
                    let phi = phi.clamp(0.0, 1.0);
                    [gx * phi, gy * phi]
                };
                let count = (end - first) as usize;
                let mut lost = Vec::with_capacity(count);
                let mut num = 0.0;
                for i in first as usize..end as usize {
                    let smooth = match self.link[i] {
                        Link::Inside { off, .. } if slope != [0.0; 2] => g0 + slope[0] * off[0] + slope[1] * off[1],
                        _ => g0,
                    };
                    let l = (leaf[i] - smooth) * keep[i];
                    lost.push(l);
                    num += l * self.leaf_area[i];
                }
                let mean = num / self.node_area[n];
                for l in &mut lost {
                    *l -= mean;
                }
                Some((first, end, lost))
            })
            .collect();
        for (first, end, lost) in updates {
            for (dst, l) in leaf[first as usize..end as usize].iter_mut().zip(lost) {
                *dst -= l;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SpaceConfig;
    use crate::cube;
    use sim_core::geom::length;
    use sim_core::rng::Rng;

    /// Level 3 with two rounds of refinement around a point, so leaves at
    /// levels 3, 4 and 5 meet a level-3 grid.
    fn refined(seed: u64) -> Space {
        let mut s = Space::uniform(3, seed, &SpaceConfig::default());
        let p = cube::face_uv_to_dir(4, 0.3, 0.7);
        for _ in 0..2 {
            let near: Vec<bool> = (0..s.len()).map(|i| length(sub(s.centre(i), p)) < 0.5).collect();
            s.refine(|i, _| near[i]);
        }
        s
    }

    fn rel(a: f64, b: f64) -> f64 {
        (a - b).abs() / a.abs().max(b.abs()).max(1e-300)
    }

    #[test]
    fn equal_trees_are_the_identity() {
        let s = Space::uniform(4, 3, &SpaceConfig::default());
        let t = Transfer::new(&s, &s.clone());
        assert!(t.is_identity());
        let mut rng = Rng::new(1);
        let v: Vec<f64> = (0..s.len()).map(|_| rng.f64() * 1e4 - 3e3).collect();
        let bits = |x: &[f64]| x.iter().map(|y| y.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&t.restrict(&v)), bits(&v));
        assert_eq!(bits(&t.prolong(&v)), bits(&v));
        let ids: Vec<u16> = (0..s.len() as u16).collect();
        assert_eq!(t.inject(&ids), ids);
        assert!((0..s.len()).all(|i| t.node_of(i) == i && t.leaf_of(i) == i));
    }

    #[test]
    fn both_directions_conserve_volume() {
        let leaves = refined(5);
        let grid = Space::uniform(3, 7, &SpaceConfig::default());
        let t = Transfer::new(&leaves, &grid);
        assert!(!t.is_identity());
        let mut rng = Rng::new(2);
        // Crust-like thicknesses, metres.
        let th: Vec<f64> = (0..leaves.len()).map(|_| 7_000.0 + rng.f64() * 60_000.0).collect();
        let g = t.restrict(&th);
        assert!(rel(t.leaf_total(&th), t.grid_total(&g)) < 1e-12, "restrict");
        let gth: Vec<f64> = (0..grid.len()).map(|_| 7_000.0 + rng.f64() * 60_000.0).collect();
        let back = t.prolong(&gth);
        assert!(rel(t.grid_total(&gth), t.leaf_total(&back)) < 1e-12, "prolong");
        // Restricting the prolongation gives the grid back, node by node.
        let again = t.restrict(&back);
        for n in 0..grid.len() {
            assert!(rel(again[n], gth[n]) < 1e-12, "node {n}: {} vs {}", again[n], gth[n]);
        }
        // Constants stay exact.
        assert!(t.prolong(&vec![35_000.0; grid.len()]).iter().all(|&x| x == 35_000.0));
        // Flat prolongation conserves too, and a mean-free field restricts to zero.
        assert!(rel(t.grid_total(&gth), t.leaf_total(&t.prolong_flat(&gth))) < 1e-12);
        let free = t.mean_free(&th);
        assert!(t.restrict(&free).iter().all(|&x| x.abs() < 1e-9), "mean-free");
        assert!(t.restrict(&vec![35_000.0; leaves.len()]).iter().all(|&x| x == 35_000.0));
    }

    #[test]
    fn prolongation_is_limited_and_linear_fields_are_kept() {
        let leaves = refined(5);
        let grid = Space::uniform(3, 7, &SpaceConfig::default());
        let t = Transfer::new(&leaves, &grid);
        // A step: no leaf overshoots the range of its node and neighbours.
        let step: Vec<f64> = (0..grid.len()).map(|n| if grid.sample_pos(n)[0] > 0.1 { 1.0 } else { 0.0 }).collect();
        let p = t.prolong(&step);
        assert!(p.iter().all(|&x| (-1e-12..=1.0 + 1e-12).contains(&x)), "overshoot");
        // A smooth field: refined leaves follow it more closely than their
        // node's value does.
        let f = |x: V3| x[0] + 0.5 * x[1];
        let gv: Vec<f64> = (0..grid.len()).map(|n| f(grid.sample_pos(n))).collect();
        let lv = t.prolong(&gv);
        let (mut flat, mut recon) = (0.0, 0.0);
        for i in 0..leaves.len() {
            if let Link::Inside { n, .. } = t.link[i] {
                flat += (gv[n as usize] - f(leaves.sample_pos(i))).abs();
                recon += (lv[i] - f(leaves.sample_pos(i))).abs();
            }
        }
        assert!(recon < 0.75 * flat, "reconstruction {recon} vs flat {flat}");
    }

    #[test]
    fn a_grid_finer_than_some_leaves() {
        // Grid at level 4 against leaves at 3–5: leaves at 3 hold four nodes.
        let leaves = refined(5);
        let grid = Space::uniform(4, 7, &SpaceConfig::default());
        let t = Transfer::new(&leaves, &grid);
        let mut rng = Rng::new(3);
        let v: Vec<f64> = (0..leaves.len()).map(|_| rng.f64() * 100.0).collect();
        let g = t.restrict(&v);
        assert!(rel(t.leaf_total(&v), t.grid_total(&g)) < 1e-12);
        let gv: Vec<f64> = (0..grid.len()).map(|_| rng.f64() * 100.0).collect();
        let lv = t.prolong(&gv);
        assert!(rel(t.grid_total(&gv), t.leaf_total(&lv)) < 1e-12);
        // Classes come from the node at each leaf's sample.
        let ids: Vec<u32> = (0..grid.len() as u32).collect();
        let inj = t.inject(&ids);
        for (i, &n) in inj.iter().enumerate() {
            let at = crate::key::Key::at(leaves.sample_pos(i), crate::key::MAX_LEVEL);
            assert!(grid.key(n as usize).contains(at));
        }
    }
}
