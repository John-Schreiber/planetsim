//! The patch's landscape and its time step: a big river crossing a slowly
//! rising plateau of layered rock.
//!
//! Each step:
//! - uplift (per cell) of everything but the base cells (outlets and sea);
//! - flow routing (priority flood from the outlets, steepest descent), with
//!   rivers entering across the edges;
//! - implicit stream-power incision, E = K·k(rock)·Q^m·S, where k depends on
//!   the rock at the riverbed;
//! - slope limits that depend on *every layer a slope cuts through*: a slope
//!   needs Σ dz / Sc(rock) of horizontal room, so a strong cap can stand as a
//!   cliff only as high as itself above a weak shale;
//! - cliff retreat, E = v(rock)·S (a step moving sideways at v), so weak
//!   layers retreat faster than the strong ones above them and leave
//!   platforms;
//! - diffusion, faster on shales;
//! - every few steps, wind (sand to lees and hollows) and evaporation (salt
//!   crusts in closed lakes) on dry ground.

use std::f64::consts::PI;
use std::time::{Duration, Instant};

use rayon::prelude::*;

use super::geology::{Geology, Rock};
use super::grid::{Flow, Grid};
use crate::dmath::DetMath;
use crate::noise::Noise;

mod hydrology;
mod regolith;

pub use regolith::{REGOLITH_ID, RegMix, SALT_ID, Surface};

/// The patch's erosion constants, and the forcing of the test plateau
/// (`uplift`, `river_q`, `runoff`; patches cut from a world take theirs from
/// it).
#[derive(Clone, Debug)]
pub struct PatchParams {
    /// Rock uplift, m/yr.
    pub uplift: f64,
    /// Stream-power coefficient (Q in m³/yr).
    pub k0: f64,
    /// Stream-power discharge exponent.
    pub m: f64,
    /// The big river entering upstream, m³/yr (1.5e10 ≈ 475 m³/s).
    pub river_q: f64,
    /// Local runoff, m/yr (0.08: arid).
    pub runoff: f64,
    /// Original top of the strata above the datum, m.
    pub datum: f64,
    /// Slopes steeper than this retreat as cliffs.
    pub cliff_s: f64,
    /// Route drainage every this many steps; the steps between reuse the
    /// last receivers and discharge. Routing is most of a step's cost, and
    /// drainage changes slowly, so 4 runs about twice as fast with a canyon
    /// a little different in detail (1 = every step).
    pub reroute_every: u32,
    /// Keep a regolith stock (docs/deprecated/rock-to-ground.md §2). Off: bare rock
    /// only, as before.
    pub regolith: bool,
    /// Soil production on bare rock of weathering rate 1 at runoff
    /// `soil_runoff`, m/yr (Heimsath et al. 1997: ~0.05–0.3 mm/yr).
    pub soil_p0: f64,
    /// Soil production falls e-fold per this much cover, m.
    pub soil_h0: f64,
    /// Runoff at which production runs at `soil_p0`, m/yr.
    pub soil_runoff: f64,
    /// Erodibility of fine regolith (clay and sand) relative to the base K;
    /// coarse scree uses `scree_k`.
    pub soil_k: f64,
    pub scree_k: f64,
    /// Cover thickness over which regolith takes over from the rock below
    /// for erodibility and armour, m (e-fold).
    pub armour_h: f64,
    /// Steepest slope loose regolith holds (angle of repose).
    pub repose: f64,
    /// Talus falling into a river carrying more than this (m³/yr) joins
    /// the river's load instead of piling up in its bed.
    pub channel_q: f64,
    /// Rivers carry what they erode and drop it where they slow down
    /// (fans, bars, filled hollows); needs `regolith`. Off: what rivers cut
    /// leaves the patch at once.
    pub sediment: bool,
    /// Transport capacity per unit of discharge × slope (volume of sediment
    /// per volume of water at slope 1).
    pub sed_kc: f64,
    /// Share of a cell's load above capacity that settles there each step.
    pub sed_settle: f64,
    /// Wind lifts sand off dry, bare ground and drops it downwind: sand
    /// sheets, drifts in the lee of scarps and in hollows, a coarse lag
    /// left behind (docs/deprecated/rock-to-ground.md §2.6). Needs `regolith`.
    pub wind: bool,
    /// Prevailing wind on the test plateau, [x, y] m/s (patches cut from a
    /// world take the climate's wind at their centre).
    pub wind_ms: [f64; 2],
    /// Runoff above which the ground is too wet for wind to move sand, m/yr.
    pub wind_runoff: f64,
    /// Sand lifted from dry, bare, sandy ground in a 6 m/s wind, m/yr
    /// (as the cube of the wind speed).
    pub wind_rate: f64,
    /// Length of one hop of blown sand, m.
    pub wind_hop: f64,
    /// Closed lakes evaporate and leave the salts their rivers carried as a
    /// white crust (§2.7). Needs `regolith`.
    pub salt: bool,
    /// Evaporation from open water, m/yr.
    pub lake_evap: f64,
    /// Run wind and evaporation every this many steps, over the time since
    /// (both are slow; 1 = every step).
    pub dry_every: u32,
    /// Plants find their ground (docs/deprecated/rock-to-ground.md §3): the regional
    /// cover is spread over the patch by water, nutrients and slope, needs
    /// soil to stand on, and holds and builds soil in turn. Off: the
    /// regional cover lies evenly, as it came from the world.
    pub plants: bool,
    /// Years for cover to grow or die back to what the ground supports.
    pub plant_tau: f64,
    /// Share by which full cover cuts the erodibility of regolith (roots);
    /// creep slows by half as much.
    pub root_hold: f64,
    /// Share by which full cover speeds soil production (root wedging,
    /// soil acids).
    pub root_weather: f64,
}

