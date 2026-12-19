//! The plates' own crust grid, and the crust per leaf (0d plan §3.1, step D1).
//!
//! Tectonics runs on a fixed uniform [`Space`] of its own at
//! `interior.crust_level` (default: the world's start leaf level, stored at
//! creation), so refining the leaves can't change where plates go. The
//! rest of the sim reads [`Crust`], the same arrays per leaf. A
//! [`Transfer`] links the two every tick:
//!
//! - **leaves to grid:** the area-weighted mean of what the surface changed
//!   since the last tick (crustal thickness, surface load), added to the
//!   grid's values; the scatter then carries it onto the particles;
//! - **grid to leaves:** plate ids, crust type, boundary kind, crust age
//!   and convergence copy from the node holding the leaf's sample; tectonic
//!   thickness and dynamic topography are prolonged; the amounts the world
//!   also changes (thickness, surface load, elevation) take the grid's
//!   change as an increment, so a leaf keeps its own sub-grid relief.
//!
//! With leaves at the crust level the transfer is the identity: tectonics
//! then works on the leaf fields directly and the leaf arrays are copies,
//! so a uniform world gives the same numbers as before the split.

use std::sync::Arc;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sim_space::{Space, Transfer};

use crate::fields::H;
use crate::tectonics::{Boundary, Tectonics};
use crate::world::World;

/// The crust per leaf, as the plates left it after the last tick (and as
/// the surface changed it since). Readers outside `tectonics` use these,
/// never the grid's arrays in [`Tectonics`].
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Crust {
    pub plate: Vec<u16>,
    pub continental: Vec<bool>,
    /// The continental share the isostasy uses, 0–1: the grid's share
    /// (prolonged), blended with the crust type by
    /// `interior.continental_share_mix`.
    pub continental_share: Vec<f64>,
    /// Crust age, Myr (meaningful for oceanic crust).
    pub age_myr: Vec<f64>,
    pub boundary: Vec<Boundary>,
    /// Convergence speed at the boundary, m/yr.
    pub convergence_m_yr: Vec<f64>,
    /// Crustal thickness, m. Surface processes change it; the next tick
    /// carries the change to the grid and the particles.
    pub thickness_m: Vec<f64>,
    /// Crustal thickness from tectonic processes alone, m.
    pub tectonic_m: Vec<f64>,
    /// Dynamic topography (plume swell) applied, m.
    pub dynamic_topo: Vec<f64>,
}

impl Crust {
    /// Take the grid's arrays as they are (the identity transfer), reusing
    /// the allocations.
    fn copy_from(&mut self, t: &Tectonics, mix: f64) {
        self.plate.clone_from(&t.plate);
        self.continental.clone_from(&t.continental);
        self.continental_share = share_of(&t.continental, &t.continental_share, mix);
        self.age_myr.clone_from(&t.age_myr);
        self.boundary.clone_from(&t.boundary);
        self.convergence_m_yr.clone_from(&t.convergence_m_yr);
        self.thickness_m.clone_from(&t.thickness_m);
        self.tectonic_m.clone_from(&t.tectonic_m);
        self.dynamic_topo.clone_from(&t.dynamic_topo);
    }

    /// Fraction of the surface covered by continental crust.
    pub fn continental_fraction(&self, space: &Space) -> f64 {
        let total: f64 = space.areas().iter().sum();
        (0..space.len()).filter(|&i| self.continental[i]).map(|i| space.area(i)).sum::<f64>() / total
    }

