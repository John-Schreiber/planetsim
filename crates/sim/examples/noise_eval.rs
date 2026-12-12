//! Side-by-side evaluation of noise candidates for the globe surface
//! (docs/deprecated/globe-surface-texture.md, phase 1). Self-contained: each candidate
//! mirrors what the WGSL would do, in f32, on the shader's own `pcg3` hash.
//!
//! Writes `out/noise_eval/sheet.png` (rows = candidates; columns = fBm,
//! ridged, eroded, low-sun hillshade of fBm and of ridged) plus one PNG per
//! panel, and prints cost, isotropy, distribution and derivative-accuracy
//! figures.
//!
//! `cargo ex noise_eval` for the pictures; `--release` for timings you
//! intend to quote.

use std::hint::black_box;
use std::time::Instant;

type V = [f32; 3];

fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V, s: f32) -> V {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

// ------------------------------------------------------------------ hash

/// The shader's hash (noise.wgsl), bit for bit.
fn pcg3(v: [u32; 3]) -> [u32; 3] {
    let mut v = v.map(|x| x.wrapping_mul(1664525).wrapping_add(1013904223));
    v[0] = v[0].wrapping_add(v[1].wrapping_mul(v[2]));
    v[1] = v[1].wrapping_add(v[2].wrapping_mul(v[0]));
    v[2] = v[2].wrapping_add(v[0].wrapping_mul(v[1]));
    v = v.map(|x| x ^ (x >> 16));
    v[0] = v[0].wrapping_add(v[1].wrapping_mul(v[2]));
    v[1] = v[1].wrapping_add(v[2].wrapping_mul(v[0]));
    v[2] = v[2].wrapping_add(v[0].wrapping_mul(v[1]));
    v
}

fn h3(c: [i32; 3]) -> [u32; 3] {
    pcg3(c.map(|x| x as u32))
}

fn hash01(c: [i32; 3]) -> f32 {
    (h3(c)[0] & 0xffffff) as f32 / 16777215.0
}

const EDGES: [V; 12] = [
    [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0], [1.0, -1.0, 0.0], [-1.0, -1.0, 0.0],
    [1.0, 0.0, 1.0], [-1.0, 0.0, 1.0], [1.0, 0.0, -1.0], [-1.0, 0.0, -1.0],
    [0.0, 1.0, 1.0], [0.0, -1.0, 1.0], [0.0, 1.0, -1.0], [0.0, -1.0, -1.0],
];

/// Classic "improved Perlin" gradient: one of the 12 cube edges.
fn grad_edge(c: [i32; 3]) -> V {
    EDGES[(h3(c)[0] % 12) as usize]
}

/// A uniformly random unit vector (three hashed numbers, normalised from a
/// Gaussian-ish cube sample; cheap and close to uniform on the sphere).
fn grad_sphere(c: [i32; 3]) -> V {
    let h = h3(c);
    let z = (h[0] & 0xffff) as f32 / 32767.5 - 1.0;
    let a = (h[1] & 0xffff) as f32 / 65535.0 * std::f32::consts::TAU;
    let r = (1.0 - z * z).max(0.0).sqrt();
    // Scale so its variance matches the edge set (|g| = √2).
    mul([r * libm::cosf(a), r * libm::sinf(a), z], std::f32::consts::SQRT_2)
}

// ------------------------------------------------------------- noises

/// (value, gradient). Every candidate returns roughly −1 … 1.
type Nd = (f32, V);

fn fade(f: f32) -> (f32, f32) {
    (f * f * f * (f * (f * 6.0 - 15.0) + 10.0), 30.0 * f * f * (f * (f - 2.0) + 1.0))
}

/// Trilinear blend with analytic derivatives (Quilez). `corner(i)` gives
/// value and gradient contribution at corner i (bit 0 = x, 1 = y, 2 = z).
fn lattice(p: V, corner: impl Fn([i32; 3], V) -> (f32, V)) -> Nd {
    let i = p.map(|x| x.floor() as i32);
    let f = [p[0] - i[0] as f32, p[1] - i[1] as f32, p[2] - i[2] as f32];
    let (ux, dx) = fade(f[0]);
    let (uy, dy) = fade(f[1]);
    let (uz, dz) = fade(f[2]);
    let mut v = [0.0f32; 8];
    let mut g = [[0.0f32; 3]; 8];
    for k in 0..8 {
        let o = [(k & 1) as i32, ((k >> 1) & 1) as i32, ((k >> 2) & 1) as i32];
        let c = [i[0] + o[0], i[1] + o[1], i[2] + o[2]];
        let r = sub(f, o.map(|x| x as f32));
        (v[k], g[k]) = corner(c, r);
    }
    let (a, b, c, d, e, ff, gg, h) = (v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]);
    let k1 = b - a;
    let k2 = c - a;
    let k3 = e - a;
    let k4 = a - b - c + d;
    let k5 = a - c - e + gg;
    let k6 = a - b - e + ff;
    let k7 = -a + b + c - d + e - ff - gg + h;
    let val = a + k1 * ux + k2 * uy + k3 * uz + k4 * ux * uy + k5 * uy * uz + k6 * uz * ux + k7 * ux * uy * uz;
    let mut grad = [0.0; 3];
    for ax in 0..3 {
        let (ga, gb, gc, gd, ge, gf, ggg, gh) = (g[0][ax], g[1][ax], g[2][ax], g[3][ax], g[4][ax], g[5][ax], g[6][ax], g[7][ax]);
        grad[ax] = ga + ux * (gb - ga) + uy * (gc - ga) + uz * (ge - ga)
            + ux * uy * (ga - gb - gc + gd)
            + uy * uz * (ga - gc - ge + ggg)
            + uz * ux * (ga - gb - ge + gf)
            + ux * uy * uz * (-ga + gb + gc - gd + ge - gf - ggg + gh);
    }
    grad[0] += dx * (k1 + k4 * uy + k6 * uz + k7 * uy * uz);
    grad[1] += dy * (k2 + k5 * uz + k4 * ux + k7 * uz * ux);
    grad[2] += dz * (k3 + k6 * ux + k5 * uy + k7 * ux * uy);
    (val, grad)
}

