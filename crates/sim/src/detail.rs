//! The globe's fine detail in Rust: the twin of the shaders' noise
//! (`app/assets/shaders/noise.wgsl`) and fractal sums (`globe.wgsl`), in
//! the same f32 arithmetic, so the CPU can compute the height the GPU draws.
//! See docs/fractal-lod-and-landforms.md, "The Rust twin" (phase 0).
//!
//! Viewer-facing: the simulation's own step never calls this. Today's
//! callers are the close-up coast (`app/src/shore.rs`) and the noise texture
//! bake (`app/src/noisetex.rs`); the LoD phases add the camera's ground,
//! picking and the focus patch's seed.
//!
//! **One definition.** The constants and octave tables below are the only
//! copy: [`wgsl_consts`] writes them as WGSL constants, which the app puts in
//! front of the globe shader, and the shader uses them by name.
//!
//! **Parity.** The app's test `detail_parity` (`app/src/parity.rs`) runs the
//! shader's own functions in a GPU compute pass over sample points and
//! compares them with these. The tolerances and what limits them are in that
//! test and in docs/lod-optimization.md (phase 0).
//!
//! **Determinism.** Everything here is f32 arithmetic in a fixed order, plus
//! `sqrt` (IEEE-exact) and `exp` through `libm` (`dmath`), so the twin gives
//! the same bits on every platform Rust targets, given the same inputs. The
//! GPU does not: it may fuse multiply-adds, filters textures with a few
//! bits of sub-texel precision, and its transcendental functions are not
//! exact. Its values match the twin's within the parity tolerances, not
//! bit for bit.

use crate::dmath::DetMath;

// ------------------------------------------------------------- constants

/// Gradient noise matched to the old value noise's feature size and spread
/// (`noise_eval` calibration: value features are 1.365× larger, spread
/// 1.49×), so swapping it in changed the texture, not the scale or contrast.
pub const GN_FREQ: f32 = 0.733;
pub const GN_GAIN: f32 = 1.49;

/// Per-octave rotation (orthonormal), so the octaves of a fractal sum don't
/// share lattice axes and line up into streaks. Columns, as WGSL's
/// `mat3x3<f32>(c0, c1, c2)`.
pub const OCTAVE_ROT: [[f32; 3]; 3] = [[0.00, -0.80, -0.60], [0.80, 0.36, -0.48], [0.60, -0.48, 0.64]];

/// The baked noise texture (`tnoise`): lattice cells per period and texels
/// per lattice cell. 16 × 4 = 64 texels a side.
pub const TN_PERIOD: i32 = 16;
pub const TN_TEXELS: i32 = 4;
/// Texels a side.
pub const TN_SIZE: usize = (TN_PERIOD * TN_TEXELS) as usize;

/// The fractal sums' octave chain (`fbm_d`, `fbm3`, `fbm_recipe`,
/// `fbm_v`): at most this many octaves, each this much finer than the last
/// and shifted by this much times its index (so octaves don't share the
/// lattice origin).
pub const FBM_OCTAVES: i32 = 16;
pub const FBM_LACUNARITY: f32 = 2.03;
pub const FBM_SHIFT: f32 = 17.31;
/// Octaves fade out from this many cycles per pixel footprint (×2 at the
/// fade's end): gradient noise (`fbm_d`, `fbm3`, `fbm_recipe`)...
pub const FBM_NYQUIST: f32 = 0.25;
/// ... and value noise (`fbm_v`, the coast).
pub const VFBM_NYQUIST: f32 = 0.35;

/// `fbm_recipe` (the relief bump shaped by the cell's terrain recipe): the
/// octave gain at full rockiness (0.5 at none); crest softness at age 0
/// and its growth with √age; hillslope diffusion `exp(−age · RATE ·
/// (f / FREQ)²)`, never below `FLOOR`; and the erosion damping's weight.
pub const RECIPE_ROCK_GAIN: f32 = 0.56;
pub const RECIPE_SOFT: f32 = 0.02;
pub const RECIPE_SOFT_AGE: f32 = 0.06;
pub const RECIPE_DIFFUSE_FREQ: f32 = 8000.0;
pub const RECIPE_DIFFUSE_RATE: f32 = 3.0;
pub const RECIPE_DIFFUSE_FLOOR: f32 = 0.25;
pub const RECIPE_ERODE: f32 = 0.5;

