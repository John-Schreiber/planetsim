//! The player's hand on the planet: aimed events and brushes, each a proof
//! of concept for interacting with the simulation.
//!
//!   I          impact at the cursor (50 km asteroid; Shift: a comet)
//!   Y          meteor shower: a scatter of small impacts around the cursor
//!   U (hold)   raise the ground under the cursor (Shift: lower it)
//!   G          start a mantle plume (hotspot) under the cursor
//!   , .        brush size smaller / larger
//!
//! With the cursor off the globe, I strikes a random place. The simulation
//! does the physics (craters, ejecta, water, dust, isostasy); this module
//! aims, sends the commands, and animates the moment on the globe: the
//! bolide falls in for `FALL_S`, then a flash, a shockwave racing out, and
//! melt glowing in the crater (drawn by the globe shader from
//! `GlobeUniform::impacts`). The landform itself arrives through the
//! viewer's smoothed playback (`smooth.rs`), about when the flash fades.

use bevy::prelude::*;

use crate::effects::{GlobeMaterial, IMPACT_SLOTS};
use crate::pick::{CursorHit, to_sim};
use crate::simthread::{Command, Link};

/// Seconds the bolide takes to fall in before it strikes.
pub(crate) const FALL_S: f32 = 0.9;
/// How long a strike's animation lasts after it lands, s.
const AFTERGLOW_S: f32 = 14.0;
/// Planet radius the effects are scaled to, km.
const RADIUS_KM: f32 = 6371.0;
/// Final crater diameter per impactor diameter (sim default, for sizing the
/// animation only).
const CRATER_RATIO: f32 = 15.0;
/// Height the brush adds per second at its centre, m.
const BRUSH_RATE_M_S: f64 = 1500.0;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Impact,
    Plume,
}

#[derive(Clone, Copy)]
struct Effect {
    /// Bevy direction of the spot.
    dir: Vec3,
    /// When it lands (strike) or starts (plume), seconds of app time.
    at: f32,
    /// Size on the globe, planet radii (crater rim or plume head).
    radius: f32,
    comet: bool,
    kind: Kind,
}

/// A strike waiting its turn in a meteor shower.
struct Queued {
    fire_at: f32,
    dir: [f64; 3],
    diameter_km: f64,
}

#[derive(Resource)]
pub(crate) struct Interact {
    /// Brush radius, km.
    pub(crate) brush_km: f32,
    effects: Vec<Effect>,
    queued: Vec<Queued>,
    /// Show the brush ring until this time (after resizing or brushing).
    ring_until: f32,
    /// +1 raising, −1 lowering, 0 idle (ring colour).
    brushing: f32,
    rng: u64,
}

impl Default for Interact {
    fn default() -> Self {
        Interact { brush_km: 500.0, effects: Vec::new(), queued: Vec::new(), ring_until: 0.0, brushing: 0.0, rng: 0x2545_f491_4f6c_dd1d }
    }
}

impl Interact {
    fn random(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }

    fn random_dir(&mut self) -> Vec3 {
        let z = 2.0 * self.random() - 1.0;
        let a = std::f32::consts::TAU * self.random();
        let r = (1.0 - z * z).max(0.0).sqrt();
        Vec3::new(r * a.cos(), z, r * a.sin())
    }

    /// A direction within `angle` radians of `around`, uniform over the cap.
    fn scatter(&mut self, around: Vec3, angle: f32) -> Vec3 {
        let t = if around.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
        let e = around.cross(t).normalize();
        let n = around.cross(e);
        let r = angle * self.random().sqrt();
        let a = std::f32::consts::TAU * self.random();
        (around + (e * a.cos() + n * a.sin()) * r).normalize()
    }

    fn strike(&mut self, link: &Link, now: f32, dir: Vec3, diameter_km: f64, comet: bool) {
        // The sim digs the crater next step; the viewer shows it a playback
        // period later, so the bolide's fall roughly covers the delay.
        let _ = link.tx.send(Command::Strike(Some(to_sim(dir)), diameter_km, comet));
        let radius = 0.5 * diameter_km as f32 * CRATER_RATIO / RADIUS_KM;
        self.push(Effect { dir, at: now + FALL_S, radius, comet, kind: Kind::Impact });
    }

