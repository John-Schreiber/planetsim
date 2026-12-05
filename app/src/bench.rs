//! `PLANETSIM_BENCH=1`: a frame benchmark that gives the same numbers twice
//! (docs/gpu-ports.md, item 1). Run it through `scripts/bench-frame.ps1`,
//! which loads a fixed world (`--load`), sizes the window and prints the
//! table.
//!
//! The sim starts paused, the panels are hidden, the sun is held over the
//! camera's shoulder and the camera visits a fixed list of views (`VIEWS`)
//! at sites picked from the world itself (its highest land, and the sea
//! farthest from land), so two builds are compared on the same pictures.
//! Each view settles (near-field rebuild, focus patch, relief easing) and
//! is then measured: frame times (mean, median, 99th percentile) and the
//! GPU time of every render pass, from wgpu timestamp queries through
//! Bevy's `RenderDiagnosticsPlugin`. The globe and the near field draw in
//! the same opaque pass, so some views are repeated with the near field or
//! the focus-patch overlay hidden; the difference is that part's cost.
//!
//! One JSON line per view goes to `out/bench.jsonl`, then the app quits.
//! Viewer-only: the sim is paused throughout and nothing feeds back.

use std::collections::BTreeMap;
use std::io::Write;

use bevy::diagnostic::DiagnosticsStore;
use bevy::prelude::*;

use crate::camera::{DayNight, MIN_ALTITUDE, Orbit};
use crate::effects::FlowMode;

/// Whether the bench runs (`PLANETSIM_BENCH` set to anything).
pub(crate) fn active() -> bool {
    std::env::var_os("PLANETSIM_BENCH").is_some()
}

/// Which part the current bench view hides (0 nothing, 1 near field,
/// 2 patch overlay). The near field and the patch set their own visibility
/// every frame, so they ask this rather than the bench overriding them.
static HIDING: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Whether the bench is hiding the near field.
pub(crate) fn hides_near() -> bool {
    HIDING.load(std::sync::atomic::Ordering::Relaxed) == 1
}

/// Whether the bench is hiding the focus-patch overlay.
pub(crate) fn hides_overlay() -> bool {
    HIDING.load(std::sync::atomic::Ordering::Relaxed) == 2
}

/// The views to run: all, or those named in `PLANETSIM_BENCH_VIEWS`
/// (comma-separated, e.g. `globe,land-38km`).
fn views() -> Vec<&'static View> {
    let only = std::env::var("PLANETSIM_BENCH_VIEWS").ok();
    let wanted: Option<Vec<String>> = only.map(|v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect());
    VIEWS.iter().filter(|v| wanted.as_ref().is_none_or(|w| w.iter().any(|n| n == v.name))).collect()
}

/// Adds Bevy's render diagnostics (GPU timestamp queries per pass) when the
/// bench runs; nothing otherwise, so normal frames pay nothing.
pub(crate) struct DiagnosticsPlugin;

impl Plugin for DiagnosticsPlugin {
    fn build(&self, app: &mut App) {
        if active() {
            app.add_plugins(bevy::render::diagnostic::RenderDiagnosticsPlugin);
            if let Some(render) = app.get_sub_app_mut(bevy::render::RenderApp) {
                render.add_systems(bevy::render::Render, count_triangles);
            }
        }
    }
}

/// Triangles per mesh asset, from the render world: the main world's copy
/// of a mesh is emptied once it is uploaded.
static MESH_TRIANGLES: std::sync::Mutex<Option<std::collections::HashMap<AssetId<Mesh>, u32>>> = std::sync::Mutex::new(None);

fn count_triangles(meshes: Res<bevy::render::render_asset::RenderAssets<bevy::render::mesh::RenderMesh>>) {
    use bevy::render::mesh::RenderMeshBufferInfo;
    let counts = meshes
        .iter()
        .map(|(id, m)| {
            let n = match m.buffer_info {
                RenderMeshBufferInfo::Indexed { count, .. } => count,
                RenderMeshBufferInfo::NonIndexed => m.vertex_count,
            };
            (id, n / 3)
        })
        .collect();
    if let Ok(mut t) = MESH_TRIANGLES.lock() {
        *t = Some(counts);
    }
}

