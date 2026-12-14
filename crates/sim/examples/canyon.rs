//! A canyon from first principles: a big river crossing a slowly rising
//! plateau of layered rock, over a metamorphic basement.
//!
//! A driver for the focus patch's local geomorphology (`sim::patch`, see
//! docs/rendering-and-lod.md): it runs the test plateau and draws it.
//!
//!   cargo run --release -p sim --example canyon -- [world] [size] [myr] [seed]
//!
//! With `world`, the patch is cut from a generated planet at its biggest
//! river on land (`Patch::from_world`).
//!
//! Defaults: a 512² grid at 100 m (51 km square), 6 Myr, seed 1.
//!
//! Processes, each step:
//! - uplift of everything but the outlet;
//! - flow routing (priority flood, steepest descent), with a large river
//!   entering at the upstream edge;
//! - implicit stream-power incision, E = K·k(rock)·Q^m·S, where k depends on
//!   the rock at the riverbed;
//! - slope limits that depend on *every layer a slope cuts through*: a slope
//!   needs Σ dz / Sc(rock) of horizontal room, so a strong cap can stand as a
//!   cliff only as high as itself above a weak shale;
//! - cliff retreat, E = v(rock)·S (a step moving sideways at v), so weak
//!   layers retreat faster than the strong ones above them and leave
//!   platforms;
//! - diffusion, faster on shales.
//!
//! The rock is a fixed 3D function in the rock's own frame (it rises with the
//! uplift): flat-lying strata over an angular unconformity, a tilted older
//! sequence, then schist cut by granite.
//!
//! Writes out/canyon_view_XX.png (a perspective view every Myr),
//! out/canyon_section_XX.png (a cross-section through the rocks),
//! out/canyon_map.png, and maps of regolith thickness and soil fertility.

use std::time::Instant;

use rayon::prelude::*;
use sim::dmath::DetMath;
use sim::noise::smoothstep;
use sim::patch::{MaterialId, Patch, PatchParams};

// --------------------------------------------------------------- render ---

fn mix(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// Rock colour with fine bedding.
fn rock_colour(r: MaterialId, depth: f64) -> [f64; 3] {
    let bed = 0.93 + 0.07 * (depth / 6.0).sin_d() + 0.04 * (depth / 2.3).sin_d();
    scale(r.props().col, bed)
}

struct Shading {
    /// Lambert light per cell, slope per cell.
    light: Vec<f64>,
    slope: Vec<f64>,
}

fn shading(m: &Patch) -> Shading {
    let n = m.g.n;
    let sun = {
        let v = [-0.55f64, -0.45, 0.70];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let (light, slope) = (0..n * n)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % n, i / n);
            let at = |a: usize, b: usize| m.h[b * n + a];
            let gx = (at((x + 1).min(n - 1), y) - at(x.saturating_sub(1), y)) / (2.0 * m.g.dx);
            let gy = (at(x, (y + 1).min(n - 1)) - at(x, y.saturating_sub(1))) / (2.0 * m.g.dx);
            let l = (gx * gx + gy * gy + 1.0).sqrt();
            let lam = ((-gx * sun[0] - gy * sun[1] + sun[2]) / l).max(0.0);
            (0.32 + 0.78 * lam, (gx * gx + gy * gy).sqrt())
        })
        .unzip();
    Shading { light, slope }
}

/// Colour of the ground surface at cell i: the patch's own surface
/// (weathered rock under regolith, `Patch::surface`), with bedding stripes
/// where slopes cut across bare beds, sparse plants by soil fertility, and
/// the river.
fn surface_colour(m: &Patch, sh: &Shading, i: usize) -> [f64; 3] {
    let s = m.surface(i);
    let flat = 1.0 - smoothstep(0.05, 0.2, sh.slope[i]);
    let bare = (-m.reg[i] / 0.1).exp_d();
    let depth = m.depth_at(i, m.rock_top(i));
    let bed = 0.93 + 0.07 * (depth / 6.0).sin_d() + 0.04 * (depth / 2.3).sin_d();
    let mut c = scale(s.col, 1.0 + (bed - 1.0) * (1.0 - flat) * bare);
    c = mix(c, [104.0, 112.0, 78.0], 0.6 * flat * m.fertility(i));
    if m.flow.q[i] > 2.0e9 {
        c = [62.0, 98.0, 104.0];
    }
    c
}