    /// Incrementally remap `self` across a refinement pass: `thickness_m` uses
    /// conserving limited linear reconstruction, unchanged leaves copy their
    /// existing crust arrays, and newly split/merged leaves take values from
    /// the crust grid via `tr`.
    pub(crate) fn remap(&mut self, remap: &sim_space::Remap, space: &Space, t: &Tectonics, tr: &Transfer, mix: f64) {
        use sim_space::Origin;
        let n = space.len();
        let thickness_m = sim_space::fields::remap_intensive(&self.thickness_m, remap, space);
        let mut plate = vec![0u16; n];
        let mut continental = vec![false; n];
        let mut continental_share = vec![0.0; n];
        let mut age_myr = vec![0.0; n];
        let mut boundary = vec![Boundary::Interior; n];
        let mut convergence_m_yr = vec![0.0; n];
        let mut tectonic_m = vec![0.0; n];
        let mut dynamic_topo = vec![0.0; n];
        let origin = &remap.origin;
        let old = &*self;
        (
            (plate.par_iter_mut(), continental.par_iter_mut(), continental_share.par_iter_mut(), age_myr.par_iter_mut()).into_par_iter(),
            (boundary.par_iter_mut(), convergence_m_yr.par_iter_mut(), tectonic_m.par_iter_mut(), dynamic_topo.par_iter_mut()).into_par_iter(),
        )
            .into_par_iter()
            .enumerate()
            .for_each(|(i, ((pl, cn, cs, ag), (bd, cv, tc, dt)))| match origin[i] {
                Origin::Same { old: j } => {
                    let ju = j as usize;
                    *pl = old.plate[ju];
                    *cn = old.continental[ju];
                    *cs = old.continental_share[ju];
                    *ag = old.age_myr[ju];
                    *bd = old.boundary[ju];
                    *cv = old.convergence_m_yr[ju];
                    *tc = old.tectonic_m[ju];
                    *dt = old.dynamic_topo[ju];
                }
                Origin::Child { .. } | Origin::Merged { .. } => {
                    let node = tr.node_of(i);
                    let c = t.continental[node];
                    let b = if c { 1.0 } else { 0.0 };
                    let s = t.continental_share[node].clamp(0.0, 1.0);
                    *pl = t.plate[node];
                    *cn = c;
                    *cs = if mix <= 0.0 { b } else if mix >= 1.0 { s } else { mix * s + (1.0 - mix) * b };
                    *ag = t.age_myr[node];
                    *bd = t.boundary[node];
                    *cv = t.convergence_m_yr[node];
                    *tc = t.tectonic_m[node];
                    *dt = t.dynamic_topo[node];
                }
            });
        self.plate = plate;
        self.continental = continental;
        self.continental_share = continental_share;
        self.age_myr = age_myr;
        self.boundary = boundary;
        self.convergence_m_yr = convergence_m_yr;
        self.thickness_m = thickness_m;
        self.tectonic_m = tectonic_m;
        self.dynamic_topo = dynamic_topo;
    }
}

/// The crust grid: its space, the transfer to the leaves, and what the
/// grid keeps of the leaf fields when the two differ.
#[derive(Clone, Serialize, Deserialize)]
pub struct CrustGrid {
    /// Uniform at the crust level; saved as its level.
    pub space: Space,
    /// Shared handle to `space` for zero-copy background refinement builds.
    #[serde(skip)]
    space_arc: Option<Arc<Space>>,
    /// Rebuilt after a load (a function of the two trees).
    #[serde(skip)]
    transfer: Option<Arc<Transfer>>,
    /// Surface load and uplift on the grid, m and m/yr (empty when the
    /// transfer is the identity: tectonics then uses the leaf fields).
    load_m: Vec<f64>,
    uplift_m_yr: Vec<f64>,
    /// Leaf thickness and surface load as the last tick left them: what the
    /// surface changed since is the difference (empty for the identity).
    synced_thickness: Vec<f64>,
    synced_load: Vec<f64>,
}

impl CrustGrid {
    /// The crust grid for `leaves` at `level` (0: the leaves' coarsest
    /// level, the start level of a new world). With leaves uniform at that
    /// level the grid is the leaf space itself.
    pub fn new(leaves: &Space, level: u32) -> CrustGrid {
        let floor = leaves.keys().iter().map(|k| k.level()).min().unwrap_or(0);
        let level = if level == 0 { floor } else { level as u8 };
        let uniform = leaves.len() == 6usize << (2 * level as usize) && leaves.keys().iter().all(|k| k.level() == level);
        let space = if uniform { leaves.clone() } else { Space::uniform(level, leaves.seed(), leaves.config()) };
        let transfer = Arc::new(Transfer::new(leaves, &space));
        CrustGrid {
            space,
            space_arc: None,
            transfer: Some(transfer),
            load_m: Vec::new(),
            uplift_m_yr: Vec::new(),
            synced_thickness: Vec::new(),
            synced_load: Vec::new(),
        }
    }

