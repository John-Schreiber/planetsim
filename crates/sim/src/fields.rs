//! The world's fields: one declaration each (sim-space §4, port plan §2.5
//! and §3.17).
//!
//! Two groups, one list ([`all`]):
//! - **Stored** fields live in the world's [`FieldSet`] (`World::fields`):
//!   declared here in a fixed order, so their handles ([`h`]) are the same
//!   in every world, saved by id in snapshots (G12), with tendencies.
//! - **Derived** fields are recomputed by their module every tick or every
//!   solve and stay in that module's arrays (the climate's leaf fields,
//!   routing, the plates' leaf arrays gathered from particles, coasts,
//!   life's cover). They are declared here too, with units, definition and
//!   presentation kind, and read by id through `World::field`; a test
//!   checks that every declaration has a reader and that the readers cover
//!   nothing undeclared.
//!
//! Every declaration carries a presentation kind (pace spec §2.3):
//! `linear` by default; `plate` for fields that ride the crust; `discrete`
//! for ids and classes; `vector` for vector components.

use std::borrow::Cow;
use std::sync::LazyLock;

use sim_space::{Field, FieldDecl, FieldSet, Present};

use crate::dmath::DetMath;
use crate::units::{Celsius, Deg, M, MPerS, MPerYr, Myr, One};

/// Handles of the stored fields, in declaration order.
#[derive(Clone, Copy, Debug)]
pub struct Handles {
    pub elevation: Field<M>,
    pub uplift: Field<MPerYr>,
    pub surface_load: Field<M>,
    pub soil_fertility: Field<One>,
    pub sea_fertility: Field<One>,
    pub erodibility: Field<One>,
    pub ice: Field<M>,
    pub regolith: Field<M>,
    pub regolith_mix_clay: Field<One>,
    pub regolith_mix_sand: Field<One>,
    pub regolith_mix_coarse: Field<One>,
    pub regolith_mix_salt: Field<One>,
}

/// Declare the stored fields into `fs` (always first, always in this
/// order). Data fields from `fields.toml` follow, declared by the loader.
pub fn declare(fs: &mut FieldSet) -> Handles {
    Handles {
        elevation: fs.declare(
            FieldDecl::intensive::<M>("elevation")
                .about("elevation", "Mean surface height of the leaf relative to the sea-level datum (rock or sea floor; ice and water not included).")
                .present(Present::Plate),
        ),
        uplift: fs.declare(
            FieldDecl::intensive::<MPerYr>("uplift")
                .about("crustal thickening", "Crustal thickening rate from tectonics and plumes; the surface rises by its isostatic share (~15 %).")
                .present(Present::Plate),
        ),
        surface_load: fs.declare(
            FieldDecl::intensive::<M>("surface_load")
                .about("surface load", "Net thickness added (+) or removed (−) by surface processes; rides with the crust and is compensated flexurally.")
                .present(Present::Plate),
        ),
        soil_fertility: fs.declare(
            FieldDecl::intensive::<One>("soil_fertility")
                .about("soil nutrients", "Nutrient index of the soil on land, 0–1 (weathering of the parent rock, leaching, life).")
                .with_default(0.5),
        ),
        sea_fertility: fs.declare(
            FieldDecl::intensive::<One>("sea_fertility")
                .about("sea nutrients", "Nutrient index of the surface water at sea, 0–1 (upwelling, river input, shelf).")
                .with_default(0.5),
        ),
        erodibility: fs.declare(
            FieldDecl::intensive::<One>("erodibility")
                .about("erodibility", "Stream-power erodibility relative to bare rock (roots protect, burrowers loosen).")
                .with_default(1.0),
        ),
        ice: fs.declare(
            FieldDecl::intensive::<M>("ice")
                .about("ice", "Thickness of glacier ice on the leaf (m of ice per area): grows by snowfall, melts by positive degree-years, flows downhill as shallow ice, calves where it floats (`crate::cryosphere`). Its water is taken from the ocean."),
        ),
        regolith: fs.declare(
            FieldDecl::intensive::<M>("regolith")
                .about("regolith", "Thickness of loose cover (soil, sediment) over bedrock: produced by weathering (soil production falls off with depth), removed first by erosion, added by deposition and dust fall (`World::update_regolith`)."),
        ),
        regolith_mix_clay: fs.declare(
            FieldDecl::intensive::<One>("regolith_mix_clay")
                .about("regolith clay fraction", "Clay fraction of the loose regolith cover, 0–1 (0c row 16).")
                .with_default(0.25),
        ),
        regolith_mix_sand: fs.declare(
            FieldDecl::intensive::<One>("regolith_mix_sand")
                .about("regolith sand fraction", "Sand fraction of the loose regolith cover, 0–1 (0c row 16).")
                .with_default(0.35),
        ),
        regolith_mix_coarse: fs.declare(
            FieldDecl::intensive::<One>("regolith_mix_coarse")
                .about("regolith coarse fraction", "Coarse/gravel/scree fraction of the loose regolith cover, 0–1 (0c row 16).")
                .with_default(0.40),
        ),
        regolith_mix_salt: fs.declare(
            FieldDecl::intensive::<One>("regolith_mix_salt")
                .about("regolith salt fraction", "Evaporite/salt fraction of the loose regolith cover, 0–1 (0c row 16).")
                .with_default(0.0),
        ),
    }
}