/// Today's noise: hashed values, quintic (noise.wgsl `vnoise`), mapped to −1 … 1.
fn value(p: V) -> Nd {
    let (v, g) = lattice(p, |c, _| (hash01(c) * 2.0 - 1.0, [0.0; 3]));
    (v, g)
}

fn perlin_edge(p: V) -> Nd {
    lattice(p, |c, r| {
        let g = grad_edge(c);
        (dot(g, r), g)
    })
}

fn perlin_sphere(p: V) -> Nd {
    lattice(p, |c, r| {
        let g = grad_sphere(c);
        (dot(g, r), g)
    })
}

/// Kernel radius² 0.5: the classic 0.6 reaches past the four corners
/// summed, which leaves small seams (the first run measured them as a 33%
/// gradient error). Scale chosen for a similar spread to Perlin.
const SIMPLEX_K: f32 = 70.0;

/// 3D simplex noise with analytic derivatives (Gustavson's sdnoise3).
fn simplex(p: V) -> Nd {
    const F3: f32 = 1.0 / 3.0;
    const G3: f32 = 1.0 / 6.0;
    let s = (p[0] + p[1] + p[2]) * F3;
    let i = p.map(|x| (x + s).floor() as i32);
    let t = (i[0] + i[1] + i[2]) as f32 * G3;
    let x0 = [p[0] - (i[0] as f32 - t), p[1] - (i[1] as f32 - t), p[2] - (i[2] as f32 - t)];
    let (i1, i2) = if x0[0] >= x0[1] {
        if x0[1] >= x0[2] {
            ([1, 0, 0], [1, 1, 0])
        } else if x0[0] >= x0[2] {
            ([1, 0, 0], [1, 0, 1])
        } else {
            ([0, 0, 1], [1, 0, 1])
        }
    } else if x0[1] < x0[2] {
        ([0, 0, 1], [0, 1, 1])
    } else if x0[0] < x0[2] {
        ([0, 1, 0], [0, 1, 1])
    } else {
        ([0, 1, 0], [1, 1, 0])
    };
    let offs = [[0, 0, 0], i1, i2, [1, 1, 1]];
    let mut val = 0.0;
    let mut grad = [0.0; 3];
    for (k, o) in offs.iter().enumerate() {
        let x = sub(add(x0, [G3 * k as f32; 3]), o.map(|v| v as f32));
        let tt = 0.5 - dot(x, x);
        if tt <= 0.0 {
            continue;
        }
        let g = grad_edge([i[0] + o[0], i[1] + o[1], i[2] + o[2]]);
        let gd = dot(g, x);
        let t2 = tt * tt;
        let t4 = t2 * t2;
        val += t4 * gd;
        grad = add(grad, add(mul(g, t4), mul(x, -8.0 * tt * t2 * gd)));
    }
    (SIMPLEX_K * val, mul(grad, SIMPLEX_K))
}

// ------------------------------------------------------- candidates

