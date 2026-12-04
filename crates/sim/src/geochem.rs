//! Long-term geochemical cycles and nutrients.
//!
//! - **Carbon (silicate-weathering thermostat).** Volcanoes outgas CO2 at
//!   ridges, arcs and plumes, in proportion to tectonic activity. Silicate
//!   weathering draws it down faster when it is warm, wet, mountainous and
//!   vegetated. Warming speeds weathering, which removes CO2 and cools: the
//!   planet's master stabilizer, on ~10⁵–10⁶ yr timescales.
//! - **Water (deep water cycle).** Ridges degas water from the mantle; ocean
//!   floor carries hydrated crust down at subduction zones. Deeper oceans
//!   hydrate the floor more, so regassing rises with ocean depth and sea
//!   level self-regulates. Hydrogen escape to space grows steeply with
//!   temperature, so a runaway greenhouse can lose its oceans.
//! - **Fertility.** A rough nutrient index on land (weathering, dust,
//!   volcanic ash and fresh sediment, minus leaching) and at sea (upwelling,
//!   dust, river mouths).

use crate::units::{Celsius, In, Kelvin, Kyr, M, MPerMyr, MPerYr, Microbar, PerKm};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct GeochemParams {
    // --- Carbon ---
    /// Volcanic CO2 outgassing relative to the starting planet.
    pub outgassing: f64,
    /// Shares of outgassing from ridges, arcs and plumes.
    pub ridge_weight: f64,
    pub arc_weight: f64,
    pub plume_weight: f64,
    /// Weathering rises e-fold per this many K of warming.
    pub weathering_temp_efold_k: In<Kelvin>,
    /// Weathering ∝ (CO2)^this (soil CO2, direct effect).
    pub weathering_co2_exponent: f64,
    /// Weathering ∝ runoff^this.
    pub weathering_runoff_exponent: f64,
    /// Extra weathering per km of elevation (fresh rock from erosion).
    pub weathering_relief_per_km: In<PerKm>,
    /// Extra weathering under full vegetation (roots, soil acids).
    pub weathering_vegetation: f64,
    /// Plants starve of CO2 as it falls toward their compensation point
    /// (µbar), so the weathering they add fades: growth ∝ (CO2 − floor) /
    /// (CO2 − floor + half), scaled to 1 at 280 µbar.
    pub plant_co2_floor_ubar: In<Microbar>,
    pub plant_co2_half_ubar: In<Microbar>,
    /// Turnover time of the surface carbon stock: sets how fast outgassing
    /// and weathering move CO2 (the stock changes by its reference size
    /// over this time when the flows are out of balance by 100 %).
    pub carbon_timescale_kyr: In<Kyr>,
    /// Erosion index of Earth today: Σ area × runoff^weathering_runoff_exponent
    /// × relief factor over ice-free land, per m² of planet surface. Oxygen's
    /// weathering sink is scaled by a planet's index over this.
    pub erosion_reference: f64,
    /// Smoothing of tectonic activity between plate steps (0–1 per step).
    pub activity_smoothing: f64,
    /// Plate steps to wait before measuring the reference activity: the
    /// starting planet is taken to be in carbon and water balance once its
    /// plates settle into a steady state.
    pub calibration_plate_steps: u32,

    // --- Water ---
    /// Water degassed per m² of new ocean floor, as a column, m.
    pub water_degas_m: In<M>,
    /// Water carried down per m² of subducted floor at the reference ocean depth, m.
    pub water_regas_m: In<M>,
    /// Regassing ∝ (mean ocean depth / starting depth)^this.
    pub regas_depth_exponent: f64,
    /// Hydrogen escape at the reference temperature, global layer m/Myr.
    pub escape_m_per_myr: In<MPerMyr>,
    pub escape_reference_c: In<Celsius>,
    /// Escape rises e-fold per this many K.
    pub escape_efold_k: In<Kelvin>,

    // --- Fertility ---
    pub fertility_weathering: f64,
    /// Temperature at which that weathering is at its base rate (it rises
    /// e-fold per `weathering_temp_efold_k` above it).
    pub fertility_weathering_reference_c: In<Celsius>,
    /// Per m/kyr of dust fall.
    pub fertility_dust: f64,
    /// Per m/kyr of fresh volcanic crust.
    pub fertility_ash: f64,
    /// Per m of recent sediment.
    pub fertility_sediment: f64,
    /// Leaching per m/yr of rain above `leaching_threshold_m_yr`.
    pub fertility_leaching: f64,
    pub leaching_threshold_m_yr: In<MPerYr>,
    /// Sea fertility per K of upwelling cooling.
    pub fertility_upwelling: f64,
    /// Sea fertility per (river discharge / mean cell runoff).
    pub fertility_river: f64,
    /// Vegetation on fully infertile ground, relative to fertile.
    pub vegetation_fertility_floor: f64,
}