/// Where a view looks.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Site {
    /// The home view's direction.
    Home,
    /// The highest land: mountains, where close-up detail costs most.
    Rugged,
    /// The open sea farthest from land: waves and sea glint.
    Sea,
    /// The greenest land: forest canopy (the crown tile only runs there).
    Green,
}

/// What a view hides, to price one part by difference.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hide {
    Nothing,
    NearField,
    Overlay,
}

struct View {
    name: &'static str,
    site: Site,
    /// Globe radii above the ground (38 km ≈ 0.006).
    altitude: f32,
    /// Camera yaw rate, radians per second: a steady pan (0 = still).
    pan: f32,
    hide: Hide,
    /// Least settle time, seconds; views low enough for a focus patch also
    /// wait for it (up to `PATCH_WAIT_S`).
    settle: f32,
    /// With day and night on and the sun held at (elevation, azimuth from
    /// the camera's forward), degrees; `None`: lit mode, light over the
    /// shoulder, as the bench always had.
    sun: Option<(f32, f32)>,
    /// Wind or current streaks shown (F key; `flow.rs`), to price them.
    flow: FlowMode,
}

/// Seconds each view is measured for, after skipping the first `SKIP_S`.
const MEASURE_S: f32 = 6.0;
const SKIP_S: f32 = 0.25;

/// Longest wait for a focus patch to appear before measuring anyway.
const PATCH_WAIT_S: f32 = 30.0;

/// Below this altitude the focus patch triggers (`patchview::FOCUS_ALTITUDE`).
const PATCH_ALTITUDE: f32 = 0.015;

const VIEWS: &[View] = &[
    View { name: "globe", site: Site::Home, altitude: crate::camera::HOME_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off },
    View { name: "orbit-150km", site: Site::Rugged, altitude: 0.024, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off },
    View { name: "land-38km", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off },
    View { name: "land-38km-no-overlay", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Overlay, settle: 1.0, sun: None, flow: FlowMode::Off },
    View { name: "land-38km-no-near", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::NearField, settle: 1.0, sun: None, flow: FlowMode::Off },
    View { name: "land-lowest", site: Site::Rugged, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off },
    View { name: "land-lowest-no-overlay", site: Site::Rugged, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Overlay, settle: 1.0, sun: None, flow: FlowMode::Off },
    View { name: "land-38km-pan", site: Site::Rugged, altitude: 0.006, pan: 0.01, hide: Hide::Nothing, settle: 2.0, sun: None, flow: FlowMode::Off },
    View { name: "sea-38km", site: Site::Sea, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off },
    View { name: "sea-lowest", site: Site::Sea, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off },
    // Day and night on, the sun held (docs/light-weather-water.md): noon
    // prices the real-sky path against the lit-mode views above; the rest
    // are for looks at sunset.
    View { name: "day-globe", site: Site::Home, altitude: crate::camera::HOME_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((6.0, 60.0)), flow: FlowMode::Off },
    View { name: "noon-land-38km", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((60.0, 150.0)), flow: FlowMode::Off },
    View { name: "dusk-land-38km", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((4.0, 30.0)), flow: FlowMode::Off },
    View { name: "dusk-land-lowest", site: Site::Rugged, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((2.0, 150.0)), flow: FlowMode::Off },
    View { name: "afterglow-land-lowest", site: Site::Rugged, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((-1.0, 150.0)), flow: FlowMode::Off },
    View { name: "noon-sea-lowest", site: Site::Sea, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((50.0, 180.0)), flow: FlowMode::Off },
    View { name: "dusk-sea-lowest", site: Site::Sea, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((3.0, 0.0)), flow: FlowMode::Off },
    // Stand-ins (DESIGN item 30): forest canopy (the crown tile), and wind
    // and current streaks, priced against the same views without them.
    View { name: "wind-globe", site: Site::Home, altitude: crate::camera::HOME_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Wind },
    View { name: "wind-land-38km", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Wind },
    View { name: "forest-38km", site: Site::Green, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off },
    View { name: "forest-lowest", site: Site::Green, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off },
    View { name: "currents-sea-38km", site: Site::Sea, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Currents },
];

