//! Checks the name parts in `data/roots.toml` (Greek and Latin roots, genus
//! endings, body-plan prefixes) and pins the names they produce.
//!
//! The fingerprint was taken while these tables were still Rust literals in
//! `names.rs` (data-tables plan, step D). Names are shown to the player and
//! saved with each lineage, so moving the tables to data must not change a
//! single one: a reordered root, a typo in a stem or a wrong theme changes
//! the fingerprint.


use sim::evolution::{Energy, Habitat};
use sim::names::{self, View};
use sim::rng::Rng;
use sim::traits::Mask;

const DATA: &str = include_str!("../data/roots.toml");


/// FNV-1a over every generated name and etymology. Re-pinned when fire
/// merged (owner-approved name change): a 24th innovation (FIRE_USE, which
/// shifts the keys this loops over), the Hearth theme and four Hearth roots
/// appended to the table.
/// Updated on branch `life` (2026-12-04): 57 traits appended to traits.toml,
/// so the loop draws wider trait sets and the new traits' themes steer
/// names. With the first 24 alone the old value still held.
/// Updated again (2026-12-04): five body-plan traits appended (radial body,
/// sessile life, tentacles, grasping hands, opposable thumbs).
/// Updated again (2026-12-05): plumage appended, capability tags (provides
/// and needs) and loosened Earth-order prerequisites change which traits a
/// lineage can gain, so names change.
const FINGERPRINT: u64 = 0xbf01_07d8_831e_bf3c;

fn fnv(h: &mut u64, s: &str) {
    for b in s.bytes().chain([0u8]) {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x0100_0000_01b3);
    }
}

/// A spread of founders: every habitat and energy, every innovation alone,
/// and random mixes of traits.
fn views() -> Vec<View> {
    let mut out = Vec::new();
    let mut r = Rng::new(0x5eed_d00d);
    for i in 0..600 {
        let n = sim::traits::authored().len();
        let innov: Mask = if i < n {
            1 << i
        } else {
            let all: Mask = if n >= 128 { Mask::MAX } else { (1 << n) - 1 };
            // One 32-bit draw per 32 traits (one draw while there were 24).
            (0..n.div_ceil(32)).fold(0, |m: Mask, j| m | ((r.f64() * u32::MAX as f64) as u32 as Mask) << (32 * j)) & all
        };
        out.push(View {
            habitat: if i % 2 == 0 { Habitat::Sea } else { Habitat::Land },
            energy: [Energy::Chemo, Energy::Photo, Energy::Hetero][i % 3],
            innov,
            t_opt: -10.0 + 60.0 * r.f64(),
            water_need: r.f64(),
            dispersal: r.f64(),
            pigment: r.f64(),
            form: [2.0 * r.f64() - 1.0, 2.0 * r.f64() - 1.0, 2.0 * r.f64() - 1.0, 2.0 * r.f64() - 1.0],
            size: -12.0 + 16.0 * r.f64(),
            own_themes: 0,
            key_theme: 0,
        });
    }
    out
}

fn fingerprint() -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let vs = views();
    for style_seed in [1u64, 42, 0xdead_beef] {
        let mut rng = Rng::new(style_seed ^ 7);
        let mut forms: Vec<String> = Vec::new();
        let mut eras: Vec<String> = Vec::new();
        for (i, v) in vs.iter().enumerate() {
            let key = if i % 4 == 0 { None } else { Some(i % sim::traits::authored().len()) };
            let coined = (i % 9 == 0).then(|| "quor".to_string());
            let g = names::genus(v, key, style_seed, coined, &mut rng);
            for s in [&g.class, &g.class_long, &g.genus, &g.family, &g.order, &g.etymology] {
                fnv(&mut h, s);
            }
            fnv(&mut h, &format!("{:?}", g.gender));
            let f = names::form_name(v.form, &forms, &mut rng);
            fnv(&mut h, &f);
            forms.push(f);
            if forms.len() > 10 {
                forms.clear();
            }
            let (e, ety) = names::era(Some(v), &eras, style_seed);
            fnv(&mut h, &e);
            fnv(&mut h, &ety);
            eras.push(e);
        }
        let (e, ety) = names::era(None, &eras, style_seed);
        fnv(&mut h, &e);
        fnv(&mut h, &ety);
    }
    h
}

#[test]
fn names_are_unchanged() {
    let h = fingerprint();
    assert_eq!(h, FINGERPRINT, "generated names changed: fingerprint {h:#018x}");
}

#[test]
fn table_parses_with_its_counts() {
    // The counts the fingerprint was taken with. Appending parts is allowed
    // (raise these and re-pin); anything else changes names in saves.
    assert_eq!(names::check_roots(DATA), Ok((83, 29, 12)));
}

#[test]
fn unknown_names_and_fields_fail_the_load() {
    let ok = "[[root]]
stem = \"a\"
lemma = \"b\"
lang = \"greek\"
gloss = \"c\"
theme = \"sea\"
              [[ending]]
word = \"d\"
gender = \"f\"
lemma = \"e\"
lang = \"latin\"
gloss = \"g\"
stem = \"h\"
register = \"zoo\"
needs = \"wing\"
              [[form_root]]
prefix = \"spiro\"
";
    assert_eq!(names::check_roots(ok), Ok((1, 1, 1)));
    for (from, to) in [
        ("\"greek\"", "\"gothic\""),
        ("\"sea\"", "\"ocean\""),
        ("\"f\"", "\"F\""),
        ("\"zoo\"", "\"fungi\""),
        ("\"wing\"", "\"fin\""),
        ("prefix", "prefx"),
    ] {
        assert!(names::check_roots(&ok.replacen(from, to, 1)).is_err(), "{from} -> {to} should fail");
    }
    let dup = format!("{ok}[[form_root]]
prefix = \"spiro\"
");
    assert!(names::check_roots(&dup).is_err(), "a repeated part should fail");
}
