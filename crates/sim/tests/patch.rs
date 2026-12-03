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

#[test]
fn regolith_off_keeps_bare_rock() {
    let mut p = Patch::plateau(96, 3, PatchParams { regolith: false, ..PatchParams::default() });
    for _ in 0..100 {
        p.step(DT);
    }
    assert!(p.reg.iter().all(|&r| r == 0.0));
}

#[test]
fn regolith_mantles_flats_and_talus_piles_under_cliffs() {
    // docs/rock-to-ground.md §2: production on bare rock, creep, talus.
    let slope = |p: &Patch, i: usize| -> f64 {
        let n = p.g.n;
        let (x, y) = (i % n, i / n);
        let at = |a: usize, b: usize| p.h[b * n + a];
        let gx = (at((x + 1).min(n - 1), y) - at(x.saturating_sub(1), y)) / (2.0 * p.g.dx);
        let gy = (at(x, (y + 1).min(n - 1)) - at(x, y.saturating_sub(1))) / (2.0 * p.g.dx);
        (gx * gx + gy * gy).sqrt()
    };
    let mean = |p: &Patch, f: &dyn Fn(usize) -> bool| {
        let v: Vec<f64> = (0..p.h.len()).filter(|&i| f(i)).map(|i| p.reg[i]).collect();
        (v.iter().sum::<f64>() / v.len().max(1) as f64, v.len())
    };
    // Soil builds up on the plateau.
    let p = run(128, 1.0, 1);
    assert!(p.reg.iter().all(|&r| r.is_finite() && r >= 0.0), "regolith is a stock: never negative");
    let (flat, nf) = mean(&p, &|i| slope(&p, i) < 0.02);
    assert!(nf > 1000 && flat > 0.3, "soil on the plateau: {flat:.2} m on {nf} cells");

    // Without soil production, the only regolith is what fell: it lies at
    // the foot of steep ground, coarse, and not out on the flats.
    let mut q = Patch::plateau(128, 1, PatchParams { soil_p0: 0.0, ..PatchParams::default() });
    for _ in 0..500 {
        q.step(DT);
    }
    let foot = |i: usize| slope(&q, i) < 0.6 && q.g.nbrs(i).any(|(j, d)| (q.h[j] - q.h[i]) / d > 0.5);
    let (at_feet, nfeet) = mean(&q, &foot);
    let (far, _) = mean(&q, &|i| slope(&q, i) < 0.02 && !foot(i));
    println!("talus: {at_feet:.2} m at {nfeet} feet, {far:.3} m on the flats");
    assert!(nfeet > 50 && at_feet > 0.2, "talus at cliff feet: {at_feet:.2} m on {nfeet} cells");
    assert!(at_feet > 5.0 * far.max(0.01), "talus stays near cliffs: {at_feet:.2} vs {far:.3} m");
    let thick: Vec<usize> = (0..q.h.len()).filter(|&i| foot(i) && q.reg[i] > 0.3).collect();
    let coarse = thick.iter().map(|&i| q.mix[i].coarse).sum::<f64>() / thick.len().max(1) as f64;
    // Strong ledges shed blocks; the shale slopes between them fall apart
    // into clay, so the mix is coarse only in part.
    assert!(coarse > 0.2, "talus carries blocks: {coarse:.2}");
}

#[test]
fn surface_and_fertility_are_sane() {
    let p = run(64, 0.5, 2);
    for i in 0..p.h.len() {
        let s = p.surface(i);
        assert!(s.roughness >= 0.5 && s.roughness <= 1.0, "matte: {}", s.roughness);
        assert!(s.col.iter().all(|c| (0.0..=255.0).contains(c)));
        assert!(s.material < 12 || (16..20).contains(&s.material));
        let f = p.fertility(i);
        assert!((0.0..=1.0).contains(&f));
    }
}

#[test]
fn sediment_is_conserved_and_some_settles() {
    // docs/rock-to-ground.md phase 5: what rivers cut (plus talus fallen
    // into them) either settles in the patch or leaves it.
    let p = run(128, 1.0, 1);
    let s = p.sed;
    let came = s.eroded + s.side_in;
    let went = s.deposited + s.exported + p.pending_load();
    println!(
        "sediment, 10⁶ m³: eroded {:.1}, side {:.1}, deposited {:.1}, exported {:.1}, pending {:.3}",
        s.eroded / 1e6,
        s.side_in / 1e6,
        s.deposited / 1e6,
        s.exported / 1e6,
        p.pending_load() / 1e6
    );
    assert!(came > 0.0);
    assert!(((came - went) / came).abs() < 1e-9, "in {came:.6e} vs out {went:.6e}");
    assert!(s.deposited > 0.01 * came, "some sediment settles: {:.2e} of {came:.2e}", s.deposited);
    assert!(s.exported > 0.5 * came, "most leaves through the canyon: {:.2e} of {came:.2e}", s.exported);
}
