//! The aurora, phase 1 (docs/deprecated/aurora.md): curtains of light round
//! the magnetic poles, drawn in the sky shader (`aurora.wgsl`, called from
//! `atmosphere.wgsl`) at their true height, 85 to 340 km over the ground.
//!
//! This file is the CPU side and the one source of truth for the aurora's
//! numbers: the settings (`app/assets/aurora.toml`), the colour mix from the
//! air, the storm level and the substorm schedule (functions of app time),
//! the fold and brightness waves (generated into the shader as well, so
//! the shader's copy cannot differ), and the small baked texture of fine
//! rays. Motion is smooth by construction: everything is a function of app
//! time, nothing is faster than a few seconds, and the waves' wavenumbers are
//! whole numbers, so their sum over the oval is constant: no global pulse.
//!
//! Viewer only: the field and the star are settings, not sim state.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use serde::Deserialize;

/// The fine-ray texture, bound at 13 (sampler 14) on the atmosphere material.
pub const AURORA_RAYS: Handle<Image> = bevy::asset::uuid_handle!("4b8d2e71-9c3a-4f06-a5d1-6e0b7c9f2a34");

/// Bottom and top of the layer where the curtains glow, km above the ground
/// (Earth: 100–150 km for green, up to 300 km for red; a little more room
/// for the lower hem and the red tops).
pub const LAYER_LO_KM: f32 = 85.0;
pub const LAYER_HI_KM: f32 = 340.0;
/// Most samples along the ray inside the layer a setting may ask for.
pub const SAMPLES_MAX: u32 = 24;
/// Thickness the summed light is measured against, km.
pub const ANCHOR_KM: f32 = 100.0;
/// Overall gain on the summed light (the look; tuned by eye).
pub const GAIN: f32 = 1.0;
/// The oval's colatitude (rad) at midnight and at noon: 67° and 77° magnetic
/// latitude. It is `MID + SWING·cos(local time angle)`.
pub const OVAL_MIDNIGHT: f32 = 0.401;
pub const OVAL_NOON: f32 = 0.227;
/// How far a full storm pushes the oval toward the equator, rad (17°: to
/// about 50° magnetic latitude).
pub const STORM_SHIFT: f32 = 0.30;
/// Half-width of a curtain (a thin sheet, about 8 km thick) at rest and its
/// widening in a storm, rad of colatitude.
pub const SHEET_WIDTH: f32 = 0.0013;
pub const SHEET_WIDTH_STORM: f32 = 0.0012;
/// The second sheet lies this far poleward of the first, rad (~110 km).
pub const SHEET_GAP: f32 = 0.025;
/// Brightness of a sheet's light (the look; tuned by eye).
pub const SHEET_GAIN: f32 = 2.2;
/// The longest stretch of ray along a sheet that counts, planet radii
/// (about 760 km on Earth): a ray along a sheet sees a bright streak, not
/// an endless one.
pub const STREAK_MAX: f32 = 0.12;
/// The broad faint glow round the oval: half-width at rest and in a storm
/// (rad) and its share of the light.
pub const HALO_WIDTH: f32 = 0.04;
pub const HALO_WIDTH_STORM: f32 = 0.03;
pub const HALO_GAIN: f32 = 0.04;
/// Emission colours, linear RGB: atomic oxygen's 557.7 nm green and 630 nm
/// red, N₂⁺'s blue-violet, N₂'s pink, and the grey-violet haze of other air.
pub const GREEN: [f32; 3] = [0.10, 1.00, 0.22];
pub const RED: [f32; 3] = [1.00, 0.045, 0.02];
pub const VIOLET: [f32; 3] = [0.30, 0.12, 1.00];
pub const PINK: [f32; 3] = [1.00, 0.12, 0.55];
pub const HAZE: [f32; 3] = [0.30, 0.22, 0.55];
/// Entries of the per-frame table round the oval (local-time angle −π … π),
/// and of the broad glow's colour by height.
pub const TABLE_BINS: usize = 128;
pub const LUT_BINS: usize = 16;
pub const LUT_LO_KM: f32 = 60.0;
pub const LUT_STEP_KM: f32 = 20.0;
/// Length along the curtain of one tile of the ray texture, km.
pub const RAY_TILE_KM: f32 = 240.0;
/// Texels on a side of the ray texture.
pub const RAY_TEXELS: u32 = 256;

// --------------------------------------------------------------- settings

/// `app/assets/aurora.toml`.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AuroraConfig {
    format: u32,
    pub(crate) enabled: bool,
    pub(crate) field: f32,
    pub(crate) activity: f32,
    pub(crate) tilt_deg: f32,
    pub(crate) tilt_lon_deg: f32,
    pub(crate) storm_level: f32,
    pub(crate) brightness: f32,
    pub(crate) samples: u32,
}

impl AuroraConfig {
    fn check(&self) -> Result<(), String> {
        let ok = self.format == 1
            && self.field >= 0.0
            && self.activity >= 0.0
            && (0.0..=90.0).contains(&self.tilt_deg)
            && self.storm_level <= 1.0
            && self.brightness >= 0.0
            && (4..=SAMPLES_MAX).contains(&self.samples);
        if ok { Ok(()) } else { Err("format 1, field >= 0, activity >= 0, 0 <= tilt_deg <= 90, storm_level <= 1, brightness >= 0, 4 <= samples <= 24".into()) }
    }
}

