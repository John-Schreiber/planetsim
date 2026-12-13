//! Jittered samples and smooth interpolation (`docs/sim-space.md` §3).
//!
//! Each leaf's values live at one sample point inside it, offset from the
//! centre by a hash of `(seed, key)`. One jittered point per cell has a
//! spectrum that vanishes at low frequencies (no clumps or gaps larger than
//! a cell), which keeps the grid from printing on the world.
//!
//! [`Space::sample`] interpolates a per-leaf field anywhere with a
//! per-sample Wendland C2 kernel (Shepard weights): constants to rounding,
//! smooth across level changes and seams, never "the cell's value".

use sim_core::geom::{V3, length, sub};

use crate::key::Key;
use crate::space::Space;

#[inline]
fn splitmix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Two uniform numbers in `[0, 1)` from `(seed, key)` alone.
pub fn hash2(seed: u64, key: Key) -> (f64, f64) {
    let a = splitmix(seed ^ key.bits());
    let b = splitmix(a ^ 0x5851_f42d_4c95_7f2d);
    let f = |x: u64| (x >> 11) as f64 / (1u64 << 53) as f64;
    (f(a), f(b))
}

/// A node's sample point in face coordinates: the centre, moved by up to
/// `jitter / 2` of the node's size each way. Depends only on the seed and
/// the key, so stored nodes regenerate their samples exactly and viewed
/// refinement can use the same function below the stored depth.
pub fn sample_uv(seed: u64, key: Key, jitter: f64) -> (f64, f64) {
    let (r1, r2) = hash2(seed, key);
    let (u0, v0, s) = key.uv_rect();
    (u0 + s * (0.5 + jitter * (r1 - 0.5)), v0 + s * (0.5 + jitter * (r2 - 0.5)))
}

/// The Wendland C2 kernel, `(1 − q)^4 (4q + 1)` for `q < 1`.
#[inline]
pub fn wendland(q: f64) -> f64 {
    if q >= 1.0 {
        return 0.0;
    }
    let a = 1.0 - q;
    let a2 = a * a;
    a2 * a2 * (4.0 * q + 1.0)
}

/// How many edge hops `sample` gathers candidates over.
pub const SAMPLE_HOPS: usize = 3;

impl Space {
    /// Leaves within `hops` edge hops of leaf `i`, ascending (`i` included).
    pub fn within_hops(&self, i: usize, hops: usize) -> Vec<usize> {
        let mut out = vec![i];
        let mut frontier = vec![i];
        for _ in 0..hops {
            let mut next = Vec::new();
            for &f in &frontier {
                for n in self.neighbours(f) {
                    let j = n.leaf as usize;
                    if !out.contains(&j) && !next.contains(&j) {
                        next.push(j);
                    }
                }
            }
            out.extend_from_slice(&next);
            frontier = next;
        }
        out.sort_unstable();
        out
    }

    /// The kernel weights of the samples near `p`: `(leaf, weight)`, in
    /// ascending leaf order, unnormalised. Empty only if no kernel reaches
    /// `p` (which the default radius rules out).
    pub fn weights(&self, p: V3) -> Vec<(usize, f64)> {
        let i = self.locate(p);
        let radius = self.config().kernel_radius;
        self.within_hops(i, SAMPLE_HOPS)
            .into_iter()
            .filter_map(|j| {
                let r = radius * self.area(j).sqrt();
                let w = wendland(length(sub(p, self.sample_pos(j))) / r);
                (w > 0.0).then_some((j, w))
            })
            .collect()
    }

    /// The normalised interpolation weights at `p`: `(leaf, weight)` in
    /// ascending leaf order, summing to 1 (to rounding), so that
    /// `sample(values, p) == Σ w · values[leaf]` up to rounding. For
    /// stencils that reuse them (climate upstream points, prolongation,
    /// the app's lookup bake). Falls back to inverse distance as `sample`.
    pub fn sample_weights(&self, p: V3) -> Vec<(usize, f64)> {
        let mut w = self.weights(p);
        if w.is_empty() {
            w = self
                .within_hops(self.locate(p), SAMPLE_HOPS)
                .into_iter()
                .map(|j| (j, 1.0 / length(sub(p, self.sample_pos(j))).max(1e-300)))
                .collect();
        }
        let den: f64 = w.iter().map(|x| x.1).sum();
        for x in &mut w {
            x.1 /= den;
        }
        w
    }

    /// `sample` at many points: a parallel map collected in order.
    pub fn sample_many(&self, values: &[f64], points: &[V3]) -> Vec<f64> {
        use rayon::prelude::*;
        points.par_iter().map(|&p| self.sample(values, p)).collect()
    }