    fn push(&mut self, e: Effect) {
        if self.effects.len() >= IMPACT_SLOTS {
            // Drop the oldest.
            let oldest = (0..self.effects.len()).min_by(|&a, &b| self.effects[a].at.total_cmp(&self.effects[b].at)).unwrap_or(0);
            self.effects.remove(oldest);
        }
        self.effects.push(e);
    }
}

pub(crate) fn interact_controls(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    link: Res<Link>,
    hit: Res<CursorHit>,
    mut state: ResMut<Interact>,
) {
    let now = time.elapsed_secs();
    let dt = time.delta_secs().min(0.1);
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let at = hit.0;

    // I: one impact at the cursor (or anywhere, off the globe).
    if keys.just_pressed(KeyCode::KeyI) {
        let dir = at.map(|h| h.bevy_dir).unwrap_or_else(|| state.random_dir());
        state.strike(&link, now, dir, 50.0, shift);
    }
    // Y: a shower of 7–10 small bodies around the cursor over ~2 s.
    if keys.just_pressed(KeyCode::KeyY) {
        let center = at.map(|h| h.bevy_dir).unwrap_or_else(|| state.random_dir());
        let spread = (state.brush_km * 2.0 / RADIUS_KM).max(0.05);
        let count = 7 + (state.random() * 4.0) as usize;
        for k in 0..count {
            let dir = state.scatter(center, spread);
            let diameter_km = 4.0 + 14.0 * state.random().powi(2) as f64;
            let fire_at = now + 0.25 * k as f32 + 0.2 * state.random();
            state.queued.push(Queued { fire_at, dir: to_sim(dir), diameter_km });
        }
    }
    let due: Vec<Queued> = {
        let (due, wait) = std::mem::take(&mut state.queued).into_iter().partition(|q| q.fire_at <= now);
        state.queued = wait;
        due
    };
    for q in due {
        let dir = crate::to_bevy(q.dir);
        state.strike(&link, now, dir, q.diameter_km, false);
    }

    // , and .: brush size.
    if keys.just_pressed(KeyCode::Comma) {
        state.brush_km = (state.brush_km / 1.25).max(100.0);
        state.ring_until = now + 1.5;
    }
    if keys.just_pressed(KeyCode::Period) {
        state.brush_km = (state.brush_km * 1.25).min(3000.0);
        state.ring_until = now + 1.5;
    }

    // U (held): raise the ground under the cursor; Shift lowers it. The sim
    // takes a small reshape each frame, so a longer press builds higher.
    state.brushing = 0.0;
    if keys.pressed(KeyCode::KeyU) {
        state.ring_until = now + 0.6;
        if let Some(h) = at {
            let sign = if shift { -1.0 } else { 1.0 };
            state.brushing = sign as f32;
            let _ = link.tx.send(Command::Reshape(h.dir, state.brush_km as f64 * 1000.0, sign * BRUSH_RATE_M_S * dt as f64));
        }
    }

    // G: a mantle plume under the cursor.
    if keys.just_pressed(KeyCode::KeyG)
        && let Some(h) = at
    {
        let _ = link.tx.send(Command::Plume(h.dir, 1.5));
        state.push(Effect { dir: h.bevy_dir, at: now, radius: 600.0 / RADIUS_KM, comet: false, kind: Kind::Plume });
    }

    state.effects.retain(|e| now - e.at < AFTERGLOW_S);
}

/// The bolides falling in: a bright head and a fading trail along the
/// entry path, which comes in at a slant.
pub(crate) fn draw_bolides(state: Res<Interact>, time: Res<Time>, map: Res<crate::mapview::MapView>, mut gizmos: Gizmos) {
    // On the flat map the ground glow under the bolide stands in for it.
    if map.t > 0.1 {
        return;
    }
    let now = time.elapsed_secs();
    for e in &state.effects {
        if e.kind != Kind::Impact {
            continue;
        }
        let left = e.at - now;
        if !(0.0..=FALL_S).contains(&left) {
            continue;
        }
        let t = left / FALL_S; // 1 → 0 as it falls
        let side = e.dir.cross(if e.dir.y.abs() < 0.9 { Vec3::Y } else { Vec3::X }).normalize();
        // Entry at ~45°: along a slant line ending at the spot.
        let path = |s: f32| e.dir * (1.0 + 0.5 * s) + side * 0.5 * s;
        let head = path(t);
        let tail = path((t + 0.35).min(1.6));
        let color = if e.comet { Color::linear_rgb(1.2, 1.8, 3.0) } else { Color::linear_rgb(4.0, 2.4, 1.0) };
        gizmos.line_gradient(head, tail, color, color.with_alpha(0.0));
        gizmos.sphere(Isometry3d::from_translation(head), 0.004 + 0.003 * (1.0 - t), color);
    }
}

