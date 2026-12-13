//! Airy and flexural isostasy, and sea-level conservation by volume bisection.

use crate::fields::H;
use rayon::prelude::*;

use crate::World;
use crate::dmath::DetMath;
use crate::erosion;
use crate::tectonics::Tectonics;

impl World {
    /// Phase 1: Thickened crust rises over its own root (local Airy), thick
    /// roots delaminate, and crust past the maximum thickness flows sideways.
    /// Only surface loads go through flexure later; spreading tectonic
    /// thickening flexurally would sink every coast near a mountain belt.
    pub(crate) fn step_crust_airy(&mut self, dt: f64) {
        let tp = &self.params.tectonics;
        let sea = self.params.sea_level_m;
        {
            let (thick, cont, share) = (&mut self.crust.thickness_m, &self.crust.continental, &self.crust.continental_share);
            let (elev, uplift) = self.fields.values_mut2(H.elevation, H.uplift);
            elev.par_iter_mut()
                .zip(thick.par_iter_mut())
                .zip(&*uplift)
                .enumerate()
                .for_each(|(i, ((h, t), &u))| {
                    let room = (1.0 - *t / tp.max_crust_thickness_m).clamp(0.0, 1.0);
                    let before = tp.isostatic_elevation_mix(*t, share[i], sea);
                    *t += u * room * dt;
                    // Delamination: thick roots drip away.
                    if cont[i] && *t > tp.delamination_thickness_m {
                        let lose = 1.0 - (-tp.delamination_rate_per_myr * dt / 1e6).exp_d();
                        *t -= (*t - tp.delamination_thickness_m) * lose;
                    }
                    *h += tp.isostatic_elevation_mix(*t, share[i], sea) - before;
                });
        }
        let tr = self.crust_grid.transfer(&self.space);
        if tr.is_identity() {
            crate::tectonics::apply_crustal_flow(
                &self.space,
                tp,
                sea,
                self.fields.values_mut(H.elevation),
                &mut self.crust.thickness_m,
                &self.crust.continental_share,
                dt,
            );
        } else {
            let frac = (tp.crustal_flow_per_myr * dt / 1e6).clamp(0.0, 1.0);
            let grid_thick = tr.restrict(&self.crust.thickness_m);
            let grid_delta =
                crate::tectonics::crustal_flow_delta(&self.crust_grid.space, &grid_thick, tp.max_crust_thickness_m, frac);
            let leaf_delta = tr.prolong(&grid_delta);
            crate::tectonics::apply_crustal_flow_delta(
                tp,
                sea,
                self.fields.values_mut(H.elevation),
                &mut self.crust.thickness_m,
                &self.crust.continental_share,
                &leaf_delta,
            );
        }
        self.surface_change.copy_from_slice(self.fields.values(H.elevation));
    }

