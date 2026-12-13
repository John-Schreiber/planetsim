//! DESIGN.md, "Rule: continents stay predictable": the surface (climate,
//! erosion, sea level, impacts, life) must not change where the plates go.
//! Two branches of one world with different hidden seeds get different
//! life, impacts and so a different surface, but identical plates.

use sim::{Params, World};

fn branch(hidden: u64) -> World {
    let mut w = World::new(5, 5, Params::default());
    w.reseed(hidden);
    w
}

/// The same on a hand-refined tree (0d D1): leaves at levels 5–7 over a
/// cap, the plates on their own level-5 crust grid.
fn refined_branch(hidden: u64) -> World {
    let space = sim::grid::refined_around(5, 5, [0.3, -0.5, 0.6], 0.7, 2);
    let p = Params::default();
    let fields = World::noise_fields(&space, 5, &p);
    let mut w = World::assemble(space, fields, 5, p);
    w.reseed(hidden);
    w
}

/// Files whose changes can move the plates. The test is slow (about a
/// minute), so outside release builds it runs only when one of these differs
/// from HEAD.
const PLATE_FILES: &[&str] = &[
    "src/tectonics",
    "src/crust.rs",
    "src/world",
    "../sim-space/src",
    "../sim-core/src/dmath.rs",
    "../sim-core/src/rng.rs",
    "src/erosion.rs",
    "src/routing.rs",
    "src/isostasy.rs",
    "src/knobs.rs",
    "data/knobs",
    "build.rs",
    "tests/predictable_plates.rs",
];

/// Release builds always run it (cross-machine checks, pre-ship). Otherwise
/// run it when plate code has uncommitted changes, or when
/// PLANETSIM_PLATES=1. If git can't answer, run it.
fn should_run() -> bool {
    if std::env::var("PLANETSIM_PLATES").is_ok_and(|v| v == "1") {
        return true;
    }
    // Test binaries live in <target>/<profile>/deps/.
    let exe = std::env::current_exe().unwrap_or_default();
    let profile = exe.parent().and_then(|d| d.parent()).and_then(|d| d.file_name());
    if profile.is_some_and(|p| p == "release") {
        return true;
    }
    let status = std::process::Command::new("git")
        .args(["diff", "--quiet", "HEAD", "--"])
        .args(PLATE_FILES)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .status();
    match status {
        Ok(s) => s.code() != Some(0),
        Err(_) => true,
    }
}

#[test]
fn plates_ignore_the_hidden_seed() {
    if !should_run() {
        eprintln!(
            "skipped: plate code unchanged and not a release build \
             (PLANETSIM_PLATES=1 forces it)"
        );
        return;
    }
    same_plates(branch(1), branch(2), 300.0);
}

#[test]
fn plates_ignore_the_hidden_seed_on_a_refined_tree() {
    if !should_run() {
        eprintln!("skipped: see plates_ignore_the_hidden_seed");
        return;
    }
    let (a, b) = (refined_branch(1), refined_branch(2));
    let levels = a.space.level_counts();
    assert!(levels.iter().filter(|&&c| c > 0).count() >= 3, "a refined tree: {levels:?}");
    assert_eq!(a.crust_grid.level(), 5, "the crust grid stays at the start level");
    assert_eq!(a.plates.plate.len(), 6 << 10);
    same_plates(a, b, 150.0);
}

/// Step two branches `myr` and check they agree on the plates.
fn same_plates(mut a: World, mut b: World, myr: f64) {
    let dt = 2e5;
    for _ in 0..(myr * 1e6 / dt) as usize {
        a.step(dt);
        b.step(dt);
    }
    // The test means something only if the branches really differ above
    // the plates and the plates really did something.
    assert_ne!(a.elevation(), b.elevation(), "hidden seeds should change the surface");
    let (pa, pb) = (&a.plates, &b.plates);
    assert!(pa.rifts > 0 || pa.crust_gained_arc > 0, "no rifting or arc growth in {myr} Myr");
    assert_eq!(pa.rifts, pb.rifts, "rifting differs");
    assert_eq!(pa.crust_gained_arc, pb.crust_gained_arc, "arc growth differs");
    assert_eq!(pa.plate, pb.plate, "plate ownership differs");
    assert_eq!(pa.continental, pb.continental, "continents differ");
    assert_eq!(pa.tectonic_m, pb.tectonic_m, "tectonic crust differs");
    // The particles themselves (port plan §4.8): ids, plates, crust type,
    // frame positions and tectonic thickness, bit for bit.
    let (qa, qb) = (&pa.particles, &pb.particles);
    assert_eq!(qa.ids(), qb.ids(), "particle ids differ");
    assert_eq!(qa.plates(), qb.plates(), "particle plates differ");
    assert!((0..qa.len()).all(|k| qa.crust(k) == qb.crust(k) && qa.states()[k] == qb.states()[k]), "particle crust differs");
    let bits = |v: &[[f64; 3]]| v.iter().flat_map(|r| r.map(f64::to_bits)).collect::<Vec<u64>>();
    assert_eq!(bits(qa.rest()), bits(qb.rest()), "particle positions differ");
    let tbits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<u64>>();
    assert_eq!(tbits(pa.particle_tectonic_m()), tbits(pb.particle_tectonic_m()), "particle tectonic crust differs");
}
