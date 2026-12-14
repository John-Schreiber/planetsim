//! Thin Bevy integration for [`audio`] (`DESIGN.md` Sound design, roadmap U3).
//!
//! Spawns the dedicated procedural audio thread cleanly at startup (falling
//! back to silent headless mode on `PLANETSIM_DEMO=1`, `PLANETSIM_NO_AUDIO=1`,
//! or when no audio device exists), pushes the live camera/planet state each
//! frame without blocking, and forwards player and simulation impacts/plumes
//! with their great-circle angular distance from the camera.

use bevy::prelude::*;

use crate::input::camera::Orbit;
use crate::input::interact::{AudioCue, Interact};
use crate::input::keys::{Action, just};
use crate::render::flow::FlowField;
use crate::render::globe::Globe;
use crate::sim_bridge::simthread::{Command, Link};
use crate::ui::Latest;
use crate::util::config::AppConfig;

/// User-facing mixer settings (`master`, `ambience`, `events`, `muted`).
#[derive(Resource, Clone, Copy, Debug)]
pub(crate) struct AudioSettings(pub(crate) audio::MixerSettings);

/// Non-blocking handle to the background procedural audio engine.
#[derive(Resource)]
pub(crate) struct AudioEngineHandle(pub(crate) audio::AudioHandle);

/// Tracks simulation impact count and recent player strikes so natural sim
/// impacts trigger audio without double-firing player impacts.
#[derive(Default)]
struct ImpactTracker {
    seen_impacts: Option<usize>,
    recent_player_strikes: Vec<(Vec3, f32)>,
}

/// Bevy plugin wiring the procedural audio thread into the viewer.
pub(crate) struct AudioPlugin;

impl Plugin for AudioPlugin {
    fn build(&self, app: &mut App) {
        let cfg = AppConfig::get();
        let enabled = !cfg.no_audio && !cfg.is_demo() && !cfg.is_bench();
        let initial_mixer = audio::MixerSettings {
            muted: cfg.mute,
            ..audio::MixerSettings::default()
        };
        let handle = audio::AudioHandle::spawn(audio::AudioConfig {
            enabled,
            initial_state: audio::AudioState::default(),
            initial_mixer,
        });

        app.insert_resource(AudioSettings(initial_mixer))
            .insert_resource(AudioEngineHandle(handle))
            .add_systems(Update, audio_controls.in_set(crate::AppSet::Input))
            .add_systems(Update, sync_audio.in_set(crate::AppSet::PostUi));
    }
}

/// Handle `Action::Mute` (Alt+M / View → mute audio) and push updated mixer
/// settings to the audio thread without blocking.
fn audio_controls(
    keys: Res<ButtonInput<KeyCode>>,
    link: Res<Link>,
    mut settings: ResMut<AudioSettings>,
    handle: Res<AudioEngineHandle>,
) {
    if just(Action::Mute, &keys) {
        settings.0.muted = !settings.0.muted;
        let msg = if settings.0.muted { "audio muted" } else { "audio unmuted" };
        let _ = link.tx.send(Command::Notice(msg.into()));
    }
    if settings.is_changed() {
        handle.0.set_mixer(settings.0);
    }
}

/// Sample live camera altitude, under-camera cell terrain/climate/life fields,
/// global climate/biosphere state, and discrete events, then push them to the
/// audio thread via wait-free atomics.
#[allow(clippy::too_many_arguments)]
fn sync_audio(
    time: Res<Time>,
    orbit: Res<Orbit>,
    globe: Res<Globe>,
    flow: Res<FlowField>,
    latest: Res<Latest>,
    mut interact: ResMut<Interact>,
    handle: Res<AudioEngineHandle>,
    mut tracker: Local<ImpactTracker>,
) {
    let now = time.elapsed_secs();
    let rot = Quat::from_rotation_y(orbit.yaw as f32) * Quat::from_rotation_x(-(orbit.pitch as f32));
    let cam_out = (rot * Vec3::Z).normalize_or_zero();
    let cell = globe.topology.nearest_fast(crate::util::math::to_sim(cam_out)) as usize;

    // Average land fraction across the cell under the camera and its direct
    // neighbours so crossing coastlines blends surf and land wind smoothly.
    let land_fraction = sample_land_fraction(&globe, cell);

    let wind_speed_m_s = flow
        .wind
        .get(cell)
        .map_or(0.0, |w| (w[0] * w[0] + w[1] * w[1]).sqrt());

    let mut state = audio::AudioState {
        altitude_radii: orbit.altitude as f32,
        surface_closeness: audio::closeness_from_altitude(orbit.altitude as f32),
        land_fraction,
        wind_speed_m_s,
        ..audio::AudioState::default()
    };

    if let Some(frame) = latest.0.as_ref() {
        let (forest, precip_m_yr, ice, glow) = sample_audio_cell(&globe.topology, &frame.audio_cells, cell);
        state.forest_cover = forest;
        state.precip_m_yr = precip_m_yr;
        state.ice_cover = ice;
        state.volcanic_activity = glow;
        state.pressure_bar = frame.pressure_bar as f32;
        state.global_temp_c = frame.stats.global_mean_temp_c as f32;
        state.biodiversity = biodiversity_index(frame.life.alive, frame.life.biomass);
        state.tectonic_vigor = frame.vigor as f32;
        state.paused = frame.paused;

        // Forward due player impact / plume cues (flash first, boom later).
        for cue in interact.take_due_audio_cues(now) {
            match cue {
                AudioCue::Impact { dir, diameter_km, comet, .. } => {
                    let dist = angular_distance(cam_out, dir);
                    tracker.recent_player_strikes.push((dir.normalize_or_zero(), now));
                    handle.0.push_event(audio::AudioEvent::Impact {
                        angular_distance_rad: dist,
                        diameter_km,
                        comet,
                        pressure_bar: state.pressure_bar,
                    });
                }
                AudioCue::Plume { dir, strength, .. } => {
                    let dist = angular_distance(cam_out, dir);
                    handle.0.push_event(audio::AudioEvent::GeologicalRumble {
                        angular_distance_rad: dist,
                        strength,
                    });
                }
            }
        }
        tracker.recent_player_strikes.retain(|&(_, t)| now - t < 4.0);

        // Also catch natural simulation impacts that weren't initiated by the player.
        match tracker.seen_impacts {
            None => tracker.seen_impacts = Some(frame.impacts),
            Some(prev) => {
                if frame.impacts > prev
                    && let Some((sim_pos, diameter_km, comet)) = frame.last_impact
                {
                    let dir = crate::to_bevy([sim_pos[0] as f64, sim_pos[1] as f64, sim_pos[2] as f64]).normalize_or_zero();
                    let matches_player = tracker
                        .recent_player_strikes
                        .iter()
                        .any(|&(pdir, _)| angular_distance(pdir, dir) < 0.18);
                    if !matches_player {
                        handle.0.push_event(audio::AudioEvent::Impact {
                            angular_distance_rad: angular_distance(cam_out, dir),
                            diameter_km,
                            comet,
                            pressure_bar: state.pressure_bar,
                        });
                    }
                }
                tracker.seen_impacts = Some(frame.impacts);
            }
        }
    }

    handle.0.set_state(state);
}

