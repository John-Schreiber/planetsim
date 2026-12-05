//! A world with its own traits: make a planet, ask the shipped rules
//! (rules/life.luau) for its traits as the app does, run it, and show
//! which traits carry the living world.
//!
//!   cargo run --profile fast -p rules --example world_life -- [level] [seed] [myr] [key=value ...]

use std::path::Path;

use sim::world::{Params, World};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let myr: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(200.0);
    let mut params = Params::default();
    for kv in args.iter().skip(4) {
        let (k, v) = kv.split_once('=').expect("key=value");
        params.set_knob_text(k, v).unwrap_or_else(|e| panic!("{e}"));
    }
    let mut world = World::new(level, seed, params);
    let rules = rules::Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
    if let Some(e) = &rules.error {
        panic!("rules: {e}");
    }
    let ctx = world.life_context(16);
    let rows: Vec<sim::traits::TraitRow> =
        rules.generate("traits", &ctx, world.seed as u64 ^ 0x7ea1_7500).expect("rules.traits").unwrap_or_default();
    for note in world.add_generated_traits(&rows) {
        println!("note: {note}");
    }
    println!("this world's own traits:");
    for t in &world.life.generated {
        let fx: Vec<String> = t.channels.iter().map(|c| format!("{} {:+.2}{}", c.kind.name(), c.k, c.signal.map(|s| format!("·{}", s.name())).unwrap_or_default())).collect();
        println!("  {:<40} upkeep {:.3}  rarity {:.2}  {}", t.name, t.upkeep, t.rarity, fx.join(", "));
        println!("    {}", t.note);
    }
    let dt = 1e5;
    let steps = (myr * 1e6 / dt) as usize;
    for s in 0..steps {
        world.step(dt);
        if (s + 1) % (steps / 5).max(1) == 0 {
            let t = world.life.totals;
            println!("{:7.1} Myr  biomass {:.3}  land {:.3}  alive {:>3}  traits found {:>2} of {}", world.time_yr / 1e6, t.biomass, t.land_biomass, t.alive, t.discovered, world.life.table().len());
        }
    }
    let table = world.life.table();
    let total: f64 = world.life.lineages.iter().map(|l| l.biomass).sum::<f64>().max(1e-12);
    println!("\nthis world's own traits now:");
    for (k, t) in table.iter().enumerate().filter(|(_, t)| t.generated) {
        let with: Vec<_> = world.life.lineages.iter().filter(|l| l.has(k)).collect();
        let share = (with.iter().map(|l| l.biomass).sum::<f64>() / total).max(0.0);
        let first = world.life.events.iter().find(|e| e.text.contains(&format!("evolved {}", t.name)));
        println!(
            "  {:<40} {:5.1} % of biomass, {:>3} lineages, {} origin(s){}",
            t.name,
            100.0 * share,
            with.len(),
            world.life.origins[k],
            first.map(|e| format!(", first at {:.1} Myr", e.time_myr)).unwrap_or_default()
        );
    }
    println!("\nevents with this world's traits:");
    for e in world.life.events.iter().filter(|e| table.iter().any(|t| t.generated && e.text.contains(&t.name))).take(12) {
        println!("  {:7.1} Myr  {}", e.time_myr, e.text);
    }
}
