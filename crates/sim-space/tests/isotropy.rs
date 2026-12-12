//! The isotropy sweep (docs/sim-space.md §9). Prints the table with
//! `--nocapture`; asserts only loose bounds.

use sim_space::isotropy::{Method, summarise, sweep, table};

#[test]
fn jittered_mfd_beats_the_regular_grid() {
    let trials = sweep(&[0.0, 0.5, 0.75, 1.0], &[1, 2, 3, 4, 5]);
    let rows = summarise(&trials);
    println!("{}", table(&rows));
    let get = |m: Method, j: f64| rows.iter().find(|r| r.method == m && r.jitter == j).unwrap();
    let d8 = get(Method::Steepest, 0.0);
    // A regular grid with steepest descent errs up to 22.5° (axis to diagonal).
    assert!(d8.max_abs_deg > 10.0, "regular D8 should show grid bias: {d8:?}");
    for j in [0.5, 0.75, 1.0] {
        let mfd = get(Method::Mfd, j);
        assert!(mfd.mean_abs_deg < d8.mean_abs_deg, "jitter {j}: MFD {mfd:?} vs D8 {d8:?}");
    }
}
