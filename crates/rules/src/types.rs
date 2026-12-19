//! Plain data types shared across the Rust/Luau rules boundary.

/// What the rules see of the world when they set income, prices, or pace.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct World {
    /// Simulated time, Myr.
    pub myr: f64,
    /// Total biomass (the sim's index, about 1 for a lush planet).
    pub biomass: f64,
    /// Living lineages.
    pub alive: f64,
    /// Distinct ways of life alive (habitat, energy, tier, traits): what
    /// income pays for, instead of the kinds alive.
    pub ways: f64,
    /// Living many-celled lineages.
    pub complex: f64,
    /// Mean surface temperature, °C.
    pub temperature_c: f64,
    /// Oxygen, bar (Earth today: 0.21).
    pub o2_bar: f64,
    /// Carbon dioxide, ppm (Earth before industry: 280).
    pub co2_ppm: f64,
    /// Biomass on land (same index as `biomass`).
    pub land_biomass: f64,
    /// Wildfire activity, 0–1: the land-area mean (a lush, dry, oxygenated
    /// planet reads about 0.3–0.5).
    pub fire: f64,
    /// Tool users (same index as `biomass`).
    pub tool_users: f64,
    /// Share of biomass with oxygenic photosynthesis (0–1).
    pub oxygenic_share: f64,
    /// Share of biomass that is multicellular (0–1).
    pub multicellular_share: f64,
    /// Share of biomass with flight (0–1).
    pub flight_share: f64,
    /// Share of biomass living on land (0–1).
    pub land_share: f64,
    /// Share of biomass using tools (0–1).
    pub tool_user_share: f64,
    /// Keys of milestones already reached on this world.
    pub reached_milestones: Vec<String>,
}

/// An action the player asks for, for pricing.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Action {
    /// Tool name: "impact", "comet", "shower", "raise", "lower", "plume",
    /// "cull", "carry", "ignite".
    pub kind: String,
    /// Body or brush size, km.
    pub size_km: f64,
    /// Strength (brush height in m, plume strength, cull share).
    pub strength: f64,
    /// How far ahead the action is ordered, Myr (0 = now).
    pub lead_myr: f64,
}

/// Result of pricing an action (`rules.cost.<kind>(a, w)`).
#[derive(Clone, Debug, PartialEq)]
pub enum CostResult {
    /// The action is allowed and costs this many credits (>= 0).
    Allowed(f64),
    /// The rules forbid the action (returned `nil`), with an optional reason.
    Forbidden(Option<String>),
}

impl CostResult {
    /// The credit cost if the action is allowed, or `None` if forbidden.
    pub fn cost(&self) -> Option<f64> {
        match self {
            CostResult::Allowed(c) => Some(*c),
            CostResult::Forbidden(_) => None,
        }
    }

    /// The refusal reason if forbidden with an explanation.
    pub fn reason(&self) -> Option<&str> {
        match self {
            CostResult::Forbidden(Some(r)) => Some(r.as_str()),
            _ => None,
        }
    }
}

/// One impactor in a meteor shower salvo, from `rules.shower(ctx)`.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
pub struct ShowerDrop {
    /// Delay after the shower begins, seconds.
    pub offset_s: f32,
    /// Radial offset as a fraction of the brush spread (0–1).
    pub spread_frac: f32,
    /// Azimuth angle around the target centre, radians (0–2π).
    pub angle_rad: f32,
    /// Impactor diameter, km.
    pub diameter_km: f32,
}

/// A milestone reached, for its bonus.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Milestone {
    /// Its slug ("flight").
    pub slug: String,
    /// When, Myr.
    pub myr: f64,
}

/// A trait's first appearance on a world, for `rules.discovery`.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Discovery {
    pub slug: String,
    pub name: String,
    /// Made for this world by `rules.traits`.
    pub generated: bool,
    /// When, Myr.
    pub myr: f64,
}
