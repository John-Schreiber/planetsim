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

const LEVEL: u32 = 4;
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
    let space = sim::grid::uniform(LEVEL as u8, 3);
    let fields: InitialFields = World::noise_fields(&space, 3, &p);
    let b = World::assemble(space, fields, 3, p);
    assert_eq!(digest(&a), digest(&b));
}
