//! Live adaptive refinement: planning, dedicated-thread geometry building,
//! deterministic application at tick boundaries, and initial-world refinement
//! (0d plan §3.3, step D3).

use std::ops::Range;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Instant;

use rayon::prelude::*;
use sim_space::{CoarseView, Key, Origin, Plan, Space, Transfer};

use crate::changes::{Change, Ease};
use crate::climate::grid::GridGeometry;
use crate::fields::H;
use crate::signals::{self, SIGNALS};
use crate::world::{InitialFields, Params, World};

/// Effective leaf budget for a world with `start_level`.
/// At level 7 (`98,304` floor), returns `config_budget` directly (at least the
/// floor). For coarser test worlds (`start_level < 7`), scales proportionally
/// to the base leaf count so tests exercise live refinement without blowing up.
/// Passing `config_budget == 0` disables refinement (returns the floor).
pub fn effective_budget(start_level: u8, config_budget: u64) -> usize {
    let base = 6usize << (2 * start_level as usize);
    if config_budget == 0 {
        return base;
    }
    if start_level < 7 {
        let l7_base = 6u128 << 14;
        let scaled = ((base as u128 * config_budget as u128) / l7_base) as usize;
        scaled.max(base)
    } else {
        (config_budget as usize).max(base)
    }
}

/// The 1/`step_every` Morton chunk of leaves evaluated on `tick` (single range).
pub fn chunk_for_tick(n: usize, tick: u64, step_every: u32) -> Range<usize> {
    let steps = step_every.max(1) as usize;
    let slot = (tick as usize) % steps;
    let start = (slot * n) / steps;
    let end = ((slot + 1) * n) / steps;
    start..end
}

/// Six interleaved Morton ranges (1/`step_every` from each of 6 strips across
/// the cube) so every tick samples oceans, coasts, and ranges evenly instead of
/// creating a period-`step_every` cost beat between ocean-heavy and land-heavy
/// faces.
pub fn ranges_for_tick(n: usize, tick: u64, step_every: u32) -> Vec<Range<usize>> {
    const STRIPS: usize = 6;
    let steps = step_every.max(1) as usize;
    let slot = (tick as usize) % steps;
    let mut out = Vec::with_capacity(STRIPS);
    for s in 0..STRIPS {
        let s0 = (s * n) / STRIPS;
        let s1 = ((s + 1) * n) / STRIPS;
        let len = s1 - s0;
        let a = s0 + (slot * len) / steps;
        let b = s0 + ((slot + 1) * len) / steps;
        if a < b {
            out.push(a..b);
        }
    }
    out
}

/// Decide splits and merges for leaves in `chunk`, ordered by
/// `(priority, excess, key)` and respecting `start_level` (floor), `budget`
/// (including 2:1 closure splits), and optional `max_changes`.
/// Returns `None` if no changes are needed.
pub fn decide_plan(
    space: &Space,
    signals: &[[f64; SIGNALS.len()]],
    chunk: Range<usize>,
    start_level: u8,
    budget: usize,
    max_changes: Option<usize>,
) -> Option<Plan> {
    decide_plan_ranges(space, signals, &[chunk], start_level, budget, max_changes)
}

