//! Equirectangular projection renderer and river/vector overlay drawing.

use std::f64::consts::PI;

use rayon::prelude::*;

use crate::dmath::DetMath;
use crate::mesh::{from_lon_lat, to_lon_lat};
use crate::world::World;

use super::colors::{ColorSample, layer_color_and_shade, life_palette, plant_colours};
use super::fields::sample_grid;
use super::{Layer, pal};

/// Render the world to `width`×`height` RGB8 pixels (equirectangular).
pub fn equirect(world: &World, width: usize, height: usize, layer: Layer) -> Vec<u8> {
    let mesh = &world.mesh;
    let sea = world.params.sea_level_m;
    let climate = &world.climate;
    let lake_depth: Vec<f64> = (0..mesh.len())
        .map(|i| {
            let h = world.elevation[i];
            if h > sea { world.flow.filled[i] - h } else { 0.0 }
        })
        .collect();

    let samples = sample_grid(mesh, width, height);
    let palette = if layer == Layer::Life { Some(life_palette(world)) } else { None };
    let plants = if layer == Layer::Terrain { Some(plant_colours(world)) } else { None };
    let elev: Vec<f32> = samples.par_iter().map(|s| s.of(&world.elevation) as f32).collect();
    // Bare ground's colour per cell, one channel per field so samples blend it.
    let ground: [Vec<f64>; 3] = if layer == Layer::Terrain {
        let g = crate::ground::ground_cells(world);
        let land = |i: usize| world.elevation[i] > sea;
        // Sea cells take their land neighbours' colour, so coastal pixels
        // that blend in a sea corner don't darken.
        let cols: Vec<[f64; 3]> = (0..mesh.len())
            .into_par_iter()
            .map(|i| {
                if land(i) {
                    return g[i].comp.colour();
                }
                let (mut sum, mut n) = ([0.0; 3], 0.0);
                for &j in mesh.neighbors(i) {
                    if land(j as usize) {
                        let c = g[j as usize].comp.colour();
                        (0..3).for_each(|k| sum[k] += c[k]);
                        n += 1.0;
                    }
                }
                if n > 0.0 { sum.map(|x| x / n) } else { [200.0, 180.0, 140.0] }
            })
            .collect();
        [0, 1, 2].map(|k| cols.iter().map(|c| c[k]).collect())
    } else {
        Default::default()
    };

    let r = world.params.radius_m;
    let light = {
        let (lx, ly, lz) = (-1.0f64, 1.0, 1.2); // from the north-west, raised
        let n = (lx * lx + ly * ly + lz * lz).sqrt();
        [lx / n, ly / n, lz / n]
    };
    const EXAGGERATION: f64 = 30.0;
    let mut rgb = vec![0u8; width * height * 3];
    rgb.par_chunks_mut(width * 3).enumerate().for_each(|(y, row)| {
        let lat = PI / 2.0 - (y as f64 + 0.5) / height as f64 * PI;
        let dx = (2.0 * PI * r * lat.cos_d() / width as f64).max(1000.0);
        let dy = PI * r / height as f64;
        let (yu, yd) = (y.saturating_sub(1), (y + 1).min(height - 1));
        for x in 0..width {
            let i = y * width + x;
            let s = &samples[i];
            let e = elev[i] as f64;
            let (xl, xr) = ((x + width - 1) % width, (x + 1) % width);
            let gx = (elev[y * width + xr] - elev[y * width + xl]) as f64 / (2.0 * dx) * EXAGGERATION;
            let gy = (elev[yu * width + x] - elev[yd * width + x]) as f64 / (2.0 * dy) * EXAGGERATION;
            let l = (gx * gx + gy * gy + 1.0).sqrt();
            let lambert = ((-gx * light[0] - gy * light[1] + light[2]) / l).max(0.0);

            let plant_rgb = plants.as_ref().and_then(|ps| {
                let (mut acc, mut wsum) = ([0.0; 3], 0.0);
                for k in 0..3 {
                    if let Some(p) = ps[s.tri[k] as usize] {
                        let w = s.w[k] as f64;
                        for d in 0..3 {
                            acc[d] += w * p[d];
                        }
                        wsum += w;
                    }
                }
                (wsum > 0.0).then(|| acc.map(|v| v / wsum))
            });
            let sample = ColorSample {
                elev: e,
                temp_c: s.of(&climate.temperature_c),
                precip_m_yr: s.of(&climate.precip_m_yr),
                vegetation: s.of(&climate.vegetation),
                basin_depth: s.of(&lake_depth),
                lake_fraction: s.of(&world.flow.lake_fraction),
                soil_fertility: s.of(&world.soil_fertility),
                sea_fertility: s.of(&world.sea_fertility),
                dry_rgb: if layer == Layer::Terrain {
                    [s.of(&ground[0]), s.of(&ground[1]), s.of(&ground[2])]
                } else {
                    [0.0; 3]
                },
                plant_rgb,
                cell: s.nearest(),
            };
            let (base, shade) = layer_color_and_shade(world, layer, &sample, palette.as_ref(), lambert);
            for k in 0..3 {
                row[x * 3 + k] = (base[k] * shade).clamp(0.0, 255.0) as u8;
            }
        }
    });

    if layer.shows_rivers() {
        draw_rivers(world, &mut rgb, width, height);
    }
    if layer == Layer::Precipitation {
        draw_arrows(world, &world.climate.wind, 0.09, false, &mut rgb, width, height);
    }
    if layer == Layer::Temperature {
        // Ocean currents (~0.1–0.5 m/s) need a longer scale than winds.
        draw_arrows(world, &world.climate.current, 3.0, true, &mut rgb, width, height);
    }
    rgb
}