struct Cand {
    name: &'static str,
    noise: fn(V) -> Nd,
    rotate: bool,
    /// Input frequency and output gain that give this noise Perlin's
    /// feature size (gradient rms / std) and spread, so the pictures compare
    /// texture rather than scale. Set by `calibrate`.
    fs: f32,
    gain: f32,
}

fn cands() -> Vec<Cand> {
    let c = |name, noise, rotate| Cand { name, noise, rotate, fs: 1.0, gain: 1.0 };
    let mut v = vec![
        c("value (today)", value as fn(V) -> Nd, false),
        c("perlin", perlin_edge, false),
        c("perlin + rotation", perlin_edge, true),
        c("perlin sphere-grad + rotation", perlin_sphere, true),
        c("simplex", simplex, false),
        c("simplex + rotation", simplex, true),
    ];
    let spread = |n: fn(V) -> Nd| {
        let pts = points(1 << 16);
        let k = pts.len() as f32;
        let vals: Vec<Nd> = pts.iter().map(|&p| n(p)).collect();
        let m = vals.iter().map(|v| v.0).sum::<f32>() / k;
        let std = (vals.iter().map(|v| (v.0 - m).powi(2)).sum::<f32>() / k).sqrt();
        let grms = (vals.iter().map(|v| dot(v.1, v.1)).sum::<f32>() / k).sqrt();
        (std, grms / std)
    };
    let (ps, pf) = spread(perlin_edge);
    for c in &mut v {
        let (s, f) = spread(c.noise);
        c.fs = pf / f;
        c.gain = ps / s;
    }
    v
}

/// Per-octave rotation (Quilez's m3, orthonormal), so octaves don't share
/// lattice axes.
const ROT: [[f32; 3]; 3] = [[0.00, 0.80, 0.60], [-0.80, 0.36, -0.48], [-0.60, -0.48, 0.64]];

fn rot(p: V) -> V {
    [dot(ROT[0], p), dot(ROT[1], p), dot(ROT[2], p)]
}

#[derive(Clone, Copy)]
enum Kind {
    Fbm,
    Ridged,
    Eroded,
}

/// fBm with `oct` octaves, lacunarity 2.03, gain 0.5; per-octave offsets as
/// in globe.wgsl. Eroded: later octaves damped where earlier ones are
/// steep (Quilez), using the analytic gradient.
fn fbm(c: &Cand, p: V, oct: u32, kind: Kind) -> f32 {
    let mut q = p;
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut dsum = [0.0f32; 2];
    for i in 0..oct {
        let off = 17.31 * i as f32;
        let (n, g) = (c.noise)(mul(add(q, [off; 3]), c.fs));
        let (n, g) = (n * c.gain, mul(g, c.gain * c.fs));
        match kind {
            Kind::Fbm => sum += amp * n,
            Kind::Ridged => sum += amp * (1.0 - 2.0 * n.abs()),
            Kind::Eroded => {
                dsum[0] += g[0] * amp;
                dsum[1] += g[1] * amp;
                sum += amp * n / (1.0 + 4.0 * (dsum[0] * dsum[0] + dsum[1] * dsum[1]));
            }
        }
        amp *= 0.5;
        q = mul(q, 2.03);
        if c.rotate {
            q = rot(q);
        }
    }
    sum
}

// ------------------------------------------------------------ pictures

const TILE: usize = 256;
const GAP: usize = 4;
/// Lattice units across one tile at the first octave.
const SPAN: f32 = 6.0;
/// The slice: z fixed off the lattice (z = integer is Perlin's worst case;
/// the sphere cuts every slice, so this is typical, not cherry-picked).
const Z: f32 = 0.37;

fn field(c: &Cand, kind: Kind) -> Vec<f32> {
    (0..TILE * TILE)
        .map(|k| {
            let (x, y) = ((k % TILE) as f32, (k / TILE) as f32);
            fbm(c, [x / TILE as f32 * SPAN, y / TILE as f32 * SPAN, Z], 8, kind)
        })
        .collect()
}

/// Normalise to mean 0.5, std 0.18 so every candidate shows at the same
/// contrast (the raw spread differs; it is printed separately).
fn to_grey(f: &[f32]) -> Vec<f32> {
    let n = f.len() as f32;
    let m = f.iter().sum::<f32>() / n;
    let s = (f.iter().map(|v| (v - m) * (v - m)).sum::<f32>() / n).sqrt().max(1e-6);
    f.iter().map(|v| (0.5 + 0.18 * (v - m) / s).clamp(0.0, 1.0)).collect()
}

