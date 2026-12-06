//! Traits (innovations) as data.
//!
//! Each trait is one row in `data/traits.toml`, described with shared
//! vocabularies instead of special cases in the evolution code:
//! - **Pressure**: which lineages can evolve it (a gate) and how strongly
//!   their environment pushes them to (a formula over pressure signals).
//! - **On gain**: what changes in the lineage that founds it (energy
//!   source, habitat, pigment, niche width, water need, dispersal).
//! - **Channels**: what carrying it does, as multipliers and additive
//!   terms on a fixed list of quantities (capacity, tolerance, predation,
//!   disease, the planet feedbacks …). A trait built from channels needs
//!   no code.
//! - **Hooks**: the few mechanisms that own state or physics (oxygen,
//!   methane, wood), switched on by name and written in `evolution.rs`.
//!
//! A world's table is the authored rows followed by rows the Luau rules
//! generated for that world (`rules/life.luau`). Generated rows may use
//! channels only, must relieve the pressure they answer, and must pay for
//! what they give (`check_generated`), so a generator can't invent new
//! physics or a free lunch.
//!
//! The pressure formula is `times × (bias + Σ weight·signal) × scale`, and
//! it is evaluated in exactly that order.

use crate::evolution::{Energy, Habitat, Rank};

mod catalog;
mod generate;
mod schema;

#[cfg(test)]
mod tests;

pub use catalog::{Fold, base, benefit, check_reachable, index, need_masks, ready};
pub use generate::{LifeContext, TraitName, WorldAtBirth, check_generated};
pub use schema::{
    Capability, Grow, RawChannel, RawGain, RawGate, RawJumps, RawPressure, TraitRow, authored, capabilities, parse, parse_capabilities,
    resolve,
};

/// A set of traits, one bit per row of the table.
pub type Mask = u128;

/// The most rows a world's table can hold (authored and generated).
pub const MAX_TRAITS: usize = Mask::BITS as usize;

/// Rows with named indices in Rust (`evolution::innov`); the rest of the
/// table is reached by slug.
pub const NAMED: usize = 24;

pub const fn bit(i: usize) -> Mask {
    1 << i
}

/// Per-lineage signals a trait can respond to. All but the oxygen ones
/// are biomass-weighted averages over the lineage's range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Signal {
    /// How much of its guild's capacity others take.
    Crowd,
    Cold,
    Heat,
    Arid,
    Infertile,
    /// Land–sea mix of the regions it lives in.
    Coast,
    Ice,
    /// Consumers' share of its habitat's biomass.
    Predation,
    /// Undecayed wood where it lives.
    Wood,
    /// Wildfire activity where it lives (`Evolution::fire`).
    Fire,
    /// Global O2 relative to today's, 0–1.
    Oxygen,
    /// 1 − Oxygen.
    Anoxia,
    /// Little light: high latitudes (1 − relative light).
    Dark,
    /// Hydrothermal activity.
    Vent,
    /// Its own share of its habitat's biomass where it lives: how much of
    /// a monoculture it is (disease spreads through dominant hosts).
    Dominance,
}

impl Signal {
    pub const ALL: [Signal; 15] = [
        Signal::Crowd,
        Signal::Cold,
        Signal::Heat,
        Signal::Arid,
        Signal::Infertile,
        Signal::Coast,
        Signal::Ice,
        Signal::Predation,
        Signal::Wood,
        Signal::Fire,
        Signal::Oxygen,
        Signal::Anoxia,
        Signal::Dark,
        Signal::Vent,
        Signal::Dominance,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Signal::Crowd => "crowd",
            Signal::Cold => "cold",
            Signal::Heat => "heat",
            Signal::Arid => "arid",
            Signal::Infertile => "infertile",
            Signal::Coast => "coast",
            Signal::Ice => "ice",
            Signal::Predation => "predation",
            Signal::Wood => "wood",
            Signal::Fire => "fire",
            Signal::Oxygen => "oxygen",
            Signal::Anoxia => "anoxia",
            Signal::Dark => "dark",
            Signal::Vent => "vent",
            Signal::Dominance => "dominance",
        }
    }

    pub fn from_name(s: &str) -> Option<Signal> {
        Signal::ALL.into_iter().find(|x| x.name() == s)
    }

    /// Known in a single region, so a capacity channel can scale with it.
    /// (Crowding and dominance come out of competition, after capacity.)
    pub fn regional(self) -> bool {
        !matches!(self, Signal::Crowd | Signal::Dominance)
    }
}

