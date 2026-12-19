//! [`Space`]: the tree with its per-leaf geometry, and refine and coarsen
//! with 2:1 edge balance (`docs/sim-space.md` §2).

use std::sync::Arc;

use rayon::prelude::*;
use sim_core::dmath::DetMath;
use sim_core::geom::{V3, length, sub};

use crate::config::SpaceConfig;
use crate::cube::{self, Edge};
use crate::key::{Key, MAX_LEVEL};
use crate::sample::sample_uv;
use crate::tree::{Cover, Tree};

/// A leaf across one edge of another, with the length of the face they share.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Neighbour {
    /// Index of the neighbouring leaf.
    pub leaf: u32,
    /// Which edge of *this* leaf.
    pub edge: Edge,
    /// Shared face length, radians on the unit sphere (× radius for metres).
    pub length: f64,
    /// Great-circle distance between the two leaves' samples, radians
    /// (× radius for metres): the distance a flux or a slope across this
    /// face is taken over. Exactly equal in both directions.
    pub dist: f64,
}

/// Per-leaf geometry, parallel to the leaves.
#[derive(Clone, Debug, Default)]
pub(crate) struct Geometry {
    pub(crate) centre: Vec<V3>,
    pub(crate) area: Vec<f64>,
    pub(crate) sample: Vec<V3>,
    /// CSR offsets into `nbrs` (`len + 1` entries).
    pub(crate) nbr_off: Vec<u32>,
    pub(crate) nbrs: Vec<Neighbour>,
}

impl Geometry {
    pub(crate) fn neighbours(&self, i: usize) -> &[Neighbour] {
        &self.nbrs[self.nbr_off[i] as usize..self.nbr_off[i + 1] as usize]
    }
}

/// Where a leaf of the new tree came from after [`Space::refine`] or
/// [`Space::coarsen`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Origin {
    /// Unchanged: old leaf `old`.
    Same { old: u32 },
    /// Child `q` of the split old leaf `parent`.
    Child { parent: u32, q: u8 },
    /// The merge of old leaves `first .. first + 4`.
    Merged { first: u32 },
}

/// A planned refine/coarsen pass: the new leaf keys and each leaf's origin
/// in the old space, with no geometry built yet (0d plan §3.3).
/// Serializable so a pending plan survives a snapshot round-trip.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Plan {
    pub leaves: Vec<Key>,
    pub origin: Vec<Origin>,
}

impl Plan {
    /// Whether the plan makes no changes to a space of length `old_len`.
    pub fn is_identity(&self, old_len: usize) -> bool {
        self.origin.len() == old_len && self.origin.iter().all(|o| matches!(o, Origin::Same { .. }))
    }

    /// `(splits, merges)` counted as parent leaves split and sibling groups merged.
    pub fn counts(&self) -> (usize, usize) {
        let mut splits = 0;
        let mut merges = 0;
        let mut i = 0;
        while i < self.origin.len() {
            match self.origin[i] {
                Origin::Same { .. } => i += 1,
                Origin::Child { .. } => {
                    splits += 1;
                    i += 4;
                }
                Origin::Merged { .. } => {
                    merges += 1;
                    i += 1;
                }
            }
        }
        (splits, merges)
    }
}

/// How the leaves changed, with the old geometry (moved out, not copied),
/// so fields, columns and the sim's own arrays can follow.
#[derive(Debug)]
pub struct Remap {
    /// One entry per new leaf.
    pub origin: Vec<Origin>,
    /// The old leaves.
    pub old_keys: Vec<Key>,
    pub(crate) old: Arc<Geometry>,
}

impl Remap {
    /// Whether nothing changed.
    pub fn is_identity(&self) -> bool {
        self.origin.len() == self.old_keys.len() && self.origin.iter().all(|o| matches!(o, Origin::Same { .. }))
    }

    /// The old area of leaf `i` (steradians).
    pub fn old_area(&self, i: usize) -> f64 {
        self.old.area[i]
    }

    /// The old sample position of leaf `i`.
    pub fn old_sample(&self, i: usize) -> V3 {
        self.old.sample[i]
    }

    /// The old neighbours of leaf `i`.
    pub fn old_neighbours(&self, i: usize) -> &[Neighbour] {
        self.old.neighbours(i)
    }
}

/// The world's horizontal space: an adaptive quadtree on the cube-sphere
/// with one jittered sample per leaf.
#[derive(Clone, Debug)]
pub struct Space {
    tree: Arc<Tree>,
    seed: u64,
    cfg: SpaceConfig,
    geo: Arc<Geometry>,
}

