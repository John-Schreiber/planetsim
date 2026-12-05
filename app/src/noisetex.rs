//! The globe shader's noise as a texture: the same gradient noise as
//! `gnoise` in noise.wgsl (PCG hash, 12 cube-edge gradients, quintic fade),
//! made periodic and baked once at startup into a tileable 3D texture of
//! value and analytic gradient. A fractal octave then costs one filtered
//! texture read instead of eight hashes and the interpolation (the frame
//! bench put per-pixel noise at nearly all of the 4K frame; flat colour drew
//! in under 1 ms). The shader's `tnoise` reads it; each octave is still
//! rotated (`OCTAVE_ROT`), so the tiling doesn't line up into a grid.
//!
//! The wind waves are baked the same way (`wave_image`): one octave of wave
//! trains as a tile that repeats in space and loops in time, which the
//! shader lays along the local wind and scales per octave, instead of
//! summing up to 48 trains per octave per pixel.
//!
//! Life's marks get 2D tiles (`life_image`, DESIGN item 30): plankton bloom
//! swirls and tree crowns, baked with a full mip chain and laid on the
//! sphere by globe.wgsl's `life_tile` at two scales each, instead of more
//! noise octaves per pixel.
//!
//! Viewer-only: nothing here touches the simulation.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use rayon::prelude::*;

/// The noise texture, shared by every material drawn with globe.wgsl.
pub const NOISE_TEXTURE: Handle<Image> = bevy::asset::uuid_handle!("7a41c0d2-3e95-4f6b-b8a1-5c2e9d0f4a76");

/// Lattice cells per period, and texels per lattice cell: 16 × 4 = 64
/// texels a side, 2 MB at 8 bytes a texel. Must match `TN_PERIOD` and
/// `TN_TEXELS` in globe.wgsl.
const PERIOD: i32 = 16;
const PER_CELL: usize = 4;

fn pcg3(v: [u32; 3]) -> [u32; 3] {
    let mut v = v.map(|x| x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223));
    v[0] = v[0].wrapping_add(v[1].wrapping_mul(v[2]));
    v[1] = v[1].wrapping_add(v[2].wrapping_mul(v[0]));
    v[2] = v[2].wrapping_add(v[0].wrapping_mul(v[1]));
    v = v.map(|x| x ^ (x >> 16));
    v[0] = v[0].wrapping_add(v[1].wrapping_mul(v[2]));
    v[1] = v[1].wrapping_add(v[2].wrapping_mul(v[0]));
    v[2] = v[2].wrapping_add(v[0].wrapping_mul(v[1]));
    v
}

