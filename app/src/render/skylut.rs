//! The sky as seen from the ground, tabulated on the CPU whenever the air
//! changes (pressure, dust, colour), for the globe shader's ambient light,
//! the sea's reflection, and multiple scattering in `air.wgsl`
//! (docs/deprecated/light-weather-water.md, phase 0; DESIGN 35).
//!
//! The scattering matches `air.wgsl` (single scattering with a dust-broadened
//! Mie phase function, analytic sun column, exact planet shadow, plus
//! isotropic multiple scattering after Hillaire 2020), so the table stays
//! consistent with the sky drawn by `atmosphere.wgsl` and aerial perspective
//! in `globe.wgsl`. Rows run over the sun's elevation seen from sea level;
//! each row holds:
//! - directional sky irradiance on level ground, a sun-facing wall, and an
//!   anti-sun wall (slot 0, x = 0, 1, 2);
//! - sky radiance at four view elevations and three azimuths from the sun
//!   (slots 1..=4);
//! - the multiple-scattering source factor Ψ_ms at `MS_ALTS` altitudes from
//!   sea level to the top of the shell (slots `MS_SLOT..SLOTS`), read by
//!   `air.wgsl` during ray marching.
//!
//! Units as `air_scatter`: radiance per unit of sunlight. The shader
//! multiplies by the sun's brightness.
//!
//! The observer for irradiance/radiance is at sea level: a mountain top sees
//! a slightly darker, deeper blue sky, which those slots ignore; Ψ_ms varies
//! with altitude across the whole shell.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

/// The table as a small 3D texture, bound at 11 (sampler 12) on every
/// material that runs globe.wgsl's fragment shader (globe, near field,
/// patch overlay). Texel (azimuth, slot, row): slot 0 the irradiance, slot
/// 1 + e the radiance at view elevation e. Filtered, so one fetch blends
/// sun elevation, view elevation and azimuth at once.
pub const SKY_TABLE: Handle<Image> = bevy::asset::uuid_handle!("d6f0a3b2-1c47-4e9a-8b35-7e2c4f9d0a18");

/// Sun elevations, evenly in angle from `EL_MIN_DEG` to 90°. Bottom row is
/// below −19.4° (the horizon dip from the 1.06 shell top), so sea-level sky
/// and multiple scattering both vanish cleanly at deep night.
pub const ROWS: usize = 64;
pub const EL_MIN_DEG: f64 = -22.0;
/// View elevations of the radiance columns, degrees (globe.wgsl `sky_radiance`).
pub const VIEW_EL_DEG: [f64; 4] = [1.0, 8.0, 25.0, 90.0];
/// Azimuths from the sun of the radiance columns, degrees. The shader
/// assumes these three (it interpolates in quarter turns).
pub const AZ_DEG: [f64; 3] = [0.0, 90.0, 180.0];
/// Altitude strata for the multiple-scattering factor Ψ_ms, spaced as u²
/// from sea level to the top of the shell so resolution clusters near the
/// ground. Stored in slots `MS_SLOT..SLOTS`.
pub const MS_ALTS: usize = 6;
pub const MS_SLOT: usize = 1 + VIEW_EL_DEG.len();
pub const SLOTS: usize = MS_SLOT + MS_ALTS;
/// Entries per row: 3 directional irradiances (up, sun-ward wall, anti-sun
/// wall), radiance by elevation-major order, and `MS_ALTS` Ψ_ms values.
pub const STRIDE: usize = 3 + VIEW_EL_DEG.len() * AZ_DEG.len() + MS_ALTS;

/// Minimum atmospheric scale height, planet radii.
pub const AIR_H_MIN: f64 = 1e-4;
/// Rayleigh vertical optical depth at sea level per unit air column.
pub const AIR_RAYLEIGH_TAU: f64 = 0.30;
/// Background haze vertical optical depth at sea level per unit air column.
pub const AIR_HAZE_TAU: f64 = 0.035;
/// Background haze extinction-to-scattering ratio.
pub const AIR_HAZE_EXT: f64 = 1.1;
/// Mineral dust scattering spectrum per unit optical depth (ochre: scatters
/// red most, blue least).
pub const AIR_DUST_SCAT: [f64; 3] = [1.0, 0.8, 0.55];
/// Mineral dust extinction spectrum per unit optical depth (dust absorbs blue).
pub const AIR_DUST_EXT: [f64; 3] = [1.05, 1.15, 1.35];
/// Ren & MacKenzie rational `erfcx` shape parameter in `air_sun_column`.
pub const AIR_ERFCX_K: f64 = 2.911;
/// Sunlight brightness in `air_scatter` / `sky_radiance` units (matches
/// `globe.wgsl` lit surface).
pub const AIR_SUN: f64 = 9.0;

/// Two-lobe Henyey–Greenstein Mie phase function (injected into `air.wgsl`
/// from here, one source of truth). Fine aerosols keep a sharp forward peak
/// (`MIE_G_CORE`), while dust adds a broader forward aureole (`MIE_G_WIDE`),
/// both normalized to integrate to 1 over the sphere.
pub const MIE_G_CORE: f64 = 0.76;
pub const MIE_G_WIDE: f64 = 0.42;
pub const MIE_WIDE_CLEAR: f64 = 0.12;
pub const MIE_WIDE_DUST: f64 = 0.48;
pub const MIE_WIDE_KNEE: f64 = 0.35;

