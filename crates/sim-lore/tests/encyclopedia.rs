//! Encyclopedia and field-guide coverage with generated traits.

use sim::traits::TraitRow;
use sim::{Params, World};
use sim_lore::encyclopedia::{EncyclopediaExt, Topic};
use sim_lore::fieldguide::FieldGuideExt;

/// A world's generated trait gets an encyclopedia page of its own.
#[test]
fn generated_trait_has_encyclopedia_page() {
    let mut w = World::new(4, 3, Params::default());
    let row: TraitRow = toml::from_str(
        "slug = 'w_frost'\nname = 'w_frost test'\nnote = 'A test.'\nupkeep = 1.0\nrarity = 0.5\n\
         pressure = { terms = [['cold', 2.0]] }\neffect = [{ channel = 'cold_tolerance', k = 0.4 }]",
    )
    .unwrap();
    let n = w.life.table().len();
    let _ = w.add_generated_traits(&[row]);
    let page = w.life.page(Topic::Trait(n as u8)).expect("a page");
    assert!(page.title.contains("w_frost test"), "{}", page.title);
}

/// Every field-guide page writes out on a world that has its own traits
/// and has evolved for a while: indexes, every lineage (living and
/// extinct) and every trait, discovered or not.
#[test]
fn field_guide_pages_write_out() {
    let mut w = World::new(4, 1, Params::default());
    let row: TraitRow = toml::from_str(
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