/// The stored fields' handles (the same for every world's set):
/// `H.elevation`.
pub static H: LazyLock<Handles> = LazyLock::new(|| declare(&mut FieldSet::new(0)));

/// The stored fields' handles (the same as [`H`]).
pub fn h() -> &'static Handles {
    &H
}

/// A fresh set for `leaves` leaves: the stored fields at their defaults.
pub fn new_set(leaves: usize) -> FieldSet {
    let mut fs = FieldSet::new(leaves);
    declare(&mut fs);
    fs
}

/// A world's set: the stored fields, then the data fields of every layer
/// of `fields.toml` (core, then mods in load order). A data file that fails
/// to load is reported and skipped (the checker fails on it).
pub fn new_set_with_data(leaves: usize) -> FieldSet {
    let mut fs = new_set(leaves);
    let file = sim_space::fields::fields_file();
    if let Err(e) = sim_core::data::data_layers(&file).and_then(|l| fs.load_data("fields.toml", &l)) {
        eprintln!("fields.toml: {e}");
    }
    fs
}

/// A world's values of one derived field, by its reader.
pub type Reader = for<'a> fn(&'a crate::World) -> Cow<'a, [f64]>;

/// A derived field: its declaration and how to read it from a world. The
/// one list of derived fields ([`DERIVED`]): declarations, the UI's
/// and Luau's lists and `World::field` all come from it.
pub struct Derived {
    pub decl: FieldDecl,
    pub read: Reader,
}

fn b(v: &[f64]) -> Cow<'_, [f64]> {
    Cow::Borrowed(v)
}

fn o<'a>(v: Vec<f64>) -> Cow<'a, [f64]> {
    Cow::Owned(v)
}

/// A per-leaf output that is empty until its module first runs: zeros
/// until then.
fn pad<'a>(w: &crate::World, v: &'a [f64]) -> Cow<'a, [f64]> {
    if v.len() == w.space.len() { Cow::Borrowed(v) } else { Cow::Owned(vec![0.0; w.space.len()]) }
}

fn r(decl: FieldDecl, read: Reader) -> Derived {
    Derived { decl: decl.derived(), read }
}

