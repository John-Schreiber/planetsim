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
use std::time::{Duration, Instant};

use bevy::asset::RenderAssetUsages;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use sim::render::Layer;
use sim::{Params, World};

mod effects;
mod fan;
mod moon;
mod raster;
mod refine;
mod tree;
mod ui;
use effects::{AtmosphereMaterial, AtmosphereShell, FlowField, FlowMode, GlobeMaterial, GlowMaterial, NightGlow};

/// Vertical exaggeration of relief on the globe (adjustable with - and =).
#[derive(Resource)]
pub struct Exaggeration(f32);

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
    /// Cycle the starting biosphere and start a new planet.
    CycleLife,
    /// Draw the tree of life into each frame.
    ShowTree(bool),
}

pub struct Frame {
    time_myr: f64,
    seed: u32,
    pub sea_level: f32,
    pub elevation: Vec<f32>,
    colors: Vec<[f32; 3]>,
    stats: sim::Stats,
    plates: usize,
    steps_per_sec: f64,
    /// Target game speed, Myr per second (infinite = as fast as it runs).
    target_myr_s: f64,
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
    life: ui::LifeData,
    /// Volcanic glow per cell, 0–1.
    glow: Vec<f32>,
    /// Tree-of-life pixels when the panel is open.
    tree: Option<Vec<u8>>,
    /// Forecast fan pixels and the numbers beside each row.
    fan: Vec<u8>,
    fan_labels: Vec<fan::RowLabel>,
    /// When the shown forecast split from the real timeline, and whether a
    /// new one is being computed.
    forecast_from: Option<f64>,
    forecasting: bool,
}

#[derive(Resource)]
struct Link {
    tx: mpsc::Sender<Command>,
    frame: Arc<Mutex<Option<Frame>>>,
}

#[derive(Resource)]
pub struct Globe {
    pub mesh: Handle<Mesh>,
    pub topology: sim::mesh::Mesh,
    pub radius_m: f32,
    /// Latest elevation and sea level, kept so the shape can be rebuilt when
    /// the zoom changes the relief exaggeration.
    pub elevation: Vec<f32>,
    pub sea_level: f32,
    /// Exaggeration the mesh was last built with.
    pub shown_exaggeration: f32,
    /// The finer render mesh over `topology`.
    pub refined: refine::Refined,
    /// Same shape, a hair above, carrying the volcanic glow.
    pub glow_mesh: Handle<Mesh>,
    /// The two latest simulation frames per cell, blended for display so
    /// steps glide instead of jumping: linear colour + height code, glow,
    /// elevation and sea level.
    pub smooth: Smooth,
}

#[derive(Default)]
pub struct Smooth {
    prev_col: Vec<[f32; 4]>,
    next_col: Vec<[f32; 4]>,
    prev_glow: Vec<f32>,
    next_glow: Vec<f32>,
    prev_elev: Vec<f32>,
    next_elev: Vec<f32>,
    prev_sea: f32,
    next_sea: f32,
    arrived: Option<Instant>,
    /// Typical time between frames, s (smoothed).
    period: f32,
    /// Blend shown last (0 = previous frame, 1 = latest).
    shown_t: f32,
    /// Volcanic glow after its envelope: lava brightens over ~half a second
    /// and smoulders out over a few, instead of blinking with each frame.
    glow_env: Vec<f32>,
}

/// Glow envelope time constants, seconds.
const GLOW_ATTACK_S: f32 = 0.5;
const GLOW_RELEASE_S: f32 = 3.0;

impl Smooth {
    fn push(&mut self, col: Vec<[f32; 4]>, glow: Vec<f32>, elev: Vec<f32>, sea: f32) {
        let now = Instant::now();
        let mut gap = 0.1;
        if let Some(t) = self.arrived {
            gap = (now - t).as_secs_f32().clamp(0.02, 1.0);
            self.period = if self.period > 0.0 { self.period + 0.3 * (gap - self.period) } else { gap };
        }
        if self.glow_env.len() != glow.len() {
            self.glow_env = glow.clone();
        } else {
            let (up, down) = (1.0 - (-gap / GLOW_ATTACK_S).exp(), 1.0 - (-gap / GLOW_RELEASE_S).exp());
            for (e, &g) in self.glow_env.iter_mut().zip(&glow) {
                *e += (g - *e) * if g > *e { up } else { down };
            }
        }
        let glow = self.glow_env.clone();
        // Start the next blend from what is on screen now.
        let t = self.blend_t();
        if !self.next_col.is_empty() && self.next_col.len() == col.len() {
            self.prev_col = lerp_vec(&self.prev_col, &self.next_col, t);
            self.prev_glow = lerp_vec(&self.prev_glow, &self.next_glow, t);
            self.prev_elev = lerp_vec(&self.prev_elev, &self.next_elev, t);
            self.prev_sea += (self.next_sea - self.prev_sea) * t;
        } else {
            (self.prev_col, self.prev_glow, self.prev_elev, self.prev_sea) = (col.clone(), glow.clone(), elev.clone(), sea);
        }
        (self.next_col, self.next_glow, self.next_elev, self.next_sea) = (col, glow, elev, sea);
        self.arrived = Some(now);
        self.shown_t = -1.0;
    }

