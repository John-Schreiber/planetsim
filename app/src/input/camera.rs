//! The orbit camera (log-altitude zoom, horizon tilt near the ground, home
//! view) and the visual day/night cycle that places the sun.
//!
//! Controls (DESIGN item 25; keys and feel in `assets/controls.toml`):
//! - **Left drag** orbits the globe. Near the ground it turns, by degrees,
//!   into looking around: from `mouselook_from` closeness to the ground the
//!   drag turns the view (heading and pitch about the eye) instead of
//!   moving it, with no mode switch.
//! - **Middle drag** looks around at any height.
//! - **W A R S** (key positions; the owner's Colemak) move forward, left,
//!   back and right along the ground in the direction the view faces, at a
//!   speed that follows altitude. **PageUp/PageDown** climb and descend.
//! - **Home view** (Z, Home) eases back to north up, level, whole globe.
//! - **Focus** (C) flies to the inspected place; **views** (Ctrl+1–4) fly
//!   to a bookmarked view, and Shift+Ctrl+1–4 store the current one (for
//!   this session); **roll** (Ctrl+Q, Ctrl+F: the Q and E positions) tilts
//!   the horizon. All flights ease (`Orbit::flying`); any drag, scroll or
//!   move key takes the camera back.

use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;

use crate::render::globe::Globe;
use crate::{Sun, to_bevy};

/// Floating origin for the globe camera (`docs/layer1-plan.md` §2 Step 2a).
///
/// Rendered world-space coordinates in Bevy are shifted by `-origin` (in planet
/// radii, computed in f64 on the CPU). In globe view (`map.t == 0`), `origin`
/// equals `cam_pos` so the camera sits at `Vec3::ZERO`, eliminating f32 jitter
/// at 1.7 m eye height even on max-radius planets. On the flat map or during
/// the globe↔map blend (`map.t > 0`), `origin` is `DVec3::ZERO`.
#[derive(Resource, Clone, Copy, Debug)]
pub(crate) struct FloatingOrigin {
    /// World-space offset subtracted from planet-centred coordinates (planet radii, Bevy axes).
    pub(crate) origin: bevy::math::DVec3,
    /// Camera position in planet-centred coordinates (planet radii, Bevy axes, f64).
    pub(crate) cam_pos: bevy::math::DVec3,
    /// Reference surface radius `1.0 + cam_ground_radii` under the camera (planet radii, f64).
    pub(crate) surface_r: f64,
}

impl Default for FloatingOrigin {
    fn default() -> Self {
        Self {
            origin: bevy::math::DVec3::ZERO,
            cam_pos: bevy::math::DVec3::new(0.0, 0.0, 1.0 + HOME_ALTITUDE),
            surface_r: 1.0,
        }
    }
}

impl FloatingOrigin {
    /// Where a planet-centred point (planet radii, Bevy axes) is drawn:
    /// shifted by the floating origin. Every gizmo on the planet goes
    /// through this, or it floats off into the sky as the camera moves.
    pub(crate) fn to_drawn(self, planet: Vec3) -> Vec3 {
        (planet.as_dvec3() - self.origin).as_vec3()
    }
}

/// Camera around the globe (radius 1). Zoom is in altitude above the surface
/// and eases toward its target in log space, so each scroll notch moves the
/// same fraction of the way down whether in orbit or skimming the surface.
#[derive(Resource)]
pub(crate) struct Orbit {
    pub(crate) yaw: f64,
    pub(crate) pitch: f64,
    pub(crate) altitude: f64,
    pub(crate) target_altitude: f64,
    pub(crate) spin: bool,
    /// A view the camera is easing to (home, focus, a bookmark); any drag,
    /// scroll or move key cancels.
    pub(crate) flying: Option<View>,
    /// Turn of the horizon about the line of sight, radians.
    pub(crate) roll: f32,
    /// Which way the view faces along the ground, radians clockwise from
    /// north (0: north up, as the globe view always was).
    pub(crate) heading: f32,
    /// Looking up (+) or down (−) from the automatic horizon tilt, radians.
    pub(crate) look_pitch: f32,
    /// Crouching near the ground (0.4 m instead of 1.7 m eye height).
    pub(crate) crouch: bool,
}

/// The starting view: tilted a little north, the whole globe in frame.
pub(crate) const HOME_PITCH: f64 = 0.3;

pub(crate) const HOME_ALTITUDE: f64 = 2.9;

/// Standing eye height above the ground limit surface (metres, L1-2c).
pub(crate) const EYE_HEIGHT_M: f64 = 1.7;

/// Crouched eye height above the ground limit surface (metres, L1-2c).
pub(crate) const CROUCH_HEIGHT_M: f64 = 0.4;

/// Lowest camera altitude on an Earth-radius planet (crouch height, 0.4 m).
pub(crate) const MIN_ALTITUDE: f64 = CROUCH_HEIGHT_M / 6_371_000.0;

/// Former 25 km close-up altitude floor (retained for legacy bench views).
pub(crate) const LEGACY_LOW_ALTITUDE: f64 = 0.004;

pub(crate) const MAX_ALTITUDE: f64 = 7.0;

/// Eye-height altitude in planet radii for a world of `radius_m`.
#[inline]
#[allow(dead_code)]
pub(crate) fn eye_altitude_radii(radius_m: f64) -> f64 {
    EYE_HEIGHT_M / radius_m.max(1e5)
}

/// Crouch-height altitude in planet radii for a world of `radius_m`.
#[inline]
#[allow(dead_code)]
pub(crate) fn crouch_altitude_radii(radius_m: f64) -> f64 {
    CROUCH_HEIGHT_M / radius_m.max(1e5)
}

