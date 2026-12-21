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
//! | litter | dead blades 6–10 cm and leaf bits 2–4 cm, pale, on dark humus | moss and humus patches about 1.3 m among paler dead grass, hummocks 2 m | none (neutral: the far cover colour stays as it is) |
//!
//! No recipe has horizontal beds or ledges: beds come with dip (step 2), and a
//! projected texture on a gravity plane would only ever make them level.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use rayon::prelude::*;

/// Layers: surface × 3 + band (four surfaces: rock, loose, snow, plant litter).
pub(crate) const LAYERS: usize = 12;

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
    /// The nearest point's cell (wrapped), for hashing, and the second nearest's.
    id: (i32, i32),
    id2: (i32, i32),
    /// The query point minus the nearest feature point, in cells.
    off: (f32, f32),
}

/// Cellular noise on a torus of `per` × `per` cells (points jittered within
/// the middle 70 % of a cell).
fn worley(x: f32, y: f32, per: i32, seed: u32) -> Cell {
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let mut best = Cell { f1: 9.0, f2: 9.0, id: (0, 0), id2: (0, 0), off: (0.0, 0.0) };
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (cx, cy) = (ix + dx, iy + dy);
            let (wx, wy) = (cx.rem_euclid(per), cy.rem_euclid(per));
            let px = cx as f32 + 0.15 + 0.7 * rnd(wx, wy, seed);
            let py = cy as f32 + 0.15 + 0.7 * rnd(wx, wy, seed ^ 0x55);
            let d = ((px - x).powi(2) + (py - y).powi(2)).sqrt();
            if d < best.f1 {
                best.f2 = best.f1;
                best.id2 = best.id;
                best.f1 = d;
                best.id = (wx, wy);
                best.off = (x - px, y - py);
            } else if d < best.f2 {
                best.f2 = d;
                best.id2 = (wx, wy);
            }
        }
    }
    best
}

// ---------------------------------------------------------------- recipes

/// (height in metres, brightness factor) at tile position `(u, v)` in 0 … 1.
type Recipe = fn(f32, f32) -> (f32, f32);

/// A stone in the nearest cell of a cellular grid: `per` cells across the tile, a stone in `prob` of the cells,
/// semi-minor radius `radius.0 … radius.1` (cell units), stretched up to `aspect` along a random direction. Returns the
/// dome height 0 … 1 (0 outside a stone or in a cell with none) and the stone's own random number.
fn stone(u: f32, v: f32, per: i32, seed: u32, prob: f32, radius: (f32, f32), aspect: f32) -> (f32, f32) {
    let (rmin, rmax) = radius;
    let w = worley(u * per as f32, v * per as f32, per, seed);
    let (cx, cy) = w.id;
    if rnd(cx, cy, seed + 1) >= prob {
        return (0.0, 0.0);
    }
    let r = rmin + (rmax - rmin) * rnd(cx, cy, seed + 2);
    let asp = 1.0 + (aspect - 1.0) * rnd(cx, cy, seed + 3);
    let a = rnd(cx, cy, seed + 4) * std::f32::consts::PI;
    let (s, c) = a.sin_cos();
    let (dx, dy) = (w.off.0 * c + w.off.1 * s, -w.off.0 * s + w.off.1 * c);
    let e = ((dx / asp).powi(2) + dy.powi(2)).sqrt() / r;
    (dome(e, 1.0), rnd(cx, cy, seed + 5))
}

/// Whether the edge between the nearest and second-nearest cells of `w` is a joint: decided per edge (the same for
/// both sides), so a joint runs along an edge and ends where the next edge has none.
fn edge_open(w: &Cell, per: i32, seed: u32, prob: f32) -> bool {
    let a = w.id.0 + w.id.1 * per;
    let b = w.id2.0 + w.id2.1 * per;
    let (lo, hi) = (a.min(b), a.max(b));
    rnd(lo, hi, seed) < prob
}

