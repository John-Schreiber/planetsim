//! Annual-mean climate.
//!
//! 1. Temperature: a 1D (latitude) energy-balance model (Budyko/North style).
//!    Insolation is computed from the solar constant and obliquity. Longwave
//!    cooling includes CO2 forcing, heat diffuses toward the poles, and ice
//!    raises albedo. Mountains are colder by the lapse rate.
//! 2. Circulation: banded cells (Hadley, Ferrel, polar…) whose number and
//!    width follow the rotation rate. They set the prevailing winds and where
//!    air rises (wet) or sinks (dry).
//! 3. Terrain acts on the wind. Ranges too high for the flow to climb (low
//!    Froude number) block it and turn it along their flanks. Rough land
//!    slows it.
//! 4. Moisture: column water is carried downwind (semi-Lagrangian on the
//!    sphere). The ocean evaporates toward saturation, and land recycles part
//!    of its rain. Rain is enhanced by upslope wind and saturation (cold
//!    mountain tops) and suppressed by descending lee winds, so rain shadows
//!    emerge.
//! 5. Runoff: P − ET from the Budyko (Fu) curve.
//!
//! Every coefficient lives in `ClimateParams`; nothing is hard-coded.

use crate::dmath::DetMath;
use std::f64::consts::PI;

use rayon::prelude::*;

use crate::gyre::{GyreParams, GyreSolver};
use crate::mesh::{Mesh, V3, dot, normalize, scale, sub};
use crate::units::{Bar, In, Microbar};