/// noise.wgsl `grad12`, on the lattice wrapped to the period; `salt` picks
/// an independent lattice (0 is the shader's own).
fn grad12(c: [i32; 3], salt: u32) -> [f32; 3] {
    let c = c.map(|x| x.rem_euclid(PERIOD) as u32);
    let h = pcg3([c[0], c[1], c[2] ^ salt.wrapping_mul(0x9e37_79b9)])[0] % 12;
    let s1 = if h & 1 != 0 { -1.0 } else { 1.0 };
    let s2 = if h & 2 != 0 { -1.0 } else { 1.0 };
    match h >> 2 {
        0 => [s1, s2, 0.0],
        1 => [s1, 0.0, s2],
        _ => [0.0, s1, s2],
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// noise.wgsl `gnoise`, periodic: value and gradient.
fn gnoise(p: [f32; 3]) -> [f32; 4] {
    gnoise_salted(p, 0)
}

/// `gnoise` on the lattice `salt` picks.
fn gnoise_salted(p: [f32; 3], salt: u32) -> [f32; 4] {
    let i = p.map(|x| x.floor() as i32);
    let f = [p[0] - i[0] as f32, p[1] - i[1] as f32, p[2] - i[2] as f32];
    let u = f.map(|f| f * f * f * (f * (f * 6.0 - 15.0) + 10.0));
    let du = f.map(|f| 30.0 * f * f * (f * (f - 2.0) + 1.0));
    let corner = |dx: i32, dy: i32, dz: i32| {
        let g = grad12([i[0] + dx, i[1] + dy, i[2] + dz], salt);
        (g, dot(g, [f[0] - dx as f32, f[1] - dy as f32, f[2] - dz as f32]))
    };
    let (ga, va) = corner(0, 0, 0);
    let (gb, vb) = corner(1, 0, 0);
    let (gc, vc) = corner(0, 1, 0);
    let (gd, vd) = corner(1, 1, 0);
    let (ge, ve) = corner(0, 0, 1);
    let (gf, vf) = corner(1, 0, 1);
    let (gg, vg) = corner(0, 1, 1);
    let (gh, vh) = corner(1, 1, 1);
    let k1 = vb - va;
    let k2 = vc - va;
    let k3 = ve - va;
    let k4 = va - vb - vc + vd;
    let k5 = va - vc - ve + vg;
    let k6 = va - vb - ve + vf;
    let k7 = -va + vb + vc - vd + ve - vf - vg + vh;
    let v = va + k1 * u[0] + k2 * u[1] + k3 * u[2] + k4 * u[0] * u[1] + k5 * u[1] * u[2] + k6 * u[2] * u[0] + k7 * u[0] * u[1] * u[2];
    let mut g = [0.0f32; 3];
    for a in 0..3 {
        g[a] = ga[a]
            + u[0] * (gb[a] - ga[a])
            + u[1] * (gc[a] - ga[a])
            + u[2] * (ge[a] - ga[a])
            + u[0] * u[1] * (ga[a] - gb[a] - gc[a] + gd[a])
            + u[1] * u[2] * (ga[a] - gc[a] - ge[a] + gg[a])
            + u[2] * u[0] * (ga[a] - gb[a] - ge[a] + gf[a])
            + u[0] * u[1] * u[2] * (-ga[a] + gb[a] + gc[a] - gd[a] + ge[a] - gf[a] - gg[a] + gh[a]);
    }
    g[0] += du[0] * (k1 + k4 * u[1] + k6 * u[2] + k7 * u[1] * u[2]);
    g[1] += du[1] * (k2 + k5 * u[2] + k4 * u[0] + k7 * u[2] * u[0]);
    g[2] += du[2] * (k3 + k6 * u[0] + k5 * u[1] + k7 * u[0] * u[1]);
    [v, g[0], g[1], g[2]]
}

/// f32 to IEEE half, rounded to nearest (values here are small and normal).
pub(crate) fn f16_bits(x: f32) -> u16 {
    let b = x.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32 - 127 + 15;
    let man = b & 0x007f_ffff;
    if exp <= 0 {
        return sign;
    }
    if exp >= 31 {
        return sign | 0x7c00;
    }
    let mut h = (sign as u32) | ((exp as u32) << 10) | (man >> 13);
    if man & 0x1000 != 0 {
        h += 1;
    }
    h as u16
}

/// The baked texture: texel `i` along each axis holds the noise at lattice
/// coordinate `i / PER_CELL`, wrapping every `PERIOD` cells.
pub fn noise_image() -> Image {
    noise_texture(gnoise)
}

/// Four independent noises in one texture.
pub const NOISE4_TEXTURE: Handle<Image> = bevy::asset::uuid_handle!("2b6f9e14-8c3a-4d71-9a52-e07c3d5b1f88");

/// Four independent `gnoise` values per texel (no gradients), on the same
/// lattice and period as `noise_image`: the colour noises (mottle, tree
/// crowns, snow line) take one channel each, so one read per octave serves
/// all three instead of three octave loops.
pub fn noise4_image() -> Image {
    noise_texture(|p| [1, 2, 3, 4].map(|salt| gnoise_salted(p, salt)[0]))
}

fn noise_texture(at: impl Fn([f32; 3]) -> [f32; 4] + Sync) -> Image {
    let n = PERIOD as usize * PER_CELL;
    let bytes: Vec<u8> = (0..n * n * n)
        .into_par_iter()
        .flat_map_iter(|k| {
            let (x, y, z) = (k % n, (k / n) % n, k / (n * n));
            let p = [x, y, z].map(|c| c as f32 / PER_CELL as f32);
            at(p).into_iter().flat_map(|v| f16_bits(v).to_le_bytes())
        })
        .collect();
    let mut image = Image::new(
        Extent3d { width: n as u32, height: n as u32, depth_or_array_layers: n as u32 },
        TextureDimension::D3,
        bytes,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        address_mode_w: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Nearest,
        ..default()
    });
    image
}

/// The baked wind waves, shared like the noise.
pub const WAVE_TEXTURE: Handle<Image> = bevy::asset::uuid_handle!("c4d8a1f3-6b2e-4c97-a05d-3e9f71b2d8c4");

/// Wave tile: texels a side, frames in one loop, and the trains in it.
/// Must match `WAVE_TILE_WAVES` and `WAVE_LOOP_CYCLES` in globe.wgsl.
const WAVE_N: usize = 128;
const WAVE_FRAMES: usize = 32;
const WAVE_TRAINS: usize = 96;
/// Wavelengths across the tile at the octave's own wavenumber, and how many
/// cycles a train at that wavenumber makes in one loop.
const TILE_WAVES: f64 = 8.0;
const LOOP_CYCLES: f64 = 6.0;
/// Directional spread around +u (cos^(2s) of the angle): the shader's
/// spread runs 8 (light air) to 20 (gales); the bake takes one between.
const SPREAD: f64 = 12.0;

/// One octave of wind waves as a tileable, looping 3D texture (u, v,
/// time): trains travelling along +u with a cos^2s spread, wavenumbers
/// over the octave's band (it spans a factor 2.4 to the next) rounded to
/// whole cycles per tile, and deep-water dispersion (ω ∝ √k) rounded to
/// whole cycles per loop, so it tiles in space and loops in time. Per
/// texel: x crest height, yz slope along u and v (both normalised by the
/// trains' combined weight, as `wind_waves` did), w unused. The globe
/// shader lays it along the local wind and scales it per octave.
pub fn wave_image() -> Image {
    // Trains from a fixed little generator (no RNG crate needed; viewer
    // only, so any fixed sequence will do).
    let mut state = 0x9e37_79b9u32;
    let mut rnd = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let x = pcg3([state, 7, 11])[0];
        (x & 0xff_ffff) as f64 / 16_777_215.0
    };
    struct Train {
        k: [f64; 2],
        cycles: f64,
        phase: f64,
        w: f64,
    }
    let mut trains: Vec<Train> = Vec::with_capacity(WAVE_TRAINS);
    let mut tries = 0;
    while trains.len() < WAVE_TRAINS && tries < 100_000 {
        tries += 1;
        // Wavenumber over the band, log-uniform from 1/√2.4 to √2.4 of the
        // octave's own; angle by rejection from the spread.
        let mag = TILE_WAVES * 2.4f64.powf(rnd() - 0.5);
        let theta = (rnd() - 0.5) * std::f64::consts::PI * 1.6;
        let weight = (0.5 + 0.5 * theta.cos()).powf(2.0 * SPREAD);
        if rnd() > weight {
            continue;
        }
        let k = [(mag * theta.cos()).round(), (mag * theta.sin()).round()];
        let km = (k[0] * k[0] + k[1] * k[1]).sqrt();
        if km < 1.0 || k[0] <= 0.0 || trains.iter().any(|t| t.k == k) {
            continue;
        }
        let cycles = (LOOP_CYCLES * (km / TILE_WAVES).sqrt()).round().max(1.0);
        // Shorter waves carry less height; slope (what shading sees) about
        // the same across the band.
        trains.push(Train { k, cycles, phase: rnd() * std::f64::consts::TAU, w: 1.0 });
    }
    let norm = 1.0 / trains.iter().map(|t| t.w * t.w).sum::<f64>().sqrt();
    let (n, f) = (WAVE_N, WAVE_FRAMES);
    let bytes: Vec<u8> = (0..n * n * f)
        .into_par_iter()
        .flat_map_iter(|i| {
            let (x, y, z) = (i % n, (i / n) % n, i / (n * n));
            let (u, v, t) = (x as f64 / n as f64, y as f64 / n as f64, z as f64 / f as f64);
            let (mut h, mut su, mut sv) = (0.0, 0.0, 0.0);
            for tr in &trains {
                let km = (tr.k[0] * tr.k[0] + tr.k[1] * tr.k[1]).sqrt();
                let ph = std::f64::consts::TAU * (tr.k[0] * u + tr.k[1] * v - tr.cycles * t) + tr.phase;
                h += tr.w * ph.sin();
                // Slope as wind_waves had it: cos(phase) along the train's
                // direction, unit length.
                su += tr.w * ph.cos() * tr.k[0] / km;
                sv += tr.w * ph.cos() * tr.k[1] / km;
            }
            [h * norm, su * norm, sv * norm, 0.0].into_iter().flat_map(|c| f16_bits(c as f32).to_le_bytes())
        })
        .collect();
    let mut image = Image::new(
        Extent3d { width: n as u32, height: n as u32, depth_or_array_layers: f as u32 },
        TextureDimension::D3,
        bytes,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        address_mode_w: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Nearest,
        ..default()
    });
    image
}

