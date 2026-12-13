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

use rayon::prelude::*;

use crate::dmath::DetMath;
use crate::evolution::{EvolutionParams, LifeTotals};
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

/// Inputs to [`GeochemState::step_water`].
pub(crate) struct WaterInputs<'a> {
    pub elevation: &'a [f64],
    pub area_m2: &'a [f64],
    pub sea_level_m: f64,
    pub radius_m: f64,
    pub spread_area_sr: f64,
    pub subducted_area_sr: f64,
    pub plume_count: usize,
    pub global_mean_c: f64,
}

/// Inputs to [`GeochemState::step_carbon`].
pub(crate) struct CarbonInputs<'a> {
    pub elevation: &'a [f64],
    pub area_m2: &'a [f64],
    pub sea_level_m: f64,
    /// Ice cover per cell, 0–1 (`World::ice_cover`): no weathering under ice.
    pub ice_cover: &'a [f64],
    pub temperature_c: &'a [f64],
    pub runoff_m_yr: &'a [f64],
    pub vegetation: &'a [f64],
    pub life_rock: &'a [f64],
    pub life_owner: &'a [u32],
    pub life_totals: LifeTotals,
    pub evolution: &'a EvolutionParams,
}

impl GeochemState {
    /// Deep water cycle and escape, once per plate step; also tracks the
    /// tectonic activity that drives volcanic outgassing.
    pub(crate) fn step_water(&mut self, g: &GeochemParams, inp: WaterInputs<'_>, dt_yr: f64) {
        let sea = inp.sea_level_m;
        let r2 = inp.radius_m * inp.radius_m;
        let (mut volume, mut ocean_area, mut total_area) = (0.0, 0.0, 0.0);
        for (&h, &a) in inp.elevation.iter().zip(inp.area_m2) {
            total_area += a;
            if h < sea {
                volume += (sea - h) * a;
                ocean_area += a;
            }
        }
        let depth = if ocean_area > 0.0 { volume / ocean_area } else { 0.0 };
        self.plate_steps += 1;
        let calibrated = self.plate_steps > g.calibration_plate_steps;
        if calibrated && self.reference_ocean_depth_m.get() <= 0.0 {
            // The planet as it is now is the balanced reference.
            self.reference_ocean_depth_m = In::new(depth.max(1.0));
            self.activity_ref = self.activity;
            let regas = g.water_regas_m.get() * self.activity[1];
            self.regas_balance = if regas > 0.0 { g.water_degas_m.get() * self.activity[0] / regas } else { 1.0 };
        }
        if calibrated {
            let depth_ratio = depth / self.reference_ocean_depth_m.get();
            self.degassed_m3 += g.water_degas_m.get() * inp.spread_area_sr * r2 * g.outgassing;
            self.regassed_m3 += self.regas_balance
                * g.water_regas_m.get()
                * inp.subducted_area_sr
                * r2
                * depth_ratio.max(0.0).powf_d(g.regas_depth_exponent);
        }
        let t = inp.global_mean_c;
        self.escaped_m3 += g.escape_m_per_myr.get()
            * ((t - g.escape_reference_c.get()) / g.escape_efold_k.get().max(1e-6)).min(50.0).exp_d()
            * total_area
            * dt_yr
            / 1e6;

        let now = [inp.spread_area_sr, inp.subducted_area_sr, inp.plume_count as f64];
        for (act, cur) in self.activity.iter_mut().zip(now) {
            if *act == 0.0 {
                *act = cur;
            } else {
                *act += g.activity_smoothing * (cur - *act);
            }
        }
    }

