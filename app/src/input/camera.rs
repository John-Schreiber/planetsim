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

/// Camera around the globe (radius 1). Zoom is in altitude above the surface
/// and eases toward its target in log space, so each scroll notch moves the
/// same fraction of the way down whether in orbit or skimming the surface.
#[derive(Resource)]
pub(crate) struct Orbit {
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
    pub(crate) altitude: f32,
    pub(crate) target_altitude: f32,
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
}

/// The starting view: tilted a little north, the whole globe in frame.
pub(crate) const HOME_PITCH: f32 = 0.3;

pub(crate) const HOME_ALTITUDE: f32 = 2.9;

pub(crate) const MIN_ALTITUDE: f32 = 0.004;

pub(crate) const MAX_ALTITUDE: f32 = 7.0;

/// Altitudes over which the view changes from globe to close-up.
pub(crate) const GLOBE_ALTITUDE: f32 = 2.0;

pub(crate) const CLOSE_ALTITUDE: f32 = 0.03;

/// Below this altitude fine detail eases toward true scale
/// (`detail_share`); the relief scale itself holds from `relief.toml`'s
/// `hold_altitude` down.
const RELIEF_HOLD_ALTITUDE: f32 = 0.01;

/// Below this altitude the relief keys change the close-up setting.
const RELIEF_KEYS_CLOSE_ALTITUDE: f32 = 0.3;

/// One relief setting's default and key range (`relief.toml`).
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReliefRange {
    pub(crate) default: f32,
    pub(crate) min: f32,
    pub(crate) max: f32,
}

/// `app/assets/relief.toml`: the relief exaggeration settings.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReliefConfig {
    format: u32,
    /// Factor per key press.
    pub(crate) step: f32,
    /// Camera height (planet radii) from which `close` holds.
    pub(crate) hold_altitude: f32,
    /// At globe view (`GLOBE_ALTITUDE` and above).
    pub(crate) globe: ReliefRange,
    /// From `hold_altitude` down.
    pub(crate) close: ReliefRange,
    /// How much more slopes shade under an overhead sun (globe.wgsl), the
    /// default of `Exaggeration::overhead_contrast`.
    pub(crate) overhead_slope_contrast: f32,
}

/// The relief settings, read once.
pub(crate) fn relief_config() -> &'static ReliefConfig {
    static CONFIG: std::sync::OnceLock<ReliefConfig> = std::sync::OnceLock::new();
    CONFIG.get_or_init(|| {
        let file = sim_core::data_file!("assets", "relief.toml");
        let cfg: ReliefConfig = sim_core::data::load_core_table(&file).unwrap_or_else(|e| panic!("relief.toml: {e}"));
        let ok = |r: &ReliefRange| r.min >= 1.0 && r.min <= r.default && r.default <= r.max;
        let hold = cfg.hold_altitude > MIN_ALTITUDE && cfg.hold_altitude < GLOBE_ALTITUDE && cfg.overhead_slope_contrast >= 0.0;
        assert!(
            cfg.format == 1 && cfg.step > 1.0 && hold && ok(&cfg.globe) && ok(&cfg.close),
            "relief.toml: format 1, step > 1, hold_altitude between the camera floor and globe view, 1 <= min <= default <= max"
        );
        cfg
    })
}

/// Whether the camera is low enough that the relief keys change the
/// close-up setting.
pub(crate) fn is_close_up(orbit: &Orbit) -> bool {
    orbit.altitude < RELIEF_KEYS_CLOSE_ALTITUDE
}

/// Fine detail's share of the relief scale at the lowest camera height:
/// detail is exaggerated by the cell-scale relief to this power there
/// (~2.6× against ~3.3×), so big shapes stay readable and small ones don't
/// turn spiky. 0.5 left the ground at 25 km soft (docs/deprecated/close-up-look.md).
const DETAIL_EXPONENT: f32 = 0.8;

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
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
    pub(crate) altitude: f32,
    pub(crate) heading: f32,
    pub(crate) look_pitch: f32,
    pub(crate) roll: f32,
}

/// 0 at globe view, 1 close to the surface.
fn closeness_at(altitude: f32) -> f32 {
    let t = (GLOBE_ALTITUDE / altitude).ln() / (GLOBE_ALTITUDE / CLOSE_ALTITUDE).ln();
    t.clamp(0.0, 1.0)
}

/// The automatic tilt toward the horizon at this altitude, radians.
fn auto_tilt(altitude: f32) -> f32 {
    1.2 * closeness_at(altitude).powf(1.5)
}

