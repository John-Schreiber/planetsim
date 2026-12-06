//! Every tunable in the simulation, by name.
//!
//! Nothing in the physics is a hard-coded constant: each coefficient is a
//! knob with units, a valid range and a category. The rules layer (Luau)
//! reads and writes knobs by key, decides which are player actions and what
//! they cost, and the forecast shows their effects. Defaults are Earth values
//! where Earth has one.

use crate::units::edge::UnitTextError;
use crate::units::{KnobField, SiInfo, SimUnit, Times, unit_of};
use crate::world::Params;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    /// Orbit, spin, size, composition. The broadest levers.
    Planet,
    Atmosphere,
    /// Currents and sea-surface temperature.
    Ocean,
    Surface,
    Interior,
    /// Evolution and life's feedbacks on the planet.
    Life,
    /// Starting world, used only when a planet is created.
    Generation,
    /// Solver settings: accuracy versus speed, no physical meaning.
    Numerics,
}

#[derive(Clone, Copy, Debug)]
pub struct Knob {
    pub key: &'static str,
    /// The unit, as shown and as `units::edge::parse_unit` reads it.
    pub units: &'static str,
    /// The unit's dimension and SI factor from its `uom` type (see
    /// `crate::units`); `None` when it depends on another knob.
    pub si: fn() -> Option<SiInfo>,
    pub min: f64,
    pub max: f64,
    pub category: Category,
    pub doc: &'static str,
}

#[derive(Debug, PartialEq)]
pub enum KnobError {
    Unknown(String),
    OutOfRange { key: &'static str, value: f64, min: f64, max: f64 },
    /// A value given as text (`"400 µbar"`) that doesn't read as one in
    /// the knob's unit.
    Units { key: String, error: UnitTextError },
}

impl std::fmt::Display for KnobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KnobError::Unknown(k) => write!(f, "unknown knob {k:?}"),
            KnobError::OutOfRange { key, value, min, max } => write!(f, "knob {key} = {value} is outside [{min}, {max}]"),
            KnobError::Units { key, error } => write!(f, "knob {key}: {error}"),
        }
    }
}

impl std::error::Error for KnobError {}

// Each row's unit text names a unit type (`units::unit_of!`): a unit
// without a type doesn't compile, and a field typed `In<U>` must be given
// the unit text of that `U`.
macro_rules! knobs {
    ($( $key:literal : $($field:ident).+ , $units:tt, [$min:expr, $max:expr], $cat:ident, $doc:literal; )*) => {
        pub const KNOBS: &[Knob] = &[
            $( Knob { key: $key, units: $units, si: <unit_of!($units) as SimUnit>::si, min: $min, max: $max, category: Category::$cat, doc: $doc }, )*
        ];

        impl Params {
            /// Current value of a knob.
            pub fn knob(&self, key: &str) -> Option<f64> {
                match key {
                    $( $key => Some(KnobField::<unit_of!($units)>::knob_get(&self.$($field).+)), )*
                    _ => self.trait_knob(key),
                }
            }

            /// Set a knob, checking its range.
            pub fn set_knob(&mut self, key: &str, value: f64) -> Result<(), KnobError> {
                match key {
                    $( $key => {
                        if !($min..=$max).contains(&value) {
                            return Err(KnobError::OutOfRange { key: $key, value, min: $min, max: $max });
                        }
                        KnobField::<unit_of!($units)>::knob_set(&mut self.$($field).+, value);
                        Ok(())
                    } )*
                    _ => self.set_trait_knob(key, value),
                }
            }
        }
    };
}

