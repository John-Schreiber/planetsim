//! Plates alone over a long run: ocean-floor ages, the crust balance and
//! the particle bookkeeping (port plan §4.6, checkpoint C2's 1 Gyr run).
//!
//!   cargo ex ocean_age -- [level] [myr] [seed ...] [knob=value ...]
//!
//! e.g. `-- 7 1000 1 2 3`. Plates don't read the surface (DESIGN
//! "continents stay predictable"), so this steps only the tectonics on a
//! fresh world's crust, with the world's tick and plate clock, and prints
//! every 50 Myr. Seeds run in parallel.

use std::time::Instant;

use sim::tectonics::Tectonics;
use sim::{Params, World};

fn quantile(v: &[(f64, f64)], q: f64) -> f64 {
    let total: f64 = v.iter().map(|p| p.1).sum();
    let mut acc = 0.0;
    for &(x, a) in v {
        acc += a;
        if acc >= q * total {
            return x;
        }
    }
    v.last().map_or(0.0, |p| p.0)
}

fn line(t: &Tectonics, space: &sim_space::Space, myr: f64, seed: u32, ms: f64) -> String {
    let mut ocean: Vec<(f64, f64)> =
        (0..space.len()).filter(|&i| !t.continental[i]).map(|i| (t.age_myr[i], space.area(i))).collect();
    ocean.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = space.areas().iter().sum();
    let cont: f64 = (0..space.len()).filter(|&i| t.continental[i]).map(|i| space.area(i)).sum::<f64>() / total;
    let mean = ocean.iter().map(|p| p.0 * p.1).sum::<f64>() / ocean.iter().map(|p| p.1).sum::<f64>().max(1e-30);
    let subducting =
        (0..t.particles.len()).filter(|&k| matches!(t.particles.state(k), sim_space::particles::State::Subducting { .. })).count();
    let (shown, hidden) = t.area_split(space);
    let cont_leaves: Vec<usize> = (0..space.len()).filter(|&i| t.continental[i]).collect();
    let cont_th = cont_leaves.iter().map(|&i| t.tectonic_m[i]).sum::<f64>() / cont_leaves.len().max(1) as f64 / 1000.0;
    format!(
        "seed {seed} t {myr:>5.0} | plates {:>2} rifts {:>2} starts {:>2} | cont {:.3} ({:.1} km) | ocean age mean {:>5.1} p50 {:>5.1} p90 {:>5.1} p99 {:>5.1} max {:>6.1} | particles {:>6} (slabs {:>5}) area {:.4} (shown {:.4} hidden {:.4}) | inserted {:>7} merged {:>7} folded {:>5} holes {:>5} | lost coll {} gap {} eros {} gained arc {} | {:.1} ms/tick",
        t.active_plates(),
        t.rifts,
        t.subduction_starts,
        cont,
        cont_th,
        mean,
        quantile(&ocean, 0.5),
        quantile(&ocean, 0.9),
        quantile(&ocean, 0.99),
        ocean.last().map_or(0.0, |p| p.0),
        t.particles.alive_count(),
        subducting,
        t.surface_area_ratio(),
        shown,
        hidden,
        t.inserted,
        t.merged,
        t.hidden_folded,
        t.holes_filled,
        t.crust_lost_collision,
        t.crust_lost_gap,
        t.crust_lost_erosion,
        t.crust_gained_arc,
        ms,
    )
}

fn run(level: u32, myr: f64, seed: u32, params: Params) {
    let w = World::new(level, seed, params.clone());
    let tp = &params.tectonics;
    // A uniform world: the crust grid is the leaf space, so the leaf
    // fields below are the grid's.
    let (space, mut t) = (w.crust_grid.space.clone(), w.plates.clone());
    let (mut elevation, mut load, mut uplift) = (w.elevation().to_vec(), w.surface_load().to_vec(), w.uplift().to_vec());
    let sea = w.params.sea_level_m;
    let dt = sim::world::Params::default().step_yr;
    let ticks = (myr * 1e6 / dt).round() as usize;
    let every = (50e6 / dt) as usize;
    let mut clock = 0.0;
    let start = Instant::now();
    let mut last = Instant::now();
    println!("{}", line(&t, &space, 0.0, seed, 0.0));
    for k in 1..=ticks {
        t.tick(&space, tp, sea, params.radius_m, dt, &mut elevation, &mut load, &mut uplift);
        clock += dt;
        if clock >= sim::schedule::config().spec("tectonics").map_or(10, |s| s.cadence) as f64 * dt {
            t.dynamics_pass(&space, tp, params.radius_m, std::mem::take(&mut clock), &mut elevation);
        }
        if k % every == 0 {
            let ms = last.elapsed().as_secs_f64() * 1000.0 / every as f64;
            last = Instant::now();
            println!("{}", line(&t, &space, k as f64 * dt / 1e6, seed, ms));
        }
    }
    let per = |k: usize| t.tick_seconds[k] * 1000.0 / ticks.max(1) as f64;
    eprintln!(
        "seed {seed}: {myr} Myr at level {level} in {:.0} s; ms per tick: thicken {:.2} scatter {:.2} slabs {:.2} motion {:.2} gather {:.2} (compact {:.2} bin {:.2} nodes {:.2} verdicts {:.2} apply {:.2}) uplift {:.2}; nodes gathered per tick {:.3} of {}",
        start.elapsed().as_secs_f64(),
        per(0),
        per(1),
        per(2),
        per(3),
        per(4),
        per(6),
        per(7),
        per(8),
        per(9),
        per(10),
        per(5),
        t.gathered_nodes as f64 / ticks.max(1) as f64 / space.len() as f64,
        space.len()
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let level = args.first().and_then(|s| s.parse().ok()).unwrap_or(7);
    let myr = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1000.0);
    let seeds: Vec<u32> = args.iter().skip(2).filter_map(|s| s.parse().ok()).collect();
    let seeds = if seeds.is_empty() { vec![1, 2, 3] } else { seeds };
    let mut params = Params::default();
    for kv in args.iter().skip(2).filter(|s| s.contains('=')) {
        let (k, v) = kv.split_once('=').unwrap();
        params.set_knob_text(k, v).unwrap_or_else(|e| panic!("{kv}: {e}"));
    }
    std::thread::scope(|s| {
        for &seed in &seeds {
            let params = params.clone();
            s.spawn(move || run(level, myr, seed, params));
        }
    });
}