/// Hillshade at a low sun (25° elevation, from the north-west), the light
/// that shows bump artefacts most.
fn hillshade(f: &[f32]) -> Vec<f32> {
    let n = f.len() as f32;
    let m = f.iter().sum::<f32>() / n;
    let s = (f.iter().map(|v| (v - m) * (v - m)).sum::<f32>() / n).sqrt().max(1e-6);
    let relief = 2.0 / s;
    let el = 25f32.to_radians();
    let sun = [-libm::cosf(el) * std::f32::consts::FRAC_1_SQRT_2, -libm::cosf(el) * std::f32::consts::FRAC_1_SQRT_2, libm::sinf(el)];
    let at = |x: usize, y: usize| f[y.min(TILE - 1) * TILE + x.min(TILE - 1)];
    (0..TILE * TILE)
        .map(|k| {
            let (x, y) = (k % TILE, k / TILE);
            let gx = (at(x + 1, y) - at(x.saturating_sub(1), y)) * 0.5 * relief;
            let gy = (at(x, y + 1) - at(x, y.saturating_sub(1))) * 0.5 * relief;
            let nn = [-gx, -gy, 1.0];
            let l = dot(nn, nn).sqrt();
            (0.08 + 0.92 * (dot(nn, sun) / l).max(0.0)).clamp(0.0, 1.0)
        })
        .collect()
}

fn save_tile(path: &std::path::Path, g: &[f32]) {
    let px: Vec<u8> = g.iter().map(|v| (libm::powf(*v, 1.0 / 2.2) * 255.0).round() as u8).collect();
    image::GrayImage::from_raw(TILE as u32, TILE as u32, px).expect("size").save(path).expect("write png");
}

// ------------------------------------------------------------- metrics

/// Deterministic sample points away from any lattice alignment.
fn points(n: usize) -> Vec<V> {
    (0..n)
        .map(|k| {
            let h = pcg3([k as u32, 7, 99]);
            h.map(|x| (x & 0xfffff) as f32 / 1048575.0 * 64.0 - 32.0)
        })
        .collect()
}

struct Stats {
    ns: f64,
    fbm_ns: f64,
    std: f32,
    kurt: f32,
    centre: f32,
    aniso: f32,
    deriv_err: f32,
}

fn measure(c: &Cand) -> Stats {
    let pts = points(1 << 20);
    // Single-octave cost (value and gradient together).
    let t = Instant::now();
    let mut acc = 0.0f32;
    for _ in 0..4 {
        for &p in &pts {
            let (v, g) = (c.noise)(black_box(p));
            acc += v + g[0];
        }
    }
    black_box(acc);
    let ns = t.elapsed().as_secs_f64() * 1e9 / (4 * pts.len()) as f64;
    let t = Instant::now();
    for &p in &pts[..1 << 17] {
        acc += fbm(c, black_box(p), 8, Kind::Fbm);
    }
    black_box(acc);
    let fbm_ns = t.elapsed().as_secs_f64() * 1e9 / (1 << 17) as f64;

    // Distribution of one octave.
    let vals: Vec<f32> = pts.iter().map(|&p| (c.noise)(p).0).collect();
    let n = vals.len() as f32;
    let m = vals.iter().sum::<f32>() / n;
    let var = vals.iter().map(|v| (v - m).powi(2)).sum::<f32>() / n;
    let kurt = vals.iter().map(|v| (v - m).powi(4)).sum::<f32>() / n / (var * var);
    let std = var.sqrt();
    let centre = vals.iter().filter(|v| (*v - m).abs() < 0.1 * std).count() as f32 / n;

    // Isotropy: mean squared directional derivative over 26 directions (axes,
    // face and body diagonals). 1.0 = the same in every direction.
    let mut dirs = Vec::new();
    for x in -1..=1 {
        for y in -1..=1 {
            for z in -1..=1 {
                if (x, y, z) > (0, 0, 0) {
                    let d = [x as f32, y as f32, z as f32];
                    dirs.push(mul(d, 1.0 / dot(d, d).sqrt()));
                }
            }
        }
    }
    let grads: Vec<V> = pts[..1 << 16].iter().map(|&p| (c.noise)(p).1).collect();
    let energy: Vec<f32> = dirs.iter().map(|&d| grads.iter().map(|g| dot(*g, d).powi(2)).sum::<f32>()).collect();
    let aniso = energy.iter().cloned().fold(0.0, f32::max) / energy.iter().cloned().fold(f32::MAX, f32::min);

    // Analytic gradient against central differences.
    let e = 1e-3;
    let mut worst = 0.0f32;
    for &p in &pts[..1 << 12] {
        let (_, g) = (c.noise)(p);
        let gl = dot(g, g).sqrt().max(0.3);
        for ax in 0..3 {
            let mut a = p;
            let mut b = p;
            a[ax] += e;
            b[ax] -= e;
            let fd = ((c.noise)(a).0 - (c.noise)(b).0) / (2.0 * e);
            worst = worst.max((fd - g[ax]).abs() / gl);
        }
    }
    Stats { ns, fbm_ns, std, kurt, centre, aniso, deriv_err: worst }
}

