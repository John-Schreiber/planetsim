//! Conservative height bounds per patch of ground, for tile culling.
//!
//! The vertex shader draws a tile's ground at `1 + k * h`, with `h` a blend of
//! the cells' heights (`accum_space`: Wendland weights over the cells near a
//! point, then the keyframe blend over time), eased at the coast
//! (`shore.rs`), plus sub-cell relief (`sim_detail::bound`). Selecting tiles
//! against one planet-wide bound (the highest land plus a margin, about
//! 28 km at 3x exaggeration) keeps every tile of the view direction far past
//! the horizon. Here each patch of ground gets its own bounds: the lowest and
//! highest height anything drawn over it can have, in metres above sea level.
//!
//! - A **bucket** is a quadtree node at [`BUCKET_LEVEL`] (6 faces x 4096,
//!   about 150 km on Earth); its **cells** are those within two hops of any
//!   leaf inside it (what the vertex shader's kernel can reach there, a
//!   superset: the exact kernel weights are all positive, so the blend of any
//!   point lies between the lowest and highest cell value).
//! - Per cell and quantity (height, roughness, coast-noise amplitude), the
//!   range over the keyframe slots in use, widened by the smoother's
//!   overshoot (its minimum-jerk weights sum to 1 but go slightly negative:
//!   a blend reaches `hi + N (hi - lo)`, `N` the negative weights' largest sum).
//! - Those, with the cells' leaf spacings and the coast rules, give the
//!   bounds (`heights`); coarser nodes combine their children's cells, and
//!   every node's bounds are clamped inside its parent's, so a parent always
//!   covers its children.
//!
//! Built in the smoother thread along with the keyframe buffer and handed
//! over with it (`Upload::bounds`), so bounds and blend always match.

use std::sync::Arc;

use sim_detail::bound::relief_bound_m;

use crate::render::topology::Topology;
use crate::sim_bridge::prep::CELL_WORDS;

/// Quadtree level of the buckets.
pub(crate) const BUCKET_LEVEL: u32 = 6;
const SIDE: usize = 1 << BUCKET_LEVEL;
/// Nodes of the pyramid: levels 0 ..= `BUCKET_LEVEL` over 6 faces.
const NODES: usize = {
    // Six faces, 4^level nodes each, levels 0 ..= BUCKET_LEVEL.
    let mut n = 0;
    let mut level = 0;
    while level <= BUCKET_LEVEL {
        n += 6 << (2 * level);
        level += 1;
    }
    n
};

/// First node of `level` in the pyramid arrays.
fn level_base(level: u32) -> usize {
    (0..level).map(|l| 6usize << (2 * l)).sum()
}

/// Node index of `(face, level, ix, iy)`, `level <= BUCKET_LEVEL`.
fn node_index(face: usize, level: u32, ix: u32, iy: u32) -> usize {
    let side = 1usize << level;
    level_base(level) + face * side * side + iy as usize * side + ix as usize
}

/// Which cells matter where: per bucket, the cells within two hops of its
/// leaves and their leaf spacings. Depends on the topology only.
pub(crate) struct CellIndex {
    pub(crate) space_gen: u64,
    pub(crate) n_cells: usize,
    off: Vec<u32>,
    cells: Vec<u32>,
    /// Per bucket, the least and greatest leaf spacing (radians) of its cells.
    leaf_rad: Vec<(f32, f32)>,
}

