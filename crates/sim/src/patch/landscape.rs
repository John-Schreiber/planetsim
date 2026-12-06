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

use super::geology::{Geology, Grain, Rock, to_linear, to_srgb};
use super::grid::{Flow, Grid, route};
use crate::dmath::DetMath;
use crate::noise::{Noise, smoothstep};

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
    /// Keep a regolith stock (docs/rock-to-ground.md §2). Off: bare rock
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
    /// left behind (docs/rock-to-ground.md §2.6). Needs `regolith`.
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
    /// Plants find their ground (docs/rock-to-ground.md §3): the regional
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

/// What a cell's regolith is made of: a mass-weighted mix of everything
/// that weathered into it or fell or crept onto it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RegMix {
    /// Colour, linear RGB 0–1.
    pub col: [f64; 3],
    /// Fractions of clay, sand, coarse (scree, gravel) and salt (evaporite
    /// crust); they sum to 1.
    pub clay: f64,
    pub sand: f64,
    pub coarse: f64,
    pub salt: f64,
    /// Phosphorus of the parent rocks, 0–1.
    pub p: f64,
}

impl RegMix {
    /// The crust a drying lake leaves: white evaporite salts, derived from
    /// `Rock::Evaporite` in `data/rocks.toml`.
    pub fn salt() -> Self {
        let pr = Rock::Evaporite.props();
        RegMix { col: to_linear(pr.col), clay: 0.0, sand: 0.0, coarse: 0.0, salt: 1.0, p: 0.0 }
    }

    /// Take `e` m of sand out of `r` m of regolith of this mix: what stays
    /// is coarser (a lag, then a desert pavement).
    fn lose_sand(&mut self, r: f64, e: f64) {
        let left = r - e;
        if left <= 1e-9 {
            return;
        }
        let k = r / left;
        self.sand = ((self.sand * r - e) / left).max(0.0);
        self.clay *= k;
        self.coarse *= k;
        self.salt *= k;
    }

    /// What weathering of `rock` in place makes: its grain, its colour
    /// (sand paler, as sorting and bleaching leave it; clay a little darker).
    pub fn weathered(rock: Rock) -> Self {
        Self::table()[rock as usize].0
    }

    /// What falls off a face of `rock`: blocks for strong rock, its own
    /// regolith for weak rock that falls apart.
    pub fn talus(rock: Rock) -> Self {
        Self::table()[rock as usize].1
    }

    /// (weathered, talus) per rock, worked out once.
    fn table() -> &'static [(RegMix, RegMix); Rock::ALL.len()] {
        static TABLE: std::sync::OnceLock<[(RegMix, RegMix); Rock::ALL.len()]> = std::sync::OnceLock::new();
        TABLE.get_or_init(|| {
            Rock::ALL.map(|rock| {
                let pr = rock.props();
                let [clay, sand, coarse] = pr.grain.fractions();
                let lin = to_linear(pr.col);
                let col = lin.map(|c| (c + (1.0 - c) * 0.12 * sand) * (1.0 - 0.08 * clay));
                let weathered = RegMix { col, clay, sand, coarse, salt: 0.0, p: pr.comp.p };
                let mut talus = weathered;
                if pr.sc >= 1.5 {
                    talus.col = lin;
                    (talus.clay, talus.sand, talus.coarse) = (0.1, 0.15, 0.75);
                }
                (weathered, talus)
            })
        })
    }

    /// `self` (`a` m of it) with `b` m of `other` added.
    fn blend(&mut self, a: f64, other: &RegMix, b: f64) {
        if b <= 0.0 {
            return;
        }
        let t = b / (a.max(0.0) + b);
        let l = |x: f64, y: f64| x + (y - x) * t;
        for k in 0..3 {
            self.col[k] = l(self.col[k], other.col[k]);
        }
        self.clay = l(self.clay, other.clay);
        self.sand = l(self.sand, other.sand);
        self.coarse = l(self.coarse, other.coarse);
        self.salt = l(self.salt, other.salt);
        self.p = l(self.p, other.p);
    }

    /// The grain class that dominates, for the material id.
    pub fn grain(&self) -> Grain {
        if self.coarse > 0.5 {
            Grain::Scree
        } else if self.coarse > 0.2 {
            Grain::Grit
        } else if self.sand > self.clay {
            Grain::Sand
        } else {
            Grain::Clay
        }
    }
}

