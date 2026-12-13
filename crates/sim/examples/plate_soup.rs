//! Land fraction and plate coherence over time, with flat maps.
//!
//!   cargo ex plate_soup -- [level] [seed] [myr,myr,...] [out_dir] [key=value ...]
//!
//! At each time prints the land fraction, the plates that own leaves, the
//! connected pieces they make (edge neighbours, same plate), the share of
//! the sphere in pieces smaller than 1% of it, and writes
//! `<out>/<seed>-<myr>-{plates,terrain,life}.png`.

use sim::render::Layer;
use sim::{Params, World};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(7);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let times: Vec<f64> = args.get(3).map(|s| s.split(',').map(|t| t.parse().unwrap()).collect()).unwrap_or(vec![0.0, 100.0, 500.0]);
    let dir = std::path::PathBuf::from(args.get(4).cloned().unwrap_or_else(|| "out/plate_soup".into()));
    std::fs::create_dir_all(&dir).expect("create output dir");
    let mut p = Params::default();
    for kv in args.iter().skip(5) {
        let (k, v) = kv.split_once('=').expect("key=value");
        p.set_knob_text(k, v).unwrap_or_else(|e| panic!("{e}"));
    }
    let mut w = World::new(level, seed, p);
    let mut now = 0.0;
    for &t in &times {
        while now + 1e-9 < t {
            w.tick();
            now += w.params.step_yr / 1e6;
        }
        report(&w, seed, t, &dir);
    }
}

fn report(w: &World, seed: u32, t: f64, dir: &std::path::Path) {
    let n = w.space.len();
    let sea = w.params.sea_level_m;
    let area: f64 = (0..n).map(|i| w.space.area(i)).sum();
    let land: f64 = (0..n).filter(|&i| w.elevation()[i] > sea).map(|i| w.space.area(i)).sum::<f64>() / area;
    let plate = &w.plates.plate;
    let mut piece = vec![u32::MAX; n];
    let mut sizes: Vec<f64> = Vec::new();
    let mut stack = Vec::new();
    for s in 0..n {
        if piece[s] != u32::MAX {
            continue;
        }
        let id = sizes.len() as u32;
        let mut a = 0.0;
        piece[s] = id;
        stack.push(s);
        while let Some(i) = stack.pop() {
            a += w.space.area(i);
            for j in w.space.adjacent(i) {
                if piece[j] == u32::MAX && plate[j] == plate[i] {
                    piece[j] = id;
                    stack.push(j);
                }
            }
        }
        sizes.push(a / area);
    }
    let mut owners = plate.to_vec();
    owners.sort();
    owners.dedup();
    let small: f64 = sizes.iter().filter(|&&a| a < 0.01).sum();
    let tiny = sizes.iter().filter(|&&a| a < 0.001).count();
    let mut boundary = 0usize;
    for i in 0..n {
        if w.space.adjacent(i).any(|j| plate[j] != plate[i]) {
            boundary += 1;
        }
    }
    println!(
        "seed {seed} t {t:>5} Myr: land {:.3} sea_level {:.0} m, {} plates own leaves, {} pieces ({} < 0.1%), {:.3} of sphere in pieces < 1%, boundary leaves {:.3}",
        land,
        sea,
        owners.len(),
        sizes.len(),
        tiny,
        small,
        boundary as f64 / n as f64
    );
    let t2 = &w.plates;
    let th = w.field("core:crust_thickness").unwrap();
    let cont: Vec<usize> = (0..n).filter(|&i| t2.continental[i]).collect();
    let ca: f64 = cont.iter().map(|&i| w.space.area(i)).sum();
    let vol: f64 = cont.iter().map(|&i| w.space.area(i) * th[i]).sum::<f64>();
    let mut ths: Vec<f64> = cont.iter().map(|&i| th[i]).collect();
    ths.sort_by(f64::total_cmp);
    let cont_land: f64 = cont.iter().filter(|&&i| w.elevation()[i] > sea).map(|&i| w.space.area(i)).sum::<f64>() / ca.max(1e-9);
    println!(
        "    continental volume {:.4e} (area-weighted mean {:.1} km, p50 {:.1}, p90 {:.1}, max {:.1}); continent above sea {:.3}",
        vol / area,
        vol / ca / 1000.0,
        ths[ths.len() / 2] / 1000.0,
        ths[ths.len() * 9 / 10] / 1000.0,
        ths[ths.len() - 1] / 1000.0,
        cont_land
    );
    println!(
        "    continental {:.3}  collision {}  gap {}  arc {}  erosion {}  hidden_folded {}  fragments_merged {}",
        t2.continental_fraction(&w.space),
        t2.crust_lost_collision,
        t2.crust_lost_gap,
        t2.crust_gained_arc,
        t2.crust_lost_erosion,
        t2.hidden_folded,
        t2.fragments_merged
    );
    for (layer, name) in [(Layer::Plates, "plates"), (Layer::Terrain, "terrain"), (Layer::Life, "life")] {
        let (wd, h) = (1024usize, 512usize);
        let px = sim::render::equirect(w, wd, h, layer);
        image::RgbImage::from_raw(wd as u32, h as u32, px).expect("size").save(dir.join(format!("{seed}-{t}-{name}.png"))).expect("write png");
    }
}
