//! Time a forecast ensemble, by step phase, and show how far its branches
//! spread.
//!
//!   cargo run --release -p sim-lore --example forecast -- [level] [seed] [key=value ...]
//!
//! Keys for the run itself: `threads=N` (default: all; the app gives
//! forecasts a quarter of the cores), `runs=N` (time N ensembles), `warm=N`
//! (steps before the forecast, default 50), `start=<biosphere>`, `fseed=N`
//! (the forecast's own seed), and the forecast's own settings as
//! `forecast.<field>=value` (see `ForecastParams::set`). Any other key is a
//! world knob. `csv=1` prints every sample's bands as CSV (for drift checks).

use std::time::{Duration, Instant};

use sim::{Params, World};
use sim_lore::forecast::{ForecastParams, SERIES, run};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(6);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut params = Params::default();
    let mut fp = ForecastParams::default();
    let (mut threads, mut runs, mut warm, mut fseed, mut csv) = (0usize, 1usize, 50usize, 7u64, false);
    for kv in args.iter().skip(3) {
        let (k, v) = kv.split_once('=').expect("key=value");
        match k {
            "threads" => threads = v.parse().expect("threads"),
            "runs" => runs = v.parse().expect("runs"),
            "warm" => warm = v.parse().expect("warm"),
            "fseed" => fseed = v.parse().expect("fseed"),
            "csv" => csv = v == "1",
            "start" => params.evolution.biosphere = v.into(),
            _ if k.starts_with("forecast.") => fp.set(&k["forecast.".len()..], v).unwrap_or_else(|e| panic!("{e}")),
            _ => params.set_knob_text(k, v).unwrap_or_else(|e| panic!("{e}")),
        }
    }
    let mut world = World::new(level, seed, params);
    for _ in 0..warm {
        world.step(1e5);
    }
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().expect("pool");
    println!(
        "level {level} seed {seed}, {} cells, {} lineages, {} threads; {fp:?}",
        world.space.len(),
        world.life.lineages.len(),
        pool.current_num_threads()
    );
    let mut secs = Vec::new();
    let mut last = None;
    for _ in 0..runs {
        let t = Instant::now();
        let f = pool.install(|| run(&world, &fp, fseed));
        secs.push(t.elapsed().as_secs_f64());
        last = Some(f);
    }
    let f = last.expect("one run");
    let best = secs.iter().cloned().fold(f64::INFINITY, f64::min);
    println!(
        "ensemble: {} branches x {} Myr: best {best:.2} s, runs {:?}",
        fp.branches,
        fp.horizon_myr,
        secs.iter().map(|s| (s * 100.0).round() / 100.0).collect::<Vec<_>>()
    );
    // Phase wall time per branch step (each branch is one thread's worth of
    // work only when branches >= threads; otherwise phases run in parallel
    // inside the branch).
    let steps = (fp.horizon_myr * 1e6 / fp.dt_yr).round() * f.timings.len() as f64;
    let sum = |g: fn(&sim::world::Timings) -> Duration| f.timings.iter().map(g).sum::<Duration>().as_secs_f64() * 1e3 / steps;
    println!(
        "  per branch step, ms: crust {:.2}  surface {:.2}  isostasy {:.2}  tectonics {:.2}  climate {:.2}  life {:.2}  routing {:.2}",
        sum(|t| t.crust),
        sum(|t| t.surface),
        sum(|t| t.isostasy),
        sum(|t| t.tectonics),
        sum(|t| t.climate),
        sum(|t| t.life),
        sum(|t| t.routing)
    );
    println!(
        "  climate parts, ms: carbon+sea {:.2}  basins {:.2}  grid {:.2}  water {:.2}  fertility {:.2}",
        sum(|t| t.climate_parts.carbon),
        sum(|t| t.climate_parts.basin),
        sum(|t| t.climate_parts.grid),
        sum(|t| t.climate_parts.water),
        sum(|t| t.climate_parts.fertility)
    );
    for s in SERIES.iter() {
        let b = f.bands(s.get);
        let (_, q) = b.last().expect("samples");
        println!(
            "  {:<10} median {:>10.4}  iqr {:>10.4} … {:>10.4}  range {:>10.4} … {:>10.4} {}",
            s.name, q[2], q[1], q[3], q[0], q[4], s.units
        );
    }
    for o in f.milestone_odds() {
        let m = &sim::milestones::milestones()[o.milestone as usize];
        println!("  {:>3.0}% of futures, in ~{:.1} Myr: {}", 100.0 * o.share, o.median_wait_myr, m.title);
    }
    if csv {
        println!("csv,series,t_myr,min,q25,median,q75,max");
        for s in SERIES.iter() {
            for (t, q) in f.bands(s.get) {
                println!("csv,{},{:.3},{},{},{},{},{}", s.name, t - f.start_myr, q[0], q[1], q[2], q[3], q[4]);
            }
        }
    }
}