/// Mean planetary ground albedo used when integrating multiple scattering
/// between ground and sky (Earth average ~0.30, Hillaire 2020).
const MS_GROUND_ALBEDO: f64 = 0.30;

/// Steps along each line of sight (the shader's sky uses 16; the table is
/// built rarely, so it can afford more).
const STEPS: usize = 32;
/// Hemisphere quadrature for the irradiance: elevation bands × azimuths.
const IRR_EL: usize = 10;
const IRR_AZ: usize = 16;
/// Sphere quadrature for multiple scattering (Fibonacci sphere over S²).
const MS_DIRS: usize = 64;
const MS_STEPS: usize = 16;

/// The air's parameters, as globe.wgsl's `air_make` takes them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct AirParams {
    /// Air column strength (1 = Earth's).
    pub column: f32,
    /// Dust vertical optical depth.
    pub dust: f32,
    /// Scale height, planet radii.
    pub h: f32,
    /// Outer edge of the air, planet radii (0 = no air).
    pub shell: f32,
    /// Rayleigh colour, relative per channel.
    pub color: [f32; 3],
}

impl AirParams {
    /// From the globe uniform's `air` and `air_color`.
    pub fn from_uniform(air: Vec4, color: Vec4) -> AirParams {
        AirParams { column: air.x, dust: air.y, h: air.z, shell: air.w, color: [color.x, color.y, color.z] }
    }
}

type V3 = [f64; 3];

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// `air_make`'s coefficients, per radius at sea level.
struct Air {
    sun: V3,
    h: f64,
    dust: f64,
    beta_r: V3,
    beta_m: V3,
    ext_m: V3,
}

fn air_make(sun: V3, p: &AirParams) -> Air {
    let h = (p.h as f64).max(AIR_H_MIN);
    let c = p.color.map(|x| x as f64);
    let m = c[0].max(c[1]).max(c[2]).max(1e-9);
    let rel = c.map(|x| x / m);
    let column = (p.column as f64).max(0.0);
    let beta_r = rel.map(|x| x * x * AIR_RAYLEIGH_TAU * column / h);
    let haze = AIR_HAZE_TAU * column / h;
    let dust = (p.dust as f64).max(0.0);
    let d = dust / h;
    let beta_m = [0, 1, 2].map(|i| haze + d * AIR_DUST_SCAT[i]);
    let ext_m = [0, 1, 2].map(|i| haze * AIR_HAZE_EXT + d * AIR_DUST_EXT[i]);
    Air { sun, h, dust, beta_r, beta_m, ext_m }
}

fn hg_phase(mu: f64, g: f64) -> f64 {
    use std::f64::consts::PI;
    (1.0 - g * g) / (4.0 * PI * (1.0 + g * g - 2.0 * g * mu).max(1e-6).powf(1.5))
}

/// Two-lobe Mie phase function matching `air.wgsl`'s `air_phase_m`: dust
/// shifts energy from the tight aerosol peak into a wider solar aureole,
/// conserving integral = 1 over the sphere.
fn air_phase_m(mu: f64, dust: f64) -> f64 {
    let w = MIE_WIDE_CLEAR + (MIE_WIDE_DUST - MIE_WIDE_CLEAR) * (dust / (dust + MIE_WIDE_KNEE));
    (1.0 - w) * hg_phase(mu, MIE_G_CORE) + w * hg_phase(mu, MIE_G_WIDE)
}

fn air_sphere(o: V3, ray: V3, r: f64) -> Option<(f64, f64)> {
    let b = dot(o, ray);
    let c = dot(o, o) - r * r;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let q = disc.sqrt();
    Some((-b - q, -b + q))
}

fn air_density(p: V3, h: f64) -> f64 {
    (-(len(p) - 1.0).max(0.0) / h).exp()
}

/// `air_shadow`: the stretch of the ray inside the planet's shadow.
fn air_shadow(o: V3, ray: V3, sun: V3) -> Option<(f64, f64)> {
    let cs = dot(o, sun);
    let mu = dot(ray, sun);
    let qo = sub(o, scale(sun, cs));
    let qr = sub(ray, scale(sun, mu));
    let a = dot(qr, qr);
    let c = dot(qo, qo) - 1.0;
    let mut span = (-1e30, 1e30);
    if a < 1e-12 {
        if c >= 0.0 {
            return None;
        }
    } else {
        let b = dot(qo, qr);
        let disc = b * b - a * c;
        if disc < 0.0 {
            return None;
        }
        let q = disc.sqrt();
        span = ((-b - q) / a, (-b + q) / a);
    }
    if mu.abs() < 1e-9 {
        if cs >= 0.0 {
            return None;
        }
    } else if mu > 0.0 {
        span.1 = span.1.min(-cs / mu);
    } else {
        span.0 = span.0.max(-cs / mu);
    }
    (span.0 <= span.1).then_some(span)
}

