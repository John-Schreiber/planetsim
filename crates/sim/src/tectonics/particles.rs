//! Tectonics on crust particles: scatter, slabs, motion, the gather onto
//! the crust grid and the boundary solve (port plan §4.2–4.7).
//!
//! The crust grid is the world's leaf space. In 0c the tree is uniform and
//! never refines, so plate decisions can't depend on surface state through
//! the grid (§4.3); a separate fixed level (`interior.crust_level`) comes
//! with 0d's refinement.

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use sim_core::units::{M, Myr};
use sim_space::Space;
use sim_space::particles::{Attr, CrustType, NewParticle, Particles, State, orthonormalise, to_rest};

use crate::dmath::DetMath;
use crate::geom::{Mat3, V3, add, dot, length, mat3_apply, mat3_mul, normalize, scale, sub};

use super::motion::rotation;
use super::{Boundary, TectonicParams, Tectonics};

/// Particle attribute names, in declaration order (one list: `declare`
/// and `handles` both read it).
const ATTRS: [&str; 6] = ["thickness_m", "tectonic_m", "surface_load_m", "age_myr", "slab_travel_m", "slab_time_myr"];

/// Rotations are re-orthonormalised every this many ticks (port plan §4.2).
const ORTHONORMALISE_EVERY: u64 = 64;

/// Node spacing the boundary coefficients were tuned at (the baseline
/// fixture's icosphere level 6, ~110 km), km. A convergent boundary is one
/// node wide on any grid, so rates applied there (`andean_uplift`,
/// `subduction_erosion`, ...) are scaled by `REFERENCE_NODE_KM / spacing`:
/// the volume per unit of trench length, and so the belts and the margin
/// retreat, stay the same at any leaf level.
pub(super) const REFERENCE_NODE_KM: f64 = 110.0;

/// Handles of the particle attributes.
#[derive(Clone, Copy)]
pub(super) struct Handles {
    pub thickness: Attr<M>,
    pub tectonic: Attr<M>,
    pub load: Attr<M>,
    pub age: Attr<Myr>,
    pub slab_m: Attr<M>,
    pub slab_myr: Attr<Myr>,
}

/// A particle store with the tectonic attributes declared.
pub(super) fn new_store() -> Particles {
    // Rock columns stay empty in 0c's step 5 (basement and sediment layers
    // come with the materials table); the capacity is the smallest legal one.
    let mut p = Particles::new(2, 1);
    p.declare::<M>(ATTRS[0], 0.0);
    p.declare::<M>(ATTRS[1], 0.0);
    p.declare::<M>(ATTRS[2], 0.0);
    p.declare::<Myr>(ATTRS[3], 0.0);
    p.declare::<M>(ATTRS[4], 0.0);
    p.declare::<Myr>(ATTRS[5], 0.0);
    p
}

/// Attribute values for a new particle, in `ATTRS` order.
fn attrs(thickness: f64, tectonic: f64, age: f64) -> Vec<f64> {
    vec![thickness, tectonic, 0.0, age, 0.0, 0.0]
}

/// Leaf values as the last gather left them.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Gathered {
    pub thickness: Vec<f64>,
    pub tectonic: Vec<f64>,
    pub load: Vec<f64>,
    pub continental: Vec<bool>,
}

/// Per leaf, the particles that made it and their gather coefficients
/// (`w·area / Σ w·area` over the winner's particles): CSR.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Weights {
    off: Vec<u32>,
    idx: Vec<u32>,
    coef: Vec<f64>,
}

impl Weights {
    /// Leaf `i` made by particle `i` alone (a fresh planet).
    pub fn identity(n: usize) -> Self {
        Weights { off: (0..=n as u32).collect(), idx: (0..n as u32).collect(), coef: vec![1.0; n] }
    }

    fn of(&self, i: usize) -> (&[u32], &[f64]) {
        let (a, b) = (self.off[i] as usize, self.off[i + 1] as usize);
        (&self.idx[a..b], &self.coef[a..b])
    }
}

/// Crust-grid neighbourhoods (edge and corner neighbours), CSR, and the
/// mean node spacing. Rebuilt after a load.
#[derive(Clone, Default)]
pub(super) struct Hood {
    off: Vec<u32>,
    idx: Vec<u32>,
    spacing_km: f64,
}

impl Hood {
    fn of(&self, i: usize) -> &[u32] {
        &self.idx[self.off[i] as usize..self.off[i + 1] as usize]
    }
}

/// Wendland C2 kernel on `q = d / h`; its integral over the plane is
/// `π h² / 7`.
fn wendland(q: f64) -> f64 {
    if q >= 1.0 {
        return 0.0;
    }
    let a = 1.0 - q;
    a * a * a * a * (4.0 * q + 1.0)
}

/// Crust as the boundary solve compares it.
#[derive(Clone, Copy, Debug)]
struct Buoy {
    continental: bool,
    age: f64,
}

/// More buoyant crust wins: continental first, then younger.
fn more_buoyant(a: Buoy, b: Buoy) -> bool {
    (a.continental, -a.age) > (b.continental, -b.age)
}