/// The derived fields with their readers, in a fixed order (ids are
/// `core:`).
pub static DERIVED: LazyLock<Vec<Derived>> = LazyLock::new(|| {
    let mut list = vec![
        // Climate (on the climate's coarse view, prolonged to the leaves).
        r(
            FieldDecl::intensive::<Celsius>("temperature").about(
                "air temperature",
                "Annual mean air temperature at `air_height_m` (microclimate.toml) above the leaf's mean core:elevation (sea surface at sea); lapse-corrected from the climate node. Microclimate's lapse correction relies on this definition.",
            ),
            |w| b(&w.climate.temperature_c),
        ),
        r(
            FieldDecl::intensive::<MPerYr>("precipitation")
                .about("precipitation", "Annual precipitation, water equivalent."),
            |w| b(&w.climate.precip_m_yr),
        ),
        r(
            FieldDecl::intensive::<One>("precipitation_phase").about(
                "wettest season",
                "When precipitation peaks, as a fraction of the year after the warmest month: 0 = with the warmth (summer monsoon), 0.5 = winter rain (Mediterranean). The rain belts read at the ITCZ's summer and winter positions (`climate::seasons`).",
            ),
            |w| b(&w.climate.precip_phase),
        ),
        r(
            FieldDecl::intensive::<One>("precipitation_seasonality").about(
                "rain seasonality",
                "Amplitude of the yearly precipitation cycle relative to its mean, 0 (even) to 1 (all in one season); rain is one cosine through the year peaking at core:precipitation_phase.",
            ),
            |w| b(&w.climate.precip_seasonality),
        ),
        r(
            FieldDecl::intensive::<crate::units::Kelvin>("temperature_amplitude").about(
                "seasonal temperature swing",
                "Half the yearly range of monthly mean temperature: solstice insolation difference over the heat capacity of the mixed layer at sea or of land inland (`climate::seasons`).",
            ),
            |w| b(&w.climate.temperature_amplitude_k),
        ),
        r(
            FieldDecl::intensive::<MPerYr>("runoff").about("runoff", "Precipitation minus evaporation that leaves the leaf as surface water."),
            |w| b(&w.climate.runoff_m_yr),
        ),
        r(
            FieldDecl::intensive::<One>("vegetation")
                .about("potential vegetation", "Share of the leaf plants could cover, from climate alone, 0–1."),
            |w| b(&w.climate.vegetation),
        ),
        r(
            FieldDecl::intensive::<One>("soil_moisture").about(
                "soil moisture",
                "How wet the ground is, 0–1: actual over potential evapotranspiration, (precipitation − runoff) / PET, capped at 1 (1 where PET is zero and it rains); lakes and the sea count as wet. Derived until hydrology stores it.",
            ),
            |w| o(soil_moisture(w)),
        ),
        r(
            FieldDecl::intensive::<One>("humidity").about(
                "relative humidity",
                "Column water vapour over its saturation at the air temperature, 0–1, on the climate's view, prolonged to the leaves. Derived until the air shells (0e).",
            ),
            |w| o(humidity(w)),
        ),
        r(
            FieldDecl::intensive::<One>("cloud_fraction").about(
                "cloud fraction",
                "Sky share under cloud, 0–1, from core:humidity by Sundqvist's scheme: 1 − √((1 − RH) / (1 − RH_c)) above `atmosphere.cloud_critical_humidity`. Derived until the air shells (0e).",
            ),
            |w| o(cloud_fraction(w)),
        ),
        r(
            FieldDecl::intensive::<MPerS>("wind.east").about(
                "wind (east)",
                "Mean wind at `wind_height_m` (microclimate.toml) over open ground, eastward component.",
            )
            .present(Present::Vector),
            |w| o(w.climate.wind.iter().map(|v| v[0]).collect()),
        ),
        r(
            FieldDecl::intensive::<MPerS>("wind.north").about(
                "wind (north)",
                "Mean wind at `wind_height_m` (microclimate.toml) over open ground, northward component.",
            )
            .present(Present::Vector),
            |w| o(w.climate.wind.iter().map(|v| v[1]).collect()),
        ),
        r(
            FieldDecl::intensive::<MPerS>("current.east")
                .about("surface current (east)", "Ocean surface current, eastward component (wind drift and gyres).")
                .present(Present::Vector),
            |w| o(w.climate.current.iter().map(|v| v[0]).collect()),
        ),
        r(
            FieldDecl::intensive::<MPerS>("current.north")
                .about("surface current (north)", "Ocean surface current, northward component (wind drift and gyres).")
                .present(Present::Vector),
            |w| o(w.climate.current.iter().map(|v| v[1]).collect()),
        ),
        r(
            FieldDecl::intensive::<crate::units::Kelvin>("sst_anomaly")
                .about("sea surface temperature anomaly", "Sea surface temperature minus the zonal mean, from currents and upwelling."),
            |w| b(&w.climate.sst_anomaly),
        ),
        r(
            FieldDecl::intensive::<One>("upwelling").about("upwelling", "Upwelling strength at sea, 0–1."),
            |w| b(&w.climate.upwelling_k),
        ),
        // Cryosphere.
        r(
            FieldDecl::intensive::<MPerYr>("mass_balance").about(
                "ice mass balance",
                "Surface mass balance at the ice surface, m of water per year: snowfall (shared rain–snow partition) minus melt (positive degree-years); on bare ground what a thin patch would gain or lose.",
            ),
            |w| pad(w, &w.cryosphere.mass_balance_m_yr),
        ),
        r(
            FieldDecl::intensive::<crate::units::M3PerYr>("meltwater")
                .about("meltwater", "Melt leaving the leaf's ice, m³/yr."),
            |w| pad(w, &w.cryosphere.meltwater_m3_yr),
        ),
        r(
            FieldDecl::intensive::<MPerYr>("ice_velocity.east")
                .about("ice velocity (east)", "Depth-mean shallow-ice velocity, eastward component.")
                .present(Present::Vector),
            |w| o((0..w.space.len()).map(|i| w.cryosphere.velocity.get(i).map_or(0.0, |v| v[0])).collect()),
        ),
        r(
            FieldDecl::intensive::<MPerYr>("ice_velocity.north")
                .about("ice velocity (north)", "Depth-mean shallow-ice velocity, northward component.")
                .present(Present::Vector),
            |w| o((0..w.space.len()).map(|i| w.cryosphere.velocity.get(i).map_or(0.0, |v| v[1])).collect()),
        ),
        // Routing.
        r(
            FieldDecl::intensive::<crate::units::M3PerYr>("discharge").about("discharge", "River discharge through the leaf."),
            |w| b(&w.flow.discharge),
        ),
        r(
            FieldDecl::intensive::<MPerYr>("erosion_rate").about(
                "erosion rate",
                "Lowering of the surface by erosion over the last tick (negative where sediment is laid down), m/yr. Zero until erosion first runs.",
            ),
            |w| pad(w, &w.erosion_rate),
        ),
        r(
            FieldDecl::intensive::<crate::units::KgPerM3>("suspended_sediment").about(
                "suspended sediment",
                "River load per water: net eroded rock (core:erosion_rate × area × `SEDIMENT_DENSITY_KG_M3`) gathered downstream along the drainage, over the erosive discharge (the river's flow, never below the accumulated floor runoff that did the eroding). Zero at sea and where no water flows.",
            ),
            |w| o(suspended_sediment(w)),
        ),
        r(
            FieldDecl::intensive::<M>("lake_level").about("water surface", "Height of the filled surface (lake level where a lake stands, else the ground)."),
            |w| b(&w.flow.filled),
        ),
        r(
            FieldDecl::intensive::<One>("lake_fraction").about("lake share", "Share of the leaf under standing water, 0–1."),
            |w| b(&w.flow.lake_fraction),
        ),
        // Crust, gathered from the plates' particles every tick.
        r(
            FieldDecl::intensive::<One>("plate").about("plate", "Id of the plate whose crust wins the leaf.").present(Present::Discrete),
            |w| o(w.crust.plate.iter().map(|&p| p as f64).collect()),
        ),
        r(
            FieldDecl::intensive::<One>("continental")
                .about("continental crust", "1 where the winning crust is continental, else 0.")
                .present(Present::Discrete),
            |w| o(w.crust.continental.iter().map(|&c| c as u8 as f64).collect()),
        ),
        r(
            FieldDecl::intensive::<Myr>("exposure_age").about(
                "exposure age",
                "Age since formation/exposure of the rock layer exposed at this leaf's sub-grid depth (L1 #36).",
            ),
            |w| o((0..w.space.len()).map(|i| w.exposed_rock(i).exposure_age_myr).collect()),
        ),
        r(
            FieldDecl::intensive::<Myr>("crust_age").about("crust age", "Age of the crust at the leaf.").present(Present::Plate),
            |w| b(&w.crust.age_myr),
        ),
        r(
            FieldDecl::intensive::<M>("crust_thickness")
                .about("crust thickness", "Thickness of the crust at the leaf.")
                .present(Present::Plate),
            |w| b(&w.crust.thickness_m),
        ),
        r(
            FieldDecl::intensive::<One>("boundary")
                .about("plate boundary", "Boundary class at the leaf (tectonics::Boundary as a number).")
                .present(Present::Discrete),
            |w| o(w.crust.boundary.iter().map(|&x| x as u8 as f64).collect()),
        ),
        // Coasts and life.
        r(
            FieldDecl::intensive::<One>("coast")
                .about("coast type", "Dominant coast type per shoreline leaf (coast::CoastType as a number; 0 off the shore).")
                .present(Present::Discrete),
            |w| o((0..w.space.len()).map(|i| w.coast.kind.get(i).copied().unwrap_or(0) as f64).collect()),
        ),
        r(
            FieldDecl::intensive::<One>("life_cover").about(
                "life cover",
                "Share of the ground or water life covers, 0–1: the leaf's life region's cover (regions are cube level `life.regions_level`), blended by `life.coupling`.",
            ),
            |w| o(w.life_cover()),
        ),
        r(
            FieldDecl::intensive::<crate::units::Yr>("fire_regime").about(
                "fire return interval",
                "Years between wildfires on the leaf: life.fire_return over the leaf's wildfire activity (its own dryness, warmth and ice with its life region's land plant cover, set fires and fire-makers), capped at life.fire_return_max; the cap at sea and where nothing burns.",
            ),
            |w| {
                let ep = &w.params.evolution;
                let f = &w.life.fire_leaf;
                o((0..w.space.len())
                    .map(|i| match f.get(i) {
                        Some(&a) if a > 0.0 => (ep.fire_return_yr / a).min(ep.fire_return_max_yr),
                        _ => ep.fire_return_max_yr,
                    })
                    .collect())
            },
        ),
        r(
            FieldDecl::intensive::<Deg>("latitude").about("latitude", "Latitude of the leaf's sample."),
            |w| o(w.space.samples().iter().map(|p| p[2].clamp(-1.0, 1.0).asin_d().to_degrees()).collect()),
        ),
        // Band 0 & Band 1 derived fields (docs/band0-spec.md §3.1, docs/band1-spec.md §3.3).
        r(
            FieldDecl::intensive::<One>("aridity").about(
                "aridity index",
                "Annual precipitation over potential evapotranspiration (P / PET), capped at 10; 0 in dry deserts, > 1 in humid climates.",
            ),
            |w| o(aridity(w)),
        ),
        r(
            FieldDecl::intensive::<MPerS>("wind_gust").about(
                "wind gust",
                "Peak gust speed at wind_height_m derived from mean wind, precipitation seasonality and cloudiness.",
            ),
            |w| o(wind_gust(w)),
        ),
        r(
            FieldDecl::intensive::<MPerYr>("rain_erosivity").about(
                "rain erosivity",
                "Effective erosive rainfall intensity index from annual liquid precipitation and seasonality.",
            ),
            |w| o(rain_erosivity(w)),
        ),
        r(
            FieldDecl::intensive::<One>("discharge_variability").about(
                "discharge variability",
                "Ratio of bankfull to mean river discharge, from precipitation seasonality and snowmelt share.",
            ),
            |w| o(discharge_variability(w)),
        ),
        r(
            FieldDecl::intensive::<crate::units::WPerM>("wave_energy").about(
                "wave energy",
                "Fetch-limited deep-water wave energy flux at the coast and sea surface, W/m; zero inland.",
            ),
            |w| o(wave_fields(w).0),
        ),
        r(
            FieldDecl::intensive::<crate::units::Sec>("wave_period").about(
                "wave period",
                "Fetch-limited peak wave period at the coast and sea surface, s; zero inland.",
            ),
            |w| o(wave_fields(w).1),
        ),
        r(
            FieldDecl::intensive::<Deg>("wave_direction").about(
                "wave direction",
                "Azimuth (degrees clockwise from north) from which waves approach; zero inland or calm.",
            ),
            |w| o(wave_fields(w).2),
        ),
        r(
            FieldDecl::intensive::<M>("relief").about(
                "local relief",
                "Elevation range within RELIEF_WINDOW_KM around the leaf (same physical definition as the refinement signal core:relief).",
            ),
            |w| o(relief(w)),
        ),
    ];
    // Coast scores per type (one source of truth from `coast::TYPES`, 0d plan §3.4).
    fn read_coast_score<const K: usize>(w: &crate::World) -> Cow<'_, [f64]> {
        o((0..w.space.len()).map(|i| w.coast.scores.get(i).map_or(0.0, |s| s[K] as f64)).collect())
    }
    const SCORE_READERS: [Reader; crate::coast::COAST_TYPES] = [
        read_coast_score::<0>,
        read_coast_score::<1>,
        read_coast_score::<2>,
        read_coast_score::<3>,
        read_coast_score::<4>,
        read_coast_score::<5>,
        read_coast_score::<6>,
        read_coast_score::<7>,
        read_coast_score::<8>,
        read_coast_score::<9>,
    ];
    for (idx, kind) in crate::coast::TYPES.iter().enumerate() {
        let name = format!("coast_score.{}", kind.id());
        let label = format!("coast score ({})", kind.name());
        list.push(r(
            FieldDecl::intensive::<One>(&name).about(&label, "Smooth 0–1 coast type score; core:coast is their argmax."),
            SCORE_READERS[idx],
        ));
    }
    list
});

