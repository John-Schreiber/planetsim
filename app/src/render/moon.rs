//! The moon (DESIGN 23): CPU-baked lunar albedo and object-space normal
//! cubemaps (multi-scale craters, dark basaltic maria biased toward the near
//! hemisphere, and bright ejecta rays from young craters), lit by a dedicated
//! shader (`assets/shaders/moon.wgsl`) with the shared opposition surge from
//! `brdf.wgsl` and planet-driven earthshine on the dark side.
//!
//! Tidally locked, on an orbit tilted a few degrees from the equator. Distance
//! and month are shortened for viewing (the real Moon sits at 60 Earth radii
//! and takes 27 days).
//!
//! Viewer-only: nothing here touches the simulation.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, ShaderType, TextureDataOrder, TextureDimension, TextureFormat,
    TextureViewDescriptor, TextureViewDimension,
};
use bevy::shader::ShaderRef;
use rayon::prelude::*;
use sim::rng::Rng;

use crate::Sun;
use crate::render::effects::AtmosphereShell;
use crate::render::globe::Globe;

/// Moon radius, planet radii (Moon/Earth = 0.27).
const MOON_RADIUS: f32 = 0.27;
/// Orbit radius, planet radii (shortened from 60 so it passes through view).
const ORBIT_RADIUS: f32 = 10.0;
/// Orbital tilt from the equator (Moon: ~5° from the ecliptic).
const INCLINATION_DEG: f32 = 5.1;
/// One visual month, in visual days (see `DayNight::day_seconds`).
const MONTH_DAYS: f32 = 6.0;

/// Sun intensity matching `effects::update_globe_material` so moon and planet
/// share one lighting scale.
const SUN_INTENSITY: f32 = 3.2;
/// Fixed deterministic seed for lunar geology (same seed as the original moon).
const MOON_SEED: u64 = 0x05ee_d1a2;

/// Cubemap face size, texels (power of two for full mip chain; 4×512 = 2048
/// equatorial texels, uniform texel density everywhere with zero pole pinch).
pub const MOON_FACE: usize = 512;
/// Coarse spatial grid cells per cubemap face side for O(1) crater lookup.
const GRID_N: usize = 16;

/// Subtle silhouette relief scale on the sphere mesh (real Moon relief is
/// ±0.6% of radius; shown: ~±1.4% so major basins read gently at the limb
/// without faceted bumps, while fine crater relief comes from the normal map).
const SILHOUETTE_SCALE: f32 = 0.35;
/// Slope-to-normal gain for the baked object-space normal map (exaggerated
/// gently so craters read crisply across orbital viewing distances).
const NORMAL_STRENGTH: f32 = 1.65;

/// Earthshine gain (real Earthshine at 60 R_E is ~1e-4 of direct sunlight;
/// at shortened orbit 10 R_E with visual dark-adaptation so the crescent's
/// dark limb reads clearly like binoculars/naked eye: 0.24).
const EARTHSHINE_GAIN: f32 = 0.24;
/// Exponential smoothing time constant (seconds) for planet earthshine RGB so
/// sim keyframe updates never cause step flicker on the moon's dark side.
const EARTHSHINE_SMOOTH_S: f32 = 0.5;
/// Fallback planet albedo (linear RGB) before the first sim frame arrives.
const DEFAULT_PLANET_ALBEDO: Vec3 = Vec3::new(0.24, 0.30, 0.40);

/// Fixed asset handles for the lunar shader and baked cubemaps.
pub const MOON_SHADER: Handle<bevy::shader::Shader> = bevy::asset::uuid_handle!("9f4c2b81-7d3e-4a15-8c62-1e9a4d7b3f50");
pub const MOON_ALBEDO_TEX: Handle<Image> = bevy::asset::uuid_handle!("3a8d6e12-5c4b-4f90-a723-8d1e6c9b2a41");
pub const MOON_NORMAL_TEX: Handle<Image> = bevy::asset::uuid_handle!("6b2e9f47-1a83-4c5d-9e14-7f3a5b8c6d22");

/// `moon.wgsl` with `brdf.wgsl` and `shader_defs::moon_struct_wgsl()` prepended
/// (single source of truth for `brdf_opposition` / `brdf_burley` and `struct Moon`).
pub(crate) fn moon_wgsl() -> String {
    format!(
        "{}\n{}\n{}",
        crate::render::effects::BRDF_WGSL,
        crate::render::shader_defs::moon_struct_wgsl(),
        include_str!("../../assets/shaders/moon.wgsl"),
    )
}

// ----------------------------------------------------------------- shader data