/// One plate's particles near a node, summed with their weights.
#[derive(Clone, Copy)]
struct PlateSum {
    plate: u16,
    /// Particles in reach.
    count: u32,
    wa: f64,
    cont: f64,
    age: f64,
    thickness: f64,
    tectonic: f64,
    load: f64,
    centre: V3,
}

impl PlateSum {
    fn mean(&self, v: f64) -> f64 {
        v / self.wa
    }

    fn buoy(&self) -> Buoy {
        Buoy { continental: self.cont >= 0.5 * self.wa, age: self.age / self.wa }
    }
}

/// Most plates kept per node; a fifth in reach (vanishingly rare) is left
/// out, deterministically (the first four met, in bin order).
const MAX_PLATES_PER_NODE: usize = 4;

/// Per-plate sums of one node, inline (no allocation per node).
#[derive(Clone, Copy)]
struct Sums {
    a: [PlateSum; MAX_PLATES_PER_NODE],
    len: usize,
}

impl std::ops::Deref for Sums {
    type Target = [PlateSum];
    fn deref(&self) -> &[PlateSum] {
        &self.a[..self.len]
    }
}

impl std::ops::DerefMut for Sums {
    fn deref_mut(&mut self) -> &mut [PlateSum] {
        &mut self.a[..self.len]
    }
}

/// What the gather found at one node.
struct Node {
    sums: Sums,
    /// Σ w·area over all plates, as a share of a full node.
    total: f64,
    /// Index into `sums` of the winning plate.
    winner: Option<usize>,
    /// The nearest particle in reach, `(distance, plate, particle)`.
    nearest: Option<(f64, u16, u32)>,
}

/// What a gap node becomes.
#[derive(Clone, Copy, PartialEq)]
enum Gap {
    /// Plates pull apart here: new crust.
    Ridge,
    /// A thin spot of the particle cover where no plates pull apart: shown
    /// through the strongest plate in reach (index into the node's sums),
    /// no new crust.
    Hole(u16),
}

/// The boundary solve's verdict on one node.
struct Verdict {
    kind: Boundary,
    conv: f64,
    /// The crust across the boundary (subduction erosion's slab age).
    across_age: f64,
    gap: Option<Gap>,
    /// Particles of other plates binned here that converge on the winner
    /// and are less buoyant: they go under (or are consumed).
    losers: Vec<u32>,
}

impl Tectonics {
    pub(super) fn handles(&self) -> Handles {
        handles_of(&self.particles)
    }

    /// Build the crust-grid neighbourhoods if missing (a fresh load).
    pub(super) fn ensure_hood(&mut self, space: &Space, radius_m: f64) {
        let n = space.len();
        if self.hood.off.len() == n + 1 {
            return;
        }
        let lists: Vec<Vec<u32>> = (0..n).into_par_iter().map(|i| space.touching(i)).collect();
        let mut off = Vec::with_capacity(n + 1);
        off.push(0u32);
        let mut idx = Vec::new();
        for l in &lists {
            idx.extend_from_slice(l);
            off.push(idx.len() as u32);
        }
        self.hood = Hood { off, idx, spacing_km: crate::grid::mean_spacing(space) * radius_m / 1000.0 };
    }

    /// Rotations of every plate now.
    fn rotations(&self) -> Vec<Mat3> {
        self.plates.iter().map(|pl| pl.rotation).collect()
    }

    /// Scatter what changed in the leaves since the last gather (thickness,
    /// tectonic thickness, surface load; continental flips) onto the
    /// particles that made them. Volume-conserving: a leaf change `Δ` moves
    /// `Δ · area_leaf` of crust onto its particles in proportion to their
    /// gather coefficients (port plan §4.4).
    pub(super) fn scatter(&mut self, space: &Space, surface_load: &[f64]) {
        let n = space.len();
        let np = self.particles.len();
        if self.weights.off.len() != n + 1 {
            return;
        }
        let h = self.handles();
        let (mut d_th, mut d_tec, mut d_load) = (vec![0.0; np], vec![0.0; np], vec![0.0; np]);
        let mut flips: Vec<(u32, usize)> = Vec::new();
        {
            let g = &self.gathered;
            let areas = self.particles.areas();
            for (i, &load) in surface_load.iter().enumerate().take(n) {
                let (idx, coef) = self.weights.of(i);
                if idx.is_empty() {
                    continue;
                }
                if self.continental[i] != g.continental[i] {
                    // A flip (arc emergence, a margin eroded away, the
                    // player's hand): the leaf's main particles take its crust.
                    let top = coef.iter().cloned().fold(0.0, f64::max);
                    for (&k, &c) in idx.iter().zip(coef) {
                        if c >= 0.5 * top {
                            flips.push((k, i));
                        }
                    }
                    continue;
                }
                let (a, b, c) =
                    (self.thickness_m[i] - g.thickness[i], self.tectonic_m[i] - g.tectonic[i], load - g.load[i]);
                if a == 0.0 && b == 0.0 && c == 0.0 {
                    continue;
                }
                let ai = space.area(i);
                for (&k, &cf) in idx.iter().zip(coef) {
                    let f = ai * cf / areas[k as usize];
                    d_th[k as usize] += a * f;
                    d_tec[k as usize] += b * f;
                    d_load[k as usize] += c * f;
                }
            }
        }
        let p = &mut self.particles;
        for (k, d) in d_th.iter().enumerate() {
            if *d != 0.0 {
                let v = p.attr_mut(h.thickness);
                v[k] = (v[k] + d).max(0.0);
            }
        }
        for (k, d) in d_tec.iter().enumerate() {
            if *d != 0.0 {
                let v = p.attr_mut(h.tectonic);
                v[k] = (v[k] + d).max(0.0);
            }
        }
        for (k, d) in d_load.iter().enumerate() {
            if *d != 0.0 {
                p.attr_mut(h.load)[k] += d;
            }
        }
        for (k, i) in flips {
            let k = k as usize;
            let crust = if self.continental[i] { CrustType::Continental } else { CrustType::Oceanic };
            p.set_crust(k, crust);
            p.attr_mut(h.thickness)[k] = self.thickness_m[i];
            p.attr_mut(h.tectonic)[k] = self.tectonic_m[i];
            p.attr_mut(h.age)[k] = self.age_myr[i];
        }
        // Scattered: the leaves and the particles agree again.
        let g = &mut self.gathered;
        g.thickness.copy_from_slice(&self.thickness_m);
        g.tectonic.copy_from_slice(&self.tectonic_m);
        g.load.copy_from_slice(surface_load);
        g.continental.copy_from_slice(&self.continental);
    }

