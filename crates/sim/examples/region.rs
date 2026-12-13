//! Write a hillshade map (PPM) of a chosen region at leaf resolution
//! (0d plan §3.3 & §5 D3).
//!
//! Usage:
//!   `cargo ex region -- [level=7] [seed=1] [steps=0] [lat_deg=auto] [lon_deg=auto] [span_km=1200] [size=512] [out=out/region.ppm]`

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

use sim::dmath::DetMath;
use sim::geom::{V3, normalize, tangent_frame};
use sim::{Params, World};

fn dir_from_lat_lon(lat_deg: f64, lon_deg: f64) -> V3 {
    let lat = lat_deg.to_radians();
    let lon = lon_deg.to_radians();
    [lat.cos_d() * lon.cos_d(), lat.cos_d() * lon.sin_d(), lat.sin_d()]
}

fn lat_lon_of(p: V3) -> (f64, f64) {
    let lat = p[2].clamp(-1.0, 1.0).asin_d().to_degrees();
    let lon = p[1].atan2_d(p[0]).to_degrees();
    (lat, lon)
}

/// Pick the finest, highest-relief coastal/mountain leaf on the planet.
fn pick_interesting_centre(w: &World) -> V3 {
    let elev = w.elevation();
    let sea = w.params.sea_level_m;
    let mut best_i = 0usize;
    let mut best_score = f64::NEG_INFINITY;
    for (i, &ev) in elev.iter().enumerate() {
        let lvl = w.space.key(i).level() as f64;
        let h = ev - sea;
        let score = lvl * 1000.0 + h.clamp(0.0, 4000.0) * 0.25;
        if score > best_score {
            best_score = score;
            best_i = i;
        }
    }
    w.space.sample_pos(best_i)
}

fn hypsometric(h_above_sea: f64, shade: f64) -> [u8; 3] {
    let (r, g, b) = if h_above_sea <= 0.0 {
        let d = (-h_above_sea / 4000.0).clamp(0.0, 1.0);
        (0.10 + 0.14 * (1.0 - d), 0.22 + 0.28 * (1.0 - d), 0.42 + 0.30 * (1.0 - d))
    } else if h_above_sea < 300.0 {
        let t = h_above_sea / 300.0;
        (0.32 + 0.20 * t, 0.52 + 0.08 * t, 0.28 - 0.04 * t)
    } else if h_above_sea < 1500.0 {
        let t = (h_above_sea - 300.0) / 1200.0;
        (0.52 + 0.16 * t, 0.60 - 0.12 * t, 0.24 + 0.06 * t)
    } else if h_above_sea < 3000.0 {
        let t = (h_above_sea - 1500.0) / 1500.0;
        (0.68 - 0.14 * t, 0.48 - 0.08 * t, 0.30 + 0.08 * t)
    } else {
        let t = ((h_above_sea - 3000.0) / 2000.0).clamp(0.0, 1.0);
        (0.54 + 0.40 * t, 0.40 + 0.54 * t, 0.38 + 0.56 * t)
    };
    let s = (0.45 + 0.55 * shade).clamp(0.2, 1.15);
    [
        (r * s * 255.0).clamp(0.0, 255.0) as u8,
        (g * s * 255.0).clamp(0.0, 255.0) as u8,
        (b * s * 255.0).clamp(0.0, 255.0) as u8,
    ]
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let level: u32 = args.first().and_then(|s| s.parse().ok()).unwrap_or(7);
    let seed: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let steps: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
    let lat_arg: Option<f64> = args.get(3).and_then(|s| s.parse().ok());
    let lon_arg: Option<f64> = args.get(4).and_then(|s| s.parse().ok());
    let span_km: f64 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(1200.0);
    let size: usize = args.get(6).and_then(|s| s.parse().ok()).unwrap_or(512);
    let out_path = args.get(7).map_or("out/region.ppm", String::as_str);
    let mode = args.get(8).map(String::as_str);

    let mut w = match mode {
        Some("uniform") => World::new_uniform(level, seed, Params::default()),
        Some(s) if s.starts_with("budget=") => {
            let b: usize = s.strip_prefix("budget=").unwrap().parse().expect("budget=<n>");
            World::new_with_budget(level, seed, Params::default(), b)
        }
        _ => World::new(level, seed, Params::default()),
    };
    for _ in 0..steps {
        w.tick();
    }

    let centre = match (lat_arg, lon_arg) {
        (Some(lat), Some(lon)) => dir_from_lat_lon(lat, lon),
        _ => pick_interesting_centre(&w),
    };
    let (lat, lon) = lat_lon_of(centre);
    let (east, north) = tangent_frame(centre);
    let radius_km = w.params.radius_m / 1000.0;
    let half_rad = 0.5 * span_km / radius_km;
    let elev = w.elevation();
    let sea = w.params.sea_level_m;

    let mut heights = vec![0.0f64; size * size];
    let mut leaves_seen = std::collections::HashSet::new();
    let mut min_h = f64::INFINITY;
    let mut max_h = f64::NEG_INFINITY;

    for py in 0..size {
        let ny = 1.0 - 2.0 * (py as f64 + 0.5) / size as f64;
        for px in 0..size {
            let nx = 2.0 * (px as f64 + 0.5) / size as f64 - 1.0;
            let p = normalize([
                centre[0] + half_rad * (nx * east[0] + ny * north[0]),
                centre[1] + half_rad * (nx * east[1] + ny * north[1]),
                centre[2] + half_rad * (nx * east[2] + ny * north[2]),
            ]);
            let leaf = w.space.locate(p);
            leaves_seen.insert(leaf);
            let h = w.space.sample(elev, p) - sea;
            heights[py * size + px] = h;
            min_h = min_h.min(h);
            max_h = max_h.max(h);
        }
    }

    let mut level_hist = vec![0usize; 16];
    for &leaf in &leaves_seen {
        let l = w.space.key(leaf).level() as usize;
        if l < level_hist.len() {
            level_hist[l] += 1;
        }
    }
    while level_hist.len() > 1 && level_hist.last() == Some(&0) {
        level_hist.pop();
    }

    let pixel_m = (span_km * 1000.0) / size as f64;
    let light = normalize([-0.6, 0.6, 0.53]);
    let mut rgb = Vec::with_capacity(size * size * 3);
    for py in 0..size {
        let ym = py.saturating_sub(1);
        let yp = (py + 1).min(size - 1);
        for px in 0..size {
            let xm = px.saturating_sub(1);
            let xp = (px + 1).min(size - 1);
            let h = heights[py * size + px];
            let dh_dx = (heights[py * size + xp] - heights[py * size + xm]) / (2.0 * pixel_m);
            let dh_dy = (heights[ym * size + px] - heights[yp * size + px]) / (2.0 * pixel_m);
            // Vertical exaggeration 6x for legible hillshade at regional scale.
            let n = normalize([-dh_dx * 6.0, -dh_dy * 6.0, 1.0]);
            let shade = (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]).max(0.0);
            rgb.extend_from_slice(&hypsometric(h, shade));
        }
    }

    if let Some(parent) = Path::new(out_path).parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).expect("create output directory");
    }
    let mut f = BufWriter::new(File::create(out_path).expect("create PPM"));
    writeln!(f, "P6\n{size} {size}\n255").expect("write PPM header");
    f.write_all(&rgb).expect("write PPM pixels");

    println!(
        "region: centre=({lat:+.2}°, {lon:+.2}°) span={span_km:.0} km size={size}x{size} leaves={} levels={level_hist:?} elev=[{min_h:.0}, {max_h:.0}] m -> {out_path}",
        leaves_seen.len()
    );
}
