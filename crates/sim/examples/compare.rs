//! Is a dull planet the seed's fault or the simulation's? Run several seeds
//! and starting worlds and compare land hypsometry at start and end with
//! Earth's.
//!
//!   cargo run --release -p sim --example compare -- [level] [myr]

use sim::{Params, World};

/// Land elevation percentiles and the share of land above 2 km.
fn hypsometry(w: &World) -> (f64, f64, f64, f64, f64) {
    let sea = w.params.sea_level_m;
    let mut land: Vec<(f64, f64)> =
        (0..w.space.len()).filter(|&i| w.elevation()[i] > sea).map(|i| (w.elevation()[i] - sea, w.area_m2[i])).collect();
    land.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = land.iter().map(|x| x.1).sum();
    let pct = |q: f64| {
        let mut acc = 0.0;
        for &(h, a) in &land {
            acc += a;
            if acc >= q * total {
                return h;
            }
        }
        land.last().map(|x| x.0).unwrap_or(0.0)
    };
    let high = land.iter().filter(|x| x.0 > 2000.0).map(|x| x.1).sum::<f64>() / total.max(1.0);
    let all: f64 = w.area_m2.iter().sum();
    (total / all, pct(0.5), pct(0.9), pct(0.99), high)
}

fn row(label: &str, w: &World) {
    let (land, p50, p90, p99, high) = hypsometry(w);
    println!(
        "{label:<34} {:>5.1}% {:>6.0} {:>6.0} {:>6.0} {:>6.1}%",
        100.0 * land,
        p50,
        p90,
        p99,
        100.0 * high
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(6);
    let myr: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(150.0);
    let dt = sim::world::Params::default().step_yr;

    let mut cases: Vec<(String, u32, Params)> = Vec::new();
    for seed in [1, 2, 3] {
        cases.push((format!("seed {seed}"), seed, Params::default()));
    }
    let mut flat = Params::default();
    flat.set_knob("generation.land_relief", 100.0).unwrap();
    flat.set_knob("generation.belt_uplift", 0.0).unwrap();
    cases.push(("flat start (seed 1)".into(), 1, flat));
    let mut pangaea = Params::default();
    pangaea.set_knob("generation.macro_weight", 4.0).unwrap();
    cases.push(("supercontinent start (seed 1)".into(), 1, pangaea));
    let mut no_plates = Params::default();
    no_plates.set_knob("interior.plate_count", 0.0).unwrap();
    cases.push(("no tectonics (seed 1)".into(), 1, no_plates));

    println!("level {level}, {myr} Myr");
    println!("{:<34} {:>6} {:>6} {:>6} {:>6} {:>7}", "case", "land", "p50 m", "p90 m", "p99 m", ">2 km");
    println!("{:<34} {:>5.1}% {:>6} {:>6} {:>6} {:>6.1}%", "Earth (approx.)", 29.0, 440, 1900, 4500, 11.0);
    for (label, seed, params) in cases {
        let mut w = World::new(level, seed, params);
        row(&format!("{label}  @0"), &w);
        for _ in 0..(myr * 1e6 / dt) as usize {
            w.step(dt);
        }
        row(&format!("{label}  @{myr:.0}"), &w);
    }
}