/// A grey map of one field per cell, scaled 0..`top`.
fn field_map(m: &Patch, f: impl Fn(usize) -> f64, top: f64, path: &str) {
    let n = m.g.n;
    let mut img = vec![0u8; n * n * 3];
    for i in 0..n * n {
        let v = 255.0 * (f(i) / top).clamp(0.0, 1.0);
        put(&mut img, n, i % n, i / n, [v, v, v]);
    }
    save(path, &img, n, n);
}

fn put(img: &mut [u8], w: usize, x: usize, y: usize, c: [f64; 3]) {
    let k = (y * w + x) * 3;
    for j in 0..3 {
        img[k + j] = c[j].clamp(0.0, 255.0) as u8;
    }
}

fn save(path: &str, img: &[u8], w: usize, h: usize) {
    image::save_buffer(path, img, w as u32, h as u32, image::ColorType::Rgb8).expect("write png");
}

fn map(m: &Patch, path: &str) {
    let n = m.g.n;
    let sh = shading(m);
    let mut img = vec![0u8; n * n * 3];
    for i in 0..n * n {
        put(&mut img, n, i % n, i / n, scale(surface_colour(m, &sh, i), sh.light[i]));
    }
    save(path, &img, n, n);
}

/// A cross-section through the rocks across the river at map x, 3×
/// vertical exaggeration.
fn section(m: &Patch, x: f64, path: &str) {
    let n = m.g.n;
    let (w, hpx) = (1024usize, 360usize);
    let col = ((x / m.g.dx) as usize).min(n - 1);
    let (_, rim, _) = m.profile_stats(x);
    let ri = (0..n).min_by(|&a, &b| m.h[a * n + col].total_cmp(&m.h[b * n + col])).unwrap();
    let half = 13000.0;
    let mpp = 2.0 * half / w as f64;
    let vpp = mpp / 3.0;
    let ztop = rim + 120.0;
    let mut img = vec![0u8; w * hpx * 3];
    for px in 0..w {
        let y = ri as f64 * m.g.dx - half + px as f64 * mpp;
        let surf = m.g.sample(&m.h, x, y);
        let yi = ((y / m.g.dx).round().clamp(0.0, (n - 1) as f64)) as usize;
        let i = yi * n + col;
        for py in 0..hpx {
            let z = ztop - py as f64 * vpp;
            let c = if z > surf {
                mix([150.0, 185.0, 225.0], [215.0, 225.0, 235.0], py as f64 / hpx as f64)
            } else if surf - z < vpp * 1.5 {
                [30.0, 28.0, 26.0]
            } else {
                rock_colour(m.geo.rock(x, y, m.depth(z)), m.depth(z))
            };
            put(&mut img, w, px, py, c);
        }
        let _ = i;
    }
    save(path, &img, w, hpx);
}