/// Altitudes over which the view changes from globe to close-up.
pub(crate) const GLOBE_ALTITUDE: f64 = 2.0;

pub(crate) const CLOSE_ALTITUDE: f64 = 0.03;

/// `app/assets/relief.toml`: the relief exaggeration.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReliefConfig {
    format: u32,
    /// The scale at start and the keys' range.
    pub(crate) default: f32,
    pub(crate) min: f32,
    pub(crate) max: f32,
    /// Factor per key press.
    pub(crate) step: f32,
    /// How much more slopes shade under an overhead sun (globe.wgsl), the
    /// default of `Exaggeration::overhead_contrast`.
    pub(crate) overhead_slope_contrast: f32,
    /// The most the fragment bump tilts a normal (rise over run, smooth cap); `globe.wgsl`.
    pub(crate) bump_slope_cap: f32,
    /// Drawn bedrock colour: mix with land cells within this many km (0: off).
    pub(crate) bedrock_blend_km: f64,
    /// Drawn bedrock colour: width of the ramp at each rock threshold (0: hard).
    pub(crate) bedrock_softness: f64,
    /// Where two rocks meet: the width of the large patches and of the small ones at their edges, km, and how much of
    /// the rocks' difference shows (0: the plain blend); see `relief.toml`.
    pub(crate) rock_patch_km: f32,
    pub(crate) rock_patch_fine_km: f32,
    pub(crate) rock_patch_contrast: f32,
    /// Snow rules (see `relief.toml`).
    pub(crate) snow_cold_none_c: f32,
    pub(crate) snow_cold_full_c: f32,
    pub(crate) snow_line_lo: f32,
    pub(crate) snow_line_hi: f32,
    pub(crate) snow_slope_lo: f32,
    pub(crate) snow_slope_hi: f32,
    pub(crate) snow_edge: f32,
    /// Share of the sun's specular the land shows, by what covers it (see `relief.toml`).
    pub(crate) sheen_plant: f32,
    pub(crate) sheen_dry: f32,
    pub(crate) sheen_wet: f32,
    pub(crate) sheen_wet_from: f32,
    pub(crate) sheen_snow: f32,
    pub(crate) sheen_sea_ice: f32,
    /// The sea ice's edge and plates (see `relief.toml`).
    pub(crate) sea_ice_edge_c: f32,
    pub(crate) sea_ice_smooth: u32,
    pub(crate) sea_ice_pack_km: f32,
    pub(crate) sea_ice_floe_km: f32,
    /// How far plant cover is muted toward straw at the same lightness, and the share of it on wet or wooded ground, 0-1.
    pub(crate) plant_mute: f32,
    pub(crate) plant_mute_wet: f32,
    pub(crate) plant_mesh_mute: f32,
}

/// The relief settings, read once.
pub(crate) fn relief_config() -> &'static ReliefConfig {
    static CONFIG: std::sync::OnceLock<ReliefConfig> = std::sync::OnceLock::new();
    CONFIG.get_or_init(|| {
        let file = sim_core::data_file!("assets", "relief.toml");
        let cfg: ReliefConfig = sim_core::data::load_core_table(&file).unwrap_or_else(|e| panic!("relief.toml: {e}"));
        let range = cfg.min >= 1.0 && cfg.min <= cfg.default && cfg.default <= cfg.max;
        assert!(
            cfg.format == 2 && cfg.step > 1.0 && range && cfg.overhead_slope_contrast >= 0.0 && cfg.bump_slope_cap > 0.0
                && cfg.bedrock_blend_km >= 0.0
                && cfg.bedrock_softness >= 0.0
                && cfg.rock_patch_fine_km > 0.0
                && cfg.rock_patch_fine_km <= cfg.rock_patch_km
                && (0.0..=1.0).contains(&cfg.rock_patch_contrast)
                && cfg.snow_cold_full_c < cfg.snow_cold_none_c
                && cfg.snow_line_lo < cfg.snow_line_hi
                && cfg.snow_slope_lo < cfg.snow_slope_hi
                && cfg.snow_edge >= 0.0
                && [cfg.sheen_plant, cfg.sheen_dry, cfg.sheen_wet, cfg.sheen_snow, cfg.sheen_sea_ice, cfg.plant_mute, cfg.plant_mute_wet, cfg.plant_mesh_mute].iter().all(|s| (0.0..=1.0).contains(s))
                && (0.0..1.0).contains(&cfg.sheen_wet_from)
                && cfg.sea_ice_edge_c > 0.0
                && cfg.sea_ice_smooth <= 16
                && cfg.sea_ice_floe_km > 0.0
                && cfg.sea_ice_floe_km <= cfg.sea_ice_pack_km,
            "relief.toml: format 2, step > 1, 1 <= min <= default <= max, sheens and plant_mute 0-1, sea_ice_edge_c > 0, sea_ice_smooth <= 16, 0 < floe <= pack km"
        );
        cfg
    })
}

/// Sun height above the local horizon close up, without day and night:
/// low, for long shadows that read the relief.
const LOW_SUN_DEG: f32 = 16.0;

/// Ambient light without day and night: from orbit, and close up (lower,
/// so shaded slopes go properly dark).
const AMBIENT_FAR: f32 = 0.3;
const AMBIENT_CLOSE: f32 = 0.1;

/// Vertical field of view: a long lens far out, so the planet looks large
/// and distant, widening near the ground for a sense of space.
const FOV_FAR: f32 = 0.70;
const FOV_NEAR: f32 = 1.0;

