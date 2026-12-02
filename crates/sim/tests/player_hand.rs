//! The player's tools: brushed relief must survive the simulation's own
//! isostasy, and aimed strikes and plumes must land where aimed.

use sim::{Params, World};

/// The cell nearest a direction and its elevation.
fn at(w: &World, dir: [f64; 3]) -> (usize, f64) {
    let c = w.mesh.nearest_fast(dir) as usize;
    (c, w.elevation[c])
}

#[test]
fn uplift_and_subsidence_persist() {
    let mut w = World::new(4, 7, Params::default());
    w.step(1.0e5);
    let dir = w.mesh.pos[123];
    let (c, before) = at(&w, dir);
    w.reshape(dir, 800e3, 3000.0);
    assert!((w.elevation[c] - before - 3000.0).abs() < 1.0, "centre rises by the full amount");
    for _ in 0..5 {
        w.step(1.0e5);
    }
    let raised = w.elevation[c] - before;
    assert!(raised > 1500.0, "isostasy keeps most of the uplift: {raised:.0} m");

    // Lowering needs crust to thin: try it on a continent (thin ocean crust
    // runs out first). The brush spans several cells: the plate step lifts
    // a lone sunken cell to its neighbours.
    let land = (0..w.mesh.len()).find(|&i| w.plates.continental[i] && w.mesh.pos[i][2] < 0.0).expect("a continent");
    let (c2, before2) = at(&w, w.mesh.pos[land]);
    w.reshape(w.mesh.pos[land], 2000e3, -2000.0);
    for _ in 0..12 {
        w.step(1.0e5);
    }
    let sunk = before2 - w.elevation[c2];
    assert!(sunk > 1000.0, "isostasy keeps most of the subsidence: {sunk:.0} m");
}

#[test]
fn aimed_strike_digs_at_the_spot() {
    let mut w = World::new(4, 7, Params::default());
    let dir = w.mesh.pos[500];
    let (c, before) = at(&w, dir);
    w.strike(Some(dir), 50.0, false);
    w.step(1.0e5);
    assert!(w.elevation[c] < before - 500.0, "crater at the aimed spot: {:.0} → {:.0}", before, w.elevation[c]);
}

#[test]
fn plume_is_added_where_aimed() {
    let mut w = World::new(4, 7, Params::default());
    let n = w.plates.plumes.len();
    let dir = w.mesh.pos[900];
    w.add_plume(dir, 1.5);
    assert_eq!(w.plates.plumes.len(), n + 1);
    let p = w.plates.plumes.last().unwrap().pos;
    assert!(sim::mesh::dot(p, dir) > 0.9999);
}