/// Perspective view: a column-by-column height-field ray march. Spans of
/// cliff face are coloured by the rock at each pixel's own height, so walls
/// show the real strata.
fn view(m: &Patch, path: &str) {
    let (w, hpx) = (1280usize, 720usize);
    let l = m.g.n as f64 * m.g.dx;
    let sh = shading(m);
    let colours: Vec<[f64; 3]> = (0..m.h.len()).into_par_iter().map(|i| surface_colour(m, &sh, i)).collect();
    let (_, rim, _) = m.profile_stats(0.5 * l);
    let river_y = |x: f64| {
        let col = ((x / m.g.dx) as usize).min(m.g.n - 1);
        let n = m.g.n;
        (0..n).min_by(|&a, &b| m.h[a * n + col].total_cmp(&m.h[b * n + col])).unwrap() as f64 * m.g.dx
    };
    // Above the north rim, looking down the canyon.
    let (cx, cy, cz) = (0.30 * l, river_y(0.30 * l) - 0.12 * l, rim + 0.05 * l);
    let (tx, ty) = (0.85 * l, river_y(0.85 * l));
    let phi = (ty - cy).atan2_d(tx - cx);
    let fov = 72f64.to_radians();
    let focal = 0.5 * w as f64 / (0.5 * fov).tan_d();
    let horizon = 0.08 * hpx as f64;
    let sky_top = [96.0, 140.0, 200.0];
    let sky_hor = [214.0, 222.0, 232.0];
    let haze_col = [200.0, 205.0, 215.0];

    let columns: Vec<Vec<[f64; 3]>> = (0..w)
        .into_par_iter()
        .map(|sx| {
            let mut out: Vec<[f64; 3]> = (0..hpx).map(|py| mix(sky_top, sky_hor, (py as f64 / horizon).min(1.0))).collect();
            let a = phi + (sx as f64 / w as f64 - 0.5) * fov;
            let (sa, ca) = a.sin_cos_d();
            let corr = (a - phi).cos_d();
            let mut ybuf = hpx as f64;
            let mut z = 30.0;
            while z < 90000.0 && ybuf > 0.0 {
                let (px, py) = (cx + ca * z, cy + sa * z);
                let ht = m.g.sample(&m.h, px, py);
                let zp = z * corr;
                let sy = horizon + (cz - ht) / zp * focal;
                if sy < ybuf {
                    let haze = 0.85 * (1.0 - (-z / 38000.0).exp_d());
                    let gi = ((py / m.g.dx).round().clamp(0.0, (m.g.n - 1) as f64) as usize) * m.g.n
                        + (px / m.g.dx).round().clamp(0.0, (m.g.n - 1) as f64) as usize;
                    let light = m.g.sample(&sh.light, px, py);
                    let top = (sy.max(0.0)) as usize;
                    for row in top..(ybuf as usize).min(hpx) {
                        // Height of the terrain seen at this row, at distance z.
                        let zr = cz - (row as f64 + 0.5 - horizon) * zp / focal;
                        let base = if ht - zr < 4.0 {
                            colours[gi]
                        } else {
                            rock_colour(m.geo.rock(px, py, m.depth(zr)), m.depth(zr))
                        };
                        out[row] = mix(scale(base, light), haze_col, haze);
                    }
                    ybuf = sy;
                }
                z += 4.0 + z * 0.0035;
            }
            out
        })
        .collect();
    let mut img = vec![0u8; w * hpx * 3];
    for (sx, col) in columns.iter().enumerate() {
        for (py, &c) in col.iter().enumerate() {
            put(&mut img, w, sx, py, c);
        }
    }
    save(path, &img, w, hpx);
}

