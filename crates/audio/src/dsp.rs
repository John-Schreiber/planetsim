//! Procedural synthesis graph (`fundsp`), smooth parameter slewing, and
//! distance-delayed event synthesis.
//!
//! Design goals (`DESIGN.md` Sound design):
//! - **No rhythmic loops ("lag over beats"):** continuous textures modulated
//!   by incommensurate ultra-slow frequencies, with one-pole exponential
//!   slewing on every mix weight and filter cutoff.
//! - **Altitude sets the mix:** deep planet hum in orbit, atmospheric wind on
//!   descent (scaled by air pressure), and cell-driven surface beds near the
//!   ground (ocean surf, open land wind, rain, cold ice shimmer, forest rustle).
//! - **Climate as an evolving pad:** warmth brightens cutoff, ice ages darken,
//!   snowball thins to a sparse high shimmer.
//! - **Distance as delay and muffling:** impacts flash first and boom later
//!   with steeper low-pass attenuation the farther away they strike.

use std::f32::consts::{PI, TAU};

use fundsp::prelude::*;

use crate::state::{AudioEvent, AudioState, MixerSettings, sanitize_range};

/// Maximum simultaneous discrete event voices (fixed inline pool; zero heap
/// allocations on the audio thread).
const MAX_EVENT_VOICES: usize = 16;

/// Control update sub-block size (samples) matching `fundsp::MAX_BUFFER_SIZE`.
const SUB_BLOCK: usize = 64;

/// One-pole exponential parameter smoother (`y += (target - y) * alpha`).
#[derive(Clone, Copy, Debug)]
struct Slew {
    value: f32,
    target: f32,
    alpha: f32,
    snap_zero: bool,
}

impl Slew {
    fn new(initial: f32, tau_s: f32, sample_rate: f64, snap_zero: bool) -> Self {
        let dt = 1.0 / sample_rate.max(8_000.0);
        let alpha = (1.0 - (-dt / (tau_s as f64).max(1e-4)).exp()) as f32;
        Self { value: initial, target: initial, alpha, snap_zero }
    }

    #[inline]
    fn set_target(&mut self, target: f32) {
        if target.is_finite() {
            self.target = target;
        }
    }

    #[inline]
    fn tick(&mut self) -> f32 {
        self.value += (self.target - self.value) * self.alpha;
        if self.snap_zero && self.target == 0.0 && self.value.abs() < 1e-6 {
            self.value = 0.0;
        }
        self.value
    }

    #[inline]
    fn current(&self) -> f32 {
        self.value
    }
}

/// Smoothstep `0..1` ramp between `edge0` and `edge1`.
#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Simple deterministic xorshift32 noise generator for inline event voices
/// (zero allocations, zero locks).
#[derive(Clone, Copy, Debug)]
struct VoiceRng(u32);

impl VoiceRng {
    fn new(seed: u32) -> Self {
        Self(if seed == 0 { 0x6d2b_79f5 } else { seed })
    }

    #[inline]
    fn next_f32(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        // Signed [-1, 1]
        (x as i32 as f32) * (1.0 / i32::MAX as f32)
    }
}

/// Two cascaded one-pole low-pass filters (~12 dB/oct) for distance muffling
/// of discrete event voices.
#[derive(Clone, Copy, Debug, Default)]
struct DualLowpass {
    s1: f32,
    s2: f32,
    alpha: f32,
}

impl DualLowpass {
    fn new(cutoff_hz: f32, sample_rate: f64) -> Self {
        let fc = cutoff_hz.clamp(25.0, (sample_rate as f32) * 0.42);
        let alpha = (1.0 - (-TAU * fc / sample_rate as f32).exp()).clamp(0.0005, 0.999);
        Self { s1: 0.0, s2: 0.0, alpha }
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        self.s1 += (x - self.s1) * self.alpha;
        self.s2 += (self.s1 - self.s2) * self.alpha;
        self.s2
    }
}

#[derive(Clone, Copy, Debug)]
enum VoiceKind {
    Impact {
        start_freq: f32,
        end_freq: f32,
        pitch_tau: f32,
        body_tau: f32,
        blast_tau: f32,
        comet: bool,
        air_coupling: f32,
        phase: f32,
    },
    GeologicalRumble {
        attack_s: f32,
        decay_tau: f32,
        sub_freq: f32,
        phase: f32,
    },
}

#[derive(Clone, Copy, Debug)]
struct EventVoice {
    active: bool,
    delay_samples: u64,
    elapsed_s: f32,
    max_duration_s: f32,
    gain: f32,
    pan_l: f32,
    pan_r: f32,
    lpf_l: DualLowpass,
    lpf_r: DualLowpass,
    rng_l: VoiceRng,
    rng_r: VoiceRng,
    kind: VoiceKind,
}

