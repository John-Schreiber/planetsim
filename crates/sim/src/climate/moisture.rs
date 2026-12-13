//! Ocean currents/SST, moisture transport, orographic precipitation,
//! evapotranspiration, vegetation cover, and aeolian dust.

use rayon::prelude::*;

use crate::dmath::DetMath;
use crate::gyre::{GyreParams, GyreSolver};
use crate::geom::{dot, sub};
use sim_space::Space;

use super::radiation::R_GAS;
use super::wind::upstream_stencil;
use super::{Climate, ClimateParams, SECONDS_PER_YEAR};

/// Molar mass of Earth's air, used only to state the dust threshold at the
/// reference pressure.
const M_AIR_EARTH: f64 = 0.028_96;

impl ClimateParams {
    /// Column water vapour at saturation, kg/m² (≈ mm).
    pub fn saturation_kg_m2(&self, t_c: f64) -> f64 {
        self.saturation_ref_kg_m2 * (self.clausius_clapeyron_per_k * (t_c - self.saturation_ref_temp_c)).exp_d()
    }

    /// Fraction of precipitation that evaporates (Fu's form of the Budyko
    /// curve). Vegetation shifts the curve toward more evaporation.
    pub fn et_fraction(&self, p_m_yr: f64, t_c: f64, vegetation: f64) -> f64 {
        if p_m_yr <= 1e-9 {
            return 1.0;
        }
        let pet = self.pet_m_yr(t_c);
        let w = self.budyko_w + (self.budyko_w_vegetated - self.budyko_w) * vegetation.clamp(0.0, 1.0);
        let phi = pet / p_m_yr;
        (1.0 + phi - (1.0 + phi.powf_d(w)).powf_d(1.0 / w)).clamp(0.0, 1.0)
    }

    /// Potential evapotranspiration, m/yr.
    pub fn pet_m_yr(&self, t_c: f64) -> f64 {
        (self.pet_per_k * (t_c - self.pet_zero_c)).max(0.0)
    }

    /// Evaporation from open water (lakes), m/yr.
    pub fn lake_evaporation_m_yr(&self, t_c: f64) -> f64 {
        self.lake_evaporation_factor * self.pet_m_yr(t_c)
    }
}

impl Climate {
    /// Solve the wind-driven gyres on the coarse grid (built on first use).
    pub(super) fn gyres_step(&mut self, p: &ClimateParams, space: &Space, h: &[f64], sea: f64, radius_m: f64, iterations: usize) {
        let floor = space.keys().iter().map(|k| k.level()).min().unwrap_or(0);
        let level = (p.gyre_level as u8).min(floor);
        if self.gyres.as_ref().is_none_or(|g| g.level != level) {
            self.gyres = Some(GyreSolver::new(level, space, radius_m));
        }
        let gp = GyreParams {
            rotation_hours: p.rotation_hours,
            radius_m,
            boundary_width_km: p.gyre_boundary_width_km,
            depth_m: p.gyre_depth_m,
            air_density: self.air_density_kg_m3,
            water_density: p.seawater_density_kg_m3,
            drag_coefficient: p.wind_drag_coefficient,
            relaxation: p.gyre_relaxation,
        };
        let solver = self.gyres.as_mut().expect("built above");
        self.gyre_current = solver.solve(space, h, sea, &self.wind, &self.east, &self.north, &gp, iterations);
        self.gyre_rate.clear();
        self.gyre_ease_left = 0;
    }

