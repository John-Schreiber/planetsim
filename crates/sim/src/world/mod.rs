//! The planet state and its time step.

use crate::fields::H;
use std::time::{Duration, Instant};

use rayon::prelude::*;

use crate::climate::ClimateParams;
use crate::climate::grid::{ClimateFields, ClimateGrid};
use crate::dmath::DetMath;
use crate::erosion;
use crate::routing::{self, Flow};
use crate::evolution::{Evolution, EvolutionParams};
use crate::geochem::{GeochemParams, GeochemState};
use crate::impacts::{self, Impact, ImpactParams};
use sim_space::Space;
use crate::rng::Rng;
use crate::tectonics::{TectonicParams, Tectonics};
use crate::units::In;

/// Life's view of the physics, borrowing the world's fields individually so
/// `world.life` stays free to mutate. Defined before submodules so `gen` can
/// invoke it too.
macro_rules! environment {
    ($w:expr, $vent:expr, $plumes:expr, $omega:expr, $ice:expr) => {
        $crate::evolution::Environment {
            space: &$w.space,
            elevation: &$w.fields.values($crate::fields::H.elevation),
            sea: $w.params.sea_level_m,
            temperature_c: &$w.climate.temperature_c,
            precip_m_yr: &$w.climate.precip_m_yr,
            soil_fertility: &$w.fields.values($crate::fields::H.soil_fertility),
            sea_fertility: &$w.fields.values($crate::fields::H.sea_fertility),
            vent: $vent,
            plumes: $plumes,
            plate: &$w.crust.plate,
            plate_omega: $omega,
            ice_cover: $ice,
            o2_bar: $w.params.climate.o2_bar.get(),
            surface_pressure_bar: $w.params.climate.surface_pressure_bar(),
            radius_m: $w.params.radius_m,
        }
    };
}

mod r#gen;
mod tools;
mod view;

pub use r#gen::InitialFields;
pub use view::{CellInspection, InspectedSpecies, RulesWorldSnapshot, Stats};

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
    /// The cryosphere (`crate::cryosphere`).
    pub ice: crate::cryosphere::IceParams,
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
    /// How far seaward sediment can travel before it is lost to the deep ocean, km.
    pub marine_reach_km: f64,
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
    /// Regolith production rate on bare bedrock, m/yr (soil production
    /// function, Heimsath et al. 1997: P = P0 · w · exp(−h / h0)).
    pub regolith_production_m_yr: f64,
    /// Depth over which regolith production falls off (h0), m; also the
    /// thickness at which the ground counts as ~63 % covered.
    pub regolith_depth_m: f64,
    /// Erodibility of ground under thick regolith relative to bedrock.
    pub regolith_erodibility: f64,
    /// Burial depth at which loose regolith/sediment lithifies into rock, m.
    #[serde(default = "default_lithify_depth_m")]
    pub lithify_depth_m: f64,
    /// Weight of exposed rock erodibility `k` on fluvial incision (0 = off).
    #[serde(default = "default_rock_erodibility_weight")]
    pub rock_erodibility_weight: f64,
    /// Ocean water volume relative to the planet's starting ocean. Sea level
    /// is solved so the oceans hold exactly this much water.
    pub ocean_volume_factor: f64,
    /// Cube level of the climate's coarse view (each level is 4× more
    /// nodes). Fixed when the planet is created.
    pub climate_level: u32,
    /// Cube level of the leaves of a new world (6·4^L leaves; 7 ≈ 72 km).
    /// [`World::with_params`] reads it; [`World::new`] takes the level
    /// as an argument. Fixed when the planet is created.
    pub leaf_level: u32,
    /// The base tick, years: what [`World::tick`] advances. Cadences in
    /// `schedule.toml` count these ticks. Older saves predate it.
    #[serde(default = "default_step_yr")]
    pub step_yr: f64,
}

fn default_step_yr() -> f64 {
    Params::rust_defaults().step_yr
}

fn default_lithify_depth_m() -> f64 {
    Params::rust_defaults().lithify_depth_m
}

fn default_rock_erodibility_weight() -> f64 {
    Params::rust_defaults().rock_erodibility_weight
}

impl Default for Params {
    /// The defaults from data: [`Params::rust_defaults`] with every knob's
    /// `default` column from `data/knobs/*.toml` applied (read once, through
    /// `sim_core::data`, so a dev build or a mod can retune them without a
    /// rebuild). A test keeps the embedded TOML equal to the Rust values bit
    /// for bit.
    fn default() -> Self {
        crate::knobs::data_defaults().clone()
    }
}

impl Params {
    /// Enforce that the coarse-view levels (`numerics.climate_level`,
    /// `numerics.gyre_level`, `life.regions_level`) are at most `start_level`
    /// (and `gyre_level <= climate_level`), so those views stay uniform on an
    /// adaptive tree (0d plan §3.2).
    pub fn check_levels(&self, start_level: u32) -> Result<(), String> {
        if self.climate_level > start_level {
            return Err(format!(
                "numerics.climate_level ({}) exceeds start leaf level ({start_level})",
                self.climate_level
            ));
        }
        if self.climate.gyre_level > start_level {
            return Err(format!(
                "numerics.gyre_level ({}) exceeds start leaf level ({start_level})",
                self.climate.gyre_level
            ));
        }
        if self.climate.gyre_level > self.climate_level {
            return Err(format!(
                "numerics.gyre_level ({}) exceeds numerics.climate_level ({})",
                self.climate.gyre_level, self.climate_level
            ));
        }
        if self.evolution.region_level > start_level {
            return Err(format!(
                "life.regions_level ({}) exceeds start leaf level ({start_level})",
                self.evolution.region_level
            ));
        }
        Ok(())
    }

    /// The built-in values: the schema's fallback, and what the TOML
    /// defaults are checked against (`knobs::tests`). Fields that are not
    /// knobs (lists, names, flags) only have these.
    pub fn rust_defaults() -> Self {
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
            ice: crate::cryosphere::IceParams::default(),
            k_fluvial: 5e-5,
            m_exp: 0.4,
            kappa_m2_per_yr: 20.0,
            marine_kappa_m2_per_yr: 0.05,
            min_erosive_runoff_m_yr: 0.08,
            threshold_slope: 0.1,
            deposition_g: 1.0,
            alluvial_slope: 2e-3,
            marine_fill_depth_m: 30.0,
            marine_reach_km: 500.0,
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
            ocean_volume_factor: 1.0,
            regolith_production_m_yr: 7.7e-5,
            regolith_depth_m: 0.5,
            regolith_erodibility: 1.0,
            lithify_depth_m: 200.0,
            rock_erodibility_weight: 0.5,
            climate_level: 5,
            leaf_level: 7,
            step_yr: 1e5,
        }
    }
}

/// What a node asks of one particle's column in `World::update_regolith`.
#[derive(Clone, Copy)]
pub(crate) struct RegolithReq {
    k: u32,
    pa: f64,
    /// Weathering and erosion asked of the column, m (0 = none).
    weath: f64,
    erode: f64,
    lith: f32,
    /// Material, with the layer's `Beds` in the high 16 bits.
    lith_mat: u32,
}

/// A step of `World::update_regolith`'s budget replay.
#[derive(Clone, Copy)]
pub(crate) enum RegolithStep {
    Basement { weathered_m3: f64, stripped_m3: f64 },
    Req,
}

/// What came of one request.
#[derive(Clone, Copy, Default)]
pub(crate) struct RegolithDone {
    weath_col: f64,
    erode_col: f64,
    lith_pushed: bool,
}

/// Buffers `World::update_regolith` keeps between ticks (a fresh allocation
/// of this size every tick costs more in page faults than the work).
#[derive(Clone, Default)]
pub(crate) struct RegolithScratch {
    reqs: Vec<RegolithReq>,
    steps: Vec<RegolithStep>,
    start: Vec<u32>,
    fill: Vec<u32>,
    order: Vec<u32>,
    pos_of: Vec<u32>,
    done: Vec<RegolithDone>,
    leaf: LeafBufs,
}

/// Per-leaf buffers of `World::update_regolith`.
#[derive(Clone, Default)]
struct LeafBufs {
    elev: Vec<f64>,
    reg: Vec<f64>,
    clay: Vec<f64>,
    sand: Vec<f64>,
    coarse: Vec<f64>,
    salt: Vec<f64>,
    weath: Vec<f64>,
    bed: Vec<f64>,
    lith: Vec<f64>,
    lith_mat: Vec<u32>,
    /// Regolith eroded and deposited at each leaf, m³.
    eroded_m3: Vec<f64>,
    deposited_m3: Vec<f64>,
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
    /// Applying a planned refinement pass at the tick boundary (waiting on the
    /// background geometry builder if needed, plus remapping state).
    pub refine_apply: Duration,
    /// Of `refine_apply`, the time spent waiting on the background builder.
    pub refine_wait: Duration,
    /// Planning the next refinement pass (signals and decisions).
    pub refine_plan: Duration,
    /// Parts of `climate` (wall time, accumulated): the carbon cycle, sea
    /// level and impact dust; closed-basin depths for dust; the climate
    /// grid's update (regridding plus `Climate::update`, whose own phases
    /// are in `Climate::timings`); fine-space water fields; fertility.
    pub climate_parts: ClimateParts,
    /// Parts of `surface` (wall time, accumulated).
    pub surface_parts: SurfaceParts,
}

/// See `Timings::surface_parts`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SurfaceParts {
    /// Pre-incision copy and the erodibility with regolith cover.
    pub prep: Duration,
    pub stream_power: Duration,
    pub deposit: Duration,
    /// Wind deflation and dust fall.
    pub dust: Duration,
    pub diffuse: Duration,
    pub threshold: Duration,
    /// `update_regolith`.
    pub regolith: Duration,
    pub impacts: Duration,
}