impl EventVoice {
    fn inactive() -> Self {
        Self {
            active: false,
            delay_samples: 0,
            elapsed_s: 0.0,
            max_duration_s: 0.0,
            gain: 0.0,
            pan_l: 0.707,
            pan_r: 0.707,
            lpf_l: DualLowpass::default(),
            lpf_r: DualLowpass::default(),
            rng_l: VoiceRng::new(1),
            rng_r: VoiceRng::new(2),
            kind: VoiceKind::GeologicalRumble {
                attack_s: 0.4,
                decay_tau: 2.0,
                sub_freq: 42.0,
                phase: 0.0,
            },
        }
    }

    fn spawn(event: AudioEvent, altitude_radii: f32, sample_rate: f64, seed: u32) -> Self {
        let ev = event.sanitized();
        let alt = sanitize_range(altitude_radii, 0.0, 10.0, 0.5);
        // Subtle deterministic stereo offset per event so repeated impacts
        // don't collapse to dead mono.
        let pan = (((seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223) >> 16) as f32) / 65535.0 - 0.5) * 0.45;
        let angle = (pan + 0.5) * (PI * 0.5);
        let (pan_l, pan_r) = (angle.cos(), angle.sin());

        match ev {
            AudioEvent::Impact { angular_distance_rad, diameter_km, comet, pressure_bar } => {
                // Physical distance cue: flash first, boom later (~0.85 s/rad + altitude lag).
                let delay_s = 0.015 + angular_distance_rad * 0.85 + alt.min(4.0) * 0.12;
                let delay_samples = (delay_s as f64 * sample_rate).round().max(0.0) as u64;

                // Distance attenuation and high-frequency atmospheric muffling.
                let dist_atten = 1.0 / (1.0 + 1.9 * angular_distance_rad + 0.35 * alt);
                let cutoff_hz = (1950.0 * (-1.65 * angular_distance_rad).exp()).clamp(75.0, 1950.0);

                // Size scales sub-bass depth and rumble tail (large things are slow).
                let size_scale = (diameter_km / 10.0).clamp(0.15, 25.0).powf(0.35);
                let start_freq = (96.0 / size_scale.powf(0.45)).clamp(38.0, 140.0);
                let end_freq = (27.0 / size_scale.powf(0.3)).clamp(16.0, 38.0);
                let body_tau = (0.75 * size_scale).clamp(0.35, 3.2);
                let blast_tau = (0.55 * size_scale).clamp(0.25, 2.4);
                let pitch_tau = (0.28 * size_scale).clamp(0.12, 1.1);
                let air_coupling = (0.22 + 0.78 * (pressure_bar / (pressure_bar + 0.25))).clamp(0.22, 1.0);
                let gain = (0.68 * dist_atten * (0.65 + 0.35 * size_scale.min(2.2))).clamp(0.02, 0.88);
                let max_duration_s = (body_tau * 6.0).clamp(2.2, 8.5);

                Self {
                    active: true,
                    delay_samples,
                    elapsed_s: 0.0,
                    max_duration_s,
                    gain,
                    pan_l,
                    pan_r,
                    lpf_l: DualLowpass::new(cutoff_hz, sample_rate),
                    lpf_r: DualLowpass::new(cutoff_hz * 0.96, sample_rate),
                    rng_l: VoiceRng::new(seed ^ 0xA5A5_1357),
                    rng_r: VoiceRng::new(seed.wrapping_mul(37) ^ 0x5A5A_2468),
                    kind: VoiceKind::Impact {
                        start_freq,
                        end_freq,
                        pitch_tau,
                        body_tau,
                        blast_tau,
                        comet,
                        air_coupling,
                        phase: 0.0,
                    },
                }
            }
            AudioEvent::GeologicalRumble { angular_distance_rad, strength } => {
                let delay_s = 0.025 + angular_distance_rad * 0.65 + alt.min(4.0) * 0.08;
                let delay_samples = (delay_s as f64 * sample_rate).round().max(0.0) as u64;
                let dist_atten = 1.0 / (1.0 + 1.6 * angular_distance_rad + 0.30 * alt);
                let cutoff_hz = (125.0 * (-0.85 * angular_distance_rad).exp()).clamp(42.0, 125.0);
                let gain = (0.34 * dist_atten * (strength / 1.5).clamp(0.25, 1.8)).clamp(0.015, 0.48);

                Self {
                    active: true,
                    delay_samples,
                    elapsed_s: 0.0,
                    max_duration_s: 6.5,
                    gain,
                    pan_l,
                    pan_r,
                    lpf_l: DualLowpass::new(cutoff_hz, sample_rate),
                    lpf_r: DualLowpass::new(cutoff_hz * 0.94, sample_rate),
                    rng_l: VoiceRng::new(seed ^ 0x3C3C_7777),
                    rng_r: VoiceRng::new(seed.wrapping_mul(53) ^ 0xC3C3_9999),
                    kind: VoiceKind::GeologicalRumble {
                        attack_s: 0.45,
                        decay_tau: 1.55,
                        sub_freq: 36.0 + (seed % 9) as f32,
                        phase: 0.0,
                    },
                }
            }
        }
    }

    #[inline]
    fn tick(&mut self, dt: f32) -> (f32, f32) {
        if !self.active {
            return (0.0, 0.0);
        }
        if self.delay_samples > 0 {
            self.delay_samples -= 1;
            return (0.0, 0.0);
        }
        let t = self.elapsed_s;
        self.elapsed_s += dt;
        if t >= self.max_duration_s {
            self.active = false;
            return (0.0, 0.0);
        }

        let n_l = self.rng_l.next_f32();
        let n_r = self.rng_r.next_f32();

        match &mut self.kind {
            VoiceKind::Impact {
                start_freq,
                end_freq,
                pitch_tau,
                body_tau,
                blast_tau,
                comet,
                air_coupling,
                phase,
            } => {
                // Smooth ~12 ms attack to avoid click, then exponential decay.
                let attack = (t / 0.012).min(1.0);
                let freq = *end_freq + (*start_freq - *end_freq) * (-t / *pitch_tau).exp();
                *phase = (*phase + freq * dt).fract();
                let sub_env = attack * (-t / *body_tau).exp();
                let sub = (*phase * TAU).sin() * 0.65 + (*phase * TAU * 1.5).sin() * 0.18;

                let blast_env = attack * (-t / *blast_tau).exp() * *air_coupling;
                // Icy comets carry a crisp volatile hiss before the deep boom.
                let comet_hiss = if *comet {
                    0.35 * attack * (-t / (*blast_tau * 0.45)).exp()
                } else {
                    0.0
                };
                let noise_l = self.lpf_l.tick(n_l * (blast_env + comet_hiss));
                let noise_r = self.lpf_r.tick(n_r * (blast_env + comet_hiss));

                let body = sub * sub_env * 0.72;
                let l = (body * self.pan_l + noise_l) * self.gain;
                let r = (body * self.pan_r + noise_r) * self.gain;
                (l, r)
            }
            VoiceKind::GeologicalRumble { attack_s, decay_tau, sub_freq, phase } => {
                let attack = (t / *attack_s).min(1.0);
                let attack_smooth = attack * attack * (3.0 - 2.0 * attack);
                let env = attack_smooth * (-(t - *attack_s).max(0.0) / *decay_tau).exp();
                *phase = (*phase + *sub_freq * dt).fract();
                let sub = (*phase * TAU).sin() * 0.35;
                let rumble_l = self.lpf_l.tick(n_l) * 1.8 + sub;
                let rumble_r = self.lpf_r.tick(n_r) * 1.8 + sub;
                (rumble_l * env * self.gain * self.pan_l, rumble_r * env * self.gain * self.pan_r)
            }
        }
    }
}

