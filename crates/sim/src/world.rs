//! The planet state and its time step.

use crate::dmath::DetMath;
use std::time::{Duration, Instant};

use rayon::prelude::*;

use crate::climate::ClimateParams;
use crate::climate_grid::{ClimateFields, ClimateGrid};
use crate::erosion::{self, Flow};
use crate::evolution::{Environment, Evolution, EvolutionParams};
use crate::mesh::{Mesh, scale};
use crate::geochem::{GeochemParams, GeochemState};
use crate::impacts::{self, Impact, ImpactParams};
use crate::noise::Noise;
use crate::rng::Rng;
use crate::tectonics::{PlateFields, TectonicParams, Tectonics};
use crate::units::In;

/// Starting-world generation. Used only when a planet is created.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct GenParams {
    pub land_fraction: f64,
    pub continent_freq: f64,
    pub continent_octaves: u32,
    pub macro_freq: f64,
    pub macro_weight: f64,
    pub macro_octaves: u32,
    /// Stretch continent noise north–south (>1 = elongated N–S landmasses).
    pub meridional_stretch: f64,
    pub land_relief_m: f64,
    pub land_relief_exp: f64,
    /// Oldest starting ocean floor. Starting ages follow Earth's area–age
    /// distribution (area falls linearly with age, so the mean is a third of
    /// this), and depths follow from age. Ridges sit mid-ocean; the oldest
    /// floor lies along the coasts, as in the Atlantic.
    pub initial_ocean_max_age_myr: f64,
    pub belt_freq: f64,
    pub belt_octaves: u32,
    pub belt_lo: f64,
    pub belt_hi: f64,
    pub belt_uplift_m_yr: f64,
    pub background_uplift_m_yr: f64,
}

impl Default for GenParams {
    fn default() -> Self {
        GenParams {
            land_fraction: 0.29,
            continent_freq: 1.1,
            continent_octaves: 8,
            macro_freq: 0.55,
            macro_weight: 1.6,
            macro_octaves: 3,
            meridional_stretch: 1.6,
            land_relief_m: 2000.0,
            land_relief_exp: 1.2,
            initial_ocean_max_age_myr: 180.0,
            belt_freq: 2.2,
            belt_octaves: 5,
            belt_lo: 0.55,
            belt_hi: 0.9,
            belt_uplift_m_yr: 1.0e-2,
            background_uplift_m_yr: 3e-5,
        }
    }
}

/// All simulation knobs. See `knobs.rs` for the registry with units and ranges.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Params {
    pub radius_m: f64,
    pub sea_level_m: f64,
    pub climate: ClimateParams,
    pub tectonics: TectonicParams,
    pub generation: GenParams,
    pub impacts: ImpactParams,
    pub geochem: GeochemParams,
    pub evolution: EvolutionParams,
    /// Coast classification thresholds (older saves predate them).
    #[serde(default)]
    pub coast: crate::coast::CoastParams,
    /// Stream-power erodibility K in E = K q^m S (q in m³/yr).
    pub k_fluvial: f64,
    pub m_exp: f64,
    /// Hillslope diffusivity at the reference spacing, m²/yr.
    pub kappa_m2_per_yr: f64,
    /// Diffusivity of links touching the sea floor, m²/yr.
    pub marine_kappa_m2_per_yr: f64,
    /// Floor on runoff used for erosion, m/yr. Deserts still erode in rare
    /// floods, and ice erodes too.
    pub min_erosive_runoff_m_yr: f64,
    /// Landslide slope at the reference spacing (m/m).
    pub threshold_slope: f64,
    /// Sediment deposition coefficient G (Yuan et al. 2019).
    pub deposition_g: f64,
    /// Steepest slope rivers can build by deposition, at the reference spacing.
    pub alluvial_slope: f64,
    pub marine_fill_depth_m: f64,
    pub marine_hops: u32,
    /// Fraction of incoming sediment that lakes trap.
    pub lake_trap: f64,
    /// Standing water shallower than this counts as river flat, not lake.
    pub lake_min_depth_m: f64,
    pub flexure_passes: u32,
    /// Time for surface loads to relax from flexural to local compensation
    /// (viscoelastic lithosphere).
    pub flexural_memory_myr: f64,
    pub mantle_relaxation_yr: f64,
    /// Grid spacing at which the surface knobs above are specified. At other
    /// spacings they are rescaled so landscapes look alike at any resolution.
    pub reference_spacing_km: f64,
    pub threshold_slope_scale_exp: f64,
    pub kappa_scale_exp: f64,
    pub fill_epsilon_m: f64,
    /// Height resolution of the drainage flood's bucket queue, m.
    pub flood_bucket_m: f64,
    /// Steps between climate, carbon-cycle and life updates.
    pub climate_every_steps: u32,
    /// Ocean water volume relative to the planet's starting ocean. Sea level
    /// is solved so the oceans hold exactly this much water.
    pub ocean_volume_factor: f64,
    /// The climate runs this many icosphere levels coarser than the terrain
    /// (each level is 4× fewer cells). Fixed when the planet is created.
    pub climate_level_offset: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            radius_m: 6.371e6,
            sea_level_m: 0.0,
            climate: ClimateParams::default(),
            tectonics: TectonicParams::default(),
            generation: GenParams::default(),
            impacts: ImpactParams::default(),
            geochem: GeochemParams::default(),
            evolution: EvolutionParams::default(),
            coast: crate::coast::CoastParams::default(),
            k_fluvial: 5e-5,
            m_exp: 0.4,
            kappa_m2_per_yr: 20.0,
            marine_kappa_m2_per_yr: 0.05,
            min_erosive_runoff_m_yr: 0.08,
            threshold_slope: 0.1,
            deposition_g: 1.0,
            alluvial_slope: 2e-3,
            marine_fill_depth_m: 30.0,
            marine_hops: 8,
            // Effective trap at 60 km cells: each cell lake also stands for
            // sub-grid channels that carry part of the load straight through.
            lake_trap: 0.6,
            lake_min_depth_m: 1.0,
            flexure_passes: 3,
            flexural_memory_myr: 2.0,
            mantle_relaxation_yr: 5_000.0,
            reference_spacing_km: 60.0,
            threshold_slope_scale_exp: 0.5,
            kappa_scale_exp: 1.0,
            fill_epsilon_m: 1e-3,
            flood_bucket_m: 1.0,
            // Every step: life and climate change on the same 0.1 Myr clock
            // as the surface, so slower game speeds show evolution finely.
            climate_every_steps: 1,
            ocean_volume_factor: 1.0,
            climate_level_offset: 1,
        }
    }
}

/// Wall time spent in each phase of `World::step`, accumulated.
#[derive(Clone, Copy, Debug, Default)]
pub struct Timings {
    pub crust: Duration,
    pub surface: Duration,
    pub isostasy: Duration,
    pub tectonics: Duration,
    pub climate: Duration,
    pub life: Duration,
    pub routing: Duration,
    /// Parts of `climate` (wall time, accumulated): the carbon cycle, sea
    /// level and impact dust; closed-basin depths for dust; the climate
    /// grid's update (regridding plus `Climate::update`, whose own phases
    /// are in `Climate::timings`); fine-mesh water fields; fertility.
    pub climate_parts: ClimateParts,
}

/// See `Timings::climate_parts`.
#[derive(Clone, Copy, Debug, Default)]
pub struct ClimateParts {
    pub carbon: Duration,
    pub basin: Duration,
    pub grid: Duration,
    pub water: Duration,
    pub fertility: Duration,
}

