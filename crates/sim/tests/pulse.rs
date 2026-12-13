//! Release-only sim-side pulse test (`docs/pace-spec.md` §5.1; `docs/port-plan-0d0e.md` §3.4).
//!
//! Runs with live adaptive refinement on and enforces Welch spectral peaks
//! (fields and step cost), step-cost spread (`p99 / median`), and stagger seam
//! ratio against `crates/sim/data/pulse.toml` at all loop periods derived from
//! `crates/sim/data/schedule.toml`.

#[cfg(not(debug_assertions))]
#[test]
fn pulse_test_passes_with_refinement_on() {
    use sim::baseline::{pulse, world};
    use sim::{Params, World};

    let cfg = pulse::PulseConfig::load().expect("pulse.toml");
    let periods = pulse::loop_periods(sim::schedule::config(), Some(sim::signals::config().step_every), 60);
    let mut w = World::new(6, 1, Params::default());
    let dt = w.params.step_yr;
    let run = world::pulse_run(&mut w, dt, 20, 360);
    let rep = pulse::evaluate(&run, &cfg, &periods);
    assert!(rep.passed(), "pulse test failed:\n{}", rep.failures.join("\n"));
}