impl Default for GeochemParams {
    fn default() -> Self {
        GeochemParams {
            outgassing: 1.0,
            ridge_weight: 0.5,
            arc_weight: 0.3,
            plume_weight: 0.2,
            weathering_temp_efold_k: In::new(13.0),
            weathering_co2_exponent: 0.3,
            weathering_runoff_exponent: 0.65,
            weathering_relief_per_km: In::new(0.5),
            weathering_vegetation: 1.0,
            plant_co2_floor_ubar: In::new(50.0),
            plant_co2_half_ubar: In::new(200.0),
            carbon_timescale_kyr: In::new(300.0),
            erosion_reference: EARTH_EROSION_INDEX,
            activity_smoothing: 0.2,
            calibration_plate_steps: 20,

            water_degas_m: In::new(330.0),
            water_regas_m: In::new(330.0),
            regas_depth_exponent: 1.0,
            escape_m_per_myr: In::new(0.001),
            escape_reference_c: In::new(15.0),
            escape_efold_k: In::new(5.0),

            fertility_weathering: 1.0,
            fertility_weathering_reference_c: In::new(15.0),
            fertility_dust: 5.0,
            fertility_ash: 5.0,
            fertility_sediment: 0.01,
            fertility_leaching: 0.5,
            leaching_threshold_m_yr: In::new(1.5),
            fertility_upwelling: 0.3,
            fertility_river: 0.002,
            vegetation_fertility_floor: 0.4,
        }
    }
}

/// Erosion index of Earth today (see `GeochemParams::erosion_reference`),
/// measured on the `earth-today` scenario after settling.
pub const EARTH_EROSION_INDEX: f64 = 0.088;

/// Running state of the cycles.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct GeochemState {
    /// Weathering index of the starting planet (0 = not yet measured).
    pub weathering_ref: f64,
    /// CO2 at calibration (0 = not yet measured).
    pub co2_ref: In<Microbar>,
    /// Smoothed tectonic activity: spreading, subduction, plume count.
    pub activity: [f64; 3],
    /// Their starting values (0 = not yet measured).
    pub activity_ref: [f64; 3],
    /// Mean ocean depth at the start, m.
    pub reference_ocean_depth_m: In<M>,
    /// Plate steps seen so far.
    pub plate_steps: u32,
    /// Regassing scale that balances degassing at the reference state.
    pub regas_balance: f64,
    /// Cumulative water budget, m³.
    pub degassed_m3: f64,
    pub regassed_m3: f64,
    pub escaped_m3: f64,
    /// Last values, relative to the start, for display.
    pub outgassing_now: f64,
    pub weathering_now: f64,
    /// Fresh rock exposed to the air by erosion (runoff and relief on
    /// ice-free land) per unit of planet area, relative to Earth today
    /// (`GeochemParams::erosion_reference`); 0 until first measured. Drives
    /// oxygen's weathering sink.
    pub exposure_now: f64,
}