/// Who can evolve a trait at all.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Gate {
    pub habitat: Option<Habitat>,
    pub energy: Option<Energy>,
    pub not_energy: Option<Energy>,
    /// Traits it must have (beyond the prerequisites, which are also
    /// needed to keep it) or must lack.
    pub has: Mask,
    pub lacks: Mask,
    /// Needs enough oxygen for complex life (`EvolutionParams::complex_o2_bar`).
    pub complex_o2: bool,
}

pub const ANYONE: Gate = Gate { habitat: None, energy: None, not_energy: None, has: 0, lacks: 0, complex_o2: false };

/// `times × (bias + Σ weight·signal) × scale`, for lineages that pass `gate`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Pressure {
    pub gate: Gate,
    pub times: Option<Signal>,
    pub bias: f64,
    pub terms: Vec<(Signal, f64)>,
    pub scale: f64,
}

impl Pressure {
    /// Every signal the formula reads.
    pub fn signals(&self) -> impl Iterator<Item = Signal> + '_ {
        self.times.into_iter().chain(self.terms.iter().map(|t| t.0))
    }
}

/// Changes to the lineage that founds a trait.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct OnGain {
    pub energy: Option<Energy>,
    /// Moves to this habitat, with a founder population of this many times
    /// the occupancy threshold.
    pub habitat: Option<(Habitat, f64)>,
    /// The founder starts in its most coastal occupied region.
    pub at_coast: bool,
    pub pigment: Option<f64>,
    pub tolerance_mul: f64,
    pub water_need_mul: f64,
    pub dispersal_mul: f64,
}

pub const NO_CHANGE: OnGain = OnGain {
    energy: None,
    habitat: None,
    at_coast: false,
    pigment: None,
    tolerance_mul: 1.0,
    water_need_mul: 1.0,
    dispersal_mul: 1.0,
};

/// Hooks: mechanisms with state or physics of their own, written in
/// `capacity()` and `feedbacks()`. Most traits use channels instead (see
/// DESIGN.md, "Escape hatch: named hooks").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Effect {
    /// Chemical energy in anoxic water (`life.methanogen_energy`), and the
    /// methane feedback. *Hook: CH4.*
    AnoxicEnergy,
    /// Producers lose less light to ice (`life.dark_ice_shading`).
    IceAlgae,
    /// Oxygenic yield (`life.oxygenic_gain`, photorespiration) and the O2
    /// feedback. *Hook: O2.*
    Oxygenic,
    /// Land producers without it are mats (`life.mat_yield`), for capacity
    /// and for land cover.
    Rooted,
    /// Land producers grow tall (`life.lignin_gain`) and make wood. *Hook:
    /// wood and coal.*
    Canopy,
    /// Consumers gain from oxygen (`life.respiration_gain`), and oxygen no
    /// longer poisons.
    Respiration,
    /// Consumers eat soil and sediment (`life.burrow_food`), and loosen it
    /// (`life.burrow_erodibility`).
    Burrowing,
    /// Land consumers eat wood (`life.wood_food`) and clear it. *Hook: wood.*
    WoodEating,
    /// More capacity on infertile ground (`life.rock_mining`), and faster
    /// weathering (`life.rock_weathering`).
    RockMining,
    /// Wider cold side of the niche (`life.antifreeze_tolerance`).
    ColdTolerance,
    /// Complex life: more capacity with enough oxygen (`life.complex_gain`)
    /// and little gene sharing (`life.complex_transfer`).
    Complex,
    /// Less predation (`life.shell_defense`); in the sea, carbonate burial.
    Armor,
    /// Shapes its surroundings (`life.tool_gain`). Counted as tool users.
    NicheConstruction,
    /// Warm blood: a thermal niche wider on both sides
    /// (`life.endotherm_tolerance`).
    Endothermy,
    /// Eyes: hunters catch more (`life.vision_hunt`), prey are caught less
    /// (`life.vision_defense`).
    Vision,
    /// Living in societies (`life.social_gain`).
    Cooperation,
    /// Language and culture (`life.culture_gain`).
    Culture,
    /// Making and keeping fire: more capacity (`life.fire_use_gain`:
    /// cooking, warmth, driving game), and the land it lives on burns more
    /// (`life.fire_use_burn`). *Hook: fire.*
    FireMaking,
}

