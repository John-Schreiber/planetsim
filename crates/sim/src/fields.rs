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

use std::sync::LazyLock;

use sim_space::{Field, FieldDecl, FieldSet, Present};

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
                .about("regolith", "Thickness of loose cover (soil, sediment) over bedrock: produced by weathering (soil production falls off with depth), removed first by erosion, added by deposition and dust fall (`World::update_regolith`). Its makeup is still derived (`ground::cell_ground`)."),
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

/// The derived fields, in a fixed order (ids are `core:`).
pub fn derived() -> Vec<FieldDecl> {
    let d = |decl: FieldDecl| decl.derived();
    vec![
        // Climate (on the climate's coarse view, prolonged to the leaves).
        d(FieldDecl::intensive::<Celsius>("temperature").about(
            "air temperature",
            "Annual mean air temperature at `air_height_m` (microclimate.toml) above the leaf's mean core:elevation (sea surface at sea); lapse-corrected from the climate node. Microclimate's lapse correction relies on this definition.",
        )),
        d(FieldDecl::intensive::<MPerYr>("precipitation")
            .about("precipitation", "Annual precipitation, water equivalent.")),
        d(FieldDecl::intensive::<One>("precipitation_phase").about(
            "wettest season",
            "When precipitation peaks, as a fraction of the year after the warmest month: 0 = with the warmth (summer monsoon), 0.5 = winter rain (Mediterranean). The rain belts read at the ITCZ's summer and winter positions (`climate::seasons`).",
        )),
        d(FieldDecl::intensive::<One>("precipitation_seasonality").about(
            "rain seasonality",
            "Amplitude of the yearly precipitation cycle relative to its mean, 0 (even) to 1 (all in one season); rain is one cosine through the year peaking at core:precipitation_phase.",
        )),
        d(FieldDecl::intensive::<crate::units::Kelvin>("temperature_amplitude").about(
            "seasonal temperature swing",
            "Half the yearly range of monthly mean temperature: solstice insolation difference over the heat capacity of the mixed layer at sea or of land inland (`climate::seasons`).",
        )),
        d(FieldDecl::intensive::<MPerYr>("runoff").about("runoff", "Precipitation minus evaporation that leaves the leaf as surface water.")),
        d(FieldDecl::intensive::<One>("vegetation")
            .about("potential vegetation", "Share of the leaf plants could cover, from climate alone, 0–1.")),
        d(FieldDecl::intensive::<MPerS>("wind.east").about(
            "wind (east)",
            "Mean wind at `wind_height_m` (microclimate.toml) over open ground, eastward component.",
        )
        .present(Present::Vector)),
        d(FieldDecl::intensive::<MPerS>("wind.north").about(
            "wind (north)",
            "Mean wind at `wind_height_m` (microclimate.toml) over open ground, northward component.",
        )
        .present(Present::Vector)),
        d(FieldDecl::intensive::<MPerS>("current.east")
            .about("surface current (east)", "Ocean surface current, eastward component (wind drift and gyres).")
            .present(Present::Vector)),
        d(FieldDecl::intensive::<MPerS>("current.north")
            .about("surface current (north)", "Ocean surface current, northward component (wind drift and gyres).")
            .present(Present::Vector)),
        d(FieldDecl::intensive::<crate::units::Kelvin>("sst_anomaly")
            .about("sea surface temperature anomaly", "Sea surface temperature minus the zonal mean, from currents and upwelling.")),
        d(FieldDecl::intensive::<One>("upwelling").about("upwelling", "Upwelling strength at sea, 0–1.")),
        // Cryosphere.
        d(FieldDecl::intensive::<MPerYr>("mass_balance").about(
            "ice mass balance",
            "Surface mass balance at the ice surface, m of water per year: snowfall (shared rain–snow partition) minus melt (positive degree-years); on bare ground what a thin patch would gain or lose.",
        )),
        d(FieldDecl::intensive::<crate::units::M3PerYr>("meltwater")
            .about("meltwater", "Melt leaving the leaf's ice, m³/yr.")),
        d(FieldDecl::intensive::<MPerYr>("ice_velocity.east")
            .about("ice velocity (east)", "Depth-mean shallow-ice velocity, eastward component.")
            .present(Present::Vector)),
        d(FieldDecl::intensive::<MPerYr>("ice_velocity.north")
            .about("ice velocity (north)", "Depth-mean shallow-ice velocity, northward component.")
            .present(Present::Vector)),
        // Routing.
        d(FieldDecl::intensive::<crate::units::M3PerYr>("discharge").about("discharge", "River discharge through the leaf.")),
        d(FieldDecl::intensive::<M>("lake_level").about("water surface", "Height of the filled surface (lake level where a lake stands, else the ground).")),
        d(FieldDecl::intensive::<One>("lake_fraction").about("lake share", "Share of the leaf under standing water, 0–1.")),
        // Crust, gathered from the plates' particles every tick.
        d(FieldDecl::intensive::<One>("plate").about("plate", "Id of the plate whose crust wins the leaf.").present(Present::Discrete)),
        d(FieldDecl::intensive::<One>("continental")
            .about("continental crust", "1 where the winning crust is continental, else 0.")
            .present(Present::Discrete)),
        d(FieldDecl::intensive::<Myr>("crust_age").about("crust age", "Age of the crust at the leaf.").present(Present::Plate)),
        d(FieldDecl::intensive::<M>("crust_thickness")
            .about("crust thickness", "Thickness of the crust at the leaf.")
            .present(Present::Plate)),
        d(FieldDecl::intensive::<One>("boundary")
            .about("plate boundary", "Boundary class at the leaf (tectonics::Boundary as a number).")
            .present(Present::Discrete)),
        // Coasts and life.
        d(FieldDecl::intensive::<One>("coast")
            .about("coast type", "Dominant coast type per shoreline leaf (coast::CoastType as a number; 0 off the shore).")
            .present(Present::Discrete)),
        d(FieldDecl::intensive::<One>("life_cover").about(
            "life cover",
            "Share of the ground or water life covers, 0–1: the leaf's life region's cover (regions are cube level `life.regions_level`), blended by `life.coupling`.",
        )),
        d(FieldDecl::intensive::<crate::units::Yr>("fire_regime").about(
            "fire return interval",
            "Years between wildfires on the leaf: life.fire_return over the leaf's wildfire activity (its own dryness, warmth and ice with its life region's land plant cover, set fires and fire-makers), capped at life.fire_return_max; the cap at sea and where nothing burns.",
        )),
        d(FieldDecl::intensive::<Deg>("latitude").about("latitude", "Latitude of the leaf's sample.")),
    ]
}

/// Every declaration: stored, then derived. Snapshots, the UI, Luau views
/// and the presenter derive their lists from this.
pub fn all() -> Vec<FieldDecl> {
    let fs = new_set(0);
    fs.decls().map(|(_, d)| d.clone()).chain(derived()).collect()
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