// ----------------------------------------------------- terrain recipes

/// Spectral shaping of Perlin + rotation for one kind of ground. Heights and
/// distances are in the same units, so slopes and shading compare across
/// recipes (nothing is normalised per picture).
#[derive(Clone)]
struct Recipe {
    name: &'static str,
    slug: &'static str,
    /// Overall relief: amplitude of the first octave.
    amp: f32,
    /// Hurst exponent: each octave's amplitude is lacunarity^−H times the
    /// last. H ≈ 1: smooth, big shapes dominate; H ≈ 0.4: rough, fine detail
    /// almost as strong as coarse.
    hurst: f32,
    /// 0 smooth fBm … 1 ridged (sharp crests).
    ridge: f32,
    /// Crest softness (0 knife-edge); rounding of ridged crests.
    soft: f32,
    /// Erosion: later octaves damped where the ground above them is steep,
    /// leaving smooth valley floors and fans between rough slopes.
    erode: f32,
    /// Low-pass cut-off (cycles per unit; ∞ = none): removes fine detail.
    lowpass: f32,
    /// High-pass cut-off (cycles per unit; 0 = none): removes broad shape,
    /// so the ground is flat at large scale but rough up close.
    highpass: f32,
    /// Age as hillslope diffusion κt (unit²): each octave decays by
    /// exp(−κt·(2πf)²/…); crests round off; relief lowers.
    age: f32,
}

const LAC: f32 = 2.03;
const F0: f32 = 0.5;
const R_TILE: usize = 320;
const R_SPAN: f32 = 3.0;
const OCTAVES: usize = 12;

impl Recipe {
    /// Amplitude multiplier for octave `i` (frequency f) from the spectrum
    /// controls alone: H, filters and diffusion, without the footprint fade.
    fn weight(&self, i: usize) -> (f32, f32) {
        let f = F0 * LAC.powi(i as i32);
        let spec = libm::powf(LAC, -self.hurst * i as f32);
        let lp = if self.lowpass.is_finite() { libm::expf(-(f / self.lowpass).powi(2)) } else { 1.0 };
        let hp = if self.highpass > 0.0 { 1.0 - libm::expf(-(f / self.highpass).powi(2)) } else { 1.0 };
        let diff = libm::expf(-self.age * f * f * 6.0);
        (f, self.amp * self.relief_left() * spec * lp * hp * diff)
    }

    /// Relief lost with age beyond what diffusion takes from the fine
    /// octaves (rivers and isostasy lower the whole range).
    fn relief_left(&self) -> f32 {
        1.0 / (1.0 + 25.0 * self.age)
    }

    fn height(&self, p: V) -> f32 {
        let px_per_unit = R_TILE as f32 / R_SPAN;
        let limit = 0.35 * px_per_unit;
        let mut q = mul(p, F0);
        let mut sum = 0.0;
        let mut slope = [0.0f32; 2];
        for i in 0..OCTAVES {
            let (f, w) = self.weight(i);
            let fade = (2.0 - f / limit).clamp(0.0, 1.0);
            if fade <= 0.0 {
                break;
            }
            let (n, g) = perlin_edge(add(q, [17.31 * i as f32; 3]));
            // Ridged with a rounded crest; diffusion rounds crests by a
            // fixed distance, which is a larger share of finer octaves.
            let s = (self.soft + 1.5 * self.age.sqrt() * f).min(1.0);
            let c = (n * n + s * s).sqrt();
            let rn = 1.0 - 2.0 * (c - s) - 0.5;
            let drn = -2.0 * n / c.max(1e-6);
            let v = n + (rn - n) * self.ridge;
            let dv = 1.0 + (drn - 1.0) * self.ridge;
            let damp = 1.0 / (1.0 + self.erode * (slope[0] * slope[0] + slope[1] * slope[1]));
            sum += w * fade * v * damp;
            // Slope in height units per unit distance (q is already scaled
            // by f, so the gradient carries one factor of f).
            slope[0] += w * fade * dv * g[0] * f;
            slope[1] += w * fade * dv * g[1] * f;
            q = rot(mul(q, LAC));
        }
        sum
    }
}