    /// Spread gyre Gauss–Seidel iterations across ticks and publish velocity
    /// as a per-tick tendency over `cadence` ticks (0d plan §3.4).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn gyres_spread_tick(
        &mut self,
        p: &ClimateParams,
        space: &Space,
        h: &[f64],
        sea: f64,
        radius_m: f64,
        start_cycle: bool,
        publish: bool,
        cadence: u32,
    ) {
        let floor = space.keys().iter().map(|k| k.level()).min().unwrap_or(0);
        let level = (p.gyre_level as u8).min(floor);
        if self.gyres.as_ref().is_none_or(|g| g.level != level) {
            self.gyres = Some(GyreSolver::new(level, space, radius_m));
        }
        let gp = GyreParams {
            rotation_hours: p.rotation_hours,
            radius_m,
            boundary_width_km: p.gyre_boundary_width_km,
            depth_m: p.gyre_depth_m,
            air_density: self.air_density_kg_m3,
            water_density: p.seawater_density_kg_m3,
            drag_coefficient: p.wind_drag_coefficient,
            relaxation: p.gyre_relaxation,
        };
        let solver = self.gyres.as_mut().expect("built above");
        solver.ensure_geo(space, radius_m);
        if start_cycle || !solver.has_operator() {
            solver.prepare(space, h, sea, &self.wind, &self.east, &self.north, &gp);
        }
        let iters = p.gyre_iterations.div_ceil(cadence.max(1) as usize).max(1);
        solver.iterate(gp.relaxation, iters);
        if publish || self.gyre_current.len() != space.len() {
            let solved = solver.velocity(space, h, sea, &self.east, &self.north);
            if cadence <= 1 || self.gyre_current.len() != solved.len() {
                self.gyre_current = solved;
                self.gyre_rate.clear();
                self.gyre_ease_left = 0;
            } else {
                let inv = 1.0 / cadence as f64;
                self.gyre_rate = solved
                    .iter()
                    .zip(&self.gyre_current)
                    .map(|(s, c)| [(s[0] - c[0]) * inv, (s[1] - c[1]) * inv])
                    .collect();
                self.gyre_ease_left = cadence;
            }
        }
        if self.gyre_ease_left > 0 && self.gyre_rate.len() == self.gyre_current.len() {
            for (c, r) in self.gyre_current.iter_mut().zip(&self.gyre_rate) {
                c[0] += r[0];
                c[1] += r[1];
            }
            self.gyre_ease_left -= 1;
        }
    }

    /// Potential vegetation from water (precipitation) and warmth.
    pub(super) fn update_vegetation(&mut self, p: &ClimateParams, h: &[f64], sea: f64) {
        let (precip, temp, cover, ice_share) = (&self.precip_m_yr, &self.temperature_c, &self.life_cover, &self.ice_share);
        self.vegetation.par_iter_mut().enumerate().for_each(|(i, v)| {
            let ice = super::ice_at(ice_share, p, i, h[i] > sea, temp[i]);
            *v = if h[i] <= sea || ice >= 1.0 {
                0.0
            } else {
                let water = 1.0 - (-precip[i] / p.vegetation_precip_scale_m_yr.max(1e-6)).exp_d();
                let warmth = ((temp[i] - p.vegetation_min_temp_c) / p.vegetation_temp_range_k.max(1e-6)).clamp(0.0, 1.0);
                let v = water * warmth * cover.get(i).copied().unwrap_or(1.0);
                if ice > 0.0 { v * (1.0 - ice) } else { v }
            };
        });
    }

    /// Wind-driven surface currents, sea-surface temperature with coastal
    /// upwelling, and the maritime influence of SST on nearby land.
    pub(super) fn ocean(&mut self, p: &ClimateParams, space: &Space, h: &[f64], sea: f64, radius_m: f64, iterations: usize) {
        let n = space.len();
        let spin = if p.rotation_hours < 0.0 { -1.0 } else { 1.0 };
        let rot = |v: [f64; 2], a: f64| {
            let (s, c) = a.sin_cos_d();
            [v[0] * c - v[1] * s, v[0] * s + v[1] * c]
        };
        let (east, north, lat, wind) = (&self.east, &self.north, &self.lat_deg, &self.wind);
        let to3 = |k: usize, w: [f64; 2]| [0, 1, 2].map(|d| east[k][d] * w[0] + north[k][d] * w[1]);
        // Coriolis turns water to the right in the north, left in the south.
        let hemi = |i: usize| (if lat[i] >= 0.0 { 1.0 } else { -1.0 }) * spin;

        // Offshore unit normal at coastal ocean cells.
        let normal: Vec<[f64; 2]> = (0..n)
            .into_par_iter()
            .map(|i| {
                if h[i] > sea {
                    return [0.0; 2];
                }
                let mut acc = [0.0; 3];
                for j in space.adjacent(i) {
                    if h[j] > sea {
                        let d = sub(space.sample_pos(i), space.sample_pos(j));
                        acc = [acc[0] + d[0], acc[1] + d[1], acc[2] + d[2]];
                    }
                }
                let (x, y) = (dot(acc, east[i]), dot(acc, north[i]));
                let l = (x * x + y * y).sqrt();
                if l > 0.0 { [x / l, y / l] } else { [0.0; 2] }
            })
            .collect();

        // Surface current: wind turned by Coriolis, steered along coasts.
        let turn = p.ekman_turning_deg.to_radians();
        let mut cur: Vec<[f64; 2]> = (0..n)
            .into_par_iter()
            .map(|i| {
                if h[i] > sea {
                    return [0.0; 2];
                }
                let c = rot(wind[i], -hemi(i) * turn).map(|x| x * p.current_wind_factor);
                let nn = normal[i];
                let into = -(c[0] * nn[0] + c[1] * nn[1]);
                if into > 0.0 { [c[0] + into * nn[0], c[1] + into * nn[1]] } else { c }
            })
            .collect();
        for _ in 0..p.current_smoothing_passes {
            let src = &cur;
            cur = (0..n)
                .into_par_iter()
                .map(|i| {
                    if h[i] > sea {
                        return [0.0; 2];
                    }
                    let mut acc = to3(i, src[i]);
                    let mut count = 1.0;
                    for j in space.adjacent(i) {
                        if h[j] <= sea {
                            let v = to3(j, src[j]);
                            acc = [acc[0] + v[0], acc[1] + v[1], acc[2] + v[2]];
                            count += 1.0;
                        }
                    }
                    let acc = acc.map(|x| x / count);
                    [dot(acc, east[i]), dot(acc, north[i])]
                })
                .collect();
        }
        // Add the geostrophic gyre flow to the Ekman drift.
        for (c, g) in cur.iter_mut().zip(&self.gyre_current) {
            c[0] += g[0];
            c[1] += g[1];
        }

        // Equilibrium SST: zonal temperature, cooled where winds drive surface
        // water offshore and cold water wells up (Ekman transport is 90° from
        // the wind).
        self.upwelling_k = (0..n)
            .into_par_iter()
            .map(|i| {
                if h[i] > sea {
                    return 0.0;
                }
                let e = rot(wind[i], -hemi(i) * std::f64::consts::FRAC_PI_2).map(|x| x * p.current_wind_factor);
                let offshore = (e[0] * normal[i][0] + e[1] * normal[i][1]).max(0.0);
                p.upwelling_k_per_m_s * offshore
            })
            .collect();
        let teq: Vec<f64> = (&self.temperature_c[..n], &self.upwelling_k[..n]).into_par_iter().map(|(t, u)| t - u).collect();

        // Carry SST along the currents, relaxing toward equilibrium.
        let dt = p.ocean_step_days * 86400.0;
        let keep = (-dt / (p.sst_relaxation_days * 86400.0).max(1.0)).exp_d();
        if self.sst.len() != n {
            self.sst = teq.clone();
        }
        // Upstream stencils, renormalized over ocean cells only: land
        // temperatures (cold peaks!) must not leak into the sea. All-land
        // stencils get zero weight and fall back to equilibrium.
        let stencil = upstream_stencil(space, east, north, &cur, dt, radius_m).masked(|j| h[j] <= sea);
        // Each iteration reads the last one's SST and writes a second buffer
        // (reused across iterations).
        let mut next = vec![0.0; n];
        for _ in 0..iterations {
            let src = &self.sst;
            next.par_iter_mut().enumerate().for_each(|(i, o)| {
                *o = if h[i] > sea || stencil.row_is_empty(i) {
                    teq[i]
                } else {
                    teq[i] + (stencil.apply(i, src) - teq[i]) * keep
                };
            });
            std::mem::swap(&mut self.sst, &mut next);
        }

        // Apply: the ocean takes its SST; coastal land feels part of the
        // anomaly. Every cell on its own.
        let (sst, temp) = (&self.sst, &self.temperature_c);
        self.sst_anomaly[..n].par_iter_mut().enumerate().for_each(|(i, a)| {
            *a = if h[i] <= sea { sst[i] - temp[i] } else { 0.0 };
        });
        let mut spread = self.sst_anomaly.clone();
        space.smooth(&mut spread, p.maritime_passes);
        self.temperature_c[..n].par_iter_mut().enumerate().for_each(|(i, t)| {
            if h[i] <= sea {
                *t = sst[i];
            } else {
                *t += p.maritime_influence * spread[i];
            }
        });
        self.current = cur;
    }

    /// Aeolian transport: bare, dry, windy land loses dust, which rides the
    /// wind and settles out by gravity, rain washout, and trapping in closed
    /// basins (where it fills playas and makes loess downwind).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dust(
        &mut self,
        p: &ClimateParams,
        space: &Space,
        h: &[f64],
        sea: f64,
        radius_m: f64,
        basin_depth: Option<&[f64]>,
        iterations: usize,
    ) {
        let n = space.len();
        let (wind, veg, temp, ice_share) = (&self.wind, &self.vegetation, &self.temperature_c, &self.ice_share);
        // Lifting needs a wind stress ρu² above threshold, so the threshold
        // speed scales as 1/√ρ: thin air needs far stronger winds (Mars).
        let reference_density = p.reference_pressure_bar.get() * 1e5 * M_AIR_EARTH / (R_GAS * 288.15);
        let threshold = p.dust_threshold_m_s * (reference_density / self.air_density_kg_m3.max(1e-9)).sqrt();
        self.dust_source_m_yr.par_iter_mut().enumerate().for_each(|(i, s)| {
            let ice = super::ice_at(ice_share, p, i, h[i] > sea, temp[i]);
            *s = if h[i] <= sea || ice >= 1.0 {
                0.0
            } else {
                let excess = (wind[i][0].hypot_d(wind[i][1]) - threshold).max(0.0);
                let bare = (1.0 - veg[i]).powf_d(p.vegetation_dust_exponent);
                let s = p.dust_emission * excess.powi(3) * bare;
                if ice > 0.0 { s * (1.0 - ice) } else { s }
            };
        });

        let dt = p.step_hours * 3600.0;
        let settle = 1.0 / (p.dust_settling_days * 86400.0).max(1.0);
        let trap = 1.0 / (p.dust_basin_trap_days * 86400.0).max(1.0);
        let relax = p.precip_relaxation.clamp(0.0, 1.0);
        let _ = (space, radius_m);
        for _ in 0..iterations {
            let (src, precip, source, stencil) =
                (&self.dust_load, &self.precip_m_yr, &self.dust_source_m_yr, &self.wind_stencil);
            let (load, dep): (Vec<f64>, Vec<f64>) = (0..n)
                .into_par_iter()
                .map(|i| {
                    let l = stencil.apply(i, src) + source[i] / SECONDS_PER_YEAR * dt;
                    let basin = basin_depth.is_some_and(|b| b[i] > p.dust_basin_min_depth_m);
                    let rate = settle + p.dust_washout * precip[i] / 86400.0 + if basin { trap } else { 0.0 };
                    let d = l * (1.0 - (-rate * dt).exp_d());
                    (l - d, d / dt * SECONDS_PER_YEAR)
                })
                .unzip();
            self.dust_load = load;
            for (acc, now) in self.dust_deposition_m_yr.iter_mut().zip(&dep) {
                *acc += relax * (now - *acc);
            }
        }
    }

    pub(super) fn moisture(&mut self, p: &ClimateParams, space: &Space, h: &[f64], sea: f64, radius_m: f64, iterations: usize) {
        let dt = p.step_hours * 3600.0;
        let tau_r = p.rain_timescale_days * 86400.0;
        let tau_e = p.evap_timescale_days * 86400.0;
        let tau_c = p.condensation_timescale_hours * 3600.0;

        let _ = (space, radius_m);
        // Saturation is fixed within the update; compute it once.
        let saturation: Vec<f64> = self.temperature_c.par_iter().map(|&t| p.saturation_kg_m2(t)).collect();
        // Upslope wind lifts air (rain); cold sea surface stabilizes it
        // (dry). Also fixed within the update.
        let oro: Vec<f64> = (&self.upslope_m_s, &self.sst_anomaly)
            .into_par_iter()
            .map(|(&up, &anom)| {
                let lift = p.orographic * up + p.sst_rain_sensitivity_per_k * anom;
                lift.clamp(-p.orographic_limit, p.orographic_limit).exp_d()
            })
            .collect();
        let relax = p.precip_relaxation.clamp(0.0, 1.0);
        for _ in 0..iterations {
            // One pass per iteration. Each cell reads its neighbours' moisture
            // (the previous iteration's, in `src`) and only its own land
            // evaporation, so updating its precipitation and land evaporation
            // in the same pass gives the same values as two passes.
            let (src, stencil) = (&self.moisture, &self.wind_stencil);
            let (circ, temp, veg) = (&self.circulation, &self.temperature_c, &self.vegetation);
            let (saturation, oro) = (&saturation, &oro);
            (&mut self.scratch_w, &mut self.scratch_p, &mut self.precip_m_yr, &mut self.land_evap)
                .into_par_iter()
                .enumerate()
                .for_each(|(i, (w_out, p_out, pm, le))| {
                    let w_adv = stencil.apply(i, src);
                    let sat = saturation[i];
                    let evap = if h[i] > sea { *le } else { (p.ocean_rel_humidity * sat - w_adv).max(0.0) / tau_e };
                    let rain = (w_adv * circ[i] * oro[i] / tau_r + (w_adv - sat).max(0.0) / tau_c)
                        .min((w_adv + evap * dt) / dt);
                    *w_out = (w_adv + dt * (evap - rain)).max(0.0);
                    *p_out = rain;

                    // Relax the precipitation estimate toward this iteration,
                    // then let land recycle part of it (Budyko
                    // evapotranspiration).
                    let now = rain * SECONDS_PER_YEAR / 1000.0;
                    *pm += relax * (now - *pm);
                    *le = if h[i] > sea {
                        *pm * p.et_fraction(*pm, temp[i], veg[i]) * 1000.0 / SECONDS_PER_YEAR
                    } else {
                        0.0
                    };
                });
            std::mem::swap(&mut self.moisture, &mut self.scratch_w);
        }

        let (precip, temp, veg) = (&self.precip_m_yr, &self.temperature_c, &self.vegetation);
        self.runoff_m_yr.par_iter_mut().enumerate().for_each(|(i, r)| {
            *r = if h[i] > sea { precip[i] * (1.0 - p.et_fraction(precip[i], temp[i], veg[i])) } else { 0.0 };
        });
    }
}
