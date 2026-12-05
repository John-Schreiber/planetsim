//! The milestone table (`data/milestones.toml`): its order is frozen,
//! because saves store a reached milestone by index, and every row's test
//! names something that exists.

use sim::milestones::{Test, milestones, parse};

/// The keys in file order, as saves index them. Add new milestones at the
/// end of the file and of this list; never reorder or remove.
const FROZEN: [&str; 27] = [
    "first_life",
    "photosynthesis",
    "oxygenic",
    "great_oxidation",
    "respiration",
    "predation",
    "multicellular",
    "hard_parts",
    "land",
    "roots",
    "seeds",
    "forests",
    "coal_age",
    "wood_rot",
    "burrowing",
    "flight",
    "return_to_sea",
    "convergence",
    "hundred",
    "thousand",
    "land_over_sea",
    "recovery",
    "tool_users",
    "endothermy",
    "eyes",
    "societies",
    "language",
];

#[test]
fn order_is_frozen() {
    let keys: Vec<&str> = milestones().iter().map(|m| m.key.as_str()).collect();
    assert!(keys.len() >= FROZEN.len(), "milestones were removed: saves index them");
    assert_eq!(&keys[..FROZEN.len()], &FROZEN[..], "milestones were reordered or renamed: saves index them by position");
}

#[test]
fn keys_unique_and_titles_present() {
    let ms = milestones();
    for (i, m) in ms.iter().enumerate() {
        assert!(!m.title.trim().is_empty(), "{} has no title", m.key);
        assert!(ms[..i].iter().all(|o| o.key != m.key), "duplicate key {}", m.key);
    }
}

#[test]
fn tests_are_sensible() {
    for m in milestones() {
        match m.test {
            Test::First(k) => assert!(k < sim::traits::authored().len(), "{}: innovation {k}", m.key),
            Test::O2Above(x) | Test::CoalAbove(x) | Test::FireAbove(x) => assert!(x > 0.0 && x < 1.0, "{}: threshold {x}", m.key),
            Test::Alive(n) | Test::Ever(n) => assert!(n > 1, "{}: count {n}", m.key),
            Test::Moment | Test::LandOverSea => {}
        }
    }
    // An innovation has at most one "first" milestone (`for_innovation`).
    let firsts: Vec<usize> = milestones().iter().filter_map(|m| if let Test::First(k) = m.test { Some(k) } else { None }).collect();
    for (i, k) in firsts.iter().enumerate() {
        assert!(!firsts[..i].contains(k), "two milestones for innovation {k}");
    }
}

#[test]
fn unknown_innovation_is_an_error() {
    let bad = "[[milestone]]\nkey = \"x\"\ntitle = \"x\"\ntest = { first = \"telepathy\" }\n";
    assert!(parse(bad).unwrap_err().contains("telepathy"));
    let typo = "[[milestone]]\nkey = \"x\"\ntitle = \"x\"\ntest = { o2_abov = 0.1 }\n";
    assert!(parse(typo).is_err());
}
