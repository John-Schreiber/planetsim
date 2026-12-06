//! Lock-free state, events, and mixer controls shared between the viewer
//! thread and the procedural audio engine.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crossbeam_queue::ArrayQueue;

/// Maximum queued discrete events waiting to be consumed by the audio thread.
pub const EVENT_QUEUE_CAPACITY: usize = 64;

/// Sanitize a float to a finite value within `[min, max]`, falling back to
/// `default` when `NaN` or infinite.
#[inline]
pub(crate) fn sanitize_range(v: f32, min: f32, max: f32, default: f32) -> f32 {
    if v.is_finite() { v.clamp(min, max) } else { default }
}

/// Sanitize a unit-interval float (`0.0..=1.0`), falling back to `default`.
#[inline]
pub(crate) fn sanitize_unit(v: f32, default: f32) -> f32 {
    sanitize_range(v, 0.0, 1.0, default)
}

/// Compute surface closeness (`0.0` in orbit, `1.0` near ground) from
/// camera altitude in planet radii, matching `app/src/input/camera.rs`.
#[inline]
pub fn closeness_from_altitude(altitude_radii: f32) -> f32 {
    const GLOBE_ALT: f32 = 2.0;
    const CLOSE_ALT: f32 = 0.03;
    let alt = sanitize_range(altitude_radii, 0.001, 100.0, 2.9);
    ((GLOBE_ALT / alt).ln() / (GLOBE_ALT / CLOSE_ALT).ln()).clamp(0.0, 1.0)
}

/// Per-frame physical state of the camera and the planet beneath it, pushed
/// from the viewer to the audio thread without blocking.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioState {
    /// Camera altitude above the shown ground, in planet radii
    /// (`0.004` close-up, `2.9` home orbit, `7.0` far orbit).
    pub altitude_radii: f32,
    /// Log-altitude closeness to the surface: `0.0` in orbit, `1.0` near ground.
    /// If negative or non-finite, derived from `altitude_radii`.
    pub surface_closeness: f32,
    /// Share of land under the camera (`0.0` open ocean .. `1.0` land).
    pub land_fraction: f32,
    /// Local surface wind speed under the camera, m/s (typical `0.0..25.0`).
    pub wind_speed_m_s: f32,
    /// Local precipitation rate under the camera, m/yr (typical `0.0..5.0`).
    pub precip_m_yr: f32,
    /// Local ice / snow cover under the camera, `0.0..=1.0`.
    pub ice_cover: f32,
    /// Local forest / woody canopy cover under the camera, `0.0..=1.0`.
    pub forest_cover: f32,
    /// Local volcanic / tectonic glow under the camera, `0.0..=1.0`.
    pub volcanic_activity: f32,
    /// Surface atmospheric pressure, bar (Earth ≈ `1.0`, vacuum = `0.0`).
    pub pressure_bar: f32,
    /// Global mean surface temperature, °C (Earth ≈ `14.0`, snowball `< -20`).
    pub global_temp_c: f32,
    /// Global biosphere richness (`0.0` lifeless .. `1.0` lush radiation).
    pub biodiversity: f32,
    /// Global mantle / tectonic vigour (Earth ≈ `1.0`).
    pub tectonic_vigor: f32,
    /// Whether the simulation clock is paused.
    pub paused: bool,
}

impl Default for AudioState {
    fn default() -> Self {
        Self {
            altitude_radii: 2.9,
            surface_closeness: 0.0,
            land_fraction: 0.0,
            wind_speed_m_s: 6.0,
            precip_m_yr: 0.0,
            ice_cover: 0.0,
            forest_cover: 0.0,
            volcanic_activity: 0.0,
            pressure_bar: 1.0,
            global_temp_c: 14.0,
            biodiversity: 0.3,
            tectonic_vigor: 1.0,
            paused: false,
        }
    }
}

impl AudioState {
    /// Return a copy with every field clamped to finite, physically valid bounds.
    pub fn sanitized(self) -> Self {
        let altitude_radii = sanitize_range(self.altitude_radii, 0.001, 50.0, 2.9);
        let surface_closeness = if self.surface_closeness.is_finite() && self.surface_closeness >= 0.0 {
            self.surface_closeness.clamp(0.0, 1.0)
        } else {
            closeness_from_altitude(altitude_radii)
        };
        Self {
            altitude_radii,
            surface_closeness,
            land_fraction: sanitize_unit(self.land_fraction, 0.0),
            wind_speed_m_s: sanitize_range(self.wind_speed_m_s, 0.0, 120.0, 0.0),
            precip_m_yr: sanitize_range(self.precip_m_yr, 0.0, 20.0, 0.0),
            ice_cover: sanitize_unit(self.ice_cover, 0.0),
            forest_cover: sanitize_unit(self.forest_cover, 0.0),
            volcanic_activity: sanitize_unit(self.volcanic_activity, 0.0),
            pressure_bar: sanitize_range(self.pressure_bar, 0.0, 100.0, 1.0),
            global_temp_c: sanitize_range(self.global_temp_c, -120.0, 180.0, 14.0),
            biodiversity: sanitize_unit(self.biodiversity, 0.0),
            tectonic_vigor: sanitize_range(self.tectonic_vigor, 0.0, 10.0, 1.0),
            paused: self.paused,
        }
    }
}