/// Great-circle angular distance (`0..=PI` rad) between two directions on the sphere.
fn angular_distance(a: Vec3, b: Vec3) -> f32 {
    let na = a.normalize_or_zero();
    let nb = b.normalize_or_zero();
    if na == Vec3::ZERO || nb == Vec3::ZERO {
        return 0.5;
    }
    na.dot(nb).clamp(-1.0, 1.0).acos()
}

/// Map living lineage count and global biomass onto a `0..=1` biosphere richness
/// index for the climate pad's harmonic warmth.
fn biodiversity_index(alive: usize, biomass: f64) -> f32 {
    if alive == 0 && biomass <= 0.0 {
        return 0.0;
    }
    let lineage_term = (alive as f32 / 36.0).clamp(0.0, 1.0);
    let mass_term = if biomass.is_finite() && biomass > 0.0 {
        (1.0 - (-biomass / 1e14).exp()) as f32
    } else {
        0.0
    };
    (0.65 * lineage_term + 0.35 * mass_term).clamp(0.0, 1.0)
}

/// Smoothly averaged land share (`0..=1`) around `cell`.
fn sample_land_fraction(globe: &Globe, cell: usize) -> f32 {
    if globe.elevation.len() != globe.topology.len() || cell >= globe.elevation.len() {
        return 0.0;
    }
    let mut land = if globe.elevation[cell] > globe.sea_level { 2.0f32 } else { 0.0 };
    let mut weight = 2.0f32;
    for &nb in globe.topology.neighbors(cell) {
        let nb = nb as usize;
        if nb < globe.elevation.len() {
            if globe.elevation[nb] > globe.sea_level {
                land += 1.0;
            }
            weight += 1.0;
        }
    }
    (land / weight).clamp(0.0, 1.0)
}

/// Unpack and smoothly average `[forest_cover, precip_m_yr, ice_cover, volcanic_glow]`
/// around `cell` from `Frame::audio_cells`.
fn sample_audio_cell(topo: &crate::render::topology::Topology, cells: &[[u8; 4]], cell: usize) -> (f32, f32, f32, f32) {
    if cells.len() != topo.len() || cell >= cells.len() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let mut sum = [0.0f32; 4];
    let mut weight = 0.0f32;
    let mut accum = |idx: usize, w: f32| {
        let c = cells[idx];
        for k in 0..4 {
            sum[k] += (c[k] as f32 / 255.0) * w;
        }
        weight += w;
    };
    accum(cell, 2.0);
    for &nb in topo.neighbors(cell) {
        let nb = nb as usize;
        if nb < cells.len() {
            accum(nb, 1.0);
        }
    }
    let inv = if weight > 0.0 { 1.0 / weight } else { 0.0 };
    let forest = (sum[0] * inv).clamp(0.0, 1.0);
    let precip_m_yr = (sum[1] * inv * 5.0).clamp(0.0, 5.0);
    let ice = (sum[2] * inv).clamp(0.0, 1.0);
    let glow = (sum[3] * inv).clamp(0.0, 1.0);
    (forest, precip_m_yr, ice, glow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angular_distance_handles_poles_and_zero() {
        assert!((angular_distance(Vec3::Y, Vec3::Y) - 0.0).abs() < 1e-5);
        assert!((angular_distance(Vec3::Y, Vec3::NEG_Y) - std::f32::consts::PI).abs() < 1e-4);
        assert!((angular_distance(Vec3::X, Vec3::Y) - std::f32::consts::FRAC_PI_2).abs() < 1e-4);
        assert!((angular_distance(Vec3::ZERO, Vec3::Y) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn biodiversity_index_is_bounded_and_monotonic() {
        assert_eq!(biodiversity_index(0, 0.0), 0.0);
        let low = biodiversity_index(4, 1e12);
        let high = biodiversity_index(40, 1e15);
        assert!(low > 0.0 && high > low && high <= 1.0);
    }
}
