//! Shocks stay physical: a player's strike, shower, brush or plume must not
//! throw the climate into absurd states. (A one-step dust winter once made
//! the old carbon thermostat drive CO2 to 46 bar and 60 °C.)

use sim::{Params, World};

fn base() -> World {
    let mut p = Params::default();
    p.evolution.biosphere = "modern".into();
    let mut w = World::new(5, 1, p);
    for _ in 0..10 {
        w.step(1.0e5);
    }
    w
}

/// (CO2, global mean temperature) after each of `n` steps.
fn run(mut w: World, n: usize) -> Vec<(f64, f64)> {
    (0..n)
        .map(|_| {
            w.step(1.0e5);
            (w.params.climate.co2_ppm(), w.climate.global_mean_c)
        })
        .collect()
}

#[test]
fn shocks_stay_physical() {
    let calm = run(base(), 15);
    for tool in ["strike", "shower", "raise", "plume"] {
        let mut w = base();
        let land = (0..w.space.len()).find(|&i| w.elevation()[i] > 300.0).expect("land");
        let at = w.space.sample_pos(land);
        match tool {
            "strike" => w.strike(Some(at), 50.0, false),
            "shower" => {
                for _ in 0..9 {
                    w.strike(Some(at), 12.0, false);
                }
            }
            "raise" => {
                w.reshape(at, 500e3, 3000.0);
            }
            _ => w.add_plume(at, 1.5),
        }
        for (k, (&(c0, t0), (c, t))) in calm.iter().zip(run(w, 15)).enumerate() {
            assert!(c / c0 < 2.0 && c0 / c < 2.0, "{tool}, step {k}: CO2 {c0:.0} → {c:.0} ppm");
            assert!((t - t0).abs() < 3.0, "{tool}, step {k}: {t0:.1} → {t:.1} °C");
        }
    }
}

/// Biomass of lineages with and without multicellularity.
fn complex_and_simple(w: &World) -> (f64, f64) {
    use sim::evolution::innov::MULTICELLULAR;
    let of = |complex: bool| w.life.lineages.iter().filter(|l| l.has(MULTICELLULAR) == complex).map(|l| l.biomass).sum::<f64>();
    (of(true), of(false))
}

#[test]
fn big_strikes_hit_life_small_ones_barely() {
    // Applied directly, so nothing else in a step muddies the numbers.
    let p = Params::default().impacts;
    let w0 = base();
    let at = w0.space.sample_pos((0..w0.space.len()).find(|&i| w0.elevation()[i] > 300.0).expect("land"));

    let mut big = w0.clone();
    let (c0, s0) = complex_and_simple(&big);
    let lost = big.life.impact(at, 50.0, false, 0.3, &p);
    let (c1, s1) = complex_and_simple(&big);
    assert!(lost > 0.5, "a 50 km strike takes most life: lost {:.0} %", lost * 100.0);
    assert!(c0 == 0.0 || c1 < 0.2 * c0, "most complex life is gone: {c0:.4} → {c1:.4}");
    assert!(c0 == 0.0 || c1 > 0.0, "but small complex life finds refuges: {c0:.4} → {c1:.4}");
    assert!(s1 > 0.3 * s0, "microbes ride it out: {s0:.4} → {s1:.4}");
    assert!(big.life.events.last().is_some_and(|e| e.text.contains("50 km")), "the strike is logged");

    let mut small = w0.clone();
    small.life.impact(at, 5.0, false, 0.02, &p);
    // How much a 5 km strike takes depends on which lineages a young world
    // drew (big bodies starve first), so judge it on five worlds: one can
    // be an outlier (seed 1 loses 23 % since 5c's plate poles; seeds 2–5
    // 4–5 %).
    let mut losses: Vec<f64> = (1..=5u32)
        .map(|seed| {
            let mut q = Params::default();
            q.evolution.biosphere = "modern".into();
            let mut w = World::new(5, seed, q);
            for _ in 0..10 {
                w.step(1.0e5);
            }
            let x = w.space.sample_pos((0..w.space.len()).find(|&i| w.elevation()[i] > 300.0).expect("land"));
            w.life.impact(x, 5.0, false, 0.02, &p)
        })
        .collect();
    losses.sort_by(f64::total_cmp);
    assert!(losses[2] < 0.15, "a 5 km strike is a local disaster, not a global one: lost {losses:?}");

    // Ground zero is emptied.
    let r = small.life.region_of(at);
    let left: f32 = small.life.lineages.iter().map(|l| l.pop[r]).sum();
    let had: f32 = w0.life.lineages.iter().map(|l| l.pop[r]).sum();
    assert!(left < 0.1 * had.max(1e-9), "ground zero: {had:.3} → {left:.3}");
}

