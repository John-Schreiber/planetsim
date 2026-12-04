//! Time a forecast ensemble and show how far its branches spread.
//!
//!   cargo run --release -p sim --example forecast -- [level] [seed] [key=value ...]

use sim::forecast::{ForecastParams, SERIES, run};
use sim::{Params, World};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(6);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut params = Params::default();
    for kv in args.iter().skip(3) {
        let (k, v) = kv.split_once('=').expect("key=value");
        params.set_knob(k, v.parse().expect("number")).unwrap_or_else(|e| panic!("{k}: {e:?}"));
    }
    let mut world = World::new(level, seed, params);
    for _ in 0..50 {
        world.step(1e5);
    }
    for (label, fp) in [("ensemble", ForecastParams::default())] {
        let t = std::time::Instant::now();
        let f = run(&world, &fp, 7);
        println!("{label}: {} branches x {} Myr in {:.2} s", fp.branches, fp.horizon_myr, t.elapsed().as_secs_f64());
        for s in SERIES.iter().take(4) {
            let b = f.bands(s.get);
            let (_, q) = b.last().expect("samples");
            println!("  {:<10} median {:>9.3}  range {:>9.3} … {:>9.3} {}", s.name, q[2], q[0], q[4], s.units);
        }
        for o in f.milestone_odds() {
            let m = &sim::milestones::milestones()[o.milestone as usize];
            println!("  {:>3.0}% of futures, in ~{:.1} Myr: {}", 100.0 * o.share, o.median_wait_myr, m.title);
        }
    }
}
