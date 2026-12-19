//! Bench sweep runner, render diagnostics plugin, and JSONL output logging.

use std::collections::BTreeMap;
use std::io::Write;
use std::sync::atomic::Ordering;

use bevy::diagnostic::DiagnosticsStore;
use bevy::prelude::*;

use super::views::{PATCH_ALTITUDE, View, find_sites, site_index, views};
use super::{SIM_MYR_BITS, ABLATE, Ablate, MESH_TRIANGLES, TILE_SELECT_NS, TILES, active, frame_diff};
use crate::input::camera::{DayNight, MIN_ALTITUDE, Orbit};

/// Adds Bevy's render diagnostics (GPU timestamp queries per pass) when the
/// bench runs; nothing otherwise, so normal frames pay nothing.
pub(crate) struct DiagnosticsPlugin;

impl Plugin for DiagnosticsPlugin {
    fn build(&self, app: &mut App) {
        if active() {
            app.add_plugins(bevy::render::diagnostic::RenderDiagnosticsPlugin)
                .add_systems(Startup, frame_diff::register_shader)
                .add_systems(Update, ablate_shaders.in_set(crate::AppSet::Render))
                .add_systems(Update, frame_diff::capture.in_set(crate::AppSet::PostUi));
            if let Some(render) = app.get_sub_app_mut(bevy::render::RenderApp) {
                use bevy::core_pipeline::{Core3d, Core3dSystems};
                render.add_systems(bevy::render::Render, count_triangles).add_systems(
                    Core3d,
                    frame_diff::downsample.after(Core3dSystems::PostProcess).before(bevy::core_pipeline::upscaling::upscaling),
                );
            }
        }
    }
}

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

/// Re-register the ground shader when the wanted ablation changes. The
/// pipelines using it recompile, which the view's settle covers.
fn ablate_shaders(mut shaders: ResMut<Assets<bevy::shader::Shader>>, mut shown: Local<Ablate>) {
    let want = Ablate::ALL[ABLATE.load(Ordering::Relaxed) as usize % Ablate::ALL.len()];
    if want != *shown {
        crate::render::effects::register_globe_shaders(&mut shaders, want);
        eprintln!("bench: ground shader rebuilt with {want:?}");
        *shown = want;
    }
}

/// The zoom sweep: seconds for each leg (down, then up) at a fixed rate in
/// log altitude, between `HOME_ALTITUDE` and `MIN_ALTITUDE`.
const SWEEP_LEG_S: f32 = 30.0;
/// Seconds held at the lowest camera between the legs, so the focus patch
/// arrives (and its arrival shows) as it would for a player who stops.
const SWEEP_HOLD_S: f32 = 6.0;
/// Seconds after the sweep for the last image readbacks to come in.
const SWEEP_DRAIN_S: f32 = 0.5;
/// A pop: a block change over `POP_RATIO` times the running median of
/// block changes (±`TREND_FRAMES`), and over `POP_FLOOR` (luminance).
const POP_RATIO: f32 = 3.0;
const POP_FLOOR: f32 = 0.01;
/// A hitch: a frame over `HITCH_RATIO` times the running median frame
/// time, and longer than one 60 Hz frame (`HITCH_FLOOR_MS`): a frame a
/// player on a 60 Hz screen would see missed.
const HITCH_RATIO: f32 = 2.0;
const HITCH_FLOOR_MS: f32 = 1000.0 / 60.0;
const TREND_FRAMES: usize = 15;

/// Altitude (radii) and leg of the sweep `t` seconds in.
fn sweep_altitude(t: f32, top: f64, lo_alt: f64) -> (f64, &'static str) {
    let (hi, lo) = (top.ln(), lo_alt.ln());
    if t < SWEEP_LEG_S {
        ((hi + (lo - hi) * (t / SWEEP_LEG_S) as f64).exp(), "down")
    } else if t < SWEEP_LEG_S + SWEEP_HOLD_S {
        (lo_alt, "hold")
    } else {
        let u = ((t - SWEEP_LEG_S - SWEEP_HOLD_S) / SWEEP_LEG_S).min(1.0) as f64;
        ((lo + (hi - lo) * u).exp(), "up")
    }
}

/// One frame of the zoom sweep.
struct SweepFrame {
    t: f32,
    leg: &'static str,
    altitude: f32,
    frame_ms: f32,
    opaque_ms: f64,
    transparent_ms: f64,
    gpu_ms: f64,
    tris: [usize; 5],
    patch: bool,
    tiles: u32,
    /// Index of this frame among those drawn since capture started.
    capture: usize,
}