/// The patch's sediment budget since it started, m³.
#[derive(Clone, Copy, Debug, Default)]
pub struct SedStats {
    /// Cut by rivers from their beds.
    pub eroded: f64,
    /// Fallen or crept into rivers, or straight into the sea.
    pub side_in: f64,
    /// Settled in the patch as alluvium.
    pub deposited: f64,
    /// Carried out at the outlets and into the sea.
    pub exported: f64,
}

/// What wind and evaporation did since the patch started, m³.
#[derive(Clone, Copy, Debug, Default)]
pub struct DryStats {
    /// Sand lifted by wind.
    pub lifted: f64,
    /// Sand blown out across the patch's edge.
    pub blown_out: f64,
    /// Rock dissolved by weathering, carried by water as salts.
    pub dissolved: f64,
    /// Salt left as crust where lakes dried.
    pub salt: f64,
    /// Salts carried out at the outlets and into the sea.
    pub salt_out: f64,
}

impl Default for PatchParams {
    fn default() -> Self {
        PatchParams {
            uplift: 2.5e-4,
            k0: 2.0e-6,
            m: 0.5,
            river_q: 1.5e10,
            runoff: 0.08,
            datum: 50.0,
            cliff_s: 0.25,
            reroute_every: 4,
            regolith: true,
            soil_p0: 2.0e-4,
            soil_h0: 0.5,
            soil_runoff: 0.3,
            soil_k: 3.0,
            scree_k: 0.3,
            armour_h: 0.5,
            repose: 0.7,
            channel_q: 1.0e7,
            sediment: true,
            sed_kc: 0.001,
            sed_settle: 0.5,
            wind: true,
            wind_ms: [6.0, 1.5],
            wind_runoff: 0.25,
            wind_rate: 5.0e-4,
            wind_hop: 150.0,
            salt: true,
            lake_evap: 1.5,
            dry_every: 4,
            plants: true,
            plant_tau: 300.0,
            root_hold: 0.7,
            root_weather: 0.5,
        }
    }
}

/// Wall time spent in each phase of `Patch::step`, summed over steps.
#[derive(Clone, Copy, Debug, Default)]
pub struct PatchTimings {
    pub route: Duration,
    pub rock: Duration,
    pub regolith: Duration,
    pub incise: Duration,
    pub sediment: Duration,
    pub slopes: Duration,
    pub hillslope: Duration,
    /// Wind and evaporation.
    pub dry: Duration,
}

impl PatchTimings {
    /// Milliseconds per step for each phase.
    pub fn report(&self, steps: usize) -> String {
        let ms = |d: Duration| 1000.0 * d.as_secs_f64() / steps.max(1) as f64;
        format!(
            "route {:.2}  rock {:.2}  regolith {:.2}  incise {:.2}  sediment {:.2}  slopes {:.2}  hillslope {:.2}  dry {:.2}",
            ms(self.route),
            ms(self.rock),
            ms(self.regolith),
            ms(self.incise),
            ms(self.sediment),
            ms(self.slopes),
            ms(self.hillslope),
            ms(self.dry)
        )
    }
}

