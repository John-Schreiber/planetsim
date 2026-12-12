//! Tectonic landforms (docs/deprecated/tectonic-landforms.md, Parts B and C): what
//! the deformation proxy, the fault generator and karst make on a world.
//!
//!   cargo ex landforms -- [level] [seed] [steps] [patch myr]
//!
//! Prints the regimes per land cell, fault statistics (spacing, length,
//! displacement-length ratio, slip rates), karst per cell, then cuts a
//! 128² patch at 200 m in a cell of each faulted regime (and in the most
//! karstic cell), runs it, and writes shaded maps to out/landforms_*.png:
//! fault traces red, doline sites blue, springs cyan.

use rayon::prelude::*;
use sim::landforms::{BoundaryProxy, DeformationSource, GroundLithology, KarstStyle, Regime, karst_at};
use sim::patch::faults::cell_faults;
use sim::patch::{Patch, PatchParams};
use sim::{Params, World};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let level: u32 = args.first().and_then(|s| s.parse().ok()).unwrap_or(5);
    let seed: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let steps: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(20);
    let myr: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(2.0);
    std::fs::create_dir_all("out").ok();
    let mut w = World::new(level, seed, Params::default());
    for _ in 0..steps {
        w.step(1.0e5);
    }
    let sea = w.params.sea_level_m;
    let land: Vec<usize> = (0..w.space.len()).filter(|&c| w.elevation()[c] > sea).collect();
    let defs: Vec<_> = (0..w.space.len()).map(|c| BoundaryProxy.deformation(&w, c)).collect();
    println!("level {level}, seed {seed}, {:.1} Myr; {} cells, {} land; cell {:.0} km", w.time_yr / 1e6, w.space.len(), land.len(), sim::grid::mean_spacing(&w.space) * w.params.radius_m / 1000.0);
    let mut th: Vec<f64> = land.iter().filter(|&&c| w.plates.continental[c]).map(|&c| w.plates.tectonic_m[c] / 1000.0).collect();
    th.sort_by(f64::total_cmp);
    if !th.is_empty() {
        let q = |p: f64| th[((th.len() - 1) as f64 * p) as usize];
        println!("  continental tectonic_m km: p10 {:.1} p50 {:.1} p90 {:.1} p99 {:.1}", q(0.1), q(0.5), q(0.9), q(0.99));
    }
    for r in [Regime::Stable, Regime::NarrowRift, Regime::WideRift, Regime::FoldThrust, Regime::Transform] {
        let cells: Vec<usize> = land.iter().copied().filter(|&c| defs[c].regime == r).collect();
        let rate = cells.iter().map(|&c| defs[c].rate).fold(0.0, f64::max);
        println!("  {r:?}: {} land cells, max strain rate {rate:.2e}/yr", cells.len());
    }

    // Faults over every land cell (as rest cell = current cell at the start).
    let faults: Vec<_> = land
        .par_iter()
        .flat_map_iter(|&c| {
            // The rest cell whose crust is here now.
            let k = w.plates.plate[c];
            let m = w.plates.plates[k as usize].rotation;
            let p = w.space.sample_pos(c);
            let rest = w.space.locate([0, 1, 2].map(|i| m[0][i] * p[0] + m[1][i] * p[1] + m[2][i] * p[2])) as u32;
            cell_faults(&w, &BoundaryProxy, w.seed, k, rest)
        })
        .collect();
    for r in [Regime::NarrowRift, Regime::WideRift, Regime::FoldThrust, Regime::Transform] {
        let fs: Vec<_> = faults.iter().filter(|f| f.regime == r).collect();
        if fs.is_empty() {
            continue;
        }
        let mut dl: Vec<f64> = fs.iter().map(|f| f.displacement_m / f.length_m).collect();
        dl.sort_by(f64::total_cmp);
        let mut len: Vec<f64> = fs.iter().map(|f| f.length_m / 1000.0).collect();
        len.sort_by(f64::total_cmp);
        let rate = fs.iter().map(|f| f.rate * 1000.0).fold(0.0, f64::max);
        let disp = fs.iter().map(|f| f.displacement_m).fold(0.0, f64::max);
        let q = |v: &[f64], p: f64| v[((v.len() - 1) as f64 * p) as usize];
        println!(
            "  {r:?}: {} faults; length km p10 {:.0} p50 {:.0} p90 {:.0}; D/L p10 {:.3} p50 {:.3} p90 {:.3}; max rate {rate:.2} mm/yr, max D {disp:.0} m",
            fs.len(),
            q(&len, 0.1),
            q(&len, 0.5),
            q(&len, 0.9),
            q(&dl, 0.1),
            q(&dl, 0.5),
            q(&dl, 0.9)
        );
    }

    // Karst.
    let ks: Vec<_> = land.iter().map(|&c| (c, karst_at(&w, c, &GroundLithology))).collect();
    let karstic = ks.iter().filter(|k| k.1.fraction > 0.02).count();
    let towers = ks.iter().filter(|k| k.1.style == KarstStyle::Tower).count();
    println!("  karst: {karstic} land cells with fraction > 0.02 ({towers} tower style)");

    // Patches.
    let mut picks: Vec<(String, usize)> = Vec::new();
    for r in [Regime::NarrowRift, Regime::WideRift, Regime::FoldThrust, Regime::Transform] {
        if let Some(&c) = land.iter().filter(|&&c| defs[c].regime == r).max_by(|&&a, &&b| defs[a].rate.total_cmp(&defs[b].rate).then(b.cmp(&a))) {
            picks.push((format!("{r:?}").to_lowercase(), c));
        }
    }
    if let Some(k) = ks.iter().max_by(|a, b| a.1.fraction.total_cmp(&b.1.fraction).then(b.0.cmp(&a.0)))
        && k.1.fraction > 0.0
    {
        picks.push(("karst".into(), k.0));
    }
    for (name, c) in picks {
        let n = 128;
        let mut p = Patch::from_world(&w, w.space.sample_pos(c), n, 200.0, seed, PatchParams::default());
        let (lo, hi) = p.faults.as_ref().map_or((0.0, 0.0), |f| f.rate.iter().fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x))));
        let mean = p.faults.as_ref().map_or(0.0, |f| f.rate.iter().sum::<f64>() / f.rate.len() as f64);
        let k = p.karst.as_ref().map(|k| (k.cell.fraction, k.sites.len()));
        println!(
            "patch {name} at cell {c}: {} faults, fault uplift {:.2}..{:.2} mm/yr (mean {:.3}), setting {:?}, karst {k:?}",
            p.faults.as_ref().map_or(0, |f| f.set.faults.len()),
            lo * 1e3,
            hi * 1e3,
            mean * 1e3,
            p.geo.setting
        );
        let h0 = p.h.clone();
        for _ in 0..(myr * 1e6 / 2000.0) as usize {
            p.step(2000.0);
        }
        let relief = |h: &[f64]| h.iter().fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
        let (a0, b0) = relief(&h0);
        let (a1, b1) = relief(&p.h);
        let ks = p.karst.as_ref().map(|k| (k.active.len(), k.springs.len(), k.swallowed / 3.156e7, k.dissolved_m3));
        println!("  after {myr} Myr: relief {:.0}..{:.0} m -> {:.0}..{:.0} m; karst (active sinks, springs, swallowed m³/s, dissolved m³) {ks:?}", a0, b0, a1, b1);
        draw(&p, &format!("out/landforms_{name}.png"));
    }
}

