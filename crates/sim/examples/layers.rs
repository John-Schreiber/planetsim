//! Every map layer of one planet, for comparing colours before and after a
//! palette change (docs/deprecated/data-tables.md: "a before/after screenshot of
//! each map layer"). The flat map and the globe's cell colours are pure
//! CPU, so two runs of the same build are byte-identical.
//!
//!   cargo ex layers -- [level] [seed] [myr] [out_dir]
//!
//! Writes <out_dir>/<layer>.png (flat map), <layer>.cells (the globe's cell
//! colours, raw f32) and legend.txt (every layer's legend).

use sim::render::Layer;
use sim::{Params, World};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let myr: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(20.0);
    let dir = std::path::PathBuf::from(args.get(4).cloned().unwrap_or_else(|| "out/layers".into()));
    std::fs::create_dir_all(&dir).expect("create output dir");
    let mut world = World::new(level, seed, Params::default());
    for _ in 0..(myr * 10.0) as usize {
        world.step(1e5);
    }
    let layers = [Layer::Terrain, Layer::Precipitation, Layer::Temperature, Layer::Plates, Layer::Fertility, Layer::Coast, Layer::Life];
    let mut legends = String::new();
    for layer in layers {
        let name = format!("{layer:?}").to_lowercase();
        let (w, h) = (1024usize, 512usize);
        let px = sim::render::equirect(&world, w, h, layer);
        image::RgbImage::from_raw(w as u32, h as u32, px).expect("size").save(dir.join(format!("{name}.png"))).expect("write png");
        let cells: Vec<u8> = sim::render::cell_colors(&world, layer).iter().flat_map(|c| c.iter().flat_map(|x| x.to_le_bytes())).collect();
        std::fs::write(dir.join(format!("{name}.cells")), cells).expect("write cells");
        legends += &format!("{:#?}\n", sim::render::legend(layer));
    }
    std::fs::write(dir.join("legend.txt"), legends).expect("write legend");
    println!("wrote {}", dir.display());
}