    /// The per-leaf field `values` interpolated at `p`: Σ wᵢ vᵢ / Σ wᵢ.
    /// Falls back to inverse distance over the candidates if no kernel
    /// reaches `p`.
    pub fn sample(&self, values: &[f64], p: V3) -> f64 {
        let w = self.weights(p);
        if !w.is_empty() {
            let (mut num, mut den) = (0.0, 0.0);
            for (j, wj) in w {
                num += wj * values[j];
                den += wj;
            }
            return num / den;
        }
        let (mut num, mut den) = (0.0, 0.0);
        for j in self.within_hops(self.locate(p), SAMPLE_HOPS) {
            let w = 1.0 / length(sub(p, self.sample_pos(j))).max(1e-300);
            num += w * values[j];
            den += w;
        }
        num / den
    }
}

/// Precomputed interpolation stencils at many points: for each point, the
/// normalised [`Space::sample_weights`] in compressed rows. For readers that
/// interpolate many fields at the same points (a coarse view prolonged onto
/// leaves, semi-Lagrangian upstream points, the app's lookup bake), so the
/// kernel search runs once instead of once per field.
#[derive(Clone, Debug, Default)]
pub struct Stencils {
    off: Vec<u32>,
    leaf: Vec<u32>,
    w: Vec<f64>,
}

impl Stencils {
    /// The stencils of `space` at `points` (a parallel map, in order).
    pub fn new(space: &Space, points: &[V3]) -> Stencils {
        use rayon::prelude::*;
        let rows: Vec<Vec<(usize, f64)>> = points.par_iter().map(|&p| space.sample_weights(p)).collect();
        Self::from_rows(rows)
    }

    /// Same as [`Stencils::new`], built serially on the calling thread
    /// (bit-identical, leaving rayon cores free).
    pub fn new_serial(space: &Space, points: &[V3]) -> Stencils {
        let rows: Vec<Vec<(usize, f64)>> = points.iter().map(|&p| space.sample_weights(p)).collect();
        Self::from_rows(rows)
    }

    /// Incrementally update `old` stencils across a refinement `origin` on the
    /// same coarse `space`: unchanged leaves copy their existing stencil row,
    /// and only newly split or merged leaves call `sample_weights`.
    pub fn remap_serial(old: &Stencils, origin: &[crate::space::Origin], space: &Space, points: &[V3]) -> Stencils {
        use crate::space::Origin;
        assert_eq!(origin.len(), points.len());
        let mut s = Stencils {
            off: Vec::with_capacity(points.len() + 1),
            leaf: Vec::with_capacity(old.leaf.len()),
            w: Vec::with_capacity(old.w.len()),
        };
        s.off.push(0);
        for (i, &o) in origin.iter().enumerate() {
            match o {
                Origin::Same { old: j } => {
                    let r = old.off[j as usize] as usize..old.off[j as usize + 1] as usize;
                    s.leaf.extend_from_slice(&old.leaf[r.clone()]);
                    s.w.extend_from_slice(&old.w[r]);
                }
                Origin::Child { .. } | Origin::Merged { .. } => {
                    for (j, w) in space.sample_weights(points[i]) {
                        s.leaf.push(j as u32);
                        s.w.push(w);
                    }
                }
            }
            s.off.push(s.leaf.len() as u32);
        }
        s
    }

    fn from_rows(rows: Vec<Vec<(usize, f64)>>) -> Stencils {
        let mut s = Stencils { off: Vec::with_capacity(rows.len() + 1), leaf: Vec::new(), w: Vec::new() };
        s.off.push(0);
        for r in rows {
            for (j, w) in r {
                s.leaf.push(j as u32);
                s.w.push(w);
            }
            s.off.push(s.leaf.len() as u32);
        }
        s
    }

