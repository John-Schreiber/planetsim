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

use std::sync::OnceLock;

use crate::evolution::{Energy, Habitat, Rank};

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

// ------------------------------------------------------------------ table

/// A world's table: the authored rows, then the world's generated ones.
#[derive(Clone, Copy)]
pub struct Table<'a> {
    pub authored: &'a [TraitSpec],
    pub extra: &'a [TraitSpec],
}

impl<'a> Table<'a> {
    pub fn len(&self) -> usize {
        self.authored.len() + self.extra.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, k: usize) -> &'a TraitSpec {
        let n = self.authored.len();
        if k < n { &self.authored[k] } else { &self.extra[k - n] }
    }

    pub fn iter(&self) -> impl Iterator<Item = &'a TraitSpec> + 'a {
        self.authored.iter().chain(self.extra.iter())
    }

    pub fn position(&self, slug: &str) -> Option<usize> {
        self.iter().position(|s| s.slug == slug)
    }

    /// Upkeep of row `k`: the knob for authored rows, the row's own for
    /// generated ones.
    pub fn upkeep(&self, k: usize, knobs: &[f64]) -> f64 {
        knobs.get(k).copied().unwrap_or_else(|| self.get(k).upkeep)
    }

    pub fn rarity(&self, k: usize, knobs: &[f64]) -> f64 {
        knobs.get(k).copied().unwrap_or_else(|| self.get(k).rarity)
    }

    /// Hooks a set of traits switches on.
    pub fn hooks(&self, innov: Mask) -> u32 {
        let mut fx = 0;
        let mut bits = innov;
        while bits != 0 {
            let k = bits.trailing_zeros() as usize;
            if k < self.len() {
                fx |= self.get(k).hooks;
            }
            bits &= bits - 1;
        }
        fx
    }

    /// Everything carrying `innov` does to a lineage living in `habitat`
    /// by `energy`, folded once so the per-region code only multiplies.
    pub fn fold(&self, innov: Mask, habitat: Habitat, energy: Energy, upkeep_knobs: &[f64]) -> Fold {
        let mut f = Fold { hooks: self.hooks(innov), ..Fold::default() };
        // Upkeep in table order, as `capacity()` always multiplied it.
        for k in 0..self.len() {
            if innov & bit(k) != 0 {
                f.upkeep *= self.upkeep(k, upkeep_knobs);
            }
        }
        let mut bits = innov;
        while bits != 0 {
            let k = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            if k >= self.len() {
                continue;
            }
            let spec = self.get(k);
            // Channels act where the trait makes sense: in the habitat and
            // way of life its gate names, unless a channel names its own.
            // (A trait gained by transfer, or kept after moving, can be
            // carried where it does nothing: lungs back in the sea.)
            let g = &spec.pressure.gate;
            for c in &spec.channels {
                let h = c.habitat.or(g.habitat);
                let fits_energy = match c.energy {
                    Some(e) => e == energy,
                    None => g.energy.is_none_or(|e| e == energy) && g.not_energy.is_none_or(|e| e != energy),
                };
                if h.is_some_and(|h| h != habitat) || !fits_energy {
                    continue;
                }
                let m = 1.0 + c.k;
                match c.kind {
                    ChannelKind::Capacity => match c.signal {
                        Some(s) => f.cap.push((s, c.k)),
                        None => f.capacity *= m,
                    },
                    ChannelKind::ColdTolerance => f.cold_tolerance *= m,
                    ChannelKind::HeatTolerance => f.heat_tolerance *= m,
                    ChannelKind::Predation => f.predation *= m,
                    ChannelKind::Hunting => f.hunting *= m,
                    ChannelKind::Disease => f.disease *= m,
                    ChannelKind::Overlap => f.overlap *= m,
                    ChannelKind::Speciation => f.speciation *= m,
                    ChannelKind::FireLoss => f.fire_loss *= m,
                    ChannelKind::Photorespiration => f.photorespiration *= m,
                    ChannelKind::SizeCap => f.size_cap += c.k,
                    ChannelKind::Weathering => f.weathering += c.k,
                    ChannelKind::Bioturbation => f.bioturbation += c.k,
                    ChannelKind::Carbonate => f.carbonate += c.k,
                    ChannelKind::Cover => f.cover += c.k,
                    ChannelKind::Albedo => f.albedo += c.k,
                    ChannelKind::Methane => f.methane += c.k,
                }
            }
        }
        // A factor can't go below zero (k ≤ −1 means "none of it").
        for x in [
            &mut f.capacity,
            &mut f.cold_tolerance,
            &mut f.heat_tolerance,
            &mut f.predation,
            &mut f.hunting,
            &mut f.disease,
            &mut f.overlap,
            &mut f.speciation,
            &mut f.fire_loss,
            &mut f.photorespiration,
        ] {
            *x = x.max(0.0);
        }
        f
    }
}

