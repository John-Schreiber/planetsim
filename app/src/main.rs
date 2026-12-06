//! planetsim: live globe.
//!
//! The simulation runs on its own thread and publishes frames (elevation and
//! per-cell colours for the current layer) about ten times a second. The globe
//! is one mesh built from the simulation's own triangles; each frame updates
//! its vertex positions and colours.
//!
//!   cargo run --release -p app -- \[level\] \[seed\]
//!
//! Controls: every key is bound in `assets/controls.toml` (`keys.rs`),
//! which the help bar (H) shows. The mouse: left drag orbits (and looks
//! around near the ground), middle drag looks around, the wheel zooms, a
//! click without a drag inspects the place, right-click uses the tool
//! (`interact.rs`). Nothing that discards the world is a single key
//! (`scenarios.rs`).

use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use sim::render::Layer;

mod bench;
mod camera;
mod effects;
mod fauna;
mod flow;
mod fan;
mod globe;
mod guide;
mod hud;
mod mapview;
mod inspect;
mod lore;
mod interact;
mod keys;
mod knobpanel;
mod menus;
mod nearfield;
mod noisetex;
mod patchtex;
mod parity;
mod patchview;
mod pick;
mod rivers;
mod scenarios;
mod search;
mod shore;
mod simthread;
mod smooth;
mod status;
mod telemetry;
mod theme;
mod moon;
mod notices;
mod prep;
mod raster;
mod refine;
mod sky;
mod skylut;
mod tree;
mod ui;
mod windows;
use camera::{DayNight, HOME_ALTITUDE, HOME_PITCH, Orbit, advance_day, orbit_camera};
use effects::{AtmosphereMaterial, GlobeMaterial};
use flow::{FlowField, FlowMode};
use globe::{Globe, PrepLinkRes, apply_frame, reshape_globe};
use simthread::{Command, KnobOp, Link, Start, run_sim};

/// Vertical exaggeration of relief on the globe (adjustable with - and =).
#[derive(Resource)]
pub(crate) struct Exaggeration(pub(crate) f32);

#[derive(Component)]
pub(crate) struct Sun;

/// Simulation coordinates have z as the polar axis; Bevy has y up.
pub(crate) fn to_bevy(p: [f64; 3]) -> Vec3 {
    Vec3::new(p[0] as f32, p[2] as f32, -p[1] as f32)
}

const USAGE: &str = "planetsim: a live planet you can poke.

Usage: app [LEVEL] [SEED]   the default generated scenario at this level and seed
       app --scenario DIR      build a scenario folder (e.g. scenarios/test)
       app --load FILE         continue a .psnap save (e.g. saves/quick.psnap)

  LEVEL  mesh subdivision level (default 6, about 41k cells). Each step
         quadruples the cell count and roughly quadruples the cost.
  SEED   world seed (default 1). Same level and seed give the same planet,
         on any platform.

In the window, the help bar lists the keys (app/assets/controls.toml, where
they are bound). Scenarios, saves, Restart and New seed are in the scenario
menu; nothing that discards the world is a single key.

