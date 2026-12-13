//! Resolution test and drift measurements for D2 (mesh-independent processes,
//! `docs/port-plan-0d0e.md` §3.2 & §5 D2).
//!
//!   cargo run --release -p sim --example mesh_indep -- resolution [seed] [myr]
//!       Runs the same `myr` (default 50) from `seed` (default 1) on uniform
//!       levels 6, 7, 8 and one hand-refined adaptive tree (level 7 floor,
//!       +2 rounds over a 0.35 rad cap, ~145k leaves). Reports sediment to
//!       deep ocean (checking ±20% against level 7), land share, land mean
//!       elevation, and total river length.

use sim::{Params, World};

struct Stats {
    label: String,
    leaves: usize,
    sed_km3: f64,
    land_pct: f64,
    land_mean_m: f64,
    river_km: f64,
    digest: u64,
}

fn measure(label: &str, mut w: World, myr: f64) -> Stats {
    let dt = w.params.step_yr;
    let steps = (myr * 1e6 / dt).round() as usize;
    for _ in 0..steps {
        w.step(dt);
    }
    let sea = w.params.sea_level_m;
    let total_a: f64 = w.area_m2.iter().sum();
    let elev = w.elevation();
    let (mut la, mut lh) = (0.0, 0.0);
    for (i, &h) in elev.iter().enumerate() {
        if h > sea {
            la += w.area_m2[i];
            lh += (h - sea) * w.area_m2[i];
        }
    }
    // Total length of significant rivers (discharge >= 1e9 m³/yr ≈ 32 m³/s) on land.
    let mut river_m = 0.0;
    for (i, &h) in elev.iter().enumerate() {
        let r = w.flow.receiver[i] as usize;
        if h > sea && r != i && w.flow.discharge[i] >= 1.0e9 {
            river_m += w.flow.receiver_dist_m[i];
        }
    }
    Stats {
        label: label.to_string(),
        leaves: w.space.len(),
        sed_km3: w.sediment_to_deep_ocean_m3 / 1e9,
        land_pct: 100.0 * la / total_a,
        land_mean_m: lh / la.max(1.0),
        river_km: river_m / 1000.0,
        digest: w.digest(),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("resolution");
    match mode {
        "resolution" => {
            let seed: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
            let myr: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(50.0);
            let mut params = Params::default();
            for kv in args.iter().skip(3) {
                let (k, v) = kv.split_once('=').expect("key=value");
                params.set_knob_text(k, v).unwrap_or_else(|e| panic!("{e}"));
            }
            println!("Resolution test: seed {seed}, {myr} Myr (crust_level={})", params.tectonics.crust_level);
            println!(
                "{:<16} {:>8} {:>12} {:>8} {:>8} {:>11} {:>11}   digest",
                "mesh", "leaves", "sed_sea km3", "vs L7%", "land%", "land_mean m", "rivers km"
            );
            let mut results = Vec::new();
            for lvl in [6u32, 7, 8] {
                let w = World::new(lvl, seed, params.clone());
                results.push(measure(&format!("uniform L{lvl}"), w, myr));
            }
            let space = sim::grid::refined_around(7, seed as u64, [0.3, -0.5, 0.6], 0.35, 2);
            let fields = World::noise_fields(&space, seed, &params);
            let w = World::assemble(space, fields, seed, params);
            results.push(measure("adaptive L7+2", w, myr));

            let ref_sed = results[1].sed_km3;
            for r in &results {
                let pct = 100.0 * (r.sed_km3 - ref_sed) / ref_sed.max(1e-9);
                println!(
                    "{:<16} {:>8} {:>12.0} {:>+7.1}% {:>7.2}% {:>11.1} {:>11.0}   {:016x}",
                    r.label, r.leaves, r.sed_km3, pct, r.land_pct, r.land_mean_m, r.river_km, r.digest
                );
            }
        }
        _ => eprintln!("usage: mesh_indep resolution [seed] [myr]"),
    }
}