/// The baked life tiles (`life_image`), shared like the noise.
pub const LIFE_TEXTURE: Handle<Image> = bevy::asset::uuid_handle!("e5a1c7d9-2f48-4b6e-93d0-7c1b5a8e2f64");

/// Life tile: texels a side (a power of two, for the mip chain).
const LIFE_N: usize = 256;
/// Bloom swirls: eddies across the tile (the warp's base lattice), and the
/// tile's width on the globe at its two scales, planet radii (0.063 ≈
/// 400 km, eddies of ~100 km; the fine one ~55 km). The fine scale is not a
/// whole fraction of the coarse, so the two never line up.
const BLOOM_EDDIES: usize = 4;
const BLOOM_PERIOD: f32 = 0.063;
const BLOOM_FINE: f32 = 0.0087;
/// Canopy: crowns across the tile, and the tile's width at its two scales,
/// radii (0.00095 ≈ 6 km: groves ~190 m; the fine one ~850 m: crowns
/// ~26 m). Gaps between groves come from a coarse noise on `GAP_CELLS`.
const CROWNS: usize = 32;
const GAP_CELLS: usize = 4;
const CANOPY_PERIOD: f32 = 0.00095;
const CANOPY_FINE: f32 = 0.000133;

/// The life tiles' layout as WGSL constants, put in front of globe.wgsl
/// (`effects::globe_wgsl`), so the shader and the bake share one source.
pub fn life_wgsl_consts() -> String {
    format!(
        "const LIFE_TEXELS: f32 = {LIFE_N}.0;\nconst BLOOM_PERIOD: f32 = {BLOOM_PERIOD:?};\nconst BLOOM_FINE: f32 = {BLOOM_FINE:?};\nconst CANOPY_PERIOD: f32 = {CANOPY_PERIOD:?};\nconst CANOPY_FINE: f32 = {CANOPY_FINE:?};\n"
    )
}

