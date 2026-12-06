//! Dedicated audio supervisor thread (`cpal`) and graceful headless fallback.
//!
//! Device discovery and `cpal::Stream` ownership happen on a dedicated
//! `"planetsim-audio"` thread so audio initialization never stalls the Bevy
//! main thread, and WASAPI/CoreAudio/ALSA streams are always dropped on the
//! thread that created them. The real-time audio callback reads [`AudioState`],
//! [`MixerSettings`], and [`AudioEvent`]s strictly through the wait-free
//! [`AtomicBridge`] — never locking, blocking, or touching the sim/render
//! threads.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig};

use crate::dsp::AudioEngine;
use crate::state::{AtomicBridge, AudioEvent, AudioState, MixerSettings};

/// Runtime status of the audio output backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioStatus {
    /// Output thread is still opening the audio device.
    Initializing,
    /// Streaming live procedural audio to a hardware output device.
    Active,
    /// Running silently without audio hardware (headless, disabled, demo mode,
    /// or no output device available).
    Headless,
}

impl AudioStatus {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Active,
            2 => Self::Headless,
            _ => Self::Initializing,
        }
    }

    fn as_u8(self) -> u8 {
        match self {
            Self::Initializing => 0,
            Self::Active => 1,
            Self::Headless => 2,
        }
    }
}

/// Startup configuration for [`AudioHandle`].
#[derive(Clone, Debug)]
pub struct AudioConfig {
    /// When `false`, start directly in silent headless mode without probing
    /// audio hardware.
    pub enabled: bool,
    pub initial_state: AudioState,
    pub initial_mixer: MixerSettings,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            initial_state: AudioState::default(),
            initial_mixer: MixerSettings::default(),
        }
    }
}

impl AudioConfig {
    /// Build configuration from the current process environment: disables audio
    /// automatically when `PLANETSIM_NO_AUDIO` or `PLANETSIM_DEMO` is set
    /// (unless explicitly `"0"` / `"false"` / `"off"`).
    pub fn from_env() -> Self {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// Testable variant of [`Self::from_env`] using an arbitrary env lookup.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let truthy = |k: &str| {
            get(k).is_some_and(|v| {
                let s = v.trim();
                !s.is_empty()
                    && s != "0"
                    && !s.eq_ignore_ascii_case("false")
                    && !s.eq_ignore_ascii_case("off")
            })
        };
        let muted = truthy("PLANETSIM_MUTE");
        let enabled = !truthy("PLANETSIM_NO_AUDIO") && !truthy("PLANETSIM_DEMO");
        Self {
            enabled,
            initial_state: AudioState::default(),
            initial_mixer: MixerSettings { muted, ..MixerSettings::default() },
        }
    }
}

/// Non-blocking handle to the background procedural audio engine.
///
/// Dropping the handle signals the audio thread to stop and joins it cleanly.
pub struct AudioHandle {
    bridge: Arc<AtomicBridge>,
    status: Arc<AtomicU8>,
    thread: Option<JoinHandle<()>>,
}

impl AudioHandle {
    /// Spawn the procedural audio engine according to `config`.
    ///
    /// Never fails or panics: if `config.enabled` is `false`, or if no audio
    /// output device can be opened, the handle enters [`AudioStatus::Headless`]
    /// and accepts state/event pushes silently.
    pub fn spawn(config: AudioConfig) -> Self {
        let bridge = Arc::new(AtomicBridge::new(config.initial_state, config.initial_mixer));
        if !config.enabled {
            return Self {
                bridge,
                status: Arc::new(AtomicU8::new(AudioStatus::Headless.as_u8())),
                thread: None,
            };
        }

        let status = Arc::new(AtomicU8::new(AudioStatus::Initializing.as_u8()));
        let b = bridge.clone();
        let st = status.clone();
        let thread = thread::Builder::new()
            .name("planetsim-audio".into())
            .spawn(move || run_audio_thread(b, st))
            .ok();

        if thread.is_none() {
            status.store(AudioStatus::Headless.as_u8(), Ordering::Release);
        }

        Self { bridge, status, thread }
    }

    /// Create an explicitly silent headless handle (no audio device or thread).
    pub fn headless() -> Self {
        Self::spawn(AudioConfig { enabled: false, ..AudioConfig::default() })
    }

    /// Push the latest camera/planet state without blocking.
    #[inline]
    pub fn set_state(&self, state: AudioState) {
        self.bridge.store_state(state);
    }

