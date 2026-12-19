//! Time the world's step by phase, after a warm-up.
//!
//!   cargo run --release -p sim --example profile -- [level] [steps] [start] [key=value ...]
//!
//! `start`: 0 lifeless, 1 primordial, 2 modern (default 2).
//!
//! `PROFILE_AGE_MYR=<myr>` profiles an aged world instead of a fresh one:
//! the world is run that long first and saved to
//! `out/profile/world-L{level}-S1-{myr}.psnap`, which later runs load (so a
//! before/after comparison starts from the same state; delete the file
//! after a change to the world's saved layout).

use std::time::Instant;

use sim::{Params, World};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let level: u32 = args.first().and_then(|s| s.parse().ok()).unwrap_or(6);
    let steps: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(30);
    let mut p = Params::default();
    if let Some(key) = args.get(2) {
        p.evolution.biosphere = key.clone();
    }
    for kv in args.iter().skip(3) {
        let (k, v) = kv.split_once('=').expect("key=value");
        p.set_knob_text(k, v).unwrap_or_else(|e| panic!("{e}"));
    }
    let refine_spec = std::env::var("PROFILE_REFINE").ok();
    let age_myr: f64 = std::env::var("PROFILE_AGE_MYR").ok().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let mut w = if let Some(spec) = refine_spec {
        // Format: "<rad>:<rounds>" (e.g. "0.35:2" -> level + 2 rounds over a 0.35 rad cap).
        let (rad_s, rounds_s) = spec.split_once(':').expect("PROFILE_REFINE=<rad>:<rounds>");
        let rad: f64 = rad_s.parse().expect("cap radius rad");
        let rounds: u32 = rounds_s.parse().expect("refinement rounds");
        let space = sim::grid::refined_around(level as u8, 1, [0.3, -0.5, 0.6], rad, rounds);
        let fields = World::noise_fields(&space, 1, &p);
        World::assemble(space, fields, 1, p)
    } else if age_myr > 0.0 {
        let path = std::path::PathBuf::from(format!("out/profile/world-L{level}-S1-{age_myr}.psnap"));
        match World::load(&path) {
            Ok(mut w) => {
                eprintln!("loaded {}", path.display());
                // The knobs given apply to the loaded world too.
                for kv in args.iter().skip(3) {
                    let (k, v) = kv.split_once('=').expect("key=value");
                    w.params.set_knob_text(k, v).unwrap_or_else(|e| panic!("{e}"));
                }
                w
            }
            Err(_) => {
                let mut w = World::new(level, 1, p);
                let t = Instant::now();
                for _ in 0..(age_myr * 10.0).round() as usize {
                    w.step(1.0e5);
                }
                eprintln!("aged {age_myr} Myr in {:.0} s", t.elapsed().as_secs_f64());
                std::fs::create_dir_all("out/profile").ok();
                w.save(&path).expect("save the aged world");
                w
            }
        }
    } else {
        World::new(level, 1, p)
    };
    for _ in 0..20 {
        w.step(1.0e5);
    }
    w.timings = Default::default();
    w.climate_grid.climate.timings = Default::default();
    w.plates.tick_seconds = Default::default();
    w.plates.gathered_nodes = 0;
    sim::prof::enable(true);
    let t0 = Instant::now();
    let mut each = Vec::with_capacity(steps);
    for _ in 0..steps {
        let t = Instant::now();
        w.step(1.0e5);
        each.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let total = t0.elapsed().as_secs_f64() * 1000.0 / steps as f64;
    each.sort_by(f64::total_cmp);
    let t = w.timings;
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0 / steps as f64;
    println!(
        "level {level}, {} cells, {} lineages: {total:.1} ms/step\n  crust {:.2}  surface {:.2}  isostasy {:.2}  tectonics {:.2}  climate {:.2}  life {:.2}  routing {:.2}  refine_apply {:.2}",
        w.space.len(),
        w.life.lineages.len(),
        ms(t.crust),
        ms(t.surface),
        ms(t.isostasy),
        ms(t.tectonics),
        ms(t.climate),
        ms(t.life),
        ms(t.routing),
        ms(t.refine_apply)
    );
    println!("  refine: wait {:.2}  plan {:.2}", ms(t.refine_wait), ms(t.refine_plan));
    println!(
        "  step ms: min {:.1}  p50 {:.1}  p90 {:.1}  p99 {:.1}  max {:.1}",
        each[0],
        each[each.len() / 2],
        each[each.len() * 9 / 10],
        each[((each.len() * 99).div_ceil(100)).clamp(1, each.len()) - 1],
        each[each.len() - 1]
    );
    let sp = t.surface_parts;
    println!(
        "  surface parts: prep {:.2}  stream_power {:.2}  deposit {:.2}  dust {:.2}  diffuse {:.2}  threshold {:.2}  regolith {:.2}  impacts {:.2}",
        ms(sp.prep),
        ms(sp.stream_power),
        ms(sp.deposit),
        ms(sp.dust),
        ms(sp.diffuse),
        ms(sp.threshold),
        ms(sp.regolith),
        ms(sp.impacts)
    );
    let ts = w.plates.tick_seconds;
    let tk = |k: usize| ts[k] * 1000.0 / steps as f64;
    println!(
        "  plates tick: thicken {:.2}  scatter {:.2}  slabs {:.2}  motion {:.2}  gather {:.2} (compact {:.2}  bin {:.2}  nodes {:.2}  verdicts {:.2}  apply {:.2})  uplift {:.2}; {} particles for {} leaves, {:.2} of the nodes gathered per tick",
        tk(0),
        tk(1),
        tk(2),
        tk(3),
        tk(4),
        tk(6),
        tk(7),
        tk(8),
        tk(9),
        tk(10),
        tk(5),
        w.plates.particles.alive_count(),
        w.space.len(),
        w.plates.gathered_nodes as f64 / steps as f64 / w.space.len() as f64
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
        "  climate parts: carbon+sea {:.2}  basins {:.2}  regrid {:.2} (seasons {:.2})  water fields {:.2}  fertility {:.2}  cryosphere {:.2} ({} substeps last run)",
        ms(cp.carbon),
        ms(cp.basin),
        ms(cp.grid.saturating_sub(phases)),
        ms(cp.seasons),
        ms(cp.water),
        ms(cp.fertility),
        ms(cp.cryosphere),
        w.cryosphere.substeps
    );
    sim::prof::enable(false);
    for (name, d) in sim::prof::totals() {
        println!("  span {name}: {:.2}", ms(d));
    }
    for (name, n) in sim::prof::counts() {
        println!("  count {name}: {:.0} per step", n as f64 / steps as f64);
    }
}
