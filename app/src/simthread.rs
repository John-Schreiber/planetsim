//! The simulation thread: owns the planet, steps it at the target game
//! speed, runs forecasts on a separate pool, and publishes frames for the
//! viewer about ten times a second.

use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use bevy::prelude::Resource;
use sim::render::Layer;
use sim::{Params, World};

use crate::{fan, tree, ui};

pub(crate) enum KnobOp {
    Scale(f64),
    Add(f64),
}

pub(crate) enum Command {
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

pub(crate) struct Frame {
    pub(crate) time_myr: f64,
    pub(crate) seed: u32,
    pub(crate) sea_level: f32,
    pub(crate) elevation: Vec<f32>,
    pub(crate) colors: Vec<[f32; 3]>,
    pub(crate) stats: sim::Stats,
    pub(crate) plates: usize,
    pub(crate) steps_per_sec: f64,
    /// Target game speed, Myr per second (infinite = as fast as it runs).
    pub(crate) target_myr_s: f64,
    pub(crate) paused: bool,
    pub(crate) layer: Layer,
    pub(crate) knobs: Vec<(&'static str, f64)>,
    pub(crate) impacts: usize,
    /// Comet water as a global-equivalent layer, m.
    pub(crate) comet_water_m: f64,
    pub(crate) pressure_bar: f64,
    pub(crate) wind: Vec<[f32; 2]>,
    pub(crate) current: Vec<[f32; 2]>,
    pub(crate) land: Vec<bool>,
    pub(crate) co2: f64,
    pub(crate) outgassing: f64,
    pub(crate) weathering: f64,
    pub(crate) vigor: f64,
    pub(crate) life: ui::LifeData,
    /// Volcanic glow per cell, 0–1.
    pub(crate) glow: Vec<f32>,
    /// Tree-of-life pixels when the panel is open.
    pub(crate) tree: Option<Vec<u8>>,
    /// Forecast fan pixels and the numbers beside each row.
    pub(crate) fan: Vec<u8>,
    pub(crate) fan_labels: Vec<fan::RowLabel>,
    /// When the shown forecast split from the real timeline, and whether a
    /// new one is being computed.
    pub(crate) forecast_from: Option<f64>,
    pub(crate) forecasting: bool,
}

#[derive(Resource)]
pub(crate) struct Link {
    pub(crate) tx: mpsc::Sender<Command>,
    pub(crate) frame: Arc<Mutex<Option<Frame>>>,
}

pub(crate) const SHOWN_KNOBS: [&str; 7] = [
    "planet.rotation",
    "planet.co2",
    "planet.obliquity",
    "planet.solar_constant",
    "interior.plume_rate",
    "planet.ocean_volume",
    "planet.impact_rate",
];

/// How often a new forecast is started (one runs at a time).
pub(crate) const FORECAST_EVERY: Duration = Duration::from_secs(4);

/// Starting game speed, Myr per second.
pub(crate) const DEFAULT_MYR_PER_S: f64 = 1.0;

pub(crate) const MIN_TARGET_MYR_S: f64 = 0.05;

/// Doubling past this runs unthrottled.
pub(crate) const MAX_TARGET_MYR_S: f64 = 64.0;

/// A new planet from `params`; sea level is solved afresh.
fn fresh_world(level: u32, seed: u32, mut params: Params) -> World {
    params.sea_level_m = 0.0;
    World::new(level, seed, params)
}

pub(crate) fn run_sim(level: u32, mut seed: u32, rx: mpsc::Receiver<Command>, out: Arc<Mutex<Option<Frame>>>) {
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
                            world = fresh_world(level, seed, world.params.clone());
                            (generation, forecast, history) = (generation + 1, None, vec![world.probe()]);
                        }
                        Command::Strike(d, comet) => world.strike(None, d, comet),
                        Command::ShowTree(on) => show_tree = on,
                        Command::CycleLife => {
                            let mut params = world.params.clone();
                            params.evolution.start = (params.evolution.start + 1) % 3;
                            // The air is the biosphere's: start from Earth's again.
                            params.climate = sim::climate::ClimateParams::default();
                            seed = seed.wrapping_add(1);
                            world = fresh_world(level, seed, params);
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

pub(crate) fn life_data(world: &World) -> ui::LifeData {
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