/// `air_sun_column`: air along the sun's ray from `p` to space.
fn air_sun_column(p: V3, sun: V3, h: f64) -> f64 {
    use std::f64::consts::PI;
    let r = len(p);
    let hgt = (r - 1.0).max(0.0) / h;
    let x = r / h;
    let cos_z = dot(p, sun) / r;
    let y = (0.5 * x).sqrt() * cos_z.abs();
    let k = AIR_ERFCX_K;
    let erfcx = k / ((k - 1.0) * PI.sqrt() * y + (PI * y * y + k * k).sqrt());
    let up = (0.5 * PI * x).sqrt() * erfcx;
    if cos_z >= 0.0 {
        return h * (-hgt).exp() * up;
    }
    let sin_z = (1.0 - cos_z * cos_z).max(0.0).sqrt();
    let drop = x * cos_z * cos_z / (1.0 + sin_z);
    let x0 = x * sin_z;
    let lowest = 2.0 * (drop - hgt).exp() * (0.5 * PI * x0).sqrt();
    h * (lowest - (-hgt).exp() * up).max(0.0)
}

/// Exact exponential step integral `(1 - exp(-ext * d)) / ext`, avoiding
/// overshoot at high optical depth (dusty air, grazing paths).
fn step_integral(ext: f64, d: f64, tr_step: f64) -> f64 {
    if ext * d > 1e-5 { (1.0 - tr_step) / ext } else { d * (1.0 - 0.5 * ext * d) }
}

/// Altitude radius of multiple-scattering stratum `k`, spaced quadratically
/// near the ground.
fn ms_radius(k: usize, shell: f64) -> f64 {
    let u = k as f64 / (MS_ALTS - 1) as f64;
    1.0 + (shell - 1.0) * u * u + if k == 0 { 1e-5 } else { 0.0 }
}

/// Fibonacci-sphere unit directions over S² (equal solid-angle weight 1/N).
fn sphere_dirs() -> [V3; MS_DIRS] {
    let mut dirs = [[0.0; 3]; MS_DIRS];
    let golden = std::f64::consts::PI * (3.0 - 5.0_f64.sqrt());
    for (m, d) in dirs.iter_mut().enumerate() {
        let y = 1.0 - (2.0 * m as f64 + 1.0) / MS_DIRS as f64;
        let r = (1.0 - y * y).max(0.0).sqrt();
        let phi = m as f64 * golden;
        *d = [r * phi.cos(), y, r * phi.sin()];
    }
    dirs
}