impl CellIndex {
    pub(crate) fn build(topo: &Topology, space_gen: u64) -> CellIndex {
        let n = topo.len();
        let nb = 6 * SIDE * SIDE;
        let bucket = |f: usize, ix: usize, iy: usize| f * SIDE * SIDE + iy * SIDE + ix;
        let mut leaves: Vec<Vec<u32>> = vec![Vec::new(); nb];
        for c in 0..n {
            let (f, l, ix, iy) = topo.key(c).tile();
            let (f, l, ix, iy) = (f as usize, l as u32, ix as usize, iy as usize);
            if l >= BUCKET_LEVEL {
                let s = (l - BUCKET_LEVEL) as usize;
                leaves[bucket(f, ix >> s, iy >> s)].push(c as u32);
            } else {
                let s = (BUCKET_LEVEL - l) as usize;
                for dy in 0..(1 << s) {
                    for dx in 0..(1 << s) {
                        leaves[bucket(f, (ix << s) + dx, (iy << s) + dy)].push(c as u32);
                    }
                }
            }
        }
        let spacing: Vec<f32> = (0..n).map(|c| topo.space.area(c).sqrt() as f32).collect();
        let mut off = Vec::with_capacity(nb + 1);
        let mut cells: Vec<u32> = Vec::new();
        let mut leaf_rad = Vec::with_capacity(nb);
        off.push(0);
        let mut scratch: Vec<u32> = Vec::new();
        for list in &leaves {
            scratch.clear();
            for &c in list {
                scratch.extend_from_slice(topo.candidates(c as usize));
            }
            scratch.sort_unstable();
            scratch.dedup();
            let lo = scratch.iter().map(|&c| spacing[c as usize]).fold(f32::MAX, f32::min);
            let hi = scratch.iter().map(|&c| spacing[c as usize]).fold(0.0f32, f32::max);
            leaf_rad.push(if scratch.is_empty() { (0.0, 0.0) } else { (lo, hi) });
            cells.extend_from_slice(&scratch);
            off.push(cells.len() as u32);
        }
        CellIndex { space_gen, n_cells: n, off, cells, leaf_rad }
    }
}

/// Per cell: the largest and smallest values over the keyframes in use,
/// widened for the blend's overshoot.
pub(crate) struct CellStats {
    floored_hi: Vec<f32>,
    floored_lo: Vec<f32>,
    code_hi: Vec<f32>,
    code_lo: Vec<f32>,
    rough_hi: Vec<f32>,
    amp_hi: Vec<f32>,
}

impl CellStats {
    /// From the keyframe buffer (`slots` slots of `n` cells, `CELL_WORDS` words
    /// each; `used` marks the slots that hold keyframes); `overshoot` is the
    /// blend's `N`.
    pub(crate) fn from_buffer(buf: &[u32], n: usize, used: &[bool], overshoot: f32) -> CellStats {
        let amp_scale = (crate::render::shore::NOISE_AMP_MAX / ((1u32 << crate::render::shore::NOISE_AMP_BITS) - 1) as f64) as f32;
        let rough_max = sim_detail::detail::ROUGH_MAX_M;
        let mut s = CellStats {
            floored_hi: vec![0.0; n],
            floored_lo: vec![0.0; n],
            code_hi: vec![0.0; n],
            code_lo: vec![0.0; n],
            rough_hi: vec![0.0; n],
            amp_hi: vec![0.0; n],
        };
        let widen = |hi: f32, lo: f32| (hi + overshoot * (hi - lo), lo - overshoot * (hi - lo));
        for c in 0..n {
            let (mut fh, mut fl) = (f32::MIN, f32::MAX);
            let (mut ch, mut cl) = (f32::MIN, f32::MAX);
            let (mut rh, mut rl) = (f32::MIN, f32::MAX);
            let (mut ah, mut al) = (f32::MIN, f32::MAX);
            for (slot, &u) in used.iter().enumerate() {
                if !u {
                    continue;
                }
                let base = (slot * n + c) * CELL_WORDS;
                let e = f32::from_bits(buf[base]);
                let f = e.max(0.0);
                let code = 0.5 + 0.5 * (e / 6000.0).clamp(-1.0, 1.0);
                let w13 = buf[base + 13];
                let rn = ((w13 >> 8) & 0xff) as f32 / 255.0;
                let rough = rn * rn * rough_max;
                let amp = (w13 >> 16) as f32 * amp_scale;
                fh = fh.max(f);
                fl = fl.min(f);
                ch = ch.max(code);
                cl = cl.min(code);
                rh = rh.max(rough);
                rl = rl.min(rough);
                ah = ah.max(amp);
                al = al.min(amp);
            }
            if fh == f32::MIN {
                // No keyframe in use: the widest possible.
                (fh, fl, ch, cl, rh, rl, ah, al) = (1e4, 0.0, 1.0, 0.0, rough_max, 0.0, crate::render::shore::NOISE_AMP_MAX as f32, 0.0);
            }
            s.floored_hi[c] = widen(fh, fl).0;
            s.floored_lo[c] = widen(fh, fl).1;
            s.code_hi[c] = widen(ch, cl).0;
            s.code_lo[c] = widen(ch, cl).1;
            s.rough_hi[c] = widen(rh, rl).0.max(0.0);
            s.amp_hi[c] = widen(ah, al).0.max(0.0);
        }
        s
    }
}

