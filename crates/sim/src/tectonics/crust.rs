//! Crustal thickness evolution: delamination, lower-crustal flow, mantle
//! plumes, ocean-floor subsidence, arc emergence, and pit smoothing.

use rayon::prelude::*;

use crate::dmath::DetMath;
use crate::mesh::{Mesh, add, cross, dot, mat3_apply, normalize, scale};

use super::motion::rotation;
use super::{Plume, TectonicParams, Tectonics, purpose};

impl Tectonics {
    /// Tectonic thickness gains the uplift applied since the last step, minus
    /// eclogite delamination and lower-crustal flow.
    pub(super) fn apply_uplift_and_delamination(&mut self, mesh: &Mesh, p: &TectonicParams, dt_yr: f64, dt_myr: f64, uplift: &[f64]) {
        let n = mesh.len();
        if uplift.len() == n {
            let lose = 1.0 - (-p.delamination_rate_per_myr * dt_myr).exp_d();
            for i in 0..n {
                let t = &mut self.tectonic_m[i];
                let room = (1.0 - *t / p.max_crust_thickness_m).clamp(0.0, 1.0);
                *t += uplift[i] * room * dt_yr;
                if self.continental[i] && *t > p.delamination_thickness_m {
                    *t -= (*t - p.delamination_thickness_m) * lose;
                }
            }
            self.tectonic_flow(mesh, p, dt_yr);
        }
    }

    /// Lower-crustal flow on the tectonic thickness over `dt_yr`: crust past
    /// the maximum thickness spreads to thinner neighbors, conserving
    /// volume. The same rule as [`apply_crustal_flow`], applied once per plate
    /// step with the rate compounded over the interval.
    fn tectonic_flow(&mut self, mesh: &Mesh, p: &TectonicParams, dt_yr: f64) {
        let frac = 1.0 - (-p.crustal_flow_per_myr * dt_yr / 1e6).exp_d();
        let delta = crustal_flow_delta(mesh, &self.tectonic_m, p.max_crust_thickness_m, frac);
        for (t, d) in self.tectonic_m.iter_mut().zip(&delta) {
            *t = (*t + d).max(0.0);
        }
    }

    /// Where cell `i` would stand on its tectonic crust alone, against the
    /// fixed datum: the isostatic target `World::step` uses, without surface
    /// loads.
    fn tectonic_elevation(&self, p: &TectonicParams, i: usize) -> f64 {
        let d = self.datum_m;
        let thermal = if self.continental[i] {
            0.0
        } else {
            Self::ocean_floor(p, d, self.age_myr[i]) - (d + p.max_ocean_depth_m)
        };
        p.isostatic_elevation(self.tectonic_m[i], self.continental[i], d) + thermal + self.dynamic_topo[i]
    }

    /// Age, spawn and retire plumes; apply their swell to `elevation` and
    /// their volcanism to `uplift`. Returns the volcanic part of uplift per cell.
    pub(super) fn plumes_step(
        &mut self,
        mesh: &Mesh,
        p: &TectonicParams,
        radius_m: f64,
        dt_myr: f64,
        elevation: &mut [f64],
        uplift: &mut [f64],
    ) -> Vec<f64> {
        let n = mesh.len();
        // Plumes age and drift slowly with mantle flow (Hawaii's moved south
        // while the Emperor chain formed).
        let drift = p.plume_drift_cm_yr / 100.0 * dt_myr * 1e6 / radius_m;
        for pl in &mut self.plumes {
            pl.age_myr += dt_myr;
            pl.pos = normalize(mat3_apply(&rotation(pl.drift_axis, drift), pl.pos));
        }
        self.plumes.retain(|pl| pl.age_myr < pl.lifetime_myr);
        let mut rng = self.keyed(purpose::PLUME, 0);
        if rng.f64() < p.plume_rate_per_myr * self.vigor * dt_myr {
            let pos = rng.unit_vector();
            let lifetime = p.plume_lifetime_myr * rng.range(0.5, 1.5);
            let strength = rng.range(0.5, 1.5);
            let drift_axis = normalize(cross(pos, rng.unit_vector()));
            self.plumes.push(Plume { pos, age_myr: 0.0, lifetime_myr: lifetime, strength, drift_axis });
            // A plume head under a big plate can split it.
            let k = self.plate[mesh.nearest_fast(pos) as usize] as usize;
            let (mut area, mut cen) = (0.0, [0.0; 3]);
            for i in 0..n {
                if self.plate[i] as usize == k {
                    area += mesh.area[i];
                    cen = add(cen, scale(mesh.pos[i], mesh.area[i]));
                }
            }
            let frac = area / (4.0 * std::f64::consts::PI);
            if frac > 0.5 * p.rift_min_area_fraction && rng.f64() < p.plume_rift_chance {
                self.rift(k, normalize(cen), Some(pos), mesh, p, radius_m);
            }
        }

        let r_km = radius_m / 1000.0;
        let swell_w = (p.plume_swell_radius_km / r_km).max(1e-6);
        let volc_w = (p.plume_volcanic_radius_km / r_km).max(1e-6);
        let head_w = (p.plume_head_radius_km / r_km).max(1e-6);
        let head = p.plume_head_myr.max(1e-6);
        let plumes = &self.plumes;
        let vigor = self.vigor;
        let (swell, volcanic): (Vec<f64>, Vec<f64>) = (0..n)
            .into_par_iter()
            .map(|i| {
                let x = mesh.pos[i];
                let (mut s, mut v) = (0.0, 0.0);
                for pl in plumes {
                    let d = dot(x, pl.pos).clamp(-1.0, 1.0).acos_d();
                    if d > 3.0 * swell_w.max(head_w) {
                        continue;
                    }
                    // The swell grows in over the head phase and fades at end of life.
                    let ramp = (pl.age_myr / head).min(1.0) * ((pl.lifetime_myr - pl.age_myr) / head).clamp(0.0, 1.0);
                    s += pl.strength * ramp * p.plume_swell_m * (-(d / swell_w).powi(2)).exp_d();
                    v += vigor * pl.strength * p.plume_volcanic_m_yr * (-(d / volc_w).powi(2)).exp_d();
                    if pl.age_myr < head {
                        v += vigor * pl.strength * p.plume_head_m_yr * (-(d / head_w).powi(2)).exp_d();
                    }
                }
                (s, v)
            })
            .unzip();
        for i in 0..n {
            elevation[i] += swell[i] - self.dynamic_topo[i];
            self.dynamic_topo[i] = swell[i];
            uplift[i] += volcanic[i];
        }
        volcanic
    }

