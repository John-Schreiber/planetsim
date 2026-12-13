//! Crustal thickness evolution: delamination, lower-crustal flow and mantle
//! plumes.

use rayon::prelude::*;

use crate::dmath::DetMath;
use crate::geom::{add, cross, dot, mat3_apply, normalize, scale};
use sim_space::Space;

use super::motion::rotation;
use super::{Plume, TectonicParams, Tectonics, purpose};

impl Tectonics {
    /// Tectonic thickness gains the uplift applied since the last tick,
    /// minus eclogite delamination and lower-crustal flow (on the leaves;
    /// the next scatter carries the change onto the particles).
    pub(super) fn apply_uplift_and_delamination(&mut self, space: &Space, p: &TectonicParams, dt_yr: f64, uplift: &[f64]) {
        let n = space.len();
        if uplift.len() == n {
            let lose = 1.0 - (-p.delamination_rate_per_myr * dt_yr / 1e6).exp_d();
            for i in 0..n {
                let t = &mut self.tectonic_m[i];
                let room = (1.0 - *t / p.max_crust_thickness_m).clamp(0.0, 1.0);
                *t += uplift[i] * room * dt_yr;
                if self.continental[i] && *t > p.delamination_thickness_m {
                    *t -= (*t - p.delamination_thickness_m) * lose;
                }
            }
            self.tectonic_flow(space, p, dt_yr);
        }
    }

    /// Lower-crustal flow on the tectonic thickness over `dt_yr`: crust past
    /// the maximum thickness spreads to thinner neighbors, conserving
    /// volume. The same rule as [`apply_crustal_flow`], applied once per plate
    /// step with the rate compounded over the interval.
    fn tectonic_flow(&mut self, space: &Space, p: &TectonicParams, dt_yr: f64) {
        let frac = 1.0 - (-p.crustal_flow_per_myr * dt_yr / 1e6).exp_d();
        let delta = crustal_flow_delta(space, &self.tectonic_m, p.max_crust_thickness_m, frac);
        for (t, d) in self.tectonic_m.iter_mut().zip(&delta) {
            *t = (*t + d).max(0.0);
        }
    }

    /// Where cell `i` would stand on its tectonic crust alone, against the
    /// fixed datum: the isostatic target `World::step` uses, without surface
    /// loads.
    pub(super) fn tectonic_elevation(&self, p: &TectonicParams, i: usize) -> f64 {
        let d = self.datum_m;
        let thermal = if self.continental[i] {
            0.0
        } else {
            Self::ocean_floor(p, d, self.age_myr[i]) - (d + p.max_ocean_depth_m)
        };
        p.isostatic_elevation(self.tectonic_m[i], self.continental[i], d) + thermal + self.dynamic_topo[i]
    }

    /// Age, spawn and retire plumes; apply their swell to `elevation` (the
    /// swell is mantle-fixed dynamic topography: a leaf gains it as crust
    /// rides on and loses it as it rides off) and set their volcanism per
    /// leaf, which `tick` adds to the uplift.
    pub(super) fn plumes_step(&mut self, space: &Space, p: &TectonicParams, radius_m: f64, dt_myr: f64, elevation: &mut [f64]) {
        self.plumes_step_eased(space, p, radius_m, dt_myr, 1, elevation);
    }

    pub(super) fn plumes_step_eased(
        &mut self,
        space: &Space,
        p: &TectonicParams,
        radius_m: f64,
        dt_myr: f64,
        ease_ticks: u32,
        elevation: &mut [f64],
    ) {
        let n = space.len();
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
            let k = self.plate[space.locate(pos)] as usize;
            let (mut area, mut cen) = (0.0, [0.0; 3]);
            for i in 0..n {
                if self.plate[i] as usize == k {
                    area += space.area(i);
                    cen = add(cen, scale(space.sample_pos(i), space.area(i)));
                }
            }
            let frac = area / (4.0 * std::f64::consts::PI);
            if frac > 0.5 * p.rift_min_area_fraction && rng.f64() < p.plume_rift_chance {
                self.rift(k, normalize(cen), Some(pos), space, p, radius_m);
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
                let x = space.sample_pos(i);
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
        if ease_ticks <= 1 {
            for ((e, d), &s) in elevation.iter_mut().zip(self.dynamic_topo.iter_mut()).zip(&swell) {
                *e += s - *d;
                *d = s;
            }
            self.topo_ease_left = 0;
        } else {
            let inv = 1.0 / ease_ticks as f64;
            self.dynamic_topo_step.resize(n, 0.0);
            for ((step, &s), &d) in self.dynamic_topo_step.iter_mut().zip(&swell).zip(&self.dynamic_topo) {
                *step = (s - d) * inv;
            }
            self.topo_ease_left = ease_ticks;
        }
        self.volcanic_m_yr = volcanic;
    }
}

/// Lower-crustal flow delta for a thickness field: crust above `max_thickness_m`
/// spreads fraction `frac` of its excess to thinner neighbors, conserving volume.
pub(crate) fn crustal_flow_delta(space: &Space, thick: &[f64], max_thickness_m: f64, frac: f64) -> Vec<f64> {
    let n = space.len();
    let mut delta = vec![0.0; n];
    let mut lower = Vec::with_capacity(8);
    for i in 0..n {
        let excess = thick[i] - max_thickness_m;
        if excess <= 0.0 {
            continue;
        }
        lower.clear();
        for j in space.adjacent(i) {
            if thick[j] < thick[i] {
                lower.push(j);
            }
        }
        if lower.is_empty() {
            continue;
        }
        let out = excess * frac;
        delta[i] -= out;
        let total_area: f64 = lower.iter().map(|&j| space.area(j)).sum();
        for &j in &lower {
            // Volume-conserving: thickness gain scales with area ratio.
            delta[j] += out * space.area(i) / total_area;
        }
    }
    delta
}

/// Apply a precomputed thickness `delta` (e.g. from [`crustal_flow_delta`]
/// prolonged from the crust grid) to `thick` and `elevation` by local Airy
/// buoyancy of each column's continental `share`.
pub(crate) fn apply_crustal_flow_delta(
    tp: &TectonicParams,
    sea: f64,
    elevation: &mut [f64],
    thick: &mut [f64],
    share: &[f64],
    delta: &[f64],
) {
    for (i, &d) in delta.iter().enumerate() {
        if d == 0.0 {
            continue;
        }
        let t = thick[i];
        let before = tp.isostatic_elevation_mix(t, share[i], sea);
        let after_t = (t + d).max(0.0);
        elevation[i] += tp.isostatic_elevation_mix(after_t, share[i], sea) - before;
        thick[i] = after_t;
    }
}

/// Lower-crustal flow on `thick`, adjusting `elevation` by local Airy buoyancy
/// (of each column's continental `share`).
/// Flattens orogenic plateaus while conserving crustal volume.
pub(crate) fn apply_crustal_flow(
    space: &Space,
    tp: &TectonicParams,
    sea: f64,
    elevation: &mut [f64],
    thick: &mut [f64],
    share: &[f64],
    dt: f64,
) {
    let frac = (tp.crustal_flow_per_myr * dt / 1e6).clamp(0.0, 1.0);
    let delta = crustal_flow_delta(space, thick, tp.max_crust_thickness_m, frac);
    apply_crustal_flow_delta(tp, sea, elevation, thick, share, &delta);
}