/// The settings, read once.
pub(crate) fn config() -> &'static AuroraConfig {
    static CONFIG: std::sync::OnceLock<AuroraConfig> = std::sync::OnceLock::new();
    CONFIG.get_or_init(|| {
        let file = sim_core::data_file!("assets", "aurora.toml");
        let cfg: AuroraConfig = sim_core::data::load_core_table(&file).unwrap_or_else(|e| panic!("aurora.toml: {e}"));
        cfg.check().unwrap_or_else(|e| panic!("aurora.toml: {e}"));
        cfg
    })
}

/// Run-time overrides for tuning and the demo (`PLANETSIM_DEMO=aurora`).
#[derive(Resource, Default, Clone, Debug)]
pub(crate) struct AuroraDebug {
    /// Hold the storm level.
    pub(crate) storm: Option<f32>,
    /// Replace the air: (O2 bar, N2 bar, pressure bar).
    pub(crate) air: Option<(f32, f32, f32)>,
    /// Hold the clock at this app time (s), for repeatable pictures.
    pub(crate) time: Option<f32>,
    /// Hold a substorm at this age (s), for pictures.
    pub(crate) substorm_age: Option<f32>,
    pub(crate) off: bool,
}

// -------------------------------------------------------------- the air

/// How much of each colour the air gives (0 … 1, density included).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AirMix {
    /// Green curtains with red tops (atomic oxygen, from O₂).
    pub oxygen: f32,
    /// Blue-violet (N₂⁺) and its pink hem.
    pub nitrogen: f32,
    /// A faint grey-violet haze from other air (CO₂ worlds: mostly UV).
    pub other: f32,
}

/// The colour mix of an air from its partial pressures, bar (the sim's
/// `o2_bar`, `n2_bar` and the surface pressure): oxygen glows green and red
/// from its share, nitrogen blue-violet from its share, the rest only a faint
/// haze, and none below a thin-air threshold. `density` is how much air there
/// is to glow at all.
pub fn air_mix(o2_bar: f32, n2_bar: f32, pressure_bar: f32) -> AirMix {
    let p = pressure_bar.max(0.0);
    if p <= 1e-6 {
        return AirMix { oxygen: 0.0, nitrogen: 0.0, other: 0.0 };
    }
    let density = 1.0 - (-p / 0.01).exp();
    let o2 = (o2_bar.max(0.0) / p).clamp(0.0, 1.0);
    let n2 = (n2_bar.max(0.0) / p).clamp(0.0, 1.0);
    let other = (1.0 - o2 - n2).clamp(0.0, 1.0);
    AirMix {
        oxygen: density * (1.0 - (-o2 / 0.08).exp()),
        nitrogen: density * (1.0 - (-n2 / 0.3).exp()),
        other: density * other * 0.06,
    }
}

/// How far denser air lifts the glowing layer (and thinner air lowers it),
/// km: one scale height of the upper air (~45 km) per e-fold of pressure.
pub fn height_shift_km(pressure_bar: f32) -> f32 {
    (45.0 * pressure_bar.max(1e-3).ln()).clamp(-35.0, 45.0)
}

/// The layer's bottom and top as radii of the planet, the top held inside
/// the sky shell.
pub fn layer_radii(radius_km: f32, shell: f32) -> (f32, f32) {
    let r = radius_km.max(1.0);
    ((1.0 + LAYER_LO_KM / r).min(shell - 1e-3), (1.0 + LAYER_HI_KM / r).min(shell))
}

// ------------------------------------------------------------ the waves

/// One travelling wave round the oval: `amp · sin(k·ψ − 2π·t/period + phase)`
/// with `k` a whole number, so a full turn holds a whole number of waves
/// and their sum over the oval is zero at every moment.
#[derive(Clone, Copy, Debug)]
pub struct Wave {
    pub k: f32,
    pub period_s: f32,
    pub phase: f32,
    pub amp: f32,
}

/// Folds: how far the curtain's line is pushed along the meridian, rad.
/// Periods are minutes, so the folds drift rather than ripple.
pub const FOLDS: [Wave; 4] = [
    Wave { k: 3.0, period_s: 310.0, phase: 0.4, amp: 0.0190 },
    Wave { k: 5.0, period_s: 190.0, phase: 2.1, amp: 0.0120 },
    Wave { k: 8.0, period_s: 140.0, phase: 4.0, amp: 0.0070 },
    Wave { k: 13.0, period_s: 95.0, phase: 1.3, amp: 0.0040 },
];

/// Slow uneven brightness along the oval: a factor around 1.
pub const GLOWS: [Wave; 4] = [
    Wave { k: 2.0, period_s: 70.0, phase: 1.0, amp: 0.30 },
    Wave { k: 4.0, period_s: 150.0, phase: 3.3, amp: 0.22 },
    Wave { k: 7.0, period_s: 55.0, phase: 5.1, amp: 0.16 },
    Wave { k: 11.0, period_s: 110.0, phase: 0.2, amp: 0.12 },
];

fn wave_sum(waves: &[Wave], psi: f64, t: f64) -> f64 {
    waves
        .iter()
        .map(|w| w.amp as f64 * (w.k as f64 * psi - std::f64::consts::TAU * t / w.period_s as f64 + w.phase as f64).sin())
        .sum()
}

