//! A world's specimen plates, one per genus: make a planet, ask the shipped
//! rules for its traits and body plans as the app does (rules/life.luau,
//! rules/bodies.luau), run it, and save a contact sheet of the most abundant
//! genera to `out/world_plates_<seed>.png`, listing each one's body plan
//! and marks.
//!
//!   cargo run --profile fast -p rules --example world_plates -- [level] [seed] [myr] [count]

use std::path::Path;

use sim::plate::PlateExt;
use sim::world::{Params, World};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(4);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let myr: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(200.0);
    let count: usize = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(24);
    let mut world = World::new(level, seed, Params::default());
    let rules = rules::Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
    if let Some(e) = &rules.error {
        panic!("rules: {e}");
    }
    let rows: Vec<sim::traits::TraitRow> =
        rules.generate("traits", &world.life_context(16), world.seed as u64 ^ 0x7ea1_7500).expect("rules.traits").unwrap_or_default();
    let mut notes = world.add_generated_traits(&rows);
    let bodies: sim::bodies::WorldBodies =
        rules.generate("bodies", &world.body_context(6), world.seed as u64 ^ 0xb0d1_e500).expect("rules.bodies").unwrap_or_default();
    notes.extend(world.add_bodies(bodies));
    for n in notes {
        println!("note: {n}");
    }
    println!("this world's own body plans:");
    for p in &world.life.bodies {
        let params: Vec<String> = p.params.iter().map(|(k, r)| format!("{k} {:.2}–{:.2}", r[0], r[1])).collect();
        println!("  {:<24} {:<10} {:<5} any {:?} marks {:?}  {}", p.name, p.frame, p.habitat.as_deref().unwrap_or("any"), p.any, p.marks, params.join(", "));
    }
    for m in &world.life.body_marks {
        println!("  mark {:<10} for {}", m.mark, m.trait_slug);
    }
    for _ in 0..(myr * 10.0).round() as usize {
        world.step(1e5);
    }
    let life = &world.life;
    let mut ranked: Vec<_> = life.lineages.iter().collect();
    ranked.sort_by(|a, b| b.biomass.total_cmp(&a.biomass));
    let mut genera = Vec::new();
    for l in ranked {
        if !genera.iter().any(|g: &&sim::evolution::Lineage| g.genus == l.genus) {
            genera.push(l);
        }
    }
    let shown: Vec<_> = genera.iter().take(count).collect();
    let (px, cols) = (192usize, 6usize);
    let rows_n = shown.len().div_ceil(cols).max(1);
    let mut sheet = vec![255u8; px * cols * px * rows_n * 4];
    let mut frames = std::collections::BTreeMap::<&str, usize>::new();
    println!("\n{} genera alive; plates of {}:", genera.len(), shown.len());
    for (i, l) in shown.iter().enumerate() {
        let (_, genus_seed, drawn) = life.plate_seeds(l);
        let chosen = life.choose_body(&drawn, genus_seed);
        let marks = life.marks_for(&drawn, chosen.plan);
        *frames.entry(chosen.frame.name).or_default() += 1;
        println!("  {:2}  {:<28} {:<26} {:<10} {}", i + 1, l.name, chosen.plan.map_or("(default)", |p| p.name.as_str()), chosen.frame.name, marks.join(" "));
        let p = life.plate(l, px);
        let (r0, c0) = (i / cols, i % cols);
        for y in 0..px {
            let src = &p.rgba[y * px * 4..(y + 1) * px * 4];
            let at = ((r0 * px + y) * px * cols + c0 * px) * 4;
            sheet[at..at + px * 4].copy_from_slice(src);
        }
    }
    let all: Vec<_> = genera.iter().map(|l| {
        let (_, gs, d) = life.plate_seeds(l);
        life.choose_body(&d, gs).frame.name
    }).collect();
    let mut every = std::collections::BTreeMap::<&str, usize>::new();
    for f in all {
        *every.entry(f).or_default() += 1;
    }
    println!("\nframes over all {} genera: {every:?}", genera.len());
    std::fs::create_dir_all("out").expect("out");
    let path = format!("out/world_plates_{seed}.png");
    image::save_buffer(&path, &sheet, (px * cols) as u32, (px * rows_n) as u32, image::ColorType::Rgba8).expect("png");
    println!("wrote {path}");
}