/// Discrete physical events sent from the viewer/simulation to the audio engine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AudioEvent {
    /// Asteroid or comet impact.
    Impact {
        /// Great-circle angular distance from the camera's sub-point (`0.0..=PI` rad).
        angular_distance_rad: f32,
        /// Impactor diameter, km (e.g. `10.0` Chicxulub-class).
        diameter_km: f32,
        /// True for an icy comet, false for a rocky asteroid.
        comet: bool,
        /// Surface atmospheric pressure, bar.
        pressure_bar: f32,
    },
    /// Mantle plume / major eruption or tectonic rifting rumble.
    GeologicalRumble {
        /// Great-circle angular distance from the camera's sub-point (`0.0..=PI` rad).
        angular_distance_rad: f32,
        /// Plume / eruption strength (typical `0.5..=3.0`).
        strength: f32,
    },
}

impl AudioEvent {
    /// Clamp every numeric payload to safe, finite physical bounds.
    pub fn sanitized(self) -> Self {
        match self {
            Self::Impact { angular_distance_rad, diameter_km, comet, pressure_bar } => Self::Impact {
                angular_distance_rad: sanitize_range(angular_distance_rad, 0.0, std::f32::consts::PI, 0.5),
                diameter_km: sanitize_range(diameter_km, 0.5, 500.0, 10.0),
                comet,
                pressure_bar: sanitize_range(pressure_bar, 0.0, 100.0, 1.0),
            },
            Self::GeologicalRumble { angular_distance_rad, strength } => Self::GeologicalRumble {
                angular_distance_rad: sanitize_range(angular_distance_rad, 0.0, std::f32::consts::PI, 0.5),
                strength: sanitize_range(strength, 0.05, 5.0, 1.0),
            },
        }
    }
}

/// Mixer volume gains and mute state (`DESIGN` Sound design).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixerSettings {
    /// Master output gain (`0.0..=1.0`).
    pub master: f32,
    /// Continuous procedural beds gain (`0.0..=1.0`).
    pub ambience: f32,
    /// Discrete event one-shots gain (`0.0..=1.0`).
    pub events: f32,
    /// Mute flag (slews smoothly to exact silence).
    pub muted: bool,
}

impl Default for MixerSettings {
    fn default() -> Self {
        Self { master: 0.75, ambience: 0.80, events: 0.85, muted: false }
    }
}

impl MixerSettings {
    pub fn sanitized(self) -> Self {
        Self {
            master: sanitize_unit(self.master, 0.75),
            ambience: sanitize_unit(self.ambience, 0.80),
            events: sanitize_unit(self.events, 0.85),
            muted: self.muted,
        }
    }
}

/// Wait-free, lock-free atomic bridge between the Bevy app thread and the
/// real-time audio callback. Zero locks, zero heap allocations on push/read.
pub(crate) struct AtomicBridge {
    altitude_radii: AtomicU32,
    surface_closeness: AtomicU32,
    land_fraction: AtomicU32,
    wind_speed_m_s: AtomicU32,
    precip_m_yr: AtomicU32,
    ice_cover: AtomicU32,
    forest_cover: AtomicU32,
    volcanic_activity: AtomicU32,
    pressure_bar: AtomicU32,
    global_temp_c: AtomicU32,
    biodiversity: AtomicU32,
    tectonic_vigor: AtomicU32,
    paused: AtomicBool,

    master: AtomicU32,
    ambience: AtomicU32,
    events_gain: AtomicU32,
    muted: AtomicBool,

    events: ArrayQueue<AudioEvent>,
    running: AtomicBool,
}

impl AtomicBridge {
    pub(crate) fn new(initial_state: AudioState, initial_mixer: MixerSettings) -> Self {
        let s = initial_state.sanitized();
        let m = initial_mixer.sanitized();
        Self {
            altitude_radii: AtomicU32::new(s.altitude_radii.to_bits()),
            surface_closeness: AtomicU32::new(s.surface_closeness.to_bits()),
            land_fraction: AtomicU32::new(s.land_fraction.to_bits()),
            wind_speed_m_s: AtomicU32::new(s.wind_speed_m_s.to_bits()),
            precip_m_yr: AtomicU32::new(s.precip_m_yr.to_bits()),
            ice_cover: AtomicU32::new(s.ice_cover.to_bits()),
            forest_cover: AtomicU32::new(s.forest_cover.to_bits()),
            volcanic_activity: AtomicU32::new(s.volcanic_activity.to_bits()),
            pressure_bar: AtomicU32::new(s.pressure_bar.to_bits()),
            global_temp_c: AtomicU32::new(s.global_temp_c.to_bits()),
            biodiversity: AtomicU32::new(s.biodiversity.to_bits()),
            tectonic_vigor: AtomicU32::new(s.tectonic_vigor.to_bits()),
            paused: AtomicBool::new(s.paused),

            master: AtomicU32::new(m.master.to_bits()),
            ambience: AtomicU32::new(m.ambience.to_bits()),
            events_gain: AtomicU32::new(m.events.to_bits()),
            muted: AtomicBool::new(m.muted),

            events: ArrayQueue::new(EVENT_QUEUE_CAPACITY),
            running: AtomicBool::new(true),
        }
    }