/// The curtain line's push along the meridian at local-time angle `psi`
/// (0 at midnight), rad.
pub fn fold(psi: f64, t: f64) -> f64 {
    wave_sum(&FOLDS, psi, t)
}

/// The brightness factor along the oval.
pub fn glow(psi: f64, t: f64) -> f64 {
    1.0 + wave_sum(&GLOWS, psi, t)
}

/// The sizes of the uniform's arrays, which `atmosphere.wgsl`'s struct needs
/// whether or not the aurora's code is built in.
pub fn table_consts() -> String {
    format!("const AURORA_TABLE_N: u32 = {TABLE_BINS}u;\nconst AURORA_LUT_N: u32 = {LUT_BINS}u;\n")
}

/// The aurora's constants for `aurora.wgsl`, from the definitions above (the
/// shader holds no copy). The waves are not among them: they are worked out
/// here, once a frame, into the table the shader reads (`line_table`).
pub fn wgsl_consts() -> String {
    format!(
        "const AURORA_LO_KM: f32 = {:?};
const AURORA_HI_KM: f32 = {:?};
const AURORA_ANCHOR_KM: f32 = {:?};
const AURORA_GAIN: f32 = {:?};
const AURORA_OVAL_MID: f32 = {:?};
const AURORA_OVAL_SWING: f32 = {:?};
const AURORA_STORM_SHIFT: f32 = {:?};
const AURORA_SHEET_WIDTH: f32 = {:?};
const AURORA_SHEET_WIDTH_STORM: f32 = {:?};
const AURORA_SHEET_GAP: f32 = {:?};
const AURORA_SHEET_GAIN: f32 = {:?};
const AURORA_STREAK_MAX: f32 = {:?};
const AURORA_HALO_WIDTH: f32 = {:?};
const AURORA_HALO_WIDTH_STORM: f32 = {:?};
const AURORA_HALO_GAIN: f32 = {:?};
const AURORA_RAY_TILE_KM: f32 = {:?};
const AURORA_RAY_TEXELS: i32 = {RAY_TEXELS};
const AURORA_TABLE_BINS: f32 = {TABLE_BINS}.0;
const AURORA_LUT_LO_KM: f32 = {LUT_LO_KM:?};
const AURORA_LUT_STEP_KM: f32 = {LUT_STEP_KM:?};
const AURORA_GREEN: vec3<f32> = vec3<f32>({:?}, {:?}, {:?});
const AURORA_RED: vec3<f32> = vec3<f32>({:?}, {:?}, {:?});
const AURORA_VIOLET: vec3<f32> = vec3<f32>({:?}, {:?}, {:?});
const AURORA_PINK: vec3<f32> = vec3<f32>({:?}, {:?}, {:?});
const AURORA_HAZE: vec3<f32> = vec3<f32>({:?}, {:?}, {:?});
",
        LAYER_LO_KM,
        LAYER_HI_KM,
        ANCHOR_KM,
        GAIN,
        0.5 * (OVAL_MIDNIGHT + OVAL_NOON),
        0.5 * (OVAL_MIDNIGHT - OVAL_NOON),
        STORM_SHIFT,
        SHEET_WIDTH,
        SHEET_WIDTH_STORM,
        SHEET_GAP,
        SHEET_GAIN,
        STREAK_MAX,
        HALO_WIDTH,
        HALO_WIDTH_STORM,
        HALO_GAIN,
        RAY_TILE_KM,
        GREEN[0], GREEN[1], GREEN[2],
        RED[0], RED[1], RED[2],
        VIOLET[0], VIOLET[1], VIOLET[2],
        PINK[0], PINK[1], PINK[2],
        HAZE[0], HAZE[1], HAZE[2],
    )
}

// ------------------------------------------------------- storms and time

fn hash(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// A repeatable number in [0, 1) from two keys.
fn hash01(a: u64, b: u64) -> f64 {
    (hash(hash(a) ^ b.wrapping_mul(0xd1b5_4a32_d192_ed03)) >> 11) as f64 / (1u64 << 53) as f64
}

/// Seconds between the storm level's knots.
pub const STORM_KNOT_S: f64 = 300.0;

fn smooth(x: f64) -> f64 {
    x * x * (3.0 - 2.0 * x)
}

/// The star's weather: a slow random walk, mostly quiet, now and then lively
/// (0 … 1), a smooth function of app time.
pub fn storm_walk(t: f64) -> f32 {
    let k = (t / STORM_KNOT_S).floor();
    let f = smooth(t / STORM_KNOT_S - k);
    let knot = |i: f64| hash01(0x57_04_a1, (i as i64) as u64).powf(2.2) * 0.85;
    (knot(k) + (knot(k + 1.0) - knot(k)) * f) as f32
}

/// The storm level in use: the setting's, or the walk scaled by the star.
pub fn storm_level(t: f64, cfg: &AuroraConfig, forced: Option<f32>) -> f32 {
    if let Some(s) = forced {
        return s.clamp(0.0, 1.0);
    }
    if cfg.storm_level >= 0.0 {
        return cfg.storm_level.clamp(0.0, 1.0);
    }
    (storm_walk(t) * cfg.activity.max(0.0).sqrt()).clamp(0.0, 1.0)
}

/// Seconds between the start of one substorm slot and the next; each slot
/// holds at most one event per hemisphere.
pub const SUB_SLOT_S: f64 = 200.0;
/// Life of one substorm: it brightens over `SUB_RISE_S`, spreads along the
/// oval over `SUB_SPREAD_S`, and fades from `SUB_FADE_S.0` to `.1`.
pub const SUB_RISE_S: f64 = 2.0;
pub const SUB_SPREAD_S: f64 = 20.0;
pub const SUB_FADE_S: (f64, f64) = (25.0, 65.0);
/// Brightening at the peak, as a multiple of the quiet light, and the width
/// (rad of local time) the event covers at the start and when it has spread.
pub const SUB_GAIN: f64 = 2.2;
pub const SUB_WIDTH: (f64, f64) = (0.12, 1.1);

/// One substorm at an instant: its centre (local-time angle), width and
/// extra brightness (0 = none).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Substorm {
    pub psi: f32,
    pub width: f32,
    pub amp: f32,
}

