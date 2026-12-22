//! The processes of one world tick, one function each, in the order
//! [`World::step_with`] calls them. `step_with` keeps the tick's frame: the
//! refinement pass, the timing laps (`Timings`), the land mask taken before
//! the tick, and the gates from `StepOptions`; each function here is one
//! process and says what it reads and writes.
//!
//! Split out of `step_with` as a pure refactor (cleanup item 5): same order
//! of operations, same floating-point order, same random draws.

use super::*;
use crate::schedule::Procs;

impl World {
    /// Erosion and sediment (`opts.erosion`): rivers incise by stream power,
    /// sediment deposits downstream (lakes, alluvium, shelves; what reaches
    /// the deep ocean is counted lost), wind moves dust, hillslopes diffuse,
    /// and slopes over the threshold slide.
    ///
    /// Reads `params`, `flow`, `space`, `area_m2`, the erodibility and
    /// regolith fields, the exposed rock (when `surface.rock_erodibility_weight`
    /// is positive) and the climate's dust source and fall. Writes the elevation field,
    /// `pre_incision` (elevation before incision), `sediment_to_deep_ocean_m3`,
    /// `rock_budget` (deep ocean, dust), the scratch buffers, and
    /// `timings.surface_parts` (prep … threshold).
    pub(super) fn step_erosion(&mut self, dt: f64, timings: &mut Timings) {
        let p = &self.params;
        let sea = p.sea_level_m;
        let mut t_part = Instant::now();
        self.pre_incision.copy_from_slice(self.fields.values(H.elevation));
        // Loose cover erodes more easily than bedrock
        // (`surface.regolith_erodibility`; 1 = no difference); exposed
        // rock erodibility scales by `k^surface.rock_erodibility_weight` (0e E2).
        let k_reg = p.regolith_erodibility;
        let w_rock = p.rock_erodibility_weight;
        let d_reg = p.regolith_depth_m.max(1e-9);
        let (covered, rock_s_crit): (Option<Vec<f64>>, Option<Vec<f64>>) = if k_reg != 1.0 || w_rock > 0.0 {
            let _sp = crate::prof::span("surface/covered");
            let sp = crate::prof::span("surface/exposed_materials");
            let rock = if w_rock > 0.0 { self.exposed_materials() } else { Vec::new() };
            drop(sp);
            let (erod, reg) = (self.fields.values(H.erodibility), self.fields.values(H.regolith));
            let s_ref = p.threshold_slope;
            let cov: Vec<f64> = (0..erod.len())
                .into_par_iter()
                .map(|i| {
                    let cover = 1.0 - (-reg[i] / d_reg).exp_d();
                    let k_rock = if w_rock > 0.0 {
                        rock[i].props().k.powf_d(w_rock)
                    } else {
                        1.0
                    };
                    erod[i] * (k_rock * (1.0 - cover) + k_reg * cover)
                })
                .collect();
            let sc = (w_rock > 0.0).then(|| {
                (0..erod.len())
                    .into_par_iter()
                    .map(|i| {
                        let cover = 1.0 - (-reg[i] / d_reg).exp_d();
                        let mat_sc = rock[i].props().sc;
                        let rock_sc = (s_ref + (mat_sc - s_ref) * w_rock).clamp(0.01, 5.0);
                        rock_sc * (1.0 - cover) + s_ref * cover
                    })
                    .collect()
            });
            (Some(cov), sc)
        } else {
            (None, None)
        };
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
            rock_s_crit.as_deref(),
            p.reference_spacing_km,
            p.threshold_slope_scale_exp,
            &mut self.per_face,
        );
        timings.surface_parts.threshold += t_part.elapsed();
    }

    /// Impacts (`opts.impacts`): this tick's arrivals (drawn from `rng`) plus
    /// any queued in `pending_impacts` dig craters and kill life near the
    /// strike and, by size, worldwide.
    ///
    /// Reads `params` (impacts, air pressure), `time_yr`. Writes `rng`,
    /// `pending_impacts` (emptied), the elevation field, the particle
    /// columns (`apply_crater_columns`), `life`, `delivered_water_m3`,
    /// `impact_dust_kg` and `impacts` (the record).
    pub(super) fn step_impacts(&mut self, dt: f64) {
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

    /// Tectonics and rock columns (`opts.tectonics`, plates > 0): plates move
    /// every tick; the particle columns follow (slab removal, collision
    /// stacking, subduction erosion), crust births/deaths and plate relabels
    /// become `changes`; forces, rifts, plumes and the deep water cycle run
    /// staggered on the plate clock.
    ///
    /// Reads `params`, `schedule` (tectonics cadence and phase). Writes
    /// `plates`, `crust`, the particle columns, `rock_budget` (slab,
    /// collision, subduction erosion, remap), `changes`, and the water cycle's
    /// stocks when the plate clock completes.
    pub(super) fn step_tectonics(&mut self, dt: f64, tick: u64, t_end: f64, procs: Procs) {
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

    /// Cryosphere: ice sheets and glaciers, when the cryosphere is due
    /// (over its cadence × `dt`).
    ///
    /// Reads `schedule`; `step_ice` reads the climate and surface. Writes the
    /// cryosphere state (`step_ice`) and `timings.climate_parts.cryosphere`.
    pub(super) fn step_cryosphere(&mut self, dt: f64, tick: u64, procs: Procs, timings: &mut Timings) -> Option<Vec<sim_detail::tables::MaterialId>> {
        if !self.schedule.due(procs.cryosphere, tick, &self.space).is_empty() {
            let idt = self.schedule.cadence(procs.cryosphere) as f64 * dt;
            let t_ice = Instant::now();
            let cached = self.step_ice(idt);
            timings.climate_parts.cryosphere += t_ice.elapsed();
            cached
        } else {
            None
        }
    }

    /// Wetlands and peatlands (0e step W, `crate::wetlands`): derives
    /// `wetland_fraction` from water surplus, slope, material permeability,
    /// glacial disruption, and lake fringes; advances `peat_m` via Clymo (1984).
    pub(super) fn step_wetlands(&mut self, dt: f64, cached_mats: Option<Vec<sim_detail::tables::MaterialId>>) {
        let n = self.space.len();
        let elev = self.fields.values(H.elevation);
        let sea = self.params.sea_level_m;
        let c = &self.climate;
        let cp = &self.params.climate;
        let lake_frac = &self.flow.lake_fraction;

        let moisture: Vec<f64> = (0..n)
            .into_par_iter()
            .map(|i| {
                if elev[i] <= sea || c.temperature_c.len() != n {
                    return 0.0;
                }
                let p = c.precip_m_yr[i];
                let et = (p - c.runoff_m_yr[i]).max(0.0);
                let pet = cp.pet_m_yr(c.temperature_c[i]);
                let beta = if pet > 1e-9 { (et / pet).min(1.0) } else if p > 0.0 { 1.0 } else { 0.0 };
                let lake = lake_frac.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                beta.max(lake)
            })
            .collect();

        let mats = cached_mats.unwrap_or_else(|| self.exposed_materials());
        let permeability: Vec<f64> = mats.iter().map(|m| m.props().permeability).collect();
        let ice = self.fields.values(H.ice);
        let inp = crate::wetlands::WetlandInputs {
            space: &self.space,
            elevation: elev,
            sea,
            radius_m: self.params.radius_m,
            moisture: &moisture,
            vegetation: &c.vegetation,
            permeability: &permeability,
            ice,
            ice_cover_m: self.params.ice.cover_m,
            glacial_record: &self.cryosphere.record,
            lake_fraction: lake_frac,
        };
        crate::wetlands::update_wetlands(
            &self.params.wetlands,
            &inp,
            &mut self.wetland_fraction,
            &mut self.peat_m,
            dt,
        );
    }

    /// Global box models, every tick so sea level and atmospheric forcing
    /// have no cadence beat: the carbon cycle, sea level, and the impact
    /// dust veil.
    ///
    /// Reads `params`, `area_m2`, `impact_dust_kg`. Writes the carbon
    /// stocks, `params.sea_level_m` (`update_sea_level`),
    /// `climate_grid.climate.impact_dust_g_m2`, `impact_dust_kg` (reset),
    /// `life_dust_kg_m2` and `timings.climate_parts.carbon`.
    pub(super) fn step_global_boxes(&mut self, dt: f64, timings: &mut Timings) {
        let t_carbon = Instant::now();
        let sp = crate::prof::span("carbon/cycle");
        self.carbon_cycle(dt);
        drop(sp);
        let sp = crate::prof::span("carbon/sea_level");
        self.update_sea_level();
        drop(sp);
        let age_yr = self.params.climate.star_age_start_yr + self.time_yr;
        let solar_factor = self.params.climate.solar_luminosity_factor(age_yr);
        let ozone_shield = self.params.climate.ozone_shield();
        let surface_uv_factor = self.params.climate.surface_uv_factor(solar_factor);
        self.climate_grid.climate.solar_factor = solar_factor;
        self.climate_grid.climate.ozone_shield = ozone_shield;
        self.climate_grid.climate.surface_uv_factor = surface_uv_factor;
        self.climate.solar_factor = solar_factor;
        self.climate.ozone_shield = ozone_shield;
        self.climate.surface_uv_factor = surface_uv_factor;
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

    /// Ocean gyres: a global iterative solve spread across ticks, published
    /// as a coarse-grid velocity tendency (0d plan §3.4).
    ///
    /// Reads `params`, `schedule` (gyres cadence and phase), `space`, the
    /// elevation field. Writes `climate_grid` (gyre state).
    pub(super) fn step_gyres(&mut self, tick: u64, procs: Procs) {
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
    }

    /// Climate: solved directly every tick when its cadence is 1; otherwise
    /// spread over `clim_cadence` ticks (slot 0: glaciers, rock albedo,
    /// phase A and seasons; later slots: phase B iterations, and on the last
    /// slot the solved fields, seasons and fertility-scaled vegetation become
    /// a tendency), with the tendency applied to the leaf fields every tick
    /// (0d plan §3.4, port plan §2.4). Returns whether the climate ran
    /// directly.
    ///
    /// Reads `params`, `schedule`, `space`, the elevation and soil fertility
    /// fields, `flow` (basin depths), the cryosphere, the particles (rock
    /// albedo), `crust_grid`, `sea_distance`. Writes `climate_grid`,
    /// `climate_tendency`, `climate`, the water fields
    /// (`refresh_water_fields`) and `timings.climate_parts`.
    pub(super) fn step_climate(&mut self, tick: u64, procs: Procs, timings: &mut Timings) -> bool {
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
        climate_direct
    }

    /// Soil fertility for the leaves due this tick.
    ///
    /// Reads `schedule`; `update_fertility` reads the climate and rock.
    /// Writes the fertility fields and `timings.climate_parts.fertility`.
    pub(super) fn step_fertility(&mut self, tick: u64, procs: Procs, climate_direct: bool, timings: &mut Timings) {
        let chunk = self.schedule.due(procs.fertility, tick, &self.space);
        if !chunk.is_empty() {
            let t_fert = Instant::now();
            let _sp = crate::prof::span("clim/fertility");
            let cadence = self.schedule.cadence(procs.fertility);
            self.update_fertility(chunk, cadence, climate_direct);
            timings.climate_parts.fertility += t_fert.elapsed();
        }
    }

    /// Life: evolution over its cadence × `dt` when due, fed the dust
    /// collected since; orders that appear or vanish become `changes`.
    ///
    /// Reads `schedule`, `life_dust_kg_m2` (taken, so reset). Writes `life`
    /// (`evolve`) and `changes`.
    pub(super) fn step_life(&mut self, dt: f64, tick: u64, t_end: f64, procs: Procs) {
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
    }

    /// Coasts (`opts.coast`): staggered across leaves, with score tendencies
    /// applied every tick and the dominant type their argmax (0d plan §3.4).
    ///
    /// Reads `schedule`; `update_coast_chunk` reads the surface. Writes `coast`.
    pub(super) fn step_coast(&mut self, tick: u64, procs: Procs) {
        let coast_chunk = self.schedule.due(procs.coast, tick, &self.space);
        if !coast_chunk.is_empty() {
            let coast_cadence = self.schedule.cadence(procs.coast);
            self.update_coast_chunk(coast_chunk, coast_cadence);
        }
        self.coast.apply_tendencies();
    }

    /// Data fields: the built-in processes of `fields.toml` when due, then
    /// every tendency in equal parts per tick, and spread writes (Luau
    /// periodic hooks) in theirs.
    ///
    /// Reads `schedule`, `space`, `params.radius_m`. Writes `fields`.
    pub(super) fn step_data_fields(&mut self, dt: f64, tick: u64, procs: Procs) {
        if !self.schedule.due(procs.data_fields, tick, &self.space).is_empty() {
            let ddt = self.schedule.cadence(procs.data_fields) as f64 * dt;
            self.fields.apply_builtins(&self.space, ddt, self.params.radius_m);
        }
        self.fields.apply_tendencies(1.0);
        self.fields.apply_spreads();
    }

    /// Coast flips: every leaf whose land/sea state differs from
    /// `land_before` (taken at the start of the tick) becomes a `changes`
    /// entry.
    ///
    /// Reads the elevation field and `params.sea_level_m`. Writes `changes`.
    pub(super) fn push_coast_flips(&mut self, land_before: &[bool], t_end: f64) {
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
    }
}
