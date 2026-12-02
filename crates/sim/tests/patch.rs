//! The focus patch (`sim::patch`): runs are exact repeats, and the test
//! plateau still carves a canyon of about the right size.

use sim::patch::{Patch, PatchParams};

const DT: f64 = 2000.0;

fn run(n: usize, myr: f64, seed: u32) -> Patch {
    let mut p = Patch::plateau(n, seed, PatchParams::default());
    for _ in 0..(myr * 1e6 / DT).round() as usize {
        p.step(DT);
    }
    p
}

fn hash(h: &[f64]) -> u64 {
    // FNV-1a over the bits, so any difference at all shows.
    h.iter().flat_map(|x| x.to_bits().to_le_bytes()).fold(0xcbf2_9ce4_8422_2325u64, |a, b| (a ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

#[test]
fn repeats_exactly() {
    let (a, b) = (run(96, 0.4, 3), run(96, 0.4, 3));
    assert_eq!(hash(&a.h), hash(&b.h));
    let c = run(96, 0.4, 4);
    assert_ne!(hash(&a.h), hash(&c.h), "the seed matters");
}

#[test]
fn carves_a_canyon() {
    // 128² at 100 m for 2 Myr: about 480 m deep and 3 km wide at 60 %
    // downstream (as the prototype gave before the move into the crate).
    let p = run(128, 2.0, 1);
    let l = p.g.n as f64 * p.g.dx;
    let (river, rim, width) = p.profile_stats(0.6 * l);
    let depth = rim - river;
    assert!((350.0..650.0).contains(&depth), "depth {depth:.0} m");
    assert!((1500.0..6000.0).contains(&width), "width at half depth {width:.0} m");
    // The river reaches the outlet: discharge there carries the inflow.
    let out = p.flow.q[p.outlet()];
    assert!(out >= p.params.river_q, "outlet discharge {out:.3e}");
}

#[test]
fn cut_from_a_world() {
    use sim::{Params, World};
    let mut w = World::new(4, 2, Params::default());
    for _ in 0..5 {
        w.step(1.0e5);
    }
    // The land cell carrying the most water: a big river crosses it.
    let sea = w.params.sea_level_m;
    let c = (0..w.mesh.len())
        .filter(|&i| w.elevation[i] > sea + 50.0)
        .max_by(|&a, &b| w.flow.discharge[a].total_cmp(&w.flow.discharge[b]))
        .expect("land");
    let make = || {
        let mut p = Patch::from_world(&w, w.mesh.pos[c], 64, 400.0, 7, PatchParams::default());
        for _ in 0..50 {
            p.step(DT);
        }
        p
    };
    let p = make();
    assert!(!p.inflows.is_empty(), "a river enters");
    assert!(p.h.iter().all(|h| h.is_finite()));
    let inflow: f64 = p.inflows.iter().map(|x| x.1).sum();
    let out: f64 = p.outlets.iter().map(|&o| p.flow.q[o]).sum();
    assert!(out >= 0.99 * inflow, "water leaves: in {inflow:.3e}, out {out:.3e}");
    assert_eq!(hash(&p.h), hash(&make().h), "repeats exactly");
}
