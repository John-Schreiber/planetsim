//! The ground derived per cell (`sim::ground`, docs/deprecated/globe-surface-texture.md
//! phase 2): compositions are fractions that sum to ~1, every word is in
//! range, and the same world gives the same ground.

use sim::ground::{ground_cells, ground_words};
use sim::{Params, World};

fn world() -> World {
    let mut w = World::new(6, 3, Params::default());
    for _ in 0..30 {
        w.step(1e5);
    }
    w
}

#[test]
fn land_compositions_sum_to_one_and_words_are_in_range() {
    let w = world();
    let sea = w.params.sea_level_m;
    let g = ground_cells(&w);
    let mut land = 0;
    for (i, c) in g.iter().enumerate() {
        for word in ground_words(c) {
            assert!(word.iter().all(|v| (0.0..=1.0).contains(v)), "cell {i}: {word:?}");
        }
        if w.elevation()[i] <= sea {
            continue;
        }
        land += 1;
        let m = &c.comp;
        let s = m.quartz + m.feldspar + m.clay + m.carbonate + m.mafic + m.evaporite;
        assert!((s - 1.0).abs() < 0.02, "cell {i}: minerals sum to {s}");
        for v in [m.fe, m.ox, m.corg, c.cover, c.wetness, c.grain, c.ridge, c.rockiness, c.age, c.erosion] {
            assert!((0.0..=1.0).contains(&v), "cell {i}: {c:?}");
        }
    }
    assert!(land > 100, "only {land} land cells");
}

#[test]
fn same_world_same_ground() {
    let (a, b) = (world(), world());
    let (ga, gb) = (ground_cells(&a), ground_cells(&b));
    for (x, y) in ga.iter().zip(&gb) {
        assert_eq!(ground_words(x), ground_words(y));
        assert_eq!(x.comp.colour(), y.comp.colour());
    }
}
