//! Channel protocol, frame payload, pacing view factor, and background
//! thread-pool helpers shared between the simulation thread and the viewer.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use bevy::prelude::Resource;
use sim::render::Layer;

use crate::ui::{self, fan};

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
    /// Request a meteor shower salvo from the sim thread's rules VM.
    Shower {
        center: [f64; 3],
        brush_km: f32,
        seed: u64,
        /// Demo script fires without charging.
        free: bool,
    },
    /// Update the active brush radius (km) so cached tool prices track it.
    BrushKm(f32),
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
    /// Execute a query or control command for the HTTP Companion server.
    Companion(companion::CompanionRequest),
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

impl Start {
    /// The space's sample seed if known before the world is built (a
    /// generated world's seed); otherwise 1, and the first frame's
    /// `space_seed` makes the prep thread rebuild the app's copy.
    pub(crate) fn space_seed(&self) -> u64 {
        match self {
            Start::Generate(_, seed) => *seed as u64,
            _ => 1,
        }
    }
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
    /// The planet's radius, m (`planet.radius`); the viewer's `Globe::radius_m`.
    pub(crate) radius_m: f64,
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
    /// Most recent impact recorded by the simulation: `(sim_pos, diameter_km, comet)`.
    pub(crate) last_impact: Option<([f32; 3], f32, bool)>,
    /// Comet water as a global-equivalent layer, m.
    pub(crate) comet_water_m: f64,
    pub(crate) pressure_bar: f64,
    /// Nitrogen's partial pressure, bar (the aurora's colour; `life.o2_bar` is oxygen's).
    pub(crate) n2_bar: f64,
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
    /// The live temperature under which the sea freezes, °C (`climate.ice_temp_c`).
    pub(crate) ice_temp_c: f64,
    /// Compact per-cell surface cues packed on the prep thread for the audio
    /// engine: `[forest_canopy, precip_norm, ice_cover, volcanic_glow]` (`0..=255`).
    pub(crate) audio_cells: Vec<[u8; 4]>,
    /// What the ground is made of, per cell: words A–D of
    /// `sim::ground::ground_words` (land only; zero at sea).
    pub(crate) ground_cells: Vec<[[f32; 4]; 4]>,
    /// Where two rocks meet, per cell (`sim::render::cell_colors_drawn`).
    pub(crate) rock_cells: Vec<[f32; 4]>,
    /// Per-leaf rock-column & regolith fields for `TileCtx` (0e E2; L1 #36, #40).
    pub(crate) regolith_m: Vec<f32>,
    pub(crate) top_material: Vec<u16>,
    pub(crate) sub_material: Vec<u16>,
    pub(crate) bedding_dip_deg: Vec<f32>,
    pub(crate) exposure_age_yr: Vec<f64>,
    /// Animals per life region, for the specks (`sim::render::fauna`).
    pub(crate) fauna: Vec<sim::render::FaunaSpot>,
    /// River reaches: cell, downstream cell, strength (`sim::render::rivers`).
    pub(crate) rivers: Vec<(u32, u32, f32)>,
    /// The world's real adaptive space (O(1) `Arc` clone of `World::space`),
    /// carrying the sorted leaf keys, sample positions, and neighbours.
    pub(crate) space: sim_space::Space,
    /// Monotonic identifier for `space` across refinement passes and world
    /// swaps (combines sim-thread world generation and `World::space_generation`).
    pub(crate) space_gen: u64,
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
    /// Sample seed of the planet's space.
    pub(crate) space_seed: u64,
    /// Messages for the player (saves, loads, errors), newest last, with ids.
    pub(crate) notices: Vec<(u64, String)>,
    /// Every plate's rotation (plate frame → now) at this frame's tick, so
    /// the presenter can slerp plate-carried fields (pace spec §8.4).
    #[allow(dead_code)] // read by layer 1's presenter (roadmap L1)
    pub(crate) plate_rotations: Vec<[[f64; 3]; 3]>,
    /// The discrete changes of every tick since the previous frame, with
    /// sim timestamps and ease classes (pace spec §8.3; read by layer 1's
    /// presenter). A frame the render thread never picks up drops its
    /// changes.
    #[allow(dead_code)] // read by layer 1's presenter (roadmap L1)
    pub(crate) changes: Vec<sim::changes::Change>,
    /// Per-leaf dominant glacial till source material id (0 = unglaciated / unset),
    /// derived from `world.cryosphere.record`. Shared via `Arc` and replaced only
    /// when the record changes.
    pub(crate) erratics: std::sync::Arc<Vec<u16>>,
    /// Life per region and lineage (life-roles spec §8.2).
    #[allow(dead_code)] // read by layer 1's presenter (roadmap L1)
    pub(crate) life_regions: std::sync::Arc<sim::evolution::LifeSnapshot>,
    /// Per-region top land-producer orders for 3D plant rendering (plan step 3).
    pub(crate) plant_orders: std::sync::Arc<sim_lore::stand::PlantOrders>,
}

#[derive(Resource)]
pub(crate) struct Link {
    pub(crate) tx: mpsc::Sender<Command>,
}

/// How often a new forecast is started (one runs at a time).
pub(crate) const FORECAST_EVERY: Duration = Duration::from_secs(6);

/// The camera's time factor (f32 bits), written by the camera every frame.
pub(crate) static VIEW_TIME: AtomicU32 = AtomicU32::new(1.0f32.to_bits());

/// Time slows as the camera zooms in: up close you see a small patch of
/// ground, and it shouldn't heave under the camera. Full pace at the home
/// view or further out, about ¼ at 1,300 km up, 1/30 near the ground.
pub(crate) fn view_time(altitude: f32) -> f32 {
    (altitude / crate::input::camera::HOME_ALTITUDE as f32).powf(0.6).clamp(0.03, 1.0)
}

pub(crate) fn read_view_time() -> f64 {
    f32::from_bits(VIEW_TIME.load(Ordering::Relaxed)) as f64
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
