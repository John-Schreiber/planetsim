//! planetsim: live globe.
//!
//! The simulation runs on its own thread and publishes frames (elevation and
//! per-cell colours for the current layer) about ten times a second. The globe
//! is one mesh built from the simulation's own triangles; each frame updates
//! its vertex positions and colours.
//!
//!   cargo run --release -p app -- \[level\] \[seed\]
//!
//! Controls: every key is bound in `assets/controls.toml` (`input/keys.rs`),
//! which the help bar (H) shows. The mouse: left drag orbits (and looks
//! around near the ground), middle drag looks around, the wheel zooms, a
//! click without a drag inspects the place, right-click uses the tool
//! (`input/interact.rs`). Nothing that discards the world is a single key
//! (`ui/scenarios.rs`).

use std::thread;
use std::time::{Duration, Instant};

use bevy::prelude::*;

mod audio;
mod companion;
mod dev;
mod input;
mod render;
mod sim_bridge;
mod ui;
mod util;

use dev::bench;
use sim_bridge::simthread::Start;

/// Ordered phases within each `Update` tick.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum AppSet {
    Input,
    SimSync,
    Camera,
    Render,
    Ui,
    PostUi,
}

/// Vertical exaggeration of relief, the same at every camera height
/// (adjustable with - and =; `app/assets/relief.toml`).
#[derive(Resource, Clone, Copy, Debug)]
pub(crate) struct Exaggeration {
    pub(crate) scale: f32,
    /// How much more slopes shade under an overhead sun (globe.wgsl).
    pub(crate) overhead_contrast: f32,
}

impl Default for Exaggeration {
    fn default() -> Self {
        let c = input::camera::relief_config();
        Exaggeration { scale: c.default, overhead_contrast: c.overhead_slope_contrast }
    }
}

#[derive(Component)]
pub(crate) struct Sun;

/// Simulation coordinates have z as the polar axis; Bevy has y up.
pub(crate) use util::math::to_bevy;

const USAGE: &str = "planetsim: a live planet you can poke.

Usage: app [LEVEL] [SEED]   the default generated scenario at this level and seed
       app --scenario DIR      build a scenario folder (e.g. scenarios/test)
       app --load FILE         continue a .psnap save (e.g. saves/quick.psnap)
       app --companion [PORT]  start local web companion (default 127.0.0.1:7373)

  LEVEL  cube-sphere leaf level (default: the knob numerics.leaf_level,
         7 = 98k leaves; 6 = 25k). Each step quadruples the leaf count and
         roughly quadruples the cost.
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
  PLANETSIM_FULLSCREEN=1  start borderless fullscreen on the chosen screen (F11 toggles)
  PLANETSIM_SCREEN=primary|other|N  the screen to open on: the primary (default),
                        one that is not the primary (if any), or the N-th from
                        the left (from 0). Default: other for demos, benches and
                        runs with PLANETSIM_RUN, else primary. A window too big shrinks
                        to fit and is centred there
  PLANETSIM_MENU=NAME   open a window at start: scenarios, save or discard
  PLANETSIM_COMPANION=1|PORT  start local web companion (1 → 7373, 0/unset → off)
  PLANETSIM_NO_AUDIO=1  run without hardware audio output (silent headless mode)
  PLANETSIM_MUTE=1      start with procedural audio muted
  PLANETSIM_DEMO=1      try the player's tools at the screen centre, save
                        screenshots to out/demo-*.png, then quit";

