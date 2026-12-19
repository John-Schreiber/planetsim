//! The app's copy of the world's grid: the sim's adaptive [`Space`]
//! (shared via O(1) `Arc` clone from `Frame::space`) with the fast lookups
//! and GPU tree packing the readers need (H1 / L1-2b).
//!
//! Every per-cell array the app gets from the sim is indexed by leaf, in
//! the space's Morton order. A "cell" in the app is a leaf; its position
//! is the leaf's jittered sample.
//!
//! - [`Topology::nearest_fast`] is `Space::locate` (the leaf containing the
//!   point).
//! - [`Topology::locate3`] is the kernel's three heaviest leaves at a point,
//!   renormalised, for the CPU surface-height twin and the legacy flat map.
//! - [`Topology::gpu_space_data`] packs the sorted Morton tree, level-6
//!   coarse bucket table, 2-hop candidate lists, and per-leaf Wendland sample
//!   positions/radii into two compact storage buffers for direct GPU lookup.
//! - [`Topology::neighbors`] lists edge neighbours.
//!
//! The legacy refined globe mesh (`refine.rs`) needs triangles for the flat
//! map and globe↔map blend; it is built lazily over a cached render-only
//! icosphere ([`render_icosphere`]) whose vertices sample the space through
//! `locate3`.

use std::sync::Arc;

use bevy::prelude::Vec4;
use sim::geom::{V3, length, sub, normalize, triple};
use sim_space::{Key, Space};

/// Coarse bucket level for GPU O(1) leaf lookup: 6 faces × 4^6 = 24,576 buckets.
pub(crate) const GPU_BUCKET_LEVEL: u8 = 6;
/// Number of coarse buckets per face (`4^GPU_BUCKET_LEVEL`).
pub(crate) const GPU_BUCKETS_PER_FACE: usize = 1 << (2 * GPU_BUCKET_LEVEL as usize);

/// GPU-ready adaptive quadtree and per-leaf Wendland kernel samples.
///
/// Uploaded to `@group(3) @binding(15)` (`space_tree: array<u32>`) and
/// `@group(3) @binding(17)` (`space_samples: array<vec4<f32>>`) atomically with
/// the smoother's `cell_data` whenever the tree changes (`space_gen`).
///
/// `tree` layout (`array<u32>`):
/// - `[0]`: `n_leaves`
/// - `[1]`: `morton_off` (start of `leaf_morton[n_leaves]`)
/// - `[2]`: `cand_off_off` (start of `cand_off[n_leaves + 1]`)
/// - `[3]`: `cand_off` (start of `cand[..]`, leaf indices within 2 edge hops)
/// - `[4 .. 4 + 2 * 6 * 4096]`: per-bucket `(lo, hi)` leaf index ranges for
///   `(face << 12) | morton6(u, v)`
/// - `[morton_off ..]`: per-leaf 32-bit left-aligned Morton key (level 16)
/// - `[cand_off_off ..]`: per-leaf CSR offsets into `cand`
/// - `[cand_off ..]`: candidate leaf indices
///
/// `samples` layout (`array<vec4<f32>>`, length `n_leaves`):
/// - `xyz`: leaf jittered sample position on the unit sphere (Bevy axes)
/// - `w`: `1.0 / (kernel_radius * sqrt(area))` (pre-inverted Wendland radius)
#[derive(Clone)]
pub(crate) struct GpuSpaceData {
    pub(crate) space_gen: u64,
    pub(crate) space: Arc<Space>,
    pub(crate) topology: Arc<Topology>,
    pub(crate) tree: Vec<u32>,
    pub(crate) samples: Vec<Vec4>,
}

/// Extract the 32-bit left-aligned Morton path (levels 1..=16) from a `Key`.
#[inline]
pub(crate) fn key_morton32(key: Key) -> u32 {
    ((key.bits() >> 29) & 0xffff_ffff) as u32
}

/// Spread the low 16 bits of `x` to the even bits of a `u32` (mirrors WGSL `spread16`).
#[inline]
pub(crate) fn spread16(x: u32) -> u32 {
    let mut v = x & 0xffff;
    v = (v | (v << 8)) & 0x00ff_00ff;
    v = (v | (v << 4)) & 0x0f0f_0f0f;
    v = (v | (v << 2)) & 0x3333_3333;
    v = (v | (v << 1)) & 0x5555_5555;
    v
}

