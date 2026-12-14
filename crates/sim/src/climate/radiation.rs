//! Insolation, atmosphere composition, greenhouse forcing, and 1D energy-balance
//! temperature step.

use std::f64::consts::PI;

use rayon::prelude::*;

use crate::dmath::DetMath;
use sim_space::Space;
use crate::units::In;

use super::{Climate, ClimateParams};

/// Molar masses, kg/mol, and the gas constant (physical constants, not knobs).
const M_N2: f64 = 0.028_013;
const M_O2: f64 = 0.031_998;
const M_AR: f64 = 0.039_948;
const M_CO2: f64 = 0.044_01;
const M_CH4: f64 = 0.016_04;
pub(super) const R_GAS: f64 = 8.314_462;

impl ClimateParams {
    /// CO2 as a mixing ratio, ppm by volume: its partial pressure over the
    /// whole air's.
    pub fn co2_ppm(&self) -> f64 {
        self.co2_ubar.get() / self.surface_pressure_bar().max(1e-12)
    }

    /// Methane as a mixing ratio, ppm by volume.
    pub fn ch4_ppm(&self) -> f64 {
        self.ch4_ubar.get() / self.surface_pressure_bar().max(1e-12)
    }

    /// Surface pressure from the partial pressures, bar.
    pub fn surface_pressure_bar(&self) -> f64 {
        (self.n2_bar + self.o2_bar + self.argon_bar + (self.co2_ubar + self.ch4_ubar).in_bar()).get()
    }

    /// Mean molar mass of the air, kg/mol.
    pub fn mean_molar_mass(&self) -> f64 {
        let p = self.surface_pressure_bar().max(1e-12);
        (self.n2_bar.get() * M_N2
            + self.o2_bar.get() * M_O2
            + self.argon_bar.get() * M_AR
            + self.co2_ubar.in_bar().get() * M_CO2
            + self.ch4_ubar.in_bar().get() * M_CH4)
            / p
    }

    /// Surface air density at temperature `t_c`, kg/m³ (ideal gas).
    pub fn air_density(&self, t_c: f64) -> f64 {
        self.surface_pressure_bar() * 1e5 * self.mean_molar_mass() / (R_GAS * (t_c + 273.15).max(1.0))
    }

    /// Greenhouse forcing relative to the reference atmosphere, W/m².
    pub fn greenhouse_forcing(&self) -> f64 {
        let co2 = self.co2_forcing_w_m2 * (self.co2_ubar.max(In::new(1e-6)) / self.co2_reference_ubar).ln_d();
        let ch4 = self.ch4_forcing_w_m2 * (self.ch4_ubar.get().max(0.0).sqrt() - self.ch4_reference_ubar.get().sqrt());
        let pressure =
            self.pressure_greenhouse_w_m2 * (self.surface_pressure_bar().max(1e-6) / self.reference_pressure_bar.get()).ln_d();
        co2 + ch4 + pressure
    }
}

/// Annual-mean top-of-atmosphere insolation (W/m²) at `lat` (radians), for a
/// circular orbit with the given obliquity: daily-mean insolation averaged
/// over the orbit.
pub fn annual_insolation(solar_constant: f64, obliquity_rad: f64, lat: f64) -> f64 {
    const SAMPLES: usize = 96;
    let mut sum = 0.0;
    for k in 0..SAMPLES {
        let lambda = 2.0 * PI * (k as f64 + 0.5) / SAMPLES as f64;
        let dec = (obliquity_rad.sin_d() * lambda.sin_d()).asin_d();
        let cos_h0 = -lat.tan_d() * dec.tan_d();
        let h0 = if cos_h0 >= 1.0 {
            0.0
        } else if cos_h0 <= -1.0 {
            PI
        } else {
            cos_h0.acos_d()
        };
        sum += solar_constant / PI * (h0 * lat.sin_d() * dec.sin_d() + lat.cos_d() * dec.cos_d() * h0.sin_d());
    }
    sum / SAMPLES as f64
}

/// Solve a tridiagonal system in place (Thomas algorithm).
fn thomas(a: &[f64], b: &[f64], c: &[f64], d: &mut [f64]) {
    let n = d.len();
    let mut cp = vec![0.0; n];
    let mut bp = b[0];
    cp[0] = c[0] / bp;
    d[0] /= bp;
    for i in 1..n {
        bp = b[i] - a[i] * cp[i - 1];
        cp[i] = c[i] / bp;
        d[i] = (d[i] - a[i] * d[i - 1]) / bp;
    }
    for i in (0..n - 1).rev() {
        d[i] -= cp[i] * d[i + 1];
    }
}

