//! Run the climate on a coarse view of the world's space.
//!
//! Climate fields (temperature, rain, wind, currents) are smooth, so the
//! climate runs on the tree seen at `numerics.climate_level` (cube level 5
//! by default, ~290 km) at a fraction of the leaves' cost. Terrain is
//! restricted onto the view (area-weighted mean, and the deepest basin per
//! node), the climate runs there, and its fields are prolonged back to
//! every leaf with the space's smooth kernel (`sample` at the leaf's
//! sample point), so node edges never show. Temperature gets a lapse-rate
//! correction for each leaf's own elevation, so a peak stays colder than
//! the valley beside it.

use std::sync::Arc;

use rayon::prelude::*;

use crate::climate::{Climate, ClimateParams};
use crate::geom::{V3, dot, tangent_frame};
use sim_space::{CoarseView, Space, Stencils};

/// Climate fields on the leaves.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ClimateFields {
    pub temperature_c: Vec<f64>,
    pub precip_m_yr: Vec<f64>,
    pub runoff_m_yr: Vec<f64>,
    pub vegetation: Vec<f64>,
    pub wind: Vec<[f64; 2]>,
    pub current: Vec<[f64; 2]>,
    pub gyre_current: Vec<[f64; 2]>,
    pub sst_anomaly: Vec<f64>,
    pub upwelling_k: Vec<f64>,
    pub dust_source_m_yr: Vec<f64>,
    pub dust_deposition_m_yr: Vec<f64>,
    /// The seasons (`climate::seasons`): half the yearly temperature
    /// range, K; the rain's yearly cycle (relative amplitude) and when it
    /// peaks (fraction of the year after the warmest month).
    pub temperature_amplitude_k: Vec<f64>,
    pub precip_seasonality: Vec<f64>,
    pub precip_phase: Vec<f64>,
    pub global_mean_c: f64,
    pub itcz_deg: f64,
    /// Solar luminosity factor `L(t) / L_0` (Gough 1981).
    #[serde(default)]
    pub solar_factor: f64,
    /// Global ozone UV shield (`0..=1`) derived from atmospheric O₂.
    #[serde(default)]
    pub ozone_shield: f64,
    /// Surface biologically effective UV flux relative to modern Earth (~1.0).
    #[serde(default)]
    pub surface_uv_factor: f64,
}

/// Per-tick tendency of [`ClimateFields`] published when climate solves on a
/// multi-tick cadence (0d plan §3.4).
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ClimateTendency {
    pub rate: ClimateFields,
    pub ticks_left: u32,
}

impl ClimateTendency {
    /// Set per-tick linear tendency `(solved - current) / cadence`.
    pub fn set(&mut self, current: &ClimateFields, solved: &ClimateFields, cadence: u32) {
        let inv = 1.0 / cadence.max(1) as f64;
        let diff = |a: &[f64], b: &[f64]| -> Vec<f64> {
            a.par_iter().zip(b.par_iter()).map(|(&s, &c)| (s - c) * inv).collect()
        };
        let diff2 = |a: &[[f64; 2]], b: &[[f64; 2]]| -> Vec<[f64; 2]> {
            a.par_iter().zip(b.par_iter()).map(|(s, c)| [(s[0] - c[0]) * inv, (s[1] - c[1]) * inv]).collect()
        };
        self.rate = ClimateFields {
            temperature_c: diff(&solved.temperature_c, &current.temperature_c),
            precip_m_yr: diff(&solved.precip_m_yr, &current.precip_m_yr),
            runoff_m_yr: diff(&solved.runoff_m_yr, &current.runoff_m_yr),
            vegetation: diff(&solved.vegetation, &current.vegetation),
            wind: diff2(&solved.wind, &current.wind),
            current: diff2(&solved.current, &current.current),
            gyre_current: diff2(&solved.gyre_current, &current.gyre_current),
            sst_anomaly: diff(&solved.sst_anomaly, &current.sst_anomaly),
            upwelling_k: diff(&solved.upwelling_k, &current.upwelling_k),
            dust_source_m_yr: diff(&solved.dust_source_m_yr, &current.dust_source_m_yr),
            dust_deposition_m_yr: diff(&solved.dust_deposition_m_yr, &current.dust_deposition_m_yr),
            temperature_amplitude_k: diff(&solved.temperature_amplitude_k, &current.temperature_amplitude_k),
            precip_seasonality: diff(&solved.precip_seasonality, &current.precip_seasonality),
            precip_phase: diff(&solved.precip_phase, &current.precip_phase),
            global_mean_c: (solved.global_mean_c - current.global_mean_c) * inv,
            itcz_deg: (solved.itcz_deg - current.itcz_deg) * inv,
            solar_factor: 0.0,
            ozone_shield: 0.0,
            surface_uv_factor: 0.0,
        };
        self.ticks_left = cadence;
    }