/// A lineage's traits folded into factors (see `Table::fold`). Every
/// multiplicative factor is 1 and every additive term 0 when no trait
/// touches it, so lineages without channel traits compute exactly as
/// before channels existed.
#[derive(Clone, Debug, PartialEq)]
pub struct Fold {
    pub hooks: u32,
    pub upkeep: f64,
    /// Capacity terms that scale with a regional signal: × (1 + k·s).
    pub cap: Vec<(Signal, f64)>,
    pub capacity: f64,
    pub cold_tolerance: f64,
    pub heat_tolerance: f64,
    pub predation: f64,
    pub hunting: f64,
    pub disease: f64,
    pub overlap: f64,
    pub speciation: f64,
    pub fire_loss: f64,
    pub photorespiration: f64,
    pub size_cap: f64,
    pub weathering: f64,
    pub bioturbation: f64,
    pub carbonate: f64,
    pub cover: f64,
    pub albedo: f64,
    pub methane: f64,
}

impl Default for Fold {
    fn default() -> Self {
        Fold {
            hooks: 0,
            upkeep: 1.0,
            cap: Vec::new(),
            capacity: 1.0,
            cold_tolerance: 1.0,
            heat_tolerance: 1.0,
            predation: 1.0,
            hunting: 1.0,
            disease: 1.0,
            overlap: 1.0,
            speciation: 1.0,
            fire_loss: 1.0,
            photorespiration: 1.0,
            size_cap: 0.0,
            weathering: 0.0,
            bioturbation: 0.0,
            carbonate: 0.0,
            cover: 0.0,
            albedo: 0.0,
            methane: 0.0,
        }
    }
}

impl Fold {
    pub fn has(&self, e: Effect) -> bool {
        self.hooks & e.bit() != 0
    }
}

// ------------------------------------------------------------ the file

/// A row as written in `traits.toml` or returned by the Luau rules: names,
/// not enums or bits. `resolve` turns it into a `TraitSpec`.
#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct TraitRow {
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub phrase: String,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub provides: Vec<String>,
    #[serde(default)]
    pub needs: Vec<String>,
    pub upkeep: Option<f64>,
    pub rarity: Option<f64>,
    pub transferable: Option<bool>,
    pub founds: Option<String>,
    pub theme: Option<String>,
    #[serde(default)]
    pub pressure: RawPressure,
    #[serde(default)]
    pub gain: RawGain,
    pub transfer_pigment: Option<f64>,
    pub jumps: Option<RawJumps>,
    #[serde(default)]
    pub hooks: Vec<String>,
    #[serde(default)]
    pub effect: Vec<RawChannel>,
}

#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct RawPressure {
    #[serde(default)]
    pub gate: RawGate,
    pub times: Option<String>,
    pub bias: Option<f64>,
    #[serde(default)]
    pub terms: Vec<(String, f64)>,
    pub scale: Option<f64>,
}

#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct RawGate {
    pub habitat: Option<String>,
    pub energy: Option<String>,
    pub not_energy: Option<String>,
    #[serde(default)]
    pub has: Vec<String>,
    #[serde(default)]
    pub lacks: Vec<String>,
    #[serde(default)]
    pub complex_o2: bool,
}

