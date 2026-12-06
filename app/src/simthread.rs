//! The simulation thread: owns the planet, steps it at the target game
//! speed, runs forecasts on a separate pool, and publishes frames for the
//! viewer about ten times a second.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use bevy::prelude::Resource;
use sim::render::Layer;
use sim::{Params, World};
use sim_lore::encyclopedia::EncyclopediaExt;
use sim_lore::forecast::ForecastExt;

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
    /// Set a knob to a value, within its range (a drag in the knobs panel).
    KnobSet(&'static str, f64),
    /// Set a knob from typed text, with or without a unit (the knobs panel).
    KnobText(&'static str, String),
    /// Rebuild the planet with the current knobs; `true` = new seed.
    Restart(bool),
    /// One impact next step: where (sim coordinates; None = a random
    /// place), diameter in km, comet or not, already paid for (one body of
    /// a shower).
    Strike(Option<[f64; 3]>, f64, bool, bool),
    /// Pay for an action made of several commands (a meteor shower).
    Charge(rules::Action),
    /// Raise (+) or lower (−) the ground around a place: centre, radius m,
    /// height change at the centre m (`World::reshape`).
    Reshape([f64; 3], f64, f64),
    /// Start a mantle plume (hotspot) under a place, with a strength.
    Plume([f64; 3], f64),
    /// Thin out life around a place: centre, radius (radians), share
    /// removed at the centre.
    Cull([f64; 3], f64, f64),
    /// Set land alight: centre, radius (radians).
    Ignite([f64; 3], f64),
    /// Pick up the lineage most abundant at a place or, when already
    /// carrying one, plant it there: centre, radius (radians).
    Carry([f64; 3], f64),
    /// Put down what is carried without planting it.
    Drop,
    /// Describe a place in the inspect panel (None closes it).
    Inspect(Option<[f64; 3]>),
    /// Describe the place under the pointer for the status line (None:
    /// off the planet).
    Hover(Option<[f64; 3]>),
    /// Open the field-guide page of the lineage at this tree node.
    FieldGuide(u32),
    /// Open a field-guide page (`guide.rs`).
    Page(sim_lore::encyclopedia::Topic),
    /// Search the field guide (`search.rs`).
    Search(String),
    /// Draw a living species' range on the globe, or stop (`guide.rs`).
    ShowRange(Option<u32>),
    /// Cut a focus patch at a place (None: drop it; `patchview.rs`).
    FocusPatch(Option<crate::patchview::Focus>),
    /// Show a notice (from the UI thread).
    Notice(String),
    /// Draw the tree of life into each frame.
    ShowTree(bool),
    /// The tree as clade bands (true) or lineage rows.
    TreeClades(bool),
    /// Open an order of the clade view into its families, or close it.
    TreeExpand(u32),
    /// Save the planet: to `saves/quick.psnap` (false) or a new file named
    /// by seed and time (true).
    Save(bool),
    /// Load the quick save.
    LoadQuick,
    /// Save the planet as a scenario in `scenarios/<folder>/` (exact
    /// snapshot plus editable rasters): name, description.
    SaveScenario(String, String),
    /// Open a scenario folder or a save (the scenario menu).
    Open(Start),
}

/// How the planet starts.
#[derive(Clone, Debug)]
pub(crate) enum Start {
    /// Generate one: mesh level and seed.
    Generate(u32, u32),
    /// Build a scenario folder (`scenarios/<name>/`).
    Scenario(PathBuf),
    /// Load a `.psnap` save.
    Load(PathBuf),
}

/// The scenario a bare `app LEVEL SEED` starts, at that level and seed.
pub(crate) const DEFAULT_SCENARIO: &str = "generated-modern";

/// Repository folders for saves and scenarios.
pub(crate) fn repo_dir(name: &str) -> PathBuf {
    let app = Path::new(env!("CARGO_MANIFEST_DIR"));
    app.parent().unwrap_or(app).join(name)
}

/// Build the starting planet, or explain why not. Also says whether the
/// world is new (it then needs its own traits and bodies, `new_life`) or
/// restored exactly (a save, or a scenario's snapshot).
fn open(start: &Start) -> Result<(World, String, bool), String> {
    use sim::scenario::Opened;
    match start {
        Start::Generate(level, seed) => {
            // The default generated scenario at this level and seed; Earth
            // defaults if it's missing.
            let dir = repo_dir("scenarios").join(DEFAULT_SCENARIO);
            let Ok(mut s) = sim::scenario::Scenario::read(&dir) else {
                return Ok((World::new(*level, *seed, Params::default()), String::new(), true));
            };
            (s.manifest.level, s.manifest.seed) = (*level, *seed);
            let (world, _) = s.build().map_err(|e| format!("scenario {}: {e}", dir.display()))?;
            Ok((world, String::new(), true))
        }
        Start::Scenario(dir) => {
            let scenario = sim::scenario::Scenario::read(dir).map_err(|e| format!("scenario: {e}"))?;
            let name = scenario.manifest.name.clone();
            let (world, how) = scenario.open().map_err(|e| format!("scenario {name}: {e}"))?;
            let mut note = format!("opened scenario \"{name}\" (level {})", world.mesh.level);
            let report = match how {
                Opened::Exact => return Ok((world, note + ", exactly as saved", false)),
                Opened::Built(r) => r,
                Opened::Rebuilt(why, r) => {
                    note += &format!("\nits snapshot can't be read ({why}): built from its maps, with new life");
                    r
                }
            };
            if let Some(r) = report {
                note += &format!("\n{r}");
            }
            Ok((world, note, true))
        }
        Start::Load(path) => {
            let world = World::load(path).map_err(|e| format!("load {}: {e}", path.display()))?;
            let note = format!("loaded {} ({:.1} Myr, level {})", path.display(), world.time_yr / 1e6, world.mesh.level);
            Ok((world, note, false))
        }
    }
}

/// Save `world` as a scenario under `scenarios/`, in a new folder named
/// after it (never over an existing one). Returns the note to show.
fn save_scenario(world: &World, name: &str, description: &str) -> String {
    let root = repo_dir("scenarios");
    let base = sim::scenario::folder_name(name);
    let mut dir = root.join(&base);
    let mut n = 2;
    while dir.exists() {
        dir = root.join(format!("{base}-{n}"));
        n += 1;
    }
    match sim::scenario::save(world, &dir, name.trim(), description.trim()) {
        Ok(_) => format!("saved scenario \"{}\" to {}", name.trim(), dir.display()),
        Err(e) => format!("saving scenario failed: {e}"),
    }
}

/// Pay for a player action from the ledger, at the rules' price.
fn charge(world: &mut World, rules: &rules::Rules, a: &rules::Action, what: &str) -> Result<(), String> {
    let myr = world.time_yr / 1e6;
    match rules.cost(a, &rules_world(world)) {
        None => Err(format!("the rules don't allow {what}")),
        Some(c) if world.ledger.spend(myr, c, what) => Ok(()),
        Some(c) => Err(format!("{what} costs {c:.0} credits; you have {:.0}", world.ledger.credits)),
    }
}

/// Note a refused action (shown once per message every few seconds, so a
/// held brush doesn't flood the notices).
fn refuse(refusal: &mut Option<String>, m: String) {
    *refusal = Some(m);
}

/// Income for the steps just run, and bonuses for milestones newly reached.
/// Returns the income rate (credits per Myr) and notes for the bonuses paid.
/// The world as the rules see it (also kept in `RULES_WORLD` for the
/// price shown before acting).
fn rules_world(world: &World) -> rules::World {
    use sim::evolution::innov::MULTICELLULAR;
    let life = &world.life;
    let t = life.totals;
    let complex = life.lineages.iter().filter(|l| l.biomass > 0.0 && l.innov & sim::traits::bit(MULTICELLULAR) != 0).count();
    let w = rules::World {
        myr: world.time_yr / 1e6,
        biomass: t.biomass,
        alive: t.alive as f64,
        complex: complex as f64,
        temperature_c: world.climate.global_mean_c,
        o2_bar: world.params.climate.o2_bar.get(),
        co2_ppm: world.params.climate.co2_ppm(),
        land_biomass: t.land_biomass,
        fire: t.fire,
        tool_users: t.tool_users,
    };
    if let Ok(mut shared) = RULES_WORLD.lock() {
        *shared = w;
    }
    w
}

/// The world as the rules last saw it, for pricing on the UI thread.
pub(crate) static RULES_WORLD: std::sync::Mutex<rules::World> = std::sync::Mutex::new(rules::World {
    myr: 0.0,
    biomass: 0.0,
    alive: 0.0,
    complex: 0.0,
    temperature_c: 0.0,
    o2_bar: 0.0,
    co2_ppm: 0.0,
    land_biomass: 0.0,
    fire: 0.0,
    tool_users: 0.0,
});

fn credit(world: &mut World, rules: &rules::Rules, dt_myr: f64) -> (f64, Vec<String>) {
    let mut notes = Vec::new();
    let w = rules_world(world);
    let rate = rules.income(&w);
    world.ledger.earn(rate * dt_myr);
    let reached = world.life.reached.len() as u32;
    while world.ledger.milestones_paid < reached {
        let r = &world.life.reached[world.ledger.milestones_paid as usize];
        let m = &sim::milestones::milestones()[r.milestone as usize];
        let bonus = rules.bonus(&rules::Milestone { slug: m.key.clone(), myr: r.time_myr });
        let myr = r.time_myr;
        if bonus > 0.0 {
            world.ledger.reward(myr, bonus, &m.title);
            notes.push(format!("{}: +{bonus:.0} credits", m.title));
        }
        world.ledger.milestones_paid += 1;
    }
    // First appearances of any trait (`rules.discovery`), in table order.
    let new = world.life.discovered & !world.ledger.discoveries_paid;
    if new != 0 {
        let myr = world.time_yr / 1e6;
        for k in 0..world.life.table().len() {
            if new & sim::traits::bit(k) == 0 {
                continue;
            }
            let spec = world.life.spec(k);
            let d = rules::Discovery { slug: spec.slug.clone(), name: spec.name.clone(), generated: spec.generated, myr };
            let pay = rules.discovery(&d);
            if pay > 0.0 {
                let what = format!("first {}", spec.name);
                world.ledger.reward(myr, pay, &what);
                notes.push(format!("{what}: +{pay:.0} credits"));
            }
        }
        world.ledger.discoveries_paid |= new;
    }
    (rate, notes)
}

/// How many traits the rules make for a new world.
const WORLD_TRAITS: u32 = 16;

/// Give a newly made world its own traits (`rules.traits` in
/// rules/life.luau), once. Saves already carry theirs, so this is never
/// called on a loaded world. Returns notes for the player.
fn new_life(world: &mut World, rules: &rules::Rules) -> Vec<String> {
    let ctx = world.life_context(WORLD_TRAITS);
    let mut notes = match rules.generate::<_, Vec<sim::traits::TraitRow>>("traits", &ctx, world.seed as u64 ^ 0x7ea1_7500) {
        Ok(None) => Vec::new(),
        Ok(Some(rows)) => {
            let mut notes = world.add_generated_traits(&rows);
            let made: Vec<String> = world.life.generated.iter().map(|t| t.name.clone()).collect();
            if !made.is_empty() {
                notes.insert(0, format!("this world's own traits: {}", made.join(", ")));
            }
            notes
        }
        Err(e) => vec![format!("rules: {e}")],
    };
    notes.extend(new_bodies(world, rules));
    notes
}

/// How many body plans of its own a new world asks for.
const WORLD_BODIES: u32 = 6;

/// Give a newly made world its own body plans and trait marks for the
/// plates (`rules.bodies` in rules/bodies.luau), after its traits.
fn new_bodies(world: &mut World, rules: &rules::Rules) -> Vec<String> {
    let ctx = world.body_context(WORLD_BODIES);
    match rules.generate::<_, sim::bodies::WorldBodies>("bodies", &ctx, world.seed as u64 ^ 0xb0d1_e500) {
        Ok(None) => Vec::new(),
        Ok(Some(b)) => world.add_bodies(b),
        Err(e) => vec![format!("rules: {e}")],
    }
}

/// Scenario folders (those with a manifest), sorted by name.
pub(crate) fn scenario_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(repo_dir("scenarios"))
        .map(|it| it.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.join("scenario.toml").is_file()).collect())
        .unwrap_or_default();
    dirs.sort();
    dirs
}