    /// Apply one tick of the tendency to `cur`. Returns `true` if applied.
    pub fn apply(&mut self, cur: &mut ClimateFields) -> bool {
        if self.ticks_left == 0 || self.rate.temperature_c.len() != cur.temperature_c.len() {
            return false;
        }
        let r = &self.rate;
        let add = |dst: &mut [f64], src: &[f64]| {
            dst.par_iter_mut().zip(src.par_iter()).for_each(|(d, &s)| *d += s);
        };
        let add_nonneg = |dst: &mut [f64], src: &[f64]| {
            dst.par_iter_mut().zip(src.par_iter()).for_each(|(d, &s)| *d = (*d + s).max(0.0));
        };
        let add_unit = |dst: &mut [f64], src: &[f64]| {
            dst.par_iter_mut().zip(src.par_iter()).for_each(|(d, &s)| *d = (*d + s).clamp(0.0, 1.0));
        };
        let add2 = |dst: &mut [[f64; 2]], src: &[[f64; 2]]| {
            dst.par_iter_mut().zip(src.par_iter()).for_each(|(d, s)| {
                d[0] += s[0];
                d[1] += s[1];
            });
        };
        add(&mut cur.temperature_c, &r.temperature_c);
        add_nonneg(&mut cur.precip_m_yr, &r.precip_m_yr);
        add_nonneg(&mut cur.runoff_m_yr, &r.runoff_m_yr);
        add_unit(&mut cur.vegetation, &r.vegetation);
        add2(&mut cur.wind, &r.wind);
        add2(&mut cur.current, &r.current);
        add2(&mut cur.gyre_current, &r.gyre_current);
        add(&mut cur.sst_anomaly, &r.sst_anomaly);
        add_nonneg(&mut cur.upwelling_k, &r.upwelling_k);
        add_nonneg(&mut cur.dust_source_m_yr, &r.dust_source_m_yr);
        add_nonneg(&mut cur.dust_deposition_m_yr, &r.dust_deposition_m_yr);
        if cur.temperature_amplitude_k.len() == r.temperature_amplitude_k.len() {
            add_nonneg(&mut cur.temperature_amplitude_k, &r.temperature_amplitude_k);
            add_unit(&mut cur.precip_seasonality, &r.precip_seasonality);
            add_unit(&mut cur.precip_phase, &r.precip_phase);
        }
        cur.global_mean_c += r.global_mean_c;
        cur.itcz_deg += r.itcz_deg;
        self.ticks_left -= 1;
        true
    }