fn rock_hand(u: f32, v: f32) -> (f32, f32) {
    // Crystals about 6 mm: a mosaic, each lighter or darker (strong grain), with a fine speckle.
    let cr = worley(u * 256.0, v * 256.0, 256, 11);
    let mut b = 0.78 + 0.44 * rnd(cr.id.0, cr.id.1, 12) + 0.05 * vnoise(u * 900.0, v * 900.0, 900, 900, 14);
    let mut h = 0.0012 * (rnd(cr.id.0, cr.id.1, 13) - 0.5) - 0.0006 * cr.f1;
    // Lichen: in clusters (a cluster mask 0.5 m across), fewer, irregular lobed edges, a little paler.
    let cluster = smooth(((vnoise(u * 4.0, v * 4.0, 4, 4, 15) - 0.1) / 0.5).clamp(0.0, 1.0));
    if cluster > 0.0 {
        let wu = u * 12.0 + 0.35 * vnoise(u * 50.0, v * 50.0, 50, 50, 16);
        let wv = v * 12.0 + 0.35 * vnoise(u * 50.0, v * 50.0, 50, 50, 17);
        let li = worley(wu, wv, 12, 21);
        if rnd(li.id.0, li.id.1, 22) < 0.5 * cluster {
            let r = 0.12 + 0.3 * rnd(li.id.0, li.id.1, 23);
            if li.f1 < r {
                b *= if li.f1 > r - 0.05 { 0.9 } else { 1.1 + 0.08 * rnd(li.id.0, li.id.1, 24) };
                h += 0.0012;
            }
        }
    }
    // Hairline cracks on 50 cm cells, wavering, in about half the places.
    let wu = u * 4.0 + 0.15 * vnoise(u * 16.0, v * 16.0, 16, 16, 18);
    let wv = v * 4.0 + 0.15 * vnoise(u * 16.0, v * 16.0, 16, 16, 19);
    let ck = worley(wu, wv, 4, 31);
    if (ck.f2 - ck.f1) * 0.5 < 0.004 && edge_open(&ck, 4, 32, 0.5) {
        b *= 0.55;
        h -= 0.0025;
    }
    (h, b)
}

fn rock_room(u: f32, v: f32) -> (f32, f32) {
    // Blocks of uneven size (cells of about 6 m, bent), joints only on some of their edges so they end against
    // others and leave intact rock between; a finer, fainter set (about 2 m) in a fraction of places.
    let warp = 0.4 * vnoise(u * 6.0, v * 6.0, 6, 6, 41);
    let wu = u * 6.0 + warp;
    let wv = v * 6.0 + 0.8 * warp + 0.25 * vnoise(u * 14.0, v * 14.0, 14, 14, 44);
    let w = worley(wu, wv, 6, 42);
    let m = 32.0 / 6.0;
    let edge = (w.f2 - w.f1) * 0.5 * m; // metres to the nearest cell boundary, roughly
    let mut b = 1.0 + 0.2 * (rnd(w.id.0, w.id.1, 43) - 0.5);
    let mut h = 0.12 * (rnd(w.id.0, w.id.1, 45) - 0.5);
    if edge_open(&w, 6, 46, 0.4) {
        if edge < 0.05 {
            b *= 0.4;
            h -= 0.05;
        } else if edge < 0.25 {
            let k = 1.0 - (edge - 0.05) / 0.2;
            b *= 1.0 - 0.3 * k;
            h -= 0.03 * k;
        }
    }
    let fine_zone = smooth(((vnoise(u * 5.0, v * 5.0, 5, 5, 47) - 0.1) / 0.4).clamp(0.0, 1.0));
    if fine_zone > 0.0 {
        let f = worley(u * 16.0 + 0.3 * warp, v * 16.0 + 0.3 * warp, 16, 48);
        let fe = (f.f2 - f.f1) * 0.5 * 2.0;
        if fe < 0.04 && edge_open(&f, 16, 49, 0.45 * fine_zone) {
            b *= 0.6;
            h -= 0.02;
        }
    }
    // Stains 0.3 m wide running down the face (v), broken, and only in places.
    let st = smooth(((vnoise(u * 100.0, v * 5.0, 100, 5, 50) - 0.3) / 0.4).clamp(0.0, 1.0));
    let zone = smooth(((vnoise(u * 4.0, v * 4.0, 4, 4, 51) - 0.0) / 0.4).clamp(0.0, 1.0));
    b *= 1.0 - 0.3 * st * zone;
    (h, b)
}

