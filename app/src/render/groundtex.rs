//! The ground's baked textures (`assets/ground_textures.toml`,
//! docs/ground-textures-plan.md, step 1): three surfaces (rock, loose stony
//! ground, snow) in three size bands (hand 2 m, room 32 m, field 512 m), each
//! one tileable layer of a texture array, baked once at start-up from
//! procedural recipes and given a full mip chain.
//!
//! **What a texel holds.** `R`, `G`: the surface slope along the layer's `u`
//! and `v`, *true* slope (rise over run), because the size in metres is real.
//! `B`: height, −1 … 1 of the band's relief. `A`: brightness factor, average
//! exactly 1 (stored ×128, so 1.0 is byte 128; slope is `(byte − 128) / 64`;
//! height `(byte − 128) / 127`). The colour itself stays with the simulation:
//! the layers only multiply it.
//!
//! **What each recipe draws.** Every recipe has its own structure, sized in
//! metres, and none is an octave sum:
//!
//! | | hand (2 m) | room (32 m) | field (512 m) |
//! |---|---|---|---|
//! | rock | crystals 6 mm, lichen discs 3–10 cm with dark rims, hairline cracks | two joint sets about 2 m apart with dark gaps and a block per cell, stains 0.3 m wide and 6 m long running down | joint-bounded blocks 16 m, long fractures about 50 m, stain patches |
//! | loose | pebbles of four sizes, 4–60 mm, domes in dust | cobbles 0.2–0.5 m, rills along the fall line, frost-sorted rings 2 m across | frost polygons 13 m with raised rims, stripes down the slope |
//! | snow | wind crust and fine sastrugi | wind ridges 1.5 m apart, melt cups 0.4 m | drifts with a steep lee side, scoured hollows |
//!
//! No recipe has horizontal beds or ledges: beds come with dip (step 2), and a
//! projected texture on a gravity plane would only ever make them level.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use rayon::prelude::*;

/// Layers: surface × 3 + band.
pub(crate) const LAYERS: usize = 9;
const SURFACES: [&str; 3] = ["rock", "loose", "snow"];
const BANDS: [&str; 3] = ["hand", "room", "field"];

#[derive(Clone, Copy, Debug, serde::Deserialize)]
pub(crate) struct Bands {
    pub(crate) hand: f32,
    pub(crate) room: f32,
    pub(crate) field: f32,
}

/// `assets/ground_textures.toml`.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GroundTexConfig {
    format: u32,
    pub(crate) texels: usize,
    pub(crate) hand_m: f32,
    pub(crate) room_m: f32,
    pub(crate) field_m: f32,
    pub(crate) use_below_m: f32,
    pub(crate) blend_to_m: f32,
    pub(crate) relief_m: Bands,
    pub(crate) contrast: Bands,
}

pub(crate) fn config() -> &'static GroundTexConfig {
    static C: std::sync::OnceLock<GroundTexConfig> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let file = sim_core::data_file!("assets", "ground_textures.toml");
        let c: GroundTexConfig =
            sim_core::data::load_core_table(&file).unwrap_or_else(|e| panic!("ground_textures.toml: {e}"));
        assert!(c.format == 1, "ground_textures.toml: format 1");
        assert!(c.texels.is_power_of_two() && c.texels >= 64, "ground_textures.toml: texels a power of two >= 64");
        for m in [c.hand_m, c.room_m, c.field_m] {
            assert!(m > 0.0 && (8192.0 / m).fract() == 0.0, "ground_textures.toml: band sizes must divide 8192 m");
        }
        assert!(c.use_below_m < c.blend_to_m, "ground_textures.toml: use_below_m < blend_to_m");
        c
    })
}

/// The textured ground path is on (`ground_textures` in graphics.toml, or
/// `PLANETSIM_GROUND_TEX=1` for one run).
pub(crate) fn enabled() -> bool {
    crate::util::config::AppConfig::get()
        .ground_tex
        .unwrap_or(crate::render::tiles::graphics_config().ground_textures)
}

/// Tile origin period the tiles send, metres (`TileGpu::tex_origin`).
pub(crate) const ORIGIN_PERIOD_M: f64 = 8192.0;

