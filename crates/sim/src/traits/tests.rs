use crate::evolution::{Energy, Habitat};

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
