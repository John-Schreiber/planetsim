//! planetsim: live globe.
//!
//! The simulation runs on its own thread and publishes frames (elevation and
//! per-cell colours for the current layer) about ten times a second. The globe
//! is one mesh built from the simulation's own triangles; each frame updates
//! its vertex positions and colours.
//!
//!   cargo run --release -p app -- [level] [seed]
//!
//! Controls
//!   drag: rotate · scroll: zoom · Z/Home: reset view · O: auto-rotate · D: day/night · H: help · Tab: tree of life
//!   space: pause · [ ]: halve / double game speed (starts at 1 Myr/s; past 64 = max)
//!   1 terrain · 2 rain · 3 temperature · 4 plates · 5 fertility · 6 life
//!   knobs (hold Shift to lower): R rotation · C CO2 · T tilt · S sunlight ·
//!   P plume rate · W ocean water · B bombardment rate · V mantle vigor ·
//!   N nitrogen (air pressure)
//!   I: a 50 km impact somewhere (Shift: a comet)
//!   - =: relief exaggeration · Backspace: restart (keeps knobs) · Enter: new seed
//!   L: new planet with the next starting biosphere (lifeless, primordial, modern)

use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use sim::render::Layer;

mod camera;
mod effects;
mod fan;
mod globe;
mod simthread;
mod telemetry;
mod moon;
mod prep;
mod raster;
mod refine;
mod tree;
mod ui;
use camera::{DayNight, HOME_ALTITUDE, HOME_PITCH, Orbit, advance_day, orbit_camera};
use effects::{AtmosphereMaterial, FlowField, FlowMode, GlobeMaterial, GlowMaterial, NightGlow};
use globe::{Globe, PrepLinkRes, RENDER_VERTEX_BUDGET, Smooth, apply_frame, reshape_globe};
use simthread::{Command, KnobOp, Link, run_sim};

/// Vertical exaggeration of relief on the globe (adjustable with - and =).
#[derive(Resource)]
pub(crate) struct Exaggeration(pub(crate) f32);

#[derive(Component)]
pub(crate) struct Sun;

/// Simulation coordinates have z as the polar axis; Bevy has y up.
pub(crate) fn to_bevy(p: [f64; 3]) -> Vec3 {
    Vec3::new(p[0] as f32, p[2] as f32, -p[1] as f32)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(6);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);

    // sim thread ─▶ prep thread ─▶ render thread, each hand-off a one-slot
    // mailbox; rendering never waits on either (see prep.rs).
    let (tx, rx) = mpsc::channel();
    let frame = Arc::new(Mutex::new(None));
    let out = frame.clone();
    thread::spawn(move || run_sim(level, seed, rx, out));
    let topology = sim::mesh::Mesh::icosphere(level);
    let refined = Arc::new(refine::refine(&topology, refine::factor_for(topology.len(), RENDER_VERTEX_BUDGET)));
    let prep_link = prep::spawn(topology.clone(), refined.clone(), frame.clone());

    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "planetsim".into(),
                // PLANETSIM_NOVSYNC=1 renders as fast as possible (for profiling).
                present_mode: if std::env::var_os("PLANETSIM_NOVSYNC").is_some() {
                    bevy::window::PresentMode::AutoNoVsync
                } else {
                    bevy::window::PresentMode::AutoVsync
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
        .add_systems(Startup, (effects::register_shaders, setup, ui::spawn_ui, moon::spawn_moon))
        .init_resource::<ui::Latest>()
        .init_resource::<telemetry::Telemetry>()
        .add_plugins(MaterialPlugin::<AtmosphereMaterial>::default())
        .add_plugins(MaterialPlugin::<GlowMaterial>::default())
        .add_plugins(MaterialPlugin::<GlobeMaterial>::default())
        .insert_resource(FlowField::default())
        .add_systems(Startup, effects::spawn_atmosphere)
        .add_systems(
            Update,
            (
                controls,
                advance_day,
                orbit_camera,
                apply_frame,
                reshape_globe,
                effects::update_atmosphere,
                effects::update_glow,
                effects::update_globe_material,
                moon::update_moon,
                effects::update_flow,
                ui::update_ui,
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
    mut glow_materials: ResMut<Assets<GlowMaterial>>,
    mut render_mesh: ResMut<RenderMesh>,
) {
    let (topology, refined) = render_mesh.0.take().expect("render mesh built in main");
    let positions: Vec<[f32; 3]> = refined.dir.iter().map(|&p| to_bevy(p).to_array()).collect();
    let normals = positions.clone();
    let colors = vec![[0.3f32, 0.3, 0.35, 1.0]; positions.len()];
    let indices: Vec<u32> = refined.tris.iter().flat_map(|t| t.iter().copied()).collect();
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh.insert_indices(Indices::U32(indices));
    // The glow layer shares the shape; its colour carries the glow.
    let glow_mesh = meshes.add(mesh.clone());
    let handle = meshes.add(mesh);
    let glow_material = glow_materials.add(GlowMaterial {
        data: effects::GlowUniform { sun: Vec4::X, params: Vec4::new(3.0, 1.0, 0.0, 0.0) },
    });
    commands.spawn((Mesh3d(glow_mesh.clone()), MeshMaterial3d(glow_material.clone()), Transform::default()));
    commands.insert_resource(NightGlow { material: glow_material, day_night: true });

    commands.spawn((
        Mesh3d(handle.clone()),
        MeshMaterial3d(materials.add(GlobeMaterial::default())),
        Transform::default(),
    ));
    commands.insert_resource(Globe {
        mesh: handle,
        topology,
        radius_m: 6.371e6,
        elevation: Vec::new(),
        sea_level: 0.0,
        shown_exaggeration: 0.0,
        refined,
        glow_mesh,
        smooth: Smooth::default(),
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

fn controls(
    keys: Res<ButtonInput<KeyCode>>,
    link: Res<Link>,
    mut orbit: ResMut<Orbit>,
    mut exaggeration: ResMut<Exaggeration>,
    mut flow: ResMut<FlowField>,
    mut day: ResMut<DayNight>,
    mut ui_state: ResMut<ui::UiState>,
) {
    // D: day/night with a real sun, or light from over the shoulder.
    if keys.just_pressed(KeyCode::KeyD) {
        day.on = !day.on;
    }
    if keys.just_pressed(KeyCode::KeyH) {
        ui_state.help = !ui_state.help;
    }
    if keys.just_pressed(KeyCode::KeyK) {
        ui_state.knobs = !ui_state.knobs;
    }
    if keys.just_pressed(KeyCode::Tab) {
        ui_state.tree = !ui_state.tree;
        let _ = link.tx.send(Command::ShowTree(ui_state.tree));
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
    // I: a 50 km asteroid somewhere; Shift+I: a 50 km comet.
    if keys.just_pressed(KeyCode::KeyI) {
        send(Command::Strike(50.0, lower));
    }
    for (key, layer) in [
        (KeyCode::Digit1, Layer::Terrain),
        (KeyCode::Digit2, Layer::Precipitation),
        (KeyCode::Digit3, Layer::Temperature),
        (KeyCode::Digit4, Layer::Plates),
        (KeyCode::Digit5, Layer::Fertility),
        (KeyCode::Digit6, Layer::Life),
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

