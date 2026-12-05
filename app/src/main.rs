//! planetsim: live globe.
//!
//! The simulation runs on its own thread and publishes frames (elevation and
//! per-cell colours for the current layer) about ten times a second. The globe
//! is one mesh built from the simulation's own triangles; each frame updates
//! its vertex positions and colours.
//!
//!   cargo run --release -p app -- \[level\] \[seed\]
//!
//! Controls
//!   drag: rotate · scroll: zoom · Z/Home: reset view · O: auto-rotate · D: day/night · H: help · Tab: tree of life
//!   space: pause · [ ]: halve / double game speed (the pace follows life:
//!   fast while the planet is barren, slowing as life spreads; past ×64 = max)
//!   1 terrain · 2 rain · 3 temperature · 4 plates · 5 fertility · 6 life
//!   knobs (hold Shift to lower): R rotation · C CO2 · T tilt · S sunlight ·
//!   P plume rate · W ocean water · B bombardment rate · V mantle vigor ·
//!   N nitrogen (air pressure)
//!   I: a 10 km impact at the cursor (Shift: a comet) · Y: meteor shower
//!   U (hold): raise ground under the cursor (Shift: lower) · , .: brush size
//!   G: mantle plume (hotspot) under the cursor · X (hold): cull life
//!   J: pick up the species under the cursor, J again to plant it (Shift: drop)
//!   Q: choose the tool on the right mouse button (see interact.rs)
//!   click (no drag): inspect the place and the life there · Esc closes
//!   - =: relief exaggeration · Backspace: restart (keeps knobs) · Enter: new seed
//!   L: new planet with the next starting biosphere (lifeless, primordial, modern)

use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use sim::render::Layer;

mod bench;
mod camera;
mod effects;
mod fauna;
mod fan;
mod globe;
mod guide;
mod hud;
mod mapview;
mod inspect;
mod lore;
mod interact;
mod nearfield;
mod noisetex;
mod patchtex;
mod patchview;
mod pick;
mod rivers;
mod scenarios;
mod search;
mod simthread;
mod smooth;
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
use effects::{AtmosphereMaterial, FlowField, FlowMode, GlobeMaterial};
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

Usage: app [LEVEL] [SEED]
       app --scenario DIR      build a scenario folder (e.g. scenarios/test)
       app --load FILE         continue a .psnap save (e.g. saves/quick.psnap)

  LEVEL  mesh subdivision level (default 6, about 41k cells). Each step
         quadruples the cell count and roughly quadruples the cost.
  SEED   world seed (default 1). Same level and seed give the same planet,
         on any platform.

In the window: H shows the key list. F5 quick-saves (Shift+F5 a new named
save in saves/), F9 loads the quick save, F3 opens the next scenario,
F11 toggles fullscreen.