/// The derived fields' declarations, in order.
pub fn derived() -> Vec<FieldDecl> {
    DERIVED.iter().map(|d| d.decl.clone()).collect()
}

/// Every declaration: stored, then derived. Snapshots, the UI, Luau views
/// and the presenter derive their lists from this.
pub fn all() -> Vec<FieldDecl> {
    let fs = new_set(0);
    fs.decls().map(|(_, d)| d.clone()).chain(derived()).collect()
}

/// Density of eroded rock carried as sediment, kg/m³ (quartz and
/// feldspar grains).
pub const SEDIMENT_DENSITY_KG_M3: f64 = 2650.0;

fn soil_moisture(w: &crate::World) -> Vec<f64> {
    let (c, cp, sea) = (&w.climate, &w.params.climate, w.params.sea_level_m);
    let elev = w.elevation();
    (0..w.space.len())
        .map(|i| {
            if elev[i] <= sea || c.temperature_c.len() != elev.len() {
                return if elev[i] <= sea { 1.0 } else { 0.0 };
            }
            let (p, et) = (c.precip_m_yr[i], (c.precip_m_yr[i] - c.runoff_m_yr[i]).max(0.0));
            let pet = cp.pet_m_yr(c.temperature_c[i]);
            let beta = if pet > 1e-9 { (et / pet).min(1.0) } else if p > 0.0 { 1.0 } else { 0.0 };
            let lake = w.flow.lake_fraction.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            beta.max(lake)
        })
        .collect()
}