/// The simulation's year: 365 days, the one year length used everywhere
/// (`uom`'s `year`, and `yr` in `units::edge`).
pub const SECONDS_PER_YEAR: f64 = 365.0 * 86400.0;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ClimateParams {
    // --- Planet and orbit ---
    pub solar_constant: f64,
    /// Axial tilt, degrees. Sets how insolation is split between equator and poles.
    pub obliquity_deg: f64,
    /// Day length in hours; negative = retrograde. Sets the circulation cells.
    pub rotation_hours: f64,
    /// CO2 partial pressure, µbar (equal to ppm only at 1 bar of air; see
    /// `co2_ppm` for the mixing ratio). Evolves with the carbon cycle.
    pub co2_ubar: In<Microbar>,

    // --- Atmosphere composition (partial pressures) ---
    /// Nitrogen, oxygen and argon partial pressures, bar.
    pub n2_bar: In<Bar>,
    pub o2_bar: In<Bar>,
    pub argon_bar: In<Bar>,
    /// Methane partial pressure, µbar.
    pub ch4_ubar: In<Microbar>,
    /// Methane forcing, W/m² per √µbar (IPCC form ΔF = a(√M − √M₀)).
    pub ch4_forcing_w_m2: f64,
    /// Methane partial pressure at which its forcing is zero, µbar.
    pub ch4_reference_ubar: In<Microbar>,
    /// Pressure at which the other greenhouse and transport knobs are given.
    pub reference_pressure_bar: In<Bar>,
    /// Extra greenhouse forcing per e-fold of surface pressure (pressure
    /// broadening of absorption lines), W/m².
    pub pressure_greenhouse_w_m2: f64,
    /// Poleward heat transport ∝ (pressure / reference)^this.
    pub pressure_heat_transport_exponent: f64,
    /// Albedo increase per g/m² of dust in the air column.
    pub dust_albedo_per_g_m2: f64,
    pub dust_density_kg_m3: f64,

    // --- Radiation ---
    /// Outgoing longwave radiation, OLR = A + B·T (W/m², T in °C).
    pub olr_a: f64,
    pub olr_b: f64,
    /// Radiative forcing per e-folding of CO2, W/m² (5.35 on Earth).
    pub co2_forcing_w_m2: f64,
    /// CO2 partial pressure at which OLR = A + B·T, µbar.
    pub co2_reference_ubar: In<Microbar>,
    /// Meridional heat diffusion, W/m²/K.
    pub heat_diffusion: f64,
    pub albedo_ocean: f64,
    pub albedo_land: f64,
    pub albedo_ice: f64,
    /// Annual-mean temperature below which a cell is ice-covered.
    pub ice_temp_c: f64,
    pub lapse_k_per_km: f64,

    // --- Circulation ---
    /// Hadley cell width for a 24 h day, degrees.
    pub hadley_width_ref_deg: f64,
    /// Hadley width ∝ (day length)^exponent. Held–Hou theory says 1; GCMs suggest ~0.5.
    pub hadley_rotation_exponent: f64,
    /// Width of each extra-tropical cell for a 24 h day, degrees.
    pub extratropical_cell_ref_deg: f64,
    /// Furthest the ITCZ can follow the thermal equator, degrees.
    pub itcz_max_offset_deg: f64,
    pub trade_wind_m_s: f64,
    pub westerly_m_s: f64,
    pub polar_easterly_m_s: f64,
    pub meridional_m_s: f64,
    /// Trade-wind strength at the ITCZ relative to its peak (doldrums), 0–1.
    pub doldrums: f64,

    // --- Rain belts (multipliers on the rain rate) ---
    pub rain_base: f64,
    pub rain_itcz: f64,
    pub rain_itcz_width_deg: f64,
    pub rain_front: f64,
    pub subsidence_dryness: f64,
    pub polar_dryness: f64,
    pub rain_floor: f64,

    // --- Terrain and wind ---
    /// Brunt–Väisälä frequency, 1/s. A more stable atmosphere is blocked by
    /// lower mountains (Froude number U / (N h)).
    pub static_stability_per_s: f64,
    /// Extra drag over land (fraction of speed lost).
    pub land_drag: f64,
    /// Drag per km of local relief.
    pub roughness_drag_per_km: f64,
    pub wind_smoothing_passes: u32,

    // --- Moisture ---
    pub step_hours: f64,
    pub rain_timescale_days: f64,
    pub evap_timescale_days: f64,
    /// How fast supersaturated air rains out.
    pub condensation_timescale_hours: f64,
    pub ocean_rel_humidity: f64,
    /// Saturated column water at the reference temperature, kg/m².
    pub saturation_ref_kg_m2: f64,
    pub saturation_ref_temp_c: f64,
    /// Clausius–Clapeyron scaling, per K (~0.07).
    pub clausius_clapeyron_per_k: f64,
    /// Rain multiplier is exp(orographic · upslope wind in m/s).
    pub orographic: f64,
    /// Cap on |orographic · upslope| (e-folds).
    pub orographic_limit: f64,
    pub orographic_smoothing_passes: u32,
    /// Weight of each new iteration in the running precipitation estimate.
    pub precip_relaxation: f64,

    // --- Land water ---
    /// Potential evapotranspiration, m/yr per K above `pet_zero_c`.
    pub pet_per_k: f64,
    pub pet_zero_c: f64,
    /// Shape parameter of Fu's Budyko curve for bare ground (~2.0).
    pub budyko_w: f64,
    /// Budyko shape under full vegetation (deep roots evaporate more; ~3.5).
    pub budyko_w_vegetated: f64,
    /// Open-water (lake) evaporation relative to potential evapotranspiration.
    pub lake_evaporation_factor: f64,

    // --- Vegetation ---
    /// Water limit: cover rises as 1 − exp(−P / scale).
    pub vegetation_precip_scale_m_yr: f64,
    /// Temperature limit: cover ramps from this temperature over `vegetation_temp_range_k`.
    pub vegetation_min_temp_c: f64,
    pub vegetation_temp_range_k: f64,
    /// Planetary albedo over fully vegetated land (`albedo_land` is bare ground).
    pub albedo_vegetation: f64,
    /// Dust emission scales with (1 − cover)^this.
    pub vegetation_dust_exponent: f64,

    // --- Ocean ---
    /// Coriolis turning of the surface current from the wind (Ekman, ~45°).
    pub ekman_turning_deg: f64,
    /// Surface current speed per unit wind speed (~3 %).
    pub current_wind_factor: f64,
    pub current_smoothing_passes: u32,
    /// Time for sea-surface temperature to forget where its water came from.
    pub sst_relaxation_days: f64,
    /// SST cooling per m/s of offshore Ekman transport at a coast (upwelling).
    pub upwelling_k_per_m_s: f64,
    /// Rain over the ocean scales by exp(this × SST anomaly): cold water
    /// stabilizes the air above it.
    pub sst_rain_sensitivity_per_k: f64,
    /// Share of nearby SST anomaly felt by coastal land.
    pub maritime_influence: f64,
    /// How far inland the maritime influence reaches, in smoothing passes.
    pub maritime_passes: u32,
    pub ocean_step_days: f64,
    /// Ocean iterations per climate update (scaled up for spin-up).
    pub ocean_iterations: usize,
    /// Wind-driven gyres (Stommel): width of western boundary currents.
    pub gyre_boundary_width_km: f64,
    /// Depth of the wind-driven layer.
    pub gyre_depth_m: f64,
    pub seawater_density_kg_m3: f64,
    /// Wind-stress drag coefficient (~1.3e-3).
    pub wind_drag_coefficient: f64,
    /// Icosphere level of the coarse gyre grid (gyres are basin-scale).
    pub gyre_level: u32,
    /// Gyre solver iterations per climate update (scaled up for spin-up).
    pub gyre_iterations: usize,
    pub gyre_relaxation: f64,
    /// Solve the gyres every this many climate updates; between solves the
    /// last currents stand (they change slowly). 1 = every update.
    pub gyre_every: u32,

    // --- Dust (aeolian transport) ---
    /// Emission per (m/s above threshold)³ from bare, dry, ice-free land, m/yr.
    pub dust_emission: f64,
    pub dust_threshold_m_s: f64,
    /// Time for dust to settle out of the air by gravity.
    pub dust_settling_days: f64,
    /// Rain washout: removal per day per m/yr of precipitation.
    pub dust_washout: f64,
    /// Time for dust to drop out over a closed basin (wind dies, dust trapped).
    pub dust_basin_trap_days: f64,
    pub dust_basin_min_depth_m: f64,

    // --- Numerics ---
    pub bands: usize,
    pub ebm_iterations: u32,
    pub iterations_per_step: usize,
    pub spinup_iterations: usize,
}