fn rock_field(u: f32, v: f32) -> (f32, f32) {
    // Large blocks (cells of about 60 m, bent): joints on under half their edges, wide and shallow, so most of the
    // ground is intact rock; patches of stain and lichen 20–100 m across, low in contrast.
    let warp = 0.5 * vnoise(u * 3.0, v * 3.0, 3, 3, 52);
    let wu = u * 8.0 + warp;
    let wv = v * 8.0 + 0.7 * warp + 0.3 * vnoise(u * 7.0, v * 7.0, 7, 7, 53);
    let w = worley(wu, wv, 8, 54);
    let edge = (w.f2 - w.f1) * 0.5 * (512.0 / 8.0);
    let mut b = 1.0 + 0.16 * (rnd(w.id.0, w.id.1, 55) - 0.5);
    let mut h = 1.2 * (rnd(w.id.0, w.id.1, 56) - 0.5);
    if edge_open(&w, 8, 57, 0.3) && edge < 2.5 {
        let k = 1.0 - smooth(edge / 2.5);
        b *= 1.0 - 0.3 * k;
        h -= 1.8 * k;
    }
    let p = vnoise(u * 10.0, v * 10.0, 10, 10, 58) * 0.6 + vnoise(u * 27.0, v * 27.0, 27, 27, 59) * 0.4;
    b *= 1.0 + 0.1 * smooth(((p - 0.1) / 0.5).clamp(0.0, 1.0)) - 0.08 * smooth(((-p - 0.2) / 0.5).clamp(0.0, 1.0));
    (h, b)
}

/// A dome-shaped pebble of radius `r` (cells) at distance `d`.
fn dome(d: f32, r: f32) -> f32 {
    if d >= r { 0.0 } else { (1.0 - (d / r).powi(2)).sqrt() }
}

fn loose_hand(u: f32, v: f32) -> (f32, f32) {
    // Mixed rounded stones 4–64 mm, long axes at random, in sand: the biggest on top. Low contrast.
    let mut h = 0.0f32;
    let mut b = 0.94 + 0.04 * vnoise(u * 200.0, v * 200.0, 200, 200, 60); // sand
    let sizes = [(28, 0.6, 1.5, 0.011, 61u32), (70, 0.7, 1.5, 0.006, 65), (150, 0.8, 1.4, 0.003, 69)];
    for (per, prob, asp, amp, seed) in sizes {
        let (d, r) = stone(u, v, per, seed, prob, (0.28, 0.42), asp);
        let top = amp * d;
        if top > h {
            h = top;
            b = 0.82 + 0.34 * r;
        }
    }
    (h, b)
}

fn loose_room(u: f32, v: f32) -> (f32, f32) {
    // Cobbles 0.2–0.5 m and gravel among them, thick in some places and sandy in others, long axes at random.
    let density = smooth(((vnoise(u * 5.0, v * 5.0, 5, 5, 71) + 0.5) / 1.2).clamp(0.0, 1.0));
    let mut h = 0.0f32;
    let mut b = 0.93 + 0.05 * vnoise(u * 60.0, v * 60.0, 60, 60, 72);
    let (d1, r1) = stone(u, v, 48, 73, 0.2 + 0.55 * density, (0.28, 0.42), 1.6);
    let (d2, r2) = stone(u, v, 130, 77, 0.3 + 0.5 * density, (0.28, 0.42), 1.4);
    let (t1, t2) = (0.15 * d1, 0.06 * d2);
    if t1 >= t2 && t1 > 0.0 {
        h = t1;
        b = 0.8 + 0.36 * r1;
    } else if t2 > 0.0 {
        h = t2;
        b = 0.82 + 0.34 * r2;
    }
    // Short rills along the fall line (v), here and there.
    let rills = smooth(((vnoise(u * 12.0, v * 40.0, 12, 40, 81) - 0.35) / 0.3).clamp(0.0, 1.0));
    if rills > 0.0 {
        let phase = u * 10.0 + 0.6 * vnoise(u * 5.0, v * 5.0, 5, 5, 82);
        let d = ((phase - phase.floor()) - 0.5).abs() * 3.2;
        if d < 0.1 {
            let k = (1.0 - d / 0.1) * rills;
            h = h * (1.0 - k) - 0.03 * k;
            b *= 1.0 - 0.1 * k;
        }
    }
    (h, b)
}

