//! Time the world's step by phase, after a warm-up.
//!
//!   cargo run --release -p sim --example profile -- [level] [steps] [start] [key=value ...]
//!
//! `start`: 0 lifeless, 1 primordial, 2 modern (default 2).

use std::time::Instant;

use sim::{Params, World};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let level: u32 = args.first().and_then(|s| s.parse().ok()).unwrap_or(6);
    let steps: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(30);
    let start: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(2);
    let mut p = Params::default();
    p.evolution.start = start;
    for kv in args.iter().skip(3) {
        let (k, v) = kv.split_once('=').expect("key=value");
        p.set_knob_text(k, v).unwrap_or_else(|e| panic!("{e}"));
    }
    let mut w = World::new(level, 1, p);
    for _ in 0..20 {
        w.step(1.0e5);
    }
    w.timings = Default::default();
    w.climate_grid.climate.timings = Default::default();
    let t0 = Instant::now();
    for _ in 0..steps {
        w.step(1.0e5);
    }
    let total = t0.elapsed().as_secs_f64() * 1000.0 / steps as f64;
    let t = w.timings;
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0 / steps as f64;
    println!(
        "level {level}, {} cells, {} lineages: {total:.1} ms/step\n  crust {:.2}  surface {:.2}  isostasy {:.2}  tectonics {:.2}  climate {:.2}  life {:.2}  routing {:.2}",
        w.mesh.len(),
        w.life.lineages.len(),
        ms(t.crust),
        ms(t.surface),
        ms(t.isostasy),
        ms(t.tectonics),
        ms(t.climate),
        ms(t.life),
        ms(t.routing)
    );
    let c = w.climate_grid.climate.timings;
    println!(
        "  climate: energy {:.2}  terrain {:.2}  circulation {:.2}  gyres {:.2}  ocean {:.2}  moisture {:.2}  vegetation+dust {:.2}",
        ms(c[0]),
        ms(c[1]),
        ms(c[2]),
        ms(c[3]),
        ms(c[4]),
        ms(c[5]),
        ms(c[6])
    );
    // The climate total's other parts: the grid's update less
    // `Climate::update`'s phases is the regridding.
    let cp = t.climate_parts;
    let phases: std::time::Duration = c.iter().sum();
    println!(
        "  climate parts: carbon+sea {:.2}  basins {:.2}  regrid {:.2}  water fields {:.2}  fertility {:.2}",
        ms(cp.carbon),
        ms(cp.basin),
        ms(cp.grid.saturating_sub(phases)),
        ms(cp.water),
        ms(cp.fertility)
    );
}