/// How fast a flung globe slows after the drag ends, per second, and how
/// quickly the fling follows the hand while dragging.
const FLING_DECAY: f32 = 2.2;
const FLING_FOLLOW: f32 = 18.0;
/// Zoom and home-view easing rates, per second: unhurried, so the planet
/// feels heavy rather than snappy.
const ZOOM_EASE: f32 = 4.0;
const HOME_EASE: f32 = 3.0;

/// Where the camera is over the globe and which way it looks: what a
/// flight eases to and a bookmark keeps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    pub(crate) yaw: f64,
    pub(crate) pitch: f64,
    pub(crate) altitude: f64,
    pub(crate) heading: f32,
    pub(crate) look_pitch: f32,
    pub(crate) roll: f32,
}

/// 0 at globe view, 1 close to the surface.
fn closeness_at(altitude: f64) -> f32 {
    let t = (GLOBE_ALTITUDE / altitude.max(1e-12)).ln() / (GLOBE_ALTITUDE / CLOSE_ALTITUDE).ln();
    (t as f32).clamp(0.0, 1.0)
}

/// The automatic tilt toward the horizon at this altitude, radians.
fn auto_tilt(altitude: f64) -> f32 {
    1.2 * closeness_at(altitude).powf(1.5)
}

/// How far the view tilts up from straight down, radians: to the zenith on
/// the globe, at any height; short of horizontal on the flat map (`map_t` >
/// 0), which has no sky.
fn max_tilt(map_t: f32) -> f32 {
    if map_t > 0.0 { 1.55 } else { std::f32::consts::PI }
}