/// Precompute the isotropic multiple-scattering source factor Ψ_ms(r_k, el_s)
/// after Hillaire (2020): L_2nd / (1 - f_ms). Units match `air_scatter`
/// (radiance per unit sunlight, multiplied by local scattering coefficient
/// along each ray march).
fn build_ms(p: &AirParams) -> Vec<[V3; MS_ALTS]> {
    use std::f64::consts::PI;
    let mut table = vec![[[0.0; 3]; MS_ALTS]; ROWS];
    let shell = p.shell as f64;
    let base = air_make([0.0, 1.0, 0.0], p);
    let extinct = add(base.beta_r, base.ext_m);
    let scat_total = add(base.beta_r, base.beta_m);
    let omega0 = [0, 1, 2].map(|c| if extinct[c] > 1e-12 { scat_total[c] / extinct[c] } else { 0.0 });
    let dirs = sphere_dirs();

    // Transfer factor f_ms(r_k) is sun-independent: precompute ray geometry
    // and optical depth per (altitude, direction) once.
    struct RayGeom {
        hit_ground: bool,
        xg: V3,
        ng: V3,
        ds: f64,
        /// Per step: midpoint density * ds.
        d_step: [f64; MS_STEPS],
        /// Per step: transmittance from o_k to step start, and 1 - tr_step.
        tr_start: [[f64; 3]; MS_STEPS],
        one_minus_tr: [[f64; 3]; MS_STEPS],
        tr_total: V3,
    }

    let radii: [f64; MS_ALTS] = std::array::from_fn(|k| ms_radius(k, shell));
    for (k, &r_k) in radii.iter().enumerate() {
        let o = [0.0, r_k, 0.0];
        let mut f_ms = [0.0; 3];
        let mut geoms = Vec::with_capacity(MS_DIRS);
        for &ray in &dirs {
            let Some((s0, s1)) = air_sphere(o, ray, shell) else { continue };
            let t0 = s0.max(0.0);
            let mut t1 = s1;
            let mut hit_ground = false;
            if let Some((g0, _)) = air_sphere(o, ray, 1.0)
                && g0 > 1e-9
            {
                t1 = t1.min(g0);
                hit_ground = true;
            }
            if t1 <= t0 {
                continue;
            }
            let ds = (t1 - t0) / MS_STEPS as f64;
            let mut tr_view = [1.0; 3];
            let mut d_step = [0.0; MS_STEPS];
            let mut tr_start = [[0.0; 3]; MS_STEPS];
            let mut one_minus_tr = [[0.0; 3]; MS_STEPS];
            for s in 0..MS_STEPS {
                let mid = t0 + (s as f64 + 0.5) * ds;
                let d = air_density(add(o, scale(ray, mid)), base.h) * ds;
                d_step[s] = d;
                tr_start[s] = tr_view;
                for c in 0..3 {
                    let tr_step = (-extinct[c] * d).exp();
                    one_minus_tr[s][c] = 1.0 - tr_step;
                    tr_view[c] *= tr_step;
                }
            }
            for c in 0..3 {
                f_ms[c] += omega0[c] * (1.0 - tr_view[c]) + if hit_ground { MS_GROUND_ALBEDO * tr_view[c] } else { 0.0 };
            }
            let xg = add(o, scale(ray, t1));
            let ng = scale(xg, 1.0 / len(xg).max(1e-9));
            geoms.push((ray, t0, RayGeom { hit_ground, xg, ng, ds, d_step, tr_start, one_minus_tr, tr_total: tr_view }));
        }
        let inv_one_minus_f = [0, 1, 2].map(|c| 1.0 / (1.0 - f_ms[c] / MS_DIRS as f64).max(0.05));

        // Row 0 (EL_MIN_DEG = -22°) stays exact 0 for clean deep-night cutoff.
        for (i, row) in table.iter_mut().enumerate().skip(1) {
            let sun = dir(row_elevation(i), 0.0);
            let mut l2 = [0.0; 3];
            for (ray, t0, g) in &geoms {
                let shade = air_shadow(o, *ray, sun);
                for s in 0..MS_STEPS {
                    let lo = *t0 + s as f64 * g.ds;
                    let hi = lo + g.ds;
                    let mut lit = g.ds;
                    let mut at = lo + 0.5 * g.ds;
                    if let Some((sx, sy)) = shade
                        && sy > lo
                        && sx < hi
                    {
                        let before = (sx - lo).clamp(0.0, g.ds);
                        let after = (hi - sy).clamp(0.0, g.ds);
                        lit = before + after;
                        at = if before >= after { lo + 0.5 * before } else { hi - 0.5 * after };
                    }
                    if lit > 0.0 && g.d_step[s] > 0.0 {
                        let p_lit = add(o, scale(*ray, at));
                        let sun_depth = air_sun_column(p_lit, sun, base.h);
                        let lit_frac = lit / g.ds;
                        for c in 0..3 {
                            let tr_sun = (-extinct[c] * sun_depth).exp();
                            l2[c] += g.tr_start[s][c] * g.one_minus_tr[s][c] * omega0[c] * (1.0 / (4.0 * PI)) * lit_frac * tr_sun;
                        }
                    }
                }
                if g.hit_ground {
                    let ndl = dot(g.ng, sun);
                    if ndl > 0.0 {
                        let sun_depth = air_sun_column(g.xg, sun, base.h);
                        for c in 0..3 {
                            let tr_sun = (-extinct[c] * sun_depth).exp();
                            l2[c] += g.tr_total[c] * (MS_GROUND_ALBEDO / PI) * ndl * tr_sun;
                        }
                    }
                }
            }
            for c in 0..3 {
                row[k][c] = (l2[c] / MS_DIRS as f64) * inv_one_minus_f[c];
            }
        }
    }
    table
}

/// Bilinear lookup of Ψ_ms(p, sun) matching `air.wgsl`'s `sky_ms`.
fn sample_ms(ms: &[[V3; MS_ALTS]], p: V3, sun: V3, shell: f64) -> V3 {
    let r = len(p);
    let sin_el = (dot(p, sun) / r.max(1e-9)).clamp(-1.0, 1.0);
    let el = sin_el.asin();
    let el_min = EL_MIN_DEG.to_radians();
    if el <= el_min {
        return [0.0; 3];
    }
    let rf = ((el - el_min) / (std::f64::consts::FRAC_PI_2 - el_min)).clamp(0.0, 1.0) * (ROWS - 1) as f64;
    let r0 = (rf.floor() as usize).min(ROWS - 1);
    let r1 = (r0 + 1).min(ROWS - 1);
    let fr = rf - r0 as f64;

    let u_alt = ((r - 1.0) / (shell - 1.0).max(1e-4)).clamp(0.0, 1.0).sqrt();
    let af = u_alt * (MS_ALTS - 1) as f64;
    let a0 = (af.floor() as usize).min(MS_ALTS - 1);
    let a1 = (a0 + 1).min(MS_ALTS - 1);
    let fa = af - a0 as f64;

    let mut out = [0.0; 3];
    for c in 0..3 {
        let v0 = ms[r0][a0][c] * (1.0 - fa) + ms[r0][a1][c] * fa;
        let v1 = ms[r1][a0][c] * (1.0 - fa) + ms[r1][a1][c] * fa;
        out[c] = v0 * (1.0 - fr) + v1 * fr;
    }
    out
}