/// How a cell's ground looks (docs/rock-to-ground.md §4 and §4a), baked
/// per publish, never per frame.
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    /// Base colour, sRGB 0–255: weathered rock under regolith by its cover.
    pub col: [f64; 3],
    /// PBR roughness, ≥ 0.5 (the owner wants little sheen).
    pub roughness: f64,
    /// Material id: the `Rock` discriminant (0–13) where rock shows, or
    /// `REGOLITH_ID + Grain` (16 clay, 17 sand, 18 grit, 19 scree) where
    /// regolith covers it, or `SALT_ID` (20) on a salt crust.
    pub material: u8,
    /// Regolith thickness, m.
    pub regolith: f64,
}

/// First material id of regolith (see `Surface::material`).
pub const REGOLITH_ID: u8 = 16;
/// Material id of a salt crust.
pub const SALT_ID: u8 = REGOLITH_ID + 4;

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
    /// Faults (docs/tectonic-landforms.md B2): uplift they add while they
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
        // Faults and karst (docs/tectonic-landforms.md B2, C2), keyed by the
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

    /// Erodibility (relative to the base K) of cell `i` with `rock` on top:
    /// the rock's, or the regolith's where it covers it. Fine regolith is
    /// easy to move; a coarse scree apron armours the weak rock under it.
    fn erodibility(&self, i: usize, rock: Rock) -> f64 {
        let kr = rock.props().k;
        if !self.params.regolith || self.reg[i] <= 0.0 {
            return kr;
        }
        let f = 1.0 - (-self.reg[i] / self.params.armour_h).exp_d();
        let m = &self.mix[i];
        let roots = 1.0 - self.params.root_hold * self.cover[i];
        let kreg = (self.params.soil_k * (m.clay + m.sand + m.salt) + self.params.scree_k * m.coarse) * roots;
        kr + (kreg - kr) * f
    }

    /// Highest a cell may stand above a neighbour `d` away at `low`: the
    /// slope between needs Σ dz / Sc of horizontal room, layer by layer;
    /// its regolith holds only up to the angle of repose.
    fn max_rise(&self, i: usize, low: f64, d: f64, cur: f64) -> f64 {
        let rock_top = self.rock_top(i);
        let (mut z, mut run) = (low, 0.0);
        const DZ: f64 = 5.0;
        while z < cur {
            let mid = z + 0.5 * DZ;
            let sc = if mid > rock_top { self.params.repose } else { self.rock_at(i, mid).props().sc };
            if run + DZ / sc >= d {
                return z + (d - run) * sc;
            }
            run += DZ / sc;
            z += DZ;
        }
        cur
    }

    /// Lower cell `i` by `cut` m, regolith first, then rock (`rock` on top).
    /// Returns what came off: (m of regolith, m of rock).
    fn take(&mut self, i: usize, cut: f64) -> (f64, f64) {
        let from_reg = cut.min(self.reg[i]).max(0.0);
        self.reg[i] -= from_reg;
        self.h[i] -= cut;
        (from_reg, cut - from_reg)
    }

    /// Drop `amount` m of loose material of kind `m` on cell `j`. Into the
    /// sea or an outlet it is gone; into a big river it joins the load.
    fn drop_on(&mut self, j: usize, amount: f64, m: &RegMix) {
        if amount <= 0.0 {
            return;
        }
        let vol = amount * self.g.dx * self.g.dx;
        if self.is_base[j] {
            self.sed.side_in += vol;
            self.sed.exported += vol;
            return;
        }
        if self.flow.q.get(j).is_some_and(|&q| q > self.params.channel_q) {
            if self.params.sediment {
                self.load_mix[j].blend(self.load[j], m, vol);
                self.load[j] += vol;
                self.sed.side_in += vol;
            }
            return;
        }
        self.mix[j].blend(self.reg[j], m, amount);
        self.reg[j] += amount;
        self.h[j] += amount;
    }

    /// What a cell sheds when `reg_part` m of its regolith and `rock_part`
    /// m of its rock (`rock` on top) come off together.
    fn shed_mix(&self, i: usize, reg_part: f64, rock_part: f64, rock: Rock) -> RegMix {
        let mut m = RegMix::talus(rock);
        m.blend(rock_part, &self.mix[i], reg_part);
        m
    }

    /// Soil production: bare rock turns into regolith fastest, and slower
    /// under cover (Heimsath et al. 1997). Limestone and salt mostly
    /// dissolve, so the ground lowers as they weather.
    fn produce(&mut self, top: &[Rock], dt: f64) {
        let area = self.g.dx * self.g.dx;
        let Patch { h, reg, mix, is_base, runoff, dissolved, cover, params: p, .. } = self;
        h.par_iter_mut().zip(reg.par_iter_mut()).zip(mix.par_iter_mut()).zip(dissolved.par_iter_mut()).enumerate().for_each(|(i, (((h, reg), mix), sol))| {
            if is_base[i] {
                return;
            }
            let pr = top[i].props();
            let clim = (runoff[i] / p.soil_runoff).clamp(0.25, 2.0);
            let roots = 1.0 + p.root_weather * cover[i];
            let lost = p.soil_p0 * pr.weathering * clim * roots * (-*reg / p.soil_h0).exp_d() * dt;
            let gained = lost * pr.yield_;
            mix.blend(*reg, &RegMix::weathered(top[i]), gained);
            *reg += gained;
            *h += gained - lost;
            // What doesn't stay as regolith leaves in solution.
            *sol += (lost - gained) * area;
        });
    }

    /// How cell `i`'s ground looks: weathered rock (darkened by varnish on
    /// steep dry faces) under its regolith, by how thickly it covers.
    pub fn surface(&self, i: usize) -> Surface {
        let rock = self.top_rock(i);
        let pr = rock.props();
        let n = self.g.n;
        let (x, y) = (i % n, i / n);
        let at = |a: usize, b: usize| self.h[b * n + a];
        let gx = (at((x + 1).min(n - 1), y) - at(x.saturating_sub(1), y)) / (2.0 * self.g.dx);
        let gy = (at(x, (y + 1).min(n - 1)) - at(x, y.saturating_sub(1))) / (2.0 * self.g.dx);
        let steep = smoothstep(0.3, 1.0, (gx * gx + gy * gy).sqrt());
        let arid = (1.0 - self.runoff[i] / self.params.soil_runoff).clamp(0.0, 1.0);
        let face = to_linear(pr.col).map(|c| c * (1.0 - 0.2 * arid * steep));
        let reg = self.reg[i];
        let o = 1.0 - (-reg / 0.1).exp_d();
        let m = &self.mix[i];
        let grain = m.grain();
        let grain_rough = match grain {
            Grain::Clay => 0.85,
            Grain::Sand => 0.9,
            Grain::Grit => 0.85,
            Grain::Scree => 0.75,
        };
        let grain_rough = grain_rough + (0.7 - grain_rough) * m.salt;
        // A coarse lag on dry ground darkens to a varnished pavement.
        let ground = m.col.map(|c| c * (1.0 - 0.25 * arid * m.coarse));
        let material = if o < 0.5 {
            rock as u8
        } else if m.salt > 0.5 {
            SALT_ID
        } else {
            REGOLITH_ID + grain as u8
        };
        Surface {
            col: to_srgb([0, 1, 2].map(|k| face[k] + (ground[k] - face[k]) * o)),
            roughness: (pr.roughness + (grain_rough - pr.roughness) * o).max(0.5),
            material,
            regolith: reg,
        }
    }

    /// Soil fertility at cell `i`, 0–1: phosphorus from the parent rocks,
    /// held by deep, clay-rich regolith, lost to leaching where runoff is
    /// high, poisoned by salt; bare rock gives a little (lichens, cracks).
    pub fn fertility(&self, i: usize) -> f64 {
        let m = &self.mix[i];
        let depth = 1.0 - (-self.reg[i] / 0.3).exp_d();
        let retain = 0.4 + 0.6 * m.clay;
        let leach = (-(self.runoff[i] - 0.8).max(0.0)).exp_d();
        let bare = 0.1 * self.top_rock(i).props().comp.p;
        let fresh = (1.0 - m.salt) * (1.0 - m.salt);
        (((1.0 - (-3.0 * m.p * depth * retain).exp_d()) * leach + bare) * fresh).clamp(0.0, 1.0)
    }

    /// Carry sediment down the drainage, donors first: each cell adds what
    /// it eroded to what came in, drops the excess over its capacity
    /// (`sed_kc` × discharge × slope), never higher
    /// than the lowest cell draining into it, and passes the rest on.
    fn transport(&mut self, stack: &[u32], top: &[Rock], dt: f64) {
        let area = self.g.dx * self.g.dx;
        let (kc, settle) = (self.params.sed_kc, self.params.sed_settle);
        // The load starts as the talus that fell in last step; `load` is
        // emptied for this step's falls.
        let mut qs = std::mem::take(&mut self.load);
        let mut qmix = std::mem::take(&mut self.qmix);
        std::mem::swap(&mut qmix, &mut self.load_mix);
        self.load.resize(qs.len(), 0.0);
        self.load_mix.clear();
        self.load_mix.resize(qs.len(), RegMix::default());
        for &i in stack.iter().rev() {
            let i = i as usize;
            let (cr, ck) = (self.cut_reg[i], self.cut_rock[i]);
            if cr > 0.0 {
                qmix[i].blend(qs[i], &self.mix[i], cr);
            }
            qs[i] += cr;
            if ck > 0.0 {
                qmix[i].blend(qs[i], &RegMix::weathered(top[i]), ck);
            }
            qs[i] += ck;
            self.sed.eroded += cr + ck;
            let total = qs[i];
            if total <= 0.0 {
                continue;
            }
            let f = &self.flow;
            let r = f.rec[i] as usize;
            if self.is_base[i] || r == i {
                self.sed.exported += total;
                continue;
            }
            // Capacity falls with slope, so load settles where rivers slow:
            // fans at the foot of side canyons, bars on gentle reaches, and
            // in pits (no slope, no capacity). Filling pits to the brim in
            // one go was tried and stalls incision: a big river's bed turns
            // into ε-tilted flats it can barely cut.
            let s = (self.h[i] - self.h[r]).max(0.0) / f.dist[i];
            let cap = kc * f.q[i] * s * dt;
            let dep = settle * (total - cap).max(0.0);
            let mut dep_h = dep / area;
            if dep_h > 0.0 {
                let lowest_donor = self.g.nbrs(i).filter(|&(j, _)| f.rec[j] as usize == i && j != i).map(|(j, _)| self.h[j]).fold(f64::INFINITY, f64::min);
                dep_h = dep_h.min((lowest_donor - self.h[i]).max(0.0));
                if lowest_donor.is_infinite() {
                    dep_h = 0.0;
                }
            }
            if dep_h > 0.0 {
                self.mix[i].blend(self.reg[i], &qmix[i], dep_h);
                self.reg[i] += dep_h;
                self.h[i] += dep_h;
                self.sed.deposited += dep_h * area;
            }
            let rest = total - dep_h * area;
            let m = qmix[i];
            qmix[r].blend(qs[r], &m, rest);
            qs[r] += rest;
        }
        self.qs = qs;
        self.qmix = qmix;
    }

    /// Plants (docs/rock-to-ground.md §3). The world's regional cover is
    /// spread over the patch by how well each cell suits plants: water
    /// gathered from upslope (green ribbons along washes and floors),
    /// nutrients (phosphorus held by clay, none on salt) and gentle slopes.
    /// The spread sums back to the regional cover, then each cell is held to
    /// what its soil can root (bare rock, none), so stripped ground stays
    /// bare until soil forms again. Cover moves toward that over
    /// `plant_tau` years.
    fn grow(&mut self, dt: f64) {
        let n2 = self.h.len();
        let area = self.g.dx * self.g.dx;
        let (h, reg, mix, is_base, runoff, regional, g, q) =
            (&self.h, &self.reg, &self.mix, &self.is_base, &self.runoff, &self.cover_regional, &self.g, &self.flow.q);
        let suits: Vec<f64> = (0..n2)
            .into_par_iter()
            .map(|i| {
                if is_base[i] {
                    return 0.0;
                }
                let m = &mix[i];
                let fresh = (1.0 - m.salt) * (1.0 - m.salt);
                let nutrient = (0.2 + m.p) * (0.5 + 0.5 * m.clay) * fresh;
                let own = (runoff[i] * area).max(1.0);
                let wet = (1.0 + 0.4 * (q.get(i).copied().unwrap_or(0.0) / own).max(1.0).ln_d()).min(3.0);
                let s = g.nbrs(i).map(|(j, d)| (h[i] - h[j]) / d).fold(0.0, f64::max);
                let gentle = 1.0 - 0.8 * smoothstep(0.3, 1.0, s);
                nutrient * wet * gentle
            })
            .collect();
        // Serial sums, for determinism.
        let (mut total, mut weighted) = (0.0, 0.0);
        for i in 0..n2 {
            if !is_base[i] {
                total += regional[i];
                weighted += regional[i] * suits[i];
            }
        }
        let k = 1.0 - (-dt / self.params.plant_tau.max(1e-6)).exp_d();
        if total <= 0.0 || weighted <= 0.0 {
            self.cover.iter_mut().zip(regional).for_each(|(c, &r)| *c += (r - *c) * k);
            return;
        }
        let norm = total / weighted;
        self.cover.par_iter_mut().enumerate().for_each(|(i, c)| {
            let soil = 1.0 - (-reg[i] / 0.15).exp_d();
            let target = if is_base[i] { 0.0 } else { (regional[i] * suits[i] * norm * soil).clamp(0.0, 1.0) };
            *c += (target - *c) * k;
        });
    }

    /// Wind (docs/rock-to-ground.md §2.6): a deterministic, continuous take
    /// on Werner's (1995) slab model. Dry, bare, sandy ground outside a lee
    /// gives up sand (as the cube of the wind speed, never more than it
    /// has). Moving sand hops `wind_hop` downwind: one or more cells along
    /// the wind's major axis, split between the two cells nearest where it
    /// lands across it. At each landing a share settles: all of it in a lee
    /// (behind a 15° shadow line), in a river or the sea, or before a steep
    /// rise; most on sand or plants; less on bare ground and pavement, so
    /// sand gathers where sand is. What crosses the edge is gone. One sweep
    /// along the major axis, downwind, from the state before.
    fn blow(&mut self, dt: f64) {
        let [ux, uy] = self.wind;
        let speed = (ux * ux + uy * uy).sqrt();
        if speed < 0.1 {
            return;
        }
        let (wx, wy) = (ux / speed, uy / speed);
        let p = &self.params;
        let (n, dx) = (self.g.n, self.g.dx);
        let (ni, n2) = (n as i64, n * n);
        let force = (speed / 6.0) * (speed / 6.0) * (speed / 6.0);
        let at = |i: usize, (da, db): (i64, i64)| -> Option<usize> {
            let (a, b) = ((i % n) as i64 + da, (i / n) as i64 + db);
            (a >= 0 && b >= 0 && a < ni && b < ni).then(|| (b * ni + a) as usize)
        };
        // A hop's two landing cells (offsets) and their shares.
        let x_major = wx.abs() >= wy.abs();
        let (hx, hy) = (wx * p.wind_hop / dx, wy * p.wind_hop / dx);
        let land: [((i64, i64), f64); 2] = if x_major {
            let (s, f) = (hx.round() as i64, hy.floor());
            [((s, f as i64), 1.0 - (hy - f)), ((s, f as i64 + 1), hy - f)]
        } else {
            let (s, f) = (hy.round() as i64, hx.floor());
            [((f as i64, s), 1.0 - (hx - f)), ((f as i64 + 1, s), hx - f)]
        };
        // Upwind ground within 1 km casting the lee: a 15° shadow line.
        const SHADOW: f64 = 0.27;
        let upwind: Vec<((i64, i64), f64)> =
            (1..=10).map(|k| ((-(wx * k as f64).round() as i64, -(wy * k as f64).round() as i64), SHADOW * k as f64 * dx)).collect();
        let (h, reg, mix, cover, runoff, is_base, q) = (&self.h, &self.reg, &self.mix, &self.cover, &self.runoff, &self.is_base, &self.flow.q);
        // What each cell gives up, and the share of arriving sand it keeps.
        let (lift, keep): (Vec<f64>, Vec<f64>) = (0..n2)
            .into_par_iter()
            .map(|i| {
                let lee = upwind.iter().any(|&(o, rise)| at(i, o).is_some_and(|u| h[u] - h[i] > rise));
                if lee || is_base[i] || q.get(i).is_some_and(|&q| q > p.channel_q) {
                    return (0.0, 1.0);
                }
                let steep_ahead = land.iter().any(|&(o, _)| at(i, o).is_some_and(|t| h[t] - h[i] > 0.35 * p.wind_hop));
                let s = if steep_ahead {
                    1.0
                } else {
                    let s = if reg[i] * mix[i].sand > 0.05 { 0.6 } else { 0.2 };
                    s + (1.0 - s) * 0.6 * cover[i]
                };
                if reg[i] <= 0.0 {
                    return (0.0, s);
                }
                let arid = (1.0 - runoff[i] / p.wind_runoff).clamp(0.0, 1.0);
                let bare = (1.0 - cover[i]) * (1.0 - cover[i]);
                ((p.wind_rate * force * arid * bare * dt).min(reg[i] * mix[i].sand), s)
            })
            .collect();
        // Moving sand per cell: volume (m) and volume × [colour, phosphorus].
        // Blown sand keeps its ground's colour and half its phosphorus (the
        // fines that carry most of it blow away).
        let mut fv = vec![0.0; n2];
        let mut fc = vec![[0.0f64; 4]; n2];
        let mut out = 0.0;
        // Downwind along the major axis: every donor of a line is on an
        // earlier line.
        let lines: Vec<usize> = if (x_major && wx >= 0.0) || (!x_major && wy >= 0.0) { (0..n).collect() } else { (0..n).rev().collect() };
        for &line in &lines {
            for k in 0..n {
                let i = if x_major { k * n + line } else { line * n + k };
                let (arrived, e) = (fv[i], lift[i]);
                let go = arrived * (1.0 - keep[i]) + e;
                if go <= 0.0 {
                    continue;
                }
                let pass = 1.0 - keep[i];
                let m = &mix[i];
                let sums = [0, 1, 2, 3].map(|c| fc[i][c] * pass + e * if c < 3 { m.col[c] } else { 0.5 * m.p });
                for &(o, w) in &land {
                    if w <= 0.0 {
                        continue;
                    }
                    match at(i, o) {
                        Some(t) => {
                            fv[t] += go * w;
                            for c in 0..4 {
                                fc[t][c] += sums[c] * w;
                            }
                        }
                        None => out += go * w,
                    }
                }
            }
        }
        let area = dx * dx;
        let mut lifted = 0.0;
        for (i, &e) in lift.iter().enumerate() {
            if e > 0.0 {
                self.mix[i].lose_sand(self.reg[i], e);
                self.reg[i] -= e;
                self.h[i] -= e;
                lifted += e;
            }
        }
        for i in 0..n2 {
            let a = fv[i] * keep[i];
            if a > 0.0 {
                let c = fc[i].map(|x| x / fv[i]);
                let m = RegMix { col: [c[0], c[1], c[2]], clay: 0.0, sand: 1.0, coarse: 0.0, salt: 0.0, p: c[3] };
                self.drop_on(i, a, &m);
            }
        }
        self.dry.lifted += lifted * area;
        self.dry.blown_out += out * area;
    }

    /// Salt (§2.7): water carries what weathering dissolved down the
    /// drainage, donors first. A lake (cells under the filled surface,
    /// draining to one exit) gathers all the water and salts that reach it
    /// and evaporates `lake_evap` a year over its wet area. A lake that
    /// can't fill to its brim is closed: it shrinks to the lowest cells that
    /// evaporate what flows in, and keeps all its salts there as crust (a
    /// playa). One that overflows keeps the evaporated share over its whole
    /// floor; one spilling into a big river, or smaller than a few cells,
    /// keeps none.
    /// Crust never rises above the lake's level; the rest flows on. Big rivers and wet climates carry nearly all of it
    /// out.
    fn evaporate(&mut self, stack: &[u32]) {
        let area = self.g.dx * self.g.dx;
        let n2 = self.h.len();
        let mut w: Vec<f64> = self.runoff.iter().map(|r| r * area).collect();
        for &(c, q) in &self.inflows {
            w[c] += q;
        }
        let mut sol = std::mem::take(&mut self.dissolved);
        self.dry.dissolved += sol.iter().sum::<f64>();
        // Lakes, receivers first: a lake cell draining to a lake cell is in
        // its lake; one draining out of it is its lake's exit.
        let depths: Vec<f64> = (0..n2).map(|i| (self.flow.filled[i] - self.h[i]).max(0.0)).collect();
        let depth = |i: usize| depths[i];
        let mut lake = vec![u32::MAX; n2];
        let mut exit_of: Vec<usize> = Vec::new();
        for &i in stack {
            let i = i as usize;
            if self.is_base[i] || depth(i) <= 1e-3 {
                continue;
            }
            let r = self.flow.rec[i] as usize;
            lake[i] = if r != i && lake[r] != u32::MAX {
                lake[r]
            } else {
                exit_of.push(i);
                (exit_of.len() - 1) as u32
            };
        }
        // Each lake's cells, in cell order.
        let nl = exit_of.len();
        let mut start = vec![0usize; nl + 1];
        for &l in &lake {
            if l != u32::MAX {
                start[l as usize + 1] += 1;
            }
        }
        for k in 0..nl {
            start[k + 1] += start[k];
        }
        let mut cells = vec![0usize; start[nl]];
        let mut fill = start.clone();
        for (i, &l) in lake.iter().enumerate() {
            if l != u32::MAX {
                cells[fill[l as usize]] = i;
                fill[l as usize] += 1;
            }
        }
        let evap = self.params.lake_evap * area;
        /// Fewest cells a lake needs to leave a crust.
        const MIN_PLAYA: usize = 4;
        for &i in stack.iter().rev() {
            let i = i as usize;
            let r = self.flow.rec[i] as usize;
            if lake[i] != u32::MAX && exit_of[lake[i] as usize] == i && sol[i] > 0.0 {
                let l = lake[i] as usize;
                let members = &mut cells[start[l]..start[l + 1]];
                let e = evap * members.len() as f64;
                // A closed lake shrinks until it evaporates what flows in:
                // it covers only its lowest cells.
                // A hollow spilling into a big river is flushed by its
                // floods; a small one drains into the ground and its salts
                // seep on.
                let flushed = (r != i && self.flow.q[r] > self.params.channel_q) || members.len() < MIN_PLAYA;
                let (kept, wet) = if flushed {
                    (0.0, members.len())
                } else if w[i] > e {
                    (e / w[i], members.len())
                } else {
                    (1.0, ((w[i] / evap).ceil() as usize).clamp(1, members.len()))
                };
                members.sort_unstable_by(|&a, &b| self.h[a].total_cmp(&self.h[b]).then(a.cmp(&b)));
                let salt = sol[i] * kept;
                let each = salt / (wet as f64 * area);
                let mut laid = 0.0;
                for &j in &members[..wet] {
                    let d = each.min(depth(j));
                    if d > 0.0 {
                        let salt_mix = RegMix::salt();
                        self.mix[j].blend(self.reg[j], &salt_mix, d);
                        self.reg[j] += d;
                        self.h[j] += d;
                        laid += d * area;
                    }
                }
                self.dry.salt += laid;
                sol[i] -= laid;
                w[i] = (w[i] - e).max(0.0);
            }
            if self.is_base[i] || r == i {
                self.dry.salt_out += sol[i];
                continue;
            }
            w[r] += w[i];
            sol[r] += sol[i];
        }
        sol.fill(0.0);
        self.dissolved = sol;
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
        if self.since_route >= p.reroute_every.max(1) - 1 {
            let mut runoff: Vec<f64> = self.runoff.iter().map(|r| r * area).collect();
            // Karst takes water underground at sinks and gives it back at
            // springs (C2).
            let karst = self.karst.as_mut().map(|k| k.routing(&self.g, &self.h, &self.is_base, &mut runoff, &self.outlets, &self.inflows, &self.flow.q));
            let (outlets, inflows) = karst.as_ref().map_or((&self.outlets[..], &self.inflows[..]), |(o, i)| (&o[..], &i[..]));
            route(&self.g, &self.h, outlets, &runoff, inflows, &mut self.flow);
            self.since_route = 0;
        } else {
            self.since_route += 1;
        }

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
        // Each cell's incision coefficient on its own, in parallel; only the
        // implicit update below must run in stack order.
        let f = &self.flow;
        let coef: Vec<f64> = (0..n2)
            .into_par_iter()
            .map(|i| p.k0 * self.erodibility(i, top[i]) * dt * f.q[i].powf_d(p.m) / f.dist[i])
            .collect();
        lap(&mut tm.regolith);

        // Incision, implicit, receivers first. What the rivers cut becomes
        // their load (`eroded`, m³, of kind `emix`).
        let stack = std::mem::take(&mut self.flow.stack);
        let transport = p.sediment && p.regolith;
        if transport {
            self.cut_reg.clear();
            self.cut_reg.resize(n2, 0.0);
            self.cut_rock.clear();
            self.cut_rock.resize(n2, 0.0);
        }
        for &i in &stack {
            let i = i as usize;
            let f = &self.flow;
            let r = f.rec[i] as usize;
            if r == i || f.filled[i] > self.h[i] + 1e-3 {
                continue;
            }
            let base = if f.filled[r] > self.h[r] + 1e-3 { f.filled[r] } else { self.h[r] };
            if self.h[i] <= base {
                continue;
            }
            let c = coef[i];
            let new = (self.h[i] + c * base) / (1.0 + c);
            let (a, b) = self.take(i, self.h[i] - new);
            if transport {
                (self.cut_reg[i], self.cut_rock[i]) = (a * area, b * area);
            }
        }
        lap(&mut tm.incise);
        if transport {
            self.transport(&stack, &top, dt);
        }
        lap(&mut tm.sediment);
        // Slope limits through the layers, low cells first. What fails
        // falls to the lowest neighbour as talus.
        for &i in &stack {
            let i = i as usize;
            if self.is_base[i] {
                continue;
            }
            let (mut lo, mut ld, mut jlo) = (f64::INFINITY, 1.0, i);
            for (j, d) in self.g.nbrs(i) {
                if self.h[j] < lo {
                    (lo, ld, jlo) = (self.h[j], d, j);
                }
            }
            if self.h[i] - lo > 0.3 * ld {
                let new = self.max_rise(i, lo, ld, self.h[i]);
                if new < self.h[i] {
                    let (a, b) = self.take(i, self.h[i] - new);
                    if p.regolith {
                        // At most half the drop, so the pile can't stand
                        // above the cell it fell from.
                        let m = self.shed_mix(i, a, b, top[i]);
                        let amount = (a + b).min(0.5 * (self.h[i] - self.h[jlo]).max(0.0));
                        self.drop_on(jlo, amount, &m);
                    }
                }
            }
        }
        self.flow.stack = stack;
        lap(&mut tm.slopes);

        // Cliff retreat and creep (explicit, from the same state). Creep
        // moves regolith first; where a cell gains, its regolith takes on
        // the mix its uphill neighbours supply.
        let (h, g, is_base, reg, mix, cover) = (&self.h, &self.g, &self.is_base, &self.reg, &self.mix, &self.cover);
        let supply = |j: usize| if reg[j] > 0.05 { mix[j] } else { RegMix::weathered(top[j]) };
        let moves: Vec<(f64, f64, usize, RegMix)> = (0..n2)
            .into_par_iter()
            .map(|i| {
                if is_base[i] {
                    return (0.0, 0.0, i, RegMix::default());
                }
                let pr = top[i].props();
                let (mut s, mut lo, mut jlo) = (0.0f64, h[i], i);
                let mut diff = 0.0;
                let mut inflow = RegMix::default();
                let mut inw = 0.0;
                for (j, d) in g.nbrs(i) {
                    s = s.max((h[i] - h[j]) / d);
                    if h[j] < lo {
                        (lo, jlo) = (h[j], j);
                    }
                    if d == g.dx {
                        let roots = 1.0 - 0.25 * p.root_hold * (cover[i] + cover[j]);
                        let q = 0.5 * (pr.d + top[j].props().d) * roots * (h[j] - h[i]);
                        diff += q;
                        if q > 0.0 && p.regolith {
                            inflow.blend(inw, &supply(j), q);
                            inw += q;
                        }
                    }
                }
                // A scree apron on a weak slope shields it from retreat.
                let armour = if p.regolith { 1.0 - 0.8 * mix[i].coarse * (1.0 - (-reg[i] / p.armour_h).exp_d()) } else { 1.0 };
                let retreat = (pr.retreat * armour * (s - p.cliff_s).max(0.0) * dt).min(0.5 * (h[i] - lo));
                (diff * dt / (g.dx * g.dx), retreat, jlo, inflow)
            })
            .collect();
        for (i, &(creep, retreat, jlo, ref inflow)) in moves.iter().enumerate() {
            if creep > 0.0 {
                if p.regolith {
                    self.mix[i].blend(self.reg[i], inflow, creep);
                    self.reg[i] += creep;
                }
                self.h[i] += creep;
            } else if creep < 0.0 {
                self.take(i, -creep);
            }
            if retreat > 0.0 {
                let (a, b) = self.take(i, retreat);
                if p.regolith && jlo != i {
                    let m = self.shed_mix(i, a, b, top[i]);
                    self.drop_on(jlo, a + b, &m);
                }
            }
        }
        lap(&mut tm.hillslope);
        self.since_dry = (self.since_dry.0 + 1, self.since_dry.1 + dt);
        if p.regolith && self.since_dry.0 >= p.dry_every.max(1) {
            let span = self.since_dry.1;
            self.since_dry = (0, 0.0);
            if p.salt {
                let stack = std::mem::take(&mut self.flow.stack);
                self.evaporate(&stack);
                self.flow.stack = stack;
            } else {
                self.dissolved.fill(0.0);
            }
            if p.wind {
                self.blow(span);
            }
        }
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