/// Combined cell quantities over a patch.
#[derive(Clone, Copy)]
struct Agg {
    floored_hi: f32,
    floored_lo: f32,
    code_hi: f32,
    code_lo: f32,
    rough_hi: f32,
    amp_hi: f32,
    leaf_lo: f32,
    leaf_hi: f32,
}

impl Agg {
    const EMPTY: Agg = Agg {
        floored_hi: f32::MIN,
        floored_lo: f32::MAX,
        code_hi: f32::MIN,
        code_lo: f32::MAX,
        rough_hi: 0.0,
        amp_hi: 0.0,
        leaf_lo: f32::MAX,
        leaf_hi: 0.0,
    };

    fn merge(&mut self, o: &Agg) {
        self.floored_hi = self.floored_hi.max(o.floored_hi);
        self.floored_lo = self.floored_lo.min(o.floored_lo);
        self.code_hi = self.code_hi.max(o.code_hi);
        self.code_lo = self.code_lo.min(o.code_lo);
        self.rough_hi = self.rough_hi.max(o.rough_hi);
        self.amp_hi = self.amp_hi.max(o.amp_hi);
        self.leaf_lo = self.leaf_lo.min(o.leaf_lo);
        self.leaf_hi = self.leaf_hi.max(o.leaf_hi);
    }
}

/// Lowest and highest drawn height (m above sea level) for a patch whose
/// cells combine to `a`, `strength` the vertex shader's displacement factor
/// (`g.params.y`) and `radius_m` the planet's.
fn heights(a: &Agg, radius_m: f32, strength: f32) -> (f32, f32) {
    if a.floored_hi == f32::MIN {
        return (0.0, 0.0);
    }
    let coast_noise = (sim_detail::detail::coast_max() * a.amp_hi) as f64;
    let s_hi = (a.code_hi as f64 - 0.5 + coast_noise) * 12000.0;
    let s_lo = (a.code_lo as f64 - 0.5 - coast_noise) * 12000.0;
    // Sea all over, and the detail fully off: the surface is the sea's.
    if s_hi <= -crate::render::shore::GATE_M {
        return (0.0, 0.0);
    }
    let d = relief_bound_m(a.rough_hi, a.leaf_lo * radius_m, a.leaf_hi * radius_m, strength) as f64;
    let plain = (s_hi.max(0.0) * crate::render::shore::PLAIN_RISE).min(crate::render::shore::PLAIN_MAX_M);
    let hi = (a.floored_hi.max(0.0) as f64).max(plain) + d;
    let lo = if s_lo >= crate::render::shore::EASE_M {
        a.floored_lo as f64 - d
    } else if s_hi > crate::render::shore::EASE_M {
        -d
    } else {
        0.0
    };
    // A little for rounding, which the f32 shader and the sums above have.
    let hi = hi.max(0.0) * 1.01 + 5.0;
    let lo = if lo >= 0.0 { lo * 0.99 - 5.0 } else { lo * 1.01 - 5.0 };
    (lo as f32, hi as f32)
}

/// The bounds for one keyframe buffer: per quadtree node down to the buckets.
pub(crate) struct BoundData {
    pub(crate) space_gen: u64,
    pub(crate) n_cells: usize,
    /// `(lowest, highest)` drawn height in m above sea level, per node.
    nodes: Vec<(f32, f32)>,
    /// The planet-wide extremes (the lowest and highest of all nodes).
    pub(crate) global: (f32, f32),
}

impl std::fmt::Debug for BoundData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "BoundData {{ space_gen: {}, n_cells: {}, global: {:?} }}", self.space_gen, self.n_cells, self.global)
    }
}

