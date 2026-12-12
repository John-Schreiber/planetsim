//! Export a generated planet as a scenario, or load one and report it.
//!
//!   cargo run --release -p sim --example scenario -- export <dir> [level] [seed] [myr]
//!   cargo run --release -p sim --example scenario -- load <dir> [myr]
//!   cargo ex scenario -- check <dir>...
//!   cargo ex scenario -- list <dir>...
//!
//! `export` runs a fresh planet for `myr` and writes it out. `load` builds the
//! scenario (settling it if the manifest asks), prints how far settling
//! moved it, then optionally runs it on for `myr` and prints the stats.
//! `check` reads each scenario as the app would (manifest, knobs, rasters on
//! the space, plates) without building or settling the world, and exits 1 if
//! any fails: the test `scripts/scenarios.ps1` uses to rebuild stale ones.
//! `list` prints each scenario's name, key facts and description, as the
//! app's scenario menu shows them (`Scenario::summary`;
//! `scripts/scenarios.ps1 -List`).

use sim::scenario::{self, Scenario};
use sim::{Params, World};

const DT: f64 = 1e5;

fn stats(w: &World) {
    let s = w.stats();
    println!(
        "  t {:.2} Myr  land {:.3}  sea {:.1} m  T {:.2} °C  max {:.0} m  CO2 {:.0} ppm  O2 {:.3} bar  plates {}  erosion {:.4e} (x{:.2} Earth)  outgassing x{:.2}",
        w.time_yr / 1e6,
        s.land_fraction,
        s.sea_level_m,
        s.global_mean_temp_c,
        s.max_elevation_m,
        w.params.climate.co2_ppm(),
        w.params.climate.o2_bar.get(),
        w.plates.active_plates(),
        w.geochem.exposure_now * w.params.geochem.erosion_reference,
        w.geochem.exposure_now,
        w.geochem.outgassing_now
    );
}

fn run(w: &mut World, myr: f64) {
    for _ in 0..(myr * 1e6 / DT).round() as usize {
        w.step(DT);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str);
    let num = |i: usize, d: f64| arg(i).map_or(d, |s| s.parse().expect("number"));
    match (arg(0), arg(1)) {
        (Some("export"), Some(dir)) => {
            let (level, seed, myr) = (num(2, 6.0) as u32, num(3, 1.0) as u32, num(4, 0.0));
            let mut w = World::new(level, seed, Params::default());
            run(&mut w, myr);
            stats(&w);
            let m = scenario::export(&w, dir, &format!("seed {seed}"), "", scenario::default_width(level)).unwrap();
            println!("wrote {dir} ({} knobs differ from defaults)", m.knobs.len());
        }
        (Some("load"), Some(dir)) => {
            let s = Scenario::read(dir).unwrap_or_else(|e| panic!("{e}"));
            println!("{} (level {}, seed {})", s.manifest.name, s.manifest.level, s.manifest.seed);
            let (mut w, report) = s.build().unwrap_or_else(|e| panic!("{e}"));
            if let Some(r) = report {
                println!("{r}");
            }
            stats(&w);
            let myr = num(2, 0.0);
            if myr > 0.0 {
                run(&mut w, myr);
                stats(&w);
            }
        }
        (Some("list"), Some(_)) => {
            for dir in &args[1..] {
                match Scenario::read(dir) {
                    Ok(s) => {
                        let m = s.summary();
                        let when = match m.time_myr {
                            Some(t) => format!("saved at {t:.1} Myr"),
                            None if m.generated => "generated".into(),
                            None => format!("starts {:.0} Ma", m.epoch_ma),
                        };
                        println!("{dir}\n  {}  ({when}, seed {}, level {}, life {})\n  {}\n", m.name, m.seed, m.level, m.life, m.description);
                    }
                    Err(e) => println!("{dir}\n  can't be read: {e}\n"),
                }
            }
        }
        (Some("check"), Some(_)) => {
            let mut bad = 0;
            for dir in &args[1..] {
                let result = Scenario::read(dir).and_then(|s| {
                    let params = s.params()?;
                    let space = sim::grid::uniform(s.manifest.level as u8, s.manifest.seed as u64);
                    s.fields(&space, &params).map(|_| s.manifest.name.clone())
                });
                match result {
                    Ok(name) => println!("ok      {dir} ({name})"),
                    Err(e) => {
                        println!("invalid {dir}: {e}");
                        bad += 1;
                    }
                }
            }
            std::process::exit(if bad > 0 { 1 } else { 0 });
        }
        _ => {
            eprintln!("usage: scenario export <dir> [level] [seed] [myr] | scenario load <dir> [myr] | scenario check <dir>... | scenario list <dir>...");
            std::process::exit(2);
        }
    }
}