/// The coastline noise (`coast_fbm`, `coast_fine`): a domain warp of
/// `COAST_WARP` radii from three `fbm_v`s at `COAST_WARP_BASE`, then value
/// noise from `COAST_BASE` cycles per radius, amplitude `COAST_AMP` falling
/// by `COAST_GAIN` an octave (a slow falloff: rough at every scale), each
/// octave `COAST_LACUNARITY` finer and shifted by `COAST_SHIFT` times its
/// index plus `COAST_SALT` (`COAST_FINE_SALT` for `coast_fine`).
pub const COAST_WARP: f32 = 0.016;
pub const COAST_WARP_BASE: f32 = 14.0;
pub const COAST_WARP_FOOTPRINT: f32 = 0.004;
pub const COAST_WARP_OFFSETS: [[f32; 3]; 2] = [[5.2, 1.3, 2.8], [1.7, 9.2, 3.1]];
pub const COAST_BASE: f32 = 22.0;
pub const COAST_AMP: f32 = 0.45;
pub const COAST_GAIN: f32 = 0.6;
pub const COAST_LACUNARITY: f32 = 2.07;
pub const COAST_SHIFT: f32 = 23.17;
pub const COAST_SALT: f32 = 3.0;
pub const COAST_FINE_SALT: f32 = 7.0;
/// `coast_fine`'s octave limit.
pub const COAST_FINE_OCTAVES: i32 = 8;

/// The most `coast_fbm` can reach either way: its octaves' amplitudes sum
/// to below `COAST_AMP / (1 − COAST_GAIN)`.
pub fn coast_max() -> f32 {
    (COAST_AMP as f64 / (1.0 - COAST_GAIN as f64)) as f32
}

/// The constants above as WGSL, for the globe shader (the app puts this in
/// front of `noise.wgsl`; nothing in the shaders repeats a value).
pub fn wgsl_consts() -> String {
    let f = |x: f32| format!("{x:?}");
    let v = |c: [f32; 3]| format!("vec3<f32>({}, {}, {})", f(c[0]), f(c[1]), f(c[2]));
    let r = OCTAVE_ROT;
    let mut s = String::from("// Generated from sim::detail (crates/sim/src/detail.rs): edit there.\n");
    s += &format!("const OCTAVE_ROT: mat3x3<f32> = mat3x3<f32>({}, {}, {});\n", v(r[0]), v(r[1]), v(r[2]));
    let consts: [(&str, f32); 26] = [
        ("GN_FREQ", GN_FREQ),
        ("GN_GAIN", GN_GAIN),
        ("TN_PERIOD", TN_PERIOD as f32),
        ("TN_TEXELS", TN_TEXELS as f32),
        ("FBM_LACUNARITY", FBM_LACUNARITY),
        ("FBM_SHIFT", FBM_SHIFT),
        ("FBM_NYQUIST", FBM_NYQUIST),
        ("VFBM_NYQUIST", VFBM_NYQUIST),
        ("RECIPE_ROCK_GAIN", RECIPE_ROCK_GAIN),
        ("RECIPE_SOFT", RECIPE_SOFT),
        ("RECIPE_SOFT_AGE", RECIPE_SOFT_AGE),
        ("RECIPE_DIFFUSE_FREQ", RECIPE_DIFFUSE_FREQ),
        ("RECIPE_DIFFUSE_RATE", RECIPE_DIFFUSE_RATE),
        ("RECIPE_DIFFUSE_FLOOR", RECIPE_DIFFUSE_FLOOR),
        ("RECIPE_ERODE", RECIPE_ERODE),
        ("COAST_WARP", COAST_WARP),
        ("COAST_WARP_BASE", COAST_WARP_BASE),
        ("COAST_WARP_FOOTPRINT", COAST_WARP_FOOTPRINT),
        ("COAST_BASE", COAST_BASE),
        ("COAST_AMP", COAST_AMP),
        ("COAST_GAIN", COAST_GAIN),
        ("COAST_LACUNARITY", COAST_LACUNARITY),
        ("COAST_SHIFT", COAST_SHIFT),
        ("COAST_SALT", COAST_SALT),
        ("COAST_FINE_SALT", COAST_FINE_SALT),
        ("COAST_MAX", coast_max()),
    ];
    for (name, x) in consts {
        s += &format!("const {name}: f32 = {};\n", f(x));
    }
    s += &format!("const FBM_OCTAVES: i32 = {FBM_OCTAVES};\n");
    s += &format!("const COAST_FINE_OCTAVES: i32 = {COAST_FINE_OCTAVES};\n");
    s += &format!("const COAST_WARP_OFFSET1: vec3<f32> = {};\n", v(COAST_WARP_OFFSETS[0]));
    s += &format!("const COAST_WARP_OFFSET2: vec3<f32> = {};\n", v(COAST_WARP_OFFSETS[1]));
    s
}