    /// Passive ocean floor subsides as it ages (keeping sediment and
    /// seamounts); uplifted arcs can surface and become continental.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn subsidence_and_emergence(
        &mut self,
        mesh: &Mesh,
        p: &TectonicParams,
        sea: f64,
        dt_myr: f64,
        elevation: &mut [f64],
        uplift: &[f64],
        volcanic: &[f64],
    ) {
        for i in 0..mesh.len() {
            if self.continental[i] {
                continue;
            }
            let tectonic = uplift[i] - volcanic[i];
            if uplift[i] <= 1e-6 {
                let a = self.age_myr[i];
                elevation[i] += Self::ocean_floor(p, sea, a) - Self::ocean_floor(p, sea, (a - dt_myr).max(0.0));
            } else if tectonic > 1e-6 && self.tectonic_elevation(p, i) > self.datum_m + p.arc_emergence_m {
                // Arcs make continents; hotspot islands stay oceanic and sink
                // once they ride off the plume. Judged on tectonic crust
                // against the fixed datum, not on the eroded surface and the
                // current sea level.
                self.continental[i] = true;
                self.crust_gained_arc += 1;
            }
        }
    }
}

/// Lower-crustal flow delta for a thickness field: crust above `max_thickness_m`
/// spreads fraction `frac` of its excess to thinner neighbors, conserving volume.
pub(crate) fn crustal_flow_delta(mesh: &Mesh, thick: &[f64], max_thickness_m: f64, frac: f64) -> Vec<f64> {
    let n = mesh.len();
    let mut delta = vec![0.0; n];
    let mut lower = Vec::with_capacity(8);
    for i in 0..n {
        let excess = thick[i] - max_thickness_m;
        if excess <= 0.0 {
            continue;
        }
        lower.clear();
        for &j in mesh.neighbors(i) {
            let j = j as usize;
            if thick[j] < thick[i] {
                lower.push(j);
            }
        }
        if lower.is_empty() {
            continue;
        }
        let out = excess * frac;
        delta[i] -= out;
        let total_area: f64 = lower.iter().map(|&j| mesh.area[j]).sum();
        for &j in &lower {
            // Volume-conserving: thickness gain scales with area ratio.
            delta[j] += out * mesh.area[i] / total_area;
        }
    }
    delta
}

/// Lower-crustal flow on `thick`, adjusting `elevation` by local Airy buoyancy.
/// Flattens orogenic plateaus while conserving crustal volume.
pub(crate) fn apply_crustal_flow(
    mesh: &Mesh,
    tp: &TectonicParams,
    sea: f64,
    elevation: &mut [f64],
    thick: &mut [f64],
    cont: &[bool],
    dt: f64,
) {
    let frac = (tp.crustal_flow_per_myr * dt / 1e6).clamp(0.0, 1.0);
    let delta = crustal_flow_delta(mesh, thick, tp.max_crust_thickness_m, frac);
    for (i, &d) in delta.iter().enumerate() {
        if d == 0.0 {
            continue;
        }
        let t = thick[i];
        let before = tp.isostatic_elevation(t, cont[i], sea);
        let after_t = (t + d).max(0.0);
        elevation[i] += tp.isostatic_elevation(after_t, cont[i], sea) - before;
        thick[i] = after_t;
    }
}

/// Raise any single continental cell thinner than all its continental neighbors
/// to the thinnest of them (removes nearest-cell resampling artifacts without
/// touching multi-cell basins or rifts).
pub(crate) fn smooth_continental_pits(mesh: &Mesh, continental: &[bool], thick: &mut [f64]) {
    for i in 0..mesh.len() {
        if !continental[i] {
            continue;
        }
        let floor = mesh
            .neighbors(i)
            .iter()
            .map(|&j| j as usize)
            .filter(|&j| continental[j])
            .map(|j| thick[j])
            .fold(f64::INFINITY, f64::min);
        if floor.is_finite() && thick[i] < floor {
            thick[i] = floor;
        }
    }
}
