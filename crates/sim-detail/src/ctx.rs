//! Context tiles (`TileCtx`) shared across band 0 and band 1
//! (`docs/layer1-plan.md` §2 Step 2e, `docs/band1-spec.md` §4.5).
//!
//! Each context tile is built once at the coarsest tile level no larger than
//! `min(context_tile_m, finest_leaf_m / 8)` (`bands.toml [blend]`), cached by
//! [`sim_space::Key`], and evaluated by every finer band 0 / band 1 tile via
//! the same linear model so inputs are identical across the band edge by
//! construction.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use sim_core::dmath::DetMath;
use sim_space::{Key, Space};

use crate::scene::{PartialSimInputs, PlaceholderAdapter, ResolvedInputs, ScenesTable};
use crate::tables::BandsTable;

/// Default per-frame CPU budget for building new context tiles (milliseconds,
/// `docs/layer1-plan.md` §2 Step 2e and `docs/band1-spec.md` §5.1).
pub const CTX_BUDGET_MS: f64 = 2.0;

/// Default maximum cached context tiles (evicted by distance from camera).
pub const DEFAULT_CACHE_CAPACITY: usize = 512;

/// Process-wide loaded [`ScenesTable`] for placeholder resolution in [`TileCtx`].
pub fn scenes_table() -> &'static ScenesTable {
    static TABLE: OnceLock<ScenesTable> = OnceLock::new();
    TABLE.get_or_init(|| ScenesTable::load().unwrap_or_else(|e| panic!("scenes.toml: {e}")))
}

/// Process-wide `context_tile_m` from `bands.toml [blend]`.
pub fn default_context_tile_m() -> f64 {
    static VAL: OnceLock<f64> = OnceLock::new();
    *VAL.get_or_init(|| {
        BandsTable::load()
            .map(|b| b.blend.context_tile_m)
            .unwrap_or(150.0)
    })
}

/// Derive the context tile level (`1..=sim_space::MAX_LEVEL`) as the coarsest
/// cube-sphere level whose tile span `π/2 · R / 2^L` is at most
/// `min(context_tile_m, finest_leaf_m / 8)` (`band1-spec.md` §4.5).
pub fn context_tile_level(radius_m: f64, finest_leaf_m: f64, context_tile_m: f64) -> u8 {
    let target_m = context_tile_m.max(1.0).min((finest_leaf_m / 8.0).max(1.0));
    let face_span_m = std::f64::consts::FRAC_PI_2 * radius_m.max(1e5);
    let level = (face_span_m / target_m).log2_d().ceil().max(1.0) as u32;
    level.min(sim_space::MAX_LEVEL as u32) as u8
}

/// Context tile key containing unit simulation direction `dir_sim` at `level`.
#[inline]
pub fn context_key_for_dir(dir_sim: [f64; 3], level: u8) -> Key {
    Key::at(dir_sim, level)
}

/// Local tangent frame `(east, north)` at unit simulation direction `dir` (z = polar axis).
pub fn tangent_frame_sim(dir: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let pole = if dir[2].abs() < 0.99 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    // east = normalize(pole × dir)
    let ex = pole[1] * dir[2] - pole[2] * dir[1];
    let ey = pole[2] * dir[0] - pole[0] * dir[2];
    let ez = pole[0] * dir[1] - pole[1] * dir[0];
    let el = (ex * ex + ey * ey + ez * ez).sqrt().max(1e-12);
    let east = [ex / el, ey / el, ez / el];
    // north = dir × east
    let north = [
        dir[1] * east[2] - dir[2] * east[1],
        dir[2] * east[0] - dir[0] * east[2],
        dir[0] * east[1] - dir[1] * east[0],
    ];
    (east, north)
}

/// Linear model of a smooth sim field over one context tile:
/// `value(dx_m, dy_m) = value + grad_en[0] * dx_m + grad_en[1] * dy_m`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinearField {
    /// Field value at the context tile's centre.
    pub value: f32,
    /// Tangent gradient `(∂/∂east, ∂/∂north)` in field units per metre.
    pub grad_en: [f32; 2],
}

