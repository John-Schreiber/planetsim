//! Tectonics on crust particles: scatter, slabs, motion, the gather onto
//! the crust grid and the boundary solve (port plan §4.2–4.7).
//!
//! The crust grid is a fixed uniform space of its own
//! (`interior.crust_level`, `crate::crust`; 0d step D1), so refining the
//! leaves can't make plate decisions depend on surface state through the
//! grid (§4.3). Its nodes are what "leaf" means in this module.

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use sim_core::units::{M, Myr, One};
use sim_space::{ShellId, ShellsConfig, Space};
use sim_space::particles::{Attr, CrustType, NewParticle, Particles, State, orthonormalise, to_rest};

use crate::bedding::{Bedding, BeddingMut};
use crate::dmath::DetMath;
use crate::geom::{Mat3, V3, add, dot, length, mat3_apply, mat3_apply_t, mat3_mul, normalize, scale, sub};

use super::motion::rotation;
use super::{Boundary, TectonicParams, Tectonics};

/// Particle attribute names, in declaration order (one list: `declare`
/// and `handles` both read it).
const ATTRS: [&str; 15] = [
    "thickness_m",
    "tectonic_m",
    "surface_load_m",
    "age_myr",
    "slab_travel_m",
    "slab_time_myr",
    "hidden_myr",
    "hidden_tick",
    "bedding_dip_rad",
    "bedding_strike_rad",
    "joint_strike_rad",
    "pluton_share",
    "pluton_depth_m",
    "cover_m",
    "cover_dip_rad",
];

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
pub(crate) struct Handles {
    pub thickness: Attr<M>,
    pub tectonic: Attr<M>,
    pub load: Attr<M>,
    pub age: Attr<Myr>,
    pub slab_m: Attr<M>,
    pub slab_myr: Attr<Myr>,
    /// How long the particle has been hidden under another plate's crust
    /// without a break, and the tick it was last seen hidden.
    pub hidden_myr: Attr<Myr>,
    pub hidden_tick: Attr<One>,
    /// Bedding dip of the rock under the cover (0 = flat, π/2 = vertical),
    /// radians; see [`crate::bedding`].
    pub bedding_dip: Attr<One>,
    /// Bedding strike azimuth in the plate's rest frame, radians.
    pub bedding_strike: Attr<One>,
    /// Dominant joint strike azimuth in the plate's rest frame, radians.
    pub joint_strike: Attr<One>,
    /// Granite pluton area share at depth, 0–1 (0e E2).
    pub pluton_share: Attr<One>,
    /// Depth below surface to the pluton roof, m (0e E2).
    pub pluton_depth: Attr<M>,
    /// Thickness of the cover above the unconformity, m, and its dip, radians.
    pub cover: Attr<M>,
    pub cover_dip: Attr<One>,
}

impl Handles {
    /// The attributes of [`crate::bedding::BeddingMut`], in its order.
    pub fn bedding(&self) -> [usize; 3] {
        [self.bedding_dip.index(), self.cover.index(), self.cover_dip.index()]
    }
}

/// A particle store with the tectonic attributes and rock column sizing from `shells.toml`.
pub(super) fn new_store() -> Particles {
    let (cap, keep_top, keep_top_m) = ShellsConfig::load().unwrap_or_default().spec(ShellId::Rock);
    let mut p = Particles::with_keep_top_m(cap, keep_top, keep_top_m);
    declare_attrs(&mut p);
    p
}

/// Declare the attributes a store lacks: all of a new one's, and in an old
/// save those that came later.
fn declare_attrs(p: &mut Particles) {
    fn one<U: sim_core::units::SimUnit>(p: &mut Particles, k: usize, default: f64) {
        if p.attr_handle::<U>(ATTRS[k]).is_none() {
            p.declare::<U>(ATTRS[k], default);
        }
    }
    one::<M>(p, 0, 0.0);
    one::<M>(p, 1, 0.0);
    one::<M>(p, 2, 0.0);
    one::<Myr>(p, 3, 0.0);
    one::<M>(p, 4, 0.0);
    one::<Myr>(p, 5, 0.0);
    one::<Myr>(p, 6, 0.0);
    one::<One>(p, 7, -1.0);
    one::<One>(p, 8, 0.0);
    one::<One>(p, 9, 0.0);
    one::<One>(p, 10, 0.0);
    one::<One>(p, 11, 0.0);
    one::<M>(p, 12, 4000.0);
    one::<M>(p, 13, 0.0);
    one::<One>(p, 14, 0.0);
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
/// (`w·area / Σ w·area` over the shown plate's particles). A slab with room
/// to spare per leaf, so a re-gathered leaf is rewritten in place: leaf
/// `i` owns `off[i]..off[i + 1]` and uses the first `len[i]` entries. A
/// list that outgrows its room waits in `extra` (`len[i] = OUTGROWN`)
/// until the slab is laid out again at the next compaction.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Weights {
    off: Vec<u32>,
    len: Vec<u32>,
    idx: Vec<u32>,
    coef: Vec<f64>,
    extra: std::collections::BTreeMap<u32, (Vec<u32>, Vec<f64>)>,
}

/// `Weights::len` of a leaf whose list is in `extra`.
const OUTGROWN: u32 = u32::MAX;

/// Spare entries a leaf's room keeps beyond what it uses.
fn slack(len: usize) -> usize {
    2 + len / 4
}

/// Split `v` into the rooms of blocks of `block` leaves: `(first leaf, slice
/// from that leaf's room on)`.
fn blocks_of<'a, T>(mut v: &'a mut [T], off: &[u32], block: usize) -> Vec<(usize, &'a mut [T])> {
    let n = off.len() - 1;
    let mut out = Vec::with_capacity(n / block + 1);
    for b in (0..n).step_by(block) {
        let e = (b + block).min(n);
        let (head, tail) = v.split_at_mut((off[e] - off[b]) as usize);
        out.push((b, head));
        v = tail;
    }
    out
}

impl Weights {
    /// Leaf `i` made by particle `i` alone (a fresh planet).
    pub fn identity(n: usize) -> Self {
        Weights {
            off: (0..=n as u32).collect(),
            len: vec![1; n],
            idx: (0..n as u32).collect(),
            coef: vec![1.0; n],
            extra: Default::default(),
        }
    }

    fn of(&self, i: usize) -> (&[u32], &[f64]) {
        if self.len[i] == OUTGROWN {
            let (k, c) = &self.extra[&(i as u32)];
            return (k, c);
        }
        let (a, b) = (self.off[i] as usize, (self.off[i] + self.len[i]) as usize);
        (&self.idx[a..b], &self.coef[a..b])
    }

    fn room(&self, i: usize) -> usize {
        (self.off[i + 1] - self.off[i]) as usize
    }

    /// Write leaf `i`'s list: into its room, or `extra` if it doesn't fit.
    fn put(&mut self, i: usize, list: &[(u32, f64)]) {
        if self.len[i] == OUTGROWN {
            self.extra.remove(&(i as u32));
        }
        if list.len() > self.room(i) {
            self.extra.insert(i as u32, list.iter().copied().unzip());
            self.len[i] = OUTGROWN;
            return;
        }
        let a = self.off[i] as usize;
        for (e, &(k, c)) in list.iter().enumerate() {
            self.idx[a + e] = k;
            self.coef[a + e] = c;
        }
        self.len[i] = list.len() as u32;
    }