/// An angle in −π..π.
fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// Yaw and pitch that put the camera over this (Bevy) direction.
fn yaw_pitch(d: Vec3) -> (f32, f32) {
    (d.x.atan2(d.z), d.y.clamp(-1.0, 1.0).asin().clamp(-1.55, 1.55))
}

/// The camera's frame over (yaw, pitch): outward, north and east.
fn frame(yaw: f32, pitch: f32) -> (Vec3, Vec3, Vec3) {
    let rot = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-pitch);
    let (out, north) = (rot * Vec3::Z, rot * Vec3::Y);
    (out, north, north.cross(out))
}

/// A view from `altitude` facing along `heading` with the ground at `dir`
/// (a Bevy direction) in the middle of the screen. The view looks ahead by
/// the automatic tilt, so the camera stands back from the place by the
/// angle (at the globe's centre) where its line of sight meets the ground.
/// Heading is measured where the camera stands, so a few passes settle it.
pub(crate) fn view_of(dir: Vec3, altitude: f32, heading: f32) -> View {
    let tilt = auto_tilt(altitude);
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
        cam = (dir * back.cos() - along * back.sin()).normalize();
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

/// Focus, bookmarked views and roll (DESIGN item 25). Runs before
/// `orbit_camera`, which eases toward `Orbit::flying`.
pub(crate) fn camera_keys(
    mut orbit: ResMut<Orbit>,
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    inspecting: Res<crate::ui::inspect::Inspecting>,
    link: Res<crate::sim_bridge::simthread::Link>,
    mut views: Local<[Option<View>; 4]>,
) {
    use crate::input::keys::{Action as A, held, just, key_label, shift};
    let feel = crate::input::keys::camera();
    let notice = |m: String| {
        let _ = link.tx.send(crate::sim_bridge::simthread::Command::Notice(m));
    };
    let roll = held(A::RollRight, &keys) as i32 - held(A::RollLeft, &keys) as i32;
    if roll != 0 {
        orbit.flying = None;
        orbit.roll = wrap(orbit.roll + roll as f32 * feel.roll_rate * time.delta_secs());
    }
    if just(A::Focus, &keys) {
        match inspecting.0 {
            Some(dir) => {
                let altitude = orbit.target_altitude.min(feel.focus_altitude);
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

/// Relief exaggeration shown at this zoom: the globe setting at globe view
/// (a round planet), the close-up setting from `hold_altitude` down to the
/// ground, and between them a smoothstep in log altitude in log scale, so
/// the curve has no peak. Before 2026-12-13 it peaked at regional zoom
/// (120× at 130 km at the old maximum) and decayed toward the ground (9.9×
/// at the floor); the owner found the peak spiky and the floor flat, and
/// the look at ~100 km best (worklog decision 61).
pub(crate) fn shown_exaggeration(ex: &crate::Exaggeration, orbit: &Orbit) -> f32 {
    shown_at(ex, relief_config().hold_altitude, orbit.altitude)
}

/// [`shown_exaggeration`] at a camera altitude, with the hold at `hold`
/// (both planet radii).
fn shown_at(ex: &crate::Exaggeration, hold: f32, altitude: f32) -> f32 {
    let g = ((GLOBE_ALTITUDE / altitude.max(hold)).ln() / (GLOBE_ALTITUDE / hold).ln()).clamp(0.0, 1.0);
    let u = crate::util::math::smoothstep01(g);
    (ex.globe.max(1.0).ln() * (1.0 - u) + ex.close.max(1.0).ln() * u).exp()
}

/// 0 at `RELIEF_HOLD_ALTITUDE` and above, 1 at the lowest camera height
/// (log scale, eased).
fn below_hold(orbit: &Orbit) -> f32 {
    let g = ((RELIEF_HOLD_ALTITUDE / orbit.altitude).ln() / (RELIEF_HOLD_ALTITUDE / MIN_ALTITUDE).ln()).clamp(0.0, 1.0);
    crate::util::math::smoothstep01(g)
}

/// The share of the shown relief scale that sub-cell detail (near-field
/// fractal, focus patch) gets: all of it from `RELIEF_HOLD_ALTITUDE` up;
/// below, easing so that at the floor detail is exaggerated by
/// `shown ^ DETAIL_EXPONENT`. As the camera descends, finer octaves appear,
/// and at the full scale they turned spiky.
pub(crate) fn detail_share(shown: f32, orbit: &Orbit) -> f32 {
    let floor = shown.max(1.0).powf(DETAIL_EXPONENT - 1.0);
    1.0 + (floor - 1.0) * below_hold(orbit)
}

/// Ambient light at this zoom (day and night off): lower toward the
/// ground, so the low sun's shading reads strongly.
pub(crate) fn lit_ambient(orbit: &Orbit) -> f32 {
    let t = orbit.closeness();
    AMBIENT_FAR + (AMBIENT_CLOSE - AMBIENT_FAR) * t * t
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn orbit_camera(
    mut orbit: ResMut<Orbit>,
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
    mut fling: Local<Vec2>,
) {
    let dt = time.delta_secs();
    // Pan speed follows altitude, so a drag moves the ground under the cursor
    // about the same amount at any zoom.
    let pan = 0.005 * orbit.altitude.min(1.0).max(0.02);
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
        *fling = Vec2::ZERO;
        let ease = 1.0 - (-dt * HOME_EASE).exp();
        let d = [wrap(v.yaw - orbit.yaw), v.pitch - orbit.pitch, wrap(v.heading - orbit.heading), v.look_pitch - orbit.look_pitch, wrap(v.roll - orbit.roll)];
        orbit.yaw += d[0] * ease;
        orbit.pitch += d[1] * ease;
        orbit.heading += d[2] * ease;
        orbit.look_pitch += d[3] * ease;
        orbit.roll += d[4] * ease;
        orbit.target_altitude = v.altitude;
        if d.iter().all(|x| x.abs() < 1e-3) && (orbit.altitude / v.altitude - 1.0).abs() < 1e-3 {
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
        orbit.look_pitch = (orbit.look_pitch + y * -motion.delta.y * feel.look_sensitivity * look_share).clamp(-1.2, 1.2);
    }
    // Ground motion in the view's frame (x right, y forward) to the
    // globe's (yaw east, pitch north).
    let (sh, ch) = orbit.heading.sin_cos();
    let to_globe = |m: Vec2| Vec2::new(m.x * ch + m.y * sh, -m.x * sh + m.y * ch);
    if walk != Vec2::ZERO {
        let speed = feel.move_speed * orbit.altitude.min(1.0) * dt;
        let m = to_globe(walk.normalize() * speed);
        orbit.yaw += m.x / orbit.pitch.cos().max(0.05);
        orbit.pitch = (orbit.pitch + m.y).clamp(-1.55, 1.55);
    }
    if climb != 0 {
        orbit.target_altitude = (orbit.target_altitude * (climb as f32 * feel.altitude_rate * dt).exp()).clamp(MIN_ALTITUDE, MAX_ALTITUDE);
    }
    if dragging && look_share < 1.0 {
        let step = to_globe(Vec2::new(-motion.delta.x * pan, motion.delta.y * pan) * (1.0 - look_share));
        orbit.yaw += step.x;
        orbit.pitch = (orbit.pitch + step.y).clamp(-1.55, 1.55);
        if dt > 0.0 {
            let follow = 1.0 - (-dt * FLING_FOLLOW).exp();
            *fling = fling.lerp(step / dt, follow);
        }
    } else if fling.length() > 1e-3 {
        // Let go mid-drag and the globe coasts to a stop.
        orbit.yaw += fling.x * dt;
        orbit.pitch = (orbit.pitch + fling.y * dt).clamp(-1.55, 1.55);
        *fling *= (-dt * FLING_DECAY).exp();
    } else if orbit.spin && !map.on && orbit.flying.is_none() {
        orbit.yaw += dt * 0.05 * orbit.altitude.min(1.0);
    }
    if wheel != 0.0 {
        orbit.target_altitude =
            (orbit.target_altitude * (-wheel * 0.18).exp()).clamp(MIN_ALTITUDE, MAX_ALTITUDE);
    }
    // Ease toward the target in log space.
    let ease = 1.0 - (-dt * ZOOM_EASE).exp();
    orbit.altitude = (orbit.altitude.ln() + (orbit.target_altitude.ln() - orbit.altitude.ln()) * ease).exp();
    // Time slows as you zoom in (see `crate::sim_bridge::simthread::view_time`).
    crate::sim_bridge::simthread::VIEW_TIME.store(crate::sim_bridge::simthread::view_time(orbit.altitude).to_bits(), std::sync::atomic::Ordering::Relaxed);

    let rot = Quat::from_rotation_y(orbit.yaw) * Quat::from_rotation_x(-orbit.pitch);
    let out = rot * Vec3::Z;
    let north = rot * Vec3::Y;
    // Altitude is above the shown ground under the camera (Rust twin matching
    // the displaced CDLOD tile surface).
    let v_spacing = (orbit.altitude * 0.004).max(1e-5);
    let ground = globe.ground_height_radii_at(out, v_spacing);
    let eye = out * (1.0 + ground + orbit.altitude);
    // Close to the ground the view tilts up toward the horizon, plus where
    // the player looks; it faces along the heading.
    let east = north.cross(out);
    let ahead = north * orbit.heading.cos() + east * orbit.heading.sin();
    let tilt = (auto_tilt(orbit.altitude) + orbit.look_pitch).clamp(0.0, 1.55);
    let look = -out * tilt.cos() + ahead * tilt.sin();
    let up = Quat::from_axis_angle(look, orbit.roll) * (ahead * tilt.cos() + out * tilt.sin());
    if let Ok((mut t, mut projection)) = camera.single_mut() {
        let globe_view = Transform::from_translation(eye).looking_to(look, up);
        *t = if map.t > 0.0 {
            // Straight down on the map, over the longitude and latitude the
            // globe camera was looking at.
            let aspect = match projection.as_ref() {
                Projection::Perspective(p) => p.aspect_ratio,
                _ => 16.0 / 9.0,
            };
            let (lon, lat) = crate::input::mapview::map_view_center(&orbit, aspect);
            let height = crate::input::mapview::map_distance(orbit.altitude) + ground;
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
            p.near = (orbit.altitude * 0.02).clamp(1e-5, 0.1);
            // The map keeps Bevy's default lens, which its framing assumes.
            let globe_fov = FOV_FAR + (FOV_NEAR - FOV_FAR) * orbit.closeness();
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

    /// Where the middle of the screen meets the globe for a view (ignoring
    /// relief), as `orbit_camera` places the camera.
    fn centre(v: &View) -> Vec3 {
        let (out, north, east) = frame(v.yaw, v.pitch);
        let ahead = north * v.heading.cos() + east * v.heading.sin();
        let tilt = (auto_tilt(v.altitude) + v.look_pitch).clamp(0.0, 1.55);
        let look = -out * tilt.cos() + ahead * tilt.sin();
        let eye = out * (1.0 + v.altitude);
        // Nearest hit of eye + t·look on the unit sphere.
        let b = eye.dot(look);
        let t = -b - (b * b - eye.length_squared() + 1.0).sqrt();
        (eye + look * t).normalize()
    }

    /// The owner's pick (2026-12-13): the look at ~100 km with the old
    /// single setting at its maximum (200), held from there down. The old
    /// curve: regional `base · (0.15 + 0.85 t²)` decaying by a smoothstep
    /// in log altitude from 0.03 to the floor, held below 0.01.
    #[test]
    fn relief_defaults_are_the_owners_pick() {
        let cfg = relief_config();
        let old = |base: f32, a: f32| {
            let t = closeness_at(a);
            let regional = base * (0.15 + 0.85 * t * t);
            let g = ((0.03f32 / a.max(0.01)).ln() / (0.03f32 / MIN_ALTITUDE).ln()).clamp(0.0, 1.0);
            (regional.max(1.0).ln() * (1.0 - crate::util::math::smoothstep01(g))).exp()
        };
        let km = 6371.0;
        assert!((cfg.hold_altitude * km - 100.0).abs() < 1.0, "hold at {} km", cfg.hold_altitude * km);
        let at_100 = old(200.0, 100.0 / km);
        assert!((at_100 - cfg.close.default).abs() < 1.0, "old maximum at 100 km {at_100}, relief.toml close {}", cfg.close.default);
        assert!((old(15.0, HOME_ALTITUDE) - cfg.globe.default).abs() < 0.01);
        let ex = crate::Exaggeration::default();
        let h = cfg.hold_altitude;
        // Held from the hold down; the globe setting from globe view up.
        for a in [MIN_ALTITUDE, 0.01, h] {
            assert!((shown_at(&ex, h, a) - ex.close).abs() < 1e-3);
        }
        assert!((shown_at(&ex, h, HOME_ALTITUDE) - ex.globe).abs() < 1e-3);
        // No peak: falls monotonically going up.
        let mut last = f32::INFINITY;
        for i in 0..=100 {
            let a = MIN_ALTITUDE * (MAX_ALTITUDE / MIN_ALTITUDE).powf(i as f32 / 100.0);
            let s = shown_at(&ex, h, a);
            assert!(s <= last + 1e-4, "rises at {a}: {s} after {last}");
            last = s;
        }
    }

    #[test]
    fn focus_puts_the_place_mid_screen() {
        let dir = Vec3::new(0.3, 0.5, 0.8).normalize();
        for (altitude, heading) in [(2.5, 0.0), (0.15, 0.0), (0.15, 2.0), (0.02, -1.0)] {
            let v = view_of(dir, altitude, heading);
            let off = centre(&v).angle_between(dir);
            // Within a few percent of the ground the screen spans.
            assert!(off < 0.03 * altitude.min(1.0) + 1e-3, "altitude {altitude} heading {heading}: {off} rad off");
        }
    }
}
