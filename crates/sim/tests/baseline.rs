//! The baseline fixture (replan step 0a): today's world statistics with
//! tolerances, which the 0.2 world must match. Definitions in
//! `sim::baseline`; numbers in `tests/fixtures/baseline-0.1.toml`, written
//! by `cargo ex baseline -- stats`; thresholds and rules in
//! `tests/fixtures/baseline-defs.toml`.
//!
//! The full comparison runs three seeds for 500 Myr at level 6 (a few
//! minutes), so it is ignored by default:
//!
//!   cargo ftest --test baseline -- --ignored --nocapture

use std::collections::BTreeMap;
use std::path::Path;

use sim::baseline::{fixture, world, Defs};
use sim::{Params, World};

fn read(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn load() -> (Defs, fixture::File) {
    let defs = Defs::parse(&read("baseline-defs.toml")).expect("defs");
    let file = fixture::File::parse(&read("baseline-0.1.toml")).expect("fixture");
    (defs, file)
}

/// The fixture, the defs and the harness name the same statistics, so a
/// statistic can't be renamed or dropped in one place only. Cheap: one
/// level 3 world, not stepped.
#[test]
fn fixture_names_match_the_harness() {
    let (defs, file) = load();
    let w = World::new(3, 1, Params::default());
    let stats = world::world_stats(&w, &defs);
    for phase in ["start", "end"] {
        for name in stats.keys() {
            assert!(file.stat.contains_key(&format!("{phase}.{name}")), "{phase}.{name} is measured but not in the fixture");
        }
    }
    for name in file.stat.keys() {
        assert!(stats.contains_key(fixture::base_name(name)), "{name} is in the fixture but not measured");
    }
    for name in &defs.series {
        assert!(stats.contains_key(name), "series {name} is not a statistic");
        assert!(file.series.contains_key(name), "series {name} is not in the fixture");
    }
    for (name, e) in &file.stat {
        assert_eq!(e.seeds.len(), file.meta.seeds.len(), "{name}: one value per seed");
        let want = fixture::rule_for(&defs.rules, name).map(|r| r.kind);
        assert_eq!(Some(e.kind), want, "{name}: kind differs from the defs' rule (regenerate the fixture)");
    }
    assert_eq!(file.meta.seeds, defs.run.seeds, "fixture made with other seeds than the defs name");
    assert_eq!(file.meta.level, defs.run.level);
    assert_eq!(file.meta.myr, defs.run.myr);
}

/// Today's world against the fixture: the mean over the seeds of every
/// checked statistic within its tolerance.
#[test]
#[ignore = "runs 3 seeds × 500 Myr at level 6 (minutes); run with --ignored"]
fn world_matches_baseline() {
    let (defs, file) = load();
    let runs: Vec<world::SeedRun> = std::thread::scope(|s| {
        let hs: Vec<_> = defs.run.seeds.iter().map(|&seed| {
            let defs = &defs;
            s.spawn(move || world::run_seed(defs, seed, |_, myr| eprintln!("  seed {seed}: {myr:.0} Myr")))
        }).collect();
        hs.into_iter().map(|h| h.join().expect("seed run")).collect()
    });
    let mut measured: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for run in &runs {
        for (phase, stats) in [("start", &run.start), ("end", &run.end)] {
            for (k, &v) in stats {
                measured.entry(format!("{phase}.{k}")).or_default().push(v);
            }
        }
    }
    for (name, e) in &file.stat {
        if let Some(v) = measured.get(name) {
            eprintln!("{name:<40} {:>12.4} (fixture {:.4} ± {:.4}, {:?})", fixture::mean(v), e.value, e.tol, e.kind);
        }
    }
    let fails = fixture::check(&file.stat, &measured);
    for f in &fails {
        eprintln!("FAIL {f}");
    }
    assert!(fails.is_empty(), "{} statistics outside the baseline", fails.len());
}