    /// Number of points.
    pub fn len(&self) -> usize {
        self.off.len().saturating_sub(1)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Point `k`'s `(leaf, weight)` pairs, ascending leaf order.
    pub fn row(&self, k: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        let r = self.off[k] as usize..self.off[k + 1] as usize;
        self.leaf[r.clone()].iter().zip(&self.w[r]).map(|(&j, &w)| (j as usize, w))
    }

    /// Whether point `k` has no weights (after [`Stencils::masked`]).
    pub fn row_is_empty(&self, k: usize) -> bool {
        self.off[k] == self.off[k + 1]
    }

    /// The same stencils with only the leaves `keep` accepts, renormalised;
    /// a row whose kept weight is below `1e-9` becomes empty.
    pub fn masked(&self, keep: impl Fn(usize) -> bool) -> Stencils {
        let mut s = Stencils { off: Vec::with_capacity(self.off.len()), leaf: Vec::new(), w: Vec::new() };
        s.off.push(0);
        for k in 0..self.len() {
            let start = s.leaf.len();
            let mut total = 0.0;
            for (j, w) in self.row(k) {
                if keep(j) {
                    s.leaf.push(j as u32);
                    s.w.push(w);
                    total += w;
                }
            }
            if total > 1e-9 {
                s.w[start..].iter_mut().for_each(|w| *w /= total);
            } else {
                s.leaf.truncate(start);
                s.w.truncate(start);
            }
            s.off.push(s.leaf.len() as u32);
        }
        s
    }

    /// `values` interpolated at point `k`: `Σ w · values[leaf]`.
    #[inline]
    pub fn apply(&self, k: usize, values: &[f64]) -> f64 {
        let r = self.off[k] as usize..self.off[k + 1] as usize;
        let mut v = 0.0;
        for (&j, &w) in self.leaf[r.clone()].iter().zip(&self.w[r]) {
            v += w * values[j as usize];
        }
        v
    }

    /// A vector per leaf (any number of components), interpolated
    /// component by component at point `k`.
    #[inline]
    pub fn apply_vec<const N: usize>(&self, k: usize, values: &[[f64; N]]) -> [f64; N] {
        let r = self.off[k] as usize..self.off[k + 1] as usize;
        let mut v = [0.0; N];
        for (&j, &w) in self.leaf[r.clone()].iter().zip(&self.w[r]) {
            for d in 0..N {
                v[d] += w * values[j as usize][d];
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SpaceConfig;
    use crate::cube;
    use sim_core::geom::normalize;
    use sim_core::rng::Rng;

    fn adaptive() -> Space {
        let mut s = Space::uniform(3, 7, &SpaceConfig::default());
        // Refine around a point on a seam (face 0's right edge), twice.
        let p = cube::face_uv_to_dir(0, 1.0, 0.4);
        for _ in 0..2 {
            let near: Vec<bool> = (0..s.len()).map(|i| length(sub(s.centre(i), p)) < 0.3).collect();
            s.refine(|i, _| near[i]);
        }
        s
    }

    #[test]
    fn reproduces_constants_and_covers() {
        let s = adaptive();
        let ones = vec![3.25; s.len()];
        let mut rng = Rng::new(1);
        for _ in 0..3000 {
            let p = rng.unit_vector();
            assert!(!s.weights(p).is_empty(), "no kernel reaches {p:?}");
            assert!((s.sample(&ones, p) - 3.25).abs() <= 4.0 * f64::EPSILON * 3.25);
        }
    }

    #[test]
    fn weights_and_many_agree_with_sample() {
        let s = adaptive();
        let f: Vec<f64> = (0..s.len()).map(|i| s.sample_pos(i)[0] * 3.0 + 1.0).collect();
        let mut rng = Rng::new(2);
        let pts: Vec<V3> = (0..500).map(|_| rng.unit_vector()).collect();
        let many = s.sample_many(&f, &pts);
        for (k, &p) in pts.iter().enumerate() {
            assert_eq!(many[k].to_bits(), s.sample(&f, p).to_bits());
            let w = s.sample_weights(p);
            let total: f64 = w.iter().map(|x| x.1).sum();
            assert!((total - 1.0).abs() < 1e-14);
            let v: f64 = w.iter().map(|&(j, wj)| wj * f[j]).sum();
            assert!((v - many[k]).abs() < 1e-13, "{v} vs {}", many[k]);
        }
    }

    #[test]
    fn continuous_along_paths_across_levels_and_seams() {
        let s = adaptive();
        // A smooth field: the z coordinate of each sample.
        let f: Vec<f64> = (0..s.len()).map(|i| s.sample_pos(i)[1]).collect();
        // A great circle through the refined region and across face seams.
        let a = cube::face_uv_to_dir(0, 0.2, 0.4);
        let b = cube::face_uv_to_dir(5, 0.6, 0.4);
        let steps = 20000;
        let mut prev = s.sample(&f, a);
        let mut worst: f64 = 0.0;
        for k in 1..=steps {
            let t = k as f64 / steps as f64;
            let p = normalize([0, 1, 2].map(|d| a[d] * (1.0 - t) + b[d] * t));
            let v = s.sample(&f, p);
            worst = worst.max((v - prev).abs());
            prev = v;
        }
        // The path is ~1.5 rad over 20000 steps (~7.5e-5 rad each); a jump
        // from a candidate set change would be of order a leaf's value spread.
        assert!(worst < 2e-3, "largest step {worst}");
    }

    #[test]
    fn stencils_match_sample_weights() {
        let s = adaptive();
        let f: Vec<f64> = (0..s.len()).map(|i| s.sample_pos(i)[2] * 2.0 - 0.5).collect();
        let mut rng = Rng::new(5);
        let pts: Vec<V3> = (0..300).map(|_| rng.unit_vector()).collect();
        let st = Stencils::new(&s, &pts);
        assert_eq!(st.len(), pts.len());
        for (k, &p) in pts.iter().enumerate() {
            let want: f64 = s.sample_weights(p).iter().map(|&(j, w)| w * f[j]).sum();
            assert_eq!(st.apply(k, &f).to_bits(), want.to_bits());
            let v = st.apply_vec(k, &f.iter().map(|&x| [x, -x]).collect::<Vec<_>>());
            assert_eq!(v[0].to_bits(), want.to_bits());
        }
    }
}