/// Uniform block for `moon.wgsl`, matching `shader_defs::moon_struct_wgsl()`
/// field-for-field.
#[derive(Clone, Debug, ShaderType)]
pub struct MoonUniform {
    /// Toward the sun (world space, unit); w = sun intensity.
    pub sun: Vec4,
    /// Camera position (world space); w = ambient floor (starlight / lit-mode).
    pub camera: Vec4,
    /// Moon world centre; w = moon radius.
    pub center: Vec4,
    /// Moon local +X axis in world space; w = eclipse atmospheric redness (0–1.3).
    pub basis_x: Vec4,
    /// Moon local +Y axis in world space; w = unused.
    pub basis_y: Vec4,
    /// Moon local +Z axis in world space; w = unused.
    pub basis_z: Vec4,
    /// Earthshine irradiance (linear RGB); w = sun visibility (1 = full sun, 0 = umbra).
    pub earthshine: Vec4,
    /// Unit direction from moon toward planet; w = angular planet radius (rad).
    pub planet_dir: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct MoonMaterial {
    #[uniform(0)]
    pub data: MoonUniform,
    /// Baked lunar albedo cubemap (Rgba8UnormSrgb; alpha = linear opposition-surge weight).
    #[texture(1, dimension = "cube")]
    #[sampler(2)]
    pub albedo: Handle<Image>,
    /// Baked lunar object-space normal cubemap (Rgba8Unorm; alpha = crater cavity AO).
    #[texture(3, dimension = "cube")]
    #[sampler(4)]
    pub normal: Handle<Image>,
}

impl Material for MoonMaterial {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(MOON_SHADER)
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
}

#[derive(Component)]
pub struct Moon {
    phase: f32,
    material: Handle<MoonMaterial>,
    smoothed_planet_albedo: Vec3,
}

// ------------------------------------------------------------------ cubemap math

/// Direction of cube face `f` at NDC coordinates `u`, `v` in [−1, 1]
/// (+X, −X, +Y, −Y, +Z, −Z), matching WebGPU/wgpu cubemap lookup convention
/// (same convention as `sky.rs`).
#[inline]
fn from_face(f: usize, u: f32, v: f32) -> Vec3 {
    match f {
        0 => Vec3::new(1.0, -v, -u),
        1 => Vec3::new(-1.0, -v, u),
        2 => Vec3::new(u, 1.0, v),
        3 => Vec3::new(u, -1.0, -v),
        4 => Vec3::new(u, -v, 1.0),
        _ => Vec3::new(-u, -v, -1.0),
    }
    .normalize()
}

/// Orthonormal tangent pair `(t1, t2)` perpendicular to unit vector `n`.
fn tangent_basis(n: Vec3) -> (Vec3, Vec3) {
    let ref_axis = if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let t1 = ref_axis.cross(n).normalize();
    let t2 = n.cross(t1);
    (t1, t2)
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Derivative of `smoothstep(edge0, edge1, x)` with respect to `x`.
#[inline]
fn dsmoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if x <= edge0 || x >= edge1 {
        return 0.0;
    }
    let inv = 1.0 / (edge1 - edge0);
    let t = (x - edge0) * inv;
    6.0 * t * (1.0 - t) * inv
}

/// Lambertian sphere phase function Φ(α) = (sin α + (π − α) cos α) / π,
/// where `cos_alpha = dot(planet_to_moon, sun_dir)`.
/// Returns 1.0 at full planet (`cos_alpha = 1`), 1/π at quarter (`0`), and
/// 0.0 at new planet (`−1`).
pub(crate) fn lambert_sphere_phase(cos_alpha: f32) -> f32 {
    let c = cos_alpha.clamp(-1.0, 1.0);
    let alpha = c.acos();
    ((alpha.sin() + (std::f32::consts::PI - alpha) * c) / std::f32::consts::PI).clamp(0.0, 1.0)
}

// ------------------------------------------------------------ lunar geology model

struct Mare {
    center: Vec3,
    radius: f32,
    outer_s2: f32,
    depth: f32,
    tint: Vec3,
    salt: u32,
}

struct Crater {
    center: Vec3,
    radius: f32,
    outer_s: f32,
    outer_s2: f32,
    depth: f32,
    age: f32,
    has_peak: bool,
    /// Bright rim/ejecta contrast for young craters (0 for weathered basins).
    freshness: f32,
}

struct RayCrater {
    center: Vec3,
    t1: Vec3,
    t2: Vec3,
    radius: f32,
    max_reach: f32,
    outer_s2: f32,
    /// Four harmonic `(frequency, phase, amplitude)` tuples creating irregular
    /// lunar ray bundles rather than uniform spokes.
    harmonics: [(f32, f32, f32); 4],
    /// Primary oblique-impact bias direction (azimuth angle, strength).
    bias_angle: f32,
    bias_strength: f32,
    intensity: f32,
    salt: u32,
}

/// Deterministic lunar surface model (maria, multi-scale craters, fresh rayed
/// craters, and a 6×16×16 spatial cube grid for fast texel evaluation).
pub(crate) struct LunarModel {
    maria: Vec<Mare>,
    craters: Vec<Crater>,
    ray_craters: Vec<RayCrater>,
    /// Crater indices overlapping each coarse cube cell `[face * GRID_N^2 + gy * GRID_N + gx]`.
    grid: Vec<Vec<u32>>,
}

impl LunarModel {
    pub(crate) fn generate(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let rand_dir = |r: &mut Rng| -> Vec3 {
            let v = r.unit_vector();
            Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32).normalize()
        };

        // Maria: 9 broad basaltic plains. `Transform::look_at(Vec3::ZERO, ...)`
        // points local -Z toward the planet, so 7 maria are biased toward -Z
        // (the tidally locked near hemisphere) and 2 smaller ones sit on the
        // limbs/far side.
        let mut maria = Vec::with_capacity(9);
        for i in 0..9 {
            let d = rand_dir(&mut rng);
            let center = if i < 7 {
                Vec3::new(d.x * 0.85, d.y * 0.72, d.z * 0.42 - 0.62).normalize()
            } else {
                Vec3::new(d.x, d.y * 0.65, d.z * 0.5 + 0.35).normalize()
            };
            let radius = if i < 7 {
                0.24 + 0.26 * rng.f64() as f32
            } else {
                0.15 + 0.14 * rng.f64() as f32
            };
            // Subtle titanium-blue vs iron-warm basalt tint per mare.
            let ti = rng.f64() as f32;
            let tint = Vec3::new(0.068 + 0.016 * (1.0 - ti), 0.070 + 0.014 * (1.0 - 0.5 * ti), 0.074 + 0.018 * ti);
            let outer_s = radius * 1.48;
            maria.push(Mare {
                center,
                radius,
                outer_s2: outer_s * outer_s,
                depth: 0.012 + 0.008 * rng.f64() as f32,
                tint,
                salt: 40 + i as u32 * 13,
            });
        }

        // Multi-scale craters across 4 size regimes + 7 fresh rayed craters.
        let mut craters = Vec::with_capacity(1620);
        let mut push_crater = |center: Vec3, radius: f32, age: f32, freshness: f32, depth_scale: f32| {
            let outer_s = radius * 1.85;
            // Realistic lunar depth-to-diameter: smaller simple craters are
            // proportionally deeper (~0.20*r), large complex basins shallower (~0.10*r).
            let aspect = (0.19 - 0.35 * radius).clamp(0.085, 0.20);
            craters.push(Crater {
                center,
                radius,
                outer_s,
                outer_s2: outer_s * outer_s,
                depth: aspect * radius * depth_scale,
                age,
                has_peak: radius > 0.062,
                freshness,
            });
        };

        // 1. Old giant highland basins (20).
        for _ in 0..20 {
            let c = rand_dir(&mut rng);
            let r = 0.14 + 0.18 * (rng.f64() as f32).powf(1.6);
            let age = 0.65 + 0.35 * rng.f64() as f32;
            push_crater(c, r, age, 0.0, 0.85);
        }
        // 2. Large complex craters (120).
        for _ in 0..120 {
            let c = rand_dir(&mut rng);
            let r = 0.05 + 0.09 * (rng.f64() as f32).powf(2.0);
            let age = 0.22 + 0.75 * rng.f64() as f32;
            let fresh = (1.0 - age).powf(2.0) * 0.55;
            push_crater(c, r, age, fresh, 1.0);
        }
        // 3. Medium craters (460).
        for _ in 0..460 {
            let c = rand_dir(&mut rng);
            let r = 0.018 + 0.032 * (rng.f64() as f32).powf(2.1);
            let age = 0.08 + 0.88 * rng.f64() as f32;
            let fresh = (1.0 - age).powf(2.2) * 0.65;
            push_crater(c, r, age, fresh, 1.0);
        }
        // 4. Small / micro craters (1000).
        for _ in 0..1000 {
            let c = rand_dir(&mut rng);
            let r = 0.0065 + 0.0115 * (rng.f64() as f32).powf(2.0);
            let age = rng.f64() as f32 * 0.9;
            let fresh = (1.0 - age).powf(2.5) * 0.7;
            push_crater(c, r, age, fresh, 1.05);
        }