/// The kind of ground at global cell `c`: volcanic on ocean crust or near a
/// mantle plume, a mountain belt at a converging boundary or on thick
/// crust, otherwise a stable platform.
pub fn setting_at(world: &crate::world::World, c: usize) -> super::geology::Setting {
    use super::geology::Setting;
    use crate::tectonics::Boundary;
    let t = &world.plates;
    let p = world.mesh.pos[c];
    let near_plume = t.plumes.iter().any(|pl| crate::mesh::dot(pl.pos, p) > (600e3 / world.params.radius_m).cos_d());
    if !t.continental[c] || near_plume {
        return Setting::Volcanic;
    }
    let converging = |i: usize| matches!(t.boundary[i], Boundary::Collision | Boundary::Subduction | Boundary::IslandArc);
    if converging(c) || world.mesh.neighbors(c).iter().any(|&j| converging(j as usize)) || t.tectonic_m[c] > 45_000.0 {
        return Setting::Orogen;
    }
    Setting::Platform
}

/// A square patch of landscape.
pub struct Patch {
    pub g: Grid,
    pub geo: Geology,
    pub params: PatchParams,
    /// Surface height above sea level, m.
    pub h: Vec<f64>,
    /// Cells where water leaves: fixed base level (the sea, or where a
    /// river leaves the patch).
    pub outlets: Vec<usize>,
    is_base: Vec<bool>,
    /// Rivers entering: (cell, discharge m³/yr).
    pub inflows: Vec<(usize, f64)>,
    /// Rock uplift per cell, m/yr.
    pub uplift: Vec<f64>,
    /// Local runoff per cell, m/yr.
    pub runoff: Vec<f64>,
    /// Uplift accumulated per cell, m: the rock frame rises with it.
    pub lifted: Vec<f64>,
    /// Plant cover per cell, 0–1: the regional cover spread by the ground
    /// (with `plants`), or the regional cover itself.
    pub cover: Vec<f64>,
    /// The world's plant cover for the place, 0–1, smooth across the patch
    /// (none on the test plateau). `cover` sums back to it.
    pub cover_regional: Vec<f64>,
    /// Regolith (soil, sand, scree, alluvium) per cell, m. It is part of
    /// `h`: the rock surface is at `h − reg`.
    pub reg: Vec<f64>,
    /// What each cell's regolith is made of.
    pub mix: Vec<RegMix>,
    /// Sediment each cell passed downstream in the last step, m³.
    pub qs: Vec<f64>,
    /// Talus fallen into rivers, joining their load next step, m³.
    load: Vec<f64>,
    load_mix: Vec<RegMix>,
    /// Scratch for `transport`, kept between steps: what rivers cut from
    /// each cell's regolith and rock this step (m³), and the moving load.
    cut_reg: Vec<f64>,
    cut_rock: Vec<f64>,
    qmix: Vec<RegMix>,
    /// The sediment budget so far.
    pub sed: SedStats,
    /// Prevailing wind, [x, y] m/s (x east, y north on a world patch).
    pub wind: [f64; 2],
    /// Rock dissolved since evaporation last ran, carried by water as
    /// salts, m³ per cell.
    dissolved: Vec<f64>,
    /// Steps and years since wind and evaporation last ran.
    since_dry: (u32, f64),
    /// What wind and evaporation did so far.
    pub dry: DryStats,
    /// Time simulated, yr.
    pub t: f64,
    pub flow: Flow,
    pub timings: PatchTimings,
    /// Steps since drainage was last routed.
    since_route: u32,
    /// Outlets that aren't sea: where the river leaves (kept by
    /// `reset_sea`).
    land_outlets: Vec<usize>,
    /// Faults (docs/deprecated/tectonic-landforms.md B2): uplift they add while they
    /// slip. None: no faults (the test plateau, stable ground).
    pub faults: Option<super::faults::PatchFaults>,
    /// Karst (C2): dissolution, doline sinks, springs. None: no karst.
    pub karst: Option<super::karst::PatchKarst>,
}

