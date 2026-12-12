//! Pick the space level for this machine, then check that landscapes look
//! alike across resolutions.
//!
//!   cargo run --release -p sim --example bench -- [budget_ms] [max_level] [compare_myr]

use sim::{Params, World};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let budget: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(50.0);
    let max_level: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(9);
    let compare_myr: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(10.0);
    let params = Params::default();
    let dt = sim::world::Params::default().step_yr;

    let (pick, table) = sim::bench::choose_level(budget, max_level, &params, dt);
    println!("budget {budget} ms per 100-kyr step");
    println!("level      cells   spacing   ms/step");
    for r in &table {
        println!(
            "{:>5} {:>10} {:>7.0} km {:>8.1}{}{}",
            r.level,
            r.cells,
            r.spacing_km,
            r.ms_per_step,
            if r.measured { "" } else { " (predicted)" },
            if r.level == pick { "  <- chosen" } else { "" }
        );
    }

    if compare_myr > 0.0 {
        println!("\nresolution consistency after {compare_myr} Myr (same seed and knobs):");
        println!("level   land%   mean land m   max m   land P m/yr   T C");
        for level in [5, 6, 7] {
            let mut w = World::new(level, 1, params.clone());
            for _ in 0..(compare_myr * 1e6 / dt) as usize {
                w.step(dt);
            }
            let s = w.stats();
            println!(
                "{level:>5} {:>7.1} {:>13.0} {:>7.0} {:>13.2} {:>5.1}",
                100.0 * s.land_fraction,
                s.mean_land_elevation_m,
                s.max_elevation_m,
                s.mean_land_precip_m_yr,
                s.global_mean_temp_c
            );
        }
    }
}
