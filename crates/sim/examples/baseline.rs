//! Record the baseline fixture (replan step 0a): the numbers the 0.2 world
//! must match or beat. Definitions in `sim::baseline`; thresholds, run
//! settings and tolerance rules in `tests/fixtures/baseline-defs.toml`.
//! `scripts/baseline.ps1` runs all three parts in order.
//!
//!   cargo ex baseline -- stats
//!       Run every seed (in parallel) and write tests/fixtures/baseline-0.1.toml.
//!       Also saves the frame bench's world (out/bench/world-L6-S1-400.psnap)
//!       when seed 1 passes the pulse world's age and the file is missing.
//!   cargo run --release -p sim --example baseline -- perf [build-label]
//!       Step time on a fresh world and on the 400 Myr world, the pulse series
//!       and spectra; writes the [perf], [pulse_top] and [cadence] parts of
//!       tests/fixtures/baseline-0.1-perf.toml and the series as
//!       baseline-0.1-pulse.csv. Run it under the queue hold, in release.
//!   cargo ex baseline -- check [level] [myr] [plates|noplates] [seeds=1,2]
//!       Run every seed at `level` (default the defs') for `myr` (default
//!       the defs') and compare with the fixture, without writing it: every
//!       start statistic, and the end statistics when `myr` is the fixture's.
//!       The 0c port's checkpoints (docs/port-plan-0c.md §5).
//!   cargo ex baseline -- frame <label> [out/bench.jsonl]
//!       Copy the frame bench's lines for <label> into the [frame] part of
//!       the perf file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sim::baseline::fixture::{self, Entry, Kind};
use sim::baseline::{pulse, world, Defs, Stats};
use sim::World;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn defs() -> Defs {
    let path = fixtures().join("baseline-defs.toml");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    Defs::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The commit the sim was built from (short hash and date), for the files'
/// meta.
fn commit() -> String {
    std::process::Command::new("git")
        .args(["log", "-1", "--format=%h %cs"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn repo_out(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(rel)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("stats") => stats(),
        Some("check") => check(&args[1..]),
        Some("perf") => perf(args.get(1).cloned().unwrap_or_else(|| "unknown".into())),
        Some("pulse") => pulse_cmd(&args[1..]),
        Some("compare") => compare_cmd(&args[1..]),
        Some("frame") => frame(
            args.get(1).expect("frame <label> [jsonl]"),
            args.get(2).map(PathBuf::from).unwrap_or_else(|| repo_out("out/bench.jsonl")),
        ),
        _ => eprintln!("usage: baseline stats | check | perf [build-label] | pulse [level] [steps] [uniform|adaptive] | frame <label> [jsonl]"),
    }
}

fn pulse_cmd(args: &[String]) {
    let defs = defs();
    let cfg = pulse::PulseConfig::load().expect("pulse.toml");
    let level: u32 = args.first().and_then(|s| s.parse().ok()).unwrap_or(defs.run.level);
    let steps: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(240);
    let uniform = args.iter().any(|a| a == "uniform");
    let seed: u32 = args
        .iter()
        .find_map(|a| a.strip_prefix("seed=").and_then(|s| s.parse().ok()))
        .unwrap_or(1);
    let mut w = if uniform {
        World::new_uniform(level, seed, sim::Params::default())
    } else {
        World::new(level, seed, sim::Params::default())
    };
    let periods = pulse::loop_periods(sim::schedule::config(), (!uniform).then_some(sim::signals::config().step_every), 60);
    eprintln!(
        "pulse: level {level}, seed {seed}, {} ({} leaves), {} warmup + {} steps, periods {:?}",
        if uniform { "uniform" } else { "adaptive" },
        w.space.len(),
        defs.pulse.warmup_steps,
        steps,
        periods
    );
    let run = world::pulse_run(&mut w, defs.run.dt_yr, defs.pulse.warmup_steps, steps);
    let rep = pulse::evaluate(&run, &cfg, &periods);
    println!(
        "pulse result: {} (leaves={}, seg_len={}, periods={:?})",
        if rep.passed() { "PASS" } else { "FAIL" },
        w.space.len(),
        rep.seg_len,
        rep.periods
    );
    println!(
        "  step_ms: median {:.2}  p99 {:.2}  p99/median {:.2} (max {:.2})  Welch peak {:.2} @ p{} (max {:.2})",
        rep.step_median_ms,
        rep.step_p99_ms,
        rep.cost_spread,
        cfg.cost_spread_max,
        rep.cost_peak.1,
        rep.cost_peak.0,
        cfg.cost_peak_ratio_max
    );
    println!("  seam_ratio: {:.3} (max {:.2})", rep.mean_seam_ratio, cfg.seam_ratio_max);
    for (name, p, r) in &rep.field_peaks {
        println!("  field {:<16} Welch peak {:>6.2} @ p{:<2} (max {:.2})", name, r, p, cfg.field_peak_ratio_max);
    }
    if !rep.passed() {
        for (c, &name) in pulse::CHANNELS.iter().enumerate() {
            let series: Vec<f64> = run.changes.iter().map(|x| x[c]).collect();
            let psd = pulse::welch_spectrum(&series, rep.seg_len);
            let top = pulse::top_periods(&psd, rep.seg_len, 4);
            eprintln!("  top {name}: {:?}", top.iter().map(|(p, r)| format!("p{p:.1}={r:.1}")).collect::<Vec<_>>());
        }
        for f in &rep.failures {
            eprintln!("FAIL: {f}");
        }
        std::process::exit(1);
    }
}

/// Roadmap's "equal or equally interesting cells" comparison (0d step D4):
/// uniform level `u_level` (`6 * 4^u_level` leaves) vs adaptive starting at
/// `u_level - 1` with the exact same leaf budget (`6 * 4^u_level` leaves).
fn compare_cmd(args: &[String]) {
    let defs = defs();
    let cfg = pulse::PulseConfig::load().expect("pulse.toml");
    let u_level: u32 = args.first().and_then(|s| s.parse().ok()).unwrap_or(7);
    let steps: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(200);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let target_leaves = 6usize << (2 * u_level as usize);

    let run_one = |label: &str, mut w: World, adaptive: bool| {
        let periods = pulse::loop_periods(sim::schedule::config(), adaptive.then_some(sim::signals::config().step_every), 60);
        let init_leaves = w.space.len();
        let run = world::pulse_run(&mut w, defs.run.dt_yr, defs.pulse.warmup_steps, steps);
        let rep = pulse::evaluate(&run, &cfg, &periods);
        let stats = world::world_stats(&w, &defs);
        let mut lvls = [0usize; 14];
        for k in w.space.keys() {
            lvls[k.level() as usize] += 1;
        }
        println!("=== {label} (init={init_leaves}, end={} leaves, levels={lvls:?}) ===", w.space.len());
        println!(
            "  step_ms: median={:.2}  p99={:.2}  p99/median={:.2}  cost_peak={:.2}@p{}  seam={:.3}  pulse={}",
            rep.step_median_ms,
            rep.step_p99_ms,
            rep.cost_spread,
            rep.cost_peak.1,
            rep.cost_peak.0,
            rep.mean_seam_ratio,
            if rep.passed() { "PASS" } else { "FAIL" }
        );
        for (name, p, r) in &rep.field_peaks {
            println!("  field {:<16} peak={:.2}@p{}", name, r, p);
        }
        (stats, rep)
    };

    let (u_stats, _) = run_one(
        &format!("uniform L{u_level}"),
        World::new_uniform(u_level, seed, sim::Params::default()),
        false,
    );
    let (a_stats, _) = run_one(
        &format!("adaptive L{}-floor ({target_leaves} budget)", u_level - 1),
        World::new_with_budget(u_level - 1, seed, sim::Params::default(), target_leaves),
        true,
    );
    println!("\n=== Key statistics (uniform L{u_level} vs adaptive L{}-floor @ {target_leaves} leaves, seed {seed}, {} steps) ===", u_level - 1, defs.pulse.warmup_steps + steps);
    for key in [
        "hypsometry.land_fraction",
        "hypsometry.land_p50_m",
        "hypsometry.land_p90_m",
        "hypsometry.high_land_share",
        "hypsometry.ocean_depth_p50_m",
        "climate.temp_mean_c",
        "climate.precip_land_mean_m_yr",
        "climate.ice_fraction",
        "climate.glacier_fraction",
        "rivers.count",
        "rivers.long_count",
        "rivers.max_length_km",
        "basins.major_count",
        "basins.inland_share",
        "plates.active",
        "plates.speed_mean_cm_yr",
        "ocean.age_mean_myr",
        "life.alive",
        "life.biomass",
        "life.land_biomass",
    ] {
        let uv = u_stats.get(key).copied().unwrap_or(f64::NAN);
        let av = a_stats.get(key).copied().unwrap_or(f64::NAN);
        println!("  {key:<32} uniform={uv:>10.4}   adaptive={av:>10.4}");
    }
}

fn stats() {
    let defs = defs();
    let r = &defs.run;
    let bench_world = repo_out(&format!("out/bench/world-L{}-S1-{}.psnap", r.level, defs.pulse.world_myr));
    let t0 = std::time::Instant::now();
    let runs: Vec<world::SeedRun> = std::thread::scope(|s| {
        let handles: Vec<_> = r
            .seeds
            .iter()
            .map(|&seed| {
                let defs = &defs;
                let bench_world = &bench_world;
                s.spawn(move || {
                    world::run_seed(defs, seed, |w: &World, myr| {
                        eprintln!("  seed {seed}: {myr:.0} Myr, {:.0} s", t0.elapsed().as_secs_f64());
                        if seed == 1 && myr == defs.pulse.world_myr && !bench_world.exists() {
                            std::fs::create_dir_all(bench_world.parent().unwrap()).ok();
                            w.save(bench_world).unwrap_or_else(|e| panic!("save {}: {e}", bench_world.display()));
                            eprintln!("  saved {}", bench_world.display());
                        }
                    })
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("seed run")).collect()
    });

    let mut stat = BTreeMap::new();
    for (phase, pick) in [("start", 0usize), ("end", 1)] {
        let names: Vec<String> = runs[0].start.keys().cloned().collect();
        for name in names {
            let vals: Vec<f64> =
                runs.iter().map(|run| if pick == 0 { run.start[&name] } else { run.end[&name] }).collect();
            let key = format!("{phase}.{name}");
            stat.insert(key.clone(), fixture::entry(&defs.rules, &key, vals));
        }
    }
    let mut series = BTreeMap::new();
    for name in &defs.series {
        let seeds: Vec<Vec<f64>> =
            runs.iter().map(|run| run.series.iter().map(|s: &Stats| s.get(name).copied().unwrap_or(f64::NAN)).collect()).collect();
        series.insert(name.clone(), fixture::Series { myr: runs[0].series_myr.clone(), seeds });
    }
    let file = fixture::File {
        meta: fixture::Meta {
            generated_by: "cargo ex baseline -- stats".into(),
            commit: commit(),
            level: r.level,
            seeds: r.seeds.clone(),
            myr: r.myr,
            dt_yr: r.dt_yr,
        },
        stat,
        series,
    };
    let header = "# Baseline fixture (replan step 0a), generated by `cargo ex baseline -- stats`\n\
                  # from tests/fixtures/baseline-defs.toml. Do not edit by hand: change the defs\n\
                  # and regenerate. value = mean over meta.seeds; seeds = per-seed values;\n\
                  # tol and kind from the defs' rules (sim::baseline::fixture).\n\n";
    let path = fixtures().join("baseline-0.1.toml");
    std::fs::write(&path, format!("{header}{}", toml::to_string_pretty(&file).expect("serialize")))
        .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
    println!("wrote {} in {:.0} s", path.display(), t0.elapsed().as_secs_f64());
    for (name, e) in &file.stat {
        if name.starts_with("end.") {
            println!("{name:<40} {:>12.4} ±{:<10.4} {:?} {:?}", e.value, e.tol, e.kind, e.seeds);
        }
    }
}

fn check(args: &[String]) {
    let mut defs = defs();
    if let Some(l) = args.first().and_then(|a| a.parse().ok()) {
        defs.run.level = l;
    }
    let full = defs.run.myr;
    if let Some(m) = args.get(1).and_then(|a| a.parse().ok()) {
        defs.run.myr = m;
    }
    let mut params = sim::Params::default();
    if args.get(2).map(String::as_str) == Some("noplates") {
        params.tectonics.plate_count = 0;
    }
    // `seeds=1,2`: only these seeds (a quick check; the fixture's means are
    // over all its seeds, so expect wider misses).
    if let Some(list) = args.iter().find_map(|a| a.strip_prefix("seeds=")) {
        defs.run.seeds = list.split(',').map(|x| x.parse().expect("seed")).collect();
    }
    let file = fixture::File::parse(&std::fs::read_to_string(fixtures().join("baseline-0.1.toml")).expect("fixture"))
        .expect("fixture");
    let t0 = std::time::Instant::now();
    let runs: Vec<world::SeedRun> = std::thread::scope(|s| {
        let hs: Vec<_> = defs
            .run
            .seeds
            .iter()
            .map(|&seed| {
                let (defs, params) = (&defs, params.clone());
                s.spawn(move || {
                    world::run_seed_with(defs, seed, params, |_, myr| {
                        eprintln!("  seed {seed}: {myr:.0} Myr, {:.0} s", t0.elapsed().as_secs_f64())
                    })
                })
            })
            .collect();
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
    let compare_end = defs.run.myr == full;
    let wanted: BTreeMap<String, Entry> =
        file.stat.iter().filter(|(k, _)| compare_end || k.starts_with("start.")).map(|(k, e)| (k.clone(), e.clone())).collect();
    println!(
        "check: level {}, {} Myr, seeds {:?}, {} ({:.0} s)",
        defs.run.level,
        defs.run.myr,
        defs.run.seeds,
        if params.tectonics.plate_count == 0 { "plates off" } else { "plates on" },
        t0.elapsed().as_secs_f64()
    );
    let fails = fixture::check(&wanted, &measured);
    for (name, v) in &measured {
        let fx = file.stat.get(name);
        let flag = if fails.iter().any(|f| &f.name == name) { "FAIL" } else { "" };
        match fx {
            Some(e) => println!("{flag:<4} {name:<40} {:>12.4}  fixture {:>12.4} ± {:<10.4} {:?}", fixture::mean(v), e.value, e.tol, e.kind),
            None => println!("     {name:<40} {:>12.4}", fixture::mean(v)),
        }
    }
    println!("{} of {} compared statistics outside the fixture", fails.len(), wanted.len());
}

fn perf_path() -> PathBuf {
    fixtures().join("baseline-0.1-perf.toml")
}

fn read_perf() -> toml::Table {
    std::fs::read_to_string(perf_path()).ok().and_then(|t| t.parse::<toml::Table>().ok()).unwrap_or_default()
}

fn write_perf(t: &toml::Table) {
    let header = "# Baseline performance and pulse reference (replan step 0a), generated by\n\
                  # `cargo ex baseline -- perf` (release, queue held) and `-- frame <label>`.\n\
                  # Machine-dependent: the owner's Ryzen 7 5700X3D. [perf] entries use\n\
                  # sim::baseline::fixture::Entry; kind \"max\" = match or beat.\n\n";
    let path = perf_path();
    std::fs::write(&path, format!("{header}{}", toml::to_string_pretty(t).expect("serialize")))
        .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
    println!("wrote {}", path.display());
}

fn value<T: serde::Serialize>(x: &T) -> toml::Value {
    toml::Value::try_from(x).expect("toml value")
}

fn perf_entry(defs: &Defs, v: f64, kind: Kind) -> Entry {
    let tol = if kind == Kind::Record { 0.0 } else { defs.perf_rel_tol * v.abs() };
    Entry { value: v, tol, kind, seeds: Vec::new() }
}

/// Step-time statistics into `out` under `prefix`.
fn step_stats(defs: &Defs, prefix: &str, ms: &[f64], out: &mut BTreeMap<String, Entry>) {
    let med = pulse::percentile(ms, 0.5);
    let p99 = pulse::percentile(ms, 0.99);
    let mean = fixture::mean(ms);
    let mut put = |k: &str, v: f64, kind| {
        out.insert(format!("{prefix}.{k}"), perf_entry(defs, v, kind));
    };
    put("median_ms", med, Kind::Max);
    put("p99_ms", p99, Kind::Max);
    put("mean_ms", mean, Kind::Max);
    put("p10_ms", pulse::percentile(ms, 0.1), Kind::Record);
    put("p90_ms", pulse::percentile(ms, 0.9), Kind::Record);
    put("max_ms", pulse::percentile(ms, 1.0), Kind::Record);
    // The cost spread the 0.2 pulse test bounds (replan: under ~1.5).
    put("p99_over_median", if med > 0.0 { p99 / med } else { 0.0 }, Kind::Record);
}

/// Mean of `x` by index modulo `period`.
fn by_phase(x: &[f64], period: usize) -> Vec<f64> {
    (0..period)
        .map(|k| {
            let v: Vec<f64> = x.iter().skip(k).step_by(period).copied().collect();
            fixture::mean(&v)
        })
        .collect()
}

fn perf(build: String) {
    let defs = defs();
    let p = &defs.pulse;
    let r = &defs.run;
    let mut table = read_perf();
    let mut perf: BTreeMap<String, Entry> = BTreeMap::new();
    let mut top = toml::Table::new();
    let mut cadence = toml::Table::new();

    // A fresh world, as `profile` measures (after a short warm-up).
    eprintln!("fresh world: level {}, seed 1, {} steps", r.level, p.fresh_steps);
    let mut w = World::new(r.level, 1, sim::Params::default());
    let fresh = world::pulse_run(&mut w, r.dt_yr, p.warmup_steps, p.fresh_steps);
    step_stats(&defs, "step.fresh", &fresh.step_ms, &mut perf);
    for (name, v) in world::PHASES.iter().zip(fresh.phase_ms) {
        perf.insert(format!("step.fresh.phase.{name}_ms"), perf_entry(&defs, v, Kind::Record));
    }

    // The aged world: the frame bench's file.
    let path = repo_out(&format!("out/bench/world-L{}-S1-{}.psnap", r.level, p.world_myr));
    eprintln!("aged world: {}", path.display());
    let mut w = World::load(&path).unwrap_or_else(|e| panic!("load {} (run `baseline stats` first): {e}", path.display()));
    let aged = world::pulse_run(&mut w, r.dt_yr, p.warmup_steps, p.steps);
    step_stats(&defs, "step.aged", &aged.step_ms, &mut perf);
    for (name, v) in world::PHASES.iter().zip(aged.phase_ms) {
        perf.insert(format!("step.aged.phase.{name}_ms"), perf_entry(&defs, v, Kind::Record));
    }
    perf.insert("step.aged.lineages".into(), perf_entry(&defs, aged.lineages as f64, Kind::Record));

    // Spectra: each change channel and the step time.
    let n = p.steps;
    let periods = pulse::loop_periods(sim::schedule::config(), Some(sim::signals::config().step_every), 60);
    let mut channels: Vec<(String, Vec<f64>)> = pulse::CHANNELS
        .iter()
        .enumerate()
        .map(|(c, name)| (name.to_string(), aged.changes.iter().map(|x| x[c]).collect()))
        .collect();
    channels.push(("step_ms".into(), aged.step_ms.clone()));
    for (name, x) in &channels {
        let power = pulse::power_spectrum(x);
        perf.insert(format!("pulse.{name}.mean"), perf_entry(&defs, fixture::mean(x), Kind::Record));
        perf.insert(format!("pulse.{name}.p99"), perf_entry(&defs, pulse::percentile(x, 0.99), Kind::Record));
        for &period in &periods {
            perf.insert(
                format!("pulse.{name}.peak_p{period}"),
                perf_entry(&defs, pulse::peak_ratio(&power, n, period), Kind::Record),
            );
        }
        let t = pulse::top_periods(&power, n, p.top);
        let mut row = toml::Table::new();
        row.insert("period_steps".into(), value(&t.iter().map(|x| x.0).collect::<Vec<_>>()));
        row.insert("ratio".into(), value(&t.iter().map(|x| x.1).collect::<Vec<_>>()));
        top.insert(name.clone(), toml::Value::Table(row));
    }
    // The cheap/dear alternation: mean step time by step index modulo
    // each loop period.
    for &period in &periods {
        cadence.insert(format!("step_ms_mod_{period}"), value(&by_phase(&aged.step_ms, period)));
    }

    let mut meta = toml::Table::new();
    meta.insert("generated_by".into(), value(&"cargo run --release -p sim --example baseline -- perf"));
    meta.insert("commit".into(), value(&commit()));
    meta.insert("build".into(), value(&build));
    meta.insert("world".into(), value(&format!("level {}, seed 1, {} Myr (out/bench)", r.level, p.world_myr)));
    meta.insert("warmup_steps".into(), value(&p.warmup_steps));
    meta.insert("steps".into(), value(&p.steps));
    meta.insert("fresh_steps".into(), value(&p.fresh_steps));
    meta.insert("dt_yr".into(), value(&r.dt_yr));
    table.insert("meta".into(), toml::Value::Table(meta));
    table.insert("perf".into(), value(&perf));
    table.insert("pulse_top".into(), toml::Value::Table(top));
    table.insert("cadence".into(), toml::Value::Table(cadence));
    write_perf(&table);

    // The series itself, for the 0.2 pulse test to compare against.
    let csv = fixtures().join("baseline-0.1-pulse.csv");
    let mut text = format!("step,step_ms,{}\n", pulse::CHANNELS.join(","));
    for (k, (c, ms)) in aged.changes.iter().zip(&aged.step_ms).enumerate() {
        let vals: Vec<String> = c.iter().map(|v| format!("{v:.6e}")).collect();
        text.push_str(&format!("{k},{ms:.3},{}\n", vals.join(",")));
    }
    std::fs::write(&csv, text).unwrap_or_else(|e| panic!("write {}: {e}", csv.display()));
    println!("wrote {}", csv.display());
    for (k, e) in &perf {
        if (k.starts_with("step.") && !k.contains(".phase.")) || (k.contains("peak_p") && e.value > 4.0) {
            println!("{k:<40} {:>10.3}", e.value);
        }
    }
}

fn frame(label: &str, jsonl: PathBuf) {
    let defs = defs();
    let text = std::fs::read_to_string(&jsonl).unwrap_or_else(|e| panic!("read {}: {e}", jsonl.display()));
    // The last run with this label wins, view by view.
    let mut views: BTreeMap<String, BTreeMap<String, Entry>> = BTreeMap::new();
    let mut meta = toml::Table::new();
    for line in text.lines() {
        let Ok(j) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        if j["bench"].as_str() != Some(label) || j.get("sweep").is_some() {
            continue;
        }
        let view = j["view"].as_str().unwrap_or("?");
        let window = j["window"].as_str().unwrap_or("?");
        let key = format!("{view}@{window}");
        let mut e = BTreeMap::new();
        for (name, field, kind) in [
            ("mean_ms", "frame_ms_mean", Kind::Max),
            ("p50_ms", "frame_ms_p50", Kind::Record),
            ("p99_ms", "frame_ms_p99", Kind::Max),
        ] {
            if let Some(v) = j[field].as_f64() {
                e.insert(name.to_string(), perf_entry(&defs, v, kind));
            }
        }
        if let Some(passes) = j["passes_ms"].as_object() {
            for (pass, v) in passes {
                let main = pass.contains("main_opaque") || pass.contains("main_transparent");
                if let (true, Some(v)) = (pass.ends_with("elapsed_gpu") && main, v.as_f64()) {
                    e.insert(format!("gpu.{}", pass.replace('/', ".")), perf_entry(&defs, v, Kind::Record));
                }
            }
        }
        if let Some(t) = j["tris"]["total"].as_f64() {
            e.insert("ktris".into(), perf_entry(&defs, t / 1000.0, Kind::Record));
        }
        views.insert(key, e);
        for f in ["adapter", "profile", "run"] {
            if let Some(v) = j[f].as_str() {
                meta.insert(f.into(), value(&v));
            }
        }
    }
    assert!(!views.is_empty(), "no lines labelled {label} in {}", jsonl.display());
    meta.insert("label".into(), value(&label));
    let mut table = read_perf();
    table.insert("frame_meta".into(), toml::Value::Table(meta));
    table.insert("frame".into(), value(&views));
    write_perf(&table);
    for (k, e) in &views {
        println!("{k:<40} mean {:>7.2}  p99 {:>7.2}", e["mean_ms"].value, e.get("p99_ms").map_or(0.0, |x| x.value));
    }
}