    /// Subducting slabs ride on beneath the overriding plate and are removed
    /// after `slab_reach_km` or `slab_time_myr`; at removal, part of their
    /// crust rises as arc magma into the leaf above (port plan §4.6).
    pub(super) fn ride_slabs(&mut self, space: &Space, p: &TectonicParams, radius_m: f64, dt_yr: f64) {
        let h = self.handles();
        let rot = self.rotations();
        for k in 0..self.particles.len() {
            if !matches!(self.particles.state(k), State::Subducting { .. }) {
                continue;
            }
            let plate = self.particles.plates()[k];
            let pos = mat3_apply(&rot[plate as usize], self.particles.rest()[k]);
            let speed = length(self.plates[plate as usize].velocity(pos, radius_m));
            let travel = self.particles.attr(h.slab_m)[k] + speed * dt_yr;
            let time = self.particles.attr(h.slab_myr)[k] + dt_yr / 1e6;
            self.particles.attr_mut(h.slab_m)[k] = travel;
            self.particles.attr_mut(h.slab_myr)[k] = time;
            if travel >= p.slab_reach_km * 1000.0 || time >= p.slab_time_myr {
                let i = space.locate(pos);
                if self.plate[i] != plate {
                    let vol = p.arc_magma_fraction * self.particles.attr(h.tectonic)[k] * self.particles.areas()[k];
                    self.pending_m[i] += vol / space.area(i);
                }
                self.particles.set_state(k, State::Dead);
            }
        }
    }

    /// Turn every plate by its angular velocity over `dt_yr` and age the
    /// crust.
    pub(super) fn advance(&mut self, dt_yr: f64) {
        let renorm = self.ticks.is_multiple_of(ORTHONORMALISE_EVERY);
        for pl in &mut self.plates {
            let w = length(pl.omega);
            if w > 0.0 {
                pl.rotation = mat3_mul(&rotation(scale(pl.omega, 1.0 / w), w * dt_yr), &pl.rotation);
            }
            if renorm {
                pl.rotation = orthonormalise(&pl.rotation);
            }
        }
        let h = self.handles();
        let dt_myr = dt_yr / 1e6;
        for a in self.particles.attr_mut(h.age) {
            *a += dt_myr;
        }
    }