fn recipes() -> Vec<Recipe> {
    let base = Recipe { name: "", slug: "", amp: 0.1, hurst: 1.0, ridge: 0.0, soft: 0.0, erode: 0.0, lowpass: f32::INFINITY, highpass: 0.0, age: 0.0 };
    vec![
        Recipe { name: "Plains: flat and smooth", slug: "plains", amp: 0.03, hurst: 1.0, lowpass: 3.0, ..base.clone() },
        Recipe { name: "Stony flat: flat but rocky", slug: "stony", amp: 0.04, hurst: 0.35, ridge: 0.6, soft: 0.1, highpass: 8.0, ..base.clone() },
        Recipe { name: "Rolling hills", slug: "rolling", amp: 0.32, hurst: 1.0, highpass: 1.5, lowpass: 8.0, erode: 0.3, ..base.clone() },
        Recipe { name: "Young range: steep and jagged", slug: "young", amp: 0.22, hurst: 0.8, ridge: 1.0, erode: 0.15, ..base.clone() },
        Recipe { name: "Old range: worn and eroded", slug: "old", amp: 0.22, hurst: 0.8, ridge: 1.0, erode: 0.6, age: 0.01, ..base.clone() },
    ]
}

/// Blend two recipes' controls, as the vertex shader would interpolate them
/// between cells. The low-pass cut-off is blended as 1/cut-off, so "none"
/// (∞ → 0) is an ordinary value; everything else is linear.
fn lerp_recipe(a: &Recipe, b: &Recipe, t: f32) -> Recipe {
    let l = |x: f32, y: f32| x + (y - x) * t;
    let inv = |c: f32| if c.is_finite() { 1.0 / c } else { 0.0 };
    let lp = l(inv(a.lowpass), inv(b.lowpass));
    Recipe {
        name: "",
        slug: "",
        amp: l(a.amp, b.amp),
        hurst: l(a.hurst, b.hurst),
        ridge: l(a.ridge, b.ridge),
        soft: l(a.soft, b.soft),
        erode: l(a.erode, b.erode),
        lowpass: if lp > 0.0 { 1.0 / lp } else { f32::INFINITY },
        highpass: l(a.highpass, b.highpass),
        age: l(a.age, b.age),
    }
}

/// One continuous strip, five tiles wide: stony flat → plains → rolling
/// hills → old range → young range. Each recipe holds at the centre of its
/// fifth; between centres the controls blend with a smoothstep, per pixel
/// column, exactly as per-cell values interpolated across the globe would.
/// One noise evaluation per pixel, no cross-fade of two textures.
fn blend_strip(dir: &std::path::Path, rs: &[Recipe]) {
    let order = [1usize, 0, 2, 4, 3];
    let (w, h) = (R_TILE * order.len(), R_TILE);
    let at_x = |x: usize| {
        let u = (x as f32 + 0.5) / R_TILE as f32 - 0.5;
        let i = (u.floor().max(0.0) as usize).min(order.len() - 2);
        let t = (u - i as f32).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        lerp_recipe(&rs[order[i]], &rs[order[i + 1]], t)
    };
    let cols: Vec<Recipe> = (0..w).map(at_x).collect();
    let mut f: Vec<f32> = (0..w * h)
        .map(|k| {
            let (x, y) = (k % w, k / w);
            cols[x].height([x as f32 / R_TILE as f32 * R_SPAN, y as f32 / R_TILE as f32 * R_SPAN, Z])
        })
        .collect();
    let m = f.iter().sum::<f32>() / f.len() as f32;
    f.iter_mut().for_each(|v| *v -= m);
    let dx = R_SPAN / R_TILE as f32;
    let el = 30f32.to_radians();
    let sun = [-libm::cosf(el) * std::f32::consts::FRAC_1_SQRT_2, -libm::cosf(el) * std::f32::consts::FRAC_1_SQRT_2, libm::sinf(el)];
    let at = |x: usize, y: usize| f[y.min(h - 1) * w + x.min(w - 1)];
    let shade: Vec<f32> = (0..w * h)
        .map(|k| {
            let (x, y) = (k % w, k / w);
            let gx = (at(x + 1, y) - at(x.saturating_sub(1), y)) / (2.0 * dx);
            let gy = (at(x, y + 1) - at(x, y.saturating_sub(1))) / (2.0 * dx);
            let nn = [-gx, -gy, 1.0];
            (0.1 + 0.9 * (dot(nn, sun) / dot(nn, nn).sqrt()).max(0.0)).clamp(0.0, 1.0)
        })
        .collect();
    save_grey(&dir.join("blend_strip_shade.png"), w, h, &shade);
    let mut prof = vec![0.06f32; w * PROF_H];
    for x in 0..w {
        let top = (PROF_H as f32 * 0.55 - f[(h / 2) * w + x] / dx).clamp(0.0, PROF_H as f32 - 1.0) as usize;
        for y in top..PROF_H {
            prof[y * w + x] = if y == top { 0.95 } else { 0.32 };
        }
    }
    save_grey(&dir.join("blend_strip_profile.png"), w, PROF_H, &prof);
}