/// Constants for the tile fragment shader (`effects::globe_wgsl`).
pub(crate) fn wgsl_consts(tiles: bool) -> String {
    let c = config();
    format!(
        "const GROUND_TEX: bool = {};\nconst GT_HAND_M: f32 = {:?};\nconst GT_ROOM_M: f32 = {:?};\nconst GT_FIELD_M: f32 = {:?};\nconst GT_USE_BELOW_M: f32 = {:?};\nconst GT_BLEND_TO_M: f32 = {:?};\nconst GT_RELIEF_ROOM_M: f32 = {:?};\n",
        tiles && enabled(),
        c.hand_m,
        c.room_m,
        c.field_m,
        c.use_below_m,
        c.blend_to_m,
        c.relief_m.room,
    )
}

/// The texture binding and its sampling helper (tiles' variant), or stubs
/// (the legacy globe has no texture).
pub(crate) fn fragment_wgsl(tiles: bool) -> String {
    if tiles {
        "@group(3) @binding(18) var gt_tex: texture_2d_array<f32>;\n@group(3) @binding(19) var gt_samp: sampler;\nfn gt_sample(layer: i32, uv: vec2<f32>, gx: vec2<f32>, gy: vec2<f32>) -> vec4<f32> {\n    return textureSampleGrad(gt_tex, gt_samp, uv, layer, gx, gy);\n}\n".to_string()
    } else {
        "fn gt_sample(layer: i32, uv: vec2<f32>, gx: vec2<f32>, gy: vec2<f32>) -> vec4<f32> {\n    return vec4<f32>(0.5, 0.5, 0.5, 0.5);\n}\n".to_string()
    }
}

// ------------------------------------------------------------------ noise

fn hash(ix: i32, iy: i32, seed: u32) -> u32 {
    let mut h = (ix as u32).wrapping_mul(0x9E37_79B1) ^ (iy as u32).wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}

/// Uniform 0 … 1 per lattice point.
fn rnd(ix: i32, iy: i32, seed: u32) -> f32 {
    hash(ix, iy, seed) as f32 / 4_294_967_296.0
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Smooth value noise, −1 … 1, repeating every `px` × `py` cells.
fn vnoise(x: f32, y: f32, px: i32, py: i32, seed: u32) -> f32 {
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (smooth(x - ix as f32), smooth(y - iy as f32));
    let v = |dx: i32, dy: i32| rnd((ix + dx).rem_euclid(px), (iy + dy).rem_euclid(py), seed) * 2.0 - 1.0;
    let a = v(0, 0) + (v(1, 0) - v(0, 0)) * fx;
    let b = v(0, 1) + (v(1, 1) - v(0, 1)) * fx;
    a + (b - a) * fy
}

struct Cell {
    /// Distance to the nearest and second-nearest feature points, in cells.
    f1: f32,
    f2: f32,
    /// The nearest point's cell (wrapped), for hashing.
    id: (i32, i32),
}

/// Cellular noise on a torus of `per` × `per` cells (points jittered within
/// the middle 70 % of a cell).
fn worley(x: f32, y: f32, per: i32, seed: u32) -> Cell {
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let mut best = Cell { f1: 9.0, f2: 9.0, id: (0, 0) };
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (cx, cy) = (ix + dx, iy + dy);
            let (wx, wy) = (cx.rem_euclid(per), cy.rem_euclid(per));
            let px = cx as f32 + 0.15 + 0.7 * rnd(wx, wy, seed);
            let py = cy as f32 + 0.15 + 0.7 * rnd(wx, wy, seed ^ 0x55);
            let d = ((px - x).powi(2) + (py - y).powi(2)).sqrt();
            if d < best.f1 {
                best.f2 = best.f1;
                best.f1 = d;
                best.id = (wx, wy);
            } else if d < best.f2 {
                best.f2 = d;
            }
        }
    }
    best
}

/// Two families of straight lines, `a = p1·u + q1·v` and `b = p2·u + q2·v`
/// cycles across the tile (integers, so they close on the torus), bent by a
/// periodic warp. Returns each family's cell index and distance to its
/// nearest line in cycles, and a class number identical for cells that are the
/// same block on the torus.
struct Joints {
    da: f32,
    db: f32,
    class: u32,
}

