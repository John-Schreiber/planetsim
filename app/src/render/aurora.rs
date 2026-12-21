//! The aurora, phase 1 (docs/deprecated/aurora.md): curtains of light round
//! the magnetic poles, drawn as geometry: strips of light standing on
//! the oval (two thin sheets in each hemisphere, 70 to 340 km over the ground)
//! and a wide faint ribbon lying along it, in their own additive material (`aurora.wesl`). The vertex shader places each
//! strip from a per-frame table of the oval and its folds; the fragment
//! shader gives each pixel its colour by height, rays and brightness, dimmed
//! by the air between. Terrain and the planet hide it by the depth test; it
//! shows over the dark disc from above.
//!
//! This file is the CPU side and the one source of truth for the aurora's
//! numbers: the settings (`app/assets/aurora.toml`), the colour mix from the
//! air, the storm level and the substorm schedule (functions of app time),
//! the fold and brightness waves (worked out here, a table a frame, so the
//! shader holds no copy), and the small baked texture of fine rays. Motion is
//! smooth by construction: everything is a function of app time, nothing is
//! faster than a few seconds, and the waves' wavenumbers are whole numbers,
//! so their sum over the oval is constant: no global pulse.
//!
//! Viewer only: the field and the star are settings, not sim state.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use serde::Deserialize;

/// The fine-ray texture, bound at 1 (sampler 2) on the aurora's material.
pub const AURORA_RAYS: Handle<Image> = bevy::asset::uuid_handle!("4b8d2e71-9c3a-4f06-a5d1-6e0b7c9f2a34");

/// The strips stand from `STRIP_LO_KM` to `LAYER_HI_KM` over the ground
/// (Earth: 100–150 km for green, up to 300 km for red); the colours fade out
/// well inside both ends, and the denser or thinner air shifts the whole
/// layer (`height_shift_km`).
pub const STRIP_LO_KM: f32 = 70.0;
pub const LAYER_HI_KM: f32 = 340.0;
/// Segments of a strip along the oval and up its height. Along the oval
/// they are about 30 km long on Earth; up the height a vertical sheet is
/// straight, but the air between dims it differently up the height.
pub const STRIP_COLS: usize = 512;
pub const STRIP_ROWS: usize = 4;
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
/// A thin sheet seen along its plane looks brighter by 1/|cos| of the angle
/// between the line of sight and its normal; this is the smallest |cos|
/// that counts (softly), so a sheet seen edge-on is a bright line, never an
/// endless one.
pub const GRAZE_SOFT: f32 = 0.25;
/// The diffuse glow round the oval: one wide ribbon lying flat at `RIBBON_KM`,
/// `RIBBON_HALF` rad of colatitude each side of the main sheet, a layer
/// `RIBBON_THICK_KM` thick, fading to nothing at its edges, with `RIBBON_ROWS`
/// segments across. Seen from above it makes the oval a band of light; its
/// brightness against a sheet's is `RIBBON_GAIN`.
pub const RIBBON_KM: f32 = 105.0;
pub const RIBBON_HALF: f32 = 0.07;
pub const RIBBON_THICK_KM: f32 = 10.0;
pub const RIBBON_GAIN: f32 = 0.07;
pub const RIBBON_ROWS: usize = 8;
/// Optical depth of the air straight up at 1 bar for red, green and blue,
/// and its scale height, km: what dims and reddens a curtain seen through
/// a long slant of air (the horizon).
pub const AIR_TAU: [f32; 3] = [0.045, 0.11, 0.32];
pub const AIR_H_KM: f32 = 8.5;
/// Emission colours, linear RGB: atomic oxygen's 557.7 nm green and 630 nm
/// red, N₂⁺'s blue-violet, N₂'s pink, and the grey-violet haze of other air.
pub const GREEN: [f32; 3] = [0.10, 1.00, 0.22];
pub const RED: [f32; 3] = [1.00, 0.045, 0.02];
pub const VIOLET: [f32; 3] = [0.30, 0.12, 1.00];
pub const PINK: [f32; 3] = [1.00, 0.12, 0.55];
pub const HAZE: [f32; 3] = [0.30, 0.22, 0.55];
/// Entries of the per-frame table round the oval (local-time angle −π … π).
pub const TABLE_BINS: usize = 128;
/// Entries of the colour lookup by height (`colour_lut`): from `LUT_LO_KM`
/// in steps of `LUT_STEP_KM`, up to the layer's top.
pub const LUT_LO_KM: f32 = 70.0;
pub const LUT_STEP_KM: f32 = 3.0;
pub const LUT_BINS: usize = 91;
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
}