#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct RawGain {
    pub energy: Option<String>,
    pub habitat: Option<String>,
    pub founders: Option<f64>,
    #[serde(default)]
    pub at_coast: bool,
    pub pigment: Option<f64>,
    pub tolerance: Option<f64>,
    pub water_need: Option<f64>,
    pub dispersal: Option<f64>,
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(untagged)]
pub enum RawJumps {
    Name(String),
    Times(f64),
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct RawChannel {
    pub channel: String,
    pub k: f64,
    pub signal: Option<String>,
    pub habitat: Option<String>,
    pub energy: Option<String>,
}

fn habitat(s: &str) -> Result<Habitat, String> {
    Habitat::from_name(s).ok_or_else(|| format!("habitat `{s}` (sea or land)"))
}

fn energy(s: &str) -> Result<Energy, String> {
    Energy::from_name(s).ok_or_else(|| format!("energy `{s}` (chemo, photo or hetero)"))
}

fn signal(s: &str) -> Result<Signal, String> {
    Signal::from_name(s).ok_or_else(|| {
        let all: Vec<&str> = Signal::ALL.iter().map(|x| x.name()).collect();
        format!("signal `{s}` (one of {})", all.join(", "))
    })
}

fn finite(x: f64, what: &str) -> Result<f64, String> {
    if x.is_finite() { Ok(x) } else { Err(format!("{what} must be a number")) }
}

/// Turn a row into a spec. `known` lists the slugs it may name (rows
/// before and including it, or the whole file); index = bit.
pub fn resolve(row: &TraitRow, known: &[&str]) -> Result<TraitSpec, String> {
    let at = |what: String| format!("trait `{}`: {what}", row.slug);
    let mask = |slugs: &[String]| -> Result<Mask, String> {
        let mut m = 0;
        for s in slugs {
            let k = known.iter().position(|x| x == s).ok_or_else(|| at(format!("no trait with slug `{s}`")))?;
            m |= bit(k);
        }
        Ok(m)
    };
    if row.slug.is_empty() || !row.slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
        return Err(at("slug must be lower-case letters, digits and _".into()));
    }
    if row.name.trim().is_empty() {
        return Err(at("needs a name".into()));
    }
    let opt_e = |x: &Option<String>| x.as_deref().map(energy).transpose().map_err(&at);
    let g = &row.pressure.gate;
    let gate = Gate {
        habitat: g.habitat.as_deref().map(habitat).transpose().map_err(&at)?,
        energy: opt_e(&g.energy)?,
        not_energy: opt_e(&g.not_energy)?,
        has: mask(&g.has)?,
        lacks: mask(&g.lacks)?,
        complex_o2: g.complex_o2,
    };
    let mut terms = Vec::new();
    for (s, w) in &row.pressure.terms {
        terms.push((signal(s).map_err(&at)?, finite(*w, "a term's weight").map_err(&at)?));
    }
    let pressure = Pressure {
        gate,
        times: row.pressure.times.as_deref().map(signal).transpose().map_err(&at)?,
        bias: finite(row.pressure.bias.unwrap_or(0.0), "bias").map_err(&at)?,
        terms,
        scale: finite(row.pressure.scale.unwrap_or(1.0), "scale").map_err(&at)?,
    };
    let rg = &row.gain;
    let gain_habitat = match (&rg.habitat, rg.founders) {
        (Some(h), f) => Some((habitat(h).map_err(&at)?, f.unwrap_or(1.0))),
        (None, None) => None,
        (None, Some(_)) => return Err(at("gain.founders needs gain.habitat".into())),
    };
    let gain = OnGain {
        energy: opt_e(&rg.energy)?,
        habitat: gain_habitat,
        at_coast: rg.at_coast,
        pigment: rg.pigment,
        tolerance_mul: rg.tolerance.unwrap_or(1.0),
        water_need_mul: rg.water_need.unwrap_or(1.0),
        dispersal_mul: rg.dispersal.unwrap_or(1.0),
    };
    for (x, what) in [(gain.tolerance_mul, "tolerance"), (gain.water_need_mul, "water_need"), (gain.dispersal_mul, "dispersal")] {
        if !(x.is_finite() && x > 0.0) {
            return Err(at(format!("gain.{what} must be a positive number")));
        }
    }
    let founds = match row.founds.as_deref().unwrap_or("family") {
        "class" => Rank::Class,
        "order" => Rank::Order,
        "family" => Rank::Family,
        r => return Err(at(format!("founds `{r}` (class, order or family)"))),
    };
    let jumps = match &row.jumps {
        None => Jumps::Normal,
        Some(RawJumps::Name(n)) if n == "flight" => Jumps::Flight,
        Some(RawJumps::Name(n)) => return Err(at(format!("jumps `{n}` (\"flight\" or a number)"))),
        Some(RawJumps::Times(x)) => Jumps::Times(finite(*x, "jumps").map_err(&at)?),
    };
    let mut hooks = 0;
    for h in &row.hooks {
        let e = Effect::ALL.into_iter().find(|e| e.name() == h).ok_or_else(|| at(format!("no hook `{h}`")))?;
        hooks |= e.bit();
    }
    let mut channels = Vec::new();
    for c in &row.effect {
        let kind = ChannelKind::from_name(&c.channel).ok_or_else(|| {
            let all: Vec<&str> = ChannelKind::ALL.iter().map(|x| x.name()).collect();
            at(format!("channel `{}` (one of {})", c.channel, all.join(", ")))
        })?;
        let sig = c.signal.as_deref().map(signal).transpose().map_err(&at)?;
        if let Some(s) = sig {
            if kind != ChannelKind::Capacity {
                return Err(at(format!("only a capacity channel can scale with a signal, not {}", kind.name())));
            }
            if !s.regional() {
                return Err(at(format!("capacity can't scale with `{}`: it isn't known region by region", s.name())));
            }
        }
        channels.push(Channel {
            kind,
            k: finite(c.k, "a channel's k").map_err(&at)?,
            signal: sig,
            habitat: c.habitat.as_deref().map(habitat).transpose().map_err(&at)?,
            energy: opt_e(&c.energy)?,
        });
    }
    if let Some(t) = &row.theme
        && !crate::names::is_theme(t)
    {
        return Err(at(format!("no naming theme `{t}` (the themes of roots.toml)")));
    }
    let upkeep = finite(row.upkeep.unwrap_or(1.0), "upkeep").map_err(&at)?;
    let rarity = finite(row.rarity.unwrap_or(1.0), "rarity").map_err(&at)?;
    if !(0.0..=2.0).contains(&upkeep) || !(0.0..=100.0).contains(&rarity) {
        return Err(at("upkeep must be in 0–2 and rarity in 0–100".into()));
    }
    let requires = mask(&row.requires)?;
    for t in row.provides.iter().chain(&row.needs) {
        if !capabilities().iter().any(|c| c.slug == *t) {
            let all: Vec<&str> = capabilities().iter().map(|c| c.slug.as_str()).collect();
            return Err(at(format!("capability `{t}` (one of {})", all.join(", "))));
        }
    }
    if row.needs.iter().any(|t| row.provides.contains(t)) {
        return Err(at("needs a capability it provides itself".into()));
    }
    let me = known.iter().position(|x| *x == row.slug);
    if me.is_some_and(|k| requires & bit(k) != 0) {
        return Err(at("requires itself".into()));
    }
    Ok(TraitSpec {
        name: row.name.clone(),
        slug: row.slug.clone(),
        note: row.note.clone(),
        phrase: row.phrase.clone(),
        requires,
        provides: row.provides.clone(),
        needs: row.needs.clone(),
        upkeep,
        rarity,
        transferable: row.transferable.unwrap_or(true),
        founds,
        theme: row.theme.clone(),
        pressure,
        gain,
        transfer_pigment: row.transfer_pigment,
        jumps,
        hooks,
        channels,
        generated: false,
    })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(rename = "trait")]
    rows: Vec<TraitRow>,
}

