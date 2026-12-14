//! The focus patch in the viewer (`DESIGN 31` Phase 6, `V3`).
//!
//! When the camera stays low over one place (`FOCUS_ALTITUDE`, for `DWELL_S`),
//! the sim thread cuts a patch there (`Patch::from_world`), seeds it from the
//! exact Rust twin (`sim_detail::detail::disp_recipe` + `shore`), and hands it to the
//! patch thread. Default size is 102.4 km (`512² × 200 m`, configurable via
//! `PLANETSIM_PATCH_KM`): it spins up coarse (`256² × 400 m`) to establish
//! drainage rapidly, refines in place (`Patch::refine`) to `512² × 200 m` for
//! fine gullies, and publishes progressive height-delta and ground textures
//! that CDLOD tiles (`tiles::TileMaterial`) sample directly in
//! `globe_vertex.wesl` with smooth eased cross-fades — shading every pixel
//! once with zero overlay mesh and zero hole cutout.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use sim::patch::{Patch, PatchParams, upsample_bilinear};

use crate::render::shader_defs::PATCH_RIM_INNER;
use crate::render::tiles::{TileMaterial, TileState};

/// Default fine patch grid: cells per side and spacing, m (102.4 km square).
pub(crate) const DEFAULT_PATCH_N: usize = 512;
pub(crate) const PATCH_DX: f64 = 200.0;
/// Patches at or above this fine grid size spin up coarse (half resolution,
/// double spacing) first and refine in place to full resolution.
const COARSE_REFINE_FROM: usize = 384;
/// Camera altitude (planet radii) below which a patch starts, and above
/// which (twice this) it is dropped.
const FOCUS_ALTITUDE: f32 = 0.015;
/// How long the camera must stay over a place before a patch starts, s.
const DWELL_S: f32 = 1.5;
/// Coarse-to-fine spin-up schedule (Myr): 5 Myr coarse to carve major valleys,
/// then 1 Myr fine at 200 m to sharpen gullies and channels (6 Myr total).
const SPIN_UP_COARSE_MYR: f64 = 5.0;
const SPIN_UP_MYR: f64 = 6.0;
const STEP_YR: f64 = 2000.0;
/// After spin-up: simulated Myr per real second.
const AFTER_MYR_S: f64 = 0.05;
/// Publish at most this often while spinning up (the landscape grows while
/// you watch), and after it, when it changes slowly.
const PUBLISH_EVERY: Duration = Duration::from_millis(400);
const PUBLISH_EVERY_AFTER: Duration = Duration::from_secs(3);
/// Patches kept after you leave a place, so coming back resumes the one
/// you watched grow instead of spinning up a new one.
const CACHE_PATCHES: usize = 4;
/// A request this close to a kept patch's centre (as a share of the
/// patch's half-width) resumes that patch.
const RESUME_WITHIN: f64 = 0.6;

/// Configured target fine grid size `n` (even, in `64..=1024`), derived from
/// `PLANETSIM_PATCH_KM` or [`DEFAULT_PATCH_N`] (`512` = 102.4 km at 200 m).
pub(crate) fn target_patch_n() -> usize {
    let Some(km) = crate::util::config::AppConfig::get().patch_km else {
        return DEFAULT_PATCH_N;
    };
    let raw = (km * 1000.0 / PATCH_DX).round().clamp(64.0, 1024.0) as usize;
    // Keep even so coarse-to-fine 2× refinement divides cleanly.
    (raw / 2 * 2).max(64)
}

/// Configured target patch width in metres (`target_patch_n() * PATCH_DX`).
pub(crate) fn target_patch_width_m() -> f64 {
    target_patch_n() as f64 * PATCH_DX
}

/// A patch's surface as published: the amplified heights and ground words
/// (`patchtex::Surface`), with its frame on the globe (simulation axes).
pub(crate) struct PatchFrame {
    pub(crate) version: u64,
    pub(crate) n: usize,
    pub(crate) dx: f64,
    pub(crate) center: [f64; 3],
    pub(crate) surface: crate::render::patchtex::Surface,
    /// Per patch cell, the patch's heights as seeded (m above sea at the cut,
    /// shifted alongside live sea-level updates). The tile shader adds
    /// `mesh_h - seed` onto the live CDLOD tile surface so the patch rides on
    /// live heights and sea level.
    pub(crate) seed: Arc<Vec<f64>>,
    pub(crate) myr: f64,
    pub(crate) spinning_up: bool,
    /// The kind of ground ("platform", "mountain belt", "volcanic", ...).
    pub(crate) setting: &'static str,
}

/// A new patch for the patch thread (Some(None) = stop).
static PENDING: Mutex<Option<Option<Request>>> = Mutex::new(None);

/// Live sea level (m, `f64::to_bits`) mirrored from the render thread so the
/// running patch keeps its erosion base level synced when global sea level shifts.
static LIVE_SEA_LEVEL_M: AtomicU64 = AtomicU64::new(0);

/// A patch cut at `center`, ready for coarse-to-fine or direct spin-up.
struct Request {
    patch: Patch,
    center: [f64; 3],
    weathering: f64,
    half: f64,
    sea_level_m: f64,
    /// Target fine `n` if this patch started coarse and should refine 2×.
    refine_to_n: Option<usize>,
}

/// A patch being stepped on the background patch thread.
struct Live {
    patch: Patch,
    center: [f64; 3],
    edge0: f64,
    /// Heights as seeded from the twin (m above sea level).
    h0: Arc<Vec<f64>>,
    weathering: f64,
    half: f64,
    sea_level_m: f64,
    refine_to_n: Option<usize>,
}

/// The latest published surface from the patch thread.
pub(crate) static SHOWN: Mutex<Option<Arc<PatchFrame>>> = Mutex::new(None);