pub(crate) struct Frame {
    pub(crate) time_myr: f64,
    /// The player's credits, and what the planet pays now, per Myr.
    pub(crate) credits: f64,
    pub(crate) income_myr: f64,
    /// The longest period at which the simulation changes the surface in
    /// bursts (plate steps; climate, life and coasts every few steps), Myr.
    /// The viewer averages over it so landforms change at an even rate.
    pub(crate) burst_myr: f64,
    pub(crate) seed: u32,
    pub(crate) sea_level: f32,
    pub(crate) elevation: Vec<f32>,
    pub(crate) colors: Vec<[f32; 3]>,
    pub(crate) stats: sim::Stats,
    pub(crate) plates: usize,
    pub(crate) steps_per_sec: f64,
    /// Target game speed, Myr per second (infinite = as fast as it runs).
    pub(crate) target_myr_s: f64,
    /// The player's factor on the automatic pace (1 = as set by life).
    pub(crate) pace_bias: f64,
    /// The camera's factor on it (1 at the home view, less zoomed in).
    pub(crate) view_factor: f64,
    pub(crate) paused: bool,
    pub(crate) layer: Layer,
    pub(crate) knobs: Vec<(&'static str, f64)>,
    pub(crate) impacts: usize,
    /// Comet water as a global-equivalent layer, m.
    pub(crate) comet_water_m: f64,
    pub(crate) pressure_bar: f64,
    /// Dust in the air column, g/m² (wind-blown and impact).
    pub(crate) dust_g_m2: f64,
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
    /// Coast weights per cell: sand, rock, mud, ice (0–1).
    pub(crate) coast: Vec<[f32; 4]>,
    /// Life's marks per cell: plant cover, canopy, sea bloom, lights (0–1;
    /// `sim::render::life_fields`).
    pub(crate) life_cells: Vec<[f32; 4]>,
    /// Wildfire activity per cell, 0–1 (`sim::render::wildfire`).
    pub(crate) fire_cells: Vec<f32>,
    /// Climate per cell for the weather and waves: wind east, wind north
    /// (m/s), precipitation (m/yr), temperature (°C).
    pub(crate) climate_cells: Vec<[f32; 4]>,
    /// What the ground is made of, per cell: words A–D of
    /// `sim::ground::ground_words` (land only; zero at sea).
    pub(crate) ground_cells: Vec<[[f32; 4]; 4]>,
    /// Animals per life region, for the specks (`sim::render::fauna`).
    pub(crate) fauna: Vec<sim::render::FaunaSpot>,
    /// River reaches: cell, downstream cell, strength (`sim::render::rivers`).
    pub(crate) rivers: Vec<(u32, u32, f32)>,
    /// Forecast fan and sparkline pixels, and the numbers beside each row.
    pub(crate) fan: Vec<u8>,
    pub(crate) spark: Vec<u8>,
    pub(crate) fan_labels: Vec<fan::RowLabel>,
    /// When the shown forecast split from the real timeline, and whether a
    /// new one is being computed.
    pub(crate) forecast_from: Option<f64>,
    pub(crate) forecasting: bool,
    /// Wall time of the last forecast, s.
    pub(crate) forecast_secs: Option<f64>,
    /// Simulation cost per step since the previous frame, by phase.
    pub(crate) step_ms: sim::world::Timings,
    /// Icosphere level of the planet's mesh (saves and scenarios carry their own).
    pub(crate) level: u32,
    /// Messages for the player (saves, loads, errors), newest last, with ids.
    pub(crate) notices: Vec<(u64, String)>,
}

/// The lineage the player is carrying, if any. Shared directly rather than
/// in `Frame`: frames reach the panels a playback period late, and tool
/// feedback should be immediate.
pub(crate) static CARRYING: Mutex<Option<String>> = Mutex::new(None);

#[derive(Resource)]
pub(crate) struct Link {
    pub(crate) tx: mpsc::Sender<Command>,
}


/// How often a new forecast is started (one runs at a time).
pub(crate) const FORECAST_EVERY: Duration = Duration::from_secs(6);

/// The player's factor on the automatic pace: `[` and `]` halve and double
/// it within these bounds; doubling past the top runs unthrottled.
const MIN_PACE_BIAS: f64 = 1.0 / 64.0;
const MAX_PACE_BIAS: f64 = 64.0;
/// Time for the pace to settle on a new target, seconds.
const PACE_EASE_S: f64 = 3.0;
/// Time for the zoom factor to settle, seconds.
const VIEW_EASE_S: f64 = 1.0;

/// The camera's time factor (f32 bits), written by the camera every frame.
pub(crate) static VIEW_TIME: AtomicU32 = AtomicU32::new(1.0f32.to_bits());

/// Time slows as the camera zooms in: up close you see a small patch of
/// ground, and it shouldn't heave under the camera. Full pace at the home
/// view or further out, about ¼ at 1,300 km up, 1/30 near the ground.
pub(crate) fn view_time(altitude: f32) -> f32 {
    (altitude / crate::camera::HOME_ALTITUDE).powf(0.6).clamp(0.03, 1.0)
}

/// Per-cell climate for the globe's weather and waves (see `Frame::climate_cells`).
fn climate_cells(world: &World) -> Vec<[f32; 4]> {
    let c = &world.climate;
    (0..c.wind.len())
        .map(|i| {
            [
                c.wind[i][0] as f32,
                c.wind[i][1] as f32,
                c.precip_m_yr.get(i).copied().unwrap_or(0.0) as f32,
                c.temperature_c.get(i).copied().unwrap_or(0.0) as f32,
            ]
        })
        .collect()
}

/// Game speed (Myr per second) set by how far life has come: fast through
/// deep time while the planet is barren or microbial, slowing as life
/// spreads and grows more complex, so there is time to watch it. Each
/// milestone slows the clock by its factor in proportion to how much of the
/// biomass has reached it (fully at the given share).
pub(crate) fn life_pace(world: &World) -> f64 {
    use sim::evolution::innov::{FLIGHT, MULTICELLULAR};
    use sim::traits::bit;
    let life = &world.life;
    let t = life.totals;
    if t.alive == 0 || t.biomass <= 0.0 {
        return 4.0;
    }
    let share_with = |b: sim::traits::Mask| life.lineages.iter().filter(|l| l.innov & b != 0).map(|l| l.biomass).sum::<f64>() / t.biomass;
    // (share of biomass, share at which the milestone counts fully, factor)
    let milestones = [
        (t.oxygenic / t.biomass, 0.2, 0.5),
        (share_with(bit(MULTICELLULAR)), 0.1, 0.5),
        (t.land_biomass / t.biomass, 0.2, 0.5),
        (share_with(bit(FLIGHT)), 0.02, 0.7),
        (t.tool_users / t.biomass, 0.01, 0.3),
    ];
    milestones.iter().fold(2.0, |pace, &(share, full, factor): &(f64, f64, f64)| {
        pace * factor.powf((share / full).clamp(0.0, 1.0))
    })
}

/// Average cost per step between two snapshots of the world's timings.
fn per_step(now: &sim::world::Timings, before: &sim::world::Timings, steps: u32) -> sim::world::Timings {
    let n = steps.max(1);
    let d = |a: Duration, b: Duration| a.saturating_sub(b) / n;
    sim::world::Timings {
        crust: d(now.crust, before.crust),
        surface: d(now.surface, before.surface),
        isostasy: d(now.isostasy, before.isostasy),
        tectonics: d(now.tectonics, before.tectonics),
        climate: d(now.climate, before.climate),
        life: d(now.life, before.life),
        routing: d(now.routing, before.routing),
        climate_parts: sim::world::ClimateParts {
            carbon: d(now.climate_parts.carbon, before.climate_parts.carbon),
            basin: d(now.climate_parts.basin, before.climate_parts.basin),
            grid: d(now.climate_parts.grid, before.climate_parts.grid),
            water: d(now.climate_parts.water, before.climate_parts.water),
            fertility: d(now.climate_parts.fertility, before.climate_parts.fertility),
        },
    }
}

/// Show a notice right away, during a long load, by updating the waiting
/// frame if there is one (the viewer keeps drawing meanwhile).
fn publish_notice(out: &Arc<Mutex<Option<Frame>>>, notices: &[(u64, String)]) {
    if let Some(f) = out.lock().expect("frame slot").as_mut() {
        f.notices = notices.to_vec();
    }
}

/// Coast weights for the shader: sand (beach, dunes, barrier), rock
/// (cliffs), mud (delta, tidal flats, marsh, mangroves), ice.
fn coast_weights(world: &World) -> Vec<[f32; 4]> {
    let s = &world.coast.scores;
    if s.len() != world.mesh.len() {
        return vec![[0.0; 4]; world.mesh.len()];
    }
    s.iter()
        .map(|c| [c[0].max(c[1]).max(c[2]), c[3], c[4].max(c[5]).max(c[6]).max(c[7]), c[9]])
        .collect()
}

/// A new planet from `params`; sea level is solved afresh.
fn fresh_world(level: u32, seed: u32, mut params: Params) -> World {
    params.sea_level_m = 0.0;
    World::new(level, seed, params)
}

/// Background threads run below the render thread, so a busy machine slows
/// the simulation rather than the view. Forecasts are the most expendable.
#[derive(Clone, Copy)]
pub(crate) enum Background {
    Simulation,
    Forecast,
}

pub(crate) fn lower_priority(kind: Background) {
    use thread_priority::{ThreadPriority, ThreadPriorityValue, set_current_thread_priority};
    let priority = match kind {
        Background::Simulation => ThreadPriorityValue::try_from(30u8).map(ThreadPriority::Crossplatform).unwrap_or(ThreadPriority::Min),
        Background::Forecast => ThreadPriority::Min,
    };
    // Best effort: failing to lower a priority is harmless.
    let _ = set_current_thread_priority(priority);
}

/// A rayon pool whose threads all run at a background priority.
pub(crate) fn background_pool(threads: usize, kind: Background) -> rayon::ThreadPool {
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .start_handler(move |_| lower_priority(kind))
        .build()
        .expect("background pool")
}

pub(crate) fn cores() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4)
}

