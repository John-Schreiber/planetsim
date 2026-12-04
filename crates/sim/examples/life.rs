//! Watch life evolve: totals, air and climate over time, then the event log
//! and the most abundant lineages.
//!
//!   cargo run --release -p sim --example life -- [level] [seed] [myr] [key=value ...]

use sim::evolution::Energy;
use sim::{Params, World};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let myr: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(200.0);
    let mut params = Params::default();
    for kv in args.iter().skip(4) {
        let (k, v) = kv.split_once('=').expect("key=value");
        let v: f64 = v.parse().expect("number");
        params.set_knob(k, v).unwrap_or_else(|e| panic!("{k}: {e:?}"));
    }
    let start = std::time::Instant::now();
    let mut world = World::new(level, seed, params);
    let dt = 1e5;
    let steps = (myr * 1e6 / dt) as usize;
    let report_every = (steps / 20).max(1);
    println!(
        "{:>7} {:>5} {:>6} {:>6} {:>7} {:>7} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>5} {:>5}",
        "Myr", "T C", "O2 bar", "CH4ppm", "CO2ppm", "biomass", "land", "oxy", "shell", "wood", "coal", "fire", "tools", "alive", "found"
    );
    for s in 0..=steps {
        if s % report_every == 0 {
            let t = world.life.totals;
            let c = &world.params.climate;
            println!(
                "{:7.1} {:5.1} {:6.3} {:6.1} {:7.0} {:7.4} {:6.4} {:6.4} {:6.4} {:6.4} {:6.4} {:6.4} {:6.4} {:5} {:5}",
                world.time_yr / 1e6,
                world.climate.global_mean_c,
                c.o2_bar,
                c.ch4_ppm(),
                c.co2_ppm(),
                t.biomass,
                t.land_biomass,
                t.oxygenic,
                t.shells,
                t.wood,
                t.coal,
                t.fire,
                t.tool_users,
                t.alive,
                t.discovered
            );
        }
        if s < steps {
            world.step(dt);
        }
    }
    let t = world.timings;
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0 / steps.max(1) as f64;
    println!(
        "\nwall {:.1} s; per step ms: crust {:.2} surface {:.2} isostasy {:.2} tectonics {:.2} climate {:.2} life {:.2} routing {:.2}",
        start.elapsed().as_secs_f64(),
        ms(t.crust),
        ms(t.surface),
        ms(t.isostasy),
        ms(t.tectonics),
        ms(t.climate),
        ms(t.life),
        ms(t.routing)
    );
    let ct = world.climate_grid.climate.timings;
    let names = ["energy", "terrain", "circulation", "gyres", "ocean", "moisture", "veg+dust"];
    let total: f64 = ct.iter().map(|d| d.as_secs_f64()).sum();
    print!("climate (coarse mesh) share:");
    for (n, d) in names.iter().zip(ct) {
        print!("  {n} {:.0}%", 100.0 * d.as_secs_f64() / total.max(1e-12));
    }
    println!();
    println!("\nevents:");
    for e in &world.life.events {
        println!("  {:7.1} Myr  {}", e.time_myr, e.text);
    }
    let mut ranked: Vec<_> = world.life.lineages.iter().collect();
    ranked.sort_by(|a, b| b.biomass.total_cmp(&a.biomass));
    println!("\nmost abundant of {} lineages ({} ever):", ranked.len(), world.life.tree.len());
    for l in ranked.iter().take(15) {
        let regions = l.pop.iter().filter(|&&x| x > 1e-3).count();
        println!(
            "  {:8.5}  {:>4} regions  T {:5.1}±{:4.1}  10^{:5.1} kg  {:?}/{:?}  {}",
            l.biomass,
            regions,
            l.t_opt,
            l.t_tol,
            l.size,
            l.habitat,
            l.energy,
            world.life.describe(l)
        );
    }
    let mut sizes: Vec<f64> =
        ranked.iter().filter(|l| l.has(sim::evolution::innov::MULTICELLULAR)).map(|l| l.size).collect();
    sizes.sort_by(f64::total_cmp);
    if let (Some(lo), Some(hi)) = (sizes.first(), sizes.last()) {
        println!(
            "  {} many-celled lineages, body mass 10^{lo:.1} to 10^{hi:.1} kg (median 10^{:.1})",
            sizes.len(),
            sizes[sizes.len() / 2]
        );
    }
    let producers = ranked.iter().filter(|l| l.energy != Energy::Hetero).count();
    println!("  producers {producers}, consumers {}", ranked.len() - producers);

    let life = &world.life;
    println!("\nmilestones ({} of {}):", life.reached.len(), sim::milestones::MILESTONES.len());
    for m in sim::milestones::MILESTONES {
        match life.reached_at(m.key) {
            Some(r) => println!("  {:7.1} Myr  {}", r.time_myr, m.title),
            None => println!("        ?      {}", m.title),
        }
    }
    println!("\nfield guide:");
    for l in ranked.iter().take(3) {
        println!("\n{}", life.field_guide(l).text());
    }
    if let Some(l) = ranked.iter().skip(3).find(|l| l.energy == Energy::Hetero) {
        println!("\n{}", life.field_guide(l).text());
    }
    println!("\neras:");
    for e in life.eras.iter().chain(std::iter::once(&life.current_era())) {
        println!("  {:7.1}–{:7.1} Myr  {}  ({})", e.start_myr, e.end_myr, e.name, e.etymology);
    }
}