/// Hand the active effects and brush ring to the globe shader.
pub(crate) fn update_shader(
    state: Res<Interact>,
    hit: Res<CursorHit>,
    time: Res<Time>,
    mut materials: ResMut<Assets<GlobeMaterial>>,
) {
    let now = time.elapsed_secs();
    let mut impacts = [Vec4::new(0.0, 1.0, 0.0, -1.0e4); IMPACT_SLOTS];
    let mut info = [Vec4::ZERO; IMPACT_SLOTS];
    for (k, e) in state.effects.iter().take(IMPACT_SLOTS).enumerate() {
        impacts[k] = e.dir.extend(now - e.at);
        info[k] = Vec4::new(e.radius, if e.comet { 1.0 } else { 0.0 }, if e.kind == Kind::Plume { 1.0 } else { 0.0 }, 0.0);
    }
    let ring = (state.ring_until - now).clamp(0.0, 0.3) / 0.3;
    let cursor = match hit.0 {
        Some(h) if ring > 0.0 => h.bevy_dir.extend(state.brush_km / RADIUS_KM),
        _ => Vec4::ZERO,
    };
    for (_, m) in materials.iter_mut() {
        m.data.impacts = impacts;
        m.data.impact_info = info;
        m.data.cursor = cursor;
        m.data.cursor_params = Vec4::new(ring, state.brushing, now, 0.0);
    }
}

/// `PLANETSIM_DEMO=1`: try every tool at the middle of the screen on a
/// script and save screenshots to `out/demo-*.png`, so the effects can be
/// checked without a mouse. The steps are (time s, what):
const DEMO: &[(f32, &str)] = &[
    (8.0, "impact"),
    (8.4, "shot"),
    (8.9, "shot"),
    (9.3, "shot"),
    (10.5, "shot"),
    (14.0, "shot"),
    (20.0, "raise"),
    (21.0, "shot"),
    (23.0, "shower"),
    (24.5, "shot"),
    (28.0, "plume"),
    (30.0, "shot"),
    (36.0, "shot"),
];

pub(crate) fn demo(
    mut commands: Commands,
    time: Res<Time>,
    link: Res<Link>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    globe: Res<crate::globe::Globe>,
    map: Res<crate::mapview::MapView>,
    mut state: ResMut<Interact>,
    mut step: Local<usize>,
    mut shots: Local<u32>,
) {
    if std::env::var_os("PLANETSIM_DEMO").is_none() {
        return;
    }
    let now = time.elapsed_secs();
    let (Ok(window), Ok((cam, tf))) = (window.single(), camera.single()) else { return };
    let centre = Vec2::new(window.width(), window.height()) * 0.5;
    let Some(h) = crate::pick::surface_under(centre, cam, tf, &globe, map.t) else { return };
    // Keep the brush ring up through the raise step.
    while let Some(&(at, what)) = DEMO.get(*step) {
        if now < at {
            break;
        }
        *step += 1;
        match what {
            "impact" => state.strike(&link, now, h.bevy_dir, 50.0, false),
            "raise" => {
                state.ring_until = now + 2.0;
                state.brushing = 1.0;
                let _ = link.tx.send(Command::Reshape(h.dir, state.brush_km as f64 * 1000.0, 3000.0));
            }
            "shower" => {
                for k in 0..8 {
                    let dir = state.scatter(h.bevy_dir, 0.15);
                    state.queued.push(Queued { fire_at: now + 0.2 * k as f32, dir: to_sim(dir), diameter_km: 10.0 });
                }
            }
            "plume" => {
                let _ = link.tx.send(Command::Plume(h.dir, 1.5));
                state.push(Effect { dir: h.bevy_dir, at: now, radius: 600.0 / RADIUS_KM, comet: false, kind: Kind::Plume });
            }
            _ => {
                let path = crate::simthread::repo_dir("out").join(format!("demo-{:02}-{:.1}s.png", *shots, now));
                *shots += 1;
                commands
                    .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
                    .observe(bevy::render::view::screenshot::save_to_disk(path));
            }
        }
    }
    if *step >= DEMO.len() && now > DEMO[DEMO.len() - 1].0 + 2.0 {
        std::process::exit(0);
    }
}