    /// Cached `Arc<Space>` of the crust grid for background refinement threads.
    pub(crate) fn space_arc(&mut self) -> Arc<Space> {
        self.space_arc.get_or_insert_with(|| Arc::new(self.space.clone())).clone()
    }

    /// Install a pre-built transfer after a refinement pass.
    pub(crate) fn set_transfer(&mut self, transfer: Arc<Transfer>) {
        self.transfer = Some(transfer);
    }

    /// Remap or initialize the synced leaf buffers after a refinement pass.
    pub(crate) fn remap_after_refine(
        &mut self,
        remap: &sim_space::Remap,
        space: &Space,
        new_tr: &Transfer,
        thickness_m: &[f64],
        surface_load: &[f64],
        uplift: &[f64],
    ) {
        if new_tr.is_identity() {
            self.load_m.clear();
            self.uplift_m_yr.clear();
            self.synced_thickness.clear();
            self.synced_load.clear();
            return;
        }
        if self.synced_thickness.is_empty() {
            self.load_m = new_tr.restrict(surface_load);
            self.uplift_m_yr = new_tr.restrict(uplift);
            self.synced_thickness = thickness_m.to_vec();
            self.synced_load = surface_load.to_vec();
        } else {
            self.synced_thickness = sim_space::fields::remap_intensive(&self.synced_thickness, remap, space);
            self.synced_load = sim_space::fields::remap_intensive(&self.synced_load, remap, space);
        }
    }

    /// The cached transfer to `leaves`, if already built (read-only).
    pub fn transfer_ref(&self) -> Option<&Transfer> {
        self.transfer.as_deref()
    }

    /// The transfer to `leaves`, built if missing (after a load).
    pub fn transfer(&mut self, leaves: &Space) -> Arc<Transfer> {
        if self.transfer.as_ref().is_none_or(|t| t.leaves() != leaves.len()) {
            self.transfer = Some(Arc::new(Transfer::new(leaves, &self.space)));
        }
        self.transfer.clone().expect("built above")
    }

    /// The cube level of the grid.
    pub fn level(&self) -> u32 {
        self.space.key(0).level() as u32
    }
}

impl World {
    /// Starting crust on the grid: elevation restricted to it (and plate
    /// fields picked or restricted), then the leaf arrays from the grid.
    pub(crate) fn crust_from_grid_init(&mut self) {
        let tr = self.crust_grid.transfer(&self.space);
        if tr.is_identity() {
            self.crust.copy_from(&self.plates, self.params.tectonics.continental_share_mix);
            return;
        }
        let g = &mut self.crust_grid;
        g.load_m = tr.restrict(self.fields.values(H.surface_load));
        g.uplift_m_yr = tr.restrict(self.fields.values(H.uplift));
        self.crust = leaves_of(&self.plates, &tr, self.params.tectonics.continental_share_mix);
        // Each leaf floats where it starts: its own thickness for its
        // elevation, with the mean over each node moved to the grid's, so
        // the leaves hold the grid's crust and their own relief.
        let tp = &self.params.tectonics;
        let sea = self.params.sea_level_m;
        let elev = self.fields.values(H.elevation);
        let own: Vec<f64> = (0..self.space.len())
            .map(|i| {
                if self.crust.continental[i] { tp.thickness_for(elev[i], true, sea) } else { self.crust.thickness_m[i] }
            })
            .collect();
        let anomaly = tr.anomaly(&own, &tr.restrict(&own));
        for (t, a) in self.crust.thickness_m.iter_mut().zip(&anomaly) {
            *t = (*t + a).max(0.0);
        }
        let g = &mut self.crust_grid;
        g.synced_thickness = self.crust.thickness_m.clone();
        g.synced_load = self.fields.values(H.surface_load).to_vec();
    }