impl Default for ClimateParams {
    fn default() -> Self {
        ClimateParams {
            solar_constant: 1361.0,
            obliquity_deg: 23.44,
            rotation_hours: 24.0,
            co2_ubar: In::new(280.0),
            n2_bar: In::new(0.78),
            o2_bar: In::new(0.21),
            argon_bar: In::new(0.0093),
            ch4_ubar: In::new(0.7),
            ch4_forcing_w_m2: 1.14,
            ch4_reference_ubar: In::new(0.7),
            reference_pressure_bar: In::new(1.013),
            pressure_greenhouse_w_m2: 8.0,
            pressure_heat_transport_exponent: 1.0,
            dust_albedo_per_g_m2: 0.05,
            dust_density_kg_m3: 2600.0,

            olr_a: 203.3,
            olr_b: 2.09,
            co2_forcing_w_m2: 5.35,
            co2_reference_ubar: In::new(280.0),
            heat_diffusion: 0.44,
            albedo_ocean: 0.29,
            albedo_land: 0.36,
            albedo_ice: 0.62,
            ice_temp_c: -10.0,
            lapse_k_per_km: 6.5,

            hadley_width_ref_deg: 30.0,
            hadley_rotation_exponent: 0.5,
            extratropical_cell_ref_deg: 30.0,
            itcz_max_offset_deg: 12.0,
            trade_wind_m_s: 7.0,
            westerly_m_s: 9.0,
            polar_easterly_m_s: 4.0,
            meridional_m_s: 1.5,
            doldrums: 0.45,

            rain_base: 0.35,
            rain_itcz: 1.6,
            rain_itcz_width_deg: 8.0,
            rain_front: 0.8,
            subsidence_dryness: 0.25,
            polar_dryness: 0.2,
            rain_floor: 0.08,

            static_stability_per_s: 0.01,
            land_drag: 0.25,
            roughness_drag_per_km: 0.5,
            wind_smoothing_passes: 2,

            step_hours: 6.0,
            rain_timescale_days: 7.0,
            evap_timescale_days: 2.0,
            condensation_timescale_hours: 3.0,
            ocean_rel_humidity: 0.8,
            saturation_ref_kg_m2: 25.0,
            saturation_ref_temp_c: 15.0,
            clausius_clapeyron_per_k: 0.07,
            orographic: 8.0,
            orographic_limit: 3.0,
            orographic_smoothing_passes: 1,
            precip_relaxation: 0.25,

            pet_per_k: 0.065,
            pet_zero_c: -2.0,
            budyko_w: 2.0,
            budyko_w_vegetated: 3.5,
            lake_evaporation_factor: 1.3,

            vegetation_precip_scale_m_yr: 0.5,
            vegetation_min_temp_c: -5.0,
            vegetation_temp_range_k: 15.0,
            albedo_vegetation: 0.30,
            vegetation_dust_exponent: 2.0,

            ekman_turning_deg: 45.0,
            current_wind_factor: 0.03,
            current_smoothing_passes: 4,
            sst_relaxation_days: 120.0,
            upwelling_k_per_m_s: 25.0,
            sst_rain_sensitivity_per_k: 0.08,
            maritime_influence: 0.6,
            maritime_passes: 3,
            ocean_step_days: 10.0,
            ocean_iterations: 8,
            gyre_boundary_width_km: 300.0,
            gyre_depth_m: 500.0,
            seawater_density_kg_m3: 1025.0,
            wind_drag_coefficient: 1.3e-3,
            gyre_level: 5,
            gyre_iterations: 50,
            // Currents change slowly; 3 cuts the gyres from 3.9 to 1.4 ms
            // per level-6 step (owner's call, 2026-12-02).
            gyre_every: 3,
            gyre_relaxation: 0.8,

            dust_emission: 4e-7,
            dust_threshold_m_s: 4.0,
            dust_settling_days: 5.0,
            dust_washout: 0.5,
            dust_basin_trap_days: 0.25,
            dust_basin_min_depth_m: 1.0,

            bands: 90,
            ebm_iterations: 8,
            iterations_per_step: 12,
            spinup_iterations: 160,
        }
    }
}

/// Molar masses, kg/mol, and the gas constant (physical constants, not knobs).
const M_N2: f64 = 0.028_013;
const M_O2: f64 = 0.031_998;
const M_AR: f64 = 0.039_948;
const M_CO2: f64 = 0.044_01;
const M_CH4: f64 = 0.016_04;
const R_GAS: f64 = 8.314_462;
/// Molar mass of Earth's air, used only to state the dust threshold at the
/// reference pressure.
const M_AIR_EARTH: f64 = 0.028_96;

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

/// Latitudes (degrees from the ITCZ) of the boundaries between circulation
/// cells, from 0 to 90. Even-numbered boundaries have rising air (wet: the
/// ITCZ, polar fronts). Odd-numbered ones have sinking air (dry: the
/// subtropical highs). Faster rotation gives narrower and more numerous
/// cells. Slow rotation gives a single cell per hemisphere.
pub fn cell_boundaries(p: &ClimateParams) -> Vec<f64> {
    let ratio = (p.rotation_hours.abs() / 24.0).max(1e-3).powf_d(p.hadley_rotation_exponent);
    let hadley = (p.hadley_width_ref_deg * ratio).min(90.0);
    let mut b = vec![0.0, hadley];
    let rest = 90.0 - hadley;
    let cell = p.extratropical_cell_ref_deg * ratio;
    if rest > 0.15 * cell {
        let extra = (rest / cell).round().max(1.0) as usize;
        for k in 1..=extra {
            b.push(hadley + rest * k as f64 / extra as f64);
        }
    }
    b
}

