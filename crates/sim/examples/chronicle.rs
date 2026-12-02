//! Run a world and export its natural history as JSON for an offline
//! chronicle (see `scripts/chronicle.py`).
//!
//!   cargo run --release -p sim --example chronicle -- [level] [seed] [myr] [key=value ...]
//!
//! Writes `out/chronicle-<seed>-<myr>.json`.

use sim::{Params, World};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let myr: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(300.0);
    let mut params = Params::default();
    for kv in args.iter().skip(4) {
        let (k, v) = kv.split_once('=').expect("key=value");
        params.set_knob(k, v.parse().expect("number")).unwrap_or_else(|e| panic!("{k}: {e:?}"));
    }
    let mut world = World::new(level, seed, params);
    let steps = (myr * 10.0).round() as usize;
    for i in 0..steps {
        world.step(1e5);
        if (i + 1) % 500 == 0 {
            eprintln!("{:.0} Myr", world.time_yr / 1e6);
        }
    }
    std::fs::create_dir_all("out").expect("out/");
    let path = format!("out/chronicle-{seed}-{myr:.0}.json");
    std::fs::write(&path, sim::chronicle::export(&world, 12)).expect("write");
    println!("{path}");
}
