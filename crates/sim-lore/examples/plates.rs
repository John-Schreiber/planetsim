//! Render specimen plates for a world's most abundant lineages, one of each
//! kind (microbe, producer, animal) first, as PNGs in `out/plates/`.
//!
//!   cargo run --release -p sim-lore --example plates -- [level] [seed] [myr] [count]

use sim::evolution::Energy;
use sim::{Params, World};
use sim_lore::PlateExt;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(4);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let myr: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(60.0);
    let count: usize = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(9);
    let mut world = World::new(level, seed, Params::default());
    for _ in 0..(myr * 10.0).round() as usize {
        world.step(1e5);
    }
    let life = &world.life;
    let mut ranked: Vec<_> = life.lineages.iter().collect();
    ranked.sort_by(|a, b| b.biomass.total_cmp(&a.biomass));
    // A spread of kinds first, then the most abundant.
    let mut chosen = Vec::new();
    let kinds: [&dyn Fn(&&sim::evolution::Lineage) -> bool; 5] = [
        &|l| l.has(sim::evolution::innov::EYES) && l.has(sim::evolution::innov::MULTICELLULAR),
        &|l| !l.has(sim::evolution::innov::MULTICELLULAR),
        &|l| l.has(sim::evolution::innov::MULTICELLULAR) && l.energy == Energy::Photo,
        &|l| l.has(sim::evolution::innov::MULTICELLULAR) && l.energy != Energy::Photo && l.has(sim::evolution::innov::HARD_PARTS),
        &|l| l.has(sim::evolution::innov::MULTICELLULAR) && l.energy != Energy::Photo,
    ];
    for k in kinds {
        if let Some(l) = ranked.iter().find(|l| k(l) && !chosen.iter().any(|c: &&&sim::evolution::Lineage| c.node == l.node)) {
            chosen.push(l);
        }
    }
    for l in &ranked {
        if chosen.len() >= count {
            break;
        }
        if !chosen.iter().any(|c| c.node == l.node) {
            chosen.push(l);
        }
    }
    std::fs::create_dir_all("out/plates").expect("out/plates");
    for l in chosen {
        let t = std::time::Instant::now();
        let p = life.plate(l, 256);
        let path = format!("out/plates/{}.png", l.name.replace(' ', "_"));
        image::save_buffer(&path, &p.rgba, 256, 256, image::ColorType::Rgba8).expect("png");
        println!("{path}  ({:.0} ms)  {}", t.elapsed().as_secs_f64() * 1e3, life.describe(l));
    }
}