    fn blend_t(&self) -> f32 {
        match self.arrived {
            Some(t) if self.period > 0.0 => (t.elapsed().as_secs_f32() / self.period).clamp(0.0, 1.0),
            _ => 1.0,
        }
    }
}

trait Lerp: Copy {
    fn lerp(a: Self, b: Self, t: f32) -> Self;
}
impl Lerp for f32 {
    fn lerp(a: f32, b: f32, t: f32) -> f32 {
        a + (b - a) * t
    }
}
impl Lerp for [f32; 4] {
    fn lerp(a: Self, b: Self, t: f32) -> Self {
        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
    }
}
fn lerp_vec<T: Lerp>(a: &[T], b: &[T], t: f32) -> Vec<T> {
    a.iter().zip(b).map(|(&x, &y)| T::lerp(x, y, t)).collect()
}

/// Render vertices to aim for: enough to round the silhouette and blend
/// colours smoothly without slowing frame updates.
const RENDER_VERTEX_BUDGET: usize = 400_000;

/// Camera around the globe (radius 1). Zoom is in altitude above the surface
/// and eases toward its target in log space, so each scroll notch moves the
/// same fraction of the way down whether in orbit or skimming the surface.
#[derive(Resource)]
pub struct Orbit {
    yaw: f32,
    pitch: f32,
    altitude: f32,
    target_altitude: f32,
    spin: bool,
    /// Easing back to the home view (Z or Home); any drag or scroll cancels.
    resetting: bool,
}

/// The starting view: tilted a little north, the whole globe in frame.
const HOME_PITCH: f32 = 0.3;
const HOME_ALTITUDE: f32 = 2.2;

const MIN_ALTITUDE: f32 = 0.004;
const MAX_ALTITUDE: f32 = 7.0;
/// Altitudes over which the view changes from globe to close-up.
const GLOBE_ALTITUDE: f32 = 2.0;
const CLOSE_ALTITUDE: f32 = 0.03;

impl Orbit {
    /// 0 at globe view, 1 close to the surface.
    fn closeness(&self) -> f32 {
        let t = (GLOBE_ALTITUDE / self.altitude).ln() / (GLOBE_ALTITUDE / CLOSE_ALTITUDE).ln();
        t.clamp(0.0, 1.0)
    }
}

/// Relief exaggeration shown at this zoom: the globe view is nearly true to
/// scale (a round planet); close up, relief is exaggerated by the full knob.
pub fn shown_exaggeration(base: f32, orbit: &Orbit) -> f32 {
    let t = orbit.closeness();
    base * (0.15 + 0.85 * t * t)
}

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

/// How often a new forecast is started (one runs at a time).
const FORECAST_EVERY: Duration = Duration::from_secs(4);

/// Starting game speed, Myr per second.
const DEFAULT_MYR_PER_S: f64 = 1.0;
const MIN_TARGET_MYR_S: f64 = 0.05;
/// Doubling past this runs unthrottled.
const MAX_TARGET_MYR_S: f64 = 64.0;

