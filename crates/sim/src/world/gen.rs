//! Planet creation: noise continents, mountain belts, and assembling a
//! world from starting fields.

use rayon::prelude::*;

use super::{Params, Timings, World};
use crate::climate::grid::{ClimateFields, ClimateGrid};
use crate::dmath::DetMath;
use crate::routing::Flow;
use crate::evolution::Evolution;
use crate::geochem::GeochemState;
use crate::geom::scale;
use sim_space::Space;
use crate::noise::{Noise, smoothstep};
use crate::rng::Rng;
use crate::tectonics::{PlateFields, Tectonics};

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

impl World {
    /// A new world at the leaf level of the knob `numerics.leaf_level`
    /// ([`Params::leaf_level`]); otherwise the same as [`World::new`].
    pub fn with_params(seed: u32, params: Params) -> Self {
        Self::new(params.leaf_level, seed, params)
    }

    /// A fresh planet: noise continents, ridged starting mountain belts, plates.
    /// Starts at `level` (the coarsening floor, `6 · 4^level` base leaves) and
    /// refines until converged before tick 0, evaluating generator noise on the
    /// new samples (0d plan §3.3).
    pub fn new(level: u32, seed: u32, params: Params) -> Self {
        let space = crate::grid::uniform(level as u8, seed as u64);
        let budget = crate::refine::effective_budget(level as u8, crate::signals::config().budget);
        let (space, fields) = crate::refine::refine_initial(space, seed, &params, level as u8, budget);
        Self::assemble(space, fields, seed, params)
    }

    /// A fresh uniform planet without initial refinement (for uniform vs
    /// adaptive comparisons and tests that want an explicit starting tree).
    pub fn new_uniform(level: u32, seed: u32, params: Params) -> Self {
        let space = crate::grid::uniform(level as u8, seed as u64);
        let fields = Self::noise_fields(&space, seed, &params);
        let mut w = Self::assemble(space, fields, seed, params);
        w.set_refine_budget(Some(0));
        w
    }

    /// A fresh adaptive planet starting at `level` (floor) and refining up to
    /// an exact `budget` leaf count (used by equal-vs-adaptive comparisons).
    pub fn new_with_budget(level: u32, seed: u32, params: Params, budget: usize) -> Self {
        let space = crate::grid::uniform(level as u8, seed as u64);
        let (space, fields) = crate::refine::refine_initial(space, seed, &params, level as u8, budget);
        let mut w = Self::assemble(space, fields, seed, params);
        w.set_refine_budget(Some(budget as u64));
        w
    }