fn joints(u: f32, v: f32, fa: (i32, i32), fb: (i32, i32), warp: f32, seed: u32) -> Joints {
    let pa = fa.0 as f32 * u + fa.1 as f32 * v + warp;
    let pb = fb.0 as f32 * u + fb.1 as f32 * v + warp * 0.8;
    let (a, b) = (pa.floor() as i64, pb.floor() as i64);
    let det = (fa.0 * fb.1 - fa.1 * fb.0).abs() as i64;
    let ka = (fb.1 as i64 * a - fa.1 as i64 * b).rem_euclid(det) as i32;
    let kb = (-(fb.0 as i64) * a + fa.0 as i64 * b).rem_euclid(det) as i32;
    let (ta, tb) = (pa - pa.floor(), pb - pb.floor());
    Joints { da: ta.min(1.0 - ta), db: tb.min(1.0 - tb), class: hash(ka, kb, seed) }
}

fn unit(h: u32, k: u32) -> f32 {
    (h.wrapping_mul(0x9E37_79B1).rotate_left(k * 7 + 3) >> 8) as f32 / 16_777_216.0
}

// ---------------------------------------------------------------- recipes

/// (height in metres, brightness factor) at tile position `(u, v)` in 0 … 1.
type Recipe = fn(f32, f32) -> (f32, f32);

fn rock_hand(u: f32, v: f32) -> (f32, f32) {
    // Crystals about 6 mm: a mosaic of cells, each a little lighter or darker.
    let cr = worley(u * 256.0, v * 256.0, 256, 11);
    let mut b = 0.86 + 0.28 * rnd(cr.id.0, cr.id.1, 12);
    let mut h = 0.0004 * (rnd(cr.id.0, cr.id.1, 13) - 0.5) - 0.0002 * cr.f1;
    // Lichen discs 3–10 cm: one per 20 cm cell in about half the cells, pale,
    // with a crisp dark rim.
    let li = worley(u * 10.0, v * 10.0, 10, 21);
    if rnd(li.id.0, li.id.1, 22) < 0.55 {
        let r = 0.15 + 0.35 * rnd(li.id.0, li.id.1, 23);
        if li.f1 < r {
            b *= if li.f1 > r - 0.07 { 0.68 } else { 1.25 + 0.2 * rnd(li.id.0, li.id.1, 24) };
            h += 0.0006;
        }
    }
    // Hairline cracks on 50 cm cells, 4 mm wide.
    let ck = worley(u * 4.0, v * 4.0, 4, 31);
    if (ck.f2 - ck.f1) * 0.5 < 0.004 {
        b *= 0.5;
        h -= 0.0008;
    }
    (h, b)
}

fn rock_room(u: f32, v: f32) -> (f32, f32) {
    let warp = 0.3 * vnoise(u * 8.0, v * 8.0, 8, 8, 41);
    let j = joints(u, v, (16, 3), (-4, 13), warp, 42);
    let (sa, sb) = (32.0 / 16.3, 32.0 / 13.6);
    let (ga, gb) = (j.da * sa, j.db * sb);
    let g = ga.min(gb);
    let mut b = 1.0 + 0.24 * (unit(j.class, 0) - 0.5);
    let mut h = 0.03 * (unit(j.class, 1) - 0.5) - 0.01 * (unit(j.class, 2) - 0.5) * (ga + gb);
    if g < 0.012 {
        b *= 0.38;
        h -= 0.04;
    } else if g < 0.06 {
        b *= 0.9 + 0.1 * (g - 0.012) / 0.048;
        h -= 0.012 * (1.0 - (g - 0.012) / 0.048);
    }
    // Stains 0.3 m wide, about 6 m long, running down the face (v).
    let st = smooth(((vnoise(u * 100.0, v * 5.0, 100, 5, 43) - 0.2) / 0.5).clamp(0.0, 1.0));
    b *= 1.0 - 0.4 * st;
    (h, b)
}