/// The substorm's shape at `age` seconds after it starts.
pub fn substorm_shape(age: f64) -> (f64, f64) {
    if !(0.0..SUB_FADE_S.1).contains(&age) {
        return (SUB_WIDTH.0, 0.0);
    }
    let rise = smooth((age / SUB_RISE_S).clamp(0.0, 1.0));
    let fade = 1.0 - smooth(((age - SUB_FADE_S.0) / (SUB_FADE_S.1 - SUB_FADE_S.0)).clamp(0.0, 1.0));
    let width = SUB_WIDTH.0 + (SUB_WIDTH.1 - SUB_WIDTH.0) * smooth((age / SUB_SPREAD_S).clamp(0.0, 1.0));
    (width, SUB_GAIN * rise * fade)
}

/// The substorm of hemisphere `hemi` (0 north, 1 south) at app time `t`:
/// about one in a slot of 200 s, each at its own moment, near midnight.
pub fn substorm(t: f64, hemi: u64) -> Substorm {
    let slot = (t / SUB_SLOT_S).floor();
    let key = (slot as i64) as u64;
    let seed = 0x5b_57_0a ^ (hemi << 40);
    let happens = hash01(seed, key) < 0.85;
    let start = slot * SUB_SLOT_S + hash01(seed ^ 1, key) * (SUB_SLOT_S - SUB_FADE_S.1);
    let psi = (hash01(seed ^ 2, key) - 0.5) * 1.2;
    let (width, amp) = if happens { substorm_shape(t - start) } else { (SUB_WIDTH.0, 0.0) };
    Substorm { psi: psi as f32, width: width as f32, amp: amp as f32 }
}

// ------------------------------------------------------------- uniforms

/// What the app knows when it sets the aurora's uniforms.
pub struct Inputs {
    pub o2_bar: f32,
    pub n2_bar: f32,
    pub pressure_bar: f32,
    pub radius_km: f32,
    /// Shell radius, planet radii (the layer's top stays inside it).
    pub shell: f32,
    /// A real sun (not lit mode).
    pub day_night: bool,
    pub time_s: f64,
}

/// The six `Vec4`s of `AtmosphereUniform` that the aurora fills:
/// axis (xyz, w overall brightness, 0 = none), air (oxygen, nitrogen, other,
/// storm), geo (radius km, height shift km, layer bottom, layer top, radii),
/// time (app time s, oval shift rad, samples, 0), north and south substorms (psi,
/// width, amp, 0), the table round the oval (`line_table`) and the broad glow's
/// colours by height (`halo_lut`).
pub struct Uniforms {
    pub axis: Vec4,
    pub air: Vec4,
    pub geo: Vec4,
    pub time: Vec4,
    pub north: Vec4,
    pub south: Vec4,
    pub table: Vec<Vec4>,
    pub lut: Vec<Vec4>,
}

/// The magnetic axis in Bevy axes: tilted `tilt_deg` from the spin axis
/// toward east longitude `lon_deg` (sim axes: z polar, x at longitude 0).
pub fn magnetic_axis(tilt_deg: f32, lon_deg: f32) -> Vec3 {
    let (t, l) = (tilt_deg.to_radians(), lon_deg.to_radians());
    crate::to_bevy([(t.sin() * l.cos()) as f64, (t.sin() * l.sin()) as f64, t.cos() as f64]).normalize()
}

/// The oval round the pole, once a frame, in bins of the local-time angle
/// ψ from −π (x: cos of the main sheet's colatitude there, y: of the second
/// sheet's, z: sin of the first's, w: the brightness factor). The sheets lie
/// at the oval's line plus the folds; the shader looks up, interpolates and
/// compares cosines (no angle, no waves per sample).
pub fn line_table(t: f64, storm: f32, oval_shift: f32) -> Vec<Vec4> {
    (0..TABLE_BINS)
        .map(|i| {
            let psi = std::f64::consts::TAU * i as f64 / TABLE_BINS as f64 - std::f64::consts::PI;
            let centre = 0.5 * (OVAL_MIDNIGHT + OVAL_NOON) as f64
                + 0.5 * (OVAL_MIDNIGHT - OVAL_NOON) as f64 * psi.cos()
                + (STORM_SHIFT * storm + oval_shift) as f64;
            let f = fold(psi, t);
            let (a, b) = (centre + f, centre - SHEET_GAP as f64 + 1.3 * f);
            Vec4::new(a.cos() as f32, b.cos() as f32, a.sin() as f32, glow(psi, t) as f32)
        })
        .collect()
}

