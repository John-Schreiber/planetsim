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

use crate::input::camera::{DayNight, MIN_ALTITUDE, Orbit};
use crate::render::flow::FlowMode;

mod frame_diff;

/// Whether the bench runs (`PLANETSIM_BENCH` set to anything).
pub(crate) fn active() -> bool {
    crate::util::config::AppConfig::get().is_bench()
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
    let wanted = crate::util::config::AppConfig::get().bench_views.as_deref();
    VIEWS.iter().filter(|v| wanted.is_none_or(|w| w.iter().any(|n| n == v.name))).collect()
}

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
    /// A cut in the ground shader, to price one part of it.
    ablate: Ablate,
    /// Radians added to the automatic horizon tilt (`Orbit::look_pitch`):
    /// the limb view looks up to the horizon.
    look_up: f32,
    /// A zoom sweep (`SWEEP_*`) from `altitude` to the lowest camera and
    /// back, every frame logged, instead of a still view.
    sweep: bool,
}

/// A still view over the rugged site at 38 km: what the views below differ
/// from (`..STILL`).
const STILL: View = View {
    name: "",
    site: Site::Rugged,
    altitude: 0.006,
    pan: 0.0,
    hide: Hide::Nothing,
    settle: 4.0,
    sun: None,
    flow: FlowMode::Off,
    ablate: Ablate::Nothing,
    look_up: 0.0,
    sweep: false,
};

/// Cuts in the ground shader (`globe.wgsl`, shared by the globe, the near
/// field and the patch overlay), for pricing its parts. The bench
/// re-registers the shader with these switches when a view asks for a
/// different one (`ablate_shaders`); normal runs build it with `Nothing`,
/// where the guarded branches fold away.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Ablate {
    #[default]
    Nothing,
    /// The ground at its vertex colour, unlit: vertex and raster cost only.
    Flat,
    /// The bump noise (`fbm_recipe`) off.
    NoBump,
}

impl Ablate {
    pub(crate) const ALL: [Ablate; 3] = [Ablate::Nothing, Ablate::Flat, Ablate::NoBump];