fn r_field(r: &Recipe) -> Vec<f32> {
    let f: Vec<f32> = (0..R_TILE * R_TILE)
        .map(|k| {
            let (x, y) = ((k % R_TILE) as f32, (k / R_TILE) as f32);
            r.height([x / R_TILE as f32 * R_SPAN, y / R_TILE as f32 * R_SPAN, Z])
        })
        .collect();
    let m = f.iter().sum::<f32>() / f.len() as f32;
    f.into_iter().map(|v| v - m).collect()
}

/// Shaded relief at true scale (vertical exaggeration 1), low sun from the
/// north-west, so a steeper recipe really does look steeper.
fn r_shade(f: &[f32]) -> Vec<f32> {
    let dx = R_SPAN / R_TILE as f32;
    let el = 30f32.to_radians();
    let sun = [-libm::cosf(el) * std::f32::consts::FRAC_1_SQRT_2, -libm::cosf(el) * std::f32::consts::FRAC_1_SQRT_2, libm::sinf(el)];
    let at = |x: usize, y: usize| f[y.min(R_TILE - 1) * R_TILE + x.min(R_TILE - 1)];
    (0..R_TILE * R_TILE)
        .map(|k| {
            let (x, y) = (k % R_TILE, k / R_TILE);
            let gx = (at(x + 1, y) - at(x.saturating_sub(1), y)) / (2.0 * dx);
            let gy = (at(x, y + 1) - at(x, y.saturating_sub(1))) / (2.0 * dx);
            let nn = [-gx, -gy, 1.0];
            (0.1 + 0.9 * (dot(nn, sun) / dot(nn, nn).sqrt()).max(0.0)).clamp(0.0, 1.0)
        })
        .collect()
}

/// Height as grey on one fixed scale for every recipe (±0.8 units).
fn r_height(f: &[f32]) -> Vec<f32> {
    f.iter().map(|v| (0.5 + v / 1.6).clamp(0.0, 1.0)).collect()
}

const PROF_H: usize = 120;

/// Cross-section along the middle row, same scale as the map (1:1, no
/// vertical exaggeration, the same for all).
fn r_profile(f: &[f32]) -> Vec<f32> {
    let row = R_TILE / 2;
    let dx = R_SPAN / R_TILE as f32;
    let mut img = vec![0.06f32; R_TILE * PROF_H];
    for x in 0..R_TILE {
        let h = f[row * R_TILE + x];
        let top = (PROF_H as f32 * 0.55 - h / dx).clamp(0.0, PROF_H as f32 - 1.0) as usize;
        for y in top..PROF_H {
            img[y * R_TILE + x] = if y == top { 0.95 } else { 0.32 };
        }
    }
    img
}

fn save_grey(path: &std::path::Path, w: usize, h: usize, g: &[f32]) {
    let px: Vec<u8> = g.iter().map(|v| (libm::powf(*v, 1.0 / 2.2) * 255.0).round() as u8).collect();
    image::GrayImage::from_raw(w as u32, h as u32, px).expect("size").save(path).expect("write png");
}

/// Per-octave amplitude of each recipe, written as a script the comparison
/// page loads (file:// pages can't fetch data files).
fn spectrum_js(groups: &[(&str, Vec<Recipe>)]) -> String {
    let mut s = String::from("// Written by `cargo ex noise_eval`.\nconst SPECTRA = {\n");
    for (key, rs) in groups {
        s += &format!("  {key}: [\n");
        for r in rs {
            let pts: Vec<String> = (0..OCTAVES)
                .map(|i| r.weight(i))
                .map(|(f, w)| format!("[{f:.4}, {:.6e}]", w.max(1e-7)))
                .collect();
            s += &format!("    {{ name: {:?}, slug: {:?}, points: [{}] }},\n", r.name, r.slug, pts.join(", "));
        }
        s += "  ],\n";
    }
    s += &format!("  pixel_limit: {:.3},\n}};\n", 0.35 * R_TILE as f32 / R_SPAN);
    s
}