        // 5. Fresh young rayed craters (7: 4 on near hemisphere -Z, 3 on
        // limbs/far side so rays are dramatic from every viewing angle).
        let mut ray_craters = Vec::with_capacity(7);
        for i in 0..7 {
            let d = rand_dir(&mut rng);
            let center = if i < 4 {
                Vec3::new(d.x * 0.82, d.y * 0.78, d.z * 0.35 - 0.62).normalize()
            } else {
                Vec3::new(d.x, d.y * 0.75, d.z * 0.5 + 0.45).normalize()
            };
            let radius = 0.030 + 0.044 * rng.f64() as f32;
            let age = 0.02 + 0.06 * rng.f64() as f32;
            push_crater(center, radius, age, 1.0, 1.25);

            let (t1, t2) = tangent_basis(center);
            let reach_mult = 8.5 + 5.0 * rng.f64() as f32;
            let max_reach = (radius * reach_mult).min(0.85);
            let f0 = (5 + (rng.f64() * 4.0) as u32) as f32;
            let f1 = (9 + (rng.f64() * 6.0) as u32) as f32;
            let f2 = (16 + (rng.f64() * 9.0) as u32) as f32;
            let f3 = (27 + (rng.f64() * 12.0) as u32) as f32;
            let tau = std::f32::consts::TAU;
            let harmonics = [
                (f0, rng.f64() as f32 * tau, 0.40),
                (f1, rng.f64() as f32 * tau, 0.30),
                (f2, rng.f64() as f32 * tau, 0.20),
                (f3, rng.f64() as f32 * tau, 0.14),
            ];
            ray_craters.push(RayCrater {
                center,
                t1,
                t2,
                radius,
                max_reach,
                outer_s2: max_reach * max_reach,
                harmonics,
                bias_angle: rng.f64() as f32 * tau,
                bias_strength: 0.25 + 0.30 * rng.f64() as f32,
                intensity: 0.68 + 0.32 * rng.f64() as f32,
                salt: 200 + i as u32 * 19,
            });
        }

        // Spatial cube-grid binning: for each cell on the 6 faces, record all
        // craters whose influence disc overlaps that cell's bounding cap.
        let mut grid = vec![Vec::new(); 6 * GRID_N * GRID_N];
        let step = 2.0 / GRID_N as f32;
        for f in 0..6 {
            for gy in 0..GRID_N {
                for gx in 0..GRID_N {
                    let u0 = -1.0 + gx as f32 * step;
                    let v0 = -1.0 + gy as f32 * step;
                    let uc = u0 + 0.5 * step;
                    let vc = v0 + 0.5 * step;
                    let cell_dir = from_face(f, uc, vc);
                    let corners = [
                        from_face(f, u0, v0),
                        from_face(f, u0 + step, v0),
                        from_face(f, u0, v0 + step),
                        from_face(f, u0 + step, v0 + step),
                    ];
                    let bound = corners
                        .iter()
                        .map(|&c| (c - cell_dir).length())
                        .fold(0.0f32, f32::max)
                        + 2e-3;
                    let cell = &mut grid[(f * GRID_N + gy) * GRID_N + gx];
                    for (idx, cr) in craters.iter().enumerate() {
                        let max_d = cr.outer_s + bound;
                        if (cr.center - cell_dir).length_squared() <= max_d * max_d {
                            cell.push(idx as u32);
                        }
                    }
                }
            }
        }

        LunarModel { maria, craters, ray_craters, grid }
    }

    /// Evaluate mare fill factor `[0, 1]`, basalt tint, basin height, and its
    /// exact tangent gradient at unit direction `p`.
    fn eval_maria(&self, p: Vec3) -> (f32, Vec3, f32, Vec3) {
        let mut best_mare = 0.0f32;
        let mut mare_tint = Vec3::new(0.074, 0.075, 0.080);
        let mut h = 0.0f32;
        let mut grad = Vec3::ZERO;

        for m in &self.maria {
            let diff = p - m.center;
            let s2 = diff.length_squared();
            if s2 >= m.outer_s2 {
                continue;
            }
            let s = s2.sqrt();
            // Irregular scalloped shoreline via low-frequency 3D gradient noise.
            let n = sim_detail::detail::gnoise_periodic([p.x * 5.2, p.y * 5.2, p.z * 5.2], m.salt);
            let eff_r = m.radius * (1.0 + 0.24 * n[0]);
            let d = s / eff_r;
            if d >= 1.15 {
                continue;
            }
            // Smooth basin mask: 1 in interior, tapering cleanly over 0.72..1.12.
            let fill = 1.0 - smoothstep(0.72, 1.12, d);
            if fill > 0.0 {
                // Tangent gradient of chord distance `s` at `p`.
                let grad_s = if s > 1e-6 {
                    let c_tan = m.center - p * m.center.dot(p);
                    -c_tan / s
                } else {
                    Vec3::ZERO
                };
                let gn = Vec3::new(n[1], n[2], n[3]) * 5.2;
                let gn_tan = gn - p * gn.dot(p);
                let grad_d = (grad_s - gn_tan * (d * m.radius * 0.24)) / eff_r;

                let dfill_dd = -dsmoothstep(0.72, 1.12, d);
                h -= m.depth * fill;
                grad -= grad_d * (m.depth * dfill_dd);

                // Subtle wrinkle ridges (dorsa) inside flooded mare plains.
                if fill > 0.25 {
                    let wn = sim_detail::detail::gnoise_periodic([p.x * 22.0, p.y * 22.0, p.z * 22.0], m.salt + 5);
                    let ridge = 1.0 - wn[0].abs();
                    let ridge_h = 0.0012 * fill * ridge * ridge;
                    let sign = if wn[0] >= 0.0 { -1.0 } else { 1.0 };
                    let wgn = Vec3::new(wn[1], wn[2], wn[3]) * 22.0;
                    let wgn_tan = wgn - p * wgn.dot(p);
                    h += ridge_h;
                    grad += wgn_tan * (0.0024 * fill * ridge * sign);
                }

                if fill > best_mare {
                    best_mare = fill;
                    mare_tint = m.tint;
                }
            }
        }
        (best_mare.clamp(0.0, 1.0), mare_tint, h, grad)
    }

