//! The trait table (`data/traits.toml`): named rows stay where Rust
//! expects them, rows are only appended, and a world's generated rows are
//! saved, named in the encyclopedia and reached by innovation.

use sim::evolution::innov::*;
use sim::traits::{NAMED, authored, index};

/// Rows by position. Saves store traits as bits by row, so this list only
/// ever grows at the end.
const FROZEN: [&str; NAMED] = [
    "photosynthesis",
    "oxygenic",
    "respiration",
    "predation",
    "multicellularity",
    "hard_parts",
    "desiccation",
    "roots",
    "rock_dissolving",
    "antifreeze",
    "dark_pigment",
    "reflective",
    "methanogenesis",
    "flight",
    "burrowing",
    "spores",
    "lignin",
    "lignin_decay",
    "tool_use",
    "endothermy",
    "eyes",
    "sociality",
    "language",
    "fire_use",
];

#[test]
fn named_rows_stay_put() {
    let t = authored();
    for (k, slug) in FROZEN.iter().enumerate() {
        assert_eq!(t[k].slug, *slug, "row {k} moved: saves index traits by position");
    }
    for (k, want) in [
        (PHOTOSYNTHESIS, "photosynthesis"),
        (MULTICELLULAR, "multicellularity"),
        (LIGNIN, "lignin"),
        (TOOL_USE, "tool_use"),
        (FIRE_USE, "fire_use"),
    ] {
        assert_eq!(index(want), Some(k));
    }
}

#[test]
fn every_row_is_written_out() {
    for t in authored() {
        assert!(!t.note.trim().is_empty(), "{} has no note", t.slug);
        assert!(t.note.ends_with('.'), "{}: a note is a sentence", t.slug);
        assert!(t.hooks != 0 || !t.channels.is_empty() || t.gain != sim::traits::NO_CHANGE, "{} does nothing", t.slug);
        assert!(!t.pressure.terms.is_empty() || t.pressure.bias > 0.0, "{} can never appear", t.slug);
    }
}

/// Traits built from channels never use hooks: those are the Rust
/// mechanisms of the first 24.
#[test]
fn later_rows_use_channels_only() {
    for t in &authored()[NAMED..] {
        assert_eq!(t.hooks, 0, "{} uses a hook", t.slug);
        assert!(t.upkeep < 1.0, "{} pays no upkeep", t.slug);
    }
}

/// A world's own traits: added, checked, saved and loaded with it, and
/// shown in the encyclopedia.
#[test]
fn generated_traits_join_the_world() {
    use sim::traits::TraitRow;
    let mut w = sim::world::World::new(4, 3, sim::world::Params::default());
    let row = |slug: &str, k: f64, upkeep: f64| -> TraitRow {
        toml::from_str(&format!(
            "slug = '{slug}'\nname = '{slug} test'\nnote = 'A test.'\nupkeep = {upkeep}\nrarity = 0.5\npressure = {{ terms = [['cold', 2.0]] }}\neffect = [{{ channel = 'cold_tolerance', k = {k} }}]"
        ))
        .unwrap()
    };
    let n = w.life.table().len();
    let notes = w.add_generated_traits(&[
        row("w_frost", 0.4, 1.0),
        // Doesn't answer cold: refused.
        TraitRow { effect: row("w_x", 0.4, 0.9).effect.into_iter().map(|mut c| { c.channel = "disease".into(); c.k = -0.4; c }).collect(), ..row("w_bad", 0.4, 0.9) },
        // Hooks are Rust's: refused.
        TraitRow { hooks: vec!["oxygenic".into()], ..row("w_hook", 0.4, 0.9) },
        // Same slug as an authored trait: refused.
        row("antifreeze", 0.4, 0.9),
    ]);
    assert_eq!(w.life.table().len(), n + 1, "{notes:?}");
    assert_eq!(notes.len(), 4, "one repriced, three refused: {notes:?}");
    let spec = w.life.spec(n);
    assert!(spec.generated && spec.upkeep <= 1.0 - 0.15 * 0.4 + 1e-12);
    // Saved and loaded with the world.
    let dir = std::env::temp_dir().join(format!("planetsim-traits-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.psnap");
    w.save(&path).unwrap();
    let back = sim::world::World::load(&path).unwrap();
    assert_eq!(back.life.generated, w.life.generated);
    let _ = std::fs::remove_dir_all(&dir);
    // The encyclopedia has a page for it.
    use sim::encyclopedia::EncyclopediaExt;
    let page = w.life.page(sim::encyclopedia::Topic::Trait(n as u8)).expect("a page");
    assert!(page.title.contains("w_frost test"), "{}", page.title);
}

/// Every field-guide page writes out on a world that has its own traits
/// and has evolved for a while: indexes, every lineage (living and
/// extinct) and every trait, discovered or not.
#[test]
fn field_guide_pages_write_out() {
    use sim::encyclopedia::{EncyclopediaExt, Topic};
    use sim::fieldguide::FieldGuideExt;
    let mut w = sim::world::World::new(4, 1, sim::world::Params::default());
    let row: sim::traits::TraitRow = toml::from_str(
        "slug = 'w_gloom'\nname = 'gloom night eyes'\nnote = 'A test.'\ntheme = 'dark'\nupkeep = 0.9\nrarity = 1.0\n\
         pressure = { gate = { habitat = 'land', energy = 'hetero' }, terms = [['dark', 3.0], ['crowd', 1.0]] }\n\
         effect = [{ channel = 'capacity', k = 0.3, signal = 'dark' }]",
    )
    .unwrap();
    assert!(w.add_generated_traits(&[row]).is_empty());
    for _ in 0..300 {
        w.step(1e5);
    }
    let life = &w.life;
    for t in [Topic::Contents, Topic::Species, Topic::Taxa, Topic::Traits, Topic::Glossary, Topic::Fossils] {
        let p = life.page(t).unwrap_or_else(|| panic!("{t:?}: no page"));
        assert!(!p.sections.is_empty(), "{t:?}: empty");
    }
    for node in 0..life.tree.len() as u32 {
        let p = life.page(Topic::Lineage(node)).unwrap_or_else(|| panic!("lineage {node}: no page"));
        assert!(!p.title.is_empty() && !p.sections.is_empty(), "lineage {node}: empty page");
    }
    for k in 0..life.table().len() {
        assert!(life.page(Topic::Trait(k as u8)).is_some(), "trait {k}: no page");
    }
    for l in &life.lineages {
        let g = life.field_guide_rich(l);
        assert!(!g.appearance.is_empty(), "{}: no appearance", l.name);
    }
    println!("{} lineages ever, {} traits found of {}", life.tree.len(), life.discovered.count_ones(), life.table().len());
}