Environment:
  PLANETSIM_NOVSYNC=1   render without vsync (profiling)
  PLANETSIM_FPS=N       cap the frame rate at N (default 60; 0 = no cap)
  PLANETSIM_MAP=1       start on the flat map (M toggles it)
  PLANETSIM_WINDOW=WxH  open the window at this size (e.g. 2560x1440)
  PLANETSIM_RUN=NAME    show NAME in the window title (test runs; dev builds
                        show their checkout's folder name without it)
  PLANETSIM_FULLSCREEN=1  start borderless fullscreen on the main screen (F11 toggles)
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
            resetting: false,
        })
        .insert_resource(Exaggeration(15.0))
        .insert_resource(DayNight::default())
        .init_resource::<mapview::MapView>()
        .init_resource::<fauna::Fauna>()
        .insert_resource(FrameCap::from_env())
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
        .add_systems(Startup, effects::spawn_atmosphere)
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
                effects::update_flow,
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
    if !keys.just_pressed(KeyCode::F11) {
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
    if keys.just_pressed(KeyCode::KeyD) {
        day.on = !day.on;
    }
    if keys.just_pressed(KeyCode::KeyH) {
        ui_state.help = !ui_state.help;
    }
    // F5 quick save (Shift: a new named save), F9 load the quick save,
    // F3 the next scenario in scenarios/.
    if keys.just_pressed(KeyCode::F5) {
        let named = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
        let _ = link.tx.send(Command::Save(named));
    }
    if keys.just_pressed(KeyCode::F9) {
        let _ = link.tx.send(Command::LoadQuick);
    }
    if keys.just_pressed(KeyCode::F3) {
        let _ = link.tx.send(Command::NextScenario);
    }
    if keys.just_pressed(KeyCode::KeyK) {
        ui_state.knobs = !ui_state.knobs;
    }
    // Tab: tree of life off → lineage rows → clade bands → off.
    if keys.just_pressed(KeyCode::Tab) {
        let (tree, clades) = match (ui_state.tree, *tree_clades) {
            (false, _) => (true, false),
            (true, false) => (true, true),
            (true, true) => (false, false),
        };
        ui_state.tree = tree;
        *tree_clades = clades;
        let _ = link.tx.send(Command::ShowTree(tree));
        let _ = link.tx.send(Command::TreeClades(clades));
    }
    // F: flow particles off → wind → ocean currents.
    if keys.just_pressed(KeyCode::KeyF) {
        flow.mode = match flow.mode {
            FlowMode::Off => FlowMode::Wind,
            FlowMode::Wind => FlowMode::Currents,
            FlowMode::Currents => FlowMode::Off,
        };
    }
    let send = |c: Command| {
        let _ = link.tx.send(c);
    };
    let lower = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    if keys.just_pressed(KeyCode::Space) {
        send(Command::TogglePause);
    }
    if keys.just_pressed(KeyCode::BracketRight) {
        send(Command::Speed(2.0));
    }
    if keys.just_pressed(KeyCode::BracketLeft) {
        send(Command::Speed(0.5));
    }
    if keys.just_pressed(KeyCode::KeyO) {
        orbit.spin = !orbit.spin;
    }
    // Z / Home: back to the home view (keeps the longitude you are over).
    if keys.just_pressed(KeyCode::KeyZ) || keys.just_pressed(KeyCode::Home) {
        orbit.resetting = true;
        orbit.target_altitude = HOME_ALTITUDE;
    }
    if keys.just_pressed(KeyCode::Equal) {
        exaggeration.0 = (exaggeration.0 * 1.5).min(200.0);
    }
    if keys.just_pressed(KeyCode::Minus) {
        exaggeration.0 = (exaggeration.0 / 1.5).max(1.0);
    }
    if keys.just_pressed(KeyCode::Backspace) {
        send(Command::Restart(false));
    }
    if keys.just_pressed(KeyCode::Enter) {
        send(Command::Restart(true));
    }
    if keys.just_pressed(KeyCode::KeyL) {
        send(Command::CycleLife);
    }
    // I, M, U, G and the brush keys: see interact.rs.
    for (key, layer) in [
        (KeyCode::Digit1, Layer::Terrain),
        (KeyCode::Digit2, Layer::Precipitation),
        (KeyCode::Digit3, Layer::Temperature),
        (KeyCode::Digit4, Layer::Plates),
        (KeyCode::Digit5, Layer::Fertility),
        (KeyCode::Digit6, Layer::Life),
        (KeyCode::Digit7, Layer::Coast),
    ] {
        if keys.just_pressed(key) {
            send(Command::Layer(layer));
        }
    }
    let scale = |up: f64| if lower { 1.0 / up } else { up };
    let add = |d: f64| if lower { -d } else { d };
    for (key, knob, op) in [
        (KeyCode::KeyR, "planet.rotation", KnobOp::Scale(scale(1.25))),
        (KeyCode::KeyC, "planet.co2", KnobOp::Scale(scale(1.25))),
        (KeyCode::KeyT, "planet.obliquity", KnobOp::Add(add(3.0))),
        (KeyCode::KeyS, "planet.solar_constant", KnobOp::Scale(scale(1.01))),
        (KeyCode::KeyP, "interior.plume_rate", KnobOp::Scale(scale(1.5))),
        (KeyCode::KeyW, "planet.ocean_volume", KnobOp::Add(add(0.05))),
        (KeyCode::KeyB, "planet.impact_rate", KnobOp::Scale(scale(4.0))),
        (KeyCode::KeyV, "interior.mantle_vigor", KnobOp::Scale(scale(1.25))),
        (KeyCode::KeyN, "planet.n2", KnobOp::Scale(scale(1.5))),
    ] {
        if keys.just_pressed(key) {
            send(Command::Knob(knob, op));
        }
    }
}


/// Render frame-rate cap: `PLANETSIM_FPS` frames per second (default 60;
/// 0 = no cap). Vsync still applies on top.
#[derive(Resource)]
struct FrameCap {
    interval: Option<Duration>,
    next: Instant,
}

impl FrameCap {
    fn from_env() -> Self {
        let fps = std::env::var("PLANETSIM_FPS").ok().and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(60.0);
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