    /// What one node's neighbourhood holds, per plate.
    #[allow(clippy::too_many_arguments)]
    fn node(
        &self,
        space: &Space,
        p: &TectonicParams,
        bins: &sim_space::particles::Bins,
        pos: &[V3],
        h: &Handles,
        i: usize,
    ) -> Node {
        let parts = &self.particles;
        let x = space.sample_pos(i);
        let a_i = space.area(i);
        let reach = p.bin_radius * a_i.sqrt();
        let full = std::f64::consts::PI * reach * reach / 7.0;
        let (th, tec, ld, age) = (parts.attr(h.thickness), parts.attr(h.tectonic), parts.attr(h.load), parts.attr(h.age));
        let areas = parts.areas();
        let empty = PlateSum { plate: 0, count: 0, wa: 0.0, cont: 0.0, age: 0.0, thickness: 0.0, tectonic: 0.0, load: 0.0, centre: [0.0; 3] };
        let mut sums = Sums { a: [empty; MAX_PLATES_PER_NODE], len: 0 };
        let mut nearest: Option<(f64, u16, u32)> = None;
        let mut visit = |list: &[u32]| {
            for &k in list {
                let ku = k as usize;
                let d = length(sub(x, pos[ku]));
                let plate = parts.plates()[ku];
                let cand = (d, plate, k);
                if nearest.is_none_or(|n| (cand.0, cand.1, cand.2) < (n.0, n.1, n.2)) {
                    nearest = Some(cand);
                }
                let w = wendland(d / reach);
                if w <= 0.0 {
                    continue;
                }
                let wa = w * areas[ku];
                let slot = match sums.iter().position(|s| s.plate == plate) {
                    Some(k) => k,
                    None if sums.len < MAX_PLATES_PER_NODE => {
                        sums.a[sums.len] = PlateSum { plate, ..empty };
                        sums.len += 1;
                        sums.len - 1
                    }
                    None => continue,
                };
                let s = &mut sums.a[slot];
                s.count += 1;
                s.wa += wa;
                if parts.crust(ku) == CrustType::Continental {
                    s.cont += wa;
                }
                s.age += wa * age[ku];
                s.thickness += wa * th[ku];
                s.tectonic += wa * tec[ku];
                s.load += wa * ld[ku];
                s.centre = add(s.centre, scale(pos[ku], wa));
            }
        };
        visit(bins.of(i));
        for &j in self.hood.of(i) {
            visit(bins.of(j as usize));
        }
        sums.sort_by_key(|s| s.plate);
        let total = sums.iter().map(|s| s.wa).sum::<f64>() / full;
        let winner = if total < p.cover_min {
            None
        } else {
            let covering =
                (0..sums.len()).filter(|&k| sums[k].wa / full >= p.cover_min).reduce(|a, b| {
                    if more_buoyant(sums[b].buoy(), sums[a].buoy()) { b } else { a }
                });
            // Together they cover it, none alone: the largest share.
            covering.or_else(|| (0..sums.len()).reduce(|a, b| if sums[b].wa > sums[a].wa { b } else { a }))
        };
        Node { sums, total, winner, nearest }
    }