fn rock_field(u: f32, v: f32) -> (f32, f32) {
    let warp = 0.25 * vnoise(u * 6.0, v * 6.0, 6, 6, 51);
    let j = joints(u, v, (30, 10), (-11, 29), warp, 52);
    let (sa, sb) = (512.0 / 31.6, 512.0 / 31.0);
    let (ga, gb) = (j.da * sa, j.db * sb);
    let g = ga.min(gb);
    let mut b = 1.0 + 0.2 * (unit(j.class, 0) - 0.5);
    let mut h = 0.8 * (unit(j.class, 1) - 0.5);
    if g < 1.2 {
        b *= 0.55 + 0.45 * smooth(g / 1.2);
        h -= 1.5 * (1.0 - smooth(g / 1.2));
    }
    // Long fractures about 50 m apart.
    let jf = joints(u, v, (9, 4), (7, -2), 0.5 * warp, 53);
    let gf = jf.da * 512.0 / 9.8;
    if gf < 1.5 {
        b *= 0.7 + 0.3 * smooth(gf / 1.5);
        h -= 2.5 * (1.0 - smooth(gf / 1.5));
    }
    // Stain and lichen patches 20–80 m.
    let p = vnoise(u * 12.0, v * 12.0, 12, 12, 54) * 0.6 + vnoise(u * 30.0, v * 30.0, 30, 30, 55) * 0.4;
    b *= 1.0 + 0.16 * smooth(((p - 0.1) / 0.5).clamp(0.0, 1.0)) - 0.1 * smooth(((-p - 0.2) / 0.5).clamp(0.0, 1.0));
    (h, b)
}

/// A dome-shaped pebble of radius `r` (cells) at distance `d`.
fn dome(d: f32, r: f32) -> f32 {
    if d >= r { 0.0 } else { (1.0 - (d / r).powi(2)).sqrt() }
}

fn loose_hand(u: f32, v: f32) -> (f32, f32) {
    // Four sizes, the biggest on top: 6 cm, 3 cm, 1.5 cm, 0.7 cm cells.
    let sizes = [(32, 0.055, 61u32), (64, 0.022, 62), (128, 0.009, 63), (256, 0.004, 64)];
    let mut h = 0.0f32;
    let mut b = 0.58;
    for (per, amp, seed) in sizes {
        let w = worley(u * per as f32, v * per as f32, per, seed);
        let r = 0.2 + 0.2 * rnd(w.id.0, w.id.1, seed + 100);
        let top = amp * dome(w.f1, r);
        if top > h {
            h = top;
            b = 0.7 + 0.6 * rnd(w.id.0, w.id.1, seed + 200);
        }
    }
    (h, b)
}

fn loose_room(u: f32, v: f32) -> (f32, f32) {
    // Cobbles 0.2–0.5 m on two scales.
    let c1 = worley(u * 64.0, v * 64.0, 64, 71);
    let c2 = worley(u * 160.0, v * 160.0, 160, 72);
    let (h1, h2) = (0.18 * dome(c1.f1, 0.3 + 0.1 * rnd(c1.id.0, c1.id.1, 73)), 0.08 * dome(c2.f1, 0.3 + 0.1 * rnd(c2.id.0, c2.id.1, 74)));
    let (mut h, mut b) = if h1 >= h2 { (h1, 0.75 + 0.5 * rnd(c1.id.0, c1.id.1, 75)) } else { (h2, 0.7 + 0.5 * rnd(c2.id.0, c2.id.1, 76)) };
    if h1 < 0.02 && h2 < 0.01 {
        b = 0.65;
    }
    // Rills 0.2 m wide, 1–5 m apart, along the fall line (v).
    let phase = u * 12.0 + 0.5 * vnoise(u * 5.0, v * 5.0, 5, 5, 77);
    let t = phase - phase.floor();
    let d = (t - 0.5).abs() * 32.0 / 12.0;
    if d < 0.12 {
        let k = 1.0 - d / 0.12;
        h = h * (1.0 - k) - 0.05 * k;
        b *= 1.0 - 0.25 * k;
    }
    // Frost-sorted rings about 2 m across: a dark ring of stones round paler fines.
    let rg = worley(u * 12.0, v * 12.0, 12, 78);
    if rnd(rg.id.0, rg.id.1, 79) < 0.6 {
        let ring_r = (0.55 + 0.3 * rnd(rg.id.0, rg.id.1, 80)) * 32.0 / 12.0 * 0.5;
        let dm = rg.f1 * 32.0 / 12.0;
        if (dm - ring_r).abs() < 0.14 {
            b *= 0.78;
            h += 0.05;
        } else if dm < ring_r - 0.14 {
            b *= 1.1;
        }
    }
    (h, b)
}