fn run_sim(level: u32, mut seed: u32, rx: mpsc::Receiver<Command>, out: Arc<Mutex<Option<Frame>>>) {
    let mut world = World::new(level, seed, Params::default());
    let dt = 1e5;
    let (mut paused, mut layer) = (false, Layer::Terrain);
    // Game speed: simulated time per real second. The physics step stays
    // `dt`; the loop runs steps as they fall due.
    let mut target_myr_s = DEFAULT_MYR_PER_S;
    let (mut due, mut clock) = (0.0f64, Instant::now());
    let mut show_tree = false;
    // Forecasts run on their own thread and thread pool, so the live
    // planet keeps its pace. Each request carries a generation so results
    // from before a restart are dropped.
    let fparams = sim::forecast::ForecastParams::default();
    let (req_tx, req_rx) = mpsc::channel::<(World, u64, u64)>();
    let (res_tx, res_rx) = mpsc::channel::<(sim::forecast::Forecast, u64)>();
    {
        let fparams = fparams.clone();
        thread::spawn(move || {
            let threads = (std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) / 2).max(2);
            let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().expect("forecast pool");
            while let Ok((w, seed, generation)) = req_rx.recv() {
                let f = pool.install(|| sim::forecast::run(&w, &fparams, seed));
                if res_tx.send((f, generation)).is_err() {
                    return;
                }
            }
        });
    }
    let (mut generation, mut forecast_seed) = (0u64, 0x5eed_f04e_ca57u64);
    let mut forecast: Option<sim::forecast::Forecast> = None;
    let mut forecasting = false;
    let mut last_request = Instant::now() - Duration::from_secs(60);
    let mut history: Vec<sim::forecast::Probe> = vec![world.probe()];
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
                        Command::Speed(f) => {
                            target_myr_s = if target_myr_s.is_infinite() {
                                if f < 1.0 { MAX_TARGET_MYR_S } else { f64::INFINITY }
                            } else {
                                let t = (target_myr_s * f).max(MIN_TARGET_MYR_S);
                                if t > MAX_TARGET_MYR_S { f64::INFINITY } else { t }
                            };
                        }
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
                            (generation, forecast, history) = (generation + 1, None, vec![world.probe()]);
                        }
                        Command::Strike(d, comet) => world.strike(None, d, comet),
                        Command::ShowTree(on) => show_tree = on,
                        Command::CycleLife => {
                            let mut params = world.params.clone();
                            params.evolution.start = (params.evolution.start + 1) % 3;
                            params.sea_level_m = 0.0;
                            params.climate = sim::climate::ClimateParams::default();
                            seed = seed.wrapping_add(1);
                            world = World::new(level, seed, params);
                            (generation, forecast, history) = (generation + 1, None, vec![world.probe()]);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        let now = Instant::now();
        let elapsed = (now - clock).as_secs_f64();
        clock = now;
        if paused {
            due = 0.0;
            thread::sleep(Duration::from_millis(15));
        } else if target_myr_s.is_infinite() {
            world.step(dt);
            rate_steps += 1;
        } else {
            // Never bank more than a few steps, so a slow frame doesn't
            // trigger a burst to catch up.
            due = (due + target_myr_s * 1e6 / dt * elapsed).min(4.0);
            if due >= 1.0 {
                world.step(dt);
                due -= 1.0;
                rate_steps += 1;
            } else {
                thread::sleep(Duration::from_millis(2));
            }
        }
        // History for the fans, every quarter Myr, the last 200 Myr.
        if history.last().is_none_or(|p| world.time_yr / 1e6 - p.time_myr >= 0.25) {
            history.push(world.probe());
            let keep_from = world.time_yr / 1e6 - 200.0;
            if history.first().is_some_and(|p| p.time_myr < keep_from) {
                history.retain(|p| p.time_myr >= keep_from);
            }
        }
        // Forecasts: collect results; ask for a fresh one every few seconds
        // (and right after a change), one at a time.
        while let Ok((f, g)) = res_rx.try_recv() {
            forecasting = false;
            if g == generation {
                forecast = Some(f);
            }
        }
        if dirty {
            last_request = Instant::now() - Duration::from_secs(60);
        }
        if !forecasting && !paused && last_request.elapsed() >= FORECAST_EVERY {
            forecast_seed = forecast_seed.wrapping_add(0x9e37_79b9);
            if req_tx.send((world.clone(), forecast_seed, generation)).is_ok() {
                forecasting = true;
                last_request = Instant::now();
            }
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
                target_myr_s,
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
                life: life_data(&world),
                glow: sim::render::volcanic_glow(&world),
                tree: None,
                fan: Vec::new(),
                fan_labels: Vec::new(),
                forecast_from: forecast.as_ref().map(|f| f.start_myr),
                forecasting,
            };
            let mut frame = frame;
            (frame.fan, frame.fan_labels) = fan::draw(&history, forecast.as_ref(), world.probe(), fparams.horizon_myr);
            if show_tree {
                let (px, rows) = tree::draw(&world, ui::TREE_W, ui::TREE_H);
                frame.tree = Some(px);
                frame.life.tree_rows = rows;
            }
            *out.lock().expect("frame lock") = Some(frame);
        }
    }
}