impl Patch {
    /// The test plateau of the canyon prototype: `n` × `n` cells at 100 m, an
    /// old meandering river course across a low plateau (the canyon inherits
    /// its bends), the outlet at the downstream edge.
    pub fn plateau(n: usize, seed: u32, params: PatchParams) -> Self {
        let g = Grid { n, dx: 100.0 };
        let l = n as f64 * g.dx;
        let noise = Noise::new(seed);
        let geo = Geology::new(seed, l);
        let yc = |x: f64| 0.5 * l + 3500.0 * (2.0 * PI * x / 14000.0).sin_d() + 1800.0 * (2.0 * PI * x / 5300.0 + 1.0).sin_d();
        let h: Vec<f64> = (0..n * n)
            .map(|i| {
                let (x, y) = g.xy(i);
                let off = (y - yc(x)).abs();
                let valley = 25.0 * (-(off / 500.0) * (off / 500.0)).exp_d();
                40.0 * (1.0 - x / l) + 0.002 * off - valley
                    + 8.0 * noise.sample([x / 3000.0, y / 3000.0, 0.5])
                    + 3.0 * noise.sample([x / 700.0, y / 700.0, 2.5])
            })
            .collect();
        let row = |x: f64| ((yc(x) / g.dx).round() as usize).min(n - 1);
        let outlet = row(l - g.dx) * n + (n - 1);
        let inlet = row(0.0) * n;
        let cells = n * n;
        let (uplift, runoff) = (vec![params.uplift; cells], vec![params.runoff; cells]);
        let inflows = vec![(inlet, params.river_q)];
        let mut p = Patch::assemble(g, geo, params, h, vec![outlet], inflows, uplift, runoff);
        p.h[outlet] = p.h[outlet].min(-25.0);
        p.land_outlets = vec![outlet];
        p
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        g: Grid,
        geo: Geology,
        params: PatchParams,
        h: Vec<f64>,
        outlets: Vec<usize>,
        inflows: Vec<(usize, f64)>,
        uplift: Vec<f64>,
        runoff: Vec<f64>,
    ) -> Self {
        let cells = h.len();
        let mut is_base = vec![false; cells];
        for &o in &outlets {
            is_base[o] = true;
        }
        let wind = params.wind_ms;
        Patch {
            flow: Flow::new(cells),
            g,
            geo,
            params,
            h,
            outlets,
            is_base,
            inflows,
            uplift,
            runoff,
            lifted: vec![0.0; cells],
            cover: vec![0.0; cells],
            cover_regional: vec![0.0; cells],
            reg: vec![0.0; cells],
            mix: vec![RegMix::default(); cells],
            qs: vec![0.0; cells],
            load: vec![0.0; cells],
            load_mix: vec![RegMix::default(); cells],
            cut_reg: Vec::new(),
            cut_rock: Vec::new(),
            qmix: Vec::new(),
            sed: SedStats::default(),
            wind,
            dissolved: vec![0.0; cells],
            dry: DryStats::default(),
            since_dry: (0, 0.0),
            t: 0.0,
            timings: PatchTimings::default(),
            since_route: u32::MAX,
            land_outlets: Vec::new(),
            faults: None,
            karst: None,
        }
    }