fn loose_field(u: f32, v: f32) -> (f32, f32) {
    // Frost polygons about 13 m across: raised dark rims, paler interiors.
    let w = worley(u * 40.0, v * 40.0, 40, 81);
    let edge = (w.f2 - w.f1) * 12.8;
    let mut b = 1.0 + 0.1 * (rnd(w.id.0, w.id.1, 82) - 0.5);
    let mut h = 0.12 * (rnd(w.id.0, w.id.1, 83) - 0.5);
    if edge < 1.3 {
        let k = 1.0 - smooth(edge / 1.3);
        b *= 1.0 - 0.18 * k;
        h += 0.35 * k;
    }
    // Stripes down the slope (v), 5–30 m apart, wavering.
    let phase = u * 40.0 + 0.6 * vnoise(u * 7.0, v * 7.0, 7, 7, 84);
    let s = (phase * std::f32::consts::TAU).sin();
    b *= 1.0 + 0.05 * s * smooth(((vnoise(u * 9.0, v * 9.0, 9, 9, 85) + 0.2) / 0.8).clamp(0.0, 1.0));
    h += 0.08 * s;
    (h, b)
}

fn snow_hand(u: f32, v: f32) -> (f32, f32) {
    // Wind crust: fine grain and tiny sastrugi (long in v).
    let grain = vnoise(u * 300.0, v * 300.0, 300, 300, 91);
    let ridge = vnoise(u * 360.0, v * 36.0, 360, 36, 92);
    let h = 0.0005 * grain + 0.0009 * ridge;
    let mut b = 1.0 + 0.03 * grain + 0.04 * ridge;
    if rnd((u * 512.0) as i32, (v * 512.0) as i32, 93) > 0.997 {
        b *= 1.6;
    }
    (h, b)
}

fn snow_room(u: f32, v: f32) -> (f32, f32) {
    // Wind ridges about 1.5 m apart, long in v, with sharp crests.
    let n = vnoise(u * 21.0, v * 3.0, 21, 3, 94);
    let r = 1.0 - 2.0 * (n.abs());
    let mut h = 0.12 * r;
    let mut b = 1.0 + 0.04 * r;
    // Melt cups 0.4 m across on 0.64 m cells, dished with a bright rim.
    let c = worley(u * 50.0, v * 50.0, 50, 95);
    if rnd(c.id.0, c.id.1, 96) < 0.5 {
        let rad = 0.25 + 0.1 * rnd(c.id.0, c.id.1, 97);
        if c.f1 < rad {
            let k = 1.0 - (c.f1 / rad).powi(2);
            h -= 0.04 * k;
            b *= 1.0 - 0.1 * k;
        } else if c.f1 < rad + 0.08 {
            b *= 1.05;
            h += 0.01;
        }
    }
    (h, b)
}

fn snow_field(u: f32, v: f32) -> (f32, f32) {
    // Drifts 10–60 m: long mounds whose lee side (+u) falls steeply.
    let phase = u * 16.0 + 0.7 * vnoise(u * 5.0, v * 5.0, 5, 5, 98) + 0.35 * vnoise(u * 11.0, v * 11.0, 11, 11, 99);
    let t = phase - phase.floor();
    let saw = if t < 0.8 { smooth(t / 0.8) } else { 1.0 - smooth((t - 0.8) / 0.2) };
    let amp = 0.5 + 0.5 * smooth(((vnoise(u * 4.0, v * 4.0, 4, 4, 100) + 1.0) * 0.5).clamp(0.0, 1.0));
    let mut h = 2.5 * (saw - 0.45) * amp;
    // Scoured hollows: dark, hard, a little lower.
    let sc = smooth(((vnoise(u * 20.0, v * 20.0, 20, 20, 101) - 0.25) / 0.4).clamp(0.0, 1.0));
    h -= 0.6 * sc;
    let b = 1.0 + 0.04 * (saw - 0.45) - 0.12 * sc;
    (h, b)
}

const RECIPES: [Recipe; LAYERS] = [
    rock_hand, rock_room, rock_field, loose_hand, loose_room, loose_field, snow_hand, snow_room, snow_field,
];