impl Effect {
    pub const ALL: [Effect; 18] = [
        Effect::AnoxicEnergy,
        Effect::IceAlgae,
        Effect::Oxygenic,
        Effect::Rooted,
        Effect::Canopy,
        Effect::Respiration,
        Effect::Burrowing,
        Effect::WoodEating,
        Effect::RockMining,
        Effect::ColdTolerance,
        Effect::Complex,
        Effect::Armor,
        Effect::NicheConstruction,
        Effect::Endothermy,
        Effect::Vision,
        Effect::Cooperation,
        Effect::Culture,
        Effect::FireMaking,
    ];

    pub const fn bit(self) -> u32 {
        1 << self as u32
    }

    pub fn name(self) -> &'static str {
        match self {
            Effect::AnoxicEnergy => "anoxic_energy",
            Effect::IceAlgae => "ice_algae",
            Effect::Oxygenic => "oxygenic",
            Effect::Rooted => "rooted",
            Effect::Canopy => "canopy",
            Effect::Respiration => "respiration",
            Effect::Burrowing => "burrowing",
            Effect::WoodEating => "wood_eating",
            Effect::RockMining => "rock_mining",
            Effect::ColdTolerance => "cold_tolerance",
            Effect::Complex => "complex",
            Effect::Armor => "armor",
            Effect::NicheConstruction => "niche_construction",
            Effect::Endothermy => "endothermy",
            Effect::Vision => "vision",
            Effect::Cooperation => "cooperation",
            Effect::Culture => "culture",
            Effect::FireMaking => "fire_making",
        }
    }
}

/// How a trait multiplies long-distance founder jumps.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Jumps {
    Normal,
    /// × `EvolutionParams::flight_jump_factor`.
    Flight,
    Times(f64),
}

/// The quantities a channel can change. Multiplicative channels scale the
/// quantity by `1 + k·s`; additive ones (`is_additive`) add `k`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ChannelKind {
    Capacity,
    ColdTolerance,
    HeatTolerance,
    Predation,
    Hunting,
    Disease,
    Overlap,
    Speciation,
    FireLoss,
    Photorespiration,
    SizeCap,
    Weathering,
    Bioturbation,
    Carbonate,
    Cover,
    Albedo,
    Methane,
}