#[derive(Default)]
enum Phase {
    /// Waiting for the first world frame (sites need the elevations).
    #[default]
    Start,
    Settle(f32),
    Measure(f32),
}

#[derive(Default)]
pub(crate) struct State {
    phase: Phase,
    view: usize,
    /// (pitch, yaw) of each site, found once.
    sites: Option<[(f32, f32); 4]>,
    frame_ms: Vec<f32>,
    /// GPU (and CPU) ms per pass, one sample per new measurement.
    passes: BTreeMap<String, Vec<f64>>,
    patch_seen: bool,
    views: Vec<&'static View>,
}

fn site_index(s: Site) -> usize {
    match s {
        Site::Home => 0,
        Site::Rugged => 1,
        Site::Sea => 2,
        Site::Green => 3,
    }
}

/// (pitch, yaw) that put the camera over a Bevy direction.
fn aim(d: Vec3) -> (f32, f32) {
    (d.y.clamp(-1.0, 1.0).asin(), d.x.atan2(d.z))
}

/// The sites, from the world's elevations: the highest land, and the sea
/// cell farthest from any land (sampled, so it costs a few ms once).
fn find_sites(globe: &crate::globe::Globe) -> Option<[(f32, f32); 4]> {
    let t = &globe.topology;
    let n = t.len().min(globe.elevation.len());
    // The green site needs the shown colours (sent with every terrain frame).
    if n == 0 || globe.terrain_colors.len() < n {
        return None;
    }
    let sea = globe.sea_level;
    let dir = |i: usize| crate::to_bevy(t.pos[i]).normalize();
    let land: Vec<Vec3> = (0..n).filter(|&i| globe.elevation[i] > sea).map(dir).collect();
    let high = (0..n).filter(|&i| globe.elevation[i] > sea).max_by(|&a, &b| globe.elevation[a].total_cmp(&globe.elevation[b]))?;
    let far = (0..n)
        .step_by(7)
        .filter(|&i| globe.elevation[i] <= sea)
        .map(|i| {
            let d = dir(i);
            let nearest = land.iter().map(|l| l.dot(d)).fold(-1.0f32, f32::max);
            (i, nearest)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(high, |(i, _)| i);
    // Greenest country: green over the mean of red and blue in the shown
    // colour, summed over a cell and two rings of neighbours, all land (so
    // not a green sliver of coast, where the view would look out to sea).
    let green = |i: usize| match globe.terrain_colors.get(i) {
        Some(c) if globe.elevation[i] > sea => c[1] - 0.5 * (c[0] + c[2]),
        _ => f32::NEG_INFINITY,
    };
    let country = |i: usize| {
        let mut sum = green(i);
        for &j in t.neighbors(i) {
            sum += green(j as usize);
            for &k in t.neighbors(j as usize) {
                sum += green(k as usize);
            }
        }
        sum
    };
    let lush = (0..n).filter(|&i| globe.elevation[i] > sea).max_by(|&a, &b| country(a).total_cmp(&country(b))).unwrap_or(high);
    Some([(crate::camera::HOME_PITCH, 0.0), aim(dir(high)), aim(dir(far)), aim(dir(lush))])
}

fn percentile(sorted: &[f32], p: f32) -> f32 {
    if sorted.is_empty() {
        return f32::NAN;
    }
    let k = ((sorted.len() - 1) as f32 * p).round() as usize;
    sorted[k.min(sorted.len() - 1)]
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn run(
    mut commands: Commands,
    time: Res<Time>,
    globe: Res<crate::globe::Globe>,
    diagnostics: Res<DiagnosticsStore>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    adapter: Option<Res<bevy::render::renderer::RenderAdapterInfo>>,
    mut orbit: ResMut<Orbit>,
    mut day: ResMut<DayNight>,
    mut ui_state: ResMut<crate::ui::UiState>,
    camera: Query<&Transform, With<Camera3d>>,
    mut flow: ResMut<crate::effects::FlowField>,
    drawn: Query<(&Mesh3d, &ViewVisibility, Has<crate::nearfield::NearMesh>, Has<crate::patchview::OverlayMesh>, Has<crate::patchview::PatchMesh>)>,
    mut state: Local<State>,
) {
    if !active() {
        return;
    }
    let dt = time.delta_secs();
    if matches!(state.phase, Phase::Start) {
        let Some(sites) = find_sites(&globe) else { return };
        state.sites = Some(sites);
        // No panels over the views, and the light held still.
        ui_state.help = false;
        commands.queue(|w: &mut World| {
            let mut q = w.query_filtered::<&mut Node, With<crate::windows::Win>>();
            for mut n in q.iter_mut(w) {
                n.display = Display::None;
            }
        });
        state.phase = Phase::Settle(0.0);
        state.view = 0;
        state.views = views();
        let Some(first) = state.views.first() else {
            eprintln!("bench: no views match PLANETSIM_BENCH_VIEWS");
            std::process::exit(2);
        };
        enter(first, &sites, &mut orbit);
    }
    let Some(sites) = state.sites else { return };
    let view = state.views[state.view];

    // The light: lit mode, or day and night with the sun held relative to
    // the camera (set every frame, since the camera settles).
    match (view.sun, camera.single()) {
        (Some((el, az)), Ok(cam)) => {
            let up = cam.translation.normalize_or_zero();
            let fwd = cam.forward().as_vec3();
            // Looking straight down (the globe view), forward has no
            // horizontal part to speak of: use the camera's up instead.
            let flat = fwd - up * fwd.dot(up);
            let base = if flat.length() > 0.1 { flat } else { cam.up().as_vec3() - up * cam.up().dot(up) };
            let ahead = base.normalize_or_zero();
            let right = ahead.cross(up);
            let (el, az) = (el.to_radians(), az.to_radians());
            day.on = true;
            day.fixed = Some((up * el.sin() + (ahead * az.cos() + right * az.sin()) * el.cos()).normalize());
        }
        _ => {
            day.on = false;
            day.fixed = None;
        }
    }
    if flow.mode != view.flow {
        flow.mode = view.flow;
    }
    // Hold the camera on the view (a pan turns it steadily).
    orbit.spin = false;
    orbit.flying = None;
    orbit.target_altitude = view.altitude;
    orbit.altitude = view.altitude;
    if view.pan != 0.0 {
        orbit.yaw += view.pan * dt;
    }
    HIDING.store(
        match view.hide {
            Hide::Nothing => 0,
            Hide::NearField => 1,
            Hide::Overlay => 2,
        },
        std::sync::atomic::Ordering::Relaxed,
    );
    let patch_shown = crate::patchview::on_screen().is_some();

    match state.phase {
        Phase::Start => {}
        Phase::Settle(t) => {
            let t = t + dt;
            let wants_patch = view.altitude < PATCH_ALTITUDE && view.pan == 0.0;
            let ready = t >= view.settle && (!wants_patch || patch_shown || t >= PATCH_WAIT_S);
            state.phase = if ready { Phase::Measure(0.0) } else { Phase::Settle(t) };
            if ready {
                // A picture of the view as measured, for comparing looks:
                // out/bench/shots/<label>-<view>.png.
                let label = std::env::var("PLANETSIM_BENCH").unwrap_or_default().replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "_");
                let dir = crate::simthread::repo_dir("out").join("bench").join("shots");
                let _ = std::fs::create_dir_all(&dir);
                commands
                    .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
                    .observe(bevy::render::view::screenshot::save_to_disk(dir.join(format!("{label}-{}.png", view.name))));
                state.frame_ms.clear();
                state.passes.clear();
                state.patch_seen = patch_shown;
            }
        }
        Phase::Measure(t) if t < SKIP_S => {
            // The first frames carry the screenshot's readback.
            state.phase = Phase::Measure(t + dt);
        }
        Phase::Measure(t) => {
            state.frame_ms.push(dt * 1000.0);
            for d in diagnostics.iter() {
                let path = d.path().as_str();
                if !path.starts_with("render/") || !(path.ends_with("/elapsed_gpu") || path.ends_with("/elapsed_cpu")) {
                    continue;
                }
                if let Some(v) = d.value() {
                    state.passes.entry(path.to_string()).or_default().push(v);
                }
            }
            state.patch_seen &= patch_shown;
            let t = t + dt;
            if t < MEASURE_S + SKIP_S {
                state.phase = Phase::Measure(t);
                return;
            }
            let tris = triangles(&drawn);
            write_line(&state, view, &tris, window.single().ok(), adapter.as_deref());
            state.view += 1;
            if state.view >= state.views.len() {
                eprintln!("bench: done, results in out/bench.jsonl");
                std::process::exit(0);
            }
            state.phase = Phase::Settle(0.0);
            enter(state.views[state.view], &sites, &mut orbit);
        }
    }
}

/// Move the camera to a view's site (changing site drops any focus patch:
/// the trigger follows the camera).
fn enter(view: &View, sites: &[(f32, f32); 4], orbit: &mut Orbit) {
    let (pitch, yaw) = sites[site_index(view.site)];
    orbit.pitch = pitch;
    orbit.yaw = yaw;
    orbit.altitude = view.altitude;
    orbit.target_altitude = view.altitude;
    eprintln!("bench: {}", view.name);
}

/// Triangles drawn this frame, by part: `[near field, patch overlay,
/// old patch mesh, everything else]` (visible meshes only, indices / 3).
#[allow(clippy::type_complexity)]
fn triangles(
    drawn: &Query<(&Mesh3d, &ViewVisibility, Has<crate::nearfield::NearMesh>, Has<crate::patchview::OverlayMesh>, Has<crate::patchview::PatchMesh>)>,
) -> [usize; 4] {
    let mut t = [0usize; 4];
    let Ok(counts) = MESH_TRIANGLES.lock() else { return t };
    let Some(counts) = counts.as_ref() else { return t };
    for (m, vis, near, overlay, patch) in drawn {
        if !vis.get() {
            continue;
        }
        let n = counts.get(&m.0.id()).copied().unwrap_or(0) as usize;
        t[if near { 0 } else if overlay { 1 } else if patch { 2 } else { 3 }] += n;
    }
    t
}

fn write_line(
    state: &State,
    view: &View,
    tris: &[usize; 4],
    window: Option<&Window>,
    adapter: Option<&bevy::render::renderer::RenderAdapterInfo>,
) {
    let mut sorted = state.frame_ms.clone();
    sorted.sort_by(f32::total_cmp);
    let mean = sorted.iter().sum::<f32>() / sorted.len().max(1) as f32;
    let passes: Vec<String> = state
        .passes
        .iter()
        .map(|(k, v)| {
            let key = k.trim_start_matches("render/");
            format!("\"{}\":{:.3}", key.replace('"', "'"), v.iter().sum::<f64>() / v.len().max(1) as f64)
        })
        .collect();
    let size = window.map_or_else(String::new, |w| format!("{}x{}", w.physical_width(), w.physical_height()));
    let gpu = adapter.map_or_else(String::new, |a| format!("{} ({:?})", a.name, a.backend).replace('"', "'"));
    let line = format!(
        "{{\"bench\":\"{}\",\"view\":\"{}\",\"window\":\"{size}\",\"adapter\":\"{gpu}\",\"profile\":\"{}\",\"frames\":{},\
         \"frame_ms_mean\":{mean:.3},\"frame_ms_p50\":{:.3},\"frame_ms_p99\":{:.3},\"patch\":{},\"tris\":{{\"near\":{},\"overlay\":{},\"patch_mesh\":{},\"other\":{},\"total\":{}}},\"passes_ms\":{{{}}}}}",
        std::env::var("PLANETSIM_BENCH").unwrap_or_default().replace('"', "'"),
        view.name,
        if cfg!(debug_assertions) { "debug" } else if cfg!(feature = "dev") { "fast" } else { "release" },
        sorted.len(),
        percentile(&sorted, 0.5),
        percentile(&sorted, 0.99),
        state.patch_seen,
        tris[0],
        tris[1],
        tris[2],
        tris[3],
        tris.iter().sum::<usize>(),
        passes.join(","),
    );
    let path = crate::simthread::repo_dir("out").join("bench.jsonl");
    let _ = std::fs::create_dir_all(path.parent().expect("has parent"));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{line}");
    }
    eprintln!(
        "bench: {} {mean:.2} ms mean, {:.2} p99, {} frames, {} k triangles",
        view.name,
        percentile(&sorted, 0.99),
        sorted.len(),
        tris.iter().sum::<usize>() / 1000
    );
}