/// Where to cut a focus patch, and the ground the viewer shows there.
pub(crate) struct Focus {
    pub(crate) at: [f64; 3],
    /// Cell elevations and sea level on screen (m). The viewer plays the
    /// simulation back behind the live world, so the patch starts from what
    /// was on screen.
    pub(crate) elevation: Vec<f32>,
    pub(crate) sea_level: f32,
}

impl Focus {
    pub(crate) fn at(at: [f64; 3], globe: &crate::render::globe::Globe) -> Focus {
        Focus { at, elevation: globe.elevation.clone(), sea_level: globe.sea_level }
    }
}

/// On the sim thread: cut a patch at `focus` (or stop with `None`).
pub(crate) fn request(world: Option<&sim::World>, focus: Option<Focus>) {
    let next = match (world, focus) {
        (Some(w), Some(f)) => {
            let c = f.at;
            let target_n = target_patch_n();
            let (start_n, start_dx, refine_to_n) = if target_n >= COARSE_REFINE_FROM {
                (target_n / 2, PATCH_DX * 2.0, Some(target_n))
            } else {
                (target_n, PATCH_DX, None)
            };
            let mut patch = Patch::from_world(w, c, start_n, start_dx, w.seed, PatchParams::default());
            let _detail = add_near_detail(w, &f, &mut patch);
            patch.reset_sea();
            let half = 0.5 * (start_n - 1) as f64 * start_dx / w.params.radius_m;
            let sea_level_m = if f.elevation.len() == w.elevation().len() {
                f.sea_level as f64
            } else {
                w.params.sea_level_m
            };
            let cell = w.space.locate(c);
            let (temp, rain) = (w.climate.temperature_c[cell], w.climate.precip_m_yr[cell]);
            let weathering = sim::noise::smoothstep(0.0, 28.0, temp) * sim::noise::smoothstep(0.2, 2.5, rain);
            Some(Request { patch, center: c, weathering, half, sea_level_m, refine_to_n })
        }
        _ => None,
    };
    if let Ok(mut p) = PENDING.lock() {
        *p = Some(next);
    }
}

/// Give a freshly cut patch the CDLOD tiles' twin surface (`sim_detail::detail::disp_recipe`
/// and `shore`): cell heights as shown, unified coastal shaping, and fractal
/// relief down to the patch's spacing, so `delta == 0` at `t == 0` and
/// erosion carves seamlessly from what was already on screen.
fn add_near_detail(w: &sim::World, focus: &Focus, p: &mut Patch) -> Vec<f64> {
    use rayon::prelude::*;
    let center = focus.at;
    let topology = &w.space;
    let (elevation, sea) = if focus.elevation.len() == w.elevation().len() {
        (focus.elevation.clone(), focus.sea_level as f64)
    } else {
        (w.elevation().iter().map(|&e| e as f32).collect(), w.params.sea_level_m)
    };
    let above_cells: Vec<f32> = elevation.iter().map(|&e| e - sea as f32).collect();
    let rough = sim_detail::detail::cell_roughness(topology, &above_cells);
    let amps = crate::render::shore::cell_noise_amp(topology, &above_cells);
    let recipes: Vec<[f32; 4]> = sim::ground::ground_cells(w).iter().map(|g| sim::ground::ground_words(g)[3]).collect();
    let cell = sim::grid::mean_spacing(topology);
    let radius = w.params.radius_m;
    let (east, north) = sim::geom::tangent_frame(center);
    let n = p.g.n;
    // Symmetric around `center` so cell 0 maps to uv=0 and cell n-1 to uv=1.
    let half = 0.5 * (n - 1) as f64 * p.g.dx;
    let min_wavelength = detail_min_wavelength(p.g.dx, radius);
    let v_spacing = (0.5 * min_wavelength) as f32;
    let node = 0.5 * p.g.dx / radius;
    let (detail, start): (Vec<f64>, Vec<(f64, f64)>) = (0..n * n)
        .into_par_iter()
        .map(|i| {
            let (x, y) = ((i % n) as f64 * p.g.dx - half, (i / n) as f64 * p.g.dx - half);
            let d = sim::geom::normalize([0, 1, 2].map(|k| center[k] + (x * east[k] + y * north[k]) / radius));
            let (tri, wts) = locate_cell(topology, d);
            let r = tri.iter().zip(wts).map(|(&c, w)| rough[c as usize] * w).sum::<f32>();
            let above = tri.map(|c| elevation[c as usize] as f64 - sea);
            let code: f64 = (0..3).map(|k| wts[k] as f64 * crate::render::shore::code_of(above[k])).sum();
            let mut rec = [0.0f32; 4];
            if recipes.len() == topology.len() {
                for k in 0..3 {
                    let g = recipes[tri[k] as usize];
                    for j in 0..4 {
                        rec[j] += wts[k] * g[j];
                    }
                }
            }
            let up = crate::to_bevy(d).normalize();
            let a = if r > 0.0 {
                let h_norm = ((code - 0.5) * 2.0).clamp(0.0, 1.0) as f32;
                let r_ridge = rec[0].max(0.35 + (0.85 - 0.35) * h_norm).clamp(0.0, 1.0);
                let ds = sim_detail::detail::disp_recipe(up.to_array(), sim_detail::detail::DISP_BASE, v_spacing, r_ridge, rec[1], rec[2], rec[3], 0.0);
                ds.h as f64 * r as f64 * sim_detail::detail::DISP_SCALE as f64
            } else {
                0.0
            };
            let coast = crate::render::shore::vertex_noise(up, node) as f64;
            (a, crate::render::shore::surface(above, tri.map(|c| amps[c as usize]), wts, coast, a, 0.0))
        })
        .unzip();
    if crate::util::config::AppConfig::get().is_demo() {
        let c = topology.locate(center);
        let (lo, hi) = detail.iter().fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
        let sea_share = start.iter().filter(|&&(f, s)| !crate::render::shore::is_land(f, s)).count() as f64 / start.len().max(1) as f64;
        eprintln!(
            "demo: patch {}²×{:.0}m detail {lo:.0}..{hi:.0} m, roughness here {:.0} m, cell spacing {cell:.5}, shortest wavelength {min_wavelength:.6}, sea {:.0} %",
            n,
            p.g.dx,
            rough[c],
            100.0 * sea_share
        );
        eprintln!(
            "demo: cut at cell {c}: shown {:.0} m, live world {:.0} m (at {:.2} Myr)",
            elevation[c] as f64 - sea,
            w.elevation()[c] - w.params.sea_level_m,
            w.time_yr / 1e6
        );
    }
    p.h = start.into_iter().map(|(f, _)| f).collect();
    detail
}