    /// The switches as WGSL constants, prepended to globe.wgsl
    /// (`effects::globe_wgsl`): the one definition the shader reads.
    pub(crate) fn wgsl_consts(self) -> String {
        format!("const BENCH_FLAT: bool = {};
const BENCH_NO_BUMP: bool = {};
", self == Ablate::Flat, self == Ablate::NoBump)
    }

    fn index(self) -> u8 {
        Ablate::ALL.iter().position(|&a| a == self).unwrap_or(0) as u8
    }
}

/// The ablation the current view wants (`Ablate::index`).
static ABLATE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Re-register the ground shader when the wanted ablation changes. The
/// pipelines using it recompile, which the view's settle covers.
fn ablate_shaders(mut shaders: ResMut<Assets<bevy::shader::Shader>>, mut shown: Local<Ablate>) {
    let want = Ablate::ALL[ABLATE.load(std::sync::atomic::Ordering::Relaxed) as usize % Ablate::ALL.len()];
    if want != *shown {
        let _ = shaders.insert(&crate::render::effects::GLOBE_SHADER, crate::render::effects::globe_shader(want));
        eprintln!("bench: ground shader rebuilt with {want:?}");
        *shown = want;
    }
}

/// Tiles drawn and the CPU time to select them, as the tile code records
/// them each frame (phase 1 of docs/lod-optimization.md; zero until then).
static TILES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static TILE_SELECT_NS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// For the LoD tiles: record this frame's tile count and selection time,
/// for the bench's `lod` fields.
#[allow(dead_code, reason = "the LoD tiles (phase 1) call this; nothing draws tiles yet")]
pub(crate) fn record_tiles(count: u32, select: std::time::Duration) {
    TILES.store(count, std::sync::atomic::Ordering::Relaxed);
    TILE_SELECT_NS.store(select.as_nanos().min(u32::MAX as u128) as u32, std::sync::atomic::Ordering::Relaxed);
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
fn sweep_altitude(t: f32, top: f32) -> (f32, &'static str) {
    let (hi, lo) = (top.ln(), MIN_ALTITUDE.ln());
    if t < SWEEP_LEG_S {
        ((hi + (lo - hi) * t / SWEEP_LEG_S).exp(), "down")
    } else if t < SWEEP_LEG_S + SWEEP_HOLD_S {
        (MIN_ALTITUDE, "hold")
    } else {
        let u = ((t - SWEEP_LEG_S - SWEEP_HOLD_S) / SWEEP_LEG_S).min(1.0);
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

/// Below this altitude the focus patch triggers (`patchview::FOCUS_ALTITUDE`).
const PATCH_ALTITUDE: f32 = 0.015;

// ANCHOR: views
const VIEWS: &[View] = &[
    View { name: "globe", site: Site::Home, altitude: crate::input::camera::HOME_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "orbit-150km", site: Site::Rugged, altitude: 0.024, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off, ..STILL },
    // Globe and near field without a focus patch, just above the patch's
    // trigger (0.015). A patch, once made, stays up to twice that height
    // (patchview.rs), so this view comes before any low one.
    View { name: "land-100km", altitude: 0.016, ..STILL },
    View { name: "land-38km", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "land-38km-no-overlay", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Overlay, settle: 1.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "land-38km-no-near", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::NearField, settle: 1.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "land-lowest", site: Site::Rugged, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "land-lowest-no-overlay", site: Site::Rugged, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Overlay, settle: 1.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "land-38km-pan", site: Site::Rugged, altitude: 0.006, pan: 0.01, hide: Hide::Nothing, settle: 2.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "sea-38km", site: Site::Sea, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "sea-lowest", site: Site::Sea, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off, ..STILL },
    // Day and night on, the sun held (docs/light-weather-water.md): noon
    // prices the real-sky path against the lit-mode views above; the rest
    // are for looks at sunset.
    View { name: "day-globe", site: Site::Home, altitude: crate::input::camera::HOME_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((6.0, 60.0)), flow: FlowMode::Off, ..STILL },
    View { name: "noon-land-38km", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((60.0, 150.0)), flow: FlowMode::Off, ..STILL },
    View { name: "dusk-land-38km", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((4.0, 30.0)), flow: FlowMode::Off, ..STILL },
    View { name: "dusk-land-lowest", site: Site::Rugged, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((2.0, 150.0)), flow: FlowMode::Off, ..STILL },
    View { name: "afterglow-land-lowest", site: Site::Rugged, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((-1.0, 150.0)), flow: FlowMode::Off, ..STILL },
    View { name: "noon-sea-lowest", site: Site::Sea, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((50.0, 180.0)), flow: FlowMode::Off, ..STILL },
    View { name: "dusk-sea-lowest", site: Site::Sea, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((3.0, 0.0)), flow: FlowMode::Off, ..STILL },
    // Stand-ins (DESIGN item 30): forest canopy (the crown tile), and wind
    // and current streaks, priced against the same views without them.
    View { name: "wind-globe", site: Site::Home, altitude: crate::input::camera::HOME_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Wind, ..STILL },
    View { name: "wind-land-38km", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Wind, ..STILL },
    View { name: "forest-38km", site: Site::Green, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "forest-lowest", site: Site::Green, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "currents-sea-38km", site: Site::Sea, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Currents, ..STILL },
    // LoD bench (docs/lod-optimization.md §3): the limb at a grazing angle
    // (DESIGN 24); land-100km is after orbit-150km, above.
    View { name: "limb", altitude: 0.3, look_up: 0.45, ..STILL },
    // From the globe to the lowest camera and back (`SWEEP_*`), logging every
    // frame to out/bench-sweep.jsonl.
    View { name: "zoom-sweep", altitude: crate::input::camera::HOME_ALTITUDE, sweep: true, settle: 6.0, ..STILL },
    // Ablations (`Ablate`): the ground shader cut to flat colour, and the bump
    // noise off. Last and grouped, since each change of ablation recompiles
    // the ground shader (a longer settle covers it).
    View { name: "globe-flat", site: Site::Home, altitude: crate::input::camera::HOME_ALTITUDE, ablate: Ablate::Flat, settle: 6.0, ..STILL },
    View { name: "land-38km-flat", ablate: Ablate::Flat, ..STILL },
    View { name: "land-lowest-flat", altitude: MIN_ALTITUDE, ablate: Ablate::Flat, ..STILL },
    View { name: "land-38km-no-bump", ablate: Ablate::NoBump, settle: 6.0, ..STILL },
    View { name: "land-lowest-no-bump", altitude: MIN_ALTITUDE, ablate: Ablate::NoBump, ..STILL },
];
// ANCHOR_END: views

#[derive(Default)]
enum Phase {
    /// Waiting for the first world frame (sites need the elevations).
    #[default]
    Start,
    Settle(f32),
    Measure(f32),
    /// After a sweep, waiting for its last image readbacks.
    Drain(f32),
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
    /// This run's id in the output (`<label>@<unix seconds>`).
    run_id: String,
    /// Tiles summed over the measured frames, and selection ms summed.
    tiles: (u64, f32),
    /// The sweep's frames, and frames counted since its capture started.
    sweep: Vec<SweepFrame>,
    captured: usize,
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
fn find_sites(globe: &crate::render::globe::Globe) -> Option<[(f32, f32); 4]> {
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
    Some([(crate::input::camera::HOME_PITCH, 0.0), aim(dir(high)), aim(dir(far)), aim(dir(lush))])
}

fn percentile(sorted: &[f32], p: f32) -> f32 {
    if sorted.is_empty() {
        return f32::NAN;
    }
    let k = ((sorted.len() - 1) as f32 * p).round() as usize;
    sorted[k.min(sorted.len() - 1)]
}

/// The meshes drawn, with their part: near field, patch overlay,
/// globe (everything else is "other").
type Drawn<'w, 's> = Query<
    'w,
    's,
    (
        &'static Mesh3d,
        &'static ViewVisibility,
        Has<crate::render::nearfield::NearMesh>,
        Has<crate::render::patchview::OverlayMesh>,
        Has<MeshMaterial3d<crate::render::effects::GlobeMaterial>>,
    ),
>;

#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    mut commands: Commands,
    time: Res<Time>,
    globe: Res<crate::render::globe::Globe>,
    diagnostics: Res<DiagnosticsStore>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    adapter: Option<Res<bevy::render::renderer::RenderAdapterInfo>>,
    mut orbit: ResMut<Orbit>,
    mut day: ResMut<DayNight>,
    mut ui_state: ResMut<crate::ui::UiState>,
    camera: Query<&Transform, With<Camera3d>>,
    mut flow: ResMut<crate::render::flow::FlowField>,
    drawn: Drawn,
    globe_materials: Res<Assets<crate::render::effects::GlobeMaterial>>,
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
    // Hold the camera on the view (a pan turns it steadily; the sweep sets
    // the altitude from its clock, so a slow frame moves it further).
    let (altitude, leg) = match state.phase {
        Phase::Measure(t) if view.sweep => sweep_altitude((t - SKIP_S).max(0.0), view.altitude),
        _ => (view.altitude, ""),
    };
    orbit.spin = false;
    orbit.flying = None;
    orbit.target_altitude = altitude;
    orbit.altitude = altitude;
    orbit.look_pitch = view.look_up;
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
    ABLATE.store(view.ablate.index(), std::sync::atomic::Ordering::Relaxed);
    let patch_shown = crate::render::patchview::on_screen().is_some();
    if view.sweep {
        state.captured += 1;
    }

    match state.phase {
        Phase::Start => {}
        Phase::Settle(t) => {
            let t = t + dt;
            let wants_patch = view.altitude < PATCH_ALTITUDE && view.pan == 0.0;
            let ready = t >= view.settle && (!wants_patch || patch_shown || t >= PATCH_WAIT_S);
            state.phase = if ready { Phase::Measure(0.0) } else { Phase::Settle(t) };
            if ready {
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
            let tiles = TILES.load(std::sync::atomic::Ordering::Relaxed);
            let select_ms = TILE_SELECT_NS.load(std::sync::atomic::Ordering::Relaxed) as f32 * 1e-6;
            state.tiles.0 += tiles as u64;
            state.tiles.1 += select_ms;
            state.patch_seen &= patch_shown;
            if view.sweep {
                let capture = state.captured;
                state.sweep.push(SweepFrame {
                    t: t - SKIP_S,
                    leg,
                    altitude,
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
            finish(&mut state, view, &drawn, &globe_materials, &globe, window.single().ok(), adapter.as_deref(), "");
            next(&mut state, &sites, &mut orbit);
        }
        Phase::Drain(t) => {
            let t = t + dt;
            if t < SWEEP_DRAIN_S {
                state.phase = Phase::Drain(t);
                return;
            }
            frame_diff::set_capture(false);
            let summary = write_sweep(&state, view, &globe);
            finish(&mut state, view, &drawn, &globe_materials, &globe, window.single().ok(), adapter.as_deref(), &summary);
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
    globe_materials: &Assets<crate::render::effects::GlobeMaterial>,
    globe: &crate::render::globe::Globe,
    window: Option<&Window>,
    adapter: Option<&bevy::render::renderer::RenderAdapterInfo>,
    extra: &str,
) {
    let tris = triangles(drawn);
    // The near field's square: half its width on the ground, km.
    let near_half_km = globe_materials
        .iter()
        .map(|(_, m)| if m.data.near.w > 0.0 { m.data.near_box.z.atan() * globe.radius_m * 1e-3 } else { 0.0 })
        .fold(0.0f32, f32::max);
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

fn next(state: &mut State, sites: &[(f32, f32); 4], orbit: &mut Orbit) {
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
fn enter(view: &View, sites: &[(f32, f32); 4], orbit: &mut Orbit, state: &mut State) {
    let (pitch, yaw) = sites[site_index(view.site)];
    orbit.pitch = pitch;
    orbit.yaw = yaw;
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

/// Triangles drawn this frame, by part: `[near field, patch overlay,
/// unused (legacy patch mesh), globe, everything else]` (visible meshes only, indices / 3).
fn triangles(drawn: &Drawn) -> [usize; 5] {
    let mut t = [0usize; 5];
    let Ok(counts) = MESH_TRIANGLES.lock() else { return t };
    let Some(counts) = counts.as_ref() else { return t };
    for (m, vis, near, overlay, globe) in drawn {
        if !vis.get() {
            continue;
        }
        let n = counts.get(&m.0.id()).copied().unwrap_or(0) as usize;
        t[if near {
            0
        } else if overlay {
            1
        } else if globe {
            3
        } else {
            4
        }] += n;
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
    let line = format!(
        "{{\"bench\":\"{}\",\"run\":\"{}\",\"view\":\"{}\",\"ablate\":\"{:?}\",\"window\":\"{size}\",\"adapter\":\"{gpu}\",\"profile\":\"{}\",\"frames\":{},\
         \"frame_ms_mean\":{mean:.3},\"frame_ms_p50\":{:.3},\"frame_ms_p99\":{:.3},\"patch\":{},\
         \"tris\":{{\"near\":{},\"overlay\":{},\"patch_mesh\":{},\"other\":{},\"globe\":{},\"rest\":{},\"total\":{}}},{extra},\"passes_ms\":{{{}}}}}",
        crate::util::config::AppConfig::get().bench_label().replace('"', "'"),
        state.run_id,
        view.name,
        view.ablate,
        if cfg!(debug_assertions) { "debug" } else if cfg!(feature = "dev") { "fast" } else { "release" },
        sorted.len(),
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