/// Build the orbital planet hum bed (stereo `fundsp` graph): deep, slow,
/// non-repeating sub-harmonic drone.
fn build_orbital_hum(sample_rate: f64) -> Box<dyn AudioUnit> {
    // Incommensurate slow modulators (~43 s, ~27 s, ~19 s) prevent rhythmic beating.
    let mod_l = sine_hz::<f32>(0.023) * 0.14 + 0.86;
    let mod_r = sine_hz::<f32>(0.037) * 0.14 + 0.86;
    let mod_ov = sine_hz::<f32>(0.053) * 0.25 + 0.75;

    let left = ((sine_hz::<f32>(48.0) * 0.45 + sine_hz::<f32>(72.0) * 0.24) * mod_l
        + sine_hz::<f32>(96.19) * 0.12 * mod_ov.clone())
        >> lowpass_hz::<f32>(185.0, 0.7);
    let right = ((sine_hz::<f32>(48.07) * 0.45 + sine_hz::<f32>(71.93) * 0.24) * mod_r
        + sine_hz::<f32>(95.81) * 0.12 * mod_ov)
        >> lowpass_hz::<f32>(185.0, 0.7);

    let mut unit: Box<dyn AudioUnit> = Box::new(left | right);
    unit.set_sample_rate(sample_rate);
    unit.set_hash(0x101);
    unit.allocate();
    unit
}