    /// Remap stored tendency arrays across a refinement pass in one parallel pass.
    pub fn remap(&mut self, remap: &sim_space::Remap, _space: &Space) {
        if self.ticks_left == 0 || self.rate.temperature_c.is_empty() {
            self.ticks_left = 0;
            self.rate = ClimateFields::default();
            return;
        }
        use sim_space::Origin;
        let n = remap.origin.len();
        let r = &self.rate;
        let has_seasons = r.temperature_amplitude_k.len() == remap.old_keys.len();
        let mut temperature_c = vec![0.0; n];
        let mut precip_m_yr = vec![0.0; n];
        let mut runoff_m_yr = vec![0.0; n];
        let mut vegetation = vec![0.0; n];
        let mut wind = vec![[0.0; 2]; n];
        let mut current = vec![[0.0; 2]; n];
        let mut gyre_current = vec![[0.0; 2]; n];
        let mut sst_anomaly = vec![0.0; n];
        let mut upwelling_k = vec![0.0; n];
        let mut dust_source_m_yr = vec![0.0; n];
        let mut dust_deposition_m_yr = vec![0.0; n];
        let mut temperature_amplitude_k = if has_seasons { vec![0.0; n] } else { Vec::new() };
        let mut precip_seasonality = if has_seasons { vec![0.0; n] } else { Vec::new() };
        let mut precip_phase = if has_seasons { vec![0.0; n] } else { Vec::new() };
        let origin = &remap.origin;
        (
            (
                temperature_c.par_iter_mut(),
                precip_m_yr.par_iter_mut(),
                runoff_m_yr.par_iter_mut(),
                vegetation.par_iter_mut(),
            )
                .into_par_iter(),
            (wind.par_iter_mut(), current.par_iter_mut(), gyre_current.par_iter_mut()).into_par_iter(),
            (
                sst_anomaly.par_iter_mut(),
                upwelling_k.par_iter_mut(),
                dust_source_m_yr.par_iter_mut(),
                dust_deposition_m_yr.par_iter_mut(),
            )
                .into_par_iter(),
        )
            .into_par_iter()
            .enumerate()
            .for_each(|(i, ((temp, precip, runoff, veg), (w, cur, gy), (sst, upw, dsrc, ddep)))| match origin[i] {
                Origin::Same { old: j } | Origin::Child { parent: j, .. } => {
                    let ju = j as usize;
                    *temp = r.temperature_c[ju];
                    *precip = r.precip_m_yr[ju];
                    *runoff = r.runoff_m_yr[ju];
                    *veg = r.vegetation[ju];
                    *w = r.wind[ju];
                    *cur = r.current[ju];
                    *gy = r.gyre_current[ju];
                    *sst = r.sst_anomaly[ju];
                    *upw = r.upwelling_k[ju];
                    *dsrc = r.dust_source_m_yr[ju];
                    *ddep = r.dust_deposition_m_yr[ju];
                }
                Origin::Merged { first } => {
                    let f = first as usize;
                    let avg = |v: &[f64]| 0.25 * (v[f] + v[f + 1] + v[f + 2] + v[f + 3]);
                    let avg2 = |v: &[[f64; 2]]| {
                        [
                            0.25 * (v[f][0] + v[f + 1][0] + v[f + 2][0] + v[f + 3][0]),
                            0.25 * (v[f][1] + v[f + 1][1] + v[f + 2][1] + v[f + 3][1]),
                        ]
                    };
                    *temp = avg(&r.temperature_c);
                    *precip = avg(&r.precip_m_yr);
                    *runoff = avg(&r.runoff_m_yr);
                    *veg = avg(&r.vegetation);
                    *w = avg2(&r.wind);
                    *cur = avg2(&r.current);
                    *gy = avg2(&r.gyre_current);
                    *sst = avg(&r.sst_anomaly);
                    *upw = avg(&r.upwelling_k);
                    *dsrc = avg(&r.dust_source_m_yr);
                    *ddep = avg(&r.dust_deposition_m_yr);
                }
            });
        if has_seasons {
            (
                temperature_amplitude_k.par_iter_mut(),
                precip_seasonality.par_iter_mut(),
                precip_phase.par_iter_mut(),
            )
                .into_par_iter()
                .enumerate()
                .for_each(|(i, (amp, seas, ph))| match origin[i] {
                    Origin::Same { old: j } | Origin::Child { parent: j, .. } => {
                        let ju = j as usize;
                        *amp = r.temperature_amplitude_k[ju];
                        *seas = r.precip_seasonality[ju];
                        *ph = r.precip_phase[ju];
                    }
                    Origin::Merged { first } => {
                        let f = first as usize;
                        let avg = |v: &[f64]| 0.25 * (v[f] + v[f + 1] + v[f + 2] + v[f + 3]);
                        *amp = avg(&r.temperature_amplitude_k);
                        *seas = avg(&r.precip_seasonality);
                        *ph = avg(&r.precip_phase);
                    }
                });
        }
        self.rate = ClimateFields {
            temperature_c,
            precip_m_yr,
            runoff_m_yr,
            vegetation,
            wind,
            current,
            gyre_current,
            sst_anomaly,
            upwelling_k,
            dust_source_m_yr,
            dust_deposition_m_yr,
            temperature_amplitude_k,
            precip_seasonality,
            precip_phase,
            global_mean_c: r.global_mean_c,
            itcz_deg: r.itcz_deg,
            solar_factor: 0.0,
            ozone_shield: 0.0,
            surface_uv_factor: 0.0,
        };
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct ClimateGrid {
    /// The view's level (cube level; leaves coarser than it stay leaves).
    pub level: u8,
    pub climate: Climate,
    /// Restricted terrain heights and basin depths cached for the duration of
    /// a multi-tick spread climate cycle (saved for mid-cycle snapshot replay).
    #[serde(default)]
    cycle_h: Vec<f64>,
    #[serde(default)]
    cycle_basin: Vec<f64>,
    /// Seasonal fields computed on tick 0 of a spread climate cycle (to balance
    /// CPU cost with tick 1's prolongation) and attached on publish.
    #[serde(default)]
    pub(crate) cycle_amp: Vec<f64>,
    #[serde(default)]
    pub(crate) cycle_seas: Vec<f64>,
    #[serde(default)]
    pub(crate) cycle_phase: Vec<f64>,
    /// The view and the leaf ↔ node lookups: pure geometry, rebuilt on
    /// load (`restore_geometry`).
    #[serde(skip)]
    geo: Option<Arc<GridGeometry>>,
}

#[derive(Clone)]
pub(crate) struct GridGeometry {
    view: CoarseView,
    /// Leaf → node interpolation stencil.
    stencil: Stencils,
    fine_frame: Vec<(V3, V3)>,
    coarse_frame: Vec<(V3, V3)>,
}

impl GridGeometry {
    pub(crate) fn new(fine: &Space, level: u8) -> Self {
        let view = fine.level_view(level);
        let stencil = Stencils::new(view.space(), fine.samples());
        let fine_frame = fine.samples().iter().map(|&p| tangent_frame(p)).collect();
        let coarse_frame = view.space().samples().iter().map(|&p| tangent_frame(p)).collect();
        GridGeometry { view, stencil, fine_frame, coarse_frame }
    }

    /// Same as [`GridGeometry::new`], built serially on the calling thread
    /// (for background refinement so rayon cores stay free).
    pub(crate) fn new_serial(fine: &Space, level: u8) -> Self {
        let view = fine.level_view_serial(level);
        let stencil = Stencils::new_serial(view.space(), fine.samples());
        let fine_frame = fine.samples().iter().map(|&p| tangent_frame(p)).collect();
        let coarse_frame = view.space().samples().iter().map(|&p| tangent_frame(p)).collect();
        GridGeometry { view, stencil, fine_frame, coarse_frame }
    }

    /// Incrementally update `old` geometry across a refinement `origin`:
    /// reuses the coarse climate space, `coarse_frame`, and unchanged leaf
    /// stencils and tangent frames bit-for-bit.
    pub(crate) fn remap_serial(old: &GridGeometry, fine: &Space, origin: &[sim_space::Origin]) -> Self {
        use sim_space::Origin;
        let view = fine.level_view_with_space(old.view.level(), old.view.space().clone());
        let stencil = Stencils::remap_serial(&old.stencil, origin, view.space(), fine.samples());
        let fine_frame: Vec<(V3, V3)> = origin
            .iter()
            .enumerate()
            .map(|(i, &o)| match o {
                Origin::Same { old: j } => old.fine_frame[j as usize],
                Origin::Child { .. } | Origin::Merged { .. } => tangent_frame(fine.sample_pos(i)),
            })
            .collect();
        GridGeometry { view, stencil, fine_frame, coarse_frame: old.coarse_frame.clone() }
    }

    /// A climate field at leaf `i`.
    #[inline]
    fn up_at(&self, i: usize, c: &[f64]) -> f64 {
        self.stencil.apply(i, c)
    }

    /// A vector field (local east/north) at leaf `i`, interpolated
    /// through 3D.
    #[inline]
    fn up_vec_at(&self, i: usize, c: &[[f64; 2]]) -> [f64; 2] {
        let mut v = [0.0; 3];
        for (j, w) in self.stencil.row(i) {
            let (e, n) = self.coarse_frame[j];
            for d in 0..3 {
                v[d] += w * (e[d] * c[j][0] + n[d] * c[j][1]);
            }
        }
        let (e, n) = self.fine_frame[i];
        [dot(v, e), dot(v, n)]
    }
}

impl ClimateGrid {
    pub fn new(fine: &Space, level: u8) -> Self {
        let floor = fine.keys().iter().map(|k| k.level()).min().unwrap_or(0);
        let geo = GridGeometry::new(fine, level.min(floor));
        let climate = Climate::new(geo.view.space());
        ClimateGrid {
            level: geo.view.level(),
            climate,
            cycle_h: Vec::new(),
            cycle_basin: Vec::new(),
            cycle_amp: Vec::new(),
            cycle_seas: Vec::new(),
            cycle_phase: Vec::new(),
            geo: Some(Arc::new(geo)),
        }
    }

    /// Rebuild the geometry a snapshot leaves out.
    pub(crate) fn restore_geometry(&mut self, fine: &Space) {
        let geo = GridGeometry::new(fine, self.level);
        self.climate.restore_geometry(geo.view.space());
        self.geo = Some(Arc::new(geo));
    }

    /// Shared handle to the current geometry for O(1) hand-off to the
    /// background refinement builder.
    pub(crate) fn geo_arc(&self) -> Option<Arc<GridGeometry>> {
        self.geo.clone()
    }

    /// Install pre-built geometry after a refinement pass (the coarse climate
    /// space itself is unchanged because `level <= start_level`).
    pub(crate) fn set_geometry(&mut self, geo: GridGeometry) {
        self.geo = Some(Arc::new(geo));
    }

    /// The climate's own space (the view's nodes).
    pub fn space(&self) -> &Space {
        self.view().space()
    }

    /// The coarse view the climate runs on.
    pub fn view(&self) -> &CoarseView {
        &self.geo.as_deref().expect("climate grid geometry is built at creation and on load").view
    }

    /// A field on the view's nodes, prolonged to every leaf with the
    /// smooth kernel the climate's own fields use.
    pub fn prolong(&self, coarse: &[f64]) -> Vec<f64> {
        let geo = self.geo.as_deref().expect("climate grid geometry is built at creation and on load");
        (0..geo.stencil.len()).map(|i| geo.up_at(i, coarse)).collect()
    }

    /// Glacier cover per leaf (0–1; empty = none known yet, so the
    /// climate's temperature rule stands in), restricted onto the view as
    /// each node's glaciated share.
    pub fn set_glaciers(&mut self, fine: &Space, cover: &[f64]) {
        let geo = self.geo.as_deref().expect("climate grid geometry is built at creation and on load");
        self.climate.ice_share = if cover.is_empty() { Vec::new() } else { geo.view.restrict_mean(fine, cover) };
    }

    /// Bare-land planetary albedo per leaf from exposed rock columns (0e E2;
    /// empty when `atmosphere.rock_albedo_weight == 0`).
    pub fn set_rock_albedo(&mut self, fine: &Space, leaf_albedo: &[f64]) {
        let geo = self.geo.as_deref().expect("climate grid geometry is built at creation and on load");
        self.climate.rock_albedo = if leaf_albedo.is_empty() { Vec::new() } else { geo.view.restrict_mean(fine, leaf_albedo) };
    }

    /// Run the climate on the view and return fields on the leaves.
    /// `glaciers` is the glacier cover per leaf (empty: the temperature
    /// rule decides where plants can't grow).
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        p: &ClimateParams,
        fine: &Space,
        h: &[f64],
        basin_depth: &[f64],
        sea: f64,
        radius_m: f64,
        iterations: usize,
        gyres: bool,
        glaciers: &[f64],
    ) -> ClimateFields {
        let geo = self.geo.as_deref().expect("climate grid geometry is built at creation and on load");
        let h_c = geo.view.restrict_mean(fine, h);
        let basin_c = geo.view.restrict_max(basin_depth);
        self.climate.update(p, geo.view.space(), &h_c, sea, radius_m, iterations, gyres, Some(&basin_c));
        self.prolong_fields_with_hc(p, fine, h, &h_c, sea, glaciers)
    }

    /// Run one tick of spread gyre iterations and advance the gyre tendency on
    /// the coarse climate space.
    #[allow(clippy::too_many_arguments)]
    pub fn step_gyres_spread(
        &mut self,
        p: &ClimateParams,
        fine: &Space,
        h: &[f64],
        sea: f64,
        radius_m: f64,
        start_cycle: bool,
        publish: bool,
        cadence: u32,
    ) {
        let geo = self.geo.as_deref().expect("climate grid geometry is built at creation and on load");
        if self.cycle_h.len() != geo.view.len() {
            self.cycle_h = geo.view.restrict_mean(fine, h);
        }
        let t0 = std::time::Instant::now();
        self.climate.gyres_spread_tick(p, geo.view.space(), &self.cycle_h, sea, radius_m, start_cycle, publish, cadence);
        self.climate.timings[3] += t0.elapsed();
    }

    /// First tick of a multi-tick spread climate cycle: restrict terrain, run
    /// radiation, winds, and ocean SST/currents.
    #[allow(clippy::too_many_arguments)]
    pub fn step_phase_a(&mut self, p: &ClimateParams, fine: &Space, h: &[f64], basin_depth: &[f64], sea: f64, radius_m: f64) {
        let geo = self.geo.as_deref().expect("climate grid geometry is built at creation and on load");
        self.cycle_h = geo.view.restrict_mean(fine, h);
        self.cycle_basin = geo.view.restrict_max(basin_depth);
        self.climate.update_phase_a(p, geo.view.space(), &self.cycle_h, sea, radius_m);
    }

    /// Moisture/vegetation/dust tick of a multi-tick spread climate cycle;
    /// when `finish` is true, prolongs and returns the solved [`ClimateFields`].
    #[allow(clippy::too_many_arguments)]
    pub fn step_phase_b(
        &mut self,
        p: &ClimateParams,
        fine: &Space,
        h: &[f64],
        sea: f64,
        radius_m: f64,
        iterations: usize,
        glaciers: &[f64],
        finish: bool,
    ) -> Option<ClimateFields> {
        let geo = self.geo.as_deref().expect("climate grid geometry is built at creation and on load");
        if self.cycle_h.len() != geo.view.len() {
            self.cycle_h = geo.view.restrict_mean(fine, h);
        }
        let basin_opt = if self.cycle_basin.len() == geo.view.len() { Some(self.cycle_basin.as_slice()) } else { None };
        self.climate.update_phase_b(p, geo.view.space(), &self.cycle_h, sea, radius_m, iterations, basin_opt, finish);
        if finish {
            let h_c = self.cycle_h.clone();
            Some(self.prolong_fields_with_hc(p, fine, h, &h_c, sea, glaciers))
        } else {
            None
        }
    }

    /// Re-prolong the already-solved coarse climate onto `fine` (used after a
    /// refinement pass so leaf climate arrays match the new tree immediately).
    pub fn prolong_fields(&self, p: &ClimateParams, fine: &Space, h: &[f64], sea: f64, glaciers: &[f64]) -> ClimateFields {
        let geo = self.geo.as_deref().expect("climate grid geometry is built at creation and on load");
        let h_c = geo.view.restrict_mean(fine, h);
        self.prolong_fields_with_hc(p, fine, h, &h_c, sea, glaciers)
    }

    /// Incrementally remap `old` leaf climate fields across `remap`: unchanged
    /// leaves copy their existing values, and newly split/merged leaves are
    /// prolonged fresh from the coarse climate grid (exact, ~10× faster).
    #[allow(clippy::too_many_arguments)]
    pub fn remap_fields(
        &self,
        old: &ClimateFields,
        remap: &sim_space::Remap,
        p: &ClimateParams,
        fine: &Space,
        h: &[f64],
        sea: f64,
        glaciers: &[f64],
    ) -> ClimateFields {
        use sim_space::Origin;
        let geo = self.geo.as_deref().expect("climate grid geometry is built at creation and on load");
        let c = &self.climate;
        let h_c = geo.view.restrict_mean(fine, h);
        let surf_c: Vec<f64> = h_c.iter().map(|&x| x.max(sea)).collect();
        let n = fine.len();
        let mut temperature_c = vec![0.0; n];
        let mut precip_m_yr = vec![0.0; n];
        let mut runoff_m_yr = vec![0.0; n];
        let mut vegetation = vec![0.0; n];
        let mut wind = vec![[0.0; 2]; n];
        let mut current = vec![[0.0; 2]; n];
        let mut gyre_current = vec![[0.0; 2]; n];
        let mut sst_anomaly = vec![0.0; n];
        let mut upwelling_k = vec![0.0; n];
        let mut dust_source_m_yr = vec![0.0; n];
        let mut dust_deposition_m_yr = vec![0.0; n];
        let origin = &remap.origin;
        (
            (
                temperature_c.par_iter_mut(),
                precip_m_yr.par_iter_mut(),
                runoff_m_yr.par_iter_mut(),
                vegetation.par_iter_mut(),
            )
                .into_par_iter(),
            (wind.par_iter_mut(), current.par_iter_mut(), gyre_current.par_iter_mut()).into_par_iter(),
            (
                sst_anomaly.par_iter_mut(),
                upwelling_k.par_iter_mut(),
                dust_source_m_yr.par_iter_mut(),
                dust_deposition_m_yr.par_iter_mut(),
            )
                .into_par_iter(),
        )
            .into_par_iter()
            .enumerate()
            .for_each(|(i, ((temp, precip, runoff, veg), (wind, cur, gyre), (sst, upw, dsrc, ddep)))| match origin[i] {
                Origin::Same { old: j } => {
                    let ju = j as usize;
                    *temp = old.temperature_c[ju];
                    *precip = old.precip_m_yr[ju];
                    *runoff = old.runoff_m_yr[ju];
                    *veg = old.vegetation[ju];
                    *wind = old.wind[ju];
                    *cur = old.current[ju];
                    *gyre = old.gyre_current[ju];
                    *sst = old.sst_anomaly[ju];
                    *upw = old.upwelling_k[ju];
                    *dsrc = old.dust_source_m_yr[ju];
                    *ddep = old.dust_deposition_m_yr[ju];
                }
                Origin::Child { .. } | Origin::Merged { .. } => {
                    let land = h[i] > sea;
                    *temp = geo.up_at(i, &c.temperature_c);
                    *temp -= p.lapse_k_per_km * (h[i].max(sea) - geo.up_at(i, &surf_c)) / 1000.0;
                    *precip = geo.up_at(i, &c.precip_m_yr);
                    let v = geo.up_at(i, &c.vegetation);
                    *runoff = if land { *precip * (1.0 - p.et_fraction(*precip, *temp, v)) } else { 0.0 };
                    let iced = match glaciers.get(i) {
                        Some(&g) => g >= 1.0,
                        None => *temp < p.ice_temp_c,
                    };
                    *veg = if h[i] <= sea || iced { 0.0 } else { v };
                    *wind = geo.up_vec_at(i, &c.wind);
                    *cur = if land { [0.0; 2] } else { geo.up_vec_at(i, &c.current) };
                    *gyre = if land { [0.0; 2] } else { geo.up_vec_at(i, &c.gyre_current) };
                    *sst = if land { 0.0 } else { geo.up_at(i, &c.sst_anomaly) };
                    *upw = if land { 0.0 } else { geo.up_at(i, &c.upwelling_k) };
                    *dsrc = if h[i] <= sea { 0.0 } else { geo.up_at(i, &c.dust_source_m_yr) };
                    *ddep = geo.up_at(i, &c.dust_deposition_m_yr);
                }
            });
        ClimateFields {
            temperature_c,
            precip_m_yr,
            runoff_m_yr,
            vegetation,
            wind,
            current,
            gyre_current,
            sst_anomaly,
            upwelling_k,
            dust_source_m_yr,
            dust_deposition_m_yr,
            temperature_amplitude_k: if old.temperature_amplitude_k.is_empty() {
                Vec::new()
            } else {
                sim_space::fields::remap_mean(&old.temperature_amplitude_k, remap, fine)
            },
            precip_seasonality: if old.precip_seasonality.is_empty() {
                Vec::new()
            } else {
                sim_space::fields::remap_mean(&old.precip_seasonality, remap, fine)
            },
            precip_phase: if old.precip_phase.is_empty() {
                Vec::new()
            } else {
                sim_space::fields::remap_mean(&old.precip_phase, remap, fine)
            },
            global_mean_c: c.global_mean_c,
            itcz_deg: c.itcz_deg,
            solar_factor: c.solar_factor,
            ozone_shield: c.ozone_shield,
            surface_uv_factor: c.surface_uv_factor,
        }
    }

    fn prolong_fields_with_hc(&self, p: &ClimateParams, fine: &Space, h: &[f64], h_c: &[f64], sea: f64, glaciers: &[f64]) -> ClimateFields {
        let geo = self.geo.as_deref().expect("climate grid geometry is built at creation and on load");
        let c = &self.climate;
        let this = geo;

        // Back to the leaves in one parallel pass (each output was its
        // own pass, and with this little work per cell the passes' start-up
        // was most of the time). Every value is the same expression as
        // before, per cell, so the results are bit-identical.
        let n = fine.len();
        let mut temperature_c = vec![0.0; n];
        let mut precip_m_yr = vec![0.0; n];
        let mut runoff_m_yr = vec![0.0; n];
        let mut vegetation = vec![0.0; n];
        let mut wind = vec![[0.0; 2]; n];
        let mut current = vec![[0.0; 2]; n];
        let mut gyre_current = vec![[0.0; 2]; n];
        let mut sst_anomaly = vec![0.0; n];
        let mut upwelling_k = vec![0.0; n];
        let mut dust_source_m_yr = vec![0.0; n];
        let mut dust_deposition_m_yr = vec![0.0; n];
        let surf_c: Vec<f64> = h_c.iter().map(|&x| x.max(sea)).collect();
        // Nested tuple groups keep every zip small (avoiding Rayon's 12-tuple
        // arity limit) while staying in one zero-copy parallel pass.
        (
            (
                temperature_c.par_iter_mut(),
                precip_m_yr.par_iter_mut(),
                runoff_m_yr.par_iter_mut(),
                vegetation.par_iter_mut(),
            )
                .into_par_iter(),
            (wind.par_iter_mut(), current.par_iter_mut(), gyre_current.par_iter_mut()).into_par_iter(),
            (
                sst_anomaly.par_iter_mut(),
                upwelling_k.par_iter_mut(),
                dust_source_m_yr.par_iter_mut(),
                dust_deposition_m_yr.par_iter_mut(),
            )
                .into_par_iter(),
        )
            .into_par_iter()
            .enumerate()
            .for_each(|(i, ((temp, precip, runoff, veg), (wind, cur, gyre), (sst, upw, dsrc, ddep)))| {
                let land = h[i] > sea;
                // Lapse-rate correction from the climate node's mean surface
                // to the leaf's own surface.
                *temp = this.up_at(i, &c.temperature_c);
                *temp -= p.lapse_k_per_km * (h[i].max(sea) - this.up_at(i, &surf_c)) / 1000.0;
                // Land-only fields are zero at sea; runoff is recomputed on
                // the fine mesh so coastlines are sharp.
                *precip = this.up_at(i, &c.precip_m_yr);
                let v = this.up_at(i, &c.vegetation);
                *runoff = if land { *precip * (1.0 - p.et_fraction(*precip, *temp, v)) } else { 0.0 };
                let iced = match glaciers.get(i) {
                    Some(&g) => g >= 1.0,
                    None => *temp < p.ice_temp_c,
                };
                *veg = if h[i] <= sea || iced { 0.0 } else { v };
                *wind = this.up_vec_at(i, &c.wind);
                *cur = if land { [0.0; 2] } else { this.up_vec_at(i, &c.current) };
                *gyre = if land { [0.0; 2] } else { this.up_vec_at(i, &c.gyre_current) };
                *sst = if land { 0.0 } else { this.up_at(i, &c.sst_anomaly) };
                *upw = if land { 0.0 } else { this.up_at(i, &c.upwelling_k) };
                *dsrc = if h[i] <= sea { 0.0 } else { this.up_at(i, &c.dust_source_m_yr) };
                *ddep = this.up_at(i, &c.dust_deposition_m_yr);
            });

        ClimateFields {
            temperature_c,
            precip_m_yr,
            runoff_m_yr,
            vegetation,
            wind,
            current,
            gyre_current,
            sst_anomaly,
            upwelling_k,
            dust_source_m_yr,
            dust_deposition_m_yr,
            temperature_amplitude_k: Vec::new(),
            precip_seasonality: Vec::new(),
            precip_phase: Vec::new(),
            global_mean_c: c.global_mean_c,
            itcz_deg: c.itcz_deg,
            solar_factor: c.solar_factor,
            ozone_shield: c.ozone_shield,
            surface_uv_factor: c.surface_uv_factor,
        }
    }
}
