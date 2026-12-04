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

/// Whether the bench runs (`PLANETSIM_BENCH` set to anything).
pub(crate) fn active() -> bool {
    std::env::var_os("PLANETSIM_BENCH").is_some()
}

/// Adds Bevy's render diagnostics (GPU timestamp queries per pass) when the
/// bench runs; nothing otherwise, so normal frames pay nothing.
pub(crate) struct DiagnosticsPlugin;

impl Plugin for DiagnosticsPlugin {
    fn build(&self, app: &mut App) {
        if active() {
            app.add_plugins(bevy::render::diagnostic::RenderDiagnosticsPlugin);
        }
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
}

/// Seconds each view is measured for.
const MEASURE_S: f32 = 6.0;

/// Longest wait for a focus patch to appear before measuring anyway.
const PATCH_WAIT_S: f32 = 30.0;

/// Below this altitude the focus patch triggers (`patchview::FOCUS_ALTITUDE`).
const PATCH_ALTITUDE: f32 = 0.015;

const VIEWS: &[View] = &[
    View { name: "globe", site: Site::Home, altitude: crate::camera::HOME_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0 },
    View { name: "orbit-150km", site: Site::Rugged, altitude: 0.024, pan: 0.0, hide: Hide::Nothing, settle: 4.0 },
    View { name: "land-38km", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0 },
    View { name: "land-38km-no-overlay", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Overlay, settle: 1.0 },
    View { name: "land-38km-no-near", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::NearField, settle: 1.0 },
    View { name: "land-lowest", site: Site::Rugged, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0 },
    View { name: "land-lowest-no-overlay", site: Site::Rugged, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Overlay, settle: 1.0 },
    View { name: "land-38km-pan", site: Site::Rugged, altitude: 0.006, pan: 0.01, hide: Hide::Nothing, settle: 2.0 },
    View { name: "sea-38km", site: Site::Sea, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0 },
    View { name: "sea-lowest", site: Site::Sea, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0 },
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
    sites: Option<[(f32, f32); 3]>,
    frame_ms: Vec<f32>,
    /// GPU (and CPU) ms per pass, one sample per new measurement.
    passes: BTreeMap<String, Vec<f64>>,
    patch_seen: bool,
}

fn site_index(s: Site) -> usize {
    match s {
        Site::Home => 0,
        Site::Rugged => 1,
        Site::Sea => 2,
    }
}

/// (pitch, yaw) that put the camera over a Bevy direction.
fn aim(d: Vec3) -> (f32, f32) {
    (d.y.clamp(-1.0, 1.0).asin(), d.x.atan2(d.z))
}

/// The sites, from the world's elevations: the highest land, and the sea
/// cell farthest from any land (sampled, so it costs a few ms once).
fn find_sites(globe: &crate::globe::Globe) -> Option<[(f32, f32); 3]> {
    let t = &globe.topology;
    let n = t.len().min(globe.elevation.len());
    if n == 0 {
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
    Some([(crate::camera::HOME_PITCH, 0.0), aim(dir(high)), aim(dir(far))])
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
    mut near: Query<&mut Visibility, (With<crate::nearfield::NearMesh>, Without<crate::patchview::OverlayMesh>)>,
    mut overlay: Query<&mut Visibility, (With<crate::patchview::OverlayMesh>, Without<crate::nearfield::NearMesh>)>,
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
        day.on = false;
        state.phase = Phase::Settle(0.0);
        state.view = 0;
        enter(&VIEWS[0], &sites, &mut orbit);
    }
    let Some(sites) = state.sites else { return };
    let view = &VIEWS[state.view];

    // Hold the camera on the view (a pan turns it steadily).
    orbit.spin = false;
    orbit.resetting = false;
    orbit.target_altitude = view.altitude;
    orbit.altitude = view.altitude;
    if view.pan != 0.0 {
        orbit.yaw += view.pan * dt;
    }
    let hidden = |h: Hide| if view.hide == h { Visibility::Hidden } else { Visibility::Inherited };
    for mut v in &mut near {
        v.set_if_neq(hidden(Hide::NearField));
    }
    for mut v in &mut overlay {
        v.set_if_neq(hidden(Hide::Overlay));
    }
    let patch_shown = crate::patchview::SHOWN.lock().ok().is_some_and(|f| f.is_some());

    match state.phase {
        Phase::Start => {}
        Phase::Settle(t) => {
            let t = t + dt;
            let wants_patch = view.altitude < PATCH_ALTITUDE && view.pan == 0.0;
            let ready = t >= view.settle && (!wants_patch || patch_shown || t >= PATCH_WAIT_S);
            state.phase = if ready { Phase::Measure(0.0) } else { Phase::Settle(t) };
            if ready {
                state.frame_ms.clear();
                state.passes.clear();
                state.patch_seen = patch_shown;
            }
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
            if t < MEASURE_S {
                state.phase = Phase::Measure(t);
                return;
            }
            write_line(&state, view, window.single().ok(), adapter.as_deref());
            state.view += 1;
            if state.view >= VIEWS.len() {
                eprintln!("bench: done, results in out/bench.jsonl");
                std::process::exit(0);
            }
            state.phase = Phase::Settle(0.0);
            enter(&VIEWS[state.view], &sites, &mut orbit);
        }
    }
}

/// Move the camera to a view's site (changing site drops any focus patch:
/// the trigger follows the camera).
fn enter(view: &View, sites: &[(f32, f32); 3], orbit: &mut Orbit) {
    let (pitch, yaw) = sites[site_index(view.site)];
    orbit.pitch = pitch;
    orbit.yaw = yaw;
    orbit.altitude = view.altitude;
    orbit.target_altitude = view.altitude;
    eprintln!("bench: {}", view.name);
}

fn write_line(
    state: &State,
    view: &View,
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
         \"frame_ms_mean\":{mean:.3},\"frame_ms_p50\":{:.3},\"frame_ms_p99\":{:.3},\"patch\":{},\"passes_ms\":{{{}}}}}",
        std::env::var("PLANETSIM_BENCH").unwrap_or_default().replace('"', "'"),
        view.name,
        if cfg!(debug_assertions) { "debug" } else if cfg!(feature = "dev") { "fast" } else { "release" },
        sorted.len(),
        percentile(&sorted, 0.5),
        percentile(&sorted, 0.99),
        state.patch_seen,
        passes.join(","),
    );
    let path = crate::simthread::repo_dir("out").join("bench.jsonl");
    let _ = std::fs::create_dir_all(path.parent().expect("has parent"));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{line}");
    }
    eprintln!("bench: {} {mean:.2} ms mean, {:.2} p99, {} frames", view.name, percentile(&sorted, 0.99), sorted.len());
}