fn loose_field(u: f32, v: f32) -> (f32, f32) {
    // Patches (a hundred metres across) where frost has sorted the ground into polygons about 13 m across with
    // raised, darker rims, and patches with none; uneven brightness over both.
    let mask = smooth(((vnoise(u * 4.0, v * 4.0, 4, 4, 83) + 0.1) / 0.5).clamp(0.0, 1.0));
    let tone = vnoise(u * 9.0, v * 9.0, 9, 9, 84);
    let mut b = 1.0 + 0.08 * tone;
    let mut h = 0.3 * vnoise(u * 14.0, v * 14.0, 14, 14, 85);
    if mask > 0.0 {
        let w = worley(u * 40.0, v * 40.0, 40, 86);
        let edge = (w.f2 - w.f1) * 12.8;
        h += mask * 0.2 * (rnd(w.id.0, w.id.1, 87) - 0.5);
        if edge < 1.5 && rnd(w.id.0, w.id.1, 88) < 0.85 {
            let k = (1.0 - smooth(edge / 1.5)) * mask;
            b *= 1.0 - 0.12 * k;
            h += 0.3 * k;
        }
    }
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
    // Wind ridges about 1.5 m apart: wavering, short, broken, and running a different way (along v, along u or
    // diagonal) in different places, a patch about 10 m across each.
    let warp = 1.5 * vnoise(u * 2.0, v * 2.0, 2, 2, 94) + 0.4 * vnoise(u * 5.0, v * 5.0, 5, 5, 95);
    let zone = vnoise(u * 3.0, v * 3.0, 3, 3, 104);
    let along = if zone < -0.25 { u * 21.0 } else if zone > 0.25 { v * 21.0 } else { (u + v) * 15.0 };
    let phase = along + warp;
    let t = phase - phase.floor();
    let ridge = (1.0 - 2.0 * (t - 0.5).abs()).max(0.0);
    let present = smooth(((vnoise(u * 14.0, v * 14.0, 14, 14, 96) + 0.1) / 0.5).clamp(0.0, 1.0));
    let r = ridge * ridge * present;
    let h = 0.07 * r + 0.03 * vnoise(u * 30.0, v * 30.0, 30, 30, 97);
    let b = 1.0 + 0.04 * r + 0.015 * vnoise(u * 80.0, v * 80.0, 80, 80, 98);
    (h, b)
}

fn snow_field(u: f32, v: f32) -> (f32, f32) {
    // Drifts 10–60 m: mounds whose lee side (+u) falls steeply, bent and broken, strong in some places and
    // faint in others; scoured hollows.
    let phase = u * 16.0 + 1.1 * vnoise(u * 5.0, v * 5.0, 5, 5, 99) + 0.6 * vnoise(u * 11.0, v * 11.0, 11, 11, 100);
    let t = phase - phase.floor();
    let saw = if t < 0.8 { smooth(t / 0.8) } else { 1.0 - smooth((t - 0.8) / 0.2) };
    let amp = 0.15 + 0.85 * smooth(((vnoise(u * 4.0, v * 4.0, 4, 4, 101) + 0.3) / 0.9).clamp(0.0, 1.0));
    let broken = smooth(((vnoise(u * 8.0, v * 14.0, 8, 14, 102) + 0.3) / 0.6).clamp(0.0, 1.0));
    let mut h = 2.0 * (saw - 0.45) * amp * broken;
    let sc = smooth(((vnoise(u * 20.0, v * 20.0, 20, 20, 103) - 0.25) / 0.4).clamp(0.0, 1.0));
    h -= 0.5 * sc;
    let b = 1.0 + 0.04 * (saw - 0.45) * amp - 0.1 * sc;
    (h, b)
}

fn litter_hand(u: f32, v: f32) -> (f32, f32) {
    // The ground under plant cover: pale dead blades (long, thin) and leaf bits 2–4 cm on dark humus and moss;
    // the topmost wins. Heights in metres.
    let mut h = 0.0f32;
    let mut b = 0.70 + 0.05 * vnoise(u * 40.0, v * 40.0, 40, 40, 80); // humus and moss, 5 cm mottles
    let parts = [(60, 0.7, 1.6, 0.004, 81u32), (90, 0.8, 4.0, 0.003, 83), (140, 0.8, 5.0, 0.002, 85)];
    for (per, prob, asp, amp, seed) in parts {
        let (d, r) = stone(u, v, per, seed, prob, (0.3, 0.45), asp);
        let top = amp * d;
        if top > h {
            h = top;
            b = 0.95 + 0.35 * r;
        }
    }
    (h, b)
}