    /// A patch cut from `world`, centred on direction `center`: `n` × `n`
    /// cells `dx` metres apart on the tangent plane (phase 2 of the plan in
    /// docs/rendering-and-lod.md). Heights (relative to sea level), runoff
    /// and uplift are interpolated from the global cells, with fine relief
    /// from noise; cells at or below sea level are base cells (the sea).
    ///
    /// A patch is usually smaller than a global cell (about 110 km at
    /// level 6), so its main river is the global flow through the centre
    /// cell: it enters at the edge facing that cell's largest upstream
    /// neighbour, with that neighbour's discharge, and leaves at the edge
    /// facing the cell it drains to (or at the sea). The rock column is the
    /// test plateau's until per-cell layer stacks exist.
    pub fn from_world(world: &crate::world::World, center: crate::mesh::V3, n: usize, dx: f64, seed: u32, params: PatchParams) -> Self {
        use crate::mesh::{dot, normalize, tangent_frame};
        let mesh = &world.mesh;
        let radius = world.params.radius_m;
        let sea = world.params.sea_level_m;
        let center = normalize(center);
        let (east, north) = tangent_frame(center);
        let g = Grid { n, dx };
        let l = n as f64 * dx;
        let half = 0.5 * l;
        // Direction of a patch point (m from the patch centre).
        let dir_of = |x: f64, y: f64| -> crate::mesh::V3 {
            let (a, b) = ((x - half) / radius, (y - half) / radius);
            normalize([0, 1, 2].map(|k| center[k] + a * east[k] + b * north[k]))
        };
        // Patch coordinates of a direction (tangent-plane projection).
        let xy_of = |p: crate::mesh::V3| -> (f64, f64) {
            let c = dot(p, center).max(1e-9);
            (half + radius * dot(p, east) / c, half + radius * dot(p, north) / c)
        };
        // Interpolate a per-cell field at each patch node.
        let mut hint = mesh.nearest_fast(center);
        let located: Vec<([u32; 3], [f64; 3])> = (0..n * n)
            .map(|i| {
                let (x, y) = g.xy(i);
                let (v, tri) = mesh.locate(dir_of(x, y), hint);
                hint = v;
                tri.unwrap_or(([v; 3], [1.0, 0.0, 0.0]))
            })
            .collect();
        let field = |f: &[f64]| -> Vec<f64> { located.iter().map(|(t, w)| (0..3).map(|k| w[k] * f[t[k] as usize]).sum()).collect() };
        let noise = Noise::new(seed);
        // Fine relief below the cell scale: rougher where the ground is high.
        let base_h = field(&world.elevation);
        let h: Vec<f64> = base_h
            .iter()
            .enumerate()
            .map(|(i, &e)| {
                let (x, y) = g.xy(i);
                let above = (e - sea).max(0.0);
                let rough = 6.0 + 0.04 * above;
                e - sea + rough * (noise.sample([x / 3000.0, y / 3000.0, 0.5]) + 0.35 * noise.sample([x / 700.0, y / 700.0, 2.5]))
            })
            .collect();
        let runoff = field(&world.climate.runoff_m_yr).into_iter().map(|r| r.max(0.0)).collect();
        let cover: Vec<f64> = field(&world.climate.vegetation).into_iter().map(|v| v.clamp(0.0, 1.0)).collect();
        // The surface rises by the isostatic share of crustal thickening.
        let uplift = field(&world.uplift).into_iter().map(|u| (0.15 * u).max(0.0)).collect();

        // The main river through the centre cell.
        let c = mesh.nearest_fast(center) as usize;
        let edge_toward = |p: crate::mesh::V3| -> usize {
            let (x, y) = xy_of(p);
            let (vx, vy) = (x - half, y - half);
            let s = half / vx.abs().max(vy.abs()).max(1e-9);
            let (ex, ey) = ((half + vx * s).clamp(0.0, l - dx), (half + vy * s).clamp(0.0, l - dx));
            ((ey / dx) as usize).min(n - 1) * n + ((ex / dx) as usize).min(n - 1)
        };
        let flow = &world.flow;
        let donor = (0..mesh.len())
            .filter(|&j| flow.receiver[j] as usize == c && j != c)
            .max_by(|&a, &b| flow.discharge[a].total_cmp(&flow.discharge[b]));
        let inflows: Vec<(usize, f64)> = donor.map(|d| (edge_toward(mesh.pos[d]), flow.discharge[d])).into_iter().collect();
        let r = flow.receiver[c] as usize;
        // Where the river leaves, and the level it leaves at: the land it
        // flows on to (relative to sea level), never above the exit itself.
        // Pinning an inland exit at sea level would let the patch erode down
        // to the sea while the land around it stays high.
        let exit: Option<(usize, f64)> = (r != c).then(|| (edge_toward(mesh.pos[r]), world.elevation[r] - sea));
        // Faults and karst (docs/deprecated/tectonic-landforms.md B2, C2), keyed by the
        // world's seed so every patch of a world sees the same ones.
        let reach = half * std::f64::consts::SQRT_2;
        let dirs: Vec<crate::mesh::V3> = (0..n * n).map(|i| g.xy(i)).map(|(x, y)| dir_of(x, y)).collect();
        let faults = super::faults::PatchFaults::new(world, &crate::landforms::BoundaryProxy, world.seed, center, reach, &dirs);
        let karst = {
            let lith = crate::landforms::GroundLithology;
            let cell = crate::landforms::karst_at(world, c, &lith);
            let sites: Vec<usize> = super::karst::doline_sites(world, &lith, world.seed, &faults.set, center, reach)
                .into_iter()
                .map(xy_of)
                .filter(|&(x, y)| x >= 0.0 && y >= 0.0 && x < l && y < l)
                .map(|(x, y)| (y / dx) as usize * n + (x / dx) as usize)
                .collect();
            (cell.fraction > 0.0 || !sites.is_empty()).then(|| super::karst::PatchKarst::new(cell, sites, n * n))
        };
        let geo = Geology::new(seed, l).with_setting(super::faults::patch_setting(faults.regime, setting_at(world, c)));
        let mut p = Patch::assemble(g, geo, params, h, Vec::new(), inflows, uplift, runoff);
        p.faults = (!faults.set.faults.is_empty()).then_some(faults);
        p.karst = karst;
        p.land_outlets = exit.map(|e| e.0).into_iter().collect();
        p.reset_sea();
        p.cover_regional = cover.clone();
        p.cover = cover;
        // The climate's wind is [east, north], the patch's axes.
        p.wind = world.climate.wind[c];
        // Sea cells sit at sea level; the river's exit at the level of the
        // land downstream; a closed basin's drain where it is.
        for &o in &p.outlets.clone() {
            let level = match exit {
                Some((e, downstream)) if e == o && p.h[o] > 0.0 => downstream.max(0.0),
                _ if p.h[o] <= 0.0 => 0.0,
                _ => p.h[o],
            };
            p.h[o] = p.h[o].min(level);
        }
        p
    }

