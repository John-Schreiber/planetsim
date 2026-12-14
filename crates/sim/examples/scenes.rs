//! Headless contact sheets for the Layer 1 scene presets (`scenes.toml`),
//! inputs only (`docs/layer1-plan.md` §2 Step 1c, Checkpoint K1).
//!
//!   cargo ex scenes -- [out_dir]
//!
//! Writes one PNG per preset into `out/scenes/<id>.png` (or `<out_dir>/<id>.png`)
//! showing:
//! - top strip: top/sub/surface material colour swatches from `materials.toml`,
//! - main panel: deterministic fBm height/material preview shaded by the
//!   preset's sun elevation and slope,
//! - right strip: normalised input gauges (temperature, precip, humidity,
//!   soil moisture, aridity, slope, ice, regolith, life cover, wave energy).

use std::path::PathBuf;

use image::{Rgb, RgbImage};
use sim_detail::detail::{DISP_BASE, disp_recipe};
use sim_detail::geology::to_srgb;
use sim_detail::scene::{ScenePreset, ScenesTable};
use sim_detail::tables::{MaterialTint, MaterialsTable};

const W: u32 = 384;
const H: u32 = 256;
const SWATCH_H: u32 = 36;
const GAUGE_W: u32 = 128;

fn material_rgb(mats: &MaterialsTable, id: &str) -> [f64; 3] {
    let Some(m) = mats.get_by_name(id) else {
        return [180.0, 40.0, 180.0];
    };
    if let Some(comp) = m.comp {
        return comp.colour();
    }
    match m.effective_tint() {
        MaterialTint::Albedo => {
            let a = m.albedo.unwrap_or(0.5);
            to_srgb([a, a, a])
        }
        MaterialTint::Order => [96.0, 152.0, 118.0],
        MaterialTint::Source => [156.0, 148.0, 138.0],
        MaterialTint::Comp => [160.0, 160.0, 160.0],
    }
}

fn to_u8(c: [f64; 3]) -> Rgb<u8> {
    Rgb([
        c[0].clamp(0.0, 255.0) as u8,
        c[1].clamp(0.0, 255.0) as u8,
        c[2].clamp(0.0, 255.0) as u8,
    ])
}

