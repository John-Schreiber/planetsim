//! Measurements for the plates' own crust grid (0d step D1,
//! `docs/port-plan-0d0e.md` §3.1).
//!
//!     cargo ex crust_grid -- drift [level] [myr] [seeds=1,2,3] [key=value ...]
//!         Per seed, a few world statistics after `myr`: land share, sea
//!         level, land elevation (mean, 90th percentile), continental share,
//!         shelf area, and `World::digest`. Run twice with different knobs
//!         (e.g. interior.continental_share_mix=0) to state a drift.
//!     cargo ex crust_grid -- relief [level] [myr] [rounds] [seed] [key=value ...]
//!         A hand-refined world (`level` floor and crust grid, `rounds`
//!         levels finer over a cap): every 5 Myr, the sub-grid relief of the
//!         refined leaves (RMS of elevation less its grid reconstruction),
//!         land and sea, by plate speed.

use sim::{Params, World};

fn knobs(params: &mut Params, args: &[String]) {
    for kv in args {
        let (k, v) = kv.split_once('=').expect("key=value");
        params.set_knob_text(k, v).unwrap_or_else(|e| panic!("{e}"));
    }
}

fn drift(args: &[String]) {
    let level: u32 = args.first().and_then(|s| s.parse().ok()).unwrap_or(7);
    let myr: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(20.0);
    let seeds: Vec<u32> = args
        .get(2)
        .and_then(|s| s.strip_prefix("seeds="))
        .map(|s| s.split(',').filter_map(|x| x.parse().ok()).collect())
        .unwrap_or(vec![1, 2, 3]);
    let mut params = Params::default();
    knobs(&mut params, args.get(3..).unwrap_or(&[]));
    println!("level {level}, {myr} Myr");
    println!("seed   land%   sea m   land mean m   land p90 m   cont%   shelf%   digest");
    for seed in seeds {
        let mut w = World::new(level, seed, params.clone());
        let dt = w.params.step_yr;
        for _ in 0..(myr * 1e6 / dt).round() as usize {
            w.step(dt);
        }
        let sea = w.params.sea_level_m;
        let total: f64 = w.area_m2.iter().sum();
        let mut land: Vec<(f64, f64)> =
            (0..w.space.len()).filter(|&i| w.elevation()[i] > sea).map(|i| (w.elevation()[i] - sea, w.area_m2[i])).collect();
        land.sort_by(|a, b| a.0.total_cmp(&b.0));
        let la: f64 = land.iter().map(|x| x.1).sum();
        let mean = land.iter().map(|x| x.0 * x.1).sum::<f64>() / la.max(1.0);
        let mut acc = 0.0;
        let p90 = land.iter().find(|x| {
            acc += x.1;
            acc >= 0.9 * la
        });
        let shelf: f64 = (0..w.space.len())
            .filter(|&i| (-200.0..=0.0).contains(&(w.elevation()[i] - sea)))
            .map(|i| w.area_m2[i])
            .sum();
        println!(
            "{seed:>4} {:>7.2} {:>7.0} {:>13.0} {:>12.0} {:>7.2} {:>8.2}   {:016x}",
            100.0 * la / total,
            sea,
            mean,
            p90.map_or(0.0, |x| x.0),
            100.0 * w.crust.continental_fraction(&w.space),
            100.0 * shelf / total,
            w.digest()
        );
    }
}

fn relief(args: &[String]) {
    let level: u8 = args.first().and_then(|s| s.parse().ok()).unwrap_or(6);
    let myr: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(30.0);
    let rounds: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(2);
    let seed: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut params = Params::default();
    knobs(&mut params, args.get(4..).unwrap_or(&[]));
    let space = sim::grid::refined_around(level, seed as u64, [0.3, -0.5, 0.6], 0.6, rounds);
    println!(
        "level {level} + {rounds} over a cap, {} leaves, seed {seed}, detail_memory_km {}",
        space.len(),
        params.tectonics.detail_memory_km
    );
    let fields = World::noise_fields(&space, seed, &params);
    let mut w = World::assemble(space, fields, seed, params);
    let bins = [0.0, 2.0, 4.0, 6.0, 10.0, f64::INFINITY];
    println!("Myr    RMS sub-grid relief (m) of refined leaves by plate speed (cm/yr), land | sea; [leaves]");
    let header: Vec<String> = bins.windows(2).map(|b| format!("{:>4}-{:<4}", b[0], if b[1].is_finite() { b[1].to_string() } else { "".into() })).collect();
    println!("        {}", header.join("        "));
    let dt = w.params.step_yr;
    let every = (5e6 / dt).round() as usize;
    let steps = (myr * 1e6 / dt).round() as usize;
    for s in 0..=steps {
        if s % every == 0 {
            let tr = w.crust_grid.transfer(&w.space);
            let elev = w.elevation().to_vec();
            let anomaly = tr.anomaly(&elev, &tr.restrict(&elev));
            let (sea, r) = (w.params.sea_level_m, w.params.radius_m);
            let mut sums = vec![[(0.0, 0usize); 2]; bins.len() - 1];
            for i in 0..w.space.len() {
                if w.space.key(i).level() <= level {
                    continue;
                }
                let k = w.crust.plate[i] as usize;
                let v = sim::geom::length(w.plates.plates[k].velocity(w.space.sample_pos(i), r)) * 100.0;
                let b = bins.windows(2).position(|b| v >= b[0] && v < b[1]).unwrap_or(0);
                let side = if elev[i] > sea { 0 } else { 1 };
                sums[b][side].0 += anomaly[i] * anomaly[i];
                sums[b][side].1 += 1;
            }
            let cells: Vec<String> = sums
                .iter()
                .map(|b| {
                    let rms = |(s, n): (f64, usize)| if n > 0 { format!("{:>4.0}", (s / n as f64).sqrt()) } else { "   -".into() };
                    format!("{}|{} [{:>5}]", rms(b[0]), rms(b[1]), b[0].1 + b[1].1)
                })
                .collect();
            println!("{:>5.0}  {}", w.time_yr / 1e6, cells.join(" "));
        }
        if s < steps {
            w.step(dt);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("drift") => drift(&args[1..]),
        Some("relief") => relief(&args[1..]),
        _ => eprintln!("usage: crust_grid drift [level] [myr] [seeds=1,2,3] [key=value ...] | relief [level] [myr] [rounds] [seed] [key=value ...]"),
    }
}
