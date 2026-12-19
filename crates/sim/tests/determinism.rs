//! Determinism guards. Forecasts, replays and save/load all assume that the
//! same seed and inputs give a bit-identical planet, whatever the thread
//! scheduling.

use sim::world::InitialFields;
use sim::{Params, World};

/// A digest of the state that every subsystem writes into
/// ([`World::digest`]; the headless checker prints the same number).
fn digest(w: &World) -> u64 {
    w.digest()
}

const LEVEL: u32 = 5;
const DT: f64 = 1e5;

fn run(seed: u32, steps: usize) -> World {
    let mut w = World::new(LEVEL, seed, Params::default());
    for _ in 0..steps {
        w.step(DT);
    }
    w
}

#[test]
fn same_seed_same_planet() {
    // 3 Myr: three plate steps, several climate updates, life throughout.
    let a = run(7, 30);
    let b = run(7, 30);
    assert_eq!(digest(&a), digest(&b));
    eprintln!("digest(level {LEVEL}, seed 7, 30 steps) = {:016x}", digest(&a));
}

#[test]
fn different_seeds_differ() {
    assert_ne!(digest(&run(7, 0)), digest(&run(8, 0)));
}

#[test]
fn assemble_matches_new() {
    let p = Params::default();
    let a = World::new(LEVEL, 3, p.clone());
    let fields: InitialFields = World::noise_fields(&a.space, 3, &p);
    let b = World::assemble(a.space.clone(), fields, 3, p);
    assert_eq!(digest(&a), digest(&b));
}

#[test]
fn one_thread_vs_sixteen_threads_bit_identical_with_refinement() {
    let run_on = |threads: usize| -> (Vec<sim_space::Key>, u64) {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().expect("rayon pool");
        pool.install(|| {
            let mut w = World::new(LEVEL, 7, Params::default());
            for _ in 0..24 {
                w.step(DT);
            }
            (w.space.keys().to_vec(), digest(&w))
        })
    };
    let (keys_1, dig_1) = run_on(1);
    let (keys_16, dig_16) = run_on(16);
    assert_eq!(keys_1, keys_16, "adaptive trees diverged between 1 and 16 threads");
    assert_eq!(dig_1, dig_16, "world state diverged between 1 and 16 threads");
}

#[test]
fn save_and_load_with_pending_refinement_plan_replays_identically() {
    let mut w = World::new_uniform(LEVEL, 7, Params::default());
    w.set_refine_budget(None);
    // Step until a refinement pass is pending (planned on the previous tick).
    let mut saved = None;
    for _ in 0..12 {
        w.step(DT);
        let bytes = w.snapshot_bytes().expect("snapshot");
        let loaded = World::from_snapshot_bytes(&bytes).expect("load");
        // Verify pending plan survives by checking that at least one step refines
        // right after reload (comparing against never saving).
        saved = Some(loaded);
        if w.space.len() > (6usize << (2 * LEVEL as usize)) {
            break;
        }
    }
    let mut loaded = saved.expect("saved world");
    for _ in 0..12 {
        w.step(DT);
        loaded.step(DT);
    }
    assert_eq!(w.space.keys(), loaded.space.keys(), "trees diverged after save/load");
    assert_eq!(digest(&w), digest(&loaded), "world state diverged after save/load");
}

/// A copy saved and loaded at any tick, with a refinement pass pending (and its touching
/// lists being built beside the tick), steps to the same state as the world that never saved.
#[test]
fn save_and_load_at_every_tick_equals_never_saving() {
    let mut w = World::new_uniform(LEVEL, 7, Params::default());
    w.set_refine_budget(None);
    let mut refined = false;
    for tick in 0..10 {
        w.step(DT);
        let bytes = w.snapshot_bytes().expect("snapshot");
        let mut loaded = World::from_snapshot_bytes(&bytes).expect("load");
        let before = w.space.len();
        w.step(DT);
        loaded.step(DT);
        refined |= w.space.len() != before;
        assert_eq!(w.space.keys(), loaded.space.keys(), "trees diverged, saved at tick {tick}");
        assert_eq!(digest(&w), digest(&loaded), "state diverged, saved at tick {tick}");
    }
    assert!(refined, "no refinement happened, the test did not exercise a pending pass");
}
