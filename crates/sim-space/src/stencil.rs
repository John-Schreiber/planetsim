//! Per-leaf stencils on [`Space`]: gradients, smoothing, discs, rings and
//! the face iterator (`docs/sim-space.md` §14, port plan §8 gaps G1, G4, G7).
//!
//! They replace `Mesh::ls_gradient*`, `Mesh::smooth`, `Mesh::disc` and
//! `Mesh::rings`. Distances are radians on the unit sphere (multiply by the
//! radius for metres), gradients are per radian (divide by the radius for
//! per metre). Everything runs in index order or as parallel maps collected
//! in order, so results are deterministic.

use std::collections::HashSet;

use rayon::prelude::*;
use sim_core::dmath::DetMath;
use sim_core::geom::{V3, dot, sub, tangent_frame};

use crate::space::Space;

/// Least-squares solution of the 2 × 2 normal equations for offsets `d`:
/// the weights `w_j` with `∇f ≈ Σ w_j (f_j − f_i)`. Zero for a degenerate
/// stencil.
fn ls_weights(d: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
    for v in d {
        sxx += v[0] * v[0];
        sxy += v[0] * v[1];
        syy += v[1] * v[1];
    }
    let det = sxx * syy - sxy * sxy;
    let scale = (sxx + syy) * (sxx + syy);
    d.iter()
        .map(|v| {
            if det.abs() <= 1e-12 * scale || scale == 0.0 {
                [0.0, 0.0]
            } else {
                [(syy * v[0] - sxy * v[1]) / det, (sxx * v[1] - sxy * v[0]) / det]
            }
        })
        .collect()
}

impl Space {
    /// The tangent frame `(east, north)` at leaf `i`'s sample (east is
    /// `[1, 0, 0]` at the poles, as `mesh::tangent_frame`).
    pub fn frame(&self, i: usize) -> (V3, V3) {
        tangent_frame(self.sample_pos(i))
    }

    /// Offsets of leaf `i`'s edge neighbours from its sample, in its
    /// `(east, north)` frame, radians, parallel to [`Space::neighbours`].
    fn offsets(&self, i: usize) -> Vec<[f64; 2]> {
        let p = self.sample_pos(i);
        let (e, n) = tangent_frame(p);
        self.neighbours(i)
            .iter()
            .map(|nb| {
                let d = sub(self.sample_pos(nb.leaf as usize), p);
                [dot(d, e), dot(d, n)]
            })
            .collect()
    }

    /// Per-neighbour least-squares gradient weights at leaf `i`, parallel to
    /// [`Space::neighbours`]: `∇f ≈ Σ w_j (f_j − f_i)` in `(east, north)`
    /// per radian. For solvers that reuse the stencil.
    pub fn gradient_weights(&self, i: usize) -> Vec<[f64; 2]> {
        ls_weights(&self.offsets(i))
    }

    /// Least-squares tangent-plane gradient of the per-leaf `values` at leaf
    /// `i`, `(east, north)` per radian (divide by the radius for per metre).
    pub fn gradient(&self, i: usize, values: &[f64]) -> [f64; 2] {
        let w = self.gradient_weights(i);
        let vi = values[i];
        let mut g = [0.0, 0.0];
        for (wj, nb) in w.iter().zip(self.neighbours(i)) {
            let dv = values[nb.leaf as usize] - vi;
            g[0] += wj[0] * dv;
            g[1] += wj[1] * dv;
        }
        g
    }

    /// The gradient at every leaf (a parallel map, in index order).
    pub fn gradients(&self, values: &[f64]) -> Vec<[f64; 2]> {
        (0..self.len()).into_par_iter().map(|i| self.gradient(i, values)).collect()
    }