/// `air_scatter`'s light: single + multiple scattering radiance per unit
/// sunlight along `ray` from `o` out to the shell.
fn radiance(a: &Air, o: V3, ray: V3, shell: f64, ms: &[[V3; MS_ALTS]]) -> V3 {
    use std::f64::consts::PI;
    let Some((s0, s1)) = air_sphere(o, ray, shell) else { return [0.0; 3] };
    let t0 = s0.max(0.0);
    let mut t1 = s1;
    // Rays that meet the ground stop there.
    if let Some((g0, _)) = air_sphere(o, ray, 1.0)
        && g0 > 1e-9
    {
        t1 = t1.min(g0);
    }
    if t1 <= t0 {
        return [0.0; 3];
    }
    let extinct = add(a.beta_r, a.ext_m);
    let scat_total = add(a.beta_r, a.beta_m);
    let mu = dot(ray, a.sun);
    let phase_r = 3.0 / (16.0 * PI) * (1.0 + mu * mu);
    let phase_m = air_phase_m(mu, a.dust);
    let scatter = add(scale(a.beta_r, phase_r), scale(a.beta_m, phase_m));
    let shade = air_shadow(o, ray, a.sun);
    let ds = (t1 - t0) / STEPS as f64;
    let mut tr_view = [1.0; 3];
    let mut light = [0.0; 3];
    for i in 0..STEPS {
        let lo = t0 + i as f64 * ds;
        let hi = lo + ds;
        let mid = add(o, scale(ray, lo + 0.5 * ds));
        let d = air_density(mid, a.h) * ds;
        let tr_step = [0, 1, 2].map(|c| (-extinct[c] * d).exp());
        let integ = [0, 1, 2].map(|c| step_integral(extinct[c], d, tr_step[c]));
        let mut lit = ds;
        let mut at = lo + 0.5 * ds;
        if let Some((sx, sy)) = shade
            && sy > lo
            && sx < hi
        {
            let before = (sx - lo).clamp(0.0, ds);
            let after = (hi - sy).clamp(0.0, ds);
            lit = before + after;
            at = if before >= after { lo + 0.5 * before } else { hi - 0.5 * after };
        }
        if lit > 0.0 {
            let p = add(o, scale(ray, at));
            let sun_depth = air_sun_column(p, a.sun, a.h);
            let lit_frac = lit / ds;
            for c in 0..3 {
                let tr_sun = (-extinct[c] * sun_depth).exp();
                light[c] += tr_view[c] * tr_sun * lit_frac * integ[c] * scatter[c];
            }
        }
        let psi = sample_ms(ms, mid, a.sun, shell);
        for c in 0..3 {
            light[c] += tr_view[c] * integ[c] * scat_total[c] * psi[c];
            tr_view[c] *= tr_step[c];
        }
    }
    light
}

/// Sun elevation of row `i`, radians.
fn row_elevation(i: usize) -> f64 {
    let t = i as f64 / (ROWS - 1) as f64;
    (EL_MIN_DEG + t * (90.0 - EL_MIN_DEG)).to_radians()
}

/// A direction with elevation `el` and azimuth `az` from the sun's
/// azimuth, in a frame with up = y and the sun in the x–y plane.
fn dir(el: f64, az: f64) -> V3 {
    [el.cos() * az.cos(), el.sin(), el.cos() * az.sin()]
}

/// The whole table, `ROWS × STRIDE` entries (rgb, w unused).
pub fn build(p: &AirParams) -> Vec<Vec4> {
    let mut out = vec![Vec4::ZERO; ROWS * STRIDE];
    if p.shell <= 1.0 || p.column <= 0.0 {
        return out;
    }
    let ms = build_ms(p);
    // Just above the sea, so level rays don't graze the sphere.
    let o = [0.0, 1.0 + 1e-6, 0.0];
    let shell = p.shell as f64;
    // Row 0 (`EL_MIN_DEG`, deep night) stays exact zero so clamping
    // midnight sun elevations to row 0 leaks zero light on the night side.
    for i in 1..ROWS {
        let el_s = row_elevation(i);
        let a = air_make(dir(el_s, 0.0), p);
        let row = &mut out[i * STRIDE..(i + 1) * STRIDE];
        // Directional irradiances over the upper hemisphere:
        // - e_up: on level ground (∫ L (ω·up) dω)
        // - e_fwd: on a vertical wall facing the sun's azimuth (+x)
        // - e_back: on a vertical wall facing away from the sun (-x)
        let mut e_up = [0.0; 3];
        let mut e_fwd = [0.0; 3];
        let mut e_back = [0.0; 3];
        let del = std::f64::consts::FRAC_PI_2 / IRR_EL as f64;
        let daz = std::f64::consts::TAU / IRR_AZ as f64;
        for j in 0..IRR_EL {
            let el = (j as f64 + 0.5) * del;
            let dw = el.cos() * del * daz;
            for k in 0..IRR_AZ {
                let az = (k as f64 + 0.5) * daz;
                let omega = dir(el, az);
                let l = radiance(&a, o, omega, shell, &ms);
                let wu = omega[1] * dw;
                let wx = omega[0] * dw;
                for c in 0..3 {
                    e_up[c] += l[c] * wu;
                    if wx > 0.0 {
                        e_fwd[c] += l[c] * wx;
                    } else {
                        e_back[c] += l[c] * (-wx);
                    }
                }
            }
        }
        row[0] = Vec4::new(e_up[0] as f32, e_up[1] as f32, e_up[2] as f32, 0.0);
        row[1] = Vec4::new(e_fwd[0] as f32, e_fwd[1] as f32, e_fwd[2] as f32, 0.0);
        row[2] = Vec4::new(e_back[0] as f32, e_back[1] as f32, e_back[2] as f32, 0.0);
        for (ei, &vel) in VIEW_EL_DEG.iter().enumerate() {
            for (ai, &az) in AZ_DEG.iter().enumerate() {
                let l = radiance(&a, o, dir(vel.to_radians(), az.to_radians()), shell, &ms);
                row[3 + ei * AZ_DEG.len() + ai] = Vec4::new(l[0] as f32, l[1] as f32, l[2] as f32, 0.0);
            }
        }
        let ms_base = 3 + VIEW_EL_DEG.len() * AZ_DEG.len();
        for k in 0..MS_ALTS {
            let v = ms[i][k];
            row[ms_base + k] = Vec4::new(v[0] as f32, v[1] as f32, v[2] as f32, 0.0);
        }
    }
    out
}