    /// Update mixer gains and mute flag without blocking.
    #[inline]
    pub fn set_mixer(&self, mixer: MixerSettings) {
        self.bridge.store_mixer(mixer);
    }

    /// Enqueue a discrete impact or geological event without blocking.
    #[inline]
    pub fn push_event(&self, event: AudioEvent) {
        self.bridge.push_event(event);
    }

    /// Current backend status (`Initializing`, `Active`, or `Headless`).
    pub fn status(&self) -> AudioStatus {
        AudioStatus::from_u8(self.status.load(Ordering::Acquire))
    }

    /// True if the engine is running in silent headless fallback mode.
    pub fn is_headless(&self) -> bool {
        self.status() == AudioStatus::Headless
    }
}

impl Drop for AudioHandle {
    fn drop(&mut self) {
        self.bridge.stop();
        if let Some(handle) = self.thread.take() {
            handle.thread().unpark();
            let _ = handle.join();
        }
    }
}

fn run_audio_thread(bridge: Arc<AtomicBridge>, status: Arc<AtomicU8>) {
    let Some(stream) = try_open_stream(bridge.clone()) else {
        status.store(AudioStatus::Headless.as_u8(), Ordering::Release);
        return;
    };
    if stream.play().is_err() {
        status.store(AudioStatus::Headless.as_u8(), Ordering::Release);
        return;
    }
    status.store(AudioStatus::Active.as_u8(), Ordering::Release);

    while bridge.is_running() {
        thread::park_timeout(Duration::from_millis(50));
    }
    // `stream` drops here on the thread that opened it.
    drop(stream);
}

fn try_open_stream(bridge: Arc<AtomicBridge>) -> Option<Stream> {
    let host = cpal::default_host();
    let device = host.default_output_device()?;
    let supported = device.default_output_config().ok()?;
    let sample_format = supported.sample_format();
    let config: StreamConfig = supported.into();
    let sample_rate = config.sample_rate as f64;
    let channels = (config.channels as usize).max(1);

    match sample_format {
        SampleFormat::F32 => build_typed_stream::<f32>(&device, &config, sample_rate, channels, bridge),
        SampleFormat::I16 => build_typed_stream::<i16>(&device, &config, sample_rate, channels, bridge),
        SampleFormat::U16 => build_typed_stream::<u16>(&device, &config, sample_rate, channels, bridge),
        SampleFormat::I32 => build_typed_stream::<i32>(&device, &config, sample_rate, channels, bridge),
        SampleFormat::F64 => build_typed_stream::<f64>(&device, &config, sample_rate, channels, bridge),
        _ => None,
    }
}

fn build_typed_stream<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    sample_rate: f64,
    channels: usize,
    bridge: Arc<AtomicBridge>,
) -> Option<Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let mut engine = AudioEngine::new(sample_rate);
    engine.set_state(bridge.load_state());
    engine.set_mixer(bridge.load_mixer());
    // Pre-allocate scratch buffer for up to 2048 stereo frames so callbacks never allocate.
    let mut stereo_scratch = vec![0.0f32; 4096];

    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                // Pull latest state, mixer settings, and queued events wait-free.
                engine.set_state(bridge.load_state());
                engine.set_mixer(bridge.load_mixer());
                while let Some(ev) = bridge.pop_event() {
                    engine.trigger_event(ev);
                }

                let frames = data.len() / channels;
                let needed = frames * 2;
                if stereo_scratch.len() < needed {
                    stereo_scratch.resize(needed, 0.0);
                }
                let stereo = &mut stereo_scratch[..needed];
                engine.render_block(stereo);

                if channels == 1 {
                    for f in 0..frames {
                        let mono = 0.5 * (stereo[f * 2] + stereo[f * 2 + 1]);
                        data[f] = T::from_sample(mono);
                    }
                } else {
                    for (f, out_frame) in data.chunks_exact_mut(channels).enumerate() {
                        out_frame[0] = T::from_sample(stereo[f * 2]);
                        out_frame[1] = T::from_sample(stereo[f * 2 + 1]);
                        for extra in &mut out_frame[2..] {
                            *extra = T::from_sample(0.0f32);
                        }
                    }
                }
            },
            |_err| {
                // Swallow transient device errors without spamming stderr from the RT thread.
            },
            None,
        )
        .ok()
}