// ----------------------------------------------------------------- main ---

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // `world`: cut the patch from a generated planet, at its biggest river
    // on land, instead of the test plateau.
    let from_world = args.first().is_some_and(|a| a == "world");
    if from_world {
        args.remove(0);
    }
    // `nowind`, `nosalt`: switch those processes off (to compare).
    let params = PatchParams { wind: !args.iter().any(|a| a == "nowind"), salt: !args.iter().any(|a| a == "nosalt"), ..PatchParams::default() };
    args.retain(|a| a != "nowind" && a != "nosalt");
    let n: usize = args.first().and_then(|s| s.parse().ok()).unwrap_or(512);
    let myr: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(6.0);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    std::fs::create_dir_all("out").ok();

    let mut m = if from_world {
        let mut w = sim::World::new(6, seed, sim::Params::default());
        for _ in 0..20 {
            w.step(1.0e5);
        }
        let sea = w.params.sea_level_m;
        let c = (0..w.space.len())
            .filter(|&i| w.elevation()[i] > sea + 100.0)
            .max_by(|&a, &b| w.flow.discharge[a].total_cmp(&w.flow.discharge[b]))
            .expect("land");
        let (lon, lat) = sim::geom::to_lon_lat(w.space.sample_pos(c));
        println!(
            "world seed {seed}: patch at {:.1}°, {:.1}° on a river of {:.0} m³/s, ground {:.0} m",
            lat.to_degrees(),
            lon.to_degrees(),
            w.flow.discharge[c] / sim::climate::SECONDS_PER_YEAR,
            w.elevation()[c] - sea
        );
        Patch::from_world(&w, w.space.sample_pos(c), n, 100.0, seed, params)
    } else {
        Patch::plateau(n, seed, params)
    };
    let dt = 2000.0;
    let steps = (myr * 1e6 / dt).round() as usize;
    let per_myr = (1e6 / dt) as usize;
    let l = n as f64 * m.g.dx;
    let start = Instant::now();
    println!("{n}² cells at {} m ({:.0} km), {myr} Myr, dt {dt} yr", m.g.dx, l / 1000.0);
    for s in 1..=steps {
        m.step(dt);
        if s % per_myr == 0 || s == steps {
            let k = s / per_myr;
            let (river, rim, width) = m.profile_stats(0.6 * l);
            println!(
                "t = {:>4.1} Myr | at 60% downstream: rim {:>5.0} m, river {:>5.0} m, depth {:>5.0} m, width at half depth {:>5.1} km | {:.1} s",
                m.t / 1e6,
                rim,
                river,
                rim - river,
                width / 1000.0,
                start.elapsed().as_secs_f64()
            );
            view(&m, &format!("out/canyon_view_{k:02}.png"));
            section(&m, 0.6 * l, &format!("out/canyon_section_{k:02}.png"));
        }
    }
    map(&m, "out/canyon_map.png");
    field_map(&m, |i| m.reg[i], 3.0, "out/canyon_regolith.png");
    field_map(&m, |i| m.fertility(i), 1.0, "out/canyon_fertility.png");
    field_map(&m, |i| m.qs[i].max(1.0).log10_d(), 9.0, "out/canyon_sediment.png");
    field_map(&m, |i| m.reg[i] * m.mix[i].sand, 3.0, "out/canyon_sand.png");
    field_map(&m, |i| m.reg[i] * m.mix[i].salt, 1.0, "out/canyon_salt.png");
    field_map(&m, |i| m.cover[i], 1.0, "out/canyon_cover.png");
    let s = m.sed;
    println!(
        "sediment, 10⁶ m³: eroded {:.0}, fallen in {:.0}, settled {:.0}, carried out {:.0}",
        s.eroded / 1e6,
        s.side_in / 1e6,
        s.deposited / 1e6,
        s.exported / 1e6
    );
    let d = m.dry;
    println!(
        "wind and salt, 10⁶ m³: sand lifted {:.0}, blown out {:.0}; dissolved {:.0}, left as crust {:.1}, carried out {:.0}",
        d.lifted / 1e6,
        d.blown_out / 1e6,
        d.dissolved / 1e6,
        d.salt / 1e6,
        d.salt_out / 1e6
    );
    let total: f64 = m.reg.iter().sum();
    println!("regolith: mean {:.2} m, max {:.1} m", total / m.reg.len() as f64, m.reg.iter().cloned().fold(0.0, f64::max));
    println!(
        "wrote out/canyon_view_*.png, out/canyon_section_*.png, out/canyon_map.png, out/canyon_regolith.png (0–3 m), out/canyon_fertility.png, out/canyon_sediment.png (log10 m³ per step), out/canyon_sand.png (0–3 m), out/canyon_salt.png (0–1 m)"
    );
}
