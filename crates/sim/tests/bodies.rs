//! Schema validation for `crates/sim/data/bodies.toml`: every authored plan
//! and mark parses cleanly, references real frames, marks, habitats, and
//! traits, covers every organism kind, and rejects malformed inputs.

use std::collections::HashSet;

use sim::bodies::{FRAMES, Kind, MARKS, Plan, WorldBodies, check_mark, check_plan, frame, mark, marks, plans};
use sim::evolution::Habitat;
use sim::traits::authored;

#[test]
fn shipped_bodies_table_is_valid_and_complete() {
    let ps = plans();
    let ms = marks();
    assert!(!ps.is_empty(), "bodies.toml has no plans");
    assert!(!ms.is_empty(), "bodies.toml has no marks");

    let authored_slugs: HashSet<&str> = authored().iter().map(|t| t.slug.as_str()).collect();
    let mut seen_slugs = HashSet::new();
    let mut kinds = HashSet::new();
    for p in ps {
        assert!(seen_slugs.insert(p.slug.as_str()), "duplicate plan slug `{}`", p.slug);
        kinds.insert(p.kind as u8);
        let f = frame(&p.frame).unwrap_or_else(|| panic!("plan `{}`: unknown frame `{}`", p.slug, p.frame));
        assert_eq!(f.kind, p.kind, "plan `{}` kind mismatch", p.slug);
        if let Some(h) = &p.habitat {
            assert!(Habitat::from_name(h).is_some(), "plan `{}`: invalid habitat `{h}`", p.slug);
        }
        for s in p.requires.iter().chain(&p.any).chain(&p.lacks) {
            assert!(authored_slugs.contains(s.as_str()), "plan `{}`: unknown trait `{s}`", p.slug);
        }
        for m in &p.marks {
            assert!(mark(m).is_some(), "plan `{}`: unknown mark `{m}`", p.slug);
        }
    }
    for k in [Kind::Microbe, Kind::Producer, Kind::Animal] {
        assert!(kinds.contains(&(k as u8)), "bodies.toml has no plan for {k:?}");
    }
    // Every authored mark references known traits and marks.
    for m in ms {
        assert!(authored_slugs.contains(m.trait_slug.as_str()), "mark for unknown trait `{}`", m.trait_slug);
        assert!(mark(&m.mark).is_some(), "unknown mark `{}`", m.mark);
        for w in &m.with {
            assert!(authored_slugs.contains(w.as_str()), "mark `with` unknown trait `{w}`");
        }
        for r in &m.replaces {
            assert!(mark(r).is_some(), "mark `replaces` unknown mark `{r}`");
        }
    }
    // Sanity: FRAMES and MARKS have unique names.
    let frame_names: HashSet<&str> = FRAMES.iter().map(|f| f.name).collect();
    assert_eq!(frame_names.len(), FRAMES.len(), "duplicate frame names");
    let mark_names: HashSet<&str> = MARKS.iter().map(|m| m.0).collect();
    assert_eq!(mark_names.len(), MARKS.len(), "duplicate mark names");
}

#[test]
fn bodies_rejects_bad_plans_marks_and_unknown_fields() {
    let known = |s: &str| s == "eyes" || s == "fur";
    let mut bad_frame = Plan {
        slug: "test".into(),
        name: "test".into(),
        note: String::new(),
        kind: Kind::Animal,
        frame: "no_such_frame".into(),
        habitat: None,
        requires: vec![],
        any: vec![],
        lacks: vec![],
        form: Default::default(),
        weight: 1.0,
        params: Default::default(),
        marks: vec![],
        generated: false,
    };
    assert!(check_plan(&mut bad_frame, &known).unwrap_err().contains("no frame"));

    let mut bad_hab = Plan { frame: "chain".into(), habitat: Some("sky".into()), ..bad_frame.clone() };
    assert!(check_plan(&mut bad_hab, &known).unwrap_err().contains("habitat"));

    let bad_mark = sim::bodies::MarkRow {
        trait_slug: "eyes".into(),
        mark: "not_a_mark".into(),
        kinds: vec![],
        with: vec![],
        replaces: vec![],
    };
    assert!(check_mark(&bad_mark, &known).unwrap_err().contains("no such mark"));

    // WorldBodies denies unknown fields.
    assert!(toml::from_str::<WorldBodies>("plans = []\nextra = 1\n").is_err());
}