fn life_data(world: &World) -> ui::LifeData {
    let life = &world.life;
    let t = life.totals;
    ui::LifeData {
        start: ["lifeless", "primordial", "modern"][world.params.evolution.start.min(2) as usize],
        alive: t.alive,
        ever: life.tree.len(),
        biomass: t.biomass,
        land: t.land_biomass,
        discovered: t.discovered,
        o2_bar: world.params.climate.o2_bar,
        ch4_ppm: world.params.climate.ch4_ppm,
        top: life
            .lineages
            .iter()
            .max_by(|a, b| a.biomass.total_cmp(&b.biomass))
            .map(|l| l.describe(&life.attractors)),
        events: life.events.iter().rev().take(9).rev().map(|e| (e.time_myr, e.kind, e.text.clone())).collect(),
        tree_rows: 0,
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
        .insert_resource(Orbit {
            yaw: 0.0,
            pitch: HOME_PITCH,
            altitude: HOME_ALTITUDE,
            target_altitude: HOME_ALTITUDE,
            spin: true,
            resetting: false,
        })
        .insert_resource(LevelArg(level))
        .insert_resource(Exaggeration(15.0))
        .insert_resource(DayNight::default())
        .add_systems(Startup, (effects::register_shaders, setup, ui::spawn_ui, moon::spawn_moon))
        .init_resource::<ui::Latest>()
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
            )
                .chain(),
        )
        .run();
}