impl LinearField {
    /// Evaluate at local tangent offset `(dx_m, dy_m)` in metres from tile centre.
    #[inline]
    pub fn eval_offset(&self, dx_m: f32, dy_m: f32) -> f32 {
        self.value + self.grad_en[0] * dx_m + self.grad_en[1] * dy_m
    }

    /// Evaluate at unit simulation direction `dir_sim` on a planet of `radius_m`.
    #[inline]
    pub fn eval_dir(&self, centre: [f64; 3], east: [f64; 3], north: [f64; 3], dir_sim: [f64; 3], radius_m: f64) -> f32 {
        let d = [dir_sim[0] - centre[0], dir_sim[1] - centre[1], dir_sim[2] - centre[2]];
        let dx_m = ((d[0] * east[0] + d[1] * east[1] + d[2] * east[2]) * radius_m) as f32;
        let dy_m = ((d[0] * north[0] + d[1] * north[1] + d[2] * north[2]) * radius_m) as f32;
        self.eval_offset(dx_m, dy_m)
    }
}

/// One rock layer exposed in a context tile (placeholder until 0e rock columns).
#[derive(Clone, Debug, PartialEq)]
pub struct RockLayerSummary {
    pub material_id: String,
    pub thickness_m: f32,
}

/// Shared tile context for band 0 and band 1 (`band1-spec.md` §4.5).
#[derive(Clone, Debug)]
pub struct TileCtx {
    pub key: Key,
    /// Unit sphere centre in simulation axes (`z` polar).
    pub centre_sim: [f64; 3],
    pub east_sim: [f64; 3],
    pub north_sim: [f64; 3],
    /// Approximate tile side length (metres).
    pub span_m: f32,
    /// Local sim leaf spacing at the tile centre (metres).
    pub leaf_spacing_m: f32,
    /// Sampled linear models for core continuous fields.
    pub elevation_m: LinearField,
    pub roughness_m: LinearField,
    pub temperature_c: LinearField,
    pub precipitation_m_yr: LinearField,
    /// Resolved band 0/1 inputs (real sim fields + `PlaceholderAdapter` fallback).
    pub resolved: ResolvedInputs,
    /// Top rock layers (from 0e columns when present; placeholder from `resolved` until then).
    pub top_layers: Vec<RockLayerSummary>,
    /// Marks overlapping this context tile (populated in Layer 1 Step 7).
    pub mark_ids: Vec<u32>,
    /// Life order count active in this context tile's region (populated in Layer 1 Step 6).
    pub order_count: u32,
}

/// Snapshot of per-leaf sim fields handed to worker threads for building [`TileCtx`].
#[derive(Clone)]
pub struct CtxWorldSnapshot {
    pub space: Arc<Space>,
    pub radius_m: f64,
    pub sea_level_m: f32,
    pub elevation_m: Arc<Vec<f32>>,
    pub roughness_m: Arc<Vec<f32>>,
    /// Per-leaf loose regolith depth, m (0e E2; L1 #40).
    pub regolith_m: Option<Arc<Vec<f32>>>,
    /// Per-leaf exposed top material id (`MaterialId::0`; 0e E2; L1 #40).
    pub top_material: Option<Arc<Vec<u16>>>,
    /// Per-leaf underlying sub-material id (`MaterialId::0`; 0e E2).
    pub sub_material: Option<Arc<Vec<u16>>>,
    /// Per-leaf bedding dip, degrees (0e E1/E2).
    pub bedding_dip_deg: Option<Arc<Vec<f32>>>,
    /// Per-leaf exposure age, years (0e E2; L1 #36).
    pub exposure_age_yr: Option<Arc<Vec<f64>>>,
}