impl ChannelKind {
    pub const ALL: [ChannelKind; 17] = [
        ChannelKind::Capacity,
        ChannelKind::ColdTolerance,
        ChannelKind::HeatTolerance,
        ChannelKind::Predation,
        ChannelKind::Hunting,
        ChannelKind::Disease,
        ChannelKind::Overlap,
        ChannelKind::Speciation,
        ChannelKind::FireLoss,
        ChannelKind::Photorespiration,
        ChannelKind::SizeCap,
        ChannelKind::Weathering,
        ChannelKind::Bioturbation,
        ChannelKind::Carbonate,
        ChannelKind::Cover,
        ChannelKind::Albedo,
        ChannelKind::Methane,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ChannelKind::Capacity => "capacity",
            ChannelKind::ColdTolerance => "cold_tolerance",
            ChannelKind::HeatTolerance => "heat_tolerance",
            ChannelKind::Predation => "predation",
            ChannelKind::Hunting => "hunting",
            ChannelKind::Disease => "disease",
            ChannelKind::Overlap => "overlap",
            ChannelKind::Speciation => "speciation",
            ChannelKind::FireLoss => "fire_loss",
            ChannelKind::Photorespiration => "photorespiration",
            ChannelKind::SizeCap => "size_cap",
            ChannelKind::Weathering => "weathering",
            ChannelKind::Bioturbation => "bioturbation",
            ChannelKind::Carbonate => "carbonate",
            ChannelKind::Cover => "cover",
            ChannelKind::Albedo => "albedo",
            ChannelKind::Methane => "methane",
        }
    }

    pub fn from_name(s: &str) -> Option<ChannelKind> {
        ChannelKind::ALL.into_iter().find(|x| x.name() == s)
    }

    /// Adds `k` rather than multiplying by `1 + k`.
    pub fn is_additive(self) -> bool {
        matches!(
            self,
            ChannelKind::SizeCap
                | ChannelKind::Weathering
                | ChannelKind::Bioturbation
                | ChannelKind::Carbonate
                | ChannelKind::Cover
                | ChannelKind::Albedo
                | ChannelKind::Methane
        )
    }

    /// The sign of `k` that helps the carrier: +1, −1, or 0 for footprints
    /// on the planet, which neither help nor hurt it directly.
    pub fn benefit_sign(self) -> f64 {
        match self {
            ChannelKind::Capacity
            | ChannelKind::ColdTolerance
            | ChannelKind::HeatTolerance
            | ChannelKind::Hunting
            | ChannelKind::Speciation
            | ChannelKind::SizeCap => 1.0,
            ChannelKind::Predation
            | ChannelKind::Disease
            | ChannelKind::Overlap
            | ChannelKind::FireLoss
            | ChannelKind::Photorespiration => -1.0,
            _ => 0.0,
        }
    }

    /// The pressure signals a helpful `k` relieves, for the rule that a
    /// generated trait must answer the pressure that makes it appear. A
    /// capacity channel with a signal relieves that signal instead.
    pub fn relieves(self) -> &'static [Signal] {
        use Signal::*;
        match self {
            ChannelKind::Capacity => &[Crowd, Infertile],
            ChannelKind::ColdTolerance => &[Cold, Ice],
            ChannelKind::HeatTolerance => &[Heat],
            ChannelKind::Predation => &[Predation],
            ChannelKind::Hunting => &[Crowd, Predation],
            ChannelKind::Disease => &[Dominance],
            ChannelKind::Overlap => &[Crowd],
            ChannelKind::FireLoss => &[Fire, Oxygen],
            ChannelKind::Photorespiration => &[Oxygen],
            ChannelKind::SizeCap => &[Predation, Cold],
            _ => &[],
        }
    }
}

/// One effect of carrying a trait.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Channel {
    pub kind: ChannelKind,
    pub k: f64,
    /// Capacity only: scales with this regional signal.
    pub signal: Option<Signal>,
    /// Applies only to carriers living in this habitat / this way.
    pub habitat: Option<Habitat>,
    pub energy: Option<Energy>,
}

/// One row of a world's trait table.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TraitSpec {
    pub name: String,
    /// Short key for knobs (`life.trait.<slug>.upkeep`), milestones, rules.
    pub slug: String,
    /// What it is, in a sentence.
    pub note: String,
    /// What a carrier "has", for the field guide; empty to leave it out.
    pub phrase: String,
    /// Traits needed first.
    pub requires: Mask,
    /// Capabilities it provides (`capabilities()`), so other traits' needs can be met
    /// by any trait that has them: tentacles serve tool use as well as hands.
    pub provides: Vec<String>,
    /// Capabilities it needs: each met by any trait providing it.
    pub needs: Vec<String>,
    /// Capacity multiplier paid for carrying it (default for the knob).
    pub upkeep: f64,
    /// Relative chance it appears under a given pressure (default for the
    /// knob): low for major transitions, which took luck as well as need.
    pub rarity: f64,
    /// Can spread between lineages by transfer (body-plan shifts cannot).
    pub transferable: bool,
    /// The taxon rank a lineage founded by this trait starts.
    pub founds: Rank,
    /// Naming theme (a `roots.toml` theme) its carriers lean to.
    pub theme: Option<String>,
    pub pressure: Pressure,
    pub gain: OnGain,
    /// Pigment a lineage moves to when it gains this by transfer: a
    /// negative value is a ceiling (darkens), a positive one a floor.
    pub transfer_pigment: Option<f64>,
    pub jumps: Jumps,
    /// Hooks it switches on (`Effect` bits).
    pub hooks: u32,
    pub channels: Vec<Channel>,
    /// Made for this world by the rules, not authored.
    pub generated: bool,
}

/// A world's table: the authored rows, then the world's generated ones.
#[derive(Clone, Copy)]
pub struct Table<'a> {
    pub authored: &'a [TraitSpec],
    pub extra: &'a [TraitSpec],
}
