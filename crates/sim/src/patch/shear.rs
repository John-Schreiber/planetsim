//! Strike-slip in the focus patch (docs/deprecated/tectonic-landforms.md, B2's last
//! item): the ground on either side of a strike-slip fault moves sideways,
//! so rivers crossing it are offset and ridges slide across valley mouths
//! (shutter ridges).
//!
//! 1 cm/yr over a 100 kyr stretch moves ten 100-m cells, so the patch's
//! state has to be advected horizontally. This does it semi-Lagrangian with
//! **whole-cell shifts**: each cell's displacement since the start (its
//! velocity × time) is rounded to whole cells, and whenever that rounding
//! changes, the cell takes its state from the cell that many cells upstream.
//! Shifting by whole cells keeps scarps and channels sharp; interpolating
//! fractional shifts every step would smear them over a few hundred steps.
//!
//! **Status: a proof on test patches, not wired into `Patch::step` or the
//! viewer.** It moves the patch's public per-cell state (height, regolith
//! and its mix, the rock frame's uplift, plant cover, runoff and the fault
//! uplift field) and rebuilds the sea; sediment in transit and dissolved
//! salts are left where they are (they turn over within a few steps).
//! Inflows and the river's exit stay at their edge cells. Ground entering
//! across the patch edge copies the edge.

use super::landscape::Patch;

/// A horizontal velocity field over a patch and the whole-cell shift
/// applied so far.
pub struct Shear {
    /// Velocity per cell, [x, y] m/yr (patch axes).
    pub v: Vec<[f64; 2]>,
    /// Time the field has acted, yr.
    pub t: f64,
    /// Whole-cell displacement already applied per cell.
    applied: Vec<[i64; 2]>,
    /// Shifts made so far.
    pub shifts: u32,
}

impl Shear {
    pub fn new(v: Vec<[f64; 2]>) -> Shear {
        let n = v.len();
        Shear { v, t: 0.0, applied: vec![[0, 0]; n], shifts: 0 }
    }

    /// A straight strike-slip fault through the patch: the line through
    /// `(x0, y0)` (m) along unit direction `dir`, slipping at `rate` m/yr,
    /// right-lateral when positive (seen from either side, the other side
    /// moves to the right), sheared smoothly across a zone `width` m wide.
    pub fn straight(p: &Patch, x0: f64, y0: f64, dir: [f64; 2], rate: f64, width: f64) -> Shear {
        let n = p.g.n;
        let l = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt().max(1e-12);
        let d = [dir[0] / l, dir[1] / l];
        let right = [d[1], -d[0]];
        let v = (0..n * n)
            .map(|i| {
                let (x, y) = p.g.xy(i);
                let across = (x - x0) * right[0] + (y - y0) * right[1];
                let s = (across / width.max(1e-9)).clamp(-1.0, 1.0);
                // −½ … +½ of the slip, smoothly across the zone.
                let f = 0.5 * (1.5 * s - 0.5 * s * s * s);
                [-f * rate * d[0], -f * rate * d[1]]
            })
            .collect();
        Shear::new(v)
    }

    /// Advance by `dt` years and shift the patch where whole-cell
    /// displacements changed. Returns true if anything moved.
    pub fn advance(&mut self, p: &mut Patch, dt: f64) -> bool {
        self.t += dt;
        let n = p.g.n;
        let dx = p.g.dx;
        let target: Vec<[i64; 2]> = self.v.iter().map(|v| [(v[0] * self.t / dx).round() as i64, (v[1] * self.t / dx).round() as i64]).collect();
        let delta: Vec<[i64; 2]> = target.iter().zip(&self.applied).map(|(t, a)| [t[0] - a[0], t[1] - a[1]]).collect();
        if delta.iter().all(|d| d == &[0, 0]) {
            return false;
        }
        // Each cell takes its state from `delta` cells upstream (clamped).
        let src: Vec<usize> = (0..n * n)
            .map(|i| {
                let (x, y) = ((i % n) as i64, (i / n) as i64);
                let (a, b) = ((x - delta[i][0]).clamp(0, n as i64 - 1), (y - delta[i][1]).clamp(0, n as i64 - 1));
                b as usize * n + a as usize
            })
            .collect();
        fn gather<T: Copy>(f: &mut [T], src: &[usize]) {
            let old = f.to_vec();
            for (x, &s) in f.iter_mut().zip(src) {
                *x = old[s];
            }
        }
        gather(&mut p.h, &src);
        gather(&mut p.reg, &src);
        gather(&mut p.mix, &src);
        gather(&mut p.lifted, &src);
        gather(&mut p.cover, &src);
        gather(&mut p.cover_regional, &src);
        gather(&mut p.runoff, &src);
        gather(&mut p.uplift, &src);
        if let Some(f) = p.faults.as_mut() {
            gather(&mut f.rate, &src);
            gather(&mut f.throw_m, &src);
        }
        self.applied = target;
        self.shifts += 1;
        p.reset_sea();
        true
    }
}