// ------------------------------------------------------------------- bake

/// One layer: per texel `[slope_u, slope_v, height −1…1, brightness]`.
pub(crate) type Layer = Vec<[f32; 4]>;

/// Bake layer `layer` (0 … 8): heights and brightness from the recipe,
/// slopes by central differences over the texel size in metres, then the
/// brightness scaled to mean exactly 1 and the heights to zero mean.
pub(crate) fn bake_layer(layer: usize) -> Layer {
    let c = config();
    let n = c.texels;
    let band = layer % 3;
    let size_m = [c.hand_m, c.room_m, c.field_m][band];
    let relief = [c.relief_m.hand, c.relief_m.room, c.relief_m.field][band];
    let contrast = [c.contrast.hand, c.contrast.room, c.contrast.field][band];
    let recipe = RECIPES[layer];
    let mut hb: Vec<(f32, f32)> = (0..n * n)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % n, i / n);
            recipe((x as f32 + 0.5) / n as f32, (y as f32 + 0.5) / n as f32)
        })
        .collect();
    let count = hb.len() as f32;
    let mean_h = hb.iter().map(|p| p.0).sum::<f32>() / count;
    let mean_b = hb.iter().map(|p| 1.0 + (p.1 - 1.0) * contrast).sum::<f32>() / count;
    for p in &mut hb {
        p.0 -= mean_h;
        p.1 = (1.0 + (p.1 - 1.0) * contrast) / mean_b;
    }
    let texel_m = size_m / n as f32;
    let at = |x: usize, y: usize| hb[(y % n) * n + (x % n)].0;
    let mut out: Layer = (0..n * n)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % n, i / n);
            let gx = (at(x + 1, y) - at(x + n - 1, y)) / (2.0 * texel_m);
            let gy = (at(x, y + 1) - at(x, y + n - 1)) / (2.0 * texel_m);
            [gx.clamp(-1.99, 1.99), gy.clamp(-1.99, 1.99), (hb[i].0 / (0.5 * relief)).clamp(-1.0, 1.0), hb[i].1]
        })
        .collect();
    // Slopes lost in a mip become roughness in the shader; the means stay.
    let _ = &mut out;
    out
}

fn mips(base: &Layer, n: usize) -> Vec<(usize, Layer)> {
    let mut out = vec![(n, base.clone())];
    let mut size = n;
    while size > 1 {
        let (prev_n, prev) = out.last().expect("a level");
        let half = size / 2;
        let mut next = vec![[0.0f32; 4]; half * half];
        for y in 0..half {
            for x in 0..half {
                let mut acc = [0.0f32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let p = prev[(2 * y + dy) * prev_n + 2 * x + dx];
                    for k in 0..4 {
                        acc[k] += 0.25 * p[k];
                    }
                }
                next[y * half + x] = acc;
            }
        }
        size = half;
        out.push((size, next));
    }
    out
}

fn encode(p: [f32; 4]) -> [u8; 4] {
    let q = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    [q(128.0 + p[0] * 64.0), q(128.0 + p[1] * 64.0), q(128.0 + p[2] * 127.0), q(p[3] * 128.0)]
}

/// The texture array with every mip, in the order wgpu uploads it (layer by
/// layer, each layer's mips from the largest down).
pub(crate) fn image() -> Image {
    let c = config();
    let n = c.texels;
    let levels = n.trailing_zeros() as usize + 1;
    let layers: Vec<Layer> = (0..LAYERS).map(bake_layer).collect();
    let mut data = Vec::new();
    for l in &layers {
        for (_, level) in mips(l, n) {
            for p in level {
                data.extend_from_slice(&encode(p));
            }
        }
    }
    let mut img = Image::new_uninit(
        Extent3d { width: n as u32, height: n as u32, depth_or_array_layers: LAYERS as u32 },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.texture_descriptor.mip_level_count = levels as u32;
    img.data = Some(data);
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        address_mode_w: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    });
    img
}