#[derive(Resource)]
struct LevelArg(u32);

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<GlobeMaterial>>,
    mut glow_materials: ResMut<Assets<GlowMaterial>>,
    level: Res<LevelArg>,
) {
    let topology = sim::mesh::Mesh::icosphere(level.0);
    let refined = refine::refine(&topology, refine::factor_for(topology.len(), RENDER_VERTEX_BUDGET));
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

fn orbit_camera(
    mut orbit: ResMut<Orbit>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time>,
    globe: Res<Globe>,
    day: Res<DayNight>,
    mut camera: Query<(&mut Transform, &mut Projection), (With<Camera3d>, Without<Sun>)>,
    mut sun: Query<&mut Transform, (With<Sun>, Without<Camera3d>)>,
) {
    let dt = time.delta_secs();
    // Pan speed follows altitude, so a drag moves the ground under the cursor
    // about the same amount at any zoom.
    let pan = 0.005 * orbit.altitude.min(1.0).max(0.02);
    if buttons.pressed(MouseButton::Left) || scroll.delta.y != 0.0 {
        orbit.resetting = false;
    }
    if orbit.resetting {
        let ease = 1.0 - (-dt * 6.0).exp();
        orbit.pitch += (HOME_PITCH - orbit.pitch) * ease;
        if (orbit.pitch - HOME_PITCH).abs() < 1e-3 && (orbit.altitude / HOME_ALTITUDE - 1.0).abs() < 1e-3 {
            orbit.resetting = false;
        }
    }
    if buttons.pressed(MouseButton::Left) {
        orbit.yaw -= motion.delta.x * pan;
        orbit.pitch = (orbit.pitch + motion.delta.y * pan).clamp(-1.55, 1.55);
    } else if orbit.spin {
        orbit.yaw += dt * 0.05 * orbit.altitude.min(1.0);
    }
    if scroll.delta.y != 0.0 {
        orbit.target_altitude =
            (orbit.target_altitude * (-scroll.delta.y * 0.18).exp()).clamp(MIN_ALTITUDE, MAX_ALTITUDE);
    }
    // Ease toward the target in log space.
    let ease = 1.0 - (-dt * 8.0).exp();
    orbit.altitude = (orbit.altitude.ln() + (orbit.target_altitude.ln() - orbit.altitude.ln()) * ease).exp();

    let rot = Quat::from_rotation_y(orbit.yaw) * Quat::from_rotation_x(-orbit.pitch);
    let out = rot * Vec3::Z;
    let north = rot * Vec3::Y;
    // Altitude is above the shown ground under the camera.
    let ground = if globe.elevation.is_empty() {
        0.0
    } else {
        let sim_dir = [out.x as f64, -out.z as f64, out.y as f64];
        let c = globe.topology.nearest_fast(sim_dir) as usize;
        globe.shown_exaggeration / globe.radius_m * (globe.elevation[c] - globe.sea_level).max(0.0)
    };
    let eye = out * (1.0 + ground + orbit.altitude);
    // Close to the ground the view tilts up toward the horizon.
    let tilt = 1.2 * orbit.closeness().powf(1.5);
    let look = -out * tilt.cos() + north * tilt.sin();
    let up = north * tilt.cos() + out * tilt.sin();
    if let Ok((mut t, mut projection)) = camera.single_mut() {
        *t = Transform::from_translation(eye).looking_to(look, up);
        if let Projection::Perspective(p) = projection.as_mut() {
            p.near = (orbit.altitude * 0.02).clamp(1e-5, 0.1);
        }
    }
    // Day/night: the sun stays put and the planet turns under it. Otherwise
    // light comes from over the viewer's shoulder so the visible side is lit.
    let from = if day.on {
        day.sun_dir()
    } else {
        rot * Vec3::new(0.6, 0.5, 1.0)
    };
    if let Ok(mut t) = sun.single_mut() {
        *t = Transform::from_translation(from).looking_at(Vec3::ZERO, if from.cross(Vec3::Y).length() > 1e-3 { Vec3::Y } else { Vec3::X });
    }
}

/// A visual day and year. The simulation's steps are 100 kyr, so this cycle
/// is for looking at the planet, not part of the physics: the sun sweeps
/// round once per `day_seconds`, and its latitude swings through ±obliquity
/// once per `year_days` days.
#[derive(Resource)]
pub struct DayNight {
    on: bool,
    /// Sun longitude in the planet frame, radians.
    hour_angle: f32,
    /// Year phase, radians.
    season: f32,
    day_seconds: f32,
    year_days: f32,
    obliquity_deg: f32,
    /// −1 for retrograde spin.
    spin: f32,
}

impl Default for DayNight {
    fn default() -> Self {
        DayNight { on: true, hour_angle: 0.0, season: 0.0, day_seconds: 60.0, year_days: 8.0, obliquity_deg: 23.44, spin: 1.0 }
    }
}

impl DayNight {
    /// Direction toward the sun, Bevy world coordinates.
    fn sun_dir(&self) -> Vec3 {
        let dec = self.obliquity_deg.to_radians() * self.season.sin();
        let (c, s) = (dec.cos() as f64, dec.sin() as f64);
        let h = self.hour_angle as f64;
        to_bevy([c * h.cos(), c * h.sin(), s])
    }
}

fn advance_day(mut day: ResMut<DayNight>, time: Res<Time>, mut ambient: ResMut<GlobalAmbientLight>) {
    let dt = time.delta_secs();
    let turn = std::f32::consts::TAU * dt / day.day_seconds.max(1e-3);
    // A prograde planet turns east, so its sun moves west.
    day.hour_angle = (day.hour_angle - day.spin * turn).rem_euclid(std::f32::consts::TAU);
    day.season = (day.season + turn / day.year_days.max(1e-3)).rem_euclid(std::f32::consts::TAU);
    // Night is dim and bluish but still readable.
    let (color, brightness) =
        if day.on { (Color::srgb(0.55, 0.65, 1.0), 25.0) } else { (Color::WHITE, 80.0) };
    if ambient.brightness != brightness {
        ambient.brightness = brightness;
        ambient.color = color;
    }
}

/// sRGB component (0–1) to linear, which is what vertex colours expect.
fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// Rebuild the globe's shape when new elevation arrives or the zoom changes
/// the shown relief by more than a few percent.
fn reshape_globe(
    mut globe: ResMut<Globe>,
    exaggeration: Res<Exaggeration>,
    orbit: Res<Orbit>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    if globe.smooth.next_col.is_empty() {
        return;
    }
    let x = shown_exaggeration(exaggeration.0, &orbit);
    let last = globe.shown_exaggeration;
    let t = globe.smooth.blend_t();
    let zoomed = last <= 0.0 || (x / last - 1.0).abs() >= 0.03;
    // Rebuild when the blend has moved enough to see, or the relief scale
    // changed; always land exactly on the latest frame.
    let moved = (t - globe.smooth.shown_t).abs() >= 0.12 || (t >= 1.0 && globe.smooth.shown_t < 1.0);
    if !zoomed && !moved {
        return;
    }
    globe.shown_exaggeration = x;
    globe.smooth.shown_t = t;
    let sm = &globe.smooth;
    let col = lerp_vec(&sm.prev_col, &sm.next_col, t);
    let glow = lerp_vec(&sm.prev_glow, &sm.next_glow, t);
    let elev = lerp_vec(&sm.prev_elev, &sm.next_elev, t);
    let sea = sm.prev_sea + (sm.next_sea - sm.prev_sea) * t;

    let k = x / globe.radius_m;
    // The sea surface is the sphere; land stands above it.
    let height = globe.refined.blend(|i| [(elev[i] - sea).max(0.0)]);
    let positions: Vec<Vec3> =
        globe.refined.dir.iter().zip(&height).map(|(&p, h)| to_bevy(p) * (1.0 + k * h[0])).collect();
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for tri in &globe.refined.tris {
        let [a, b, c] = tri.map(|i| i as usize);
        let n = (positions[b] - positions[a]).cross(positions[c] - positions[a]);
        for i in [a, b, c] {
            normals[i] += n;
        }
    }
    let normals: Vec<[f32; 3]> = normals.iter().map(|n| n.normalize_or_zero().to_array()).collect();
    let colors = globe.refined.blend(|i| col[i]);
    let glow_colors = globe.refined.blend(|i| [glow[i], 0.0, 0.0, 1.0]);
    if let Some(mut mesh) = meshes.get_mut(&globe.mesh) {
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions.iter().map(|v| v.to_array()).collect::<Vec<_>>());
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals.clone());
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    }
    if let Some(mut mesh) = meshes.get_mut(&globe.glow_mesh) {
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions.iter().map(|v| (*v * 1.0004).to_array()).collect::<Vec<_>>());
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, glow_colors);
    }
    globe.elevation = elev;
    globe.sea_level = sea;
}