    /// Evaluate bright radial ejecta ray strength `[0, 1]` at unit direction `p`.
    fn eval_rays(&self, p: Vec3) -> f32 {
        let mut total = 0.0f32;
        for rc in &self.ray_craters {
            let diff = p - rc.center;
            let s2 = diff.length_squared();
            if s2 >= rc.outer_s2 {
                continue;
            }
            let s = s2.sqrt();
            let d = s / rc.radius;
            if d < 0.78 {
                // Bright inner rim wall just inside crest.
                let inner = smoothstep(0.55, 0.95, d) * 0.35 * rc.intensity;
                total = total.max(inner);
                continue;
            }
            // Proximal continuous bright ejecta halo right around the rim.
            let halo = (-((d - 1.05) / 0.85).powi(2)).exp() * 0.65;

            // Filamentary radial rays modulated by multi-harmonic azimuth +
            // oblique-impact asymmetry + clumping noise along the streak.
            let rel = p - rc.center * p.dot(rc.center);
            let ax = rel.dot(rc.t1);
            let ay = rel.dot(rc.t2);
            let phi = ay.atan2(ax);
            let mut hsum = 0.0f32;
            for &(freq, phase, amp) in &rc.harmonics {
                hsum += amp * (freq * phi + phase).cos();
            }
            let asym = 1.0 + rc.bias_strength * (phi - rc.bias_angle).cos();
            // Sharpen positive peaks into distinct bright filaments with dark gaps.
            let streak = ((0.5 + 0.55 * hsum).clamp(0.0, 1.0)).powf(3.2) * asym;

            // Gentle radial clumping so rays aren't ruler-straight.
            let clump_n = sim_detail::detail::gnoise_periodic([p.x * 18.0, p.y * 18.0, p.z * 18.0], rc.salt)[0];
            let clump = (0.78 + 0.35 * clump_n).clamp(0.25, 1.25);

            // Smooth distance fade over `max_reach`.
            let t = ((s - rc.radius) / (rc.max_reach - rc.radius).max(1e-4)).clamp(0.0, 1.0);
            let falloff = (1.0 - t).powf(1.85) * smoothstep(0.85, 1.12, d);
            let ray = streak * clump * falloff * 1.15;

            let contrib = (halo + ray).min(1.0) * rc.intensity;
            total = (total + contrib * (1.0 - 0.5 * total)).min(1.0);
        }
        total
    }

    /// Evaluate a single crater's height, radial derivative `dh/dd`, cavity
    /// contribution, and fresh rim/ejecta brightening at normalized chord `d = s / r`.
    #[inline]
    fn crater_profile(cr: &Crater, d: f32) -> (f32, f32, f32, f32) {
        let mut h = 0.0f32;
        let mut dh_dd = 0.0f32;
        let mut cavity = 0.0f32;
        let mut rim_bright = 0.0f32;

        // C1-smooth concave bowl (`d < 1.0`): steep inner wall, smooth floor.
        if d < 1.0 {
            let u = 1.0 - d * d;
            let su = u.sqrt();
            h -= cr.depth * u * su;
            dh_dd += 3.0 * cr.depth * d * su;
            cavity = 0.28 * u * su;
        }

        // Raised asymmetric rim + outer ejecta apron (`0.65 < d < 1.85`),
        // C1 continuous across crest `d = 1.02`.
        let crest = 1.02;
        let rim_h = 0.38 * cr.depth;
        let w = if d < crest { 0.14 } else { 0.30 };
        let z = (d - crest) / w;
        if z.abs() < 3.2 {
            let e = (-z * z).exp();
            h += rim_h * e;
            dh_dd += rim_h * (-2.0 * z / w) * e;
            rim_bright = cr.freshness * e * 0.45;
        }

        // Central rebound peak for large complex craters (`r > 0.062`).
        if cr.has_peak && d < 0.55 {
            let pw = 0.17;
            let zp = d / pw;
            let ep = (-zp * zp).exp();
            let ph = 0.36 * cr.depth;
            h += ph * ep;
            dh_dd += ph * (-2.0 * zp / pw) * ep;
        }

        (h, dh_dd, cavity, rim_bright)
    }

    /// Evaluate the full surface at unit sphere direction `p` using the
    /// crater candidate list `candidates`.
    /// Returns `(linear_albedo, surge_weight, object_normal, cavity, macro_height)`.
    fn sample_with(&self, p: Vec3, candidates: &[u32]) -> (Vec3, f32, Vec3, f32, f32) {
        let (mare, mare_tint, mare_h, mare_grad) = self.eval_maria(p);

        // Multi-scale highland & regolith relief (exact analytic gradients).
        let n_broad = sim_detail::detail::gnoise_periodic([p.x * 3.8, p.y * 3.8, p.z * 3.8], 11);
        let n_mid = sim_detail::detail::gnoise_periodic([p.x * 13.5, p.y * 13.5, p.z * 13.5], 23);
        let n_fine = sim_detail::detail::gnoise_periodic([p.x * 42.0, p.y * 42.0, p.z * 42.0], 37);

        let highland_scale = 1.0 - 0.78 * mare;
        let mut h = mare_h
            + (0.011 * n_broad[0] + 0.0042 * n_mid[0]) * highland_scale
            + 0.0014 * n_fine[0] * (1.0 - 0.45 * mare);

        let mut grad = mare_grad;
        let add_noise_grad = |g: &mut Vec3, n: [f32; 4], freq: f32, amp: f32| {
            let v = Vec3::new(n[1], n[2], n[3]) * (freq * amp);
            *g += v - p * v.dot(p);
        };
        add_noise_grad(&mut grad, n_broad, 3.8, 0.011 * highland_scale);
        add_noise_grad(&mut grad, n_mid, 13.5, 0.0042 * highland_scale);
        add_noise_grad(&mut grad, n_fine, 42.0, 0.0014 * (1.0 - 0.45 * mare));

        let mut cavity_drop = 0.0f32;
        let mut rim_bright = 0.0f32;
        let mut floor_dark = 0.0f32;

        for &idx in candidates {
            let cr = &self.craters[idx as usize];
            let diff = p - cr.center;
            let s2 = diff.length_squared();
            if s2 >= cr.outer_s2 {
                continue;
            }
            let s = s2.sqrt();
            let d = s / cr.radius;
            // Lava flood in maria smooths older craters (`age > 0.42`) while
            // younger post-mare impacts stay crisp and sharp.
            let flood = mare * smoothstep(0.32, 0.65, cr.age);
            let keep = 1.0 - 0.84 * flood;
            let (ch, dh_dd, ccav, cr_bright) = Self::crater_profile(cr, d);
            h += ch * keep;
            if s > 1e-6 && dh_dd != 0.0 {
                let c_tan = cr.center - p * cr.center.dot(p);
                let grad_s = -c_tan / s;
                grad += grad_s * (dh_dd * keep / cr.radius);
            }
            cavity_drop += ccav * keep;
            rim_bright = rim_bright.max(cr_bright * (1.0 - 0.65 * flood));
            if d < 0.9 && cr.age > 0.45 {
                floor_dark = floor_dark.max(0.018 * (1.0 - d * d) * (1.0 - 0.7 * mare));
            }
        }

        // Project accumulated gradient onto tangent plane and build unit normal.
        grad -= p * grad.dot(p);
        let normal = (p - grad * NORMAL_STRENGTH).normalize();
        let cavity = (1.0 - cavity_drop).clamp(0.42, 1.0);

        // Albedo: pale dusty anorthositic highlands vs dark basaltic maria,
        // subtle terrain mottling, fresh rims, and bright radial ejecta rays.
        let mottle = 1.0 + 0.14 * n_broad[0] + 0.09 * n_mid[0] + 0.04 * n_fine[0];
        let highland = Vec3::new(0.198, 0.192, 0.183) * mottle;
        let mare_col = mare_tint * (1.0 + 0.10 * n_mid[0] + 0.05 * n_fine[0]);
        let mut albedo = highland.lerp(mare_col, mare);
        albedo -= Vec3::splat(floor_dark);
        albedo += Vec3::new(0.11, 0.108, 0.104) * rim_bright;

        let rays = self.eval_rays(p);
        let ray_color = Vec3::new(0.36, 0.355, 0.342) * (0.94 + 0.08 * n_fine[0]);
        albedo = albedo.lerp(ray_color, (rays * 0.85).clamp(0.0, 0.92));
        albedo = albedo.clamp(Vec3::splat(0.035), Vec3::splat(0.48));

        // Opposition-surge strength: smoother basaltic maria slightly lower,
        // rough highlands higher, freshly pulverized ejecta rays strongest.
        let surge_weight = (0.86 - 0.20 * mare + 0.18 * rays + 0.10 * rim_bright).clamp(0.55, 1.0);

        (albedo, surge_weight, normal, cavity, h)
    }