/// Build the atmospheric descent wind bed (stereo `fundsp` graph) with a
/// shared filter cutoff driven by air pressure and wind speed.
fn build_atmo_wind(sample_rate: f64, cutoff: &Shared) -> Box<dyn AudioUnit> {
    let c_l = var(cutoff);
    let c_r = var(cutoff) * 1.07;
    let left = ((pink::<f32>() | c_l) >> bandpass_q::<f32>(0.9)) >> lowpass_hz::<f32>(1400.0, 0.7);
    let right = ((pink::<f32>() | c_r) >> bandpass_q::<f32>(0.9)) >> lowpass_hz::<f32>(1400.0, 0.7);

    let mut unit: Box<dyn AudioUnit> = Box::new(left | right);
    unit.set_sample_rate(sample_rate);
    unit.set_hash(0x202);
    unit.allocate();
    unit
}

/// Build the ocean surf bed: continuous slowly swelling pink/brown noise
/// modulated by incommensurate drift waves (no metronomic beat).
fn build_ocean_surf(sample_rate: f64) -> Box<dyn AudioUnit> {
    let swell_l = (sine_hz::<f32>(0.067) * 0.16 + sine_hz::<f32>(0.109) * 0.10) + 0.74;
    let swell_r = (sine_hz::<f32>(0.079) * 0.16 + sine_hz::<f32>(0.043) * 0.10) + 0.74;

    let left = ((pink::<f32>() * 0.65 + brown::<f32>() * 0.45) * swell_l) >> lowpass_hz::<f32>(480.0, 0.75);
    let right = ((pink::<f32>() * 0.65 + brown::<f32>() * 0.45) * swell_r) >> lowpass_hz::<f32>(450.0, 0.75);

    let mut unit: Box<dyn AudioUnit> = Box::new(left | right);
    unit.set_sample_rate(sample_rate);
    unit.set_hash(0x303);
    unit.allocate();
    unit
}

/// Build the open-land surface wind bed with a shared center frequency.
fn build_land_wind(sample_rate: f64, cutoff: &Shared) -> Box<dyn AudioUnit> {
    let c_l = var(cutoff);
    let c_r = var(cutoff) * 0.93;
    let left = (pink::<f32>() | c_l) >> bandpass_q::<f32>(1.15);
    let right = (pink::<f32>() | c_r) >> bandpass_q::<f32>(1.15);

    let mut unit: Box<dyn AudioUnit> = Box::new(left | right);
    unit.set_sample_rate(sample_rate);
    unit.set_hash(0x404);
    unit.allocate();
    unit
}

/// Build the rainfall texture bed: high-band-passed rain wash.
fn build_rain_bed(sample_rate: f64) -> Box<dyn AudioUnit> {
    let left = (noise() * 0.55 + pink::<f32>() * 0.45) >> bandpass_hz::<f32>(2550.0, 0.75) >> highpass_hz::<f32>(1100.0, 0.7);
    let right = (noise() * 0.55 + pink::<f32>() * 0.45) >> bandpass_hz::<f32>(2700.0, 0.75) >> highpass_hz::<f32>(1100.0, 0.7);

    let mut unit: Box<dyn AudioUnit> = Box::new(left | right);
    unit.set_sample_rate(sample_rate);
    unit.set_hash(0x505);
    unit.allocate();
    unit
}

/// Build the cold ice / snow bed: thin high resonant air + faint glassy overtone.
fn build_ice_bed(sample_rate: f64) -> Box<dyn AudioUnit> {
    let drift_l = sine_hz::<f32>(0.041) * 0.30 + 0.70;
    let drift_r = sine_hz::<f32>(0.059) * 0.30 + 0.70;

    let left = (noise() >> bandpass_hz::<f32>(2150.0, 4.2)) * 0.55
        + (noise() >> bandpass_hz::<f32>(3320.0, 5.5)) * 0.35
        + sine_hz::<f32>(1396.9) * 0.035 * drift_l;
    let right = (noise() >> bandpass_hz::<f32>(2290.0, 4.2)) * 0.55
        + (noise() >> bandpass_hz::<f32>(3180.0, 5.5)) * 0.35
        + sine_hz::<f32>(2093.0) * 0.030 * drift_r;

    let mut unit: Box<dyn AudioUnit> = Box::new(left | right);
    unit.set_sample_rate(sample_rate);
    unit.set_hash(0x606);
    unit.allocate();
    unit
}

/// Build the forest canopy rustle bed: soft mid-high organic breeze texture.
fn build_forest_bed(sample_rate: f64) -> Box<dyn AudioUnit> {
    let breeze_l = sine_hz::<f32>(0.083) * 0.22 + 0.78;
    let breeze_r = sine_hz::<f32>(0.127) * 0.22 + 0.78;

    let left = ((pink::<f32>() * 0.7 + noise() * 0.3) >> bandpass_hz::<f32>(1480.0, 1.35)) * breeze_l;
    let right = ((pink::<f32>() * 0.7 + noise() * 0.3) >> bandpass_hz::<f32>(1620.0, 1.35)) * breeze_r;

    let mut unit: Box<dyn AudioUnit> = Box::new(left | right);
    unit.set_sample_rate(sample_rate);
    unit.set_hash(0x707);
    unit.allocate();
    unit
}