/// Great-circle arc between two unit vectors, precise for short arcs.
#[inline]
pub(crate) fn arc(a: V3, b: V3) -> f64 {
    2.0 * (length(sub(a, b)) * 0.5).min(1.0).asin_d()
}

/// Exact solid angle of a node (steradians). Closed form for coarse
/// nodes; a 3×3 Gauss–Legendre rule from level 10, where the closed form
/// loses digits to cancellation and the quadrature is already far below
/// rounding.
pub(crate) fn node_area(k: Key) -> f64 {
    let (u0, v0, s) = k.uv_rect();
    let (s0, s1) = (cube::warp(u0), cube::warp(u0 + s));
    let (t0, t1) = (cube::warp(v0), cube::warp(v0 + s));
    if k.level() < 10 {
        let a = |s: f64, t: f64| (s * t / (1.0 + s * s + t * t).sqrt()).atan_d();
        a(s1, t1) - a(s0, t1) - a(s1, t0) + a(s0, t0)
    } else {
        // 3×3 Gauss–Legendre: exact to degree 5, error ~h^6.
        let g = (0.6f64).sqrt();
        let nodes = [(-g, 5.0 / 9.0), (0.0, 8.0 / 9.0), (g, 5.0 / 9.0)];
        let (sm, hs) = ((s0 + s1) * 0.5, (s1 - s0) * 0.5);
        let (tm, ht) = ((t0 + t1) * 0.5, (t1 - t0) * 0.5);
        let mut sum = 0.0;
        for (a, wa) in nodes {
            for (b, wb) in nodes {
                let (x, y) = (sm + a * hs, tm + b * ht);
                let q = 1.0 + x * x + y * y;
                sum += wa * wb / (q * q.sqrt());
            }
        }
        sum * hs * ht
    }
}

/// The two ends of edge `e` of node `k`, as `(u, v)` pairs.
fn edge_uv(k: Key, e: Edge) -> ((f64, f64), (f64, f64)) {
    let (u0, v0, s) = k.uv_rect();
    match e {
        Edge::Bottom => ((u0, v0), (u0 + s, v0)),
        Edge::Top => ((u0, v0 + s), (u0 + s, v0 + s)),
        Edge::Left => ((u0, v0), (u0, v0 + s)),
        Edge::Right => ((u0 + s, v0), (u0 + s, v0 + s)),
    }
}

/// Length of edge `e` of node `k`, radians.
pub(crate) fn edge_length(k: Key, e: Edge) -> f64 {
    let f = k.face();
    let ((ua, va), (ub, vb)) = edge_uv(k, e);
    arc(cube::face_uv_to_dir(f, ua, va), cube::face_uv_to_dir(f, ub, vb))
}

/// Whether `leaf` (inside node `n`) lies along `n`'s edge `e`.
fn on_edge(n: Key, leaf: Key, e: Edge) -> bool {
    let (_, x0, x1, y0, y1) = n.int_rect();
    let (_, a0, a1, b0, b1) = leaf.int_rect();
    match e {
        Edge::Bottom => b0 == y0,
        Edge::Top => b1 == y1,
        Edge::Left => a0 == x0,
        Edge::Right => a1 == x1,
    }
}

/// Edge neighbours of leaf `i`, in edge order, then index order.
fn find_neighbours(tree: &Tree, i: usize) -> Vec<Neighbour> {
    let k = tree.keys()[i];
    let (face, level, ix, iy) = k.tile();
    let mut out = Vec::with_capacity(6);
    for e in Edge::ALL {
        let (g, x, y) = cube::step(face, level, ix, iy, e);
        let nk = Key::from_tile(g, level, x, y);
        match tree.cover(nk) {
            Cover::Leaf(j) => out.push(Neighbour { leaf: j as u32, edge: e, length: edge_length(k, e), dist: 0.0 }),
            Cover::Inside(r) => {
                let back = Edge::ALL
                    .into_iter()
                    .find(|&b| cube::step(g, level, x, y, b) == (face, ix, iy))
                    .expect("a neighbour leads back");
                for j in r {
                    let lk = tree.keys()[j];
                    if on_edge(nk, lk, back) {
                        out.push(Neighbour { leaf: j as u32, edge: e, length: edge_length(lk, back), dist: 0.0 });
                    }
                }
            }
            Cover::Missing => {}
        }
    }
    out
}

impl Geometry {
    fn build(tree: &Tree, seed: u64, jitter: f64) -> Geometry {
        Self::build_impl(tree, seed, jitter, false)
    }