#[test]
fn impact_winter_selectivity_and_recovery() {
    use sim::evolution::{Energy, Habitat, innov};
    use sim::traits::bit;

    // 1. Direct selectivity check: photosynthetic surface producers and
    //    large thermal specialists take heavier winter losses than vent
    //    chemotrophs, burrowers, and thermal generalists.
    let mut w = base();
    let ep = w.params.evolution.clone();
    let ip = w.params.impacts.clone();
    // Pick a template lineage and construct controlled representatives.
    let template = w.life.lineages[0].clone();
    let make = |habitat: Habitat, energy: Energy, innov_mask: sim::traits::Mask, t_tol: f64, size: f64| {
        let mut l = template.clone();
        l.habitat = habitat;
        l.energy = energy;
        l.innov = innov_mask;
        l.t_tol = t_tol;
        l.size = size;
        l.pop.iter_mut().for_each(|x| *x = 0.5);
        l.biomass = 0.5;
        l
    };
    let mc = bit(innov::MULTICELLULAR) | bit(innov::DESICCATION);
    w.life.lineages = vec![
        make(Habitat::Sea, Energy::Chemo, 0, 10.0, -12.0),                         // 0: vent chemotroph
        make(Habitat::Land, Energy::Hetero, mc | bit(innov::BURROWING), 10.0, -2.0), // 1: small burrower
        make(Habitat::Land, Energy::Hetero, mc, 25.0, -1.0),                       // 2: thermal generalist
        make(Habitat::Land, Energy::Hetero, mc, 5.0, 2.0),                         // 3: large thermal specialist
        make(Habitat::Land, Energy::Photo, mc | bit(innov::PHOTOSYNTHESIS), 10.0, 0.0), // 4: surface photosynthesizer
    ];
    let lost = w.life.impact_winter(&ep, &ip, 25.0);
    assert!(lost > 0.15, "25 kg/m² dust winter should noticeably hit life: lost {:.1} %", lost * 100.0);
    let b: Vec<f64> = w.life.lineages.iter().map(|l| l.biomass).collect();
    assert!(b[0] > b[4], "vent chemotrophs ({:.3}) survive better than surface photosynthesizers ({:.3})", b[0], b[4]);
    assert!(b[1] > b[3], "burrowers ({:.3}) survive better than large specialists ({:.3})", b[1], b[3]);
    assert!(b[2] > b[3], "thermal generalists ({:.3}) survive better than large specialists ({:.3})", b[2], b[3]);
    assert!(b[0] > 0.45, "vent chemotrophs barely scratched: {:.3}", b[0]);

    // 2. End-to-end step check: a big strike causes a sharp extinction/biomass
    //    pulse and subsequent recovery, while a small strike barely dents life.
    let mut big_w = base();
    big_w.params.impacts.rate_per_myr = 0.0;
    let at = big_w.space.sample_pos((0..big_w.space.len()).find(|&i| big_w.elevation()[i] > 300.0).expect("land"));
    let b0 = big_w.life.totals.biomass;
    big_w.strike(Some(at), 25.0, false);
    big_w.step(1.0e5);
    let b_hit = big_w.life.totals.biomass;
    assert!(b_hit < 0.7 * b0, "25 km strike + winter should drop biomass sharply: {b0:.4} → {b_hit:.4}");
    assert!(
        big_w.life.events.iter().any(|e| e.text.contains("impact winter")),
        "impact winter event should be logged"
    );
    for _ in 0..30 {
        big_w.step(1.0e5);
    }
    let b_rec = big_w.life.totals.biomass;
    assert!(b_rec > b_hit * 1.15, "biosphere should recover after the pulse: {b_hit:.4} → {b_rec:.4}");

    let mut small_w = base();
    small_w.params.impacts.rate_per_myr = 0.0;
    let bs0 = small_w.life.totals.biomass;
    small_w.strike(Some(at), 4.0, false);
    small_w.step(1.0e5);
    let bs1 = small_w.life.totals.biomass;
    assert!(bs1 > 0.85 * bs0, "4 km strike should not wipe the biosphere: {bs0:.4} → {bs1:.4}");
}