    /// Rebuild the sea from the current heights: every cell at or below sea
    /// level (0) becomes a base cell and outlet, any other cell stops being
    /// one, and the river's exit stays an outlet. With no sea and no exit
    /// (a closed basin), the patch drains at its lowest edge cell. Call it
    /// after changing `h` by hand; drainage is rerouted on the next step.
    pub fn reset_sea(&mut self) {
        let n = self.g.n;
        let mut outlets: Vec<usize> = (0..n * n).filter(|&i| self.h[i] <= 0.0).collect();
        outlets.extend_from_slice(&self.land_outlets);
        if outlets.is_empty() {
            let edge = (0..n * n).filter(|&i| i % n == 0 || i % n == n - 1 || i / n == 0 || i / n == n - 1);
            outlets.push(edge.min_by(|&a, &b| self.h[a].total_cmp(&self.h[b]).then(a.cmp(&b))).expect("a grid has edges"));
        }
        outlets.sort_unstable();
        outlets.dedup();
        self.is_base.fill(false);
        for &o in &outlets {
            self.is_base[o] = true;
        }
        self.outlets = outlets;
        self.since_route = u32::MAX;
    }

    /// Refine this patch 2× in place (`n → 2n`, `dx → dx / 2`) for
    /// coarse-to-fine spin-up (`V3` / `DESIGN 31` Phase 6).
    ///
    /// Continuous scalar fields (`h`, `uplift`, `runoff`, `lifted`, `cover`,
    /// `cover_regional`, `reg`, fault rates/throws) are bilinearly upsampled
    /// while discrete/material fields (`mix`, karst solubility) use nearest
    /// neighbour and boundary inflows/outlets map to matching edge cells.
    /// Deterministic and viewer-only; drainage is rerouted on the next step.
    pub fn refine(&mut self) {
        let cn = self.g.n;
        debug_assert!(cn >= 2, "patch grid too small to refine");
        let fn_ = cn * 2;
        let fdx = self.g.dx * 0.5;
        let fine_cells = fn_ * fn_;
        let inv_scale = (fn_ - 1) as f64 / (cn - 1) as f64;
        let map_idx = |ci: usize| -> usize {
            let (cx, cy) = (ci % cn, ci / cn);
            let fx = ((cx as f64 * inv_scale).round() as usize).min(fn_ - 1);
            let fy = ((cy as f64 * inv_scale).round() as usize).min(fn_ - 1);
            fy * fn_ + fx
        };

        self.g = Grid { n: fn_, dx: fdx };
        self.h = upsample_bilinear(&self.h, cn, fn_);
        self.uplift = upsample_bilinear(&self.uplift, cn, fn_);
        self.runoff = upsample_bilinear(&self.runoff, cn, fn_).into_iter().map(|r| r.max(0.0)).collect();
        self.lifted = upsample_bilinear(&self.lifted, cn, fn_);
        self.cover = upsample_bilinear(&self.cover, cn, fn_).into_iter().map(|c| c.clamp(0.0, 1.0)).collect();
        self.cover_regional = upsample_bilinear(&self.cover_regional, cn, fn_).into_iter().map(|c| c.clamp(0.0, 1.0)).collect();
        self.reg = upsample_bilinear(&self.reg, cn, fn_).into_iter().map(|r| r.max(0.0)).collect();
        self.mix = upsample_nearest(&self.mix, cn, fn_);
        self.inflows = self.inflows.iter().map(|&(i, q)| (map_idx(i), q)).collect();
        self.land_outlets = self.land_outlets.iter().map(|&i| map_idx(i)).collect();
        self.is_base = vec![false; fine_cells];
        self.qs = vec![0.0; fine_cells];
        self.load = vec![0.0; fine_cells];
        self.load_mix = vec![RegMix::default(); fine_cells];
        self.cut_reg.clear();
        self.cut_rock.clear();
        self.qmix.clear();
        self.dissolved = vec![0.0; fine_cells];
        self.since_dry = (0, 0.0);
        self.flow = Flow::new(fine_cells);
        if let Some(f) = self.faults.as_mut() {
            f.rate = upsample_bilinear(&f.rate, cn, fn_);
            f.throw_m = upsample_bilinear(&f.throw_m, cn, fn_);
        }
        if let Some(k) = self.karst.as_mut() {
            k.sites = k.sites.iter().map(|&i| map_idx(i)).collect();
            k.sites.sort_unstable();
            k.sites.dedup();
            k.flooded = k.flooded.iter().map(|&i| map_idx(i)).collect();
            k.flooded.sort_unstable();
            k.flooded.dedup();
            k.sol = upsample_nearest(&k.sol, cn, fn_);
            k.springs.clear();
            k.active.clear();
        }
        self.reset_sea();
    }