impl Timings {
    /// Average wall time per step between `before` and `self`.
    pub fn per_step(&self, before: &Self, steps: u32) -> Self {
        let n = steps.max(1);
        let d = |a: Duration, b: Duration| a.saturating_sub(b) / n;
        Timings {
            crust: d(self.crust, before.crust),
            surface: d(self.surface, before.surface),
            isostasy: d(self.isostasy, before.isostasy),
            tectonics: d(self.tectonics, before.tectonics),
            climate: d(self.climate, before.climate),
            life: d(self.life, before.life),
            routing: d(self.routing, before.routing),
            climate_parts: ClimateParts {
                carbon: d(self.climate_parts.carbon, before.climate_parts.carbon),
                basin: d(self.climate_parts.basin, before.climate_parts.basin),
                grid: d(self.climate_parts.grid, before.climate_parts.grid),
                water: d(self.climate_parts.water, before.climate_parts.water),
                fertility: d(self.climate_parts.fertility, before.climate_parts.fertility),
            },
        }
    }
}

/// Which phases [`World::step_with`] runs. `Default` enables everything
/// (identical to [`World::step`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepOptions {
    pub erosion: bool,
    pub impacts: bool,
    pub tectonics: bool,
    pub coast: bool,
}

impl Default for StepOptions {
    fn default() -> Self {
        StepOptions { erosion: true, impacts: true, tectonics: true, coast: true }
    }
}

/// A species present at an inspected cell (most abundant first).
#[derive(Clone, Debug)]
pub struct InspectedSpecies {
    pub node: u32,
    pub name: String,
    pub description: String,
    pub habitat: crate::evolution::Habitat,
    pub pop: f32,
    pub share: f32,
    pub genus_name: String,
    pub genus_etymology: String,
}

/// Structured summary of a single mesh cell for UI inspection panels and status lines.
#[derive(Clone, Debug)]
pub struct CellInspection {
    pub cell: usize,
    pub pos: crate::mesh::V3,
    /// Height relative to sea level, m (negative = sea depth).
    pub elevation_m: f64,
    pub is_land: bool,
    pub temperature_c: f64,
    pub precip_m_yr: f64,
    pub vegetation: f64,
    pub soil_fertility: f64,
    pub sea_fertility: f64,
    pub ground_description: String,
    pub region: usize,
    pub era: String,
    pub species: Vec<InspectedSpecies>,
}

/// Planet-wide scalars needed by the game rules (`rules::World`) and automatic pace.
#[derive(Clone, Copy, Debug, Default)]
pub struct RulesWorldSnapshot {
    pub myr: f64,
    pub biomass: f64,
    pub alive: usize,
    pub complex: usize,
    pub temperature_c: f64,
    pub o2_bar: f64,
    pub co2_ppm: f64,
    pub land_biomass: f64,
    pub fire: f64,
    pub tool_users: f64,
    pub oxygenic_share: f64,
    pub multicellular_share: f64,
    pub flight_share: f64,
    pub land_share: f64,
    pub tool_user_share: f64,
    pub reached_milestones: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Stats {
    pub land_fraction: f64,
    pub continental_fraction: f64,
    pub max_elevation_m: f64,
    pub mean_land_elevation_m: f64,
    pub lake_fraction_of_land: f64,
    pub global_mean_temp_c: f64,
    pub mean_land_precip_m_yr: f64,
    pub itcz_deg: f64,
    pub sea_level_m: f64,
}

/// Per-cell starting fields for a new planet, from the noise generator or a
/// scenario.
#[derive(Clone, Debug, Default)]
pub struct InitialFields {
    /// Meters relative to the sea-level datum.
    pub elevation: Vec<f64>,
    /// Crustal thickening rate, m/yr.
    pub uplift: Vec<f64>,
    /// Plates, crust age, continents and thickness; whatever is left out is
    /// derived from elevation (see `Tectonics::from_fields`).
    pub plates: PlateFields,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct World {
    pub mesh: Mesh,
    pub params: Params,
    pub seed: u32,
    /// Meters relative to the sea-level datum.
    pub elevation: Vec<f64>,
    /// Crustal thickening rate, m/yr, from tectonics and plumes. The surface
    /// rises by the isostatic share of it (~15 %).
    pub uplift: Vec<f64>,
    pub flow: Flow,
    /// Climate interpolated to the terrain mesh.
    pub climate: ClimateFields,
    /// The climate itself, on its own (coarser) mesh.
    pub climate_grid: ClimateGrid,
    pub plates: Tectonics,
    pub area_m2: Vec<f64>,
    pub spacing_km: f64,
    pub time_yr: f64,
    steps: u64,
    tectonic_clock_yr: f64,
    runoff: Vec<f64>,
    /// Open-water evaporation per cell if it held a lake, m³/yr.
    lake_evaporation: Vec<f64>,
    /// Minimum runoff for erosion only (flash floods), m³/yr per cell.
    erosive_floor: Vec<f64>,
    scratch: Vec<f64>,
    /// Net thickness added (+) or removed (−) by surface processes, m. Rides
    /// with the crust and is compensated flexurally.
    pub surface_load: Vec<f64>,
    #[serde(skip)]
    pub timings: Timings,
    surface_change: Vec<f64>,
    pre_incision: Vec<f64>,
    /// Sediment carried past the shelf into the deep ocean, m³ (cumulative).
    pub sediment_to_deep_ocean_m3: f64,
    /// Ocean water volume at creation, m³. Sea level holds
    /// `ocean_volume_factor` times this.
    pub initial_ocean_volume_m3: f64,
    /// Water delivered by comets since creation, m³ (adds to the oceans).
    pub delivered_water_m3: f64,
    /// Impact dust lofted since the last climate update, kg.
    impact_dust_kg: f64,
    /// Carbon and water cycles.
    pub geochem: GeochemState,
    /// Nutrient indices, 0–1: soil on land, water at sea.
    pub soil_fertility: Vec<f64>,
    pub sea_fertility: Vec<f64>,
    /// Every impact so far, oldest first.
    pub impacts: Vec<Impact>,
    /// Impacts queued by the player, applied next step.
    pending_impacts: Vec<Impact>,
    rng: Rng,
    /// Life: lineages on ecoregions.
    pub life: Evolution,
    /// Climate cell → ecoregion.
    climate_region: Vec<u32>,
    /// Stream-power erodibility relative to bare rock, per cell (roots
    /// protect, burrowers loosen).
    pub erodibility: Vec<f64>,
    /// The player's credits (the game layer prices; the sim only keeps them).
    pub ledger: crate::game::Ledger,
    /// Coast type per shoreline cell, from the climate, rivers and relief.
    /// Derived, so not saved: it is recomputed with the next climate update
    /// and on snapshot load.
    #[serde(skip)]
    pub coast: crate::coast::Coast,
}

use crate::noise::smoothstep;

/// Coasts are reclassified every this many climate updates (they are only
/// drawn, and change slowly).
const COAST_EVERY_UPDATES: u64 = 5;

/// The most extra sunlight a dust veil can reflect, however thick: beyond
/// this, more dust darkens the sky without brightening the planet further.
const DUST_VEIL_MAX_ALBEDO: f64 = 0.5;

/// Life's view of the physics, borrowing the world's fields individually so
/// `world.life` stays free to mutate.
macro_rules! environment {
    ($w:expr, $vent:expr, $plumes:expr, $omega:expr) => {
        Environment {
            mesh: &$w.mesh,
            elevation: &$w.elevation,
            sea: $w.params.sea_level_m,
            temperature_c: &$w.climate.temperature_c,
            precip_m_yr: &$w.climate.precip_m_yr,
            soil_fertility: &$w.soil_fertility,
            sea_fertility: &$w.sea_fertility,
            vent: $vent,
            plumes: $plumes,
            plate: &$w.plates.plate,
            plate_omega: $omega,
            ice_temp_c: $w.params.climate.ice_temp_c,
            o2_bar: $w.params.climate.o2_bar.get(),
            radius_m: $w.params.radius_m,
        }
    };
}

impl World {
    /// A fresh planet: noise continents, ridged starting mountain belts, plates.
    pub fn new(level: u32, seed: u32, params: Params) -> Self {
        let mesh = Mesh::icosphere(level);
        let fields = Self::noise_fields(&mesh, seed, &params);
        Self::assemble(mesh, fields, seed, params)
    }

