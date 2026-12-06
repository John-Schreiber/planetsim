//! The sky as seen from the ground, tabulated on the CPU whenever the air
//! changes (pressure, dust, colour), for the globe shader's ambient light
//! and the sea's reflection (docs/light-weather-water.md, phase 0).
//!
//! The scattering is a port of `air.wgsl` (single scattering, analytic sun
//! column, exact planet shadow), so the table matches the sky drawn by
//! `atmosphere.wgsl`. Rows run over the sun's elevation seen from sea
//! level; each row holds the sky's irradiance on a level surface and its
//! radiance at four view elevations and three azimuths from the sun. Units
//! as `air_scatter`: radiance per unit of sunlight. The shader multiplies
//! by the sun's brightness.
//!
//! The observer is always at sea level: a mountain top sees a slightly
//! darker, deeper blue sky, which the table ignores.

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

/// Sun elevations, evenly in angle from `EL_MIN` to 90°. Must match
/// globe.wgsl's `SKY_ROWS`, `SKY_EL_MIN`.
pub const ROWS: usize = 64;
pub const EL_MIN_DEG: f64 = -15.0;
/// View elevations of the radiance columns, degrees (globe.wgsl `sky_radiance`).
pub const VIEW_EL_DEG: [f64; 4] = [1.0, 8.0, 25.0, 90.0];
/// Azimuths from the sun of the radiance columns, degrees. The shader
/// assumes these three (it interpolates in quarter turns).
pub const AZ_DEG: [f64; 3] = [0.0, 90.0, 180.0];
/// Entries per row: the irradiance, then radiance by elevation-major order.
pub const STRIDE: usize = 1 + VIEW_EL_DEG.len() * AZ_DEG.len();

/// Steps along each line of sight (the shader's sky uses 16; the table is
/// built rarely, so it can afford more).
const STEPS: usize = 32;
/// Hemisphere quadrature for the irradiance: elevation bands × azimuths.
const IRR_EL: usize = 10;
const IRR_AZ: usize = 16;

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
    beta_r: V3,
    beta_m: V3,
    ext_m: V3,
}