/// Sample a scalar leaf array with Wendland C2 weights at `dir_sim` + finite-difference
/// tangent gradient `(east, north)` in units per metre.
fn sample_linear_field(
    space: &Space,
    values: &[f32],
    centre: [f64; 3],
    east: [f64; 3],
    north: [f64; 3],
    radius_m: f64,
    offset: f32,
) -> LinearField {
    if values.len() != space.len() || values.is_empty() {
        return LinearField::default();
    }
    let eval = |p: [f64; 3]| -> f32 {
        let s = space.sample_weights(p);
        let mut sum = 0.0f64;
        for &(idx, w) in &s {
            sum += (values[idx] as f64 - offset as f64) * w;
        }
        sum as f32
    };
    let v0 = eval(centre);
    // Finite difference over ~10 m (well below leaf spacing, well above f64 noise).
    let eps_m = 10.0_f64;
    let eps_rad = eps_m / radius_m.max(1e5);
    let step = |axis: [f64; 3], sign: f64| -> [f64; 3] {
        let p = [
            centre[0] + axis[0] * eps_rad * sign,
            centre[1] + axis[1] * eps_rad * sign,
            centre[2] + axis[2] * eps_rad * sign,
        ];
        let l = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt().max(1e-12);
        [p[0] / l, p[1] / l, p[2] / l]
    };
    let ge = (eval(step(east, 1.0)) - eval(step(east, -1.0))) / (2.0 * eps_m as f32);
    let gn = (eval(step(north, 1.0)) - eval(step(north, -1.0))) / (2.0 * eps_m as f32);
    LinearField { value: v0, grad_en: [ge, gn] }
}

/// Build a single [`TileCtx`] for `key` from `snap` (pure function, safe on worker threads).
pub fn build_tile_ctx(key: Key, snap: &CtxWorldSnapshot, table: &ScenesTable) -> TileCtx {
    let (face, level, ix, iy) = key.tile();
    let size = 1.0 / (1u64 << level) as f64;
    let uc = (ix as f64 + 0.5) * size;
    let vc = (iy as f64 + 0.5) * size;
    let centre_sim = sim_space::cube::face_uv_to_dir(face, uc, vc);
    let (east_sim, north_sim) = tangent_frame_sim(centre_sim);
    let span_m = (std::f64::consts::FRAC_PI_2 * snap.radius_m * size) as f32;

    let leaf_idx = snap.space.locate(centre_sim);
    let leaf_spacing_m = (snap.space.area(leaf_idx).sqrt() * snap.radius_m) as f32;

    let elevation_m = sample_linear_field(&snap.space, &snap.elevation_m, centre_sim, east_sim, north_sim, snap.radius_m, snap.sea_level_m);
    let roughness_m = sample_linear_field(&snap.space, &snap.roughness_m, centre_sim, east_sim, north_sim, snap.radius_m, 0.0);

    let slope = (elevation_m.grad_en[0] * elevation_m.grad_en[0] + elevation_m.grad_en[1] * elevation_m.grad_en[1]).sqrt();
    let lat_deg = centre_sim[2].clamp(-1.0, 1.0).asin_d().to_degrees();

    let regolith_m = snap
        .regolith_m
        .as_ref()
        .and_then(|v| v.get(leaf_idx).copied())
        .map(|v| v as f64);
    let top_material = snap
        .top_material
        .as_ref()
        .and_then(|v| v.get(leaf_idx).copied())
        .map(|id| crate::tables::MaterialId(id).name().to_string());
    let sub_material = snap
        .sub_material
        .as_ref()
        .and_then(|v| v.get(leaf_idx).copied())
        .map(|id| crate::tables::MaterialId(id).name().to_string());
    let bedding_dip_deg = snap
        .bedding_dip_deg
        .as_ref()
        .and_then(|v| v.get(leaf_idx).copied())
        .map(|v| v as f64);
    let exposure_age_yr = snap
        .exposure_age_yr
        .as_ref()
        .and_then(|v| v.get(leaf_idx).copied());

    let partial = PartialSimInputs {
        elevation_m: Some(elevation_m.value as f64),
        slope: Some(slope as f64),
        relief_m: Some(roughness_m.value as f64),
        latitude_deg: Some(lat_deg),
        regolith_m,
        top_material,
        sub_material,
        bedding_dip_deg,
        exposure_age_yr,
        ..Default::default()
    };
    let resolved = PlaceholderAdapter::new(table).resolve(&partial, None);
    let temperature_c = LinearField { value: resolved.inputs.temperature_c as f32, grad_en: [0.0, 0.0] };
    let precipitation_m_yr = LinearField { value: resolved.inputs.precipitation_m_yr as f32, grad_en: [0.0, 0.0] };

    let top_layers = vec![
        RockLayerSummary { material_id: resolved.inputs.top_material.clone(), thickness_m: 40.0 },
        RockLayerSummary { material_id: resolved.inputs.sub_material.clone(), thickness_m: 60.0 },
    ];

    TileCtx {
        key,
        centre_sim,
        east_sim,
        north_sim,
        span_m,
        leaf_spacing_m,
        elevation_m,
        roughness_m,
        temperature_c,
        precipitation_m_yr,
        resolved,
        top_layers,
        mark_ids: Vec::new(),
        order_count: 0,
    }
}