fn humidity(w: &crate::World) -> Vec<f64> {
    let (cl, cp) = (&w.climate_grid.climate, &w.params.climate);
    let rh: Vec<f64> = cl
        .moisture
        .iter()
        .zip(&cl.temperature_c)
        .map(|(&q, &t)| (q / cp.saturation_kg_m2(t).max(1e-12)).clamp(0.0, 1.0))
        .collect();
    w.climate_grid.prolong(&rh).into_iter().map(|h| h.clamp(0.0, 1.0)).collect()
}

/// Sundqvist's cloud cover for relative humidity `rh` and critical
/// humidity `rh_c`.
pub fn sundqvist(rh: f64, rh_c: f64) -> f64 {
    if rh <= rh_c {
        0.0
    } else {
        1.0 - ((1.0 - rh.min(1.0)) / (1.0 - rh_c).max(1e-9)).sqrt()
    }
}

fn cloud_fraction(w: &crate::World) -> Vec<f64> {
    let rh_c = w.params.climate.cloud_critical_humidity;
    humidity(w).into_iter().map(|h| sundqvist(h, rh_c)).collect()
}

fn suspended_sediment(w: &crate::World) -> Vec<f64> {
    let n = w.space.len();
    let (f, sea) = (&w.flow, w.params.sea_level_m);
    if w.erosion_rate.len() != n || f.stack.len() != n {
        return vec![0.0; n];
    }
    // Net eroded volume flowing out of each leaf, m³/yr: its own erosion
    // plus what its donors send, never below zero (deposition drops load).
    let mut load: Vec<f64> = w.erosion_rate.iter().zip(&w.area_m2).map(|(e, a)| e * a).collect();
    for &k in f.stack.iter().rev() {
        let k = k as usize;
        load[k] = load[k].max(0.0);
        let to = f.receiver[k] as usize;
        if to != k {
            load[to] += load[k];
        }
    }
    let elev = w.elevation();
    (0..n)
        .map(|i| {
            let q = f.erosive_discharge[i];
            if elev[i] <= sea || q <= 1.0 { 0.0 } else { load[i] * SEDIMENT_DENSITY_KG_M3 / q }
        })
        .collect()
}