/// Parse the command line into how the planet starts, mesh level, and
/// optional companion server port.
fn parse_args() -> (Start, u32, Option<u16>) {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let fail = |msg: String| -> ! {
        eprintln!("{msg}\n\n{USAGE}");
        std::process::exit(2)
    };
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help" | "/?" | "-?" | "help")) {
        println!("{USAGE}");
        std::process::exit(0);
    }
    let mut companion_port: Option<u16> = None;
    let mut i = 0;
    while i < args.len() {
        if let Some(val) = args[i].strip_prefix("--companion=") {
            let p = val.parse::<u16>().unwrap_or_else(|_| fail(format!("--companion port must be 0..65535, got {val:?}")));
            companion_port = Some(p);
            args.remove(i);
            continue;
        }
        if args[i] == "--companion" {
            args.remove(i);
            // Leave 1..=9 for positional LEVEL unless `--companion=PORT` was used.
            if let Some(next) = args.get(i)
                && let Ok(p) = next.parse::<u16>()
                && (p == 0 || p >= 10)
            {
                companion_port = Some(p);
                args.remove(i);
            } else {
                companion_port = Some(::companion::DEFAULT_PORT);
            }
            continue;
        }
        i += 1;
    }
    let value = |flag: &str| -> Option<std::path::PathBuf> {
        let i = args.iter().position(|a| a == flag)?;
        Some(args.get(i + 1).map(std::path::PathBuf::from).unwrap_or_else(|| fail(format!("{flag} needs a path"))))
    };
    if let Some(dir) = value("--scenario") {
        let scenario = sim::scenario::Scenario::read(&dir).unwrap_or_else(|e| fail(format!("can't open scenario: {e}")));
        return (Start::Scenario(dir), scenario.manifest.level, companion_port);
    }
    if let Some(file) = value("--load") {
        let info = sim::snapshot::peek(&file).unwrap_or_else(|e| fail(format!("can't load {}: {e}", file.display())));
        return (Start::Load(file), info.level, companion_port);
    }
    if let Some(flag) = args.iter().find(|a| a.starts_with('-')) {
        fail(format!("unknown option {flag}"));
    }
    let number = |i: usize, name: &str, default: u32| -> u32 {
        args.get(i).map_or(default, |s| s.parse().unwrap_or_else(|_| fail(format!("{name} must be a whole number, got {s:?}"))))
    };
    let level = number(0, "LEVEL", sim::Params::default().leaf_level);
    if !(1..=9).contains(&level) {
        fail(format!("LEVEL must be 1 to 9, got {level}"));
    }
    (Start::Generate(level, number(1, "SEED", 1)), level, companion_port)
}

/// The window title: "planetsim", plus a run name so test windows can be told
/// apart. `PLANETSIM_RUN` names the run. Without it, a dev build (the fast
/// profile's `dev` feature) names the checkout it was built from, e.g. the
/// worktree folder `scenario-menu`. The play build stays plain.
fn window_title() -> String {
    let run = util::config::AppConfig::get().run_label.clone();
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
    let (start, level, cli_companion_port) = parse_args();
    let cfg = util::config::AppConfig::get();

    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: window_title(),
                // A bench run must not take the keyboard from the owner.
                focused: !cfg.is_bench(),
                resolution: cfg
                    .window
                    .map_or_else(Default::default, |(w, h)| bevy::window::WindowResolution::new(w, h)),
                // PLANETSIM_NOVSYNC=1 renders as fast as possible (for profiling).
                present_mode: if cfg.no_vsync {
                    bevy::window::PresentMode::AutoNoVsync
                } else {
                    bevy::window::PresentMode::AutoVsync
                },
                // PLANETSIM_FULLSCREEN=1 starts borderless on the chosen screen (util::placement moves it
                // there when that is not the primary),
                // at that screen's own size (F11 toggles it).
                mode: if cfg.fullscreen && cfg.screen == util::placement::Screen::Primary {
                    bevy::window::WindowMode::BorderlessFullscreen(bevy::window::MonitorSelection::Primary)
                } else {
                    bevy::window::WindowMode::Windowed
                },
                ..default()
            }),
            ..default()
        }))
        .configure_sets(
            Update,
            (
                AppSet::Input,
                AppSet::SimSync,
                AppSet::Camera,
                AppSet::Render,
                AppSet::Ui,
                AppSet::PostUi,
            )
                .chain(),
        )
        .insert_resource(cfg.clone())
        .insert_resource(ClearColor(Color::srgb(0.02, 0.02, 0.04)))
        .insert_resource(FrameCap::from_env())
        .insert_resource(winit_settings())
        .add_systems(Last, cap_frame_rate)
        .add_systems(Update, util::placement::place_window)
        .add_plugins((
            sim_bridge::SimBridgePlugin { start, level },
            input::InputPlugin,
            render::RenderPlugin,
            ui::UiPlugin,
            audio::AudioPlugin,
            companion::CompanionPlugin { cli_port: cli_companion_port },
            dev::DevPlugin,
        ))
        .run();
}

/// How often to redraw. Focused: every frame, paced by vsync to the screen's
/// own refresh (nothing hard-coded). In the background (unfocused or
/// minimized): `PLANETSIM_UNFOCUSED_FPS` frames per second (default 30,
/// smooth enough to watch on a second screen, and it frees GPU and CPU for
/// builds), or `full` to keep the full rate, which benchmarks set so a run
/// doesn't change speed when another window takes focus.
fn winit_settings() -> bevy::winit::WinitSettings {
    use bevy::winit::{UpdateMode, WinitSettings};
    let v = util::config::AppConfig::get().unfocused_fps.as_deref().unwrap_or("");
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
        let fps = util::config::AppConfig::get().fps_cap;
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