/// See `Timings::climate_parts`.
#[derive(Clone, Copy, Debug, Default)]
pub struct ClimateParts {
    pub carbon: Duration,
    pub basin: Duration,
    pub grid: Duration,
    pub water: Duration,
    pub fertility: Duration,
    /// The cryosphere's run (`World::step_ice`).
    pub cryosphere: Duration,
    /// The seasons (`climate::seasons`), inside `grid`.
    pub seasons: Duration,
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
            refine_apply: d(self.refine_apply, before.refine_apply),
            refine_wait: d(self.refine_wait, before.refine_wait),
            refine_plan: d(self.refine_plan, before.refine_plan),
            climate_parts: ClimateParts {
                carbon: d(self.climate_parts.carbon, before.climate_parts.carbon),
                basin: d(self.climate_parts.basin, before.climate_parts.basin),
                grid: d(self.climate_parts.grid, before.climate_parts.grid),
                water: d(self.climate_parts.water, before.climate_parts.water),
                fertility: d(self.climate_parts.fertility, before.climate_parts.fertility),
                cryosphere: d(self.climate_parts.cryosphere, before.climate_parts.cryosphere),
                seasons: d(self.climate_parts.seasons, before.climate_parts.seasons),
            },
            surface_parts: SurfaceParts {
                prep: d(self.surface_parts.prep, before.surface_parts.prep),
                stream_power: d(self.surface_parts.stream_power, before.surface_parts.stream_power),
                deposit: d(self.surface_parts.deposit, before.surface_parts.deposit),
                dust: d(self.surface_parts.dust, before.surface_parts.dust),
                diffuse: d(self.surface_parts.diffuse, before.surface_parts.diffuse),
                threshold: d(self.surface_parts.threshold, before.surface_parts.threshold),
                regolith: d(self.surface_parts.regolith, before.surface_parts.regolith),
                impacts: d(self.surface_parts.impacts, before.surface_parts.impacts),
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

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct World {
    pub space: Space,
    pub params: Params,
    pub seed: u32,
    /// The stored per-leaf fields (`crate::fields`: elevation, uplift,
    /// surface load, fertility, erodibility), with their tendencies. Saved
    /// by id; declarations are rebuilt on load (`restore_fields`).
    pub fields: sim_space::FieldSet,
    pub flow: Flow,
    /// Climate interpolated to the terrain space.
    pub climate: ClimateFields,
    /// Per-tick tendency of `climate` when climate solves on a multi-tick cadence.
    #[serde(default)]
    pub(crate) climate_tendency: crate::climate::grid::ClimateTendency,
    /// The climate itself, on its own (coarser) space.
    pub climate_grid: ClimateGrid,
    /// The plates, on their own crust grid (`crate::crust`).
    pub plates: Tectonics,
    /// Qualified material ids (`ns:id`) in handle order at the time this world
    /// was created/saved, so snapshot loads remap `RockLayer::material` by name
    /// when `materials.toml` rows or mods change (0e step E1).
    pub material_names: Vec<String>,
    /// Accounting of rock-column and loose-regolith volume across all sources
    /// and sinks (0e step E2; `docs/port-plan-0d0e.md` §4.1).
    pub rock_budget: crate::columns::RockMassBudget,
    /// The crust grid: its space and the transfer to the leaves.
    pub crust_grid: crate::crust::CrustGrid,
    /// The crust per leaf, as the plates left it (what everything outside
    /// `tectonics` reads).
    pub crust: crate::crust::Crust,
    /// The cryosphere's derived output and totals (the ice itself is the
    /// stored field `core:ice`).
    pub cryosphere: crate::cryosphere::Cryosphere,
    /// Cached level-7 coarse view for coast fetch and shelf width on refined
    /// trees (rebuilt on demand on load and updated on refinement apply).
    #[serde(skip)]
    pub(crate) coast_view: Option<sim_space::CoarseView>,
    /// Stored start leaf level (coarsening floor; returned by [`World::level`]).
    pub(crate) start_level: u8,
    /// Pending refinement plan decided on the previous tick, applied at the
    /// next tick boundary (saved in snapshots so reload replays identically).
    pub(crate) pending_plan: Option<sim_space::Plan>,
    /// True on forecast clones so they never refine or spawn builder threads.
    pub(crate) refine_frozen: bool,
    /// Optional leaf-budget override (`Some(0)` disables refinement).
    pub(crate) refine_budget_override: Option<u64>,
    /// Dedicated background thread building geometry for `pending_plan`.
    #[serde(skip)]
    pub(crate) refine_worker: crate::refine::RefinementWorker,
    /// Incremented every time a refinement pass replaces `self.space`.
    #[serde(skip)]
    pub(crate) space_gen: u64,
    pub area_m2: Vec<f64>,
    pub spacing_km: f64,
    pub time_yr: f64,
    steps: u64,
    /// Which processes run on which tick (`schedule.toml`); saved, so a
    /// loaded game continues the same rotation.
    pub schedule: sim_space::Scheduler,
    /// Impact dust (kg/m²) the climate saw that life hasn't yet.
    life_dust_kg_m2: f64,
    /// The last tick's discrete changes (`crate::changes`); rebuilt every
    /// tick, not saved. Readers that skip ticks collect them per tick.
    #[serde(skip)]
    pub changes: Vec<crate::changes::Change>,
    pub(crate) runoff: Vec<f64>,
    /// Open-water evaporation per cell if it held a lake, m³/yr.
    pub(crate) lake_evaporation: Vec<f64>,
    /// Minimum runoff for erosion only (flash floods), m³/yr per cell.
    pub(crate) erosive_floor: Vec<f64>,
    pub(crate) scratch: Vec<f64>,
    /// A value per face (`Space::all_neighbours`), for the surface passes.
    #[serde(skip)]
    pub(crate) per_face: Vec<f64>,
    #[serde(skip)]
    pub(crate) regolith_scratch: RegolithScratch,
    #[serde(skip)]
    pub(crate) tec_scratch: crate::columns::TecScratch,
    #[serde(skip)]
    pub timings: Timings,
    /// Distances to the sea for the seasons, repaired where the coast
    /// moves (not saved: a function of the heights).
    #[serde(skip)]
    pub(crate) sea_distance: crate::climate::seasons::SeaDistance,
    pub(crate) surface_change: Vec<f64>,
    pub(crate) pre_incision: Vec<f64>,
    /// Lowering of the surface by surface processes in the last tick, m/yr
    /// (erosion positive, deposition negative): `core:erosion_rate`.
    /// Derived each tick, not saved.
    #[serde(skip)]
    pub erosion_rate: Vec<f64>,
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
    /// Every impact so far, oldest first.
    pub impacts: Vec<Impact>,
    /// Impacts queued by the player, applied next step.
    pending_impacts: Vec<Impact>,
    rng: Rng,
    /// Life: lineages on ecoregions.
    pub life: Evolution,
    /// Climate node → life region (its ancestor at the region level, or
    /// the region holding it when regions are finer): rebuilt on load.
    #[serde(skip)]
    pub(crate) climate_region: Vec<u32>,
    /// The player's credits (the game layer prices; the sim only keeps them).
    pub ledger: crate::game::Ledger,
    /// Coast type per shoreline cell, from the climate, rivers and relief.
    /// Derived, so not saved: it is recomputed with the next climate update
    /// and on snapshot load.
    #[serde(skip)]
    pub coast: crate::coast::Coast,
}

/// Climate node → life region: key arithmetic on the shared tree (each
/// node's sample lies in exactly one region).
pub(crate) fn climate_regions(grid: &ClimateGrid, life: &Evolution) -> Vec<u32> {
    grid.space().samples().iter().map(|&x| life.region_of(x) as u32).collect()
}


/// The most extra sunlight a dust veil can reflect, however thick: beyond
/// this, more dust darkens the sky without brightening the planet further.
const DUST_VEIL_MAX_ALBEDO: f64 = 0.5;

/// Read and write accessors of the stored fields (`crate::fields`).
macro_rules! field_access {
    ($($name:ident, $name_mut:ident;)*) => {
        $(
            #[doc = concat!("The stored field `core:", stringify!($name), "` (see `crate::fields`).")]
            pub fn $name(&self) -> &[f64] {
                self.fields.values(crate::fields::h().$name)
            }
            #[doc = concat!("`core:", stringify!($name), "`, writable.")]
            pub fn $name_mut(&mut self) -> &mut [f64] {
                self.fields.values_mut(crate::fields::h().$name)
            }
        )*
    };
}

impl World {
    field_access! {
        elevation, elevation_mut;
        uplift, uplift_mut;
        surface_load, surface_load_mut;
        soil_fertility, soil_fertility_mut;
        sea_fertility, sea_fertility_mut;
        erodibility, erodibility_mut;
        ice, ice_mut;
        regolith, regolith_mut;
    }

    /// Rebuild the field declarations after a snapshot load: declare the
    /// stored fields afresh and take the saved values by id.
    pub(crate) fn restore_fields(&mut self) -> Result<(), String> {
        let saved = std::mem::take(&mut self.fields);
        let mut fs = crate::fields::new_set_with_data(self.space.len());
        let missing = fs.adopt_saved(saved)?;
        if !missing.is_empty() {
            eprintln!("snapshot fields not declared here, kept as named blobs: {missing:?}");
        }
        self.fields = fs;
        Ok(())
    }

    /// Remap particle rock-column `MaterialId` handles from the snapshot's saved
    /// `material_names` table to the current `materials.toml` table.
    pub(crate) fn restore_materials(&mut self) -> Result<(), String> {
        let mats = sim_detail::tables::materials();
        let current: Vec<String> = mats.rows.iter().map(|r| r.id.clone()).collect();
        if self.material_names == current {
            return Ok(());
        }
        if self.material_names.is_empty() {
            self.material_names = current;
            return Ok(());
        }
        let mut map = vec![u16::MAX; self.material_names.len()];
        for (old, name) in self.material_names.iter().enumerate() {
            if let Some(new_id) = mats.id_of(name) {
                map[old] = new_id.0;
            }
        }
        // Verify every material actually referenced in any stored column exists.
        let cols = self.plates.particles.columns();
        for i in 0..cols.len() {
            for l in cols.get(i) {
                let idx = l.material as usize;
                if idx >= map.len() {
                    return Err(format!("column {i} references out-of-range material handle {}", l.material));
                }
                if map[idx] == u16::MAX {
                    return Err(format!("snapshot references unknown material {}", self.material_names[idx]));
                }
            }
        }
        self.plates.particles.columns_mut().remap_materials(&map);
        self.material_names = current;
        Ok(())
    }

    /// The stored start leaf level of the world (the coarsening floor, not
    /// the finest adaptive leaf level).
    pub fn level(&self) -> u32 {
        self.start_level as u32
    }

    /// Monotonic counter incremented whenever a refinement pass changes the tree.
    pub fn space_generation(&self) -> u64 {
        self.space_gen
    }

    /// Reclassify the shoreline from the current climate, rivers and relief.
    pub fn update_coast(&mut self) {
        let n = self.space.len();
        self.update_coast_chunk(0..n, 1);
    }

    /// Staggered shoreline classification for `chunk` (1/`cadence` of leaves).
    pub(crate) fn update_coast_chunk(&mut self, chunk: std::ops::Range<usize>, cadence: u32) {
        if self.space.finest_level() > 7 && self.coast_view.is_none() {
            self.coast_view = Some(self.space.level_view(7));
        }
        let reef = self.life.reef_life(&self.params.evolution);
        let input = crate::coast::CoastInputs {
            space: &self.space,
            elevation: self.fields.values(H.elevation),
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
        self.coast.step_chunk(&self.params.coast, &input, chunk, cadence, self.coast_view.as_ref());
    }

    /// Hydrothermal activity per cell: spreading ridges and arcs.
    pub(super) fn vent_field(&self) -> Vec<f64> {
        use crate::tectonics::Boundary;
        self.crust
            .boundary
            .iter()
            .map(|b| match b {
                Boundary::Spreading | Boundary::IslandArc => 1.0,
                Boundary::Subduction => 0.5,
                _ => 0.0,
            })
            .collect()
    }

    pub(super) fn plate_inputs(&self) -> (Vec<crate::geom::V3>, Vec<crate::geom::V3>) {
        (self.plates.plumes.iter().map(|p| p.pos).collect(), self.plates.plates.iter().map(|p| p.omega).collect())
    }

    /// Advance life by `dt_yr`, applying any short-term impact-winter
    /// extinction pulse from peak airborne dust, and let life change the air.
    fn evolve(&mut self, dt_yr: f64, impact_dust_kg_m2: f64) {
        let sp = crate::prof::span("life/inputs");
        let vent = self.vent_field();
        let (plumes, omega) = self.plate_inputs();
        let ep = self.params.evolution.clone();
        drop(sp);
        if impact_dust_kg_m2 > 0.0 {
            let ip = self.params.impacts.clone();
            self.life.impact_winter(&ep, &ip, impact_dust_kg_m2);
        }
        {
            let sp = crate::prof::span("life/step");
            let ice = self.ice_cover();
            let env = environment!(self, &vent, &plumes, &omega, &ice);
            self.life.step(&ep, &env, dt_yr);
            drop(sp);
        }
        // Gases. Oxygen is a stock: oxygenic life releases it, and so does
        // buried wood (its carbon never takes the oxygen back). Reduced
        // volcanic gases and the weathering of freshly exposed reduced rock
        // (organic carbon, sulfides) use it up, so its sink follows the
        // planet's volcanism and erosion, both relative to Earth today. On
        // an Earth-like planet the sinks turn the stock over once per
        // `o2_residence_myr`, and the steady level is `o2_bar_per_biomass ×
        // oxygenic + o2_per_coal × coal`; more volcanism or more eroding
        // mountains draw it down. The sink is taken implicitly.
        //
        // Methane is a physical stock too: methanogens and abiotic vents /
        // serpentinization supply it (µbar/yr), while photochemistry destroys
        // it on a lifetime that collapses as oxygen rises (~10 kyr in anoxic
        // air, ~10 yr at 0.21 bar O2).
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
        let ch4_sink = 1.0 / ep.ch4_lifetime_yr(cp.o2_bar.get());
        let ch4_source = ep.ch4_flux_per_biomass.get() * t.methanogens
            + ep.ch4_abiotic_flux.get() * relative(g.outgassing_now);
        cp.ch4_ubar = (cp.ch4_ubar + c * dt_yr * In::new(ch4_source)) / (1.0 + c * dt_yr * ch4_sink);
        self.apply_life();
        self.update_erodibility();
    }

    /// Hand life's cover and pigment to the climate grid.
    pub(super) fn apply_life(&mut self) {
        let c = self.params.evolution.coupling.clamp(0.0, 1.0);
        let life = &self.life;
        let clim = &mut self.climate_grid.climate;
        clim.life_cover = self.climate_region.iter().map(|&r| 1.0 - c + c * life.cover[r as usize]).collect();
        clim.life_albedo = self.climate_region.iter().map(|&r| c * life.albedo[r as usize]).collect();
    }

    pub(super) fn update_erodibility(&mut self) {
        let ep = &self.params.evolution;
        let c = ep.coupling.clamp(0.0, 1.0);
        let (veg, owner, burrow) = (&self.climate.vegetation, &self.life.owner, &self.life.burrow);
        self.fields.values_mut(H.erodibility).par_iter_mut().enumerate().for_each(|(i, k)| {
            let v = veg.get(i).copied().unwrap_or(0.0);
            let b = burrow[owner[i] as usize];
            *k = (1.0 - c * ep.erosion_protection * v) * (1.0 + c * ep.burrow_erodibility * b);
        });
    }

    /// Returns the wall time of its parts (basin depths, the grid's update,
    /// the fine-space water fields, and the seasons inside the grid's
    /// part) for `Timings::climate_parts`.
    pub(super) fn update_climate(&mut self, iterations: usize, gyres: bool) -> (Duration, Duration, Duration, Duration) {
        let t0 = Instant::now();
        let p = &self.params;
        let sea = p.sea_level_m;
        let basin: Vec<f64> = (0..self.space.len())
            .map(|i| if self.fields.values(H.elevation)[i] > sea { self.flow.basin_depth(i, self.fields.values(H.elevation)) } else { 0.0 })
            .collect();
        let t1 = Instant::now();
        // Glacier cover for the climate once the cryosphere has run (until
        // then the climate's temperature rule stands in for it).
        let glaciers = if self.cryosphere.mass_balance_m_yr.is_empty() { Vec::new() } else { self.glacier_cover() };
        self.climate_grid.set_glaciers(&self.space, &glaciers);
        if self.params.climate.rock_albedo_weight > 0.0 && !self.plates.particles.is_empty() {
            let ra = self.leaf_rock_planetary_albedo();
            self.climate_grid.set_rock_albedo(&self.space, &ra);
        } else {
            self.climate_grid.set_rock_albedo(&self.space, &[]);
        }
        let p = &self.params;
        self.climate = self.climate_grid.update(
            &p.climate,
            &self.space,
            self.fields.values(H.elevation),
            &basin,
            sea,
            p.radius_m,
            iterations,
            gyres,
            &glaciers,
        );
        let t_seasons = Instant::now();
        let tr = self.crust_grid.transfer(&self.space);
        let dist = if tr.is_identity() {
            self.sea_distance.get(&self.crust_grid.space, self.fields.values(H.elevation), sea).to_vec()
        } else {
            let h_grid = tr.restrict(self.fields.values(H.elevation));
            let d_grid = self.sea_distance.get(&self.crust_grid.space, &h_grid, sea);
            tr.inject(d_grid)
        };
        let s = crate::climate::seasons::seasons_with(&self.params.climate, &self.space, &dist, self.climate.itcz_deg, self.params.radius_m);
        self.climate.temperature_amplitude_k = s.amplitude_k;
        self.climate.precip_seasonality = s.precip_seasonality;
        self.climate.precip_phase = s.precip_phase;
        let t2 = Instant::now();
        let seasons = t2 - t_seasons;
        self.refresh_water_fields();
        (t1 - t0, t2 - t1, t2.elapsed(), seasons)
    }

    /// Recompute per-leaf `runoff`, `erosive_floor`, and `lake_evaporation`
    /// from the current `self.climate` and `elevation`.
    fn refresh_water_fields(&mut self) {
        let p = &self.params;
        let sea = p.sea_level_m;
        let (runoff, area, floor) = (&self.climate.runoff_m_yr, &self.area_m2, p.min_erosive_runoff_m_yr);
        self.runoff.par_iter_mut().enumerate().for_each(|(i, r)| *r = runoff[i] * area[i]);
        let elev = self.fields.values(H.elevation);
        self.erosive_floor
            .par_iter_mut()
            .enumerate()
            .for_each(|(i, f)| *f = if elev[i] > sea { floor * area[i] } else { 0.0 });
        let temp = &self.climate.temperature_c;
        self.lake_evaporation
            .par_iter_mut()
            .enumerate()
            .for_each(|(i, e)| *e = p.climate.lake_evaporation_m_yr(temp[i]) * area[i]);
    }

    pub(super) fn route(&mut self) {
        let p = &self.params;
        let lakes = routing::LakeBalance {
            erosive_floor_m3_yr: &self.erosive_floor,
            evaporation_m3_yr: &self.lake_evaporation,
            flood_bucket_m: p.flood_bucket_m,
            min_depth_m: p.lake_min_depth_m,
        };
        routing::route(&self.space, self.fields.values(H.elevation), p.sea_level_m, &self.runoff, lakes, p.radius_m, p.fill_epsilon_m, &mut self.flow);
    }

    /// A periodic hook's write (`schedule.toml` row `hook`, `runs =
    /// "luau"`) to a field, spread in equal parts over the hook's cadence
    /// so the field doesn't step (pace spec §8 request 5). Goes through
    /// the fields' permission gate under `mod_policy.toml`'s policy.
    pub fn periodic_write(&mut self, ns: &str, field: &str, writes: &[(u32, f64)], hook: &str) -> Result<(), String> {
        let cadence = crate::schedule::config().spec(hook).map_or(1, |s| s.cadence);
        let policy = sim_core::data::ModPolicy::load().map(|p| p.write_policy).unwrap_or_default();
        self.fields.spread_as(ns, field, writes, cadence, self.steps, policy).map_err(|e| format!("{e:?}"))
    }

    /// `order_appear` / `order_vanish` from two sorted (region, order) lists.
    fn push_order_changes(&mut self, before: &[(u32, u32)], after: &[(u32, u32)], t_yr: f64) {
        use crate::changes::{Change, Ease};
        let (mut i, mut j) = (0, 0);
        while i < before.len() || j < after.len() {
            let (b, a) = (before.get(i), after.get(j));
            match (b, a) {
                (Some(x), Some(y)) if x == y => {
                    i += 1;
                    j += 1;
                }
                (Some(x), Some(y)) if x < y => {
                    self.changes.push(Change { t_yr, class: Ease::OrderVanish, at: self.life.space.key(x.0 as usize), what: x.1 });
                    i += 1;
                }
                (Some(x), None) => {
                    self.changes.push(Change { t_yr, class: Ease::OrderVanish, at: self.life.space.key(x.0 as usize), what: x.1 });
                    i += 1;
                }
                (_, Some(y)) => {
                    self.changes.push(Change { t_yr, class: Ease::OrderAppear, at: self.life.space.key(y.0 as usize), what: y.1 });
                    j += 1;
                }
                (None, None) => break,
            }
        }
    }

    /// Every plate's cumulative rotation (plate frame → now), row-major,
    /// as of the last tick: the frame ships it so the viewer can slerp
    /// plate-carried fields between keyframes (pace spec §8 request 4).
    pub fn plate_rotations(&self) -> Vec<[[f64; 3]; 3]> {
        self.plates.plates.iter().map(|p| p.rotation).collect()
    }

    /// Any declared field's values by id (`crate::fields::all`): stored
    /// fields from the set, derived ones from their module, `None` for an
    /// unknown id. Vector fields read one component each.
    pub fn field(&self, id: &str) -> Option<std::borrow::Cow<'_, [f64]>> {
        use std::borrow::Cow;
        let id = id.strip_prefix("core:").unwrap_or(id);
        if let Some(f) = self.fields.find(id) {
            return Some(Cow::Borrowed(self.fields.raw(f)));
        }
        crate::fields::DERIVED.iter().find(|d| d.decl.id.name == id).map(|d| (d.read)(self))
    }

    /// `core:life_cover` per leaf: the leaf's life region's cover,
    /// `1 − exp(−life.cover_per_density · Σ density · yield / max(land,
    /// life.cover_land_floor))` (`Evolution::feedbacks`), blended by
    /// `life.coupling` as `1 − c + c · cover`.
    pub fn life_cover(&self) -> Vec<f64> {
        let c = self.params.evolution.coupling.clamp(0.0, 1.0);
        self.life.owner.iter().map(|&r| 1.0 - c + c * self.life.cover[r as usize]).collect()
    }

    /// The longest interval between two runs of any scheduled Rust
    /// process, years (its cadence × the base tick): the slowest beat.
    pub fn longest_beat_yr(&self) -> f64 {
        let longest = crate::schedule::PROCESSES.iter().filter_map(|p| self.schedule.id(p)).map(|p| self.schedule.cadence(p)).max().unwrap_or(1);
        longest as f64 * self.params.step_yr
    }

    /// Advance one base tick (`numerics.step_yr`) with every phase enabled.
    pub fn tick(&mut self) {
        self.step(self.params.step_yr);
    }

    /// Advance one base tick (`numerics.step_yr`), running the phases in `opts`.
    pub fn tick_with(&mut self, opts: StepOptions) {
        self.step_with(self.params.step_yr, opts);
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
    /// 4. Plates move (`opts.tectonics`); plate forces, rifts and plumes
    ///    run when the plate clock is due.
    /// 5. The climate, life and (when `opts.coast`) coasts update on schedule.
    /// 6. Water is re-routed, so `flow` always matches the current surface.
    pub fn step_with(&mut self, dt: f64, opts: StepOptions) {
        self.changes.clear();
        let t_end = self.time_yr + dt;
        let tick = self.steps;

        let mut timings = self.timings;
        // Apply any refinement pass planned at the start of the previous tick
        // (which built its geometry beside that tick), waiting if needed so
        // timing never changes results. `Flow::remap` keeps drainage valid for
        // erosion until `self.route()` rebuilds it at the end of the tick.
        self.apply_pending_refinement(t_end, &mut timings);
        // Plan the next tick's refinement pass for 1/step_every of the leaves
        // and build its geometry on a dedicated thread beside *this* tick.
        self.plan_next_refinement(tick, &mut timings);
        let mut clock = Instant::now();
        let mut lap = |slot: &mut Duration| {
            let now = Instant::now();
            *slot += now - clock;
            clock = now;
        };
        let sea0 = self.params.sea_level_m;
        let sp = crate::prof::span("step/land_before");
        let land_before: Vec<bool> = self.elevation().iter().map(|&h| h > sea0).collect();
        drop(sp);
        let procs = crate::schedule::Procs::of(&self.schedule);

        self.step_crust_airy(dt);
        lap(&mut timings.crust);

        {
            let p = &self.params;
            let sea = p.sea_level_m;
            if opts.erosion {
                let mut t_part = Instant::now();
                self.pre_incision.copy_from_slice(self.fields.values(H.elevation));
                // Loose cover erodes more easily than bedrock
                // (`surface.regolith_erodibility`; 1 = no difference); exposed
                // rock erodibility scales by `k^surface.rock_erodibility_weight` (0e E2).
                let k_reg = p.regolith_erodibility;
                let w_rock = p.rock_erodibility_weight;
                let covered: Option<Vec<f64>> = (k_reg != 1.0 || w_rock > 0.0).then(|| {
                    let d = p.regolith_depth_m.max(1e-9);
                    let _sp = crate::prof::span("surface/covered");
                    let sp = crate::prof::span("surface/exposed_materials");
                    let rock = if w_rock > 0.0 { self.exposed_materials() } else { Vec::new() };
                    drop(sp);
                    let (erod, reg) = (self.fields.values(H.erodibility), self.fields.values(H.regolith));
                    (0..erod.len())
                        .into_par_iter()
                        .map(|i| {
                            let cover = 1.0 - (-reg[i] / d).exp_d();
                            let k_rock = if w_rock > 0.0 {
                                rock[i].props().k.powf_d(w_rock)
                            } else {
                                1.0
                            };
                            erod[i] * (k_rock * (1.0 - cover) + k_reg * cover)
                        })
                        .collect()
                });
                let (elev, erod) = self.fields.values_mut2(H.elevation, H.erodibility);
                let erod: &[f64] = covered.as_deref().unwrap_or(erod);
                timings.surface_parts.prep += t_part.elapsed();
                t_part = Instant::now();
                erosion::stream_power(elev, &self.flow, sea, p.k_fluvial, erod, p.m_exp, dt);
                timings.surface_parts.stream_power += t_part.elapsed();
                t_part = Instant::now();
                let dep = erosion::Deposition {
                    g: p.deposition_g,
                    alluvial_slope: p.alluvial_slope,
                    reference_spacing_km: p.reference_spacing_km,
                    slope_scale_exp: p.threshold_slope_scale_exp,
                    marine_depth_m: p.marine_fill_depth_m,
                    marine_reach_km: p.marine_reach_km,
                    lake_trap: p.lake_trap,
                    lake_min_depth_m: p.lake_min_depth_m,
                };
                let deep_lost = erosion::deposit(
                    &self.space,
                    self.fields.values_mut(H.elevation),
                    &self.pre_incision,
                    &self.flow,
                    &self.area_m2,
                    p.radius_m,
                    sea,
                    dt,
                    &dep,
                );
                self.sediment_to_deep_ocean_m3 += deep_lost;
                self.rock_budget.deep_ocean_m3 += deep_lost;
                timings.surface_parts.deposit += t_part.elapsed();
                t_part = Instant::now();
                // Wind: deflation of bare dry ground, dust fall downwind and in basins.
                {
                    let (src, fall) = (&self.climate.dust_source_m_yr, &self.climate.dust_deposition_m_yr);
                    let mut lifted = 0.0f64;
                    let mut dropped = 0.0f64;
                    let area = &self.area_m2;
                    for (i, h) in self.fields.values_mut(H.elevation).iter_mut().enumerate() {
                        *h += (fall[i] - src[i]) * dt;
                        lifted += src[i].max(0.0) * dt * area[i];
                        dropped += fall[i].max(0.0) * dt * area[i];
                    }
                    self.rock_budget.dust_lifted_m3 += lifted;
                    self.rock_budget.dust_deposited_m3 += dropped;
                }
                timings.surface_parts.dust += t_part.elapsed();
                t_part = Instant::now();
                erosion::diffuse(
                    &self.space,
                    self.fields.values_mut(H.elevation),
                    &self.area_m2,
                    p.radius_m,
                    sea,
                    p.kappa_m2_per_yr,
                    p.marine_kappa_m2_per_yr,
                    p.reference_spacing_km,
                    p.kappa_scale_exp,
                    dt,
                    &mut self.scratch,
                    &mut self.per_face,
                );
                timings.surface_parts.diffuse += t_part.elapsed();
                t_part = Instant::now();
                erosion::threshold_slopes(
                    &self.space,
                    self.fields.values_mut(H.elevation),
                    &self.flow.stack,
                    sea,
                    p.radius_m,
                    p.threshold_slope,
                    p.reference_spacing_km,
                    p.threshold_slope_scale_exp,
                    &mut self.per_face,
                );
                timings.surface_parts.threshold += t_part.elapsed();
            }
        }
        let t_part = Instant::now();
        // Update regolith, regolith_mix, lithification, and strip eroded bedrock
        // from particle columns before craters so crater excavation is accounted
        // once in `apply_crater_columns` without double-counting.
        self.update_regolith(dt);
        timings.surface_parts.regolith += t_part.elapsed();
        let t_part = Instant::now();
        if opts.impacts {
            let pressure = self.params.climate.surface_pressure_bar();
            let mut arrived = impacts::sample(&self.params.impacts, &mut self.rng, dt, self.time_yr, pressure);
            arrived.append(&mut self.pending_impacts);
            for imp in &arrived {
                if !imp.airburst {
                    impacts::apply_crater(&self.space, self.fields.values_mut(H.elevation), &self.params.impacts, imp, self.params.radius_m);
                    self.apply_crater_columns(imp);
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
        timings.surface_parts.impacts += t_part.elapsed();
        lap(&mut timings.surface);

        self.relax_isostasy(dt);
        lap(&mut timings.isostasy);

        if opts.tectonics && self.params.tectonics.plate_count > 0 {
            // Plates move every tick; forces, rifts, plumes and the deep
            // water cycle run on the plate clock.
            // On the crust grid (`crate::crust`): the surface's changes go to
            // the grid first, the plates' come back to the leaves after.
            let sp = crate::prof::span("tect/plate_before");
            let plate_before = self.crust.plate.clone();
            drop(sp);
            let sp = crate::prof::span("tect/tick_plates");
            self.tick_plates(dt);
            drop(sp);
            let sp = crate::prof::span("tect/columns");
            let r2 = self.params.radius_m * self.params.radius_m;
            self.rock_budget.removed_slab_m3 += self.plates.col_removed_slab_sr_m * r2;
            self.rock_budget.collision_stacked_m3 += self.plates.col_collision_stacked_sr_m * r2;
            self.rock_budget.subduction_erosion_m3 += self.plates.col_subduction_erosion_sr_m * r2;
            self.rock_budget.remap_delta_m3 += self.plates.col_merge_delta_sr_m * r2;
            self.update_tectonic_columns(dt);
            self.trim_column_bases();
            drop(sp);
            let sp = crate::prof::span("tect/events");
            use crate::changes::{Change, Ease};
            let events = std::mem::take(&mut self.plates.crust_events);
            for &(born, node, plate) in &events {
                let class = if born { Ease::CrustInsert } else { Ease::CrustRemove };
                let leaf = self.leaf_of_node(node as usize);
                let at = self.space.key(leaf);
                self.changes.push(Change { t_yr: t_end, class, at, what: plate as u32 });
            }
            self.plates.crust_events = events;
            for (i, (&a, &b)) in plate_before.iter().zip(&self.crust.plate).enumerate() {
                if a != b {
                    self.changes.push(Change { t_yr: t_end, class: Ease::PlateRelabel, at: self.space.key(i), what: b as u32 });
                }
            }
            drop(sp);
            let tec_cadence = self.schedule.cadence(procs.tectonics);
            let tec_phase = self.schedule.phase(procs.tectonics);
            let tec_slot = cycle_slot(tick, tec_cadence, tec_phase);
            let _ = self.schedule.due(procs.tectonics, tick, &self.space);
            let sp = crate::prof::span("tect/dynamics_stagger");
            if self.plate_dynamics_stagger_tick(dt, tec_slot, tec_cadence) {
                let tdt = tec_cadence as f64 * dt;
                self.water_cycle(tdt);
            }
            drop(sp);
        }

        lap(&mut timings.tectonics);

        if !self.schedule.due(procs.cryosphere, tick, &self.space).is_empty() {
            let idt = self.schedule.cadence(procs.cryosphere) as f64 * dt;
            let t_ice = Instant::now();
            self.step_ice(idt);
            timings.climate_parts.cryosphere += t_ice.elapsed();
        }
        lap(&mut timings.climate);

        self.steps += 1;
        // Global box models (carbon cycle, sea level, impact dust) run every
        // tick so sea level and atmospheric forcing have no cadence beat.
        {
            let t_carbon = Instant::now();
            let sp = crate::prof::span("carbon/cycle");
            self.carbon_cycle(dt);
            drop(sp);
            let sp = crate::prof::span("carbon/sea_level");
            self.update_sea_level();
            drop(sp);
            let total_area: f64 = self.area_m2.iter().sum();
            let k = self.params.climate.dust_albedo_per_g_m2.max(1e-12);
            let impact_dust_kg_m2 = self.impact_dust_kg / total_area;
            let column_g_m2 = impact_dust_kg_m2 * 1000.0;
            let veil = DUST_VEIL_MAX_ALBEDO * (1.0 - (-k * column_g_m2 / DUST_VEIL_MAX_ALBEDO).exp_d());
            let aloft = (self.params.impacts.dust_residence_yr / dt).min(1.0);
            self.climate_grid.climate.impact_dust_g_m2 = veil * aloft / k;
            self.impact_dust_kg = 0.0;
            self.life_dust_kg_m2 = self.life_dust_kg_m2.max(impact_dust_kg_m2);
            timings.climate_parts.carbon += t_carbon.elapsed();
        }

        // Gyres: global iterative solve spread across ticks, published as a
        // coarse-grid velocity tendency (0d plan §3.4).
        let gyre_cadence = self.schedule.cadence(procs.gyres);
        let gyre_phase = self.schedule.phase(procs.gyres);
        let gyre_slot = cycle_slot(tick, gyre_cadence, gyre_phase);
        let _ = self.schedule.due(procs.gyres, tick, &self.space);
        let sp = crate::prof::span("clim/gyres");
        {
            let p = &self.params;
            self.climate_grid.step_gyres_spread(
                &p.climate,
                &self.space,
                self.fields.values(H.elevation),
                p.sea_level_m,
                p.radius_m,
                gyre_slot == 0,
                gyre_slot + 1 == gyre_cadence,
                gyre_cadence,
            );
        }

        drop(sp);
        let _sp_clim = crate::prof::span("clim/all");
        // Climate: spread iterations over `clim_cadence` ticks and publish
        // leaf fields as tendencies (0d plan §3.4, port plan §2.4).
        let clim_cadence = self.schedule.cadence(procs.climate);
        let clim_phase = self.schedule.phase(procs.climate);
        let _ = self.schedule.due(procs.climate, tick, &self.space);
        let climate_direct = clim_cadence <= 1;
        if climate_direct {
            let iterations = self.params.climate.iterations_per_step;
            let (basin, grid, water, seasons) = self.update_climate(iterations, false);
            timings.climate_parts.basin += basin;
            timings.climate_parts.grid += grid;
            timings.climate_parts.water += water;
            timings.climate_parts.seasons += seasons;
        } else {
            let clim_slot = cycle_slot(tick, clim_cadence, clim_phase);
            let t0 = Instant::now();
            if clim_slot == 0 {
                let sea = self.params.sea_level_m;
                let basin: Vec<f64> = (0..self.space.len())
                    .map(|i| if self.fields.values(H.elevation)[i] > sea { self.flow.basin_depth(i, self.fields.values(H.elevation)) } else { 0.0 })
                    .collect();
                let t1 = Instant::now();
                let sp = crate::prof::span("clim/a_prep");
                let glaciers = if self.cryosphere.mass_balance_m_yr.is_empty() { Vec::new() } else { self.glacier_cover() };
                self.climate_grid.set_glaciers(&self.space, &glaciers);
                if self.params.climate.rock_albedo_weight > 0.0 && !self.plates.particles.is_empty() {
                    let ra = self.leaf_rock_planetary_albedo();
                    self.climate_grid.set_rock_albedo(&self.space, &ra);
                } else {
                    self.climate_grid.set_rock_albedo(&self.space, &[]);
                }
                let p = &self.params;
                drop(sp);
                let sp = crate::prof::span("clim/phase_a");
                self.climate_grid.step_phase_a(&p.climate, &self.space, self.fields.values(H.elevation), &basin, sea, p.radius_m);
                drop(sp);
                let _sp = crate::prof::span("clim/seasons");
                let t_seasons = Instant::now();
                // Compute seasons on tick 0 (right after energy_balance sets itcz_deg)
                // so tick 0 and tick 1 have balanced CPU cost (no period-2 cost beat).
                let tr = self.crust_grid.transfer(&self.space);
                let dist = if tr.is_identity() {
                    self.sea_distance.get(&self.crust_grid.space, self.fields.values(H.elevation), sea).to_vec()
                } else {
                    let h_grid = tr.restrict(self.fields.values(H.elevation));
                    let d_grid = self.sea_distance.get(&self.crust_grid.space, &h_grid, sea);
                    tr.inject(d_grid)
                };
                let s = crate::climate::seasons::seasons_with(
                    &self.params.climate,
                    &self.space,
                    &dist,
                    self.climate_grid.climate.itcz_deg,
                    self.params.radius_m,
                );
                self.climate_grid.cycle_amp = s.amplitude_k;
                self.climate_grid.cycle_seas = s.precip_seasonality;
                self.climate_grid.cycle_phase = s.precip_phase;
                let t2 = Instant::now();
                timings.climate_parts.basin += t1 - t0;
                timings.climate_parts.seasons += t2 - t_seasons;
                timings.climate_parts.grid += t2 - t1;
            } else {
                let b_ticks = (clim_cadence - 1).max(1) as usize;
                let iters = self.params.climate.iterations_per_step.div_ceil(b_ticks).max(1);
                let finish = clim_slot + 1 == clim_cadence;
                let glaciers = if finish && !self.cryosphere.mass_balance_m_yr.is_empty() { self.glacier_cover() } else { Vec::new() };
                let p = &self.params;
                let sea = p.sea_level_m;
                let sp = crate::prof::span("clim/phase_b");
                let solved = self.climate_grid.step_phase_b(
                    &p.climate,
                    &self.space,
                    self.fields.values(H.elevation),
                    sea,
                    p.radius_m,
                    iters,
                    &glaciers,
                    finish,
                );
                drop(sp);
                let _sp = crate::prof::span("clim/b_finish");
                if let Some(mut solved) = solved {
                    if self.climate_grid.cycle_amp.len() == self.space.len() {
                        solved.temperature_amplitude_k = std::mem::take(&mut self.climate_grid.cycle_amp);
                        solved.precip_seasonality = std::mem::take(&mut self.climate_grid.cycle_seas);
                        solved.precip_phase = std::mem::take(&mut self.climate_grid.cycle_phase);
                    } else {
                        let t_seasons = Instant::now();
                        let tr = self.crust_grid.transfer(&self.space);
                        let dist = if tr.is_identity() {
                            self.sea_distance.get(&self.crust_grid.space, self.fields.values(H.elevation), sea).to_vec()
                        } else {
                            let h_grid = tr.restrict(self.fields.values(H.elevation));
                            let d_grid = self.sea_distance.get(&self.crust_grid.space, &h_grid, sea);
                            tr.inject(d_grid)
                        };
                        let s = crate::climate::seasons::seasons_with(
                            &self.params.climate,
                            &self.space,
                            &dist,
                            solved.itcz_deg,
                            self.params.radius_m,
                        );
                        solved.temperature_amplitude_k = s.amplitude_k;
                        solved.precip_seasonality = s.precip_seasonality;
                        solved.precip_phase = s.precip_phase;
                        timings.climate_parts.seasons += t_seasons.elapsed();
                    }
                    // Scale potential vegetation by soil fertility once before publishing tendency.
                    let floor = self.params.geochem.vegetation_fertility_floor;
                    let soil_now = self.fields.values(H.soil_fertility);
                    solved.vegetation.par_iter_mut().zip(soil_now.par_iter()).for_each(|(v, &s)| {
                        *v *= floor + (1.0 - floor) * s;
                    });
                    self.climate_tendency.set(&self.climate, &solved, clim_cadence);
                }
                timings.climate_parts.grid += t0.elapsed();
            }
            let t_w = Instant::now();
            let _sp = crate::prof::span("clim/tend_apply");
            if self.climate_tendency.apply(&mut self.climate) {
                self.refresh_water_fields();
            }
            timings.climate_parts.water += t_w.elapsed();
        }
        let chunk = self.schedule.due(procs.fertility, tick, &self.space);
        if !chunk.is_empty() {
            let t_fert = Instant::now();
            let _sp = crate::prof::span("clim/fertility");
            let cadence = self.schedule.cadence(procs.fertility);
            self.update_fertility(chunk, cadence, climate_direct);
            timings.climate_parts.fertility += t_fert.elapsed();
        }
        lap(&mut timings.climate);
        if !self.schedule.due(procs.life, tick, &self.space).is_empty() {
            let interval_yr = self.schedule.cadence(procs.life) as f64 * dt;
            let dust = std::mem::take(&mut self.life_dust_kg_m2);
            let before = self.life.order_presence();
            let sp = crate::prof::span("life/evolve");
            self.evolve(interval_yr, dust);
            drop(sp);
            let after = self.life.order_presence();
            self.push_order_changes(&before, &after, t_end);
        }
        // Coasts: staggered across leaves with score tendencies applied every
        // tick and dominant type derived as their argmax (0d plan §3.4).
        let _sp_coast = crate::prof::span("life/coast");
        if opts.coast {
            let coast_chunk = self.schedule.due(procs.coast, tick, &self.space);
            if !coast_chunk.is_empty() {
                let coast_cadence = self.schedule.cadence(procs.coast);
                self.update_coast_chunk(coast_chunk, coast_cadence);
            }
            self.coast.apply_tendencies();
        }
        lap(&mut timings.life);
        // Data fields' built-in processes (fields.toml), then every
        // tendency in equal parts per tick, and spread writes (Luau
        // periodic hooks) in theirs.
        if !self.schedule.due(procs.data_fields, tick, &self.space).is_empty() {
            let ddt = self.schedule.cadence(procs.data_fields) as f64 * dt;
            self.fields.apply_builtins(&self.space, ddt, self.params.radius_m);
        }
        self.fields.apply_tendencies(1.0);
        self.fields.apply_spreads();
        lap(&mut timings.climate);
        self.route();
        lap(&mut timings.routing);
        let _sp = crate::prof::span("step/coast_flips");
        let sea1 = self.params.sea_level_m;
        let elev = self.fields.values(H.elevation);
        for (i, (&was, &h)) in land_before.iter().zip(elev).enumerate() {
            if was != (h > sea1) {
                self.changes.push(crate::changes::Change {
                    t_yr: t_end,
                    class: crate::changes::Ease::CoastFlip,
                    at: self.space.key(i),
                    what: (h > sea1) as u32,
                });
            }
        }
        self.timings = timings;
        self.time_yr += dt;
    }

    /// Regolith as a stock (port plan §3.3; 0e E2 §4.1): weathering produces
    /// it from bedrock (`P0 · w · exp(−h / h0)`, integrated exactly over `dt`),
    /// then this tick's surface lowering removes loose cover first and strips
    /// remaining bedrock erosion from the underlying particle columns.
    /// Deposition adds to regolith; regolith buried deeper than
    /// `surface.lithify_depth_m` lithifies into a rock layer on the particle
    /// columns. Also updates `core:regolith_mix_*`, `erosion_rate`, and
    /// `self.rock_budget`.
    pub(crate) fn update_regolith(&mut self, dt: f64) {
        use sim_space::columns::RockLayer;
        use sim_space::particles::State;

        let _sp_all = crate::prof::span("regolith");
        let sp = crate::prof::span("regolith/prep");
        let p = &self.params;
        let (p0, h0, sea, lith_depth) = (
            p.regolith_production_m_yr,
            p.regolith_depth_m.max(1e-9),
            p.sea_level_m,
            p.lithify_depth_m.max(1.0),
        );
        let lake_min = p.lake_min_depth_m;
        let (beds_cfg, o2_bar) = (&sim_detail::tables::strata().beds, p.climate.o2_bar.get());
        let n = self.space.len();
        assert_eq!(self.climate.temperature_c.len(), n, "climate temperature length mismatch in update_regolith");

        let mut scratch = std::mem::take(&mut self.regolith_scratch);
        let temp = &self.climate.temperature_c;
        let rain = &self.climate.precip_m_yr;
        let lake_frac = &self.flow.lake_fraction;
        let filled = &self.flow.filled;
        let before = &self.surface_change;
        let area = &self.area_m2;
        // Per-leaf buffers kept between ticks; each is rewritten in full below.
        let leaf = &mut scratch.leaf;
        let mut rate = std::mem::take(&mut self.erosion_rate);
        rate.resize(n, 0.0);
        let fields = &self.fields;
        let copy = |buf: &mut Vec<f64>, src: &[f64]| {
            buf.clear();
            buf.extend_from_slice(src);
        };
        copy(&mut leaf.elev, fields.values(H.elevation));
        copy(&mut leaf.reg, fields.values(H.regolith));
        copy(&mut leaf.clay, fields.values(H.regolith_mix_clay));
        copy(&mut leaf.sand, fields.values(H.regolith_mix_sand));
        copy(&mut leaf.coarse, fields.values(H.regolith_mix_coarse));
        copy(&mut leaf.salt, fields.values(H.regolith_mix_salt));
        for buf in [&mut leaf.weath, &mut leaf.bed, &mut leaf.lith, &mut leaf.eroded_m3, &mut leaf.deposited_m3] {
            buf.resize(n, 0.0);
        }
        leaf.lith_mat.resize(n, 0);
        let LeafBufs { elev, reg, clay, sand, coarse, salt, weath, bed, lith, lith_mat, eroded_m3, deposited_m3 } = leaf;
        drop(sp);

        let sp = crate::prof::span("regolith/leaf_loop");
        (
            (rate.par_iter_mut(), weath.par_iter_mut(), bed.par_iter_mut(), lith.par_iter_mut(), lith_mat.par_iter_mut()).into_par_iter(),
            (reg.par_iter_mut(), clay.par_iter_mut(), sand.par_iter_mut(), coarse.par_iter_mut(), salt.par_iter_mut()).into_par_iter(),
            (eroded_m3.par_iter_mut(), deposited_m3.par_iter_mut()).into_par_iter(),
        )
            .into_par_iter()
            .enumerate()
            .for_each(|(i, ((rate, weath_m, bed_eroded_m, lith_m, lith_mat), (reg, mix_clay, mix_sand, mix_coarse, mix_salt), (eroded, deposited)))| {
                let (elev_i, change) = (elev[i], elev[i] - before[i]);
                *rate = -change / dt.max(1e-12);
                let r0 = *reg;
                let mut r = r0;
                let mut dw = 0.0;
                if elev_i > sea {
                    let w = crate::ground::weathering_factor(temp[i], rain[i]);
                    // dh/dt = P0 w e^(−h/h0)  ⇒  h(t) = h + h0 ln(1 + (P0 w t / h0) e^(−h/h0))
                    // (overflow-free even under thick ejecta or sediment piles).
                    let r_grown = r + h0 * (1.0 + (p0 * w * dt / h0) * (-r / h0).exp_d()).ln_d();
                    dw = (r_grown - r).max(0.0);
                    r = r_grown;
                }
                *weath_m = dw;
                // The volumes are summed afterwards in leaf order, so the
                // total doesn't depend on the threads.
                *eroded = 0.0;
                *deposited = 0.0;
                *bed_eroded_m = 0.0;

                let dep = change.max(0.0);
                if change < 0.0 {
                    let e = -change;
                    let reg_rem = e.min(r);
                    r -= reg_rem;
                    *eroded = reg_rem * area[i];
                    *bed_eroded_m = (e - reg_rem).max(0.0);
                } else if dep > 0.0 {
                    r += dep;
                    *deposited = dep * area[i];
                }

                // Update stored `core:regolith_mix_*` (0c row 16) when new material
                // is weathered or deposited.
                let added = dw + dep;
                if added > 1e-9 {
                    let wet_rain = crate::noise::smoothstep(0.2, 2.5, rain[i]);
                    let arid = 1.0 - crate::noise::smoothstep(0.1, 0.5, rain[i]);
                    let weathering = crate::noise::smoothstep(0.0, 28.0, temp[i]) * wet_rain;
                    let cold = 1.0 - crate::noise::smoothstep(-8.0, 4.0, temp[i]);
                    let lake = lake_frac.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                    let basin = filled.get(i).copied().unwrap_or(elev_i) - elev_i > lake_min;
                    let mut nc = 0.15 + 0.85 * weathering;
                    let mut ns = 0.1 + 0.9 * arid;
                    let mut ng = 0.1 + 0.5 * cold;
                    let mut na = if basin { (1.0 - lake) * arid.max(0.3) } else { 0.0 };
                    let tot = (nc + ns + ng + na).max(1e-9);
                    (nc, ns, ng, na) = (nc / tot, ns / tot, ng / tot, na / tot);
                    let w_old = r0.max(0.0);
                    let w_tot = (w_old + added).max(1e-9);
                    let f_new = added / w_tot;
                    let f_old = 1.0 - f_new;
                    *mix_clay = *mix_clay * f_old + nc * f_new;
                    *mix_sand = *mix_sand * f_old + ns * f_new;
                    *mix_coarse = *mix_coarse * f_old + ng * f_new;
                    *mix_salt = *mix_salt * f_old + na * f_new;
                }

                // Lithification: loose sediment buried deeper than `surface.lithify_depth_m`
                // becomes a rock layer on the underlying particles (§4.1).
                *lith_m = 0.0;
                *lith_mat = 0;
                if r > lith_depth {
                    let lith = r - lith_depth;
                    r = lith_depth;
                    *lith_m = lith;
                    let basin = filled.get(i).copied().unwrap_or(elev_i) - elev_i > lake_min;
                    let mat = crate::columns::lithify_material(
                        elev_i,
                        sea,
                        temp[i],
                        rain[i],
                        basin,
                        [*mix_clay, *mix_sand, *mix_coarse, *mix_salt],
                        false,
                        false,
                    );
                    let h = elev_i - sea;
                    let lake = lake_frac.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                    let cold = 1.0 - crate::noise::smoothstep(-8.0, 4.0, temp[i]);
                    let beds = sim_space::columns::Beds {
                        rhythm: beds_cfg.rhythm(h, lake, cold) as f32,
                        ox: beds_cfg.ox(o2_bar, h, rain[i], lake) as f32,
                        // Ash needs a distance to volcanism, which the leaves don't have yet.
                        ash: 0.0,
                        pause: beds_cfg.pause(lith / (dt / 1e6).max(1e-12), h) as f32,
                    };
                    *lith_mat = mat.0 as u32 | (beds.pack() as u32) << 16;
                }
                *reg = r.max(0.0);
            });
        let (mut reg_eroded_sum, mut deposited_sum) = (0.0f64, 0.0f64);
        for (&e, &d) in eroded_m3.iter().zip(deposited_m3.iter()) {
            reg_eroded_sum += e;
            deposited_sum += d;
        }
        let (weath_m, bed_eroded_m, lith_m, lith_mat) = (&*weath, &*bed, &*lith, &*lith_mat);

        drop(sp);
        let sp = crate::prof::span("regolith/store");
        self.fields.values_mut(H.regolith).copy_from_slice(reg);
        self.fields.values_mut(H.regolith_mix_clay).copy_from_slice(clay);
        self.fields.values_mut(H.regolith_mix_sand).copy_from_slice(sand);
        self.fields.values_mut(H.regolith_mix_coarse).copy_from_slice(coarse);
        self.fields.values_mut(H.regolith_mix_salt).copy_from_slice(salt);
        self.erosion_rate = rate;
        self.rock_budget.regolith_eroded_m3 += reg_eroded_sum;
        self.rock_budget.deposited_m3 += deposited_sum;
        drop(sp);
        let _sp = crate::prof::span("regolith/columns");

        // Scatter bedrock weathering, bedrock erosion, and lithification onto
        // underlying particle rock columns (skipping when particles are not yet seeded).
        if self.plates.particles.is_empty() {
            self.regolith_scratch = scratch;
            return;
        }
        let r2 = self.params.radius_m * self.params.radius_m;
        let age_myr = (self.time_yr / 1e6) as f32;
        let n_nodes = self.crust_grid.space.len();
        let mut node_weath = vec![0.0f64; n_nodes];
        let mut node_erode = vec![0.0f64; n_nodes];
        let mut node_lith = vec![0.0f64; n_nodes];
        let mut node_lith_mat = vec![0u32; n_nodes];
        let mut node_lith_max = vec![0.0f64; n_nodes];
        let tr = self.crust_grid.transfer_ref();
        let sp = crate::prof::span("regolith/col_accum");
        for i in 0..n {
            let w_v = weath_m[i];
            let e_v = bed_eroded_m[i];
            let l_v = lith_m[i];
            if w_v <= 0.0 && e_v <= 0.0 && l_v <= 0.0 {
                continue;
            }
            let node = tr.map_or(i, |t| t.node_of(i));
            let node_area = self.crust_grid.space.area(node) * r2;
            if node_area <= 0.0 {
                continue;
            }
            let frac = area[i] / node_area;
            node_weath[node] += w_v * frac;
            node_erode[node] += e_v * frac;
            if l_v > 0.0 {
                let vol = l_v * area[i];
                node_lith[node] += l_v * frac;
                if vol > node_lith_max[node] {
                    node_lith_max[node] = vol;
                    node_lith_mat[node] = lith_mat[i];
                }
            }
        }

        let mut col_stripped_m3 = 0.0f64;
        let mut base_stripped_m3 = 0.0f64;
        let mut base_weathered_m3 = 0.0f64;
        let mut lith_added_m3 = 0.0f64;
        let mut lith_requested_m3 = 0.0f64;
        let h = self.plates.particle_handles_public();
        drop(sp);
        let sp = crate::prof::span("regolith/col_plan");

        // What each node asks of the particles under it, in node order: the
        // requests (one per particle in a node's weights) and the nodes with
        // no live surface particle, whose share comes from the implicit
        // basement. The particles' columns are then worked on in parallel,
        // one particle's requests in the order made, and the budget sums are
        // replayed in the order the requests were made, so the result is the
        // serial one bit for bit.
        let RegolithScratch { reqs, steps, start, fill, order, pos_of, done, .. } = &mut scratch;
        reqs.clear();
        steps.clear();
        {
            let states = self.plates.particles.states();
            let areas = self.plates.particles.areas();
            for node in 0..n_nodes {
                let nw = node_weath[node];
                let ne = node_erode[node];
                let nl = node_lith[node];
                if nw <= 0.0 && ne <= 0.0 && nl <= 0.0 {
                    continue;
                }
                let area_node = self.crust_grid.space.area(node);
                lith_requested_m3 += nl * area_node * r2;
                let (idx, coef) = self.plates.weights_of_node(node);
                let live: f64 = idx.iter().zip(coef).filter(|&(k, _)| states[*k as usize] == State::Surface).map(|(_, &c)| c).sum();
                if live <= 0.0 {
                    // No live surface particles at this node: weathering came from
                    // implicit basement; erosion stripped implicit basement.
                    steps.push(RegolithStep::Basement { weathered_m3: nw * area_node * r2, stripped_m3: ne * area_node * r2 });
                    continue;
                }
                for (&k, &c) in idx.iter().zip(coef) {
                    if states[k as usize] != State::Surface {
                        continue;
                    }
                    let share_sr = area_node * c / live;
                    let pa = areas[k as usize];
                    if pa <= 0.0 {
                        continue;
                    }
                    let f = share_sr / pa;
                    let lith = if nl > 0.0 { (nl * f) as f32 } else { 0.0 };
                    reqs.push(RegolithReq {
                        k,
                        pa,
                        weath: if nw > 0.0 { nw * f } else { 0.0 },
                        erode: if ne > 0.0 { ne * f } else { 0.0 },
                        lith,
                        lith_mat: node_lith_mat[node],
                    });
                    steps.push(RegolithStep::Req);
                }
            }
        }
        crate::prof::count("regolith/requests", reqs.len() as u64);
        crate::prof::count("regolith/steps", steps.len() as u64);
        drop(sp);
        let sp = crate::prof::span("regolith/col_apply");

        // Requests grouped by particle (a stable counting sort: each
        // particle's requests stay in the order made).
        let n_part = self.plates.particles.columns().len();
        start.clear();
        start.resize(n_part + 1, 0);
        for r in reqs.iter() {
            start[r.k as usize + 1] += 1;
        }
        for k in 0..n_part {
            start[k + 1] += start[k];
        }
        fill.clear();
        fill.extend_from_slice(start);
        order.clear();
        order.resize(reqs.len(), 0);
        pos_of.clear();
        pos_of.resize(reqs.len(), 0);
        for (r, req) in reqs.iter().enumerate() {
            let at = &mut fill[req.k as usize];
            order[*at as usize] = r as u32;
            pos_of[r] = *at;
            *at += 1;
        }
        done.clear();
        done.resize(reqs.len(), RegolithDone::default());
        let formation_m = sim_detail::tables::strata().sediment.formation_m as f32;
        {
            const CHUNK: usize = 2048;
            let bedding = &sim_detail::tables::strata().bedding;
            let [d, m, c] = h.bedding();
            let (cols, [pdepth, d, m, c]) = self.plates.particles.columns_and_attrs_mut([h.pluton_depth.index(), d, m, c]);
            let beds = crate::bedding::BeddingMut::new([d, m, c]);
            // One work item per run of CHUNK particles: its columns, its
            // pluton depths, its beds and its slice of `done` (grouped order).
            let mut rest: &mut [RegolithDone] = &mut done[..];
            let mut items = Vec::new();
            let mut taken = 0usize;
            for (c, ((view, pd), beds)) in cols.chunks_mut(CHUNK).zip(pdepth.chunks_mut(CHUNK)).zip(beds.chunks(CHUNK)).enumerate() {
                let end = ((c + 1) * CHUNK).min(n_part);
                let upto = start[end] as usize;
                let (mine, tail) = std::mem::take(&mut rest).split_at_mut(upto - taken);
                rest = tail;
                items.push((c * CHUNK, view, pd, beds, mine, taken));
                taken = upto;
            }
            let (reqs, order, start) = (&*reqs, &*order, &*start);
            items.into_par_iter().for_each(|(first, mut view, pd, mut beds, out, out0)| {
                for k in first..(first + CHUNK).min(n_part) {
                    for p in start[k] as usize..start[k + 1] as usize {
                        let q = &reqs[order[p] as usize];
                        let d = &mut out[p - out0];
                        if q.weath > 0.0 {
                            d.weath_col = crate::columns::strip_particle_column_at(&mut view, pd, &mut beds, k - first, k, q.weath);
                        }
                        if q.erode > 0.0 {
                            d.erode_col = crate::columns::strip_particle_column_at(&mut view, pd, &mut beds, k - first, k, q.erode);
                        }
                        if q.lith > 1e-6 {
                            crate::columns::deposit_layer(&mut view, k, RockLayer { material: q.lith_mat as u16, beds: (q.lith_mat >> 16) as u16, thickness: q.lith, age: age_myr }, formation_m);
                            beds.with(k - first, |b| b.deposit(q.lith as f64, bedding));
                            d.lith_pushed = true;
                        }
                    }
                }
            });
        }
        drop(sp);
        let _sp = crate::prof::span("regolith/col_sums");
        let mut next = 0usize;
        for step in steps.iter() {
            match *step {
                RegolithStep::Basement { weathered_m3, stripped_m3 } => {
                    base_weathered_m3 += weathered_m3;
                    base_stripped_m3 += stripped_m3;
                }
                RegolithStep::Req => {
                    let q = &reqs[next];
                    let d = done[pos_of[next] as usize];
                    next += 1;
                    if q.weath > 0.0 {
                        let from_base = (q.weath - d.weath_col).max(0.0);
                        base_weathered_m3 += from_base * q.pa * r2;
                    }
                    if q.erode > 0.0 {
                        let from_base = (q.erode - d.erode_col).max(0.0);
                        col_stripped_m3 += d.erode_col * q.pa * r2;
                        base_stripped_m3 += from_base * q.pa * r2;
                    }
                    if d.lith_pushed {
                        lith_added_m3 += q.lith as f64 * q.pa * r2;
                    }
                }
            }
        }

        drop(_sp);
        self.regolith_scratch = scratch;
        self.rock_budget.column_stripped_m3 += col_stripped_m3;
        self.rock_budget.basement_stripped_m3 += base_stripped_m3;
        self.rock_budget.basement_weathered_m3 += base_weathered_m3;
        self.rock_budget.lithified_m3 += lith_added_m3;
        // Any f32 truncation or missing-particle residual during lithification
        // is tracked so the budget closes to machine precision.
        self.rock_budget.remap_delta_m3 += lith_added_m3 - lith_requested_m3;
    }

    /// One run of the cryosphere over `dt` years on the current climate
    /// (`crate::cryosphere::step`), directly on the adaptive leaves (0e G1 §4.3).
    pub(super) fn step_ice(&mut self, dt: f64) {
        let p = &self.params;
        let c = &self.climate;
        assert_eq!(c.temperature_c.len(), self.space.len(), "climate temperature length mismatch in step_ice");
        let inp = crate::cryosphere::Inputs {
            space: &self.space,
            bed: self.fields.values(H.elevation),
            sea: p.sea_level_m,
            area_m2: &self.area_m2,
            radius_m: p.radius_m,
            temperature_c: &c.temperature_c,
            amplitude_k: &c.temperature_amplitude_k,
            precip_m_yr: &c.precip_m_yr,
            seasonality: &c.precip_seasonality,
            phase: &c.precip_phase,
            lapse_k_per_km: p.climate.lapse_k_per_km,
            water_density_kg_m3: p.tectonics.water_density_kg_m3,
            rain_snow: crate::cryosphere::rain_snow(),
        };
        let mut ice = self.fields.values(H.ice).to_vec();
        crate::cryosphere::step(&p.ice, &inp, &mut ice, &mut self.cryosphere, dt);
        self.fields.values_mut(H.ice).copy_from_slice(&ice);
    }

    /// Water held in the ice, m³ (taken from the ocean).
    pub fn ice_water_m3(&self) -> f64 {
        crate::cryosphere::ice_water_m3(self.fields.values(H.ice), &self.area_m2, self.params.tectonics.water_density_kg_m3)
    }

    /// Ice cover per leaf, 0 or 1: glacier ice thicker than `ice.cover_m`,
    /// or sea ice where the sea's annual mean air temperature is below
    /// `climate.ice_temp_c` (the cryosphere has no sea ice; decision 49).
    pub fn ice_cover(&self) -> Vec<f64> {
        (0..self.space.len()).map(|i| if self.ice_covered(i) { 1.0 } else { 0.0 }).collect()
    }

    /// Whether leaf `i` is under ice (see [`World::ice_cover`]).
    pub fn ice_covered(&self, i: usize) -> bool {
        let p = &self.params;
        let sea_ice = self.fields.values(H.elevation)[i] <= p.sea_level_m
            && self.climate.temperature_c.get(i).is_some_and(|&t| t < p.climate.ice_temp_c);
        self.fields.values(H.ice)[i] > p.ice.cover_m || sea_ice
    }

    /// Glacier cover per leaf, 0 or 1 (`ice.cover_m`; no sea ice).
    pub fn glacier_cover(&self) -> Vec<f64> {
        let cover_m = self.params.ice.cover_m;
        self.fields.values(H.ice).iter().map(|&h| if h > cover_m { 1.0 } else { 0.0 }).collect()
    }

    /// Deep water cycle and escape, once per plate step (`geochem::GeochemState::step_water`).
    fn water_cycle(&mut self, dt_yr: f64) {
        self.geochem.step_water(
            &self.params.geochem,
            crate::geochem::WaterInputs {
                elevation: self.fields.values(H.elevation),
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
        let ice = self.ice_cover();
        self.geochem.step_carbon(
            &self.params.geochem,
            crate::geochem::CarbonInputs {
                elevation: self.fields.values(H.elevation),
                area_m2: &self.area_m2,
                sea_level_m: self.params.sea_level_m,
                ice_cover: &ice,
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
    /// Solve soil and sea nutrients for the leaves in `chunk` (the
    /// scheduler's due range). With `cadence` 1 the solution is written
    /// directly; otherwise each solved leaf gets the tendency
    /// `(solved − current) / cadence`, applied every tick, so the field
    /// moves smoothly between solves.
    pub(super) fn update_fertility(&mut self, chunk: std::ops::Range<usize>, cadence: u32, scale_vegetation: bool) {
        let g = &self.params.geochem;
        let sea = self.params.sea_level_m;
        let c = &self.climate;
        let n = self.space.len();
        let elev = self.fields.values(H.elevation);
        let land: Vec<usize> = (0..n).filter(|&i| elev[i] > sea).collect();
        // With particles under the leaves the bedrock is the exposed material,
        // found for the leaves in the chunk at once.
        let rock = (!self.plates.particles.is_empty()).then(|| {
            let (lo, hi) = (chunk.start, chunk.end);
            self.exposed_materials_where(|i| i >= lo && i < hi && elev[i] > sea)
        });
        let mean_runoff = land.iter().map(|&i| c.runoff_m_yr[i]).sum::<f64>() / land.len().max(1) as f64;
        let mean_cell_runoff = self.runoff.iter().sum::<f64>() / land.len().max(1) as f64;
        let (soil, water): (Vec<f64>, Vec<f64>) = chunk
            .clone()
            .into_par_iter()
            .map(|i| {
                let dust = c.dust_deposition_m_yr[i] * 1000.0 * g.fertility_dust;
                if self.fields.values(H.elevation)[i] > sea {
                    let weathering = g.fertility_weathering
                        * (c.runoff_m_yr[i] / mean_runoff.max(1e-9)).max(0.0).powf_d(g.weathering_runoff_exponent)
                        * ((c.temperature_c[i] - g.fertility_weathering_reference_c.get()) / g.weathering_temp_efold_k.get()).exp_d()
                        // What the rock has to give: basalt rich, quartz sandstone poor.
                        * match &rock {
                            Some(m) => crate::ground::parent_nutrients_of(m[i]),
                            None => crate::ground::parent_nutrients(self, i),
                        };
                    let ash = g.fertility_ash * self.fields.values(H.uplift)[i].max(0.0) * 1000.0;
                    let sediment = g.fertility_sediment * self.fields.values(H.surface_load)[i].max(0.0);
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
        if cadence <= 1 {
            self.fields.values_mut(H.soil_fertility)[chunk.clone()].copy_from_slice(&soil);
            self.fields.values_mut(H.sea_fertility)[chunk].copy_from_slice(&water);
        } else {
            let n = cadence as f64;
            for (field, solved) in [(H.soil_fertility, &soil), (H.sea_fertility, &water)] {
                let now = self.fields.values(field)[chunk.clone()].to_vec();
                let rate = &mut self.fields.tendency_mut(field)[chunk.clone()];
                for ((r, s), v) in rate.iter_mut().zip(solved).zip(&now) {
                    *r = (s - v) / n;
                }
            }
        }
        if scale_vegetation {
            let soil_now = self.fields.values(H.soil_fertility);
            for (v, s) in self.climate.vegetation.iter_mut().zip(soil_now) {
                *v *= floor + (1.0 - floor) * s;
            }
        }
    }
}

/// Slot `0..cadence` within a process's cycle such that `slot == cadence - 1`
/// falls on the exact tick where `(tick % cadence) == phase`.
#[inline]
fn cycle_slot(tick: u64, cadence: u32, phase: u32) -> u32 {
    let c = cadence.max(1) as u64;
    let p = (phase % cadence.max(1)) as u64;
    ((tick + c - ((p + 1) % c)) % c) as u32
}

// ------------------------------------------------------------- digest

/// FNV-1a over raw bits: stable across Rust versions, unlike `DefaultHasher`.
struct DigestFnv(u64);
impl DigestFnv {
    fn new() -> Self {
        DigestFnv(0xcbf2_9ce4_8422_2325)
    }
    fn u64(&mut self, v: u64) {
        for b in v.to_le_bytes() {
            self.0 ^= b as u64;
            self.0 = self.0.wrapping_mul(0x100_0000_01b3);
        }
    }
    fn f(&mut self, v: f64) {
        self.u64(v.to_bits());
    }
    fn fs(&mut self, v: &[f64]) {
        self.u64(v.len() as u64);
        v.iter().for_each(|&x| self.f(x));
    }
}

impl World {
    /// A digest of the state that every subsystem writes into (FNV-1a over
    /// raw bits, in a fixed order): two runs that agree here agree on the
    /// planet. Used by the determinism tests and the headless checker.
    pub fn digest(&self) -> u64 {
        let w = self;

        let mut h = DigestFnv::new();
        h.f(w.time_yr);
        h.fs(w.elevation());
        h.fs(w.uplift());
        h.fs(w.surface_load());
        h.fs(w.erodibility());
        h.fs(w.soil_fertility());
        h.fs(w.sea_fertility());
        let t = &w.crust;
        t.plate.iter().for_each(|&k| h.u64(k as u64));
        t.continental.iter().for_each(|&c| h.u64(c as u64));
        h.fs(&t.age_myr);
        h.fs(&t.thickness_m);
        h.fs(&t.dynamic_topo);
        h.u64(w.plates.plates.len() as u64);
        h.u64(w.plates.plumes.len() as u64);
        h.fs(&w.climate.temperature_c);
        h.fs(&w.climate.precip_m_yr);
        h.fs(&w.climate.runoff_m_yr);
        h.fs(&w.flow.discharge);
        let c = &w.params.climate;
        h.f(w.params.sea_level_m);
        h.f(c.co2_ubar.get());
        h.f(c.o2_bar.get());
        h.f(c.ch4_ubar.get());
        h.f(w.geochem.degassed_m3);
        h.f(w.geochem.regassed_m3);
        h.f(w.delivered_water_m3);
        h.f(w.sediment_to_deep_ocean_m3);
        h.u64(w.impacts.len() as u64);
        h.u64(w.life.lineages.len() as u64);
        h.u64(w.life.tree.len() as u64);
        h.f(w.life.totals.biomass);
        for l in &w.life.lineages {
            h.fs(&l.rich.iter().map(|&x| x as f64).collect::<Vec<_>>());
        }
        h.fs(&w.life.cover);
        h.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The silicate-weathering thermostat pulls a CO2 spike back toward
    /// balance within a few carbon timescales.
    #[test]
    fn weathering_thermostat_recovers_from_co2_spike() {
        let mut w = World::new(5, 3, Params::default());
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
        let mut w = World::new(5, 3, Params::default());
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
        let mut w = World::new(5, 3, Params::default());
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
        let mut w = World::new(5, 3, params);
        for _ in 0..200 {
            w.step(1e5);
        }
        assert!(w.params.climate.o2_bar.get() < 0.02, "O2 {:.3}", w.params.climate.o2_bar);
        let veg = w.climate.vegetation.iter().cloned().fold(0.0, f64::max);
        assert!(veg < 1e-6, "vegetation without plants: {veg}");
    }

    /// Methane behaves as a physical stock (fluxes vs O2-dependent
    /// photochemical destruction): ~10 kyr lifetime in anoxic air, ~10 yr in
    /// modern oxic air, decaying smoothly over short steps and scaling with
    /// lifetime rather than relaxing to a fixed target.
    #[test]
    fn ch4_is_a_physical_stock() {
        let ep = crate::evolution::EvolutionParams::default();
        assert!((ep.ch4_lifetime_yr(0.0) - 10_000.0).abs() < 1e-6);
        assert!((ep.ch4_lifetime_yr(0.21) - 9.5147).abs() < 0.1, "oxic lifetime {:.2} yr", ep.ch4_lifetime_yr(0.21));

        // Anoxic lifeless planet starting with a 1000 µbar CH4 pulse decays on
        // the 10 kyr timescale (not jumping to equilibrium in one 5 kyr step).
        let mut p = Params::default();
        p.evolution.biosphere = "lifeless".into();
        p.climate.o2_bar = crate::units::In::new(0.0);
        p.climate.ch4_ubar = crate::units::In::new(1000.0);
        let mut w = World::new(3, 1, p.clone());
        w.step(5_000.0); // 0.5 anoxic lifetimes -> ~1000 / 1.5 ≈ 667 µbar
        let after_half = w.params.climate.ch4_ubar.get();
        assert!((550.0..750.0).contains(&after_half), "expected gradual decay after 5 kyr, got {after_half:.1} µbar");

        // At steady state in anoxic air, abiotic CH4 scales with lifetime.
        for _ in 0..30 {
            w.step(1e5);
        }
        let steady_1x = w.params.climate.ch4_ubar.get();
        assert!((5.0..20.0).contains(&steady_1x), "anoxic abiotic CH4 {steady_1x:.2} µbar");

        let mut p2 = p.clone();
        p2.evolution.ch4_lifetime_anoxic_kyr = crate::units::In::new(20.0);
        let mut w2 = World::new(3, 1, p2);
        for _ in 0..40 {
            w2.step(1e5);
        }
        let steady_2x = w2.params.climate.ch4_ubar.get();
        assert!(
            (steady_2x / steady_1x - 2.0).abs() < 0.1,
            "doubling anoxic lifetime should double steady CH4: {steady_1x:.2} vs {steady_2x:.2}"
        );

        // Raising O2 to modern 0.21 bar collapses CH4 by ~1000×.
        w.params.climate.o2_bar = crate::units::In::new(0.21);
        w.step(1e5);
        let oxic = w.params.climate.ch4_ubar.get();
        assert!(oxic < 0.05 && oxic > 0.001, "oxic abiotic CH4 {oxic:.5} µbar");
    }
}