/// CPU mirror of WGSL `locate_leaf(face, uv)` over `GpuSpaceData::tree`.
#[cfg(test)]
pub(crate) fn gpu_locate_leaf(tree: &[u32], face: u32, u: f32, v: f32) -> u32 {
    let ix = ((u.clamp(0.0, 1.0) * 65536.0) as u32).min(65535);
    let iy = ((v.clamp(0.0, 1.0) * 65536.0) as u32).min(65535);
    let m = spread16(ix) | (spread16(iy) << 1);
    let b = ((face << 12) | (m >> 20)) as usize;
    let mut lo = tree[4 + b * 2];
    let mut hi = tree[4 + b * 2 + 1];
    if lo + 1 >= hi {
        return lo;
    }
    let morton_off = tree[1] as usize;
    while lo + 1 < hi {
        let mid = (lo + hi) >> 1;
        if tree[morton_off + mid as usize] <= m {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// The world's space as the app reads it.
#[derive(Clone)]
pub(crate) struct Topology {
    pub(crate) space: Arc<Space>,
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
        let n = space.len();
        let mut nbr_off = Vec::with_capacity(n + 1);
        let mut nbr = Vec::with_capacity(n * 4);
        nbr_off.push(0);
        for i in 0..n {
            nbr.extend(space.neighbours(i).iter().map(|nb| nb.leaf));
            nbr_off.push(nbr.len() as u32);
        }
        // Build 2-hop candidate lists in parallel using a small stack buffer
        // per leaf (zero heap allocations for the common <= 32 case).
        let lists: Vec<([u32; 32], u8, Option<Vec<u32>>)> = {
            use rayon::prelude::*;
            (0..n)
                .into_par_iter()
                .map(|i| {
                    let mut buf = [0u32; 32];
                    let mut len = 1usize;
                    buf[0] = i as u32;
                    let mut spill: Option<Vec<u32>> = None;
                    let push = |v: u32, buf: &mut [u32; 32], len: &mut usize, spill: &mut Option<Vec<u32>>| {
                        if let Some(s) = spill.as_mut() {
                            if !s.contains(&v) {
                                s.push(v);
                            }
                        } else if !buf[..*len].contains(&v) {
                            if *len < 32 {
                                buf[*len] = v;
                                *len += 1;
                            } else {
                                let mut s = Vec::with_capacity(48);
                                s.extend_from_slice(&buf[..*len]);
                                s.push(v);
                                *spill = Some(s);
                            }
                        }
                    };
                    let n1 = space.neighbours(i);
                    for a in n1 {
                        push(a.leaf, &mut buf, &mut len, &mut spill);
                    }
                    for a in n1 {
                        for b in space.neighbours(a.leaf as usize) {
                            push(b.leaf, &mut buf, &mut len, &mut spill);
                        }
                    }
                    if let Some(s) = spill.as_mut() {
                        s.sort_unstable();
                    } else {
                        buf[..len].sort_unstable();
                    }
                    (buf, len as u8, spill)
                })
                .collect()
        };
        let mut cand_off = Vec::with_capacity(n + 1);
        let mut cand = Vec::with_capacity(n * 14);
        cand_off.push(0);
        for (buf, len, spill) in &lists {
            if let Some(s) = spill {
                cand.extend_from_slice(s);
            } else {
                cand.extend_from_slice(&buf[..*len as usize]);
            }
            cand_off.push(cand.len() as u32);
        }
        let spacing = sim::grid::mean_spacing(&space);
        Topology { space: Arc::new(space), pos, nbr_off, nbr, cand_off, cand, spacing }
    }

    /// The leaves within two edge hops of leaf `i` (itself included): every
    /// sample whose kernel can weigh at a point inside it.
    pub(crate) fn candidates(&self, i: usize) -> &[u32] {
        &self.cand[self.cand_off[i] as usize..self.cand_off[i + 1] as usize]
    }

    /// Key of leaf `i`.
    #[inline]
    pub(crate) fn key(&self, i: usize) -> Key {
        self.space.key(i)
    }

    /// Leaf index of exact key `k`, if present in this space.
    #[inline]
    pub(crate) fn index_of_key(&self, k: Key) -> Option<usize> {
        self.space.keys().binary_search(&k).ok()
    }

    /// Pack this adaptive space into compact GPU storage buffers (`space_tree`
    /// and `space_samples`) for direct shader leaf lookup and Wendland gather.
    pub(crate) fn gpu_space_data(&self, space_gen: u64) -> GpuSpaceData {
        let keys = self.space.keys();
        let n = keys.len();
        let total_buckets = 6 * GPU_BUCKETS_PER_FACE;
        let morton_off = 4 + total_buckets * 2;
        let cand_off_off = morton_off + n;
        let cand_start = cand_off_off + n + 1;
        let mut tree = vec![0u32; cand_start + self.cand.len()];
        tree[0] = n as u32;
        tree[1] = morton_off as u32;
        tree[2] = cand_off_off as u32;
        tree[3] = cand_start as u32;

        // Fill level-6 coarse buckets: (lo, hi) leaf range per bucket.
        let side = 1u32 << GPU_BUCKET_LEVEL;
        for face in 0..6u8 {
            let face_base = (face as usize) * GPU_BUCKETS_PER_FACE;
            for iy in 0..side {
                let sy = spread16(iy) << 1;
                for ix in 0..side {
                    let b = face_base + (spread16(ix) | sy) as usize;
                    let k = Key::from_tile(face, GPU_BUCKET_LEVEL, ix, iy);
                    let i = keys.partition_point(|l| *l <= k);
                    let (lo, hi) = if i > 0 && keys[i - 1].contains(k) {
                        (i - 1, i)
                    } else {
                        let end = k.end();
                        let j = i + keys[i..].partition_point(|l| l.bits() < end);
                        (i, j)
                    };
                    tree[4 + b * 2] = lo as u32;
                    tree[4 + b * 2 + 1] = hi as u32;
                }
            }
        }

        for (i, &k) in keys.iter().enumerate() {
            tree[morton_off + i] = key_morton32(k);
        }
        tree[cand_off_off..cand_off_off + self.cand_off.len()].copy_from_slice(&self.cand_off);
        tree[cand_start..].copy_from_slice(&self.cand);

        let k_rad = self.space.config().kernel_radius;
        let samples: Vec<Vec4> = (0..n)
            .map(|i| {
                let b = crate::util::math::to_bevy(self.pos[i]);
                let inv_r = (1.0 / (k_rad * self.space.area(i).sqrt()).max(1e-9)) as f32;
                Vec4::new(b.x, b.y, b.z, inv_r)
            })
            .collect();

        GpuSpaceData { space_gen, space: self.space.clone(), topology: Arc::new(self.clone()), tree, samples }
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

    /// Normalised Wendland C2 weights over the exact 2-hop candidate list
    /// (`self.cand`) uploaded to the GPU in [`Topology::gpu_space_data`],
    /// matching `globe_vertex.wesl::accum_space` leaf for leaf.
    pub(crate) fn accum_weights(&self, p: V3) -> Vec<(usize, f64)> {
        let c = self.space.locate(p);
        let radius = self.space.config().kernel_radius;
        let cands = &self.cand[self.cand_off[c] as usize..self.cand_off[c + 1] as usize];
        let mut out = Vec::with_capacity(cands.len());
        let mut total = 0.0;
        for &j in cands {
            let ji = j as usize;
            let r = (radius * self.space.area(ji).sqrt()).max(1e-9);
            let q = length(sub(p, self.pos[ji])) / r;
            if q < 1.0 {
                let w = sim_space::sample::wendland(q);
                if w > 0.0 {
                    total += w;
                    out.push((ji, w));
                }
            }
        }
        if total > 0.0 {
            let inv = 1.0 / total;
            for (_, w) in &mut out {
                *w *= inv;
            }
        } else {
            out.push((c, 1.0));
        }
        out
    }

    /// The kernel's three heaviest leaves at `p` and their weights, summing
    /// to 1 (the space's Wendland kernel, `Space::weights`, over the leaves
    /// within two hops of the containing leaf). Fewer than three leaves in
    /// reach repeat the first with weight 0.
    pub(crate) fn locate3(&self, p: V3) -> ([u32; 3], [f32; 3]) {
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

    #[test]
    fn gpu_locate_leaf_matches_space_locate_on_adaptive_tree() {
        let mut space = sim::grid::uniform(4, 7);
        // Refine a coastal/mountain band up to level 8.
        for _ in 0..4 {
            let mut count = 0usize;
            let split: Vec<bool> = (0..space.len())
                .map(|i| {
                    if count < 128 && space.centre(i)[2].abs() < 0.15 && space.key(i).level() < 8 {
                        count += 1;
                        true
                    } else {
                        false
                    }
                })
                .collect();
            if count == 0 {
                break;
            }
            space.refine(|i, _| split[i]);
        }
        assert!(space.finest_level() >= 7);
        let topo = Topology::from_space(space);
        let gpu = topo.gpu_space_data(1);
        for face in 0..6u8 {
            for iy in 0..25 {
                let v = (iy as f64 + 0.37) / 25.0;
                for ix in 0..25 {
                    let u = (ix as f64 + 0.61) / 25.0;
                    let sim_d = sim_space::cube::face_uv_to_dir(face, u, v);
                    let expected = topo.space.locate(sim_d) as u32;
                    let got = gpu_locate_leaf(&gpu.tree, face as u32, u as f32, v as f32);
                    assert_eq!(got, expected, "face {face} ({u}, {v})");
                }
            }
        }
    }
}