Environment:
  PLANETSIM_NOVSYNC=1   render without vsync (profiling)
  PLANETSIM_FPS=N       cap the frame rate at N (default: none; vsync paces
                        frames to the screen's own refresh)
  PLANETSIM_UNFOCUSED_FPS=N  frame rate while the window is in the background
                        (default 30); `full` keeps full rate (benchmarks)
  PLANETSIM_MAP=1       start on the flat map (M toggles it)
  PLANETSIM_WINDOW=WxH  open the window at this size (e.g. 2560x1440)
  PLANETSIM_RUN=NAME    show NAME in the window title (test runs; dev builds
                        show their checkout's folder name without it)
  PLANETSIM_FULLSCREEN=1  start borderless fullscreen on the main screen (F11 toggles)
  PLANETSIM_MENU=NAME   open a window at start: scenarios, save or discard
  PLANETSIM_DEMO=1      try the player's tools at the screen centre, save
                        screenshots to out/demo-*.png, then quit";

/// Parse the command line into how the planet starts and the mesh level the
/// view is built for (a save or scenario carries its own level).
fn parse_args() -> (Start, u32) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fail = |msg: String| -> ! {
        eprintln!("{msg}

{USAGE}");
        std::process::exit(2)
    };
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help" | "/?" | "-?" | "help")) {
        println!("{USAGE}");
        std::process::exit(0);
    }
    let value = |flag: &str| -> Option<std::path::PathBuf> {
        let i = args.iter().position(|a| a == flag)?;
        Some(args.get(i + 1).map(std::path::PathBuf::from).unwrap_or_else(|| fail(format!("{flag} needs a path"))))
    };
    if let Some(dir) = value("--scenario") {
        let scenario = sim::scenario::Scenario::read(&dir).unwrap_or_else(|e| fail(format!("can't open scenario: {e}")));
        return (Start::Scenario(dir), scenario.manifest.level);
    }
    if let Some(file) = value("--load") {
        let info = sim::snapshot::peek(&file).unwrap_or_else(|e| fail(format!("can't load {}: {e}", file.display())));
        return (Start::Load(file), info.level);
    }
    if let Some(flag) = args.iter().find(|a| a.starts_with('-')) {
        fail(format!("unknown option {flag}"));
    }
    let number = |i: usize, name: &str, default: u32| -> u32 {
        args.get(i).map_or(default, |s| s.parse().unwrap_or_else(|_| fail(format!("{name} must be a whole number, got {s:?}"))))
    };
    let level = number(0, "LEVEL", 6);
    if !(1..=9).contains(&level) {
        fail(format!("LEVEL must be 1 to 9, got {level}"));
    }
    (Start::Generate(level, number(1, "SEED", 1)), level)
}

/// The window title: "planetsim", plus a run name so test windows can be told
/// apart. `PLANETSIM_RUN` names the run. Without it, a dev build (the fast
/// profile's `dev` feature) names the checkout it was built from, e.g. the
/// worktree folder `scenario-menu`. The play build stays plain.
fn window_title() -> String {
    let run = std::env::var("PLANETSIM_RUN").ok().filter(|s| !s.trim().is_empty());
    #[cfg(feature = "dev")]
    let run = run.or_else(|| {
        // CARGO_MANIFEST_DIR is <checkout>/app; the checkout's folder name is
        // the worktree (or "planetsim" for the main checkout).
        let checkout = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent()?.file_name()?.to_string_lossy().into_owned();
        Some(format!("{checkout} (dev)"))
    });
    match run {
        Some(r) => format!("planetsim — {}", r.trim()),
        None => "planetsim".into(),
    }
}

fn main() {
    let (start, level) = parse_args();

    // sim thread ─▶ prep thread ─▶ render thread, each hand-off a one-slot
    // mailbox; rendering never waits on either (see prep.rs).
    let (tx, rx) = mpsc::channel();
    let frame = Arc::new(Mutex::new(None));
    let out = frame.clone();
    thread::spawn(move || run_sim(start, rx, out));
    let (topology, refined) = globe::render_mesh_for(level);
    let prep_link = prep::spawn(topology.clone(), frame.clone());
    patchview::spawn_thread();

    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: window_title(),
                resolution: std::env::var("PLANETSIM_WINDOW")
                    .ok()
                    .and_then(|v| v.split_once('x').and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))))
                    .map_or_else(Default::default, |(w, h)| bevy::window::WindowResolution::new(w, h)),
                // PLANETSIM_NOVSYNC=1 renders as fast as possible (for profiling).
                present_mode: if std::env::var_os("PLANETSIM_NOVSYNC").is_some() {
                    bevy::window::PresentMode::AutoNoVsync
                } else {
                    bevy::window::PresentMode::AutoVsync
                },
                // PLANETSIM_FULLSCREEN=1 starts borderless on the main screen,
                // at that screen's own size (F11 toggles it).
                mode: if std::env::var_os("PLANETSIM_FULLSCREEN").is_some() {
                    bevy::window::WindowMode::BorderlessFullscreen(bevy::window::MonitorSelection::Primary)
                } else {
                    bevy::window::WindowMode::Windowed
                },
                ..default()
            }),
            ..default()
        }))
        .insert_resource(ClearColor(Color::srgb(0.02, 0.02, 0.04)))
        .insert_resource(Link { tx })
        .insert_resource(PrepLinkRes(prep_link))
        .insert_resource(RenderMesh(Some((topology, refined))))
        .insert_resource(Orbit {
            yaw: 0.0,
            pitch: HOME_PITCH,
            altitude: HOME_ALTITUDE,
            target_altitude: HOME_ALTITUDE,
            spin: true,
            flying: None,
            roll: 0.0,
            heading: 0.0,
            look_pitch: 0.0,
        })
        .insert_resource(Exaggeration(15.0))
        .insert_resource(DayNight::default())
        .init_resource::<mapview::MapView>()
        .init_resource::<fauna::Fauna>()
        .insert_resource(FrameCap::from_env())
        .insert_resource(winit_settings())
        .add_systems(Last, cap_frame_rate)
        .add_systems(Startup, (effects::register_shaders, noisetex::register, skylut::register, setup, ui::spawn_ui, moon::spawn_moon, notices::spawn_notices))
        .init_resource::<ui::Latest>()
        .init_resource::<skylut::SkyTableState>()
        .init_resource::<pick::CursorHit>()
        .init_resource::<interact::Interact>()
        .init_resource::<inspect::Inspecting>()
        .init_resource::<lore::TreeLayout>()
        .init_resource::<guide::Book>()
        .init_resource::<guide::PageTime>()
        .init_resource::<guide::RangeShown>()
        .init_resource::<guide::Thumbs>()
        .init_resource::<search::Search>()
        .add_systems(PreUpdate, search::search_keys.after(bevy::input::InputSystems))
        .add_systems(Update, (search::update_search, guide::update_stamp, guide::draw_range, guide::update_event_links))
        .add_plugins(windows::WindowsPlugin)
        .add_plugins(scenarios::ScenarioMenuPlugin)
        .add_plugins(theme::ThemePlugin)
        // GPU time per render pass (timestamp queries), for the bench only.
        .add_plugins(bench::DiagnosticsPlugin)
        .init_resource::<telemetry::Telemetry>()
        .add_plugins(MaterialPlugin::<AtmosphereMaterial>::default())
        .add_plugins(MaterialPlugin::<GlobeMaterial>::default())
        .add_plugins(MaterialPlugin::<patchview::PatchMaterial>::default())
        .add_plugins(MaterialPlugin::<nearfield::NearMaterial>::default())
        .add_plugins(MaterialPlugin::<patchview::OverlayMaterial>::default())
        .init_resource::<nearfield::NearField>()
        .add_plugins(sky::SkyPlugin)
        .insert_resource(FlowField::default())
        .add_plugins(menus::MenuBarPlugin)
        .add_plugins(status::StatusPlugin)
        .insert_resource(windows::layout().life_tab)
        .add_systems(Update, (ui::life_tabs, ui::forecast_view))
        .add_plugins(knobpanel::KnobPanelPlugin)
        .add_systems(Startup, (effects::spawn_atmosphere, fauna::spawn_glyphs, flow::spawn_streaks))
        .add_systems(Update, camera::camera_keys.before(orbit_camera))
        .add_systems(Startup, (interact::spawn_tool_panel, inspect::spawn_inspect_panel, hud::spawn_hud, guide::spawn_card, lore::spawn_track, lore::spawn_tree_tip).after(ui::spawn_ui))
        .add_systems(
            Update,
            (
                controls,
                toggle_fullscreen,
                advance_day,
                mapview::update_map,
                orbit_camera,
                pick::update_cursor,
                (interact::interact_controls, inspect::inspect_controls, interact::demo, bench::run).chain(),
                apply_frame,
                reshape_globe,
                effects::update_atmosphere,
                skylut::update.after(effects::update_atmosphere),
                effects::update_globe_material,
                (
                    interact::update_shader,
                    interact::draw_bolides,
                    interact::update_tool_panel,
                    guide::update_card,
                    guide::hover_links,
                    inspect::update_inspect_panel,
                    inspect::draw_marker,
                    rivers::draw_rivers,
                    hud::update_legend,
                    lore::update_track,
                    lore::expand_track,
                    lore::upload_tree,
                    lore::tree_hover,
                    hud::update_scale,
                    hud::update_altimeter,
                    patchview::focus_trigger,
                    patchview::update_mesh,
                    patchview::update_overlay,
                    patchview::update_hole,
                    nearfield::update_near,
                )
                    .chain(),
                moon::update_moon,
                flow::update_flow,
                fauna::update_fauna,
                ui::update_ui,
                notices::update_notices,
                telemetry::write_telemetry,
            )
                .chain(),
        )
        .run();
}