fn air_make(sun: V3, p: &AirParams) -> Air {
    let h = (p.h as f64).max(1e-4);
    let c = p.color.map(|x| x as f64);
    let m = c[0].max(c[1]).max(c[2]).max(1e-9);
    let rel = c.map(|x| x / m);
    let column = p.column as f64;
    let beta_r = rel.map(|x| x * x * 0.30 * column / h);
    let haze = 0.035 * column / h;
    let d = p.dust as f64 / h;
    let beta_m = [haze + d, haze + d * 0.8, haze + d * 0.55];
    let ext_m = [haze * 1.1 + d * 1.05, haze * 1.1 + d * 1.15, haze * 1.1 + d * 1.35];
    Air { sun, h, beta_r, beta_m, ext_m }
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
    let k = 2.911;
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

/// `air_scatter`'s light: radiance per unit sunlight along `ray` from `o`
/// out to the shell.
fn radiance(a: &Air, o: V3, ray: V3, shell: f64) -> V3 {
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
    let mu = dot(ray, a.sun);
    let phase_r = 3.0 / (16.0 * PI) * (1.0 + mu * mu);
    let g = 0.76;
    let phase_m = (1.0 - g * g) / (4.0 * PI * (1.0 + g * g - 2.0 * g * mu).powf(1.5));
    let scatter = add(scale(a.beta_r, phase_r), scale(a.beta_m, phase_m));
    let shade = air_shadow(o, ray, a.sun);
    let ds = (t1 - t0) / STEPS as f64;
    let mut view_depth = 0.0;
    let mut light = [0.0; 3];
    for i in 0..STEPS {
        let lo = t0 + i as f64 * ds;
        let hi = lo + ds;
        let d = air_density(add(o, scale(ray, lo + 0.5 * ds)), a.h) * ds;
        view_depth += 0.5 * d;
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
            let w = air_density(p, a.h) * lit;
            for c in 0..3 {
                light[c] += (-extinct[c] * (view_depth + sun_depth)).exp() * w * scatter[c];
            }
        }
        view_depth += 0.5 * d;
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
    // Just above the sea, so level rays don't graze the sphere.
    let o = [0.0, 1.0 + 1e-6, 0.0];
    let shell = p.shell as f64;
    for i in 0..ROWS {
        let el_s = row_elevation(i);
        let a = air_make(dir(el_s, 0.0), p);
        let row = &mut out[i * STRIDE..(i + 1) * STRIDE];
        // Irradiance on a level surface: ∫ L cos θ dω over the sky, by the
        // midpoint rule in elevation and azimuth (dω = cos(el) del daz).
        let mut e = [0.0; 3];
        let del = std::f64::consts::FRAC_PI_2 / IRR_EL as f64;
        let daz = std::f64::consts::TAU / IRR_AZ as f64;
        for j in 0..IRR_EL {
            let el = (j as f64 + 0.5) * del;
            let w = el.sin() * el.cos() * del * daz;
            for k in 0..IRR_AZ {
                let az = (k as f64 + 0.5) * daz;
                let l = radiance(&a, o, dir(el, az), shell);
                for c in 0..3 {
                    e[c] += l[c] * w;
                }
            }
        }
        row[0] = Vec4::new(e[0] as f32, e[1] as f32, e[2] as f32, 0.0);
        for (ei, &vel) in VIEW_EL_DEG.iter().enumerate() {
            for (ai, &az) in AZ_DEG.iter().enumerate() {
                let l = radiance(&a, o, dir(vel.to_radians(), az.to_radians()), shell);
                row[1 + ei * AZ_DEG.len() + ai] = Vec4::new(l[0] as f32, l[1] as f32, l[2] as f32, 0.0);
            }
        }
    }
    out
}

/// The table's layout as WGSL, prepended to globe.wgsl
/// (effects::register_shaders), so the shader never keeps its own copy:
/// the sizes, and `sky_view_coord`, a view elevation (degrees) as a
/// fractional index into `VIEW_EL_DEG` (a sum of clamped segments).
pub fn wgsl_consts() -> String {
    let segments = VIEW_EL_DEG
        .windows(2)
        .map(|w| format!("clamp((d - {:?}) / {:?}, 0.0, 1.0)", w[0] as f32, (w[1] - w[0]) as f32))
        .collect::<Vec<_>>()
        .join(" + ");
    format!(
        "const SKY_ROWS: f32 = {ROWS}.0;
const SKY_SLOTS: f32 = {}.0;
const SKY_AZ: f32 = {}.0;
const SKY_EL_MIN: f32 = {:?};
fn sky_view_coord(d: f32) -> f32 {{
    return {segments};
}}
",
        1 + VIEW_EL_DEG.len(),
        AZ_DEG.len(),
        EL_MIN_DEG.to_radians() as f32,
    )
}

/// The table (`build`'s layout) as the shader's texture.
pub fn image(table: &[Vec4]) -> Image {
    let (na, nv) = (AZ_DEG.len(), VIEW_EL_DEG.len());
    let mut bytes = Vec::with_capacity(ROWS * (1 + nv) * na * 8);
    for r in 0..ROWS {
        let row = &table[r * STRIDE..(r + 1) * STRIDE];
        for slot in 0..=nv {
            for a in 0..na {
                let v = if slot == 0 { row[0] } else { row[1 + (slot - 1) * na + a] };
                for c in [v.x, v.y, v.z, 0.0] {
                    bytes.extend_from_slice(&crate::render::noisetex::f16_bits(c).to_le_bytes());
                }
            }
        }
    }
    let mut image = Image::new(
        Extent3d { width: na as u32, height: 1 + nv as u32, depth_or_array_layers: ROWS as u32 },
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

    #[test]
    fn noon_sky_is_blue_and_a_fraction_of_the_sun() {
        let t = build(&earth());
        let e = t[row_of(90.0) * STRIDE];
        // Clear-sky diffuse light on Earth is roughly a tenth of the direct
        // beam; the shown air is a stretched copy, so allow a wide range.
        assert!(e.z > e.y && e.y > e.x, "blue sky: {e:?}");
        assert!(e.z > 0.03 && e.z < 0.5, "irradiance {e:?}");
    }

    #[test]
    fn deep_night_is_dark_and_twilight_is_not() {
        let t = build(&earth());
        let night = t[0];
        let dusk = t[row_of(-3.0) * STRIDE];
        let noon = t[row_of(90.0) * STRIDE];
        // The shown air is stretched (scale height ~7× Earth's), so its top
        // stays sunlit a little longer than real twilight.
        assert!(night.z < 1e-2 * noon.z, "night {night:?} noon {noon:?}");
        assert!(dusk.z > night.z * 10.0 && dusk.z < noon.z, "dusk {dusk:?}");
    }

    #[test]
    fn low_sun_horizon_is_warmer_toward_the_sun() {
        let t = build(&earth());
        let r = row_of(2.0) * STRIDE;
        let toward = t[r + 1];
        let away = t[r + 1 + 2];
        assert!(toward.x / toward.z > away.x / away.z, "toward {toward:?} away {away:?}");
    }

    /// The shader's view of the layout carries this
    /// module's numbers.
    #[test]
    fn wgsl_consts_match() {
        let c = wgsl_consts();
        assert!(c.contains(&format!("SKY_ROWS: f32 = {ROWS}.0;")));
        assert!(c.contains(&format!("SKY_SLOTS: f32 = {}.0;", 1 + VIEW_EL_DEG.len())));
        assert_eq!(c.matches("clamp((d").count(), VIEW_EL_DEG.len() - 1);
    }

    #[test]
    fn no_air_no_sky() {
        let mut p = earth();
        p.shell = 0.0;
        assert!(build(&p).iter().all(|v| *v == Vec4::ZERO));
    }
}