    /// Lay the slab out again, each leaf with fresh room: `new(i)` is leaf
    /// `i`'s new list, or `None` to keep its current one.
    fn rebuild<'a>(&mut self, new: impl Fn(usize) -> Option<&'a [(u32, f64)]> + Sync) {
        let n = self.len.len();
        let lens: Vec<u32> = (0..n).map(|i| new(i).map_or_else(|| self.of(i).0.len() as u32, |l| l.len() as u32)).collect();
        let mut off = Vec::with_capacity(n + 1);
        off.push(0u32);
        for &l in &lens {
            off.push(off.last().unwrap() + l + slack(l as usize) as u32);
        }
        let total = *off.last().unwrap() as usize;
        let (mut idx, mut coef) = (vec![u32::MAX; total], vec![0.0; total]);
        const BLOCK: usize = 4096;
        let old = &*self;
        blocks_of(&mut idx, &off, BLOCK).into_par_iter().zip(blocks_of(&mut coef, &off, BLOCK)).for_each(
            |((b, idx), (_, coef))| {
                let base = off[b] as usize;
                for (i, &o) in off.iter().enumerate().take((b + BLOCK).min(n)).skip(b) {
                    let at = o as usize - base;
                    match new(i) {
                        Some(list) => {
                            for (e, &(k, c)) in list.iter().enumerate() {
                                idx[at + e] = k;
                                coef[at + e] = c;
                            }
                        }
                        None => {
                            let (k, c) = old.of(i);
                            idx[at..at + k.len()].copy_from_slice(k);
                            coef[at..at + c.len()].copy_from_slice(c);
                        }
                    }
                }
            },
        );
        *self = Weights { off, len: lens, idx, coef, extra: Default::default() };
    }

    /// After the particles were compacted: `map[k]` is old index `k`'s new
    /// one (`u32::MAX`: dropped). A leaf that lost particles spreads their
    /// share over the rest, so scatter still conserves volume.
    fn remap(&mut self, map: &[u32]) {
        for (k, c) in self.extra.values_mut() {
            let (mut kept, mut sum, mut lost) = (0, 0.0, false);
            for e in 0..k.len() {
                let m = map[k[e] as usize];
                if m == u32::MAX {
                    lost = true;
                    continue;
                }
                k[kept] = m;
                c[kept] = c[e];
                sum += c[e];
                kept += 1;
            }
            k.truncate(kept);
            c.truncate(kept);
            if lost && sum > 0.0 {
                c.iter_mut().for_each(|x| *x /= sum);
            }
        }
        self.remap_slab(map);
        if !self.extra.is_empty() {
            self.rebuild(|_| None);
        }
    }

    fn remap_slab(&mut self, map: &[u32]) {
        const BLOCK: usize = 4096;
        let n = self.len.len();
        let off = &self.off;
        let lens = &mut self.len;
        blocks_of(&mut self.idx, off, BLOCK)
            .into_par_iter()
            .zip(blocks_of(&mut self.coef, off, BLOCK))
            .zip(lens.par_chunks_mut(BLOCK))
            .for_each(|(((b, idx), (_, coef)), lens)| {
                let base = off[b] as usize;
                for i in b..(b + BLOCK).min(n) {
                    let at = off[i] as usize - base;
                    let len = lens[i - b] as usize;
                    if len == OUTGROWN as usize {
                        continue;
                    }
                    let (mut kept, mut sum, mut lost) = (0, 0.0, false);
                    for e in 0..len {
                        let k = map[idx[at + e] as usize];
                        if k == u32::MAX {
                            lost = true;
                            continue;
                        }
                        idx[at + kept] = k;
                        coef[at + kept] = coef[at + e];
                        sum += coef[at + e];
                        kept += 1;
                    }
                    if lost && sum > 0.0 {
                        for c in &mut coef[at..at + kept] {
                            *c /= sum;
                        }
                    }
                    lens[i - b] = kept as u32;
                }
            });
    }
}

/// A particle's share of a scattered leaf change: thickness, tectonic
/// thickness, load.
pub(super) type Share = (u32, [f64; 3]);

/// One chunk of the scatter: shares per particle range, and flips
/// `(particle, leaf)`.
pub(super) type ShareChunk = (Vec<Vec<Share>>, Vec<(u32, usize)>);

/// Small particles merge only within this many node sizes of each other,
/// so the kernel's view of the crust barely changes.
const MERGE_NEAR: f64 = 0.75;

/// Particles per range of the scatter's parallel sum.
const RANGE: usize = 4096;

/// No plate (padding in plate lists; a gap's winner).
const NO_PLATE: u16 = u16::MAX;

/// What the last gather found at each node, which decides where the next
/// ticks look (saved, so a loaded world gathers as the running one would).
#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct NodeCache {
    /// Plates with particles in reach, ascending, `NO_PLATE` padded.
    reach: Vec<[u16; MAX_PLATES_PER_NODE]>,
    /// The winner (`NO_PLATE`: a gap) and its crust.
    win_plate: Vec<u16>,
    win_cont: Vec<bool>,
    win_age: Vec<f64>,
    /// Near a boundary: more than one plate in reach, a gap, or an edge
    /// neighbour won by another plate. Such a node and the nodes touching
    /// it are gathered every tick.
    multi: Vec<bool>,
}

impl NodeCache {
    fn win(&self, i: usize) -> Option<(u16, Buoy)> {
        let a = self.win_plate[i];
        (a != NO_PLATE).then(|| (a, Buoy { continental: self.win_cont[i], age: self.win_age[i] }))
    }

    /// Plate `b` became part of plate `a`: every node that saw `b` sees
    /// `a` now, and is gathered next tick.
    pub(super) fn replace_plate(&mut self, b: u16, a: u16) {
        for (r, m) in self.reach.iter_mut().zip(&mut self.multi) {
            if let Some(pos) = r.iter().position(|&s| s == b) {
                *m = true;
                r[pos] = if r.contains(&a) { NO_PLATE } else { a };
                r.sort_unstable();
            }
        }
        for w in &mut self.win_plate {
            if *w == b {
                *w = a;
            }
        }
    }