    /// The slow carbon cycle as a stock and its fluxes: volcanic outgassing
    /// in, silicate weathering and burial out. Weathering depends on
    /// temperature, runoff, relief, plants and CO2, and temperature depends
    /// on CO2, so the stock settles where the flows balance without being
    /// told where that is (the silicate-weathering feedback).
    pub(crate) fn step_carbon(&mut self, g: &GeochemParams, inp: CarbonInputs<'_>, co2_ubar: &mut In<Microbar>, dt_yr: f64) {
        if inp.temperature_c.is_empty() {
            return;
        }
        let sea = inp.sea_level_m;
        let ep = inp.evolution;
        let coupling = ep.coupling.clamp(0.0, 1.0);
        // Plants (and rock-eating life) weather less as CO2 nears the level
        // they can't grow at: the drawdown slows itself instead of running
        // the planet into a snowball.
        let growth = |co2: In<Microbar>| {
            let x = (co2 - g.plant_co2_floor_ubar).get().max(0.0);
            x / (x + g.plant_co2_half_ubar.get().max(1e-9))
        };
        let starve = growth(*co2_ubar) / growth(In::new(280.0)).max(1e-9);
        let life_weathering = coupling * ep.rock_weathering * starve;
        let plant_weathering = g.weathering_vegetation * starve;
        // Shelled sea life buries carbonate: an extra sink.
        // ... and undecayed wood is buried as coal.
        let lt = inp.life_totals;
        let burial = 1.0
            + coupling * ep.shell_burial * (1.0 - (-4.0 * lt.shells).exp_d())
            + coupling * ep.wood_burial * (1.0 - (-4.0 * lt.coal).exp_d());
        // Per-cell terms in parallel, summed in a fixed order: a parallel
        // float sum depends on thread scheduling and breaks determinism.
        // Per cell: (silicate weathering, erosion). Erosion (runoff and
        // relief only) is what exposes reduced rock to oxygen.
        let per_cell: Vec<(f64, f64)> = (0..inp.elevation.len())
            .into_par_iter()
            .map(|i| {
                if !(inp.elevation[i] > sea && inp.ice_cover[i] < 1.0) {
                    return (0.0, 0.0);
                }
                let erosion = inp.area_m2[i]
                    * inp.runoff_m_yr[i].max(0.0).powf_d(g.weathering_runoff_exponent)
                    * (1.0 + g.weathering_relief_per_km.get() * (inp.elevation[i] - sea) / 1000.0);
                let silicate = erosion
                    * (inp.temperature_c[i] / g.weathering_temp_efold_k.get()).exp_d()
                    * (1.0 + plant_weathering * inp.vegetation[i])
                    * (1.0 + life_weathering * inp.life_rock[inp.life_owner[i] as usize]);
                (silicate, erosion)
            })
            .collect();
        let weathering: f64 = per_cell.iter().map(|x| x.0).sum();
        let planet_area: f64 = inp.area_m2.iter().sum();
        let erosion_index = per_cell.iter().map(|x| x.1).sum::<f64>() / planet_area.max(1e-9);
        if self.weathering_ref <= 0.0 {
            if weathering <= 0.0 {
                return;
            }
            self.weathering_ref = weathering;
            self.co2_ref = (*co2_ubar).max(In::new(1e-6));
        }
        let co2 = (*co2_ubar).max(In::new(1e-6));
        let w_now =
            (weathering / self.weathering_ref).max(1e-9) * (co2 / self.co2_ref).powf_d(g.weathering_co2_exponent) * burial;

        let ratio = |k: usize| if self.activity_ref[k] > 0.0 { self.activity[k] / self.activity_ref[k] } else { 1.0 };
        let weights = (g.ridge_weight + g.arc_weight + g.plume_weight).max(1e-9);
        let activity = (g.ridge_weight * ratio(0) + g.arc_weight * ratio(1) + g.plume_weight * ratio(2)) / weights;
        let outgassing = g.outgassing * activity;

        // Mass balance on the surface carbon stock (air and ocean, measured
        // as CO2 in the air): volcanoes add, weathering and burial remove,
        // each at the rate the planet supports right now.
        // µbar per yr.
        let flux = self.co2_ref.get() / (g.carbon_timescale_kyr.get() * 1e3).max(1.0);
        let sink_rate = flux * w_now / co2.get();
        *co2_ubar = (co2 + In::new(dt_yr * flux * outgassing)) / (1.0 + dt_yr * sink_rate);
        self.outgassing_now = outgassing;
        self.weathering_now = w_now;
        self.exposure_now = erosion_index / g.erosion_reference.max(1e-12);
    }
}