    /// The first outlet (the test plateau has one).
    pub fn outlet(&self) -> usize {
        self.outlets[0]
    }

    /// Depth below the original top of the strata of a point at elevation
    /// `z`, for uniform uplift (the test plateau's drawings).
    pub fn depth(&self, z: f64) -> f64 {
        self.params.datum + self.params.uplift * self.t - z
    }

    /// Depth below the original top of the strata at cell `i`, height `z`.
    pub fn depth_at(&self, i: usize, z: f64) -> f64 {
        self.params.datum + self.lifted[i] - z
    }

    pub fn rock_at(&self, i: usize, z: f64) -> Rock {
        let (x, y) = self.g.xy(i);
        self.geo.rock(x, y, self.depth_at(i, z))
    }

    /// Height of the rock surface at cell `i`, under its regolith.
    pub fn rock_top(&self, i: usize) -> f64 {
        self.h[i] - self.reg[i]
    }

    /// The rock at the top of cell `i`'s rock (showing, or under its
    /// regolith).
    pub fn top_rock(&self, i: usize) -> Rock {
        self.rock_at(i, self.rock_top(i) - 1.0)
    }

    /// Sediment waiting to join the rivers next step, m³.
    pub fn pending_load(&self) -> f64 {
        self.load.iter().sum()
    }

