//! Dynamic rock columns, rock mass budget, sub-grid depth exposure, and
//! rest-frame narrow bodies (0e Step E2; `docs/port-plan-0d0e.md` §4.1).
//!
//! Rock layers live on crust particles (`Tectonics::particles.columns()`) so
//! they ride with plates; loose cover (`core:regolith` + `core:regolith_mix_*`)
//! lives on leaves. The basement below the stored layers is implicit
//! (`thickness_m - sum(layers)`).

use crate::bedding::BeddingMut;
use serde::{Deserialize, Serialize};
use sim_detail::geology::{Composition, core_materials};
use sim_detail::tables::MaterialId;
use sim_space::columns::{ColumnAccess, Columns, RockLayer};
use sim_space::particles::State;

use crate::dmath::DetMath;
use crate::geom::{V3, cross, dot, normalize, scale};
use crate::noise::{Noise, smoothstep};
use crate::tectonics::Boundary;
use crate::world::World;

/// Accounting of stored rock-column and loose-cover (regolith) volume (m³)
/// across every source and sink (§4.1):
///
/// ```text
/// current_column_m3 + current_regolith_m3 == expected_total_m3()
/// ```
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RockMassBudget {
    /// Stored particle-column volume at initialisation, m³.
    pub initial_column_m3: f64,
    /// Loose regolith volume at initialisation, m³.
    pub initial_regolith_m3: f64,
    /// Bedrock weathered into regolith from the implicit basement, m³.
    pub basement_weathered_m3: f64,
    /// Bedrock stripped from the implicit basement by erosion (reported; does
    /// not remove stored column volume), m³.
    pub basement_stripped_m3: f64,
    /// Rock stripped from stored particle columns by erosion, m³.
    pub column_stripped_m3: f64,
    /// Loose regolith removed by erosion, m³.
    pub regolith_eroded_m3: f64,
    /// Sediment deposited onto leaves (fluvial, alluvial, marine, hillslope), m³.
    pub deposited_m3: f64,
    /// Sediment carried to the deep ocean (diagnostic sink outside surface), m³.
    pub deep_ocean_m3: f64,
    /// Loose regolith lithified into stored particle rock layers (internal transfer), m³.
    pub lithified_m3: f64,
    /// Dust lifted from leaves by wind, m³.
    pub dust_lifted_m3: f64,
    /// Dust dropped onto leaves by wind, m³.
    pub dust_deposited_m3: f64,
    /// Rock and regolith excavated by impact craters, m³.
    pub impact_excavated_m3: f64,
    /// Impact melt and breccia added by craters (columns + regolith), m³.
    pub impact_added_m3: f64,
    /// Volcanic rock layers added by plumes and arcs, m³.
    pub volcanism_m3: f64,
    /// Loser column volume stacked onto winner particles in continental collisions (internal transfer), m³.
    pub collision_stacked_m3: f64,
    /// Column volume lost to subduction erosion at trenches, m³.
    pub subduction_erosion_m3: f64,
    /// Column volume removed when particles subduct or die, m³.
    pub removed_slab_m3: f64,
    /// Column volume lost to the mantle at the base, where the crust became
    /// thinner than the column (delamination, lower-crustal flow), m³.
    #[serde(default)]
    pub base_lost_m3: f64,
    /// Glacial till deposited (0 until G2), m³.
    pub till_m3: f64,
    /// Glacial outwash deposited (0 until G2), m³.
    pub outwash_m3: f64,
    /// Ice-rafted / calved rock lost to sea (0 until G2), m³.
    pub calving_m3: f64,
    /// Accounting delta from tree refinement remaps and f32 column rounding, m³.
    pub remap_delta_m3: f64,
}

impl RockMassBudget {
    /// Expected `current_column_m3 + current_regolith_m3` from all sources and sinks.
    /// (`dust_lifted_m3`, `dust_deposited_m3`, `deep_ocean_m3`, `lithified_m3`,
    /// `collision_stacked_m3`, and `basement_stripped_m3` are diagnostic fluxes
    /// already included in surface/internal transfers above.)
    pub fn expected_total_m3(&self) -> f64 {
        self.initial_column_m3
            + self.initial_regolith_m3
            + self.basement_weathered_m3
            + self.deposited_m3
            + self.impact_added_m3
            + self.volcanism_m3
            + self.till_m3
            + self.outwash_m3
            + self.remap_delta_m3
            - self.column_stripped_m3
            - self.regolith_eroded_m3
            - self.impact_excavated_m3
            - self.subduction_erosion_m3
            - self.removed_slab_m3
            - self.base_lost_m3
            - self.calving_m3
    }

    /// Signed residual `actual - expected`, m³.
    pub fn residual_m3(&self, actual_total_m3: f64) -> f64 {
        actual_total_m3 - self.expected_total_m3()
    }

    /// Reference volume scale for relative residual checks, m³.
    pub fn scale_m3(&self) -> f64 {
        (self.initial_column_m3
            + self.initial_regolith_m3
            + self.volcanism_m3
            + self.deposited_m3
            + self.column_stripped_m3
            + self.removed_slab_m3)
            .max(1.0)
    }
}

/// One node's ask of one particle's column in `update_tectonic_columns`.
#[derive(Clone, Copy)]
pub(crate) struct TecReq {
    k: u32,
    /// Volcanic layer thickness, m (0 = none) and its material.
    volc: f32,
    material: u16,
    /// Orogenic uplift on the particle, m (0 = none).
    orogen: f64,
}

/// Buffers `update_tectonic_columns` keeps between ticks.
#[derive(Clone, Default)]
pub(crate) struct TecScratch {
    reqs: Vec<TecReq>,
    sorted: Vec<TecReq>,
    start: Vec<u32>,
}

/// Exposed bedrock at one leaf, sampled at the leaf's sub-grid depth below the
/// particles' mean surface (0e §4.1; L1 #36, #38, #40).
#[derive(Clone, Copy, Debug)]
pub struct ExposedRock {
    pub material: MaterialId,
    /// Deposition or intrusion age of the exposed layer, Myr.
    pub layer_age_myr: f64,
    /// Age since formation/exposure (`world_time_myr - layer_age_myr`, L1 #36), Myr.
    pub exposure_age_myr: f64,
    /// Depth of the leaf surface below the crust node's mean surface, m.
    pub depth_below_mean_m: f64,
    /// True if the exposed rock is the implicit basement (or an intruded pluton).
    pub is_basement: bool,
    pub bedding_dip_rad: f64,
    pub bedding_strike_rad: f64,
    pub joint_strike_rad: f64,
}