    fn build_serial(tree: &Tree, seed: u64, jitter: f64) -> Geometry {
        Self::build_impl(tree, seed, jitter, true)
    }

    fn build_impl(tree: &Tree, seed: u64, jitter: f64, serial: bool) -> Geometry {
        let keys = tree.keys();
        let make_leaf = |i: usize| {
            let k = keys[i];
            let (u0, v0, s) = k.uv_rect();
            let centre = cube::face_uv_to_dir(k.face(), u0 + 0.5 * s, v0 + 0.5 * s);
            let (su, sv) = sample_uv(seed, k, jitter);
            (centre, node_area(k), cube::face_uv_to_dir(k.face(), su, sv), find_neighbours(tree, i))
        };
        let per: Vec<(V3, f64, V3, Vec<Neighbour>)> = if serial {
            (0..keys.len()).map(make_leaf).collect()
        } else {
            (0..keys.len()).into_par_iter().map(make_leaf).collect()
        };
        let mut g = Geometry {
            centre: Vec::with_capacity(per.len()),
            area: Vec::with_capacity(per.len()),
            sample: Vec::with_capacity(per.len()),
            nbr_off: Vec::with_capacity(per.len() + 1),
            nbrs: Vec::with_capacity(per.len() * 4),
        };
        g.nbr_off.push(0);
        for (c, a, s, n) in per {
            g.centre.push(c);
            g.area.push(a);
            g.sample.push(s);
            g.nbrs.extend(n);
            g.nbr_off.push(g.nbrs.len() as u32);
        }
        // Sample-to-sample distances, now that every sample exists.
        let mut from = Vec::with_capacity(g.nbrs.len());
        for i in 0..g.sample.len() {
            from.extend(std::iter::repeat_n(i, (g.nbr_off[i + 1] - g.nbr_off[i]) as usize));
        }
        let sample = &g.sample;
        let dists: Vec<f64> = if serial {
            from.iter().zip(g.nbrs.iter()).map(|(&i, n)| arc(sample[i], sample[n.leaf as usize])).collect()
        } else {
            from.par_iter().zip(g.nbrs.par_iter()).map(|(&i, n)| arc(sample[i], sample[n.leaf as usize])).collect()
        };
        for (n, d) in g.nbrs.iter_mut().zip(dists) {
            n.dist = d;
        }
        g
    }
}

impl Space {
    /// A uniform space: every leaf at `level`.
    pub fn uniform(level: u8, seed: u64, cfg: &SpaceConfig) -> Space {
        Space::from_tree(Tree::uniform(level), seed, cfg)
    }

    /// A space over a given complete tree.
    pub fn from_tree(tree: Tree, seed: u64, cfg: &SpaceConfig) -> Space {
        let geo = Geometry::build(&tree, seed, cfg.jitter);
        Space { tree: Arc::new(tree), seed, cfg: cfg.clone(), geo: Arc::new(geo) }
    }

    /// Same as [`Space::from_tree`], built serially on the calling thread
    /// (bit-identical, for background refinement so rayon cores stay free).
    pub fn from_tree_serial(tree: Tree, seed: u64, cfg: &SpaceConfig) -> Space {
        let geo = Geometry::build_serial(&tree, seed, cfg.jitter);
        Space { tree: Arc::new(tree), seed, cfg: cfg.clone(), geo: Arc::new(geo) }
    }