    /// Advance by `dt` years.
    pub fn step(&mut self, dt: f64) {
        let n2 = self.h.len();
        let p = self.params.clone();
        self.t += dt;
        // Faults add their uplift while they slip (B2).
        let slip_yr = self.faults.as_ref().map_or(0.0, |f| f.slip_years(self.t, dt));
        for i in 0..n2 {
            let u = self.uplift[i] * dt + self.faults.as_ref().map_or(0.0, |f| f.rate[i] * slip_yr);
            self.lifted[i] += u;
            if !self.is_base[i] {
                self.h[i] += u;
            }
        }
        let mut clock = Instant::now();
        let mut lap = |slot: &mut Duration| {
            let now = Instant::now();
            *slot += now - clock;
            clock = now;
        };
        let mut tm = self.timings;
        let area = self.g.dx * self.g.dx;
        self.route_step(&p, area);
        lap(&mut tm.route);

        // Rock at the top of each cell's rock.
        let top: Vec<Rock> = (0..n2).into_par_iter().map(|i| self.top_rock(i)).collect();
        lap(&mut tm.rock);
        if p.regolith {
            // Weathering lowers the rock surface by millimetres a step, so
            // `top` stays as it is until the next step.
            self.produce(&top, dt);
        }
        if let Some(k) = self.karst.as_mut() {
            k.dissolve(&self.g, &mut self.h, &self.is_base, &self.runoff, &top, &self.flow.q, dt);
        }
        if p.plants && p.regolith {
            self.grow(dt);
        }
        let coef = self.incision_coef(&p, &top, dt);
        lap(&mut tm.regolith);

        // Incision, implicit, receivers first. What the rivers cut becomes
        // their load (`eroded`, m³, of kind `emix`).
        let stack = std::mem::take(&mut self.flow.stack);
        let transport = p.sediment && p.regolith;
        self.incise_step(&stack, &coef, transport, area);
        lap(&mut tm.incise);
        if transport {
            self.transport(&stack, &top, dt);
        }
        lap(&mut tm.sediment);

        self.slope_limits_step(&stack, &top, &p);
        self.flow.stack = stack;
        lap(&mut tm.slopes);

        self.hillslope_step(&p, &top, dt);
        lap(&mut tm.hillslope);

        self.dry_step(&p, dt);
        lap(&mut tm.dry);
        self.timings = tm;
    }

    /// Cross-section across the river at map x: (river, rim, width at half
    /// depth), m.
    pub fn profile_stats(&self, x: f64) -> (f64, f64, f64) {
        let n = self.g.n;
        let col = ((x / self.g.dx) as usize).min(n - 1);
        let hs: Vec<f64> = (0..n).map(|y| self.h[y * n + col]).collect();
        let (ri, &river) = hs.iter().enumerate().min_by(|a, b| a.1.total_cmp(b.1)).expect("a non-empty grid");
        let span = (12000.0 / self.g.dx) as usize;
        let lo = ri.saturating_sub(span);
        let hi = (ri + span).min(n - 1);
        let rim = hs[lo..=hi].iter().cloned().fold(f64::MIN, f64::max);
        let half = river + 0.5 * (rim - river);
        let mut a = ri;
        while a > lo && hs[a] < half {
            a -= 1;
        }
        let mut b = ri;
        while b < hi && hs[b] < half {
            b += 1;
        }
        (river, rim, (b - a) as f64 * self.g.dx)
    }
}

/// Bilinearly upsample a `src_n × src_n` scalar grid to `dst_n × dst_n`,
/// mapping boundary indices `0 → 0` and `dst_n - 1 → src_n - 1` exactly.
pub fn upsample_bilinear(src: &[f64], src_n: usize, dst_n: usize) -> Vec<f64> {
    if src_n == dst_n {
        return src.to_vec();
    }
    debug_assert_eq!(src.len(), src_n * src_n);
    let scale = (src_n - 1) as f64 / (dst_n - 1).max(1) as f64;
    (0..dst_n * dst_n)
        .map(|i| {
            let (fx, fy) = ((i % dst_n) as f64 * scale, (i / dst_n) as f64 * scale);
            let (x0, y0) = ((fx.floor() as usize).min(src_n - 1), (fy.floor() as usize).min(src_n - 1));
            let (x1, y1) = ((x0 + 1).min(src_n - 1), (y0 + 1).min(src_n - 1));
            let (tx, ty) = (fx - x0 as f64, fy - y0 as f64);
            let a = src[y0 * src_n + x0] * (1.0 - tx) + src[y0 * src_n + x1] * tx;
            let b = src[y1 * src_n + x0] * (1.0 - tx) + src[y1 * src_n + x1] * tx;
            a * (1.0 - ty) + b * ty
        })
        .collect()
}

/// Nearest-neighbour upsample of a `src_n × src_n` grid to `dst_n × dst_n`.
fn upsample_nearest<T: Copy>(src: &[T], src_n: usize, dst_n: usize) -> Vec<T> {
    if src_n == dst_n {
        return src.to_vec();
    }
    debug_assert_eq!(src.len(), src_n * src_n);
    let scale = (src_n - 1) as f64 / (dst_n - 1).max(1) as f64;
    (0..dst_n * dst_n)
        .map(|i| {
            let cx = (((i % dst_n) as f64 * scale).round() as usize).min(src_n - 1);
            let cy = (((i / dst_n) as f64 * scale).round() as usize).min(src_n - 1);
            src[cy * src_n + cx]
        })
        .collect()
}