/// Push a rock layer onto particle `k`, coalescing with the top layer when the
/// material matches and ages are within 5 Myr so continuous deposition or
/// volcanism does not saturate the 24-slot column cap.
pub fn push_rock_layer(cols: &mut impl ColumnAccess<RockLayer>, k: usize, layer: RockLayer) {
    if layer.thickness <= 1e-6 || !layer.thickness.is_finite() {
        return;
    }
    let col = cols.column(k);
    if let Some(&top) = col.last()
        && top.material == layer.material
        && (top.age - layer.age).abs() <= 5.0
    {
        let merged = RockLayer {
            material: top.material,
            beds: sim_space::columns::Beds::mix(top.beds, top.thickness, layer.beds, layer.thickness),
            thickness: top.thickness + layer.thickness,
            age: (top.age * top.thickness + layer.age * layer.thickness) / (top.thickness + layer.thickness),
        };
        // Replace top in place via erode + push_top (fast, no compaction).
        cols.erode_column(k, top.thickness, |_| {});
        cols.push_layer(k, merged);
        return;
    }
    cols.push_layer(k, layer);
}

/// Deposit sediment or lava on particle `k`. It joins a layer of its own rock
/// that lies under less than `formation_m` of other rock, so a short change of
/// setting, or two sources taking turns, leaves one bed of each rock and not a
/// stack of films. A new rock ends the old formation once it is `formation_m`
/// thick. The measure is metres of rock, so the step length doesn't matter.
pub fn deposit_layer(cols: &mut impl ColumnAccess<RockLayer>, k: usize, layer: RockLayer, formation_m: f32) {
    if layer.thickness <= 1e-6 || !layer.thickness.is_finite() {
        return;
    }
    let col = cols.column(k);
    let mut over = 0.0f32;
    let mut like = None;
    for (j, l) in col.iter().enumerate().rev() {
        if over >= formation_m {
            break;
        }
        if l.material == layer.material {
            like = Some(j);
            break;
        }
        over += l.thickness;
    }
    match like {
        Some(j) if j + 1 < col.len() => {
            let mut out = col.to_vec();
            let l = &mut out[j];
            let t = l.thickness + layer.thickness;
            l.beds = sim_space::columns::Beds::mix(l.beds, l.thickness, layer.beds, layer.thickness);
            l.age = (l.age * l.thickness + layer.age * layer.thickness) / t;
            l.thickness = t;
            cols.set_layers(k, &out);
        }
        _ => push_rock_layer(cols, k, layer),
    }
}

/// Take what is over `crust_m` off the bottom of particle `k`'s column: the
/// crust loses its root from below, first the implicit basement, then the
/// lowest layers. Returns the thickness lost, m.
pub fn trim_column_base(cols: &mut impl ColumnAccess<RockLayer>, k: usize, crust_m: f64) -> f64 {
    let col = cols.column(k);
    let depth: f32 = col.iter().map(|l| l.thickness).sum();
    let mut over = depth - crust_m.max(0.0) as f32;
    if over <= 0.0 || !over.is_finite() {
        return 0.0;
    }
    let whole = col.iter().take_while(|l| { let gone = l.thickness <= over; if gone { over -= l.thickness; } gone }).count();
    let mut out = col[whole..].to_vec();
    if let Some(l) = out.first_mut() {
        l.thickness -= over;
    }
    let left: f32 = out.iter().map(|l| l.thickness).sum();
    cols.set_layers(k, &out);
    (depth - left) as f64
}

/// Strip `depth_m` of bedrock from the top of particle `k`'s column, lowering
/// `pluton_depth[k]` by the full stripped thickness. Returns the thickness
/// actually removed from stored layers (m); any remainder came from the
/// implicit basement.
pub fn strip_particle_column(
    cols: &mut impl ColumnAccess<RockLayer>,
    pluton_depth: &mut [f64],
    beds: &mut BeddingMut,
    k: usize,
    depth_m: f64,
) -> f64 {
    strip_particle_column_at(cols, pluton_depth, beds, k, k, depth_m)
}

/// [`strip_particle_column`] with the particle's `pluton_depth` and beds at
/// index `pd` of the slice (a run of the particles' values, for a run of their columns).
pub fn strip_particle_column_at(
    cols: &mut impl ColumnAccess<RockLayer>,
    pluton_depth: &mut [f64],
    beds: &mut BeddingMut,
    pd: usize,
    k: usize,
    depth_m: f64,
) -> f64 {
    if depth_m <= 0.0 || !depth_m.is_finite() {
        return 0.0;
    }
    let removed = cols.erode_column(k, depth_m as f32, |_| {}) as f64;
    beds.with(pd, |b| b.strip(depth_m));
    if let Some(p) = pluton_depth.get_mut(pd) {
        *p = (*p - depth_m).max(0.0);
    }
    removed
}

/// Stack scaled copies of `src_layers` (bottom-to-top) onto particle `dst`.
/// Returns total thickness added (m).
pub fn stack_layers_onto(cols: &mut Columns<RockLayer>, src_layers: &[RockLayer], dst: usize, scale_factor: f64) -> f64 {
    if scale_factor <= 0.0 || src_layers.is_empty() {
        return 0.0;
    }
    let mut added = 0.0;
    for &l in src_layers {
        let t = (l.thickness as f64 * scale_factor) as f32;
        if t > 1e-6 {
            push_rock_layer(cols, dst, RockLayer { material: l.material, beds: l.beds, thickness: t, age: l.age });
            added += t as f64;
        }
    }
    added
}

/// Metamorphose layers buried deeper than `min_depth_m` from the top of
/// particle `k`'s column during orogeny.
pub fn metamorphose_deep_layers(cols: &mut impl ColumnAccess<RockLayer>, k: usize, min_depth_m: f32) {
    let m = core_materials();
    let src: Vec<RockLayer> = cols.column(k).to_vec();
    if src.is_empty() {
        return;
    }
    let mut changed = false;
    let mut out = src.clone();
    let mut depth = 0.0f32;
    for idx in (0..out.len()).rev() {
        let mat = MaterialId(out[idx].material);
        if depth >= min_depth_m {
            let next = if mat == m.mudstone || mat == m.red_shale || mat == m.green_shale || mat == m.interbeds {
                Some(m.schist)
            } else if mat == m.cross_sandstone || mat == m.basal_sandstone || mat == m.tilted_sandstone {
                Some(m.quartzite)
            } else if mat == m.peat {
                Some(m.coal)
            } else if mat == m.till {
                Some(m.tillite)
            } else {
                None
            };
            if let Some(nm) = next {
                out[idx].material = nm.0;
                changed = true;
            }
        }
        depth += out[idx].thickness;
    }
    if changed {
        cols.set_layers(k, &out);
    }
}