knobs! {
    // ---------------------------------------------------------------- Planet
    "planet.radius": radius_m, "m", [1.0e6, 2.0e7], Planet, "Planet radius.";
    "planet.ocean_volume": ocean_volume_factor, "× start", [0.0, 10.0], Planet, "Ocean water relative to the start; sea level follows (comets add, loss to space removes).";
    "planet.impact_rate": impacts.rate_per_myr, "1/Myr", [0.0, 1.0e5], Planet, "Impacts per Myr of bodies at least the minimum size.";
    "planet.impact_min_size": impacts.min_diameter_km, "km", [0.1, 1000.0], Planet, "Smallest impactor counted.";
    "planet.impact_max_size": impacts.max_diameter_km, "km", [0.1, 3000.0], Planet, "Largest impactor.";
    "planet.impact_size_exponent": impacts.size_exponent, "", [0.1, 6.0], Planet, "Size-distribution slope b in N(>D) ∝ D^−b.";
    "planet.comet_fraction": impacts.comet_fraction, "", [0.0, 1.0], Planet, "Share of impactors that are water-rich comets.";
    "planet.comet_water": impacts.comet_water_fraction, "", [0.0, 1.0], Planet, "Water as a share of comet mass.";
    "surface.crater_ratio": impacts.crater_ratio, "", [1.0, 50.0], Surface, "Crater diameter per impactor diameter.";
    "surface.crater_depth_coefficient": impacts.depth_coefficient_km, "km", [0.0, 5.0], Surface, "Pike law: crater depth = a · D^b (km).";
    "surface.crater_depth_exponent": impacts.depth_exponent, "", [0.0, 1.0], Surface, "Pike law exponent b.";
    "surface.comet_density": impacts.comet_density_kg_m3, "kg/m³", [100.0, 3000.0], Surface, "Bulk density of comets.";
    "planet.solar_constant": climate.solar_constant, "W/m²", [50.0, 5000.0], Planet, "Sunlight at the planet's distance.";
    "planet.obliquity": climate.obliquity_deg, "°", [0.0, 90.0], Planet, "Axial tilt; high tilt warms the poles.";
    "planet.rotation": climate.rotation_hours, "h", [-5000.0, 5000.0], Planet, "Day length; sets circulation cells. Negative = retrograde.";
    "planet.co2": climate.co2_ubar, "µbar", [0.0, 1.0e8], Planet, "CO2 partial pressure (= ppm at 1 bar); evolves with the carbon cycle.";
    "planet.n2": climate.n2_bar, "bar", [0.0, 100.0], Planet, "Nitrogen partial pressure.";
    "planet.o2": climate.o2_bar, "bar", [0.0, 100.0], Planet, "Oxygen partial pressure.";
    "planet.argon": climate.argon_bar, "bar", [0.0, 100.0], Planet, "Argon partial pressure.";
    "planet.ch4": climate.ch4_ubar, "µbar", [0.0, 1.0e6], Planet, "Methane partial pressure.";
    "atmosphere.ch4_forcing": climate.ch4_forcing_w_m2, "W/m²/√µbar", [0.0, 10.0], Atmosphere, "Methane greenhouse strength.";
    "atmosphere.ch4_reference": climate.ch4_reference_ubar, "µbar", [0.0, 1.0e6], Atmosphere, "Methane at which its forcing is zero.";
    "atmosphere.reference_pressure": climate.reference_pressure_bar, "bar", [0.001, 1000.0], Atmosphere, "Pressure at which greenhouse and transport knobs are given.";
    "atmosphere.pressure_greenhouse": climate.pressure_greenhouse_w_m2, "W/m²", [0.0, 100.0], Atmosphere, "Extra greenhouse per e-fold of pressure (line broadening).";
    "atmosphere.pressure_heat_transport": climate.pressure_heat_transport_exponent, "", [0.0, 3.0], Atmosphere, "Heat transport ∝ pressure^this.";
    "atmosphere.dust_albedo": climate.dust_albedo_per_g_m2, "1/(g/m²)", [0.0, 10.0], Atmosphere, "Albedo increase per g/m² of airborne dust.";
    "atmosphere.dust_density": climate.dust_density_kg_m3, "kg/m³", [500.0, 5000.0], Atmosphere, "Density of dust grains.";

    // ------------------------------------------------------------ Atmosphere
    "atmosphere.olr_a": climate.olr_a, "W/m²", [100.0, 300.0], Atmosphere, "Outgoing longwave at 0 °C.";
    "atmosphere.olr_b": climate.olr_b, "W/m²/K", [0.5, 5.0], Atmosphere, "Longwave increase per kelvin (climate feedback).";
    "atmosphere.co2_forcing": climate.co2_forcing_w_m2, "W/m²", [0.0, 20.0], Atmosphere, "Forcing per e-fold of CO2.";
    "atmosphere.co2_reference": climate.co2_reference_ubar, "µbar", [1.0, 1.0e5], Atmosphere, "CO2 at which OLR = A + B·T.";
    "atmosphere.heat_diffusion": climate.heat_diffusion, "W/m²/K", [0.0, 5.0], Atmosphere, "Poleward heat transport.";
    "atmosphere.albedo_ocean": climate.albedo_ocean, "", [0.0, 1.0], Atmosphere, "Planetary albedo over open ocean.";
    "atmosphere.albedo_land": climate.albedo_land, "", [0.0, 1.0], Atmosphere, "Planetary albedo over bare land.";
    "atmosphere.albedo_vegetation": climate.albedo_vegetation, "", [0.0, 1.0], Atmosphere, "Planetary albedo over fully vegetated land.";
    "atmosphere.albedo_ice": climate.albedo_ice, "", [0.0, 1.0], Atmosphere, "Planetary albedo over ice.";
    "atmosphere.ice_temperature": climate.ice_temp_c, "°C", [-40.0, 10.0], Atmosphere, "Annual mean below which ice persists.";
    "atmosphere.lapse_rate": climate.lapse_k_per_km, "K/km", [0.0, 15.0], Atmosphere, "Cooling with altitude.";
    "atmosphere.hadley_width": climate.hadley_width_ref_deg, "°", [5.0, 90.0], Atmosphere, "Hadley cell width for a 24 h day.";
    "atmosphere.hadley_rotation_exponent": climate.hadley_rotation_exponent, "", [0.0, 2.0], Atmosphere, "Hadley width ∝ day length^this.";
    "atmosphere.extratropical_cell_width": climate.extratropical_cell_ref_deg, "°", [5.0, 90.0], Atmosphere, "Ferrel/polar cell width for a 24 h day.";
    "atmosphere.itcz_max_offset": climate.itcz_max_offset_deg, "°", [0.0, 45.0], Atmosphere, "How far the ITCZ can follow the thermal equator.";
    "atmosphere.trade_wind": climate.trade_wind_m_s, "m/s", [0.0, 50.0], Atmosphere, "Peak trade-wind speed.";
    "atmosphere.westerly": climate.westerly_m_s, "m/s", [0.0, 50.0], Atmosphere, "Peak mid-latitude westerly speed.";
    "atmosphere.polar_easterly": climate.polar_easterly_m_s, "m/s", [0.0, 50.0], Atmosphere, "Peak polar easterly speed.";
    "atmosphere.meridional_wind": climate.meridional_m_s, "m/s", [0.0, 20.0], Atmosphere, "Peak north–south surface flow.";
    "atmosphere.doldrums": climate.doldrums, "", [0.0, 1.0], Atmosphere, "Trade-wind strength at the ITCZ, relative to peak.";
    "atmosphere.rain_base": climate.rain_base, "", [0.0, 5.0], Atmosphere, "Background rain-rate multiplier.";
    "atmosphere.rain_itcz": climate.rain_itcz, "", [0.0, 10.0], Atmosphere, "Extra rain where air rises at the ITCZ.";
    "atmosphere.rain_itcz_width": climate.rain_itcz_width_deg, "°", [1.0, 45.0], Atmosphere, "Width of the ITCZ rain belt.";
    "atmosphere.rain_front": climate.rain_front, "", [0.0, 5.0], Atmosphere, "Extra rain at polar fronts.";
    "atmosphere.subsidence_dryness": climate.subsidence_dryness, "", [0.0, 2.0], Atmosphere, "Rain suppression under subtropical highs.";
    "atmosphere.polar_dryness": climate.polar_dryness, "", [0.0, 2.0], Atmosphere, "Rain suppression at the poles.";
    "atmosphere.rain_floor": climate.rain_floor, "", [0.0, 1.0], Atmosphere, "Minimum rain-rate multiplier.";
    "atmosphere.static_stability": climate.static_stability_per_s, "1/s", [0.001, 0.05], Atmosphere, "Brunt–Väisälä frequency; higher = mountains block wind more.";
    "atmosphere.land_drag": climate.land_drag, "", [0.0, 5.0], Atmosphere, "Wind slowdown over land.";
    "atmosphere.roughness_drag": climate.roughness_drag_per_km, "1/km", [0.0, 10.0], Atmosphere, "Wind slowdown per km of local relief.";
    "atmosphere.rain_timescale": climate.rain_timescale_days, "days", [0.5, 60.0], Atmosphere, "Residence time of water vapour.";
    "atmosphere.evaporation_timescale": climate.evap_timescale_days, "days", [0.1, 60.0], Atmosphere, "Ocean evaporation relaxation time.";
    "atmosphere.condensation_timescale": climate.condensation_timescale_hours, "h", [0.1, 48.0], Atmosphere, "How fast supersaturated air rains out.";
    "atmosphere.ocean_humidity": climate.ocean_rel_humidity, "", [0.0, 1.0], Atmosphere, "Relative humidity over the ocean.";
    "atmosphere.saturation_reference": climate.saturation_ref_kg_m2, "kg/m²", [1.0, 200.0], Atmosphere, "Saturated column water at the reference temperature.";
    "atmosphere.saturation_reference_temperature": climate.saturation_ref_temp_c, "°C", [-50.0, 50.0], Atmosphere, "Reference temperature for saturation.";
    "atmosphere.clausius_clapeyron": climate.clausius_clapeyron_per_k, "1/K", [0.0, 0.2], Atmosphere, "Fractional rise of saturation per kelvin.";
    "atmosphere.orographic": climate.orographic, "s/m", [0.0, 50.0], Atmosphere, "Rain response to upslope wind.";
    "atmosphere.orographic_limit": climate.orographic_limit, "e-folds", [0.0, 10.0], Atmosphere, "Cap on the orographic rain multiplier.";

    // --------------------------------------------------------------- Surface
    "surface.pet_per_kelvin": climate.pet_per_k, "m/yr/K", [0.0, 1.0], Surface, "Potential evapotranspiration per kelvin.";
    "surface.pet_zero": climate.pet_zero_c, "°C", [-30.0, 30.0], Surface, "Temperature of zero potential evapotranspiration.";
    "surface.budyko_w": climate.budyko_w, "", [1.01, 10.0], Surface, "Budyko curve shape for bare ground (higher = more evaporation).";
    "surface.budyko_w_vegetated": climate.budyko_w_vegetated, "", [1.01, 10.0], Surface, "Budyko curve shape under full vegetation.";
    "surface.lake_evaporation": climate.lake_evaporation_factor, "", [0.0, 5.0], Surface, "Open-water evaporation relative to potential evapotranspiration.";
    "surface.vegetation_precip_scale": climate.vegetation_precip_scale_m_yr, "m/yr", [0.01, 10.0], Surface, "Rainfall scale over which vegetation cover saturates.";
    "surface.vegetation_min_temperature": climate.vegetation_min_temp_c, "°C", [-50.0, 40.0], Surface, "Temperature where plants start to grow.";
    "surface.vegetation_temperature_range": climate.vegetation_temp_range_k, "K", [0.1, 60.0], Surface, "Warming over which cover goes from none to full.";
    "surface.vegetation_dust_exponent": climate.vegetation_dust_exponent, "", [0.0, 10.0], Surface, "How strongly vegetation suppresses dust (emission ∝ bare^this).";
    "surface.dust_emission": climate.dust_emission, "(m/yr)/(m/s)³", [0.0, 1.0e-4], Surface, "Dust lifted per cube of wind speed above threshold, on bare ground.";
    "surface.dust_threshold": climate.dust_threshold_m_s, "m/s", [0.0, 30.0], Surface, "Wind speed needed to lift dust.";
    "atmosphere.dust_settling": climate.dust_settling_days, "days", [0.1, 100.0], Atmosphere, "Time for dust to fall out by gravity.";
    "atmosphere.dust_washout": climate.dust_washout, "(1/d)/(m/yr)", [0.0, 20.0], Atmosphere, "Rain washout of dust.";
    "atmosphere.dust_basin_trap": climate.dust_basin_trap_days, "days", [0.01, 100.0], Atmosphere, "Time for dust to drop out over a closed basin.";
    "atmosphere.dust_basin_min_depth": climate.dust_basin_min_depth_m, "m", [0.0, 1000.0], Atmosphere, "Depression depth that traps dust.";
    "ocean.ekman_turning": climate.ekman_turning_deg, "°", [0.0, 90.0], Ocean, "Coriolis turning of surface currents from the wind.";
    "ocean.current_wind_factor": climate.current_wind_factor, "", [0.0, 0.2], Ocean, "Surface current speed per unit wind speed.";
    "ocean.sst_relaxation": climate.sst_relaxation_days, "days", [1.0, 3650.0], Ocean, "How long sea water remembers where it came from.";
    "ocean.upwelling": climate.upwelling_k_per_m_s, "K/(m/s)", [0.0, 500.0], Ocean, "SST cooling per m/s of offshore Ekman transport.";
    "ocean.sst_rain_sensitivity": climate.sst_rain_sensitivity_per_k, "1/K", [0.0, 1.0], Ocean, "Rain change per K of SST anomaly (cold water = stable, dry air).";
    "ocean.maritime_influence": climate.maritime_influence, "", [0.0, 1.0], Ocean, "Share of nearby SST anomaly felt on coastal land.";
    "numerics.current_smoothing": climate.current_smoothing_passes, "", [0.0, 50.0], Numerics, "Ocean current smoothing passes.";
    "numerics.maritime_passes": climate.maritime_passes, "", [0.0, 50.0], Numerics, "How far inland SST influence spreads, in passes.";
    "numerics.ocean_step": climate.ocean_step_days, "days", [0.1, 365.0], Numerics, "Pseudo-time step of the SST solver.";
    "numerics.ocean_iterations": climate.ocean_iterations, "", [1.0, 500.0], Numerics, "SST iterations per climate update.";
    "ocean.boundary_current_width": climate.gyre_boundary_width_km, "km", [10.0, 5000.0], Ocean, "Width of western boundary currents (sets gyre friction).";
    "ocean.wind_layer_depth": climate.gyre_depth_m, "m", [10.0, 6000.0], Ocean, "Depth of the wind-driven layer.";
    "ocean.seawater_density": climate.seawater_density_kg_m3, "kg/m³", [500.0, 2000.0], Ocean, "Seawater density for wind-driven flow.";
    "atmosphere.wind_drag": climate.wind_drag_coefficient, "", [0.0, 0.01], Atmosphere, "Wind-stress drag coefficient on the sea.";
    "numerics.gyre_level": climate.gyre_level, "", [2.0, 8.0], Numerics, "Icosphere level of the coarse gyre grid.";
    "numerics.gyre_iterations": climate.gyre_iterations, "", [1.0, 10000.0], Numerics, "Gyre solver iterations per climate update.";
    "numerics.gyre_relaxation": climate.gyre_relaxation, "", [0.05, 1.0], Numerics, "Damping of gyre solver updates.";
    "numerics.gyre_every": climate.gyre_every, "", [1.0, 100.0], Numerics, "Solve the ocean gyres every this many climate updates.";
    "surface.erodibility": k_fluvial, "m^(1-3m)/yr", [0.0, 1.0e-2], Surface, "Stream-power K: how easily rivers cut rock.";
    "surface.discharge_exponent": m_exp, "", [0.1, 1.0], Surface, "Stream-power m.";
    "surface.hillslope_diffusivity": kappa_m2_per_yr, "m²/yr", [0.0, 1.0e4], Surface, "Soil creep at the reference grid spacing.";
    "surface.marine_diffusivity": marine_kappa_m2_per_yr, "m²/yr", [0.0, 1.0e4], Surface, "Sea-floor creep at the reference grid spacing.";
    "surface.min_erosive_runoff": min_erosive_runoff_m_yr, "m/yr", [0.0, 2.0], Surface, "Floor on runoff for erosion (flash floods, ice).";
    "surface.threshold_slope": threshold_slope, "m/m", [0.001, 2.0], Surface, "Landslide slope at the reference grid spacing.";
    "surface.deposition": deposition_g, "", [0.0, 100.0], Surface, "Sediment deposition coefficient G; 0 = bedrock rivers only.";
    "surface.alluvial_slope": alluvial_slope, "m/m", [0.0, 0.1], Surface, "Steepest slope rivers can build by deposition.";
    "surface.marine_fill_depth": marine_fill_depth_m, "m", [0.0, 1000.0], Surface, "Depth of delta tops and shelves.";
    "surface.marine_hops": marine_hops, "cells", [0.0, 100.0], Surface, "How far sediment travels seaward before reaching the deep ocean.";
    "surface.lake_trap": lake_trap, "", [0.0, 1.0], Surface, "Fraction of incoming sediment that lakes trap.";
    "surface.lake_min_depth": lake_min_depth_m, "m", [0.0, 1000.0], Surface, "Standing water shallower than this is a river flat, not a lake.";

    // -------------------------------------------------------------- Interior
    "interior.continental_density": tectonics.continental_density_kg_m3, "kg/m³", [1500.0, 4000.0], Interior, "Continental crust density.";
    "interior.oceanic_density": tectonics.oceanic_density_kg_m3, "kg/m³", [1500.0, 4000.0], Interior, "Oceanic crust density.";
    "interior.mantle_density": tectonics.mantle_density_kg_m3, "kg/m³", [2000.0, 6000.0], Interior, "Mantle density.";
    "interior.water_density": tectonics.water_density_kg_m3, "kg/m³", [500.0, 2000.0], Interior, "Ocean water density.";
    "interior.oceanic_thickness": tectonics.oceanic_thickness_m, "m", [500.0, 30000.0], Interior, "Thickness of new oceanic crust.";
    "interior.crustal_flow": tectonics.crustal_flow_per_myr, "1/Myr", [0.0, 10.0], Interior, "How fast over-thick crust flows sideways.";
    "interior.max_crust_thickness": tectonics.max_crust_thickness_m, "m", [10000.0, 200000.0], Interior, "Crust thicker than this flows sideways (plateau height).";
    "interior.flexure_passes": flexure_passes, "", [0.0, 50.0], Interior, "Width of the flexural response to surface loads (erosion, sediment), in smoothing passes; 0 = local.";
    "interior.flexural_memory": flexural_memory_myr, "Myr", [0.01, 1000.0], Interior, "Time for surface loads to relax from flexural to local compensation.";
    "interior.mantle_relaxation": mantle_relaxation_yr, "yr", [1.0, 1.0e7], Interior, "Time for isostatic rebound.";
    "interior.plate_count": tectonics.plate_count, "", [0.0, 200.0], Interior, "Plates at start (0 = no tectonics).";
    "interior.max_plates": tectonics.max_plates, "", [1.0, 1000.0], Interior, "Plates can multiply by rifting up to this many.";
    "interior.slab_pull": tectonics.slab_pull_cm_yr, "cm/yr", [0.0, 100.0], Interior, "Extra speed of a plate whose whole edge subducts.";
    "interior.delamination_thickness": tectonics.delamination_thickness_m, "m", [10000.0, 200000.0], Interior, "Continental crust thicker than this delaminates.";
    "interior.delamination_rate": tectonics.delamination_rate_per_myr, "1/Myr", [0.0, 10.0], Interior, "Share of the excess root lost per Myr.";
    "interior.mantle_vigor": tectonics.mantle_vigor, "× Earth", [0.0, 10.0], Interior, "Mantle convection vigor (internal heat): scales plate speeds and plumes.";
    "interior.mantle_heat_decay": tectonics.mantle_heat_decay_gyr, "Gyr", [0.0, 100.0], Interior, "Vigor decays e-fold over this time as radiogenic heat runs down (0 = never).";
    "interior.volcanic_outgassing": geochem.outgassing, "× start", [0.0, 100.0], Interior, "Volcanic CO2 outgassing relative to the starting planet.";
    "interior.outgassing_ridge_share": geochem.ridge_weight, "", [0.0, 1.0], Interior, "Share of outgassing from spreading ridges.";
    "interior.outgassing_arc_share": geochem.arc_weight, "", [0.0, 1.0], Interior, "Share of outgassing from subduction arcs.";
    "interior.outgassing_plume_share": geochem.plume_weight, "", [0.0, 1.0], Interior, "Share of outgassing from plumes.";
    "interior.water_degassing": geochem.water_degas_m, "m", [0.0, 10000.0], Interior, "Water released per m² of new ocean floor (column).";
    "interior.water_regassing": geochem.water_regas_m, "m", [0.0, 10000.0], Interior, "Water carried down per m² of subducted floor (column).";
    "interior.regassing_depth_exponent": geochem.regas_depth_exponent, "", [0.0, 5.0], Interior, "Regassing ∝ ocean depth^this (sea-level self-regulation).";
    "surface.weathering_temperature": geochem.weathering_temp_efold_k, "K", [1.0, 100.0], Surface, "Warming per e-fold of silicate weathering.";
    "surface.weathering_co2": geochem.weathering_co2_exponent, "", [0.0, 2.0], Surface, "Weathering ∝ CO2^this.";
    "surface.weathering_runoff": geochem.weathering_runoff_exponent, "", [0.0, 2.0], Surface, "Weathering ∝ runoff^this.";
    "surface.weathering_relief": geochem.weathering_relief_per_km, "1/km", [0.0, 10.0], Surface, "Extra weathering per km of elevation (fresh rock).";
    "surface.weathering_vegetation": geochem.weathering_vegetation, "", [0.0, 10.0], Surface, "Extra weathering under full vegetation (roots).";
    "surface.plant_co2_floor": geochem.plant_co2_floor_ubar, "µbar", [0.0, 400.0], Surface, "CO2 at which plants stop growing (compensation point); their weathering fades toward it.";
    "surface.plant_co2_half": geochem.plant_co2_half_ubar, "µbar", [1.0, 5000.0], Surface, "CO2 above the floor at which plant growth is half its maximum.";
    "atmosphere.carbon_timescale": geochem.carbon_timescale_kyr, "kyr", [1.0, 100000.0], Atmosphere, "Time for CO2 to approach weathering balance.";
    "atmosphere.escape": geochem.escape_m_per_myr, "m/Myr", [0.0, 1.0e6], Atmosphere, "Hydrogen escape at the reference temperature (global water layer).";
    "atmosphere.escape_reference_temperature": geochem.escape_reference_c, "°C", [-100.0, 200.0], Atmosphere, "Temperature at which escape is the base rate.";
    "atmosphere.escape_temperature": geochem.escape_efold_k, "K", [0.1, 100.0], Atmosphere, "Warming per e-fold of hydrogen escape.";
    "surface.fertility_weathering": geochem.fertility_weathering, "", [0.0, 10.0], Surface, "Soil fertility from rock weathering.";
    "surface.fertility_weathering_temperature": geochem.fertility_weathering_reference_c, "°C", [-100.0, 200.0], Surface, "Temperature at which weathering adds its base fertility.";
    "surface.fertility_dust": geochem.fertility_dust, "1/(m/kyr)", [0.0, 1.0e4], Surface, "Fertility from dust fall.";
    "surface.fertility_ash": geochem.fertility_ash, "1/(m/kyr)", [0.0, 1.0e4], Surface, "Soil fertility from fresh volcanic crust.";
    "surface.fertility_sediment": geochem.fertility_sediment, "1/m", [0.0, 10.0], Surface, "Soil fertility from fresh sediment.";
    "surface.fertility_leaching": geochem.fertility_leaching, "1/(m/yr)", [0.0, 10.0], Surface, "Leaching by rain above the threshold.";
    "surface.leaching_threshold": geochem.leaching_threshold_m_yr, "m/yr", [0.0, 10.0], Surface, "Rainfall above which soils leach.";
    "ocean.fertility_upwelling": geochem.fertility_upwelling, "1/K", [0.0, 10.0], Ocean, "Sea fertility per K of upwelling cooling.";
    "ocean.fertility_river": geochem.fertility_river, "", [0.0, 1.0], Ocean, "Sea fertility from river mouths.";
    "surface.vegetation_fertility_floor": geochem.vegetation_fertility_floor, "", [0.0, 1.0], Surface, "Vegetation on infertile ground relative to fertile.";
    "numerics.geochem_calibration": geochem.calibration_plate_steps, "plate steps", [0.0, 1000.0], Numerics, "Plate steps before the carbon and water cycles are calibrated.";
    "planet.impact_shielding": impacts.shielding_km_per_bar, "km/bar", [0.0, 10.0], Planet, "Impactors smaller than this × pressure airburst.";
    "planet.impact_dust": impacts.dust_mass_ratio, "", [0.0, 1000.0], Planet, "Dust lofted per kg of impactor.";
    "atmosphere.impact_dust_residence": impacts.dust_residence_yr, "yr", [0.0, 1000.0], Atmosphere, "Time impact dust stays aloft.";
    "surface.asteroid_density": impacts.asteroid_density_kg_m3, "kg/m³", [500.0, 10000.0], Surface, "Bulk density of asteroids.";
    "life.impact_local_kill": impacts.local_kill, "", [0.0, 1.0], Life, "Share of life killed at ground zero of a strike.";
    "life.impact_local_radii": impacts.local_kill_radii, "", [0.0, 20.0], Life, "Reach of a strike's local kill, in crater radii.";
    "life.impact_extinction_size": impacts.extinction_diameter_km, "km", [0.1, 1000.0], Life, "Impactor size that kills 63 % of exposed life worldwide.";
    "life.impact_vent_survival": impacts.vent_survival, "", [0.0, 1.0], Life, "Share of vent chemotrophs spared a strike's global die-off.";
    "life.impact_microbe_survival": impacts.microbe_survival, "", [0.0, 1.0], Life, "Share of single-celled life spared a strike's global die-off.";
    "life.impact_winter_column": impacts.winter_column_kg_m2, "kg/m²", [0.1, 1.0e5], Life, "Impact dust column that produces a 63 % peak impact winter.";
    "life.impact_winter_kill": impacts.winter_kill, "", [0.0, 1.0], Life, "Maximum share of exposed life killed by a saturated impact winter.";
    "life.impact_winter_photo": impacts.winter_photo_factor, "×", [0.0, 10.0], Life, "Extra impact-winter exposure of photosynthetic surface producers.";
    "life.impact_winter_specialist": impacts.winter_specialist_exponent, "", [0.0, 3.0], Life, "How much worse thermal specialists fare in an impact winter.";
    "interior.keel_drag": tectonics.keel_drag_cm_yr, "cm/yr", [0.0, 50.0], Interior, "Speed lost by a fully continental plate.";
    "interior.collision_drag": tectonics.collision_drag_cm_yr, "cm/yr", [0.0, 50.0], Interior, "Speed lost by a plate whose whole edge is in continental collision.";
    "interior.plate_relaxation": tectonics.plate_relaxation_myr, "Myr", [0.01, 1000.0], Interior, "Time for plate speed to follow its forces.";
    "interior.pole_wander": tectonics.pole_wander_deg_per_myr, "°/√Myr", [0.0, 90.0], Interior, "Random drift of plate motion direction.";
    "interior.pole_alignment": tectonics.pole_alignment, "", [0.0, 1.0], Interior, "Pull of Euler poles toward the spin axis (N–S ranges).";
    "interior.rift_thinning": tectonics.rift_thinning, "", [0.0, 1.0], Interior, "Thickness of stretched continent in a new rift, as a fraction.";
    "interior.min_continental_thickness": tectonics.min_continental_thickness_m, "m", [1000.0, 60000.0], Interior, "Thinnest crust that stays continental when stretched.";
    "interior.rift_rate": tectonics.rift_rate_per_myr, "1/Myr", [0.0, 10.0], Interior, "Chance per Myr that a big plate splits.";
    "interior.rift_min_area": tectonics.rift_min_area_fraction, "", [0.0, 1.0], Interior, "Plates smaller than this fraction never rift.";
    "interior.rift_speed": tectonics.rift_speed_cm_yr, "cm/yr", [0.0, 50.0], Interior, "Opening speed of a new rift.";
    "interior.plate_irregularity": tectonics.plate_irregularity, "", [0.0, 10.0], Interior, "Raggedness of plate outlines.";
    "interior.plate_speed_min": tectonics.plate_speed_min_cm_yr, "cm/yr", [0.0, 50.0], Interior, "Slowest starting plate.";
    "interior.plate_speed_max": tectonics.plate_speed_max_cm_yr, "cm/yr", [0.0, 50.0], Interior, "Fastest starting plate.";
    "interior.continental_shelf": tectonics.continental_shelf_m, "m", [-5000.0, 0.0], Interior, "At start, crust above this is continental.";
    "interior.ridge_depth": tectonics.ridge_depth_m, "m", [-6000.0, 0.0], Interior, "Depth of new ocean floor.";
    "interior.ocean_subsidence": tectonics.subsidence_m_per_sqrt_myr, "m/√Myr", [0.0, 2000.0], Interior, "Ocean-floor deepening with age.";
    "interior.max_ocean_depth": tectonics.max_ocean_depth_m, "m", [-15000.0, 0.0], Interior, "Deepest old ocean floor.";
    "interior.collision_uplift": tectonics.collision_uplift, "", [0.0, 2.0], Interior, "Crustal thickening per unit convergence, continent–continent.";
    "interior.andean_uplift": tectonics.andean_uplift, "", [0.0, 2.0], Interior, "Crustal thickening per unit convergence, ocean under continent.";
    "interior.subduction_erosion": tectonics.subduction_erosion, "", [0.0, 2.0], Interior, "Margin crust scraped off per unit convergence where ocean floor dives under a continent.";
    "interior.island_arc_uplift": tectonics.island_arc_uplift, "", [0.0, 2.0], Interior, "Crustal thickening per unit convergence, ocean under ocean.";
    "interior.orogen_width_passes": tectonics.orogen_width_passes, "", [0.0, 50.0], Interior, "Width of mountain belts, in smoothing passes.";
    "interior.collision_thickening": tectonics.collision_thickening, "", [0.0, 1.0], Interior, "Share of a consumed continent's crust added to the winner (1 = conserve volume).";
    "interior.plume_initial_count": tectonics.plume_initial_count, "", [0.0, 100.0], Interior, "Mantle plumes at start.";
    "interior.plume_rate": tectonics.plume_rate_per_myr, "1/Myr", [0.0, 10.0], Interior, "New mantle plumes per Myr.";
    "interior.plume_lifetime": tectonics.plume_lifetime_myr, "Myr", [1.0, 2000.0], Interior, "Typical plume lifetime.";
    "interior.plume_swell": tectonics.plume_swell_m, "m", [0.0, 5000.0], Interior, "Height of the swell over a plume.";
    "interior.plume_swell_radius": tectonics.plume_swell_radius_km, "km", [10.0, 5000.0], Interior, "Width of the plume swell.";
    "interior.plume_volcanism": tectonics.plume_volcanic_m_yr, "m/yr", [0.0, 0.05], Interior, "Volcanic crust added at a hotspot.";
    "interior.plume_volcanic_radius": tectonics.plume_volcanic_radius_km, "km", [10.0, 2000.0], Interior, "Width of hotspot volcanism.";
    "interior.plume_head_duration": tectonics.plume_head_myr, "Myr", [0.01, 50.0], Interior, "Length of the flood-basalt phase of a new plume.";
    "interior.plume_head_volcanism": tectonics.plume_head_m_yr, "m/yr", [0.0, 0.05], Interior, "Flood-basalt crust added by a plume head.";
    "interior.plume_head_radius": tectonics.plume_head_radius_km, "km", [10.0, 5000.0], Interior, "Width of a plume-head flood basalt.";
    "interior.plume_rift_chance": tectonics.plume_rift_chance, "", [0.0, 1.0], Interior, "Chance a plume head rifts the plate above it.";
    "interior.plume_drift": tectonics.plume_drift_cm_yr, "cm/yr", [0.0, 50.0], Interior, "How fast plumes drift through the mantle.";
    "interior.arc_emergence": tectonics.arc_emergence_m, "m", [-5000.0, 1000.0], Interior, "Oceanic crust above this becomes continental.";

    // ------------------------------------------------------------ Generation
    "generation.land_fraction": generation.land_fraction, "", [0.0, 1.0], Generation, "Fraction of the surface above sea level at start.";
    "generation.continent_frequency": generation.continent_freq, "", [0.1, 20.0], Generation, "Noise frequency of continents.";
    "generation.continent_octaves": generation.continent_octaves, "", [1.0, 16.0], Generation, "Detail octaves of continents.";
    "generation.macro_frequency": generation.macro_freq, "", [0.05, 10.0], Generation, "Noise frequency of supercontinent-scale structure.";
    "generation.macro_weight": generation.macro_weight, "", [0.0, 5.0], Generation, "Weight of supercontinent-scale structure.";
    "generation.meridional_stretch": generation.meridional_stretch, "", [0.2, 5.0], Generation, "Stretch of starting continents north–south (>1 = elongated N–S).";
    "generation.macro_octaves": generation.macro_octaves, "", [1.0, 16.0], Generation, "Octaves of supercontinent-scale structure.";
    "generation.land_relief": generation.land_relief_m, "m", [0.0, 10000.0], Generation, "Highest starting land.";
    "generation.land_relief_exponent": generation.land_relief_exp, "", [0.1, 5.0], Generation, "Shape of the starting land hypsometry.";
    "generation.initial_ocean_max_age": generation.initial_ocean_max_age_myr, "Myr", [0.0, 1000.0], Generation, "Oldest starting ocean floor (sets starting ocean depths).";
    "generation.belt_frequency": generation.belt_freq, "", [0.1, 20.0], Generation, "Noise frequency of starting mountain belts.";
    "generation.belt_octaves": generation.belt_octaves, "", [1.0, 16.0], Generation, "Octaves of starting mountain belts.";
    "generation.belt_low": generation.belt_lo, "", [0.0, 1.0], Generation, "Ridged-noise value where belts begin.";
    "generation.belt_high": generation.belt_hi, "", [0.0, 1.0], Generation, "Ridged-noise value where belts peak.";
    "generation.belt_uplift": generation.belt_uplift_m_yr, "m/yr", [0.0, 0.05], Generation, "Uplift of starting belts (until plates take over).";
    "generation.background_uplift": generation.background_uplift_m_yr, "m/yr", [0.0, 0.01], Generation, "Uniform starting uplift (until plates take over).";

    // -------------------------------------------------------------- Numerics
    "numerics.reference_spacing": reference_spacing_km, "km", [1.0, 1000.0], Numerics, "Grid spacing at which surface knobs are specified.";
    "numerics.threshold_slope_scaling": threshold_slope_scale_exp, "", [0.0, 2.0], Numerics, "Landslide slope ∝ spacing^-this.";
    "numerics.diffusivity_scaling": kappa_scale_exp, "", [0.0, 3.0], Numerics, "Effective diffusivity ∝ spacing^this.";
    "numerics.fill_epsilon": fill_epsilon_m, "m", [1.0e-6, 1.0], Numerics, "Gradient forced across filled lakes.";
    "numerics.flood_bucket": flood_bucket_m, "m", [1.0e-4, 1000.0], Numerics, "Height resolution of the drainage flood queue.";
    "numerics.climate_every_steps": climate_every_steps, "steps", [1.0, 1000.0], Numerics, "Climate update interval.";
    "numerics.climate_level_offset": climate_level_offset, "levels", [0.0, 4.0], Numerics, "Climate runs this many icosphere levels coarser than terrain (set at creation).";
    "numerics.tectonic_step": tectonics.step_yr, "yr", [1.0e4, 1.0e8], Numerics, "Time between plate moves.";
    "numerics.climate_step": climate.step_hours, "h", [0.5, 48.0], Numerics, "Pseudo-time step of the moisture solver.";
    "numerics.precip_relaxation": climate.precip_relaxation, "", [0.01, 1.0], Numerics, "Smoothing of precipitation across iterations.";
    "numerics.wind_smoothing": climate.wind_smoothing_passes, "", [0.0, 20.0], Numerics, "Wind field smoothing passes.";
    "numerics.orographic_smoothing": climate.orographic_smoothing_passes, "", [0.0, 20.0], Numerics, "Upslope field smoothing passes.";
    "numerics.climate_bands": climate.bands, "", [10.0, 720.0], Numerics, "Latitude bands in the energy balance.";
    "numerics.ebm_iterations": climate.ebm_iterations, "", [1.0, 50.0], Numerics, "Ice–albedo iterations per climate update.";
    // ------------------------------------------------------------------ Life
    "life.regions_level": evolution.region_level, "", [1.0, 6.0], Life, "Ecoregion icosphere level (4 = 2562 regions; at creation).";
    "life.max_lineages": evolution.max_lineages, "", [1.0, 2000.0], Life, "Most lineages alive at once.";
    "life.growth": evolution.growth_per_myr, "1/Myr", [0.0, 1000.0], Life, "Population growth toward capacity.";
    "life.dispersal": evolution.dispersal_per_myr, "1/Myr", [0.0, 100.0], Life, "Share of a population spreading to neighbor regions.";
    "life.jumps": evolution.jump_per_myr, "1/Myr", [0.0, 100.0], Life, "Long-distance founder jumps (rafting, storms) per lineage.";
    "life.jump_hops": evolution.jump_max_hops, "regions", [2.0, 50.0], Life, "Longest founder jump.";
    "life.flight_jumps": evolution.flight_jump_factor, "×", [0.0, 1000.0], Life, "Founder jumps for fliers, relative.";
    "life.speciation": evolution.speciation_per_myr, "1/Myr", [0.0, 100.0], Life, "Background speciation per lineage.";
    "life.radiation_boost": evolution.radiation_boost, "×", [0.0, 100.0], Life, "Extra speciation right after a key innovation.";
    "life.radiation_decay": evolution.radiation_decay_myr, "Myr", [0.01, 1000.0], Life, "How long an adaptive radiation lasts.";
    "life.split_share": evolution.split_min_share, "", [0.0, 1.0], Life, "Share of a lineage a cut-off range fragment needs to become its own lineage.";
    "life.occupancy": evolution.occupancy, "density", [1e-8, 0.5], Life, "Density that counts as present in a region.";
    "life.extinction_biomass": evolution.extinction_biomass, "", [0.0, 0.1], Life, "Global biomass below which a lineage dies out.";
    "life.mutation_temp": evolution.mutation_temp_k, "K", [0.0, 50.0], Life, "Thermal-niche shift at speciation.";
    "life.mutation": evolution.mutation_trait, "", [0.0, 5.0], Life, "Drift of other traits at speciation (log scale).";
    "life.adaptation": evolution.adaptation_per_myr, "1/Myr", [0.0, 100.0], Life, "Rate thermal niches track their range.";
    "life.innovation": evolution.innovation_per_myr, "1/Myr", [0.0, 10.0], Life, "Innovation chance per lineage at full pressure.";
    "life.innovation_lock": evolution.innovation_lock_chance, "", [0.0, 1.0], Life, "Chance each innovation is locked out on a world (at creation).";
    "life.innovation_spread": evolution.innovation_weight_sigma, "", [0.0, 5.0], Life, "How unevenly a world favors innovations (at creation).";
    "life.generated_price": evolution.generated_price, "", [0.0, 1.0], Life, "What a trait the rules generate must pay: upkeep at most 1 − this × its benefit.";
    "life.transfer": evolution.transfer_per_myr, "1/Myr", [0.0, 100.0], Life, "Innovation sharing between newly split relatives.";
    "life.transfer_distance": evolution.transfer_distance_myr, "Myr", [0.01, 1.0e4], Life, "Sharing falls e-fold per this time since relatives split.";
    "life.complex_transfer": evolution.complex_transfer, "×", [0.0, 1.0], Life, "Sharing by multicellular life, relative to microbes.";
    "life.attractors": evolution.attractor_count, "", [0.0, 20.0], Life, "Body-plan attractors per world (at creation).";
    "life.attractor_capture": evolution.attractor_capture, "", [0.0, 5.0], Life, "Body plans this close to an attractor fall toward it.";
    "life.genus_span": evolution.genus_span_myr, "Myr", [0.0, 1.0e4], Life, "Daughters of a genus older than this found a new genus (naming only).";
    "life.family_span": evolution.family_span_myr, "Myr", [0.0, 1.0e5], Life, "Daughters of a family older than this found a new family (naming only).";
    "life.name_coined": evolution.name_coined, "", [0.0, 1.0], Life, "Share of genus names with a root coined in the world's own sounds instead of Latin or Greek (naming only).";
    "life.attractor_pull": evolution.attractor_pull, "", [0.0, 1.0], Life, "Share of the gap to an attractor closed per speciation.";
    "life.attractor_bonus": evolution.attractor_bonus, "×", [0.0, 5.0], Life, "Capacity bonus for reaching an attractor.";
    "life.vent_energy": evolution.vent_energy, "", [0.0, 100.0], Life, "Chemical energy at hydrothermal vents.";
    "life.rock_energy": evolution.rock_energy, "", [0.0, 10.0], Life, "Chemical energy from rock everywhere.";
    "life.methanogen_energy": evolution.methanogen_energy, "", [0.0, 10.0], Life, "Methanogens' energy in anoxic water.";
    "life.oxygenic_gain": evolution.oxygenic_gain, "×", [0.0, 100.0], Life, "Oxygenic photosynthesis yield over anoxygenic.";
    "life.photorespiration": evolution.photorespiration_bar, "bar", [1e-4, 100.0], Life, "Oxygen that halves oxygenic yield.";
    "life.fire_o2": evolution.fire_o2_bar, "bar", [0.0, 100.0], Life, "Oxygen above which wildfires burn land life.";
    "life.fire_scale": evolution.fire_scale_bar, "bar", [1e-4, 100.0], Life, "Fire losses rise e-fold per this much extra oxygen.";
    "life.fire_ignite_o2": evolution.fire_ignite_o2_bar, "bar", [0.0, 100.0], Life, "Oxygen below which nothing burns.";
    "life.fire_wet": evolution.fire_wet_m_yr, "m/yr", [1e-3, 100.0], Life, "Rain at which wildfires are a fifth as common as in dry country.";
    "life.mat_yield": evolution.mat_yield, "×", [0.0, 1.0], Life, "Land producers without roots, relative to rooted.";
    "life.trophic_efficiency": evolution.trophic_efficiency, "", [0.0, 1.0], Life, "Share of producers available to consumers.";
    "life.shared_resource": evolution.shared_resource, "", [0.0, 1.0], Life, "How much a guild shares one resource rather than separate niches.";
    "life.generalist_cost": evolution.generalist_cost, "", [0.0, 5.0], Life, "Yield penalty exponent for wide thermal tolerance.";
    "life.reference_tolerance": evolution.reference_tolerance_k, "K", [0.1, 100.0], Life, "Thermal tolerance with no generalist cost.";
    "life.predation": evolution.predation, "", [0.0, 1.0], Life, "Largest share of producers consumers can take.";
    "life.shell_defense": evolution.shell_defense, "×", [0.0, 1.0], Life, "Predation on shelled lineages, relative.";
    "life.o2_poison": evolution.o2_poison_bar, "bar", [1e-6, 10.0], Life, "Oxygen that halves anaerobic life.";
    "life.complex_o2": evolution.complex_o2_bar, "bar", [0.0, 10.0], Life, "Oxygen multicellular life needs.";
    "life.land_water": evolution.land_water_m_yr, "m/yr", [0.01, 10.0], Life, "Rain giving land life 63 % of its water.";
    "life.coupling": evolution.coupling, "", [0.0, 1.0], Life, "Strength of all of life's effects on the planet (0 = none).";
    "life.o2_per_biomass": evolution.o2_bar_per_biomass, "bar", [0.0, 100.0], Life, "Steady oxygen per unit of oxygenic biomass.";
    "life.o2_residence": evolution.o2_residence_myr, "Myr", [0.01, 1000.0], Life, "Oxygen residence time against its sinks on an Earth-like planet.";
    "life.o2_volcanic_share": evolution.o2_volcanic_share, "", [0.0, 1.0], Life, "Share of oxygen's sink from volcanic gases (the rest: weathering of fresh rock).";
    "surface.erosion_reference": geochem.erosion_reference, "", [1e-12, 1e6], Surface, "Earth today's erosion index (runoff and relief per m² of planet); scales oxygen's weathering sink.";
    "life.ch4_per_biomass": evolution.ch4_flux_per_biomass, "µbar/yr", [0.0, 100.0], Life, "Methane production flux per unit of methanogen biomass.";
    "life.ch4_abiotic": evolution.ch4_abiotic_flux, "µbar/yr", [0.0, 10.0], Life, "Abiotic methane flux from hydrothermal vents and volcanoes.";
    "atmosphere.ch4_lifetime_anoxic": evolution.ch4_lifetime_anoxic_kyr, "kyr", [0.01, 1000.0], Atmosphere, "Methane photochemical lifetime in anoxic air (shortened by oxygen).";
    "life.ch4_o2_half": evolution.ch4_o2_half_bar, "bar", [1e-8, 10.0], Life, "Oxygen that halves methane's lifetime.";
    "life.cover": evolution.cover_per_density, "", [0.0, 100.0], Life, "Land cover per unit of producer density.";
    "life.pigment_albedo": evolution.pigment_albedo, "", [0.0, 1.0], Life, "Albedo change per unit of pigment and density.";
    "life.rock_weathering": evolution.rock_weathering, "×", [0.0, 100.0], Life, "Extra weathering under rock-dissolving life.";
    "life.shell_burial": evolution.shell_burial, "×", [0.0, 100.0], Life, "Extra carbon burial at full shelled sea life.";
    "life.erosion_protection": evolution.erosion_protection, "", [0.0, 1.0], Life, "Erosion reduction under full vegetation.";
    "life.burrow_erodibility": evolution.burrow_erodibility, "×", [0.0, 10.0], Life, "Erodibility increase under dense burrowers.";
    "life.lignin_gain": evolution.lignin_gain, "×", [0.0, 10.0], Life, "Capacity of woody land plants relative to soft ones.";
    "life.wood_food": evolution.wood_food, "×", [0.0, 10.0], Life, "Decomposers' food per unit of wood, relative to living prey.";
    "life.decay_strength": evolution.decay_strength, "", [0.0, 1000.0], Life, "How thoroughly decomposers clear wood.";
    "life.wood_burial": evolution.wood_burial, "×", [0.0, 100.0], Life, "Extra carbon burial at full cover of undecayed wood (coal).";
    "life.o2_per_coal": evolution.o2_per_coal, "bar", [0.0, 100.0], Life, "Steady oxygen per unit of undecayed wood.";
    "life.tool_gain": evolution.tool_gain, "×", [0.0, 10.0], Life, "Capacity of tool users relative to others.";
    "life.endotherm_tolerance": evolution.endotherm_tolerance, "×", [1.0, 10.0], Life, "Widening of both sides of the thermal niche by warm blood.";
    "life.vision_hunt": evolution.vision_hunt, "×", [0.0, 10.0], Life, "Hunting gain from eyes.";
    "life.vision_defense": evolution.vision_defense, "×", [0.0, 1.0], Life, "Predation on prey with eyes, relative to without.";
    "life.social_gain": evolution.social_gain, "×", [0.0, 10.0], Life, "Capacity of lineages living in societies.";
    "life.culture_gain": evolution.culture_gain, "×", [0.0, 10.0], Life, "Capacity gain from language and culture.";
    "life.fire_use_gain": evolution.fire_use_gain, "×", [0.0, 10.0], Life, "Capacity of fire-makers relative to others.";
    "life.fire_use_burn": evolution.fire_use_burn, "", [0.0, 100.0], Life, "Wildfire fire-makers add to their land, per unit density.";
    "life.size_drift": evolution.size_drift, "log10 kg", [0.0, 3.0], Life, "Spread of body-size change at each split.";
    "life.size_trend": evolution.size_trend, "log10 kg", [-1.0, 1.0], Life, "Mean body-size change per split (Cope's rule if positive).";
    "life.size_cap": evolution.size_cap_log_kg, "log10 kg", [-10.0, 6.0], Life, "Largest body today's oxygen supports.";
    "life.size_o2_slope": evolution.size_o2_slope, "", [0.0, 20.0], Life, "How the size cap scales with log10 of oxygen.";
    "life.size_speciation_exponent": evolution.size_speciation_exponent, "", [0.0, 2.0], Life, "How much slower big-bodied lineages split (per order of magnitude over 1 kg).";
    "life.impact_size_exponent": impacts.impact_size_exponent, "", [0.0, 5.0], Life, "How much worse big bodies fare in impact die-offs.";
    "life.t_min": evolution.t_min_c, "°C", [-100.0, 50.0], Life, "Coldest water life can use (brines stay liquid below 0 °C).";
    "life.t_max": evolution.t_max_c, "°C", [0.0, 200.0], Life, "Hottest water life can use (~122 °C is Earth's record).";
    "life.sea_min_temp": evolution.sea_min_temp_c, "°C", [-10.0, 10.0], Life, "Sea water stays at least this warm under ice (its freezing point).";
    "life.ice_shading": evolution.ice_shading, "", [0.0, 1.0], Life, "Share of light ice cover takes from producers.";
    "life.dark_ice_shading": evolution.dark_ice_shading, "", [0.0, 1.0], Life, "The same for producers with dark pigment (ice algae).";
    "life.photo_floor": evolution.photo_floor, "", [0.0, 5.0], Life, "Producers' yield at zero fertility, relative to full.";
    "life.rock_floor": evolution.rock_floor, "", [0.0, 5.0], Life, "Rock-eaters' energy at zero fertility, relative to full.";
    "life.respiration_gain": evolution.respiration_gain, "×", [0.0, 10.0], Life, "Extra food consumers get from oxygen respiration at today's oxygen.";
    "life.burrow_food": evolution.burrow_food, "×", [0.0, 10.0], Life, "Food of burrowing consumers relative to others (soil and sediment).";
    "life.rock_mining": evolution.rock_mining, "", [0.0, 10.0], Life, "Capacity gain of rock-dissolving life on infertile ground.";
    "life.complex_gain": evolution.complex_gain, "×", [0.0, 10.0], Life, "Capacity of multicellular life with enough oxygen, relative to microbes.";
    "life.antifreeze_tolerance": evolution.antifreeze_tolerance, "×", [1.0, 10.0], Life, "Widening of the cold side of the niche by antifreeze.";
    "life.loss": evolution.loss_per_myr, "1/Myr", [0.0, 100.0], Life, "Trait loss per lineage per Myr, scaled by the trait's upkeep, when nothing pushes to keep it.";
    "life.loss_pressure": evolution.loss_pressure, "", [1e-6, 100.0], Life, "Pressure that halves the chance of losing a trait.";
    "life.disease": evolution.disease_per_myr, "1/Myr", [0.0, 100.0], Life, "Disease mortality of a lineage that holds all of its habitat's biomass in a region.";
    "life.reef_cover": evolution.reef_cover, "", [0.0, 100.0], Life, "Reef cover per unit density of shelled sea life (feeds reef coasts).";
    "life.disease_exponent": evolution.disease_exponent, "", [0.0, 10.0], Life, "How sharply disease falls with a lineage's share of its region.";
    // ---------------------------------------------------------------- Coast
    "coast.wave_wind": coast.wave_wind_m_s, "m/s", [0.1, 100.0], Surface, "Onshore wind over open water that counts as high wave energy.";
    "coast.fetch_rings": coast.fetch_rings, "rings", [1.0, 10.0], Surface, "Neighbour rings searched for open water upwind (fetch).";
    "coast.sediment_discharge": coast.sediment_discharge_m3_yr, "m³/yr", [1.0e6, 1.0e14], Surface, "River discharge at the shore that counts as a big sediment supply.";
    "coast.sediment_relief": coast.sediment_relief_m, "m", [1.0, 10000.0], Surface, "Relief at which drained land counts as fully erodible.";
    "coast.cliff_slope": coast.cliff_slope, "m/m", [1e-5, 0.2], Surface, "Rise behind the shore that counts as steep (cliffs).";
    "coast.shelf_depth": coast.shelf_depth_m, "m", [1.0, 2000.0], Surface, "Depth of the continental shelf edge.";
    "coast.wide_shelf": coast.wide_shelf_km, "km", [1.0, 2000.0], Surface, "Shelf width that counts as wide (barrier islands, big tides).";
    "coast.tide": coast.tide_m, "m", [0.0, 50.0], Surface, "Mean tidal range on a narrow shelf (the moon sets this).";
    "coast.big_tide": coast.big_tide_m, "m", [0.1, 50.0], Surface, "Tidal range that counts as big (tidal flats).";
    "coast.dune_dry": coast.dune_dry_m_yr, "m/yr", [0.0, 10.0], Surface, "Rain below which dunes form behind beaches.";
    "coast.mangrove_min": coast.mangrove_min_c, "°C", [-50.0, 60.0], Surface, "Coldest water mangroves tolerate.";
    "coast.reef_min": coast.reef_min_c, "°C", [-50.0, 60.0], Surface, "Coldest water reefs tolerate.";
    "coast.ice": coast.ice_c, "°C", [-80.0, 20.0], Surface, "Air temperature below which coasts are ice.";
    "numerics.climate_iterations": climate.iterations_per_step, "", [1.0, 500.0], Numerics, "Moisture iterations per climate update.";
    "numerics.climate_spinup": climate.spinup_iterations, "", [0.0, 5000.0], Numerics, "Moisture iterations at planet creation.";
}