/// Build the continuous climate tonal pad: warm open-fifth chord filtered by a
/// temperature-driven low-pass cutoff.
fn build_climate_pad(sample_rate: f64, cutoff: &Shared) -> Box<dyn AudioUnit> {
    let c_l = var(cutoff);
    let c_r = var(cutoff) * 1.04;
    let breathe_l = sine_hz::<f32>(0.031) * 0.12 + 0.88;
    let breathe_r = sine_hz::<f32>(0.047) * 0.12 + 0.88;

    let chord_l = (soft_saw_hz(110.0) * 0.28
        + soft_saw_hz(164.81) * 0.22
        + soft_saw_hz(246.94) * 0.18
        + soft_saw_hz(329.63) * 0.14
        + sine_hz::<f32>(493.88) * 0.12
        + sine_hz::<f32>(659.25) * 0.09)
        * breathe_l;
    let chord_r = (soft_saw_hz(110.22) * 0.28
        + soft_saw_hz(164.59) * 0.22
        + soft_saw_hz(247.18) * 0.18
        + soft_saw_hz(329.30) * 0.14
        + sine_hz::<f32>(494.20) * 0.12
        + sine_hz::<f32>(658.90) * 0.09)
        * breathe_r;

    let left = (chord_l | c_l) >> lowpass_q::<f32>(0.75);
    let right = (chord_r | c_r) >> lowpass_q::<f32>(0.75);

    let mut unit: Box<dyn AudioUnit> = Box::new(left | right);
    unit.set_sample_rate(sample_rate);
    unit.set_hash(0x808);
    unit.allocate();
    unit
}

/// Build the sparse high shimmer that lingers when a world freezes into a
/// snowball state (`global_temp_c < -15 °C`).
fn build_snowball_shimmer(sample_rate: f64) -> Box<dyn AudioUnit> {
    let l = (sine_hz::<f32>(880.0) * 0.5 + sine_hz::<f32>(1318.5) * 0.35) * (sine_hz::<f32>(0.029) * 0.35 + 0.65);
    let r = (sine_hz::<f32>(880.6) * 0.5 + sine_hz::<f32>(1760.0) * 0.28) * (sine_hz::<f32>(0.043) * 0.35 + 0.65);

    let mut unit: Box<dyn AudioUnit> = Box::new(l | r);
    unit.set_sample_rate(sample_rate);
    unit.set_hash(0x909);
    unit.allocate();
    unit
}

/// Build the deep continuous geological rumble bed (local volcanic glow / high
/// tectonic vigour).
fn build_geo_rumble(sample_rate: f64) -> Box<dyn AudioUnit> {
    let left = brown::<f32>() >> lowpass_hz::<f32>(82.0, 0.8);
    let right = brown::<f32>() >> lowpass_hz::<f32>(76.0, 0.8);

    let mut unit: Box<dyn AudioUnit> = Box::new(left | right);
    unit.set_sample_rate(sample_rate);
    unit.set_hash(0xA0A);
    unit.allocate();
    unit
}

/// Deterministic, hardware-independent stereo procedural synthesizer.
///
/// Can be driven directly from unit tests via [`AudioEngine::render_block`] or
/// hosted on the dedicated real-time audio thread via [`crate::AudioHandle`].
pub struct AudioEngine {
    sample_rate: f64,
    dt: f32,
    state: AudioState,
    mixer: MixerSettings,

    // Continuous procedural beds (`fundsp` graphs).
    orbital_hum: Box<dyn AudioUnit>,
    atmo_wind: Box<dyn AudioUnit>,
    ocean_surf: Box<dyn AudioUnit>,
    land_wind: Box<dyn AudioUnit>,
    rain_bed: Box<dyn AudioUnit>,
    ice_bed: Box<dyn AudioUnit>,
    forest_bed: Box<dyn AudioUnit>,
    climate_pad: Box<dyn AudioUnit>,
    snowball_shimmer: Box<dyn AudioUnit>,
    geo_rumble: Box<dyn AudioUnit>,
    dc_block: Box<dyn AudioUnit>,

    // Shared filter cutoffs fed smoothly into `fundsp` graphs.
    atmo_cutoff_shared: Shared,
    land_wind_cutoff_shared: Shared,
    climate_cutoff_shared: Shared,

    // Exponential parameter smoothers (per-sample).
    g_orbital: Slew,
    g_atmo_wind: Slew,
    g_ocean: Slew,
    g_land_wind: Slew,
    g_rain: Slew,
    g_ice: Slew,
    g_forest: Slew,
    g_climate_pad: Slew,
    g_snowball: Slew,
    g_geo_rumble: Slew,