/// The table's layout and shared scattering constants as WGSL, prepended to
/// `air.wgsl` / `globe.wgsl` / `atmosphere.wgsl` (`effects::register_shaders`),
/// so the shaders never keep their own copy.
pub fn wgsl_consts() -> String {
    let segments = VIEW_EL_DEG
        .windows(2)
        .map(|w| format!("clamp((d - {:?}) / {:?}, 0.0, 1.0)", w[0] as f32, (w[1] - w[0]) as f32))
        .collect::<Vec<_>>()
        .join(" + ");
    format!(
        "const SKY_ROWS: f32 = {ROWS}.0;
const SKY_SLOTS: f32 = {SLOTS}.0;
const SKY_AZ: f32 = {}.0;
const SKY_EL_MIN: f32 = {:?};
const SKY_MS_SLOT: f32 = {MS_SLOT}.0;
const SKY_MS_ALTS: f32 = {MS_ALTS}.0;
const AIR_H_MIN: f32 = {:?};
const AIR_RAYLEIGH_TAU: f32 = {:?};
const AIR_HAZE_TAU: f32 = {:?};
const AIR_HAZE_EXT: f32 = {:?};
const AIR_DUST_SCAT: vec3<f32> = vec3<f32>({:?}, {:?}, {:?});
const AIR_DUST_EXT: vec3<f32> = vec3<f32>({:?}, {:?}, {:?});
const AIR_ERFCX_K: f32 = {:?};
const AIR_SUN: f32 = {:?};
const MIE_G_CORE: f32 = {:?};
const MIE_G_WIDE: f32 = {:?};
const MIE_WIDE_CLEAR: f32 = {:?};
const MIE_WIDE_DUST: f32 = {:?};
const MIE_WIDE_KNEE: f32 = {:?};
fn sky_view_coord(d: f32) -> f32 {{
    return {segments};
}}
",
        AZ_DEG.len(),
        EL_MIN_DEG.to_radians() as f32,
        AIR_H_MIN as f32,
        AIR_RAYLEIGH_TAU as f32,
        AIR_HAZE_TAU as f32,
        AIR_HAZE_EXT as f32,
        AIR_DUST_SCAT[0] as f32,
        AIR_DUST_SCAT[1] as f32,
        AIR_DUST_SCAT[2] as f32,
        AIR_DUST_EXT[0] as f32,
        AIR_DUST_EXT[1] as f32,
        AIR_DUST_EXT[2] as f32,
        AIR_ERFCX_K as f32,
        AIR_SUN as f32,
        MIE_G_CORE as f32,
        MIE_G_WIDE as f32,
        MIE_WIDE_CLEAR as f32,
        MIE_WIDE_DUST as f32,
        MIE_WIDE_KNEE as f32,
    )
}

