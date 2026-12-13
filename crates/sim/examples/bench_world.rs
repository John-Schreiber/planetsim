//! The fixed world the frame bench loads (docs/bench-frame.md): a world
//! stepped to a given age and saved, so two viewer builds are compared on
//! the same planet.
//!
//!   cargo ex bench_world -- [level] [seed] [myr] [out.psnap]
//!
//! Defaults: the knob `numerics.leaf_level` (7), seed 1, 400 Myr (life on
//! land by then), and
//! `out/bench/world-L{level}-S{seed}-{myr}.psnap`. Rebuild the file after
//! any sim change.

use sim::{Params, World};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let level: u32 = args.first().and_then(|s| s.parse().ok()).unwrap_or(Params::default().leaf_level);
    let seed: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let myr: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(400.0);
    let out = args.get(3).cloned().unwrap_or_else(|| format!("out/bench/world-L{level}-S{seed}-{myr}.psnap"));
    let dt = sim::world::Params::default().step_yr;
    let steps = (myr * 1.0e6 / dt).round() as usize;
    let mut w = World::new(level, seed, Params::default());
    let t0 = std::time::Instant::now();
    for k in 0..steps {
        w.step(dt);
        if (k + 1) % 500 == 0 {
            eprintln!("  {} Myr, {:.0} s", (k + 1) as f64 * dt / 1.0e6, t0.elapsed().as_secs_f64());
        }
    }
    if let Some(dir) = std::path::Path::new(&out).parent() {
        std::fs::create_dir_all(dir).expect("create output folder");
    }
    w.save(&out).unwrap_or_else(|e| panic!("save {out}: {e}"));
    println!("{out}");
}