    /// Build the new [`Space`] for a [`Plan`] incrementally from `old`,
    /// serially on the calling thread. Leaves unchanged by `plan` reuse their
    /// centre, area, sample, and (when all neighbours also stayed unchanged)
    /// neighbour list bit-for-bit, so small passes build in a few milliseconds.
    pub fn build_plan_incremental(old: &Space, plan: &Plan) -> Space {
        let tree = Tree { leaves: plan.leaves.clone() };
        let keys = tree.keys();
        let n = keys.len();
        let old_n = old.len();
        let mut old_to_new = vec![u32::MAX; old_n];
        for (i, &o) in plan.origin.iter().enumerate() {
            if let Origin::Same { old: j } = o {
                old_to_new[j as usize] = i as u32;
            }
        }
        let mut g = Geometry {
            centre: Vec::with_capacity(n),
            area: Vec::with_capacity(n),
            sample: Vec::with_capacity(n),
            nbr_off: Vec::with_capacity(n + 1),
            nbrs: Vec::with_capacity(n * 4),
        };
        let mut need_dist: Vec<(usize, usize)> = Vec::new();
        g.nbr_off.push(0);
        for (i, &o) in plan.origin.iter().enumerate() {
            match o {
                Origin::Same { old: j } => {
                    let ju = j as usize;
                    g.centre.push(old.geo.centre[ju]);
                    g.area.push(old.geo.area[ju]);
                    g.sample.push(old.geo.sample[ju]);
                    let old_nbs = old.geo.neighbours(ju);
                    if old_nbs.iter().all(|nb| old_to_new[nb.leaf as usize] != u32::MAX) {
                        for nb in old_nbs {
                            g.nbrs.push(Neighbour {
                                leaf: old_to_new[nb.leaf as usize],
                                edge: nb.edge,
                                length: nb.length,
                                dist: nb.dist,
                            });
                        }
                    } else {
                        let start = g.nbrs.len();
                        g.nbrs.extend(find_neighbours(&tree, i));
                        need_dist.push((i, start));
                    }
                }
                Origin::Child { .. } | Origin::Merged { .. } => {
                    let k = keys[i];
                    let (u0, v0, s) = k.uv_rect();
                    g.centre.push(cube::face_uv_to_dir(k.face(), u0 + 0.5 * s, v0 + 0.5 * s));
                    g.area.push(node_area(k));
                    let (su, sv) = sample_uv(old.seed, k, old.cfg.jitter);
                    g.sample.push(cube::face_uv_to_dir(k.face(), su, sv));
                    let start = g.nbrs.len();
                    g.nbrs.extend(find_neighbours(&tree, i));
                    need_dist.push((i, start));
                }
            }
            g.nbr_off.push(g.nbrs.len() as u32);
        }
        for (i, start) in need_dist {
            let end = g.nbr_off[i + 1] as usize;
            let pi = g.sample[i];
            for nb in &mut g.nbrs[start..end] {
                nb.dist = arc(pi, g.sample[nb.leaf as usize]);
            }
        }
        Space { tree: Arc::new(tree), seed: old.seed, cfg: old.cfg.clone(), geo: Arc::new(g) }
    }

    pub fn len(&self) -> usize {
        self.tree.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tree.is_empty()
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn config(&self) -> &SpaceConfig {
        &self.cfg
    }

    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    pub fn key(&self, i: usize) -> Key {
        self.tree.keys()[i]
    }

    pub fn keys(&self) -> &[Key] {
        self.tree.keys()
    }

    /// Solid angle of leaf `i`, steradians (× radius² for m²).
    pub fn area(&self, i: usize) -> f64 {
        self.geo.area[i]
    }

    pub fn areas(&self) -> &[f64] {
        &self.geo.area
    }

    /// Direction of leaf `i`'s centre in `(u, v)`.
    pub fn centre(&self, i: usize) -> V3 {
        self.geo.centre[i]
    }

    /// Leaf `i`'s jittered sample point: where its values live.
    pub fn sample_pos(&self, i: usize) -> V3 {
        self.geo.sample[i]
    }

    pub fn samples(&self) -> &[V3] {
        &self.geo.sample
    }

    /// Edge neighbours of leaf `i`, with shared face lengths.
    pub fn neighbours(&self, i: usize) -> &[Neighbour] {
        self.geo.neighbours(i)
    }

    /// Every leaf's edge neighbours in one slice, leaf by leaf: leaf `i`'s are
    /// at [`Space::neighbour_slots`]`(i)`. For per-face values kept in a flat
    /// array parallel to this one.
    pub fn all_neighbours(&self) -> &[Neighbour] {
        &self.geo.nbrs
    }

    /// Where leaf `i`'s neighbours sit in [`Space::all_neighbours`].
    pub fn neighbour_slots(&self, i: usize) -> std::ops::Range<usize> {
        self.geo.nbr_off[i] as usize..self.geo.nbr_off[i + 1] as usize
    }

    /// The indices of leaf `i`'s edge neighbours, in stored order.
    #[inline]
    pub fn adjacent(&self, i: usize) -> impl ExactSizeIterator<Item = usize> + '_ {
        self.neighbours(i).iter().map(|n| n.leaf as usize)
    }

    /// The deepest leaf level (the level of every leaf on a uniform tree).
    pub fn finest_level(&self) -> u8 {
        self.keys().iter().map(|k| k.level()).max().unwrap_or(0)
    }

    /// Leaves per level, index = level.
    pub fn level_counts(&self) -> Vec<usize> {
        let mut c = vec![0; MAX_LEVEL as usize + 1];
        for k in self.keys() {
            c[k.level() as usize] += 1;
        }
        while c.len() > 1 && c[c.len() - 1] == 0 {
            c.pop();
        }
        c
    }