/// Periodic 2D gradient noise, period `per` lattice cells, on lattice
/// `salt`: about −0.7 … 0.7.
fn pnoise2(p: [f32; 2], per: usize, salt: u32) -> f32 {
    let i = [p[0].floor() as i32, p[1].floor() as i32];
    let f = [p[0] - i[0] as f32, p[1] - i[1] as f32];
    let u = f.map(|f| f * f * f * (f * (f * 6.0 - 15.0) + 10.0));
    let corner = |dx: i32, dy: i32| {
        let c = [(i[0] + dx).rem_euclid(per as i32) as u32, (i[1] + dy).rem_euclid(per as i32) as u32];
        let h = pcg3([c[0], c[1], salt.wrapping_mul(0x9e37_79b9) ^ 0x51ed])[0];
        let a = (h >> 8) as f32 / (1u32 << 24) as f32 * std::f32::consts::TAU;
        a.cos() * (f[0] - dx as f32) + a.sin() * (f[1] - dy as f32)
    };
    let (a, b, c, d) = (corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1));
    let x0 = a + (b - a) * u[0];
    let x1 = c + (d - c) * u[0];
    x0 + (x1 - x0) * u[1]
}

/// Fractal sum of `pnoise2`, periodic over `per` base cells.
fn pfbm2(p: [f32; 2], per: usize, octaves: u32, salt: u32) -> f32 {
    let (mut sum, mut amp, mut k) = (0.0, 0.5, 1.0);
    for o in 0..octaves {
        sum += amp * pnoise2([p[0] * k, p[1] * k], per * k as usize, salt.wrapping_add(o * 7));
        amp *= 0.5;
        k *= 2.0;
    }
    sum
}

/// Rescale `v` to 0–1 about its mean: the mean lands on `centre`, and the
/// largest swing from it on 0 or 1.
fn normalise(v: &mut [f32], centre: f32) {
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    let swing = v.iter().map(|x| (x - mean).abs()).fold(1e-6, f32::max);
    let scale = centre.min(1.0 - centre) / swing;
    for x in v.iter_mut() {
        *x = centre + (*x - mean) * scale;
    }
}

