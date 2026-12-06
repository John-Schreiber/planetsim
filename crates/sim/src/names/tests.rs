use crate::evolution::innov::*;
use crate::evolution::{Energy, Habitat};
use crate::rng::Rng;
use crate::traits::bit;

use super::lexicon::{Theme::*, themes};
use super::*;

fn view(habitat: Habitat, energy: Energy, innov: crate::traits::Mask) -> View {
    let size = if innov & bit(MULTICELLULAR) != 0 { -1.0 } else { crate::evolution::UNICELL_LOG_KG };
    View { habitat, energy, innov, t_opt: 15.0, water_need: 1.0, dispersal: 1.0, pigment: 0.0, form: [0.0; 4], size, own_themes: 0, key_theme: 0 }
}

/// A world's own trait steers names through its theme, like a
/// shipped one; without one, nothing changes.
#[test]
fn own_traits_lend_their_theme() {
    assert_eq!(theme_bit("no such theme"), 0);
    let mut v = view(Habitat::Sea, Energy::Photo, bit(PHOTOSYNTHESIS));
    v.t_opt = 30.0;
    let plain = themes(&v, None);
    assert!(plain.iter().all(|t| t.0 != Hearth));
    v.own_themes = theme_bit("hearth");
    assert!(themes(&v, None).iter().any(|t| t.0 == Hearth));
    // Founded on it: a strong lean, as a key innovation gives.
    v.own_themes = 0;
    v.key_theme = theme_bit("hearth");
    let w = themes(&v, Some(crate::traits::MAX_TRAITS - 1)).into_iter().find(|t| t.0 == Hearth).map(|t| t.1);
    assert_eq!(w, Some(2.0));
}

#[test]
fn lexicon_loads() {
    assert!(adjectives().len() > 300);
    assert_eq!(adjective("rugosa").map(|a| a.m.as_str()), Some("rugosus"));
}

/// Names are well formed, families and orders share the genus stem,
/// and endings follow the register.
#[test]
fn genus_names_are_well_formed() {
    let mut rng = Rng::new(3);
    let shelled = view(Habitat::Sea, Energy::Hetero, bit(MULTICELLULAR) | bit(HARD_PARTS) | bit(PREDATION));
    for seed in 0..200 {
        let coined = if seed % 5 == 0 { Some("vash".to_string()) } else { None };
        let g = genus(&shelled, Some(HARD_PARTS), seed, coined, &mut rng);
        assert!(g.genus.chars().next().unwrap().is_uppercase(), "{g:?}");
        assert!(g.genus.chars().all(|c| c.is_ascii_alphabetic()), "{g:?}");
        assert!(!g.genus.contains("oo") || g.genus.contains("zoon"), "{g:?}");
        assert_eq!(g.genus[..3], g.family[..3], "{g:?}");
        assert_eq!(g.genus[..3], g.order[..3], "{g:?}");
        assert!(g.family.ends_with("idae") || g.family.ends_with("aceae"), "{g:?}");
        assert!(!g.etymology.is_empty());
    }
    // A microbe takes microbial or general endings, never "-therium".
    let microbe = view(Habitat::Sea, Energy::Chemo, 0);
    for seed in 0..200 {
        let g = genus(&microbe, None, seed, None, &mut rng);
        assert!(!g.genus.ends_with("therium") && !g.genus.ends_with("dendron"), "{g:?}");
    }
}

/// No kingdoms: a sessile, shelled photosynthesiser can draw on both
/// registers.
#[test]
fn mixed_traits_mix_registers() {
    let mut rng = Rng::new(9);
    let v = view(Habitat::Sea, Energy::Photo, bit(MULTICELLULAR) | bit(HARD_PARTS) | bit(PHOTOSYNTHESIS));
    let names: Vec<GenusName> = (0..300).map(|s| genus(&v, None, s, None, &mut rng)).collect();
    assert!(names.iter().any(|g| g.family.ends_with("idae")));
    assert!(names.iter().any(|g| g.family.ends_with("aceae")));
}

/// Epithets agree with the genus's gender and avoid taken ones.
#[test]
fn epithets_agree_and_avoid_taken() {
    let mut rng = Rng::new(5);
    let v = view(Habitat::Land, Energy::Photo, bit(MULTICELLULAR) | bit(ROOTS));
    for _ in 0..200 {
        let e = epithet(&v, None, None, None, "Rhizella", Gender::F, &[], 1, &mut rng).unwrap();
        let a = adjective(&e).unwrap();
        assert_eq!(a.f, e);
    }
    let flier = view(Habitat::Land, Energy::Hetero, bit(MULTICELLULAR) | bit(FLIGHT));
    let mut seen = 0;
    for _ in 0..100 {
        let e = epithet(&flier, None, Some(FLIGHT), None, "Anemodon", Gender::M, &["volans"], 1, &mut rng).unwrap();
        assert_ne!(e, "volans");
        seen += (e == "volucer") as usize;
    }
    assert!(seen > 0, "a new flier is often named for flight");
    // No echoes of the genus: a rock-eater in "Saxisoma" is never "saxatile".
    let rock = view(Habitat::Sea, Energy::Chemo, bit(ROCK_DISSOLVING));
    for _ in 0..200 {
        let e = epithet(&rock, None, None, None, "Saxisoma", Gender::N, &[], 1, &mut rng).unwrap();
        assert!(!e.starts_with("sax"), "{e}");
    }
}