// ------------------------------------------------- per-innovation knobs

/// Fields every innovation has a knob for: `life.trait.<slug>.<field>`.
const TRAIT_FIELDS: [(&str, &str, f64, f64, &str); 2] = [
    ("upkeep", "×", 0.0, 2.0, "Capacity multiplier paid for carrying it."),
    ("rarity", "×", 0.0, 100.0, "Chance it appears under a given pressure, relative (low = rare)."),
];

/// Knobs generated from the innovation table, in table order.
pub fn trait_knobs() -> &'static [Knob] {
    use std::sync::OnceLock;
    static LIST: OnceLock<Vec<Knob>> = OnceLock::new();
    LIST.get_or_init(|| {
        let mut v = Vec::new();
        for spec in crate::traits::authored().iter() {
            for (field, units, min, max, doc) in TRAIT_FIELDS {
                let key: &'static str = Box::leak(format!("life.trait.{}.{field}", spec.slug).into_boxed_str());
                v.push(Knob { key, units, si: Times::si, min, max, category: Category::Life, doc });
            }
        }
        v
    })
}

/// Display names for knobs whose key doesn't read well on its own: the
/// player-facing ones and a few cryptic ones. Every other knob's name is
/// derived from its key (see [`Knob::name`]).
const NAMES: &[(&str, &str)] = &[
    ("planet.radius", "Planet radius"),
    ("planet.ocean_volume", "Ocean volume"),
    ("planet.impact_rate", "Impact rate"),
    ("planet.impact_min_size", "Smallest impactor"),
    ("planet.impact_max_size", "Largest impactor"),
    ("planet.impact_size_exponent", "Impactor size spread"),
    ("planet.comet_fraction", "Share of comets"),
    ("planet.comet_water", "Comet water"),
    ("planet.solar_constant", "Sunlight"),
    ("planet.obliquity", "Axial tilt"),
    ("planet.rotation", "Day length"),
    ("planet.co2", "Carbon dioxide"),
    ("planet.n2", "Nitrogen"),
    ("planet.o2", "Oxygen"),
    ("planet.argon", "Argon"),
    ("planet.ch4", "Methane"),
    ("planet.impact_shielding", "Air shield vs impacts"),
    ("planet.impact_dust", "Impact dust"),
    ("atmosphere.olr_a", "Outgoing heat at 0 °C"),
    ("atmosphere.olr_b", "Outgoing heat per K"),
    ("interior.plume_rate", "Mantle plumes"),
    ("interior.mantle_vigor", "Mantle vigour"),
    ("interior.volcanic_outgassing", "Volcanic outgassing"),
    ("interior.plate_count", "Plates"),
    ("life.t_min", "Coldest life"),
    ("life.t_max", "Hottest life"),
    ("life.coupling", "Life's grip on the planet"),
    ("numerics.climate_every_steps", "Climate update interval"),
];

