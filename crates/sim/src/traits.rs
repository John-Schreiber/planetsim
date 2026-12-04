//! Innovations as data.
//!
//! Each innovation is one row in `TREE`, described with shared vocabularies
//! instead of special cases in the evolution code:
//! - **Pressure**: which lineages can evolve it (a gate) and how strongly
//!   their environment pushes them to (a formula over pressure signals).
//! - **On gain**: what changes in the lineage that founds it (energy
//!   source, habitat, pigment, niche width, water need, dispersal).
//! - **Transfer, jumps and taxonomy.** (Milestones live in `milestones.rs`.)
//!
//! A new innovation that only uses these vocabularies needs no code in
//! `evolution.rs`. Effects on capacity and on the planet are still keyed by
//! innovation in `capacity()` and `feedbacks()`; they become data with the
//! effect channels planned in DESIGN.md ("Planned: data-driven traits").
//!
//! The pressure formula is `times × (bias + Σ weight·signal) × scale`, and
//! it is evaluated in exactly that order, so the rewrite from hand-written
//! formulas reproduces earlier runs bit for bit.

use crate::evolution::innov::*;
use crate::evolution::{Energy, Habitat, Rank};

pub const INNOVATIONS: usize = 24;

pub const fn bit(i: usize) -> u32 {
    1 << i
}

/// Per-lineage signals an innovation can respond to. All but the oxygen
/// ones are biomass-weighted averages over the lineage's range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
}

/// Who can evolve an innovation at all.
#[derive(Clone, Copy, Debug)]
pub struct Gate {
    pub habitat: Option<Habitat>,
    pub energy: Option<Energy>,
    pub not_energy: Option<Energy>,
    /// Innovations it must have (beyond the prerequisites, which are also
    /// needed to keep it) or must lack.
    pub has: u32,
    pub lacks: u32,
    /// Needs enough oxygen for complex life (`EvolutionParams::complex_o2_bar`).
    pub complex_o2: bool,
}

pub const ANYONE: Gate = Gate { habitat: None, energy: None, not_energy: None, has: 0, lacks: 0, complex_o2: false };

/// `times × (bias + Σ weight·signal) × scale`, for lineages that pass `gate`.
#[derive(Clone, Copy, Debug)]
pub struct Pressure {
    pub gate: Gate,
    pub times: Option<Signal>,
    pub bias: f64,
    pub terms: &'static [(Signal, f64)],
    pub scale: f64,
}

/// Changes to the lineage that founds an innovation.
#[derive(Clone, Copy, Debug)]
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

/// What carrying an innovation does to capacity and to the planet. The
/// evolution code checks effects, never innovation names, so a new trait
/// can reuse any effect without code. Each effect is one rule in
/// `capacity()` or `feedbacks()`; the ones marked *hook* own state or
/// physics of their own (see DESIGN.md, "Escape hatch: named hooks").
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
    pub const fn bit(self) -> u32 {
        1 << self as u32
    }
}

/// Effects of every innovation, indexed like `TREE`.
pub const EFFECT_MASKS: [u32; INNOVATIONS] = {
    let mut m = [0u32; INNOVATIONS];
    let mut k = 0;
    while k < INNOVATIONS {
        let fx = TREE[k].effects;
        let mut j = 0;
        while j < fx.len() {
            m[k] |= fx[j].bit();
            j += 1;
        }
        k += 1;
    }
    m
};

/// The effects a set of innovations carries.
pub fn effects_of(innov: u32) -> u32 {
    let mut fx = 0;
    let mut bits = innov;
    while bits != 0 {
        let k = bits.trailing_zeros() as usize;
        fx |= EFFECT_MASKS[k];
        bits &= bits - 1;
    }
    fx
}

/// How an innovation multiplies long-distance founder jumps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Jumps {
    Normal,
    /// × `EvolutionParams::flight_jump_factor`.
    Flight,
    Times(f64),
}