/// Choose the lithified rock material for buried loose sediment by setting (§4.1).
#[allow(clippy::too_many_arguments)]
pub fn lithify_material(
    elev_m: f64,
    sea_m: f64,
    temp_c: f64,
    rain_m_yr: f64,
    basin: bool,
    mix: [f64; 4],
    is_peat: bool,
    is_till: bool,
) -> MaterialId {
    let m = core_materials();
    if is_peat {
        return m.coal;
    }
    if is_till {
        return m.tillite;
    }
    let s = &sim_detail::tables::strata().sediment;
    if mix[3] > s.evaporite_salt || (basin && rain_m_yr < s.evaporite_rain_m_yr && elev_m > sea_m) {
        return m.evaporite;
    }
    if elev_m <= sea_m {
        if elev_m > sea_m - s.shelf_depth_m && temp_c > s.limestone_temp_c {
            return m.massive_limestone;
        }
        return m.mudstone;
    }
    if mix[1] + mix[2] > mix[0] {
        m.cross_sandstone
    } else {
        m.mudstone
    }
}

/// Deterministic rest-frame field in `[0, 1]` for granite pluton stocks (~35 km scale).
/// Depends only on `(world_seed, rest_pos)`, so it is identical on every tree and view.
pub fn pluton_field(world_seed: u32, rest: V3) -> f64 {
    let n = Noise::new(world_seed ^ 0x504c_5554); // "PLUT"
    // Unit-sphere frequency ~180 => wavelength ~35 km on Earth.
    let v = n.fbm(scale(rest, 180.0), 3);
    // fbm(3) sits roughly in [-0.75, 0.75]; map smoothly to [0, 1].
    (0.5 + 0.7 * v).clamp(0.0, 1.0)
}

