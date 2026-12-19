//! Which of the drawn tiles can be seen (`PLANETSIM_BENCH_VISIBLE=1`).
//!
//! After a still view is measured, every drawn tile is sampled at a 5x5 grid
//! of surface points (the CPU height twin, `Globe::surface_height_m_at_f64`,
//! at the vertex spacing the tile's distance gives). A point counts as seen
//! when it is inside the view frustum and the straight line from the camera
//! stays above the ground to within the last 3 % of its length. A tile is
//! visible when any of its points is. The sampling can only over-count what is
//! visible (a sliver can be seen between its points; an occluder can hide in
//! the last 3 %), so the shares are an upper bound of what culling could not
//! remove. Output: one line per view in `out/bench-visible.jsonl`: tiles,
//! those in the frustum and those visible, per level and per distance band.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::math::DVec3;
use bevy::prelude::*;
use rayon::prelude::*;

use crate::input::camera::FloatingOrigin;
use crate::render::globe::Globe;
use crate::render::tiles::{FrustumPlanes, TileState, cube_to_sphere_f64};

/// Set by the bench when it wants a report; cleared when it is written.
pub(super) static REQUEST: AtomicBool = AtomicBool::new(false);
/// The view the report is for.
pub(super) static VIEW: Mutex<String> = Mutex::new(String::new());

/// Edge points per tile side (5 x 5 = 25 points).
const GRID: u32 = 5;
/// Distance bands (km), upper edges.
const BANDS_KM: [f64; 7] = [0.1, 1.0, 10.0, 50.0, 200.0, 1000.0, f64::INFINITY];

#[derive(Clone, Copy, Default)]
struct Tile {
    level: u32,
    dist_km: f64,
    in_frustum: bool,
    visible: bool,
}

pub(crate) fn report(
    globe: Res<Globe>,
    state: Res<TileState>,
    origin: Res<FloatingOrigin>,
    camera: Query<(&Camera, &Transform, &Projection), With<Camera3d>>,
) {
    if !REQUEST.load(Ordering::Relaxed) {
        return;
    }
    let Ok((cam, tf, proj)) = camera.single() else { return };
    let frustum = FrustumPlanes::from_clip_from_world(proj.get_clip_from_view() * tf.to_matrix().inverse());
    let viewport_h = cam.physical_viewport_size().map_or(2160.0, |s| s.y as f32);
    let fov_y = match proj {
        Projection::Perspective(p) => p.fov,
        _ => 0.7,
    };
    let px = state.target_px_at_4k * viewport_h / 2160.0;
    let radius_m = globe.radius_m as f64;
    let k = globe.shown_exaggeration as f64 / radius_m;
    // Angular size of one tile quad per metre of distance.
    let quad_per_m = (px as f64 * 2.0 * (fov_y as f64 * 0.5).tan() / viewport_h as f64) / radius_m;
    let cam_pos = origin.cam_pos;
    let fo = origin.origin;
    let t0 = std::time::Instant::now();
    let height_m = |dir: DVec3, d_m: f64| -> f64 { globe.surface_height_m_at_f64(dir, (d_m * quad_per_m).max(1e-9) as f32) as f64 };
    let tiles: Vec<Tile> = state
        .last_gpu
        .par_iter()
        .map(|t| {
            let face = (t.origin_rel.w + 0.5) as usize;
            let level = (t.grid_info.w + 0.5) as u32;
            let (ix, iy) = ((t.grid_info.y + 0.5) as f64, (t.grid_info.z + 0.5) as f64);
            let size = t.p0_span.w as f64;
            let centre = DVec3::from_array(t.p0_span.truncate().as_dvec3().to_array());
            let mut out = Tile { level, dist_km: (centre * origin.surface_r - cam_pos).length() * radius_m * 1e-3, ..Tile::default() };
            for j in 0..GRID {
                for i in 0..GRID {
                    let u = (ix + i as f64 / (GRID - 1) as f64) * size;
                    let v = (iy + j as f64 / (GRID - 1) as f64) * size;
                    let dir = DVec3::from_array(cube_to_sphere_f64(face, u, v));
                    let d_m = (dir * origin.surface_r - cam_pos).length() * radius_m;
                    let p = dir * (1.0 + k * height_m(dir, d_m));
                    let rel = (p - fo).as_vec3();
                    let inside = frustum.planes[..frustum.count].iter().all(|&(n, d)| n.dot(rel) + d >= -1e-4);
                    if !inside {
                        continue;
                    }
                    out.in_frustum = true;
                    if out.visible {
                        continue;
                    }
                    // March from the camera towards the point.
                    let len_m = (p - cam_pos).length() * radius_m;
                    let end = 0.97 * len_m;
                    let mut s = 0.0f64;
                    let mut seen = true;
                    while s < end {
                        let q = cam_pos + (p - cam_pos) * (s / len_m);
                        let qd = q.normalize();
                        let ground_m = height_m(qd, s.max(1.0));
                        let clear_m = (q.length() - 1.0) * radius_m - ground_m * globe.shown_exaggeration as f64;
                        if clear_m < -(0.5 + 1e-3 * s) {
                            seen = false;
                            break;
                        }
                        s += (0.3 * clear_m).max(0.003 * s).max(0.2);
                    }
                    if seen {
                        out.visible = true;
                    }
                }
            }
            out
        })
        .collect();
    let secs = t0.elapsed().as_secs_f32();
    let view = VIEW.lock().map(|v| v.clone()).unwrap_or_default();
    let count = |f: &dyn Fn(&Tile) -> bool| tiles.iter().filter(|t| f(t)).count();
    let levels: Vec<String> = {
        let lo = tiles.iter().map(|t| t.level).min().unwrap_or(0);
        let hi = tiles.iter().map(|t| t.level).max().unwrap_or(0);
        (lo..=hi)
            .map(|l| {
                format!(
                    "{{\"level\":{l},\"n\":{},\"in_frustum\":{},\"visible\":{}}}",
                    count(&|t| t.level == l),
                    count(&|t| t.level == l && t.in_frustum),
                    count(&|t| t.level == l && t.visible)
                )
            })
            .collect()
    };
    let bands: Vec<String> = (0..BANDS_KM.len())
        .map(|b| {
            let lo = if b == 0 { 0.0 } else { BANDS_KM[b - 1] };
            let inb = |t: &Tile| t.dist_km >= lo && t.dist_km < BANDS_KM[b];
            format!(
                "{{\"km_lo\":{lo},\"n\":{},\"in_frustum\":{},\"visible\":{}}}",
                count(&inb),
                count(&|t| inb(t) && t.in_frustum),
                count(&|t| inb(t) && t.visible)
            )
        })
        .collect();
    let line = format!(
        "{{\"view\":\"{view}\",\"tiles\":{},\"in_frustum\":{},\"visible\":{},\"seconds\":{secs:.1},\"levels\":[{}],\"bands\":[{}]}}",
        tiles.len(),
        count(&|t| t.in_frustum),
        count(&|t| t.visible),
        levels.join(","),
        bands.join(",")
    );
    let path = crate::sim_bridge::simthread::repo_dir("out").join("bench-visible.jsonl");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        use std::io::Write;
        let _ = writeln!(f, "{line}");
    }
    eprintln!("bench: visible {line}");
    REQUEST.store(false, Ordering::Relaxed);
}
