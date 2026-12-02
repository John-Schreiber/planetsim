//! Checks the Latin adjective lexicon in `data/adjectives.toml`: known
//! groups and declensions, gender forms consistent with the declension,
//! no duplicates, every cited source listed, and enough words per group.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Deserialize;

const DATA: &str = include_str!("../data/adjectives.toml");

const GROUPS: &[&str] = &[
    "texture",
    "shape",
    "colour",
    "size",
    "abundance",
    "place",
    "substrate",
    "climate",
    "habit",
];
const DECLS: &[&str] = &["1-2", "3-two", "3-three", "3-comp", "3-one", "invariant"];
const USES: &[&str] = &["bot", "zoo"];
const MIN_PER_GROUP: usize = 15;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lexicon {
    sources: BTreeMap<String, Source>,
    adj: Vec<Adj>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct Source {
    citation: String,
    url: String,
    licence: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct Adj {
    group: String,
    m: String,
    f: String,
    n: String,
    decl: String,
    english: Option<String>,
    gloss: String,
    scale: Option<f64>,
    hue: Option<f64>,
    #[serde(rename = "use")]
    use_: Vec<String>,
    src: Vec<String>,
}

fn lexicon() -> Lexicon {
    toml::from_str(DATA).expect("adjectives.toml parses")
}

/// Why the three forms don't fit the declension, if they don't.
fn form_error(a: &Adj) -> Option<String> {
    let (m, f, n) = (a.m.as_str(), a.f.as_str(), a.n.as_str());
    let ok = match a.decl.as_str() {
        "1-2" => (m.ends_with("us") || m.ends_with("er")) && f.ends_with('a') && n.ends_with("um"),
        "3-two" => {
            m == f && m.ends_with("is") && n.ends_with('e') && n[..n.len() - 1] == m[..m.len() - 2]
        }
        "3-three" => {
            m.ends_with("er")
                && f.ends_with("ris")
                && n.ends_with("re")
                && f[..f.len() - 2] == n[..n.len() - 1]
        }
        "3-comp" => m == f && m.ends_with("or") && n == format!("{}us", &m[..m.len() - 2]),
        "3-one" | "invariant" => m == f && f == n,
        _ => return Some(format!("unknown decl {:?}", a.decl)),
    };
    (!ok).then(|| format!("forms {m}/{f}/{n} don't fit decl {}", a.decl))
}

#[test]
fn every_entry_is_well_formed() {
    let lex = lexicon();
    let mut errors = Vec::new();
    for a in &lex.adj {
        let id = &a.m;
        if !GROUPS.contains(&a.group.as_str()) {
            errors.push(format!("{id}: unknown group {:?}", a.group));
        }
        if !DECLS.contains(&a.decl.as_str()) {
            errors.push(format!("{id}: unknown decl {:?}", a.decl));
        }
        if let Some(e) = form_error(a) {
            errors.push(format!("{id}: {e}"));
        }
        for form in [&a.m, &a.f, &a.n] {
            if form.is_empty() || !form.chars().all(|c| c.is_ascii_lowercase()) {
                errors.push(format!("{id}: form {form:?} is not plain lowercase Latin"));
            }
        }
        let words = a.gloss.split_whitespace().count();
        if !(1..=5).contains(&words) {
            errors.push(format!("{id}: gloss {:?} should be 1-5 words", a.gloss));
        }
        if let Some(s) = a.scale {
            if !(0.0..=1.0).contains(&s) {
                errors.push(format!("{id}: scale {s} outside 0..1"));
            }
        }
        if let Some(h) = a.hue {
            if !(0.0..360.0).contains(&h) {
                errors.push(format!("{id}: hue {h} outside 0..360"));
            }
        }
        if a.use_.is_empty() || a.use_.iter().any(|u| !USES.contains(&u.as_str())) {
            errors.push(format!("{id}: use {:?} must be bot and/or zoo", a.use_));
        }
        if a.src.is_empty() {
            errors.push(format!("{id}: no source"));
        }
        for s in &a.src {
            if !lex.sources.contains_key(s) {
                errors.push(format!("{id}: source {s:?} not in [sources]"));
            }
        }
    }
    assert!(
        errors.is_empty(),
        "{} problems:\n{}",
        errors.len(),
        errors.join("\n")
    );
}

#[test]
fn no_duplicate_words() {
    let lex = lexicon();
    let mut seen = HashSet::new();
    let dups: Vec<_> = lex
        .adj
        .iter()
        .filter(|a| !seen.insert(a.m.as_str()))
        .map(|a| a.m.as_str())
        .collect();
    assert!(dups.is_empty(), "duplicate masculine forms: {dups:?}");
}

#[test]
fn sources_are_cited_and_complete() {
    let lex = lexicon();
    let cited: HashSet<&str> = lex
        .adj
        .iter()
        .flat_map(|a| a.src.iter().map(String::as_str))
        .collect();
    for (id, s) in &lex.sources {
        assert!(
            cited.contains(id.as_str()),
            "source {id} is listed but never cited"
        );
        assert!(
            !s.citation.is_empty() && !s.licence.is_empty(),
            "source {id} lacks citation or licence"
        );
    }
}

#[test]
fn every_group_is_well_stocked() {
    let lex = lexicon();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for a in &lex.adj {
        *counts.entry(a.group.as_str()).or_default() += 1;
    }
    for g in GROUPS {
        let n = counts.get(g).copied().unwrap_or(0);
        assert!(
            n >= MIN_PER_GROUP,
            "group {g} has only {n} adjectives (want {MIN_PER_GROUP}+)"
        );
    }
    // Animals need their own vocabulary: at least a third zoological or shared.
    let zoo = lex
        .adj
        .iter()
        .filter(|a| a.use_.iter().any(|u| u == "zoo"))
        .count();
    assert!(
        zoo * 3 >= lex.adj.len(),
        "only {zoo} of {} adjectives are zoological",
        lex.adj.len()
    );
}

#[test]
fn known_forms_are_right() {
    let lex = lexicon();
    let by_m: HashMap<&str, &Adj> = lex.adj.iter().map(|a| (a.m.as_str(), a)).collect();
    for (m, f, n) in [
        ("ruber", "rubra", "rubrum"),
        ("niger", "nigra", "nigrum"),
        ("asper", "aspera", "asperum"),
        ("vulgaris", "vulgaris", "vulgare"),
        ("velutinus", "velutina", "velutinum"),
        ("volans", "volans", "volans"),
        ("vorax", "vorax", "vorax"),
        ("minor", "minor", "minus"),
        ("fossor", "fossor", "fossor"),
    ] {
        let a = by_m.get(m).unwrap_or_else(|| panic!("{m} missing"));
        assert_eq!((a.f.as_str(), a.n.as_str()), (f, n), "{m}");
    }
}