    /// Plate `k` split and `new_id` took part of it: every node that saw
    /// `k` may see `new_id` now, and is gathered next tick.
    pub(super) fn add_plate(&mut self, k: u16, new_id: u16) {
        for (r, m) in self.reach.iter_mut().zip(&mut self.multi) {
            if r.contains(&k) {
                *m = true;
                if let Some(slot) = r.iter_mut().find(|s| **s == NO_PLATE) {
                    *slot = new_id;
                    r.sort_unstable();
                }
            }
        }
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
#[derive(Clone, Copy, Default)]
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
    /// Σ w·area·position, world frame.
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
/// out, deterministically (the lowest four plate ids are kept).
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

/// What the gather found at one node, in full.
struct Full {
    sums: Sums,
    /// Σ w·area over all plates, as a share of a full node.
    total: f64,
    /// Index into `sums` of the winning plate.
    winner: Option<usize>,
    /// The nearest particle in reach, `(distance, plate, particle)`.
    nearest: Option<(f64, u16, u32)>,
}

/// What the gather keeps of a node for the boundary solve and the apply
/// (a gap's full sums are taken again: gaps are few).
#[derive(Clone, Default)]
pub(super) struct Node {
    /// The winner's sums.
    win: Option<PlateSum>,
    /// Plates in reach, ascending, `NO_PLATE` padded.
    plates: [u16; MAX_PLATES_PER_NODE],
    /// The winner's gather list, when it didn't fit the leaf's room.
    overflow: Option<Vec<(u32, f64)>>,
    /// Two small particles of the winner to merge (a plate interior).
    merge: Option<(u32, u32)>,
}

impl Node {
    fn plate_count(&self) -> usize {
        self.plates.iter().take_while(|&&a| a != NO_PLATE).count()
    }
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
    /// An edge neighbour is won by another plate.
    edge: bool,
    /// Particles of other plates in this leaf that converge on the winner
    /// and are less buoyant: they go under (or are consumed).
    losers: Vec<u32>,
    /// The other particles of other plates in this leaf: hidden under the
    /// winner's crust.
    hidden: Vec<u32>,
}

/// Per-tick inputs of the node passes.
struct Ctx<'a> {
    space: &'a Space,
    /// Surface particles binned by the leaf their frame position is in.
    bins: &'a sim_space::particles::Bins,
    rot: &'a [Mat3],
    reach_k: f64,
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

    /// Each particle's frame-position leaf, if missing (a fresh load).
    fn ensure_rest_leaves(&mut self, space: &Space) {
        if self.rest_leaf.len() == self.particles.len() {
            return;
        }
        self.rest_leaf = self.particles.rest().par_iter().map(|&r| space.locate(r) as u32).collect();
    }

    /// The node cache, if missing (a fresh planet): every node sees its own
    /// plate and is gathered.
    fn ensure_cache(&mut self, n: usize) {
        if self.cache.multi.len() == n {
            return;
        }
        let mut pad = [NO_PLATE; MAX_PLATES_PER_NODE];
        self.cache = NodeCache {
            reach: self
                .plate
                .iter()
                .map(|&a| {
                    pad[0] = a;
                    pad
                })
                .collect(),
            win_plate: self.plate.clone(),
            win_cont: self.continental.clone(),
            win_age: self.age_myr.clone(),
            multi: vec![true; n],
        };
    }

    /// Nodes gathered this tick, ascending: those near a boundary (and the
    /// nodes touching them) every tick, the rest every
    /// `gather_every` ticks, staggered by node index.
    pub(super) fn active_nodes(&mut self, space: &Space, p: &TectonicParams) -> Vec<u32> {
        let n = space.len();
        self.ensure_cache(n);
        let every = p.gather_every.max(1) as u64;
        let phase = self.ticks % every;
        let (multi, hood) = (&self.cache.multi, &self.hood);
        (0..n as u32)
            .into_par_iter()
            .filter(|&i| {
                let i = i as usize;
                i as u64 % every == phase || multi[i] || hood.of(i).iter().any(|&j| multi[j as usize])
            })
            .collect()
    }

    /// Rotations of every plate now.
    fn rotations(&self) -> Vec<Mat3> {
        self.plates.iter().map(|pl| pl.rotation).collect()
    }

    /// Scatter what changed in the `active` leaves since they were last
    /// gathered (thickness, tectonic thickness, surface load; continental
    /// flips) onto the particles that made them. Volume-conserving: a leaf
    /// change `Δ` moves `Δ · area_leaf` of crust onto its surface particles
    /// in proportion to their gather coefficients (port plan §4.4). Other
    /// leaves keep their change until they are gathered again.
    pub(super) fn scatter(&mut self, space: &Space, surface_load: &[f64], active: &[u32]) {
        let n = space.len();
        if self.weights.len.len() != n {
            return;
        }
        let h = self.handles();
        // Per active leaf, in parallel: a flip, or each surface particle's
        // share of the change. Then added in leaf order, so the sums don't
        // depend on the threads.
        const CHUNK: usize = 1024;
        let mut chunks = std::mem::take(&mut self.scratch_shares);
        chunks.resize_with(active.len().div_ceil(CHUNK), Default::default);
        chunks.truncate(active.len().div_ceil(CHUNK));
        {
            let (p, g, w) = (&self.particles, &self.gathered, &self.weights);
            let (states, areas) = (p.states(), p.areas());
            let ranges = p.len().div_ceil(RANGE);
            active.par_chunks(CHUNK).zip(chunks.par_iter_mut()).for_each(|(chunk, (shares, flips))| {
                    shares.resize_with(ranges, Vec::new);
                    shares.truncate(ranges);
                    shares.iter_mut().for_each(Vec::clear);
                    flips.clear();
                    for &i in chunk {
                        let i = i as usize;
                        let (idx, coef) = w.of(i);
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
                        let d = [self.thickness_m[i] - g.thickness[i], self.tectonic_m[i] - g.tectonic[i], surface_load[i] - g.load[i]];
                        if d == [0.0; 3] {
                            continue;
                        }
                        // Only crust still at the surface takes it.
                        let live: f64 =
                            idx.iter().zip(coef).filter(|(k, _)| states[**k as usize] == State::Surface).map(|(_, c)| c).sum();
                        if live <= 0.0 {
                            continue;
                        }
                        let ai = space.area(i) / live;
                        for (&k, &cf) in idx.iter().zip(coef) {
                            let ku = k as usize;
                            if states[ku] != State::Surface {
                                continue;
                            }
                            let f = ai * cf / areas[ku];
                            shares[ku / RANGE].push((k, [d[0] * f, d[1] * f, d[2] * f]));
                        }
                    }
                });
        }
        {
            let [th, tec, ld] = self.particles.attrs_mut([h.thickness.index(), h.tectonic.index(), h.load.index()]);
            // Each range of particles takes its shares chunk by chunk, so
            // every particle adds them in leaf order.
            let chunks = &chunks;
            th.par_chunks_mut(RANGE).zip(tec.par_chunks_mut(RANGE)).zip(ld.par_chunks_mut(RANGE)).enumerate().for_each(
                |(r, ((th, tec), ld))| {
                    let base = r * RANGE;
                    for (shares, _) in chunks {
                        for &(k, d) in &shares[r] {
                            let k = k as usize - base;
                            th[k] += d[0];
                            tec[k] += d[1];
                            ld[k] += d[2];
                        }
                    }
                    for (shares, _) in chunks {
                        for &(k, _) in &shares[r] {
                            let k = k as usize - base;
                            th[k] = th[k].max(0.0);
                            tec[k] = tec[k].max(0.0);
                        }
                    }
                },
            );
        }
        let p = &mut self.particles;
        for (_, flips) in &chunks {
            for &(k, i) in flips {
                let k = k as usize;
                let crust = if self.continental[i] { CrustType::Continental } else { CrustType::Oceanic };
                p.set_crust(k, crust);
                p.attr_mut(h.thickness)[k] = self.thickness_m[i];
                p.attr_mut(h.tectonic)[k] = self.tectonic_m[i];
                p.attr_mut(h.age)[k] = self.age_myr[i];
            }
        }
        self.scratch_shares = chunks;
        // Scattered: these leaves and their particles agree again.
        let g = &mut self.gathered;
        for &i in active {
            let i = i as usize;
            g.thickness[i] = self.thickness_m[i];
            g.tectonic[i] = self.tectonic_m[i];
            g.load[i] = surface_load[i];
            g.continental[i] = self.continental[i];
        }
    }

    /// Subducting slabs ride on beneath the overriding plate and are removed
    /// after `slab_reach_km` or `slab_time_myr`; at removal, part of their
    /// crust rises as arc magma into the leaf above (port plan §4.6).
    pub(super) fn ride_slabs(&mut self, space: &Space, p: &TectonicParams, radius_m: f64, dt_yr: f64) {
        let h = self.handles();
        let rot = self.rotations();
        // Per slab: its new travel and time, and where it ends if it does.
        let moved: Vec<(u32, f64, f64, Option<usize>)> = {
            let parts = &self.particles;
            let plates = &self.plates;
            (0..parts.len() as u32)
                .into_par_iter()
                .filter(|&k| matches!(parts.state(k as usize), State::Subducting { .. }))
                .map(|k| {
                    let ku = k as usize;
                    let plate = parts.plates()[ku];
                    let pos = mat3_apply(&rot[plate as usize], parts.rest()[ku]);
                    let speed = length(plates[plate as usize].velocity(pos, radius_m));
                    let travel = parts.attr(h.slab_m)[ku] + speed * dt_yr;
                    let time = parts.attr(h.slab_myr)[ku] + dt_yr / 1e6;
                    let end = (travel >= p.slab_reach_km * 1000.0 || time >= p.slab_time_myr).then(|| space.locate(pos));
                    (k, travel, time, end)
                })
                .collect()
        };
        for (k, travel, time, end) in moved {
            let k = k as usize;
            self.particles.attr_mut(h.slab_m)[k] = travel;
            self.particles.attr_mut(h.slab_myr)[k] = time;
            if let Some(i) = end {
                if self.plate[i] != self.particles.plates()[k] {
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
        let ease = self.ease_left > 0;
        self.ease_left = self.ease_left.saturating_sub(1);
        for pl in &mut self.plates {
            if ease {
                pl.omega = add(pl.omega, pl.omega_step);
            }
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

    /// Drop dead particles, keeping the leaves' gather lists and the frame
    /// leaves in step.
    fn compact_particles(&mut self) {
        let mut map = vec![u32::MAX; self.particles.len()];
        let mut next = 0u32;
        let keep: Vec<bool> = (0..self.particles.len()).map(|k| self.particles.is_alive(k)).collect();
        for (k, &alive) in keep.iter().enumerate() {
            if alive {
                map[k] = next;
                next += 1;
            }
        }
        self.particles.compact();
        let mut it = keep.iter();
        self.rest_leaf.retain(|_| *it.next().expect("parallel"));
        // Then sort by plate and frame leaf (Morton order on a uniform
        // tree), so a plate's particles near one node sit together in memory
        // for the gather and the scatter (sim-space gap G11).
        let plates = self.particles.plates();
        let rest_leaf = &self.rest_leaf;
        let mut order: Vec<u32> = (0..rest_leaf.len() as u32).collect();
        order.par_sort_by_key(|&k| (plates[k as usize], rest_leaf[k as usize], k));
        let mut place = vec![0u32; order.len()];
        for (new, &old) in order.iter().enumerate() {
            place[old as usize] = new as u32;
        }
        for m in map.iter_mut().filter(|m| **m != u32::MAX) {
            *m = place[*m as usize];
        }
        self.particles.permute(&order);
        self.rest_leaf = order.iter().map(|&k| self.rest_leaf[k as usize]).collect();
        self.weights.remap(&map);
    }

    /// Visit `plate`'s surface particles in reach of world point `x`:
    /// `f(particle, distance)`, in frame-leaf order (the leaf holding `x` in
    /// the plate's frame, then its touching leaves), each leaf in store order.
    fn visit_plate(&self, c: &Ctx, x: V3, plate: u16, mut f: impl FnMut(u32, f64)) {
        let q = mat3_apply_t(&c.rot[plate as usize], x);
        let l = c.space.locate(q);
        let (plates, rest) = (self.particles.plates(), self.particles.rest());
        for j in std::iter::once(l as u32).chain(self.hood.of(l).iter().copied()) {
            for &k in c.bins.of(j as usize) {
                let ku = k as usize;
                if plates[ku] == plate {

                    f(k, length(sub(q, rest[ku])));
                }
            }
        }
    }

    /// The plates node `i` looks at: those its touching nodes saw last.
    fn candidates(&self, i: usize) -> ([u16; 16], usize) {
        let mut out = [NO_PLATE; 16];
        let mut len = 0;
        for j in std::iter::once(i as u32).chain(self.hood.of(i).iter().copied()) {
            for &a in &self.cache.reach[j as usize] {
                if a != NO_PLATE && !out[..len].contains(&a) && len < out.len() {
                    out[len] = a;
                    len += 1;
                }
            }
        }
        out[..len].sort_unstable();
        (out, len)
    }

    /// What node `i`'s neighbourhood holds, per plate; the winner's
    /// particles and their gather coefficients go to `mine` (in visit
    /// order).
    fn full(&self, c: &Ctx, p: &TectonicParams, h: &Handles, i: usize, scratch: &mut Vec<(u8, u32, f64)>, mine: &mut Vec<(u32, f64)>) -> Full {
        let parts = &self.particles;
        let x = c.space.sample_pos(i);
        let reach = c.reach_k * c.space.area(i).sqrt();
        let full = std::f64::consts::PI * reach * reach / 7.0;
        let (th, tec, ld, age) = (parts.attr(h.thickness), parts.attr(h.tectonic), parts.attr(h.load), parts.attr(h.age));
        let (areas, rest) = (parts.areas(), parts.rest());
        let empty = PlateSum { plate: 0, count: 0, wa: 0.0, cont: 0.0, age: 0.0, thickness: 0.0, tectonic: 0.0, load: 0.0, centre: [0.0; 3] };
        let mut sums = Sums { a: [empty; MAX_PLATES_PER_NODE], len: 0 };
        let mut nearest: Option<(f64, u16, u32)> = None;
        scratch.clear();
        let (cands, nc) = self.candidates(i);
        for &plate in &cands[..nc] {
            if sums.len == MAX_PLATES_PER_NODE {
                break;
            }
            let mut s = PlateSum { plate, ..empty };
            let mut centre = [0.0; 3];
            let slot = sums.len as u8;
            self.visit_plate(c, x, plate, |k, d| {
                let ku = k as usize;
                let cand = (d, plate, k);
                if nearest.is_none_or(|n| cand < n) {
                    nearest = Some(cand);
                }
                let w = wendland(d / reach);
                if w <= 0.0 {
                    return;
                }
                let wa = w * areas[ku];
                s.count += 1;
                s.wa += wa;
                if parts.crust(ku) == CrustType::Continental {
                    s.cont += wa;
                }
                s.age += wa * age[ku];
                s.thickness += wa * th[ku];
                s.tectonic += wa * tec[ku];
                s.load += wa * ld[ku];
                centre = add(centre, scale(rest[ku], wa));
                scratch.push((slot, k, wa));
            });
            if s.count > 0 {
                s.centre = mat3_apply(&c.rot[plate as usize], centre);
                sums.a[sums.len] = s;
                sums.len += 1;
            }
        }
        let total = sums.iter().map(|s| s.wa).sum::<f64>() / full;
        let winner = if total < p.cover_min {
            None
        } else {
            let covering = (0..sums.len()).filter(|&k| sums[k].wa / full >= p.cover_min).reduce(|a, b| {
                if more_buoyant(sums[b].buoy(), sums[a].buoy()) { b } else { a }
            });
            // Together they cover it, none alone: the largest share.
            covering.or_else(|| (0..sums.len()).reduce(|a, b| if sums[b].wa > sums[a].wa { b } else { a }))
        };
        mine.clear();
        if let Some(w) = winner {
            let sum = sums[w].wa;
            mine.extend(scratch.iter().filter(|e| e.0 as usize == w).map(|e| (e.1, e.2 / sum)));
        }
        Full { sums, total, winner, nearest }
    }

    /// The gather list of node `i` shown through `plate` (a hole), normalised.
    fn contributors(&self, c: &Ctx, i: usize, plate: u16) -> Vec<(u32, f64)> {
        let x = c.space.sample_pos(i);
        let reach = c.reach_k * c.space.area(i).sqrt();
        let areas = self.particles.areas();
        let mut out = Vec::new();
        self.visit_plate(c, x, plate, |k, d| {
            let w = wendland(d / reach);
            if w > 0.0 {
                out.push((k, w * areas[k as usize]));
            }
        });
        let sum: f64 = out.iter().map(|e| e.1).sum();
        for e in &mut out {
            e.1 /= sum;
        }
        out
    }

    /// The boundary solve at a node gathered this tick.
    fn verdict(&self, c: &Ctx, p: &TectonicParams, h: &Handles, radius_m: f64, i: usize, node: &Node) -> Verdict {
        let space = c.space;
        let x = space.sample_pos(i);
        let cache = &self.cache;
        let Some(ws) = &node.win else {
            let nd = self.full(c, p, h, i, &mut Vec::new(), &mut Vec::new());
            // A gap. It is a ridge only where plates pull apart here (those
            // in reach and those winning the edge neighbours, each at its
            // centroid or the neighbour's sample); otherwise the kernel saw
            // a thin spot of an irregular particle lattice, and the node is
            // shown through its strongest plate.
            let mut reps: Vec<(u16, V3)> = nd.sums.iter().map(|s| (s.plate, normalize(s.centre))).collect();
            for nb in space.neighbours(i) {
                if let Some((b, _)) = cache.win(nb.leaf as usize)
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
            let kind = if ridge { Boundary::Spreading } else { Boundary::Interior };
            // A hole inside one plate is no boundary.
            let edge = ridge || reps.len() > 1;
            return Verdict { kind, conv: 0.0, across_age: 0.0, gap: Some(gap), edge, losers: Vec::new(), hidden: Vec::new() };
        };
        let (a, ba) = (ws.plate, ws.buoy());
        let va = self.plates[a as usize].velocity(x, radius_m);
        // Across an edge to a node won by another plate: converging (the
        // more buoyant side overrides and rises) or diverging.
        let (mut best, mut diverging, mut edge) = (None::<(f64, f64, Buoy)>, false, false);
        for nb in space.neighbours(i) {
            let j = nb.leaf as usize;
            let Some((b, bb)) = cache.win(j) else {
                edge = true;
                continue;
            };
            if b == a {
                continue;
            }
            edge = true;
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
        // Particles of other plates in this leaf, converging on the winner
        // and less buoyant than it, go under.
        let centre = normalize(ws.centre);
        let (mut losers, mut hidden) = (Vec::new(), Vec::new());
        for &b in node.plates.iter().filter(|&&b| b != a && b != NO_PLATE) {
            let rb = &c.rot[b as usize];
            self.visit_plate(c, x, b, |k, _| {
                let ku = k as usize;
                let pos = mat3_apply(rb, self.particles.rest()[ku]);
                if space.locate(pos) != i {
                    return;
                }
                let pb = Buoy {
                    continental: self.particles.crust(ku) == CrustType::Continental,
                    age: self.particles.attr(h.age)[ku],
                };
                if !more_buoyant(pb, ba) {
                    let dv = sub(self.plates[b as usize].velocity(pos, radius_m), self.plates[a as usize].velocity(pos, radius_m));
                    let to = sub(centre, pos);
                    let to = if length(to) < 1e-12 { sub(x, pos) } else { to };
                    if dot(dv, to) > 0.0 {
                        losers.push(k);
                        return;
                    }
                }
                hidden.push(k);
            });
        }
        Verdict { kind, conv, across_age, gap: None, edge, losers, hidden }
    }

    /// Gather the surface particles onto the `active` nodes of the crust
    /// grid and resolve the boundaries there: new leaf values, gaps filled,
    /// losers sent under or consumed, margins eroded. `elevation` follows
    /// the change of each column; `surface_load` is the gathered load.
    /// Other nodes keep what they showed (a plate interior moves on under
    /// them; they catch up every `gather_every` ticks).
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
        active: &[u32],
    ) {
        let n = space.len();
        let mut clock = std::time::Instant::now();
        let mut lap = |t: &mut Self, k: usize| {
            let now = std::time::Instant::now();
            t.tick_seconds[k] += (now - clock).as_secs_f64();
            clock = now;
        };
        if self.weights.len.len() != n {
            self.weights = Weights::identity(n);
        }
        // Dead slots are skipped by the binning; drop them once they are a
        // twentieth of the store.
        self.ensure_rest_leaves(space);
        if (self.particles.len() - self.particles.alive_count()) * 20 > self.particles.len() {
            self.compact_particles();
        }
        lap(self, 6);
        let rot = self.rotations();
        let leaf: Vec<u32> = {
            let parts = &self.particles;
            self.rest_leaf
                .par_iter()
                .enumerate()
                .map(|(k, &l)| if parts.state(k) == State::Surface { l } else { u32::MAX })
                .collect()
        };
        let bins = sim_space::particles::Bins::from_leaves(n, &leaf);
        let h = self.handles();
        let c = Ctx { space, bins: &bins, rot: &rot, reach_k: p.bin_radius };
        lap(self, 7);

        // 1. Per active node: what is in reach, who wins, and the winner's
        // gather list, written into the leaf's room (nodes in blocks, each
        // block with its own share of the slab).
        let mut nodes = std::mem::take(&mut self.scratch_nodes);
        nodes.clear();
        nodes.resize(active.len(), Node::default());
        {
            const BLOCK: usize = 1024;
            let mut weights = std::mem::take(&mut self.weights);
            let w = &mut weights;
            let mut parts = Vec::with_capacity(n / BLOCK + 1);
            let (mut idx, mut coef, mut lens, mut out, mut act) = (&mut w.idx[..], &mut w.coef[..], &mut w.len[..], &mut nodes[..], active);
            for b in (0..n).step_by(BLOCK) {
                let e = (b + BLOCK).min(n);
                let room = (w.off[e] - w.off[b]) as usize;
                let (i0, i1) = idx.split_at_mut(room);
                let (c0, c1) = coef.split_at_mut(room);
                let (l0, l1) = lens.split_at_mut(e - b);
                let k = act.partition_point(|&i| (i as usize) < e);
                let (o0, o1) = out.split_at_mut(k);
                parts.push((b, i0, c0, l0, o0, &act[..k]));
                (idx, coef, lens, out, act) = (i1, c1, l1, o1, &act[k..]);
            }
            let off = &w.off;
            let me = &*self;
            parts.into_par_iter().for_each(|(b, idx, coef, lens, out, act)| {
                let (mut scratch, mut mine) = (Vec::new(), Vec::new());
                let base = off[b] as usize;
                for (&i, slot) in act.iter().zip(out) {
                    let i = i as usize;
                    let f = me.full(&c, p, &h, i, &mut scratch, &mut mine);
                    let mut plates = [NO_PLATE; MAX_PLATES_PER_NODE];
                    for (k, s) in f.sums.iter().enumerate() {
                        plates[k] = s.plate;
                    }
                    let mut overflow = None;
                    if f.winner.is_some() {
                        let at = off[i] as usize - base;
                        if mine.len() <= (off[i + 1] - off[i]) as usize && lens[i - b] != OUTGROWN {
                            for (e, &(k, cf)) in mine.iter().enumerate() {
                                idx[at + e] = k;
                                coef[at + e] = cf;
                            }
                            lens[i - b] = mine.len() as u32;
                        } else {
                            overflow = Some(mine.clone());
                        }
                    }
                    // Merging only away from boundaries: at a plate's edge the
                    // centroid would pull crust back from a gap.
                    let inside = f.sums.len() == 1
                        && f.winner.is_some()
                        && !me.cache.multi[i]
                        && me.hood.of(i).iter().all(|&j| !me.cache.multi[j as usize]);
                    let merge = if inside { me.merge_pair(p, i, &mine, c.space) } else { None };
                    *slot = Node { win: f.winner.map(|w| f.sums[w]), plates, overflow, merge };
                }
            });
            self.weights = weights;
        }
        for (r, &i) in active.iter().enumerate() {
            let i = i as usize;
            let nd = &nodes[r];
            let cache = &mut self.cache;
            match &nd.win {
                Some(s) => {
                    let b = s.buoy();
                    (cache.win_plate[i], cache.win_cont[i], cache.win_age[i]) = (s.plate, b.continental, b.age);
                }
                None => cache.win_plate[i] = NO_PLATE,
            }
            cache.reach[i] = nd.plates;
        }
        lap(self, 8);

        // 2. Per active node: boundary kind, gaps and losers.
        let verdicts: Vec<Verdict> =
            active.par_iter().zip(&nodes).map(|(&i, nd)| self.verdict(&c, p, &h, radius_m, i as usize, nd)).collect();
        lap(self, 9);

        // 3. Apply, in node order. A hole is read through its plate's thin
        // cover (under rigid motion a plate's interior can't open, so a low
        // weight there is the kernel sampling an irregular particle lattice,
        // not a gap).
        // In parallel first: each column's height before, and a gap's full
        // sums (with a hole's gather list), taken again.
        let before: Vec<f64> = active
            .par_iter()
            .map(|&i| {
                let i = i as usize;
                column_height(p, sea, self.thickness_m[i], surface_load[i], self.continental[i], self.age_myr[i])
            })
            .collect();
        type GapSums = Option<Box<(Full, Option<Vec<(u32, f64)>>)>>;
        let gaps: Vec<GapSums> = active
            .par_iter()
            .zip(&nodes)
            .zip(&verdicts)
            .map(|((&i, node), v)| {
                if node.win.is_some() {
                    return None;
                }
                let i = i as usize;
                let f = self.full(&c, p, &h, i, &mut Vec::new(), &mut Vec::new());
                let list = match v.gap {
                    Some(Gap::Hole(k)) => Some(self.contributors(&c, i, f.sums[k as usize].plate)),
                    _ => None,
                };
                Some(Box::new((f, list)))
            })
            .collect();
        let mut own: Vec<(usize, Vec<(u32, f64)>)> = Vec::new();
        for (r, &i) in active.iter().enumerate() {
            let i = i as usize;
            let (node, v) = (&mut nodes[r], &verdicts[r]);
            self.boundary[i] = v.kind;
            self.convergence_m_yr[i] = v.conv;
            self.cache.multi[i] = node.plate_count() > 1 || v.edge;
            if let Some(l) = node.overflow.take() {
                own.push((r, l));
            }
            let nd = gaps[r].as_ref().map(|b| &b.0);
            let shown = match (&node.win, v.gap) {
                (Some(s), _) => Some(*s),
                (None, Some(Gap::Hole(k))) => {
                    self.holes_filled += 1;
                    let s = nd.expect("a gap's sums").sums[k as usize];
                    let b = s.buoy();
                    let cache = &mut self.cache;
                    (cache.win_plate[i], cache.win_cont[i], cache.win_age[i]) = (s.plate, b.continental, b.age);
                    own.push((r, gaps[r].as_ref().and_then(|b| b.1.clone()).expect("a hole's list")));
                    Some(s)
                }
                _ => None,
            };
            match (shown, v.gap) {
                (Some(s), _) => {
                    self.plate[i] = s.plate;
                    self.continental[i] = s.cont >= 0.5 * s.wa;
                    self.continental_share[i] = (s.cont / s.wa).clamp(0.0, 1.0);
                    self.age_myr[i] = s.mean(s.age);
                    self.thickness_m[i] = s.mean(s.thickness);
                    self.tectonic_m[i] = s.mean(s.tectonic);
                    surface_load[i] = s.mean(s.load);
                }
                (None, Some(Gap::Ridge)) => {
                    let nd = nd.expect("a gap's sums");
                    let x = space.sample_pos(i);
                    let area = space.area(i) * (1.0 - nd.total).clamp(0.0, 1.0);
                    let plate = match nd.nearest {
                        Some((_, pl, _)) => pl,
                        None => self.nearest_plate(&c, i),
                    };
                    // The flanks: the crust in reach (all plates), or the
                    // leaf's last crust if none is.
                    let (wa, cont, th, tec) = nd
                        .sums
                        .iter()
                        .fold((0.0, 0.0, 0.0, 0.0), |a, s| (a.0 + s.wa, a.1 + s.cont, a.2 + s.thickness, a.3 + s.tectonic));
                    let (flank_cont, flank_th, flank_tec) = if wa > 0.0 {
                        (cont >= 0.5 * wa, th / wa, tec / wa)
                    } else {
                        (self.continental[i], self.thickness_m[i], self.tectonic_m[i])
                    };
                    let stretched = flank_tec * p.rift_thinning;
                    let (crust, th, tec, age, load) = if flank_cont && stretched >= p.min_continental_thickness_m {
                        // A continental rift: the flanks' crust, stretched
                        // (a passive margin), not yet ocean.
                        (true, flank_th * p.rift_thinning, stretched, 0.0, 0.0)
                    } else {
                        if self.continental[i] {
                            self.crust_lost_gap += 1;
                        }
                        self.spread_acc_sr += area;
                        (false, p.oceanic_thickness_m, p.oceanic_thickness_m, 0.0, 0.0)
                    };
                    let rest = to_rest(&rot[plate as usize], x);
                    self.inserted += 1;
                    self.crust_events.push((true, i as u32, plate));
                    self.particles.insert(NewParticle {
                        plate,
                        rest,
                        area,
                        crust: if crust { CrustType::Continental } else { CrustType::Oceanic },
                        attrs: attrs(th, tec, age),
                        column: Vec::new(),
                    });
                    self.rest_leaf.push(space.locate(rest) as u32);
                    let k = self.particles.len() - 1;
                    self.particles.attr_mut(h.load)[k] = load;
                    self.plate[i] = plate;
                    self.continental[i] = crust;
                    self.continental_share[i] = if crust { 1.0 } else { 0.0 };
                    self.age_myr[i] = age;
                    self.thickness_m[i] = th;
                    self.tectonic_m[i] = tec;
                    surface_load[i] = load;
                    own.push((r, vec![(k as u32, 1.0)]));
                }
                _ => unreachable!("a node without a winner is a gap"),
            }
            let g = &mut self.gathered;
            g.thickness[i] = self.thickness_m[i];
            g.tectonic[i] = self.tectonic_m[i];
            g.load[i] = surface_load[i];
            g.continental[i] = self.continental[i];
        }

        // The gather lists that weren't written in place (gaps, and lists
        // that outgrew their room): in place where they fit, else the slab
        // is laid out again.
        for (r, l) in &own {
            self.weights.put(active[*r] as usize, l);
        }
        if self.weights.extra.len() * 64 > n {
            self.weights.rebuild(|_| None);
        }

        // Losers: ocean floor goes under and rides on; continent is consumed
        // and its crust thickens the winner. Crust hidden under another
        // plate for `hidden_fold_myr` goes the same way.
        let tick = self.ticks as f64;
        for (r, &i) in active.iter().enumerate() {
            let i = i as usize;
            for &k in &verdicts[r].losers {
                self.go_under(space, p, &h, i, k as usize);
            }
            for &k in &verdicts[r].hidden {
                let k = k as usize;
                if self.particles.state(k) != State::Surface {
                    continue;
                }
                let parts = &mut self.particles;
                let [since, last] = parts.attrs_mut([h.hidden_myr.index(), h.hidden_tick.index()]);
                since[k] = if last[k] == tick - 1.0 { since[k] + dt_yr / 1e6 } else { 0.0 };
                last[k] = tick;
                if p.hidden_fold_myr > 0.0 && since[k] >= p.hidden_fold_myr {
                    self.hidden_folded += 1;
                    self.go_under(space, p, &h, i, k);
                }
            }
        }

        // Small patches in plate interiors merge, a pair per node at most,
        // in node order.
        for (r, &i) in active.iter().enumerate() {
            let Some((a, b)) = nodes[r].merge else { continue };
            let (a, b) = (a as usize, b as usize);
            let parts = &self.particles;
            let max = p.merge_area * 2.0 * space.area(i as usize);
            if parts.state(a) == State::Surface
                && parts.state(b) == State::Surface
                && parts.plates()[a] == parts.plates()[b]
                && parts.areas()[a] + parts.areas()[b] <= max
            {
                self.merge(space, &h, a, b);
            }
        }
        self.scratch_nodes = nodes;

        // Subduction erosion: ocean floor diving under a continent scrapes
        // its margin. A change of the leaves, scattered when next gathered.
        if p.subduction_erosion > 0.0 {
            let width = REFERENCE_NODE_KM / self.hood.spacing_km;
            for (r, &i) in active.iter().enumerate() {
                let (i, v) = (i as usize, &verdicts[r]);
                if v.kind != Boundary::Subduction {
                    continue;
                }
                let cut = p.subduction_erosion * v.conv * dt_yr * width;
                self.tectonic_m[i] = (self.tectonic_m[i] - cut).max(0.0);
                self.thickness_m[i] = (self.thickness_m[i] - cut).max(0.0);
                // Strip scraped rock from the node's surface particle columns.
                if cut > 0.0 {
                    let (idx, coef) = self.weights.of(i);
                    let states = self.particles.states();
                    let live: f64 = idx.iter().zip(coef).filter(|&(k, _)| states[*k as usize] == State::Surface).map(|(_, &c)| c).sum();
                    if live > 0.0 {
                        let targets: Vec<(usize, f64)> = idx
                            .iter()
                            .zip(coef)
                            .filter(|&(k, _)| states[*k as usize] == State::Surface)
                            .map(|(&k, &c)| (k as usize, space.area(i) * c / live))
                            .collect();
                        for (k, share_sr) in targets {
                            let pa = self.particles.areas()[k];
                            if pa <= 0.0 {
                                continue;
                            }
                            let [d, m, c] = h.bedding();
                            let (cols, [pdepth, d, m, c]) = self.particles.columns_and_attrs_mut([h.pluton_depth.index(), d, m, c]);
                            let rem = crate::columns::strip_particle_column(cols, pdepth, &mut BeddingMut::new([d, m, c]), k, cut * share_sr / pa);
                            self.col_subduction_erosion_sr_m += rem * pa;
                        }
                    }
                }
                if self.tectonic_m[i] < p.min_continental_thickness_m {
                    // The margin is gone: the slab's own floor is here. The
                    // crust the scraping didn't take moves inland onto the
                    // thickest continental neighbour of the same plate (the
                    // margin retreats; only `cut` goes down the trench).
                    let inland = space
                        .adjacent(i)
                        .filter(|&j| self.continental[j] && self.plate[j] == self.plate[i])
                        .max_by(|&a, &b| self.tectonic_m[a].total_cmp(&self.tectonic_m[b]).then(b.cmp(&a)));
                    if let Some(j) = inland {
                        let moved = (self.tectonic_m[i] - p.oceanic_thickness_m).max(0.0) * space.area(i) / space.area(j);
                        self.tectonic_m[j] += moved;
                        self.thickness_m[j] += moved;
                    }
                    self.continental[i] = false;
                    self.continental_share[i] = 0.0;
                    self.age_myr[i] = v.across_age;
                    self.tectonic_m[i] = p.oceanic_thickness_m;
                    self.thickness_m[i] = p.oceanic_thickness_m;
                    self.crust_lost_erosion += 1;
                }
            }
        }

        // The surface follows each column's change of buoyancy (isostasy
        // relaxes the rest on the next step).
        for (r, &i) in active.iter().enumerate() {
            let i = i as usize;
            let after = column_height(p, sea, self.thickness_m[i], surface_load[i], self.continental[i], self.age_myr[i]);
            elevation[i] += after - before[r];
        }
        lap(self, 10);
    }

    /// In a plate interior, two small particles of node `i`'s gather list to
    /// merge: the two smallest under `merge_area` node areas, of one crust
    /// type, within `MERGE_NEAR` node sizes of each other (lower index
    /// first).
    fn merge_pair(&self, p: &TectonicParams, i: usize, list: &[(u32, f64)], space: &Space) -> Option<(u32, u32)> {
        if p.merge_area <= 0.0 {
            return None;
        }
        let a_i = space.area(i);
        let parts = &self.particles;
        let small = |k: u32| parts.areas()[k as usize] < p.merge_area * a_i && parts.state(k as usize) == State::Surface;
        let mut best: [Option<u32>; 2] = [None, None];
        for &(k, _) in list {
            if !small(k) {
                continue;
            }
            let a = parts.areas()[k as usize];
            let key = |q: Option<u32>| q.map_or(f64::INFINITY, |q| parts.areas()[q as usize]);
            if a < key(best[0]) {
                best = [Some(k), best[0]];
            } else if a < key(best[1]) {
                best[1] = Some(k);
            }
        }
        let (a, b) = (best[0]?, best[1]?);
        let (ka, kb) = (a.min(b), a.max(b));
        let (ua, ub) = (ka as usize, kb as usize);
        let near = MERGE_NEAR * a_i.sqrt();
        (parts.crust(ua) == parts.crust(ub) && length(sub(parts.rest()[ua], parts.rest()[ub])) <= near).then_some((ka, kb))
    }

    /// Merge particle `b` into `a` (same plate and crust): areas add, the
    /// attributes are area-weighted (crust volume conserved), the position
    /// is the area-weighted centroid. `b` is removed.
    pub(super) fn merge(&mut self, space: &Space, h: &Handles, a: usize, b: usize) {
        let (bed_a, bed_b) = (self.particle_bedding(a), self.particle_bedding(b));
        let parts = &mut self.particles;
        let (wa, wb) = (parts.areas()[a], parts.areas()[b]);
        let sum = wa + wb;
        let col_before = parts.columns().depth(a) as f64 * wa + parts.columns().depth(b) as f64 * wb;
        for attr in [
            h.thickness.index(),
            h.tectonic.index(),
            h.load.index(),
            h.age.index(),
            h.pluton_share.index(),
            h.pluton_depth.index(),
        ] {
            let [col] = parts.attrs_mut([attr]);
            col[a] = (col[a] * wa + col[b] * wb) / sum;
        }
        BeddingMut::new(parts.attrs_mut(h.bedding())).with(a, |x| *x = Bedding::merged(bed_a, wa, bed_b, wb));
        // Conserve rock-column volume: scale `a`'s layers by wa/sum and stack
        // `b`'s layers scaled by wb/sum.
        let mut a_layers: Vec<sim_space::columns::RockLayer> = parts.columns().get(a).to_vec();
        let fa = (wa / sum) as f32;
        for l in &mut a_layers {
            l.thickness *= fa;
        }
        a_layers.retain(|l| l.thickness > 1e-6);
        let b_layers: Vec<sim_space::columns::RockLayer> = parts.columns().get(b).to_vec();
        parts.columns_mut().set_column(a, &a_layers);
        crate::columns::stack_layers_onto(parts.columns_mut(), &b_layers, a, wb / sum);
        let col_after = parts.columns().depth(a) as f64 * sum;
        self.col_merge_delta_sr_m += col_after - col_before;

        let centre = add(scale(parts.rest()[a], wa), scale(parts.rest()[b], wb));
        parts.set_rest(a, centre);
        parts.areas_mut()[a] = sum;
        parts.set_state(b, State::Dead);
        self.rest_leaf[a] = space.locate(self.particles.rest()[a]) as u32;
        self.merged += 1;
    }

    /// Surface particle `k` in leaf `i` leaves the surface: ocean floor goes
    /// under and rides on as a slab; continent is consumed, and
    /// `collision_thickening` of its crust (all of it by default: volume
    /// conserved) waits to thicken leaf `i`.
    pub(super) fn go_under(&mut self, space: &Space, p: &TectonicParams, h: &Handles, i: usize, k: usize) {
        if self.particles.state(k) != State::Surface {
            return;
        }
        let (a, b) = (self.plate[i] as usize, self.particles.plates()[k] as usize);
        let area = self.particles.areas()[k];
        let col_vol_sr_m = self.particles.columns().depth(k) as f64 * area;
        let bedding = &sim_detail::tables::strata().bedding;
        let loser_dip = self.particle_bedding(k).dip_at(0.0, bedding);
        self.crust_events.push((false, i as u32, b as u16));
        if self.particles.crust(k) == CrustType::Continental {
            let vol = p.collision_thickening * self.particles.attr(h.tectonic)[k] * area;
            self.pending_m[i] += vol / space.area(i);
            // Stack loser's rock column layers onto the winner's surface particles at node `i` (§4.1).
            let mut stacked_sr_m = 0.0f64;
            if col_vol_sr_m > 0.0 && p.collision_thickening > 0.0 {
                let loser_layers: Vec<sim_space::columns::RockLayer> = self.particles.columns().get(k).to_vec();
                let (idx, coef) = self.weights.of(i);
                let states = self.particles.states();
                let live: f64 = idx
                    .iter()
                    .zip(coef)
                    .filter(|&(&w, _)| w as usize != k && states[w as usize] == State::Surface)
                    .map(|(_, &c)| c)
                    .sum();
                if live > 0.0 {
                    let targets: Vec<(usize, f64)> = idx
                        .iter()
                        .zip(coef)
                        .filter(|&(&w, _)| w as usize != k && states[w as usize] == State::Surface)
                        .map(|(&w, &c)| (w as usize, c / live))
                        .collect();
                    for (w, share) in targets {
                        let wa = self.particles.areas()[w];
                        if wa <= 0.0 {
                            continue;
                        }
                        let scale_f = p.collision_thickening * share * area / wa;
                        let added = crate::columns::stack_layers_onto(self.particles.columns_mut(), &loser_layers, w, scale_f);
                        BeddingMut::new(self.particles.attrs_mut(h.bedding())).with(w, |x| x.bury(added, loser_dip, bedding));
                        stacked_sr_m += added * wa;
                    }
                }
            }
            self.col_collision_stacked_sr_m += stacked_sr_m;
            self.col_removed_slab_sr_m += (col_vol_sr_m - stacked_sr_m).max(0.0);
            if stacked_sr_m > col_vol_sr_m {
                self.col_merge_delta_sr_m += stacked_sr_m - col_vol_sr_m;
            }
            self.particles.set_state(k, State::Dead);
            self.crust_lost_collision += 1;
            self.plates[a].colliding += 1;
            self.plates[b].colliding += 1;
        } else {
            self.col_removed_slab_sr_m += col_vol_sr_m;
            self.particles.set_state(k, State::Subducting { since: self.ticks });
            self.particles.attr_mut(h.slab_m)[k] = 0.0;
            self.particles.attr_mut(h.slab_myr)[k] = 0.0;
            self.subducted_acc_sr += area;
            self.plates[b].subducting += 1;
        }
    }

    /// The plate of the nearest surface particle within two hops of node
    /// `i`, among the plates it looks at (ties: lower plate, then lower
    /// particle); the node's old plate if none.
    fn nearest_plate(&self, c: &Ctx, i: usize) -> u16 {
        let x = c.space.sample_pos(i);
        let mut best: Option<(f64, u16, u32)> = None;
        let (cands, nc) = self.candidates(i);
        let (plates, rest) = (self.particles.plates(), self.particles.rest());
        for &a in &cands[..nc] {
            let q = mat3_apply_t(&c.rot[a as usize], x);
            for (j, _) in c.space.rings(c.space.locate(q), 2) {
                for &k in c.bins.of(j) {
                    if plates[k as usize] != a {
                        continue;
                    }
                    let cand = (length(sub(q, rest[k as usize])), a, k);
                    if best.is_none_or(|b| cand < b) {
                        best = Some(cand);
                    }
                }
            }
        }
        best.map_or(self.plate[i], |b| b.1)
    }

    /// Uplift from the boundaries: convergence times the setting's gain,
    /// plus crust waiting to be accreted, spread into belts of
    /// `orogen_width_km`; then the plumes' volcanism.
    pub(super) fn boundary_uplift(&mut self, space: &Space, p: &TectonicParams, dt_yr: f64, uplift: &mut [f64]) {
        let n = space.len();
        let release = 1.0 - (-dt_yr / (p.accretion_myr * 1e6).max(1.0)).exp_d();
        let width = REFERENCE_NODE_KM / self.hood.spacing_km;
        let mut raw = vec![0.0; n];
        let (boundary, conv) = (&self.boundary, &self.convergence_m_yr);
        raw.par_iter_mut().zip(self.pending_m.par_iter_mut()).enumerate().for_each(|(i, (out, pending))| {
            let gain = match boundary[i] {
                Boundary::Collision => p.collision_uplift,
                Boundary::Subduction => p.andean_uplift,
                Boundary::IslandArc => p.island_arc_uplift,
                _ => 0.0,
            };
            let r = *pending * release;
            *pending -= r;
            *out = conv[i] * gain * width + r / dt_yr;
        });
        space.smooth(&mut raw, belt_passes(p.orogen_width_km, self.hood.spacing_km));
        for ((u, r), v) in uplift.iter_mut().zip(&raw).zip(&self.volcanic_m_yr) {
            *u = r + v;
        }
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
                self.continental_share[i] = 1.0;
                self.crust_gained_arc += 1;
            }
        }
    }

    /// Connected pieces of the leaves' plates (edge neighbours, same
    /// plate): each leaf's piece, and each piece's plate and area fraction.
    pub(super) fn plate_pieces(&self, space: &Space) -> (Vec<u32>, Vec<(u16, f64)>) {
        let n = space.len();
        let total: f64 = space.areas().iter().sum();
        let mut piece = vec![u32::MAX; n];
        let mut pieces = Vec::new();
        let mut stack = Vec::new();
        for s in 0..n {
            if piece[s] != u32::MAX {
                continue;
            }
            let id = pieces.len() as u32;
            let mut a = 0.0;
            piece[s] = id;
            stack.push(s);
            while let Some(i) = stack.pop() {
                a += space.area(i);
                for j in space.adjacent(i) {
                    if piece[j] == u32::MAX && self.plate[j] == self.plate[i] {
                        piece[j] = id;
                        stack.push(j);
                    }
                }
            }
            pieces.push((self.plate[s], a / total));
        }
        (piece, pieces)
    }

    /// Plate soup guard: pieces of plates that are too small
    /// (`min_plate_area_fraction` for a whole plate,
    /// `min_plate_fragment_fraction` for a detached piece) join the
    /// neighbouring plate they share the most edges with. Their leaves and
    /// the surface particles in them change plate (frame positions
    /// re-expressed in the new plate's frame, so nothing moves), and the
    /// nodes around them are gathered again next tick.
    pub(super) fn merge_fragments(&mut self, space: &Space, p: &TectonicParams) {
        if p.min_plate_area_fraction <= 0.0 && p.min_plate_fragment_fraction <= 0.0 {
            return;
        }
        self.ensure_cache(space.len());
        for _ in 0..4 {
            let (piece, pieces) = self.plate_pieces(space);
            let mut largest = vec![u32::MAX; self.plates.len()];
            for (k, &(a, f)) in pieces.iter().enumerate() {
                let l = &mut largest[a as usize];
                if *l == u32::MAX || f > pieces[*l as usize].1 {
                    *l = k as u32;
                }
            }
            let small = |k: usize| {
                let (a, f) = pieces[k];
                if largest[a as usize] == k as u32 { f < p.min_plate_area_fraction } else { f < p.min_plate_fragment_fraction }
            };
            // Edge contacts of each small piece with other plates.
            let mut contacts: Vec<Vec<(u16, u32)>> = vec![Vec::new(); pieces.len()];
            for (i, &k) in piece.iter().enumerate() {
                let k = k as usize;
                if !small(k) {
                    continue;
                }
                for j in space.adjacent(i) {
                    let b = self.plate[j];
                    if b != self.plate[i] {
                        match contacts[k].iter_mut().find(|c| c.0 == b) {
                            Some(c) => c.1 += 1,
                            None => contacts[k].push((b, 1)),
                        }
                    }
                }
            }
            let target: Vec<Option<u16>> = contacts
                .iter()
                .map(|c| c.iter().max_by(|x, y| x.1.cmp(&y.1).then(y.0.cmp(&x.0))).map(|c| c.0))
                .collect();
            if target.iter().all(Option::is_none) {
                return;
            }
            let rot = self.rotations();
            let pos = self.particles.world_positions(&rot);
            let mut moved = 0usize;
            for (q, &x) in pos.iter().enumerate() {
                if self.particles.state(q) != State::Surface {
                    continue;
                }
                let i = space.locate(x);
                let a = self.particles.plates()[q];
                let Some(b) = target[piece[i] as usize] else { continue };
                if a != self.plate[i] {
                    continue; // hidden crust of a third plate stays its own
                }
                self.particles.set_plate(q, b);
                let rest = to_rest(&rot[b as usize], x);
                self.particles.set_rest(q, rest);
                if q < self.rest_leaf.len() {
                    self.rest_leaf[q] = space.locate(self.particles.rest()[q]) as u32;
                }
                moved += 1;
            }
            for (i, &k) in piece.iter().enumerate() {
                if let Some(b) = target[k as usize] {
                    self.plate[i] = b;
                    let hood: &[u32] = if self.hood.off.len() == space.len() + 1 { self.hood.of(i) } else { &[] };
                    for &j in std::iter::once(&(i as u32)).chain(hood) {
                        let j = j as usize;
                        self.cache.multi[j] = true;
                        let r = &mut self.cache.reach[j];
                        if !r.contains(&b)
                            && let Some(slot) = r.iter_mut().find(|s| **s == NO_PLATE)
                        {
                            *slot = b;
                            r.sort_unstable();
                        }
                    }
                    if self.cache.win_plate[i] != NO_PLATE {
                        self.cache.win_plate[i] = b;
                    }
                }
            }
            self.fragments_merged += target.iter().filter(|t| t.is_some()).count() as u64;
            if moved == 0 {
                return;
            }
        }
    }

    /// Plate `b` joins plate `a` (fusing, or accretion of a consumed
    /// plate's remnant): every particle of `b`, slabs included, is
    /// re-expressed in `a`'s frame (so nothing moves), `b`'s leaves become
    /// `a`'s, and `a` takes the area-weighted mean of their motions
    /// (nearly equal when they fuse, so the step is small). `b` is left
    /// without crust.
    pub(super) fn fuse_into(&mut self, space: &Space, b: usize, a: usize, area_a: f64, area_b: f64) {
        self.ensure_cache(space.len());
        let (ra, rb) = (self.plates[a].rotation, self.plates[b].rotation);
        for q in 0..self.particles.len() {
            if !self.particles.is_alive(q) || self.particles.plates()[q] as usize != b {
                continue;
            }
            let x = mat3_apply(&rb, self.particles.rest()[q]);
            let rest = to_rest(&ra, x);
            self.particles.set_plate(q, a as u16);
            self.particles.set_rest(q, rest);
            if q < self.rest_leaf.len() {
                self.rest_leaf[q] = space.locate(rest) as u32;
            }
        }
        for k in &mut self.plate {
            if *k as usize == b {
                *k = a as u16;
            }
        }
        self.cache.replace_plate(b as u16, a as u16);
        let wa = area_a / (area_a + area_b).max(1e-300);
        let mix = |x: V3, y: V3| add(scale(x, wa), scale(y, 1.0 - wa));
        let (pa, pb) = (self.plates[a].clone(), self.plates[b].clone());
        self.plates[a].omega = mix(pa.omega, pb.omega);
        self.plates[a].omega_next = mix(pa.omega_next, pb.omega_next);
        self.plates[b].omega = [0.0; 3];
        self.plates[b].omega_next = [0.0; 3];
        self.plates[b].omega_step = [0.0; 3];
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
        self.cache.add_plate(k as u16, new_id);
    }

    /// Each particle's total crustal thickness, m (parallel to `particles`).
    pub fn particle_thickness_m(&self) -> &[f64] {
        self.particles.attr(self.handles().thickness)
    }

    /// Each particle's tectonic thickness, m (parallel to `particles`).
    pub fn particle_tectonic_m(&self) -> &[f64] {
        self.particles.attr(self.handles().tectonic)
    }

    /// Each particle's crust age, Myr (parallel to `particles`).
    pub fn particle_age_myr(&self) -> &[f64] {
        self.attr_named(3)
    }

    /// The beds of particle `k`.
    pub fn particle_bedding(&self, k: usize) -> Bedding {
        Bedding { old_dip: self.attr_named(8)[k], cover_m: self.attr_named(13)[k], cover_dip: self.attr_named(14)[k] }
    }

    /// Give the particles of an old save the attributes it lacks.
    pub(crate) fn restore_attrs(&mut self) {
        declare_attrs(&mut self.particles);
    }

    /// The particles as a save from before the cover has them.
    #[cfg(test)]
    pub(crate) fn forget_cover(&mut self) {
        self.particles.truncate_attrs(13);
    }

    /// Dip of each particle's beds under the cover, radians; what shows is
    /// [`Bedding::dip_at`].
    pub fn particle_bedding_dip_rad(&self) -> &[f64] {
        self.attr_named(8)
    }

    /// Each particle's bedding strike in the plate's rest frame, radians.
    pub fn particle_bedding_strike_rad(&self) -> &[f64] {
        self.attr_named(9)
    }

    /// Each particle's dominant joint strike in the plate's rest frame, radians.
    pub fn particle_joint_strike_rad(&self) -> &[f64] {
        self.attr_named(10)
    }

    /// Each particle's granite pluton area share at depth, 0–1 (0e E2).
    pub fn particle_pluton_share(&self) -> &[f64] {
        self.attr_named(11)
    }

    /// Each particle's depth below surface to the pluton roof, m (0e E2).
    pub fn particle_pluton_depth_m(&self) -> &[f64] {
        self.attr_named(12)
    }

    /// Set pluton share (0–1) and roof depth (m) on particle `k`.
    pub fn set_particle_pluton(&mut self, k: usize, share: f64, depth_m: f64) {
        let h = self.handles();
        self.particles.attr_mut(h.pluton_share)[k] = share.clamp(0.0, 1.0);
        self.particles.attr_mut(h.pluton_depth)[k] = depth_m.max(0.0);
    }

    /// One tectonic attribute's values, by its place in `ATTRS` (looking up
    /// that one name, not all of `handles()`).
    fn attr_named(&self, k: usize) -> &[f64] {
        self.particles.attr(self.particles.attr_handle::<One>(ATTRS[k]).expect("tectonic particle attribute"))
    }

    pub(crate) fn particle_handles_public(&self) -> Handles {
        self.handles()
    }

    /// Gather particle list and weights for crust-grid node `node`.
    pub(crate) fn weights_of_node(&self, node: usize) -> (&[u32], &[f64]) {
        if node < self.weights.len.len() {
            self.weights.of(node)
        } else {
            (&[], &[])
        }
    }

    /// Highest-weight live surface particle contributing to crust-grid node `node`.
    pub(crate) fn dominant_particle_of_node(&self, node: usize) -> Option<usize> {
        let (idx, coef) = self.weights_of_node(node);
        let states = self.particles.states();
        let mut best: Option<(usize, f64)> = None;
        for (&k, &c) in idx.iter().zip(coef) {
            let ku = k as usize;
            if ku < states.len() && states[ku] == State::Surface && best.is_none_or(|(_, bc)| c > bc) {
                best = Some((ku, c));
            }
        }
        best.map(|(k, _)| k)
    }

    /// Plume volcanism rate at crust-grid node `node`, m/yr.
    pub(crate) fn volcanic_m_yr_at(&self, node: usize) -> f64 {
        self.volcanic_m_yr.get(node).copied().unwrap_or(0.0)
    }

    /// Convergence tectonic uplift rate at crust-grid node `node`, m/yr.
    pub fn tectonic_uplift_at(&self, node: usize) -> f64 {
        self.tectonic_uplift.get(node).copied().unwrap_or(0.0)
    }

    /// Implicit basement thickness of particle `k`, m (`thickness_m - sum(layers)`).
    pub fn particle_basement_m(&self, k: usize) -> f64 {
        (self.particle_thickness_m()[k] - self.particles.columns().depth(k) as f64).max(0.0)
    }

    /// Set bedding dip, bedding strike, and joint strike (radians) on particle `k`.
    pub(crate) fn set_particle_orientation(&mut self, k: usize, dip_rad: f64, strike_rad: f64, joint_rad: f64) {
        let h = self.handles();
        self.particles.attr_mut(h.bedding_dip)[k] = dip_rad;
        self.particles.attr_mut(h.bedding_strike)[k] = strike_rad;
        self.particles.attr_mut(h.joint_strike)[k] = joint_rad;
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
        self.cache.add_plate(k as u16, new_id);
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
        self.rest_leaf.clear();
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
    Handles {
        thickness: get(0),
        tectonic: get(1),
        load: get(2),
        age: get_myr(3),
        slab_m: get(4),
        slab_myr: get_myr(5),
        hidden_myr: get_myr(6),
        hidden_tick: parts.attr_handle::<One>(ATTRS[7]).expect("tectonic particle attribute"),
        bedding_dip: parts.attr_handle::<One>(ATTRS[8]).expect("tectonic particle attribute"),
        bedding_strike: parts.attr_handle::<One>(ATTRS[9]).expect("tectonic particle attribute"),
        joint_strike: parts.attr_handle::<One>(ATTRS[10]).expect("tectonic particle attribute"),
        pluton_share: parts.attr_handle::<One>(ATTRS[11]).expect("tectonic particle attribute"),
        pluton_depth: get(12),
        cover: get(13),
        cover_dip: parts.attr_handle::<One>(ATTRS[14]).expect("tectonic particle attribute"),
    }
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