fn blend(rgb: &mut [u8], width: usize, height: usize, x: isize, y: isize, c: [f64; 3], alpha: f64) {
    if y < 0 || y as usize >= height {
        return;
    }
    let o = (y as usize * width + x.rem_euclid(width as isize) as usize) * 3;
    for k in 0..3 {
        rgb[o + k] = (rgb[o + k] as f64 * (1.0 - alpha) + c[k] * alpha) as u8;
    }
}

#[allow(clippy::too_many_arguments)]
fn line(rgb: &mut [u8], width: usize, height: usize, a: (f64, f64), b: (f64, f64), half_width: isize, c: [f64; 3], alpha: f64) {
    let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil().max(1.0) as usize;
    for s in 0..=steps {
        let t = s as f64 / steps as f64;
        let (cx, cy) = ((a.0 + (b.0 - a.0) * t) as isize, (a.1 + (b.1 - a.1) * t) as isize);
        for oy in -half_width..=half_width {
            for ox in -half_width..=half_width {
                blend(rgb, width, height, cx + ox, cy + oy, c, alpha);
            }
        }
    }
}

fn draw_rivers(world: &World, rgb: &mut [u8], width: usize, height: usize) {
    let mesh = &world.mesh;
    let mean_area = world.area_m2.iter().sum::<f64>() / world.area_m2.len().max(1) as f64;
    // About 40 cells' worth of runoff at 0.3 m/yr.
    let threshold = 40.0 * mean_area * 0.3;
    let to_px = |i: usize| {
        let (lon, lat) = to_lon_lat(mesh.pos[i]);
        ((lon + PI) / (2.0 * PI) * width as f64, (PI / 2.0 - lat) / PI * height as f64)
    };
    for i in 0..mesh.len() {
        let q = world.flow.discharge[i];
        let rcv = world.flow.receiver[i] as usize;
        if rcv == i || q < threshold || world.elevation[i] <= world.params.sea_level_m {
            continue;
        }
        let (a, b) = (to_px(i), to_px(rcv));
        if (b.0 - a.0).abs() > width as f64 / 2.0 {
            continue; // crosses the antimeridian
        }
        let strength = ((q / threshold).ln_d() / 1000f64.ln_d()).clamp(0.0, 1.0);
        line(rgb, width, height, a, b, if strength > 0.5 { 1 } else { 0 }, pal().colour.river, 0.6 + 0.4 * strength);
    }
}

/// Short streaks showing a vector field (wind, currents), with a bright head.
#[allow(clippy::too_many_arguments)]
fn draw_arrows(world: &World, field: &[[f64; 2]], scale: f64, ocean_only: bool, rgb: &mut [u8], width: usize, height: usize) {
    let spacing = (width / 64).max(8);
    let mut hint = 0u32;
    for y in (spacing / 2..height).step_by(spacing) {
        for x in (spacing / 2..width).step_by(spacing) {
            let lat = PI / 2.0 - (y as f64 + 0.5) / height as f64 * PI;
            let lon = -PI + (x as f64 + 0.5) / width as f64 * 2.0 * PI;
            let v = world.mesh.nearest(from_lon_lat(lon, lat), hint);
            hint = v;
            if ocean_only && world.elevation[v as usize] > world.params.sea_level_m {
                continue;
            }
            let [u, vn] = field[v as usize];
            let k = spacing as f64 * scale;
            let tail = (x as f64 - u * k / 2.0, y as f64 + vn * k / 2.0);
            let head = (x as f64 + u * k / 2.0, y as f64 - vn * k / 2.0);
            line(rgb, width, height, tail, head, 0, [25.0, 25.0, 30.0], 0.55);
            blend(rgb, width, height, head.0 as isize, head.1 as isize, [250.0, 250.0, 250.0], 0.9);
        }
    }
}
