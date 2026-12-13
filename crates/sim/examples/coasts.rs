//! Coast types on a generated planet: how much shoreline each covers, and
//! the mean inputs behind them.
//!
//!   cargo run --release -p sim --example coasts -- [level] [seed] [myr]

use sim::coast::{CoastType, TYPES};
use sim::{Params, World};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(6);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let myr: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(20.0);
    let mut world = World::new(level, seed, Params::default());
    for _ in 0..(myr * 10.0) as usize {
        world.step(1e5);
    }
    let c = &world.coast;
    let shore: Vec<usize> = (0..world.space.len()).filter(|&i| c.kind[i] != 0).collect();
    println!("{} shore cells at {:.0} Myr (level {level}, seed {seed})", shore.len(), world.time_yr / 1e6);
    println!("{:<16} {:>6} {:>7}  {:>5} {:>8} {:>8} {:>6}", "type", "cells", "share", "wave", "sediment", "shelf km", "tide m");
    for t in TYPES {
        let cells: Vec<usize> = shore.iter().copied().filter(|&i| c.kind[i] == t as u8).collect();
        let mean = |f: &[f32]| cells.iter().map(|&i| f[i] as f64).sum::<f64>() / cells.len().max(1) as f64;
        println!(
            "{:<16} {:>6} {:>6.1}%  {:>5.2} {:>8.2} {:>8.0} {:>6.1}",
            t.name(),
            cells.len(),
            100.0 * cells.len() as f64 / shore.len().max(1) as f64,
            mean(&c.wave),
            mean(&c.sediment),
            mean(&c.shelf_km),
            mean(&c.tide_m)
        );
    }
    let _ = CoastType::None;
}