fn terrain_recipes(dir: &std::path::Path) {
    let rs = recipes();
    for r in &rs {
        let f = r_field(r);
        save_grey(&dir.join(format!("recipe_{}_height.png", r.slug)), R_TILE, R_TILE, &r_height(&f));
        save_grey(&dir.join(format!("recipe_{}_shade.png", r.slug)), R_TILE, R_TILE, &r_shade(&f));
        save_grey(&dir.join(format!("recipe_{}_profile.png", r.slug)), R_TILE, PROF_H, &r_profile(&f));
    }
    // One young range, aged: the same seed and spectrum, diffusion acting
    // for longer.
    let young = rs[3].clone();
    let ages: Vec<Recipe> = [(0.0, "fresh"), (0.001, "age1"), (0.003, "age2"), (0.01, "age3"), (0.03, "age4")]
        .iter()
        .map(|&(a, slug)| Recipe { age: a, slug, name: slug, ..young.clone() })
        .collect();
    let ages: Vec<Recipe> = ages
        .into_iter()
        .zip(["κt = 0 (fresh)", "κt = 0.001", "κt = 0.003", "κt = 0.01", "κt = 0.03"])
        .map(|(r, n)| Recipe { name: n, ..r })
        .collect();
    for r in &ages {
        let f = r_field(r);
        save_grey(&dir.join(format!("aging_{}_shade.png", r.slug)), R_TILE, R_TILE, &r_shade(&f));
        save_grey(&dir.join(format!("aging_{}_profile.png", r.slug)), R_TILE, PROF_H, &r_profile(&f));
    }
    blend_strip(dir, &rs);
    std::fs::write(dir.join("spectra.js"), spectrum_js(&[("recipes", rs), ("aging", ages)])).expect("write spectra.js");
    println!("terrain recipes: {}", dir.join("recipe_*.png, aging_*.png, spectra.js").display());
}

fn main() {
    let dir = std::path::Path::new("out/noise_eval");
    std::fs::create_dir_all(dir).expect("create out/noise_eval");
    terrain_recipes(dir);
    if std::env::args().any(|a| a == "--recipes-only") {
        return;
    }
    let cols = 5;
    let rows = 6;
    let (w, h) = (cols * TILE + (cols - 1) * GAP, rows * TILE + (rows - 1) * GAP);
    let cands = cands();
    let mut sheet = vec![1.0f32; w * h];
    for (r, c) in cands.iter().enumerate() {
        let f = field(c, Kind::Fbm);
        let rg = field(c, Kind::Ridged);
        let er = field(c, Kind::Eroded);
        let panels = [to_grey(&f), to_grey(&rg), to_grey(&er), hillshade(&f), hillshade(&rg)];
        let names = ["fbm", "ridged", "eroded", "shade_fbm", "shade_ridged"];
        let slug = c.name.replace(['(', ')'], "").replace(" + ", "_").replace([' ', '-'], "_");
        for (k, p) in panels.iter().enumerate() {
            save_tile(&dir.join(format!("{r}_{slug}_{}.png", names[k])), p);
            let (ox, oy) = (k * (TILE + GAP), r * (TILE + GAP));
            for y in 0..TILE {
                sheet[(oy + y) * w + ox..(oy + y) * w + ox + TILE].copy_from_slice(&p[y * TILE..(y + 1) * TILE]);
            }
        }
    }
    let px: Vec<u8> = sheet.iter().map(|v| (libm::powf(*v, 1.0 / 2.2) * 255.0).round() as u8).collect();
    image::GrayImage::from_raw(w as u32, h as u32, px).expect("size").save(dir.join("sheet.png")).expect("write png");
    println!("sheet: {} (rows top to bottom as below; columns: fbm, ridged, eroded, low-sun shade of fbm, of ridged)", dir.join("sheet.png").display());
    println!();
    println!("{:<30} {:>8} {:>9} {:>6} {:>6} {:>8} {:>7} {:>9}", "candidate", "ns/eval", "ns/fbm8", "std", "kurt", "centre%", "aniso", "dErr");
    for c in &cands {
        let s = measure(c);
        println!(
            "{:<30} {:>8.1} {:>9.1} {:>6.3} {:>6.2} {:>8.1} {:>7.3} {:>9.2e}",
            c.name, s.ns, s.fbm_ns, s.std, s.kurt, s.centre * 100.0, s.aniso, s.deriv_err
        );
        println!("{:<30} calibration: frequency ×{:.3}, gain ×{:.3}", "", c.fs, c.gain);
    }
    println!();
    println!("ns/eval: one octave with gradient (CPU, relative cost only; GPU ratios differ).");
    println!("kurt: kurtosis of one octave (Gaussian 3.0; low = flat, values bunched in a band).");
    println!("centre%: share of samples within ±0.1 std of the mean (pile-up in the middle).");
    println!("aniso: max/min directional-derivative energy over 13 lattice directions (1 = isotropic).");
    println!("dErr: worst analytic-vs-finite-difference gradient error, relative.");
}
