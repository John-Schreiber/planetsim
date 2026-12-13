//! The player's tools: brushed relief must survive the simulation's own
//! isostasy, and aimed strikes and plumes must land where aimed.

use sim::{Params, World};

/// The cell nearest a direction and its elevation.
fn at(w: &World, dir: [f64; 3]) -> (usize, f64) {
    let c = w.space.locate(dir);
    (c, w.elevation()[c])
}

#[test]
fn uplift_and_subsidence_persist() {
    let mut w = World::new(5, 7, Params::default());
    w.step(1.0e5);
    let dir = w.space.sample_pos(123);
    let (c, before) = at(&w, dir);
    w.reshape(dir, 800e3, 3000.0);
    assert!((w.elevation()[c] - before - 3000.0).abs() < 1.0, "centre rises by the full amount");
    for _ in 0..5 {
        w.step(1.0e5);
    }
    let raised = at(&w, dir).1 - before;
    assert!(raised > 1500.0, "isostasy keeps most of the uplift: {raised:.0} m");

    // Lowering needs crust to thin: try it on a continent (thin ocean crust
    // runs out first). The brush spans several cells: the plate step lifts
    // a lone sunken cell to its neighbours.
    let land = (0..w.space.len()).find(|&i| w.crust.continental[i] && w.space.sample_pos(i)[2] < 0.0).expect("a continent");
    let dir2 = w.space.sample_pos(land);
    let (_, before2) = at(&w, dir2);
    w.reshape(dir2, 2000e3, -2000.0);
    for _ in 0..12 {
        w.step(1.0e5);
    }
    let sunk = before2 - at(&w, dir2).1;
    assert!(sunk > 1000.0, "isostasy keeps most of the subsidence: {sunk:.0} m");
}

#[test]
fn aimed_strike_digs_at_the_spot() {
    let mut w = World::new(5, 7, Params::default());
    let spot = (0..w.space.len()).find(|&i| w.elevation()[i] > w.params.sea_level_m + 200.0).expect("land");
    let dir = w.space.sample_pos(spot);
    let (_, before) = at(&w, dir);
    w.strike(Some(dir), 50.0, false);
    w.step(1.0e5);
    let after = at(&w, dir).1;
    assert!(after < before - 500.0, "crater at the aimed spot: {:.0} → {:.0}", before, after);
}

/// A modern-start planet with life spread out.
fn living_world() -> World {
    let mut p = Params::default();
    p.evolution.biosphere = "modern".into();
    let mut w = World::new(5, 11, p);
    for _ in 0..3 {
        w.step(1.0e5);
    }
    w
}

#[test]
fn cull_thins_life_where_aimed() {
    let mut w = living_world();
    // The most populated region.
    let d = w.life.density();
    let r = (0..d.len()).max_by(|&a, &b| d[a].total_cmp(&d[b])).unwrap();
    let center = w.life.space.sample_pos(r);
    let before = d[r];
    let removed = w.life.cull(center, 0.05, 0.9);
    let after = w.life.density()[r];
    assert!(removed > 0.0, "biomass removed");
    assert!(after < 0.2 * before, "region thinned: {before:.3} → {after:.3}");
}

#[test]
fn carried_life_is_planted_elsewhere() {
    let mut w = living_world();
    let d = w.life.density();
    let from = (0..d.len()).max_by(|&a, &b| d[a].total_cmp(&d[b])).unwrap();
    let (node, name) = w.life.lineage_at(w.life.space.sample_pos(from)).expect("something lives there");
    // Somewhere it doesn't live yet.
    let li = w.life.lineages.iter().position(|l| l.node == node).unwrap();
    let to = (0..d.len()).find(|&r| w.life.lineages[li].pop[r] == 0.0).expect("an empty region");
    let planted = w.life.plant(node, w.life.space.sample_pos(to), 0.01, 0.3).expect("still alive");
    assert_eq!(planted, name);
    let li = w.life.lineages.iter().position(|l| l.node == node).unwrap();
    assert!(w.life.lineages[li].pop[to] > 0.25);
    assert!(w.life.events.last().unwrap().text.contains("carried"));
}

#[test]
fn plume_is_added_where_aimed() {
    let mut w = World::new(5, 7, Params::default());
    let n = w.plates.plumes.len();
    let dir = w.space.sample_pos(900);
    w.add_plume(dir, 1.5);
    assert_eq!(w.plates.plumes.len(), n + 1);
    let p = w.plates.plumes.last().unwrap().pos;
    assert!(sim::geom::dot(p, dir) > 0.9999);
}
