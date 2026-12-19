//! Where a world ends up, for comparing two schedules (`tick-savings`): runs a
//! seed for `myr` and prints, as one line, the state at the end and the mean
//! over the last fifth of the run (sampled every 10 ticks), since single
//! instants of a chaotic run differ for any change.
//!
//!   cargo ex tick_drift -- [level] [seed] [myr] [key=value ...]
//!
//! Point `PLANETSIM_DATA` at a folder holding `crates/sim/data/schedule.toml`
//! to run another schedule without rebuilding.

use sim::{Params, World};

struct Sample {
    temp_c: f64,
    o2_bar: f64,
    ice_sea_level_m: f64,
    ice_area_pct: f64,
    land_pct: f64,
    kinds: usize,
    orders: usize,
}

fn sample(w: &World) -> Sample {
    let area: f64 = w.area_m2.iter().sum();
    let sea = w.params.sea_level_m;
    let cover = w.params.ice.cover_m;
    let (mut land, mut ice) = (0.0, 0.0);
    for ((&h, &i), &a) in w.elevation().iter().zip(w.ice()).zip(&w.area_m2) {
        if h > sea {
            land += a;
        }
        if i > cover {
            ice += a;
        }
    }
    let ocean_m2 = area - land;
    let sm = w.life.sameness(&w.params.evolution);
    Sample {
        temp_c: w.climate.global_mean_c,
        o2_bar: w.params.climate.o2_bar.get(),
        ice_sea_level_m: w.ice_water_m3() / ocean_m2.max(1.0),
        ice_area_pct: 100.0 * ice / area,
        land_pct: 100.0 * land / area,
        kinds: sm.kinds,
        orders: sm.orders,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(6);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let myr: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(500.0);
    let mut params = Params::default();
    for kv in args.iter().skip(4) {
        let (k, v) = kv.split_once('=').expect("key=value");
        params.set_knob_text(k, v).unwrap_or_else(|e| panic!("{e}"));
    }
    let mut w = World::new(level, seed, params);
    let dt = Params::default().step_yr;
    let steps = (myr * 1e6 / dt) as usize;
    let from = steps - steps / 5;
    let (mut n, mut mean) = (0.0, [0.0f64; 7]);
    let t0 = std::time::Instant::now();
    for s in 1..=steps {
        w.step(dt);
        if s >= from && s % 10 == 0 {
            let x = sample(&w);
            n += 1.0;
            for (m, v) in mean.iter_mut().zip([x.temp_c, x.o2_bar, x.ice_sea_level_m, x.ice_area_pct, x.land_pct, x.kinds as f64, x.orders as f64]) {
                *m += v;
            }
        }
    }
    let end = sample(&w);
    let line = |tag: &str, v: [f64; 7]| {
        println!(
            "{tag} seed {seed} {myr} Myr: T {:.2} C  O2 {:.4} bar  ice {:.2} m sea-level ({:.2}% of area)  land {:.2}%  kinds {:.1}  orders {:.1}",
            v[0], v[1], v[2], v[3], v[4], v[5], v[6]
        )
    };
    line("end ", [end.temp_c, end.o2_bar, end.ice_sea_level_m, end.ice_area_pct, end.land_pct, end.kinds as f64, end.orders as f64]);
    line("mean", mean.map(|m| m / n));
    println!("wall {:.0} s, {} leaves", t0.elapsed().as_secs_f64(), w.space.len());
}