    f_atmo_cutoff: Slew,
    f_land_wind_cutoff: Slew,
    f_climate_cutoff: Slew,

    g_master: Slew,
    g_ambience: Slew,
    g_events: Slew,

    // Inline discrete event voice pool.
    voices: [EventVoice; MAX_EVENT_VOICES],
    event_counter: u32,
}

impl AudioEngine {
    /// Construct a new procedural audio engine at `sample_rate` Hz (clamped to
    /// `8_000..=192_000` Hz for safety).
    pub fn new(sample_rate: f64) -> Self {
        let sr = if sample_rate.is_finite() { sample_rate.clamp(8_000.0, 192_000.0) } else { 48_000.0 };
        let atmo_cutoff_shared = shared(340.0);
        let land_wind_cutoff_shared = shared(420.0);
        let climate_cutoff_shared = shared(620.0);

        let mut dc_block: Box<dyn AudioUnit> = Box::new(dcblock_hz::<f32>(18.0) | dcblock_hz::<f32>(18.0));
        dc_block.set_sample_rate(sr);
        dc_block.allocate();

        let state = AudioState::default();
        let mixer = MixerSettings::default();

        let mut engine = Self {
            sample_rate: sr,
            dt: (1.0 / sr) as f32,
            state,
            mixer,

            orbital_hum: build_orbital_hum(sr),
            atmo_wind: build_atmo_wind(sr, &atmo_cutoff_shared),
            ocean_surf: build_ocean_surf(sr),
            land_wind: build_land_wind(sr, &land_wind_cutoff_shared),
            rain_bed: build_rain_bed(sr),
            ice_bed: build_ice_bed(sr),
            forest_bed: build_forest_bed(sr),
            climate_pad: build_climate_pad(sr, &climate_cutoff_shared),
            snowball_shimmer: build_snowball_shimmer(sr),
            geo_rumble: build_geo_rumble(sr),
            dc_block,

            atmo_cutoff_shared,
            land_wind_cutoff_shared,
            climate_cutoff_shared,

            g_orbital: Slew::new(0.24, 0.35, sr, true),
            g_atmo_wind: Slew::new(0.0, 0.30, sr, true),
            g_ocean: Slew::new(0.0, 0.35, sr, true),
            g_land_wind: Slew::new(0.0, 0.35, sr, true),
            g_rain: Slew::new(0.0, 0.40, sr, true),
            g_ice: Slew::new(0.0, 0.40, sr, true),
            g_forest: Slew::new(0.0, 0.40, sr, true),
            g_climate_pad: Slew::new(0.10, 0.80, sr, true),
            g_snowball: Slew::new(0.0, 0.80, sr, true),
            g_geo_rumble: Slew::new(0.0, 0.55, sr, true),

            f_atmo_cutoff: Slew::new(340.0, 0.35, sr, false),
            f_land_wind_cutoff: Slew::new(420.0, 0.35, sr, false),
            f_climate_cutoff: Slew::new(620.0, 0.80, sr, false),

            g_master: Slew::new(mixer.master, 0.035, sr, true),
            g_ambience: Slew::new(mixer.ambience, 0.05, sr, true),
            g_events: Slew::new(mixer.events, 0.05, sr, true),

            voices: [EventVoice::inactive(); MAX_EVENT_VOICES],
            event_counter: 1,
        };
        engine.recompute_targets();
        engine
    }

    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    /// Update the target physical state (slewed smoothly on subsequent renders).
    pub fn set_state(&mut self, state: AudioState) {
        self.state = state.sanitized();
        self.recompute_targets();
    }

    /// Update the target mixer levels and mute state (slewed click-free).
    pub fn set_mixer(&mut self, mixer: MixerSettings) {
        self.mixer = mixer.sanitized();
        let master_target = if self.mixer.muted { 0.0 } else { self.mixer.master };
        self.g_master.set_target(master_target);
        self.g_ambience.set_target(self.mixer.ambience);
        self.g_events.set_target(self.mixer.events);
    }

    /// Trigger a discrete event (impact boom or geological rumble).
    pub fn trigger_event(&mut self, event: AudioEvent) {
        self.event_counter = self.event_counter.wrapping_add(1);
        let voice = EventVoice::spawn(event, self.state.altitude_radii, self.sample_rate, self.event_counter);

        // Prefer a free slot; otherwise steal the oldest active voice.
        if let Some(slot) = self.voices.iter_mut().find(|v| !v.active) {
            *slot = voice;
            return;
        }
        if let Some(oldest) = self
            .voices
            .iter_mut()
            .max_by(|a, b| a.elapsed_s.total_cmp(&b.elapsed_s))
        {
            *oldest = voice;
        }
    }