/// Seconds each view is measured for, after skipping the first `SKIP_S`.
const MEASURE_S: f32 = 6.0;
const SKIP_S: f32 = 0.25;

/// Longest wait for a focus patch to appear before measuring anyway.
const PATCH_WAIT_S: f32 = 30.0;

#[derive(Default)]
enum Phase {
    /// Waiting for the first world frame (sites need the elevations).
    #[default]
    Start,
    Settle(f32),
    Measure(f32),
    /// After a sweep, waiting for its last image readbacks.
    Drain(f32),
    /// Waiting for the tile visibility report (`visible.rs`) of the view just measured.
    Report,
}

#[derive(Default)]
pub(crate) struct State {
    phase: Phase,
    view: usize,
    /// (pitch, yaw) of each site, found once.
    sites: Option<[(f32, f32); super::views::SITES]>,
    frame_ms: Vec<f32>,
    /// GPU (and CPU) ms per pass, one sample per new measurement.
    passes: BTreeMap<String, Vec<f64>>,
    patch_seen: bool,
    views: Vec<&'static View>,
    /// This run's id in the output (`<label>@<unix seconds>`).
    run_id: String,
    /// Tiles summed over the measured frames, and selection ms summed.
    tiles: (u64, f32),
    /// The sweep's frames, and frames counted since its capture started.
    sweep: Vec<SweepFrame>,
    captured: usize,
    /// The simulation time (Myr) when the measurement began.
    sim_myr_start: f64,
}

fn percentile(sorted: &[f32], p: f32) -> f32 {
    if sorted.is_empty() {
        return f32::NAN;
    }
    let k = ((sorted.len() - 1) as f32 * p).round() as usize;
    sorted[k.min(sorted.len() - 1)]
}

/// The meshes drawn, with their part: globe/tiles (everything else is "other").
type Drawn<'w, 's> = Query<
    'w,
    's,
    (
        &'static Mesh3d,
        &'static ViewVisibility,
        Has<MeshMaterial3d<crate::render::effects::GlobeMaterial>>,
        Has<crate::render::tiles::TileMesh>,
    ),
>;