/// Deterministic rest-frame field in `[0, 1]` for narrow quartzite ridges
/// elongated along `strike_rad` (~15 km across, ~60 km along).
pub fn quartzite_field(world_seed: u32, rest: V3, strike_rad: f64) -> f64 {
    let n = Noise::new(world_seed ^ 0x5154_5a52); // "QTZR"
    // Local tangent basis at `rest`.
    let up = if rest[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let east = normalize(cross(up, rest));
    let north = cross(rest, east);
    let (s, c) = (strike_rad.sin_d(), strike_rad.cos_d());
    let along = [east[0] * s + north[0] * c, east[1] * s + north[1] * c, east[2] * s + north[2] * c];
    let across = [east[0] * c - north[0] * s, east[1] * c - north[1] * s, east[2] * c - north[2] * s];
    let q = [
        dot(rest, along) * 100.0 + rest[0] * 100.0,
        dot(rest, across) * 380.0 + rest[1] * 100.0,
        rest[2] * 220.0,
    ];
    let v = n.fbm(q, 2);
    (0.5 + 0.8 * v).clamp(0.0, 1.0)
}

/// Sample the rock exposed at `depth_m` below the top of particle `k`'s column,
/// applying rest-frame narrow bodies (granite plutons and quartzite ridges).
#[allow(clippy::too_many_arguments)]
pub fn sample_particle_at_depth(
    cols: &Columns<RockLayer>,
    k: usize,
    depth_m: f64,
    continental: bool,
    crust_age_myr: f64,
    pluton_share: f64,
    pluton_depth_m: f64,
    strike_rad: f64,
    rest: V3,
    world_seed: u32,
) -> (MaterialId, f64, bool) {
    let m = core_materials();
    let d = depth_m.max(0.0);

    // Intruded granite pluton exposed once erosion or canyon depth reaches its roof.
    if continental && pluton_share > 0.0 && d >= pluton_depth_m && pluton_field(world_seed, rest) < pluton_share {
        return (m.granite, crust_age_myr * 0.5, true);
    }

    let layers = cols.get(k);
    let mut acc = 0.0f64;
    for l in layers.iter().rev() {
        acc += l.thickness as f64;
        if d < acc {
            let mat = MaterialId(l.material);
            if mat == m.schist && quartzite_field(world_seed, rest, strike_rad) < 0.18 {
                return (m.quartzite, l.age as f64, false);
            }
            return (mat, l.age as f64, false);
        }
    }

    // Implicit basement below all stored layers.
    if !continental {
        let mat = if crust_age_myr < 5.0 { m.fresh_basalt } else { m.tilted_basalt };
        return (mat, crust_age_myr, true);
    }
    let eff_pluton = pluton_share.max(0.25);
    if pluton_field(world_seed, rest) < eff_pluton {
        (m.granite, crust_age_myr, true)
    } else if quartzite_field(world_seed, rest, strike_rad) < 0.18 {
        (m.quartzite, crust_age_myr, true)
    } else {
        (m.schist, crust_age_myr, true)
    }
}

/// [`sample_particle_at_depth`] for the drawn colour only: where the rock
/// comes from a threshold on a rest-frame field (granite pluton, quartzite
/// ridge), the threshold is a ramp `softness` wide (field units), so the
/// answer is a share of each rock, 1 at one side and 0 at the other, instead
/// of a hard edge. Shares sum to 1; the depth gate and the layers stay hard.
/// The sim itself keeps the single rock of [`sample_particle_at_depth`].
#[allow(clippy::too_many_arguments)]
pub fn sample_particle_shares(
    cols: &Columns<RockLayer>,
    k: usize,
    depth_m: f64,
    continental: bool,
    crust_age_myr: f64,
    pluton_share: f64,
    pluton_depth_m: f64,
    strike_rad: f64,
    rest: V3,
    world_seed: u32,
    softness: f64,
) -> [(MaterialId, f64); 3] {
    let m = core_materials();
    let d = depth_m.max(0.0);
    let s = softness.max(1e-6);
    // 1 where `field` is under `edge`, ramping over `2 s`.
    let below = |field: f64, edge: f64| 1.0 - smoothstep(edge - s, edge + s, field);
    let mut out = [(m.schist, 0.0), (m.schist, 0.0), (m.schist, 0.0)];
    let mut left = 1.0;
    let mut n = 0;
    let mut push = |mat: MaterialId, w: f64, n: &mut usize| {
        out[*n] = (mat, w);
        *n += 1;
    };

    if continental && pluton_share > 0.0 && d >= pluton_depth_m {
        let g = below(pluton_field(world_seed, rest), pluton_share);
        push(m.granite, g, &mut n);
        left -= g;
        if left <= 1e-9 {
            return out;
        }
    }
    let layers = cols.get(k);
    let mut acc = 0.0f64;
    for l in layers.iter().rev() {
        acc += l.thickness as f64;
        if d < acc {
            let mat = MaterialId(l.material);
            if mat == m.schist {
                let q = below(quartzite_field(world_seed, rest, strike_rad), 0.18);
                push(m.quartzite, left * q, &mut n);
                push(m.schist, left * (1.0 - q), &mut n);
            } else {
                push(mat, left, &mut n);
            }
            return out;
        }
    }
    if !continental {
        let mat = if crust_age_myr < 5.0 { m.fresh_basalt } else { m.tilted_basalt };
        push(mat, left, &mut n);
        return out;
    }
    // Basement: granite where the field is under the pluton share, else
    // quartzite or schist.
    // (The pluton test above is contained in this one: the share is at least as big here.)
    n = 0;
    let g = below(pluton_field(world_seed, rest), pluton_share.max(0.25));
    let q = below(quartzite_field(world_seed, rest, strike_rad), 0.18);
    push(m.granite, g, &mut n);
    push(m.quartzite, (1.0 - g) * q, &mut n);
    push(m.schist, (1.0 - g) * (1.0 - q), &mut n);
    out
}

impl World {
    /// Total stored rock-column volume across all live surface particles, m³.
    pub fn total_column_volume_m3(&self) -> f64 {
        let r2 = self.params.radius_m * self.params.radius_m;
        let parts = &self.plates.particles;
        let cols = parts.columns();
        let areas = parts.areas();
        let states = parts.states();
        let mut sum = 0.0f64;
        for k in 0..parts.len() {
            if states[k] == State::Surface {
                sum += cols.depth(k) as f64 * areas[k] * r2;
            }
        }
        sum
    }

    /// Total loose regolith volume across all leaves, m³.
    pub fn total_regolith_volume_m3(&self) -> f64 {
        let reg = self.regolith();
        let mut sum = 0.0f64;
        for (i, &r) in reg.iter().enumerate() {
            sum += r * self.area_m2[i];
        }
        sum
    }

    /// Initialise `self.rock_budget` from the current columns and regolith.
    pub(crate) fn init_rock_budget(&mut self) {
        self.rock_budget = RockMassBudget {
            initial_column_m3: self.total_column_volume_m3(),
            initial_regolith_m3: self.total_regolith_volume_m3(),
            ..Default::default()
        };
    }

    /// Dominant surface particle index for crust grid node `node`, if any.
    pub fn dominant_particle_of_node(&self, node: usize) -> Option<usize> {
        self.plates.dominant_particle_of_node(node)
    }

    /// Sub-grid depth (m) of leaf `leaf` below its crust node's mean surface.
    /// Zero on uniform trees (where leaf == crust node) and on ridges/rims
    /// standing above the node mean; positive inside valleys and canyons.
    pub fn subgrid_depth_m(&self, leaf: usize) -> f64 {
        let Some(tr) = self.crust_grid.transfer_ref() else {
            return 0.0;
        };
        if tr.is_identity() {
            return 0.0;
        }
        let node = tr.node_of(leaf);
        let elev = self.elevation();
        let mean_elev = tr.restrict_node(node, elev);
        (mean_elev - elev[leaf]).max(0.0)
    }

    /// Exposed bedrock at leaf `leaf`, reading the underlying particle column
    /// at `subgrid_depth_m(leaf)` with rest-frame narrow bodies (§4.1; L1 #36, #38, #40).
    pub fn exposed_rock(&self, leaf: usize) -> ExposedRock {
        let depth_m = self.subgrid_depth_m(leaf);
        let node = self.crust_grid.transfer_ref().map_or(leaf, |tr| tr.node_of(leaf));
        self.exposed_rock_in(leaf, depth_m, self.dominant_particle_of_node(node))
    }

    /// The rock exposed at every leaf, for callers that want the material of
    /// all of them (the same answers as [`World::exposed_rock`] per leaf; what
    /// is shared by the leaves of a crust node, its mean elevation and its
    /// dominant particle, is found once per node instead of once per leaf).
    pub(crate) fn exposed_materials(&self) -> Vec<MaterialId> {
        self.exposed_materials_where(|_| true)
    }

    /// [`World::exposed_materials`] for the leaves `want` accepts; the others
    /// hold a placeholder.
    pub(crate) fn exposed_materials_where(&self, want: impl Fn(usize) -> bool + Sync) -> Vec<MaterialId> {
        use rayon::prelude::*;
        let n = self.space.len();
        let elev = self.elevation();
        let tr = self.crust_grid.transfer_ref();
        let nodes = tr.map_or(n, |t| t.nodes());
        let dominant: Vec<Option<usize>> = (0..nodes).into_par_iter().map(|node| self.dominant_particle_of_node(node)).collect();
        let mean: Vec<f64> = match tr {
            Some(t) if !t.is_identity() => (0..nodes).into_par_iter().map(|node| t.restrict_node(node, elev)).collect(),
            _ => Vec::new(),
        };
        (0..n)
            .into_par_iter()
            .map(|leaf| {
                if !want(leaf) {
                    return MaterialId(0);
                }
                let node = tr.map_or(leaf, |t| t.node_of(leaf));
                let depth_m = if mean.is_empty() { 0.0 } else { (mean[node] - elev[leaf]).max(0.0) };
                self.exposed_rock_in(leaf, depth_m, dominant[node]).material
            })
            .collect()
    }

    /// [`World::exposed_rock`] with the leaf's sub-grid depth and its node's
    /// dominant particle already known.
    fn exposed_rock_in(&self, leaf: usize, depth_m: f64, dominant: Option<usize>) -> ExposedRock {
        let time_myr = self.time_yr / 1e6;
        let Some(k) = dominant else {
            let m = core_materials();
            let continental = self.crust.continental.get(leaf).copied().unwrap_or(true);
            let age = self.crust.age_myr.get(leaf).copied().unwrap_or(0.0);
            let mat = if continental { m.schist } else { m.tilted_basalt };
            return ExposedRock {
                material: mat,
                layer_age_myr: age,
                exposure_age_myr: (time_myr - age).max(0.0),
                depth_below_mean_m: depth_m,
                is_basement: true,
                bedding_dip_rad: 0.0,
                bedding_strike_rad: 0.0,
                joint_strike_rad: 0.0,
            };
        };

        let parts = &self.plates.particles;
        let continental = parts.crust(k) == sim_space::particles::CrustType::Continental;
        let crust_age = self.plates.particle_age_myr()[k];
        let dip = self.plates.particle_bedding(k).dip_at(depth_m, &sim_detail::tables::strata().bedding);
        let strike = self.plates.particle_bedding_strike_rad()[k];
        let joint = self.plates.particle_joint_strike_rad()[k];
        let pluton_share = self.plates.particle_pluton_share()[k];
        let pluton_depth = self.plates.particle_pluton_depth_m()[k];
        let plate = parts.plates()[k] as usize;
        // Rest-frame position of this leaf's sample on the owning plate:
        // identical across every tree resolution and every view.
        let rest = if plate < self.plates.plates.len() {
            self.plates.to_rest(plate, self.space.sample_pos(leaf))
        } else {
            parts.rest()[k]
        };

        let (material, layer_age_myr, is_basement) = sample_particle_at_depth(
            parts.columns(),
            k,
            depth_m,
            continental,
            crust_age,
            pluton_share,
            pluton_depth,
            strike,
            rest,
            self.seed,
        );
        ExposedRock {
            material,
            layer_age_myr,
            exposure_age_myr: (time_myr - layer_age_myr).max(0.0),
            depth_below_mean_m: depth_m,
            is_basement,
            bedding_dip_rad: dip,
            bedding_strike_rad: strike,
            joint_strike_rad: joint,
        }
    }

    /// The rock at `leaf` as shares of up to three materials, with soft
    /// thresholds ([`sample_particle_shares`]); for the drawn colour only.
    /// Before the plates have particles, the single rock of the setting.
    pub fn exposed_rock_shares(&self, leaf: usize, softness: f64) -> Vec<(MaterialId, f64)> {
        let node = self.crust_grid.transfer_ref().map_or(leaf, |tr| tr.node_of(leaf));
        let Some(k) = self.dominant_particle_of_node(node) else {
            return vec![(self.exposed_rock(leaf).material, 1.0)];
        };
        let parts = &self.plates.particles;
        let continental = parts.crust(k) == sim_space::particles::CrustType::Continental;
        let plate = parts.plates()[k] as usize;
        let rest = if plate < self.plates.plates.len() {
            self.plates.to_rest(plate, self.space.sample_pos(leaf))
        } else {
            parts.rest()[k]
        };
        sample_particle_shares(
            parts.columns(),
            k,
            self.subgrid_depth_m(leaf),
            continental,
            self.plates.particle_age_myr()[k],
            self.plates.particle_pluton_share()[k],
            self.plates.particle_pluton_depth_m()[k],
            self.plates.particle_bedding_strike_rad()[k],
            rest,
            self.seed,
            softness,
        )
        .into_iter()
        .filter(|p| p.1 > 1e-9)
        .collect()
    }

    /// Top `max_layers` rock layers visible at `leaf` starting from
    /// `subgrid_depth_m(leaf)` downward (for `TileCtx::top_layers`, L1 #40).
    pub fn column_layers_at(&self, leaf: usize, max_layers: usize) -> Vec<(MaterialId, f32)> {
        let mut out = Vec::with_capacity(max_layers);
        if max_layers == 0 {
            return out;
        }
        let depth_m = self.subgrid_depth_m(leaf);
        let node = self.crust_grid.transfer_ref().map_or(leaf, |tr| tr.node_of(leaf));
        if let Some(k) = self.dominant_particle_of_node(node) {
            let layers = self.plates.particles.columns().get(k);
            let mut skip = depth_m;
            for l in layers.iter().rev() {
                if out.len() >= max_layers {
                    break;
                }
                let t = l.thickness as f64;
                if skip >= t {
                    skip -= t;
                    continue;
                }
                let rem = (t - skip) as f32;
                skip = 0.0;
                out.push((MaterialId(l.material), rem));
            }
        }
        if out.is_empty() {
            let exp = self.exposed_rock(leaf);
            out.push((exp.material, 100.0));
        }
        out
    }

    /// Bare-land planetary albedo for each leaf, derived from the exposed
    /// column material (`atmosphere.rock_albedo_weight`; L1 #38).
    /// Maps surface albedo `a_surf` (0.03–0.85) to top-of-atmosphere planetary
    /// albedo `0.16 + 0.60 * a_surf` (so mean rock ~0.33 maps near Earth's
    /// `albedo_land = 0.36`, dark basalt ~0.21, bright limestone/evaporite ~0.50).
    pub fn leaf_rock_planetary_albedo(&self) -> Vec<f64> {
        use rayon::prelude::*;
        self.exposed_materials()
            .into_par_iter()
            .map(|m| {
                let a_surf = m.albedo();
                (0.16 + 0.60 * a_surf).clamp(0.05, 0.85)
            })
            .collect()
    }

    /// Apply plume volcanism, arc volcanism, and orogenic metamorphism/pluton
    /// emplacement to particle rock columns for one tick of `dt` years.
    pub(crate) fn update_tectonic_columns(&mut self, dt: f64) {
        let r2 = self.params.radius_m * self.params.radius_m;
        let age_myr = (self.time_yr / 1e6) as f32;
        let m = core_materials();
        let vent_beds = {
            let b = &sim_detail::tables::strata().beds;
            let o2 = self.params.climate.o2_bar.get();
            // A lava pile: subaerial, flow tops weathered by the air between eruptions.
            sim_space::columns::Beds { rhythm: b.rhythm_floor as f32, ox: b.ox(o2, 1.0, b.ox_wet_rain_m_yr, 0.0) as f32, ash: b.ash(0.0, 1.0) as f32, pause: b.pause_vent as f32 }.pack()
        };
        let n_nodes = self.crust_grid.space.len();
        let mut volc_added_m3 = 0.0f64;
        use rayon::prelude::*;
        let mut scratch = std::mem::take(&mut self.tec_scratch);
        let TecScratch { reqs, sorted, start } = &mut scratch;

        // What each node asks of the particles under it, in node order. The
        // columns are then worked on in parallel, one particle's requests in
        // the order made (a stable counting sort by particle), so the result
        // is the serial one bit for bit; the volume is summed here, in order.
        let sp = crate::prof::span("tcols/plan");
        reqs.clear();
        {
            let states = self.plates.particles.states();
            let areas = self.plates.particles.areas();
            for node in 0..n_nodes {
                let area_node = self.crust_grid.space.area(node);
                let volc_m = self.plates.volcanic_m_yr_at(node) * dt;
                let b = self.plates.boundary[node];
                let tec_up_m = self.plates.tectonic_uplift_at(node) * dt;
                let is_arc = matches!(b, Boundary::IslandArc | Boundary::Subduction) && tec_up_m > 0.0;
                let is_orogen = matches!(b, Boundary::Collision | Boundary::Subduction | Boundary::IslandArc) && tec_up_m > 0.0;
                if volc_m <= 0.0 && !is_arc && !is_orogen {
                    continue;
                }
                // Arc volcanism adds a fraction of arc uplift as surface volcanic rock.
                let arc_volc_m = if is_arc { tec_up_m * 0.25 } else { 0.0 };
                let total_volc_m = volc_m + arc_volc_m;

                let (idx, coef) = self.plates.weights_of_node(node);
                if idx.is_empty() {
                    continue;
                }
                let live: f64 = idx.iter().zip(coef).filter(|&(k, _)| states[*k as usize] == State::Surface).map(|(_, &c)| c).sum();
                if live <= 0.0 {
                    continue;
                }
                for (&k, &c) in idx.iter().zip(coef) {
                    if states[k as usize] != State::Surface {
                        continue;
                    }
                    let node_share_sr = area_node * c / live;
                    let pa = areas[k as usize];
                    if pa <= 0.0 {
                        continue;
                    }
                    let f = node_share_sr / pa;
                    let mut req = TecReq { k, volc: 0.0, material: 0, orogen: 0.0 };
                    if total_volc_m > 0.0 {
                        let thick = (total_volc_m * f) as f32;
                        if thick > 1e-6 {
                            req.volc = thick;
                            req.material = if volc_m >= arc_volc_m { m.fresh_basalt.0 } else { m.tilted_basalt.0 };
                            volc_added_m3 += thick as f64 * pa * r2;
                        }
                    }
                    if is_orogen {
                        let thick_orog = tec_up_m * f;
                        if thick_orog > 1e-3 {
                            req.orogen = thick_orog;
                        }
                    }
                    if req.volc > 0.0 || req.orogen > 0.0 {
                        reqs.push(req);
                    }
                }
            }
        }
        drop(sp);
        let sp = crate::prof::span("tcols/apply");
        let formation_m = sim_detail::tables::strata().sediment.formation_m as f32;
        let bedding = &sim_detail::tables::strata().bedding;
        let n_part = self.plates.particles.columns().len();
        start.clear();
        start.resize(n_part + 1, 0);
        for r in reqs.iter() {
            start[r.k as usize + 1] += 1;
        }
        for k in 0..n_part {
            start[k + 1] += start[k];
        }
        sorted.clear();
        sorted.resize(reqs.len(), TecReq { k: 0, volc: 0.0, material: 0, orogen: 0.0 });
        {
            let mut fill = start.clone();
            for r in reqs.iter() {
                let at = &mut fill[r.k as usize];
                sorted[*at as usize] = *r;
                *at += 1;
            }
        }
        {
            const CHUNK: usize = 2048;
            let h = self.plates.particle_handles_public();
            let [d, m, c] = h.bedding();
            let (cols, [share, depth, d, m, c]) =
                self.plates.particles.columns_and_attrs_mut([h.pluton_share.index(), h.pluton_depth.index(), d, m, c]);
            let beds = BeddingMut::new([d, m, c]);
            let items: Vec<_> = cols
                .chunks_mut(CHUNK)
                .zip(beds.chunks(CHUNK).zip(share.chunks_mut(CHUNK)).zip(depth.chunks_mut(CHUNK)))
                .enumerate()
                .map(|(c, (view, ((beds, share), depth)))| (c * CHUNK, view, beds, share, depth))
                .collect();
            let (sorted, start) = (&*sorted, &*start);
            items.into_par_iter().for_each(|(first, mut view, mut beds, share, depth)| {
                for k in first..(first + CHUNK).min(n_part) {
                    for q in &sorted[start[k] as usize..start[k + 1] as usize] {
                        if q.volc > 0.0 {
                            deposit_layer(&mut view, k, RockLayer { material: q.material, beds: vent_beds, thickness: q.volc, age: age_myr }, formation_m);
                            beds.with(k - first, |b| b.deposit(q.volc as f64, bedding));
                        }
                        if q.orogen > 0.0 {
                            let thick_orog = q.orogen;
                            let j = k - first;
                            beds.with(j, |b| b.tilt(thick_orog, bedding));
                            // Grow granite pluton share at depth; intrude roof at ~1200 m
                            // if not already intruded shallower.
                            let had_pluton = share[j] > 0.01;
                            share[j] = (share[j] + (thick_orog / 1500.0) * 0.15).min(0.65);
                            if !had_pluton && share[j] > 0.01 {
                                depth[j] = depth[j].min(1200.0);
                            }
                            // Metamorphose deep sedimentary layers (> 400 m depth).
                            if thick_orog > 10.0 {
                                metamorphose_deep_layers(&mut view, k, 400.0);
                            }
                        }
                    }
                }
            });
        }
        drop(sp);
        self.tec_scratch = scratch;
        self.rock_budget.volcanism_m3 += volc_added_m3;
    }

    /// Keep every column within its particle's crust (see [`trim_column_base`]).
    /// The crust itself thins in `tectonics::crust` and `step_crust_airy`; the
    /// particles carry the result, so this runs after the plates' tick.
    pub(crate) fn trim_column_bases(&mut self) {
        use rayon::prelude::*;
        const CHUNK: usize = 2048;
        let h = self.plates.particle_handles_public();
        let [d, m, c] = h.bedding();
        let (cols, [crust, d, m, c]) = self.plates.particles.columns_and_attrs_mut([h.thickness.index(), d, m, c]);
        let beds = BeddingMut::new([d, m, c]);
        let mut lost = vec![0.0f64; crust.len()];
        let items: Vec<_> = cols.chunks_mut(CHUNK).zip(crust.chunks(CHUNK)).zip(lost.chunks_mut(CHUNK)).zip(beds.chunks(CHUNK)).enumerate().collect();
        items.into_par_iter().for_each(|(c, (((mut view, crust), lost), mut beds))| {
            for (j, (&t, l)) in crust.iter().zip(lost).enumerate() {
                *l = trim_column_base(&mut view, c * CHUNK + j, t);
                if *l > 0.0 {
                    beds.with(j, |b| b.limit(t));
                }
            }
        });
        let parts = &self.plates.particles;
        let sum: f64 = (0..lost.len()).filter(|&k| parts.states()[k] == State::Surface).map(|k| lost[k] * parts.areas()[k]).sum();
        self.rock_budget.base_lost_m3 += sum * self.params.radius_m * self.params.radius_m;
    }

    /// Apply impact crater excavation (stripping regolith + column layers) and
    /// impact melt / breccia deposition onto underlying particle columns (L1 #39).
    pub(crate) fn apply_crater_columns(&mut self, imp: &crate::impacts::Impact) {
        let p = &self.params.impacts;
        let radius_m = self.params.radius_m;
        let r2 = radius_m * radius_m;
        let crater_km = imp.diameter_km * p.crater_ratio;
        let depth = p.depth_coefficient_km * crater_km.powf_d(p.depth_exponent) * 1000.0;
        let rim_angle = crater_km * 500.0 / radius_m;
        let ejecta = 0.375 * depth;
        let bedding = &sim_detail::tables::strata().bedding;
        let age_myr = (self.time_yr / 1e6) as f32;
        let m = core_materials();

        // Group leaf excavation & melt/breccia additions by crust node.
        let mut node_excavate: std::collections::BTreeMap<usize, f64> = std::collections::BTreeMap::new();
        let mut node_melt: std::collections::BTreeMap<usize, f64> = std::collections::BTreeMap::new();
        let mut node_breccia: std::collections::BTreeMap<usize, f64> = std::collections::BTreeMap::new();
        let mut reg_excavated_m3 = 0.0f64;
        let mut reg_ejecta_m3 = 0.0f64;

        let disc: Vec<usize> = self.space.disc(imp.pos, 3.0 * rim_angle);
        for i in disc {
            let c = dot(self.space.sample_pos(i), imp.pos);
            let x = c.clamp(-1.0, 1.0).acos_d() / rim_angle;
            let area = self.area_m2[i];
            let node = self.crust_grid.transfer_ref().map_or(i, |tr| tr.node_of(i));
            let node_area_m2 = self.crust_grid.space.area(node) * r2;
            if x < 1.0 {
                let exc = depth * (1.0 - x * x);
                let reg = self.fields.values_mut(crate::fields::H.regolith);
                let reg_rem = exc.min(reg[i]);
                reg[i] -= reg_rem;
                reg_excavated_m3 += reg_rem * area;
                let bed_exc = (exc - reg_rem).max(0.0);
                if bed_exc > 0.0 && node_area_m2 > 0.0 {
                    *node_excavate.entry(node).or_insert(0.0) += bed_exc * (area / node_area_m2);
                }
                // Melt sheet on inner floor (x < 0.7) + fallback breccia.
                let melt_m = if x < 0.7 { 0.05 * exc } else { 0.0 };
                let brec_m = 0.15 * exc;
                if melt_m > 0.0 && node_area_m2 > 0.0 {
                    *node_melt.entry(node).or_insert(0.0) += melt_m * (area / node_area_m2);
                }
                if brec_m > 0.0 && node_area_m2 > 0.0 {
                    *node_breccia.entry(node).or_insert(0.0) += brec_m * (area / node_area_m2);
                }
            } else {
                // Ejecta blanket outside the rim: adds loose breccia to regolith.
                let ej = ejecta / (x * x * x);
                self.fields.values_mut(crate::fields::H.regolith)[i] += ej;
                reg_ejecta_m3 += ej * area;
            }
        }

        let mut col_excavated_m3 = 0.0f64;
        let mut col_added_m3 = 0.0f64;
        let h = self.plates.particle_handles_public();

        for (node, exc_m) in node_excavate {
            let melt_m = node_melt.get(&node).copied().unwrap_or(0.0);
            let brec_m = node_breccia.get(&node).copied().unwrap_or(0.0);
            let area_node = self.crust_grid.space.area(node);
            let (idx, coef) = self.plates.weights_of_node(node);
            let states = self.plates.particles.states();
            let live: f64 = idx.iter().zip(coef).filter(|&(k, _)| states[*k as usize] == State::Surface).map(|(_, &c)| c).sum();
            if live <= 0.0 {
                continue;
            }
            let targets: Vec<(usize, f64)> = idx
                .iter()
                .zip(coef)
                .filter(|&(k, _)| states[*k as usize] == State::Surface)
                .map(|(&k, &c)| (k as usize, area_node * c / live))
                .collect();
            for (k, share_sr) in targets {
                let pa = self.plates.particles.areas()[k];
                if pa <= 0.0 {
                    continue;
                }
                let f = share_sr / pa;
                let [d, m2, c] = h.bedding();
                let (cols, [pluton_depth, d, m2, c]) = self.plates.particles.columns_and_attrs_mut([h.pluton_depth.index(), d, m2, c]);
                let mut beds = BeddingMut::new([d, m2, c]);
                let rem = strip_particle_column(cols, pluton_depth, &mut beds, k, exc_m * f);
                col_excavated_m3 += rem * pa * r2;
                if melt_m > 0.0 {
                    let t = (melt_m * f) as f32;
                    if t > 1e-6 {
                        push_rock_layer(cols, k, RockLayer { material: m.impact_melt.0, beds: 0, thickness: t, age: age_myr });
                        beds.with(k, |b| b.deposit(t as f64, bedding));
                        col_added_m3 += t as f64 * pa * r2;
                    }
                }
                if brec_m > 0.0 {
                    let t = (brec_m * f) as f32;
                    if t > 1e-6 {
                        push_rock_layer(cols, k, RockLayer { material: m.breccia.0, beds: 0, thickness: t, age: age_myr });
                        beds.with(k, |b| b.deposit(t as f64, bedding));
                        col_added_m3 += t as f64 * pa * r2;
                    }
                }
            }
        }

        self.rock_budget.impact_excavated_m3 += reg_excavated_m3 + col_excavated_m3;
        self.rock_budget.impact_added_m3 += reg_ejecta_m3 + col_added_m3;
    }

    /// Composition of the exposed bedrock at leaf `leaf`, from the particle column.
    pub fn exposed_bedrock_comp(&self, leaf: usize) -> Composition {
        Composition::of_rock(self.exposed_rock(leaf).material)
    }
}

#[cfg(test)]
mod tests {
    use super::{Columns, RockLayer, deposit_layer, trim_column_base};
    use crate::world::{Params, World};

    /// Deposit `(material, m per Myr, Myr)` runs in steps of `dt` Myr.
    fn lay(runs: &[(u16, f32, f32)], dt: f32) -> Vec<RockLayer> {
        let mut c = Columns::new(1, 24, 4).with_keep_top_m(100.0);
        let mut t = 0.0;
        for &(material, rate, myr) in runs {
            for _ in 0..(myr / dt).round() as usize {
                t += dt;
                deposit_layer(&mut c, 0, RockLayer { material, beds: 0, thickness: rate * dt, age: t }, 100.0);
            }
        }
        let sum: f32 = runs.iter().map(|r| r.1 * r.2).sum();
        assert!((c.depth(0) - sum).abs() < 1e-3 * sum, "volume kept");
        c.get(0).to_vec()
    }

    /// The rocks in order, neighbours of one rock read as one layer.
    fn rocks(c: &[RockLayer]) -> Vec<(u16, f32)> {
        let mut out: Vec<(u16, f32)> = Vec::new();
        for l in c {
            match out.last_mut() {
                Some(o) if o.0 == l.material => o.1 += l.thickness,
                _ => out.push((l.material, l.thickness)),
            }
        }
        out
    }

    /// Beds set per step join by thickness, so half the step gives the same
    /// layer values within one code (1/14).
    #[test]
    fn beds_do_not_depend_on_the_step() {
        use sim_space::columns::Beds;
        let run = |dt: f32| {
            let mut c = Columns::new(1, 24, 4).with_keep_top_m(100.0);
            let (b1, b2) = (Beds { rhythm: 0.9, ox: 0.1, ash: 0.0, pause: 0.3 }, Beds { rhythm: 0.2, ox: 0.8, ash: 0.6, pause: 0.7 });
            let mut t = 0.0;
            for i in 0..(4.0 / dt).round() as usize {
                t += dt;
                let b = if i % 2 == 0 { b1 } else { b2 };
                deposit_layer(&mut c, 0, RockLayer { material: 1, beds: b.pack(), thickness: 30.0 * dt, age: t }, 100.0);
            }
            Beds::unpack(c.get(0).last().unwrap().beds).unwrap()
        };
        let (a, b) = (run(0.1), run(0.05));
        for (x, y) in [(a.rhythm, b.rhythm), (a.ox, b.ox), (a.ash, b.ash), (a.pause, b.pause)] {
            assert!((x - y).abs() <= 1.0 / 14.0 + 1e-6, "{a:?} vs {b:?}");
        }
        assert!((a.rhythm - 0.55).abs() < 0.08, "{a:?}");
    }

    #[test]
    fn a_column_loses_its_base_with_the_crust() {
        let mut c = Columns::new(1, 24, 4);
        for (material, thickness) in [(1, 500.0), (2, 300.0), (3, 200.0)] {
            c.push_top(0, RockLayer { material, beds: 0, thickness, age: 0.0 });
        }
        assert_eq!(trim_column_base(&mut c, 0, 1000.0), 0.0, "the basement goes first");
        assert_eq!(trim_column_base(&mut c, 0, 400.0), 600.0);
        assert_eq!(rocks(c.get(0)), [(2, 200.0), (3, 200.0)]);
        assert_eq!(trim_column_base(&mut c, 0, 0.0), 400.0);
        assert!(c.get(0).is_empty());
    }

    #[test]
    fn no_column_is_thicker_than_its_crust() {
        let mut w = World::new_uniform(4, 1, Params { climate_level: 3, ..Params::default() });
        // A pile of lava far thicker than any crust.
        let k = (0..w.plates.particles.len()).find(|&k| w.plates.particles.states()[k] == super::State::Surface).expect("surface");
        let h = w.plates.particle_handles_public();
        w.plates.particles.columns_and_attr_mut(h.thickness).0.push_top(k, RockLayer { material: 1, beds: 0, thickness: 2e5, age: 0.0 });
        w.init_rock_budget();
        for _ in 0..10 {
            w.step(5e5);
            let thick = w.plates.particle_thickness_m();
            for (j, &t) in thick.iter().enumerate() {
                assert!(w.plates.particles.columns().depth(j) as f64 <= t + 0.1, "particle {j}");
            }
        }
        let b = &w.rock_budget;
        assert!(b.base_lost_m3 > 0.0);
        let actual = w.total_column_volume_m3() + w.total_regolith_volume_m3();
        assert!((actual - b.expected_total_m3()).abs() / b.scale_m3() < 1e-5, "{b:?}");
    }

    #[test]
    fn a_flicker_of_setting_leaves_no_stack_of_films() {
        let flicker: Vec<_> = (0..20).flat_map(|_| [(1, 10.0, 2.0), (2, 10.0, 0.5)]).collect();
        let r = rocks(&lay(&flicker, 0.5));
        assert_eq!(r.iter().map(|x| x.0).collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn a_lasting_change_starts_a_layer_at_any_step_length() {
        let runs = [(1, 20.0, 20.0), (2, 20.0, 20.0), (1, 20.0, 20.0)];
        let (a, b) = (rocks(&lay(&runs, 0.5)), rocks(&lay(&runs, 0.25)));
        assert_eq!(a.iter().map(|x| x.0).collect::<Vec<_>>(), [1, 2, 1]);
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(&b) {
            assert!(x.0 == y.0 && (x.1 - y.1).abs() < 0.01 * x.1, "{a:?} {b:?}");
        }
    }

    /// The all-leaves batch answers what the per-leaf call does, on a tree
    /// with leaves finer than the crust grid's nodes.
    #[test]
    fn exposed_materials_match_exposed_rock_per_leaf() {
        let space = crate::grid::refined_around(5, 3, [0.3, -0.5, 0.6], 0.8, 2);
        let p = Params::default();
        let fields = World::noise_fields(&space, 3, &p);
        let mut w = World::assemble(space, fields, 3, p);
        for _ in 0..3 {
            w.tick();
        }
        let batch = w.exposed_materials();
        assert_eq!(batch.len(), w.space.len());
        for (i, &m) in batch.iter().enumerate() {
            assert_eq!(m, w.exposed_rock(i).material, "leaf {i}");
        }
    }
}