/// Height code for the globe shader: 0.5 at the coast, 1 at 6 km up, 0 at
/// 6 km down.
fn height_code(h: f32, sea: f32) -> f32 {
    0.5 + 0.5 * ((h - sea) / 6000.0).clamp(-1.0, 1.0)
}

fn apply_frame(
    link: Res<Link>,
    mut globe: ResMut<Globe>,
    mut flow: ResMut<FlowField>,
    mut shell: ResMut<AtmosphereShell>,
    mut glow: ResMut<NightGlow>,
    mut day: ResMut<DayNight>,
    mut latest: ResMut<ui::Latest>,
    ui_state: Res<ui::UiState>,
    mut images: ResMut<Assets<Image>>,
) {
    let Some(mut frame) = link.frame.lock().expect("frame lock").take() else { return };
    for &(k, v) in &frame.knobs {
        match k {
            "planet.obliquity" => day.obliquity_deg = v as f32,
            "planet.rotation" => day.spin = if v < 0.0 { -1.0 } else { 1.0 },
            _ => {}
        }
    }
    shell.day_night = day.on;
    glow.day_night = day.on;
    flow.wind = std::mem::take(&mut frame.wind);
    flow.current = std::mem::take(&mut frame.current);
    flow.land = std::mem::take(&mut frame.land);
    shell.pressure_bar = frame.pressure_bar as f32;
    // Blend in linear light so the in-between shades are right; alpha
    // carries the height code for the terrain shader.
    let elev = std::mem::take(&mut frame.elevation);
    let sea = frame.sea_level;
    let mut linear: Vec<[f32; 4]> = frame
        .colors
        .iter()
        .zip(&elev)
        .map(|(c, &h)| [srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2]), height_code(h, sea)])
        .collect();
    if frame.layer == Layer::Terrain {
        // The terrain shader paints the sea itself; give coastal sea cells
        // their land neighbours' colour so land colours run cleanly up to
        // the (fractal) coast instead of blending with water. Ice stays.
        let topo = &globe.topology;
        let source = linear.clone();
        for i in 0..topo.len() {
            let c = source[i];
            let bright = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2] > 0.45;
            if elev[i] > sea || bright {
                continue;
            }
            let (mut sum, mut k) = ([0.0f32; 3], 0.0);
            for &j in topo.neighbors(i) {
                let j = j as usize;
                if elev[j] > sea {
                    for d in 0..3 {
                        sum[d] += source[j][d];
                    }
                    k += 1.0;
                }
            }
            if k > 0.0 {
                linear[i] = [sum[0] / k, sum[1] / k, sum[2] / k, c[3]];
            }
        }
    }
    frame.colors = Vec::new();
    let g = std::mem::take(&mut frame.glow);
    if globe.elevation.is_empty() {
        globe.elevation = elev.clone();
        globe.sea_level = sea;
    }
    globe.smooth.push(linear, g, elev, sea);
    if let Some(px) = frame.tree.take() {
        ui::update_tree_image(&ui_state, &mut images, px);
    }
    ui::update_fan_image(&ui_state, &mut images, std::mem::take(&mut frame.fan));
    latest.0 = Some(frame);
}