/// Parse a trait file. Rows may name any slug in the file.
pub fn parse(text: &str) -> Result<Vec<TraitSpec>, String> {
    let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
    if file.rows.len() > MAX_TRAITS {
        return Err(format!("{} traits; at most {MAX_TRAITS}", file.rows.len()));
    }
    let slugs: Vec<&str> = file.rows.iter().map(|r| r.slug.as_str()).collect();
    for (i, s) in slugs.iter().enumerate() {
        if slugs[..i].contains(s) {
            return Err(format!("trait `{s}` appears twice"));
        }
    }
    let specs = file.rows.iter().map(|r| resolve(r, &slugs)).collect::<Result<Vec<_>, _>>()?;
    check_reachable(&specs)?;
    Ok(specs)
}

/// A capability traits provide and need (`TraitSpec::provides`, `needs`):
/// what a trait physically depends on, met by whichever trait has it, so
/// prerequisites follow sense rather than Earth's order. Rows of
/// `data/capabilities.toml`; the rules get them as `ctx.capabilities`.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Capability {
    pub slug: String,
    pub note: String,
    /// Plate marks a world's own trait providing it may get.
    pub marks: Vec<String>,
    /// How a world grows its own (rules/life.luau).
    pub grow: Grow,
}

/// How `rules.traits` grows a world's own way to provide a capability.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Grow {
    pub pressure: String,
    pub channel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<String>,
    pub k: [f64; 2],
    #[serde(default)]
    pub land: bool,
    pub nouns: Vec<String>,
}