    /// Number of currently active discrete event voices (including delayed ones).
    pub fn active_event_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    /// Map physical [`AudioState`] onto target gains and filter cutoffs.
    fn recompute_targets(&mut self) {
        let s = self.state;
        let c = s.surface_closeness;

        // Atmospheric coupling: 0 in vacuum, ~0.77 at 1 bar, saturating smoothly
        // toward 1.0 on dense worlds.
        let air = (s.pressure_bar / (s.pressure_bar + 0.3)).clamp(0.0, 1.0);
        let wind_norm = (s.wind_speed_m_s / 18.0).clamp(0.0, 1.5);

        // 1. Orbital hum: strongest in orbit, fades gently as you reach the ground.
        let orbital_w = (1.0 - smoothstep(0.15, 0.92, c)) * (0.65 + 0.35 * (s.altitude_radii / 3.0).clamp(0.0, 1.0));
        self.g_orbital.set_target(0.28 * orbital_w);

        // 2. Atmospheric descent wind: swells through mid-altitude descent, scaled
        // by air density and local wind speed.
        let descent_bell = smoothstep(0.08, 0.50, c) * (1.0 - 0.55 * smoothstep(0.75, 1.0, c));
        self.g_atmo_wind.set_target(0.26 * descent_bell * air * (0.45 + 0.55 * wind_norm.min(1.0)));
        self.f_atmo_cutoff.set_target((210.0 + 420.0 * wind_norm.min(1.2) + 120.0 * air).clamp(160.0, 880.0));

        // 3. Surface beds: enter smoothly as camera approaches the surface.
        let surface = smoothstep(0.32, 0.95, c) * air;
        let ice = s.ice_cover;
        let unfrozen = 1.0 - ice;
        let sea_w = (1.0 - s.land_fraction) * unfrozen;
        let land_w = s.land_fraction * unfrozen;

        // Ocean surf: warm broad wash over liquid ocean.
        self.g_ocean.set_target(0.32 * surface * sea_w * (0.55 + 0.45 * wind_norm.min(1.0)));

        // Open land wind: stronger when exposed (less dense canopy) and windy.
        let exposure = 1.0 - 0.45 * s.forest_cover;
        self.g_land_wind.set_target(0.25 * surface * land_w * exposure * (0.35 + 0.65 * wind_norm.min(1.2)));
        self.f_land_wind_cutoff.set_target((260.0 + 540.0 * wind_norm.min(1.25)).clamp(220.0, 1050.0));

        // Rainfall texture: liquid precipitation when not frozen.
        let rain_intensity = (1.0 - (-s.precip_m_yr / 1.2).exp()).clamp(0.0, 1.0);
        self.g_rain.set_target(0.22 * surface * rain_intensity * unfrozen);

        // Ice / snow crystalline texture.
        self.g_ice.set_target(0.24 * surface * ice * (0.55 + 0.45 * wind_norm.min(1.0)));

        // Forest canopy rustle (land + woody canopy + breeze).
        let forest_w = s.land_fraction * s.forest_cover * unfrozen;
        self.g_forest.set_target(0.26 * surface * forest_w * (0.45 + 0.55 * wind_norm.min(1.0)));

        // 4. Climate tonal pad: warmth brightens cutoff, ice ages darken, snowball
        // thins the warm pad out leaving a sparse high shimmer.
        let temp_norm = ((s.global_temp_c + 25.0) / 65.0).clamp(0.0, 1.0);
        let snowball_w = 1.0 - smoothstep(-28.0, -10.0, s.global_temp_c);
        let warm_body = 1.0 - 0.85 * snowball_w;
        // Biodiversity adds gentle richness to the pad.
        let bio_lift = 0.72 + 0.28 * s.biodiversity;
        self.g_climate_pad.set_target(0.11 * warm_body * bio_lift);
        self.g_snowball.set_target(0.055 * snowball_w);
        self.f_climate_cutoff.set_target((135.0 + 1320.0 * temp_norm * temp_norm).clamp(130.0, 1550.0));

        // 5. Geological ambient rumble: local volcanic glow + high global mantle vigour.
        let global_geo = ((s.tectonic_vigor - 1.15) / 2.5).clamp(0.0, 1.0) * 0.35;
        let local_geo = s.volcanic_activity * (0.35 + 0.65 * smoothstep(0.25, 0.9, c));
        let pause_scale = if s.paused { 0.35 } else { 1.0 };
        self.g_geo_rumble.set_target(0.28 * (local_geo + global_geo).min(1.0) * pause_scale);
    }

