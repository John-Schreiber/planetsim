//! Shocks stay physical: a player's strike, shower, brush or plume must not
//! throw the climate into absurd states. (A one-step dust winter once made
//! the old carbon thermostat drive CO2 to 46 bar and 60 °C.)

use sim::{Params, World};

fn base() -> World {
    let mut p = Params::default();
    p.evolution.start = 2;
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
            let p = w.probe();
            (p.co2_ppm, p.temp_c)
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