/// Parse a capability file: unique slugs, nouns to name parts with, finite
/// effect sizes of one sign.
pub fn parse_capabilities(text: &str) -> Result<Vec<Capability>, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct File {
        capability: Vec<Capability>,
    }
    let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
    for (i, c) in file.capability.iter().enumerate() {
        let at = |e: &str| format!("capability `{}`: {e}", c.slug);
        if file.capability[..i].iter().any(|d| d.slug == c.slug) {
            return Err(at("appears twice"));
        }
        if c.grow.nouns.is_empty() || c.marks.is_empty() {
            return Err(at("needs nouns and marks"));
        }
        let [lo, hi] = c.grow.k;
        if !lo.is_finite() || !hi.is_finite() || lo * hi <= 0.0 {
            return Err(at("k must be two finite sizes of one sign"));
        }
        signal(&c.grow.pressure).map_err(|e| at(&e))?;
        let kind = ChannelKind::from_name(&c.grow.channel).ok_or_else(|| {
            let all: Vec<&str> = ChannelKind::ALL.iter().map(|x| x.name()).collect();
            at(&format!("channel `{}` (one of {})", c.grow.channel, all.join(", ")))
        })?;
        if let Some(sig_name) = &c.grow.signal {
            let sig = signal(sig_name).map_err(|e| at(&e))?;
            if kind != ChannelKind::Capacity {
                return Err(at(&format!("only a capacity channel can scale with a signal, not {}", kind.name())));
            }
            if !sig.regional() {
                return Err(at(&format!("capacity can't scale with `{}`: it isn't known region by region", sig.name())));
            }
        }
        for m in &c.marks {
            if crate::bodies::mark(m).is_none() {
                return Err(at(&format!("no mark `{m}` (bodies.rs, MARKS)")));
            }
        }
    }
    Ok(file.capability)
}

/// The capabilities (`data/capabilities.toml`).
pub fn capabilities() -> &'static [Capability] {
    static LIST: OnceLock<Vec<Capability>> = OnceLock::new();
    LIST.get_or_init(|| parse_capabilities(include_str!("../data/capabilities.toml")).unwrap_or_else(|e| panic!("data/capabilities.toml: {e}")))
}

/// For each trait, one mask per capability it needs: the traits providing it.
pub fn need_masks(t: &Table) -> Vec<Vec<Mask>> {
    let providers = |tag: &str| t.iter().enumerate().filter(|(_, s)| s.provides.iter().any(|p| p == tag)).fold(0, |m, (k, _)| m | bit(k));
    t.iter().map(|s| s.needs.iter().map(|n| providers(n)).collect()).collect()
}

/// Whether a lineage carrying `innov` can gain a trait: all its required
/// traits, and something for each capability it needs.
pub fn ready(innov: Mask, requires: Mask, needs: &[Mask]) -> bool {
    innov & requires == requires && needs.iter().all(|&m| innov & m != 0)
}