/// Abbreviations kept upper-case in derived names.
const ACRONYMS: &[&str] = &["co2", "ch4", "o2", "n2", "sst", "olr", "itcz", "pet", "ebm"];

impl Knob {
    /// Name to show a player: hand-written for the player-facing knobs,
    /// otherwise the last part of the key in words ("impact_rate" → "Impact
    /// rate"), and "Innovation: field" for the per-innovation knobs.
    pub fn name(&self) -> String {
        name_for(self.key)
    }
}

/// Display name for a knob key (see [`Knob::name`]).
pub fn name_for(key: &str) -> String {
    if let Some((_, n)) = NAMES.iter().find(|(k, _)| *k == key) {
        return (*n).to_string();
    }
    if let Some(rest) = key.strip_prefix("life.trait.")
        && let Some((slug, field)) = rest.rsplit_once('.')
        && let Some(spec) = crate::traits::authored().iter().find(|s| s.slug == slug)
    {
        let mut n = spec.name.to_string();
        if let Some(c) = n.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        return format!("{n}: {field}");
    }
    let last = key.rsplit('.').next().unwrap_or(key);
    let words: Vec<String> = last
        .split('_')
        .enumerate()
        .map(|(i, w)| {
            if ACRONYMS.contains(&w) {
                w.to_ascii_uppercase()
            } else if i == 0 {
                let mut w = w.to_string();
                if let Some(c) = w.get_mut(0..1) {
                    c.make_ascii_uppercase();
                }
                w
            } else {
                w.to_string()
            }
        })
        .collect();
    words.join(" ")
}