    /// Neighbour averaging, `passes` times: each pass sets a leaf to half
    /// its value plus half the face-length-weighted mean of its edge
    /// neighbours (on a uniform tree that is `Mesh::smooth`'s plain mean).
    pub fn smooth(&self, values: &mut Vec<f64>, passes: u32) {
        let mut scratch = vec![0.0; values.len()];
        for _ in 0..passes {
            let src = &*values;
            scratch.par_iter_mut().enumerate().for_each(|(i, out)| {
                let (mut s, mut w) = (0.0, 0.0);
                for nb in self.neighbours(i) {
                    s += nb.length * src[nb.leaf as usize];
                    w += nb.length;
                }
                *out = 0.5 * src[i] + 0.5 * s / w;
            });
            std::mem::swap(values, &mut scratch);
        }
    }

    /// Leaves whose samples lie within angle `r` (radians) of direction `p`,
    /// ascending. Grown breadth first from the leaf containing `p`, so a
    /// disc smaller than that leaf's sample distance can hold just it (the
    /// containing leaf is always included).
    pub fn disc(&self, p: V3, r: f64) -> Vec<usize> {
        let cos_r = r.min(std::f64::consts::PI).cos_d();
        let start = self.locate(p);
        let mut seen = vec![start];
        let mut set = HashSet::from([start]);
        let mut k = 0;
        while k < seen.len() {
            let i = seen[k];
            k += 1;
            for nb in self.neighbours(i) {
                let j = nb.leaf as usize;
                if dot(self.sample_pos(j), p) >= cos_r && set.insert(j) {
                    seen.push(j);
                }
            }
        }
        seen.sort_unstable();
        seen
    }

    /// Leaves within `k` edge hops of leaf `i`, with their hop count, in a
    /// fixed order (breadth first, neighbours in stored order), `i` first.
    pub fn rings(&self, i: usize, k: u32) -> Vec<(usize, u32)> {
        let mut out = vec![(i, 0)];
        let mut set = HashSet::from([i]);
        let mut q = 0;
        while q < out.len() {
            let (c, d) = out[q];
            q += 1;
            if d == k {
                continue;
            }
            for nb in self.neighbours(c) {
                let j = nb.leaf as usize;
                if set.insert(j) {
                    out.push((j, d + 1));
                }
            }
        }
        out
    }

