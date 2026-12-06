//! Every body plan in data/bodies.toml drawn once, on a lineage given the
//! traits and habitat the plan asks for, with every mark its traits bring:
//! a contact sheet at `out/plate_gallery.png` for checking the drawings.
//!
//!   cargo run --profile fast -p sim-lore --example plate_gallery -- [extra mark ...]
//!
//! Extra marks (e.g. `wings stripes school`) are drawn on every plate.

use sim::bodies::{Chosen, Kind, frame, plans};
use sim::evolution::{Energy, Habitat};
use sim::{Params, World};
use sim_lore::PlateExt;

fn main() {
    let extra: Vec<String> = std::env::args().skip(1).collect();
    let mut world = World::new(3, 1, Params::default());
    let base = world.life.lineages[0].clone();
    let table: Vec<String> = world.life.table().iter().map(|t| t.slug.clone()).collect();
    let pos = |s: &str| table.iter().position(|t| t == s).unwrap_or_else(|| panic!("no trait {s}"));
    let (px, cols) = (192usize, 8usize);
    let list = plans();
    let rows = list.len().div_ceil(cols);
    let mut sheet = vec![255u8; px * cols * px * rows * 4];
    world.life.bodies.clear();
    for (i, p) in list.iter().enumerate() {
        let mut l = base.clone();
        l.node = 1000 + i as u32;
        l.genus = 500 + i as u32;
        l.converged = None;
        l.innov = 0;
        let mut add = |s: &str| l.innov |= 1u128 << pos(s);
        match p.kind {
            Kind::Microbe => {}
            Kind::Producer => {
                add("respiration");
                add("multicellularity");
                add("photosynthesis");
            }
            Kind::Animal => {
                add("respiration");
                add("multicellularity");
            }
        }
        for s in p.requires.iter().chain(p.any.first()) {
            add(s);
        }
        l.energy = match p.kind {
            Kind::Producer => Energy::Photo,
            _ => Energy::Hetero,
        };
        l.habitat = match p.habitat.as_deref() {
            Some("sea") => Habitat::Sea,
            Some("land") => Habitat::Land,
            _ => if i % 2 == 0 { Habitat::Sea } else { Habitat::Land },
        };
        for (k, r) in &p.form {
            let a = (k.as_bytes()[0] - b'a') as usize;
            l.form[a] = 0.5 * (r[0] + r[1]);
        }
        let mut plan = p.clone();
        plan.marks.extend(extra.iter().cloned());
        let chosen = Chosen { plan: Some(&plan), frame: frame(&p.frame).expect("frame") };
        let marks = world.life.marks_for(&l, Some(&plan));
        println!("{:2}  {:<26} {:<10} {:?}  {}", i + 1, p.name, p.frame, l.habitat, marks.join(" "));
        let img = world.life.plate_as(&l, chosen, px);
        let (r0, c0) = (i / cols, i % cols);
        for y in 0..px {
            let at = ((r0 * px + y) * px * cols + c0 * px) * 4;
            sheet[at..at + px * 4].copy_from_slice(&img.rgba[y * px * 4..(y + 1) * px * 4]);
        }
    }
    std::fs::create_dir_all("out").expect("out");
    image::save_buffer("out/plate_gallery.png", &sheet, (px * cols) as u32, (px * rows) as u32, image::ColorType::Rgba8).expect("png");
    println!("wrote out/plate_gallery.png");
}