fn aridity(w: &crate::World) -> Vec<f64> {
    let n = w.space.len();
    let (c, cp) = (&w.climate, &w.params.climate);
    if c.temperature_c.len() != n {
        return vec![0.0; n];
    }
    (0..n)
        .map(|i| {
            let p = c.precip_m_yr[i].max(0.0);
            let pet = cp.pet_m_yr(c.temperature_c[i]);
            if pet > 1e-6 {
                (p / pet).min(10.0)
            } else if p > 0.0 {
                10.0
            } else {
                0.0
            }
        })
        .collect()
}

fn wind_gust(w: &crate::World) -> Vec<f64> {
    let n = w.space.len();
    let c = &w.climate;
    if c.wind.len() != n {
        return vec![0.0; n];
    }
    let cloud = cloud_fraction(w);
    (0..n)
        .map(|i| {
            let u = c.wind[i][0].hypot_d(c.wind[i][1]);
            let seas = c.precip_seasonality.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let cl = cloud[i].clamp(0.0, 1.0);
            u * (1.4 + 0.4 * seas + 0.3 * cl)
        })
        .collect()
}

fn rain_erosivity(w: &crate::World) -> Vec<f64> {
    let n = w.space.len();
    let (c, sea) = (&w.climate, w.params.sea_level_m);
    let elev = w.elevation();
    if c.precip_m_yr.len() != n {
        return vec![0.0; n];
    }
    let rs = crate::cryosphere::rain_snow();
    (0..n)
        .map(|i| {
            if elev[i] <= sea {
                return 0.0;
            }
            let rain_frac = 1.0 - rs.snow_fraction(c.temperature_c[i]);
            let seas = c.precip_seasonality.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            (c.precip_m_yr[i].max(0.0) * rain_frac * (1.0 + 1.5 * seas)).max(0.0)
        })
        .collect()
}