/// Plankton bloom swirls: a twice domain-warped fractal noise (marbling,
/// like the filaments eddies draw in satellite pictures of blooms).
fn bloom_tile() -> Vec<f32> {
    let n = LIFE_N;
    let per = BLOOM_EDDIES;
    let mut v: Vec<f32> = (0..n * n)
        .into_par_iter()
        .map(|i| {
            let p = [(i % n) as f32 / n as f32 * per as f32, (i / n) as f32 / n as f32 * per as f32];
            let f = |q: [f32; 2], s: u32| pfbm2(q, per, 5, s);
            let q = [f(p, 1), f([p[0] + 5.2, p[1] + 1.3], 2)];
            let r = [f([p[0] + 4.0 * q[0] + 1.7, p[1] + 4.0 * q[1] + 9.2], 3), f([p[0] + 4.0 * q[0] + 8.3, p[1] + 4.0 * q[1] + 2.8], 4)];
            f([p[0] + 4.0 * r[0], p[1] + 4.0 * r[1]], 5)
        })
        .collect();
    normalise(&mut v, 0.5);
    v
}

/// Tree crowns: one domed crown per jittered grid cell, of varied size,
/// missing in the gaps a coarse noise opens between groves. Zero-mean about
/// 0.5, so its mips fade to no change.
fn canopy_tile() -> Vec<f32> {
    let n = LIFE_N;
    let cell = n as f32 / CROWNS as f32;
    // Each crown: centre (texels), radius, or none in a gap.
    let crowns: Vec<Option<([f32; 2], f32)>> = (0..CROWNS * CROWNS)
        .map(|k| {
            let (cx, cy) = ((k % CROWNS) as u32, (k / CROWNS) as u32);
            let h = pcg3([cx, cy, 0xc4a0]);
            let r01 = |x: u32| (x >> 8) as f32 / (1u32 << 24) as f32;
            let centre = [(cx as f32 + 0.2 + 0.6 * r01(h[0])) * cell, (cy as f32 + 0.2 + 0.6 * r01(h[1])) * cell];
            let at = [centre[0] / n as f32 * GAP_CELLS as f32, centre[1] / n as f32 * GAP_CELLS as f32];
            let open = pfbm2(at, GAP_CELLS, 3, 11);
            (open < 0.12).then_some((centre, cell * (0.45 + 0.3 * r01(h[2]))))
        })
        .collect();
    let mut v: Vec<f32> = (0..n * n)
        .into_par_iter()
        .map(|i| {
            let p = [(i % n) as f32 + 0.5, (i / n) as f32 + 0.5];
            let (gx, gy) = ((p[0] / cell) as i32, (p[1] / cell) as i32);
            let mut top = 0.0f32;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (kx, ky) = ((gx + dx).rem_euclid(CROWNS as i32), (gy + dy).rem_euclid(CROWNS as i32));
                    let Some((c, r)) = crowns[ky as usize * CROWNS + kx as usize] else { continue };
                    // The neighbour's centre, unwrapped next to p.
                    let off = [(gx + dx - kx) as f32 * cell, (gy + dy - ky) as f32 * cell];
                    let d = ((p[0] - c[0] - off[0]).powi(2) + (p[1] - c[1] - off[1]).powi(2)).sqrt() / r;
                    top = top.max((1.0 - d * d).max(0.0).sqrt());
                }
            }
            top
        })
        .collect();
    normalise(&mut v, 0.5);
    v
}