fn gauss(x: f64, mu: f64, w: f64) -> f64 {
    let d = (x - mu) / w;
    (-d * d).exp_d()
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

/// Average a per-cell field with its neighbors, `passes` times.
fn smooth(mesh: &Mesh, f: &mut Vec<f64>, passes: u32, scratch: &mut Vec<f64>) {
    scratch.resize(f.len(), 0.0);
    for _ in 0..passes {
        let src = &*f;
        scratch.par_iter_mut().enumerate().for_each(|(i, o)| {
            let nb = mesh.neighbors(i);
            *o = 0.5 * src[i] + 0.5 * nb.iter().map(|&j| src[j as usize]).sum::<f64>() / nb.len() as f64;
        });
        std::mem::swap(f, scratch);
    }
}

/// Where a cell's air or water was one time step ago: the mesh triangle
/// and interpolation weights at the upstream point. Winds and currents are
/// fixed within a climate update, so this is traced once and reused by
/// every iteration (the main cost of semi-Lagrangian advection).
type Stencil = ([u32; 3], [f64; 3]);

fn upstream_stencil(mesh: &Mesh, east: &[V3], north: &[V3], vel: &[[f64; 2]], dt: f64, radius_m: f64) -> Vec<Stencil> {
    (0..mesh.len())
        .into_par_iter()
        .map(|i| {
            let v3 = [0, 1, 2].map(|k| east[i][k] * vel[i][0] + north[i][k] * vel[i][1]);
            let upstream = normalize(sub(mesh.pos[i], scale(v3, dt / radius_m)));
            let (v, loc) = mesh.locate(upstream, i as u32);
            loc.unwrap_or(([v; 3], [1.0, 0.0, 0.0]))
        })
        .collect()
}

#[inline]
fn sample(s: &Stencil, f: &[f64]) -> f64 {
    s.1[0] * f[s.0[0] as usize] + s.1[1] * f[s.0[1] as usize] + s.1[2] * f[s.0[2] as usize]
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Climate {
    /// Annual-mean surface air temperature, °C.
    pub temperature_c: Vec<f64>,
    /// Annual precipitation, m/yr.
    pub precip_m_yr: Vec<f64>,
    /// Annual runoff (P − ET), m/yr. Zero over the ocean.
    pub runoff_m_yr: Vec<f64>,
    /// Column water vapour, kg/m².
    pub moisture: Vec<f64>,
    /// Prevailing surface wind [east, north], m/s, after terrain effects.
    pub wind: Vec<[f64; 2]>,
    /// Wind component up the terrain slope, m/s (negative = descending lee).
    pub upslope_m_s: Vec<f64>,
    /// Fraction of the wind blocked by terrain, 0–1.
    pub blocking: Vec<f64>,
    /// Zonal-mean temperature on bands in sin(latitude).
    pub band_temp_c: Vec<f64>,
    pub itcz_deg: f64,
    pub global_mean_c: f64,
    // Geometry of the climate mesh: rebuilt on load (`restore_geometry`).
    #[serde(skip)]
    east: Vec<V3>,
    #[serde(skip)]
    north: Vec<V3>,
    #[serde(skip)]
    pub(crate) lat_deg: Vec<f64>,
    /// Surface gradient [east, north] (m/m) and local relief (m).
    grad: Vec<[f64; 2]>,
    relief_m: Vec<f64>,
    circulation: Vec<f64>,
    land_evap: Vec<f64>,
    scratch_w: Vec<f64>,
    scratch_p: Vec<f64>,
    /// Vegetation cover, 0–1, set by water and warmth. Darkens land, raises
    /// evapotranspiration, and holds down dust.
    pub vegetation: Vec<f64>,
    /// Ocean surface current [east, north], m/s.
    pub current: Vec<[f64; 2]>,
    /// Sea-surface temperature, °C (ocean cells).
    pub sst: Vec<f64>,
    /// SST minus the zonal energy-balance temperature, K (ocean cells).
    pub sst_anomaly: Vec<f64>,
    /// Coastal upwelling cooling, K (cold, nutrient-rich water brought up).
    pub upwelling_k: Vec<f64>,
    /// Dust lifted from the surface and laid down, m/yr of sediment.
    pub dust_source_m_yr: Vec<f64>,
    pub dust_deposition_m_yr: Vec<f64>,
    dust_load: Vec<f64>,
    /// Impact dust in the air column, g/m² (set by the world each update).
    pub impact_dust_g_m2: f64,
    /// Total dust in the air column last update, g/m².
    pub dust_column_g_m2: f64,
    /// Surface air density last update, kg/m³.
    pub air_density_kg_m3: f64,
    /// Geostrophic gyre velocity [east, north], m/s (part of `current`).
    pub gyre_current: Vec<[f64; 2]>,
    gyres: Option<GyreSolver>,
    /// Climate updates so far (for `gyre_every`).
    updates: u64,
    wind_stencil: Vec<Stencil>,
    /// Time spent per phase: energy balance, terrain, circulation, gyres,
    /// ocean, moisture, vegetation + dust (+ one spare), accumulated.
    #[serde(skip)]
    pub timings: [std::time::Duration; 8],
    /// Life's share of potential vegetation per cell, 0–1 (empty = full
    /// cover, as if plants were everywhere they could grow).
    pub life_cover: Vec<f64>,
    /// Albedo change from pigmented life per cell.
    pub life_albedo: Vec<f64>,
}

impl Climate {
    /// Tangent frames and latitudes of the climate mesh: pure geometry.
    fn geometry(mesh: &Mesh) -> (Vec<V3>, Vec<V3>, Vec<f64>) {
        let (east, north): (Vec<V3>, Vec<V3>) = mesh.pos.iter().map(|&p| crate::mesh::tangent_frame(p)).unzip();
        let lat_deg = mesh.pos.iter().map(|p| p[2].clamp(-1.0, 1.0).asin_d().to_degrees()).collect();
        (east, north, lat_deg)
    }

    /// Rebuild the geometry a snapshot leaves out.
    pub(crate) fn restore_geometry(&mut self, mesh: &Mesh) {
        (self.east, self.north, self.lat_deg) = Self::geometry(mesh);
    }

    pub fn new(mesh: &Mesh) -> Self {
        let n = mesh.len();
        let (east, north, lat_deg) = Self::geometry(mesh);
        Climate {
            temperature_c: vec![15.0; n],
            precip_m_yr: vec![1.0; n],
            runoff_m_yr: vec![0.0; n],
            moisture: vec![15.0; n],
            wind: vec![[0.0; 2]; n],
            upslope_m_s: vec![0.0; n],
            blocking: vec![0.0; n],
            band_temp_c: Vec::new(),
            itcz_deg: 0.0,
            global_mean_c: 15.0,
            lat_deg,
            east,
            north,
            grad: vec![[0.0; 2]; n],
            relief_m: vec![0.0; n],
            circulation: vec![1.0; n],
            land_evap: vec![0.0; n],
            scratch_w: vec![0.0; n],
            scratch_p: vec![0.0; n],
            vegetation: vec![0.5; n],
            current: vec![[0.0; 2]; n],
            sst: Vec::new(),
            sst_anomaly: vec![0.0; n],
            upwelling_k: vec![0.0; n],
            dust_source_m_yr: vec![0.0; n],
            dust_deposition_m_yr: vec![0.0; n],
            dust_load: vec![0.0; n],
            impact_dust_g_m2: 0.0,
            dust_column_g_m2: 0.0,
            air_density_kg_m3: 1.2,
            gyre_current: vec![[0.0; 2]; n],
            gyres: None,
            updates: 0,
            wind_stencil: Vec::new(),
            timings: Default::default(),
            life_cover: Vec::new(),
            life_albedo: Vec::new(),
        }
    }

    /// Bring the climate into balance with the current terrain. `basin_depth`
    /// (closed-depression depth per cell, m) lets dust settle into basins.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        p: &ClimateParams,
        mesh: &Mesh,
        h: &[f64],
        sea: f64,
        radius_m: f64,
        iterations: usize,
        basin_depth: Option<&[f64]>,
    ) {
        let mut clock = std::time::Instant::now();
        let mut lap = |k: usize, t: &mut [std::time::Duration; 8]| {
            let now = std::time::Instant::now();
            t[k] += now - clock;
            clock = now;
        };
        let mut t = self.timings;
        self.energy_balance(p, mesh, h, sea);
        self.air_density_kg_m3 = p.air_density(self.global_mean_c);
        lap(0, &mut t);
        self.terrain(mesh, h, sea, radius_m);
        lap(1, &mut t);
        self.circulation(p, mesh, h, sea);
        self.wind_stencil = upstream_stencil(mesh, &self.east, &self.north, &self.wind, p.step_hours * 3600.0, radius_m);
        lap(2, &mut t);
        let scale_iters = |k: usize| (iterations * k / p.iterations_per_step.max(1)).max(1);
        // Currents move slowly: optionally solve them every few updates.
        if self.updates % p.gyre_every.max(1) as u64 == 0 || self.gyre_current.len() != mesh.len() {
            self.gyres_step(p, mesh, h, sea, radius_m, scale_iters(p.gyre_iterations));
        }
        self.updates += 1;
        lap(3, &mut t);
        self.ocean(p, mesh, h, sea, radius_m, scale_iters(p.ocean_iterations));
        lap(4, &mut t);
        self.moisture(p, mesh, h, sea, radius_m, iterations);
        lap(5, &mut t);
        self.update_vegetation(p, h, sea);
        self.dust(p, mesh, h, sea, radius_m, basin_depth, iterations);
        lap(6, &mut t);
        self.timings = t;
    }

    /// Solve the wind-driven gyres on the coarse grid (built on first use).
    fn gyres_step(&mut self, p: &ClimateParams, mesh: &Mesh, h: &[f64], sea: f64, radius_m: f64, iterations: usize) {
        let level = p.gyre_level.min(mesh.level);
        if self.gyres.as_ref().is_none_or(|g| g.level != level) {
            self.gyres = Some(GyreSolver::new(level, mesh, radius_m));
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
        self.gyre_current = solver.solve(mesh, h, sea, &self.wind, &self.east, &self.north, &gp, iterations);
    }

    /// Potential vegetation from water (precipitation) and warmth.
    fn update_vegetation(&mut self, p: &ClimateParams, h: &[f64], sea: f64) {
        let (precip, temp, cover) = (&self.precip_m_yr, &self.temperature_c, &self.life_cover);
        self.vegetation.par_iter_mut().enumerate().for_each(|(i, v)| {
            *v = if h[i] <= sea || temp[i] < p.ice_temp_c {
                0.0
            } else {
                let water = 1.0 - (-precip[i] / p.vegetation_precip_scale_m_yr.max(1e-6)).exp_d();
                let warmth = ((temp[i] - p.vegetation_min_temp_c) / p.vegetation_temp_range_k.max(1e-6)).clamp(0.0, 1.0);
                water * warmth * cover.get(i).copied().unwrap_or(1.0)
            };
        });
    }

    /// Wind-driven surface currents, sea-surface temperature with coastal
    /// upwelling, and the maritime influence of SST on nearby land.
    fn ocean(&mut self, p: &ClimateParams, mesh: &Mesh, h: &[f64], sea: f64, radius_m: f64, iterations: usize) {
        let n = mesh.len();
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
                for &j in mesh.neighbors(i) {
                    if h[j as usize] > sea {
                        let d = sub(mesh.pos[i], mesh.pos[j as usize]);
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
                    for &j in mesh.neighbors(i) {
                        let j = j as usize;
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
        let stencil: Vec<Stencil> = upstream_stencil(mesh, east, north, &cur, dt, radius_m)
            .into_par_iter()
            .map(|(t, mut w)| {
                for k in 0..3 {
                    if h[t[k] as usize] > sea {
                        w[k] = 0.0;
                    }
                }
                let s = w[0] + w[1] + w[2];
                if s > 1e-9 { (t, w.map(|x| x / s)) } else { (t, [0.0; 3]) }
            })
            .collect();
        // Each iteration reads the last one's SST and writes a second buffer
        // (reused across iterations).
        let mut next = vec![0.0; n];
        for _ in 0..iterations {
            let src = &self.sst;
            next.par_iter_mut().enumerate().for_each(|(i, o)| {
                let s = &stencil[i];
                *o = if h[i] > sea || s.1 == [0.0; 3] { teq[i] } else { teq[i] + (sample(s, src) - teq[i]) * keep };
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
        smooth(mesh, &mut spread, p.maritime_passes, &mut self.scratch_w);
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
    fn dust(
        &mut self,
        p: &ClimateParams,
        mesh: &Mesh,
        h: &[f64],
        sea: f64,
        radius_m: f64,
        basin_depth: Option<&[f64]>,
        iterations: usize,
    ) {
        let n = mesh.len();
        let (wind, veg, temp) = (&self.wind, &self.vegetation, &self.temperature_c);
        // Lifting needs a wind stress ρu² above threshold, so the threshold
        // speed scales as 1/√ρ: thin air needs far stronger winds (Mars).
        let reference_density = p.reference_pressure_bar.get() * 1e5 * M_AIR_EARTH / (R_GAS * 288.15);
        let threshold = p.dust_threshold_m_s * (reference_density / self.air_density_kg_m3.max(1e-9)).sqrt();
        self.dust_source_m_yr.par_iter_mut().enumerate().for_each(|(i, s)| {
            *s = if h[i] <= sea || temp[i] < p.ice_temp_c {
                0.0
            } else {
                let excess = (wind[i][0].hypot_d(wind[i][1]) - threshold).max(0.0);
                let bare = (1.0 - veg[i]).powf_d(p.vegetation_dust_exponent);
                p.dust_emission * excess.powi(3) * bare
            };
        });

        let dt = p.step_hours * 3600.0;
        let settle = 1.0 / (p.dust_settling_days * 86400.0).max(1.0);
        let trap = 1.0 / (p.dust_basin_trap_days * 86400.0).max(1.0);
        let relax = p.precip_relaxation.clamp(0.0, 1.0);
        let _ = (mesh, radius_m);
        for _ in 0..iterations {
            let (src, precip, source, stencil) =
                (&self.dust_load, &self.precip_m_yr, &self.dust_source_m_yr, &self.wind_stencil);
            let (load, dep): (Vec<f64>, Vec<f64>) = (0..n)
                .into_par_iter()
                .map(|i| {
                    let l = sample(&stencil[i], src) + source[i] / SECONDS_PER_YEAR * dt;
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

    fn energy_balance(&mut self, p: &ClimateParams, mesh: &Mesh, h: &[f64], sea: f64) {
        let n = mesh.len();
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
        let (veg, life_alb) = (&self.vegetation, &self.life_albedo);
        let albedo_area = |i: usize, t: f64| {
            let alb = if t < p.ice_temp_c {
                p.albedo_ice
            } else if h[i] > sea {
                let v = veg[i];
                p.albedo_land * (1.0 - v) + p.albedo_vegetation * v
            } else {
                p.albedo_ocean
            } + life_alb.get(i).copied().unwrap_or(0.0);
            alb.clamp(0.02, 0.95) * mesh.area[i]
        };
        let band: Vec<usize> = mesh.pos[..n].iter().map(|q| band_of(q[2])).collect();
        let mut wsum = vec![0.0; bands];
        for i in 0..n {
            wsum[band[i]] += mesh.area[i];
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
                let z = mesh.pos[i][2];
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

        let total: f64 = mesh.area.iter().sum();
        self.global_mean_c = (0..n).map(|i| self.temperature_c[i] * mesh.area[i]).sum::<f64>() / total;
        let jmax = (0..bands).max_by(|&i, &j| self.band_temp_c[i].total_cmp(&self.band_temp_c[j])).unwrap_or(bands / 2);
        self.itcz_deg = xc[jmax].asin_d().to_degrees().clamp(-p.itcz_max_offset_deg, p.itcz_max_offset_deg);
    }

    /// Least-squares surface gradient in the local east/north plane, and the
    /// RMS relief to neighbors.
    fn terrain(&mut self, mesh: &Mesh, h: &[f64], sea: f64, radius_m: f64) {
        let (east, north) = (&self.east, &self.north);
        self.grad.par_iter_mut().zip(self.relief_m.par_iter_mut()).enumerate().for_each(|(i, (g, rel))| {
            let si = h[i].max(sea);
            let (mut sxx, mut sxy, mut syy, mut sxh, mut syh, mut ss) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
            let nb = mesh.neighbors(i);
            for &j in nb {
                let d = sub(mesh.pos[j as usize], mesh.pos[i]);
                let (dx, dy) = (dot(d, east[i]) * radius_m, dot(d, north[i]) * radius_m);
                let dh = h[j as usize].max(sea) - si;
                sxx += dx * dx;
                sxy += dx * dy;
                syy += dy * dy;
                sxh += dx * dh;
                syh += dy * dh;
                ss += dh * dh;
            }
            let det = sxx * syy - sxy * sxy;
            *g = if det.abs() < 1e-12 {
                [0.0, 0.0]
            } else {
                [(syy * sxh - sxy * syh) / det, (sxx * syh - sxy * sxh) / det]
            };
            *rel = (ss / nb.len() as f64).sqrt();
        });
    }

    /// Prevailing winds and rain factor from the circulation cells, then the
    /// terrain's effect on the wind, then the upslope component.
    fn circulation(&mut self, p: &ClimateParams, mesh: &Mesh, h: &[f64], sea: f64) {
        let bounds = cell_boundaries(p);
        let ncell = bounds.len() - 1;
        // Coriolis turns equatorward surface flow westward (easterlies) and
        // poleward flow eastward (westerlies). Retrograde spin flips this.
        let spin = if p.rotation_hours < 0.0 { -1.0 } else { 1.0 };
        let itcz = self.itcz_deg;
        let (lat, grad, relief) = (&self.lat_deg, &self.grad, &self.relief_m);
        self.wind
            .par_iter_mut()
            .zip(self.circulation.par_iter_mut())
            .zip(self.blocking.par_iter_mut())
            .enumerate()
            .for_each(|(i, ((w, circ), blocked))| {
                let rel = lat[i] - itcz;
                let sgn = if rel >= 0.0 { 1.0 } else { -1.0 };
                let s = rel.abs().min(90.0);
                let k = (0..ncell).find(|&k| s < bounds[k + 1]).unwrap_or(ncell - 1);
                let (lo, hi) = (bounds[k], bounds[k + 1]);
                let t = ((s - lo) / (hi - lo)).clamp(0.0, 1.0);
                // Surface air flows toward the cell's rising boundary, which is
                // its even-numbered edge.
                let poleward = k % 2 == 1;
                let merid = (PI * t).sin_d() * p.meridional_m_s * if poleward { sgn } else { -sgn };
                let zonal = if k == 0 {
                    let onset = p.doldrums.clamp(0.0, 1.0).asin_d() / PI;
                    p.trade_wind_m_s * (PI * (onset + (1.0 - onset) * t)).sin_d()
                } else if poleward {
                    p.westerly_m_s * (PI * t).sin_d()
                } else {
                    p.polar_easterly_m_s * (PI * t).sin_d()
                };
                let (mut u, mut v) = (spin * if poleward { zonal } else { -zonal }, merid);

                // Terrain: flow that can't climb a range (Froude < 1) is turned
                // along it. Rough and land surfaces slow it.
                let height = (h[i] - sea).max(0.0);
                let g = grad[i];
                let gl = (g[0] * g[0] + g[1] * g[1]).sqrt();
                *blocked = 0.0;
                if height > 0.0 && gl > 1e-9 {
                    let speed = (u * u + v * v).sqrt();
                    let froude = speed / (p.static_stability_per_s * height);
                    let b = (1.0 - froude).clamp(0.0, 1.0);
                    let (nx, ny) = (g[0] / gl, g[1] / gl);
                    let into = u * nx + v * ny;
                    if into > 0.0 {
                        u -= b * into * nx;
                        v -= b * into * ny;
                    }
                    *blocked = b;
                }
                let land = if h[i] > sea { 1.0 } else { 0.0 };
                let drag = 1.0 / (1.0 + land * p.land_drag + p.roughness_drag_per_km * relief[i] / 1000.0);
                *w = [u * drag, v * drag];

                // Rising air is wet (ITCZ, polar fronts). Sinking air is dry
                // (subtropical highs, the poles).
                let mut c = p.rain_base - p.polar_dryness * gauss(s, 90.0, 15.0);
                for (j, &bj) in bounds.iter().enumerate().take(ncell) {
                    let width = (bounds[(j + 1).min(ncell)] - bounds[j.saturating_sub(1)]) / 2.0;
                    c += match j {
                        0 => p.rain_itcz * gauss(s, 0.0, p.rain_itcz_width_deg),
                        _ if j % 2 == 0 => p.rain_front * gauss(s, bj - 0.15 * width, 0.42 * width),
                        _ => -p.subsidence_dryness * gauss(s, bj, 0.27 * width),
                    };
                }
                *circ = c.max(p.rain_floor);
            });

        self.smooth_wind(mesh, p.wind_smoothing_passes);

        let (wind, grad) = (&self.wind, &self.grad);
        self.upslope_m_s
            .par_iter_mut()
            .enumerate()
            .for_each(|(i, up)| *up = wind[i][0] * grad[i][0] + wind[i][1] * grad[i][1]);
        smooth(mesh, &mut self.upslope_m_s, p.orographic_smoothing_passes, &mut self.scratch_w);
    }

    /// Average wind vectors with neighbors (in 3D, then back to east/north).
    fn smooth_wind(&mut self, mesh: &Mesh, passes: u32) {
        let (east, north) = (&self.east, &self.north);
        for _ in 0..passes {
            let to3 = |i: usize, w: [f64; 2]| [0, 1, 2].map(|k| east[i][k] * w[0] + north[i][k] * w[1]);
            let src = &self.wind;
            let next: Vec<[f64; 2]> = (0..mesh.len())
                .into_par_iter()
                .map(|i| {
                    let nb = mesh.neighbors(i);
                    let mut acc = to3(i, src[i]).map(|x| 0.5 * x);
                    for &j in nb {
                        let v = to3(j as usize, src[j as usize]);
                        for k in 0..3 {
                            acc[k] += 0.5 * v[k] / nb.len() as f64;
                        }
                    }
                    [dot(acc, east[i]), dot(acc, north[i])]
                })
                .collect();
            self.wind = next;
        }
    }

    fn moisture(&mut self, p: &ClimateParams, mesh: &Mesh, h: &[f64], sea: f64, radius_m: f64, iterations: usize) {
        let dt = p.step_hours * 3600.0;
        let tau_r = p.rain_timescale_days * 86400.0;
        let tau_e = p.evap_timescale_days * 86400.0;
        let tau_c = p.condensation_timescale_hours * 3600.0;

        let _ = (mesh, radius_m);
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
                    let w_adv = sample(&stencil[i], src);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insolation_matches_earth() {
        let eps = 23.44f64.to_radians();
        let eq = annual_insolation(1361.0, eps, 0.0);
        let pole = annual_insolation(1361.0, eps, PI / 2.0);
        assert!((410.0..425.0).contains(&eq), "equator {eq}");
        assert!((165.0..180.0).contains(&pole), "pole {pole}");
        // Global mean is S0/4 whatever the tilt.
        for tilt in [0.0f64, 23.44, 60.0, 90.0] {
            let n = 400;
            let mean: f64 = (0..n)
                .map(|k| {
                    let x = -1.0 + (k as f64 + 0.5) * 2.0 / n as f64;
                    annual_insolation(1361.0, tilt.to_radians(), x.asin_d())
                })
                .sum::<f64>()
                / n as f64;
            assert!((mean - 1361.0 / 4.0).abs() < 1.0, "tilt {tilt}: {mean}");
        }
        // High obliquity warms the poles more than the equator.
        assert!(annual_insolation(1361.0, 1.4, PI / 2.0) > annual_insolation(1361.0, 1.4, 0.0));
    }

    #[test]
    fn earthlike_temperatures_and_co2_warms() {
        let mesh = Mesh::icosphere(4);
        let h = vec![-1000.0; mesh.len()];
        let p = ClimateParams::default();
        let mut c = Climate::new(&mesh);
        c.update(&p, &mesh, &h, 0.0, 6.371e6, 30, None);
        let eq = c.band_temp_c[p.bands / 2];
        let pole = c.band_temp_c[p.bands - 1];
        assert!((20.0..35.0).contains(&eq), "equator {eq}");
        assert!((-40.0..-5.0).contains(&pole), "pole {pole}");
        let base = c.global_mean_c;

        let warm = ClimateParams { co2_ubar: In::new(560.0), ..p };
        c.update(&warm, &mesh, &h, 0.0, 6.371e6, 30, None);
        assert!(c.global_mean_c > base + 1.0, "doubling CO2: {base} -> {}", c.global_mean_c);
    }

    #[test]
    fn rotation_sets_cells() {
        let at = |hours: f64| cell_boundaries(&ClimateParams { rotation_hours: hours, ..Default::default() });
        assert_eq!(at(24.0), vec![0.0, 30.0, 60.0, 90.0]);
        assert!(at(6.0).len() > 4, "fast spin: more cells");
        assert_eq!(at(24.0 * 20.0), vec![0.0, 90.0], "slow spin: one cell");
    }

    #[test]
    fn subtropics_drier_than_itcz() {
        let mesh = Mesh::icosphere(5);
        let h = vec![-1000.0; mesh.len()];
        let mut c = Climate::new(&mesh);
        c.update(&ClimateParams::default(), &mesh, &h, 0.0, 6.371e6, 160, None);
        let mean_in = |lo: f64, hi: f64| {
            let v: Vec<f64> = (0..mesh.len()).filter(|&i| (lo..hi).contains(&c.lat_deg[i].abs())).map(|i| c.precip_m_yr[i]).collect();
            v.iter().sum::<f64>() / v.len() as f64
        };
        let (itcz, subtropics) = (mean_in(0.0, 5.0), mean_in(22.0, 30.0));
        assert!(itcz > 1.5 * subtropics, "itcz {itcz} subtropics {subtropics}");
    }

    #[test]
    fn high_ridge_blocks_and_deflects_wind() {
        // A tall north–south ridge in the westerlies should block the eastward
        // flow on its windward flank and turn it along the ridge.
        let mesh = Mesh::icosphere(5);
        let h: Vec<f64> = mesh
            .pos
            .iter()
            .map(|p| {
                let (lon, lat) = crate::mesh::to_lon_lat(*p);
                if (lat.to_degrees() - 45.0).abs() < 15.0 { 4000.0 * gauss(lon.to_degrees(), 0.0, 4.0) - 10.0 } else { -1000.0 }
            })
            .collect();
        // Total upslope flow on the windward flank, with and without blocking.
        let climb = |stability: f64| {
            let p = ClimateParams {
                wind_smoothing_passes: 0,
                orographic_smoothing_passes: 0,
                static_stability_per_s: stability,
                ..Default::default()
            };
            let mut c = Climate::new(&mesh);
            c.update(&p, &mesh, &h, 0.0, 6.371e6, 1, None);
            let blocked = (0..mesh.len()).filter(|&i| c.blocking[i] > 0.5).count();
            let up: f64 = (0..mesh.len()).filter(|&i| h[i] > 1500.0).map(|i| c.upslope_m_s[i].max(0.0)).sum();
            (blocked, up)
        };
        let (blocked_stable, up_stable) = climb(0.02);
        let (blocked_weak, up_weak) = climb(0.001);
        assert!(blocked_stable > 0, "stable air should be blocked somewhere");
        assert!(blocked_weak * 5 < blocked_stable, "weakly stable air should mostly pass over: {blocked_weak} vs {blocked_stable}");
        assert!(up_stable < 0.7 * up_weak, "blocking should cut upslope flow: {up_stable} vs {up_weak}");
    }
}