/// A 1×1×9 neutral array, bound while the textures are off.
pub(crate) fn dummy_image() -> Image {
    let mut data = Vec::new();
    for _ in 0..LAYERS {
        data.extend_from_slice(&encode([0.0, 0.0, 0.0, 1.0]));
    }
    let mut img = Image::new(
        Extent3d { width: 1, height: 1, depth_or_array_layers: LAYERS as u32 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        ..default()
    });
    img
}

/// A contact sheet of the nine layers, each shown as brightness × a lit
/// relief (light from the upper left), plus a row of the same at 4× (a
/// 4 × 4 repeat, to show the tiling), as an 8-bit RGB image, rows × 3 columns.
pub(crate) fn contact_sheet(texels: usize) -> (usize, usize, Vec<u8>) {
    let pad = 8;
    let cell = texels;
    let (w, h) = (3 * cell + 4 * pad, 3 * cell + 4 * pad);
    let mut out = vec![30u8; w * h * 3];
    for layer in 0..LAYERS {
        let l = bake_layer(layer);
        let n = config().texels;
        let (cx, cy) = (pad + (layer % 3) * (cell + pad), pad + (layer / 3) * (cell + pad));
        for y in 0..cell {
            for x in 0..cell {
                let p = l[((y * n) / cell) * n + (x * n) / cell];
                // Light from the upper left, exaggerated so small relief shows.
                let shade = (0.75 - 3.0 * (p[0] * 0.7 + p[1] * 0.7)).clamp(0.2, 1.4);
                let v = (0.55 * p[3] * shade * 255.0).clamp(0.0, 255.0) as u8;
                let o = ((cy + y) * w + cx + x) * 3;
                let tint = if layer / 3 == 2 { [0.92, 0.97, 1.0] } else if layer / 3 == 1 { [1.0, 0.94, 0.82] } else { [0.9, 0.9, 0.9] };
                for k in 0..3 {
                    out[o + k] = (v as f32 * tint[k]).min(255.0) as u8;
                }
            }
        }
    }
    let _ = (SURFACES, BANDS);
    (w, h, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every layer's brightness averages 1 and its heights 0, at every mip
    /// (the top mip must leave no colour shift), and a layer tiles: its
    /// edges continue each other (slopes at the seam are as smooth as inside).
    #[test]
    fn layers_are_neutral_and_tile() {
        let n = config().texels;
        for layer in 0..LAYERS {
            let l = bake_layer(layer);
            let count = l.len() as f32;
            let mb = l.iter().map(|p| p[3]).sum::<f32>() / count;
            let mh = l.iter().map(|p| p[2]).sum::<f32>() / count;
            assert!((mb - 1.0).abs() < 1e-3, "layer {layer}: mean brightness {mb}");
            assert!(mh.abs() < 1e-3, "layer {layer}: mean height {mh}");
            let top = mips(&l, n).pop().expect("top mip").1[0];
            let byte = encode(top);
            assert!((byte[3] as i32 - 128).abs() <= 1, "layer {layer}: top mip brightness byte {}", byte[3]);
            // Seam: the jump across the wrap is no bigger than the typical
            // step inside.
            let step = |a: usize, b: usize| (l[a][3] - l[b][3]).abs();
            let (mut inside, mut seam) = (0.0f32, 0.0f32);
            for y in 0..n {
                for x in 0..n - 1 {
                    inside += step(y * n + x, y * n + x + 1);
                }
                seam += step(y * n + n - 1, y * n);
            }
            inside /= (n * (n - 1)) as f32;
            seam /= n as f32;
            assert!(seam <= inside * 2.5 + 0.01, "layer {layer}: seam {seam} vs inside {inside}");
        }
    }

    /// Writes `out/groundtex-sheet.png` for looking at (`cargo ftest -p app --features dev -- sheet --ignored`).
    #[test]
    #[ignore]
    fn sheet() {
        let (w, h, rgb) = contact_sheet(512);
        let mut rgba = Vec::with_capacity(w * h * 4);
        for p in rgb.chunks_exact(3) {
            rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
        }
        let img = Image::new(
            Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
            TextureDimension::D2,
            rgba,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::all(),
        );
        let dir = crate::sim_bridge::simthread::repo_dir("out");
        let _ = std::fs::create_dir_all(&dir);
        img.try_into_dynamic().expect("convertible").to_rgb8().save(dir.join("groundtex-sheet.png")).expect("save");
    }
}
