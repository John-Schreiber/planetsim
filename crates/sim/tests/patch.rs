//! The focus patch (`sim::patch`): runs are exact repeats, and the test
//! plateau still carves a canyon of about the right size.

use sim::patch::{Patch, PatchParams, REGOLITH_ID, RegMix, SALT_ID, core_materials};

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
    let mut w = World::new(5, 2, Params::default());
    for _ in 0..5 {
        w.step(1.0e5);
    }
    // The land cell carrying the most water: a big river crosses it.
    let sea = w.params.sea_level_m;
    let c = (0..w.space.len())
        .filter(|&i| w.elevation()[i] > sea + 50.0)
        .max_by(|&a, &b| w.flow.discharge[a].total_cmp(&w.flow.discharge[b]))
        .expect("land");
    let make = || {
        let mut p = Patch::from_world(&w, w.space.sample_pos(c), 64, 400.0, 7, PatchParams::default());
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
    // docs/deprecated/rock-to-ground.md §2: production on bare rock, creep, talus.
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
        assert!(s.material < sim_detail::tables::materials().rows.len() as u16 || (REGOLITH_ID..=SALT_ID).contains(&s.material));
        let f = p.fertility(i);
        assert!((0.0..=1.0).contains(&f));
    }
}

#[test]
fn sediment_is_conserved_and_some_settles() {
    // docs/deprecated/rock-to-ground.md phase 5: what rivers cut (plus talus fallen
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

/// A patch of `n`² cells with ground `h(x, y)` (m, cell units) and no big
/// river, no uplift; the outlet stays low.
fn shaped(n: usize, params: PatchParams, h: impl Fn(usize, usize) -> f64) -> Patch {
    let mut p = Patch::plateau(n, 5, PatchParams { river_q: 0.0, uplift: 0.0, ..params });
    for i in 0..n * n {
        p.h[i] = h(i % n, i / n);
    }
    let o = p.outlet();
    p.h[o] = -25.0;
    p
}

#[test]
fn wind_drifts_sand_into_the_lee_and_leaves_a_lag() {
    // docs/deprecated/rock-to-ground.md §2.6: a sandy plain, a 60 m scarp facing
    // downwind; wind from the west.
    let n = 64;
    let scarp = 32;
    let params = PatchParams { soil_p0: 0.0, wind_ms: [8.0, 0.0], ..PatchParams::default() };
    let ground = |x: usize, _y: usize| {
        if x < scarp { 160.0 - 0.01 * x as f64 } else { 100.0 - 0.01 * x as f64 }
    };
    let mut p = shaped(n, params.clone(), ground);
    let grit = RegMix::weathered(core_materials().tilted_basalt);
    for i in 0..n * n {
        p.reg[i] = 1.0;
        p.h[i] += 1.0;
        p.mix[i] = grit;
    }
    let before = p.reg.clone();
    let band = |p: &Patch, xs: std::ops::Range<usize>| {
        let cells: Vec<usize> = (8..n - 8).flat_map(|y| xs.clone().map(move |x| y * n + x)).collect();
        let gain = cells.iter().map(|&i| p.reg[i] - before[i]).sum::<f64>() / cells.len() as f64;
        let coarse = cells.iter().map(|&i| p.mix[i].coarse).sum::<f64>() / cells.len() as f64;
        (gain, coarse)
    };
    for _ in 0..80 {
        p.step(DT);
    }
    let (up, up_coarse) = band(&p, scarp - 16..scarp - 4);
    let (lee, _) = band(&p, scarp..scarp + 2);
    let d = p.dry;
    println!("wind: lifted {:.2e} m³, out {:.2e}; upwind {up:+.3} m (coarse {up_coarse:.2}), lee {lee:+.3} m", d.lifted, d.blown_out);
    assert!(d.lifted > 0.0 && d.blown_out < d.lifted);
    assert!(up < -0.05, "the open plain loses sand: {up:+.3} m");
    assert!(lee > 0.2, "sand drifts into the lee of the scarp: {lee:+.3} m");
    assert!(up_coarse > grit.coarse + 0.05, "a coarse lag stays behind: {up_coarse:.2} (was {:.2})", grit.coarse);

    // No wind, no drift.
    let mut q = shaped(n, PatchParams { wind: false, ..params }, ground);
    q.step(DT);
    assert_eq!(q.dry.lifted, 0.0);
}

#[test]
fn dry_lakes_leave_salt_and_wet_ones_carry_it_away() {
    // docs/deprecated/rock-to-ground.md §2.7: a closed bowl of limestone.
    let n = 64;
    let bowl = |x: usize, y: usize| {
        let (dx, dy) = (x as f64 - 32.0, y as f64 - 32.0);
        60.0 + 0.02 * (dx * dx + dy * dy)
    };
    let run = |runoff: f64| {
        let mut p = shaped(n, PatchParams { runoff, ..PatchParams::default() }, bowl);
        for _ in 0..50 {
            p.step(DT);
        }
        p
    };
    let dry = run(0.08);
    let d = dry.dry;
    println!("arid: dissolved {:.3e} m³, crust {:.3e}, out {:.3e}", d.dissolved, d.salt, d.salt_out);
    assert!(d.dissolved > 0.0);
    assert!(((d.dissolved - d.salt - d.salt_out) / d.dissolved).abs() < 1e-9, "salts are conserved");
    assert!(d.salt > 0.5 * d.dissolved, "an arid closed basin keeps its salts: {:.2}", d.salt / d.dissolved);
    let crust: Vec<usize> = (0..n * n).filter(|&i| dry.surface(i).material == SALT_ID).collect();
    assert!(!crust.is_empty(), "a salt pan shows");
    let centre = 32 * n + 32;
    // Nearly all the salt lies on the basin floor (a few small hollows on
    // the flanks keep a little too).
    let salt_at = |i: usize| dry.reg[i] * dry.mix[i].salt;
    let low: f64 = crust.iter().filter(|&&i| dry.h[i] < dry.h[centre] + 15.0).map(|&i| salt_at(i)).sum();
    let all: f64 = crust.iter().map(|&i| salt_at(i)).sum();
    println!("salt pan: {} cells, {:.0}% of the crust on the floor", crust.len(), 100.0 * low / all);
    assert!(low > 0.95 * all, "salt lies low in the basin: {:.2}", low / all);
    let c = centre;
    assert_eq!(dry.surface(c).material, SALT_ID, "the lowest ground is a salt pan");
    assert!(dry.surface(c).col.iter().all(|&v| v > 200.0), "white: {:?}", dry.surface(c).col);
    assert!(dry.fertility(c) < 0.05, "salt is barren: {:.2}", dry.fertility(c));

    let wet = run(3.0);
    let w = wet.dry;
    println!("humid: dissolved {:.3e} m³, crust {:.3e}, out {:.3e}", w.dissolved, w.salt, w.salt_out);
    assert!(w.salt / w.dissolved < 0.5 * d.salt / d.dissolved, "a lake that overflows sends its salts on");
}

#[test]
fn reset_sea_follows_the_heights() {
    let n = 32;
    let mut p = shaped(n, PatchParams::default(), |x, _| 50.0 - x as f64);
    let exit = p.outlet();
    p.reset_sea();
    assert_eq!(p.outlets, vec![exit], "only the river's exit drains a dry patch");
    // Sink the left columns below sea level: they become sea.
    for i in 0..n * n {
        if i % n < 3 {
            p.h[i] = -10.0;
        }
    }
    p.reset_sea();
    assert_eq!(p.outlets.len(), 3 * n + 1, "the sea and the exit");
    p.step(DT);
    assert!((0..n * n).filter(|i| i % n < 3).all(|i| p.h[i] == -10.0), "sea cells are base: nothing lifts or erodes them");
    // Raise them again: the sea is gone, the exit stays.
    for i in 0..n * n {
        if i % n < 3 {
            p.h[i] = 5.0;
        }
    }
    p.reset_sea();
    assert_eq!(p.outlets, vec![exit]);
}

/// The test plateau in a wetter climate with plants on it: 0.5 cover
/// regionally, 0.5 m/yr of runoff.
fn green(n: usize, params: PatchParams) -> Patch {
    let mut p = Patch::plateau(n, 2, PatchParams { runoff: 0.5, ..params });
    p.cover_regional.iter_mut().for_each(|c| *c = 0.5);
    p.cover.iter_mut().for_each(|c| *c = 0.5);
    p
}

fn mean_where(p: &Patch, v: &[f64], f: impl Fn(usize) -> bool) -> f64 {
    let (s, k) = (0..p.h.len()).filter(|&i| f(i)).fold((0.0, 0), |(s, k), i| (s + v[i], k + 1));
    s / k.max(1) as f64
}

#[test]
fn plants_gather_where_water_and_soil_are() {
    // docs/deprecated/rock-to-ground.md §3: the regional cover is spread, not changed.
    let mut p = green(96, PatchParams::default());
    for _ in 0..150 {
        p.step(DT);
    }
    let land = |i: usize| !p.outlets.contains(&i);
    let all = mean_where(&p, &p.cover, land);
    let steep = |i: usize| p.g.nbrs(i).any(|(j, d)| (p.h[i] - p.h[j]) / d > 1.0);
    let own = p.runoff[0] * p.g.dx * p.g.dx;
    let wash = |i: usize| land(i) && !steep(i) && p.flow.q[i] > 30.0 * own && p.flow.q[i] < p.params.channel_q;
    let upland = |i: usize| land(i) && !steep(i) && p.flow.q[i] < 3.0 * own;
    let (w, u, s) = (mean_where(&p, &p.cover, wash), mean_where(&p, &p.cover, upland), mean_where(&p, &p.cover, |i| land(i) && steep(i)));
    println!("cover: all {all:.2}, washes {w:.2}, uplands {u:.2}, steep {s:.2}");
    assert!((0.35..0.55).contains(&all), "the patch keeps about the regional cover: {all:.2}");
    assert!(w > u + 0.1, "green ribbons along the washes: {w:.2} vs {u:.2}");
    assert!(s < u, "steep ground is barer: {s:.2} vs {u:.2}");
    assert!(p.cover.iter().all(|c| (0.0..=1.0).contains(c)));
}

#[test]
fn roots_hold_and_build_soil() {
    let run = |root_hold: f64, root_weather: f64| {
        let mut p = green(64, PatchParams { root_hold, root_weather, ..PatchParams::default() });
        for _ in 0..150 {
            p.step(DT);
        }
        p.reg.iter().sum::<f64>() / p.reg.len() as f64
    };
    let (with, without) = (run(0.7, 0.5), run(0.0, 0.0));
    println!("mean soil: {with:.2} m with roots, {without:.2} m without");
    assert!(with > 1.05 * without, "roots keep more soil: {with:.2} vs {without:.2}");
}

#[test]
fn stripped_ground_greens_again_as_soil_returns() {
    // The shock probe (endogenous feedbacks): strip the soil and the plants,
    // and cover must come back with the soil, not snap back.
    let dt = 100.0;
    let mut p = green(64, PatchParams::default());
    for _ in 0..60 {
        p.step(DT);
    }
    let land: Vec<usize> = (0..p.h.len()).filter(|i| !p.outlets.contains(i)).collect();
    let mean = |p: &Patch| land.iter().map(|&i| p.cover[i]).sum::<f64>() / land.len() as f64;
    let before = mean(&p);
    for &i in &land {
        let lost = (p.reg[i] - 0.01).max(0.0);
        p.reg[i] -= lost;
        p.h[i] -= lost;
        p.cover[i] = 0.0;
    }
    let mut track = vec![];
    for _ in 0..200 {
        p.step(dt);
        track.push(mean(&p));
    }
    println!(
        "cover {before:.2} before; after 100 yr {:.2}, 500 yr {:.2}, 2 kyr {:.2}, 5 kyr {:.2}, 20 kyr {:.2}",
        track[0], track[4], track[19], track[49], track[199]
    );
    assert!(track[4] < 0.6 * before, "no snap back: {:.2} after 500 yr", track[4]);
    assert!(track[199] > 0.85 * before, "green again: {:.2} after 20 kyr (was {before:.2})", track[199]);
}

#[test]
fn coarse_to_fine_512_spin_up_is_deterministic_and_continuous() {
    use std::time::Instant;
    use sim::patch::upsample_bilinear;
    use sim::{Params, World};

    let mut w = World::new(5, 2, Params::default());
    for _ in 0..5 {
        w.step(1.0e5);
    }
    let sea = w.params.sea_level_m;
    let c = (0..w.space.len())
        .filter(|&i| w.elevation()[i] > sea + 50.0)
        .max_by(|&a, &b| w.flow.discharge[a].total_cmp(&w.flow.discharge[b]))
        .expect("land");
    let center = w.space.sample_pos(c);

    let run_once = || {
        let t0 = Instant::now();
        // 102.4 km patch: start coarse at 256² × 400 m, step to establish drainage.
        let mut p = Patch::from_world(&w, center, 256, 400.0, 11, PatchParams::default());
        let h0_coarse = p.h.clone();
        for _ in 0..10 {
            p.step(DT);
        }
        let coarse_ms = t0.elapsed().as_secs_f64() * 1e3;
        let delta_before: Vec<f64> = p.h.iter().zip(&h0_coarse).map(|(h, s)| h - s).collect();
        let expected_delta = upsample_bilinear(&delta_before, 256, 512);

        // Refine in place to 512² × 200 m (same 102.4 km square).
        let t1 = Instant::now();
        p.refine();
        let h0_fine = upsample_bilinear(&h0_coarse, 256, 512);
        let refine_ms = t1.elapsed().as_secs_f64() * 1e3;

        assert_eq!(p.g.n, 512);
        assert!((p.g.dx - 200.0).abs() < 1e-12);
        assert_eq!(p.h.len(), 512 * 512);
        // Zero-pop continuity: fine delta at the moment of refine equals upsampled coarse delta.
        let max_pop = p
            .h
            .iter()
            .zip(&h0_fine)
            .zip(&expected_delta)
            .map(|((&h, &s), &exp)| ((h - s) - exp).abs())
            .fold(0.0f64, f64::max);
        assert!(max_pop < 1e-9, "coarse-to-fine delta pop {max_pop:.3e} m");

        // Fine refinement steps at 512² × 200 m.
        let t2 = Instant::now();
        for _ in 0..5 {
            p.step(DT);
        }
        let fine_ms = t2.elapsed().as_secs_f64() * 1e3;
        assert!(p.h.iter().all(|h| h.is_finite()), "all heights finite");
        assert!(p.reg.iter().all(|r| r.is_finite() && *r >= 0.0), "all regolith finite and non-negative");
        // Edge delta stays finite and bounded.
        let n = p.g.n;
        let rim_max = (0..n * n)
            .filter(|&i| i % n == 0 || i % n == n - 1 || i / n == 0 || i / n == n - 1)
            .map(|i| (p.h[i] - h0_fine[i]).abs())
            .fold(0.0f64, f64::max);
        assert!(rim_max.is_finite(), "rim delta must be finite");
        eprintln!(
            "512² coarse-to-fine: 10 coarse steps {coarse_ms:.1} ms, refine {refine_ms:.1} ms, 5 fine steps {fine_ms:.1} ms, rim_max {rim_max:.2} m"
        );
        p
    };

    let a = run_once();
    let b = run_once();
    assert_eq!(hash(&a.h), hash(&b.h), "512² coarse-to-fine spin-up must be bit-deterministic");
}