fn discharge_variability(w: &crate::World) -> Vec<f64> {
    let n = w.space.len();
    let c = &w.climate;
    if c.precip_seasonality.len() != n {
        return vec![2.0; n];
    }
    let rs = crate::cryosphere::rain_snow();
    (0..n)
        .map(|i| {
            let seas = c.precip_seasonality[i].clamp(0.0, 1.0);
            let t_winter = c.temperature_c[i] - c.temperature_amplitude_k.get(i).copied().unwrap_or(0.0);
            let snow_share = rs.snow_fraction(t_winter);
            (2.0 + 3.5 * seas + 1.5 * snow_share).clamp(1.5, 10.0)
        })
        .collect()
}

/// Fetch-limited deep-water wave energy (W/m), peak period (s), and incoming
/// azimuth (degrees clockwise from north) for sea and shoreline leaves.
fn wave_fields(w: &crate::World) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let n = w.space.len();
    let (mut energy, mut period, mut dir) = (vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let c = &w.climate;
    if c.wind.len() != n {
        return (energy, period, dir);
    }
    let elev = w.elevation();
    let sea = w.params.sea_level_m;
    let g = (9.81 * (w.params.radius_m / 6.371e6)).max(0.1);
    let radius_m = w.params.radius_m;
    let rho_w = 1025.0;

    for i in 0..n {
        let is_sea = elev[i] <= sea;
        let is_shore = !is_sea && w.space.neighbours(i).iter().any(|nb| elev[nb.leaf as usize] <= sea);
        if !is_sea && !is_shore {
            continue;
        }
        let (ue, un) = (c.wind[i][0], c.wind[i][1]);
        let u = ue.hypot_d(un);
        if u < 0.2 {
            continue;
        }
        // Estimate open-water fetch from neighbouring sea leaves (up to 500 km).
        let sea_nbs = w.space.neighbours(i).iter().filter(|nb| elev[nb.leaf as usize] <= sea).count();
        let total_nbs = w.space.neighbours(i).len().max(1);
        let open_frac = sea_nbs as f64 / total_nbs as f64;
        let cell_m = (w.space.area(i) * radius_m * radius_m).sqrt();
        let fetch_m = (open_frac * 5.0 * cell_m).clamp(5_000.0, 500_000.0);

        // JONSWAP / SMB fetch-limited scaling capped at Pierson-Moskowitz full development.
        let x_dim = (g * fetch_m) / (u * u);
        let hs = (0.0016 * (u * u / g) * x_dim.sqrt()).min(0.22 * u * u / g);
        let tp = (0.2857 * (u / g) * x_dim.cbrt_d()).min(std::f64::consts::TAU * u / (0.877 * g));
        let p_w_m = (rho_w * g * g / (64.0 * std::f64::consts::PI)) * hs * hs * tp;
        // Incoming wave azimuth: degrees clockwise from north (0..360).
        let az = (-ue).atan2_d(-un).to_degrees().rem_euclid(360.0);

        energy[i] = p_w_m.max(0.0);
        period[i] = tp.max(0.0);
        dir[i] = az;
    }
    (energy, period, dir)
}