/// The broad glow's colour by height (km over the ground with the layer's
/// shift taken out), `LUT_BINS` steps from `LUT_LO_KM`: green with red tops
/// for oxygen, violet for nitrogen, a haze for other air; nothing finer.
pub fn halo_lut(mix: &AirMix, storm: f32) -> Vec<Vec4> {
    let smooth = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let col = |c: [f32; 3]| Vec3::from(c);
    (0..LUT_BINS)
        .map(|i| {
            let h = LUT_LO_KM + LUT_STEP_KM * i as f32;
            let up = smooth(94.0, 106.0, h) * (-(h - 112.0).max(0.0) / 60.0).exp();
            let red = smooth(135.0, 215.0, h) * (0.10 + 0.45 * storm) * (1.0 - smooth(250.0, 340.0, h));
            let c = mix.oxygen * (col(GREEN) * up + col(RED) * red)
                + mix.nitrogen * col(VIOLET) * up * (1.0 - 0.85 * mix.oxygen) * 0.55
                + mix.other * col(HAZE) * up * 0.6;
            c.extend(0.0)
        })
        .collect()
}

/// A camera `dist_deg` from the magnetic pole on the midnight side, facing
/// the pole, with the sun held opposite: the oval lies ahead whatever the
/// land below (the demo and the bench views).
#[derive(Clone, Copy, Debug)]
pub struct PoleView {
    pub pitch: f64,
    pub yaw: f64,
    /// Radians clockwise from north (`Orbit::heading`).
    pub heading: f32,
    /// Toward the sun (Bevy axes).
    pub sun: Vec3,
}

pub fn pole_view(cfg: &AuroraConfig, dist_deg: f64) -> PoleView {
    let a = magnetic_axis(cfg.tilt_deg, cfg.tilt_lon_deg).as_dvec3();
    let z = if a.z.abs() < 0.9 { bevy::math::DVec3::Z } else { bevy::math::DVec3::X };
    let m = (z - a * a.dot(z)).normalize();
    let d = dist_deg.to_radians();
    let p = a * d.cos() + m * d.sin();
    let (pitch, yaw) = (p.y.clamp(-1.0, 1.0).asin(), p.x.atan2(p.z));
    let (out, north, east) = crate::input::camera::frame_f64(yaw, pitch);
    let toward = a - out * a.dot(out);
    PoleView { pitch, yaw, heading: toward.dot(east).atan2(toward.dot(north)) as f32, sun: (-m).as_vec3() }
}

pub fn uniforms(cfg: &AuroraConfig, debug: &AuroraDebug, i: &Inputs) -> Uniforms {
    let t = debug.time.map_or(i.time_s, |t| t as f64);
    let (o2, n2, p) = debug.air.unwrap_or((i.o2_bar, i.n2_bar, i.pressure_bar));
    let mix = air_mix(o2, n2, p);
    let field_gate = {
        let x = ((cfg.field - 0.02) / 0.33).clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    let on = cfg.enabled && !debug.off && i.day_night && mix.oxygen + mix.nitrogen + mix.other > 1e-4 && field_gate > 0.0;
    let brightness = if on { cfg.brightness * field_gate * (0.6 + 0.4 * cfg.activity.max(0.0).sqrt()) } else { 0.0 };
    let storm = storm_level(t, cfg, debug.storm);
    let (lo, hi) = layer_radii(i.radius_km, i.shell);
    let axis = magnetic_axis(cfg.tilt_deg, cfg.tilt_lon_deg);
    // A weaker field pushes the oval toward the equator (1/√field), a
    // stronger one pulls it in a little.
    let oval_shift = (0.05 * (1.0 / cfg.field.max(1e-3)).ln()).clamp(-0.05, 0.14);
    let sub = |hemi: u64| match debug.substorm_age {
        Some(age) => {
            let (width, amp) = substorm_shape(age as f64);
            let psi = substorm(0.0, hemi).psi;
            Vec4::new(psi, width as f32, amp as f32, 0.0)
        }
        None => {
            let s = substorm(t, hemi);
            Vec4::new(s.psi, s.width, s.amp, 0.0)
        }
    };
    Uniforms {
        axis: axis.extend(brightness),
        air: Vec4::new(mix.oxygen, mix.nitrogen, mix.other, storm),
        geo: Vec4::new(i.radius_km, height_shift_km(p), lo, hi),
        time: Vec4::new(t as f32, oval_shift, cfg.samples as f32, 0.0),
        north: sub(0),
        south: sub(1),
        table: line_table(t, storm, oval_shift),
        lut: halo_lut(&mix, storm),
    }
}

// ------------------------------------------------------------- the texture

/// Value noise on a lattice that wraps, `cx` cells across and `cy` down, at
/// texel (x, y) of a `n`-texel tile.
fn tile_noise(x: u32, y: u32, n: u32, cx: u32, cy: u32, salt: u64) -> f32 {
    let (fx, fy) = (x as f32 * cx as f32 / n as f32, y as f32 * cy as f32 / n as f32);
    let (ix, iy) = (fx.floor() as u32, fy.floor() as u32);
    let (tx, ty) = (fx - ix as f32, fy - iy as f32);
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let v = |i: u32, j: u32| hash01(salt, ((i % cx) as u64) << 32 | (j % cy) as u64) as f32;
    let top = v(ix, iy) + (v(ix + 1, iy) - v(ix, iy)) * s(tx);
    let bottom = v(ix, iy + 1) + (v(ix + 1, iy + 1) - v(ix, iy + 1)) * s(tx);
    top + (bottom - top) * s(ty)
}

/// The ray texture, RGBA8 and tileable: R coarse rays (streaks along the
/// field), G a dither pattern the sampler never filters (read by texel), B
/// fine rays.
pub fn ray_pixels() -> Vec<u8> {
    let n = RAY_TEXELS;
    let mut bytes = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let coarse = 0.6 * tile_noise(x, y, n, 40, 3, 1) + 0.3 * tile_noise(x, y, n, 80, 5, 2) + 0.1 * tile_noise(x, y, n, 160, 9, 3);
            let fine = 0.6 * tile_noise(x, y, n, 128, 4, 4) + 0.4 * tile_noise(x, y, n, 256, 8, 5);
            let reach = 0.7 * tile_noise(x, y, n, 24, 2, 6) + 0.3 * tile_noise(x, y, n, 64, 3, 7);
            // Stretch the contrast so rays read as streaks and gaps.
            let shape = |v: f32| ((v - 0.5) * 1.9 + 0.5).clamp(0.0, 1.0);
            for v in [shape(coarse), shape(reach), shape(fine), 1.0] {
                bytes.push((v * 255.0 + 0.5) as u8);
            }
        }
    }
    bytes
}

