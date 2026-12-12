//! Checks `data/epithets.toml` (the epithet word lists, docs/deprecated/data-tables.md
//! section E): every list the namer asks for exists, none is unused, every
//! word is a lexicon adjective of the list's group, weights are positive,
//! and a list's words reach the names the namer gives.

use sim::evolution::innov::*;
use sim::evolution::{Energy, Habitat};
use sim::names::{self, Group, View};
use sim::rng::Rng;

/// A plain many-celled lineage with innovations `innov`.
fn view(habitat: Habitat, energy: Energy, innov: sim::traits::Mask) -> View {
    View { habitat, energy, innov, t_opt: 15.0, water_need: 1.0, dispersal: 1.0, pigment: 0.0, form: [0.0; 4], size: 0.0, own_themes: 0, key_theme: 0 }
}

#[test]
fn lists_match_the_code_and_the_lexicon() {
    if let Err(e) = names::check_epithet_lists() {
        panic!("data/epithets.toml:\n{e}");
    }
}

/// The namer's picks come from the lists: a flier's habit word is one of
/// the flight list's, and a burrower's substrate word one of the burrow or
/// sea-floor lists'.
#[test]
fn picks_come_from_the_lists() {
    let bit = sim::traits::bit;
    let flier = view(Habitat::Land, Energy::Hetero, bit(MULTICELLULAR) | bit(DESICCATION) | bit(FLIGHT));
    let flight = ["volans", "volucer", "errans", "vagans", "omnivorus", "gregarius", "socialis", "solitarius"];
    let mut rng = Rng::new(7);
    for _ in 0..50 {
        let w = names::word(Group::Habit, &flier, &mut rng).expect("a habit word");
        assert!(flight.contains(&w.m.as_str()), "{}", w.m);
    }
    let digger = view(Habitat::Sea, Energy::Hetero, bit(MULTICELLULAR) | bit(BURROWING));
    let ground = ["terricola", "arenicola", "limosus", "arenarius", "saxatilis", "salinus"];
    for _ in 0..50 {
        let w = names::word(Group::Substrate, &digger, &mut rng).expect("a substrate word");
        assert!(ground.contains(&w.m.as_str()), "{}", w.m);
    }
}