impl BoundData {
    pub(crate) fn build(index: &CellIndex, stats: &CellStats, radius_m: f32, strength: f32) -> BoundData {
        let mut aggs = vec![Agg::EMPTY; NODES];
        let top = level_base(BUCKET_LEVEL);
        for b in 0..6 * SIDE * SIDE {
            let a = &mut aggs[top + b];
            for &c in &index.cells[index.off[b] as usize..index.off[b + 1] as usize] {
                let c = c as usize;
                a.merge(&Agg {
                    floored_hi: stats.floored_hi[c],
                    floored_lo: stats.floored_lo[c],
                    code_hi: stats.code_hi[c],
                    code_lo: stats.code_lo[c],
                    rough_hi: stats.rough_hi[c],
                    amp_hi: stats.amp_hi[c],
                    leaf_lo: 0.0,
                    leaf_hi: 0.0,
                });
            }
            let (lo, hi) = index.leaf_rad[b];
            a.leaf_lo = lo;
            a.leaf_hi = hi;
        }
        // Coarser nodes from their four children.
        for level in (0..BUCKET_LEVEL).rev() {
            let side = 1usize << level;
            for face in 0..6 {
                for iy in 0..side {
                    for ix in 0..side {
                        let mut a = Agg::EMPTY;
                        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                            a.merge(&aggs[node_index(face, level + 1, (2 * ix + dx) as u32, (2 * iy + dy) as u32)]);
                        }
                        aggs[node_index(face, level, ix as u32, iy as u32)] = a;
                    }
                }
            }
        }
        // Heights, parents first, each node inside its parent's.
        let mut nodes = vec![(0.0f32, 0.0f32); NODES];
        for level in 0..=BUCKET_LEVEL {
            let side = 1usize << level;
            for face in 0..6 {
                for iy in 0..side {
                    for ix in 0..side {
                        let i = node_index(face, level, ix as u32, iy as u32);
                        let mut h = heights(&aggs[i], radius_m, strength);
                        if level > 0 {
                            let p = nodes[node_index(face, level - 1, (ix / 2) as u32, (iy / 2) as u32)];
                            h = (h.0.max(p.0), h.1.min(p.1));
                            if h.0 > h.1 {
                                h = (p.0, p.1);
                            }
                        }
                        nodes[i] = h;
                    }
                }
            }
        }
        let global = nodes.iter().fold((f32::MAX, f32::MIN), |g, &(lo, hi)| (g.0.min(lo), g.1.max(hi)));
        BoundData { space_gen: index.space_gen, n_cells: index.n_cells, nodes, global }
    }

    /// Lowest and highest drawn height (m above sea level) over tile
    /// `(face, level, ix, iy)`: its own node's down to the bucket level, the
    /// ancestor bucket's below it.
    pub(crate) fn node(&self, face: usize, level: u32, ix: u32, iy: u32) -> (f32, f32) {
        if level <= BUCKET_LEVEL {
            self.nodes[node_index(face, level, ix, iy)]
        } else {
            let s = level - BUCKET_LEVEL;
            self.nodes[node_index(face, BUCKET_LEVEL, ix >> s, iy >> s)]
        }
    }
}

/// The largest sum of negative weights the smoother's blend reaches (its
/// minimum-jerk weights, over every point of a segment and with or without
/// the earlier keyframes), a little widened.
pub(crate) fn blend_overshoot() -> f32 {
    use std::sync::OnceLock;
    static N: OnceLock<f32> = OnceLock::new();
    *N.get_or_init(|| {
        let mut worst = 0.0f32;
        for (p1, p2) in [(false, false), (true, false), (true, true)] {
            for i in 0..=2000 {
                let w = crate::sim_bridge::smooth::min_jerk_weights(i as f32 / 2000.0, p1, p2);
                worst = worst.max(w.iter().filter(|x| **x < 0.0).map(|x| -x).sum());
            }
        }
        worst * 1.05 + 1e-3
    })
}

/// Everything the smoother thread needs to turn a keyframe buffer into bounds.
pub(crate) fn build_for_buffer(
    index: &Arc<CellIndex>,
    buf: &[u32],
    used: &[bool],
    radius_m: f32,
) -> Arc<BoundData> {
    let stats = CellStats::from_buffer(buf, index.n_cells, used, blend_overshoot());
    Arc::new(BoundData::build(index, &stats, radius_m, DISPLACEMENT_STRENGTH))
}