/// Run the simulation thread. The planet steps in its own rayon pool, and
/// forecasts in another, so neither queues ahead of the render thread's
/// parallel work in the global pool (that stalled frames for ~70 ms).
pub(crate) fn run_sim(start: Start, rx: mpsc::Receiver<Command>, out: Arc<Mutex<Option<Frame>>>) {
    let threads = cores().saturating_sub(cores() / 4 + 2).max(2);
    lower_priority(Background::Simulation);
    let pool = background_pool(threads, Background::Simulation);
    pool.install(move || run_sim_in_pool(start, rx, out));
}

fn run_sim_in_pool(start: Start, rx: mpsc::Receiver<Command>, out: Arc<Mutex<Option<Frame>>>) {
    let mut notices: Vec<(u64, String)> = Vec::new();
    let mut notice_id = 0u64;
    let mut notify = |notices: &mut Vec<(u64, String)>, text: String| {
        notice_id += 1;
        notices.push((notice_id, text));
        if notices.len() > 6 {
            notices.remove(0);
        }
    };
    // The game's rules (rules/*.luau), reloaded when a file changes. Loaded
    // first: a new world asks them for its own traits.
    let mut rules = rules::Rules::load(repo_dir("rules"));
    let (mut world, note, fresh) = match open(&start) {
        Ok(w) => w,
        Err(e) => {
            let (w, _, _) = open(&Start::Generate(6, 1)).expect("generated planet");
            (w, format!("{e} — started a generated planet instead"), true)
        }
    };
    if !note.is_empty() {
        notify(&mut notices, note);
    }
    // PLANETSIM_CREDITS=n: start with n credits (testing, the demo script).
    if let Some(c) = std::env::var("PLANETSIM_CREDITS").ok().and_then(|v| v.parse::<f64>().ok()) {
        world.ledger.credits = c;
    }
    let mut seed = world.seed;
    if fresh {
        for n in new_life(&mut world, &rules) {
            notify(&mut notices, n);
        }
    }
    let mut rules_clock = Instant::now();
    let mut refusal: Option<String> = None;
    let mut income_myr = 0.0f64;
    let mut last_refusal = (Instant::now() - Duration::from_secs(60), String::new());
    if let Some(e) = &rules.error {
        notify(&mut notices, format!("rules: {e}"));
    }
    let dt = 1e5;
    // The frame bench holds the world still (`bench.rs`).
    let (mut paused, mut layer) = (crate::bench::active(), Layer::Terrain);
    // Game speed: simulated time per real second. The physics step stays
    // `dt`; the loop runs steps as they fall due. It follows life's pace
    // (eased), times the player's bias.
    let (mut pace, mut pace_bias, mut unthrottled) = (life_pace(&world), 1.0f64, false);
    let mut view_factor = 1.0f64;
    let mut target_myr_s;
    let (mut due, mut clock) = (0.0f64, Instant::now());
    let mut show_tree = false;
    // Clade view, and the orders opened into families.
    let mut tree_clades = false;
    let mut tree_version: u64 = 0;
    let mut expanded: Vec<u32> = Vec::new();
    // A lineage the player has picked up: tree node and name.
    let mut carrying: Option<(u32, String)> = None;
    // The place shown in the inspect panel.
    let mut inspecting: Option<[f64; 3]> = None;
    // The place under the pointer (status line).
    let mut hovering: Option<[f64; 3]> = None;
    // Field-guide cards built so far (the app uploads each plate once).
    let mut guide_version: u64 = 0;
    // Forecasts run on their own thread and thread pool, so the live
    // planet keeps its pace. Each request carries a generation so results
    // from before a restart are dropped.
    let fparams = sim_lore::forecast::ForecastParams::default();
    // Each request carries its own settings: the branch count follows the
    // achieved pace (`ForecastParams::branches_at`).
    let (req_tx, req_rx) = mpsc::channel::<(World, sim_lore::forecast::ForecastParams, u64, u64)>();
    let (res_tx, res_rx) = mpsc::channel::<(sim_lore::forecast::Forecast, u64, f64)>();
    {
        thread::spawn(move || {
            let threads = (cores() / 4).max(2);
            lower_priority(Background::Forecast);
            let pool = background_pool(threads, Background::Forecast);
            while let Ok((w, fparams, seed, generation)) = req_rx.recv() {
                let t = Instant::now();
                let f = pool.install(|| sim_lore::forecast::run(&w, &fparams, seed));
                if res_tx.send((f, generation, t.elapsed().as_secs_f64())).is_err() {
                    return;
                }
            }
        });
    }
    let (mut generation, mut forecast_seed) = (0u64, 0x5eed_f04e_ca57u64);
    let mut forecast: Option<sim_lore::forecast::Forecast> = None;
    let mut forecasting = false;
    let mut forecast_secs: Option<f64> = None;
    // Wall time per branch of the last ensemble, s.
    let mut secs_per_branch: Option<f64> = None;
    // Per-step cost between frames, from the world's accumulated timings.
    let (mut last_timings, mut steps_since_frame) = (world.timings, 0u32);
    let mut step_ms = sim::world::Timings::default();
    let mut last_request = Instant::now() - Duration::from_secs(60);
    let mut history: Vec<sim_lore::forecast::Probe> = vec![world.probe()];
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
                            if unthrottled {
                                unthrottled = f >= 1.0;
                            } else if pace_bias * f > MAX_PACE_BIAS {
                                unthrottled = true;
                            } else {
                                pace_bias = (pace_bias * f).max(MIN_PACE_BIAS);
                            }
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
                        Command::KnobSet(key, v) => {
                            if let Some(k) = sim::knobs::all_knobs().find(|k| k.key == key) {
                                let _ = world.params.set_knob(key, v.clamp(k.min, k.max));
                            }
                        }
                        Command::KnobText(key, text) => {
                            if let Err(e) = world.params.set_knob_text(key, &text) {
                                notify(&mut notices, format!("{text:?}: {e}"));
                            }
                        }
                        Command::Restart(new_seed) => {
                            if new_seed {
                                seed = seed.wrapping_add(1);
                            }
                            world = fresh_world(world.mesh.level, seed, world.params.clone());
                            for n in new_life(&mut world, &rules) {
                                notify(&mut notices, n);
                            }
                            (generation, forecast, history) = (generation + 1, None, vec![world.probe()]);
                        }
                        Command::Strike(pos, d, comet, true) => world.strike(pos, d, comet),
                        Command::Strike(pos, d, comet, false) => {
                            let kind = if comet { "comet" } else { "impact" };
                            let a = rules::Action { kind: kind.into(), size_km: d, ..Default::default() };
                            match charge(&mut world, &rules, &a, &format!("a {d:.0} km {kind}")) {
                                Ok(()) => world.strike(pos, d, comet),
                                Err(m) => refuse(&mut refusal, m),
                            }
                        }
                        Command::Charge(a) => {
                            let what = a.kind.clone();
                            if let Err(m) = charge(&mut world, &rules, &a, &what) {
                                refuse(&mut refusal, m);
                            }
                        }
                        Command::Reshape(pos, radius_m, dh) => {
                            let kind = if dh >= 0.0 { "raise" } else { "lower" };
                            let a = rules::Action { kind: kind.into(), size_km: radius_m / 1000.0, strength: dh, ..Default::default() };
                            match charge(&mut world, &rules, &a, &format!("{kind} ground")) {
                                Ok(()) => {
                                    world.reshape(pos, radius_m, dh);
                                }
                                Err(m) => refuse(&mut refusal, m),
                            }
                        }
                        Command::Plume(pos, strength) => {
                            let a = rules::Action { kind: "plume".into(), strength, ..Default::default() };
                            match charge(&mut world, &rules, &a, "a mantle plume") {
                                Ok(()) => world.add_plume(pos, strength),
                                Err(m) => refuse(&mut refusal, m),
                            }
                        }
                        Command::Ignite(pos, radius) => {
                            let km = radius * world.params.radius_m / 1000.0;
                            let a = rules::Action { kind: "ignite".into(), size_km: km, strength: 1.0, ..Default::default() };
                            match charge(&mut world, &rules, &a, "a wildfire") {
                                Ok(()) => {
                                    if world.ignite(pos, radius) <= 0.0 {
                                        notify(&mut notices, "nothing here will burn".into());
                                    }
                                }
                                Err(m) => refuse(&mut refusal, m),
                            }
                        }
                        Command::Cull(pos, radius, share) => {
                            let km = radius * world.params.radius_m / 1000.0;
                            let a = rules::Action { kind: "cull".into(), size_km: km, strength: share, ..Default::default() };
                            match charge(&mut world, &rules, &a, "a cull") {
                                Ok(()) => {
                                    world.life.cull(pos, radius, share);
                                }
                                Err(m) => refuse(&mut refusal, m),
                            }
                        }
                        Command::Carry(pos, radius) => match carrying.take() {
                            None => match world.life.lineage_at(pos) {
                                Some((node, name)) => {
                                    notify(&mut notices, format!("picked up {name}: J again to plant it"));
                                    carrying = Some((node, name));
                                }
                                None => notify(&mut notices, "nothing lives here to pick up".into()),
                            },
                            Some((node, name)) => {
                                let a = rules::Action { kind: "carry".into(), ..Default::default() };
                                match charge(&mut world, &rules, &a, &format!("planting {name}")) {
                                    Err(m) => {
                                        refuse(&mut refusal, m);
                                        carrying = Some((node, name));
                                    }
                                    Ok(()) => match world.life.plant(node, pos, radius, 0.3) {
                                        Some(_) => notify(&mut notices, format!("planted {name}")),
                                        None => notify(&mut notices, format!("{name} died out before it could be planted")),
                                    },
                                }
                            }
                        },
                        Command::FocusPatch(at) => crate::patchview::request(Some(&world), at),
                        Command::FieldGuide(_) | Command::Page(_) => {
                            let topic = match cmd {
                                Command::FieldGuide(node) => sim_lore::encyclopedia::Topic::Lineage(node),
                                Command::Page(t) => t,
                                _ => unreachable!(),
                            };
                            guide_version += 1;
                            match crate::guide::build_page(&world, topic, guide_version) {
                                Some(g) => {
                                    if let Ok(mut slot) = crate::guide::GUIDE.lock() {
                                        *slot = Some(g);
                                    }
                                }
                                None => notify(&mut notices, "nothing in the field guide on that".into()),
                            }
                        }
                        Command::Search(q) => {
                            guide_version += 1;
                            let hits = world.life.search(&q, crate::search::HITS);
                            if let Ok(mut slot) = crate::search::FOUND.lock() {
                                *slot = Some((guide_version, q, hits));
                            }
                        }
                        Command::ShowRange(node) => {
                            guide_version += 1;
                            let data = node.map(|n| {
                                let regions = world.life.lineages.first().map_or(1, |l| l.pop.len());
                                (guide_version, n, regions, world.life.range_of(n))
                            });
                            if let Ok(mut slot) = crate::guide::RANGE.lock() {
                                *slot = data;
                            }
                        }
                        Command::Inspect(pos) => {
                            inspecting = pos;
                            if let (Some(p), Ok(mut t)) = (pos, crate::inspect::INSPECTED.lock()) {
                                *t = Some(crate::inspect::describe_place(&world, p));
                            }
                        }
                        Command::Hover(pos) => {
                            hovering = pos;
                            if let Ok(mut t) = crate::inspect::HOVERED.lock() {
                                *t = pos.map(|p| (world.mesh.nearest_fast(p), crate::inspect::describe_brief(&world, p)));
                            }
                        }
                        Command::Drop => {
                            if let Some((_, name)) = carrying.take() {
                                notify(&mut notices, format!("put {name} down"));
                            }
                        }
                        Command::ShowTree(on) => show_tree = on,
                        Command::TreeClades(on) => tree_clades = on,
                        Command::TreeExpand(order) => {
                            match expanded.iter().position(|&o| o == order) {
                                Some(k) => {
                                    expanded.remove(k);
                                }
                                None => expanded.push(order),
                            }
                        }
                        Command::Save(named) => {
                            let dir = repo_dir("saves");
                            let name = if named {
                                format!("{}-{:.1}Myr.{}", world.seed, world.time_yr / 1e6, sim::snapshot::EXTENSION)
                            } else {
                                format!("quick.{}", sim::snapshot::EXTENSION)
                            };
                            let path = dir.join(name);
                            let msg = match std::fs::create_dir_all(&dir).map_err(|e| e.to_string()).and_then(|_| world.save(&path).map_err(|e| e.to_string())) {
                                Ok(()) => format!("saved {}", path.display()),
                                Err(e) => format!("save failed: {e}"),
                            };
                            notify(&mut notices, msg);
                        }
                        Command::SaveScenario(name, description) => {
                            let note = save_scenario(&world, &name, &description);
                            notify(&mut notices, note);
                        }
                        Command::LoadQuick | Command::Open(_) => {
                            let start = if let Command::Open(start) = cmd {
                                Some(start)
                            } else {
                                Some(Start::Load(repo_dir("saves").join(format!("quick.{}", sim::snapshot::EXTENSION))))
                            };
                            if let Some(start) = start {
                                notify(&mut notices, "loading…".into());
                                publish_notice(&out, &notices);
                                match open(&start) {
                                    Ok((w, note, fresh)) => {
                                        world = w;
                                        if fresh {
                                            for n in new_life(&mut world, &rules) {
                                                notify(&mut notices, n);
                                            }
                                        }
                                        seed = world.seed;
                                        (generation, forecast, history) = (generation + 1, None, vec![world.probe()]);
                                        notify(&mut notices, note);
                                    }
                                    Err(e) => notify(&mut notices, e),
                                }
                            }
                        }
                        Command::Notice(m) => notify(&mut notices, m),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        if let Some(m) = refusal.take()
            && (m != last_refusal.1 || last_refusal.0.elapsed() > Duration::from_secs(3))
        {
            notify(&mut notices, m.clone());
            last_refusal = (Instant::now(), m);
        }
        if rules_clock.elapsed() > Duration::from_secs(1) {
            rules_clock = Instant::now();
            if rules.reload_if_changed() {
                let m = match &rules.error {
                    Some(e) => format!("rules: {e} (keeping the last good rules)"),
                    None => "rules reloaded".into(),
                };
                notify(&mut notices, m);
                dirty = true;
            }
        }
        let time_before = world.time_yr;
        let now = Instant::now();
        let elapsed = (now - clock).as_secs_f64();
        clock = now;
        // Ease the pace toward life's (in log space, so halving and
        // doubling take equally long).
        let ease = 1.0 - (-elapsed / PACE_EASE_S).exp();
        pace = (pace.ln() + (life_pace(&world).ln() - pace.ln()) * ease).exp();
        let view = f32::from_bits(VIEW_TIME.load(Ordering::Relaxed)) as f64;
        view_factor += (view - view_factor) * (1.0 - (-elapsed / VIEW_EASE_S).exp());
        target_myr_s = if unthrottled { f64::INFINITY } else { pace * pace_bias * view_factor };
        if paused {
            due = 0.0;
            thread::sleep(Duration::from_millis(15));
        } else if target_myr_s.is_infinite() {
            world.step(dt);
            rate_steps += 1;
            steps_since_frame += 1;
        } else {
            // Never bank more than a few steps, so a slow frame doesn't
            // trigger a burst to catch up.
            due = (due + target_myr_s * 1e6 / dt * elapsed).min(4.0);
            if due >= 1.0 {
                world.step(dt);
                due -= 1.0;
                rate_steps += 1;
                steps_since_frame += 1;
            } else {
                thread::sleep(Duration::from_millis(2));
            }
        }
        if world.time_yr > time_before {
            let notes;
            let dt_myr = (world.time_yr - time_before) / 1e6;
            (income_myr, notes) = credit(&mut world, &rules, dt_myr);
            for n in notes {
                notify(&mut notices, n);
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
        while let Ok((f, g, secs)) = res_rx.try_recv() {
            forecast_secs = Some(secs);
            secs_per_branch = Some(secs / f.branches.len().max(1) as f64);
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
            let mut fp = fparams.clone();
            fp.branches = fparams.branches_at(steps_per_sec * dt / 1e6, secs_per_branch);
            if req_tx.send((world.clone(), fp, forecast_seed, generation)).is_ok() {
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
            // At slow speeds most frames hold no step: keep the last costs.
            if steps_since_frame > 0 {
                step_ms = per_step(&world.timings, &last_timings, steps_since_frame);
                (last_timings, steps_since_frame) = (world.timings, 0);
            }
            let per_step = step_ms;
            // The ground under every land cell, once: the Terrain colour
            // and the shader's ground words both read it.
            let ground = sim::ground::ground_cells(&world);
            let frame = Frame {
                time_myr: world.time_yr / 1e6,
                credits: world.ledger.credits,
                income_myr,
                burst_myr: world
                    .params
                    .tectonics
                    .step_yr
                    .max(world.params.climate_every_steps.max(1) as f64 * dt)
                    / 1e6,
                seed,
                sea_level: world.params.sea_level_m as f32,
                elevation: world.elevation.iter().map(|&h| h as f32).collect(),
                colors: sim::render::cell_colors_with(&world, layer, &ground),
                stats: world.stats(),
                plates: world.plates.active_plates(),
                steps_per_sec,
                target_myr_s,
                pace_bias,
                view_factor,
                paused,
                layer,
                // The nudged knobs, or every knob while the knobs panel
                // shows a registry group.
                knobs: if crate::knobpanel::want_all() {
                    sim::knobs::all_knobs().filter_map(|k| world.params.knob(k.key).map(|v| (k.key, v))).collect()
                } else {
                    crate::keys::knob_nudges().iter().map(|k| (k.knob, world.params.knob(k.knob).unwrap_or(f64::NAN))).collect()
                },
                impacts: world.impacts.len(),
                comet_water_m: world.delivered_water_m3 / world.area_m2.iter().sum::<f64>(),
                pressure_bar: world.params.climate.surface_pressure_bar(),
                dust_g_m2: world.climate_grid.climate.dust_column_g_m2,
                wind: world.climate.wind.iter().map(|w| [w[0] as f32, w[1] as f32]).collect(),
                current: world.climate.current.iter().map(|w| [w[0] as f32, w[1] as f32]).collect(),
                land: world.elevation.iter().map(|&h| h > world.params.sea_level_m).collect(),
                co2: world.params.climate.co2_ppm(),
                outgassing: world.geochem.outgassing_now,
                weathering: world.geochem.weathering_now,
                vigor: world.plates.vigor,
                life: life_data(&world),
                glow: sim::render::volcanic_glow(&world),
                coast: coast_weights(&world),
                life_cells: sim::render::life_fields(&world),
                fire_cells: {
                    let fire = sim::render::wildfire(&world);
                    crate::interact::note_fire(&world, &fire);
                    fire
                },
                climate_cells: climate_cells(&world),
                ground_cells: ground.iter().map(sim::ground::ground_words).collect(),
                fauna: sim::render::fauna(&world),
                rivers: sim::render::rivers(&world),
                fan: Vec::new(),
                spark: Vec::new(),
                fan_labels: Vec::new(),
                forecast_from: forecast.as_ref().map(|f| f.start_myr),
                forecasting,
                forecast_secs,
                step_ms: per_step,
                level: world.mesh.level,
                notices: notices.clone(),
            };
            if let Ok(mut c) = CARRYING.lock() {
                *c = carrying.as_ref().map(|(_, name)| name.clone());
            }
            if let Some(p) = inspecting
                && let Ok(mut t) = crate::inspect::INSPECTED.lock()
            {
                *t = Some(crate::inspect::describe_place(&world, p));
            }
            if let Some(p) = hovering
                && let Ok(mut t) = crate::inspect::HOVERED.lock()
            {
                *t = Some((world.mesh.nearest_fast(p), crate::inspect::describe_brief(&world, p)));
            }
            let mut frame = frame;
            (frame.fan, frame.spark, frame.fan_labels) = fan::draw(&history, forecast.as_ref(), world.probe(), fparams.horizon_myr);
            if let Some(f) = forecast.as_ref() {
                frame.life.milestone_odds =
                    f.milestone_odds().into_iter().map(|o| (o.milestone, o.share, o.median_wait_myr)).collect();
            }
            if show_tree {
                // Straight to the panel, not through the playback (which
                // waits on game time, and that crawls when zoomed in).
                tree_version += 1;
                let shown = if tree_clades {
                    let (px, bands) = tree::draw_clades(&world, ui::TREE_W, ui::TREE_H, &expanded);
                    crate::lore::TreeShown { version: tree_version, px, rows: Vec::new(), bands, clades: true }
                } else {
                    let (px, rows) = tree::draw(&world, ui::TREE_W, ui::TREE_H);
                    crate::lore::TreeShown { version: tree_version, px, rows, bands: Vec::new(), clades: false }
                };
                frame.life.tree_rows = if shown.clades { shown.bands.len() } else { shown.rows.len() };
                frame.life.tree_clades = shown.clades;
                if let Ok(mut slot) = crate::lore::TREE.lock() {
                    *slot = Some(shown);
                }
            }
            *out.lock().expect("frame lock") = Some(frame);
        }
    }
}

pub(crate) fn life_data(world: &World) -> ui::LifeData {
    let life = &world.life;
    let t = life.totals;
    ui::LifeData {
        start: world.params.evolution.biosphere.clone(),
        alive: t.alive,
        ever: life.tree.len(),
        biomass: t.biomass,
        land: t.land_biomass,
        discovered: t.discovered,
        traits: life.table().len(),
        o2_bar: world.params.climate.o2_bar.get(),
        ch4_ppm: world.params.climate.ch4_ppm(),
        top: life
            .lineages
            .iter()
            .max_by(|a, b| a.biomass.total_cmp(&b.biomass))
            .map(|l| life.describe(l)),
        events: life.events.iter().rev().take(9).rev().map(|e| (e.time_myr, e.kind, e.text.clone(), e.node)).collect(),
        tree_rows: 0,
        tree_clades: false,
        era: life.current_era().name,
        milestones: crate::lore::milestones(world),
        milestone_odds: Vec::new(),
    }
}