    /// One tick of the plates on the crust grid, with the surface's changes
    /// carried to it first and the plates' changes back to the leaves after.
    pub(crate) fn tick_plates(&mut self, dt: f64) {
        let tr = self.crust_grid.transfer(&self.space);
        let (tp, sea, r) = (&self.params.tectonics, self.params.sea_level_m, self.params.radius_m);
        if tr.is_identity() {
            self.plates.thickness_m.copy_from_slice(&self.crust.thickness_m);
            let (elev, load, uplift) = self.fields.values_mut3(H.elevation, H.surface_load, H.uplift);
            self.plates.tick(&self.crust_grid.space, tp, sea, r, dt, elev, load, uplift);
            self.crust.copy_from(&self.plates, self.params.tectonics.continental_share_mix);
            return;
        }
        // Leaves to grid: what the surface changed since the last tick.
        let sp = crate::prof::span("tp/restrict");
        let g = &mut self.crust_grid;
        let load = self.fields.values(H.surface_load);
        let (d_th_grid, d_load_grid) = rayon::join(
            || {
                let d_th: Vec<f64> = self.crust.thickness_m.par_iter().zip(g.synced_thickness.par_iter()).map(|(&a, &b)| a - b).collect();
                tr.restrict(&d_th)
            },
            || {
                let d_load: Vec<f64> = load.par_iter().zip(g.synced_load.par_iter()).map(|(&a, &b)| a - b).collect();
                tr.restrict(&d_load)
            },
        );
        for (t, d) in self.plates.thickness_m.iter_mut().zip(d_th_grid) {
            *t = (*t + d).max(0.0);
        }
        for (l, d) in g.load_m.iter_mut().zip(d_load_grid) {
            *l += d;
        }
        let (th0, load0) = (self.plates.thickness_m.clone(), g.load_m.clone());
        let mut elev_inc = vec![0.0; tr.nodes()];
        drop(sp);
        let sp = crate::prof::span("tp/plates_tick");
        self.plates.tick(&g.space, tp, sea, r, dt, &mut elev_inc, &mut g.load_m, &mut g.uplift_m_yr);
        drop(sp);
        let sp = crate::prof::span("tp/prolong");
        // Grid to leaves.
        let d_th: Vec<f64> = self.plates.thickness_m.iter().zip(&th0).map(|(a, b)| a - b).collect();
        let d_load: Vec<f64> = g.load_m.iter().zip(&load0).map(|(a, b)| a - b).collect();
        let ((d_th, d_load), (d_elev, uplift)) = rayon::join(
            || rayon::join(|| tr.prolong(&d_th), || tr.prolong(&d_load)),
            || rayon::join(|| tr.prolong(&elev_inc), || tr.prolong(&g.uplift_m_yr)),
        );
        drop(sp);
        let sp = crate::prof::span("tp/leaves_of");
        let thickness = std::mem::take(&mut self.crust.thickness_m);
        self.crust = leaves_of_impl(&self.plates, &tr, self.params.tectonics.continental_share_mix, false);
        self.crust.thickness_m = thickness;
        self.crust.thickness_m.par_iter_mut().zip(d_th.par_iter()).for_each(|(t, &d)| *t = (*t + d).max(0.0));
        let (elev, load, up) = self.fields.values_mut3(H.elevation, H.surface_load, H.uplift);
        elev.par_iter_mut().zip(d_elev.par_iter()).for_each(|(h, &d)| *h += d);
        load.par_iter_mut().zip(d_load.par_iter()).for_each(|(l, &d)| *l += d);
        up.copy_from_slice(&uplift);
        drop(sp);
        let sp = crate::prof::span("tp/fade_detail");
        self.fade_detail(&tr, dt);
        drop(sp);
        let g = &mut self.crust_grid;
        g.synced_thickness.clone_from(&self.crust.thickness_m);
        g.synced_load.copy_from_slice(self.fields.values(H.surface_load));
    }

