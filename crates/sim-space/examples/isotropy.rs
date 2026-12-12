//! The isotropy sweep as CSV (docs/sim-space.md §9):
//!
//!     cargo run --profile fast -p sim-space --example isotropy > out/isotropy.csv
//!
//! One row per trial, then the summary table on stderr.

use sim_space::isotropy::{summarise, sweep, table};

fn main() {
    let jitters = [0.0, 0.25, 0.5, 0.6, 0.75, 0.9, 1.0];
    let trials = sweep(&jitters, &[1, 2, 3, 4, 5]);
    println!("method,jitter,theta_deg,seed,error_deg,spread_deg");
    for t in &trials {
        println!("{:?},{},{},{},{:.4},{:.3}", t.method, t.jitter, t.theta_deg, t.seed, t.error_deg, t.spread_deg);
    }
    eprintln!("{}", table(&summarise(&trials)));
}