    /// Visit every face between two leaves once, `i < j`, in index order:
    /// `f(i, j, length, dist)` with the shared face length and the sample
    /// distance (radians). For finite-volume fluxes: a flux `F` per unit
    /// length moves `F · length` from one side to the other.
    pub fn for_each_face(&self, mut f: impl FnMut(usize, usize, f64, f64)) {
        for i in 0..self.len() {
            for nb in self.neighbours(i) {
                let j = nb.leaf as usize;
                if i < j {
                    f(i, j, nb.length, nb.dist);
                }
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

    fn adaptive() -> Space {
        let mut s = Space::uniform(4, 3, &SpaceConfig::default());
        let p = cube::face_uv_to_dir(1, 0.5, 0.5);
        let near: Vec<bool> = (0..s.len()).map(|i| length(sub(s.centre(i), p)) < 0.4).collect();
        s.refine(|i, _| near[i]);
        s
    }

    #[test]
    fn gradient_of_a_linear_field_is_exact_enough() {
        // f = a · x on the sphere: its tangent gradient is a minus its
        // radial part. Least squares on a curved stencil errs by O(h).
        let s = adaptive();
        let a = [0.3, -0.8, 0.5];
        let f: Vec<f64> = s.samples().iter().map(|&p| dot(a, p)).collect();
        let mut worst: f64 = 0.0;
        for i in 0..s.len() {
            let (e, n) = s.frame(i);
            let g = s.gradient(i, &f);
            let want = [dot(a, e), dot(a, n)];
            worst = worst.max((g[0] - want[0]).abs().max((g[1] - want[1]).abs()));
        }
        assert!(worst < 0.1, "worst gradient error {worst}");
        // The weights form gives the same numbers.
        let i = 17;
        let w = s.gradient_weights(i);
        let g: [f64; 2] = w.iter().zip(s.neighbours(i)).fold([0.0, 0.0], |acc, (wj, nb)| {
            let dv = f[nb.leaf as usize] - f[i];
            [acc[0] + wj[0] * dv, acc[1] + wj[1] * dv]
        });
        assert_eq!(g, s.gradient(i, &f));
        // A constant has no gradient.
        assert!(s.gradients(&vec![2.5; s.len()]).iter().all(|g| *g == [0.0, 0.0]));
    }

    #[test]
    fn smooth_keeps_constants_and_shrinks_spikes() {
        let s = adaptive();
        let mut c = vec![4.0; s.len()];
        s.smooth(&mut c, 3);
        assert!(c.iter().all(|&v| (v - 4.0).abs() < 1e-14));
        let mut spike = vec![0.0; s.len()];
        spike[100] = 1.0;
        s.smooth(&mut spike, 2);
        assert!(spike[100] < 0.5 && spike[100] > 0.0);
        assert!(s.neighbours(100).iter().all(|n| spike[n.leaf as usize] > 0.0));
    }

    #[test]
    fn disc_holds_exactly_the_samples_within_r() {
        let s = adaptive();
        let mut rng = Rng::new(3);
        for _ in 0..20 {
            let p = rng.unit_vector();
            let r = 0.05 + 0.3 * rng.f64();
            let d = s.disc(p, r);
            let want: Vec<usize> = (0..s.len()).filter(|&i| dot(s.sample_pos(i), p) >= r.cos_d()).collect();
            // The containing leaf is always in; otherwise exactly the samples within r
            // (the disc is connected through edge neighbours at these radii).
            let mut want2 = want.clone();
            let start = s.locate(p);
            if !want2.contains(&start) {
                want2.push(start);
                want2.sort_unstable();
            }
            assert_eq!(d, want2);
        }
    }

    #[test]
    fn rings_count_hops() {
        let s = Space::uniform(3, 1, &SpaceConfig::default());
        let r = s.rings(10, 2);
        assert_eq!(r[0], (10, 0));
        let ones: Vec<usize> = r.iter().filter(|x| x.1 == 1).map(|x| x.0).collect();
        let mut nbs: Vec<usize> = s.neighbours(10).iter().map(|n| n.leaf as usize).collect();
        nbs.sort_unstable();
        let mut ones_sorted = ones.clone();
        ones_sorted.sort_unstable();
        assert_eq!(ones_sorted, nbs);
        let within: Vec<usize> = {
            let mut v: Vec<usize> = r.iter().map(|x| x.0).collect();
            v.sort_unstable();
            v
        };
        assert_eq!(within, s.within_hops(10, 2));
    }

    #[test]
    fn faces_visited_once_and_fluxes_conserve() {
        let s = adaptive();
        let mut count = 0;
        let mut total_len = 0.0;
        s.for_each_face(|i, j, len, dist| {
            assert!(i < j && len > 0.0 && dist > 0.0);
            count += 1;
            total_len += len;
        });
        let entries: usize = (0..s.len()).map(|i| s.neighbours(i).len()).sum();
        assert_eq!(2 * count, entries);
        // A diffusion step by faces conserves the area-weighted total.
        let mut rng = Rng::new(8);
        let v: Vec<f64> = (0..s.len()).map(|_| rng.f64()).collect();
        let mut dv = vec![0.0; s.len()];
        s.for_each_face(|i, j, len, dist| {
            let flux = (v[j] - v[i]) / dist * len * 1e-4;
            dv[i] += flux / s.area(i);
            dv[j] -= flux / s.area(j);
        });
        let before: f64 = (0..s.len()).map(|i| v[i] * s.area(i)).sum();
        let after: f64 = (0..s.len()).map(|i| (v[i] + dv[i]) * s.area(i)).sum();
        assert!((before - after).abs() < 1e-12, "{before} vs {after}");
        assert!(total_len > 0.0);
    }
}