    /// Sub-grid relief fades as the crust moves on under the leaves (plan
    /// §3.1): each leaf's departure from the grid in thickness and surface
    /// load loses `min(1, v·dt / D)` of itself, `v` its plate's speed there,
    /// `D` = `interior.detail_memory_km`. What is taken is made mean-free
    /// per node, so the grid's crust (and its volume) is unchanged.
    fn fade_detail(&mut self, tr: &Transfer, dt: f64) {
        let d_m = self.params.tectonics.detail_memory_km * 1000.0;
        if d_m <= 0.0 {
            return;
        }
        let r = self.params.radius_m;
        let plates = &self.plates.plates;
        let space = &self.space;
        let keep: Vec<f64> = self
            .crust
            .plate
            .par_iter()
            .enumerate()
            .map(|(i, &k)| {
                let v = plates.get(k as usize).map_or(0.0, |p| crate::geom::length(p.velocity(space.sample_pos(i), r)));
                (v * dt / d_m).min(1.0)
            })
            .collect();
        tr.fade_anomaly(&mut self.crust.thickness_m, &self.plates.thickness_m, &keep);
        tr.fade_anomaly(self.fields.values_mut(H.surface_load), &self.crust_grid.load_m, &keep);
        for t in &mut self.crust.thickness_m {
            *t = t.max(0.0);
        }
    }

    /// Staggered plate dynamics tick on the crust grid (0d plan §3.4).
    /// Returns `true` on the final tick of the plate cycle.
    pub(crate) fn plate_dynamics_stagger_tick(&mut self, dt: f64, slot: u32, cadence: u32) -> bool {
        let tr = self.crust_grid.transfer(&self.space);
        let (tp, r) = (&self.params.tectonics, self.params.radius_m);
        if tr.is_identity() {
            let finished = self.plates.dynamics_stagger_tick(
                &self.crust_grid.space,
                tp,
                r,
                dt,
                slot,
                cadence,
                self.fields.values_mut(H.elevation),
            );
            self.crust.plate.clone_from(&self.plates.plate);
            self.crust.dynamic_topo.clone_from(&self.plates.dynamic_topo);
            return finished;
        }
        let mut elev_inc = vec![0.0; tr.nodes()];
        let finished = self.plates.dynamics_stagger_tick(&self.crust_grid.space, tp, r, dt, slot, cadence, &mut elev_inc);
        if elev_inc.iter().any(|&d| d != 0.0) {
            for (h, d) in self.fields.values_mut(H.elevation).iter_mut().zip(tr.prolong(&elev_inc)) {
                *h += d;
            }
        }
        if finished || slot == cadence / 2 || slot == cadence.saturating_sub(2) {
            self.crust.plate = tr.inject(&self.plates.plate);
        }
        if finished {
            self.crust.dynamic_topo = tr.prolong(&self.plates.dynamic_topo);
        }
        finished
    }

    /// The leaf holding crust-grid node `n`'s sample (for the change list).
    pub(crate) fn leaf_of_node(&mut self, n: usize) -> usize {
        self.crust_grid.transfer(&self.space).leaf_of(n)
    }
}

/// The share the isostasy uses: `mix · share + (1 − mix) · crust type`
/// (exactly the crust type at `mix` 0).
fn share_of(continental: &[bool], share: &[f64], mix: f64) -> Vec<f64> {
    continental
        .iter()
        .zip(share)
        .map(|(&c, &s)| {
            let b = if c { 1.0 } else { 0.0 };
            if mix <= 0.0 { b } else if mix >= 1.0 { s } else { mix * s + (1.0 - mix) * b }
        })
        .collect()
}

/// The leaf arrays from the grid's: classes from the node holding each
/// leaf's sample, smooth quantities prolonged; `thickness_m` prolonged too
/// (callers that keep leaf relief replace it).
pub(crate) fn leaves_of(t: &Tectonics, tr: &Transfer, mix: f64) -> Crust {
    leaves_of_impl(t, tr, mix, true)
}

