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
use crate::gyre::GyreSolver;
use crate::geom::V3;
use sim_space::Space;
use crate::units::{Bar, In, Microbar};

pub use crate::units::SECONDS_PER_YEAR;
pub use radiation::{annual_insolation, ozone_shield, solar_luminosity_factor, surface_uv_factor};
pub use wind::cell_boundaries;

pub mod grid;
mod moisture;
mod radiation;
pub mod seasons;
mod wind;

#[cfg(test)]
mod tests;

use wind::upstream_stencil;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ClimateParams {
    // --- Planet and orbit ---
    pub solar_constant: f64,
    /// Planet/star age at simulation time `t = 0`, years. Defaults to modern
    /// Earth (`4.56e9`) so existing tests see `1.0 × solar_constant`; set to
    /// `0.0` (or an early-Earth age) to enable Gough (1981) brightening.
    #[serde(default = "default_star_age_yr")]
    pub star_age_start_yr: f64,
    /// Reference age at which luminosity equals `solar_constant`, years.
    #[serde(default = "default_star_age_yr")]
    pub star_age_modern_yr: f64,
    /// Gough (1981) faint-young-Sun dimming coefficient `k` in
    /// `L(t)/L_0 = 1 / (1 + k * (1 - t / t_modern))`.
    #[serde(default = "default_faint_young_sun_k")]
    pub faint_young_sun_k: f64,
    /// Atmospheric O₂ partial pressure at half ozone shield (`0.5`), bar.
    #[serde(default = "default_ozone_o2_half_bar")]
    pub ozone_o2_half_bar: In<Bar>,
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
    /// Weight blending bare land planetary albedo toward exposed rock albedo (0 = off).
    #[serde(default = "default_rock_albedo_weight")]
    pub rock_albedo_weight: f64,
    /// Effective heat capacity of land and the air above it for the
    /// seasonal cycle, m of water (`climate::seasons`).
    pub land_seasonal_depth_m: f64,
    /// Distance inland over which the sea's small seasonal swing gives way
    /// to the land's (e-folding), km.
    pub continentality_km: f64,
    /// Relative humidity above which clouds start to form (Sundqvist's
    /// critical humidity): the derived `core:cloud_fraction` is
    /// `1 − √((1 − RH) / (1 − RH_c))` above it, 0 below.
    pub cloud_critical_humidity: f64,
    /// Seasonal shift of the ITCZ and the circulation cells poleward in
    /// summer, per degree of obliquity.
    pub season_shift_per_obliquity: f64,
    /// Dust emission scales with (1 − cover)^this.
    pub vegetation_dust_exponent: f64,

    // --- Ocean ---
    /// Heat capacity of the ocean's mixed layer for the seasonal cycle, m
    /// of water.
    pub ocean_mixed_layer_m: f64,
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
    /// Level of the coarse gyre view of the world's space (gyres are
    /// basin-scale; level 5 = 6144 nodes).
    pub gyre_level: u32,
    /// Gyre solver iterations per climate update (scaled up for spin-up).
    pub gyre_iterations: usize,
    pub gyre_relaxation: f64,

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

fn default_rock_albedo_weight() -> f64 {
    0.35
}

fn default_star_age_yr() -> f64 {
    4.56e9
}

fn default_faint_young_sun_k() -> f64 {
    0.4
}

fn default_ozone_o2_half_bar() -> In<Bar> {
    In::new(0.001)
}

impl Default for ClimateParams {
    fn default() -> Self {
        ClimateParams {
            solar_constant: 1361.0,
            star_age_start_yr: 4.56e9,
            star_age_modern_yr: 4.56e9,
            faint_young_sun_k: 0.4,
            ozone_o2_half_bar: In::new(0.001),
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
            rock_albedo_weight: 0.35,
            vegetation_dust_exponent: 2.0,
            land_seasonal_depth_m: 6.0,
            continentality_km: 500.0,
            cloud_critical_humidity: 0.8,
            season_shift_per_obliquity: 0.3,

            ocean_mixed_layer_m: 50.0,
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
    // Geometry of the climate space: rebuilt on load (`restore_geometry`).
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
    /// Solar luminosity factor `L(t) / L_0` last update (Gough 1981).
    #[serde(default = "default_solar_factor")]
    pub solar_factor: f64,
    /// Global ozone UV shield (`0..=1`) derived from atmospheric O₂.
    #[serde(default)]
    pub ozone_shield: f64,
    /// Surface biologically effective UV flux relative to modern Earth (~1.0).
    #[serde(default = "default_solar_factor")]
    pub surface_uv_factor: f64,
    /// Geostrophic gyre velocity [east, north], m/s (part of `current`).
    pub gyre_current: Vec<[f64; 2]>,
    /// Per-tick tendency for `gyre_current` when gyres are spread over ticks.
    #[serde(default)]
    gyre_rate: Vec<[f64; 2]>,
    /// Remaining ticks to apply `gyre_rate`.
    #[serde(default)]
    gyre_ease_left: u32,
    gyres: Option<GyreSolver>,
    /// Climate updates so far (for `gyre_every`).
    updates: u64,
    /// Upstream stencils of the current wind: rebuilt by every update
    /// before use, so not saved.
    #[serde(skip)]
    wind_stencil: sim_space::Stencils,
    /// Time spent per phase: energy balance, terrain, circulation, gyres,
    /// ocean, moisture, vegetation + dust (+ one spare), accumulated.
    #[serde(skip)]
    pub timings: [std::time::Duration; 8],
    /// Life's share of potential vegetation per cell, 0–1 (empty = full
    /// cover, as if plants were everywhere they could grow).
    pub life_cover: Vec<f64>,
    /// Albedo change from pigmented life per cell.
    pub life_albedo: Vec<f64>,
    /// Bare-land planetary albedo per climate node from exposed rock columns (0e E2).
    #[serde(default)]
    pub rock_albedo: Vec<f64>,
    /// Glaciated share of each node's land (0–1), from the world's
    /// cryosphere. Empty: ice by the temperature rule (`ice_temp_c`)
    /// everywhere, as before the cryosphere ran. Sea ice is always the
    /// temperature rule.
    pub ice_share: Vec<f64>,
}

fn default_solar_factor() -> f64 {
    1.0
}

/// Ice cover of node `i` at temperature `t`, 0–1: the glaciated share
/// (`Climate::ice_share`) on land, sea ice by temperature at sea; the
/// temperature rule everywhere when no glacier cover is set.
#[inline]
pub(super) fn ice_at(ice_share: &[f64], p: &ClimateParams, i: usize, land: bool, t: f64) -> f64 {
    match ice_share.get(i) {
        Some(&s) if land => s,
        _ => {
            if t < p.ice_temp_c {
                1.0
            } else {
                0.0
            }
        }
    }
}

impl Climate {
    /// Tangent frames and latitudes of the climate space: pure geometry.
    fn geometry(space: &Space) -> (Vec<V3>, Vec<V3>, Vec<f64>) {
        let (east, north): (Vec<V3>, Vec<V3>) = space.samples().iter().map(|&p| crate::geom::tangent_frame(p)).unzip();
        let lat_deg = space.samples().iter().map(|p| p[2].clamp(-1.0, 1.0).asin_d().to_degrees()).collect();
        (east, north, lat_deg)
    }

    /// Rebuild the geometry a snapshot leaves out.
    pub(crate) fn restore_geometry(&mut self, space: &Space) {
        (self.east, self.north, self.lat_deg) = Self::geometry(space);
    }

    pub fn new(space: &Space) -> Self {
        let n = space.len();
        let (east, north, lat_deg) = Self::geometry(space);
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
            solar_factor: 1.0,
            ozone_shield: 0.0,
            surface_uv_factor: 1.0,
            gyre_current: vec![[0.0; 2]; n],
            gyre_rate: Vec::new(),
            gyre_ease_left: 0,
            gyres: None,
            updates: 0,
            wind_stencil: Default::default(),
            timings: Default::default(),
            life_cover: Vec::new(),
            life_albedo: Vec::new(),
            rock_albedo: Vec::new(),
            ice_share: Vec::new(),
        }
    }

    /// Bring the climate into balance with the current terrain. `basin_depth`
    /// (closed-depression depth per cell, m) lets dust settle into basins.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        p: &ClimateParams,
        space: &Space,
        h: &[f64],
        sea: f64,
        radius_m: f64,
        iterations: usize,
        gyres: bool,
        basin_depth: Option<&[f64]>,
    ) {
        let mut clock = std::time::Instant::now();
        let mut lap = |k: usize, t: &mut [std::time::Duration; 8]| {
            let now = std::time::Instant::now();
            t[k] += now - clock;
            clock = now;
        };
        let mut t = self.timings;
        self.ozone_shield = p.ozone_shield();
        self.surface_uv_factor = p.surface_uv_factor(self.solar_factor);
        self.energy_balance(p, space, h, sea);
        self.air_density_kg_m3 = p.air_density(self.global_mean_c);
        lap(0, &mut t);
        self.terrain(space, h, sea, radius_m);
        lap(1, &mut t);
        self.circulation(p, space, h, sea);
        self.wind_stencil = upstream_stencil(space, &self.east, &self.north, &self.wind, p.step_hours * 3600.0, radius_m);
        lap(2, &mut t);
        let scale_iters = |k: usize| (iterations * k / p.iterations_per_step.max(1)).max(1);
        // Currents move slowly: solved when the schedule's `gyres` row is
        // due (and on the first update).
        if gyres || self.gyre_current.len() != space.len() {
            self.gyres_step(p, space, h, sea, radius_m, scale_iters(p.gyre_iterations));
        }
        self.updates += 1;
        lap(3, &mut t);
        self.ocean(p, space, h, sea, radius_m, scale_iters(p.ocean_iterations));
        lap(4, &mut t);
        self.moisture(p, space, h, sea, radius_m, iterations);
        lap(5, &mut t);
        self.update_vegetation(p, h, sea);
        self.dust(p, space, h, sea, radius_m, basin_depth, iterations);
        lap(6, &mut t);
        self.timings = t;
    }

    /// First half of a spread climate cycle: radiation, terrain, winds, and
    /// ocean SST/currents (0d plan §3.4).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn update_phase_a(&mut self, p: &ClimateParams, space: &Space, h: &[f64], sea: f64, radius_m: f64) {
        let mut clock = std::time::Instant::now();
        let mut lap = |k: usize, t: &mut [std::time::Duration; 8]| {
            let now = std::time::Instant::now();
            t[k] += now - clock;
            clock = now;
        };
        let mut t = self.timings;
        self.ozone_shield = p.ozone_shield();
        self.surface_uv_factor = p.surface_uv_factor(self.solar_factor);
        self.energy_balance(p, space, h, sea);
        self.air_density_kg_m3 = p.air_density(self.global_mean_c);
        lap(0, &mut t);
        self.terrain(space, h, sea, radius_m);
        lap(1, &mut t);
        self.circulation(p, space, h, sea);
        self.wind_stencil = upstream_stencil(space, &self.east, &self.north, &self.wind, p.step_hours * 3600.0, radius_m);
        lap(2, &mut t);
        self.ocean(p, space, h, sea, radius_m, p.ocean_iterations.max(1));
        lap(4, &mut t);
        self.timings = t;
    }

    /// Moisture + dust + vegetation half (or slice) of a spread climate cycle.
    /// Rebuilds `wind_stencil` if missing (e.g. after a snapshot load mid-cycle).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn update_phase_b(
        &mut self,
        p: &ClimateParams,
        space: &Space,
        h: &[f64],
        sea: f64,
        radius_m: f64,
        iterations: usize,
        basin_depth: Option<&[f64]>,
        finish: bool,
    ) {
        let mut clock = std::time::Instant::now();
        let mut lap = |k: usize, t: &mut [std::time::Duration; 8]| {
            let now = std::time::Instant::now();
            t[k] += now - clock;
            clock = now;
        };
        let mut t = self.timings;
        if self.wind_stencil.len() != space.len() {
            self.wind_stencil = upstream_stencil(space, &self.east, &self.north, &self.wind, p.step_hours * 3600.0, radius_m);
        }
        self.moisture(p, space, h, sea, radius_m, iterations);
        lap(5, &mut t);
        if finish {
            self.update_vegetation(p, h, sea);
            self.dust(p, space, h, sea, radius_m, basin_depth, p.iterations_per_step.max(1));
            self.updates += 1;
            lap(6, &mut t);
        }
        self.timings = t;
    }
}