impl AuroraConfig {
    fn check(&self) -> Result<(), String> {
        let ok = self.format == 1
            && self.field >= 0.0
            && self.activity >= 0.0
            && (0.0..=90.0).contains(&self.tilt_deg)
            && self.storm_level <= 1.0
            && self.brightness >= 0.0;
        if ok { Ok(()) } else { Err("format 1, field >= 0, activity >= 0, 0 <= tilt_deg <= 90, storm_level <= 1, brightness >= 0".into()) }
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

/// The fold's slope along the oval, rad per rad of local time.
pub fn fold_slope(psi: f64, t: f64) -> f64 {
    FOLDS
        .iter()
        .map(|w| {
            w.amp as f64 * w.k as f64 * (w.k as f64 * psi - std::f64::consts::TAU * t / w.period_s as f64 + w.phase as f64).cos()
        })
        .sum()
}

/// The brightness factor along the oval.
pub fn glow(psi: f64, t: f64) -> f64 {
    1.0 + wave_sum(&GLOWS, psi, t)
}

/// The light a spot of a sheet gives by height `h` (km over the ground, the
/// layer's shift taken out), linear RGB: a violet hem at the sharp lower edge,
/// green above it, red high up, by the air's mix; `hard` how hard the
/// electrons are (0 quiet, 1 storm or substorm). The shader looks it up
/// (`colour_lut`); this is its one definition.
pub fn profile(h: f32, storm: f32, hard: f32, mix: &AirMix) -> Vec3 {
    let smooth = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let sq = |x: f32| x * x;
    let green = smooth(94.0, 106.0, h) * (-(h - 112.0).max(0.0) / 48.0).exp();
    let red = smooth(135.0, 215.0, h) * (-(h - 250.0).max(0.0) / 100.0).exp() * (0.10 + 0.45 * storm) * (1.0 - smooth(270.0, 340.0, h));
    let hem = (-sq((h - 98.0) / 6.0)).exp() * (0.3 + 0.9 * hard);
    let pink = (-sq((h - 90.0) / 5.0)).exp() * hard * 0.6;
    let blue = smooth(92.0, 110.0, h) * (-(h - 118.0).max(0.0) / 65.0).exp() * (1.0 - 0.85 * mix.oxygen);
    let haze = smooth(95.0, 130.0, h) * (-(h - 140.0).max(0.0) / 80.0).exp();
    let c = |c: [f32; 3]| Vec3::from(c);
    mix.oxygen * (c(GREEN) * green + c(RED) * red)
        + mix.nitrogen * (c(VIOLET) * (hem + 0.55 * blue) + c(PINK) * pink * 0.6)
        + mix.other * c(HAZE) * haze
}

/// `profile` by height at two hardnesses (0, then 1), `LUT_BINS` entries each,
/// for the shader to interpolate in height and in hardness.
pub fn colour_lut(mix: &AirMix, storm: f32) -> Vec<Vec4> {
    let mut lut = Vec::with_capacity(2 * LUT_BINS);
    for hard in [0.0, 1.0] {
        for i in 0..LUT_BINS {
            lut.push(profile(LUT_LO_KM + LUT_STEP_KM * i as f32, storm, hard, mix).extend(0.0));
        }
    }
    lut
}

/// A substorm's brightening at local-time angle `psi`: 1 + its extra
/// brightness at its centre, falling off with the width.
pub fn substorm_gain(sub: Vec4, psi: f64) -> f32 {
    if sub.z <= 0.0 || sub.y <= 0.0 {
        return 1.0;
    }
    let mut d = (psi - sub.x as f64).abs();
    d = d.min(std::f64::consts::TAU - d);
    1.0 + sub.z * (-(d * d) as f32 / (sub.y * sub.y)).exp()
}

/// The aurora's constants for `aurora.wesl`, from the definitions above (the
/// shader holds no copy). The waves are not among them: they are worked out
/// here, once a frame, into the table the shader reads (`line_table`).
pub fn wgsl_consts() -> String {
    format!(
        "const AURORA_STRIP_LO_KM: f32 = {:?};
const AURORA_HI_KM: f32 = {:?};
const AURORA_STRIP_ROWS: f32 = {STRIP_ROWS}.0;
const AURORA_ANCHOR_KM: f32 = {:?};
const AURORA_GAIN: f32 = {:?};
const AURORA_SHEET_WIDTH: f32 = {:?};
const AURORA_SHEET_WIDTH_STORM: f32 = {:?};
const AURORA_SHEET_GAIN: f32 = {:?};
const AURORA_GRAZE_SOFT: f32 = {:?};
const AURORA_RIBBON_KM: f32 = {:?};
const AURORA_RIBBON_HALF: f32 = {:?};
const AURORA_RIBBON_THICK_KM: f32 = {:?};
const AURORA_RIBBON_GAIN: f32 = {:?};
const AURORA_AIR_H_KM: f32 = {:?};
const AURORA_TABLE_N: u32 = {TABLE_BINS}u;
const AURORA_TABLE_BINS: f32 = {TABLE_BINS}.0;
const AURORA_LUT_N: u32 = {LUT_BINS}u;
const AURORA_LUT_LO_KM: f32 = {LUT_LO_KM:?};
const AURORA_LUT_STEP_KM: f32 = {LUT_STEP_KM:?};
",
        STRIP_LO_KM,
        LAYER_HI_KM,
        ANCHOR_KM,
        GAIN,
        SHEET_WIDTH,
        SHEET_WIDTH_STORM,
        SHEET_GAIN,
        GRAZE_SOFT,
        RIBBON_KM,
        RIBBON_HALF,
        RIBBON_THICK_KM,
        RIBBON_GAIN,
        AIR_H_KM,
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
    /// A real sun (not lit mode).
    pub day_night: bool,
    pub time_s: f64,
}

/// The material's uniform (`aurora.wesl`'s `Aurora`).
#[derive(Clone, Debug, ShaderType)]
pub struct AuroraUniform {
    /// Camera position (planet-centred, radii).
    pub camera: Vec4,
    /// Floating origin offset (radii, Bevy axes).
    pub origin: Vec4,
    /// Toward the sun.
    pub sun: Vec4,
    /// The magnetic axis; w overall brightness (0 = none: the strips collapse).
    pub axis: Vec4,
    /// Colour mix from the air: x oxygen, y nitrogen, z other; w storm level.
    pub air: Vec4,
    /// x planet radius km, y layer height shift km, z tiles of the ray texture
    /// round the oval (a whole number, so it meets itself).
    pub geo: Vec4,
    /// x app time s.
    pub time: Vec4,
    /// Air's optical depth straight up (rgb) and its scale height (radii).
    pub tau: Vec4,
    /// The oval by local time (`line_table`).
    pub tab: [Vec4; 2 * TABLE_BINS],
    /// The colours by height (`colour_lut`).
    pub lut: [Vec4; 2 * LUT_BINS],
}

impl AuroraUniform {
    fn new() -> Self {
        // Until the first update brings the world's radius.
        let r_km = crate::render::globe::default_radius_m() / 1000.0;
        Self {
            camera: Vec4::ZERO,
            origin: Vec4::ZERO,
            sun: Vec4::X,
            axis: Vec4::Y,
            air: Vec4::ZERO,
            geo: Vec4::new(r_km, 0.0, 6.0, 0.0),
            time: Vec4::ZERO,
            tau: Vec4::new(AIR_TAU[0], AIR_TAU[1], AIR_TAU[2], AIR_H_KM / r_km),
            tab: [Vec4::ZERO; 2 * TABLE_BINS],
            lut: [Vec4::ZERO; 2 * LUT_BINS],
        }
    }
}

/// What `uniforms` works out each frame (the camera, origin and sun are the
/// caller's).
pub struct Uniforms {
    pub axis: Vec4,
    pub air: Vec4,
    pub geo: Vec4,
    pub time: Vec4,
    pub tau: Vec4,
    pub table: Vec<Vec4>,
    pub lut: Vec<Vec4>,
}

/// The magnetic axis in Bevy axes: tilted `tilt_deg` from the spin axis
/// toward east longitude `lon_deg` (sim axes: z polar, x at longitude 0).
pub fn magnetic_axis(tilt_deg: f32, lon_deg: f32) -> Vec3 {
    let (t, l) = (tilt_deg.to_radians(), lon_deg.to_radians());
    crate::to_bevy([(t.sin() * l.cos()) as f64, (t.sin() * l.sin()) as f64, t.cos() as f64]).normalize()
}

/// Tiles of the ray texture round the oval: a whole number and a multiple
/// of six (the texture is also read at a sixth of its rate), so it meets
/// itself where the strip's ends do.
pub fn ray_tiles(radius_km: f32) -> f32 {
    let circle = std::f32::consts::TAU * radius_km * (0.5 * (OVAL_MIDNIGHT + OVAL_NOON)).sin();
    6.0 * (circle / (6.0 * RAY_TILE_KM)).round().max(1.0)
}

/// The oval round the pole, once a frame, in bins of the local-time angle ψ
/// from −π, two `Vec4`s each: (colatitude of the main sheet, of the second,
/// and their slopes along ψ), then (brightness factor north, south, and the
/// substorm's extra in each). The sheets
/// lie at the oval's line plus the folds; the shader interpolates with a
/// cubic through the slopes, so the sheet and its normal are smooth.
pub fn line_table(t: f64, storm: f32, oval_shift: f32, north: Vec4, south: Vec4) -> Vec<Vec4> {
    let mut table = Vec::with_capacity(2 * TABLE_BINS);
    for i in 0..TABLE_BINS {
        let psi = std::f64::consts::TAU * i as f64 / TABLE_BINS as f64 - std::f64::consts::PI;
        let swing = 0.5 * (OVAL_MIDNIGHT - OVAL_NOON) as f64;
        let centre = 0.5 * (OVAL_MIDNIGHT + OVAL_NOON) as f64 + swing * psi.cos() + (STORM_SHIFT * storm + oval_shift) as f64;
        let (f, df) = (fold(psi, t), fold_slope(psi, t));
        let dc = -swing * psi.sin();
        let (a, b) = (centre + f, centre - SHEET_GAP as f64 + 1.3 * f);
        table.push(Vec4::new(a as f32, b as f32, (dc + df) as f32, (dc + 1.3 * df) as f32));
        // The brightness along the oval with each hemisphere's substorm in it,
        // and each one's extra (the electrons' hardness).
        let (gn, gs) = (substorm_gain(north, psi), substorm_gain(south, psi));
        let g = glow(psi, t) as f32;
        table.push(Vec4::new(g * gn, g * gs, gn - 1.0, gs - 1.0));
    }
    table
}

/// A camera `dist_deg` from the magnetic pole on the midnight side, facing
/// the pole, with the sun held opposite, tipped `tip_deg` below the pole's
/// horizon (polar night: 30° puts the whole oval in the dark): the oval lies
/// ahead whatever the land below (the demo and the bench views).
#[derive(Clone, Copy, Debug)]
pub struct PoleView {
    pub pitch: f64,
    pub yaw: f64,
    /// Radians clockwise from north (`Orbit::heading`).
    pub heading: f32,
    /// Toward the sun (Bevy axes).
    pub sun: Vec3,
}

pub fn pole_view(cfg: &AuroraConfig, dist_deg: f64, tip_deg: f64) -> PoleView {
    let a = magnetic_axis(cfg.tilt_deg, cfg.tilt_lon_deg).as_dvec3();
    let z = if a.z.abs() < 0.9 { bevy::math::DVec3::Z } else { bevy::math::DVec3::X };
    let m = (z - a * a.dot(z)).normalize();
    let d = dist_deg.to_radians();
    let tip = tip_deg.to_radians();
    let p = a * d.cos() + m * d.sin();
    let (pitch, yaw) = (p.y.clamp(-1.0, 1.0).asin(), p.x.atan2(p.z));
    let (out, north, east) = crate::input::camera::frame_f64(yaw, pitch);
    let toward = a - out * a.dot(out);
    PoleView { pitch, yaw, heading: toward.dot(east).atan2(toward.dot(north)) as f32, sun: (-m * tip.cos() - a * tip.sin()).as_vec3() }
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
        geo: Vec4::new(i.radius_km, height_shift_km(p), ray_tiles(i.radius_km), 0.0),
        time: Vec4::new(t as f32, oval_shift, 0.0, 0.0),
        tau: Vec4::new(AIR_TAU[0] * p, AIR_TAU[1] * p, AIR_TAU[2] * p, AIR_H_KM / i.radius_km.max(1.0)),
        table: line_table(t, storm, oval_shift, sub(0), sub(1)),
        lut: colour_lut(&mix, storm),
    }
}

// ------------------------------------------------------------ the material

/// The aurora's shader (vertex and fragment in one file).
pub const AURORA_SHADER: Handle<bevy::shader::Shader> = bevy::asset::uuid_handle!("a3c91e50-27b4-4d68-b1f9-0e5d8a6c4b17");

/// `aurora.wesl` with its constants put in.
pub fn aurora_wesl() -> String {
    let src = include_str!("../../assets/shaders/aurora.wesl");
    assert!(src.contains("// @aurora-consts"), "aurora.wesl lost its constants marker");
    src.replace("// @aurora-consts", &format!("{}\n{}", crate::render::shader_defs::FRAMES_WGSL, wgsl_consts()))
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct AuroraMaterial {
    #[uniform(0)]
    pub data: AuroraUniform,
    #[texture(1)]
    #[sampler(2)]
    pub rays: Handle<Image>,
}

impl Material for AuroraMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(AURORA_SHADER)
    }
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(AURORA_SHADER)
    }
    // Light adds to what lies behind; depth is tested, not written.
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Add
    }
    // The curtains are emission in front of the sky: sort them after it
    // (they share the planet's centre as their position).
    fn depth_bias(&self) -> f32 {
        1.0
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    // Both faces draw; the vertices are positions in the strip's own
    // coordinates (along the oval, up the height, which strip).
    fn specialize(
        _pipeline: &bevy::pbr::MaterialPipeline,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialPipelineKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[Mesh::ATTRIBUTE_POSITION.at_shader_location(0)])?];
        Ok(())
    }
}