    /// The generator's starting fields: noise continents with ocean floor
    /// aged by depth, and ridged mountain belts as uplift.
    pub fn noise_fields(mesh: &Mesh, seed: u32, params: &Params) -> InitialFields {
        let n = mesh.len();
        let g = &params.generation;
        let continents = Noise::new(seed);
        let belts = Noise::new(seed ^ 0x9e37_79b9);

        let raw: Vec<f64> = mesh
            .pos
            .par_iter()
            .map(|&p| {
                // Compress z so features stretch north–south.
                let q = [p[0], p[1], p[2] / g.meridional_stretch.max(1e-3)];
                continents.fbm(scale(q, g.continent_freq), g.continent_octaves)
                    + g.macro_weight * continents.fbm(scale(q, g.macro_freq), g.macro_octaves)
            })
            .collect();
        let mut sorted = raw.clone();
        sorted.sort_by(f64::total_cmp);
        let q = sorted[((1.0 - g.land_fraction).clamp(0.0, 1.0) * (n - 1) as f64) as usize];
        let vmax = sorted[n - 1];
        let sea = params.sea_level_m;

        let ocean_cells = sorted.partition_point(|&x| x <= q).max(1);
        let elevation: Vec<f64> = raw
            .iter()
            .map(|&v| {
                let d = v - q;
                if d > 0.0 {
                    sea + g.land_relief_m * (d / (vmax - q)).powf_d(g.land_relief_exp)
                } else {
                    // Rank among ocean cells: 0 = deepest noise (mid-ocean),
                    // 1 = next to the coast. Invert the triangular area–age
                    // distribution so ages run young at mid-ocean ridges to
                    // old along the coasts.
                    let u = (sorted.partition_point(|&x| x < v) as f64 / ocean_cells as f64).clamp(0.0, 1.0);
                    let age = g.initial_ocean_max_age_myr * (1.0 - (1.0 - u).sqrt());
                    Tectonics::ocean_floor(&params.tectonics, sea, age)
                }
            })
            .collect();

        let uplift: Vec<f64> = mesh
            .pos
            .par_iter()
            .zip(&raw)
            .map(|(&p, &v)| {
                let belt = smoothstep(g.belt_lo, g.belt_hi, belts.ridged(scale(p, g.belt_freq), g.belt_octaves));
                let land = smoothstep(-0.05, 0.2, (v - q) / (vmax - q));
                g.background_uplift_m_yr + g.belt_uplift_m_yr * belt * belt * land
            })
            .collect();
        InitialFields { elevation, uplift, plates: PlateFields::default() }
    }

    /// Build a planet from starting fields on `mesh`: plates, climate
    /// spin-up, life. Every way of making a world (generator, scenario) ends
    /// here.
    pub fn assemble(mesh: Mesh, fields: InitialFields, seed: u32, params: Params) -> Self {
        let n = mesh.len();
        let level = mesh.level;
        let InitialFields { elevation, uplift, plates } = fields;
        assert_eq!(elevation.len(), n, "elevation has {} cells, mesh has {n}", elevation.len());
        assert_eq!(uplift.len(), n, "uplift has {} cells, mesh has {n}", uplift.len());
        let sea = params.sea_level_m;

        let r2 = params.radius_m * params.radius_m;
        let area_m2: Vec<f64> = mesh.area.iter().map(|a| a * r2).collect();
        let spacing_km = mesh.mean_spacing() * params.radius_m / 1000.0;
        let plates = Tectonics::from_fields(&mesh, &elevation, sea, &params.tectonics, params.radius_m, seed as u64, plates);
        let life = Evolution::new(&mesh, &params.evolution, seed as u64);
        let climate_grid = ClimateGrid::new(&mesh, level.saturating_sub(params.climate_level_offset));
        let climate_region = climate_grid.mesh.pos.iter().map(|&x| life.region_of(x) as u32).collect();

        let mut world = World {
            flow: Flow::new(n),
            climate: ClimateFields::default(),
            climate_grid,
            plates,
            mesh,
            params,
            seed,
            elevation,
            uplift,
            area_m2,
            spacing_km,
            time_yr: 0.0,
            steps: 0,
            tectonic_clock_yr: 0.0,
            runoff: vec![0.0; n],
            lake_evaporation: vec![0.0; n],
            erosive_floor: vec![0.0; n],
            scratch: Vec::new(),
            surface_load: vec![0.0; n],
            timings: Timings::default(),
            surface_change: vec![0.0; n],
            pre_incision: vec![0.0; n],
            sediment_to_deep_ocean_m3: 0.0,
            initial_ocean_volume_m3: 0.0,
            delivered_water_m3: 0.0,
            impact_dust_kg: 0.0,
            geochem: GeochemState::default(),
            soil_fertility: vec![0.5; n],
            sea_fertility: vec![0.5; n],
            impacts: Vec::new(),
            pending_impacts: Vec::new(),
            rng: Rng::new(seed as u64 ^ 0x1a9_ac75),
            life,
            climate_region,
            erodibility: vec![1.0; n],
            ledger: crate::game::Ledger::default(),
            coast: crate::coast::Coast::default(),
        };
        world.initial_ocean_volume_m3 = world.ocean_volume_at(world.params.sea_level_m);
        let spinup = world.params.climate.spinup_iterations;
        world.update_climate(spinup);
        world.update_fertility();
        // Seed life into that climate, then let the climate see its cover.
        {
            let vent = world.vent_field();
            let (plumes, omega) = world.plate_inputs();
            let ep = world.params.evolution.clone();
            let env = environment!(world, &vent, &plumes, &omega);
            world.life.seed(&ep, &env);
        }
        // The founders' traits were never "discovered" here: no reward.
        world.ledger.discoveries_paid = world.life.discovered;
        world.apply_life();
        world.update_climate((spinup / 4).max(1));
        world.update_fertility();
        world.update_erodibility();
        world.route();
        world.update_coast();
        world
    }

    /// Reclassify the shoreline from the current climate, rivers and relief.
    pub fn update_coast(&mut self) {
        let reef = self.life.reef_life(&self.params.evolution);
        let input = crate::coast::CoastInputs {
            mesh: &self.mesh,
            elevation: &self.elevation,
            sea: self.params.sea_level_m,
            radius_m: self.params.radius_m,
            wind: &self.climate.wind,
            temperature_c: &self.climate.temperature_c,
            precip_m_yr: &self.climate.precip_m_yr,
            discharge: &self.flow.discharge,
            receiver: &self.flow.receiver,
            vegetation: &self.climate.vegetation,
            reef_life: Some(&reef),
        };
        self.coast = crate::coast::classify(&self.params.coast, &input);
    }

    /// Hydrothermal activity per cell: spreading ridges and arcs.
    fn vent_field(&self) -> Vec<f64> {
        use crate::tectonics::Boundary;
        self.plates
            .boundary
            .iter()
            .map(|b| match b {
                Boundary::Spreading | Boundary::IslandArc => 1.0,
                Boundary::Subduction => 0.5,
                _ => 0.0,
            })
            .collect()
    }

    fn plate_inputs(&self) -> (Vec<crate::mesh::V3>, Vec<crate::mesh::V3>) {
        (self.plates.plumes.iter().map(|p| p.pos).collect(), self.plates.plates.iter().map(|p| p.omega).collect())
    }

