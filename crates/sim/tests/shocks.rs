//! Shocks stay physical: a player's strike, shower, brush or plume must not
//! throw the climate into absurd states. (A one-step dust winter once made
//! the old carbon thermostat drive CO2 to 46 bar and 60 °C.)

use sim::{Params, World};

fn base() -> World {
    let mut p = Params::default();
    p.evolution.biosphere = "modern".into();
    let mut w = World::new(4, 1, p);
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
        let land = (0..w.mesh.len()).find(|&i| w.elevation[i] > 300.0).expect("land");
        let at = w.mesh.pos[land];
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
    let at = w0.mesh.pos[(0..w0.mesh.len()).find(|&i| w0.elevation[i] > 300.0).expect("land")];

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
    let lost = small.life.impact(at, 5.0, false, 0.02, &p);
    assert!(lost < 0.15, "a 5 km strike is a local disaster, not a global one: lost {:.0} %", lost * 100.0);

    // Ground zero is emptied.
    let r = small.life.region_of(at);
    let left: f32 = small.life.lineages.iter().map(|l| l.pop[r]).sum();
    let had: f32 = w0.life.lineages.iter().map(|l| l.pop[r]).sum();
    assert!(left < 0.1 * had.max(1e-9), "ground zero: {had:.3} → {left:.3}");
}