// ----------------------------------------------------------------- vectors

type V3 = [f32; 3];
type M3 = [[f32; 3]; 3];

const IDENTITY: M3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: V3, k: f32) -> V3 {
    a.map(|x| x * k)
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// WGSL `mix`: `a * (1 − t) + b * t`.
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a * (1.0 - t) + b * t
}

fn mix3(a: V3, b: V3, t: f32) -> V3 {
    [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t)]
}

/// `m * v` for a column matrix.
fn mul(m: M3, v: V3) -> V3 {
    add(add(scale(m[0], v[0]), scale(m[1], v[1])), scale(m[2], v[2]))
}

/// `transpose(m) * v`.
fn mul_t(m: M3, v: V3) -> V3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}

/// `a * b`.
fn mat_mul(a: M3, b: M3) -> M3 {
    [mul(a, b[0]), mul(a, b[1]), mul(a, b[2])]
}

// ------------------------------------------------------------------- noise

/// noise.wgsl `pcg3`: a 3D integer hash.
pub fn pcg3(v: [u32; 3]) -> [u32; 3] {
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

/// noise.wgsl `hash`: lattice point to [0, 1].
pub fn hash(c: [i32; 3]) -> f32 {
    (pcg3(c.map(|x| x as u32))[0] & 0xff_ffff) as f32 / 16_777_215.0
}

/// noise.wgsl `vnoise`: value noise in [0, 1] with quintic smoothing.
pub fn vnoise(p: V3) -> f32 {
    let i = p.map(|x| x.floor() as i32);
    let f = p.map(|x| x - x.floor());
    let u = f.map(|f| f * f * f * (f * (f * 6.0 - 15.0) + 10.0));
    let h = |dx: i32, dy: i32, dz: i32| hash([i[0] + dx, i[1] + dy, i[2] + dz]);
    let a = mix(mix(h(0, 0, 0), h(1, 0, 0), u[0]), mix(h(0, 1, 0), h(1, 1, 0), u[0]), u[1]);
    let b = mix(mix(h(0, 0, 1), h(1, 0, 1), u[0]), mix(h(0, 1, 1), h(1, 1, 1), u[0]), u[1]);
    mix(a, b, u[2])
}

/// The 12 cube-edge gradients for hash `h` (improved Perlin): h / 4 picks
/// the zero axis, bit 0 and bit 1 the two signs.
fn edge_gradient(h: u32) -> V3 {
    let h = h % 12;
    let s1 = if h & 1 != 0 { -1.0 } else { 1.0 };
    let s2 = if h & 2 != 0 { -1.0 } else { 1.0 };
    match h >> 2 {
        0 => [s1, s2, 0.0],
        1 => [s1, 0.0, s2],
        _ => [0.0, s1, s2],
    }
}

/// noise.wgsl `grad12`.
pub fn grad12(c: [i32; 3]) -> V3 {
    edge_gradient(pcg3(c.map(|x| x as u32))[0])
}

/// `grad12` on the lattice wrapped to `TN_PERIOD` cells, with `salt`
/// picking an independent lattice (0 is the shader's own): the baked
/// texture's noise.
pub fn grad12_periodic(c: [i32; 3], salt: u32) -> V3 {
    let c = c.map(|x| x.rem_euclid(TN_PERIOD) as u32);
    edge_gradient(pcg3([c[0], c[1], c[2] ^ salt.wrapping_mul(0x9e37_79b9)])[0])
}

/// noise.wgsl `gnoise`: gradient noise with quintic fade, [value, gradient]
/// (value about −1 … 1, std ≈ 0.27; gradient in lattice units).
pub fn gnoise(p: V3) -> [f32; 4] {
    gnoise_with(p, grad12)
}

/// `gnoise` on the periodic lattice `salt` picks (`grad12_periodic`).
pub fn gnoise_periodic(p: V3, salt: u32) -> [f32; 4] {
    gnoise_with(p, |c| grad12_periodic(c, salt))
}

fn gnoise_with(p: V3, grad: impl Fn([i32; 3]) -> V3) -> [f32; 4] {
    let i = p.map(|x| x.floor() as i32);
    let f = p.map(|x| x - x.floor());
    let u = f.map(|f| f * f * f * (f * (f * 6.0 - 15.0) + 10.0));
    let du = f.map(|f| 30.0 * f * f * (f * (f - 2.0) + 1.0));
    let corner = |dx: i32, dy: i32, dz: i32| {
        let g = grad([i[0] + dx, i[1] + dy, i[2] + dz]);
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

// ------------------------------------------------------- the baked texture

/// f32 to IEEE half, rounded to nearest (values here are small and normal;
/// below the half range they flush to zero).
pub fn f16_bits(x: f32) -> u16 {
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

/// IEEE half to f32 (normal values, zero and infinity; `f16_bits` makes no
/// subnormals).
pub fn f16_value(h: u16) -> f32 {
    let sign = ((h as u32) & 0x8000) << 16;
    let exp = ((h >> 10) & 0x1f) as u32;
    let man = (h & 0x3ff) as u32;
    let bits = match exp {
        0 => sign,
        31 => sign | 0x7f80_0000 | (man << 13),
        _ => sign | ((exp + 127 - 15) << 23) | (man << 13),
    };
    f32::from_bits(bits)
}

/// A tileable texture of `at` on the noise lattice, as halves: texel `i`
/// along each axis holds `at` at lattice coordinate `i / TN_TEXELS`,
/// wrapping every `TN_PERIOD` cells; x fastest, then y, then z.
pub fn bake(at: impl Fn(V3) -> [f32; 4] + Sync) -> Vec<[u16; 4]> {
    use rayon::prelude::*;
    let n = TN_SIZE;
    (0..n * n * n)
        .into_par_iter()
        .map(|k| {
            let p = [k % n, (k / n) % n, k / (n * n)].map(|c| c as f32 / TN_TEXELS as f32);
            at(p).map(f16_bits)
        })
        .collect()
}

/// The texture the globe shader's `tnoise` reads: `gnoise_periodic` value
/// and gradient on the shader's own lattice.
pub fn noise_texels() -> Vec<[u16; 4]> {
    bake(|p| gnoise_periodic(p, 0))
}

/// `noise_texels` as the GPU reads them (halves to f32), made once.
fn noise_texture() -> &'static [[f32; 4]] {
    static TEX: std::sync::OnceLock<Vec<[f32; 4]>> = std::sync::OnceLock::new();
    TEX.get_or_init(|| noise_texels().into_iter().map(|t| t.map(f16_value)).collect())
}

/// globe.wgsl `tnoise`: `gnoise` read from the baked texture, trilinear,
/// repeating. The shader asks for texture coordinate
/// `(p · TN_TEXELS + ½) / size`; the sampler's texel space is that times
/// `size` less ½. Computed here with exact weights; a GPU rounds them to
/// its sub-texel precision (8 bits on most desktop parts).
pub fn tnoise(p: V3) -> [f32; 4] {
    let tex = noise_texture();
    let n = TN_SIZE as i32;
    let size = n as f32;
    let x = p.map(|c| (c * TN_TEXELS as f32 + 0.5) / size * size - 0.5);
    let i0 = x.map(|c| c.floor());
    let t = [x[0] - i0[0], x[1] - i0[1], x[2] - i0[2]];
    let i0 = i0.map(|c| c as i32);
    let at = |dx: i32, dy: i32, dz: i32| {
        let ix = (i0[0] + dx).rem_euclid(n) as usize;
        let iy = (i0[1] + dy).rem_euclid(n) as usize;
        let iz = (i0[2] + dz).rem_euclid(n) as usize;
        tex[ix + TN_SIZE * (iy + TN_SIZE * iz)]
    };
    let mut out = [0.0f32; 4];
    for (c, o) in out.iter_mut().enumerate() {
        let l = |dy: i32, dz: i32| mix(at(0, dy, dz)[c], at(1, dy, dz)[c], t[0]);
        let a = mix(l(0, 0), l(1, 0), t[1]);
        let b = mix(l(0, 1), l(1, 1), t[1]);
        *o = mix(a, b, t[2]);
    }
    out
}

// ----------------------------------------------------------- fractal sums

/// The per-octave lattice shift for octave `i`: `i · step + seed`, then
/// `+ salt` if given, in the shaders' order.
fn shift(i: i32, step: f32, seed: f32, salt: Option<f32>) -> V3 {
    let x = i as f32 * step + seed;
    [salt.map_or(x, |s| x + s); 3]
}

/// globe.wgsl `fbm_d`: fractal sum of the baked gradient noise from `base`
/// cycles per unit of `p` up to what a pixel of `footprint` can show,
/// each octave rotated; `ridged` 0–1 turns valleys into crests.
/// [value (roughly −1 … 1), gradient with respect to p]. `seed` is the
/// shader's `g.params.w` (0 today).
pub fn fbm_d(p: V3, base: f32, footprint: f32, ridged: f32, seed: f32) -> [f32; 4] {
    let mut sum = 0.0f32;
    let mut grad = [0.0f32; 3];
    let mut amp = 0.5f32;
    let mut freq = base;
    let mut m = IDENTITY;
    let limit = FBM_NYQUIST / footprint.max(1e-7);
    for i in 0..FBM_OCTAVES {
        let fade = (2.0 - freq / limit).clamp(0.0, 1.0);
        if fade <= 0.0 {
            break;
        }
        let k = freq * GN_FREQ;
        let nd = tnoise(add(scale(mul(m, p), k), shift(i, FBM_SHIFT, seed, None))).map(|x| x * GN_GAIN);
        let dn = scale(mul_t(m, [nd[1], nd[2], nd[3]]), k);
        let s = if nd[0] < 0.0 { -1.0 } else { 1.0 };
        let v = mix(nd[0], 1.0 - nd[0].abs() * 2.0, ridged);
        let dv = mix3(dn, scale(dn, -2.0 * s), ridged);
        let w = amp * fade;
        sum += w * v;
        grad = add(grad, scale(dv, w));
        amp *= 0.5;
        freq *= FBM_LACUNARITY;
        m = mat_mul(OCTAVE_ROT, m);
    }
    [sum, grad[0], grad[1], grad[2]]
}

/// globe.wgsl `fbm`: `fbm_d`'s value.
pub fn fbm(p: V3, base: f32, footprint: f32, ridged: f32, seed: f32) -> f32 {
    fbm_d(p, base, footprint, ridged, seed)[0]
}

/// globe.wgsl `band`: octave weight 0–1 for features at `freq` (cycles per
/// radius) at pixel `footprint` (radii).
pub fn band(freq: f32, footprint: f32) -> f32 {
    (2.0 - freq * footprint / FBM_NYQUIST).clamp(0.0, 1.0)
}

/// globe.wgsl `fbm_recipe`: the relief bump shaped by the cell's terrain
/// recipe (ridge, rock, age, erode, each 0–1). [value, gradient], like
/// `fbm_d`.
#[allow(clippy::too_many_arguments)]
pub fn fbm_recipe(p: V3, base: f32, footprint: f32, ridge: f32, rock: f32, age: f32, erode: f32, seed: f32) -> [f32; 4] {
    let mut sum = 0.0f32;
    let mut grad = [0.0f32; 3];
    let mut acc = [0.0f32; 3];
    let mut amp = 0.5f32;
    let mut freq = base;
    let mut m = IDENTITY;
    let gain = mix(0.5, RECIPE_ROCK_GAIN, rock);
    let soft = RECIPE_SOFT + RECIPE_SOFT_AGE * age.sqrt();
    for i in 0..FBM_OCTAVES {
        let fade = band(freq, footprint);
        if fade <= 0.0 {
            break;
        }
        let k = freq * GN_FREQ;
        let nd = tnoise(add(scale(mul(m, p), k), shift(i, FBM_SHIFT, seed, None))).map(|x| x * GN_GAIN);
        let dn = scale(mul_t(m, [nd[1], nd[2], nd[3]]), k);
        let an = (nd[0] * nd[0] + soft * soft).sqrt();
        let v = mix(nd[0], 1.0 - 2.0 * an, ridge);
        let dv = mix3(dn, scale(dn, -2.0 * (nd[0] / an)), ridge);
        let fa = freq / RECIPE_DIFFUSE_FREQ;
        let diffuse = (-age * fa * fa * RECIPE_DIFFUSE_RATE).exp_d().max(RECIPE_DIFFUSE_FLOOR);
        let damp = 1.0 / (1.0 + erode * RECIPE_ERODE * dot(acc, acc));
        let w = amp * fade * diffuse * damp;
        sum += w * v;
        grad = add(grad, scale(dv, w));
        let s = amp * diffuse * damp;
        acc = add(acc, scale(dv, s).map(|x| x / base));
        amp *= gain;
        freq *= FBM_LACUNARITY;
        m = mat_mul(OCTAVE_ROT, m);
    }
    [sum, grad[0], grad[1], grad[2]]
}

/// globe.wgsl `fbm_v`: the old value-noise fractal sum (smooth only), kept
/// for the coastline. Roughly −1 … 1.
pub fn fbm_v(p: V3, base: f32, footprint: f32, seed: f32) -> f32 {
    let (mut sum, mut amp, mut freq) = (0.0f32, 0.5f32, base);
    let limit = VFBM_NYQUIST / footprint.max(1e-7);
    for i in 0..FBM_OCTAVES {
        let fade = (2.0 - freq / limit).clamp(0.0, 1.0);
        if fade <= 0.0 {
            break;
        }
        let n = vnoise(add(scale(p, freq), shift(i, FBM_SHIFT, seed, None)));
        sum += amp * fade * (n * 2.0 - 1.0);
        amp *= 0.5;
        freq *= FBM_LACUNARITY;
    }
    sum
}

/// globe.wgsl `coast_fbm`: the coastline noise at direction `p` (Bevy
/// axes, unit sphere), with octaves down to `footprint` (radians). Roughly
/// −1 … 1, at most `coast_max()` either way.
pub fn coast_fbm(p: V3, footprint: f32, seed: f32) -> f32 {
    let fw = footprint.max(COAST_WARP_FOOTPRINT);
    let w = [
        fbm_v(p, COAST_WARP_BASE, fw, seed),
        fbm_v(add(p, COAST_WARP_OFFSETS[0]), COAST_WARP_BASE, fw, seed),
        fbm_v(add(p, COAST_WARP_OFFSETS[1]), COAST_WARP_BASE, fw, seed),
    ];
    let q = add(p, scale(w, COAST_WARP));
    let (mut sum, mut amp, mut freq) = (0.0f32, COAST_AMP, COAST_BASE);
    let limit = VFBM_NYQUIST / footprint.max(1e-7);
    for i in 0..FBM_OCTAVES {
        let fade = (2.0 - freq / limit).clamp(0.0, 1.0);
        if fade <= 0.0 {
            break;
        }
        let n = vnoise(add(scale(q, freq), shift(i, COAST_SHIFT, seed, Some(COAST_SALT))));
        sum += amp * fade * (n * 2.0 - 1.0);
        amp *= COAST_GAIN;
        freq *= COAST_LACUNARITY;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Points spread over the unit sphere (a golden-angle spiral).
    fn sphere(n: usize) -> Vec<V3> {
        (0..n)
            .map(|i| {
                let z = 1.0 - (2.0 * i as f64 + 1.0) / n as f64;
                let r = (1.0 - z * z).sqrt();
                let a = i as f64 * 2.399_963_229_728_653;
                [(r * a.cos_d()) as f32, z as f32, (r * a.sin_d()) as f32]
            })
            .collect()
    }

    #[test]
    fn constants_print_back_to_themselves() {
        let src = wgsl_consts();
        for line in src.lines().filter(|l| l.contains(": f32 = ")) {
            let (name, value) = line.trim_start_matches("const ").split_once(": f32 = ").unwrap();
            let x: f32 = value.trim_end_matches(';').parse().unwrap();
            assert!(x.is_finite(), "{name}");
        }
        assert!(src.contains(&format!("const GN_FREQ: f32 = {GN_FREQ:?};")));
        assert_eq!(coast_max(), 1.125);
    }

    #[test]
    fn octave_rotation_is_orthonormal() {
        let r = OCTAVE_ROT;
        for i in 0..3 {
            for j in 0..3 {
                let d = dot(r[i], r[j]);
                let want = if i == j { 1.0 } else { 0.0 };
                assert!((d - want).abs() < 1e-6, "{i} {j}: {d}");
            }
        }
    }

    #[test]
    fn halves_round_trip() {
        for x in [0.0f32, 1.0, -2.0, 0.5, 0.123_456, -0.987_65, 3.25] {
            let back = f16_value(f16_bits(x));
            assert!((back - x).abs() <= x.abs() * 1e-3, "{x} -> {back}");
        }
        assert_eq!(f16_value(0x3c00), 1.0);
    }

    /// The periodic lattice is the shader's lattice inside the first period.
    #[test]
    fn periodic_lattice_is_the_shaders() {
        for c in [[0, 0, 0], [3, 7, 15], [15, 1, 9]] {
            assert_eq!(grad12_periodic(c, 0), grad12(c));
        }
        let p = [3.3f32, 7.1, 11.9];
        let a = gnoise_periodic(p, 0);
        let b = gnoise_periodic([p[0] + TN_PERIOD as f32, p[1], p[2] - TN_PERIOD as f32], 0);
        // The same lattice cell; the fraction differs in the last bits.
        for c in 0..4 {
            assert!((a[c] - b[c]).abs() < 1e-5, "{a:?} {b:?}");
        }
    }

    /// At a texel centre the sampled texture is that texel, and between
    /// texels it is close to the noise it was baked from.
    #[test]
    fn tnoise_reads_the_bake() {
        let texels = noise_texels();
        let (x, y, z) = (5usize, 17usize, 40usize);
        let p = [x, y, z].map(|c| c as f32 / TN_TEXELS as f32);
        let want = texels[x + TN_SIZE * (y + TN_SIZE * z)].map(f16_value);
        assert_eq!(tnoise(p), want);
        let (mut worst, mut mean) = (0.0f32, 0.0f32);
        let pts = sphere(2000);
        for &p in &pts {
            let d = (tnoise(scale(p, 7.3))[0] - gnoise_periodic(scale(p, 7.3), 0)[0]).abs();
            worst = worst.max(d);
            mean += d / pts.len() as f32;
        }
        // Trilinear over a quarter-cell grid: close, not exact (the noise
        // spans about ±1).
        assert!(worst < 0.2 && mean < 0.04, "worst {worst}, mean {mean}");
    }

    #[test]
    fn vnoise_in_unit_range() {
        for p in sphere(2000).into_iter().map(|p| scale(p, 37.0)) {
            let v = vnoise(p);
            assert!((0.0..=1.0).contains(&v), "{v}");
        }
    }

    /// The analytic gradients agree with finite differences: exactly for
    /// the ALU noise, and roughly for the sums over the baked texture, whose
    /// stored gradient is interpolated while its value is piecewise
    /// trilinear between texels.
    #[test]
    fn gradients() {
        let p = [0.6f32, -0.48, 0.64];
        let fd = |f: &dyn Fn(V3) -> f32, a: usize, e: f32| {
            let (mut hi, mut lo) = (p, p);
            hi[a] += e;
            lo[a] -= e;
            (f(hi) - f(lo)) / (2.0 * e)
        };
        for a in 0..3 {
            let g = gnoise(scale(p, 5.0))[a + 1] * 5.0;
            let d = fd(&|q| gnoise(scale(q, 5.0))[0], a, 1e-3);
            assert!((d - g).abs() < 1e-2 * g.abs().max(1.0), "gnoise axis {a}: {d} vs {g}");
        }
        // Over many points, the sums' gradients follow the finite
        // differences of their values (correlation, as the texture's
        // piecewise-linear value can't match any one gradient closely).
        type Sum<'a> = &'a dyn Fn(V3) -> [f32; 4];
        let sums: [(&str, Sum); 2] = [
            ("fbm_d", &|q| fbm_d(q, 6.0, 2e-2, 0.4, 0.0)),
            ("fbm_recipe", &|q| fbm_recipe(q, 6.0, 2e-2, 0.5, 0.3, 0.2, 0.5, 0.0)),
        ];
        for (name, f) in sums {
            let (mut sxy, mut sxx, mut syy) = (0.0f64, 0.0f64, 0.0f64);
            for q in sphere(400) {
                let g = f(q);
                for a in 0..3 {
                    let (mut hi, mut lo) = (q, q);
                    hi[a] += 2e-3;
                    lo[a] -= 2e-3;
                    let d = ((f(hi)[0] - f(lo)[0]) / 4e-3) as f64;
                    let g = g[a + 1] as f64;
                    sxy += d * g;
                    sxx += d * d;
                    syy += g * g;
                }
            }
            let corr = sxy / (sxx * syy).sqrt();
            assert!(corr > 0.9, "{name}: correlation {corr}");
        }
    }

    /// The twin's output, pinned: a change here is a change to what the
    /// globe draws (or a broken twin), so it must be deliberate. Pure f32
    /// with a fixed order, so the same on every platform.
    #[test]
    fn determinism_hash() {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |x: f32| {
            h ^= x.to_bits() as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for (i, p) in sphere(256).into_iter().enumerate() {
            let fp = [1e-2, 1e-3, 1e-4, 1e-5][i % 4];
            eat(vnoise(scale(p, 50.0)));
            gnoise(scale(p, 9.0)).into_iter().for_each(&mut eat);
            fbm_d(p, 60.0, fp, (i % 3) as f32 * 0.5, 0.0).into_iter().for_each(&mut eat);
            fbm_recipe(p, 60.0, fp, 0.7, 0.4, 0.3, 0.5, 0.0).into_iter().for_each(&mut eat);
            eat(coast_fbm(p, fp, 0.0));
        }
        assert_eq!(h, PINNED, "twin output changed: {h:#x}");
    }
    const PINNED: u64 = 0x980b_ec53_50c7_bad2;
}