    /// The generator's starting fields: noise continents with ocean floor
    /// aged by depth, and ridged mountain belts as uplift.
    pub fn noise_fields(space: &Space, seed: u32, params: &Params) -> InitialFields {
        let n = space.len();
        let g = &params.generation;
        let continents = Noise::new(seed);
        let belts = Noise::new(seed ^ 0x9e37_79b9);

        let raw: Vec<f64> = space
            .samples()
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
        // The sea-level threshold by area (leaves differ in area by up to
        // ~1.4× on the cube-sphere), so the land fraction is of the surface.
        let q = {
            let mut order: Vec<usize> = (0..n).collect();
            order.sort_by(|&a, &b| raw[a].total_cmp(&raw[b]).then(a.cmp(&b)));
            let want = (1.0 - g.land_fraction).clamp(0.0, 1.0) * space.areas().iter().sum::<f64>();
            let mut acc = 0.0;
            let mut q = sorted[n - 1];
            for &i in &order {
                acc += space.area(i);
                if acc >= want {
                    q = raw[i];
                    break;
                }
            }
            q
        };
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

        let uplift: Vec<f64> = space
            .samples()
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

    /// Build a planet from starting fields on `space`: plates, climate
    /// spin-up, life. Every way of making a world (generator, scenario) ends
    /// here.
    pub fn assemble(space: Space, fields: InitialFields, seed: u32, params: Params) -> Self {
        let n = space.len();
        let InitialFields { elevation, uplift, plates } = fields;
        assert_eq!(elevation.len(), n, "elevation has {} cells, space has {n}", elevation.len());
        assert_eq!(uplift.len(), n, "uplift has {} cells, space has {n}", uplift.len());
        let sea = params.sea_level_m;

        let r2 = params.radius_m * params.radius_m;
        let area_m2: Vec<f64> = space.areas().iter().map(|a| a * r2).collect();
        let spacing_km = crate::grid::mean_spacing(&space) * params.radius_m / 1000.0;
        // The plates on their own grid (`crate::crust`): the starting
        // fields restricted to it (the identity on a uniform world).
        let mut crust_grid = crate::crust::CrustGrid::new(&space, params.tectonics.crust_level);
        let tr = crust_grid.transfer(&space);
        let plates = if tr.is_identity() {
            Tectonics::from_fields(&crust_grid.space, &elevation, sea, &params.tectonics, params.radius_m, seed as u64, plates)
        } else {
            let fields = PlateFields {
                plates: plates.plates.map(|(ids, omega)| (tr.pick(&ids), omega)),
                age_myr: plates.age_myr.map(|v| tr.restrict(&v)),
                continental: plates.continental.map(|v| tr.pick(&v)),
                thickness_m: plates.thickness_m.map(|v| tr.restrict(&v)),
            };
            let grid_elev = tr.restrict(&elevation);
            Tectonics::from_fields(&crust_grid.space, &grid_elev, sea, &params.tectonics, params.radius_m, seed as u64, fields)
        };
        let life = Evolution::new(&space, &params.evolution, seed as u64);
        let climate_grid = ClimateGrid::new(&space, params.climate_level as u8);
        let climate_region = super::climate_regions(&climate_grid, &life);
        let mut fields = crate::fields::new_set_with_data(n);
        let h = crate::fields::h();
        fields.values_mut(h.elevation).copy_from_slice(&elevation);
        fields.values_mut(h.uplift).copy_from_slice(&uplift);

        let start_level = space.keys().iter().map(|k| k.level()).min().unwrap_or(0);
        let mut world = World {
            flow: Flow::new(n),
            climate: ClimateFields::default(),
            climate_tendency: Default::default(),
            climate_grid,
            plates,
            material_names: sim_detail::tables::materials().rows.iter().map(|r| r.id.clone()).collect(),
            rock_budget: crate::columns::RockMassBudget::default(),
            crust_grid,
            crust: Default::default(),
            cryosphere: crate::cryosphere::Cryosphere::default(),
            wetland_fraction: vec![0.0; n],
            peat_m: vec![0.0; n],
            coast_view: None,
            start_level,
            pending_plan: None,
            refine_frozen: false,
            refine_budget_override: None,
            refine_worker: Default::default(),
            space_gen: 0,
            space,
            params,
            seed,
            fields,
            area_m2,
            spacing_km,
            time_yr: 0.0,
            steps: 0,
            schedule: crate::schedule::new_scheduler(),
            life_dust_kg_m2: 0.0,
            changes: Vec::new(),
            runoff: vec![0.0; n],
            lake_evaporation: vec![0.0; n],
            erosive_floor: vec![0.0; n],
            scratch: Vec::new(),
            per_face: Vec::new(),
            regolith_scratch: Default::default(),
            tec_scratch: Default::default(),
            timings: Timings::default(),
            sea_distance: Default::default(),
            surface_change: vec![0.0; n],
            pre_incision: vec![0.0; n],
            erosion_rate: Vec::new(),
            sediment_to_deep_ocean_m3: 0.0,
            initial_ocean_volume_m3: 0.0,
            delivered_water_m3: 0.0,
            impact_dust_kg: 0.0,
            geochem: GeochemState::default(),
            impacts: Vec::new(),
            pending_impacts: Vec::new(),
            rng: Rng::new(seed as u64 ^ 0x1a9_ac75),
            life,
            climate_region,
            ledger: crate::game::Ledger::default(),
            coast: crate::coast::Coast::default(),
        };
        world.crust_from_grid_init();
        world.initial_ocean_volume_m3 = world.ocean_volume_at(world.params.sea_level_m);
        let spinup = world.params.climate.spinup_iterations;
        let all = 0..world.space.len();
        world.update_climate(spinup, false);
        // The ice the starting climate holds, taken from the sea.
        for _ in 0..world.params.ice.spinup_runs {
            world.step_ice(world.params.step_yr);
        }
        world.update_sea_level();
        // The regolith one tick of weathering makes from bare bedrock.
        world.surface_change.copy_from_slice(world.fields.values(h.elevation));
        world.update_regolith(world.params.step_yr);
        world.update_fertility(all.clone(), 1, true);
        // Seed life into that climate, then let the climate see its cover.
        {
            let vent = world.vent_field();
            let (plumes, omega) = world.plate_inputs();
            let ep = world.params.evolution.clone();
            let ice = world.ice_cover();
            let env = environment!(world, &vent, &plumes, &omega, &ice);
            world.life.seed(&ep, &env);
        }
        // The founders' traits were never "discovered" here: no reward.
        world.ledger.discoveries_paid = world.life.discovered;
        world.apply_life();
        world.update_climate((spinup / 4).max(1), false);
        world.update_fertility(all, 1, true);
        world.update_erodibility();
        world.route();
        world.update_coast();
        world.init_rock_columns();
        world.init_rock_budget();
        world
    }

    /// Populate initial particle rock columns and bedding/joint orientations
    /// from `strata.toml` (0e step E1). Deterministic and independent of
    /// `self.rng`, so existing physics fields and `World::digest()` are unchanged.
    fn init_rock_columns(&mut self) {
        use sim_detail::geology::Setting;
        use sim_detail::tables::{ParticleStrataInput, materials, strata};
        use sim_space::particles::CrustType;

        let mats = materials();
        let st = strata();
        let tr = self.crust_grid.transfer(&self.space);
        let sea = self.params.sea_level_m;
        let elev_grid: Vec<f64> = if tr.is_identity() {
            self.elevation().to_vec()
        } else {
            tr.restrict(self.elevation())
        };
        let temp_grid: Vec<f64> = if tr.is_identity() {
            self.climate.temperature_c.clone()
        } else {
            tr.restrict(&self.climate.temperature_c)
        };
        let precip_grid: Vec<f64> = if tr.is_identity() {
            self.climate.precip_m_yr.clone()
        } else {
            tr.restrict(&self.climate.precip_m_yr)
        };

        let n = self.plates.particles.len();
        let seed = self.seed;
        let radius_m = self.params.radius_m;
        let rots = self.plate_rotations();
        let plates_arr = self.plates.particles.plates();
        let rest_arr = self.plates.particles.rest();
        let thick_arr = self.plates.particle_thickness_m();
        let age_arr = self.plates.particle_age_myr();
        let plumes = &self.plates.plumes;

        // Precompute world positions so latitude and plume proximity are exact.
        let world_pos = self.plates.particles.world_positions(&rots);
        let generated: Vec<_> = (0..n)
            .into_par_iter()
            .map(|k| {
                let crust = self.plates.particles.crust(k);
                let elev_above = elev_grid.get(k).copied().unwrap_or(sea) - sea;
                let temp_c = temp_grid.get(k).copied().unwrap_or(15.0);
                let precip = precip_grid.get(k).copied().unwrap_or(0.8);
                let wp = world_pos[k];
                let abs_lat_deg = wp[2].clamp(-1.0, 1.0).asin_d().abs().to_degrees();
                let near_plume = plumes.iter().any(|pl| {
                    let dot = wp[0] * pl.pos[0] + wp[1] * pl.pos[1] + wp[2] * pl.pos[2];
                    dot > 0.992 // within ~7 deg (~800 km on Earth)
                });
                let setting = match crust {
                    CrustType::Oceanic => Setting::Platform,
                    CrustType::Continental => {
                        if near_plume {
                            Setting::Volcanic
                        } else if thick_arr[k] > 42_000.0 || elev_above > 1800.0 {
                            Setting::Orogen
                        } else {
                            Setting::Platform
                        }
                    }
                };
                let inp = ParticleStrataInput {
                    world_seed: seed,
                    radius_m,
                    plate: plates_arr[k],
                    rest: rest_arr[k],
                    crust,
                    setting,
                    thickness_m: thick_arr[k],
                    age_myr: age_arr[k],
                    abs_lat_deg,
                    temperature_c: temp_c,
                    precip_m_yr: precip,
                    elev_above_sea_m: elev_above,
                };
                st.generate_particle(mats, &inp)
            })
            .collect();

        let cap = self.plates.particles.columns().capacity() as usize;
        for (k, g) in generated.into_iter().enumerate() {
            if g.layers.len() <= cap {
                self.plates.particles.columns_mut().set_column(k, &g.layers);
            } else {
                for l in g.layers {
                    self.plates.particles.columns_mut().push_top(k, l);
                }
            }
            self.plates.set_particle_orientation(k, g.bedding_dip_rad, g.bedding_strike_rad, g.joint_strike_rad);
            // Seed granite pluton share at depth in initial orogenic belts so
            // long erosion exposes plutons as in §4.1 / §4.6.
            if self.plates.particles.crust(k) == CrustType::Continental
                && (self.plates.particle_thickness_m()[k] > 42_000.0 || elev_grid.get(k).copied().unwrap_or(sea) - sea > 1800.0)
            {
                self.plates.set_particle_pluton(k, 0.35, 1200.0);
            }
        }
    }
}