impl Climate {
    pub(super) fn energy_balance(&mut self, p: &ClimateParams, space: &Space, h: &[f64], sea: f64) {
        let n = space.len();
        let bands = p.bands.max(3);
        let dx = 2.0 / bands as f64;
        let xc: Vec<f64> = (0..bands).map(|j| -1.0 + (j as f64 + 0.5) * dx).collect();
        let obliquity = p.obliquity_deg.to_radians();
        let insol: Vec<f64> = xc.iter().map(|&x| annual_insolation(p.solar_constant, obliquity, x.asin_d())).collect();
        let olr_a = p.olr_a - p.greenhouse_forcing();
        let band_of = |z: f64| (((z + 1.0) / dx) as usize).min(bands - 1);
        // A thicker atmosphere carries more heat poleward.
        let pressure = (p.surface_pressure_bar() / p.reference_pressure_bar.get()).max(1e-6);
        let diffusion = p.heat_diffusion * pressure.powf_d(p.pressure_heat_transport_exponent);
        // Dust in the air (wind-blown plus impact ejecta) brightens the planet.
        let n_cells = self.dust_load.len().max(1) as f64;
        let wind_dust_g_m2 = self.dust_load.iter().sum::<f64>() / n_cells * p.dust_density_kg_m3 * 1000.0;
        self.dust_column_g_m2 = wind_dust_g_m2 + self.impact_dust_g_m2;
        let dust_albedo = p.dust_albedo_per_g_m2 * self.dust_column_g_m2;

        // Diffusion coefficients at band interfaces: D (1 − x²) / dx².
        let k_iface = |x: f64| diffusion * (1.0 - x * x).max(0.0) / (dx * dx);
        let (mut a, mut b, mut c) = (vec![0.0; bands], vec![0.0; bands], vec![0.0; bands]);
        for j in 0..bands {
            let km = if j > 0 { k_iface(xc[j] - dx / 2.0) } else { 0.0 };
            let kp = if j + 1 < bands { k_iface(xc[j] + dx / 2.0) } else { 0.0 };
            a[j] = -km;
            c[j] = -kp;
            b[j] = p.olr_b + km + kp;
        }

        // Each cell's albedo-weighted area is computed on its own (in
        // parallel); the band sums stay serial, in cell order, so they are
        // bit-identical to one serial loop. A cell's albedo depends only on
        // its own temperature, so the temperature pass also prepares the
        // next iteration's albedo.
        let (veg, life_alb, ice_share, rock_alb) = (&self.vegetation, &self.life_albedo, &self.ice_share, &self.rock_albedo);
        let albedo_area = |i: usize, t: f64| {
            let land = h[i] > sea;
            let ice = super::ice_at(ice_share, p, i, land, t);
            let ground = if land {
                let v = veg[i];
                let bare = if p.rock_albedo_weight > 0.0 {
                    if let Some(&ra) = rock_alb.get(i) {
                        let w = p.rock_albedo_weight.clamp(0.0, 1.0);
                        p.albedo_land * (1.0 - w) + ra * w
                    } else {
                        p.albedo_land
                    }
                } else {
                    p.albedo_land
                };
                bare * (1.0 - v) + p.albedo_vegetation * v
            } else {
                p.albedo_ocean
            };
            // Whole ice or none (the temperature rule) gives exactly the
            // ice or the ground albedo.
            let alb = if ice >= 1.0 {
                p.albedo_ice
            } else if ice <= 0.0 {
                ground
            } else {
                ice * p.albedo_ice + (1.0 - ice) * ground
            } + life_alb.get(i).copied().unwrap_or(0.0);
            alb.clamp(0.02, 0.95) * space.area(i)
        };
        let band: Vec<usize> = space.samples()[..n].iter().map(|q| band_of(q[2])).collect();
        let mut wsum = vec![0.0; bands];
        for i in 0..n {
            wsum[band[i]] += space.area(i);
        }
        let mut alb_area: Vec<f64> =
            self.temperature_c[..n].par_iter().enumerate().map(|(i, &t)| albedo_area(i, t)).collect();
        let iterations = p.ebm_iterations.max(1);
        for it in 0..iterations {
            let mut asum = vec![0.0; bands];
            for i in 0..n {
                asum[band[i]] += alb_area[i];
            }
            let mut rhs: Vec<f64> = (0..bands)
                .map(|j| {
                    let alb = if wsum[j] > 0.0 { asum[j] / wsum[j] } else { p.albedo_ocean };
                    let alb = (alb + dust_albedo).min(0.95);
                    insol[j] * (1.0 - alb) - olr_a
                })
                .collect();
            thomas(&a, &b, &c, &mut rhs);
            self.band_temp_c = rhs;

            let bt = &self.band_temp_c;
            let next = it + 1 < iterations;
            (&mut self.temperature_c, &mut alb_area).into_par_iter().enumerate().for_each(|(i, (t, aa))| {
                let z = space.sample_pos(i)[2];
                let f = ((z + 1.0) / dx - 0.5).clamp(0.0, (bands - 1) as f64);
                let j0 = (f as usize).min(bands - 2);
                let fr = f - j0 as f64;
                let zonal = bt[j0] * (1.0 - fr) + bt[j0 + 1] * fr;
                *t = zonal - p.lapse_k_per_km * (h[i] - sea).max(0.0) / 1000.0;
                if next {
                    *aa = albedo_area(i, *t);
                }
            });
        }

        let total: f64 = space.areas().iter().sum();
        self.global_mean_c = (0..n).map(|i| self.temperature_c[i] * space.area(i)).sum::<f64>() / total;
        let jmax = (0..bands).max_by(|&i, &j| self.band_temp_c[i].total_cmp(&self.band_temp_c[j])).unwrap_or(bands / 2);
        self.itcz_deg = xc[jmax].asin_d().to_degrees().clamp(-p.itcz_max_offset_deg, p.itcz_max_offset_deg);
    }
}
