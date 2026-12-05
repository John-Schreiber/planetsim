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

/// Startup: bake the textures under their fixed handles.
pub fn register(mut images: ResMut<Assets<Image>>) {
    let _ = images.insert(&NOISE_TEXTURE, noise_image());
    let _ = images.insert(&NOISE4_TEXTURE, noise4_image());
    let _ = images.insert(&WAVE_TEXTURE, wave_image());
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

    #[test]
    fn half_floats() {
        assert_eq!(f16_bits(1.0), 0x3c00);
        assert_eq!(f16_bits(-2.0), 0xc000);
        assert_eq!(f16_bits(0.5), 0x3800);
    }
}