/// Keeps the simulation time for the bench's lines (the bench system itself is
/// at the parameter limit).
pub(crate) fn note_sim_time(latest: Res<crate::ui::panel::Latest>) {
    if active()
        && let Some(f) = &latest.0
    {
        SIM_MYR_BITS.store(f.time_myr.to_bits(), Ordering::Relaxed);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    mut commands: Commands,
    time: Res<Time>,
    globe: Res<crate::render::globe::Globe>,
    diagnostics: Res<DiagnosticsStore>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    adapter: Option<Res<bevy::render::renderer::RenderAdapterInfo>>,
    mut orbit: ResMut<Orbit>,
    floating_origin: Res<crate::input::camera::FloatingOrigin>,
    mut day: ResMut<DayNight>,
    mut ui_state: ResMut<crate::ui::UiState>,
    camera: Query<&Transform, With<Camera3d>>,
    mut flow: ResMut<crate::render::flow::FlowField>,
    mut pixel_coast: ResMut<crate::render::effects::PixelCoast>,
    mut aurora: ResMut<crate::render::aurora::AuroraDebug>,
    drawn: Drawn,
    mut state: Local<State>,
) {
    if !active() {
        return;
    }
    let dt = time.delta_secs();
    if matches!(state.phase, Phase::Start) {
        let Some(sites) = find_sites(&globe) else { return };
        state.sites = Some(sites);
        {
            let n = globe.elevation.len().max(1);
            let land = globe.elevation.iter().filter(|&&e| e > globe.sea_level).count();
            let top = globe.elevation.iter().fold(f32::MIN, |a, &e| a.max(e));
            let rough_top = globe.roughness.iter().fold(0.0f32, |a, &e| a.max(e));
            eprintln!(
                "bench: world has {n} cells, {:.2} % land, sea level {:.0} m, highest {:.0} m, roughest {:.0} m",
                100.0 * land as f32 / n as f32,
                globe.sea_level,
                top,
                rough_top
            );
        }
        // No panels over the views, and the light held still.
        ui_state.help = false;
        commands.queue(|w: &mut World| {
            let mut q = w.query_filtered::<&mut Node, With<crate::ui::windows::Win>>();
            for mut n in q.iter_mut(w) {
                n.display = Display::None;
            }
        });
        state.phase = Phase::Settle(0.0);
        state.view = 0;
        state.views = views();
        state.run_id = format!(
            "{}@{}",
            crate::util::config::AppConfig::get().bench_label().replace('"', "'"),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
        );
        let Some(first) = state.views.first().copied() else {
            eprintln!("bench: no views match PLANETSIM_BENCH_VIEWS");
            std::process::exit(2);
        };
        enter(first, &sites, &mut orbit, &mut state);
    }
    let Some(sites) = state.sites else { return };
    let view = state.views[state.view];

    // The light: lit mode, or day and night with the sun held relative to
    // the camera (set every frame, since the camera settles).
    let pole = view.pole.map(|d| crate::render::aurora::pole_view(crate::render::aurora::config(), d, view.pole_tip));
    aurora.off = !view.aurora;
    // A moderate storm, held, so repeats price the same light.
    aurora.storm = view.pole.map(|_| 0.3);
    match (view.sun, camera.single()) {
        _ if pole.is_some() => {
            day.on = true;
            day.fixed = pole.map(|p| p.sun);
        }
        (Some((el, az)), Ok(cam)) => {
            let up = floating_origin.cam_pos.as_vec3().normalize_or_zero();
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
    if pixel_coast.0 != view.pixel_coast {
        pixel_coast.0 = view.pixel_coast;
    }
    // Hold the camera on the view (a pan turns it steadily; the sweep sets
    // the altitude from its clock, so a slow frame moves it further).
    let (altitude, leg) = match state.phase {
        Phase::Measure(t) if view.sweep => sweep_altitude((t - SKIP_S).max(0.0), view.altitude, view.sweep_lo),
        _ => (view.altitude, ""),
    };
    orbit.spin = false;
    orbit.flying = None;
    orbit.target_altitude = altitude;
    orbit.altitude = altitude;
    orbit.look_pitch = view.look_up;
    if let Some(p) = pole {
        orbit.pitch = p.pitch;
        orbit.yaw = p.yaw;
        orbit.heading = p.heading;
    }
    if view.pan != 0.0 {
        orbit.yaw += (view.pan * dt) as f64;
    }
    ABLATE.store(view.ablate.index(), Ordering::Relaxed);
    let patch_shown = crate::render::patchview::on_screen().is_some();
    if view.sweep {
        state.captured += 1;
    }

    match state.phase {
        Phase::Start => {}
        Phase::Settle(t) => {
            let t = t + dt;
            let wants_patch = crate::util::config::AppConfig::get().patch_enabled
                && view.altitude < PATCH_ALTITUDE
                && view.pan == 0.0;
            let ready = t >= view.settle && (!wants_patch || patch_shown || t >= PATCH_WAIT_S);
            state.phase = if ready { Phase::Measure(0.0) } else { Phase::Settle(t) };
            if ready {
                // A land view must have land under the camera, and the cells
                // must have reached the GPU: a bench of open sea is not a
                // ground bench (2026-12-19: a panic in the smoother left the
                // cell buffer empty and every view was blue).
                if matches!(view.site, super::views::Site::Rugged | super::views::Site::Green | super::views::Site::Dry) && view.pole.is_none() && view.altitude < 0.05 {
                    let dir = floating_origin.cam_pos.normalize();
                    let h = globe.surface_height_m_at_f64(dir, 1e-4);
                    if globe.shown_cells.is_empty() || h <= 0.0 {
                        eprintln!(
                            "bench: FAILED: view {} should look at land but the ground under the camera is {h:.1} m above sea (cells on the GPU: {}); not measuring",
                            view.name,
                            !globe.shown_cells.is_empty()
                        );
                        std::process::exit(3);
                    }
                }
                // A picture of the view as measured, for comparing looks:
                // out/bench/shots/<label>-<view>.png. Not for the sweep,
                // whose first frames would carry the readback.
                if !view.sweep {
                    let label = crate::util::config::AppConfig::get().bench_label().replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "_");
                    let dir = crate::sim_bridge::simthread::repo_dir("out").join("bench").join("shots");
                    let _ = std::fs::create_dir_all(&dir);
                    commands
                        .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
                        .observe(bevy::render::view::screenshot::save_to_disk(dir.join(format!("{label}-{}.png", view.name))));
                }
                state.frame_ms.clear();
                state.passes.clear();
                state.sweep.clear();
                state.tiles = (0, 0.0);
                state.sim_myr_start = f64::from_bits(SIM_MYR_BITS.load(Ordering::Relaxed));
                state.patch_seen = patch_shown;
            }
        }
        Phase::Measure(t) if t < SKIP_S => {
            // The first frames carry the screenshot's readback.
            state.phase = Phase::Measure(t + dt);
        }
        Phase::Measure(t) => {
            state.frame_ms.push(dt * 1000.0);
            let (mut opaque, mut transparent, mut gpu) = (0.0, 0.0, 0.0);
            for d in diagnostics.iter() {
                let path = d.path().as_str();
                if !path.starts_with("render/") || !(path.ends_with("/elapsed_gpu") || path.ends_with("/elapsed_cpu")) {
                    continue;
                }
                if let Some(v) = d.value() {
                    state.passes.entry(path.to_string()).or_default().push(v);
                    if path.ends_with("/elapsed_gpu") {
                        gpu += v;
                        if path.contains("main_opaque_pass_3d") {
                            opaque = v;
                        } else if path.contains("main_transparent_pass_3d") {
                            transparent = v;
                        }
                    }
                }
            }
            let tiles = TILES.load(Ordering::Relaxed);
            let select_ms = TILE_SELECT_NS.load(Ordering::Relaxed) as f32 * 1e-6;
            state.tiles.0 += tiles as u64;
            state.tiles.1 += select_ms;
            state.patch_seen &= patch_shown;
            if view.sweep {
                let capture = state.captured;
                state.sweep.push(SweepFrame {
                    t: t - SKIP_S,
                    leg,
                    altitude: altitude as f32,
                    frame_ms: dt * 1000.0,
                    opaque_ms: opaque,
                    transparent_ms: transparent,
                    gpu_ms: gpu,
                    tris: triangles(&drawn),
                    patch: patch_shown,
                    tiles,
                    capture,
                });
            }
            let t = t + dt;
            let length = if view.sweep { 2.0 * SWEEP_LEG_S + SWEEP_HOLD_S } else { MEASURE_S };
            if t < length + SKIP_S {
                state.phase = Phase::Measure(t);
                return;
            }
            if view.sweep {
                state.phase = Phase::Drain(0.0);
                return;
            }
            finish(&mut state, view, &drawn, window.single().ok(), adapter.as_deref(), "");
            if crate::util::config::AppConfig::get().bench_visible {
                *super::visible::VIEW.lock().expect("lock") = view.name.to_string();
                super::visible::REQUEST.store(true, Ordering::Relaxed);
                state.phase = Phase::Report;
                return;
            }
            next(&mut state, &sites, &mut orbit);
        }
        Phase::Report => {
            if !super::visible::REQUEST.load(Ordering::Relaxed) {
                next(&mut state, &sites, &mut orbit);
            }
        }
        Phase::Drain(t) => {
            let t = t + dt;
            if t < SWEEP_DRAIN_S {
                state.phase = Phase::Drain(t);
                return;
            }
            frame_diff::set_capture(false);
            let summary = write_sweep(&state, view, &globe);
            finish(&mut state, view, &drawn, window.single().ok(), adapter.as_deref(), &summary);
            next(&mut state, &sites, &mut orbit);
        }
    }
}

/// Write the view's line, then move on.
#[allow(clippy::too_many_arguments)]
fn finish(
    state: &mut State,
    view: &View,
    drawn: &Drawn,
    window: Option<&Window>,
    adapter: Option<&bevy::render::renderer::RenderAdapterInfo>,
    extra: &str,
) {
    let tris = triangles(drawn);
    let near_half_km = 0.0f32;
    let (patch_n, patch_km) = crate::render::patchview::on_screen().map_or((0, 0.0), |p| (p.n, p.n as f64 * p.dx * 1e-3));
    let frames = state.frame_ms.len().max(1);
    let lod = format!(
        "\"lod\":{{\"globe_tris\":{},\"near_tris\":{},\"near_half_km\":{near_half_km:.1},\"overlay_tris\":{},\"patch_n\":{patch_n},\"patch_km\":{patch_km:.1},\"tiles\":{},\"tile_select_ms\":{:.3}}}",
        tris[3],
        tris[0],
        tris[1],
        state.tiles.0 / frames as u64,
        state.tiles.1 / frames as f32,
    );
    let extra = if extra.is_empty() { lod } else { format!("{lod},{extra}") };
    write_line(state, view, &tris, window, adapter, &extra);
}

fn next(state: &mut State, sites: &[(f32, f32); super::views::SITES], orbit: &mut Orbit) {
    state.view += 1;
    if state.view >= state.views.len() {
        eprintln!("bench: done, results in out/bench.jsonl");
        std::process::exit(0);
    }
    state.phase = Phase::Settle(0.0);
    let view = state.views[state.view];
    enter(view, sites, orbit, state);
}

/// Move the camera to a view's site (changing site drops any focus patch:
/// the trigger follows the camera).
fn enter(view: &View, sites: &[(f32, f32); super::views::SITES], orbit: &mut Orbit, state: &mut State) {
    let (pitch, yaw) = sites[site_index(view.site)];
    orbit.pitch = pitch as f64;
    orbit.yaw = yaw as f64;
    orbit.altitude = view.altitude;
    orbit.target_altitude = view.altitude;
    // The sweep's image change starts with its settle, so the readbacks
    // and the frames are counted from the same frame.
    frame_diff::set_capture(view.sweep);
    state.captured = 0;
    eprintln!("bench: {}", view.name);
}

/// Running median of `v` over ±`TREND_FRAMES`.
fn trend(v: &[f32]) -> Vec<f32> {
    (0..v.len())
        .map(|i| {
            let mut w: Vec<f32> = v[i.saturating_sub(TREND_FRAMES)..(i + TREND_FRAMES + 1).min(v.len())].to_vec();
            w.sort_by(f32::total_cmp);
            w[w.len() / 2]
        })
        .collect()
}

/// Write the sweep's frames to out/bench-sweep.jsonl and return its
/// summary fields for the view's line in out/bench.jsonl.
fn write_sweep(state: &State, view: &View, globe: &crate::render::globe::Globe) -> String {
    let changes = frame_diff::results();
    // Readback k belongs to the k-th frame counted since capture started
    // (`frame_diff::capture` runs after this system, so the frame that
    // turns it on is frame 0).
    let change = |f: &SweepFrame| changes.get(f.capture).copied();
    let blocks: Vec<f32> = state.sweep.iter().map(|f| change(f).map_or(0.0, |c| c.block_max)).collect();
    let times: Vec<f32> = state.sweep.iter().map(|f| f.frame_ms).collect();
    let (block_trend, time_trend) = (trend(&blocks), trend(&times));
    let km = |a: f32| a * globe.radius_m * 1e-3;
    let mut lines = String::new();
    let (mut pops, mut hitches) = (Vec::new(), Vec::new());
    let mut biggest: Option<(f32, f32)> = None;
    for (i, f) in state.sweep.iter().enumerate() {
        let c = change(f);
        let pop = c.is_some() && blocks[i] > POP_RATIO * block_trend[i] && blocks[i] > POP_FLOOR;
        let hitch = times[i] > HITCH_RATIO * time_trend[i] && times[i] > HITCH_FLOOR_MS;
        if pop {
            pops.push(km(f.altitude));
        }
        if hitch {
            hitches.push(km(f.altitude));
        }
        if c.is_some() && biggest.is_none_or(|(b, _)| blocks[i] > b) {
            biggest = Some((blocks[i], km(f.altitude)));
        }
        let (mean, block) = c.map_or(("null".to_string(), "null".to_string()), |c| (format!("{:.5}", c.mean), format!("{:.5}", c.block_max)));
        lines.push_str(&format!(
            "{{\"run\":\"{}\",\"view\":\"{}\",\"frame\":{i},\"t\":{:.3},\"leg\":\"{}\",\"altitude\":{:.6},\"altitude_km\":{:.2},\"frame_ms\":{:.3},\"opaque_ms\":{:.3},\"transparent_ms\":{:.3},\"gpu_ms\":{:.3},\
             \"tris\":{{\"near\":{},\"overlay\":{},\"patch_mesh\":{},\"globe\":{},\"other\":{}}},\"tiles\":{},\"patch\":{},\"diff\":{mean},\"diff_block_max\":{block},\"pop\":{pop},\"hitch\":{hitch}}}\n",
            state.run_id,
            view.name,
            f.t,
            f.leg,
            f.altitude,
            km(f.altitude),
            f.frame_ms,
            f.opaque_ms,
            f.transparent_ms,
            f.gpu_ms,
            f.tris[0],
            f.tris[1],
            f.tris[2],
            f.tris[3],
            f.tris[4],
            f.tiles,
            f.patch,
        ));
    }
    let path = crate::sim_bridge::simthread::repo_dir("out").join("bench-sweep.jsonl");
    let _ = std::fs::create_dir_all(path.parent().expect("has parent"));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(lines.as_bytes());
    }
    let mut means: Vec<f32> = state.sweep.iter().filter_map(|f| change(f).map(|c| c.mean)).collect();
    means.sort_by(f32::total_cmp);
    let list = |v: &[f32]| v.iter().take(40).map(|k| format!("{k:.1}")).collect::<Vec<_>>().join(",");
    let (big, big_km) = biggest.unwrap_or((0.0, 0.0));
    eprintln!(
        "bench: sweep {} frames, {} image changes, {} pops, {} hitches; biggest block change {big:.4} at {big_km:.0} km",
        state.sweep.len(),
        changes.len(),
        pops.len(),
        hitches.len()
    );
    format!(
        "\"sweep\":{{\"leg_s\":{SWEEP_LEG_S},\"hold_s\":{SWEEP_HOLD_S},\"top\":{},\"bottom\":{MIN_ALTITUDE},\"scale\":{},\"block\":{},\"captured\":{},\"changes\":{},\
         \"diff_p50\":{:.5},\"diff_p99\":{:.5},\"block_max\":{big:.5},\"block_max_km\":{big_km:.1},\"pops\":{},\"pop_km\":[{}],\"hitches\":{},\"hitch_km\":[{}]}}",
        view.altitude,
        frame_diff::SCALE,
        frame_diff::BLOCK,
        state.captured + 1,
        changes.len(),
        percentile(&means, 0.5),
        percentile(&means, 0.99),
        pops.len(),
        list(&pops),
        hitches.len(),
        list(&hitches),
    )
}

/// Triangles drawn this frame, by part: `[near field (retired), patch overlay
/// (retired), unused (legacy patch mesh), globe/tiles, everything else]`
/// (visible meshes only, indices / 3).
fn triangles(drawn: &Drawn) -> [usize; 5] {
    let mut t = [0usize; 5];
    let Ok(counts) = MESH_TRIANGLES.lock() else { return t };
    let Some(counts) = counts.as_ref() else { return t };
    for (m, vis, globe, tile) in drawn {
        if !vis.get() {
            continue;
        }
        let n = counts.get(&m.0.id()).copied().unwrap_or(0) as usize;
        t[if globe || tile { 3 } else { 4 }] += n;
    }
    t
}

fn write_line(
    state: &State,
    view: &View,
    tris: &[usize; 5],
    window: Option<&Window>,
    adapter: Option<&bevy::render::renderer::RenderAdapterInfo>,
    extra: &str,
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
    // `other` stays everything but the near field and the patch meshes, as
    // before `globe` was split out; `rest` is other minus the globe.
    let aa = crate::render::antialiasing::AntialiasingSetting::from_config().label();
    let line = format!(
        "{{\"bench\":\"{}\",\"run\":\"{}\",\"view\":\"{}\",\"ablate\":\"{:?}\",\"aa\":\"{aa}\",\"window\":\"{size}\",\"adapter\":\"{gpu}\",\"profile\":\"{}\",\"frames\":{},\"sim_myr\":[{:.4},{:.4}],\
         \"frame_ms_mean\":{mean:.3},\"frame_ms_p50\":{:.3},\"frame_ms_p99\":{:.3},\"patch\":{},\
         \"tris\":{{\"near\":{},\"overlay\":{},\"patch_mesh\":{},\"other\":{},\"globe\":{},\"rest\":{},\"total\":{}}},{extra},\"passes_ms\":{{{}}}}}",
        crate::util::config::AppConfig::get().bench_label().replace('"', "'"),
        state.run_id,
        view.name,
        view.ablate,
        if cfg!(debug_assertions) { "debug" } else if cfg!(feature = "dev") { "fast" } else { "release" },
        sorted.len(),
        state.sim_myr_start,
        f64::from_bits(SIM_MYR_BITS.load(Ordering::Relaxed)),
        percentile(&sorted, 0.5),
        percentile(&sorted, 0.99),
        state.patch_seen,
        tris[0],
        tris[1],
        tris[2],
        tris[3] + tris[4],
        tris[3],
        tris[4],
        tris.iter().sum::<usize>(),
        passes.join(","),
    );
    let path = crate::sim_bridge::simthread::repo_dir("out").join("bench.jsonl");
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