/// The life tiles, RGBA8 (linear) with a full mip chain, so a pattern finer
/// than the pixel averages to no change instead of shimmering: r the bloom
/// swirls, g the tree crowns (both about 0.5 on average), b and a unused.
/// The globe shader reads each at two scales (globe.wgsl `life_tile`).
pub fn life_image() -> Image {
    let (bloom, canopy) = (bloom_tile(), canopy_tile());
    let mut level: Vec<[f32; 2]> = bloom.into_iter().zip(canopy).map(|(b, c)| [b, c]).collect();
    let mut n = LIFE_N;
    let mut bytes = Vec::new();
    let mut levels = 0;
    loop {
        bytes.extend(level.iter().flat_map(|t| [(t[0] * 255.0).round() as u8, (t[1] * 255.0).round() as u8, 128, 255]));
        levels += 1;
        if n == 1 {
            break;
        }
        let h = n / 2;
        level = (0..h * h)
            .map(|i| {
                let (x, y) = (2 * (i % h), 2 * (i / h));
                let at = |x: usize, y: usize| level[y * n + x];
                let s = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
                [0, 1].map(|c| s.iter().map(|t| t[c]).sum::<f32>() / 4.0)
            })
            .collect();
        n = h;
    }
    let mut image = Image::new_uninit(
        Extent3d { width: LIFE_N as u32, height: LIFE_N as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(bytes);
    image.texture_descriptor.mip_level_count = levels;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// Startup: bake the textures under their fixed handles.
pub fn register(mut images: ResMut<Assets<Image>>) {
    let _ = images.insert(&NOISE_TEXTURE, noise_image());
    let _ = images.insert(&NOISE4_TEXTURE, noise4_image());
    let _ = images.insert(&WAVE_TEXTURE, wave_image());
    let _ = images.insert(&LIFE_TEXTURE, life_image());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The texture's noise wraps: the value at the period equals the value
    /// at zero, and its gradient matches a finite difference.
    #[test]
    fn periodic_and_gradient() {
        let p = [3.3f32, 7.1, 11.9];
        let q = [p[0] + PERIOD as f32, p[1], p[2] - PERIOD as f32];
        let (a, b) = (gnoise(p), gnoise(q));
        for c in 0..4 {
            assert!((a[c] - b[c]).abs() < 1e-4, "{a:?} {b:?}");
        }
        let e = 1e-3;
        let d = (gnoise([p[0] + e, p[1], p[2]])[0] - gnoise([p[0] - e, p[1], p[2]])[0]) / (2.0 * e);
        assert!((d - a[1]).abs() < 1e-2, "{d} vs {}", a[1]);
    }

    /// The four colour noises are independent of each other and of the
    /// shader's own, and wrap like it.
    #[test]
    fn salted_independent() {
        let pts: Vec<[f32; 3]> = (0..4000).map(|i| [i as f32 * 0.37 % 16.0, i as f32 * 0.113 % 16.0, i as f32 * 0.071 % 16.0]).collect();
        let field = |salt| pts.iter().map(|&p| gnoise_salted(p, salt)[0]).collect::<Vec<f32>>();
        let corr = |a: &[f32], b: &[f32]| {
            let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
            let na: f32 = a.iter().map(|x| x * x).sum();
            let nb: f32 = b.iter().map(|x| x * x).sum();
            dot / (na * nb).sqrt()
        };
        let f: Vec<Vec<f32>> = (0..5).map(field).collect();
        for i in 0..5 {
            for j in i + 1..5 {
                assert!(corr(&f[i], &f[j]).abs() < 0.1, "salts {i} and {j} correlate");
            }
        }
        let p = [3.3f32, 7.1, 11.9];
        let a = gnoise_salted(p, 3)[0];
        let b = gnoise_salted([p[0] + PERIOD as f32, p[1], p[2]], 3)[0];
        assert!((a - b).abs() < 1e-5);
    }

    /// The life tiles: a full mip chain, both patterns about 0.5 on average
    /// (so far views, at the last mips, change nothing), and seamless where
    /// the tile repeats.
    #[test]
    fn life_tiles() {
        assert!(LIFE_N.is_power_of_two());
        let image = life_image();
        let levels = image.texture_descriptor.mip_level_count as usize;
        assert_eq!(levels, LIFE_N.trailing_zeros() as usize + 1);
        let data = image.data.as_ref().expect("baked");
        let texels: usize = (0..levels).map(|l| (LIFE_N >> l) * (LIFE_N >> l)).sum();
        assert_eq!(data.len(), 4 * texels);
        let last = &data[data.len() - 4..];
        for (c, &mean) in last[..2].iter().enumerate() {
            assert!((mean as i32 - 128).abs() <= 2, "channel {c} averages {mean}");
        }
        // Seams: the mean step across the tile's edge is no bigger than the
        // mean step between neighbours inside it.
        for c in 0..2 {
            let at = |x: usize, y: usize| data[4 * (y * LIFE_N + x) + c] as f32;
            let step = |a: usize, b: usize| (0..LIFE_N).map(|y| (at(a, y) - at(b, y)).abs()).sum::<f32>() / LIFE_N as f32;
            let edge = step(LIFE_N - 1, 0);
            let inner = (1..LIFE_N).map(|x| step(x - 1, x)).sum::<f32>() / (LIFE_N - 1) as f32;
            assert!(edge <= 1.5 * inner + 1.0, "channel {c}: edge step {edge}, inner {inner}");
        }
    }

    #[test]
    fn half_floats() {
        assert_eq!(f16_bits(1.0), 0x3c00);
        assert_eq!(f16_bits(-2.0), 0xc000);
        assert_eq!(f16_bits(0.5), 0x3800);
    }
}