#[derive(Component)]
pub struct AuroraMesh;

#[derive(Resource)]
pub struct AuroraHandle(pub Handle<AuroraMaterial>);

/// Six strips: two sheets in each hemisphere (0 … 3, hemisphere · 2 + sheet),
/// then each hemisphere's ribbon (4, 5). `x` is the fraction along the
/// oval, `y` up the sheet or across the ribbon, `z` which strip, all carried
/// in the position attribute and placed by the vertex shader.
pub fn strip_mesh() -> Mesh {
    let mut pos: Vec<[f32; 3]> = Vec::new();
    let mut idx: Vec<u32> = Vec::new();
    for strip in 0..6u32 {
        let rows_n = if strip < 4 { STRIP_ROWS } else { RIBBON_ROWS };
        let cols = STRIP_COLS + 1;
        let base = pos.len() as u32;
        for r in 0..=rows_n {
            for c in 0..cols {
                pos.push([c as f32 / STRIP_COLS as f32, r as f32 / rows_n as f32, strip as f32]);
            }
        }
        for r in 0..rows_n as u32 {
            for c in 0..STRIP_COLS as u32 {
                let a = base + r * cols as u32 + c;
                let b = a + cols as u32;
                idx.extend_from_slice(&[a, a + 1, b, a + 1, b + 1, b]);
            }
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_indices(Indices::U32(idx))
}

pub fn spawn(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<AuroraMaterial>>) {
    let material = materials.add(AuroraMaterial { data: AuroraUniform::new(), rays: AURORA_RAYS });
    commands.spawn((
        AuroraMesh,
        Mesh3d(meshes.add(strip_mesh())),
        MeshMaterial3d(material.clone()),
        Transform::default(),
        // The vertex shader places the strips; the mesh's own box means nothing.
        bevy::camera::visibility::NoFrustumCulling,
        crate::input::mapview::HideOnMap,
    ));
    commands.insert_resource(AuroraHandle(material));
}

/// Once a frame: the clock, the air, the camera and the oval's table.
#[allow(clippy::too_many_arguments)]
pub fn update(
    handle: Res<AuroraHandle>,
    shell: Res<crate::render::effects::AtmosphereShell>,
    origin: Res<crate::input::camera::FloatingOrigin>,
    globe: Res<crate::render::globe::Globe>,
    real_time: Res<Time<Real>>,
    debug: Res<AuroraDebug>,
    mut materials: ResMut<Assets<AuroraMaterial>>,
    mut mesh: Query<&mut Transform, (With<AuroraMesh>, Without<crate::Sun>)>,
    sun: Query<&Transform, (With<crate::Sun>, Without<AuroraMesh>)>,
) {
    let Ok(sun) = sun.single() else { return };
    let origin_f32 = origin.origin.as_vec3();
    for mut tf in &mut mesh {
        tf.translation = -origin_f32;
    }
    let Some(mut m) = materials.get_mut(&handle.0) else { return };
    let a = uniforms(
        config(),
        &debug,
        &Inputs {
            o2_bar: shell.o2_bar,
            n2_bar: shell.n2_bar,
            pressure_bar: shell.pressure_bar,
            radius_km: globe.radius_m * 1e-3,
            day_night: shell.day_night,
            time_s: real_time.elapsed_secs_f64(),
        },
    );
    let d = &mut m.data;
    d.camera = origin.cam_pos.as_vec3().extend(0.0);
    d.origin = origin_f32.extend(0.0);
    d.sun = sun.translation.normalize_or_zero().extend(0.0);
    d.axis = a.axis;
    d.air = a.air;
    d.geo = a.geo;
    d.time = a.time;
    d.tau = a.tau;
    d.tab.copy_from_slice(&a.table);
    d.lut.copy_from_slice(&a.lut);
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
pub fn register(mut images: ResMut<Assets<Image>>, mut shaders: ResMut<Assets<bevy::shader::Shader>>) {
    let _ = images.insert(&AURORA_RAYS, ray_image());
    let _ = shaders.insert(&AURORA_SHADER, bevy::shader::Shader::from_wesl(aurora_wesl(), "shaders/aurora.wesl"));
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
    fn denser_air_lifts_the_layer() {
        assert!(height_shift_km(5.0) > 0.0 && height_shift_km(0.2) < 0.0 && height_shift_km(1.0) == 0.0);
        // The strips stand between the ground and the layer's top, whatever the shift.
        assert!(STRIP_LO_KM + height_shift_km(0.001) > 30.0);
        // The ray texture meets itself round the oval: whole tiles, a multiple of six.
        for r in [1700.0f32, 6371.0, 12000.0] {
            let n = ray_tiles(r);
            assert!(n >= 6.0 && n % 6.0 == 0.0, "{n} for {r}");
        }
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
        Inputs { o2_bar: 0.21, n2_bar: 0.78, pressure_bar: 1.0, radius_km: 6371.0, day_night: true, time_s: 100.0 }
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

    /// The table the shader reads holds the sheets where the waves put them,
    /// with slopes that match, and the cubic through them is close.
    #[test]
    fn the_table_follows_the_waves() {
        let (t, storm) = (321.0, 0.25);
        let none = Vec4::ZERO;
        let tab = line_table(t, storm, 0.0, none, none);
        assert_eq!(tab.len(), 2 * TABLE_BINS);
        let centre = |psi: f64| {
            0.5 * (OVAL_MIDNIGHT + OVAL_NOON) as f64 + 0.5 * (OVAL_MIDNIGHT - OVAL_NOON) as f64 * psi.cos() + (STORM_SHIFT * storm) as f64
        };
        for i in [0usize, 17, 64, 100, 127] {
            let psi = std::f64::consts::TAU * i as f64 / TABLE_BINS as f64 - std::f64::consts::PI;
            let a = tab[2 * i].x as f64;
            assert!((a - centre(psi) - fold(psi, t)).abs() < 1e-5, "bin {i}");
            assert!((tab[2 * i + 1].x as f64 - glow(psi, t)).abs() < 1e-5);
            assert_eq!(tab[2 * i + 1].z, 0.0, "no substorm");
            // The second sheet lies poleward of the first.
            assert!((tab[2 * i].y as f64) < a - 0.005);
            // The slope is the slope.
            let h = 1e-5;
            let num = (centre(psi + h) + fold(psi + h, t) - centre(psi - h) - fold(psi - h, t)) / (2.0 * h);
            assert!((tab[2 * i].z as f64 - num).abs() < 1e-3, "slope at bin {i}: {} vs {num}", tab[2 * i].z);
        }
        // The oval lies farther from the pole at midnight (bin 64 is ψ = 0) than at noon (bin 0 is ψ = −π).
        assert!(tab[2 * 64].x > tab[0].x);
        // The cubic between bins (the shader's) stays within a hair of the truth.
        let mut worst = 0.0f64;
        for j in 0..TABLE_BINS * 4 {
            let psi = std::f64::consts::TAU * (j as f64 + 0.37) / (TABLE_BINS * 4) as f64 - std::f64::consts::PI;
            let f = (psi + std::f64::consts::PI) / std::f64::consts::TAU * TABLE_BINS as f64;
            let (i0, w) = (f.floor() as usize % TABLE_BINS, f.fract());
            let i1 = (i0 + 1) % TABLE_BINS;
            let h = std::f64::consts::TAU / TABLE_BINS as f64;
            let (p0, p1) = (tab[2 * i0].x as f64, tab[2 * i1].x as f64);
            let (m0, m1) = (tab[2 * i0].z as f64 * h, tab[2 * i1].z as f64 * h);
            let (w2, w3) = (w * w, w * w * w);
            let v = (2.0 * w3 - 3.0 * w2 + 1.0) * p0 + (w3 - 2.0 * w2 + w) * m0 + (-2.0 * w3 + 3.0 * w2) * p1 + (w3 - w2) * m1;
            worst = worst.max((v - centre(psi) - fold(psi, t)).abs());
        }
        assert!(worst < 2e-5, "interpolation error {worst} rad");
    }

    #[test]
    fn substorms_ride_in_the_table() {
        let sub = Vec4::new(0.5, 0.3, 2.0, 0.0);
        let tab = line_table(10.0, 0.0, 0.0, sub, Vec4::ZERO);
        let at = |psi: f64| (((psi + std::f64::consts::PI) / std::f64::consts::TAU * TABLE_BINS as f64).round() as usize) % TABLE_BINS;
        let (near, far) = (tab[2 * at(0.5) + 1], tab[2 * at(-2.5) + 1]);
        assert!(near.z > 1.9 && far.z < 0.01, "{near:?} {far:?}");
        assert!((near.x / glow(0.5, 10.0) as f32 - 3.0).abs() < 0.05, "brightness carries the gain");
        assert_eq!(near.w, 0.0, "the other hemisphere has none");
        assert!((substorm_gain(sub, 0.5) - 3.0).abs() < 1e-5);
    }

    #[test]
    fn colours_follow_height_and_air() {
        let earth = air_mix(0.21, 0.78, 1.0);
        let young = air_mix(0.0, 0.8, 0.82);
        let (g, y) = (profile(120.0, 0.2, 0.0, &earth), profile(120.0, 0.2, 0.0, &young));
        assert!(g.y > g.x && g.y > g.z, "green at 120 km: {g:?}");
        assert!(y.z > y.y && y.z > y.x, "blue-violet without oxygen: {y:?}");
        let r = profile(280.0, 0.2, 0.0, &earth);
        assert!(r.x > r.y, "red tops: {r:?}");
        assert!(profile(70.0, 0.2, 1.0, &earth).max_element() < 0.05 && profile(340.0, 1.0, 1.0, &earth).max_element() < 0.02, "nothing at the ends");
        // Harder electrons deepen the hem; the lookup holds both ends.
        assert!(profile(98.0, 0.0, 1.0, &young).z > profile(98.0, 0.0, 0.0, &young).z);
        let lut = colour_lut(&earth, 0.2);
        assert_eq!(lut.len(), 2 * LUT_BINS);
        let i = ((120.0 - LUT_LO_KM) / LUT_STEP_KM) as usize;
        assert!((lut[i].truncate() - profile(LUT_LO_KM + LUT_STEP_KM * i as f32, 0.2, 0.0, &earth)).length() < 1e-6);
        assert!(LUT_LO_KM + LUT_STEP_KM * (LUT_BINS - 1) as f32 >= LAYER_HI_KM);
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
        assert!(s.contains("const AURORA_LUT_N:") && s.contains("const AURORA_TABLE_N:"));
        assert!(!s.contains("SAMPLES") && !s.contains("HALO") && !s.contains("AURORA_GREEN"));
    }

    fn shader_module() -> naga::Module {
        let src = aurora_wesl().replace(
            "import bevy_pbr::render::view_transformations::position_world_to_clip;",
            "fn position_world_to_clip(p: vec3<f32>) -> vec4<f32> { return vec4<f32>(p, 1.0); }",
        );
        assert_eq!(src.matches("const AURORA_TABLE_N:").count(), 1);
        let module = naga::front::wgsl::parse_str(&src).unwrap_or_else(|e| panic!("aurora.wesl: parse error\n{}", e.emit_to_string(&src)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("aurora.wesl: validation error\n{}", e.emit_to_string(&src)));
        module
    }

    #[test]
    fn shader_validates_and_has_both_entry_points() {
        let m = shader_module();
        let names: Vec<&str> = m.entry_points.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"vertex") && names.contains(&"fragment"), "{names:?}");
    }

    #[test]
    fn uniform_matches_wgsl_layout() {
        use bevy::render::render_resource::encase::UniformBuffer;
        use bevy::render::render_resource::ShaderSize;
        let module = shader_module();
        let (members, span) = module
            .types
            .iter()
            .find_map(|(_, ty)| match (&ty.name, &ty.inner) {
                (Some(name), naga::TypeInner::Struct { members, span }) if name == "Aurora" => Some((members, *span)),
                _ => None,
            })
            .expect("struct Aurora in aurora.wesl");
        assert_eq!(span as u64, AuroraUniform::SHADER_SIZE.get(), "WGSL struct Aurora differs from AuroraUniform");
        let mut u = AuroraUniform::new();
        let tags = [1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        u.camera = Vec4::splat(tags[0]);
        u.origin = Vec4::splat(tags[1]);
        u.sun = Vec4::splat(tags[2]);
        u.axis = Vec4::splat(tags[3]);
        u.air = Vec4::splat(tags[4]);
        u.geo = Vec4::splat(tags[5]);
        u.time = Vec4::splat(tags[6]);
        u.tau = Vec4::splat(tags[7]);
        u.tab[2 * TABLE_BINS - 1] = Vec4::splat(11.0);
        u.lut[2 * LUT_BINS - 1] = Vec4::splat(12.0);
        let mut buf = UniformBuffer::new(Vec::<u8>::new());
        buf.write(&u).expect("encode");
        let bytes = buf.into_inner();
        assert_eq!(bytes.len(), span as usize);
        let names = ["camera", "origin", "sun", "axis", "air", "geo", "time", "tau"];
        assert_eq!(members.len(), names.len() + 2, "field count");
        for (i, (m, name)) in members.iter().zip(names).enumerate() {
            assert_eq!(m.name.as_deref(), Some(name));
            let off = m.offset as usize;
            assert_eq!(&bytes[off..off + 4], &tags[i].to_le_bytes(), "field {name} at {off}");
        }
        for (k, (name, n, tag)) in [("tab", 2 * TABLE_BINS, 11.0f32), ("lut", 2 * LUT_BINS, 12.0)].into_iter().enumerate() {
            let m = &members[names.len() + k];
            assert_eq!(m.name.as_deref(), Some(name));
            let last = m.offset as usize + (n - 1) * 16;
            assert_eq!(&bytes[last..last + 4], &tag.to_le_bytes(), "{name}");
        }
    }

    #[test]
    fn strip_mesh_has_six_strips() {
        let mesh = strip_mesh();
        let n = mesh.count_vertices();
        assert_eq!(n, (STRIP_COLS + 1) * (4 * (STRIP_ROWS + 1) + 2 * (RIBBON_ROWS + 1)));
        assert_eq!(mesh.indices().unwrap().len(), STRIP_COLS * (4 * STRIP_ROWS + 2 * RIBBON_ROWS) * 6);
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