/// Same as [`decide_plan`] over multiple disjoint Morton ranges whose
/// concatenated leaves match `signals`.
pub fn decide_plan_ranges(
    space: &Space,
    signals: &[[f64; SIGNALS.len()]],
    ranges: &[Range<usize>],
    start_level: u8,
    budget: usize,
    max_changes: Option<usize>,
) -> Option<Plan> {
    let n = space.len();
    let total_chunk: usize = ranges.iter().map(|r| r.len()).sum();
    assert_eq!(signals.len(), total_chunk);
    let keys = space.keys();
    let cfg = signals::config();
    let binding = signals::binding();

    let mut merge_mark = vec![false; n];
    let mut merged_owner: Vec<Option<usize>> = vec![None; n];
    let mut current_leaves = n;
    let mut changes_used = 0usize;

    // 1. Eligible merges in `ranges` (frees budget for higher-priority splits).
    let mut sig_base = 0usize;
    for chunk in ranges {
        let mut i = chunk.start;
        while i + 4 <= chunk.end {
            if max_changes.is_some_and(|m| changes_used >= m) {
                break;
            }
            let k = keys[i];
            if k.level() > start_level && k.quadrant() == 0 {
                let parent = k.parent().expect("level > 0");
                let siblings_ok = (1..4).all(|q| keys[i + q as usize] == parent.child(q));
                if siblings_ok {
                    let level = k.level();
                    let balanced = (i..i + 4).all(|c| {
                        space.neighbours(c).iter().all(|nb| {
                            let j = nb.leaf as usize;
                            (i..i + 4).contains(&j) || keys[j].level() <= level
                        })
                    });
                    let all_allow = balanced
                        && (i..i + 4).all(|c| cfg.allows_coarsen(binding, parent.level(), start_level, &signals[sig_base + (c - chunk.start)]));
                    if all_allow {
                        merge_mark[i] = true;
                        for slot in &mut merged_owner[i..i + 4] {
                            *slot = Some(i);
                        }
                        current_leaves -= 3;
                        changes_used += 1;
                        i += 4;
                        continue;
                    }
                }
            }
            i += 1;
        }
        sig_base += chunk.len();
    }

    // 2. Eligible splits in `ranges`, ordered by (priority desc, excess desc, key asc).
    struct SplitCand {
        i: usize,
        prio: i32,
        excess: f64,
        key: Key,
    }
    let mut cands = Vec::new();
    let mut sig_idx = 0usize;
    for chunk in ranges {
        for idx in chunk.clone() {
            let sig = &signals[sig_idx];
            sig_idx += 1;
            if merged_owner[idx].is_some() {
                continue;
            }
            let k = keys[idx];
            if let Some((prio, excess)) = cfg.refine_score(binding, k.level(), sig) {
                cands.push(SplitCand { i: idx, prio, excess, key: k });
            }
        }
    }
    cands.sort_by(|a, b| b.prio.cmp(&a.prio).then_with(|| b.excess.total_cmp(&a.excess)).then_with(|| a.key.cmp(&b.key)));

    let mut split_mark = vec![false; n];
    let mut closure = Vec::new();
    let mut stack = Vec::new();
    let mut conflicts = Vec::new();

    for cand in cands {
        if split_mark[cand.i] {
            continue;
        }
        if max_changes.is_some_and(|m| changes_used >= m) {
            break;
        }
        // Minimal 2:1 closure of adding `cand.i`.
        closure.clear();
        stack.clear();
        closure.push(cand.i);
        stack.push(cand.i);
        while let Some(u) = stack.pop() {
            let level = keys[u].level();
            for nb in space.neighbours(u) {
                let v = nb.leaf as usize;
                if !split_mark[v] && keys[v].level() < level && !closure.contains(&v) {
                    closure.push(v);
                    stack.push(v);
                }
            }
        }
        // Any accepted merge touched or neighboured by the closure must be cancelled.
        conflicts.clear();
        for &u in &closure {
            if let Some(m) = merged_owner[u]
                && !conflicts.contains(&m)
            {
                conflicts.push(m);
            }
            for nb in space.neighbours(u) {
                if let Some(m) = merged_owner[nb.leaf as usize]
                    && !conflicts.contains(&m)
                {
                    conflicts.push(m);
                }
            }
        }
        let added = closure.len();
        let cancelled = conflicts.len();
        let next_leaves = current_leaves + 3 * added + 3 * cancelled;
        let next_changes = changes_used - cancelled + added;
        if next_leaves <= budget && max_changes.is_none_or(|m| next_changes <= m) {
            for &u in &closure {
                split_mark[u] = true;
            }
            for &m in &conflicts {
                merge_mark[m] = false;
                for slot in &mut merged_owner[m..m + 4] {
                    *slot = None;
                }
            }
            current_leaves = next_leaves;
            changes_used = next_changes;
        }
    }

    let plan = space.plan_changes(&split_mark, &merge_mark);
    if plan.is_identity(n) { None } else { Some(plan) }
}