fn mix3(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn fill_rect(img: &mut RgbImage, x0: u32, y0: u32, w: u32, h: u32, col: Rgb<u8>) {
    for y in y0..(y0 + h).min(img.height()) {
        for x in x0..(x0 + w).min(img.width()) {
            img.put_pixel(x, y, col);
        }
    }
}

fn render_preset(preset: &ScenePreset, mats: &MaterialsTable) -> RgbImage {
    let mut img = RgbImage::from_pixel(W, H, Rgb([20, 22, 26]));
    let inp = &preset.inputs;

    let top_col = material_rgb(mats, &inp.top_material);
    let sub_col = material_rgb(mats, &inp.sub_material);
    let surf_col = inp.surface_material.as_deref().map(|s| material_rgb(mats, s)).unwrap_or(top_col);

    // Top strip: three material swatches (top, sub, surface).
    let sw = (W - GAUGE_W) / 3;
    fill_rect(&mut img, 0, 0, sw, SWATCH_H, to_u8(top_col));
    fill_rect(&mut img, sw, 0, sw, SWATCH_H, to_u8(sub_col));
    fill_rect(&mut img, 2 * sw, 0, (W - GAUGE_W) - 2 * sw, SWATCH_H, to_u8(surf_col));

    // Main preview panel: deterministic detail noise tinted by materials & life cover.
    let map_w = W - GAUGE_W;
    let map_h = H - SWATCH_H;
    let seed_off = (preset.seed as f32) * 0.137;
    let sun_boost = (0.55 + 0.45 * (preset.sun.elevation_deg / 90.0).clamp(0.0, 1.0)).clamp(0.4, 1.15);
    let cover_col = [72.0, 118.0, 68.0];
    let ice_col = [215.0, 232.0, 245.0];

    for py in 0..map_h {
        for px in 0..map_w {
            let u = (px as f32 / map_w as f32) - 0.5;
            let v = (py as f32 / map_h as f32) - 0.5;
            let p = [u * 0.08 + seed_off, v * 0.08 - seed_off * 0.5, 1.0f32];
            let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            let dir = [p[0] / len, p[1] / len, p[2] / len];
            let rockiness = (1.0 - (inp.regolith_m / 2.0).clamp(0.0, 1.0)) as f32;
            let ds = disp_recipe(dir, DISP_BASE, 0.0005, 0.45, rockiness, 0.3, 0.35, 0.0);
            let h = (ds.h as f64 * 0.5 + 0.5).clamp(0.0, 1.0);
            let mut col = mix3(sub_col, top_col, h);
            if inp.surface_material.is_some() {
                let surf_w = (0.35 * (1.0 - h)).clamp(0.0, 0.6);
                col = mix3(col, surf_col, surf_w);
            }
            if inp.life_cover > 0.01 {
                col = mix3(col, cover_col, inp.life_cover * 0.55 * (0.4 + 0.6 * h));
            }
            if inp.ice_m > 0.1 {
                let ice_w = (inp.ice_m / 20.0).clamp(0.0, 0.85);
                col = mix3(col, ice_col, ice_w);
            }
            let shade = (0.65 + 0.55 * h) * sun_boost;
            let shaded = [col[0] * shade, col[1] * shade, col[2] * shade];
            img.put_pixel(px, SWATCH_H + py, to_u8(shaded));
        }
    }

    // Right strip: 10 normalised input gauges.
    let gauges: [([u8; 3], f64); 10] = [
        ([230, 110, 70], ((inp.temperature_c + 20.0) / 60.0).clamp(0.0, 1.0)),
        ([80, 160, 235], (inp.precipitation_m_yr / 3.0).clamp(0.0, 1.0)),
        ([110, 195, 210], inp.humidity.clamp(0.0, 1.0)),
        ([70, 140, 185], inp.soil_moisture.clamp(0.0, 1.0)),
        ([215, 185, 95], (inp.aridity / 2.5).clamp(0.0, 1.0)),
        ([175, 130, 95], (inp.slope / 0.6).clamp(0.0, 1.0)),
        ([200, 230, 250], (inp.ice_m / 50.0).clamp(0.0, 1.0)),
        ([150, 120, 85], (inp.regolith_m / 4.0).clamp(0.0, 1.0)),
        ([85, 175, 90], inp.life_cover.clamp(0.0, 1.0)),
        ([90, 135, 225], (inp.wave_energy_w_m / 40_000.0).clamp(0.0, 1.0)),
    ];

    let gx = W - GAUGE_W + 10;
    let gw = GAUGE_W - 20;
    let row_h = (H - 20) / gauges.len() as u32;
    for (i, (rgb, val)) in gauges.iter().enumerate() {
        let y = 10 + (i as u32) * row_h;
        fill_rect(&mut img, gx, y + 3, gw, row_h.saturating_sub(8), Rgb([38, 42, 48]));
        let bw = ((gw as f64) * val).round() as u32;
        if bw > 0 {
            fill_rect(&mut img, gx, y + 3, bw, row_h.saturating_sub(8), Rgb(*rgb));
        }
    }

    img
}

fn main() {
    let out_dir = std::env::args().nth(1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("out/scenes"));
    std::fs::create_dir_all(&out_dir).expect("create out/scenes dir");

    let mats = MaterialsTable::load().expect("materials.toml loads");
    let scenes = ScenesTable::load().expect("scenes.toml loads");

    for preset in &scenes.scenes {
        let bare = preset.id.split(':').nth(1).unwrap_or(&preset.id);
        let path = out_dir.join(format!("{bare}.png"));
        let img = render_preset(preset, &mats);
        img.save(&path).unwrap_or_else(|e| panic!("save {}: {e}", path.display()));
        println!(
            "{:<22} {:<10} T={:>5.1}C  P={:>4.2}m/yr  cover={:>4.2}  mat={} -> {}",
            preset.id,
            preset.band,
            preset.inputs.temperature_c,
            preset.inputs.precipitation_m_yr,
            preset.inputs.life_cover,
            preset.inputs.top_material,
            path.display()
        );
    }
    println!("wrote {} scene contact sheets to {}", scenes.scenes.len(), out_dir.display());
}