    /// Advance life by `dt_yr` and let it change the air.
    fn evolve(&mut self, dt_yr: f64) {
        let vent = self.vent_field();
        let (plumes, omega) = self.plate_inputs();
        let ep = self.params.evolution.clone();
        {
            let env = environment!(self, &vent, &plumes, &omega);
            self.life.step(&ep, &env, dt_yr);
        }
        // Gases. Oxygen is a stock: oxygenic life releases it, and so does
        // buried wood (its carbon never takes the oxygen back). Reduced
        // volcanic gases and the weathering of freshly exposed reduced rock
        // (organic carbon, sulfides) use it up, so its sink follows the
        // planet's volcanism and erosion, both relative to Earth today. On
        // an Earth-like planet the sinks turn the stock over once per
        // `o2_residence_myr`, and the steady level is `o2_bar_per_biomass ×
        // oxygenic + o2_per_coal × coal`; more volcanism or more eroding
        // mountains draw it down. The sink is taken implicitly. Methane's
        // short lifetime puts it at balance at once, far higher in anoxic
        // air.
        let t = self.life.totals;
        let c = ep.coupling.clamp(0.0, 1.0);
        let g = &self.geochem;
        let relative = |x: f64| if x > 0.0 { x } else { 1.0 };
        let v = ep.o2_volcanic_share.clamp(0.0, 1.0);
        let per_yr = 1.0 / (ep.o2_residence_myr.max(1e-6) * 1e6);
        let sink = per_yr * (v * relative(g.outgassing_now) + (1.0 - v) * relative(g.exposure_now));
        let source = per_yr * (ep.o2_bar_per_biomass * t.oxygenic + ep.o2_per_coal * t.coal);
        let cp = &mut self.params.climate;
        cp.o2_bar = (cp.o2_bar + c * dt_yr * In::new(source)) / (1.0 + c * dt_yr * sink);
        let ch4_target = ep.ch4_abiotic_ubar + ep.ch4_ubar_per_biomass * t.methanogens / (1.0 + cp.o2_bar.get() / ep.ch4_o2_half_bar.max(1e-12));
        cp.ch4_ubar += c * (In::new(ch4_target) - cp.ch4_ubar);
        self.apply_life();
        self.update_erodibility();
    }

    /// Hand life's cover and pigment to the climate grid.
    fn apply_life(&mut self) {
        let c = self.params.evolution.coupling.clamp(0.0, 1.0);
        let life = &self.life;
        let clim = &mut self.climate_grid.climate;
        clim.life_cover = self.climate_region.iter().map(|&r| 1.0 - c + c * life.cover[r as usize]).collect();
        clim.life_albedo = self.climate_region.iter().map(|&r| c * life.albedo[r as usize]).collect();
    }

    fn update_erodibility(&mut self) {
        let ep = &self.params.evolution;
        let c = ep.coupling.clamp(0.0, 1.0);
        let (veg, owner, burrow) = (&self.climate.vegetation, &self.life.owner, &self.life.burrow);
        self.erodibility.par_iter_mut().enumerate().for_each(|(i, k)| {
            let v = veg.get(i).copied().unwrap_or(0.0);
            let b = burrow[owner[i] as usize];
            *k = (1.0 - c * ep.erosion_protection * v) * (1.0 + c * ep.burrow_erodibility * b);
        });
    }

    /// Returns the wall time of its parts (basin depths, the grid's update,
    /// the fine-mesh water fields) for `Timings::climate_parts`.
    fn update_climate(&mut self, iterations: usize) -> (Duration, Duration, Duration) {
        let t0 = Instant::now();
        let p = &self.params;
        let sea = p.sea_level_m;
        let basin: Vec<f64> = (0..self.mesh.len())
            .map(|i| if self.elevation[i] > sea { self.flow.basin_depth(i, &self.elevation) } else { 0.0 })
            .collect();
        let t1 = Instant::now();
        self.climate =
            self.climate_grid.update(&p.climate, &self.mesh, &self.elevation, &basin, sea, p.radius_m, iterations);
        let t2 = Instant::now();
        let (runoff, area, floor) = (&self.climate.runoff_m_yr, &self.area_m2, p.min_erosive_runoff_m_yr);
        self.runoff.par_iter_mut().enumerate().for_each(|(i, r)| *r = runoff[i] * area[i]);
        let elev = &self.elevation;
        self.erosive_floor
            .par_iter_mut()
            .enumerate()
            .for_each(|(i, f)| *f = if elev[i] > sea { floor * area[i] } else { 0.0 });
        let temp = &self.climate.temperature_c;
        self.lake_evaporation
            .par_iter_mut()
            .enumerate()
            .for_each(|(i, e)| *e = p.climate.lake_evaporation_m_yr(temp[i]) * area[i]);
        (t1 - t0, t2 - t1, t2.elapsed())
    }

    fn route(&mut self) {
        let p = &self.params;
        let lakes = erosion::LakeBalance {
            erosive_floor_m3_yr: &self.erosive_floor,
            evaporation_m3_yr: &self.lake_evaporation,
            flood_bucket_m: p.flood_bucket_m,
            min_depth_m: p.lake_min_depth_m,
        };
        erosion::route(&self.mesh, &self.elevation, p.sea_level_m, &self.runoff, lakes, p.radius_m, p.fill_epsilon_m, &mut self.flow);
    }

    /// Surface knobs rescaled to this mesh's spacing.
    fn scaled_surface(&self) -> (f64, f64) {
        let p = &self.params;
        let r = (self.spacing_km / p.reference_spacing_km).max(1e-6);
        (p.threshold_slope * r.powf_d(-p.threshold_slope_scale_exp), p.kappa_m2_per_yr * r.powf_d(p.kappa_scale_exp))
    }

    /// Advance by `dt` years with all phases enabled (see [`World::step_with`]).
    pub fn step(&mut self, dt: f64) {
        self.step_with(dt, StepOptions::default());
    }

