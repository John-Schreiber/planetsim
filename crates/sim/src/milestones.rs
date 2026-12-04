//! Milestones in the history of life, as data: firsts and thresholds the
//! player can watch for (DESIGN.md, "Planned: scientific names, milestones
//! and an interactive tree", part 4).
//!
//! Each milestone is reached once per world. `Evolution` checks the
//! threshold tests every step, and reaches the `First` and `Moment` ones
//! where they happen in the evolution code. The table is in the order the
//! milestone track shows them: roughly the order they happened on Earth,
//! which need not be the order on another world. Saves record milestones
//! by their index here, so new ones go at the end.

use crate::evolution::innov::*;

/// What reaches a milestone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Test {
    /// The first lineage to evolve innovation `k`.
    First(usize),
    /// Reached by the evolution code at a named moment (`Evolution::reach`).
    Moment,
    /// Atmospheric O2 above this, bar.
    O2Above(f64),
    /// This many lineages alive at once.
    Alive(usize),
    /// This many lineages ever, living and extinct.
    Ever(usize),
    /// More biomass on land than in the sea.
    LandOverSea,
    /// Undecayed wood (coal in the making) above this share of the planet.
    CoalAbove(f64),
    /// Wildfire activity (`LifeTotals::fire`) above this.
    FireAbove(f64),
}

pub struct Milestone {
    /// Stable id, for saves and rules.
    pub key: &'static str,
    /// Event text ("first life on land: <lineage>").
    pub title: &'static str,
    pub test: Test,
}

const fn m(key: &'static str, title: &'static str, test: Test) -> Milestone {
    Milestone { key, title, test }
}

pub const MILESTONES: &[Milestone] = &[
    m("first_life", "first life", Test::Moment),
    m("photosynthesis", "first sunlight-eaters", Test::First(PHOTOSYNTHESIS)),
    m("oxygenic", "first oxygen-makers", Test::First(OXYGENIC)),
    m("great_oxidation", "the Great Oxidation: oxygen fills the air", Test::O2Above(0.02)),
    m("respiration", "first oxygen-breathers", Test::First(RESPIRATION)),
    m("predation", "first predators", Test::First(PREDATION)),
    m("multicellular", "first many-celled life", Test::First(MULTICELLULAR)),
    m("hard_parts", "first shells and skeletons", Test::First(HARD_PARTS)),
    m("land", "first life on land", Test::First(DESICCATION)),
    m("roots", "first roots", Test::First(ROOTS)),
    m("seeds", "first spores and seeds", Test::First(SPORES)),
    m("forests", "first forests", Test::First(LIGNIN)),
    m("coal_age", "a coal age: wood piles up faster than it rots", Test::CoalAbove(0.01)),
    m("wood_rot", "first wood-rotters", Test::First(LIGNIN_DECAY)),
    m("burrowing", "first burrowers", Test::First(BURROWING)),
    m("flight", "first fliers", Test::First(FLIGHT)),
    m("return_to_sea", "first return to the sea", Test::Moment),
    m("convergence", "first body plan reached twice independently", Test::Moment),
    m("hundred", "a hundred lineages alive at once", Test::Alive(100)),
    m("thousand", "a thousand lineages, living and extinct", Test::Ever(1000)),
    m("land_over_sea", "more life on land than in the sea", Test::LandOverSea),
    m("recovery", "diversity recovers after a mass extinction", Test::Moment),
    m("tool_users", "first tool users", Test::First(TOOL_USE)),
    m("endothermy", "first warm-blooded life", Test::First(ENDOTHERMY)),
    m("eyes", "first eyes", Test::First(EYES)),
    m("societies", "first societies", Test::First(SOCIALITY)),
    m("language", "first speech", Test::First(LANGUAGE)),
    // On Earth, charcoal appears about 420 Myr ago, once land plants gave
    // fuel and oxygen passed ~0.15 bar.
    m("wildfire", "first wildfires: charcoal in the rocks", Test::FireAbove(0.01)),
    m("fire_makers", "first fire-makers", Test::First(FIRE_USE)),
];

/// Index of the milestone with `key`.
pub fn index(key: &str) -> usize {
    MILESTONES.iter().position(|m| m.key == key).unwrap_or_else(|| panic!("unknown milestone {key}"))
}

/// The milestone for the first appearance of innovation `k`, if any.
pub fn for_innovation(k: usize) -> Option<usize> {
    MILESTONES.iter().position(|m| m.test == Test::First(k))
}

/// A milestone reached: when, and by which lineage (tree node), if one.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Reached {
    pub milestone: u16,
    pub time_myr: f64,
    pub node: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique() {
        for (i, a) in MILESTONES.iter().enumerate() {
            assert_eq!(index(a.key), i, "duplicate key {}", a.key);
        }
    }
}