    /// The particles of `plate` in reach of node `i` with their `w·area`,
    /// in the order the gather met them.
    #[allow(clippy::too_many_arguments)]
    fn contributors<'a>(
        &'a self,
        space: &Space,
        p: &TectonicParams,
        bins: &'a sim_space::particles::Bins,
        pos: &'a [V3],
        i: usize,
        plate: u16,
    ) -> impl Iterator<Item = (u32, f64)> + 'a {
        let x = space.sample_pos(i);
        let reach = p.bin_radius * space.area(i).sqrt();
        let parts = &self.particles;
        std::iter::once(i as u32)
            .chain(self.hood.of(i).iter().copied())
            .flat_map(move |j| bins.of(j as usize).iter().copied())
            .filter_map(move |k| {
                let ku = k as usize;
                if parts.plates()[ku] != plate {
                    return None;
                }
                let w = wendland(length(sub(x, pos[ku])) / reach);
                (w > 0.0).then(|| (k, w * parts.areas()[ku]))
            })
    }

    /// Bin the surface particles, gather them onto the crust grid, and
    /// resolve the boundaries: new leaf values, gaps filled, losers sent
    /// under or consumed, margins eroded. `elevation` follows the change of
    /// each column; `surface_load` is the gathered load.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn gather(
        &mut self,
        space: &Space,
        p: &TectonicParams,
        sea: f64,
        radius_m: f64,
        dt_yr: f64,
        elevation: &mut [f64],
        surface_load: &mut [f64],
    ) {
        let n = space.len();
        let mut clock = std::time::Instant::now();
        let mut lap = |t: &mut Self, k: usize| {
            let now = std::time::Instant::now();
            t.tick_seconds[k] += (now - clock).as_secs_f64();
            clock = now;
        };
        // Dead slots are skipped by the binning; drop them once they are a
        // twentieth of the store.
        if (self.particles.len() - self.particles.alive_count()) * 20 > self.particles.len() {
            self.particles.compact();
        }
        lap(self, 6);
        let rot = self.rotations();
        let pos = self.particles.world_positions(&rot);
        let bins = self.particles.bin(space, &pos, |s| s == State::Surface);
        let h = self.handles();
        lap(self, 7);

        // 1. Per node: what is in reach, and who wins.
        let nodes: Vec<Node> = (0..n).into_par_iter().map(|i| self.node(space, p, &bins, &pos, &h, i)).collect();
        lap(self, 8);
        let win: Vec<Option<(u16, Buoy)>> =
            nodes.iter().map(|nd| nd.winner.map(|w| (nd.sums[w].plate, nd.sums[w].buoy()))).collect();

        // 2. Per node: boundary kind, gaps and losers.
        let verdicts: Vec<Verdict> = (0..n)
            .into_par_iter()
            .map(|i| {
                let nd = &nodes[i];
                let x = space.sample_pos(i);
                let Some((a, ba)) = win[i] else {
                    // A gap. It is a ridge only where plates pull apart
                    // here (those in reach and those winning the edge
                    // neighbours, each at its centroid or the neighbour's
                    // sample); otherwise the kernel saw a thin spot of an
                    // irregular particle lattice, and the node is shown
                    // through its strongest plate.
                    let mut reps: Vec<(u16, V3)> = nd.sums.iter().map(|s| (s.plate, normalize(s.centre))).collect();
                    for nb in space.neighbours(i) {
                        if let Some((b, _)) = win[nb.leaf as usize]
                            && !reps.iter().any(|r| r.0 == b)
                        {
                            reps.push((b, space.sample_pos(nb.leaf as usize)));
                        }
                    }
                    let mut ridge = nd.sums.is_empty();
                    for (u, &(pa, ca)) in reps.iter().enumerate() {
                        for &(pb, cb) in &reps[u + 1..] {
                            let dv = sub(self.plates[pb as usize].velocity(x, radius_m), self.plates[pa as usize].velocity(x, radius_m));
                            if dot(dv, sub(cb, ca)) > 0.0 {
                                ridge = true;
                            }
                        }
                    }
                    let gap = if ridge {
                        Gap::Ridge
                    } else {
                        let strongest = nd.sums.iter().enumerate().reduce(|a, b| if b.1.wa > a.1.wa { b } else { a });
                        Gap::Hole(strongest.map_or(0, |(k, _)| k as u16))
                    };
                    let kind = if gap == Gap::Ridge { Boundary::Spreading } else { Boundary::Interior };
                    return Verdict { kind, conv: 0.0, across_age: 0.0, gap: Some(gap), losers: Vec::new() };
                };
                let va = self.plates[a as usize].velocity(x, radius_m);
                // Across an edge to a node won by another plate: converging
                // (the more buoyant side overrides and rises) or diverging.
                let (mut best, mut diverging) = (None::<(f64, f64, Buoy)>, false);
                for nb in space.neighbours(i) {
                    let j = nb.leaf as usize;
                    let Some((b, bb)) = win[j] else { continue };
                    if b == a {
                        continue;
                    }
                    let dv = sub(va, self.plates[b as usize].velocity(x, radius_m));
                    let closing = dot(dv, sub(space.sample_pos(j), x));
                    if closing > 0.0 {
                        if best.is_none_or(|(c, _, _)| closing > c) {
                            best = Some((closing, length(dv), bb));
                        }
                    } else {
                        diverging = true;
                    }
                }
                let (kind, conv, across_age) = match best {
                    Some((_, conv, bb)) if more_buoyant(ba, bb) => {
                        let kind = match (ba.continental, bb.continental) {
                            (true, true) => Boundary::Collision,
                            (true, false) => Boundary::Subduction,
                            _ => Boundary::IslandArc,
                        };
                        (kind, conv, bb.age)
                    }
                    Some(_) => (Boundary::Interior, 0.0, 0.0),
                    None if diverging => (Boundary::Spreading, 0.0, 0.0),
                    None => (Boundary::Interior, 0.0, 0.0),
                };
                // Particles of other plates binned here, converging on the
                // winner and less buoyant than it, go under.
                let ws = &nd.sums[nd.winner.unwrap()];
                let centre = normalize(ws.centre);
                let mut losers = Vec::new();
                for &k in bins.of(i) {
                    let ku = k as usize;
                    let b = self.particles.plates()[ku];
                    if b == a {
                        continue;
                    }
                    let pb = Buoy {
                        continental: self.particles.crust(ku) == CrustType::Continental,
                        age: self.particles.attr(h.age)[ku],
                    };
                    if more_buoyant(pb, ba) {
                        continue;
                    }
                    let dv = sub(self.plates[b as usize].velocity(pos[ku], radius_m), self.plates[a as usize].velocity(pos[ku], radius_m));
                    let to = sub(centre, pos[ku]);
                    let to = if length(to) < 1e-12 { sub(x, pos[ku]) } else { to };
                    if dot(dv, to) > 0.0 {
                        losers.push(k);
                    }
                }
                Verdict { kind, conv, across_age, gap: None, losers }
            })
            .collect();

        lap(self, 9);
        // The plate each node shows (a hole is read through its plate's
        // thin cover: under rigid motion a plate's interior can't open, so a
        // low weight there is the kernel sampling an irregular particle
        // lattice, not a gap), and its particles with their weights.
        let shown: Vec<Option<usize>> = (0..n)
            .map(|i| match (nodes[i].winner, verdicts[i].gap) {
                (Some(w), _) => Some(w),
                (None, Some(Gap::Hole(k))) => Some(k as usize),
                _ => None,
            })
            .collect();
        let counts: Vec<u32> = (0..n).map(|i| shown[i].map_or(0, |w| nodes[i].sums[w].count)).collect();
        // Filled by blocks of nodes in parallel, each into its own range.
        let mut flat: Vec<(u32, f64)> = vec![(0, 0.0); counts.iter().map(|&c| c as usize).sum()];
        {
            const BLOCK: usize = 2048;
            let mut rest: &mut [(u32, f64)] = &mut flat;
            let mut parts = Vec::with_capacity(n / BLOCK + 1);
            for b in (0..n).step_by(BLOCK) {
                let len: usize = counts[b..(b + BLOCK).min(n)].iter().map(|&c| c as usize).sum();
                let (head, tail) = rest.split_at_mut(len);
                parts.push((b, head));
                rest = tail;
            }
            let (me, bins, pos, nodes): (&Self, _, _, _) = (&*self, &bins, &pos[..], &nodes);
            parts.into_par_iter().for_each(|(b, out)| {
                let mut at = 0;
                for i in b..(b + BLOCK).min(n) {
                    if let Some(w) = shown[i] {
                        for c in me.contributors(space, p, bins, pos, i, nodes[i].sums[w].plate) {
                            out[at] = c;
                            at += 1;
                        }
                    }
                }
                debug_assert_eq!(at, out.len());
            });
        }
        let before: Vec<f64> = (0..n)
            .into_par_iter()
            .map(|i| column_height(p, sea, self.thickness_m[i], surface_load[i], self.continental[i], self.age_myr[i]))
            .collect();

        // 3. Apply, in node order.
        let mut off = Vec::with_capacity(n + 1);
        off.push(0u32);
        let (mut idx, mut coef) = (Vec::with_capacity(flat.len() + n / 8), Vec::with_capacity(flat.len() + n / 8));
        let mut at = 0usize;
        for i in 0..n {
            let nd = &nodes[i];
            let v = &verdicts[i];
            self.boundary[i] = v.kind;
            self.convergence_m_yr[i] = v.conv;
            if nd.winner.is_none() && shown[i].is_some() {
                self.holes_filled += 1;
            }
            let shown = shown[i];
            let mine = &flat[at..at + counts[i] as usize];
            at += counts[i] as usize;
            match (shown, v.gap) {
                (Some(w), _) => {
                    let s = &nd.sums[w];
                    self.plate[i] = s.plate;
                    self.continental[i] = s.cont >= 0.5 * s.wa;
                    self.age_myr[i] = s.mean(s.age);
                    self.thickness_m[i] = s.mean(s.thickness);
                    self.tectonic_m[i] = s.mean(s.tectonic);
                    surface_load[i] = s.mean(s.load);
                    let sum: f64 = mine.iter().map(|c| c.1).sum();
                    for &(k, wa) in mine {
                        idx.push(k);
                        coef.push(wa / sum);
                    }
                }
                (None, Some(gap)) => {
                    let x = space.sample_pos(i);
                    let area = space.area(i) * (1.0 - nd.total).clamp(0.0, 1.0);
                    let (plate, crust, th, tec, age, load) = match gap {
                        Gap::Hole(_) => unreachable!("holes are shown through their plate"),
                        Gap::Ridge => {
                            let plate = match nd.nearest {
                                Some((_, pl, _)) => pl,
                                None => self.nearest_plate(space, &bins, &pos, i),
                            };
                            // The flanks: the crust in reach (all plates),
                            // or the leaf's last crust if none is.
                            let (wa, cont, th, tec) = nd.sums.iter().fold((0.0, 0.0, 0.0, 0.0), |a, s| {
                                (a.0 + s.wa, a.1 + s.cont, a.2 + s.thickness, a.3 + s.tectonic)
                            });
                            let (flank_cont, flank_th, flank_tec) = if wa > 0.0 {
                                (cont >= 0.5 * wa, th / wa, tec / wa)
                            } else {
                                (self.continental[i], self.thickness_m[i], self.tectonic_m[i])
                            };
                            let stretched = flank_tec * p.rift_thinning;
                            if flank_cont && stretched >= p.min_continental_thickness_m {
                                // A continental rift: the flanks' crust,
                                // stretched (a passive margin), not yet ocean.
                                (plate, true, flank_th * p.rift_thinning, stretched, 0.0, 0.0)
                            } else {
                                if self.continental[i] {
                                    self.crust_lost_gap += 1;
                                }
                                self.spread_acc_sr += area;
                                (plate, false, p.oceanic_thickness_m, p.oceanic_thickness_m, 0.0, 0.0)
                            }
                        }
                    };
                    self.inserted += 1;
                    let k = self.particles.insert(NewParticle {
                        plate,
                        rest: to_rest(&rot[plate as usize], x),
                        area,
                        crust: if crust { CrustType::Continental } else { CrustType::Oceanic },
                        attrs: attrs(th, tec, age),
                        column: Vec::new(),
                    });
                    debug_assert_eq!(self.particles.ids().last(), Some(&k));
                    let k = self.particles.len() - 1;
                    self.particles.attr_mut(h.load)[k] = load;
                    self.plate[i] = plate;
                    self.continental[i] = crust;
                    self.age_myr[i] = age;
                    self.thickness_m[i] = th;
                    self.tectonic_m[i] = tec;
                    surface_load[i] = load;
                    idx.push(k as u32);
                    coef.push(1.0);
                }
                (None, None) => unreachable!("a node without a winner is a gap"),
            }
            off.push(idx.len() as u32);
        }
        self.weights = Weights { off, idx, coef };
        self.gathered = Gathered {
            thickness: self.thickness_m.clone(),
            tectonic: self.tectonic_m.clone(),
            load: surface_load.to_vec(),
            continental: self.continental.clone(),
        };

        // Losers: ocean floor goes under and rides on; continent is consumed
        // and its crust thickens the winner (continental volume conserved).
        for (i, v) in verdicts.iter().enumerate() {
            let a = self.plate[i] as usize;
            for &k in &v.losers {
                let k = k as usize;
                if self.particles.state(k) != State::Surface {
                    continue;
                }
                let b = self.particles.plates()[k] as usize;
                let area = self.particles.areas()[k];
                if self.particles.crust(k) == CrustType::Continental {
                    let vol = p.collision_thickening * self.particles.attr(h.tectonic)[k] * area;
                    self.pending_m[i] += vol / space.area(i);
                    self.particles.set_state(k, State::Dead);
                    self.crust_lost_collision += 1;
                    self.plates[a].colliding += 1;
                    self.plates[b].colliding += 1;
                } else {
                    self.particles.set_state(k, State::Subducting { since: self.ticks });
                    self.particles.attr_mut(h.slab_m)[k] = 0.0;
                    self.particles.attr_mut(h.slab_myr)[k] = 0.0;
                    self.subducted_acc_sr += area;
                    self.plates[b].subducting += 1;
                }
            }
        }

        // Subduction erosion: ocean floor diving under a continent scrapes
        // its margin. A change of the leaves, scattered next tick.
        if p.subduction_erosion > 0.0 {
            let width = REFERENCE_NODE_KM / self.hood.spacing_km;
            for (i, v) in verdicts.iter().enumerate() {
                if v.kind != Boundary::Subduction {
                    continue;
                }
                let cut = p.subduction_erosion * v.conv * dt_yr * width;
                self.tectonic_m[i] = (self.tectonic_m[i] - cut).max(0.0);
                self.thickness_m[i] = (self.thickness_m[i] - cut).max(0.0);
                if self.tectonic_m[i] < p.min_continental_thickness_m {
                    // The margin is gone: the slab's own floor is here.
                    self.continental[i] = false;
                    self.age_myr[i] = v.across_age;
                    self.tectonic_m[i] = p.oceanic_thickness_m;
                    self.thickness_m[i] = p.oceanic_thickness_m;
                    self.crust_lost_erosion += 1;
                }
            }
        }

        lap(self, 10);
        // The surface follows each column's change of buoyancy (isostasy
        // relaxes the rest on the next step).
        elevation.par_iter_mut().enumerate().for_each(|(i, e)| {
            let after = column_height(p, sea, self.thickness_m[i], surface_load[i], self.continental[i], self.age_myr[i]);
            *e += after - before[i];
        });
    }

    /// The plate of the nearest surface particle within two hops of node
    /// `i` (ties: lower plate, then lower particle); the node's old plate if
    /// none.
    fn nearest_plate(&self, space: &Space, bins: &sim_space::particles::Bins, pos: &[V3], i: usize) -> u16 {
        let x = space.sample_pos(i);
        let mut best: Option<(f64, u16, u32)> = None;
        for (j, _) in space.rings(i, 2) {
            for &k in bins.of(j) {
                let cand = (length(sub(x, pos[k as usize])), self.particles.plates()[k as usize], k);
                if best.is_none_or(|b| cand < b) {
                    best = Some(cand);
                }
            }
        }
        best.map_or(self.plate[i], |b| b.1)
    }

    /// Uplift from the boundaries: convergence times the setting's gain,
    /// plus crust waiting to be accreted, spread into belts of
    /// `orogen_width_km`; then the plumes' volcanism.
    pub(super) fn boundary_uplift(&mut self, space: &Space, p: &TectonicParams, dt_yr: f64, uplift: &mut Vec<f64>) {
        let n = space.len();
        let release = 1.0 - (-dt_yr / (p.accretion_myr * 1e6).max(1.0)).exp_d();
        let width = REFERENCE_NODE_KM / self.hood.spacing_km;
        let mut raw = vec![0.0; n];
        for (i, out) in raw.iter_mut().enumerate() {
            let gain = match self.boundary[i] {
                Boundary::Collision => p.collision_uplift,
                Boundary::Subduction => p.andean_uplift,
                Boundary::IslandArc => p.island_arc_uplift,
                _ => 0.0,
            };
            let r = self.pending_m[i] * release;
            self.pending_m[i] -= r;
            *out = self.convergence_m_yr[i] * gain * width + r / dt_yr;
        }
        space.smooth(&mut raw, belt_passes(p.orogen_width_km, self.hood.spacing_km));
        uplift.clear();
        uplift.extend(raw.iter().zip(&self.volcanic_m_yr).map(|(r, v)| r + v));
        self.tectonic_uplift = raw;
    }

    /// Uplifted arcs that rise near sea level become continental; judged on
    /// tectonic crust against the fixed datum, so hotspot islands stay
    /// oceanic and the surface can't decide it.
    pub(super) fn emergence(&mut self, p: &TectonicParams) {
        for i in 0..self.continental.len() {
            if !self.continental[i]
                && self.tectonic_uplift[i] > 1e-6
                && self.tectonic_elevation(p, i) > self.datum_m + p.arc_emergence_m
            {
                self.continental[i] = true;
                self.crust_gained_arc += 1;
            }
        }
    }

    /// Split plate `k` along the great circle with `normal`: its particles
    /// (and leaves) on the positive side join the new plate `new_id`, which
    /// keeps the old rotation, so frame positions don't change.
    pub(super) fn split_particles(&mut self, k: usize, new_id: u16, normal: V3) {
        let rot = self.plates[k].rotation;
        for q in 0..self.particles.len() {
            if self.particles.plates()[q] as usize == k && dot(mat3_apply(&rot, self.particles.rest()[q]), normal) > 0.0 {
                self.particles.set_plate(q, new_id);
            }
        }
    }

    /// Each particle's tectonic thickness, m (parallel to `particles`).
    pub fn particle_tectonic_m(&self) -> &[f64] {
        self.particles.attr(self.handles().tectonic)
    }

    /// Surface particle area over 4π, split by whether the particle's node
    /// shows its own plate (`shown`) or another plate's (`hidden`: an
    /// overlap not yet resolved). Diagnostics.
    pub fn area_split(&self, space: &Space) -> (f64, f64) {
        let pos = self.particles.world_positions(&self.rotations());
        let (mut shown, mut hidden) = (0.0, 0.0);
        for (k, &x) in pos.iter().enumerate() {
            if self.particles.state(k) != State::Surface {
                continue;
            }
            let a = self.particles.areas()[k];
            if self.plate[space.locate(x)] == self.particles.plates()[k] {
                shown += a;
            } else {
                hidden += a;
            }
        }
        let s = 4.0 * std::f64::consts::PI;
        (shown / s, hidden / s)
    }

    /// Move plate `k`'s oceanic particles (slabs included) to `new_id`,
    /// which keeps the old rotation.
    pub(super) fn split_oceanic(&mut self, k: usize, new_id: u16) {
        for q in 0..self.particles.len() {
            if self.particles.plates()[q] as usize == k && self.particles.crust(q) == CrustType::Oceanic {
                self.particles.set_plate(q, new_id);
            }
        }
    }

    /// Seed one particle per leaf from the leaf arrays (a fresh planet).
    pub(super) fn seed_particles(&mut self, space: &Space, surface_load: &[f64]) {
        let mut parts = new_store();
        for i in 0..space.len() {
            parts.insert(NewParticle {
                plate: self.plate[i],
                rest: to_rest(&self.plates[self.plate[i] as usize].rotation, space.sample_pos(i)),
                area: space.area(i),
                crust: if self.continental[i] { CrustType::Continental } else { CrustType::Oceanic },
                attrs: attrs(self.thickness_m[i], self.tectonic_m[i], self.age_myr[i]),
                column: Vec::new(),
            });
        }
        let h = handles_of(&parts);
        parts.attr_mut(h.load).copy_from_slice(surface_load);
        self.particles = parts;
        self.weights = Weights::identity(space.len());
        self.gathered = Gathered {
            thickness: self.thickness_m.clone(),
            tectonic: self.tectonic_m.clone(),
            load: surface_load.to_vec(),
            continental: self.continental.clone(),
        };
    }
}

