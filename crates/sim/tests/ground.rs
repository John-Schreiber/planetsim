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

/// The drawn blend leaves the sea alone, keeps words in range, is
/// deterministic, and softens: no cell's rock shares break the sum, and the
/// blended colours differ less between neighbours than the single rocks do.
#[test]
fn bedrock_blend_is_deterministic_in_range_and_smoother() {
    use sim::ground::{BedrockBlend, ground_cells_blended};
    let w = world();
    let sea = w.params.sea_level_m;
    let blend = BedrockBlend { radius_km: 400.0, softness: 0.1 };
    let (a, b) = (ground_cells_blended(&w, &blend), ground_cells_blended(&w, &blend));
    let off = ground_cells_blended(&w, &BedrockBlend::OFF);
    let plain = ground_cells(&w);
    let mut jump = [0.0f64; 2];
    let mut pairs = 0.0;
    for i in 0..w.space.len() {
        assert_eq!(ground_words(&a[i]), ground_words(&b[i]), "cell {i}");
        assert_eq!(ground_words(&off[i]), ground_words(&plain[i]), "cell {i}");
        if w.elevation()[i] <= sea {
            assert_eq!(ground_words(&a[i]), ground_words(&Default::default()), "sea cell {i}");
            continue;
        }
        for word in ground_words(&a[i]) {
            assert!(word.iter().all(|v| (0.0..=1.0).contains(v)), "cell {i}: {word:?}");
        }
        for j in w.space.adjacent(i) {
            if w.elevation()[j] > sea {
                let col = |g: &[sim::ground::CellGround], k: usize| g[k].comp.colour();
                for (n, g) in [&a, &plain].into_iter().enumerate() {
                    let (p, q) = (col(g, i), col(g, j));
                    jump[n] += (0..3).map(|k| (p[k] - q[k]).abs()).sum::<f64>();
                }
                pairs += 1.0;
            }
        }
    }
    assert!(pairs > 0.0);
    assert!(jump[0] < jump[1], "blended {} should step less than single {}", jump[0] / pairs, jump[1] / pairs);
}

/// Where rocks meet, the cell's two colours lie either side of its blended one, so a share of each gives it back; a
/// cell without a pair has one rock, and the sea has none.
#[test]
fn rock_pairs_mix_back_to_the_blend() {
    use sim::ground::{BedrockBlend, ground_cells_drawn};
    let w = world();
    let (cells, pairs) = ground_cells_drawn(&w, &BedrockBlend { radius_km: 400.0, softness: 0.1 });
    let (mut met, mut off) = (0, 0.0f64);
    for (i, (cell, pair)) in cells.iter().zip(&pairs).enumerate() {
        let Some(p) = pair else { continue };
        assert!(w.elevation()[i] > w.params.sea_level_m, "sea cell {i} has rocks");
        assert!(p.light_share > 0.0 && p.light_share < 1.0, "cell {i}: {p:?}");
        let lin = |c: [f64; 3]| sim_detail::geology::to_linear(c)[1];
        let (dark, light) = (lin(p.colours[0]), lin(p.colours[1]));
        // Iron's tint is not linear in the mix, so only roughly.
        off += (dark + (light - dark) * p.light_share - lin(cell.comp.colour())).abs();
        met += 1;
    }
    assert!(met > 0, "no rocks meet");
    assert!(off / (met as f64) < 0.01, "mean miss {}", off / met as f64);
}