/// An angle in −π..π.
fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// An f64 angle in −π..π.
fn wrap_f64(a: f64) -> f64 {
    (a + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI
}

/// Yaw and pitch that put the camera over this (Bevy) direction.
fn yaw_pitch(d: Vec3) -> (f64, f64) {
    ((d.x as f64).atan2(d.z as f64), (d.y as f64).clamp(-1.0, 1.0).asin().clamp(-1.55, 1.55))
}

/// The camera's frame over (yaw, pitch) in double precision: outward, north and east.
pub(crate) fn frame_f64(yaw: f64, pitch: f64) -> (bevy::math::DVec3, bevy::math::DVec3, bevy::math::DVec3) {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let out = bevy::math::DVec3::new(sy * cp, sp, cy * cp);
    let north = bevy::math::DVec3::new(-sy * sp, cp, -cy * sp);
    let east = north.cross(out);
    (out, north, east)
}

/// The camera's frame over (yaw, pitch): outward, north and east.
fn frame(yaw: f64, pitch: f64) -> (Vec3, Vec3, Vec3) {
    let (out, north, east) = frame_f64(yaw, pitch);
    (out.as_vec3(), north.as_vec3(), east.as_vec3())
}

/// A view from `altitude` facing along `heading` with the ground at `dir`
/// (a Bevy direction) in the middle of the screen. The view looks ahead by
/// the automatic tilt, so the camera stands back from the place by the
/// angle (at the globe's centre) where its line of sight meets the ground.
/// Heading is measured where the camera stands, so a few passes settle it.
pub(crate) fn view_of(dir: Vec3, altitude: f64, heading: f32) -> View {
    let tilt = auto_tilt(altitude) as f64;
    let r = 1.0 + altitude;
    let (st, ct) = tilt.sin_cos();
    let t = r * ct - (1.0 - r * r * st * st).max(0.0).sqrt();
    let back = (t * st).atan2(r - t * ct);
    let mut cam = dir;
    for _ in 0..4 {
        let (yaw, pitch) = yaw_pitch(cam);
        let (_, north, east) = frame(yaw, pitch);
        let ahead = north * heading.cos() + east * heading.sin();
        let along = (ahead - dir * ahead.dot(dir)).normalize_or_zero();
        cam = (dir * (back.cos() as f32) - along * (back.sin() as f32)).normalize();
    }
    let (yaw, pitch) = yaw_pitch(cam);
    View { yaw, pitch, altitude, heading, look_pitch: 0.0, roll: 0.0 }
}

impl Orbit {
    /// 0 at globe view, 1 close to the surface.
    fn closeness(&self) -> f32 {
        closeness_at(self.altitude)
    }

    /// The current view (at the altitude the zoom is heading for).
    pub(crate) fn view(&self) -> View {
        View {
            yaw: self.yaw,
            pitch: self.pitch,
            altitude: self.target_altitude,
            heading: self.heading,
            look_pitch: self.look_pitch,
            roll: self.roll,
        }
    }

    /// North up, level, the whole globe, over the longitude you are at.
    pub(crate) fn home(&self) -> View {
        View { yaw: self.yaw, pitch: HOME_PITCH, altitude: HOME_ALTITUDE, heading: 0.0, look_pitch: 0.0, roll: 0.0 }
    }
}

/// Focus, bookmarked views, walk/eye toggle, crouch and roll (DESIGN item 25,
/// L1-2c). Runs before `orbit_camera`, which eases toward `Orbit::flying`.
pub(crate) fn camera_keys(
    mut orbit: ResMut<Orbit>,
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    globe: Res<Globe>,
    inspecting: Res<crate::ui::inspect::Inspecting>,
    link: Res<crate::sim_bridge::simthread::Link>,
    mut views: Local<[Option<View>; 4]>,
) {
    use crate::input::keys::{Action as A, held, just, key_label, shift};
    let feel = crate::input::keys::camera();
    let radius_m = (globe.radius_m as f64).max(1e5);
    let eye_alt = feel.eye_height_m as f64 / radius_m;
    let crouch_alt = feel.crouch_height_m as f64 / radius_m;
    let notice = |m: String| {
        let _ = link.tx.send(crate::sim_bridge::simthread::Command::Notice(m));
    };
    if just(A::WalkEye, &keys) {
        orbit.flying = None;
        orbit.spin = false;
        let alt_m = orbit.target_altitude * radius_m;
        if alt_m <= 10.0 {
            orbit.crouch = false;
            orbit.target_altitude = (100.0 / radius_m).clamp(crouch_alt, MAX_ALTITUDE);
        } else {
            orbit.crouch = false;
            orbit.target_altitude = eye_alt;
        }
    }
    if just(A::Crouch, &keys) {
        orbit.flying = None;
        orbit.spin = false;
        orbit.crouch = !orbit.crouch;
        orbit.target_altitude = if orbit.crouch { crouch_alt } else { eye_alt };
    }
    let roll = held(A::RollRight, &keys) as i32 - held(A::RollLeft, &keys) as i32;
    if roll != 0 {
        orbit.flying = None;
        orbit.roll = wrap(orbit.roll + roll as f32 * feel.roll_rate * time.delta_secs());
    }
    if just(A::Focus, &keys) {
        match inspecting.0 {
            Some(dir) => {
                let altitude = orbit.target_altitude.min(feel.focus_altitude as f64);
                let heading = orbit.heading;
                orbit.flying = Some(view_of(dir, altitude, heading));
            }
            None => notice(format!("Click a place first; {} then flies to it", key_label(A::Focus))),
        }
    }
    for (i, a) in [A::View1, A::View2, A::View3, A::View4].into_iter().enumerate() {
        if !just(a, &keys) {
            continue;
        }
        if shift(&keys) {
            views[i] = Some(orbit.view());
            notice(format!("View {} stored ({} goes back to it)", i + 1, key_label(a)));
        } else if let Some(v) = views[i] {
            orbit.flying = Some(v);
        } else {
            notice(format!("No view {} yet: Shift+{} stores one", i + 1, key_label(a)));
        }
    }
}

/// Ambient light at this zoom (day and night off): lower toward the
/// ground, so the low sun's shading reads strongly.
pub(crate) fn lit_ambient(orbit: &Orbit) -> f32 {
    let t = orbit.closeness();
    AMBIENT_FAR + (AMBIENT_CLOSE - AMBIENT_FAR) * t * t
}

/// Compute the reference ground radius (`1 + ground_center`) and a safe camera
/// radius (`eye_r >= surface_r + altitude`) that never clips into the rendered
/// terrain or lets the near-clip plane corners intersect steep (including
/// exaggerated) slopes, concave troughs, or cliff bases.
///
/// On flat and moderately sloped ground (`|∇h_shown| <= ~1.7`) this returns
/// the exact nominal `1 + ground_center + altitude` (preserving 1.7 m eye /
/// 0.4 m crouch height). On steeper slopes or sharp relief steps it lifts the
/// eye smoothly so perpendicular clearance stays at least
/// `max(0.5 * altitude, 3 * near_corner_r)`.
#[allow(clippy::too_many_arguments)]
fn safe_eye_radius(
    out64: bevy::math::DVec3,
    north64: bevy::math::DVec3,
    east64: bevy::math::DVec3,
    ahead64: bevy::math::DVec3,
    altitude: f64,
    near: f64,
    fov_y: f64,
    aspect: f64,
    finest_vs: f64,
    ground_at: impl Fn(bevy::math::DVec3) -> f64,
) -> (f64, f64) {
    let ground_center = ground_at(out64);
    let surface_r = 1.0 + ground_center;
    let nominal_eye_r = surface_r + altitude;
    // Far from the surface (> ~320 km on Earth), radial altitude dominates.
    if altitude >= 0.05 {
        return (surface_r, nominal_eye_r);
    }
    let tan_half_y = (fov_y * 0.5).tan();
    let near_corner_r = near * (1.0 + tan_half_y * tan_half_y * (1.0 + aspect * aspect)).sqrt();
    let min_perp = (altitude * 0.5).max(near_corner_r * 3.0);
    let min_ring_clear = (altitude * 0.25).max(near_corner_r * 3.0);
    let probe_r = (altitude * 0.4).max(near_corner_r * 3.0).max(finest_vs * 1.5);

    let h_pn = ground_at((out64 + north64 * probe_r).normalize());
    let h_mn = ground_at((out64 - north64 * probe_r).normalize());
    let h_pe = ground_at((out64 + east64 * probe_r).normalize());
    let h_me = ground_at((out64 - east64 * probe_r).normalize());
    let h_ring_max = ground_center.max(h_pn).max(h_mn).max(h_pe).max(h_me);

    let gn = (h_pn - h_mn) / (2.0 * probe_r);
    let ge = (h_pe - h_me) / (2.0 * probe_r);
    let slope_central = (gn * gn + ge * ge).sqrt();
    let slope_up = (h_ring_max - ground_center).max(0.0) / probe_r;
    let eff_slope = slope_central.max(slope_up);

    let alt_slope = min_perp * (1.0 + eff_slope * eff_slope).sqrt();
    let r_ring = 1.0 + h_ring_max + min_ring_clear;

    let near_probe = (near_corner_r * 3.0).max(finest_vs * 1.5);
    let h_ahead = ground_at((out64 + ahead64 * near_probe).normalize());
    let r_ahead = 1.0 + h_ahead + min_ring_clear;

    let eye_r = nominal_eye_r.max(surface_r + alt_slope).max(r_ring).max(r_ahead);
    (surface_r, eye_r)
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn orbit_camera(
    mut orbit: ResMut<Orbit>,
    mut floating_origin: ResMut<FloatingOrigin>,
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time>,
    globe: Res<Globe>,
    day: Res<DayNight>,
    map: Res<crate::input::mapview::MapView>,
    grab: Res<crate::ui::windows::UiGrab>,
    mut camera: Query<(&mut Transform, &mut Projection), (With<Camera3d>, Without<Sun>)>,
    mut sun: Query<&mut Transform, (With<Sun>, Without<Camera3d>)>,
    // The drag's velocity (yaw, pitch per second), carried on after release.
    mut fling: Local<bevy::math::DVec2>,
) {
    let dt = time.delta_secs();
    let dt64 = dt as f64;
    // Pan speed follows altitude, so a drag moves the ground under the cursor
    // about the same amount at any zoom.
    let pan = 0.005 * orbit.altitude.clamp(0.02, 1.0);
    // A press that began on a window, or the wheel over one, belongs to the
    // UI (`windows.rs`).
    let dragging = buttons.pressed(MouseButton::Left) && !grab.pressed;
    let looking = buttons.pressed(MouseButton::Middle) && !grab.pressed;
    let wheel = if grab.hovering { 0.0 } else { scroll.delta.y };
    let feel = crate::input::keys::camera();
    use crate::input::keys::{Action as A, held};
    // W A R S: forward, left, back, right, relative to the heading.
    let walk = Vec2::new(
        (held(A::MoveRight, &keys) as i32 - held(A::MoveLeft, &keys) as i32) as f32,
        (held(A::MoveForward, &keys) as i32 - held(A::MoveBack, &keys) as i32) as f32,
    );
    let climb = held(A::AltitudeUp, &keys) as i32 - held(A::AltitudeDown, &keys) as i32;
    if dragging || looking || wheel != 0.0 || walk != Vec2::ZERO || climb != 0 {
        orbit.flying = None;
    }
    if let Some(v) = orbit.flying {
        // Ease every part of the view toward the target, angles the short
        // way round; the zoom eases on its own below.
        *fling = bevy::math::DVec2::ZERO;
        let ease = 1.0 - (-dt * HOME_EASE).exp();
        let ease64 = ease as f64;
        let dyaw = wrap_f64(v.yaw - orbit.yaw);
        let dpitch = v.pitch - orbit.pitch;
        let dhead = wrap(v.heading - orbit.heading);
        let dlp = v.look_pitch - orbit.look_pitch;
        let droll = wrap(v.roll - orbit.roll);
        orbit.yaw += dyaw * ease64;
        orbit.pitch += dpitch * ease64;
        orbit.heading += dhead * ease;
        orbit.look_pitch += dlp * ease;
        orbit.roll += droll * ease;
        orbit.target_altitude = v.altitude;
        if dyaw.abs() < 1e-3
            && dpitch.abs() < 1e-3
            && dhead.abs() < 1e-3
            && dlp.abs() < 1e-3
            && droll.abs() < 1e-3
            && (orbit.altitude / v.altitude - 1.0).abs() < 1e-3
        {
            orbit.flying = None;
        }
    }
    // Near the ground, left drag looks around instead of orbiting.
    let c = orbit.closeness();
    let look_share = if looking {
        1.0
    } else if dragging {
        crate::util::math::smoothstep(feel.mouselook_from, 1.0, c)
    } else {
        0.0
    };
    if (dragging || looking) && look_share > 0.0 {
        let y = if feel.invert_y { -1.0 } else { 1.0 };
        orbit.heading += motion.delta.x * feel.look_sensitivity * look_share;
        // Limited by where the view ends up, so dragging past the end
        // doesn't wind up an angle that must be dragged back first.
        let auto = auto_tilt(orbit.altitude);
        orbit.look_pitch = (orbit.look_pitch + y * -motion.delta.y * feel.look_sensitivity * look_share).clamp(-auto, max_tilt(map.t) - auto);
    }
    let radius_m = (globe.radius_m as f64).max(1e5);
    let min_alt = feel.crouch_height_m as f64 / radius_m;
    // Ground motion in the view's frame (x right, y forward) to the
    // globe's (yaw east, pitch north). Near the ground, W A R S walks at human
    // pace (Shift: 3× brisk) over the Rust limit-surface twin.
    let (sh, ch) = (orbit.heading as f64).sin_cos();
    let to_globe = |m: bevy::math::DVec2| bevy::math::DVec2::new(m.x * ch + m.y * sh, -m.x * sh + m.y * ch);
    if walk != Vec2::ZERO {
        let alt_m = orbit.altitude * radius_m;
        let walk_m_s = feel.walk_speed_m_s as f64 * if crate::input::keys::shift(&keys) { 3.0 } else { 1.0 };
        let ground_speed = walk_m_s / radius_m;
        let orbit_speed = feel.move_speed as f64 * orbit.altitude.min(1.0);
        // Smooth blend from human walking pace (<= 20 m) to altitude-scaled flight.
        let blend = ((alt_m - 10.0) / 30.0).clamp(0.0, 1.0);
        let speed = (ground_speed + (orbit_speed - ground_speed) * blend) * dt64;
        let wn = walk.normalize();
        let m = to_globe(bevy::math::DVec2::new(wn.x as f64, wn.y as f64) * speed);
        orbit.yaw += m.x / orbit.pitch.cos().max(0.05);
        orbit.pitch = (orbit.pitch + m.y).clamp(-1.55, 1.55);
    }
    if climb != 0 {
        orbit.target_altitude = (orbit.target_altitude * (climb as f64 * feel.altitude_rate as f64 * dt64).exp()).clamp(min_alt, MAX_ALTITUDE);
        if orbit.target_altitude * radius_m > feel.eye_height_m as f64 * 1.1 {
            orbit.crouch = false;
        }
    }
    if dragging && look_share < 1.0 {
        let step = to_globe(bevy::math::DVec2::new(-(motion.delta.x as f64) * pan, motion.delta.y as f64 * pan) * (1.0 - look_share as f64));
        orbit.yaw += step.x;
        orbit.pitch = (orbit.pitch + step.y).clamp(-1.55, 1.55);
        if dt64 > 0.0 {
            let follow = 1.0 - (-dt64 * FLING_FOLLOW as f64).exp();
            *fling = fling.lerp(step / dt64, follow);
        }
    } else if fling.length() > 1e-3 {
        // Let go mid-drag and the globe coasts to a stop.
        orbit.yaw += fling.x * dt64;
        orbit.pitch = (orbit.pitch + fling.y * dt64).clamp(-1.55, 1.55);
        *fling *= (-dt64 * FLING_DECAY as f64).exp();
    } else if orbit.spin && !map.on && orbit.flying.is_none() {
        orbit.yaw += dt64 * 0.05 * orbit.altitude.min(1.0);
    }
    if wheel != 0.0 {
        orbit.target_altitude =
            (orbit.target_altitude * (-(wheel as f64) * 0.18).exp()).clamp(min_alt, MAX_ALTITUDE);
        if orbit.target_altitude * radius_m > feel.eye_height_m as f64 * 1.1 {
            orbit.crouch = false;
        }
    }
    // Ease toward the target in log space.
    let ease = 1.0 - (-dt64 * ZOOM_EASE as f64).exp();
    orbit.altitude = (orbit.altitude.ln() + (orbit.target_altitude.ln() - orbit.altitude.ln()) * ease).exp();
    // Time slows as you zoom in (see `crate::sim_bridge::simthread::view_time`).
    crate::sim_bridge::simthread::VIEW_TIME.store(crate::sim_bridge::simthread::view_time(orbit.altitude as f32).to_bits(), std::sync::atomic::Ordering::Relaxed);

    let (out64, north64, east64) = frame_f64(orbit.yaw, orbit.pitch);
    let out = out64.as_vec3();
    let (sh_h, ch_h) = (orbit.heading as f64).sin_cos();
    let ahead64 = north64 * ch_h + east64 * sh_h;
    let ahead = ahead64.as_vec3();

    // Near plane scales smoothly down to ~3 cm at 1.7 m eye height.
    let near = (orbit.altitude * 0.02).clamp(1e-8, 0.1);
    let globe_fov = FOV_FAR + (FOV_NEAR - FOV_FAR) * orbit.closeness();
    let aspect = camera
        .single()
        .ok()
        .and_then(|(_, p)| match p {
            Projection::Perspective(p) => Some(p.aspect_ratio),
            _ => None,
        })
        .unwrap_or(16.0 / 9.0) as f64;

    // Altitude is above the rendered CDLOD terrain surface (L1-2c/2d): take the
    // max over the limit surface, the finest CDLOD leaf spacing, and the active
    // tile spacing at this altitude, then enforce slope & near-plane clearance
    // so steep exaggerated slopes or cliff bases never clip through the camera.
    let finest_lvl = crate::render::tiles::max_level_for_radius(globe.radius_m);
    let finest_vs = std::f32::consts::FRAC_PI_2
        / ((1u64 << finest_lvl) as f32 * crate::render::tiles::TILE_QUADS as f32);
    let active_vs = ((orbit.altitude as f32) / 247.0).clamp(finest_vs, 0.05);
    let exag_over_r = globe.shown_exaggeration as f64 / globe.radius_m as f64;
    let ground_at = |dir: bevy::math::DVec3| -> f64 {
        let g_lim = globe.limit_height_radii_at(dir);
        let g_finest = exag_over_r * globe.surface_height_m_at_f64(dir, finest_vs) as f64;
        let mut g = g_lim.max(g_finest);
        if active_vs > finest_vs * 1.1 {
            let g_active = exag_over_r * globe.surface_height_m_at_f64(dir, active_vs) as f64;
            g = g.max(g_active);
        }
        g
    };
    let (surface_r, eye_r) = safe_eye_radius(
        out64,
        north64,
        east64,
        ahead64,
        orbit.altitude,
        near,
        globe_fov as f64,
        aspect,
        finest_vs as f64,
        ground_at,
    );
    let ground64 = surface_r - 1.0;
    let eye64 = out64 * eye_r;
    let use_floating = map.t == 0.0;
    floating_origin.cam_pos = eye64;
    floating_origin.surface_r = surface_r;
    floating_origin.origin = if use_floating { eye64 } else { bevy::math::DVec3::ZERO };

    // Close to the ground the view tilts up toward the horizon by itself,
    // facing `heading`; looking around goes on up to the zenith at any height.
    let tilt = (auto_tilt(orbit.altitude) + orbit.look_pitch).clamp(0.0, max_tilt(map.t));
    let look = -out * tilt.cos() + ahead * tilt.sin();
    let up = Quat::from_axis_angle(look, orbit.roll) * (ahead * tilt.cos() + out * tilt.sin());
    if let Ok((mut t, mut projection)) = camera.single_mut() {
        let eye_world = if use_floating { Vec3::ZERO } else { eye64.as_vec3() };
        let globe_view = Transform::from_translation(eye_world).looking_to(look, up);
        *t = if map.t > 0.0 {
            // Straight down on the map, over the longitude and latitude the
            // globe camera was looking at.
            let (lon, lat) = crate::input::mapview::map_view_center(&orbit, aspect as f32);
            let height = crate::input::mapview::map_distance(orbit.altitude as f32) + ground64 as f32;
            let map_view = Transform::from_xyz(lon, lat, height).looking_to(Vec3::NEG_Z, Vec3::Y);
            Transform {
                translation: globe_view.translation.lerp(map_view.translation, map.t),
                rotation: globe_view.rotation.slerp(map_view.rotation, map.t),
                scale: Vec3::ONE,
            }
        } else {
            globe_view
        };
        if let Projection::Perspective(p) = projection.as_mut() {
            p.near = near as f32;
            // The map keeps Bevy's default lens, which its framing assumes.
            p.fov = globe_fov + (std::f32::consts::FRAC_PI_4 - globe_fov) * map.t.clamp(0.0, 1.0);
        }
    }
    // Day/night: the sun stays put and the planet turns under it. Otherwise
    // light comes from over the viewer's shoulder so the visible side is lit.
    // Near the ground the light swings down to a low sun from the upper left
    // of the view (about 25° above the local horizon), so relief casts
    // light and shade instead of the flat look of light from overhead.
    let from = if day.on {
        day.sun_dir()
    } else {
        let rot = Quat::from_rotation_y(orbit.yaw as f32) * Quat::from_rotation_x(-(orbit.pitch as f32));
        let shoulder = (rot * Vec3::new(0.6, 0.5, 1.0)).normalize();
        let up = (rot * Vec3::Z).normalize();
        let side = (rot * Vec3::new(-0.6, 0.8, 0.0)).normalize();
        let el = LOW_SUN_DEG.to_radians();
        let low = (up * el.sin() + side * el.cos()).normalize();
        let t = orbit.closeness();
        shoulder.lerp(low, t * t).normalize()
    };
    if let Ok(mut t) = sun.single_mut() {
        *t = Transform::from_translation(from).looking_at(Vec3::ZERO, if from.cross(Vec3::Y).length() > 1e-3 { Vec3::Y } else { Vec3::X });
    }
}

/// A visual day and year. The simulation's steps are 100 kyr, so this cycle
/// is for looking at the planet, not part of the physics: the sun sweeps
/// round once per `day_seconds`, and its latitude swings through ±obliquity
/// once per `year_days` days.
#[derive(Resource)]
pub(crate) struct DayNight {
    pub(crate) on: bool,
    /// Sun longitude in the planet frame, radians.
    pub(crate) hour_angle: f32,
    /// Year phase, radians.
    pub(crate) season: f32,
    pub(crate) day_seconds: f32,
    pub(crate) year_days: f32,
    pub(crate) obliquity_deg: f32,
    /// −1 for retrograde spin.
    pub(crate) spin: f32,
    /// A sun held in place (Bevy direction), for the frame bench's dusk
    /// views; `None` lets the day run.
    pub(crate) fixed: Option<Vec3>,
}

impl Default for DayNight {
    fn default() -> Self {
        // The sun starts ahead and to the right of the home view, so the
        // first look is a lit planet with its day–night line in sight; a
        // four-minute day keeps it from spinning like a toy.
        DayNight {
            on: true,
            hour_angle: 0.35,
            season: 0.0,
            day_seconds: 240.0,
            year_days: 8.0,
            obliquity_deg: 23.44,
            spin: 1.0,
            fixed: None,
        }
    }
}

impl DayNight {
    /// Direction toward the sun, Bevy world coordinates.
    fn sun_dir(&self) -> Vec3 {
        if let Some(d) = self.fixed {
            return d;
        }
        let dec = self.obliquity_deg.to_radians() * self.season.sin();
        let (c, s) = (dec.cos() as f64, dec.sin() as f64);
        let h = self.hour_angle as f64;
        to_bevy([c * h.cos(), c * h.sin(), s])
    }
}

pub(crate) fn advance_day(mut day: ResMut<DayNight>, time: Res<Time>, mut ambient: ResMut<GlobalAmbientLight>) {
    let dt = time.delta_secs();
    let turn = std::f32::consts::TAU * dt / day.day_seconds.max(1e-3);
    // A prograde planet turns east, so its sun moves west.
    day.hour_angle = (day.hour_angle - day.spin * turn).rem_euclid(std::f32::consts::TAU);
    day.season = (day.season + turn / day.year_days.max(1e-3)).rem_euclid(std::f32::consts::TAU);
    // Night is dim and bluish but still readable.
    let (color, brightness) =
        if day.on { (Color::srgb(0.55, 0.65, 1.0), 25.0) } else { (Color::WHITE, 80.0) };
    if ambient.brightness != brightness {
        ambient.brightness = brightness;
        ambient.color = color;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The view reaches the zenith from orbit and from the ground, and stays
    /// below horizontal on the flat map.
    #[test]
    fn the_view_tilts_above_horizontal_at_any_height() {
        use std::f32::consts::{FRAC_PI_2, PI};
        for altitude in [HOME_ALTITUDE, 0.03, 1e-4, 1.7 / 6.371e6] {
            let auto = auto_tilt(altitude);
            let highest = auto + (max_tilt(0.0) - auto);
            assert!((highest - PI).abs() < 1e-5, "{altitude}: {highest}");
            assert!(auto < max_tilt(1.0));
        }
        assert!(max_tilt(1.0) < FRAC_PI_2);
    }

    /// A point on the ground is drawn where it is seen from the camera, at
    /// the globe view (origin zero) and with the origin at the eye.
    #[test]
    fn drawn_points_follow_the_floating_origin() {
        let p = Vec3::new(0.0, 0.6, 0.8);
        let mut o = FloatingOrigin::default();
        assert_eq!(o.to_drawn(p), p);
        o.origin = bevy::math::DVec3::new(0.0, 0.0, 1.03);
        assert!((o.to_drawn(p) - Vec3::new(0.0, 0.6, -0.23)).length() < 1e-6);
    }

    /// Every file that draws gizmos handles the floating origin; rivers and
    /// the inspect and range rings once didn't, and hung in the sky.
    #[test]
    fn gizmo_drawing_handles_the_floating_origin() {
        fn walk(dir: &std::path::Path, missing: &mut Vec<String>, found: &mut usize) {
            for e in std::fs::read_dir(dir).unwrap() {
                let path = e.unwrap().path();
                if path.is_dir() {
                    walk(&path, missing, found);
                } else if path.extension().is_some_and(|x| x == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    // Spelled in two parts so this file doesn't match itself.
                    if text.contains(concat!("gizmos", ".")) {
                        *found += 1;
                        if !text.contains("to_drawn(") && !text.contains("floating_origin.origin") {
                            missing.push(path.display().to_string());
                        }
                    }
                }
            }
        }
        let (mut missing, mut found) = (Vec::new(), 0);
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut missing, &mut found);
        assert!(found >= 4, "found only {found} files drawing gizmos");
        assert!(missing.is_empty(), "gizmos drawn without the floating origin: {missing:?}");
    }

    /// Where the middle of the screen meets the globe for a view (ignoring
    /// relief), as `orbit_camera` places the camera.
    fn centre(v: &View) -> Vec3 {
        let (out, north, east) = frame(v.yaw, v.pitch);
        let ahead = north * v.heading.cos() + east * v.heading.sin();
        let tilt = (auto_tilt(v.altitude) + v.look_pitch).clamp(0.0, 1.55);
        let look = -out * tilt.cos() + ahead * tilt.sin();
        let eye = out * (1.0 + v.altitude as f32);
        // Nearest hit of eye + t·look on the unit sphere.
        let b = eye.dot(look);
        let t = -b - (b * b - eye.length_squared() + 1.0).sqrt();
        (eye + look * t).normalize()
    }

    #[test]
    fn focus_puts_the_place_mid_screen() {
        let dir = Vec3::new(0.3, 0.5, 0.8).normalize();
        for (altitude, heading) in [(2.5, 0.0), (0.15, 0.0), (0.15, 2.0), (0.02, -1.0)] {
            let v = view_of(dir, altitude, heading);
            let off = centre(&v).angle_between(dir);
            // Within a few percent of the ground the screen spans.
            assert!(off < 0.03 * (altitude as f32).min(1.0) + 1e-3, "altitude {altitude} heading {heading}: {off} rad off");
        }
    }

    #[test]
    fn safe_eye_radius_preserves_flat_height_and_clears_steep_slopes() {
        let radius_m = 6_371_000.0;
        let (out, north, east) = frame_f64(0.3, 0.4);
        let finest_vs = 0.3 / radius_m;
        let fov = FOV_NEAR as f64;
        let aspect = 16.0 / 9.0;

        // Flat ground: exact nominal 1.7 m standing and 0.4 m crouch height.
        for alt_m in [EYE_HEIGHT_M, CROUCH_HEIGHT_M] {
            let alt = alt_m / radius_m;
            let near = (alt * 0.02).clamp(1e-8, 0.1);
            let (surf_r, eye_r) = safe_eye_radius(out, north, east, north, alt, near, fov, aspect, finest_vs, |_| 0.005);
            assert!((surf_r - 1.005).abs() < 1e-12);
            assert!(((eye_r - surf_r) - alt).abs() * radius_m < 1e-6, "flat alt {alt_m} m shifted");
        }

        // Steep 15x-exaggerated mountain slope (e.g. slope = 8.0 => ~83 deg):
        // perpendicular distance from eye to the slope must comfortably clear
        // the near-clip plane corners even when crouched at 0.4 m.
        for slope in [2.0, 5.0, 8.0, 12.0] {
            for alt_m in [EYE_HEIGHT_M, CROUCH_HEIGHT_M] {
                let alt = alt_m / radius_m;
                let near = (alt * 0.02).clamp(1e-8, 0.1);
                let tan_half_y = (fov * 0.5).tan();
                let near_corner_r = near * (1.0 + tan_half_y * tan_half_y * (1.0 + aspect * aspect)).sqrt();
                let (surf_r, eye_r) = safe_eye_radius(out, north, east, north, alt, near, fov, aspect, finest_vs, |d| {
                    0.005 + slope * (d - out).dot(north)
                });
                let radial_clear = eye_r - surf_r;
                let perp_clear = radial_clear / (1.0 + slope * slope).sqrt();
                assert!(
                    perp_clear >= near_corner_r * 2.99,
                    "slope={slope} alt={alt_m}m: perp_clear={:.4}m < 3*near_corner={:.4}m",
                    perp_clear * radius_m,
                    near_corner_r * 3.0 * radius_m,
                );
            }
        }

        // Sharp cliff base (flat behind, steep wall ahead): eye lifts cleanly
        // above the near-plane footprint of the wall.
        let alt = EYE_HEIGHT_M / radius_m;
        let near = (alt * 0.02).clamp(1e-8, 0.1);
        let (surf_r, eye_r) = safe_eye_radius(out, north, east, north, alt, near, fov, aspect, finest_vs, |d| {
            let fwd = (d - out).dot(north).max(0.0);
            0.005 + 10.0 * fwd
        });
        assert!(eye_r - surf_r > alt * 4.0, "cliff base should lift eye above wall");
    }
}