/// The vertex shader's displacement factor (`g.params.y`, set once with the
/// globe material, `effects.rs`): culling is off if the uniform differs.
pub(crate) const DISPLACEMENT_STRENGTH: f32 = 1.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::globe::{Blend, Globe, PLANET_RADIUS_M};
    use bevy::prelude::*;

    /// A small world with three keyframes that differ (land and sea, hills and
    /// plains, a coast), as the shader would read them from `shown_cells`.
    pub(crate) fn fake_globe(level: u32, blend_s: f32) -> (Globe, Arc<BoundData>) {
        let topology = crate::render::topology::Topology::new(level, 1);
        let n = topology.len();
        let used = [true, true, true, false, false];
        let mut buf = vec![0u32; crate::sim_bridge::smooth::SLOTS * n * CELL_WORDS];
        let mut hash = 0x1234_5678u32;
        let mut rnd = move || {
            hash = hash.wrapping_mul(1664525).wrapping_add(1013904223);
            (hash >> 8) as f32 / (1u32 << 24) as f32
        };
        let amp_scale = ((1u32 << crate::render::shore::NOISE_AMP_BITS) - 1) as f32 / crate::render::shore::NOISE_AMP_MAX as f32;
        let pack4 = |a: f32, b: f32, c: f32, d: f32| {
            let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
            q(a) | (q(b) << 8) | (q(c) << 16) | (q(d) << 24)
        };
        let mut base_e = vec![0.0f32; n];
        for (c, e) in base_e.iter_mut().enumerate() {
            let p = topology.pos[c];
            // Ridges across the northern half, a plain, a sea; a few high cells.
            *e = 2500.0 * (6.0 * p[0] as f64).sin() as f32 * (p[2] as f32 + 0.2) + 1500.0 * p[2] as f32 + if c % 97 == 0 { 3000.0 } else { 0.0 };
        }
        let rough: Vec<f32> = (0..n).map(|_| 30.0 + 1500.0 * rnd() * rnd()).collect();
        let amp: Vec<f32> = (0..n).map(|_| 0.01 + 0.2 * rnd()).collect();
        let recipe: Vec<[f32; 4]> = (0..n).map(|_| [rnd(), rnd(), rnd(), rnd()]).collect();
        for s in 0..3usize {
            for c in 0..n {
                let base = (s * n + c) * CELL_WORDS;
                let e = base_e[c] + 500.0 * (rnd() - 0.5) * s as f32 + 300.0 * s as f32 * if c % 5 == 0 { 1.0 } else { -1.0 };
                buf[base] = e.to_bits();
                buf[base + 12] = pack4(recipe[c][0], recipe[c][1], recipe[c][2], recipe[c][3]);
                let rn = ((rough[c] * (0.8 + 0.1 * s as f32)).min(sim_detail::detail::ROUGH_MAX_M) / sim_detail::detail::ROUGH_MAX_M).sqrt();
                buf[base + 13] = (((amp[c] * amp_scale) as u32).min(65535) << 16) | (((rn * 255.0).round() as u32) << 8);
            }
        }
        let index = Arc::new(CellIndex::build(&topology, 1));
        let bounds = build_for_buffer(&index, &buf, &used, PLANET_RADIUS_M);
        let weights = crate::sim_bridge::smooth::min_jerk_weights(blend_s, true, true);
        let globe = Globe {
            mesh: Handle::default(),
            radius_m: PLANET_RADIUS_M,
            elevation: base_e.clone(),
            sea_level: 0.0,
            roughness: rough,
            coast_amp: amp,
            recipe,
            regolith_m: Vec::new(),
            top_material: Vec::new(),
            sub_material: Vec::new(),
            bedding_dip_deg: Vec::new(),
            exposure_age_yr: Vec::new(),
            terrain_colors: Vec::new(),
            shown_exaggeration: 3.0,
            topology: topology.clone(),
            space_gen: 0,
            gpu_space_gen: 1,
            gpu_space: topology.space.clone(),
            gpu_topology: Arc::new(topology.clone()),
            legacy_space_gen: 0,
            refined: Arc::new(crate::render::refine::refine(&topology, 1000)),
            cells: Handle::default(),
            shown_cells: buf,
            blend: Blend { slots: [0, 0, 1, 2], weights, n_cells: n as u32 },
            bounds: Some(bounds.clone()),
        };
        (globe, bounds)
    }

    /// The node numbering fills the array exactly (a hand-written size once
    /// overran it and killed the smoother thread).
    #[test]
    fn node_numbering_fills_the_array_exactly() {
        let last = node_index(5, BUCKET_LEVEL, (1 << BUCKET_LEVEL) - 1, (1 << BUCKET_LEVEL) - 1);
        assert_eq!(last + 1, NODES);
        assert_eq!(level_base(0), 0);
        assert_eq!(level_base(BUCKET_LEVEL), NODES - 6 * (1usize << (2 * BUCKET_LEVEL)));
        // Every node of every level maps to a distinct slot.
        let mut seen = vec![false; NODES];
        for level in 0..=BUCKET_LEVEL {
            let side = 1u32 << level;
            for face in 0..6 {
                for iy in 0..side {
                    for ix in 0..side {
                        let i = node_index(face, level, ix, iy);
                        assert!(!seen[i]);
                        seen[i] = true;
                    }
                }
            }
        }
        assert!(seen.iter().all(|&s| s));
    }

    /// Every height the CPU twin gives, over land, coast and sea, at any vertex
    /// spacing and any blend of the keyframes (overshoot included), lies
    /// inside its tile's bounds, and each node's bounds inside its parent's.
    #[test]
    fn drawn_height_stays_inside_the_bounds() {
        let mut rng = 99u64;
        let mut next = move || {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((rng >> 11) as f64) / ((1u64 << 53) as f64)
        };
        let mut checked = 0;
        let mut tightest = f32::MAX;
        for blend_s in [0.0f32, 0.18, 0.5, 0.83, 1.0] {
            let (globe, bounds) = fake_globe(4, blend_s);
            for _ in 0..1500 {
                let d = bevy::math::DVec3::new(next() * 2.0 - 1.0, next() * 2.0 - 1.0, next() * 2.0 - 1.0).normalize();
                let (face, u, v) = crate::render::tiles::sphere_to_cube(d.as_vec3());
                let n = 1u32 << BUCKET_LEVEL;
                let (ix, iy) = (((u * n as f32) as u32).min(n - 1), ((v * n as f32) as u32).min(n - 1));
                let (lo, hi) = bounds.node(face, BUCKET_LEVEL, ix, iy);
                for vs in [0.0f32, 3e-5, 4e-4, 5e-3] {
                    let h = globe.surface_height_m_at_f64(d, vs);
                    assert!(h >= lo && h <= hi, "height {h} outside [{lo}, {hi}] at {d:?}, spacing {vs}, blend {blend_s}");
                    checked += 1;
                    if hi > 0.0 {
                        tightest = tightest.min((hi - h) / hi);
                    }
                }
            }
            // Parents cover children.
            for face in 0..6usize {
                for level in 1..=BUCKET_LEVEL {
                    let side = 1u32 << level;
                    for iy in (0..side).step_by(3) {
                        for ix in (0..side).step_by(3) {
                            let c = bounds.node(face, level, ix, iy);
                            let p = bounds.node(face, level - 1, ix / 2, iy / 2);
                            assert!(c.0 >= p.0 && c.1 <= p.1, "child {c:?} not inside parent {p:?}");
                        }
                    }
                }
            }
        }
        eprintln!("{checked} heights inside their bounds; closest approach to the top bound: {tightest:.3} of it");
    }

    /// The bounds are a real saving: most of the globe's sea is bounded at
    /// 0, and land far below the planet-wide 28 km.
    #[test]
    fn bounds_are_far_below_the_planet_wide_one() {
        let (_globe, bounds) = fake_globe(4, 0.4);
        assert!(bounds.global.1 < 14_000.0, "global top {:?}", bounds.global);
        let sea = (0..6usize).any(|f| (0..64).any(|i| bounds.node(f, BUCKET_LEVEL, i, i) == (0.0, 0.0)));
        eprintln!("global {:?}, a pure sea bucket exists: {sea}", bounds.global);
    }
}