    /// Evaluate macro height at any unit sphere direction `p` (used for subtle
    /// mesh silhouette displacement).
    pub(crate) fn macro_height(&self, p: Vec3) -> f32 {
        let (mare, _, mut h, _) = self.eval_maria(p);
        let n_broad = sim_detail::detail::gnoise_periodic([p.x * 3.8, p.y * 3.8, p.z * 3.8], 11)[0];
        h += 0.011 * n_broad * (1.0 - 0.78 * mare);
        for cr in &self.craters {
            if cr.radius < 0.035 {
                continue;
            }
            let s2 = (p - cr.center).length_squared();
            if s2 >= cr.outer_s2 {
                continue;
            }
            let d = s2.sqrt() / cr.radius;
            let flood = mare * smoothstep(0.32, 0.65, cr.age);
            let (ch, _, _, _) = Self::crater_profile(cr, d);
            h += ch * (1.0 - 0.84 * flood);
        }
        (h * SILHOUETTE_SCALE).clamp(-0.025, 0.025)
    }
}

// ------------------------------------------------------------ cubemap baking

/// Encode a linear RGB component `[0, 1]` to 8-bit sRGB.
#[inline]
fn linear_to_srgb8(x: f32) -> u8 {
    let s = crate::util::math::linear_to_srgb(x.clamp(0.0, 1.0));
    (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

/// Encode a linear `[0, 1]` scalar to 8-bit unorm.
#[inline]
fn unorm8(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

/// Build a full mipmapped cubemap `Image` (LayerMajor: for each face 0..6,
/// mip levels `size -> 1`), downsampling in linear space.
/// `pack` maps each linear `[f32; 4]` texel to `[u8; 4]`; if `renormalize_xyz`
/// is true, child-mip `xyz` vectors are renormalized after box averaging so
/// distant normal mips stay unit length.
fn build_cubemap_image(
    size: usize,
    faces: Vec<Vec<[f32; 4]>>,
    format: TextureFormat,
    renormalize_xyz: bool,
    pack: impl Fn([f32; 4]) -> [u8; 4] + Sync,
) -> Image {
    debug_assert_eq!(faces.len(), 6);
    debug_assert!(size.is_power_of_two());
    let levels = size.trailing_zeros() + 1;
    let texels_per_face: usize = (0..levels).map(|l| (size >> l) * (size >> l)).sum();

    // Downsample each face in parallel, then concatenate in LayerMajor order.
    let face_bytes: Vec<Vec<u8>> = faces
        .into_par_iter()
        .map(|mut level| {
            let mut n = size;
            let mut out = Vec::with_capacity(texels_per_face * 4);
            loop {
                for &t in &level {
                    out.extend_from_slice(&pack(t));
                }
                if n == 1 {
                    break;
                }
                let h = n / 2;
                let mut next = Vec::with_capacity(h * h);
                for y in 0..h {
                    let y0 = 2 * y;
                    let y1 = y0 + 1;
                    for x in 0..h {
                        let x0 = 2 * x;
                        let x1 = x0 + 1;
                        let s0 = level[y0 * n + x0];
                        let s1 = level[y0 * n + x1];
                        let s2 = level[y1 * n + x0];
                        let s3 = level[y1 * n + x1];
                        let mut avg = [
                            0.25 * (s0[0] + s1[0] + s2[0] + s3[0]),
                            0.25 * (s0[1] + s1[1] + s2[1] + s3[1]),
                            0.25 * (s0[2] + s1[2] + s2[2] + s3[2]),
                            0.25 * (s0[3] + s1[3] + s2[3] + s3[3]),
                        ];
                        if renormalize_xyz {
                            let len = (avg[0] * avg[0] + avg[1] * avg[1] + avg[2] * avg[2]).sqrt();
                            if len > 1e-6 {
                                avg[0] /= len;
                                avg[1] /= len;
                                avg[2] /= len;
                            }
                        }
                        next.push(avg);
                    }
                }
                level = next;
                n = h;
            }
            out
        })
        .collect();

    let mut data = Vec::with_capacity(6 * texels_per_face * 4);
    for fb in face_bytes {
        data.extend_from_slice(&fb);
    }

    let mut img = Image::new_uninit(
        Extent3d { width: size as u32, height: size as u32, depth_or_array_layers: 6 },
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.data = Some(data);
    img.data_order = TextureDataOrder::LayerMajor;
    img.texture_descriptor.mip_level_count = levels;
    img.texture_view_descriptor =
        Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::Cube), ..default() });
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        address_mode_w: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    img
}

/// Bake the lunar albedo and object-space normal cubemaps at `face_size`×`face_size`
/// per face from `model` (deterministic, parallelized with `rayon`).
pub(crate) fn bake_lunar_textures(model: &LunarModel, face_size: usize) -> (Image, Image) {
    let inv = 2.0 / face_size as f32;
    let total_rows = 6 * face_size;

    // Bake all rows across all 6 faces in parallel for clean load balancing.
    let rows: Vec<_> = (0..total_rows)
        .into_par_iter()
        .map(|row_idx| {
            let f = row_idx / face_size;
            let y = row_idx % face_size;
            let v = (y as f32 + 0.5) * inv - 1.0;
            let gy = ((y * GRID_N) / face_size).min(GRID_N - 1);
            let mut alb_row = Vec::with_capacity(face_size);
            let mut nrm_row = Vec::with_capacity(face_size);
            for x in 0..face_size {
                let u = (x as f32 + 0.5) * inv - 1.0;
                let gx = ((x * GRID_N) / face_size).min(GRID_N - 1);
                let p = from_face(f, u, v);
                let candidates = &model.grid[(f * GRID_N + gy) * GRID_N + gx];
                let (albedo, surge, normal, cavity, _) = model.sample_with(p, candidates);
                alb_row.push([albedo.x, albedo.y, albedo.z, surge]);
                nrm_row.push([normal.x, normal.y, normal.z, cavity]);
            }
            (alb_row, nrm_row)
        })
        .collect();

    let mut alb_faces: Vec<Vec<[f32; 4]>> = (0..6).map(|_| Vec::with_capacity(face_size * face_size)).collect();
    let mut nrm_faces: Vec<Vec<[f32; 4]>> = (0..6).map(|_| Vec::with_capacity(face_size * face_size)).collect();
    for (row_idx, (ar, nr)) in rows.into_iter().enumerate() {
        let f = row_idx / face_size;
        alb_faces[f].extend_from_slice(&ar);
        nrm_faces[f].extend_from_slice(&nr);
    }

    let albedo_img = build_cubemap_image(face_size, alb_faces, TextureFormat::Rgba8UnormSrgb, false, |t| {
        [linear_to_srgb8(t[0]), linear_to_srgb8(t[1]), linear_to_srgb8(t[2]), unorm8(t[3])]
    });
    let normal_img = build_cubemap_image(face_size, nrm_faces, TextureFormat::Rgba8Unorm, true, |t| {
        [unorm8(t[0] * 0.5 + 0.5), unorm8(t[1] * 0.5 + 0.5), unorm8(t[2] * 0.5 + 0.5), unorm8(t[3])]
    });

    (albedo_img, normal_img)
}

// ------------------------------------------------------------ spawn & update

pub fn spawn_moon(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<MoonMaterial>>,
) {
    let model = LunarModel::generate(MOON_SEED);
    let (albedo_img, normal_img) = bake_lunar_textures(&model, MOON_FACE);
    let _ = images.insert(&MOON_ALBEDO_TEX, albedo_img);
    let _ = images.insert(&MOON_NORMAL_TEX, normal_img);

    // Smooth ico-5 sphere (10,242 verts) with gentle physical silhouette
    // displacement matching the baked macro heightfield.
    let mut mesh = Sphere::new(1.0).mesh().ico(5).expect("moon icosphere");
    if let Some(bevy::mesh::VertexAttributeValues::Float32x3(positions)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) {
        let displaced: Vec<[f32; 3]> = positions
            .iter()
            .map(|&pos| {
                let p = Vec3::from(pos).normalize();
                let h = model.macro_height(p);
                (p * (1.0 + h)).to_array()
            })
            .collect();
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, displaced);
        mesh.compute_smooth_normals();
    }

    let mat = materials.add(MoonMaterial {
        data: MoonUniform {
            sun: Vec4::new(1.0, 0.0, 0.0, SUN_INTENSITY),
            camera: Vec4::new(0.0, 0.0, 4.0, 0.008),
            center: Vec4::new(ORBIT_RADIUS, 0.0, 0.0, MOON_RADIUS),
            basis_x: Vec4::new(1.0, 0.0, 0.0, 0.65),
            basis_y: Vec4::new(0.0, 1.0, 0.0, 0.0),
            basis_z: Vec4::new(0.0, 0.0, 1.0, 0.0),
            earthshine: Vec4::new(0.0, 0.0, 0.0, 1.0),
            planet_dir: Vec4::new(-1.0, 0.0, 0.0, 1.0 / ORBIT_RADIUS),
        },
        albedo: MOON_ALBEDO_TEX,
        normal: MOON_NORMAL_TEX,
    });

    commands.spawn((
        Moon { phase: 0.8, material: mat.clone(), smoothed_planet_albedo: DEFAULT_PLANET_ALBEDO },
        crate::input::mapview::HideOnMap,
        Mesh3d(meshes.add(mesh)),
        MeshMaterial3d(mat),
        Transform::from_scale(Vec3::splat(MOON_RADIUS)),
        bevy::light::NotShadowCaster,
    ));
}