    /// Advance by `dt` years, running only the phases enabled in `opts`:
    /// 1. Crust thickens; the surface rises by its buoyancy (local Airy).
    /// 2. Rivers incise and deposit; hillslopes diffuse; landslides (`opts.erosion`);
    ///    impacts (`opts.impacts`).
    /// 3. Those surface loads change crustal thickness, and the isostatic
    ///    response spreads flexurally and relaxes on the mantle's timescale.
    /// 4. Plates move when their clock is due (`opts.tectonics`).
    /// 5. The climate, life and (when `opts.coast`) coasts update on schedule.
    /// 6. Water is re-routed, so `flow` always matches the current surface.
    pub fn step_with(&mut self, dt: f64, opts: StepOptions) {
        let mut clock = Instant::now();
        let mut lap = |slot: &mut Duration| {
            let now = Instant::now();
            *slot += now - clock;
            clock = now;
        };
        let mut timings = self.timings;
        let p = &self.params;
        let tp = &p.tectonics;
        let (s_crit, kappa) = self.scaled_surface();
        let sea = p.sea_level_m;

        // Thickened crust rises over its own root (local Airy). Crust past
        // the maximum thickness flows sideways instead. Only surface loads go
        // through flexure below; spreading tectonic thickening flexurally would
        // sink every coast near a mountain belt.
        {
            let (thick, cont) = (&mut self.plates.thickness_m, &self.plates.continental);
            self.elevation
                .par_iter_mut()
                .zip(thick.par_iter_mut())
                .zip(&self.uplift)
                .enumerate()
                .for_each(|(i, ((h, t), &u))| {
                    let room = (1.0 - *t / tp.max_crust_thickness_m).clamp(0.0, 1.0);
                    let before = tp.isostatic_elevation(*t, cont[i], sea);
                    *t += u * room * dt;
                    // Delamination: thick roots drip away.
                    if cont[i] && *t > tp.delamination_thickness_m {
                        let lose = 1.0 - (-tp.delamination_rate_per_myr * dt / 1e6).exp_d();
                        *t -= (*t - tp.delamination_thickness_m) * lose;
                    }
                    *h += tp.isostatic_elevation(*t, cont[i], sea) - before;
                });
        }
        crate::tectonics::apply_crustal_flow(
            &self.mesh,
            tp,
            sea,
            &mut self.elevation,
            &mut self.plates.thickness_m,
            &self.plates.continental,
            dt,
        );
        self.surface_change.copy_from_slice(&self.elevation);
        lap(&mut timings.crust);

        if opts.erosion {
            self.pre_incision.copy_from_slice(&self.elevation);
            erosion::stream_power(&mut self.elevation, &self.flow, sea, p.k_fluvial, &self.erodibility, p.m_exp, dt);
            let dep = erosion::Deposition {
                g: p.deposition_g,
                alluvial_slope: p.alluvial_slope
                    * (self.spacing_km / p.reference_spacing_km).max(1e-6).powf_d(-p.threshold_slope_scale_exp),
                marine_depth_m: p.marine_fill_depth_m,
                marine_hops: p.marine_hops,
                lake_trap: p.lake_trap,
                lake_min_depth_m: p.lake_min_depth_m,
            };
            self.sediment_to_deep_ocean_m3 +=
                erosion::deposit(&self.mesh, &mut self.elevation, &self.pre_incision, &self.flow, &self.area_m2, sea, dt, &dep);
            // Wind: deflation of bare dry ground, dust fall downwind and in basins.
            {
                let (src, fall) = (&self.climate.dust_source_m_yr, &self.climate.dust_deposition_m_yr);
                self.elevation.par_iter_mut().enumerate().for_each(|(i, h)| *h += (fall[i] - src[i]) * dt);
            }
            let kappa_marine = p.marine_kappa_m2_per_yr * kappa / p.kappa_m2_per_yr.max(1e-12);
            erosion::diffuse(&self.mesh, &mut self.elevation, &self.area_m2, sea, kappa, kappa_marine, dt, &mut self.scratch);
            erosion::threshold_slopes(&self.mesh, &mut self.elevation, &self.flow.stack, sea, p.radius_m, s_crit);
        }
        if opts.impacts {
            // Bombardment: craters are surface loads (big basins rebound
            // flexurally); comets add water to the oceans.
            // Thick air shields the surface from small bodies (airbursts); every
            // impact lofts dust.
            let pressure = p.climate.surface_pressure_bar();
            let mut arrived = impacts::sample(&p.impacts, &mut self.rng, dt, self.time_yr, pressure);
            arrived.append(&mut self.pending_impacts);
            for imp in &arrived {
                if !imp.airburst {
                    impacts::apply_crater(&self.mesh, &mut self.elevation, &self.params.impacts, imp, self.params.radius_m);
                    // Life near the strike and, by its size, worldwide.
                    let ip = &self.params.impacts;
                    let rim = 0.5 * ip.crater_ratio * imp.diameter_km * 1000.0 / self.params.radius_m;
                    self.life.impact(imp.pos, imp.diameter_km, imp.comet, rim * ip.local_kill_radii, ip);
                }
                self.delivered_water_m3 += imp.water_m3;
                self.impact_dust_kg += imp.mass_kg * self.params.impacts.dust_mass_ratio;
            }
            self.impacts.extend(arrived);
        }
        lap(&mut timings.surface);

        // Surface loads: material removed or added changes crustal thickness,
        // and is tracked separately as the surface load S.
        {
            let forget = (-dt / (p.flexural_memory_myr * 1e6).max(1.0)).exp_d();
            let (thick, load) = (&mut self.plates.thickness_m, &mut self.surface_load);
            let elev = &self.elevation;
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
        {
            let t = &self.plates;
            let load = &self.surface_load;
            let n = self.mesh.len();
            let tectonic: Vec<f64> = (0..n)
                .into_par_iter()
                .map(|i| tp.isostatic_elevation((t.thickness_m[i] - load[i]).max(0.0), t.continental[i], sea))
                .collect();
            let (rc_c, rc_o, rm, rw) =
                (tp.continental_density_kg_m3, tp.oceanic_density_kg_m3, tp.mantle_density_kg_m3, tp.water_density_kg_m3);
            let comp = &mut self.surface_change;
            comp.par_iter_mut().enumerate().for_each(|(i, c)| {
                let rc = if t.continental[i] { rc_c } else { rc_o };
                let ratio = if tectonic[i] + load[i] > sea { rc / rm } else { (rc - rw) / (rm - rw) };
                *c = load[i] * ratio;
            });
            erosion::flexural_filter(&self.mesh, comp, p.flexure_passes, &mut self.scratch);
            let max_depth = sea + tp.max_ocean_depth_m;
            let frac = 1.0 - (-dt / p.mantle_relaxation_yr.max(1.0)).exp_d();
            self.elevation.par_iter_mut().enumerate().for_each(|(i, h)| {
                let thermal = if t.continental[i] { 0.0 } else { Tectonics::ocean_floor(tp, sea, t.age_myr[i]) - max_depth };
                let target = tectonic[i] + load[i] - comp[i] + thermal + t.dynamic_topo[i];
                *h += (target - *h) * frac;
            });
        }
        lap(&mut timings.isostasy);

        if opts.tectonics {
            self.tectonic_clock_yr += dt;
            if p.tectonics.plate_count > 0 && self.tectonic_clock_yr >= p.tectonics.step_yr {
                let tdt = std::mem::take(&mut self.tectonic_clock_yr);
                self.plates.step(
                    &self.mesh,
                    &self.params.tectonics,
                    sea,
                    self.params.radius_m,
                    tdt,
                    &mut self.elevation,
                    &mut self.surface_load,
                    &mut self.uplift,
                    &mut self.scratch,
                );
                // Re-sampling crust onto the nearest cell leaves cell-scale jitter
                // in thickness; raise any lone thin continental cell to its
                // thinnest continental neighbor.
                crate::tectonics::smooth_continental_pits(&self.mesh, &self.plates.continental, &mut self.plates.thickness_m);
                self.water_cycle(tdt);
            }
        }

        lap(&mut timings.tectonics);

        self.steps += 1;
        let every = self.params.climate_every_steps.max(1);
        if self.steps.is_multiple_of(every as u64) {
            let interval_yr = every as f64 * dt;
            let t_carbon = Instant::now();
            self.carbon_cycle(interval_yr);
            self.update_sea_level();
            // Impact dust: a veil that hangs for its residence time, then
            // settles. While aloft its brightening saturates (a thick veil
            // reflects at most `DUST_VEIL_MAX_ALBEDO`, however much more dust
            // is piled in); the interval sees that effect for the share of
            // time the veil was up. Passed on as the steady column that
            // would brighten the planet as much on average.
            let total_area: f64 = self.area_m2.iter().sum();
            let k = self.params.climate.dust_albedo_per_g_m2.max(1e-12);
            let column_g_m2 = self.impact_dust_kg * 1000.0 / total_area;
            let veil = DUST_VEIL_MAX_ALBEDO * (1.0 - (-k * column_g_m2 / DUST_VEIL_MAX_ALBEDO).exp_d());
            let aloft = (self.params.impacts.dust_residence_yr / interval_yr).min(1.0);
            self.climate_grid.climate.impact_dust_g_m2 = veil * aloft / k;
            self.impact_dust_kg = 0.0;
            let iterations = self.params.climate.iterations_per_step;
            timings.climate_parts.carbon += t_carbon.elapsed();
            let (basin, grid, water) = self.update_climate(iterations);
            timings.climate_parts.basin += basin;
            timings.climate_parts.grid += grid;
            timings.climate_parts.water += water;
            let t_fert = Instant::now();
            self.update_fertility();
            timings.climate_parts.fertility += t_fert.elapsed();
            lap(&mut timings.climate);
            self.evolve(interval_yr);
            // Coasts are only drawn, never fed back, so they are classified
            // every few climate updates (they change slowly), and never when
            // `opts.coast` is false (forecast branches).
            if opts.coast && (self.steps / every as u64).is_multiple_of(COAST_EVERY_UPDATES) {
                self.update_coast();
            }
            lap(&mut timings.life);
        }
        lap(&mut timings.climate);
        self.route();
        lap(&mut timings.routing);
        self.timings = timings;
        self.time_yr += dt;
    }

    /// Deep water cycle and escape, once per plate step (`geochem::GeochemState::step_water`).
    fn water_cycle(&mut self, dt_yr: f64) {
        self.geochem.step_water(
            &self.params.geochem,
            crate::geochem::WaterInputs {
                elevation: &self.elevation,
                area_m2: &self.area_m2,
                sea_level_m: self.params.sea_level_m,
                radius_m: self.params.radius_m,
                spread_area_sr: self.plates.spread_area_sr,
                subducted_area_sr: self.plates.subducted_area_sr,
                plume_count: self.plates.plumes.len(),
                global_mean_c: self.climate.global_mean_c,
            },
            dt_yr,
        );
    }

    /// The slow carbon cycle (`geochem::GeochemState::step_carbon`).
    fn carbon_cycle(&mut self, dt_yr: f64) {
        self.geochem.step_carbon(
            &self.params.geochem,
            crate::geochem::CarbonInputs {
                elevation: &self.elevation,
                area_m2: &self.area_m2,
                sea_level_m: self.params.sea_level_m,
                ice_temp_c: self.params.climate.ice_temp_c,
                temperature_c: &self.climate.temperature_c,
                runoff_m_yr: &self.climate.runoff_m_yr,
                vegetation: &self.climate.vegetation,
                life_rock: &self.life.rock,
                life_owner: &self.life.owner,
                life_totals: self.life.totals,
                evolution: &self.params.evolution,
            },
            &mut self.params.climate.co2_ubar,
            dt_yr,
        );
    }

    /// Rough nutrient indices. Soil: weathering (scaled by what the parent
    /// rock has to give, `ground::parent_nutrients`), dust fall, volcanic ash
    /// and fresh sediment, minus leaching by heavy rain. Sea: upwelling, dust
    /// fall and river mouths. Soil fertility scales vegetation.
    fn update_fertility(&mut self) {
        let g = &self.params.geochem;
        let sea = self.params.sea_level_m;
        let c = &self.climate;
        let n = self.mesh.len();
        let land: Vec<usize> = (0..n).filter(|&i| self.elevation[i] > sea).collect();
        let mean_runoff = land.iter().map(|&i| c.runoff_m_yr[i]).sum::<f64>() / land.len().max(1) as f64;
        let mean_cell_runoff = self.runoff.iter().sum::<f64>() / land.len().max(1) as f64;
        let (soil, water): (Vec<f64>, Vec<f64>) = (0..n)
            .into_par_iter()
            .map(|i| {
                let dust = c.dust_deposition_m_yr[i] * 1000.0 * g.fertility_dust;
                if self.elevation[i] > sea {
                    let weathering = g.fertility_weathering
                        * (c.runoff_m_yr[i] / mean_runoff.max(1e-9)).max(0.0).powf_d(g.weathering_runoff_exponent)
                        * ((c.temperature_c[i] - g.fertility_weathering_reference_c.get()) / g.weathering_temp_efold_k.get()).exp_d()
                        // What the rock has to give: basalt rich, quartz sandstone poor.
                        * crate::ground::parent_nutrients(self, i);
                    let ash = g.fertility_ash * self.uplift[i].max(0.0) * 1000.0;
                    let sediment = g.fertility_sediment * self.surface_load[i].max(0.0);
                    let leach = (-g.fertility_leaching * (c.precip_m_yr[i] - g.leaching_threshold_m_yr.get()).max(0.0)).exp_d();
                    ((1.0 - (-(weathering + dust + ash + sediment)).exp_d()) * leach, 0.0)
                } else {
                    let upwelling = g.fertility_upwelling * c.upwelling_k[i];
                    let river = g.fertility_river * self.flow.discharge[i] / mean_cell_runoff.max(1e-9);
                    (0.0, 1.0 - (-(upwelling + dust + river)).exp_d())
                }
            })
            .unzip();
        let floor = g.vegetation_fertility_floor;
        for (v, s) in self.climate.vegetation.iter_mut().zip(&soil) {
            *v *= floor + (1.0 - floor) * s;
        }
        self.soil_fertility = soil;
        self.sea_fertility = water;
    }

    /// Replace the hidden random streams (impacts, evolution). Forecast
    /// branches use this so none of them follows the real timeline.
    pub fn reseed(&mut self, seed: u64) {
        self.rng = Rng::new(seed ^ 0x1a9_ac75);
        self.life.reseed(seed);
    }

    /// Queue an impact for the next step: a random place if `pos` is None.
    pub fn strike(&mut self, pos: Option<crate::mesh::V3>, diameter_km: f64, comet: bool) {
        let pos = pos.unwrap_or_else(|| self.rng.unit_vector());
        let pressure = self.params.climate.surface_pressure_bar();
        self.pending_impacts.push(impacts::impact(&self.params.impacts, pos, diameter_km, comet, self.time_yr, pressure));
    }

    /// The player's hand on the crust: raise (`dh_m` > 0) or lower the ground
    /// around `center` by up to `dh_m`, tapering smoothly to nothing at
    /// `radius_m`. The crust thickens or thins by the amount that floats at
    /// the new height, so isostasy holds the change instead of undoing it;
    /// erosion and the plates take it from there. Returns the cells touched.
    pub fn reshape(&mut self, center: crate::mesh::V3, radius_m: f64, dh_m: f64) -> usize {
        let tp = &self.params.tectonics;
        let sea = self.params.sea_level_m;
        let reach = (radius_m / self.params.radius_m).min(std::f64::consts::PI);
        let cos_reach = reach.cos_d();
        let mut touched = 0;
        for (i, &q) in self.mesh.pos.iter().enumerate() {
            let c = crate::mesh::dot(q, center);
            if c <= cos_reach {
                continue;
            }
            let x = c.clamp(-1.0, 1.0).acos_d() / reach;
            // Smooth bump: 1 at the centre, flat-topped, 0 with zero slope at the edge.
            let w = 0.5 * (1.0 + (std::f64::consts::PI * x).cos_d());
            let cont = self.plates.continental[i];
            let h = self.elevation[i];
            let dh = dh_m * w;
            let dt = tp.thickness_for(h + dh, cont, sea) - tp.thickness_for(h, cont, sea);
            self.plates.thickness_m[i] = (self.plates.thickness_m[i] + dt).max(0.0);
            self.elevation[i] = h + dh;
            touched += 1;
        }
        touched
    }

    /// Set the land within `radius` (radians) of `pos` alight
    /// (`Evolution::ignite`). Returns the biomass lost.
    pub fn ignite(&mut self, pos: crate::mesh::V3, radius: f64) -> f64 {
        let o2 = self.params.climate.o2_bar.get();
        self.life.ignite(&self.params.evolution, pos, radius, o2)
    }

    /// Start a mantle plume (a hotspot) under `pos`: a swell, a burst of
    /// flood basalt from its head, then a long-lived volcanic track as the
    /// plate slides over it. Takes effect at the next plate step.
    pub fn add_plume(&mut self, pos: crate::mesh::V3, strength: f64) {
        let tp = &self.params.tectonics;
        let side = if pos[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
        let drift_axis = crate::mesh::normalize(crate::mesh::cross(pos, side));
        self.plates.plumes.push(crate::tectonics::Plume {
            pos: crate::mesh::normalize(pos),
            age_myr: 0.0,
            lifetime_myr: tp.plume_lifetime_myr,
            strength,
            drift_axis,
        });
    }

    /// Water in the oceans now, m³.
    pub fn ocean_water_m3(&self) -> f64 {
        let g = &self.geochem;
        (self.initial_ocean_volume_m3 * self.params.ocean_volume_factor + self.delivered_water_m3 + g.degassed_m3
            - g.regassed_m3
            - g.escaped_m3)
            .max(0.0)
    }

    /// Volume of water below level `s`, m³.
    fn ocean_volume_at(&self, s: f64) -> f64 {
        // Fixed-size chunks summed in order: parallel but deterministic (see
        // the weathering sum).
        const CHUNK: usize = 4096;
        self.elevation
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
    fn update_sea_level(&mut self) {
        self.params.sea_level_m = self.sea_level_for(self.ocean_water_m3());
    }

    /// The sea level at which the oceans hold `target` m³.
    fn sea_level_for(&self, target: f64) -> f64 {
        let (mut lo, mut hi) = self.elevation.iter().fold((f64::MAX, f64::MIN), |(a, b), &h| (a.min(h), b.max(h)));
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
            let mag: f64 = self.elevation.iter().zip(&self.area_m2).map(|(&h, &a)| h.abs() * a).sum();
            let terms = (self.elevation.len() + VolumeBounds::BUCKETS + 16) as f64;
            move |s: f64| 8.0 * terms * f64::EPSILON * (s.abs() * total + mag)
        };
        let mut bounds = VolumeBounds::new(&self.elevation, &self.area_m2, lo, hi);
        for _ in 0..40 {
            let mid = 0.5 * (lo + hi);
            let e = margin(mid);
            let (mut l, mut u) = bounds.at(mid);
            if l - e < target && target <= u + e && u - l > e && hi - lo < bounds.width / 4.0 {
                bounds = VolumeBounds::new(&self.elevation, &self.area_m2, lo, hi);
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

    /// Structured summary of mesh cell `cell` (climate, ground, and local
    /// species sorted most abundant first).
    pub fn inspect_cell(&self, cell: usize) -> CellInspection {
        let sea = self.params.sea_level_m;
        let elevation_m = self.elevation[cell] - sea;
        let is_land = elevation_m >= 0.0;
        let c = &self.climate;
        let temperature_c = c.temperature_c.get(cell).copied().unwrap_or(f64::NAN);
        let precip_m_yr = c.precip_m_yr.get(cell).copied().unwrap_or(0.0);
        let vegetation = c.vegetation.get(cell).copied().unwrap_or(0.0);
        let soil_fertility = self.soil_fertility.get(cell).copied().unwrap_or(0.0);
        let sea_fertility = self.sea_fertility.get(cell).copied().unwrap_or(0.0);
        let ground_description = if is_land { crate::ground::describe(self, cell) } else { String::new() };
        let life = &self.life;
        let region = life.owner.get(cell).copied().unwrap_or(0) as usize;
        let mut here: Vec<(usize, f32)> = life
            .lineages
            .iter()
            .enumerate()
            .filter(|(_, l)| l.pop.get(region).copied().unwrap_or(0.0) > 0.0)
            .map(|(k, l)| (k, l.pop[region]))
            .collect();
        here.sort_by(|a, b| b.1.total_cmp(&a.1));
        let total: f32 = here.iter().map(|x| x.1).sum::<f32>().max(1e-9);
        let species = here
            .into_iter()
            .map(|(k, pop)| {
                let l = &life.lineages[k];
                let (genus_name, genus_etymology) = life
                    .taxa
                    .get(l.genus as usize)
                    .map(|t| (t.name.clone(), t.etymology.clone()))
                    .unwrap_or_default();
                InspectedSpecies {
                    node: l.node,
                    name: l.name.clone(),
                    description: life.describe(l),
                    habitat: l.habitat,
                    pop,
                    share: pop / total,
                    genus_name,
                    genus_etymology,
                }
            })
            .collect();
        CellInspection {
            cell,
            pos: self.mesh.pos[cell],
            elevation_m,
            is_land,
            temperature_c,
            precip_m_yr,
            vegetation,
            soil_fertility,
            sea_fertility,
            ground_description,
            region,
            era: life.current_era().name,
            species,
        }
    }

    /// Inspect the cell nearest unit direction `pos`.
    pub fn inspect_pos(&self, pos: crate::mesh::V3) -> CellInspection {
        self.inspect_cell(self.mesh.nearest_fast(pos) as usize)
    }

    /// Planet-wide scalars for game rules (`rules::World`) and automatic pace.
    pub fn rules_world_snapshot(&self) -> RulesWorldSnapshot {
        use crate::evolution::innov::{FLIGHT, MULTICELLULAR};
        use crate::traits::bit;
        let life = &self.life;
        let t = life.totals;
        let multi = bit(MULTICELLULAR);
        let flight = bit(FLIGHT);
        let (mut complex, mut multi_bio, mut flight_bio) = (0usize, 0.0f64, 0.0f64);
        for l in &life.lineages {
            if l.innov & multi != 0 {
                if l.biomass > 0.0 {
                    complex += 1;
                }
                multi_bio += l.biomass;
            }
            if l.innov & flight != 0 {
                flight_bio += l.biomass;
            }
        }
        let share = |x: f64| if t.biomass > 0.0 { x / t.biomass } else { 0.0 };
        RulesWorldSnapshot {
            myr: self.time_yr / 1e6,
            biomass: t.biomass,
            alive: t.alive,
            complex,
            temperature_c: self.climate.global_mean_c,
            o2_bar: self.params.climate.o2_bar.get(),
            co2_ppm: self.params.climate.co2_ppm(),
            land_biomass: t.land_biomass,
            fire: t.fire,
            tool_users: t.tool_users,
            oxygenic_share: share(t.oxygenic),
            multicellular_share: share(multi_bio),
            flight_share: share(flight_bio),
            land_share: share(t.land_biomass),
            tool_user_share: share(t.tool_users),
            reached_milestones: life.reached.len(),
        }
    }

    /// Pay rewards for newly reached milestones and newly discovered traits
    /// (`Ledger::pay_new_rewards`).
    pub fn pay_new_rewards(
        &mut self,
        milestone_bonus: impl FnMut(&str, f64) -> f64,
        discovery_bonus: impl FnMut(&crate::traits::TraitSpec, f64) -> f64,
    ) -> Vec<String> {
        self.ledger.pay_new_rewards(&self.life, self.time_yr / 1e6, milestone_bonus, discovery_bonus)
    }

    /// What the rules see when making this world's own traits.
    pub fn life_context(&self, count: u32) -> crate::traits::LifeContext {
        use crate::traits::{LifeContext, TraitName, WorldAtBirth};
        LifeContext {
            seed: self.seed as u64,
            count,
            generated_price: self.params.evolution.generated_price,
            world: WorldAtBirth {
                temperature_c: self.climate.global_mean_c,
                o2_bar: self.params.climate.o2_bar.get(),
                co2_ppm: self.params.climate.co2_ppm(),
                land: self.stats().land_fraction,
                biosphere: self.params.evolution.biosphere.clone(),
            },
            traits: self.life.table().iter().map(TraitName::of).collect(),
            capabilities: crate::traits::capabilities().to_vec(),
        }
    }

    /// Add traits the rules made for this world (once, when it is made);
    /// returns notes on rows refused or repriced (`Evolution::add_generated`).
    pub fn add_generated_traits(&mut self, rows: &[crate::traits::TraitRow]) -> Vec<String> {
        let p = self.params.evolution.clone();
        self.life.add_generated(&p, rows)
    }

    /// What `rules.bodies` is told: the life context, the frames and
    /// marks plates can draw, and this world's own traits.
    pub fn body_context(&self, count: u32) -> crate::bodies::BodyContext {
        use crate::traits::TraitName;
        crate::bodies::BodyContext {
            life: self.life_context(count),
            frames: crate::bodies::frame_infos(),
            marks: crate::bodies::MARKS.iter().map(|m| m.0.to_string()).collect(),
            own_traits: self.life.generated.iter().map(TraitName::of).collect(),
            plans: crate::bodies::plans().iter().map(|p| p.slug.clone()).collect(),
        }
    }

    /// Add body plans and marks the rules made for this world (once, when it
    /// is made); returns notes on those refused.
    pub fn add_bodies(&mut self, b: crate::bodies::WorldBodies) -> Vec<String> {
        self.life.add_bodies(b)
    }

    pub fn stats(&self) -> Stats {
        let sea = self.params.sea_level_m;
        let (mut land_area, mut sum_h, mut sum_p, mut lake_area, mut max_h) = (0.0, 0.0, 0.0, 0.0, f64::MIN);
        let total: f64 = self.area_m2.iter().sum();
        for i in 0..self.mesh.len() {
            let h = self.elevation[i];
            max_h = max_h.max(h - sea);
            if h > sea {
                land_area += self.area_m2[i];
                sum_h += (h - sea) * self.area_m2[i];
                sum_p += self.climate.precip_m_yr[i] * self.area_m2[i];
                if self.flow.lake_fraction[i] > 0.0 {
                    lake_area += self.flow.lake_fraction[i] * self.area_m2[i];
                }
            }
        }
        let per_land = |x: f64| if land_area > 0.0 { x / land_area } else { 0.0 };
        Stats {
            land_fraction: land_area / total,
            continental_fraction: self.plates.continental_fraction(&self.mesh),
            max_elevation_m: max_h,
            mean_land_elevation_m: per_land(sum_h),
            lake_fraction_of_land: per_land(lake_area),
            global_mean_temp_c: self.climate.global_mean_c,
            mean_land_precip_m_yr: per_land(sum_p),
            itcz_deg: self.climate.itcz_deg,
            sea_level_m: sea,
        }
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

    /// The sea-level solve, which decides most bisection steps from bounds,
    /// lands on exactly the level that bisecting on the exact volume does.
    #[test]
    fn sea_level_matches_exact_bisection() {
        let mut w = World::new(4, 5, Params::default());
        for _ in 0..30 {
            w.step(1e5);
        }
        let exact = |w: &World, target: f64| {
            let (mut lo, mut hi) = w.elevation.iter().fold((f64::MAX, f64::MIN), |(a, b), &h| (a.min(h), b.max(h)));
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
            if w.ocean_volume_at(w.elevation.iter().cloned().fold(f64::MIN, f64::max)) < target {
                continue;
            }
            let (got, want) = (w.sea_level_for(target), exact(&w, target));
            assert_eq!(got.to_bits(), want.to_bits(), "target ×{f}: {got} vs {want}");
        }
        // A target exactly at a reachable volume (ties go the same way).
        let at = w.ocean_volume_at(w.params.sea_level_m);
        assert_eq!(w.sea_level_for(at).to_bits(), exact(&w, at).to_bits());
    }

    /// The silicate-weathering thermostat pulls a CO2 spike back toward
    /// balance within a few carbon timescales.
    #[test]
    fn weathering_thermostat_recovers_from_co2_spike() {
        let mut w = World::new(4, 3, Params::default());
        let dt = 1e5;
        // Let the plates settle so the cycle calibrates.
        for _ in 0..300 {
            w.step(dt);
        }
        let baseline = w.params.climate.co2_ubar;
        w.params.climate.co2_ubar = baseline * 8.0;
        for _ in 0..50 {
            w.step(dt);
        }
        let after = w.params.climate.co2_ubar;
        assert!(after < baseline * 2.0, "CO2 did not recover: baseline {baseline:.0}, after {after:.0}");
        assert!(after > baseline * 0.5, "CO2 overshot: baseline {baseline:.0}, after {after:.0}");
    }

    /// Comet water raises the sea; deeper oceans regas faster, pulling back.
    #[test]
    fn comet_water_raises_sea_level() {
        let mut w = World::new(4, 3, Params::default());
        let dt = 1e5;
        for _ in 0..10 {
            w.step(dt);
        }
        let before = w.params.sea_level_m;
        let area: f64 = w.area_m2.iter().sum();
        // A 200 m global layer of water.
        w.delivered_water_m3 += 200.0 * area;
        for _ in 0..5 {
            w.step(dt);
        }
        let rise = w.params.sea_level_m - before;
        assert!(rise > 150.0, "sea rose only {rise:.0} m");
    }

    /// A modern biosphere holds oxygen near Earth's level, keeps the land
    /// green and diversifies.
    #[test]
    fn modern_biosphere_holds_oxygen() {
        let mut w = World::new(4, 3, Params::default());
        let lineages = w.life.lineages.len();
        for _ in 0..400 {
            w.step(1e5);
        }
        let o2 = w.params.climate.o2_bar.get();
        assert!((0.1..0.4).contains(&o2), "O2 {o2:.3} bar");
        assert!(w.life.totals.land_biomass > 0.05, "land life {:.3}", w.life.totals.land_biomass);
        assert!(w.life.lineages.len() > lineages, "no diversification: {}", w.life.lineages.len());
    }

    /// Without life, oxygen decays away and the land is bare.
    #[test]
    fn lifeless_planet_loses_oxygen() {
        let mut params = Params::default();
        params.evolution.biosphere = "lifeless".into();
        let mut w = World::new(4, 3, params);
        for _ in 0..200 {
            w.step(1e5);
        }
        assert!(w.params.climate.o2_bar.get() < 0.02, "O2 {:.3}", w.params.climate.o2_bar);
        let veg = w.climate.vegetation.iter().cloned().fold(0.0, f64::max);
        assert!(veg < 1e-6, "vegetation without plants: {veg}");
    }

    #[test]
    fn facade_methods_match_world_state() {
        let mut w = World::new(3, 7, Params::default());
        let before = w.timings;
        for _ in 0..3 {
            w.step(1e5);
        }
        let per = w.timings.per_step(&before, 3);
        assert!(per.routing <= w.timings.routing);

        let snap = w.rules_world_snapshot();
        assert!((snap.myr - 0.3).abs() < 1e-9);
        assert_eq!(snap.alive, w.life.totals.alive);
        assert_eq!(snap.reached_milestones, w.life.reached.len());
        assert!((0.0..=1.0).contains(&snap.oxygenic_share));
        assert!((0.0..=1.0).contains(&snap.multicellular_share));

        let cell = w.inspect_cell(0);
        assert_eq!(cell.cell, 0);
        assert!((cell.elevation_m - (w.elevation[0] - w.params.sea_level_m)).abs() < 1e-12);
        assert_eq!(cell.is_land, w.elevation[0] >= w.params.sea_level_m);

        let cw = crate::render::coast_weights(&w);
        assert_eq!(cw.len(), w.mesh.len());
        let cc = crate::render::climate_cells(&w);
        assert_eq!(cc.len(), w.mesh.len());

        // `pay_new_rewards` is idempotent once paid.
        let _ = w.pay_new_rewards(|_, _| 10.0, |_, _| 5.0);
        let notes = w.pay_new_rewards(|_, _| 10.0, |_, _| 5.0);
        assert!(notes.is_empty());
    }
}