fn handles_of(parts: &Particles) -> Handles {
    let get = |k: usize| parts.attr_handle::<M>(ATTRS[k]).expect("tectonic particle attribute");
    let get_myr = |k: usize| parts.attr_handle::<Myr>(ATTRS[k]).expect("tectonic particle attribute");
    Handles { thickness: get(0), tectonic: get(1), load: get(2), age: get_myr(3), slab_m: get(4), slab_myr: get_myr(5) }
}

/// Height of a column standing in local balance: Airy on its crust without
/// the surface load, the load on top, and the thermal depth of ocean floor
/// (the isostatic target of `World::relax_isostasy` without flexure and
/// plume swell).
fn column_height(p: &TectonicParams, sea: f64, thickness: f64, load: f64, continental: bool, age: f64) -> f64 {
    let thermal =
        if continental { 0.0 } else { Tectonics::ocean_floor(p, sea, age) - (sea + p.max_ocean_depth_m) };
    p.isostatic_elevation((thickness - load).max(0.0), continental, sea) + load + thermal
}

/// Smoothing passes that spread uplift over a belt `width_km` wide on nodes
/// `spacing_km` apart. A pass (`Space::smooth`, half self, half neighbours)
/// adds variance ~½ spacing²; the old 3 passes at ~110 km spacing are the
/// 300 km belt, so `passes = 3 · (width / 300)² · (110 / spacing)²`.
pub(super) fn belt_passes(width_km: f64, spacing_km: f64) -> u32 {
    if width_km <= 0.0 || spacing_km <= 0.0 {
        return 0;
    }
    let r = width_km / 300.0 * REFERENCE_NODE_KM / spacing_km;
    (3.0 * r * r).round() as u32
}