fn litter_room(u: f32, v: f32) -> (f32, f32) {
    // Mat: dark moss and humus patches about 1.3 m among paler dead grass, on low hummocks 2 m apart.
    let patch = vnoise(u * 24.0, v * 24.0, 24, 24, 90);
    let w = worley(u * 16.0, v * 16.0, 16, 92);
    let hummock = smooth(((0.55 - w.f1) / 0.55).clamp(0.0, 1.0));
    let h = 0.08 * hummock;
    let b = 1.0 + 0.16 * (2.0 * patch).clamp(-1.0, 1.0) + 0.05 * (hummock - 0.5);
    (h, b)
}

fn litter_field(_u: f32, _v: f32) -> (f32, f32) {
    // Neutral: from far off the cover colour is the simulation's, unchanged (plants-3d-plan §1).
    (0.0, 1.0)
}

const RECIPES: [Recipe; LAYERS] = [
    rock_hand, rock_room, rock_field, loose_hand, loose_room, loose_field, snow_hand, snow_room, snow_field, litter_hand, litter_room,
    litter_field,
];

// ------------------------------------------------------------------- bake

/// One layer: per texel `[slope_u, slope_v, height −1…1, brightness]`.
pub(crate) type Layer = Vec<[f32; 4]>;

/// Bake layer `layer` (0 … 11): heights and brightness from the recipe,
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
    // (Summed in f64: 262 144 f32 terms drift by a part in a thousand.)
    let count = hb.len() as f64;
    let mean_h = (hb.iter().map(|p| p.0 as f64).sum::<f64>() / count) as f32;
    let mean_b = (hb.iter().map(|p| (1.0 + (p.1 - 1.0) * contrast) as f64).sum::<f64>() / count) as f32;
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
#[cfg(test)]
pub(crate) fn contact_sheet(texels: usize, light: (f32, f32)) -> (usize, usize, Vec<u8>) {
    let pad = 8;
    let cell = texels;
    let rows = LAYERS / 3;
    let (w, h) = (3 * cell + 4 * pad, rows * cell + (rows + 1) * pad);
    let mut out = vec![30u8; w * h * 3];
    for layer in 0..LAYERS {
        let l = bake_layer(layer);
        let n = config().texels;
        let (cx, cy) = (pad + (layer % 3) * (cell + pad), pad + (layer / 3) * (cell + pad));
        for y in 0..cell {
            for x in 0..cell {
                let p = l[((y * n) / cell) * n + (x * n) / cell];
                // Light from `light` (a direction in the tile's plane), exaggerated so small relief shows.
                let shade = (0.75 - 3.0 * (p[0] * light.0 + p[1] * light.1)).clamp(0.2, 1.4);
                let v = (0.55 * p[3] * shade * 255.0).clamp(0.0, 255.0) as u8;
                let o = ((cy + y) * w + cx + x) * 3;
                let tint = if layer / 3 == 2 { [0.92, 0.97, 1.0] } else if layer / 3 == 1 { [1.0, 0.94, 0.82] } else { [0.9, 0.9, 0.9] };
                for k in 0..3 {
                    out[o + k] = (v as f32 * tint[k]).min(255.0) as u8;
                }
            }
        }
    }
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
            let count = l.len() as f64;
            let mb = (l.iter().map(|p| p[3] as f64).sum::<f64>() / count) as f32;
            let mh = (l.iter().map(|p| p[2] as f64).sum::<f64>() / count) as f32;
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
        for (name, light) in [("groundtex-sheet.png", (0.7, 0.7)), ("groundtex-sheet-b.png", (-0.9, 0.3))] {
        let (w, h, rgb) = contact_sheet(512, light);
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
        img.try_into_dynamic().expect("convertible").to_rgb8().save(dir.join(name)).expect("save");
        }
    }
}