pub struct InnovationSpec {
    pub name: &'static str,
    /// Short key for knobs: `life.trait.<slug>.upkeep`.
    pub slug: &'static str,
    /// Innovations needed first.
    pub requires: u32,
    /// Capacity multiplier paid for carrying it (default for the knob).
    pub upkeep: f64,
    /// Relative chance it appears under a given pressure (default for the
    /// knob): low for major transitions, which took luck as well as need.
    pub rarity: f64,
    /// Can spread between lineages by transfer (body-plan shifts cannot).
    pub transferable: bool,
    /// The taxon rank a lineage founded by this innovation starts: the
    /// greatest transitions (many cells, land, wood) found a class, other
    /// major ones an order, the rest a family.
    pub founds: Rank,
    pub pressure: Pressure,
    pub gain: OnGain,
    /// Pigment a lineage moves to when it gains this by transfer: a
    /// negative value is a ceiling (darkens), a positive one a floor.
    pub transfer_pigment: Option<f64>,
    pub jumps: Jumps,
    /// What carrying it does (see `Effect`).
    pub effects: &'static [Effect],
}

const BASE: InnovationSpec = InnovationSpec {
    name: "",
    slug: "",
    requires: 0,
    upkeep: 1.0,
    rarity: 1.0,
    transferable: true,
    founds: Rank::Family,
    pressure: Pressure { gate: ANYONE, times: None, bias: 0.0, terms: &[], scale: 1.0 },
    gain: NO_CHANGE,
    transfer_pigment: None,
    jumps: Jumps::Normal,
    effects: &[],
};

use Effect::*;
use Signal::*;

const fn gate_energy(e: Energy) -> Gate {
    Gate { energy: Some(e), ..ANYONE }
}
const fn sum(gate: Gate, terms: &'static [(Signal, f64)]) -> Pressure {
    Pressure { gate, times: None, bias: 0.0, terms, scale: 1.0 }
}

const PHOTO: Gate = gate_energy(Energy::Photo);
const LAND_PHOTO: Gate = Gate { habitat: Some(Habitat::Land), energy: Some(Energy::Photo), ..ANYONE };
const MULTI: Gate = Gate { has: bit(MULTICELLULAR), ..ANYONE };
const LAND_MULTI: Gate = Gate { habitat: Some(Habitat::Land), has: bit(MULTICELLULAR), ..ANYONE };