/// Every knob: the fixed list, then the per-innovation ones.
pub fn all_knobs() -> impl Iterator<Item = &'static Knob> {
    KNOBS.iter().chain(trait_knobs())
}

impl Params {
    /// Set a knob from text: a plain number in the knob's unit, or a value
    /// with a unit (`"400 µbar"`, `"0.05 /Myr"`, `"1 Myr"`), converted once
    /// to the knob's unit (`units::edge::value_in`), then range-checked.
    pub fn set_knob_text(&mut self, key: &str, text: &str) -> Result<(), KnobError> {
        let knob = all_knobs().find(|k| k.key == key).ok_or_else(|| KnobError::Unknown(key.to_string()))?;
        let value = crate::units::edge::value_in(text, knob.units).map_err(|error| KnobError::Units { key: key.to_string(), error })?;
        self.set_knob(key, value)
    }
}

impl Params {
    /// `life.trait.<slug>.<field>` → (innovation index, field).
    fn parse_trait_key(key: &str) -> Option<(usize, &str)> {
        let rest = key.strip_prefix("life.trait.")?;
        let (slug, field) = rest.rsplit_once('.')?;
        let k = crate::traits::index(slug)?;
        Some((k, field))
    }

    fn trait_knob(&self, key: &str) -> Option<f64> {
        let (k, field) = Self::parse_trait_key(key)?;
        match field {
            "upkeep" => Some(self.evolution.trait_upkeep[k]),
            "rarity" => Some(self.evolution.trait_rarity[k]),
            _ => None,
        }
    }

