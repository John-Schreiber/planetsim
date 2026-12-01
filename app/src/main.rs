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
//!   drag: rotate · scroll: zoom · O: auto-rotate
//!   space: pause · [ ]: slower / faster
//!   1 terrain · 2 rain · 3 temperature · 4 plates · 5 fertility
//!   knobs (hold Shift to lower): R rotation · C CO2 · T tilt · S sunlight ·
//!   P plume rate · W ocean water · B bombardment rate · V mantle vigor ·
//!   N nitrogen (air pressure)
//!   I: a 50 km impact somewhere (Shift: a comet)
//!   - =: relief exaggeration · Backspace: restart (keeps knobs) · Enter: new seed

use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use bevy::asset::RenderAssetUsages;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use sim::render::Layer;
use sim::{Params, World};

mod effects;
use effects::{AtmosphereMaterial, AtmosphereShell, FlowField, FlowMode};

/// Vertical exaggeration of relief on the globe (adjustable with - and =).
#[derive(Resource)]
struct Exaggeration(f32);

enum KnobOp {
    Scale(f64),
    Add(f64),
}

enum Command {
    TogglePause,
    Speed(f64),
    Layer(Layer),
    Knob(&'static str, KnobOp),
    /// Rebuild the planet with the current knobs; `true` = new seed.
    Restart(bool),
    /// One impact now at a random place: diameter in km, comet or not.
    Strike(f64, bool),
}

struct Frame {
    time_myr: f64,
    seed: u32,
    sea_level: f32,
    elevation: Vec<f32>,
    colors: Vec<[f32; 3]>,
    stats: sim::Stats,
    plates: usize,
    steps_per_sec: f64,
    batch: u32,
    paused: bool,
    layer: Layer,
    knobs: Vec<(&'static str, f64)>,
    impacts: usize,
    /// Comet water as a global-equivalent layer, m.
    comet_water_m: f64,
    pressure_bar: f64,
    wind: Vec<[f32; 2]>,
    current: Vec<[f32; 2]>,
    land: Vec<bool>,
    co2: f64,
    outgassing: f64,
    weathering: f64,
    vigor: f64,
}

#[derive(Resource)]
struct Link {
    tx: mpsc::Sender<Command>,
    frame: Arc<Mutex<Option<Frame>>>,
}

#[derive(Resource)]
struct Globe {
    mesh: Handle<Mesh>,
    topology: sim::mesh::Mesh,
    radius_m: f32,
}

#[derive(Resource)]
struct Orbit {
    yaw: f32,
    pitch: f32,
    distance: f32,
    spin: bool,
}

#[derive(Component)]
struct Hud;

#[derive(Component)]
struct Sun;

const SHOWN_KNOBS: [&str; 7] = [
    "planet.rotation",
    "planet.co2",
    "planet.obliquity",
    "planet.solar_constant",
    "interior.plume_rate",
    "planet.ocean_volume",
    "planet.impact_rate",
];

fn run_sim(level: u32, mut seed: u32, rx: mpsc::Receiver<Command>, out: Arc<Mutex<Option<Frame>>>) {
    let mut world = World::new(level, seed, Params::default());
    let dt = 1e5;
    let (mut paused, mut batch, mut layer) = (false, 1u32, Layer::Terrain);
    let (mut last_publish, mut rate_clock, mut rate_steps, mut steps_per_sec) =
        (Instant::now() - Duration::from_secs(1), Instant::now(), 0u32, 0.0);
    loop {
        let mut dirty = false;
        loop {
            match rx.try_recv() {
                Ok(cmd) => {
                    dirty = true;
                    match cmd {
                        Command::TogglePause => paused = !paused,
                        Command::Speed(f) => batch = ((batch as f64 * f).round() as u32).clamp(1, 64),
                        Command::Layer(l) => layer = l,
                        Command::Knob(key, op) => {
                            let Some(k) = sim::knobs::KNOBS.iter().find(|k| k.key == key) else { continue };
                            let v = world.params.knob(key).unwrap_or(0.0);
                            let v = match op {
                                KnobOp::Scale(f) => v * f,
                                KnobOp::Add(d) => v + d,
                            };
                            let _ = world.params.set_knob(key, v.clamp(k.min, k.max));
                        }
                        Command::Restart(new_seed) => {
                            if new_seed {
                                seed = seed.wrapping_add(1);
                            }
                            let mut params = world.params.clone();
                            params.sea_level_m = 0.0;
                            world = World::new(level, seed, params);
                        }
                        Command::Strike(d, comet) => world.strike(None, d, comet),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        if paused {
            thread::sleep(Duration::from_millis(15));
        } else {
            for _ in 0..batch {
                world.step(dt);
            }
            rate_steps += batch;
        }
        if rate_clock.elapsed() >= Duration::from_secs(1) {
            steps_per_sec = rate_steps as f64 / rate_clock.elapsed().as_secs_f64();
            (rate_clock, rate_steps) = (Instant::now(), 0);
        }
        if dirty || last_publish.elapsed() >= Duration::from_millis(100) {
            last_publish = Instant::now();
            let frame = Frame {
                time_myr: world.time_yr / 1e6,
                seed,
                sea_level: world.params.sea_level_m as f32,
                elevation: world.elevation.iter().map(|&h| h as f32).collect(),
                colors: sim::render::cell_colors(&world, layer),
                stats: world.stats(),
                plates: world.plates.active_plates(),
                steps_per_sec,
                batch,
                paused,
                layer,
                knobs: SHOWN_KNOBS.iter().map(|&k| (k, world.params.knob(k).unwrap_or(f64::NAN))).collect(),
                impacts: world.impacts.len(),
                comet_water_m: world.delivered_water_m3 / world.area_m2.iter().sum::<f64>(),
                pressure_bar: world.params.climate.surface_pressure_bar(),
                wind: world.climate.wind.iter().map(|w| [w[0] as f32, w[1] as f32]).collect(),
                current: world.climate.current.iter().map(|w| [w[0] as f32, w[1] as f32]).collect(),
                land: world.elevation.iter().map(|&h| h > world.params.sea_level_m).collect(),
                co2: world.params.climate.co2_ppm,
                outgassing: world.geochem.outgassing_now,
                weathering: world.geochem.weathering_now,
                vigor: world.plates.vigor,
            };
            *out.lock().expect("frame lock") = Some(frame);
        }
    }
}

/// Simulation coordinates have z as the polar axis; Bevy has y up.
fn to_bevy(p: [f64; 3]) -> Vec3 {
    Vec3::new(p[0] as f32, p[2] as f32, -p[1] as f32)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(6);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);

    let (tx, rx) = mpsc::channel();
    let frame = Arc::new(Mutex::new(None));
    let out = frame.clone();
    thread::spawn(move || run_sim(level, seed, rx, out));

    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window { title: "planetsim".into(), ..default() }),
            ..default()
        }))
        .insert_resource(ClearColor(Color::srgb(0.02, 0.02, 0.04)))
        .insert_resource(Link { tx, frame })
        .insert_resource(Orbit { yaw: 0.0, pitch: 0.3, distance: 3.2, spin: true })
        .insert_resource(LevelArg(level))
        .insert_resource(Exaggeration(15.0))
        .add_systems(Startup, setup)
        .add_plugins(MaterialPlugin::<AtmosphereMaterial>::default())
        .insert_resource(FlowField::default())
        .add_systems(Startup, effects::spawn_atmosphere)
        .add_systems(Update, (controls, orbit_camera, apply_frame, effects::update_atmosphere, effects::update_flow))
        .run();
}

#[derive(Resource)]
struct LevelArg(u32);

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    level: Res<LevelArg>,
) {
    let topology = sim::mesh::Mesh::icosphere(level.0);
    let positions: Vec<[f32; 3]> = topology.pos.iter().map(|&p| to_bevy(p).to_array()).collect();
    let normals = positions.clone();
    let colors = vec![[0.3f32, 0.3, 0.35, 1.0]; positions.len()];
    let indices: Vec<u32> = topology.tris.iter().flat_map(|t| t.iter().copied()).collect();
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh.insert_indices(Indices::U32(indices));
    let handle = meshes.add(mesh);

    commands.spawn((
        Mesh3d(handle.clone()),
        MeshMaterial3d(materials.add(StandardMaterial { perceptual_roughness: 0.9, ..default() })),
        Transform::default(),
    ));
    commands.insert_resource(Globe { mesh: handle, topology, radius_m: 6.371e6 });

    commands.spawn((Camera3d::default(), Transform::from_xyz(0.0, 0.0, 3.2).looking_at(Vec3::ZERO, Vec3::Y)));
    commands.spawn((
        Sun,
        DirectionalLight { illuminance: 9000.0, ..default() },
        Transform::from_xyz(1.0, 1.0, 1.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Hud,
        Text::new("starting…"),
        TextFont { font_size: FontSize::Px(15.0), ..default() },
        Node { position_type: PositionType::Absolute, top: Val::Px(10.0), left: Val::Px(10.0), ..default() },
    ));
}

fn controls(
    keys: Res<ButtonInput<KeyCode>>,
    link: Res<Link>,
    mut orbit: ResMut<Orbit>,
    mut exaggeration: ResMut<Exaggeration>,
    mut flow: ResMut<FlowField>,
) {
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

fn orbit_camera(
    mut orbit: ResMut<Orbit>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time>,
    mut camera: Query<&mut Transform, (With<Camera3d>, Without<Sun>)>,
    mut sun: Query<&mut Transform, (With<Sun>, Without<Camera3d>)>,
) {
    if buttons.pressed(MouseButton::Left) {
        orbit.yaw -= motion.delta.x * 0.005;
        orbit.pitch = (orbit.pitch + motion.delta.y * 0.005).clamp(-1.5, 1.5);
    } else if orbit.spin {
        orbit.yaw += time.delta_secs() * 0.05;
    }
    orbit.distance = (orbit.distance * (1.0 - scroll.delta.y * 0.08)).clamp(1.15, 8.0);
    let rot = Quat::from_rotation_y(orbit.yaw) * Quat::from_rotation_x(-orbit.pitch);
    let eye = rot * Vec3::new(0.0, 0.0, orbit.distance);
    let cam = Transform::from_translation(eye).looking_at(Vec3::ZERO, Vec3::Y);
    if let Ok(mut t) = camera.single_mut() {
        *t = cam;
    }
    // Light from over the viewer's shoulder, so the visible side is lit.
    if let Ok(mut t) = sun.single_mut() {
        let from = rot * Vec3::new(0.6, 0.5, 1.0);
        *t = Transform::from_translation(from).looking_at(Vec3::ZERO, Vec3::Y);
    }
}

/// sRGB component (0–1) to linear, which is what vertex colours expect.
fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn apply_frame(
    link: Res<Link>,
    globe: Res<Globe>,
    exaggeration: Res<Exaggeration>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut hud: Query<&mut Text, With<Hud>>,
    mut flow: ResMut<FlowField>,
    mut shell: ResMut<AtmosphereShell>,
) {
    let Some(mut frame) = link.frame.lock().expect("frame lock").take() else { return };
    flow.wind = std::mem::take(&mut frame.wind);
    flow.current = std::mem::take(&mut frame.current);
    flow.land = std::mem::take(&mut frame.land);
    shell.pressure_bar = frame.pressure_bar as f32;
    let topo = &globe.topology;
    let k = exaggeration.0 / globe.radius_m;
    // The sea surface is the sphere; land stands above it.
    let positions: Vec<Vec3> = topo
        .pos
        .iter()
        .zip(&frame.elevation)
        .map(|(&p, &h)| to_bevy(p) * (1.0 + k * (h - frame.sea_level).max(0.0)))
        .collect();
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for t in &topo.tris {
        let [a, b, c] = t.map(|i| i as usize);
        let n = (positions[b] - positions[a]).cross(positions[c] - positions[a]);
        for i in [a, b, c] {
            normals[i] += n;
        }
    }
    if let Some(mut mesh) = meshes.get_mut(&globe.mesh) {
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions.iter().map(|v| v.to_array()).collect::<Vec<_>>());
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_NORMAL,
            normals.iter().map(|n| n.normalize_or_zero().to_array()).collect::<Vec<_>>(),
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_COLOR,
            frame
                .colors
                .iter()
                .map(|c| [srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2]), 1.0])
                .collect::<Vec<_>>(),
        );
    }

    if let Ok(mut text) = hud.single_mut() {
        let s = &frame.stats;
        let knobs: String = frame.knobs.iter().map(|(k, v)| format!("\n  {k} = {v:.4}")).collect();
        **text = format!(
            "t = {:.1} Myr{}   {:.0} steps/s ({:.1} Myr/s, batch {})   seed {}\n\
             layer {:?}   plates {}   relief x{:.0}\n\
             T {:.1} C   sea level {:+.0} m   land {:.1} %   mean land {:.0} m   peak {:.0} m   lakes {:.1} %   land rain {:.2} m/yr\n\
             impacts {}   comet water {:.0} m global layer\n\
             air {:.3} bar   CO2 {:.0} ubar   outgassing x{:.2}  weathering x{:.2}   mantle vigor {:.2}\n\
             knobs:{}\n\
             [space] pause  [ ] speed  1-5 layers  R C T S P W B V N knobs (Shift lowers)  - = relief\n\
             I impact (Shift: comet)  F flow (wind/currents)  Backspace restart  Enter new seed  O spin  drag/scroll view",
            frame.time_myr,
            if frame.paused { "  PAUSED" } else { "" },
            frame.steps_per_sec,
            frame.steps_per_sec * 0.1,
            frame.batch,
            frame.seed,
            frame.layer,
            frame.plates,
            exaggeration.0,
            s.global_mean_temp_c,
            s.sea_level_m,
            100.0 * s.land_fraction,
            s.mean_land_elevation_m,
            s.max_elevation_m,
            100.0 * s.lake_fraction_of_land,
            s.mean_land_precip_m_yr,
            frame.impacts,
            frame.comet_water_m,
            frame.pressure_bar,
            frame.co2,
            frame.outgassing,
            frame.weathering,
            frame.vigor,
            knobs,
        );
    }
}