/// Hillshade with fault traces (red) and doline sites (blue), springs (cyan).
fn draw(p: &Patch, path: &str) {
    let n = p.g.n;
    let s = 4;
    let mut img = image::RgbImage::new((n * s) as u32, (n * s) as u32);
    let at = |x: usize, y: usize| p.h[y.min(n - 1) * n + x.min(n - 1)];
    let (lo, hi) = p.h.iter().fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
    let fault_near: Vec<bool> = match &p.faults {
        Some(f) => (0..n * n).map(|i| edge(&f.rate, n, i)).collect(),
        None => vec![false; n * n],
    };
    for y in 0..n {
        for x in 0..n {
            let i = y * n + x;
            let dzdx = (at(x + 1, y) - at(x.saturating_sub(1), y)) / (2.0 * p.g.dx);
            let dzdy = (at(x, y + 1) - at(x, y.saturating_sub(1))) / (2.0 * p.g.dx);
            let shade = (0.6 - 1.5 * dzdx + 1.5 * dzdy).clamp(0.1, 1.0);
            let t = ((p.h[i] - lo) / (hi - lo).max(1.0)).clamp(0.0, 1.0);
            let mut c = if p.h[i] <= 0.0 { [40.0, 70.0, 130.0] } else { [90.0 + 120.0 * t, 110.0 + 90.0 * t, 70.0 + 80.0 * t] };
            if p.flow.q[i] > 3e8 {
                c = [60.0, 100.0, 200.0];
            }
            if fault_near[i] {
                c = [220.0, 40.0, 30.0];
            }
            let px = image::Rgb(c.map(|v| (v * shade).clamp(0.0, 255.0) as u8));
            for a in 0..s {
                for b in 0..s {
                    img.put_pixel((x * s + a) as u32, ((n - 1 - y) * s + b) as u32, px);
                }
            }
        }
    }
    if let Some(k) = &p.karst {
        for (list, col) in [(&k.sites, [30u8, 60, 255]), (&k.springs, [0, 230, 230])] {
            for &i in list.iter() {
                let (x, y) = (i % n, i / n);
                for a in 0..s {
                    for b in 0..s {
                        img.put_pixel((x * s + a) as u32, ((n - 1 - y) * s + b) as u32, image::Rgb(col));
                    }
                }
            }
        }
    }
    img.save(path).expect("write png");
    println!("  wrote {path}");
}

/// A fault trace passes cell `i`: the uplift rate jumps to a neighbour.
fn edge(rate: &[f64], n: usize, i: usize) -> bool {
    let (x, y) = (i % n, i / n);
    let r = rate[i];
    [(1i64, 0i64), (0, 1)].iter().any(|&(dx, dy)| {
        let (a, b) = (x as i64 + dx, y as i64 + dy);
        a < n as i64 && b < n as i64 && {
            let q = rate[b as usize * n + a as usize];
            (r - q).abs() > 0.3 * r.abs().max(q.abs()).max(1e-5) && (r - q).abs() > 5e-5
        }
    })
}