    fn set_trait_knob(&mut self, key: &str, value: f64) -> Result<(), KnobError> {
        let Some(knob) = trait_knobs().iter().find(|k| k.key == key) else {
            return Err(KnobError::Unknown(key.to_string()));
        };
        if !(knob.min..=knob.max).contains(&value) {
            return Err(KnobError::OutOfRange { key: knob.key, value, min: knob.min, max: knob.max });
        }
        let (k, field) = Self::parse_trait_key(key).expect("listed key parses");
        match field {
            "upkeep" => self.evolution.trait_upkeep[k] = value,
            _ => self.evolution.trait_rarity[k] = value,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_in_range_and_keys_unique() {
        let p = Params::default();
        let mut keys = std::collections::HashSet::new();
        for k in all_knobs() {
            assert!(keys.insert(k.key), "duplicate key {}", k.key);
            let v = p.knob(k.key).unwrap();
            assert!(v >= k.min && v <= k.max, "{} = {v} outside [{}, {}]", k.key, k.min, k.max);
        }
    }

    #[test]
    fn set_and_get() {
        let mut p = Params::default();
        p.set_knob("planet.obliquity", 45.0).unwrap();
        assert_eq!(p.climate.obliquity_deg, 45.0);
        p.set_knob("interior.plate_count", 7.0).unwrap();
        assert_eq!(p.tectonics.plate_count, 7);
        assert!(matches!(p.set_knob("planet.obliquity", 120.0), Err(KnobError::OutOfRange { .. })));
        assert!(matches!(p.set_knob("nope", 1.0), Err(KnobError::Unknown(_))));
        p.set_knob("life.trait.tool_use.rarity", 0.5).unwrap();
        assert_eq!(p.knob("life.trait.tool_use.rarity"), Some(0.5));
        assert!(matches!(p.set_knob("life.trait.tool_use.upkeep", 9.0), Err(KnobError::OutOfRange { .. })));
        assert!(matches!(p.set_knob("life.trait.nope.upkeep", 1.0), Err(KnobError::Unknown(_))));
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;

    #[test]
    fn names_read_as_words() {
        assert_eq!(name_for("planet.rotation"), "Day length");
        assert_eq!(name_for("surface.hillslope_diffusivity"), "Hillslope diffusivity");
        assert_eq!(name_for("atmosphere.co2_forcing"), "CO2 forcing");
        assert_eq!(name_for("life.trait.photosynthesis.upkeep"), "Photosynthesis: upkeep");
        // Every hand-written name is for a real knob.
        for (k, _) in NAMES {
            assert!(KNOBS.iter().any(|x| x.key == *k), "{k} is not a knob");
        }
    }
}
