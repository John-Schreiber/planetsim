//! Stands in a seeded world: how many regions are forest, savanna,
//! grassland and so on, and each stand-forming lineage's words and habitus,
//! to review the words → look mapping without the app
//! (docs/deprecated/procedural-vegetation.md, part A).
//!
//!   cargo run --profile fast -p sim-lore --example stands -- [level] [seed] [myr]

use std::collections::BTreeMap;

use sim::{Params, World};
use sim_lore::look::{LookExt, Looks};
use sim_lore::stand::StandExt;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(4);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let myr: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(30.0);
    let mut world = World::new(level, seed, Params::default());
    for _ in 0..(myr * 10.0) as usize {
        world.step(1e5);
    }
    let life = &world.life;
    let stands = life.stands(&mut Looks::new());
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for s in &stands.regions {
        *kinds.entry(format!("{:?}", s.kind)).or_default() += 1;
    }
    println!("{myr} Myr, {} regions: {kinds:?}", stands.regions.len());
    let mut users = vec![0usize; stands.habitus.len()];
    for s in &stands.regions {
        for i in [s.canopy, s.ground, s.climber].into_iter().flatten() {
            users[i as usize] += 1;
        }
    }
    println!(
        "\n{:<32} {:<8} {:>6} {:>5} {:>5} {:>5} {:>5} {:>5} {:>5} {:>5} {:>7}  words (regions)",
        "lineage", "layer", "h m", "crown", "open", "space", "clump", "blade", "gloss", "rough", "colour"
    );
    for (i, h) in stands.habitus.iter().enumerate() {
        let l = life.lineages.iter().find(|l| l.node == h.node).expect("living");
        let words: Vec<&str> = life.look(l).words().map(|a| a.m.as_str()).collect();
        let hex = |c: [f32; 3]| format!("#{:02x}{:02x}{:02x}", (c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8);
        println!(
            "{:<32} {:<8} {:>6.2} {:>5.2} {:>5.2} {:>5.2} {:>5.2} {:>5.2} {:>5.2} {:>5.2} {}  {} ({})",
            l.name,
            format!("{:?}", h.layer),
            h.height,
            h.crown,
            h.openness,
            h.spacing,
            h.clumping,
            h.blade,
            h.gloss,
            h.rough,
            hex(h.colour),
            words.join(" "),
            users[i]
        );
    }
}