    /// Phase 3: Surface loads change crustal thickness, relax viscoelastically
    /// into local compensation, and the elevation relaxes toward its flexural
    /// Airy + thermal + dynamic target on the mantle's timescale.
    pub(crate) fn relax_isostasy(&mut self, dt: f64) {
        let p = &self.params;
        let sea = p.sea_level_m;

        // Surface loads: material removed or added changes crustal thickness,
        // and is tracked separately as the surface load S.
        {
            let forget = (-dt / (p.flexural_memory_myr * 1e6).max(1.0)).exp_d();
            let (load, elev) = self.fields.values_mut2(H.surface_load, H.elevation);
            let thick = &mut self.crust.thickness_m;
            thick.par_iter_mut().zip(load.par_iter_mut()).zip(&self.surface_change).enumerate().for_each(
                |(i, ((t, s), &before))| {
                    let delta = elev[i] - before;
                    let new_t = (*t + delta).max(0.0);
                    // Old loads relax viscoelastically into local compensation:
                    // S decays into the tectonic part (T is unchanged).
                    *s = (*s + new_t - *t) * forget;
                    *t = new_t;
                },
            );
        }
        // Isostasy is stateless: every column relaxes toward the elevation its
        // buoyancy calls for, on the mantle's timescale.
        // - Tectonic crust (thickness minus surface load) balances locally
        //   (Airy). That keeps the continent/ocean step at coasts sharp.
        // - The surface load S is compensated flexurally: a single-cell lake
        //   fill is carried by the plate's stiffness instead of sinking, while
        //   eroding a whole range rebounds the region.
        // - Plus thermal subsidence of ocean floor and plume swell.
        let tr = if p.flexure_passes > 0 { Some(self.crust_grid.transfer(&self.space)) } else { None };
        let p = &self.params;
        let tp = &p.tectonics;
        {
            let t = &self.crust;
            let ice = self.fields.values(H.ice).to_vec();
            let (elev, load) = self.fields.values_mut2(H.elevation, H.surface_load);
            let n = self.space.len();
            let tectonic: Vec<f64> = (0..n)
                .into_par_iter()
                .map(|i| tp.isostatic_elevation_mix((t.thickness_m[i] - load[i]).max(0.0), t.continental_share[i], sea))
                .collect();
            let (rc_c, rc_o, rm, rw) =
                (tp.continental_density_kg_m3, tp.oceanic_density_kg_m3, tp.mantle_density_kg_m3, tp.water_density_kg_m3);
            let comp = &mut self.surface_change;
            // Glacier ice presses the bed down by its weight over the
            // mantle's (flexurally, like any surface load); it never enters
            // crustal thickness.
            let ri = crate::cryosphere::ICE_DENSITY_KG_M3;
            comp.par_iter_mut().enumerate().for_each(|(i, c)| {
                let s = t.continental_share[i];
                let rc = if s >= 1.0 { rc_c } else if s <= 0.0 { rc_o } else { s * rc_c + (1.0 - s) * rc_o };
                let ratio = if tectonic[i] + load[i] > sea { rc / rm } else { (rc - rw) / (rm - rw) };
                *c = load[i] * ratio + ice[i] * ri / rm;
            });
            if let Some(tr) = tr {
                if tr.is_identity() {
                    erosion::flexural_filter(&self.space, comp, p.flexure_passes);
                } else {
                    let mut grid_comp = tr.restrict(comp);
                    erosion::flexural_filter(&self.crust_grid.space, &mut grid_comp, p.flexure_passes);
                    *comp = tr.prolong(&grid_comp);
                }
            }
            let max_depth = sea + tp.max_ocean_depth_m;
            let frac = 1.0 - (-dt / p.mantle_relaxation_yr.max(1.0)).exp_d();
            elev.par_iter_mut().enumerate().for_each(|(i, h)| {
                // Thermal subsidence of the oceanic share.
                let s = t.continental_share[i];
                let thermal = if s >= 1.0 { 0.0 } else { (1.0 - s) * (Tectonics::ocean_floor(tp, sea, t.age_myr[i]) - max_depth) };
                let target = tectonic[i] + load[i] - comp[i] + thermal + t.dynamic_topo[i];
                *h += (target - *h) * frac;
            });
        }
    }

    /// Water in the oceans now, m³.
    pub fn ocean_water_m3(&self) -> f64 {
        let g = &self.geochem;
        (self.initial_ocean_volume_m3 * self.params.ocean_volume_factor + self.delivered_water_m3 + g.degassed_m3
            - g.regassed_m3
            - g.escaped_m3
            - self.ice_water_m3())
            .max(0.0)
    }

    /// Volume of water below level `s`, m³.
    pub(crate) fn ocean_volume_at(&self, s: f64) -> f64 {
        // Fixed-size chunks summed in order: parallel but deterministic (see
        // the weathering sum).
        const CHUNK: usize = 4096;
        self.fields.values(H.elevation)
            .par_chunks(CHUNK)
            .zip(self.area_m2.par_chunks(CHUNK))
            .map(|(h, a)| h.iter().zip(a).map(|(&h, &a)| (s - h).max(0.0) * a).sum::<f64>())
            .collect::<Vec<f64>>()
            .iter()
            .sum()
    }

    /// Solve sea level so the oceans hold the conserved water volume. Crust
    /// that rises (plumes, young ocean floor, sediment) pushes the sea up;
    /// basins that deepen let it fall.
    pub(crate) fn update_sea_level(&mut self) {
        self.params.sea_level_m = self.sea_level_for(self.ocean_water_m3());
    }

    /// The sea level at which the oceans hold `target` m³.
    pub(crate) fn sea_level_for(&self, target: f64) -> f64 {
        let (mut lo, mut hi) = self.fields.values(H.elevation).iter().fold((f64::MAX, f64::MIN), |(a, b), &h| (a.min(h), b.max(h)));
        if target <= 0.0 {
            return lo;
        }
        // Enough water to drown everything: raise the sea above the peak.
        let total: f64 = self.area_m2.iter().sum();
        if self.ocean_volume_at(hi) < target {
            return hi + (target - self.ocean_volume_at(hi)) / total;
        }
        // Bisection on the exact volume (`ocean_volume_at`). Most steps are
        // decided from a histogram that bounds the volume, with room for the
        // rounding of both sums; the exact sum runs only where the bounds
        // can't tell, so every step goes the same way as with the exact sum.
        let margin = {
            let mag: f64 = self.fields.values(H.elevation).iter().zip(&self.area_m2).map(|(&h, &a)| h.abs() * a).sum();
            let terms = (self.fields.values(H.elevation).len() + VolumeBounds::BUCKETS + 16) as f64;
            move |s: f64| 8.0 * terms * f64::EPSILON * (s.abs() * total + mag)
        };
        let mut bounds = VolumeBounds::new(self.fields.values(H.elevation), &self.area_m2, lo, hi);
        for _ in 0..40 {
            let mid = 0.5 * (lo + hi);
            let e = margin(mid);
            let (mut l, mut u) = bounds.at(mid);
            if l - e < target && target <= u + e && u - l > e && hi - lo < bounds.width / 4.0 {
                bounds = VolumeBounds::new(self.fields.values(H.elevation), &self.area_m2, lo, hi);
                (l, u) = bounds.at(mid);
            }
            let below = if u + e < target {
                true
            } else if l - e >= target {
                false
            } else {
                self.ocean_volume_at(mid) < target
            };
            if below { lo = mid } else { hi = mid }
        }
        0.5 * (lo + hi)
    }
}

