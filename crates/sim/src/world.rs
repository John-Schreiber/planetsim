//! The planet state and its time step.

use std::time::{Duration, Instant};

use rayon::prelude::*;

use crate::climate::{Climate, ClimateParams};
use crate::erosion::{self, Flow};
use crate::mesh::{Mesh, scale};
use crate::noise::Noise;
use crate::tectonics::{TectonicParams, Tectonics};

/// Starting-world generation. Used only when a planet is created.
#[derive(Clone, Debug)]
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
    pub ocean_depth_m: f64,
    pub ocean_depth_exp: f64,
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
            ocean_depth_m: 5500.0,
            ocean_depth_exp: 0.5,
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
#[derive(Clone, Debug)]
pub struct Params {
    pub radius_m: f64,
    pub sea_level_m: f64,
    pub climate: ClimateParams,
    pub tectonics: TectonicParams,
    pub generation: GenParams,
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
    pub climate_every_steps: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            radius_m: 6.371e6,
            sea_level_m: 0.0,
            climate: ClimateParams::default(),
            tectonics: TectonicParams::default(),
            generation: GenParams::default(),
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
            climate_every_steps: 5,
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
    pub routing: Duration,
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
}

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
    pub climate: Climate,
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
    pub timings: Timings,
    surface_change: Vec<f64>,
    pre_incision: Vec<f64>,
    /// Sediment carried past the shelf into the deep ocean, m³ (cumulative).
    pub sediment_to_deep_ocean_m3: f64,
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl World {
    /// A fresh planet: noise continents, ridged starting mountain belts, plates.
    pub fn new(level: u32, seed: u32, params: Params) -> Self {
        let mesh = Mesh::icosphere(level);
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
        let (vmin, vmax) = (sorted[0], sorted[n - 1]);
        let sea = params.sea_level_m;

        let elevation: Vec<f64> = raw
            .iter()
            .map(|&v| {
                let d = v - q;
                sea + if d > 0.0 {
                    g.land_relief_m * (d / (vmax - q)).powf(g.land_relief_exp)
                } else {
                    -g.ocean_depth_m * (-d / (q - vmin)).powf(g.ocean_depth_exp)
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

        let r2 = params.radius_m * params.radius_m;
        let area_m2: Vec<f64> = mesh.area.iter().map(|a| a * r2).collect();
        let spacing_km = mesh.mean_spacing() * params.radius_m / 1000.0;
        let plates = Tectonics::new(&mesh, &elevation, sea, &params.tectonics, params.radius_m, seed as u64);

        let mut world = World {
            flow: Flow::new(n),
            climate: Climate::new(&mesh),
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
        };
        let spinup = world.params.climate.spinup_iterations;
        world.update_climate(spinup);
        world.route();
        world
    }

    fn update_climate(&mut self, iterations: usize) {
        let p = &self.params;
        let sea = p.sea_level_m;
        let basin: Vec<f64> = (0..self.mesh.len())
            .map(|i| if self.elevation[i] > sea { self.flow.basin_depth(i, &self.elevation) } else { 0.0 })
            .collect();
        self.climate.update(&p.climate, &self.mesh, &self.elevation, sea, p.radius_m, iterations, Some(&basin));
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
    }

    fn route(&mut self) {
        let p = &self.params;
        let lakes = erosion::LakeBalance {
            erosive_floor_m3_yr: &self.erosive_floor,
            evaporation_m3_yr: &self.lake_evaporation,
            min_depth_m: p.lake_min_depth_m,
        };
        erosion::route(&self.mesh, &self.elevation, p.sea_level_m, &self.runoff, lakes, p.radius_m, p.fill_epsilon_m, &mut self.flow);
    }

    /// Surface knobs rescaled to this mesh's spacing.
    fn scaled_surface(&self) -> (f64, f64) {
        let p = &self.params;
        let r = (self.spacing_km / p.reference_spacing_km).max(1e-6);
        (p.threshold_slope * r.powf(-p.threshold_slope_scale_exp), p.kappa_m2_per_yr * r.powf(p.kappa_scale_exp))
    }

    /// Advance by `dt` years:
    /// 1. Crust thickens; the surface rises by its buoyancy (local Airy).
    /// 2. Rivers incise and deposit; hillslopes diffuse; landslides.
    /// 3. Those surface loads change crustal thickness, and the isostatic
    ///    response spreads flexurally and relaxes on the mantle's timescale.
    /// 5. Plates move when their clock is due.
    /// 6. The climate updates on its own schedule.
    /// 7. Water is re-routed, so `flow` always matches the current surface.
    pub fn step(&mut self, dt: f64) {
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
                    *h += tp.isostatic_elevation(*t, cont[i], sea) - before;
                });
        }
        Self::crustal_flow(&self.mesh, tp, sea, &mut self.elevation, &mut self.plates.thickness_m, &self.plates.continental, dt);
        self.surface_change.copy_from_slice(&self.elevation);
        lap(&mut timings.crust);

        self.pre_incision.copy_from_slice(&self.elevation);
        erosion::stream_power(&mut self.elevation, &self.flow, sea, p.k_fluvial, p.m_exp, dt);
        let dep = erosion::Deposition {
            g: p.deposition_g,
            alluvial_slope: p.alluvial_slope * (self.spacing_km / p.reference_spacing_km).max(1e-6).powf(-p.threshold_slope_scale_exp),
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
        lap(&mut timings.surface);

        // Surface loads: material removed or added changes crustal thickness,
        // and is tracked separately as the surface load S.
        {
            let forget = (-dt / (p.flexural_memory_myr * 1e6).max(1.0)).exp();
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
            let frac = 1.0 - (-dt / p.mantle_relaxation_yr.max(1.0)).exp();
            self.elevation.par_iter_mut().enumerate().for_each(|(i, h)| {
                let thermal = if t.continental[i] { 0.0 } else { Tectonics::ocean_floor(tp, sea, t.age_myr[i]) - max_depth };
                let target = tectonic[i] + load[i] - comp[i] + thermal + t.dynamic_topo[i];
                *h += (target - *h) * frac;
            });
        }
        lap(&mut timings.isostasy);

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
            // in thickness. A lone thin cell would float as a pit (a fake
            // lake). Real deformation is continuous, so raise any continental
            // cell thinner than all its continental neighbors to the thinnest
            // of them. Multi-cell basins and rifts are untouched.
            let t = &mut self.plates;
            for i in 0..self.mesh.len() {
                if !t.continental[i] {
                    continue;
                }
                let floor = self
                    .mesh
                    .neighbors(i)
                    .iter()
                    .map(|&j| j as usize)
                    .filter(|&j| t.continental[j])
                    .map(|j| t.thickness_m[j])
                    .fold(f64::INFINITY, f64::min);
                if floor.is_finite() && t.thickness_m[i] < floor {
                    t.thickness_m[i] = floor;
                }
            }
        }

        lap(&mut timings.tectonics);

        self.steps += 1;
        if self.steps % self.params.climate_every_steps.max(1) as u64 == 0 {
            let iterations = self.params.climate.iterations_per_step;
            self.update_climate(iterations);
        }
        lap(&mut timings.climate);
        self.route();
        lap(&mut timings.routing);
        self.timings = timings;
        self.time_yr += dt;
    }

    /// Lower-crustal flow: crust above the maximum thickness spreads to
    /// thinner neighbors, conserving volume. Elevation follows by buoyancy.
    /// This is what flattens orogenic plateaus.
    fn crustal_flow(
        mesh: &Mesh,
        tp: &TectonicParams,
        sea: f64,
        elevation: &mut [f64],
        thick: &mut [f64],
        cont: &[bool],
        dt: f64,
    ) {
        let n = mesh.len();
        let frac = (tp.crustal_flow_rate * dt / 1e5).clamp(0.0, 1.0);
        let mut delta = vec![0.0; n];
        for i in 0..n {
            let excess = thick[i] - tp.max_crust_thickness_m;
            if excess <= 0.0 {
                continue;
            }
            let nb = mesh.neighbors(i);
            let lower: Vec<usize> = nb.iter().map(|&j| j as usize).filter(|&j| thick[j] < thick[i]).collect();
            if lower.is_empty() {
                continue;
            }
            let out = excess * frac;
            delta[i] -= out;
            let total_area: f64 = lower.iter().map(|&j| mesh.area[j]).sum();
            for &j in &lower {
                // Volume-conserving: thickness gain scales with area ratio.
                delta[j] += out * mesh.area[i] / total_area;
            }
        }
        for i in 0..n {
            if delta[i] == 0.0 {
                continue;
            }
            let t = thick[i];
            let before = tp.isostatic_elevation(t, cont[i], sea);
            let after_t = (t + delta[i]).max(0.0);
            elevation[i] += tp.isostatic_elevation(after_t, cont[i], sea) - before;
            thick[i] = after_t;
        }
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
        }
    }
}