/// The three heaviest leaves of the space's kernel at `d` (simulation
/// axes) and their weights, renormalised (as `Topology::locate3`, without
/// its precomputed candidate lists, which a one-off cut doesn't need).
fn locate_cell(space: &sim_space::Space, d: [f64; 3]) -> ([u32; 3], [f32; 3]) {
    let mut w = space.sample_weights(d);
    w.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    w.truncate(3);
    let total: f64 = w.iter().map(|x| x.1).sum::<f64>().max(1e-300);
    let c = w.first().map_or(space.locate(d), |x| x.0) as u32;
    let (mut tri, mut wt) = ([c; 3], [1.0f32, 0.0, 0.0]);
    for (k, &(j, wj)) in w.iter().enumerate() {
        tri[k] = j as u32;
        wt[k] = (wj / total) as f32;
    }
    (tri, wt)
}

/// The shortest wavelength of the patch's starting detail, radians: two cells.
pub(crate) fn detail_min_wavelength(dx: f64, radius_m: f64) -> f64 {
    2.0 * dx / radius_m
}

/// Status for the tool panel: "local landscape (platform) 3.2 Myr (spinning up)".
pub(crate) fn status() -> Option<String> {
    let s = SHOWN.lock().ok()?;
    let f = s.as_ref()?;
    Some(format!(
        "local landscape ({}, {:.0} km) {:.1} Myr{}",
        f.setting,
        f.n as f64 * f.dx * 1e-3,
        f.myr,
        if f.spinning_up { " (spinning up)" } else { "" }
    ))
}

/// The patch thread: steps whatever patch it was last given, in its own
/// background-priority rayon pool so it never starves the viewer.
pub(crate) fn spawn_thread() {
    use crate::sim_bridge::simthread::{Background, background_pool, cores, lower_priority};
    std::thread::Builder::new()
        .name("patch".into())
        .spawn(|| {
            lower_priority(Background::Simulation);
            background_pool((cores() / 4).max(2), Background::Simulation).install(run_thread);
        })
        .expect("spawn patch thread");
}