    /// Render an interleaved stereo `f32` buffer (`[L0, R0, L1, R1, ...]`).
    ///
    /// Guarantees every written sample is finite and bounded within `[-0.98, 0.98]`.
    pub fn render_block(&mut self, out_lr: &mut [f32]) {
        let frames = out_lr.len() / 2;
        let mut frame = 0;

        while frame < frames {
            let chunk = std::cmp::min(frames - frame, SUB_BLOCK);

            // Push slewed filter cutoffs into `fundsp` shared controls once per sub-block.
            self.atmo_cutoff_shared.set_value(self.f_atmo_cutoff.current());
            self.land_wind_cutoff_shared.set_value(self.f_land_wind_cutoff.current());
            self.climate_cutoff_shared.set_value(self.f_climate_cutoff.current());

            for i in 0..chunk {
                // Advance cutoff smoothers at sample rate so sub-block transitions stay silky.
                let _ = self.f_atmo_cutoff.tick();
                let _ = self.f_land_wind_cutoff.tick();
                let _ = self.f_climate_cutoff.tick();

                let g_orb = self.g_orbital.tick();
                let g_atm = self.g_atmo_wind.tick();
                let g_oce = self.g_ocean.tick();
                let g_lnd = self.g_land_wind.tick();
                let g_rai = self.g_rain.tick();
                let g_ice = self.g_ice.tick();
                let g_for = self.g_forest.tick();
                let g_cli = self.g_climate_pad.tick();
                let g_sno = self.g_snowball.tick();
                let g_geo = self.g_geo_rumble.tick();

                let g_mas = self.g_master.tick();
                let g_amb = self.g_ambience.tick();
                let g_evt = self.g_events.tick();

                // Tick continuous procedural beds.
                let (orb_l, orb_r) = self.orbital_hum.get_stereo();
                let (atm_l, atm_r) = self.atmo_wind.get_stereo();
                let (oce_l, oce_r) = self.ocean_surf.get_stereo();
                let (lnd_l, lnd_r) = self.land_wind.get_stereo();
                let (rai_l, rai_r) = self.rain_bed.get_stereo();
                let (ice_l, ice_r) = self.ice_bed.get_stereo();
                let (for_l, for_r) = self.forest_bed.get_stereo();
                let (cli_l, cli_r) = self.climate_pad.get_stereo();
                let (sno_l, sno_r) = self.snowball_shimmer.get_stereo();
                let (geo_l, geo_r) = self.geo_rumble.get_stereo();

                let amb_l = orb_l * g_orb
                    + atm_l * g_atm
                    + oce_l * g_oce
                    + lnd_l * g_lnd
                    + rai_l * g_rai
                    + ice_l * g_ice
                    + for_l * g_for
                    + cli_l * g_cli
                    + sno_l * g_sno
                    + geo_l * g_geo;
                let amb_r = orb_r * g_orb
                    + atm_r * g_atm
                    + oce_r * g_oce
                    + lnd_r * g_lnd
                    + rai_r * g_rai
                    + ice_r * g_ice
                    + for_r * g_for
                    + cli_r * g_cli
                    + sno_r * g_sno
                    + geo_r * g_geo;

                // Sum active discrete event voices.
                let (mut ev_l, mut ev_r) = (0.0f32, 0.0f32);
                for v in &mut self.voices {
                    if v.active {
                        let (vl, vr) = v.tick(self.dt);
                        ev_l += vl;
                        ev_r += vr;
                    }
                }

                let raw_l = amb_l * g_amb + ev_l * g_evt;
                let raw_r = amb_r * g_amb + ev_r * g_evt;

                // DC-block then apply master/mute gain (so muted output reaches bit-exact 0.0).
                let mut dc_out = [0.0f32; 2];
                self.dc_block.tick(&[raw_l, raw_r], &mut dc_out);

                let out_l = if g_mas == 0.0 { 0.0 } else { soft_limit(dc_out[0] * g_mas) };
                let out_r = if g_mas == 0.0 { 0.0 } else { soft_limit(dc_out[1] * g_mas) };

                let idx = (frame + i) * 2;
                out_lr[idx] = out_l;
                out_lr[idx + 1] = out_r;
            }

            frame += chunk;
        }

        // If caller passed an odd-length buffer, zero the trailing sample safely.
        if out_lr.len() % 2 == 1 {
            out_lr[out_lr.len() - 1] = 0.0;
        }
    }
}

/// Gentle soft-clipping limiter with finite guard so no click, clip, or NaN
/// ever reaches the audio device.
#[inline]
fn soft_limit(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    let ax = x.abs();
    let y = if ax <= 0.85 {
        x
    } else {
        x.signum() * (0.85 + 0.13 * ((ax - 0.85) / 0.13).tanh())
    };
    y.clamp(-0.98, 0.98)
}
