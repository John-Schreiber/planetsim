//! The ground on a generated planet (docs/deprecated/globe-surface-texture.md §2):
//! the ranges of the inputs `sim::ground` reads, the composition it derives,
//! and a map of the derived colour.
//!
//!   cargo ex ground -- [level] [seed] [myr]
//!   cargo ex ground -- world.psnap 1 0        (a saved world, as it is)
//!
//! Writes `out/ground/colour.png` (the composition colour, land only) and
//! `out/ground/terrain.png` (today's Terrain map, for comparison).

use sim::dmath::DetMath;
use sim::{Params, World};

fn quantiles(name: &str, mut v: Vec<f64>) {
    if v.is_empty() {
        return;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let q = |p: f64| v[((v.len() - 1) as f64 * p) as usize];
    println!(
        "{name:<14} p1 {:>10.3e}  p10 {:>10.3e}  p50 {:>10.3e}  p90 {:>10.3e}  p99 {:>10.3e}",
        q(0.01),
        q(0.1),
        q(0.5),
        q(0.9),
        q(0.99)
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(6);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let myr: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(20.0);
    let mut world = match args.get(1) {
        Some(path) if path.ends_with(".psnap") => World::load(path).expect("load the saved world"),
        _ => World::new(level, seed, Params::default()),
    };
    for _ in 0..(myr * 10.0) as usize {
        world.step(1e5);
    }
    let sea = world.params.sea_level_m;
    let land: Vec<usize> = (0..world.space.len()).filter(|&i| world.elevation()[i] > sea).collect();
    println!("{} land cells of {} at {:.0} Myr (level {level}, seed {seed})", land.len(), world.space.len(), world.time_yr / 1e6);
    let of = |f: &dyn Fn(usize) -> f64| land.iter().map(|&i| f(i)).collect::<Vec<_>>();
    println!("-- inputs (land) --");
    quantiles("height m", of(&|i| world.elevation()[i] - sea));
    quantiles("uplift m/yr", of(&|i| world.uplift()[i]));
    quantiles("tectonic_m", of(&|i| world.crust.tectonic_m[i]));
    quantiles("surf_load m", of(&|i| world.surface_load()[i]));
    quantiles("precip m/yr", of(&|i| world.climate.precip_m_yr[i]));
    quantiles("temp C", of(&|i| world.climate.temperature_c[i]));
    quantiles("vegetation", of(&|i| world.climate.vegetation[i]));
    quantiles("slope", of(&|i| sim::ground::slope(&world, i)));

    let g: Vec<_> = land.iter().map(|&i| sim::ground::cell_ground(&world, i)).collect();
    println!("-- outputs (land) --");
    let gq = |name: &str, f: &dyn Fn(&sim::ground::CellGround) -> f64| quantiles(name, g.iter().map(f).collect());
    gq("quartz", &|g| g.comp.quartz);
    gq("feldspar", &|g| g.comp.feldspar);
    gq("clay", &|g| g.comp.clay);
    gq("carbonate", &|g| g.comp.carbonate);
    gq("mafic", &|g| g.comp.mafic);
    gq("evaporite", &|g| g.comp.evaporite);
    gq("fe", &|g| g.comp.fe);
    gq("ox", &|g| g.comp.ox);
    gq("corg", &|g| g.comp.corg);
    gq("cover", &|g| g.cover);
    gq("wetness", &|g| g.wetness);
    gq("grain", &|g| g.grain);
    gq("ridge", &|g| g.ridge);
    gq("rockiness", &|g| g.rockiness);
    gq("age", &|g| g.age);
    gq("erosion", &|g| g.erosion);
    gq("leaching", &|g| g.leaching);
    gq("mineral sum", &|g| {
        let c = &g.comp;
        c.quartz + c.feldspar + c.clay + c.carbonate + c.mafic + c.evaporite
    });

    // How the ground is named across the land (sim::ground::describe).
    let mut names: std::collections::BTreeMap<String, usize> = Default::default();
    for &i in &land {
        *names.entry(sim::ground::describe(&world, i)).or_default() += 1;
    }
    let mut names: Vec<_> = names.into_iter().collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.1));
    println!("-- names (land cells) --");
    for (n, k) in &names {
        println!("{:>6.1}%  {n}", 100.0 * *k as f64 / land.len() as f64);
    }

    // Best of 20, as the app calls them once per world frame.
    let best = |what: &str, f: &dyn Fn() -> usize| {
        let ms = (0..20).map(|_| {
            let t = std::time::Instant::now();
            std::hint::black_box(f());
            t.elapsed().as_secs_f64() * 1e3
        });
        println!(
            "{what}: {:.2} ms, {} cells",
            ms.fold(f64::MAX, f64::min),
            world.space.len()
        );
    };
    let blend = sim::ground::BedrockBlend {
        radius_km: 300.0,
        softness: 0.1,
    };
    let all = sim::ground::ground_cells(&world);
    best("ground_cells", &|| sim::ground::ground_cells(&world).len());
    best("ground_cells_blended (300 km, 0.1)", &|| {
        sim::ground::ground_cells_blended(&world, &blend).len()
    });
    best("cell_colors_with", &|| {
        sim::render::cell_colors_with(&world, sim::render::Layer::Terrain, &all).len()
    });

    // The near-field detail's inputs on land (what the app packs per cell):
    // the recipe word (ridge, rock, age, erode) and the sub-cell roughness.
    let recipe: Vec<[f32; 4]> = land.iter().map(|&i| sim::ground::ground_words(&all[i])[3]).collect();
    for (k, name) in ["recipe ridge", "recipe rock", "recipe age", "recipe erode"].iter().enumerate() {
        quantiles(name, recipe.iter().map(|r| r[k] as f64).collect());
    }
    let above: Vec<f32> = world.elevation().iter().map(|&h| (h - sea) as f32).collect();
    let rough = sim::detail::cell_roughness(&world.space, &above);
    quantiles("roughness m", land.iter().map(|&i| rough[i] as f64).collect());
    quantiles("height m", land.iter().map(|&i| above[i] as f64).collect());

    // Maps: nearest cell per pixel, land only.
    let (w, h) = (1024usize, 512usize);
    let dir = std::path::Path::new("out/ground");
    std::fs::create_dir_all(dir).expect("create out/ground");
    let colour: Vec<[f64; 3]> = (0..world.space.len())
        .map(|i| if world.elevation()[i] > sea { sim::ground::cell_ground(&world, i).comp.colour() } else { [20.0, 30.0, 50.0] })
        .collect();
    let mut px = vec![0u8; w * h * 3];
    for y in 0..h {
        let lat = std::f64::consts::FRAC_PI_2 - (y as f64 + 0.5) / h as f64 * std::f64::consts::PI;
        for x in 0..w {
            let lon = (x as f64 + 0.5) / w as f64 * std::f64::consts::TAU - std::f64::consts::PI;
            let p = [lat.cos_d() * lon.cos_d(), lat.cos_d() * lon.sin_d(), lat.sin_d()];
            let c = world.space.locate(p) as usize;
            for k in 0..3 {
                px[(y * w + x) * 3 + k] = colour[c][k].clamp(0.0, 255.0) as u8;
            }
        }
    }
    image::RgbImage::from_raw(w as u32, h as u32, px).expect("size").save(dir.join("colour.png")).expect("write png");
    let old = sim::render::equirect(&world, w, h, sim::render::Layer::Terrain);
    image::RgbImage::from_raw(w as u32, h as u32, old).expect("size").save(dir.join("terrain.png")).expect("write png");
    println!("wrote {}", dir.display());
}