fn relief(w: &crate::World) -> Vec<f64> {
    let elev = w.elevation();
    let radius_km = w.params.radius_m * 1e-3;
    (0..w.space.len())
        .map(|i| crate::signals::relief_at(&w.space, elev, i, radius_km))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::World;

    #[test]
    fn every_declared_field_has_a_reader_and_ids_are_unique() {
        let w = World::new(3, 1, crate::Params::default());
        let decls = all();
        let mut ids: Vec<String> = decls.iter().map(|d| d.id.to_string()).collect();
        for d in &decls {
            let v = w.field(&d.id.to_string()).unwrap_or_else(|| panic!("no reader for {}", d.id));
            assert_eq!(v.len(), w.space.len(), "{}", d.id);
        }
        assert!(w.field("core:no_such_field").is_none());
        ids.sort();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "a field id is declared twice");
        // Presentation kinds: crust-carried fields ride the plates, ids are discrete.
        let kind = |id: &str| decls.iter().find(|d| d.id.to_string() == id).map(|d| d.present);
        assert_eq!(kind("core:elevation"), Some(Present::Plate));
        assert_eq!(kind("core:plate"), Some(Present::Discrete));
        assert_eq!(kind("core:temperature"), Some(Present::Linear));
        assert_eq!(kind("core:wind.east"), Some(Present::Vector));
    }

    #[test]
    fn fire_per_leaf_sums_to_the_region_and_never_burns_at_sea() {
        let mut w = World::new(5, 1, crate::Params::default());
        w.tick();
        let regime = w.field("core:fire_regime").unwrap();
        let ep = &w.params.evolution;
        let sea = w.params.sea_level_m;
        let leaf = &w.life.fire_leaf;
        assert_eq!(leaf.len(), w.space.len());
        let (mut sum, mut area) = (vec![0.0; w.life.fire.len()], vec![0.0; w.life.fire.len()]);
        for i in 0..w.space.len() {
            if w.elevation()[i] <= sea {
                assert_eq!(regime[i], ep.fire_return_max_yr);
                continue;
            }
            assert!(regime[i] >= ep.fire_return_yr && regime[i] <= ep.fire_return_max_yr);
            let r = w.life.owner[i] as usize;
            sum[r] += w.space.area(i) * leaf[i];
            area[r] += w.space.area(i);
        }
        for r in 0..sum.len() {
            if area[r] > 0.0 {
                assert!((w.life.fire[r] - sum[r] / area[r]).abs() < 1e-12, "region {r}");
            }
        }
        // Somewhere burns.
        assert!(regime.iter().any(|&y| y < ep.fire_return_max_yr));
    }

    #[test]
    fn derived_water_and_air_fields_stay_in_range() {
        let mut w = World::new(5, 1, crate::Params::default());
        w.tick();
        let sea = w.params.sea_level_m;
        let (soil, rh, cloud, sed) = (
            w.field("core:soil_moisture").unwrap(),
            w.field("core:humidity").unwrap(),
            w.field("core:cloud_fraction").unwrap(),
            w.field("core:suspended_sediment").unwrap(),
        );
        let n = w.space.len();
        assert_eq!(w.field("core:erosion_rate").unwrap().len(), n);
        for i in 0..n {
            for (name, v) in [("soil", soil[i]), ("humidity", rh[i]), ("cloud", cloud[i])] {
                assert!((0.0..=1.0).contains(&v), "{name} {v} at {i}");
            }
            assert!(cloud[i] <= rh[i], "cloud {} over humidity {}", cloud[i], rh[i]);
            assert!(sed[i] >= 0.0 && sed[i].is_finite());
            if w.elevation()[i] <= sea {
                assert_eq!(soil[i], 1.0);
                assert_eq!(sed[i], 0.0);
            }
        }
        // Dry and wet ground both exist, and some river carries sediment.
        assert!(soil.iter().any(|&v| v < 0.5) && soil.iter().any(|&v| v > 0.9));
        assert!(sed.iter().any(|&v| v > 0.0));
    }

    #[test]
    fn sundqvist_clouds_start_at_the_critical_humidity() {
        assert_eq!(super::sundqvist(0.8, 0.8), 0.0);
        assert_eq!(super::sundqvist(1.0, 0.8), 1.0);
        // Half-way in √ terms: 1 − √0.5.
        assert!((super::sundqvist(0.9, 0.8) - (1.0 - 0.5f64.sqrt())).abs() < 1e-12);
    }

    #[test]
    fn regolith_grows_by_production_and_change() {
        use crate::dmath::DetMath;
        let mut w = World::new(4, 1, crate::Params::default());
        let sea = w.params.sea_level_m;
        let land: Vec<usize> = (0..w.space.len()).filter(|&i| w.elevation()[i] > sea + 100.0).take(2).collect();
        let (a, b) = (land[0], land[1]);
        w.regolith_mut()[a] = 0.4;
        w.regolith_mut()[b] = 0.4;
        let before = w.regolith().to_vec();
        let elev = w.elevation().to_vec();
        w.surface_change.copy_from_slice(&elev);
        w.elevation_mut()[a] -= 0.3; // eroded
        w.elevation_mut()[b] += 2.0; // deposited
        let dt = 1e4;
        w.update_regolith(dt);
        let p = &w.params;
        let (p0, h0) = (p.regolith_production_m_yr, p.regolith_depth_m);
        for (i, change) in [(a, -0.3), (b, 2.0)] {
            let wf = crate::ground::weathering_factor(w.climate.temperature_c[i], w.climate.precip_m_yr[i]);
            let grown = h0 * ((before[i] / h0).exp_d() + p0 * wf * dt / h0).ln_d();
            assert!((w.regolith()[i] - (grown + change).max(0.0)).abs() < 1e-9, "leaf {i}");
            assert!((w.erosion_rate[i] + change / dt).abs() < 1e-15);
        }
        // Sea floor only collects.
        let s = (0..w.space.len()).find(|&i| w.elevation()[i] < sea - 100.0).unwrap();
        assert_eq!(w.regolith()[s], before[s]);
    }
}
