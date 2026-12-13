//! Plate lifecycle on the plate clock (port plan §5, step 5c): plates
//! end by fusing or by being consumed, as rifting and subduction starts
//! make new ones, so the plate count emerges from the two.
//!
//! - **Welded collision.** Two plates whose shared edge is mostly continent
//!   against continent (`weld_share`) and whose relative motion has closed
//!   below `weld_speed_cm_yr` for `weld_myr` become one plate (India and
//!   Asia, in time).
//! - **Co-moving plates.** Two touching plates whose relative speed along
//!   their shared edge stays below `fuse_speed_cm_yr` for `fuse_myr` are one
//!   plate in all but name, and fuse.
//! - **Complete subduction.** A small plate (`terrane_max_fraction`) whose
//!   ocean floor is used up (`consumed_ocean_share`) and that converges on
//!   a neighbour is gone: its continental remnant accretes to that plate.
//!
//! All three read plate motion, plate ids and crust type only (tectonic
//! state), never the surface.

use crate::geom::{dot, length, sub};
use sim_space::Space;

use super::{TectonicParams, Tectonics};

/// One pair of touching plates over a plate step.
#[derive(Default, Clone, Copy)]
struct Pair {
    /// Edge pairs (leaf, neighbour) on their shared boundary.
    edges: u32,
    /// Of those, continent against continent.
    welded: u32,
    /// Sum of |relative velocity| over the edges, m/yr.
    rel: f64,
}

impl Tectonics {
    pub(super) fn lifecycle(&mut self, space: &Space, p: &TectonicParams, radius_m: f64, dt_myr: f64) {
        let n = space.len();
        let np = self.plates.len();
        let total: f64 = space.areas().iter().sum();
        let (mut area, mut ocean) = (vec![0.0; np], vec![0.0; np]);
        let mut pairs: std::collections::BTreeMap<(u16, u16), Pair> = Default::default();
        // Per plate, the neighbours it converges on (or that converge on it),
        // edge pairs each.
        let mut converge: Vec<Vec<(u16, u32)>> = vec![Vec::new(); np];
        for i in 0..n {
            let k = self.plate[i];
            area[k as usize] += space.area(i);
            if !self.continental[i] {
                ocean[k as usize] += space.area(i);
            }
            let x = space.sample_pos(i);
            let vi = self.plates[k as usize].velocity(x, radius_m);
            for j in space.adjacent(i) {
                let kj = self.plate[j];
                if kj == k {
                    continue;
                }
                let dv = sub(vi, self.plates[kj as usize].velocity(x, radius_m));
                if dot(dv, sub(space.sample_pos(j), x)) > 0.0 {
                    let c = &mut converge[k as usize];
                    match c.iter_mut().find(|e| e.0 == kj) {
                        Some(e) => e.1 += 1,
                        None => c.push((kj, 1)),
                    }
                }
                if kj < k {
                    continue; // each pair once, from its lower plate
                }
                let e = pairs.entry((k, kj)).or_default();
                e.edges += 1;
                e.welded += (self.continental[i] && self.continental[j]) as u32;
                e.rel += length(dv);
            }
        }

        // How long each pair has moved together.
        let old = std::mem::take(&mut self.pair_calm_myr);
        let mut calm = Vec::with_capacity(pairs.len());
        let mut fuse: Vec<(u16, u16, bool)> = Vec::new();
        for (&key, e) in &pairs {
            let speed_cm = e.rel / e.edges as f64 * 100.0;
            let welded = e.welded as f64 >= p.weld_share * e.edges as f64;
            let (limit, need) = if welded { (p.weld_speed_cm_yr, p.weld_myr) } else { (p.fuse_speed_cm_yr, p.fuse_myr) };
            let before = old.binary_search_by_key(&key, |x| x.0).map_or(0.0, |at| old[at].1);
            let t = if speed_cm < limit { before + dt_myr } else { 0.0 };
            if limit > 0.0 && need > 0.0 && t >= need {
                fuse.push((key.0, key.1, welded));
            }
            calm.push((key, t));
        }

        // Each plate joins at most one fusion per plate step; the smaller
        // plate goes into the larger (ties: the lower id stays).
        let mut done = vec![false; np];
        for (a, b, welded) in fuse {
            let (a, b) = (a as usize, b as usize);
            if done[a] || done[b] || area[a] == 0.0 || area[b] == 0.0 {
                continue;
            }
            let (keep, gone) = if area[b] > area[a] { (b, a) } else { (a, b) };
            self.fuse_into(space, gone, keep, area[keep], area[gone]);
            area[keep] += std::mem::take(&mut area[gone]);
            ocean[keep] += std::mem::take(&mut ocean[gone]);
            done[keep] = true;
            done[gone] = true;
            self.plates_fused += 1;
            self.plates_welded += welded as u64;
        }

        // Complete subduction: small plates with their ocean used up.
        if p.terrane_max_fraction > 0.0 {
            for k in 0..np {
                if done[k] || area[k] == 0.0 || area[k] > p.terrane_max_fraction * total || ocean[k] > p.consumed_ocean_share * area[k] {
                    continue;
                }
                let Some(&(to, _)) = converge[k].iter().filter(|e| !done[e.0 as usize] && area[e.0 as usize] > 0.0).max_by(|x, y| x.1.cmp(&y.1).then(y.0.cmp(&x.0)))
                else {
                    continue;
                };
                let to = to as usize;
                self.fuse_into(space, k, to, area[to], area[k]);
                area[to] += std::mem::take(&mut area[k]);
                done[k] = true;
                done[to] = true;
                self.plates_consumed += 1;
            }
        }

        // Pairs that involve a plate that just fused start over.
        calm.retain(|&((a, b), _)| !done[a as usize] && !done[b as usize]);
        self.pair_calm_myr = calm;
    }
}