/// The simulation mesh and its render refinement, built in `main` (the prep
/// thread needs them too) and moved into `Globe` at startup.
#[derive(Resource)]
struct RenderMesh(Option<(sim::mesh::Mesh, Arc<refine::Refined>)>);

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<GlobeMaterial>>,
    mut buffers: ResMut<Assets<bevy::render::storage::ShaderBuffer>>,
    mut render_mesh: ResMut<RenderMesh>,
) {
    let (topology, refined) = render_mesh.0.take().expect("render mesh built in main");
    let handle = meshes.add(globe::static_mesh(&refined));
    // Per-cell keyframes, filled in by the smoother (see smooth.rs).
    let cells = buffers.add(bevy::render::storage::ShaderBuffer::new(
        vec![0u32; crate::prep::CELL_WORDS],
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    ));
    // The globe's mesh is swapped for a render-world-only one on every
    // upload, so its bounds can't be recomputed; it's never off screen anyway.
    use bevy::camera::visibility::NoFrustumCulling;

    commands.spawn((
        Mesh3d(handle.clone()),
        MeshMaterial3d(materials.add(GlobeMaterial::new(cells.clone(), 0.0))),
        Transform::default(),
        NoFrustumCulling,
    ));
    // Copies one map-width east and west, shown only on the flat map, so it
    // scrolls without an edge (see mapview.rs).
    for offset in [std::f32::consts::TAU, -std::f32::consts::TAU] {
        commands.spawn((
            Mesh3d(handle.clone()),
            MeshMaterial3d(materials.add(GlobeMaterial::new(cells.clone(), offset))),
            Transform::default(),
            NoFrustumCulling,
            Visibility::Hidden,
            mapview::MapCopy,
        ));
    }
    commands.insert_resource(Globe {
        mesh: handle,
        topology,
        radius_m: 6.371e6,
        elevation: Vec::new(),
        sea_level: 0.0,
        terrain_colors: Vec::new(),
        shown_exaggeration: 0.0,
        refined,
        cells,
        blend: globe::Blend::default(),
    });

    // 4× MSAA smooths geometry edges (the limb, relief, flow streaks).
    // HDR so the volcanic glow can exceed white and bloom softly.
    commands.spawn((
        Camera3d::default(),
        Msaa::Sample4,
        bevy::camera::Hdr,
        bevy::post_process::bloom::Bloom {
            intensity: 0.25,
            // Only light brighter than white blooms: lava, not the day side.
            prefilter: bevy::post_process::bloom::BloomPrefilter { threshold: 1.0, threshold_softness: 0.3 },
            ..bevy::post_process::bloom::Bloom::NATURAL
        },
        Transform::from_xyz(0.0, 0.0, 3.2).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Sun,
        DirectionalLight { illuminance: 9000.0, ..default() },
        Transform::from_xyz(1.0, 1.0, 1.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

}

/// F11: borderless fullscreen on the window's current screen, or back to
/// a window.
fn toggle_fullscreen(keys: Res<ButtonInput<KeyCode>>, mut window: Query<&mut Window, With<bevy::window::PrimaryWindow>>) {
    if !keys::just(keys::Action::Fullscreen, &keys) {
        return;
    }
    if let Ok(mut w) = window.single_mut() {
        w.mode = match w.mode {
            bevy::window::WindowMode::Windowed => bevy::window::WindowMode::BorderlessFullscreen(bevy::window::MonitorSelection::Current),
            _ => bevy::window::WindowMode::Windowed,
        };
    }
}

fn controls(
    keys: Res<ButtonInput<KeyCode>>,
    link: Res<Link>,
    mut orbit: ResMut<Orbit>,
    mut exaggeration: ResMut<Exaggeration>,
    mut flow: ResMut<FlowField>,
    mut day: ResMut<DayNight>,
    mut ui_state: ResMut<ui::UiState>,
    mut tree_clades: Local<bool>,
) {
    // D: day/night with a real sun, or light from over the shoulder.
    use keys::{Action as A, just};
    if just(A::DayNight, &keys) {
        day.on = !day.on;
    }
    // A pinned window stays shown on its key (windows::keeps_shown).
    let keep = |a: A, shown: bool| shown && windows::keeps_shown(a);
    if just(A::Help, &keys) && !keep(A::Help, ui_state.help) {
        ui_state.help = !ui_state.help;
    }
    // Quick save (Shift: a new named save). Opening, quick load and the
    // scenario menu are in scenarios.rs.
    if just(A::QuickSave, &keys) {
        let _ = link.tx.send(Command::Save(keys::shift(&keys)));
    }
    if just(A::KnobsPanel, &keys) && !keep(A::KnobsPanel, ui_state.knobs) {
        ui_state.knobs = !ui_state.knobs;
    }
    // Tab: tree of life off → lineage rows → clade bands → off (pinned:
    // rows ↔ clades, never off). Shift+Tab (and its ×) closes it.
    if just(A::Tree, &keys) {
        let (tree, clades) = match (ui_state.tree, *tree_clades) {
            (true, _) if keys::shift(&keys) => (false, false),
            (false, _) => (true, false),
            (true, false) => (true, true),
            (true, true) if keep(A::Tree, true) => (true, false),
            (true, true) => (false, false),
        };
        ui_state.tree = tree;
        *tree_clades = clades;
        let _ = link.tx.send(Command::ShowTree(tree));
        let _ = link.tx.send(Command::TreeClades(clades));
    }
    // F: flow particles off → wind → ocean currents.
    if just(A::Flow, &keys) {
        flow.mode = match flow.mode {
            FlowMode::Off => FlowMode::Wind,
            FlowMode::Wind => FlowMode::Currents,
            FlowMode::Currents => FlowMode::Off,
        };
    }
    let send = |c: Command| {
        let _ = link.tx.send(c);
    };
    let lower = keys::shift(&keys);
    if just(A::Pause, &keys) {
        send(Command::TogglePause);
    }
    if just(A::Faster, &keys) {
        send(Command::Speed(2.0));
    }
    if just(A::Slower, &keys) {
        send(Command::Speed(0.5));
    }
    if just(A::Spin, &keys) {
        orbit.spin = !orbit.spin;
    }
    // Home view: north up, level, whole globe (keeps the longitude you are over).
    if just(A::HomeView, &keys) {
        orbit.flying = Some(orbit.home());
    }
    if just(A::ReliefUp, &keys) {
        exaggeration.0 = (exaggeration.0 * 1.5).min(200.0);
    }
    if just(A::ReliefDown, &keys) {
        exaggeration.0 = (exaggeration.0 / 1.5).max(1.0);
    }
    // Tools and the brush: see interact.rs; moving the camera: camera.rs.
    for (action, layer) in [
        (A::LayerTerrain, Layer::Terrain),
        (A::LayerPrecipitation, Layer::Precipitation),
        (A::LayerTemperature, Layer::Temperature),
        (A::LayerPlates, Layer::Plates),
        (A::LayerFertility, Layer::Fertility),
        (A::LayerLife, Layer::Life),
        (A::LayerCoast, Layer::Coast),
    ] {
        if just(action, &keys) {
            send(Command::Layer(layer));
        }
    }
    // Knob nudges: the knob and step are in the key table.
    for k in keys::knob_nudges() {
        if just(k.action, &keys) {
            let op = match k.nudge {
                keys::Nudge::Times(f) => KnobOp::Scale(if lower { 1.0 / f } else { f }),
                keys::Nudge::Plus(d) => KnobOp::Add(if lower { -d } else { d }),
            };
            send(Command::Knob(k.knob, op));
        }
    }
}


/// How often to redraw. Focused: every frame, paced by vsync to the screen's
/// own refresh (nothing hard-coded). In the background (unfocused or
/// minimized): `PLANETSIM_UNFOCUSED_FPS` frames per second (default 30,
/// smooth enough to watch on a second screen, and it frees GPU and CPU for
/// builds), or `full` to keep the full rate, which benchmarks set so a run
/// doesn't change speed when another window takes focus.
fn winit_settings() -> bevy::winit::WinitSettings {
    use bevy::winit::{UpdateMode, WinitSettings};
    let v = std::env::var("PLANETSIM_UNFOCUSED_FPS").unwrap_or_default();
    // A frame bench always runs at full rate.
    let unfocused = match v.trim() {
        _ if bench::active() => UpdateMode::Continuous,
        "full" | "0" => UpdateMode::Continuous,
        s => {
            let fps = s.parse::<f64>().ok().filter(|f| *f > 0.0).unwrap_or(30.0);
            UpdateMode::reactive_low_power(Duration::from_secs_f64(1.0 / fps))
        }
    };
    WinitSettings { focused_mode: UpdateMode::Continuous, unfocused_mode: unfocused }
}

/// Optional render frame-rate cap: `PLANETSIM_FPS` frames per second. Off by
/// default: vsync already paces frames, and a second 60 Hz clock on top of it
/// can beat against the screen's (a frame now and then shown twice).
#[derive(Resource)]
struct FrameCap {
    interval: Option<Duration>,
    next: Instant,
}

impl FrameCap {
    fn from_env() -> Self {
        let fps = std::env::var("PLANETSIM_FPS").ok().and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0);
        let interval = (fps > 0.0).then(|| Duration::from_secs_f64(1.0 / fps));
        FrameCap { interval, next: Instant::now() }
    }
}

/// End each frame no sooner than one interval after the last.
fn cap_frame_rate(mut cap: ResMut<FrameCap>) {
    let Some(interval) = cap.interval else { return };
    let now = Instant::now();
    if cap.next > now {
        thread::sleep(cap.next - now);
    }
    // Keep a steady cadence, but don't sprint to make up a long stall.
    cap.next += interval;
    let now = Instant::now();
    if cap.next + interval < now {
        cap.next = now + interval;
    }
}