/// Every row can be reached from nothing: no cycles in `requires`, and
/// every capability needed is provided by a reachable row.
pub fn check_reachable(specs: &[TraitSpec]) -> Result<(), String> {
    let all: Mask = if specs.len() >= MAX_TRAITS { Mask::MAX } else { bit(specs.len()) - 1 };
    let needs = need_masks(&Table { authored: specs, extra: &[] });
    let mut reachable: Mask = 0;
    loop {
        let before = reachable;
        for (k, s) in specs.iter().enumerate() {
            if ready(reachable, s.requires, &needs[k]) {
                reachable |= bit(k);
            }
        }
        if reachable == before {
            break;
        }
    }
    let stuck: Vec<&str> = specs.iter().enumerate().filter(|(k, _)| (all & !reachable) & bit(*k) != 0).map(|(_, s)| s.slug.as_str()).collect();
    if stuck.is_empty() { Ok(()) } else { Err(format!("can never be reached (a cycle in requires, or a capability nothing provides): {}", stuck.join(", "))) }
}

/// The shipped traits (`data/traits.toml`), parsed once.
pub fn authored() -> &'static [TraitSpec] {
    static LIST: OnceLock<Vec<TraitSpec>> = OnceLock::new();
    LIST.get_or_init(|| parse(include_str!("../data/traits.toml")).unwrap_or_else(|e| panic!("data/traits.toml: {e}")))
}

/// The table of a world with no generated traits.
pub fn base() -> Table<'static> {
    Table { authored: authored(), extra: &[] }
}

/// Index of an authored trait by slug.
pub fn index(slug: &str) -> Option<usize> {
    authored().iter().position(|s| s.slug == slug)
}

// ------------------------------------------------------- generated traits