fn ray_image() -> Image {
    let mut image = Image::new(
        Extent3d { width: RAY_TEXELS, height: RAY_TEXELS, depth_or_array_layers: 1 },
        TextureDimension::D2,
        ray_pixels(),
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// Bake the ray texture at startup.
pub fn register(mut images: ResMut<Assets<Image>>) {
    let _ = images.insert(&AURORA_RAYS, ray_image());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_file_is_valid() {
        let c = config();
        assert!(c.enabled && c.field > 0.0);
        assert!(c.check().is_ok());
    }

    #[test]
    fn colour_follows_the_air() {
        let earth = air_mix(0.21, 0.78, 1.0);
        assert!(earth.oxygen > 0.85 && earth.nitrogen > 0.85, "{earth:?}");
        // No oxygen: blue-violet only.
        let young = air_mix(0.0, 0.8, 0.82);
        assert_eq!(young.oxygen, 0.0);
        assert!(young.nitrogen > 0.8);
        // Some oxygen, a trace of it: part way.
        let mid = air_mix(0.01, 0.8, 0.82);
        assert!(mid.oxygen > 0.05 && mid.oxygen < earth.oxygen);
        // CO2 air (Mars): a very faint glow. Venus: the same, faint.
        for p in [0.006, 90.0] {
            let m = air_mix(0.0, 0.0, p);
                        assert!(m.oxygen == 0.0 && m.nitrogen == 0.0 && m.other > 0.0 && m.other < 0.08, "{m:?}");
        }
        // No air, no light.
        assert_eq!(air_mix(0.0, 0.0, 0.0), AirMix { oxygen: 0.0, nitrogen: 0.0, other: 0.0 });
        // Thin air glows less.
        assert!(air_mix(0.21, 0.78, 0.003).oxygen < 0.3 * earth.oxygen);
    }

    #[test]
    fn layer_scales_with_the_planet() {
        let (lo, hi) = layer_radii(6371.0, 1.06);
        assert!((lo - 1.0133).abs() < 1e-3 && (hi - 1.0534).abs() < 1e-3, "{lo} {hi}");
        // A small planet's layer is a thicker fraction, held inside the shell.
        let (lo, hi) = layer_radii(1700.0, 1.06);
        assert!(lo < hi && hi <= 1.06);
        let (lo2, hi2) = layer_radii(12000.0, 1.06);
        assert!(hi2 - lo2 < 0.04 && lo2 > 1.0);
        // Denser air lifts the layer, thinner lowers it.
        assert!(height_shift_km(5.0) > 0.0 && height_shift_km(0.2) < 0.0 && height_shift_km(1.0) == 0.0);
    }

    #[test]
    fn axis_is_tilted_toward_the_longitude() {
        let a = magnetic_axis(10.0, 0.0);
        assert!((a.angle_between(Vec3::Y).to_degrees() - 10.0).abs() < 1e-3);
        // Longitude 0 is sim +x = Bevy +x.
        assert!(a.x > 0.17 && a.z.abs() < 1e-4);
        // East longitude 90° is sim +y = Bevy −z.
        assert!(magnetic_axis(10.0, 90.0).z < -0.17);
        assert!((magnetic_axis(0.0, 33.0) - Vec3::Y).length() < 1e-5);
    }

    fn inputs() -> Inputs {
        Inputs { o2_bar: 0.21, n2_bar: 0.78, pressure_bar: 1.0, radius_km: 6371.0, shell: 1.06, day_night: true, time_s: 100.0 }
    }

    #[test]
    fn switched_off_when_it_should_be() {
        let cfg = *config();
        let dbg = AuroraDebug::default();
        assert!(uniforms(&cfg, &dbg, &inputs()).axis.w > 0.3);
        // Lit mode.
        let lit = Inputs { day_night: false, ..inputs() };
        assert_eq!(uniforms(&cfg, &dbg, &lit).axis.w, 0.0);
        // No air.
        let none = Inputs { o2_bar: 0.0, n2_bar: 0.0, pressure_bar: 0.0, ..inputs() };
        assert_eq!(uniforms(&cfg, &dbg, &none).axis.w, 0.0);
        // No field, disabled, debug off.
        assert_eq!(uniforms(&AuroraConfig { field: 0.0, ..cfg }, &dbg, &inputs()).axis.w, 0.0);
        assert_eq!(uniforms(&AuroraConfig { enabled: false, ..cfg }, &dbg, &inputs()).axis.w, 0.0);
        assert_eq!(uniforms(&cfg, &AuroraDebug { off: true, ..default() }, &inputs()).axis.w, 0.0);
        // A weak field is dimmer and the oval lies nearer the equator.
        let weak = uniforms(&AuroraConfig { field: 0.2, ..cfg }, &dbg, &inputs());
        let strong = uniforms(&cfg, &dbg, &inputs());
        assert!(weak.axis.w < strong.axis.w && weak.time.y > strong.time.y);
    }

    #[test]
    fn storm_is_smooth_bounded_and_mostly_quiet() {
        let cfg = AuroraConfig { storm_level: -1.0, ..*config() };
        let mut quiet = 0;
        let mut prev = storm_level(0.0, &cfg, None);
        for i in 1..14_400 {
            let s = storm_level(i as f64 * 0.5, &cfg, None);
            assert!((0.0..=1.0).contains(&s));
            assert!((s - prev).abs() < 0.01, "storm jumps {prev} -> {s} at {i}");
            prev = s;
            quiet += (s < 0.35) as u32;
        }
        assert!(quiet > 14_400 / 2, "{quiet}");
        // Held by the setting or the override.
        assert_eq!(storm_level(5.0, &AuroraConfig { storm_level: 0.4, ..cfg }, None), 0.4);
        assert_eq!(storm_level(5.0, &cfg, Some(0.9)), 0.9);
    }

    #[test]
    fn substorms_rise_in_seconds_and_come_and_go() {
        // Zero at the start, most of the peak after about 2 s, nothing after a minute.
        let (_, a0) = substorm_shape(0.0);
        let (_, a1) = substorm_shape(1.0);
        let (_, a2) = substorm_shape(SUB_RISE_S);
        assert!(a0 == 0.0 && a1 > 0.4 * a2 && a1 < 0.6 * a2 && (a2 - SUB_GAIN).abs() < 1e-9);
        assert_eq!(substorm_shape(SUB_FADE_S.1 + 0.1).1, 0.0);
        let (w0, _) = substorm_shape(0.0);
        let (w1, _) = substorm_shape(SUB_SPREAD_S);
        assert!(w1 > 5.0 * w0);
        // No step faster than the rise: per 0.1 s the amplitude changes by < 0.1 of the peak.
        let mut prev = 0.0;
        for i in 0..800 {
            let (_, a) = substorm_shape(i as f64 * 0.1);
            assert!((a - prev).abs() < 0.12 * SUB_GAIN, "step at {i}");
            prev = a;
        }
        // About one an event per slot per hemisphere, never two at once, and the
        // hemispheres differ.
        let mut starts = [0u32; 2];
        let mut differ = 0;
        let mut was = [false; 2];
        for i in 0..36_000 {
            let t = i as f64 * 0.1;
            let s = [substorm(t, 0), substorm(t, 1)];
            for h in 0..2 {
                let on = s[h].amp > 0.0;
                starts[h] += (on && !was[h]) as u32;
                was[h] = on;
            }
            differ += ((s[0].amp > 0.0) != (s[1].amp > 0.0)) as u32;
        }
        assert!(starts.iter().all(|&n| (12..=18).contains(&n)), "{starts:?}");
        assert!(differ > 1000);
    }

    /// No beat: the brightness summed over the oval is steady (the waves
    /// carry whole numbers of cycles round it), no wave is faster than half
    /// a minute, and what one spot does has no sharp spectral line at
    /// the rates the owner's eye picks out (faster than 1/5 s).
    #[test]
    fn brightness_has_no_regular_beat() {
        let turn = std::f64::consts::TAU;
        let sum = |t: f64| (0..360).map(|j| glow(turn * j as f64 / 360.0, t)).sum::<f64>() / 360.0;
        for i in 0..2000 {
            let g = sum(i as f64 * 0.37);
            assert!((g - 1.0).abs() < 1e-6, "global brightness {g} moves at {i}");
        }
        assert!(FOLDS.iter().chain(GLOWS.iter()).all(|w| w.period_s >= 30.0 && w.k.fract() == 0.0 && w.k >= 1.0));
        // One spot over an hour at 4 samples a second: the energy at periods under 5 s is a
        // tiny share, and no single frequency holds most of what remains.
        let n = 14_400;
        let series: Vec<f64> = (0..n).map(|i| glow(0.7, i as f64 * 0.25)).collect();
        let mean = series.iter().sum::<f64>() / n as f64;
        let power = |f: f64| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, v) in series.iter().enumerate() {
                let a = turn * f * i as f64 * 0.25;
                re += (v - mean) * a.cos();
                im += (v - mean) * a.sin();
            }
            (re * re + im * im) / (n as f64 * n as f64)
        };
        let total: f64 = series.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n as f64;
        assert!(total > 0.01, "the brightness should move: {total}");
        let fast: f64 = (1..=40).map(|j| power(0.2 + j as f64 * 0.0475)).sum();
        assert!(fast < 0.001 * total, "fast energy {fast} of {total}");
    }

    /// The table the shader reads holds the sheets where the waves put them.
    #[test]
    fn the_table_follows_the_waves() {
        let (t, storm) = (321.0, 0.25);
        let tab = line_table(t, storm, 0.0);
        assert_eq!(tab.len(), TABLE_BINS);
        for i in [0usize, 17, 64, 100, 127] {
            let psi = std::f64::consts::TAU * i as f64 / TABLE_BINS as f64 - std::f64::consts::PI;
            let centre = 0.5 * (OVAL_MIDNIGHT + OVAL_NOON) as f64 + 0.5 * (OVAL_MIDNIGHT - OVAL_NOON) as f64 * psi.cos() + (STORM_SHIFT * storm) as f64;
            let a = (tab[i].x as f64).acos();
            assert!((a - centre - fold(psi, t)).abs() < 1e-5, "bin {i}");
            assert!((tab[i].z as f64 - a.sin()).abs() < 1e-5);
            assert!((tab[i].w as f64 - glow(psi, t)).abs() < 1e-5);
            // The second sheet lies poleward of the first.
            assert!((tab[i].y as f64).acos() < a - 0.005);
        }
        // Oval at midnight (bin 64 is ψ = 0) lies farther from the pole than at noon (bin 0 is ψ = −π).
        assert!(tab[64].x < tab[0].x);
        // The linear lookup between bins stays within a fraction of the smallest fold.
        let mut worst = 0.0f64;
        for j in 0..TABLE_BINS * 4 {
            let psi = std::f64::consts::TAU * (j as f64 + 0.37) / (TABLE_BINS * 4) as f64 - std::f64::consts::PI;
            let f = (psi + std::f64::consts::PI) / std::f64::consts::TAU * TABLE_BINS as f64;
            let (i0, w) = (f.floor() as usize % TABLE_BINS, f.fract());
            let i1 = (i0 + 1) % TABLE_BINS;
            let lerp = tab[i0].x as f64 * (1.0 - w) + tab[i1].x as f64 * w;
            let centre = 0.5 * (OVAL_MIDNIGHT + OVAL_NOON) as f64 + 0.5 * (OVAL_MIDNIGHT - OVAL_NOON) as f64 * psi.cos() + (STORM_SHIFT * storm) as f64;
            worst = worst.max((lerp.acos() - centre - fold(psi, t)).abs());
        }
        assert!(worst < 0.0008, "interpolation error {worst} rad");
    }

    #[test]
    fn halo_colours_follow_the_air() {
        let earth = halo_lut(&air_mix(0.21, 0.78, 1.0), 0.2);
        let young = halo_lut(&air_mix(0.0, 0.8, 0.82), 0.2);
        let bin = |h: f32| ((h - LUT_LO_KM) / LUT_STEP_KM).round() as usize;
        let (e, y) = (earth[bin(120.0)], young[bin(120.0)]);
        assert!(e.y > e.x && e.y > e.z, "green at 120 km: {e:?}");
        assert!(y.z > y.y && y.z > y.x, "blue-violet without oxygen: {y:?}");
        assert!(earth[bin(280.0)].x > earth[bin(280.0)].y, "red tops");
        assert!(earth[bin(60.0)].max_element() == 0.0, "nothing under the layer");
    }

    #[test]
    fn folds_stay_small_and_slow() {
        let max: f64 = FOLDS.iter().map(|w| w.amp as f64).sum();
        assert!(max < 0.05, "folds up to {max} rad");
        let mut prev = fold(0.3, 0.0);
        for i in 1..2000 {
            let v = fold(0.3, i as f64 * 0.5);
            assert!((v - prev).abs() < 0.002, "fold jumps by {}", v - prev);
            prev = v;
        }
    }

    #[test]
    fn shader_constants_are_complete() {
        let s = wgsl_consts();
        assert!(s.contains("const AURORA_GREEN:") && s.contains("const AURORA_TABLE_BINS:"));
        assert!(!s.contains("AURORA_SAMPLES"));
    }

    #[test]
    fn ray_texture_is_deterministic_and_varied() {
        let a = ray_pixels();
        assert_eq!(a.len(), (RAY_TEXELS * RAY_TEXELS * 4) as usize);
        assert_eq!(a, ray_pixels());
        for c in [0usize, 1, 2] {
            let v: Vec<f32> = a.chunks(4).map(|p| p[c] as f32 / 255.0).collect();
            let mean = v.iter().sum::<f32>() / v.len() as f32;
            let var = v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / v.len() as f32;
            assert!((0.35..0.65).contains(&mean) && var > 0.02, "channel {c}: mean {mean} var {var}");
        }
        // It tiles: the last column and the first differ no more than neighbours do.
        let at = |x: u32, y: u32, c: usize| a[((y * RAY_TEXELS + x) * 4) as usize + c] as f32;
        let step: f32 = (0..RAY_TEXELS).map(|y| (at(1, y, 0) - at(0, y, 0)).abs()).sum();
        let seam: f32 = (0..RAY_TEXELS).map(|y| (at(0, y, 0) - at(RAY_TEXELS - 1, y, 0)).abs()).sum();
        assert!(seam < 3.0 * step + 256.0 * 10.0, "seam {seam} vs step {step}");
    }
}
