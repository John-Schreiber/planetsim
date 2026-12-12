//! The fixture: each statistic's value (the mean over the seeds), the
//! per-seed values, a tolerance and how it is checked.
//!
//! Tolerances come from rules in the defs file:
//! `tol = max(k_range × (max − min over seeds), rel × |mean|, abs)`.
//! With three seeds, the range is about 1.7 σ of the seed-to-seed spread,
//! and the difference of two three-seed means has a spread of about
//! 0.8 σ, so `k_range = 1` passes a new world drawn from the same
//! distribution about 95 % of the time. The floors keep a statistic that
//! happens to agree across seeds from getting a zero tolerance.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// How a statistic is checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Within `value ± tol`.
    Band,
    /// At most `value + tol` (lower is better: step time).
    Max,
    /// At least `value − tol` (higher is better).
    Min,
    /// Recorded for reference, never checked.
    Record,
}

/// A tolerance rule. The rule with the longest `prefix` matching the
/// statistic's name (without its `start.` / `end.` phase) applies.
#[derive(Clone, Debug, Deserialize)]
pub struct Rule {
    pub prefix: String,
    #[serde(default = "one")]
    pub k_range: f64,
    #[serde(default)]
    pub rel: f64,
    #[serde(default)]
    pub abs: f64,
    pub kind: Kind,
}

fn one() -> f64 {
    1.0
}

/// One statistic in the fixture.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub value: f64,
    pub tol: f64,
    pub kind: Kind,
    /// Per-seed values, in the order of `meta.seeds`.
    pub seeds: Vec<f64>,
}

/// The fixture file (`tests/fixtures/baseline-0.1.toml`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct File {
    pub meta: Meta,
    /// Statistics at the start (`start.`) and end (`end.`) of the run.
    pub stat: BTreeMap<String, Entry>,
    /// Statistics over the run, per seed (recorded, not checked).
    pub series: BTreeMap<String, Series>,
}

impl File {
    pub fn parse(text: &str) -> Result<File, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }
}

/// How the fixture was made.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Meta {
    pub generated_by: String,
    /// The commit the sim was built from, and its date.
    pub commit: String,
    pub level: u32,
    pub seeds: Vec<u32>,
    pub myr: f64,
    pub dt_yr: f64,
}

/// A statistic over the run: checkpoint times and one row per seed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Series {
    pub myr: Vec<f64>,
    pub seeds: Vec<Vec<f64>>,
}

/// Strip the phase (`start.`, `end.`) from a statistic's name.
pub fn base_name(name: &str) -> &str {
    name.strip_prefix("start.").or_else(|| name.strip_prefix("end.")).unwrap_or(name)
}

/// The rule for a statistic: the longest matching prefix.
pub fn rule_for<'a>(rules: &'a [Rule], name: &str) -> Option<&'a Rule> {
    let base = base_name(name);
    rules.iter().filter(|r| base.starts_with(&r.prefix)).max_by_key(|r| r.prefix.len())
}

pub fn mean(x: &[f64]) -> f64 {
    if x.is_empty() {
        0.0
    } else {
        x.iter().sum::<f64>() / x.len() as f64
    }
}

/// Make an entry from per-seed values with the matching rule.
pub fn entry(rules: &[Rule], name: &str, seeds: Vec<f64>) -> Entry {
    let m = mean(&seeds);
    let lo = seeds.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = seeds.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let range = if seeds.is_empty() { 0.0 } else { hi - lo };
    let (tol, kind) = match rule_for(rules, name) {
        Some(r) => ((r.k_range * range).max(r.rel * m.abs()).max(r.abs), r.kind),
        None => (0.0, Kind::Record),
    };
    Entry { value: m, tol, kind, seeds }
}

/// A statistic outside its tolerance.
#[derive(Debug)]
pub struct Failure {
    pub name: String,
    pub expected: f64,
    pub tol: f64,
    pub kind: Kind,
    pub got: f64,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let want = match self.kind {
            Kind::Band => format!("{} ± {}", self.expected, self.tol),
            Kind::Max => format!("≤ {}", self.expected + self.tol),
            Kind::Min => format!("≥ {}", self.expected - self.tol),
            Kind::Record => "anything".into(),
        };
        write!(f, "{}: got {}, want {want}", self.name, self.got)
    }
}

/// Check the mean of each measured statistic against the fixture. A
/// statistic in the fixture but not measured fails too (the harness and
/// the fixture must name the same things).
pub fn check(fixture: &BTreeMap<String, Entry>, measured: &BTreeMap<String, Vec<f64>>) -> Vec<Failure> {
    let mut out = Vec::new();
    for (name, e) in fixture {
        if e.kind == Kind::Record {
            continue;
        }
        let got = match measured.get(name) {
            Some(v) => mean(v),
            None => f64::NAN,
        };
        let ok = match e.kind {
            Kind::Band => (got - e.value).abs() <= e.tol,
            Kind::Max => got <= e.value + e.tol,
            Kind::Min => got >= e.value - e.tol,
            Kind::Record => true,
        };
        if !ok {
            out.push(Failure { name: name.clone(), expected: e.value, tol: e.tol, kind: e.kind, got });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Vec<Rule> {
        vec![
            Rule { prefix: String::new(), k_range: 1.0, rel: 0.0, abs: 0.0, kind: Kind::Record },
            Rule { prefix: "hypsometry.".into(), k_range: 1.0, rel: 0.05, abs: 0.0, kind: Kind::Band },
            Rule { prefix: "hypsometry.land_fraction".into(), k_range: 1.0, rel: 0.0, abs: 0.02, kind: Kind::Band },
        ]
    }

    #[test]
    fn longest_prefix_wins_and_floors_apply() {
        let r = rules();
        assert_eq!(rule_for(&r, "end.hypsometry.land_fraction").unwrap().abs, 0.02);
        assert_eq!(rule_for(&r, "start.hypsometry.land_p50_m").unwrap().rel, 0.05);
        assert_eq!(rule_for(&r, "end.life.alive").unwrap().kind, Kind::Record);
        let e = entry(&r, "end.hypsometry.land_fraction", vec![0.30, 0.30, 0.30]);
        assert_eq!(e.tol, 0.02);
        let e = entry(&r, "end.hypsometry.land_p50_m", vec![400.0, 500.0, 600.0]);
        assert_eq!((e.value, e.tol), (500.0, 200.0));
    }

    #[test]
    fn check_reports_out_of_band_and_missing() {
        let r = rules();
        let mut f = BTreeMap::new();
        f.insert("end.hypsometry.land_p50_m".to_string(), entry(&r, "end.hypsometry.land_p50_m", vec![400.0, 600.0]));
        f.insert("end.hypsometry.land_fraction".to_string(), entry(&r, "end.hypsometry.land_fraction", vec![0.3]));
        let mut m = BTreeMap::new();
        m.insert("end.hypsometry.land_p50_m".to_string(), vec![900.0]);
        let fails = check(&f, &m);
        assert_eq!(fails.len(), 2);
        m.insert("end.hypsometry.land_p50_m".to_string(), vec![650.0]);
        m.insert("end.hypsometry.land_fraction".to_string(), vec![0.31]);
        assert!(check(&f, &m).is_empty());
    }
}