/// Lower and upper bounds on the water below a level, for the sea-level
/// bisection: the cells between `lo` and `hi` in buckets, each with its
/// area, Σ h·a, and lowest and highest ground. Cells at or below `lo` are
/// one sum. The bounds are exact in real arithmetic; the caller allows for
/// rounding. Which bucket a cell lands in doesn't matter for correctness:
/// each bucket's own lowest and highest ground decide how it counts.
struct VolumeBounds {
    width: f64,
    below_a: f64,
    below_ha: f64,
    buckets: Vec<VolumeBucket>,
}

#[derive(Clone, Copy)]
struct VolumeBucket {
    a: f64,
    ha: f64,
    min: f64,
    max: f64,
}

impl VolumeBounds {
    const BUCKETS: usize = 1024;

    fn new(elevation: &[f64], area: &[f64], lo: f64, hi: f64) -> Self {
        let width = hi - lo;
        let empty = VolumeBucket { a: 0.0, ha: 0.0, min: f64::INFINITY, max: f64::NEG_INFINITY };
        let mut b = VolumeBounds { width, below_a: 0.0, below_ha: 0.0, buckets: vec![empty; Self::BUCKETS] };
        let per = Self::BUCKETS as f64 / width.max(f64::MIN_POSITIVE);
        for (&h, &a) in elevation.iter().zip(area) {
            if h <= lo {
                b.below_a += a;
                b.below_ha += h * a;
            } else if h < hi {
                let k = (((h - lo) * per) as usize).min(Self::BUCKETS - 1);
                let q = &mut b.buckets[k];
                q.a += a;
                q.ha += h * a;
                q.min = q.min.min(h);
                q.max = q.max.max(h);
            }
            // Ground at or above `hi` holds no water below any level the
            // bisection still tries.
        }
        b
    }

    /// (lower, upper) bounds on Σ max(s − h, 0)·a, for lo ≤ s ≤ hi.
    fn at(&self, s: f64) -> (f64, f64) {
        let full = s * self.below_a - self.below_ha;
        let (mut l, mut u) = (full, full);
        for q in &self.buckets {
            if q.max <= s {
                let v = s * q.a - q.ha;
                l += v;
                u += v;
            } else if q.min < s {
                u += (s - q.min) * q.a;
            }
        }
        (l, u)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Params;

    /// The sea-level solve, which decides most bisection steps from bounds,
    /// lands on exactly the level that bisecting on the exact volume does.
    #[test]
    fn sea_level_matches_exact_bisection() {
        let mut w = World::new(5, 5, Params::default());
        for _ in 0..30 {
            w.step(1e5);
        }
        let exact = |w: &World, target: f64| {
            let (mut lo, mut hi) = w.elevation().iter().fold((f64::MAX, f64::MIN), |(a, b), &h| (a.min(h), b.max(h)));
            for _ in 0..40 {
                let mid = 0.5 * (lo + hi);
                if w.ocean_volume_at(mid) < target { lo = mid } else { hi = mid }
            }
            0.5 * (lo + hi)
        };
        let now = w.ocean_water_m3();
        // Shallow to nearly drowned, plus the world's own water.
        for f in [1e-6, 0.01, 0.1, 0.37, 0.5, 0.8, 0.99, 1.0, 1.3, 2.0] {
            let target = now * f;
            if w.ocean_volume_at(w.elevation().iter().cloned().fold(f64::MIN, f64::max)) < target {
                continue;
            }
            let (got, want) = (w.sea_level_for(target), exact(&w, target));
            assert_eq!(got.to_bits(), want.to_bits(), "target ×{f}: {got} vs {want}");
        }
        // A target exactly at a reachable volume (ties go the same way).
        let at = w.ocean_volume_at(w.params.sea_level_m);
        assert_eq!(w.sea_level_for(at).to_bits(), exact(&w, at).to_bits());
    }
}