/// Sample the planet's sunlit sub-moon hemisphere albedo (linear RGB) from the
/// a spread of leaves in `Globe::terrain_colors`,
/// plus a Rayleigh sky/dust reflectance contribution from `AtmosphereShell`.
fn planet_day_albedo(
    globe: Option<&Globe>,
    atmo: Option<&AtmosphereShell>,
    planet_to_moon: Vec3,
    sun_dir: Vec3,
) -> Vec3 {
    let mut surface = DEFAULT_PLANET_ALBEDO;
    if let Some(g) = globe {
        // About 642 leaves, every n-th in Morton order (spread over all six
        // faces), give a fast hemispherical quadrature; leaf areas differ
        // by up to ~2×, which an albedo estimate doesn't mind.
        let mut sum = Vec3::ZERO;
        let mut wsum = 0.0f32;
        let stride = (g.topology.len() / 642).max(1);
        for (&pos, &c) in g.topology.pos.iter().zip(g.terrain_colors.iter()).step_by(stride) {
            let dir = crate::to_bevy(pos);
            let vis = dir.dot(planet_to_moon).max(0.0);
            let lit = dir.dot(sun_dir).max(0.0);
            let w = vis * lit;
            if w > 0.0 {
                sum += Vec3::new(c[0], c[1], c[2]) * w;
                wsum += w;
            }
        }
        if wsum > 1e-4 {
            surface = sum / wsum;
        }
    }

    // Atmosphere adds blue-white Rayleigh back-scatter (the classic cool tint
    // of Earthshine), shifting warmer if the planet's air is dusty.
    let (pressure, dust) = atmo.map_or((1.0, 0.0), |a| (a.pressure_bar.max(0.0), a.dust_g_m2.max(0.0)));
    let air = pressure.sqrt().min(2.5) * 0.42;
    let dust_t = (dust * 0.4).min(1.0);
    let rayleigh = Vec3::new(0.11, 0.18, 0.30).lerp(Vec3::new(0.26, 0.19, 0.12), dust_t);
    (surface + rayleigh * air).clamp(Vec3::splat(0.04), Vec3::splat(0.95))
}