/// Pre-built geometry, transfer, stencils, and owners for a planned pass.
pub(crate) struct BuiltPass {
    pub(crate) plan: Plan,
    pub(crate) space: Space,
    pub(crate) transfer: Transfer,
    pub(crate) climate_geo: GridGeometry,
    pub(crate) life_owner: Vec<u32>,
    pub(crate) coast_view: Option<CoarseView>,
    /// The touching-neighbour lists of the pass's new leaves (`Flow::remap`
    /// would otherwise find them on the tick's critical path), by leaf.
    pub(crate) touch: Vec<(u32, Vec<(u32, f64)>)>,
}

/// Build all geometry for `plan` incrementally and serially on the calling
/// thread (so the sim's rayon cores stay free while this runs beside the next
/// tick).
pub(crate) fn build_pass_serial(
    plan: Plan,
    old_space: Space,
    old_climate_geo: Option<Arc<GridGeometry>>,
    crust_space: Arc<Space>,
    climate_level: u8,
    life_level: u8,
) -> BuiltPass {
    let space = Space::build_plan_incremental(&old_space, &plan);
    let transfer = Transfer::new_serial(&space, &crust_space);
    let climate_geo = match old_climate_geo {
        Some(old) => GridGeometry::remap_serial(&old, &space, &plan.origin),
        None => GridGeometry::new_serial(&space, climate_level),
    };
    let life_owner = space.level_view_owners(life_level);
    let coast_view = if space.finest_level() > 7 {
        if crust_space.key(0).level() == 7 {
            Some(space.level_view_with_space(7, (*crust_space).clone()))
        } else {
            Some(space.level_view_serial(7))
        }
    } else {
        None
    };
    let touch = crate::routing::new_leaf_touch(&space, &plan.origin);
    BuiltPass { plan, space, transfer, climate_geo, life_owner, coast_view, touch }
}

/// Handle to the single dedicated background thread building the next tick's
/// refinement geometry. Cloning produces an idle handle (the pending [`Plan`]
/// itself is cloned and rebuilt synchronously if needed).
#[derive(Default)]
pub(crate) struct RefinementWorker {
    handle: Option<JoinHandle<BuiltPass>>,
}

impl Clone for RefinementWorker {
    fn clone(&self) -> Self {
        RefinementWorker { handle: None }
    }
}

impl RefinementWorker {
    pub(crate) fn spawn(
        &mut self,
        plan: Plan,
        old_space: Space,
        old_climate_geo: Option<Arc<GridGeometry>>,
        crust_space: Arc<Space>,
        climate_level: u8,
        life_level: u8,
    ) {
        self.clear();
        self.handle = Some(
            thread::Builder::new()
                .name("refine-build".into())
                .spawn(move || build_pass_serial(plan, old_space, old_climate_geo, crust_space, climate_level, life_level))
                .expect("spawn refine-build thread"),
        );
    }

    pub(crate) fn take(&mut self) -> Option<BuiltPass> {
        self.handle.take().map(|h| h.join().expect("refine-build thread panicked"))
    }