// ------------------------------------------------------------ worker cache

struct WorkJob {
    key: Key,
    snap: Arc<CtxWorldSnapshot>,
    generation: u64,
}

struct WorkDone {
    ctx: TileCtx,
    generation: u64,
    build_us: u64,
}

/// Asynchronous context-tile cache built on a background worker thread,
/// capped at `<= budget_ms` (default 2 ms) of new tile work per frame.
pub struct TileCtxCache {
    cache: HashMap<Key, (TileCtx, u64)>,
    pending: HashSet<Key>,
    generation: u64,
    tick: u64,
    capacity: usize,
    budget_ms: f64,
    /// Rolling average build time per context tile (microseconds), used to
    /// cap per-frame dispatches to `<= budget_ms`.
    avg_build_us: f64,
    tx: Mutex<Option<Sender<WorkJob>>>,
    rx: Mutex<Receiver<WorkDone>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl TileCtxCache {
    /// Create a cache with a dedicated worker thread.
    pub fn new(capacity: usize, budget_ms: f64) -> Self {
        let (job_tx, job_rx) = mpsc::channel::<WorkJob>();
        let (done_tx, done_rx) = mpsc::channel::<WorkDone>();
        let worker = thread::Builder::new()
            .name("tile-ctx-worker".into())
            .spawn(move || {
                let table = scenes_table();
                while let Ok(job) = job_rx.recv() {
                    let t0 = Instant::now();
                    let ctx = build_tile_ctx(job.key, &job.snap, table);
                    let build_us = t0.elapsed().as_micros().max(1) as u64;
                    if done_tx.send(WorkDone { ctx, generation: job.generation, build_us }).is_err() {
                        break;
                    }
                }
            })
            .ok();

        Self {
            cache: HashMap::with_capacity(capacity),
            pending: HashSet::new(),
            generation: 0,
            tick: 0,
            capacity: capacity.max(16),
            budget_ms: budget_ms.clamp(0.1, 8.0),
            avg_build_us: 120.0,
            tx: Mutex::new(Some(job_tx)),
            rx: Mutex::new(done_rx),
            worker: Mutex::new(worker),
        }
    }

    /// Clear cached tiles when the sim space generation changes.
    pub fn set_generation(&mut self, generation: u64) {
        if self.generation != generation {
            self.generation = generation;
            self.cache.clear();
            self.pending.clear();
        }
    }

    /// Drain completed tiles from the worker thread without blocking.
    /// Returns the number of newly cached tiles.
    pub fn poll_ready(&mut self) -> usize {
        self.tick += 1;
        let mut received = 0usize;
        if let Ok(rx) = self.rx.lock() {
            while let Ok(done) = rx.try_recv() {
                if done.generation != self.generation {
                    continue;
                }
                self.pending.remove(&done.ctx.key);
                self.avg_build_us = 0.85 * self.avg_build_us + 0.15 * (done.build_us as f64);
                self.cache.insert(done.ctx.key, (done.ctx, self.tick));
                received += 1;
            }
        }
        self.evict_if_needed();
        received
    }

    /// Request missing context tiles from `keys`, respecting the per-frame
    /// `budget_ms` cap (`<= 2 ms` of new tile work per frame).
    /// Returns how many new jobs were dispatched this frame.
    pub fn request_batch(&mut self, keys: &[Key], snap: &Arc<CtxWorldSnapshot>) -> usize {
        let Ok(guard) = self.tx.lock() else { return 0 };
        let Some(tx) = guard.as_ref() else { return 0 };
        let budget_us = self.budget_ms * 1000.0;
        let max_new = ((budget_us / self.avg_build_us.max(10.0)).floor() as usize).clamp(1, 32);
        let mut sent = 0usize;
        for &key in keys {
            if let Some(entry) = self.cache.get_mut(&key) {
                entry.1 = self.tick;
                continue;
            }
            if self.pending.contains(&key) {
                continue;
            }
            if sent >= max_new {
                break;
            }
            if tx.send(WorkJob { key, snap: Arc::clone(snap), generation: self.generation }).is_ok() {
                self.pending.insert(key);
                sent += 1;
            }
        }
        sent
    }

    /// Look up a cached [`TileCtx`] by key.
    #[inline]
    pub fn get(&self, key: Key) -> Option<&TileCtx> {
        self.cache.get(&key).map(|(c, _)| c)
    }

    pub fn len(&self) -> usize {
        self.cache.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }

    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    pub fn avg_build_ms(&self) -> f64 {
        self.avg_build_us / 1000.0
    }

    fn evict_if_needed(&mut self) {
        if self.cache.len() <= self.capacity {
            return;
        }
        let target = (self.capacity * 3) / 4;
        let mut entries: Vec<(Key, u64)> = self.cache.iter().map(|(&k, &(_, t))| (k, t)).collect();
        entries.sort_by_key(|&(_, t)| t);
        let drop_n = self.cache.len().saturating_sub(target);
        for (k, _) in entries.into_iter().take(drop_n) {
            self.cache.remove(&k);
        }
    }

    /// Wait briefly for pending worker jobs (for tests only).
    #[cfg(test)]
    fn wait_for_one(&mut self, timeout: std::time::Duration) -> bool {
        let done = self.rx.lock().ok().and_then(|rx| rx.recv_timeout(timeout).ok());
        if let Some(done) = done {
            if done.generation == self.generation {
                self.pending.remove(&done.ctx.key);
                self.avg_build_us = 0.85 * self.avg_build_us + 0.15 * (done.build_us as f64);
                self.cache.insert(done.ctx.key, (done.ctx, self.tick));
            }
            return true;
        }
        false
    }
}

impl Drop for TileCtxCache {
    fn drop(&mut self) {
        if let Ok(mut tx) = self.tx.lock() {
            tx.take();
        }
        if let Ok(mut w) = self.worker.lock()
            && let Some(h) = w.take()
        {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_tile_level_scales_with_radius_and_finest_leaf() {
        // Earth (6,371 km), 1.2 km finest leaf, 150 m context tile:
        // level 16 is ~152.7 m (> 150 m), so the coarsest level <= 150 m is 17 (~76.3 m).
        let lvl_earth = context_tile_level(6_371_000.0, 1200.0, 150.0);
        let span_earth = std::f64::consts::FRAC_PI_2 * 6_371_000.0 / (1u64 << lvl_earth) as f64;
        assert_eq!(lvl_earth, 17);
        assert!(span_earth <= 150.0 && span_earth * 2.0 > 150.0);

        // Mars-sized world (3,390 km) with 650 m finest leaf -> finest_leaf/8 = 81.25 m -> level 16 (~81 m).
        let lvl_mars = context_tile_level(3_390_000.0, 650.0, 150.0);
        let span_mars = std::f64::consts::FRAC_PI_2 * 3_390_000.0 / (1u64 << lvl_mars) as f64;
        assert!(span_mars <= 650.0 / 8.0 + 1e-6, "span {span_mars} m exceeded leaf/8");
    }

    /// Layer 1 plan §5 test: linear-model error on >= 1 km leaves stays below
    /// µ §5.1's 0.01 K bound across the entire context tile.
    #[test]
    fn linear_model_error_under_001k_on_1km_leaves() {
        let radius_m = 6_371_000.0_f64;
        let leaf_m = 1_200.0_f64;
        let lvl = context_tile_level(radius_m, leaf_m, 150.0);
        let key = context_key_for_dir([0.5, 0.5, std::f64::consts::FRAC_1_SQRT_2], lvl);
        let size = 1.0 / (1u64 << lvl) as f64;
        let (face, _, ix, iy) = key.tile();
        let centre = sim_space::cube::face_uv_to_dir(face, (ix as f64 + 0.5) * size, (iy as f64 + 0.5) * size);
        let (_east, _north) = tangent_frame_sim(centre);

        // Smooth 1.2 km-scale temperature field: 15 °C + 5 K/km linear lapse +
        // 1.0 K sinusoidal variation at 2.4 km wavelength (2 × leaf spacing).
        let k_wave = std::f64::consts::TAU / (2.0 * leaf_m);
        let temp_at = |dx_m: f64, dy_m: f64| -> f64 {
            15.0 + 0.005 * dx_m - 0.003 * dy_m + 0.5 * (k_wave * dx_m).sin_d() * (k_wave * dy_m).cos_d()
        };
        let eps = 1.0;
        let field = LinearField {
            value: temp_at(0.0, 0.0) as f32,
            grad_en: [
                ((temp_at(eps, 0.0) - temp_at(-eps, 0.0)) / (2.0 * eps)) as f32,
                ((temp_at(0.0, eps) - temp_at(0.0, -eps)) / (2.0 * eps)) as f32,
            ],
        };

        let half_span = (std::f64::consts::FRAC_PI_2 * radius_m * size) * 0.5;
        let mut max_err_k = 0.0_f64;
        for iy in -4..=4 {
            for ix in -4..=4 {
                let dx = half_span * ix as f64 / 4.0;
                let dy = half_span * iy as f64 / 4.0;
                let exact = temp_at(dx, dy);
                let approx = field.eval_offset(dx as f32, dy as f32) as f64;
                max_err_k = max_err_k.max((exact - approx).abs());
            }
        }
        assert!(
            max_err_k < 0.01,
            "TileCtx linear-model error {max_err_k:.5} K >= 0.01 K on 1.2 km leaf"
        );
    }

    #[test]
    fn worker_cache_respects_budget_and_caches_by_key() {
        let space = Arc::new(Space::uniform(3, 1, &Default::default()));
        let n = space.len();
        let snap = Arc::new(CtxWorldSnapshot {
            space,
            radius_m: 6_371_000.0,
            sea_level_m: 0.0,
            elevation_m: Arc::new(vec![500.0; n]),
            roughness_m: Arc::new(vec![120.0; n]),
            regolith_m: None,
            top_material: None,
            sub_material: None,
            bedding_dip_deg: None,
            exposure_age_yr: None,
        });
        let keys: Vec<Key> = (0..24)
            .map(|i| {
                let a = i as f64 * 0.1;
                let d = [a.cos_d() * 0.8, a.sin_d() * 0.8, 0.6];
                context_key_for_dir(d, 16)
            })
            .collect();

        let mut cache = TileCtxCache::new(64, CTX_BUDGET_MS);
        cache.set_generation(1);
        let first_batch = cache.request_batch(&keys, &snap);
        assert!((1..=32).contains(&first_batch), "first batch {first_batch}");

        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while cache.len() < keys.len() && Instant::now() < deadline {
            cache.poll_ready();
            cache.request_batch(&keys, &snap);
            if cache.pending_count() > 0 {
                cache.wait_for_one(std::time::Duration::from_millis(50));
            }
        }
        cache.poll_ready();
        assert_eq!(cache.len(), keys.len(), "all unique keys should be cached");
        for &k in &keys {
            let ctx = cache.get(k).expect("cached ctx");
            assert_eq!(ctx.key, k);
            assert!(ctx.elevation_m.value.is_finite());
            assert!(!ctx.top_layers.is_empty());
        }
    }
}