#[allow(clippy::too_many_arguments)]
pub fn update_moon(
    mut moon: Query<(&mut Moon, &mut Transform)>,
    time: Res<Time>,
    day: Res<crate::input::camera::DayNight>,
    orbit: Res<crate::input::camera::Orbit>,
    floating_origin: Res<crate::input::camera::FloatingOrigin>,
    camera: Query<&Transform, (With<Camera3d>, Without<Moon>)>,
    sun: Query<&Transform, (With<Sun>, Without<Moon>)>,
    globe: Option<Res<Globe>>,
    atmo: Option<Res<AtmosphereShell>>,
    mut materials: ResMut<Assets<MoonMaterial>>,
) {
    let Ok((mut m, mut t)) = moon.single_mut() else { return };
    let dt = time.delta_secs();
    let month_s = MONTH_DAYS * day.day_seconds.max(1e-3);
    m.phase = (m.phase + std::f32::consts::TAU * dt / month_s).rem_euclid(std::f32::consts::TAU);

    // Orbit in the planet's equatorial plane (Bevy Y is the spin axis),
    // tilted by the inclination.
    let tilt = Quat::from_rotation_x(INCLINATION_DEG.to_radians());
    let pos = tilt * Vec3::new(m.phase.cos(), 0.0, -m.phase.sin()) * ORBIT_RADIUS;
    let shift = floating_origin.origin.as_vec3();
    t.translation = pos - shift;
    // Tidally locked: local -Z always faces the planet centre (`-shift`).
    t.look_at(-shift, tilt * Vec3::Y);

    let sun_dir = sun
        .single()
        .map_or(Vec3::X, |s| s.translation.normalize_or_zero());
    let cam_pos = camera.single().map_or(Vec3::new(0.0, 0.0, 4.0), |c| c.translation);

    let planet_to_moon = pos.normalize_or_zero();
    let to_planet = -planet_to_moon;

    // Smoothly track planet day-side albedo so sim frame steps never flicker.
    let target_albedo = planet_day_albedo(globe.as_deref(), atmo.as_deref(), planet_to_moon, sun_dir);
    let alpha = if dt > 0.0 { 1.0 - (-dt / EARTHSHINE_SMOOTH_S).exp() } else { 1.0 };
    m.smoothed_planet_albedo = m.smoothed_planet_albedo.lerp(target_albedo, alpha.clamp(0.0, 1.0));

    let planet_phase = lambert_sphere_phase(planet_to_moon.dot(sun_dir));
    let earthshine_rgb = if day.on {
        m.smoothed_planet_albedo * planet_phase * EARTHSHINE_GAIN * SUN_INTENSITY
    } else {
        Vec3::ZERO
    };

    // Planet shadow (lunar eclipse) when moon passes behind planet in day/night mode.
    let sun_vis = if day.on {
        let behind = (-pos).dot(sun_dir);
        if behind > 0.0 {
            let perp = (pos + sun_dir * behind).length();
            smoothstep(0.86, 1.14, perp)
        } else {
            1.0
        }
    } else {
        1.0
    };
    let eclipse_atmo = atmo.as_deref().map_or(0.65, |a| a.pressure_bar.max(0.0).sqrt().min(2.0) * 0.65);

    let ambient = if day.on { 0.008 } else { crate::input::camera::lit_ambient(&orbit) };
    let bx = t.rotation * Vec3::X;
    let by = t.rotation * Vec3::Y;
    let bz = t.rotation * Vec3::Z;

    if let Some(mut mat) = materials.get_mut(&m.material) {
        mat.data = MoonUniform {
            sun: sun_dir.extend(SUN_INTENSITY),
            camera: cam_pos.extend(ambient),
            center: t.translation.extend(MOON_RADIUS),
            basis_x: bx.extend(eclipse_atmo),
            basis_y: by.extend(0.0),
            basis_z: bz.extend(0.0),
            earthshine: earthshine_rgb.extend(sun_vis),
            planet_dir: to_planet.extend((1.0 / ORBIT_RADIUS).asin()),
        };
    }
}

