//! Checks `data/habitus.toml` (the words → stand parameters table): it
//! parses, names only lexicon words, gives every lexicon group a rule, and
//! covers every adjective the namer can emit, either by an entry, the
//! `none` list, or its group's rule.

use std::collections::BTreeSet;

use sim::evolution::innov::*;
use sim::evolution::{Energy, Habitat};
use sim::names::{self, Group, View};
use sim::rng::Rng;
use sim_lore::look::LOOK_GROUPS;
use sim_lore::stand::{Rule, habitus_table, parse_habitus};

#[test]
fn table_parses_and_names_lexicon_words() {
    parse_habitus(include_str!("../../sim/data/habitus.toml")).expect("habitus.toml parses");
    let t = habitus_table();
    let lex: BTreeSet<&str> = names::adjectives().iter().map(|a| a.m.as_str()).collect();
    for w in t.file.word.keys() {
        assert!(lex.contains(w.as_str()), "[word] {w} is not in adjectives.toml");
    }
    for w in &t.file.none {
        assert!(lex.contains(w.as_str()), "none: {w} is not in adjectives.toml");
        assert!(!t.file.word.contains_key(w), "{w} is both an entry and in `none`");
    }
    let groups: BTreeSet<&str> = names::adjectives().iter().map(|a| a.group.as_str()).collect();
    for g in &groups {
        assert!(t.file.group.contains_key(*g), "no [group.{g}]");
    }
    for (name, g) in &t.file.group {
        assert!(groups.contains(name.as_str()), "unknown group {name}");
        if g.rule != Rule::Scale {
            assert!(g.height.is_none() && g.spacing.is_none() && g.rough.is_none(), "{name}: ranges need rule = \"scale\"");
        }
    }
    // Height multipliers must be positive.
    for (w, n) in &t.file.word {
        assert!(n.height.is_none_or(|h| h > 0.0), "{w}: height multiplies");
    }
}

/// Every word of every group in the lexicon (the namer's epithets can be
/// any of them).
#[test]
fn every_lexicon_word_is_covered() {
    let t = habitus_table();
    let mut missing = Vec::new();
    let groups: BTreeSet<&str> = names::adjectives().iter().map(|a| a.group.as_str()).collect();
    for g in groups {
        let words: Vec<_> = names::adjectives().iter().filter(|a| a.group == g).collect();
        for a in words {
            if let Err(e) = t.covers(a) {
                missing.push(e);
            }
        }
    }
    assert!(missing.is_empty(), "habitus.toml misses:\n{}", missing.join("\n"));
}

/// The namer's own choices for looks, over many random lineages, are all
/// covered (a second check through `names::word`, as lineages get them).
#[test]
fn every_emitted_look_word_is_covered() {
    let t = habitus_table();
    let mut rng = Rng::new(42);
    let mut seen = BTreeSet::new();
    for _ in 0..4000 {
        let mut innov: sim::traits::Mask = 0;
        for k in [MULTICELLULAR, ROOTS, LIGNIN, HARD_PARTS, REFLECTIVE, FLIGHT, BURROWING, PREDATION, TOOL_USE, LIGNIN_DECAY] {
            if rng.f64() < 0.4 {
                innov |= 1 << k;
            }
        }
        let v = View {
            habitat: if rng.f64() < 0.5 { Habitat::Land } else { Habitat::Sea },
            energy: [Energy::Photo, Energy::Chemo, Energy::Hetero][rng.below(3)],
            innov,
            t_opt: rng.range(-10.0, 45.0),
            water_need: rng.range(0.1, 5.0),
            dispersal: rng.range(0.2, 3.0),
            pigment: rng.range(-1.0, 1.0),
            form: [0; 4].map(|_| rng.range(-1.5, 1.5)),
            size: rng.range(-12.0, 5.0),
            own_themes: 0,
            key_theme: 0,
        };
        for g in LOOK_GROUPS.into_iter().chain([Group::Climate, Group::Substrate, Group::Place]) {
            if let Some(i) = names::word_index(g, &v, &mut rng) {
                seen.insert(i);
            }
        }
    }
    let lex = names::adjectives();
    for &i in &seen {
        t.covers(&lex[i]).unwrap_or_else(|e| panic!("{e}"));
    }
    assert!(seen.len() > 150, "the sample reaches most of the lexicon ({})", seen.len());
}