pub const TREE: [InnovationSpec; INNOVATIONS] = [
    InnovationSpec {
        name: "photosynthesis",
        slug: "photosynthesis",
        transferable: false,
        founds: Rank::Order,
        pressure: sum(gate_energy(Energy::Chemo), &[(Crowd, 1.0)]),
        gain: OnGain { energy: Some(Energy::Photo), ..NO_CHANGE },
        ..BASE
    },
    InnovationSpec {
        name: "oxygenic photosynthesis",
        slug: "oxygenic", effects: &[Oxygenic],
        requires: bit(PHOTOSYNTHESIS),
        pressure: sum(PHOTO, &[(Crowd, 1.0), (Infertile, 0.5)]),
        rarity: 0.5,
        ..BASE
    },
    InnovationSpec { name: "oxygen respiration", slug: "respiration", effects: &[Respiration], upkeep: 0.97, pressure: sum(ANYONE, &[(Oxygen, 4.0)]), ..BASE },
    InnovationSpec {
        name: "predation",
        slug: "predation",
        transferable: false,
        founds: Rank::Order,
        pressure: Pressure { bias: 0.3, ..sum(Gate { not_energy: Some(Energy::Hetero), ..ANYONE }, &[(Crowd, 1.0)]) },
        gain: OnGain { energy: Some(Energy::Hetero), ..NO_CHANGE },
        ..BASE
    },
    InnovationSpec {
        name: "multicellularity",
        slug: "multicellularity", effects: &[Complex],
        requires: bit(RESPIRATION),
        upkeep: 0.9,
        founds: Rank::Class,
        pressure: sum(Gate { complex_o2: true, ..ANYONE }, &[(Predation, 1.0), (Crowd, 1.0)]),
        rarity: 0.5,
        ..BASE
    },
    InnovationSpec {
        name: "hard parts",
        slug: "hard_parts", effects: &[Armor],
        requires: bit(MULTICELLULAR),
        upkeep: 0.9,
        pressure: sum(ANYONE, &[(Predation, 2.0)]),
        ..BASE
    },
    InnovationSpec {
        name: "desiccation tolerance",
        slug: "desiccation",
        upkeep: 0.95,
        transferable: false,
        founds: Rank::Class,
        // Coastal crowding pushes life out of the sea.
        pressure: Pressure {
            gate: Gate { habitat: Some(Habitat::Sea), ..ANYONE },
            times: Some(Coast),
            bias: 0.5,
            terms: &[(Crowd, 1.0)],
            scale: 2.0,
        },
        gain: OnGain { habitat: Some((Habitat::Land, 10.0)), at_coast: true, ..NO_CHANGE },
        ..BASE
    },
    InnovationSpec {
        name: "roots",
        slug: "roots", effects: &[Rooted],
        requires: bit(DESICCATION) | bit(PHOTOSYNTHESIS),
        upkeep: 0.95,
        pressure: sum(LAND_PHOTO, &[(Arid, 1.0), (Crowd, 1.0)]),
        ..BASE
    },
    InnovationSpec { name: "rock-dissolving chemistry", slug: "rock_dissolving", effects: &[RockMining], upkeep: 0.95, pressure: sum(ANYONE, &[(Infertile, 1.0)]), ..BASE },
    InnovationSpec {
        name: "antifreeze",
        slug: "antifreeze", effects: &[ColdTolerance],
        upkeep: 0.95,
        pressure: sum(ANYONE, &[(Cold, 2.0)]),
        gain: OnGain { tolerance_mul: 1.3, ..NO_CHANGE },
        ..BASE
    },
    InnovationSpec {
        name: "dark pigment",
        slug: "dark_pigment", effects: &[IceAlgae],
        requires: bit(PHOTOSYNTHESIS),
        upkeep: 0.98,
        pressure: sum(PHOTO, &[(Cold, 1.0), (Ice, 2.0)]),
        gain: OnGain { pigment: Some(-0.8), ..NO_CHANGE },
        transfer_pigment: Some(-0.6),
        ..BASE
    },
    InnovationSpec {
        name: "reflective coat",
        slug: "reflective",
        requires: bit(PHOTOSYNTHESIS),
        upkeep: 0.97,
        pressure: sum(PHOTO, &[(Heat, 2.0)]),
        gain: OnGain { pigment: Some(0.8), ..NO_CHANGE },
        transfer_pigment: Some(0.6),
        ..BASE
    },
    InnovationSpec {
        name: "methanogenesis",
        slug: "methanogenesis", effects: &[AnoxicEnergy],
        founds: Rank::Order,
        pressure: Pressure {
            gate: Gate { not_energy: Some(Energy::Photo), lacks: bit(RESPIRATION), ..ANYONE },
            times: Some(Anoxia),
            bias: 0.5,
            terms: &[(Crowd, 1.0)],
            scale: 1.0,
        },
        gain: OnGain { energy: Some(Energy::Chemo), ..NO_CHANGE },
        ..BASE
    },
    InnovationSpec {
        name: "flight",
        slug: "flight",
        requires: bit(MULTICELLULAR) | bit(DESICCATION),
        upkeep: 0.85,
        transferable: false,
        founds: Rank::Order,
        pressure: sum(LAND_MULTI, &[(Crowd, 1.0), (Predation, 1.0)]),
        gain: OnGain { dispersal_mul: 3.0, ..NO_CHANGE },
        jumps: Jumps::Flight,
        ..BASE
    },
    InnovationSpec {
        name: "burrowing",
        slug: "burrowing", effects: &[Burrowing],
        requires: bit(MULTICELLULAR),
        upkeep: 0.95,
        pressure: sum(MULTI, &[(Predation, 1.0), (Cold, 0.3)]),
        ..BASE
    },
    InnovationSpec {
        name: "spores and seeds",
        slug: "spores",
        requires: bit(ROOTS),
        upkeep: 0.97,
        pressure: sum(LAND_PHOTO, &[(Arid, 2.0)]),
        gain: OnGain { water_need_mul: 0.5, ..NO_CHANGE },
        jumps: Jumps::Times(3.0),
        ..BASE
    },
    InnovationSpec {
        name: "lignin (wood)",
        slug: "lignin", effects: &[Canopy],
        requires: bit(ROOTS),
        upkeep: 0.95,
        founds: Rank::Class,
        // Light is the contested resource once land is green.
        pressure: sum(LAND_PHOTO, &[(Crowd, 2.0)]),
        ..BASE
    },
    InnovationSpec {
        name: "lignin decay",
        slug: "lignin_decay", effects: &[WoodEating],
        upkeep: 0.97,
        // Dead wood piling up is food nobody can eat yet.
        pressure: sum(Gate { habitat: Some(Habitat::Land), energy: Some(Energy::Hetero), ..ANYONE }, &[(Wood, 6.0)]),
        ..BASE
    },
    InnovationSpec {
        name: "tool use",
        slug: "tool_use", effects: &[NicheConstruction],
        requires: bit(MULTICELLULAR) | bit(DESICCATION),
        upkeep: 0.85,
        transferable: false,
        founds: Rank::Order,
        pressure: sum(Gate { energy: Some(Energy::Hetero), ..LAND_MULTI }, &[(Crowd, 1.0), (Predation, 1.0), (Cold, 0.5)]),
        // Rare: big brains are a long shot even under pressure.
        rarity: 0.08,
        gain: OnGain { dispersal_mul: 2.0, ..NO_CHANGE },
        jumps: Jumps::Times(3.0),
        ..BASE
    },
    InnovationSpec {
        name: "warm blood",
        slug: "endothermy", effects: &[Endothermy],
        requires: bit(MULTICELLULAR) | bit(RESPIRATION),
        // Burning food to stay warm is dear.
        upkeep: 0.88,
        transferable: false,
        founds: Rank::Order,
        // Cold and ice push active consumers to make their own heat, and
        // so does crowding: a warm body can work the cold night and winter
        // others can't.
        pressure: sum(Gate { energy: Some(Energy::Hetero), ..MULTI }, &[(Cold, 2.0), (Ice, 1.0), (Crowd, 1.0)]),
        rarity: 0.6,
        gain: OnGain { dispersal_mul: 1.5, ..NO_CHANGE },
        ..BASE
    },
    InnovationSpec {
        name: "eyes",
        slug: "eyes", effects: &[Vision],
        requires: bit(MULTICELLULAR),
        upkeep: 0.97,
        transferable: false,
        // An arms race: hunters and hunted both gain from seeing.
        pressure: sum(MULTI, &[(Predation, 2.0), (Crowd, 0.5)]),
        rarity: 0.5,
        ..BASE
    },
    InnovationSpec {
        name: "societies",
        slug: "sociality", effects: &[Cooperation],
        requires: bit(MULTICELLULAR),
        upkeep: 0.95,
        transferable: false,
        // Safety in numbers, and shared work when space is tight.
        pressure: sum(MULTI, &[(Predation, 1.0), (Crowd, 1.0)]),
        rarity: 0.3,
        ..BASE
    },
    InnovationSpec {
        name: "language",
        slug: "language", effects: &[NicheConstruction, Culture],
        requires: bit(TOOL_USE) | bit(SOCIALITY),
        upkeep: 0.85,
        transferable: false,
        founds: Rank::Order,
        pressure: sum(Gate { energy: Some(Energy::Hetero), ..LAND_MULTI }, &[(Crowd, 1.0), (Cold, 0.5)]),
        // The rarest step of all.
        rarity: 0.05,
        gain: OnGain { dispersal_mul: 2.0, ..NO_CHANGE },
        jumps: Jumps::Times(3.0),
        ..BASE
    },
    InnovationSpec {
        name: "fire-making",
        slug: "fire_use", effects: &[FireMaking],
        requires: bit(TOOL_USE),
        upkeep: 0.95,
        transferable: false,
        // Tool users who live with wildfire learn to keep it, and cold
        // makes a hearth worth more. No wildfire, no pressure: thin air or
        // bare ground never teaches it.
        pressure: Pressure {
            gate: Gate { energy: Some(Energy::Hetero), ..LAND_MULTI },
            times: Some(Fire),
            bias: 0.5,
            terms: &[(Cold, 1.0), (Crowd, 0.5)],
            scale: 4.0,
        },
        rarity: 0.3,
        gain: OnGain { tolerance_mul: 1.2, ..NO_CHANGE },
        ..BASE
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Prerequisites name real innovations, never the innovation itself,
    /// and have no cycles (each can be reached from nothing).
    #[test]
    fn tree_is_well_formed() {
        let all = (1u32 << INNOVATIONS) - 1;
        let mut reachable = 0u32;
        loop {
            let before = reachable;
            for (k, s) in TREE.iter().enumerate() {
                assert_eq!(s.requires & !all, 0, "{} requires an unknown innovation", s.name);
                assert_eq!(s.requires & bit(k), 0, "{} requires itself", s.name);
                assert!(!s.name.is_empty());
                if reachable & s.requires == s.requires {
                    reachable |= bit(k);
                }
            }
            if reachable == before {
                break;
            }
        }
        assert_eq!(reachable, all, "some innovations can never be reached");
    }
}