/// The table (`build`'s layout) as the shader's texture.
pub fn image(table: &[Vec4]) -> Image {
    let (na, nv) = (AZ_DEG.len(), VIEW_EL_DEG.len());
    let ms_base = 3 + nv * na;
    let mut bytes = Vec::with_capacity(ROWS * SLOTS * na * 8);
    for r in 0..ROWS {
        let row = &table[r * STRIDE..(r + 1) * STRIDE];
        for slot in 0..SLOTS {
            for a in 0..na {
                let v = if slot == 0 {
                    row[a]
                } else if slot < MS_SLOT {
                    row[3 + (slot - 1) * na + a]
                } else {
                    row[ms_base + (slot - MS_SLOT)]
                };
                for c in [v.x, v.y, v.z, 0.0] {
                    bytes.extend_from_slice(&crate::render::noisetex::f16_bits(c).to_le_bytes());
                }
            }
        }
    }
    let mut image = Image::new(
        Extent3d { width: na as u32, height: SLOTS as u32, depth_or_array_layers: ROWS as u32 },
        TextureDimension::D3,
        bytes,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        address_mode_w: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// The parameters the table was last built for.
#[derive(Resource, Default)]
pub struct SkyTableState(Option<AirParams>);

/// An empty table at startup, so the binding always has a buffer.
pub fn register(mut images: ResMut<Assets<Image>>) {
    let _ = images.insert(&SKY_TABLE, image(&vec![Vec4::ZERO; ROWS * STRIDE]));
}

/// Rebuild when the air changes: rarely (a new sim frame with a different
/// pressure or dust), and a few milliseconds when it does.
pub fn update(
    materials: Res<Assets<crate::render::effects::GlobeMaterial>>,
    mut state: ResMut<SkyTableState>,
    mut images: ResMut<Assets<Image>>,
) {
    let Some((_, m)) = materials.iter().next() else { return };
    let p = AirParams::from_uniform(m.data.air, m.data.air_color);
    // Small changes in dust or pressure from frame to frame don't show;
    // skip them so the table isn't rebuilt on every sim frame.
    if let Some(old) = state.0
        && close(&old, &p)
    {
        return;
    }
    state.0 = Some(p);
    let _ = images.insert(&SKY_TABLE, image(&build(&p)));
}

fn close(a: &AirParams, b: &AirParams) -> bool {
    let rel = |x: f32, y: f32| (x - y).abs() <= 0.01 * x.abs().max(y.abs()).max(1e-3);
    rel(a.column, b.column)
        && (a.dust - b.dust).abs() < 0.01
        && rel(a.h, b.h)
        && a.shell == b.shell
        && (0..3).all(|c| (a.color[c] - b.color[c]).abs() < 1e-3)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn earth() -> AirParams {
        AirParams { column: 0.9, dust: 0.0, h: 0.009, shell: 1.06, color: [0.35, 0.6, 1.0] }
    }

    fn row_of(deg: f64) -> usize {
        (((deg - EL_MIN_DEG) / (90.0 - EL_MIN_DEG)) * (ROWS - 1) as f64).round() as usize
    }

    fn lum(v: Vec4) -> f64 {
        0.2126 * v.x as f64 + 0.7152 * v.y as f64 + 0.0722 * v.z as f64
    }

    /// Physical direct horizontal irradiance at sun elevation `deg` (unit TOA sun).
    fn direct_horiz(p: &AirParams, deg: f64) -> Vec4 {
        let el = deg.to_radians();
        if el <= 0.0 {
            return Vec4::ZERO;
        }
        let a = air_make(dir(el, 0.0), p);
        let ext = add(a.beta_r, a.ext_m);
        let col = air_sun_column([0.0, 1.0, 0.0], a.sun, a.h);
        let sin_el = el.sin();
        Vec4::new(
            ((-ext[0] * col).exp() * sin_el) as f32,
            ((-ext[1] * col).exp() * sin_el) as f32,
            ((-ext[2] * col).exp() * sin_el) as f32,
            0.0,
        )
    }

    #[test]
    fn noon_sky_is_blue_and_a_fraction_of_the_sun() {
        let t = build(&earth());
        let e = t[row_of(90.0) * STRIDE];
        assert!(e.z > e.y && e.y > e.x, "blue sky: {e:?}");
        assert!(e.z > 0.05 && e.z < 0.6, "irradiance {e:?}");
    }

    /// On a clear Earth-like day at mid sun (30°–45°), multiple scattering
    /// brings diffuse sky irradiance into Earth's 10–20 % share of global
    /// horizontal irradiance (direct + diffuse).
    #[test]
    fn clear_sky_diffuse_fraction_matches_earth() {
        let p = earth();
        let t = build(&p);
        for deg in [15.0, 30.0, 45.0, 60.0, 90.0] {
            let diff = t[row_of(deg) * STRIDE];
            let direct = direct_horiz(&p, deg);
            let frac = lum(diff) / (lum(diff) + lum(direct));
            println!("clear Earth {deg:4.0} deg: diffuse={:.1}%  E_sky=({:.3},{:.3},{:.3})  E_dir=({:.3},{:.3},{:.3})", 100.0 * frac, diff.x, diff.y, diff.z, direct.x, direct.y, direct.z);
            if (30.0..=45.0).contains(&deg) {
                assert!(
                    (0.10..=0.22).contains(&frac),
                    "at {deg}°: diffuse fraction {:.1}% (diff={diff:?}, dir={direct:?})",
                    100.0 * frac
                );
            }
        }
    }

    /// Thicker air or higher dust raises the diffuse share monotonically
    /// (energy shifts from direct beam into diffuse multiple scattering).
    #[test]
    fn diffuse_share_rises_with_pressure_and_dust() {
        let share = |p: &AirParams, deg: f64| {
            let t = build(p);
            let diff = t[row_of(deg) * STRIDE];
            let direct = direct_horiz(p, deg);
            lum(diff) / (lum(diff) + lum(direct))
        };
        let clear = earth();
        let mut thick = earth();
        thick.column = 1.8;
        let mut dusty = earth();
        dusty.dust = 0.5;
        let mut storm = earth();
        storm.dust = 1.5;

        let s_clear = share(&clear, 35.0);
        let s_thick = share(&thick, 35.0);
        let s_dusty = share(&dusty, 35.0);
        let s_storm = share(&storm, 35.0);
        println!("35 deg diffuse share: clear={:.1}% thick(2x)={:.1}% dusty(0.5)={:.1}% storm(1.5)={:.1}%", 100.0 * s_clear, 100.0 * s_thick, 100.0 * s_dusty, 100.0 * s_storm);
        assert!(s_thick > s_clear, "thick {s_thick:.3} <= clear {s_clear:.3}");
        assert!(s_dusty > s_clear, "dusty {s_dusty:.3} <= clear {s_clear:.3}");
        assert!(s_storm > s_dusty, "storm {s_storm:.3} <= dusty {s_dusty:.3}");
    }

    /// Multiple scattering never leaks light at deep night (row 0 = -22°).
    #[test]
    fn deep_night_is_dark_and_twilight_is_not() {
        let t = build(&earth());
        let night = t[0];
        let dusk = t[row_of(-3.0) * STRIDE];
        let noon = t[row_of(90.0) * STRIDE];
        assert_eq!(night, Vec4::ZERO, "zero night irradiance leakage: {night:?}");
        let ms_base = 3 + VIEW_EL_DEG.len() * AZ_DEG.len();
        for k in 0..MS_ALTS {
            assert_eq!(t[ms_base + k], Vec4::ZERO, "zero night MS leakage at alt {k}");
        }
        assert!(dusk.z > 1e-4 && dusk.z < noon.z, "dusk {dusk:?} noon {noon:?}");
    }

    #[test]
    fn low_sun_horizon_is_warmer_toward_the_sun() {
        let t = build(&earth());
        let r = row_of(2.0) * STRIDE;
        let toward = t[r + 3];
        let away = t[r + 3 + 2];
        assert!(toward.x / toward.z > away.x / away.z, "toward {toward:?} away {away:?}");
        // Sun-facing vertical wall gets more irradiance than anti-sun wall at low sun.
        let e_fwd = t[r + 1];
        let e_back = t[r + 2];
        assert!(lum(e_fwd) > lum(e_back), "fwd {e_fwd:?} back {e_back:?}");
    }

    /// The shader's view of the layout carries this
    /// module's numbers.
    #[test]
    fn wgsl_consts_match() {
        let c = wgsl_consts();
        assert!(c.contains(&format!("SKY_ROWS: f32 = {ROWS}.0;")));
        assert!(c.contains(&format!("SKY_SLOTS: f32 = {SLOTS}.0;")));
        assert!(c.contains(&format!("SKY_MS_SLOT: f32 = {MS_SLOT}.0;")));
        assert!(c.contains(&format!("SKY_MS_ALTS: f32 = {MS_ALTS}.0;")));
        for name in [
            "AIR_H_MIN",
            "AIR_RAYLEIGH_TAU",
            "AIR_HAZE_TAU",
            "AIR_HAZE_EXT",
            "AIR_DUST_SCAT",
            "AIR_DUST_EXT",
            "AIR_ERFCX_K",
            "AIR_SUN",
        ] {
            assert!(c.contains(&format!("const {name}:")), "missing {name}");
        }
        assert_eq!(c.matches("clamp((d").count(), VIEW_EL_DEG.len() - 1);
    }

    #[test]
    fn no_air_no_sky() {
        let mut p = earth();
        p.shell = 0.0;
        assert!(build(&p).iter().all(|v| *v == Vec4::ZERO));
        let mut p = earth();
        p.column = 0.0;
        assert!(build(&p).iter().all(|v| *v == Vec4::ZERO));
    }

    /// Extreme dust (optical depth > 2) stays finite, non-negative, dark at
    /// row 0, and transfers most light into diffuse skylight.
    #[test]
    fn extreme_dust_stays_finite_and_diffuse() {
        for dust in [2.5, 4.0, 10.0] {
            let mut p = earth();
            p.dust = dust;
            let t = build(&p);
            for (idx, v) in t.iter().enumerate() {
                assert!(v.is_finite(), "dust={dust} idx={idx} not finite: {v:?}");
                assert!(v.x >= 0.0 && v.y >= 0.0 && v.z >= 0.0, "dust={dust} idx={idx} negative: {v:?}");
            }
            for (k, v) in t.iter().take(STRIDE).enumerate() {
                assert_eq!(*v, Vec4::ZERO, "dust={dust} night row 0 slot {k} leaked: {v:?}");
            }
            let r = row_of(35.0) * STRIDE;
            let diff = t[r];
            let direct = direct_horiz(&p, 35.0);
            let frac = lum(diff) / (lum(diff) + lum(direct));
            assert!(frac > 0.85, "dust={dust} should be mostly diffuse: {frac:.3}");
        }
    }

    /// At zenith (90 deg sun), sun-facing and anti-sun vertical walls receive
    /// equal irradiance.
    #[test]
    fn zenith_directional_irradiance_is_symmetric() {
        let t = build(&earth());
        let r = row_of(90.0) * STRIDE;
        let e_fwd = t[r + 1];
        let e_back = t[r + 2];
        assert!((e_fwd - e_back).length() < 1e-5, "zenith asymmetry: fwd={e_fwd:?} back={e_back:?}");
    }
}