    pub(crate) fn store_state(&self, state: AudioState) {
        let s = state.sanitized();
        self.altitude_radii.store(s.altitude_radii.to_bits(), Ordering::Relaxed);
        self.surface_closeness.store(s.surface_closeness.to_bits(), Ordering::Relaxed);
        self.land_fraction.store(s.land_fraction.to_bits(), Ordering::Relaxed);
        self.wind_speed_m_s.store(s.wind_speed_m_s.to_bits(), Ordering::Relaxed);
        self.precip_m_yr.store(s.precip_m_yr.to_bits(), Ordering::Relaxed);
        self.ice_cover.store(s.ice_cover.to_bits(), Ordering::Relaxed);
        self.forest_cover.store(s.forest_cover.to_bits(), Ordering::Relaxed);
        self.volcanic_activity.store(s.volcanic_activity.to_bits(), Ordering::Relaxed);
        self.pressure_bar.store(s.pressure_bar.to_bits(), Ordering::Relaxed);
        self.global_temp_c.store(s.global_temp_c.to_bits(), Ordering::Relaxed);
        self.biodiversity.store(s.biodiversity.to_bits(), Ordering::Relaxed);
        self.tectonic_vigor.store(s.tectonic_vigor.to_bits(), Ordering::Relaxed);
        self.paused.store(s.paused, Ordering::Release);
    }

    pub(crate) fn load_state(&self) -> AudioState {
        let paused = self.paused.load(Ordering::Acquire);
        AudioState {
            altitude_radii: f32::from_bits(self.altitude_radii.load(Ordering::Relaxed)),
            surface_closeness: f32::from_bits(self.surface_closeness.load(Ordering::Relaxed)),
            land_fraction: f32::from_bits(self.land_fraction.load(Ordering::Relaxed)),
            wind_speed_m_s: f32::from_bits(self.wind_speed_m_s.load(Ordering::Relaxed)),
            precip_m_yr: f32::from_bits(self.precip_m_yr.load(Ordering::Relaxed)),
            ice_cover: f32::from_bits(self.ice_cover.load(Ordering::Relaxed)),
            forest_cover: f32::from_bits(self.forest_cover.load(Ordering::Relaxed)),
            volcanic_activity: f32::from_bits(self.volcanic_activity.load(Ordering::Relaxed)),
            pressure_bar: f32::from_bits(self.pressure_bar.load(Ordering::Relaxed)),
            global_temp_c: f32::from_bits(self.global_temp_c.load(Ordering::Relaxed)),
            biodiversity: f32::from_bits(self.biodiversity.load(Ordering::Relaxed)),
            tectonic_vigor: f32::from_bits(self.tectonic_vigor.load(Ordering::Relaxed)),
            paused,
        }
    }

    pub(crate) fn store_mixer(&self, mixer: MixerSettings) {
        let m = mixer.sanitized();
        self.master.store(m.master.to_bits(), Ordering::Relaxed);
        self.ambience.store(m.ambience.to_bits(), Ordering::Relaxed);
        self.events_gain.store(m.events.to_bits(), Ordering::Relaxed);
        self.muted.store(m.muted, Ordering::Release);
    }

    pub(crate) fn load_mixer(&self) -> MixerSettings {
        let muted = self.muted.load(Ordering::Acquire);
        MixerSettings {
            master: f32::from_bits(self.master.load(Ordering::Relaxed)),
            ambience: f32::from_bits(self.ambience.load(Ordering::Relaxed)),
            events: f32::from_bits(self.events_gain.load(Ordering::Relaxed)),
            muted,
        }
    }

    pub(crate) fn push_event(&self, event: AudioEvent) {
        let ev = event.sanitized();
        if self.events.push(ev).is_err() {
            // Queue full: drop oldest event so fresh impacts aren't lost, never blocking.
            let _ = self.events.pop();
            let _ = self.events.push(ev);
        }
    }

    pub(crate) fn pop_event(&self) -> Option<AudioEvent> {
        self.events.pop()
    }

    pub(crate) fn stop(&self) {
        self.running.store(false, Ordering::Release);
    }

    pub(crate) fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }
}
