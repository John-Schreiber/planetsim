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
//! - diffusion, faster on shales.

use std::f64::consts::PI;
use std::time::{Duration, Instant};

use rayon::prelude::*;

use super::geology::{Geology, Rock};
use super::grid::{Flow, Grid, route};
use crate::dmath::DetMath;
use crate::noise::Noise;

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
}

impl Default for PatchParams {
    fn default() -> Self {
        PatchParams { uplift: 2.5e-4, k0: 2.0e-6, m: 0.5, river_q: 1.5e10, runoff: 0.08, datum: 50.0, cliff_s: 0.25, reroute_every: 4 }
    }
}

/// Wall time spent in each phase of `Patch::step`, summed over steps.
#[derive(Clone, Copy, Debug, Default)]
pub struct PatchTimings {
    pub route: Duration,
    pub rock: Duration,
    pub incise: Duration,
    pub slopes: Duration,
    pub hillslope: Duration,
}

impl PatchTimings {
    /// Milliseconds per step for each phase.
    pub fn report(&self, steps: usize) -> String {
        let ms = |d: Duration| 1000.0 * d.as_secs_f64() / steps.max(1) as f64;
        format!(
            "route {:.2}  rock {:.2}  incise {:.2}  slopes {:.2}  hillslope {:.2}",
            ms(self.route),
            ms(self.rock),
            ms(self.incise),
            ms(self.slopes),
            ms(self.hillslope)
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
    /// Plant cover per cell, 0–1 (from the world; none on the test plateau).
    pub cover: Vec<f64>,
    /// Time simulated, yr.
    pub t: f64,
    pub flow: Flow,
    pub timings: PatchTimings,
    /// Steps since drainage was last routed.
    since_route: u32,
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
            t: 0.0,
            timings: PatchTimings::default(),
            since_route: u32::MAX,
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
        let mut outlets: Vec<usize> = (0..n * n).filter(|&i| h[i] <= 0.0).collect();
        let r = flow.receiver[c] as usize;
        // Where the river leaves, and the level it leaves at: the land it
        // flows on to (relative to sea level), never above the exit itself.
        // Pinning an inland exit at sea level would let the patch erode down
        // to the sea while the land around it stays high.
        let mut exit: Option<(usize, f64)> = None;
        if r != c {
            let o = edge_toward(mesh.pos[r]);
            outlets.push(o);
            exit = Some((o, world.elevation[r] - sea));
        }
        if outlets.is_empty() {
            // A closed basin: drain at the lowest edge cell.
            let edge = (0..n * n).filter(|&i| i % n == 0 || i % n == n - 1 || i / n == 0 || i / n == n - 1);
            outlets.push(edge.min_by(|&a, &b| h[a].total_cmp(&h[b])).expect("a grid has edges"));
        }
        outlets.sort_unstable();
        outlets.dedup();
        let geo = Geology::new(seed, l).with_setting(setting_at(world, c));
        let mut p = Patch::assemble(g, geo, params, h, outlets, inflows, uplift, runoff);
        p.cover = cover;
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

    /// Highest a cell may stand above a neighbour `d` away at `low`: the
    /// slope between needs Σ dz / Sc of horizontal room, layer by layer.
    fn max_rise(&self, i: usize, low: f64, d: f64, cur: f64) -> f64 {
        let (mut z, mut run) = (low, 0.0);
        const DZ: f64 = 5.0;
        while z < cur {
            let sc = self.rock_at(i, z + 0.5 * DZ).props().sc;
            if run + DZ / sc >= d {
                return z + (d - run) * sc;
            }
            run += DZ / sc;
            z += DZ;
        }
        cur
    }

    /// Advance by `dt` years.
    pub fn step(&mut self, dt: f64) {
        let n2 = self.h.len();
        let p = self.params.clone();
        self.t += dt;
        for i in 0..n2 {
            let u = self.uplift[i] * dt;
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
            let runoff: Vec<f64> = self.runoff.iter().map(|r| r * area).collect();
            route(&self.g, &self.h, &self.outlets, &runoff, &self.inflows, &mut self.flow);
            self.since_route = 0;
        } else {
            self.since_route += 1;
        }

        lap(&mut tm.route);
        // Rock at the surface of each cell.
        let top: Vec<Rock> = (0..n2).into_par_iter().map(|i| self.rock_at(i, self.h[i] - 1.0)).collect();
        lap(&mut tm.rock);

        // Incision, implicit, receivers first.
        let f = &self.flow;
        for &i in &f.stack {
            let i = i as usize;
            let r = f.rec[i] as usize;
            if r == i || f.filled[i] > self.h[i] + 1e-3 {
                continue;
            }
            let base = if f.filled[r] > self.h[r] + 1e-3 { f.filled[r] } else { self.h[r] };
            if self.h[i] <= base {
                continue;
            }
            let c = p.k0 * top[i].props().k * dt * f.q[i].powf_d(p.m) / f.dist[i];
            self.h[i] = (self.h[i] + c * base) / (1.0 + c);
        }

        lap(&mut tm.incise);
        // Slope limits through the layers, low cells first.
        let stack = std::mem::take(&mut self.flow.stack);
        for &i in &stack {
            let i = i as usize;
            if self.is_base[i] {
                continue;
            }
            let (mut lo, mut ld) = (f64::INFINITY, 1.0);
            for (j, d) in self.g.nbrs(i) {
                if self.h[j] < lo {
                    (lo, ld) = (self.h[j], d);
                }
            }
            if self.h[i] - lo > 0.3 * ld {
                self.h[i] = self.max_rise(i, lo, ld, self.h[i]);
            }
        }
        self.flow.stack = stack;
        lap(&mut tm.slopes);

        // Cliff retreat and diffusion (explicit, from the same state).
        let h = &self.h;
        let g = &self.g;
        let is_base = &self.is_base;
        let dh: Vec<f64> = (0..n2)
            .into_par_iter()
            .map(|i| {
                if is_base[i] {
                    return 0.0;
                }
                let pr = top[i].props();
                let (mut s, mut lo) = (0.0f64, h[i]);
                let mut diff = 0.0;
                for (j, d) in g.nbrs(i) {
                    s = s.max((h[i] - h[j]) / d);
                    lo = lo.min(h[j]);
                    if d == g.dx {
                        diff += 0.5 * (pr.d + top[j].props().d) * (h[j] - h[i]);
                    }
                }
                let retreat = (pr.retreat * (s - p.cliff_s).max(0.0) * dt).min(0.5 * (h[i] - lo));
                diff * dt / (g.dx * g.dx) - retreat
            })
            .collect();
        for (h, d) in self.h.iter_mut().zip(dh) {
            *h += d;
        }
        lap(&mut tm.hillslope);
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