/// What the Luau rules see when they make a world's traits
/// (`rules.traits(ctx)` in rules/life.luau). Plain data: the sim runs no
/// script; the app passes this to the rules and the rows back to
/// `Evolution::add_generated`.
#[derive(Clone, Debug, serde::Serialize)]
pub struct LifeContext {
    pub seed: u64,
    /// How many traits to make (a suggestion).
    pub count: u32,
    /// Upkeep price per unit benefit (`EvolutionParams::generated_price`).
    pub generated_price: f64,
    pub world: WorldAtBirth,
    /// The table so far, so rows can require its traits.
    pub traits: Vec<TraitName>,
    /// What traits may provide and need (`data/capabilities.toml`).
    pub capabilities: Vec<Capability>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct WorldAtBirth {
    pub temperature_c: f64,
    pub o2_bar: f64,
    pub co2_ppm: f64,
    /// Land share of the surface.
    pub land: f64,
    /// The starting biosphere's key (`biospheres.toml`: "lifeless",
    /// "primordial", "modern" …).
    pub biosphere: String,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct TraitName {
    pub slug: String,
    pub name: String,
    /// Capabilities it provides (`capabilities()`).
    pub provides: Vec<String>,
    /// Coarse organism kind derived from the trait's gate/requirements:
    /// `"plant"`, `"sea_animal"`, `"land_animal"`, `"animal"`, or `"microbe"`.
    pub kind: String,
}

impl TraitName {
    /// Summarize a trait for the rules' context.
    pub fn of(t: &TraitSpec) -> Self {
        let g = &t.pressure.gate;
        let multi = bit(crate::evolution::innov::MULTICELLULAR);
        let needs_multi = (t.requires | g.has) & multi != 0;
        let kind = match (g.habitat, g.energy) {
            (Some(Habitat::Land), Some(Energy::Photo)) => "plant",
            (Some(Habitat::Sea), Some(Energy::Hetero)) if needs_multi => "sea_animal",
            (Some(Habitat::Land), Some(Energy::Hetero)) if needs_multi => "land_animal",
            (_, Some(Energy::Photo)) if needs_multi => "plant",
            (_, Some(Energy::Hetero)) if needs_multi => "animal",
            _ => "microbe",
        };
        TraitName {
            slug: t.slug.clone(),
            name: t.name.clone(),
            provides: t.provides.clone(),
            kind: kind.to_string(),
        }
    }
}

/// What a generated trait gives, for its price: the helpful size of each
/// channel (a signal-scaled capacity term counts half, since the signal
/// is rarely 1 everywhere; size counts a quarter per order of magnitude).
pub fn benefit(spec: &TraitSpec) -> f64 {
    let mut b = 0.0;
    for c in &spec.channels {
        let helpful = (c.k * c.kind.benefit_sign()).max(0.0);
        b += match (c.kind, c.signal) {
            (ChannelKind::Capacity, Some(_)) => 0.5 * helpful,
            (ChannelKind::SizeCap, _) => 0.25 * helpful,
            _ => helpful,
        };
    }
    let g = &spec.gain;
    b += (g.tolerance_mul - 1.0).max(0.0) + 0.25 * (g.dispersal_mul - 1.0).max(0.0) + (1.0 - g.water_need_mul).max(0.0);
    b
}

/// Check a generated row and make it pay: no hooks and no new physics (no
/// energy or habitat change), effects within bounds, at least one channel
/// that relieves a signal its pressure reads (it must be adaptive), and
/// upkeep at most `1 − price × benefit` (lowered to that if it asks less).
/// Returns a note when the row was changed.
pub fn check_generated(spec: &mut TraitSpec, price: f64) -> Result<Option<String>, String> {
    let at = |what: &str| format!("generated trait `{}`: {what}", spec.slug);
    if spec.hooks != 0 {
        return Err(at("may not use hooks (they are Rust mechanisms)"));
    }
    if spec.gain.energy.is_some() || spec.gain.habitat.is_some() || spec.gain.at_coast {
        return Err(at("may not change energy source or habitat"));
    }
    if spec.channels.is_empty() {
        return Err(at("does nothing (no channels)"));
    }
    for c in &spec.channels {
        let bound = if c.kind == ChannelKind::SizeCap { 3.0 } else { 1.0 };
        if c.k.abs() > bound {
            return Err(at(&format!("{} k = {} is outside ±{bound}", c.kind.name(), c.k)));
        }
    }
    let g = &spec.gain;
    if !(0.5..=2.0).contains(&g.tolerance_mul) || !(0.5..=4.0).contains(&g.dispersal_mul) || !(0.25..=2.0).contains(&g.water_need_mul) {
        return Err(at("gain multipliers out of bounds"));
    }
    let p = &spec.pressure;
    if p.scale.abs() > 4.0 || p.bias.abs() > 2.0 || p.terms.iter().any(|t| t.1.abs() > 4.0) || p.terms.is_empty() {
        return Err(at("pressure needs terms, with weights, bias and scale within bounds"));
    }
    let read: Vec<Signal> = p.signals().collect();
    let adaptive = spec.channels.iter().any(|c| {
        c.k * c.kind.benefit_sign() > 0.0
            && match (c.kind, c.signal) {
                (ChannelKind::Capacity, Some(s)) => read.contains(&s),
                (kind, _) => kind.relieves().iter().any(|s| read.contains(s)),
            }
    });
    if !adaptive {
        return Err(at("no effect relieves the pressure that makes it appear"));
    }
    if !(0.0..=1.0).contains(&spec.rarity) {
        return Err(at("rarity must be in 0–1 (generated traits are never commoner than a landmark)"));
    }
    spec.generated = true;
    let most = (1.0 - price * benefit(spec)).max(0.05);
    if spec.upkeep > most {
        let note = format!("generated trait `{}`: upkeep {:.3} → {most:.3} to pay for its effects", spec.slug, spec.upkeep);
        spec.upkeep = most;
        return Ok(Some(note));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_table_parses_and_fits() {
        let t = authored();
        assert!(t.len() >= NAMED && t.len() <= MAX_TRAITS);
        check_reachable(t).unwrap();
    }

    /// data/capabilities.toml parses, and its marks are marks plates draw.
    #[test]
    fn shipped_capabilities_parse() {
        assert!(!capabilities().is_empty());
        for c in capabilities() {
            for m in &c.marks {
                assert!(crate::bodies::MARKS.iter().any(|(n, _)| n == m), "capability {}: no mark `{m}` (bodies.rs, MARKS)", c.slug);
            }
        }
        let bad = |s: &str| parse_capabilities(s).unwrap_err();
        let row = "[[capability]]\nslug='a'\nnote=''\nmarks=['fur']\n[capability.grow]\npressure='cold'\nchannel='cold_tolerance'\nnouns=['down']\n";
        assert!(bad(&format!("{row}k=[0.1, -0.1]")).contains("one sign"));
        assert!(bad(&format!("{row}k=[0.1, 0.2]\n{}k=[0.1, 0.2]", row)).contains("twice"));
        assert!(bad("[[capability]]\nslug='a'\nnote=''\nmarks=['fur']\n[capability.grow]\npressure='bogus'\nchannel='cold_tolerance'\nk=[0.1, 0.2]\nnouns=['x']\n").contains("signal `bogus`"));
        assert!(bad("[[capability]]\nslug='a'\nnote=''\nmarks=['fur']\n[capability.grow]\npressure='cold'\nchannel='bogus'\nk=[0.1, 0.2]\nnouns=['x']\n").contains("channel `bogus`"));
        assert!(bad("[[capability]]\nslug='a'\nnote=''\nmarks=['fur']\n[capability.grow]\npressure='cold'\nchannel='cold_tolerance'\nsignal='cold'\nk=[0.1, 0.2]\nnouns=['x']\n").contains("only a capacity"));
        assert!(bad("[[capability]]\nslug='a'\nnote=''\nmarks=['not_a_mark']\n[capability.grow]\npressure='cold'\nchannel='cold_tolerance'\nk=[0.1, 0.2]\nnouns=['x']\n").contains("no mark `not_a_mark`"));
    }

    #[test]
    fn bad_rows_are_errors() {
        let bad = |s: &str| parse(s).unwrap_err();
        assert!(bad("[[trait]]\nslug='a'\nname='a'\nrequires=['b']").contains("no trait with slug `b`"));
        assert!(bad("[[trait]]\nslug='a'\nname='a'\nrequires=['a']").contains("requires itself"));
        assert!(bad("[[trait]]\nslug='a'\nname='a'\n[[trait.effect]]\nchannel='magic'\nk=1").contains("channel `magic`"));
        assert!(bad("[[trait]]\nslug='a'\nname='a'\n[[trait.effect]]\nchannel='disease'\nk=1\nsignal='cold'").contains("only a capacity"));
        assert!(bad("[[trait]]\nslug='a'\nname='a'\nrequires=['b']\n[[trait]]\nslug='b'\nname='b'\nrequires=['a']").contains("cycle"));
    }

    fn generated(extra: &str) -> TraitSpec {
        let text = format!("[[trait]]\nslug='g'\nname='g'\nupkeep=1.0\nrarity=0.5\npressure={{terms=[['cold',1.0]]}}\n{extra}");
        parse(&text).unwrap().remove(0)
    }

    #[test]
    fn generated_traits_must_answer_their_pressure_and_pay() {
        // Wider cold tolerance answers cold, and pays for it.
        let mut s = generated("[[trait.effect]]\nchannel='cold_tolerance'\nk=0.4");
        let note = check_generated(&mut s, 0.15).unwrap();
        assert!(note.is_some());
        assert!((s.upkeep - 0.94).abs() < 1e-12, "{}", s.upkeep);
        assert!(s.generated);
        // Less disease doesn't answer cold.
        let mut s = generated("[[trait.effect]]\nchannel='disease'\nk=-0.4");
        assert!(check_generated(&mut s, 0.15).unwrap_err().contains("relieves"));
        // A capacity term scaled by cold does.
        let mut s = generated("[[trait.effect]]\nchannel='capacity'\nk=0.4\nsignal='cold'");
        check_generated(&mut s, 0.15).unwrap();
        // Hooks are Rust's alone.
        let mut s = generated("hooks=['oxygenic']\n[[trait.effect]]\nchannel='cold_tolerance'\nk=0.4");
        assert!(check_generated(&mut s, 0.15).unwrap_err().contains("hooks"));
    }

    #[test]
    fn fold_is_neutral_without_channels() {
        let t = base();
        let f = t.fold(bit(0) | bit(1), Habitat::Sea, Energy::Photo, &[]);
        let d = Fold::default();
        assert_eq!(f.capacity, d.capacity);
        assert_eq!(f.predation, d.predation);
        assert!(f.cap.is_empty());
    }
}