// ---------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    /// Decode an sRGB8 byte back to linear `[0, 1]`.
    fn srgb8_to_linear(b: u8) -> f32 {
        let c = b as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    }

    #[test]
    fn lunar_bake_is_deterministic_valid_and_fast() {
        let t0 = Instant::now();
        let model = LunarModel::generate(MOON_SEED);
        let (alb, nrm) = bake_lunar_textures(&model, MOON_FACE);
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        eprintln!("moon cubemap bake ({MOON_FACE}x{MOON_FACE}x6 + mips): {elapsed_ms:.1} ms");

        // Dimensions, mip counts, data order, and exact byte lengths.
        let expected_mips = MOON_FACE.trailing_zeros() + 1;
        let texels_per_face: usize = (0..expected_mips).map(|l| (MOON_FACE >> l) * (MOON_FACE >> l)).sum();
        let expected_bytes = 6 * texels_per_face * 4;
        for (name, img) in [("albedo", &alb), ("normal", &nrm)] {
            assert_eq!(img.texture_descriptor.size.width, MOON_FACE as u32, "{name} width");
            assert_eq!(img.texture_descriptor.size.height, MOON_FACE as u32, "{name} height");
            assert_eq!(img.texture_descriptor.size.depth_or_array_layers, 6, "{name} layers");
            assert_eq!(img.texture_descriptor.mip_level_count, expected_mips, "{name} mip count");
            assert_eq!(img.data_order, TextureDataOrder::LayerMajor, "{name} data order");
            assert_eq!(img.data.as_ref().expect("baked data").len(), expected_bytes, "{name} byte len");
        }

        // Bit-identical determinism across a second bake (tested at 128 for speed).
        let model2 = LunarModel::generate(MOON_SEED);
        let (alb_a, nrm_a) = bake_lunar_textures(&model, 128);
        let (alb_b, nrm_b) = bake_lunar_textures(&model2, 128);
        assert_eq!(alb_a.data, alb_b.data, "albedo bake must be deterministic");
        assert_eq!(nrm_a.data, nrm_b.data, "normal bake must be deterministic");

        // Normals at mip 0 and mip 3 are unit-length and outward-facing.
        let nrm_data = nrm.data.as_ref().unwrap();
        let mip0_bytes = MOON_FACE * MOON_FACE * 4;
        let face_stride = texels_per_face * 4;
        for f in 0..6 {
            let base = f * face_stride;
            for y in (0..MOON_FACE).step_by(8) {
                for x in (0..MOON_FACE).step_by(8) {
                    let off = base + (y * MOON_FACE + x) * 4;
                    let nx = nrm_data[off] as f32 / 255.0 * 2.0 - 1.0;
                    let ny = nrm_data[off + 1] as f32 / 255.0 * 2.0 - 1.0;
                    let nz = nrm_data[off + 2] as f32 / 255.0 * 2.0 - 1.0;
                    let n = Vec3::new(nx, ny, nz);
                    let len = n.length();
                    assert!(len.is_finite() && (len - 1.0).abs() < 0.03, "face {f} ({x},{y}) normal len {len}");
                    let u = (x as f32 + 0.5) * (2.0 / MOON_FACE as f32) - 1.0;
                    let v = (y as f32 + 0.5) * (2.0 / MOON_FACE as f32) - 1.0;
                    let p = from_face(f, u, v);
                    assert!(n.dot(p) > 0.3, "face {f} ({x},{y}) normal not outward: dot={}", n.dot(p));
                }
            }
            // Also check downsampled mip 3 stays normalized.
            let m3_off = base + mip0_bytes + (MOON_FACE / 2) * (MOON_FACE / 2) * 4 + (MOON_FACE / 4) * (MOON_FACE / 4) * 4;
            let m3_size = MOON_FACE / 8;
            for i in (0..m3_size * m3_size).step_by(7) {
                let off = m3_off + i * 4;
                let n = Vec3::new(
                    nrm_data[off] as f32 / 255.0 * 2.0 - 1.0,
                    nrm_data[off + 1] as f32 / 255.0 * 2.0 - 1.0,
                    nrm_data[off + 2] as f32 / 255.0 * 2.0 - 1.0,
                );
                assert!((n.length() - 1.0).abs() < 0.04, "mip3 normal len {}", n.length());
            }
        }

        // Albedo contrast: highlands brighter than maria, and fresh rays brighter than surroundings.
        let alb_data = alb.data.as_ref().unwrap();
        let (mut hi_sum, mut hi_n) = (0.0f64, 0usize);
        let (mut ma_sum, mut ma_n) = (0.0f64, 0usize);
        let (mut ray_sum, mut ray_n) = (0.0f64, 0usize);
        let (mut nonray_sum, mut nonray_n) = (0.0f64, 0usize);

        for f in 0..6 {
            let base = f * face_stride;
            for y in (0..MOON_FACE).step_by(4) {
                for x in (0..MOON_FACE).step_by(4) {
                    let u = (x as f32 + 0.5) * (2.0 / MOON_FACE as f32) - 1.0;
                    let v = (y as f32 + 0.5) * (2.0 / MOON_FACE as f32) - 1.0;
                    let p = from_face(f, u, v);
                    let off = base + (y * MOON_FACE + x) * 4;
                    let r = srgb8_to_linear(alb_data[off]);
                    let g = srgb8_to_linear(alb_data[off + 1]);
                    let b = srgb8_to_linear(alb_data[off + 2]);
                    let lum = (0.2126 * r + 0.7152 * g + 0.0722 * b) as f64;
                    assert!(lum.is_finite() && lum > 0.02 && lum < 0.6, "unexpected albedo lum {lum}");

                    let (mare, _, _, _) = model.eval_maria(p);
                    let ray = model.eval_rays(p);
                    if ray > 0.35 {
                        ray_sum += lum;
                        ray_n += 1;
                    } else if ray < 0.02 {
                        nonray_sum += lum;
                        nonray_n += 1;
                        if mare > 0.7 {
                            ma_sum += lum;
                            ma_n += 1;
                        } else if mare < 0.05 {
                            hi_sum += lum;
                            hi_n += 1;
                        }
                    }
                }
            }
        }
        assert!(hi_n > 500 && ma_n > 200 && ray_n > 50 && nonray_n > 500, "sample counts: {hi_n}/{ma_n}/{ray_n}/{nonray_n}");
        let hi_mean = hi_sum / hi_n as f64;
        let ma_mean = ma_sum / ma_n as f64;
        let ray_mean = ray_sum / ray_n as f64;
        let nonray_mean = nonray_sum / nonray_n as f64;
        assert!(
            hi_mean > ma_mean * 1.8,
            "highlands ({hi_mean:.4}) should be markedly brighter than maria ({ma_mean:.4})"
        );
        assert!(
            ray_mean > nonray_mean * 1.25,
            "ejecta rays ({ray_mean:.4}) should be markedly brighter than non-ray terrain ({nonray_mean:.4})"
        );

        // Cubemap face-edge seam continuity: face 0 (+X, left edge u=-1 -> +Z)
        // meets face 4 (+Z, right edge u=+1 -> +X) smoothly in both albedo and normal.
        let mut edge_alb_diff = 0.0f32;
        let mut edge_nrm_dot = 0.0f32;
        for y in 0..MOON_FACE {
            let off_a = (y * MOON_FACE) * 4; // face 0, x = 0 (u -> -1, +Z edge)
            let off_b = 4 * face_stride + (y * MOON_FACE + (MOON_FACE - 1)) * 4; // face 4, x = N-1 (u -> +1, +X edge)
            edge_alb_diff += (srgb8_to_linear(alb_data[off_a]) - srgb8_to_linear(alb_data[off_b])).abs();
            let na = Vec3::new(
                nrm_data[off_a] as f32 / 255.0 * 2.0 - 1.0,
                nrm_data[off_a + 1] as f32 / 255.0 * 2.0 - 1.0,
                nrm_data[off_a + 2] as f32 / 255.0 * 2.0 - 1.0,
            )
            .normalize();
            let nb = Vec3::new(
                nrm_data[off_b] as f32 / 255.0 * 2.0 - 1.0,
                nrm_data[off_b + 1] as f32 / 255.0 * 2.0 - 1.0,
                nrm_data[off_b + 2] as f32 / 255.0 * 2.0 - 1.0,
            )
            .normalize();
            edge_nrm_dot += na.dot(nb);
        }
        let mean_alb_diff = edge_alb_diff / MOON_FACE as f32;
        let mean_nrm_dot = edge_nrm_dot / MOON_FACE as f32;
        assert!(mean_alb_diff < 0.015, "cubemap edge albedo discontinuity: {mean_alb_diff}");
        assert!(mean_nrm_dot > 0.99, "cubemap edge normal discontinuity: dot={mean_nrm_dot}");
    }

    #[test]
    fn earthshine_phase_function_is_physical() {
        let full = lambert_sphere_phase(1.0);
        let half = lambert_sphere_phase(0.0);
        let new = lambert_sphere_phase(-1.0);
        assert!((full - 1.0).abs() < 1e-5, "full={full}");
        assert!((half - std::f32::consts::FRAC_1_PI).abs() < 1e-5, "half={half}");
        assert!(new.abs() < 1e-5, "new={new}");
        // Monotonic with cos(alpha).
        let mut prev = new;
        for i in 1..=20 {
            let c = -1.0 + 0.1 * i as f32;
            let val = lambert_sphere_phase(c);
            assert!(val >= prev - 1e-6, "non-monotonic at {c}: {prev} -> {val}");
            prev = val;
        }
    }
}