    /// The leaf containing direction `p` (unit sphere, sim axes). Exact,
    /// `O(log n)`.
    pub fn locate(&self, p: V3) -> usize {
        // A uniform tree at level `l` holds its leaves face by face in
        // Morton order, so the leaf's index follows from its key; checked
        // against the leaf stored there, else the search below.
        let keys = self.tree.keys();
        if let Some(first) = keys.first() {
            let l = first.level();
            if keys.len() == 6 << (2 * l as usize) {
                let k = Key::at(p, l);
                let (face, _, ix, iy) = k.tile();
                let i = ((face as usize) << (2 * l as usize)) | crate::key::morton(ix, iy) as usize;
                if keys.get(i) == Some(&k) {
                    return i;
                }
            }
        }
        match self.tree.cover(Key::at(p, MAX_LEVEL)) {
            Cover::Leaf(i) => i,
            c => unreachable!("a complete tree covers every point: {c:?}"),
        }
    }

    /// Leaves touching leaf `i` at an edge or a corner, ascending.
    pub fn touching(&self, i: usize) -> Vec<u32> {
        let mut out: Vec<u32> = self.neighbours(i).iter().map(|n| n.leaf).collect();
        let (face, x0, x1, y0, y1) = self.key(i).int_rect();
        let corners: Vec<(u8, u32, u32)> =
            [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].iter().flat_map(|&(x, y)| cube::point_reps(face, x, y)).collect();
        for n in self.neighbours(i) {
            for m in self.neighbours(n.leaf as usize) {
                let j = m.leaf;
                if j as usize == i || out.contains(&j) {
                    continue;
                }
                let (f, a0, a1, b0, b1) = self.key(j as usize).int_rect();
                if corners.iter().any(|&(cf, x, y)| cf == f && (a0..=a1).contains(&x) && (b0..=b1).contains(&y)) {
                    out.push(j);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Split every leaf `want(i, key)` asks for, plus the leaves 2:1 edge
    /// balance then forces (the minimal closure, so the result doesn't
    /// depend on order). Leaves at [`MAX_LEVEL`] are never split.
    pub fn refine(&mut self, want: impl Fn(usize, Key) -> bool + Sync) -> Remap {
        let keys = self.tree.keys();
        let mut mark: Vec<bool> = (0..keys.len()).into_par_iter().map(|i| keys[i].level() < MAX_LEVEL && want(i, keys[i])).collect();
        let mut work: Vec<usize> = (0..keys.len()).filter(|&i| mark[i]).collect();
        while let Some(i) = work.pop() {
            let level = keys[i].level();
            for n in self.geo.neighbours(i) {
                let j = n.leaf as usize;
                if !mark[j] && keys[j].level() < level {
                    mark[j] = true;
                    work.push(j);
                }
            }
        }
        let mut leaves = Vec::with_capacity(keys.len() + 3 * mark.iter().filter(|&&m| m).count());
        let mut origin = Vec::with_capacity(leaves.capacity());
        for (i, &k) in keys.iter().enumerate() {
            if mark[i] {
                for q in 0..4 {
                    leaves.push(k.child(q));
                    origin.push(Origin::Child { parent: i as u32, q });
                }
            } else {
                leaves.push(k);
                origin.push(Origin::Same { old: i as u32 });
            }
        }
        self.replace(leaves, origin)
    }

    /// Merge each group of four sibling leaves whose parent `want(first, parent)`
    /// asks for (`first` is the first sibling's index), unless a neighbour
    /// of the group is finer than the siblings (2:1 balance). All accepted
    /// merges apply in one pass.
    pub fn coarsen(&mut self, want: impl Fn(usize, Key) -> bool + Sync) -> Remap {
        let keys = self.tree.keys();
        let n = keys.len();
        let merge: Vec<bool> = (0..n)
            .into_par_iter()
            .map(|i| {
                let k = keys[i];
                if k.level() == 0 || k.quadrant() != 0 || i + 4 > n {
                    return false;
                }
                let parent = k.parent().expect("level > 0");
                if (1..4).any(|q| keys[i + q as usize] != parent.child(q)) {
                    return false;
                }
                let level = k.level();
                let balanced = (i..i + 4).all(|c| {
                    self.geo.neighbours(c).iter().all(|nb| {
                        let j = nb.leaf as usize;
                        (i..i + 4).contains(&j) || keys[j].level() <= level
                    })
                });
                balanced && want(i, parent)
            })
            .collect();
        let mut leaves = Vec::with_capacity(n);
        let mut origin = Vec::with_capacity(n);
        let mut i = 0;
        while i < n {
            if merge[i] {
                leaves.push(keys[i].parent().expect("level > 0"));
                origin.push(Origin::Merged { first: i as u32 });
                i += 4;
            } else {
                leaves.push(keys[i]);
                origin.push(Origin::Same { old: i as u32 });
                i += 1;
            }
        }
        self.replace(leaves, origin)
    }

    /// Plan a simultaneous refine and coarsen pass without building geometry
    /// (0d plan §3.3). `split[i]` requests splitting leaf `i`; `merge[i]`
    /// (on quadrant-0 siblings) requests merging `i..i+4`. 2:1 edge balance
    /// is enforced: splits propagate minimal closure, and any merge whose
    /// siblings contain or border a splitting leaf or a finer leaf is dropped.
    pub fn plan_changes(&self, split: &[bool], merge: &[bool]) -> Plan {
        let keys = self.tree.keys();
        let n = keys.len();
        assert_eq!(split.len(), n);
        assert_eq!(merge.len(), n);

        // 1. Propagate 2:1 closure on splits.
        let mut mark: Vec<bool> = (0..n).map(|i| keys[i].level() < MAX_LEVEL && split[i]).collect();
        let mut work: Vec<usize> = (0..n).filter(|&i| mark[i]).collect();
        while let Some(i) = work.pop() {
            let level = keys[i].level();
            for nb in self.geo.neighbours(i) {
                let j = nb.leaf as usize;
                if !mark[j] && keys[j].level() < level {
                    mark[j] = true;
                    work.push(j);
                }
            }
        }

        // 2. Filter merges for sibling completeness and 2:1 balance (taking
        //    splits into account: a splitting neighbour becomes level+1, so
        //    a sibling group cannot merge if any neighbour splits or is finer).
        let mut do_merge = vec![false; n];
        let mut i = 0;
        while i < n {
            if merge[i] && i + 4 <= n {
                let k = keys[i];
                if k.level() > 0 && k.quadrant() == 0 {
                    let parent = k.parent().expect("level > 0");
                    let siblings_ok = (1..4).all(|q| keys[i + q as usize] == parent.child(q));
                    let none_split = (i..i + 4).all(|c| !mark[c]);
                    let level = k.level();
                    let balanced = siblings_ok
                        && none_split
                        && (i..i + 4).all(|c| {
                            self.geo.neighbours(c).iter().all(|nb| {
                                let j = nb.leaf as usize;
                                if (i..i + 4).contains(&j) {
                                    return true;
                                }
                                let eff_level = keys[j].level() + u8::from(mark[j]);
                                eff_level <= level
                            })
                        });
                    if balanced {
                        do_merge[i] = true;
                        i += 4;
                        continue;
                    }
                }
            }
            i += 1;
        }

        // 3. Emit new leaves and origins in Morton order.
        let mut leaves = Vec::with_capacity(n);
        let mut origin = Vec::with_capacity(n);
        let mut idx = 0;
        while idx < n {
            if do_merge[idx] {
                leaves.push(keys[idx].parent().expect("level > 0"));
                origin.push(Origin::Merged { first: idx as u32 });
                idx += 4;
            } else if mark[idx] {
                let k = keys[idx];
                for q in 0..4 {
                    leaves.push(k.child(q));
                    origin.push(Origin::Child { parent: idx as u32, q });
                }
                idx += 1;
            } else {
                leaves.push(keys[idx]);
                origin.push(Origin::Same { old: idx as u32 });
                idx += 1;
            }
        }
        Plan { leaves, origin }
    }

    /// Apply a pre-built [`Space`] and its `origin` vector in O(1), returning
    /// the [`Remap`] carrying the old geometry for field/state remapping.
    pub fn apply_built(&mut self, new_space: Space, origin: Vec<Origin>) -> Remap {
        assert_eq!(new_space.len(), origin.len());
        let old_tree = std::mem::replace(&mut self.tree, new_space.tree);
        let old = std::mem::replace(&mut self.geo, new_space.geo);
        Remap { origin, old_keys: old_tree.leaves.clone(), old }
    }

    fn replace(&mut self, leaves: Vec<Key>, origin: Vec<Origin>) -> Remap {
        let tree = Tree { leaves };
        let geo = Geometry::build(&tree, self.seed, self.cfg.jitter);
        let old_tree = std::mem::replace(&mut self.tree, Arc::new(tree));
        let old = std::mem::replace(&mut self.geo, Arc::new(geo));
        Remap { origin, old_keys: old_tree.leaves.clone(), old }
    }

    /// Whether every edge neighbour pair differs by at most one level.
    pub fn is_balanced(&self) -> bool {
        (0..self.len()).all(|i| {
            let l = self.key(i).level() as i32;
            self.neighbours(i).iter().all(|n| (self.key(n.leaf as usize).level() as i32 - l).abs() <= 1)
        })
    }

    /// A stable hash of the keys and sample bits, in index order (FNV-1a).
    pub fn hash(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut eat = |x: u64| {
            for b in x.to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        };
        for (k, s) in self.keys().iter().zip(&self.geo.sample) {
            eat(k.bits());
            s.iter().for_each(|c| eat(c.to_bits()));
        }
        h
    }
}

/// How a [`Space`] is saved: its seed, sampling config and leaves. A
/// uniform tree saves as its level; the geometry is rebuilt on load (it is
/// a function of these), so a loaded space equals the saved one bit for bit.
#[derive(serde::Serialize, serde::Deserialize)]
enum SavedLeaves {
    Uniform(u8),
    Keys(Vec<u64>),
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedSpace {
    seed: u64,
    cfg: SpaceConfig,
    leaves: SavedLeaves,
}

impl serde::Serialize for Space {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let l = self.key(0).level();
        let uniform = self.len() == 6usize << (2 * l as usize) && self.keys().iter().all(|k| k.level() == l);
        let leaves =
            if uniform { SavedLeaves::Uniform(l) } else { SavedLeaves::Keys(self.keys().iter().map(|k| k.bits()).collect()) };
        SavedSpace { seed: self.seed, cfg: self.cfg.clone(), leaves }.serialize(s)
    }
}

impl<'de> serde::Deserialize<'de> for Space {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let saved = SavedSpace::deserialize(d)?;
        saved.cfg.check().map_err(D::Error::custom)?;
        let tree = match saved.leaves {
            // Level 12 is ~100M leaves, far past anything that runs uniformly.
            SavedLeaves::Uniform(l) if l <= 12 => Tree::uniform(l),
            SavedLeaves::Uniform(l) => return Err(D::Error::custom(format!("uniform level {l} is out of range"))),
            SavedLeaves::Keys(bits) => {
                let keys = bits
                    .into_iter()
                    .map(|b| Key::from_bits(b).ok_or_else(|| D::Error::custom(format!("bad key bits {b:#x}"))))
                    .collect::<Result<Vec<_>, _>>()?;
                Tree::from_leaves(keys).ok_or_else(|| D::Error::custom("saved leaves don't tile the sphere"))?
            }
        };
        Ok(Space::from_tree(tree, saved.seed, &saved.cfg))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_core::rng::Rng;
    use std::f64::consts::PI;

    fn cfg() -> SpaceConfig {
        SpaceConfig::default()
    }

    #[test]
    fn areas_sum_to_the_sphere() {
        for level in [0u8, 3, 6] {
            let s = Space::uniform(level, 1, &cfg());
            let total: f64 = s.areas().iter().sum();
            assert!((total - 4.0 * PI).abs() < 1e-12, "level {level}: {total}");
        }
        // The quadrature and the closed form agree where they meet, and
        // children sum to their parent.
        let k = Key::from_tile(2, 10, 517, 3);
        let closed = {
            let (u0, v0, s) = k.uv_rect();
            let a = |s: f64, t: f64| (s * t / (1.0 + s * s + t * t).sqrt()).atan_d();
            let (s0, s1, t0, t1) = (cube::warp(u0), cube::warp(u0 + s), cube::warp(v0), cube::warp(v0 + s));
            a(s1, t1) - a(s0, t1) - a(s1, t0) + a(s0, t0)
        };
        assert!(((node_area(k) - closed) / closed).abs() < 1e-9);
        let kids: f64 = (0..4).map(|q| node_area(k.child(q))).sum();
        assert!(((kids - node_area(k)) / node_area(k)).abs() < 1e-14);
        let k9 = Key::from_tile(0, 9, 3, 400);
        let kids: f64 = (0..4).map(|q| node_area(k9.child(q))).sum();
        assert!(((kids - node_area(k9)) / node_area(k9)).abs() < 1e-11);
    }

    #[test]
    fn area_ratio_is_equiangular() {
        let s = Space::uniform(5, 1, &cfg());
        let (lo, hi) = s.areas().iter().fold((f64::MAX, 0.0f64), |(a, b), &x| (a.min(x), b.max(x)));
        let r = hi / lo;
        assert!(r > 1.2 && r < 1.5, "area ratio {r}");
    }

    #[test]
    fn neighbours_are_symmetric_with_equal_lengths() {
        let mut s = Space::uniform(2, 3, &cfg());
        let mut rng = Rng::new(9);
        for _ in 0..3 {
            let pick: Vec<bool> = (0..s.len()).map(|_| rng.f64() < 0.2).collect();
            s.refine(|i, _| pick[i]);
        }
        assert!(s.is_balanced());
        for i in 0..s.len() {
            let ns = s.neighbours(i);
            assert!(ns.len() >= 4 && ns.len() <= 8, "leaf {i}: {}", ns.len());
            for n in ns {
                let back = s.neighbours(n.leaf as usize).iter().find(|m| m.leaf as usize == i).expect("symmetric");
                assert!((back.length - n.length).abs() < 1e-15);
                assert_eq!(back.dist.to_bits(), n.dist.to_bits(), "sample distance is symmetric");
                let want = arc(s.sample_pos(i), s.sample_pos(n.leaf as usize));
                assert!(n.dist > 0.0 && (n.dist - want).abs() < 1e-15);
            }
            // The face lengths add up to the perimeter.
            let k = s.key(i);
            let perimeter: f64 = Edge::ALL.iter().map(|&e| edge_length(k, e)).sum();
            let sum: f64 = ns.iter().map(|n| n.length).sum();
            assert!((sum - perimeter).abs() < 1e-12 * perimeter.max(1.0), "{sum} vs {perimeter}");
        }
    }

    #[test]
    fn locate_finds_the_leaf() {
        let mut s = Space::uniform(3, 1, &cfg());
        s.refine(|_, k| k.face() == 2 || k.tile().2 == 0);
        let mut rng = Rng::new(4);
        for _ in 0..5000 {
            let p = rng.unit_vector();
            let i = s.locate(p);
            assert!(s.key(i).contains(Key::at(p, MAX_LEVEL)));
        }
        // Samples sit in their own leaves.
        for i in 0..s.len() {
            assert_eq!(s.locate(s.sample_pos(i)), i);
        }
    }

    #[test]
    fn refine_then_coarsen_returns_and_stays_balanced() {
        let base = Space::uniform(3, 5, &cfg());
        let mut s = base.clone();
        let mut rng = Rng::new(11);
        for round in 0..6 {
            let pick: Vec<bool> = (0..s.len()).map(|_| rng.f64() < 0.15).collect();
            let r = s.refine(|i, _| pick[i]);
            assert_eq!(r.origin.len(), s.len());
            assert!(s.is_balanced(), "round {round}");
            assert!(s.tree().is_complete());
        }
        for _ in 0..10 {
            s.coarsen(|_, k| k.level() >= 3);
            assert!(s.is_balanced());
            assert!(s.tree().is_complete());
        }
        assert_eq!(s.keys(), base.keys());
        assert_eq!(s.hash(), base.hash());
    }

    #[test]
    fn touching_includes_corners() {
        let s = Space::uniform(3, 1, &cfg());
        for i in 0..s.len() {
            let t = s.touching(i);
            let (_, _, ix, iy) = s.key(i).tile();
            let corner_of_face = (ix == 0 || ix == 7) && (iy == 0 || iy == 7);
            assert_eq!(t.len(), if corner_of_face { 7 } else { 8 }, "leaf {i} {:?}", s.key(i));
        }
    }

    #[test]
    fn seeds_and_jitter_are_deterministic() {
        let a = Space::uniform(4, 42, &cfg());
        let b = Space::uniform(4, 42, &cfg());
        assert_eq!(a.hash(), b.hash());
        assert_ne!(a.hash(), Space::uniform(4, 43, &cfg()).hash());
        let c = Space::uniform(4, 42, &cfg().with_jitter(0.0));
        for i in 0..c.len() {
            assert!(length(sub(c.sample_pos(i), c.centre(i))) < 1e-15);
        }
    }

    #[test]
    fn serde_round_trip_rebuilds_the_same_space() {
        let u = Space::uniform(3, 11, &cfg());
        let bytes = postcard::to_stdvec(&u).unwrap();
        assert!(bytes.len() < 64, "a uniform space saves as its level: {} bytes", bytes.len());
        let back: Space = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(back.hash(), u.hash());
        let mut a = Space::uniform(2, 5, &cfg());
        a.refine(|i, _| i % 7 == 0);
        let back: Space = postcard::from_bytes(&postcard::to_stdvec(&a).unwrap()).unwrap();
        assert_eq!(back.hash(), a.hash());
        assert_eq!(back.len(), a.len());
    }
}