fn leaves_of_impl(t: &Tectonics, tr: &Transfer, mix: f64, include_thickness: bool) -> Crust {
    let (((continental, share_raw), (plate, age_myr)), ((boundary, convergence_m_yr), (thickness_m, (tectonic_m, dynamic_topo)))) =
        rayon::join(
            || {
                rayon::join(
                    || rayon::join(|| tr.inject(&t.continental), || tr.prolong(&t.continental_share)),
                    || rayon::join(|| tr.inject(&t.plate), || tr.inject(&t.age_myr)),
                )
            },
            || {
                rayon::join(
                    || rayon::join(|| tr.inject(&t.boundary), || tr.inject(&t.convergence_m_yr)),
                    || {
                        rayon::join(
                            || if include_thickness { tr.prolong(&t.thickness_m) } else { Vec::new() },
                            || rayon::join(|| tr.prolong(&t.tectonic_m), || tr.prolong(&t.dynamic_topo)),
                        )
                    },
                )
            },
        );
    let continental_share: Vec<f64> = continental
        .par_iter()
        .zip(share_raw.par_iter())
        .map(|(&c, &s)| {
            let b = if c { 1.0 } else { 0.0 };
            let s = s.clamp(0.0, 1.0);
            if mix <= 0.0 { b } else if mix >= 1.0 { s } else { mix * s + (1.0 - mix) * b }
        })
        .collect();
    Crust {
        plate,
        continental_share,
        continental,
        age_myr,
        boundary,
        convergence_m_yr,
        thickness_m,
        tectonic_m,
        dynamic_topo,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Params;

    fn refined_world() -> World {
        let space = crate::grid::refined_around(5, 3, [0.3, -0.5, 0.6], 0.8, 2);
        let p = Params::default();
        let fields = World::noise_fields(&space, 3, &p);
        World::assemble(space, fields, 3, p)
    }

    /// Σ thickness·area on the leaves and on the grid, relative difference.
    fn volume_gap(w: &mut World) -> f64 {
        let tr = w.crust_grid.transfer(&w.space);
        let (a, b) = (tr.leaf_total(&w.crust.thickness_m), tr.grid_total(&w.plates.thickness_m));
        (a - b).abs() / b
    }

    /// On a refined tree the leaves hold the grid's crust volume, tick
    /// after tick, and a saved world runs on as the unsaved one does.
    #[test]
    fn a_refined_world_keeps_the_grid_crust() {
        let mut w = refined_world();
        assert!(!w.crust_grid.transfer(&w.space).is_identity());
        assert_eq!(w.crust_grid.level(), 5);
        let gap = volume_gap(&mut w);
        assert!(gap < 1e-12, "at creation: {gap}");
        for _ in 0..15 {
            w.step(1e5);
            let gap = volume_gap(&mut w);
            assert!(gap < 1e-12, "at {} yr: {gap}", w.time_yr);
        }
        let mut b = World::from_snapshot_bytes(&w.snapshot_bytes().unwrap()).unwrap();
        for _ in 0..5 {
            w.step(1e5);
            b.step(1e5);
        }
        assert_eq!(w.digest(), b.digest());
    }

    /// Coarse views (climate, gyres, life regions) stay uniform on a refined
    /// tree, and `Params::check_levels` rejects levels above the start level.
    #[test]
    fn coarse_views_stay_uniform_and_check_levels_enforces_bounds() {
        let mut p = Params::default();
        assert!(p.check_levels(7).is_ok());
        assert!(p.check_levels(5).is_ok());
        assert!(p.check_levels(4).is_err(), "climate_level=5 > start=4 must fail");
        p.climate_level = 4;
        assert!(p.check_levels(4).is_err(), "gyre_level=5 > climate_level=4 must fail");
        p.climate.gyre_level = 4;
        assert!(p.check_levels(4).is_ok());
        p.evolution.region_level = 5;
        assert!(p.check_levels(4).is_err(), "regions_level=5 > start=4 must fail");

        // On a refined tree (floor 5, refined to 7), climate and life views
        // are clamped to floor 5 (uniform), never finest 7.
        let space = crate::grid::refined_around(5, 3, [0.3, -0.5, 0.6], 0.6, 2);
        let mut p = Params::default();
        p.climate_level = 6;
        p.evolution.region_level = 6;
        let fields = World::noise_fields(&space, 3, &p);
        let w = World::assemble(space, fields, 3, p);
        assert_eq!(w.climate_grid.level, 5);
        assert_eq!(w.life.region_level(), 5);
    }
}