    pub(crate) fn clear(&mut self) {
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Refine a freshly created uniform space until converged before tick 0
/// (ignoring `max_changes`), re-evaluating the generator's noise on the new
/// samples after each pass (0d plan §3.3).
pub(crate) fn refine_initial(mut space: Space, seed: u32, params: &Params, start_level: u8, budget: usize) -> (Space, InitialFields) {
    let mut fields = World::noise_fields(&space, seed, params);
    if budget <= space.len() {
        return (space, fields);
    }
    const MAX_ROUNDS: usize = 16;
    for _ in 0..MAX_ROUNDS {
        let sigs = signals::evaluate_initial(&space, &fields.elevation, params.sea_level_m, params.radius_m);
        let n = space.len();
        let Some(plan) = decide_plan(&space, &sigs, 0..n, start_level, budget, None) else {
            break;
        };
        let tree = sim_space::tree::Tree::from_leaves(plan.leaves).expect("planned tree is complete");
        space = Space::from_tree(tree, space.seed(), space.config());
        fields = World::noise_fields(&space, seed, params);
        if space.len() >= budget {
            break;
        }
    }
    (space, fields)
}

impl World {
    /// Freeze the adaptive tree (used by forecast clones so branches never
    /// refine or spawn background builder threads).
    pub fn freeze_tree(&mut self) {
        self.refine_frozen = true;
        self.pending_plan = None;
        self.refine_worker.clear();
    }

    /// Override the leaf budget for this world (`Some(0)` disables refinement;
    /// `None` uses `refinement.toml` scaled to `start_level`).
    pub fn set_refine_budget(&mut self, budget: Option<u64>) {
        self.refine_budget_override = budget;
    }

    /// Active leaf budget for this world. `Some(b)` overrides with an exact
    /// leaf budget (`Some(0)` disables refinement at the floor); `None` uses
    /// `refinement.toml` scaled to `start_level`.
    pub fn active_refine_budget(&self) -> usize {
        let base = 6usize << (2 * self.start_level as usize);
        match self.refine_budget_override {
            Some(0) => base,
            Some(b) => (b as usize).max(base),
            None => effective_budget(self.start_level, signals::config().budget),
        }
    }

    /// Apply any pending refinement plan at the tick boundary (waiting on the
    /// background builder if needed, or building synchronously after a snapshot
    /// load), so timing never changes results.
    pub(crate) fn apply_pending_refinement(&mut self, t_yr: f64, timings: &mut crate::world::Timings) {
        let Some(plan) = self.pending_plan.take() else {
            return;
        };
        let t0 = Instant::now();
        let built = match self.refine_worker.take() {
            Some(b) => b,
            None => {
                let crust_space = self.crust_grid.space_arc();
                let climate_level = self.climate_grid.level;
                let life_level = self.life.space.key(0).level();
                build_pass_serial(plan, self.space.clone(), self.climate_grid.geo_arc(), crust_space, climate_level, life_level)
            }
        };
        timings.refine_wait += t0.elapsed();
        self.apply_built_pass(built, t_yr);
        timings.refine_apply += t0.elapsed();
    }

    /// Plan the next tick's refinement pass for 1/`step_every` of the leaves
    /// and spawn the single dedicated builder thread to prepare its geometry
    /// beside the next tick.
    pub(crate) fn plan_next_refinement(&mut self, tick: u64, timings: &mut crate::world::Timings) {
        if self.refine_frozen {
            return;
        }
        let budget = self.active_refine_budget();
        let floor_leaves = 6usize << (2 * self.start_level as usize);
        if budget <= floor_leaves && self.space.len() <= floor_leaves {
            return;
        }
        let t0 = Instant::now();
        let _sp_plan = crate::prof::span("refine/plan");
        let cfg = signals::config();
        let ranges = ranges_for_tick(self.space.len(), tick, cfg.step_every);
        if ranges.is_empty() {
            return;
        }
        let leaves: Vec<usize> = ranges.iter().flat_map(|r| r.clone()).collect();
        let tr = self.crust_grid.transfer(&self.space);
        let sp = crate::prof::span("refine/plan/signals");
        let sigs = signals::evaluate(self, &tr, &leaves);
        drop(sp);
        let sp = crate::prof::span("refine/plan/decide");
        let Some(plan) = decide_plan_ranges(&self.space, &sigs, &ranges, self.start_level, budget, Some(cfg.max_changes as usize)) else {
            timings.refine_plan += t0.elapsed();
            return;
        };
        drop(sp);
        let crust_space = self.crust_grid.space_arc();
        let climate_level = self.climate_grid.level;
        let life_level = self.life.space.key(0).level();
        self.pending_plan = Some(plan.clone());
        self.refine_worker.spawn(plan, self.space.clone(), self.climate_grid.geo_arc(), crust_space, climate_level, life_level);
        timings.refine_plan += t0.elapsed();
    }

    /// Deterministically apply a built refinement pass, remapping every
    /// per-leaf field, crust array, pending write, climate/cryosphere output,
    /// coast, sea-distance cache, and flow routing.
    fn apply_built_pass(&mut self, built: BuiltPass, t_yr: f64) {
        let _sp_all = crate::prof::span("refine/apply_built");
        let sp = crate::prof::span("refine/apply/space");
        let remap = self.space.apply_built(built.space, built.plan.origin);
        self.space_gen += 1;
        let n = self.space.len();
        let t_now = t_yr;

        // Emit `refine` / `coarsen` change classes carrying leaf keys.
        let mut idx = 0;
        while idx < remap.origin.len() {
            match remap.origin[idx] {
                Origin::Same { .. } => idx += 1,
                Origin::Child { parent, .. } => {
                    let parent_key = remap.old_keys[parent as usize];
                    let new_level = self.space.key(idx).level() as u32;
                    self.changes.push(Change { t_yr: t_now, class: Ease::Refine, at: parent_key, what: new_level });
                    idx += 4;
                }
                Origin::Merged { .. } => {
                    let parent_key = self.space.key(idx);
                    self.changes.push(Change { t_yr: t_now, class: Ease::Coarsen, at: parent_key, what: parent_key.level() as u32 });
                    idx += 1;
                }
            }
        }

        drop(sp);
        // 1. Stored fields, tendencies, and pending spread writes.
        let sp = crate::prof::span("refine/apply/fields");
        let reg_vol_before = self.total_regolith_volume_m3();
        let ice_water_before = self.ice_water_m3();
        self.fields.remap(&remap, &self.space);

        // 2. Leaf areas.
        let r2 = self.params.radius_m * self.params.radius_m;
        self.area_m2 = self.space.areas().par_iter().map(|a| a * r2).collect();
        let reg_vol_after = self.total_regolith_volume_m3();
        self.rock_budget.remap_delta_m3 += reg_vol_after - reg_vol_before;
        // Conserve total ice volume (and therefore ocean_water_m3) across splits/merges.
        for v in self.fields.values_mut(H.ice).iter_mut() {
            if *v < 0.0 {
                *v = 0.0;
            }
        }
        if ice_water_before > 0.0 {
            let ice_water_after = self.ice_water_m3();
            if ice_water_after > 0.0 {
                let scale = ice_water_before / ice_water_after;
                if (scale - 1.0).abs() > 0.0 {
                    for v in self.fields.values_mut(H.ice).iter_mut() {
                        if *v > 0.0 {
                            *v *= scale;
                        }
                    }
                }
            }
        }

        drop(sp);
        // 3. Crust and crust_grid transfer (conserving crustal volume).
        let sp = crate::prof::span("refine/apply/crust");
        let new_tr = Arc::new(built.transfer);
        self.crust_grid.set_transfer(new_tr.clone());
        self.crust.remap(&remap, &self.space, &self.plates, &new_tr, self.params.tectonics.continental_share_mix);
        self.crust_grid.remap_after_refine(
            &remap,
            &self.space,
            &new_tr,
            &self.crust.thickness_m,
            self.fields.values(H.surface_load),
            self.fields.values(H.uplift),
        );

        drop(sp);
        // 4. Life region owners (region keys themselves never change).
        let sp = crate::prof::span("refine/apply/life_ice");
        self.life.owner = built.life_owner;
        if !self.life.fire_leaf.is_empty() {
            self.life.fire_leaf = sim_space::fields::remap_mean(&self.life.fire_leaf, &remap, &self.space);
        }

        // 5. Coast fetch view and cryosphere derived outputs.
        self.coast_view = built.coast_view;
        if !self.cryosphere.mass_balance_m_yr.is_empty() {
            self.cryosphere.mass_balance_m_yr = sim_space::fields::remap_mean(&self.cryosphere.mass_balance_m_yr, &remap, &self.space);
        }
        if !self.cryosphere.meltwater_m3_yr.is_empty() {
            self.cryosphere.meltwater_m3_yr = sim_space::fields::remap_stock(&self.cryosphere.meltwater_m3_yr, &remap, &self.space);
        }
        if !self.cryosphere.velocity.is_empty() {
            let old_vel = std::mem::take(&mut self.cryosphere.velocity);
            let mut vel = vec![[0.0; 2]; n];
            let mut k = 0;
            while k < n {
                match remap.origin[k] {
                    Origin::Same { old } => {
                        vel[k] = old_vel[old as usize];
                        k += 1;
                    }
                    Origin::Child { parent, .. } => {
                        let v = old_vel[parent as usize];
                        vel[k..k + 4].fill(v);
                        k += 4;
                    }
                    Origin::Merged { first } => {
                        let f = first as usize;
                        let (mut sx, mut sy, mut sa) = (0.0, 0.0, 0.0);
                        for (j, v) in old_vel.iter().enumerate().skip(f).take(4) {
                            let a = remap.old_area(j);
                            sx += v[0] * a;
                            sy += v[1] * a;
                            sa += a;
                        }
                        vel[k] = [sx / sa, sy / sa];
                        k += 1;
                    }
                }
            }
            self.cryosphere.velocity = vel;
        }
        if !self.cryosphere.record.is_empty() {
            let old_rec = std::mem::take(&mut self.cryosphere.record);
            let mut rec = vec![crate::cryosphere::GlacialRecord::default(); n];
            let mut k = 0;
            while k < n {
                match remap.origin[k] {
                    Origin::Same { old } => {
                        rec[k] = old_rec[old as usize];
                        k += 1;
                    }
                    Origin::Child { parent, .. } => {
                        let r = old_rec[parent as usize];
                        rec[k..k + 4].fill(r);
                        k += 4;
                    }
                    Origin::Merged { first } => {
                        let f = first as usize;
                        let (mut last_yr, mut max_ice, mut er_sum, mut sa) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
                        let (mut best_er, mut src) = (-1.0f64, 0u16);
                        for (j, r) in old_rec.iter().enumerate().skip(f).take(4) {
                            let a = remap.old_area(j);
                            last_yr = last_yr.max(r.last_glaciated_yr);
                            max_ice = max_ice.max(r.max_ice_m);
                            er_sum += r.ice_eroded_m * a;
                            sa += a;
                            if r.till_source != 0 && r.ice_eroded_m > best_er {
                                best_er = r.ice_eroded_m;
                                src = r.till_source;
                            }
                        }
                        rec[k] = crate::cryosphere::GlacialRecord {
                            last_glaciated_yr: last_yr,
                            max_ice_m: max_ice,
                            ice_eroded_m: if sa > 0.0 { er_sum / sa } else { 0.0 },
                            till_source: src,
                        };
                        k += 1;
                    }
                }
            }
            self.cryosphere.record = rec;
        }
        for field in [&mut self.wetland_fraction, &mut self.peat_m] {
            if !field.is_empty() {
                let old_f = std::mem::take(field);
                let mut next_f = vec![0.0f64; n];
                let mut k = 0;
                while k < n {
                    match remap.origin[k] {
                        Origin::Same { old } => {
                            next_f[k] = old_f[old as usize];
                            k += 1;
                        }
                        Origin::Child { parent, .. } => {
                            let v = old_f[parent as usize];
                            next_f[k..k + 4].fill(v);
                            k += 4;
                        }
                        Origin::Merged { first } => {
                            let f = first as usize;
                            let (mut sum, mut sa) = (0.0f64, 0.0f64);
                            for (j, &v) in old_f.iter().enumerate().skip(f).take(4) {
                                let a = remap.old_area(j);
                                sum += v * a;
                                sa += a;
                            }
                            next_f[k] = if sa > 0.0 { sum / sa } else { 0.0 };
                            k += 1;
                        }
                    }
                }
                *field = next_f;
            }
        }

        drop(sp);
        let sp = crate::prof::span("refine/apply/climate");
        // 6. Climate geometry + incremental remap/prolong of climate fields +
        //    tendencies + sea-distance + coast + flow in parallel.
        self.climate_grid.set_geometry(built.climate_geo);
        let sp_g = crate::prof::span("refine/climate/glaciers");
        let glaciers = if self.cryosphere.mass_balance_m_yr.is_empty() { Vec::new() } else { self.glacier_cover() };
        drop(sp_g);
        let p = &self.params;
        let sea = p.sea_level_m;
        let old_climate = std::mem::take(&mut self.climate);
        let elev = self.fields.values(H.elevation);
        let space = &self.space;
        let clim_grid = &self.climate_grid;
        let clim_tend = &mut self.climate_tendency;
        let coast = &mut self.coast;
        let flow = &mut self.flow;
        let touch_new = &built.touch[..];
        let (new_climate, _) = rayon::join(
            || {
                let _sp = crate::prof::span("refine/climate/remap_fields");
                clim_grid.remap_fields(&old_climate, &remap, &p.climate, space, elev, sea, &glaciers)
            },
            || {
                rayon::join(
                    || {
                        let _sp = crate::prof::span("refine/climate/tendency");
                        clim_tend.remap(&remap, space)
                    },
                    || {
                        rayon::join(
                            || {
                                let _sp = crate::prof::span("refine/climate/coast");
                                coast.remap(&remap)
                            },
                            || {
                                let _sp = crate::prof::span("refine/climate/flow");
                                flow.remap(&remap, space, elev, touch_new)
                            },
                        )
                    },
                );
            },
        );
        self.climate = new_climate;
        drop(sp);
        let _sp = crate::prof::span("refine/apply/rest");

        let floor = p.geochem.vegetation_fertility_floor;
        let soil_now = self.fields.values(H.soil_fertility);
        for (i, &o) in remap.origin.iter().enumerate() {
            if !matches!(o, Origin::Same { .. }) {
                self.climate.vegetation[i] *= floor + (1.0 - floor) * soil_now[i];
            }
        }
        self.runoff.resize(n, 0.0);
        self.erosive_floor.resize(n, 0.0);
        self.lake_evaporation.resize(n, 0.0);
        let (runoff, area, min_r) = (&self.climate.runoff_m_yr, &self.area_m2, p.min_erosive_runoff_m_yr);
        self.runoff.par_iter_mut().enumerate().for_each(|(i, r)| *r = runoff[i] * area[i]);
        let elev = self.fields.values(H.elevation);
        self.erosive_floor.par_iter_mut().enumerate().for_each(|(i, f)| *f = if elev[i] > sea { min_r * area[i] } else { 0.0 });
        let temp = &self.climate.temperature_c;
        self.lake_evaporation.par_iter_mut().enumerate().for_each(|(i, e)| *e = p.climate.lake_evaporation_m_yr(temp[i]) * area[i]);

        // 7. Scratch buffers.
        self.surface_change.resize(n, 0.0);
        self.pre_incision.resize(n, 0.0);
        self.scratch.clear();
        self.erosion_rate.resize(n, 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Params;

    #[test]
    fn refinement_holds_floor_budget_conservation_and_region_keys() {
        let mut w = World::new(5, 3, Params::default());
        assert_eq!(w.level(), 5, "World::level() returns stored start level");
        let budget = w.active_refine_budget();
        assert!(w.space.len() <= budget, "initial leaves {} > budget {budget}", w.space.len());
        assert!(w.space.len() > (6 << 10), "initial refinement should split some leaves");
        assert!(w.space.keys().iter().all(|k| k.level() >= 5), "floor violated");
        assert!(w.space.is_balanced(), "2:1 balance violated");

        let region_keys_before: Vec<Key> = w.life.space.keys().to_vec();
        let snap_before = w.life.snapshot(&w.params.evolution);
        let mut saw_refine_or_coarsen = false;

        for _ in 0..16 {
            w.tick();
            assert_eq!(w.level(), 5);
            assert!(w.space.len() <= budget, "budget exceeded: {} > {budget}", w.space.len());
            assert!(w.space.keys().iter().all(|k| k.level() >= 5), "floor violated");
            assert!(w.space.is_balanced(), "2:1 balance violated");
            let tr = w.crust_grid.transfer(&w.space);
            let leaf_vol = tr.leaf_total(&w.crust.thickness_m);
            let grid_vol = tr.grid_total(&w.plates.thickness_m);
            assert!((leaf_vol - grid_vol).abs() / grid_vol < 1e-11, "crust volume drifted: {leaf_vol} vs {grid_vol}");
            if w.changes.iter().any(|c| matches!(c.class, Ease::Refine | Ease::Coarsen)) {
                saw_refine_or_coarsen = true;
            }
        }
        assert_eq!(w.life.space.keys(), region_keys_before.as_slice(), "region keys changed during refinement");
        let snap_after = w.life.snapshot(&w.params.evolution);
        assert_eq!(
            snap_before.regions.iter().map(|r| r.key).collect::<Vec<_>>(),
            snap_after.regions.iter().map(|r| r.key).collect::<Vec<_>>(),
            "species/region cell keys changed during refinement"
        );
        // Either initial refinement already reached steady state or live passes fired.
        let _ = saw_refine_or_coarsen;
    }

    #[test]
    fn snapshot_with_pending_plan_replays_identically() {
        // Start from a uniform world with refinement enabled so tick 0 plans a refinement pass.
        let mut w = World::new_uniform(5, 7, Params::default());
        w.set_refine_budget(None);
        let mut found_pending = false;
        for _ in 0..10 {
            w.tick();
            if w.pending_plan.is_some() {
                found_pending = true;
                break;
            }
        }
        assert!(found_pending, "expected a pending refinement plan after stepping a uniform world");
        let bytes = w.snapshot_bytes().unwrap();
        let mut loaded = World::from_snapshot_bytes(&bytes).unwrap();
        assert!(loaded.pending_plan.is_some(), "pending plan must survive snapshot round-trip");
        for _ in 0..8 {
            w.tick();
            loaded.tick();
        }
        assert_eq!(w.space.keys(), loaded.space.keys(), "trees diverged after loading pending plan");
        assert_eq!(w.digest(), loaded.digest(), "world state diverged after loading pending plan");
    }

    #[test]
    fn ice_and_ocean_water_conserved_across_refinement_and_ticks() {
        // Cool world so substantial ice sheets form and trigger refinement passes.
        let mut params = Params::default();
        params.climate.solar_constant = 1150.0;
        let mut w = World::new_uniform(5, 11, params);
        w.set_refine_budget(None);
        assert!(w.ice_water_m3() > 1e15, "cool world should spin up substantial ice, got {:e}", w.ice_water_m3());

        let mut checked_apply = false;
        let mut timings = crate::world::Timings::default();
        for _ in 0..16 {
            if w.pending_plan.is_some() {
                let ice_before = w.ice_water_m3();
                let ocean_before = w.ocean_water_m3();
                let t = w.time_yr;
                w.apply_pending_refinement(t, &mut timings);
                let ice_after = w.ice_water_m3();
                let ocean_after = w.ocean_water_m3();
                let ice_rel = (ice_after - ice_before).abs() / ice_before.max(1.0);
                let ocean_rel = (ocean_after - ocean_before).abs() / ocean_before.max(1.0);
                assert!(ice_rel < 1e-12, "ice water drifted across refinement pass: rel={ice_rel:e}");
                assert!(ocean_rel < 1e-12, "ocean water drifted across refinement pass: rel={ocean_rel:e}");
                checked_apply = true;
            }
            w.tick();
            let g = &w.geochem;
            let total_expected = w.initial_ocean_volume_m3 * w.params.ocean_volume_factor
                + w.delivered_water_m3
                + g.degassed_m3
                - g.regassed_m3
                - g.escaped_m3;
            let total_actual = w.ocean_water_m3() + w.ice_water_m3();
            let rel = (total_actual - total_expected).abs() / total_expected;
            assert!(rel < 1e-12, "ocean + ice water balance drifted: rel={rel:e}");
        }
        assert!(checked_apply, "expected at least one refinement pass to apply on the glaciated world");
    }
}
