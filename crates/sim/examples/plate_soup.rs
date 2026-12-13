//! Land fraction and plate coherence over time, with flat maps.
//!
//!   cargo ex plate_soup -- [level] [seed] [myr,myr,...] [out_dir] [key=value ...]
//!
//! At each time prints the land fraction, the plates that own leaves, the
//! connected pieces they make (edge neighbours, same plate), the share of
//! the sphere in pieces smaller than 1% of it, and writes
//! `<out>/<seed>-<myr>-{plates,terrain,precip,life}.png`. Also the plate
//! sizes, mean plate speed, the spread of Euler pole latitudes, and the
//! share of mountain belts that run within 30° of north–south.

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
    let plate = &w.crust.plate;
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
    let cont: Vec<usize> = (0..n).filter(|&i| w.crust.continental[i]).collect();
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
        "    continental {:.3}  collision {}  gap {}  arc {}  erosion {}  hidden_folded {}  fragments_merged {}  rifts {}  subduction_starts {}  fused {} (welded {})  consumed {}",
        t2.continental_fraction(&w.space),
        t2.crust_lost_collision,
        t2.crust_lost_gap,
        t2.crust_gained_arc,
        t2.crust_lost_erosion,
        t2.hidden_folded,
        t2.fragments_merged,
        t2.rifts,
        t2.subduction_starts,
        t2.plates_fused,
        t2.plates_welded,
        t2.plates_consumed
    );
    plate_stats(w, area);
    for (layer, name) in [(Layer::Plates, "plates"), (Layer::Terrain, "terrain"), (Layer::Precipitation, "precip"), (Layer::Life, "life")] {
        let (wd, h) = (1024usize, 512usize);
        let px = sim::render::equirect(w, wd, h, layer);
        image::RgbImage::from_raw(wd as u32, h as u32, px).expect("size").save(dir.join(format!("{seed}-{t}-{name}.png"))).expect("write png");
    }
}

/// Plate sizes, speed, pole latitudes, and belt orientation.
fn plate_stats(w: &World, area: f64) {
    let n = w.space.len();
    let t = &w.plates;
    let r = w.params.radius_m;
    let np = t.plates.len();
    let mut size = vec![0.0; np];
    let (mut vsum, mut asum) = (0.0, 0.0);
    for i in 0..n {
        let k = w.crust.plate[i] as usize;
        let a = w.space.area(i);
        size[k] += a / area;
        let v = t.plates[k].velocity(w.space.sample_pos(i), r);
        vsum += a * (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        asum += a;
    }
    let mut sizes: Vec<(f64, usize)> = size.iter().copied().enumerate().filter(|x| x.1 > 0.0).map(|(k, s)| (s, k)).collect();
    sizes.sort_by(|a, b| b.0.total_cmp(&a.0));
    let major = sizes.iter().filter(|s| s.0 >= 0.02).count();
    let top: Vec<String> = sizes.iter().take(12).map(|s| format!("{:.3}", s.0)).collect();
    // Euler pole latitudes, area-weighted over plates (isotropic poles:
    // mean |lat| 32.7°, share above 60° 0.13).
    let (mut lat_sum, mut hi, mut wsum) = (0.0, 0.0, 0.0);
    let mut lats = Vec::new();
    for &(s, k) in &sizes {
        let o = t.plates[k].omega;
        let m = (o[0] * o[0] + o[1] * o[1] + o[2] * o[2]).sqrt();
        if m == 0.0 {
            continue;
        }
        let lat = (o[2] / m).clamp(-1.0, 1.0).asin().to_degrees().abs();
        lat_sum += s * lat;
        wsum += s;
        if lat > 60.0 {
            hi += s;
        }
        lats.push(lat);
    }
    lats.sort_by(f64::total_cmp);
    println!(
        "    plates: {} with leaves, {} at >= 2% of the sphere; largest {}; speed mean {:.2} cm/yr",
        sizes.len(),
        major,
        top.join(" "),
        vsum / asum * 100.0
    );
    println!(
        "    poles: mean |lat| {:.1} deg (area-weighted; isotropic 32.7), share above 60 deg {:.2} (isotropic 0.13), p10/p50/p90 {:.0}/{:.0}/{:.0}",
        lat_sum / wsum.max(1e-12),
        hi / wsum.max(1e-12),
        lats.get(lats.len() / 10).copied().unwrap_or(0.0),
        lats.get(lats.len() / 2).copied().unwrap_or(0.0),
        lats.get(lats.len() * 9 / 10).copied().unwrap_or(0.0)
    );
    // Belt orientation. A convergent boundary runs north–south when its
    // normal (toward the other plate) points east–west; a range runs
    // north–south when its slope points east–west. Random: 1/3.
    let cos30 = 30f64.to_radians().cos();
    let (mut b_ns, mut b_all, mut m_ns, mut m_all) = (0.0, 0.0, 0.0, 0.0);
    let sea = w.params.sea_level_m;
    let h = w.elevation();
    for i in 0..n {
        let x = w.space.sample_pos(i);
        let east = {
            let e = [-x[1], x[0], 0.0];
            let m = (e[0] * e[0] + e[1] * e[1]).sqrt();
            if m < 1e-9 {
                continue;
            }
            [e[0] / m, e[1] / m, 0.0]
        };
        let tangent = |d: [f64; 3]| {
            let k = d[0] * x[0] + d[1] * x[1] + d[2] * x[2];
            [d[0] - k * x[0], d[1] - k * x[1], d[2] - k * x[2]]
        };
        let ew_share = |v: [f64; 3]| {
            let m = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            if m < 1e-12 { None } else { Some((v[0] * east[0] + v[1] * east[1]).abs() / m >= cos30) }
        };
        let a = w.space.area(i);
        use sim::tectonics::Boundary;
        if matches!(w.crust.boundary[i], Boundary::Subduction | Boundary::Collision | Boundary::IslandArc) {
            let mut nrm = [0.0; 3];
            for j in w.space.adjacent(i) {
                if w.crust.plate[j] != w.crust.plate[i] {
                    let y = w.space.sample_pos(j);
                    let d = tangent([y[0] - x[0], y[1] - x[1], y[2] - x[2]]);
                    nrm = [nrm[0] + d[0], nrm[1] + d[1], nrm[2] + d[2]];
                }
            }
            if let Some(ns) = ew_share(nrm) {
                b_all += a;
                if ns {
                    b_ns += a;
                }
            }
        }
        if h[i] - sea > 1500.0 {
            let mut g = [0.0; 3];
            for j in w.space.adjacent(i) {
                let y = w.space.sample_pos(j);
                let d = tangent([y[0] - x[0], y[1] - x[1], y[2] - x[2]]);
                let dh = h[j] - h[i];
                g = [g[0] + dh * d[0], g[1] + dh * d[1], g[2] + dh * d[2]];
            }
            if let Some(ns) = ew_share(g) {
                m_all += a;
                if ns {
                    m_ns += a;
                }
            }
        }
    }
    println!(
        "    north-south share (random 0.33): convergent boundaries {:.2} of {:.4} sphere, ranges > 1500 m {:.2} of {:.4} sphere",
        b_ns / b_all.max(1e-12),
        b_all / area,
        m_ns / m_all.max(1e-12),
        m_all / area
    );
}