fn run_thread() {
    let mut current: Option<Live> = None;
    let mut kept: Vec<Live> = Vec::new();
    let mut version = 0u64;
    let mut last_publish = Instant::now();
    let mut last_step = Instant::now();
    loop {
        if let Some(next) = PENDING.lock().ok().and_then(|mut p| p.take()) {
            if let Some(old) = current.take() {
                kept.push(old);
                if kept.len() > CACHE_PATCHES {
                    kept.remove(0);
                }
            }
            current = next.map(|r| {
                match kept.iter().position(|k| angle(k.center, r.center) < RESUME_WITHIN * k.half) {
                    Some(i) => kept.remove(i),
                    None => {
                        let edge0 = edge_mean(&r.patch);
                        let h0 = Arc::new(r.patch.h.clone());
                        Live {
                            patch: r.patch,
                            center: r.center,
                            edge0,
                            h0,
                            weathering: r.weathering,
                            half: r.half,
                            sea_level_m: r.sea_level_m,
                            refine_to_n: r.refine_to_n,
                        }
                    }
                }
            });
            if current.is_none()
                && let Ok(mut s) = SHOWN.lock()
            {
                *s = None;
            }
            last_step = Instant::now();
        }
        let Some(live) = current.as_mut() else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };

        // Keep the running patch's erosion base level synced with live sea level:
        // shifting `patch.h`, `h0`, and `edge0` together keeps `delta = h - h0`
        // continuous while `reset_sea()` updates which cells are underwater.
        let live_sea = f64::from_bits(LIVE_SEA_LEVEL_M.load(Ordering::Relaxed));
        if live_sea.is_finite() && (live_sea - live.sea_level_m).abs() >= 1.0 {
            let d_sea = live_sea - live.sea_level_m;
            for h in &mut live.patch.h {
                *h -= d_sea;
            }
            let shifted_h0: Vec<f64> = live.h0.iter().map(|&h| h - d_sea).collect();
            live.h0 = Arc::new(shifted_h0);
            live.edge0 -= d_sea;
            live.sea_level_m = live_sea;
            live.patch.reset_sea();
        }

        let myr = live.patch.t / 1e6;
        // Coarse-to-fine handoff: once coarse drainage is carved, refine 2×
        // in place and upsample `h0` with the exact same bilinear weights so
        // `delta` is continuous across the transition (zero pop).
        let mut just_refined = false;
        if let Some(target_n) = live.refine_to_n
            && myr >= SPIN_UP_COARSE_MYR
        {
            let cn = live.patch.g.n;
            if cn * 2 == target_n {
                live.patch.refine();
                live.h0 = Arc::new(upsample_bilinear(&live.h0, cn, target_n));
                live.edge0 = edge_mean_slice(&live.h0, target_n);
                just_refined = true;
            }
            live.refine_to_n = None;
        }

        if myr < SPIN_UP_MYR {
            live.patch.step(STEP_YR);
        } else {
            let due = last_step.elapsed().as_secs_f64() * AFTER_MYR_S * 1e6;
            if due >= STEP_YR {
                live.patch.step(STEP_YR);
                last_step = Instant::now();
            } else {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let every = if live.patch.t / 1e6 < SPIN_UP_MYR { PUBLISH_EVERY } else { PUBLISH_EVERY_AFTER };
        let just_spun_up = myr < SPIN_UP_MYR && live.patch.t / 1e6 >= SPIN_UP_MYR;
        if last_publish.elapsed() >= every || just_spun_up || just_refined {
            version += 1;
            let frame = publish(&live.patch, &live.h0, live.center, live.edge0, live.weathering, version);
            if let Ok(mut s) = SHOWN.lock() {
                *s = Some(Arc::new(frame));
            }
            last_publish = Instant::now();
        }
    }
}

/// Angle between two directions, radians.
fn angle(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (a, b) = (sim::geom::normalize(a), sim::geom::normalize(b));
    (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0).acos()
}

/// Mean height of the patch's edge cells, m.
fn edge_mean(p: &Patch) -> f64 {
    edge_mean_slice(&p.h, p.g.n)
}

fn edge_mean_slice(h: &[f64], n: usize) -> f64 {
    let mut sum = 0.0;
    let mut count = 0usize;
    for (i, &val) in h.iter().enumerate().take(n * n) {
        if i % n == 0 || i % n == n - 1 || i / n == 0 || i / n == n - 1 {
            sum += val;
            count += 1;
        }
    }
    sum / count.max(1) as f64
}

/// The surface to show: heights shifted so the edges keep their starting
/// level, amplified below cell size (`patchtex`).
fn publish(p: &Patch, h0: &Arc<Vec<f64>>, center: [f64; 3], edge0: f64, weathering: f64, version: u64) -> PatchFrame {
    let shift = edge_mean(p) - edge0;
    let spinning_up = p.t / 1e6 < SPIN_UP_MYR;
    let seed = (center[0] * 7.3e6) as i64 as u32 ^ (center[1] * 3.1e6) as i64 as u32 ^ (center[2] * 1.7e6) as i64 as u32;
    let surface = crate::render::patchtex::amplify(p, h0, shift, seed, weathering);
    PatchFrame {
        version,
        n: p.g.n,
        dx: p.g.dx,
        center,
        surface,
        seed: h0.clone(),
        myr: p.t / 1e6,
        spinning_up,
        setting: match p.geo.setting {
            sim::patch::Setting::Platform => "platform",
            sim::patch::Setting::Orogen => "mountain belt",
            sim::patch::Setting::Volcanic => "volcanic",
            sim::patch::Setting::Rift => "rift",
            sim::patch::Setting::BasinRange => "basin and range",
            sim::patch::Setting::FoldThrust => "fold-and-thrust belt",
            sim::patch::Setting::Transform => "strike-slip zone",
        },
    }
}

// ------------------------------------------------ tile-space UV & twin delta

/// Project Bevy unit direction `bevy_dir` into the focus patch's tangent plane
/// `(center_bevy, half_span_rad)`, matching `globe_vertex.wesl` bit-for-bit.
/// Returns `Some((uv, rim))` when inside the patch (`along > 0` and `rim < 1`),
/// where `uv ∈ [0, 1]²` and `rim ∈ [0, 1)`.
#[inline]
pub(crate) fn patch_uv_rim(bevy_dir: Vec3, center_bevy: Vec3, half_span: f32) -> Option<(Vec2, f32)> {
    if half_span <= 0.0 {
        return None;
    }
    let pc = center_bevy.normalize_or_zero();
    if pc.length_squared() < 0.5 {
        return None;
    }
    let along = bevy_dir.dot(pc);
    if along <= 0.0 {
        return None;
    }
    let pe_raw = Vec3::Y.cross(pc);
    let pe = if pe_raw.length_squared() > 1e-10 { pe_raw.normalize() } else { Vec3::X };
    let pn = pc.cross(pe);
    let qx = bevy_dir.dot(pe) / along;
    let qy = bevy_dir.dot(pn) / along;
    let rim = qx.abs().max(qy.abs()) / half_span;
    if rim >= 1.0 {
        return None;
    }
    let uv = Vec2::new(qx, qy) / (2.0 * half_span) + Vec2::splat(0.5);
    Some((uv, rim))
}

/// Smooth outer-rim blend weight matching `globe_vertex.wesl`: `1.0` inside
/// `PATCH_RIM_INNER`, smoothly easing to `0.0` at `rim == 1.0`.
#[inline]
pub(crate) fn rim_weight(rim: f32) -> f32 {
    1.0 - crate::util::math::smoothstep(PATCH_RIM_INNER, 1.0, rim)
}

/// Active focus-patch height delta (metres) at Bevy unit direction `bevy_dir`,
/// for camera ground clamping (`camera.rs`) and ray picking (`pick.rs`).
/// Returns `0.0` when no patch is on screen or `bevy_dir` lies outside it.
pub(crate) fn delta_m_at(bevy_dir: Vec3, radius_m: f64) -> f64 {
    let Some(f) = on_screen() else { return 0.0 };
    let fade_in = f32::from_bits(FADE_IN.load(Ordering::Relaxed));
    if fade_in <= 0.0 || f.n < 2 || f.surface.mesh_n < 2 {
        return 0.0;
    }
    let center_bevy = crate::to_bevy(f.center).normalize();
    let half_span = (0.5 * (f.n - 1) as f64 * f.dx / radius_m) as f32;
    let Some((uv, rim)) = patch_uv_rim(bevy_dir, center_bevy, half_span) else {
        return 0.0;
    };
    let w = (rim_weight(rim) * fade_in) as f64;
    if w <= 0.0 {
        return 0.0;
    }
    let m = f.surface.mesh_n;
    let bil_f32 = |grid: &[f32], side: usize| -> f64 {
        let fx = (uv.x as f64 * (side - 1) as f64).clamp(0.0, (side - 1) as f64);
        let fy = (uv.y as f64 * (side - 1) as f64).clamp(0.0, (side - 1) as f64);
        let (x0, y0) = ((fx.floor() as usize).min(side - 1), (fy.floor() as usize).min(side - 1));
        let (x1, y1) = ((x0 + 1).min(side - 1), (y0 + 1).min(side - 1));
        let (tx, ty) = (fx - x0 as f64, fy - y0 as f64);
        let a = grid[y0 * side + x0] as f64 * (1.0 - tx) + grid[y0 * side + x1] as f64 * tx;
        let b = grid[y1 * side + x0] as f64 * (1.0 - tx) + grid[y1 * side + x1] as f64 * tx;
        a * (1.0 - ty) + b * ty
    };
    let bil_f64 = |grid: &[f64], side: usize| -> f64 {
        let fx = (uv.x as f64 * (side - 1) as f64).clamp(0.0, (side - 1) as f64);
        let fy = (uv.y as f64 * (side - 1) as f64).clamp(0.0, (side - 1) as f64);
        let (x0, y0) = ((fx.floor() as usize).min(side - 1), (fy.floor() as usize).min(side - 1));
        let (x1, y1) = ((x0 + 1).min(side - 1), (y0 + 1).min(side - 1));
        let (tx, ty) = (fx - x0 as f64, fy - y0 as f64);
        let a = grid[y0 * side + x0] * (1.0 - tx) + grid[y0 * side + x1] * tx;
        let b = grid[y1 * side + x0] * (1.0 - tx) + grid[y1 * side + x1] * tx;
        a * (1.0 - ty) + b * ty
    };
    let h_amp = bil_f32(&f.surface.mesh_h, m);
    let h_seed = if f.seed.len() == f.n * f.n { bil_f64(&f.seed, f.n) } else { h_amp };
    (h_amp - h_seed) * w
}

// ----------------------------------------------------------------- viewer

/// Watch the camera: start a patch when it stays low over a place, drop it
/// when it climbs or the map opens.
#[derive(Default)]
pub(crate) struct Dwell {
    at: Option<(Vec3, Instant)>,
    active: Option<Vec3>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn focus_trigger(
    orbit: Res<crate::input::camera::Orbit>,
    floating_origin: Res<crate::input::camera::FloatingOrigin>,
    map: Res<crate::input::mapview::MapView>,
    link: Res<crate::sim_bridge::simthread::Link>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    globe: Res<crate::render::globe::Globe>,
    mut dwell: Local<Dwell>,
) {
    // L1-2f: focus patch is off by default; set PLANETSIM_PATCH=1 for A/B comparison.
    if !crate::util::config::AppConfig::get().patch_enabled {
        return;
    }
    let low = (orbit.altitude as f32) < FOCUS_ALTITUDE && map.t < 0.1;
    if !low {
        if dwell.active.is_some() && ((orbit.altitude as f32) > 2.0 * FOCUS_ALTITUDE || map.t > 0.1) {
            dwell.active = None;
            let _ = link.tx.send(crate::sim_bridge::simthread::Command::FocusPatch(None));
        }
        dwell.at = None;
        return;
    }
    let (Ok(window), Ok((cam, tf))) = (window.single(), camera.single()) else { return };
    let Some(hit) = crate::input::pick::screen_center(window, cam, tf, &floating_origin, &globe, &map) else { return };
    let here = hit.bevy_dir;
    let reach = (0.5 * target_patch_width_m() / globe.radius_m as f64) as f32;
    if dwell.active.is_some_and(|a| a.angle_between(here) < 0.6 * reach) {
        return;
    }
    match dwell.at {
        Some((p, since)) if p.angle_between(here) < 0.2 * reach => {
            if since.elapsed().as_secs_f32() >= DWELL_S {
                dwell.active = Some(here);
                dwell.at = None;
                let _ = link.tx.send(crate::sim_bridge::simthread::Command::FocusPatch(Some(Focus::at(hit.dir, &globe))));
            }
        }
        _ => dwell.at = Some((here, Instant::now())),
    }
}

/// Texture upload payload prepared off the main thread.
type PatchUpload = (Arc<PatchFrame>, Image, Image);

/// Background texture builder & cross-fade state for CDLOD tile patch sampling.
pub(crate) struct PatchBuild {
    shown: Option<u64>,
    has_bound: bool,
    job: crate::util::async_job::AsyncJob<u64, PatchUpload>,
    /// When the latest publish arrived, and how long it morphs from previous.
    arrived: Option<(Instant, f32)>,
    /// When the current patch first appeared on screen (for initial fade-in).
    first_arrived: Option<Instant>,
}

impl Default for PatchBuild {
    fn default() -> Self {
        PatchBuild {
            shown: None,
            has_bound: false,
            job: crate::util::async_job::AsyncJob::new("patch-tex"),
            arrived: None,
            first_arrived: None,
        }
    }
}

/// The patch frame currently bound to `TileMaterial`.
static ON_SCREEN: Mutex<Option<Arc<PatchFrame>>> = Mutex::new(None);

/// The frame currently active on CDLOD tiles.
pub(crate) fn on_screen() -> Option<Arc<PatchFrame>> {
    ON_SCREEN.lock().ok().and_then(|s| s.clone())
}

/// Seconds a new publish takes to cross-fade from the previous one.
const MORPH_SPIN_UP_S: f32 = 0.4;
const MORPH_AFTER_S: f32 = 1.5;

/// Eased fade-in factor (0 … 1) mirrored for `delta_m_at`.
static FADE_IN: AtomicU32 = AtomicU32::new(0);

/// Upload published focus-patch textures directly onto `TileMaterial` and keep
/// `GlobeMaterial::data.focus` / `patch_lod` updated for CDLOD tile sampling.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_patch(
    map: Res<crate::input::mapview::MapView>,
    globe: Res<crate::render::globe::Globe>,
    latest: Res<crate::ui::Latest>,
    tile_state: Res<TileState>,
    mut images: ResMut<Assets<Image>>,
    mut globe_materials: ResMut<Assets<crate::render::effects::GlobeMaterial>>,
    mut tile_materials: ResMut<Assets<TileMaterial>>,
    mut state: Local<PatchBuild>,
) {
    LIVE_SEA_LEVEL_M.store((globe.sea_level as f64).to_bits(), Ordering::Relaxed);

    let frame = SHOWN.lock().ok().and_then(|s| s.clone());
    let Some(f) = frame else {
        if state.has_bound {
            if let Some(mut tm) = tile_materials.get_mut(&tile_state.material) {
                tm.patch_relief = tile_state.dummy_relief.clone();
                tm.patch_relief_prev = tile_state.dummy_relief.clone();
                tm.patch_ground = tile_state.dummy_ground.clone();
                tm.patch_ground_prev = tile_state.dummy_ground.clone();
            }
            state.has_bound = false;
        }
        state.shown = None;
        state.arrived = None;
        state.first_arrived = None;
        state.job.clear();
        FADE_IN.store(0.0f32.to_bits(), Ordering::Relaxed);
        if let Ok(mut s) = ON_SCREEN.lock() {
            *s = None;
        }
        for (_, m) in globe_materials.iter_mut() {
            if m.data.focus != Vec4::ZERO || m.data.patch_lod != Vec4::ZERO {
                m.data.focus = Vec4::ZERO;
                m.data.patch_lod = Vec4::ZERO;
            }
        }
        return;
    };

    if let Some((ver, (built, relief, ground))) = state.job.poll() {
        state.shown = Some(ver);
        let relief = images.add(relief);
        let ground = images.add(ground);
        if let Some(mut tm) = tile_materials.get_mut(&tile_state.material) {
            if state.has_bound {
                tm.patch_relief_prev = std::mem::replace(&mut tm.patch_relief, relief);
                tm.patch_ground_prev = std::mem::replace(&mut tm.patch_ground, ground);
                state.arrived = Some((Instant::now(), if built.spinning_up { MORPH_SPIN_UP_S } else { MORPH_AFTER_S }));
            } else {
                tm.patch_relief = relief.clone();
                tm.patch_relief_prev = relief;
                tm.patch_ground = ground.clone();
                tm.patch_ground_prev = ground;
                state.has_bound = true;
                state.arrived = None;
                state.first_arrived = Some(Instant::now());
            }
        }
        if let Ok(mut s) = ON_SCREEN.lock() {
            *s = Some(built);
        }
    }

    if state.shown != Some(f.version) {
        let ver = f.version;
        let radius_m = globe.radius_m as f64;
        state.job.submit(ver, move || {
            let relief = relief_map(&f, radius_m);
            let ground = ground_map(&f);
            (f, relief, ground)
        });
    }

    let morph_t = state.arrived.map_or(1.0, |(at, dur)| (at.elapsed().as_secs_f32() / dur).min(1.0));
    let morph = crate::util::math::smoothstep01(morph_t);
    let fade_t = state.first_arrived.map_or(0.0, |at| (at.elapsed().as_secs_f32() / MORPH_SPIN_UP_S).min(1.0));
    let fade_in = crate::util::math::smoothstep01(fade_t);
    FADE_IN.store(fade_in.to_bits(), Ordering::Relaxed);

    let terrain = latest.0.as_ref().is_none_or(|fr| fr.layer.is_terrain_like());
    let (focus, patch_lod) = match on_screen().as_deref() {
        Some(active) if map.t < 0.1 && terrain && state.has_bound => {
            let half = 0.5 * (active.n - 1) as f64 * active.dx / globe.radius_m as f64;
            (
                crate::to_bevy(active.center).normalize().extend(half as f32),
                Vec4::new(morph, fade_in, 0.0, 0.0),
            )
        }
        _ => (Vec4::ZERO, Vec4::ZERO),
    };
    for (_, m) in globe_materials.iter_mut() {
        if m.data.focus != focus || m.data.patch_lod != patch_lod {
            m.data.focus = focus;
            m.data.patch_lod = patch_lod;
        }
    }
}

/// Per amplified node, for `globe_vertex.wesl`: `x` = height delta since seed
/// (`mesh_h - seed`, m), `yz` = gradient of `delta` (m per radian along patch
/// east and north), `w` = 0.0.
fn relief_map(f: &PatchFrame, radius_m: f64) -> Image {
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    use rayon::prelude::*;
    let m = f.surface.mesh_n;
    let n = f.n;
    let per = (n - 1) as f64 / (m - 1) as f64;
    let bil = |b: &[f64], i: usize| -> f64 {
        if b.len() != n * n {
            return 0.0;
        }
        let (fx, fy) = ((i % m) as f64 * per, (i / m) as f64 * per);
        let (x0, y0) = ((fx.floor() as usize).min(n - 1), (fy.floor() as usize).min(n - 1));
        let (x1, y1) = ((x0 + 1).min(n - 1), (y0 + 1).min(n - 1));
        let (u, v) = (fx - x0 as f64, fy - y0 as f64);
        let a = b[y0 * n + x0] * (1.0 - u) + b[y0 * n + x1] * u;
        let c = b[y1 * n + x0] * (1.0 - u) + b[y1 * n + x1] * u;
        a * (1.0 - v) + c * v
    };
    let delta: Vec<f64> = (0..m * m).into_par_iter().map(|i| f.surface.mesh_h[i] as f64 - bil(&f.seed, i)).collect();
    let spacing = per * f.dx;
    let data: Vec<[f32; 4]> = (0..m * m)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % m, i / m);
            let at = |a: usize, b: usize| delta[b * m + a];
            let (xa, xb) = (x.saturating_sub(1), (x + 1).min(m - 1));
            let (ya, yb) = (y.saturating_sub(1), (y + 1).min(m - 1));
            let gx = (at(xb, y) - at(xa, y)) / ((xb - xa).max(1) as f64 * spacing) * radius_m;
            let gy = (at(x, yb) - at(x, ya)) / ((yb - ya).max(1) as f64 * spacing) * radius_m;
            [delta[i] as f32, gx as f32, gy as f32, 0.0]
        })
        .collect();
    let levels = mips(m, data);
    let count = levels.len() as u32;
    let bytes: Vec<u8> = levels.iter().flat_map(|(_, l)| l.iter().flatten().flat_map(|v| v.to_le_bytes())).collect();
    let mut image = Image::new(
        Extent3d { width: m as u32, height: m as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba32Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = count;
    image
}

/// Smoothed copies of an `m`² grid of values, each half the size (`m >> level`),
/// by a tent filter one coarse node wide; level 0 is the grid itself.
fn mips<const K: usize>(m: usize, data: Vec<[f32; K]>) -> Vec<(usize, Vec<[f32; K]>)> {
    use rayon::prelude::*;
    let mut levels = vec![(m, data)];
    while levels.last().is_some_and(|l| l.0 > 2) {
        let (mp, parent) = levels.last().expect("a level");
        let (mp, mc) = (*mp, mp / 2);
        let ratio = (mp - 1) as f64 / (mc - 1).max(1) as f64;
        let child: Vec<[f32; K]> = (0..mc * mc)
            .into_par_iter()
            .map(|j| {
                let (cx, cy) = ((j % mc) as f64 * ratio, (j / mc) as f64 * ratio);
                let (mut sum, mut wsum) = ([0.0f64; K], 0.0);
                let r = ratio.ceil() as i64;
                for ky in (cy.round() as i64 - r)..=(cy.round() as i64 + r) {
                    for kx in (cx.round() as i64 - r)..=(cx.round() as i64 + r) {
                        if kx < 0 || ky < 0 || kx >= mp as i64 || ky >= mp as i64 {
                            continue;
                        }
                        let w = (1.0 - (kx as f64 - cx).abs() / ratio).max(0.0) * (1.0 - (ky as f64 - cy).abs() / ratio).max(0.0);
                        if w > 0.0 {
                            let p = parent[ky as usize * mp + kx as usize];
                            for c in 0..K {
                                sum[c] += w * p[c] as f64;
                            }
                            wsum += w;
                        }
                    }
                }
                sum.map(|s| (s / wsum.max(1e-12)) as f32)
            })
            .collect();
        levels.push((mc, child));
    }
    levels
}

/// The ground per amplified node (`patchtex::Surface::ground`) as an `Rgba32Uint`
/// texture, with mips of the unpacked values averaged and packed again.
fn ground_map(f: &PatchFrame) -> Image {
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    use rayon::prelude::*;
    let m = f.surface.mesh_n;
    let unpack = |w: u32| [0, 8, 16, 24].map(|s| ((w >> s) & 0xff) as f32 / 255.0);
    let pack = |v: &[f32]| v.iter().enumerate().fold(0u32, |acc, (i, x)| acc | (((x.clamp(0.0, 1.0) * 255.0 + 0.5) as u32) << (8 * i)));
    let data: Vec<[f32; 16]> = f
        .surface
        .ground
        .par_iter()
        .map(|g| {
            let mut v = [0.0f32; 16];
            for (k, w) in g.iter().enumerate() {
                v[4 * k..4 * k + 4].copy_from_slice(&unpack(*w));
            }
            v
        })
        .collect();
    let levels = mips(m, data);
    let count = levels.len() as u32;
    let bytes: Vec<u8> = levels
        .iter()
        .flat_map(|(_, l)| l.iter().flat_map(|v| (0..4).flat_map(move |k| pack(&v[4 * k..4 * k + 4]).to_le_bytes())))
        .collect();
    let mut image = Image::new(
        Extent3d { width: m as u32, height: m as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba32Uint,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = count;
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The CDLOD tile surface (`shore`) at patch cell `i` from the world's
    /// live cells, with sub-cell detail `detail` and the patch's change `delta`.
    #[allow(clippy::too_many_arguments)]
    fn live_surface(w: &sim::World, center: [f64; 3], n: usize, dx: f64, i: usize, detail: f64, delta: f64) -> (f64, f64) {
        let sea = w.params.sea_level_m as f32;
        let above: Vec<f32> = w.elevation().iter().map(|&e| e as f32 - sea).collect();
        let amps = crate::render::shore::cell_noise_amp(&w.space, &above);
        let radius = w.params.radius_m;
        let (east, north) = sim::geom::tangent_frame(center);
        let half = 0.5 * (n - 1) as f64 * dx;
        let (x, y) = ((i % n) as f64 * dx - half, (i / n) as f64 * dx - half);
        let d = sim::geom::normalize([0, 1, 2].map(|k| center[k] + (x * east[k] + y * north[k]) / radius));
        let (tri, wts) = locate_cell(&w.space, d);
        let coast = crate::render::shore::vertex_noise(crate::to_bevy(d).normalize(), 0.5 * dx / radius) as f64;
        crate::render::shore::surface(tri.map(|c| above[c as usize] as f64), tri.map(|c| amps[c as usize]), wts, coast, detail, delta)
    }

    /// The patch's coast follows the live sea level and heights (`DESIGN 28`):
    /// cut at a shore, it starts matching the tiles' surface; after the world
    /// moves on (isostasy, plates, sea level), the tiles + patch delta draw one
    /// coast, and `relief_map` carries `delta = mesh_h - seed`.
    #[test]
    fn patch_sea_follows_the_live_sea_level() {
        let mut w = sim::World::new(5, 3, sim::Params::default());
        for _ in 0..10 {
            w.step(1e5);
        }
        let sea = w.params.sea_level_m;
        let c = (0..w.space.len())
            .find(|&i| w.elevation()[i] > sea && w.space.adjacent(i).any(|j| w.elevation()[j] < sea))
            .expect("a shore");
        let at = w.space.sample_pos(c);
        let focus = Focus { at, elevation: w.elevation().iter().map(|&e| e as f32).collect(), sea_level: sea as f32 };
        let (n, dx) = (48, 4000.0);
        let mut patch = Patch::from_world(&w, at, n, dx, w.seed, PatchParams::default());
        let detail = add_near_detail(&w, &focus, &mut patch);
        patch.reset_sea();
        let h0 = patch.h.clone();
        let mut sea_cells = 0;
        for i in 0..n * n {
            let (f, s) = live_surface(&w, at, n, dx, i, detail[i], 0.0);
            assert!((f - h0[i]).abs() < 0.5, "cell {i}: seed {} vs tile surface {f}", h0[i]);
            if s < crate::render::shore::EASE_M {
                assert_eq!(h0[i] > 0.0, crate::render::shore::is_land(f, s), "cell {i}");
            }
            sea_cells += usize::from(h0[i] <= 0.0);
        }
        assert!(sea_cells > 0 && sea_cells < n * n, "the cut should hold land and sea ({sea_cells} sea)");

        let shown_before: Vec<(f64, f64)> = (0..n * n).map(|i| live_surface(&w, at, n, dx, i, detail[i], 0.0)).collect();
        for _ in 0..30 {
            w.step(1e5);
            for _ in 0..5 {
                patch.step(2000.0);
            }
        }
        let (mut moved, mut flipped) = (0.0f64, 0);
        for i in 0..n * n {
            let delta = patch.h[i] - h0[i];
            let (fo, so) = live_surface(&w, at, n, dx, i, detail[i], delta);
            let (fnear, snear) = live_surface(&w, at, n, dx, i, detail[i], 0.0);
            assert_eq!(so.to_bits(), snear.to_bits());
            if delta.abs() < 1e-9 {
                assert_eq!(crate::render::shore::is_land(fo, so), crate::render::shore::is_land(fnear, snear), "cell {i}");
            }
            if !crate::render::shore::is_land(fo, so) {
                assert_eq!(crate::render::shore::draw_height(fo, so), 0.0, "cell {i}");
            }
            moved = moved.max((fnear - shown_before[i].0).abs());
            flipped += usize::from(crate::render::shore::is_land(fnear, snear) != crate::render::shore::is_land(shown_before[i].0, shown_before[i].1));
        }
        assert!(moved > 1.0, "the world should have moved the ground (most {moved:.2} m)");
        eprintln!("ground moved by up to {moved:.0} m; {flipped} of {} cells changed between land and sea", n * n);

        let h0 = Arc::new(h0);
        let frame = publish(&patch, &h0, at, edge_mean(&patch), 0.5, 1);
        let image = relief_map(&frame, w.params.radius_m);
        let m = frame.surface.mesh_n;
        assert_eq!(m, 2 * n - 1);
        let data = image.data.as_ref().expect("relief data");
        let texel = |k: usize| -> [f32; 4] {
            [0, 1, 2, 3].map(|c| f32::from_le_bytes(data[16 * k + 4 * c..16 * k + 4 * c + 4].try_into().expect("4 bytes")))
        };
        for i in (0..n * n).step_by(37) {
            let k = (i / n) * 2 * m + (i % n) * 2;
            let t = texel(k);
            let delta = frame.surface.mesh_h[k] as f64 - h0[i];
            assert!((t[0] as f64 - delta).abs() < 1e-2, "delta at {i}: {} vs {delta}", t[0]);
            assert!(t[1].is_finite() && t[2].is_finite(), "finite gradient at {i}");
        }
    }

    #[test]
    fn tile_space_patch_uv_and_rim_weight_mapping() {
        let half = 0.008f32; // ~102 km square on Earth
        for center in [Vec3::Z, Vec3::new(0.4, 0.7, -0.5).normalize(), Vec3::Y] {
            let (uv_c, rim_c) = patch_uv_rim(center, center, half).expect("center is inside");
            assert!((uv_c - Vec2::splat(0.5)).length() < 1e-5, "center uv {uv_c:?}");
            assert!(rim_c < 1e-5, "center rim {rim_c}");
            assert_eq!(rim_weight(rim_c), 1.0);

            // Opposite side of the planet is rejected.
            assert!(patch_uv_rim(-center, center, half).is_none());

            // Tangent-plane sample at 50% east, -50% north maps to (0.75, 0.25), rim = 0.5.
            let pe_raw = Vec3::Y.cross(center);
            let pe = if pe_raw.length_squared() > 1e-10 { pe_raw.normalize() } else { Vec3::X };
            let pn = center.cross(pe);
            let p_mid = (center + pe * (0.5 * half) - pn * (0.5 * half)).normalize();
            let (uv_m, rim_m) = patch_uv_rim(p_mid, center, half).expect("mid point inside");
            assert!((uv_m.x - 0.75).abs() < 1e-4 && (uv_m.y - 0.25).abs() < 1e-4, "mid uv {uv_m:?}");
            assert!((rim_m - 0.5).abs() < 1e-4, "mid rim {rim_m}");
            assert_eq!(rim_weight(rim_m), 1.0);

            // Outside the square (> 1.0 * half) is rejected.
            let p_out = (center + pe * (1.05 * half)).normalize();
            assert!(patch_uv_rim(p_out, center, half).is_none());
        }

        // Rim weight is 1.0 inside PATCH_RIM_INNER, monotonically decreasing, and 0.0 at 1.0.
        assert_eq!(rim_weight(0.0), 1.0);
        assert_eq!(rim_weight(PATCH_RIM_INNER), 1.0);
        assert_eq!(rim_weight(1.0), 0.0);
        let mut prev = 1.0f32;
        for s in 0..=50 {
            let r = PATCH_RIM_INNER + (1.0 - PATCH_RIM_INNER) * s as f32 / 50.0;
            let w = rim_weight(r);
            assert!((0.0..=1.0).contains(&w));
            assert!(w <= prev + 1e-6, "rim_weight must be non-increasing");
            prev = w;
        }
    }
}
