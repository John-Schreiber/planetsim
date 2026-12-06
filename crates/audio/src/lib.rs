#![forbid(unsafe_code)]
//! Lock-free procedural audio engine and synthesis thread for planetsim
//! (`DESIGN.md` Sound design, roadmap U3).
//!
//! This crate intentionally has **zero** dependency on `bevy` or `sim`. It
//! synthesizes continuous, physically-driven procedural beds using `fundsp`
//! and streams them through `cpal` on a dedicated audio thread, falling back
//! cleanly to silent headless operation when no audio output device exists or
//! when audio is disabled (`PLANETSIM_DEMO=1`, `PLANETSIM_NO_AUDIO=1`).
//!
//! Offline deterministic rendering is exposed through [`AudioEngine::render_block`]
//! for unit tests without audio hardware.

mod dsp;
mod output;
mod state;

pub use dsp::AudioEngine;
pub use output::{AudioConfig, AudioHandle, AudioStatus};
pub use state::{AudioEvent, AudioState, EVENT_QUEUE_CAPACITY, MixerSettings, closeness_from_altitude};

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    fn rms(buf: &[f32]) -> f32 {
        if buf.is_empty() {
            return 0.0;
        }
        let sum: f64 = buf.iter().map(|&s| (s as f64) * (s as f64)).sum();
        (sum / buf.len() as f64).sqrt() as f32
    }

    /// Rough spectral brightness proxy: mean absolute first-difference divided
    /// by RMS (higher values = more high-frequency content, lower = deep bass).
    fn brightness(buf: &[f32]) -> f32 {
        let mut diff_sq = 0.0f64;
        let mut energy = 0.0f64;
        let frames = buf.len() / 2;
        for f in 1..frames {
            let dl = (buf[f * 2] - buf[(f - 1) * 2]) as f64;
            let dr = (buf[f * 2 + 1] - buf[(f - 1) * 2 + 1]) as f64;
            diff_sq += dl * dl + dr * dr;
            let l = buf[f * 2] as f64;
            let r = buf[f * 2 + 1] as f64;
            energy += l * l + r * r;
        }
        if energy <= 1e-18 {
            return 0.0;
        }
        (diff_sq / energy).sqrt() as f32
    }

    fn render_seconds(engine: &mut AudioEngine, secs: f32) -> Vec<f32> {
        let frames = (engine.sample_rate() * secs as f64).round() as usize;
        let mut buf = vec![0.0f32; frames * 2];
        engine.render_block(&mut buf);
        buf
    }

    #[test]
    fn renders_finite_bounded_samples() {
        let mut engine = AudioEngine::new(SR);
        engine.set_state(AudioState {
            altitude_radii: 0.02,
            surface_closeness: 1.0,
            land_fraction: 0.5,
            wind_speed_m_s: 14.0,
            precip_m_yr: 2.5,
            ice_cover: 0.2,
            forest_cover: 0.6,
            volcanic_activity: 0.4,
            pressure_bar: 1.2,
            global_temp_c: 18.0,
            biodiversity: 0.8,
            tectonic_vigor: 1.4,
            paused: false,
        });
        engine.trigger_event(AudioEvent::Impact {
            angular_distance_rad: 0.05,
            diameter_km: 20.0,
            comet: true,
            pressure_bar: 1.2,
        });

        let buf = render_seconds(&mut engine, 1.5);
        assert!(!buf.is_empty());
        for &s in &buf {
            assert!(s.is_finite(), "non-finite sample: {s}");
            assert!(s.abs() <= 0.98 + 1e-6, "sample clipped beyond limiter: {s}");
        }
        assert!(rms(&buf) > 1e-3, "expected audible energy, got {}", rms(&buf));
    }

    #[test]
    fn mute_slews_smoothly_to_exact_silence() {
        let mut engine = AudioEngine::new(SR);
        let audible = render_seconds(&mut engine, 0.5);
        assert!(rms(&audible) > 1e-3, "expected audible audio before mute");

        engine.set_mixer(MixerSettings { muted: true, ..MixerSettings::default() });
        // Slew time constant is 35 ms; 0.7 s (> 20 tau) must settle to exact 0.0.
        let _transition = render_seconds(&mut engine, 0.7);
        let silent = render_seconds(&mut engine, 0.25);
        assert!(
            silent.iter().all(|&s| s == 0.0),
            "expected bit-exact silence after mute slew, peak={}",
            silent.iter().map(|s| s.abs()).fold(0.0f32, f32::max)
        );
    }

    #[test]
    fn altitude_shifts_orbital_vs_surface_spectral_balance() {
        let mut orbit_eng = AudioEngine::new(SR);
        orbit_eng.set_state(AudioState {
            altitude_radii: 4.0,
            surface_closeness: 0.0,
            land_fraction: 1.0,
            wind_speed_m_s: 15.0,
            precip_m_yr: 3.0,
            ice_cover: 0.0,
            forest_cover: 0.8,
            pressure_bar: 1.0,
            global_temp_c: 14.0,
            ..AudioState::default()
        });
        let _ = render_seconds(&mut orbit_eng, 1.5);
        let orbit_buf = render_seconds(&mut orbit_eng, 1.0);

        let mut ground_eng = AudioEngine::new(SR);
        ground_eng.set_state(AudioState {
            altitude_radii: 0.01,
            surface_closeness: 1.0,
            land_fraction: 1.0,
            wind_speed_m_s: 15.0,
            precip_m_yr: 3.0,
            ice_cover: 0.0,
            forest_cover: 0.8,
            pressure_bar: 1.0,
            global_temp_c: 14.0,
            ..AudioState::default()
        });
        let _ = render_seconds(&mut ground_eng, 1.5);
        let ground_buf = render_seconds(&mut ground_eng, 1.0);

        let b_orbit = brightness(&orbit_buf);
        let b_ground = brightness(&ground_buf);
        assert!(
            b_ground > b_orbit * 1.5,
            "expected surface rain/forest/wind to be significantly brighter than deep orbital hum: ground={b_ground:.4}, orbit={b_orbit:.4}"
        );
    }

    #[test]
    fn sea_ice_and_forest_beds_are_distinct() {
        let eval_bed = |state: AudioState| {
            let mut eng = AudioEngine::new(SR);
            eng.set_state(state);
            let _ = render_seconds(&mut eng, 1.8);
            let buf = render_seconds(&mut eng, 1.0);
            (rms(&buf), brightness(&buf))
        };

        let base = AudioState {
            altitude_radii: 0.01,
            surface_closeness: 1.0,
            wind_speed_m_s: 10.0,
            precip_m_yr: 0.0,
            pressure_bar: 1.0,
            global_temp_c: 12.0,
            biodiversity: 0.5,
            ..AudioState::default()
        };

        let (rms_sea, b_sea) = eval_bed(AudioState {
            land_fraction: 0.0,
            ice_cover: 0.0,
            forest_cover: 0.0,
            ..base
        });
        let (rms_forest, b_forest) = eval_bed(AudioState {
            land_fraction: 1.0,
            ice_cover: 0.0,
            forest_cover: 1.0,
            ..base
        });
        let (rms_ice, b_ice) = eval_bed(AudioState {
            land_fraction: 1.0,
            ice_cover: 1.0,
            forest_cover: 0.0,
            ..base
        });

        assert!(rms_sea > 1e-3 && rms_forest > 1e-3 && rms_ice > 1e-3);
        // Warm low-passed surf < forest canopy rustle < cold crystalline ice air.
        assert!(
            b_sea < b_forest && b_forest < b_ice,
            "expected spectral ordering sea ({b_sea:.4}) < forest ({b_forest:.4}) < ice ({b_ice:.4})"
        );
    }

    #[test]
    fn climate_pad_brightens_with_warmth() {
        let eval_temp = |temp_c: f32| {
            let mut eng = AudioEngine::new(SR);
            eng.set_state(AudioState {
                altitude_radii: 3.0,
                surface_closeness: 0.0,
                pressure_bar: 0.0, // isolate orbital + climate pad
                global_temp_c: temp_c,
                biodiversity: 0.6,
                ..AudioState::default()
            });
            let _ = render_seconds(&mut eng, 2.5);
            brightness(&render_seconds(&mut eng, 1.0))
        };

        let b_ice_age = eval_temp(-8.0);
        let b_hothouse = eval_temp(38.0);
        assert!(
            b_hothouse > b_ice_age * 1.15,
            "expected hothouse climate pad ({b_hothouse:.4}) to be brighter than ice-age pad ({b_ice_age:.4})"
        );
    }

    #[test]
    fn impact_event_delays_by_distance_muffles_and_decays() {
        // Isolate events bus (ambience = 0.0) so we measure exact delay,
        // distance muffling, and clean decay to silence.
        let mut near = AudioEngine::new(SR);
        near.set_mixer(MixerSettings { master: 1.0, ambience: 0.0, events: 1.0, muted: false });
        near.set_state(AudioState { altitude_radii: 0.05, surface_closeness: 0.8, ..AudioState::default() });
        let _ = render_seconds(&mut near, 0.9); // settle ambience gain to exact 0

        let mut far = AudioEngine::new(SR);
        far.set_mixer(MixerSettings { master: 1.0, ambience: 0.0, events: 1.0, muted: false });
        far.set_state(AudioState { altitude_radii: 0.05, surface_closeness: 0.8, ..AudioState::default() });
        let _ = render_seconds(&mut far, 0.9);

        near.trigger_event(AudioEvent::Impact {
            angular_distance_rad: 0.02,
            diameter_km: 10.0,
            comet: false,
            pressure_bar: 1.0,
        });
        far.trigger_event(AudioEvent::Impact {
            angular_distance_rad: 1.5,
            diameter_km: 10.0,
            comet: false,
            pressure_bar: 1.0,
        });

        // During the first 0.5 s: near impact has boomed, far impact (~1.3 s delay) is still silent!
        let near_early = render_seconds(&mut near, 0.5);
        let far_early = render_seconds(&mut far, 0.5);
        assert!(rms(&near_early) > 0.02, "expected near impact boom immediately, got {}", rms(&near_early));
        assert!(rms(&far_early) < 1e-6, "expected far impact still delayed at 0.5 s, got {}", rms(&far_early));

        // Advance past the far impact's ~1.3 s arrival window.
        let _ = render_seconds(&mut far, 0.7);
        let far_boom = render_seconds(&mut far, 0.8);
        assert!(rms(&far_boom) > 1e-3, "expected far impact boom after delay, got {}", rms(&far_boom));
        assert!(
            rms(&far_boom) < rms(&near_early),
            "expected far impact ({:.4}) softer than near impact ({:.4})",
            rms(&far_boom),
            rms(&near_early)
        );
        assert!(
            brightness(&far_boom) < brightness(&near_early),
            "expected far impact ({:.4}) more muffled than near impact ({:.4})",
            brightness(&far_boom),
            brightness(&near_early)
        );

        // After full tail duration, voice releases and energy decays to silence.
        let _ = render_seconds(&mut near, 7.0);
        assert_eq!(near.active_event_voices(), 0);
        let tail = render_seconds(&mut near, 0.5);
        assert!(rms(&tail) < 1e-4, "expected near impact tail to decay cleanly, got {}", rms(&tail));
    }

    #[test]
    fn survives_extreme_and_nan_inputs_without_panic() {
        let mut engine = AudioEngine::new(f64::NAN);
        assert!(engine.sample_rate().is_finite());

        engine.set_state(AudioState {
            altitude_radii: f32::NAN,
            surface_closeness: f32::INFINITY,
            land_fraction: -50.0,
            wind_speed_m_s: f32::NEG_INFINITY,
            precip_m_yr: 1e9,
            ice_cover: f32::NAN,
            forest_cover: 999.0,
            volcanic_activity: -1.0,
            pressure_bar: f32::NAN,
            global_temp_c: f32::INFINITY,
            biodiversity: f32::NAN,
            tectonic_vigor: f32::NEG_INFINITY,
            paused: true,
        });
        engine.set_mixer(MixerSettings {
            master: f32::NAN,
            ambience: f32::INFINITY,
            events: -10.0,
            muted: false,
        });
        engine.trigger_event(AudioEvent::Impact {
            angular_distance_rad: f32::NAN,
            diameter_km: f32::INFINITY,
            comet: true,
            pressure_bar: f32::NEG_INFINITY,
        });
        engine.trigger_event(AudioEvent::GeologicalRumble {
            angular_distance_rad: -5.0,
            strength: f32::NAN,
        });

        // Also test odd-length buffer handling.
        let mut buf = vec![0.0f32; 2049];
        engine.render_block(&mut buf);
        assert!(buf.iter().all(|s| s.is_finite() && s.abs() <= 0.98 + 1e-6));
        assert_eq!(buf[2048], 0.0);
    }

    #[test]
    fn headless_handle_and_env_config_work_cleanly() {
        let cfg_demo = AudioConfig::from_lookup(|k| (k == "PLANETSIM_DEMO").then(|| "1".into()));
        assert!(!cfg_demo.enabled);

        let cfg_no_audio = AudioConfig::from_lookup(|k| (k == "PLANETSIM_NO_AUDIO").then(|| "1".into()));
        assert!(!cfg_no_audio.enabled);

        let cfg_mute = AudioConfig::from_lookup(|k| (k == "PLANETSIM_MUTE").then(|| "1".into()));
        assert!(cfg_mute.enabled);
        assert!(cfg_mute.initial_mixer.muted);

        let cfg_default = AudioConfig::from_lookup(|_| None);
        assert!(cfg_default.enabled);
        assert!(!cfg_default.initial_mixer.muted);

        let handle = AudioHandle::headless();
        assert!(handle.is_headless());
        handle.set_state(AudioState::default());
        handle.set_mixer(MixerSettings::default());
        handle.push_event(AudioEvent::GeologicalRumble { angular_distance_rad: 0.3, strength: 1.5 });
        drop(handle);
    }

    #[test]
    fn vacuum_silences_atmospheric_and_surface_air_beds() {
        let mut with_air = AudioEngine::new(SR);
        with_air.set_state(AudioState {
            altitude_radii: 0.01,
            surface_closeness: 1.0,
            land_fraction: 1.0,
            wind_speed_m_s: 20.0,
            precip_m_yr: 3.0,
            forest_cover: 0.8,
            pressure_bar: 1.0,
            global_temp_c: 15.0,
            ..AudioState::default()
        });
        let _ = render_seconds(&mut with_air, 1.8);
        let air_buf = render_seconds(&mut with_air, 1.0);

        let mut vacuum = AudioEngine::new(SR);
        vacuum.set_state(AudioState {
            altitude_radii: 0.01,
            surface_closeness: 1.0,
            land_fraction: 1.0,
            wind_speed_m_s: 20.0,
            precip_m_yr: 3.0,
            forest_cover: 0.8,
            pressure_bar: 0.0,
            global_temp_c: 15.0,
            ..AudioState::default()
        });
        let _ = render_seconds(&mut vacuum, 1.8);
        let vac_buf = render_seconds(&mut vacuum, 1.0);

        assert!(
            rms(&air_buf) > rms(&vac_buf) * 1.4,
            "expected surface air beds with 1 bar ({:.4}) louder than vacuum ({:.4})",
            rms(&air_buf),
            rms(&vac_buf)
        );
    }

    #[test]
    fn snowball_thins_warm_climate_pad_leaving_high_shimmer() {
        let eval_temp = |temp_c: f32| {
            let mut eng = AudioEngine::new(SR);
            eng.set_state(AudioState {
                altitude_radii: 0.01,
                surface_closeness: 1.0,
                pressure_bar: 0.0, // isolate climate pad & shimmer (orbital hum faded out)
                global_temp_c: temp_c,
                biodiversity: 0.4,
                ..AudioState::default()
            });
            let _ = render_seconds(&mut eng, 3.0);
            let buf = render_seconds(&mut eng, 1.0);
            (rms(&buf), brightness(&buf))
        };

        let (rms_temperate, b_temperate) = eval_temp(14.0);
        let (rms_snowball, b_snowball) = eval_temp(-35.0);
        assert!(
            rms_snowball < rms_temperate,
            "expected snowball ({rms_snowball:.4}) thinner than temperate pad ({rms_temperate:.4})"
        );
        assert!(
            b_snowball > b_temperate * 1.5,
            "expected snowball sparse shimmer ({b_snowball:.4}) higher-pitched than temperate pad ({b_temperate:.4})"
        );
    }

    #[test]
    fn geological_rumble_delays_swells_and_decays() {
        let mut eng = AudioEngine::new(SR);
        eng.set_mixer(MixerSettings { master: 1.0, ambience: 0.0, events: 1.0, muted: false });
        eng.set_state(AudioState { altitude_radii: 0.05, surface_closeness: 0.8, ..AudioState::default() });
        let _ = render_seconds(&mut eng, 0.9);

        eng.trigger_event(AudioEvent::GeologicalRumble { angular_distance_rad: 1.0, strength: 1.8 });
        // At 1 rad, delay is ~0.68 s -> still silent during first 0.4 s.
        let early = render_seconds(&mut eng, 0.4);
        assert!(rms(&early) < 1e-6, "expected rumble delayed at 0.4 s, got {}", rms(&early));

        let _ = render_seconds(&mut eng, 0.4);
        let active = render_seconds(&mut eng, 1.0);
        assert!(rms(&active) > 1e-3, "expected active geological rumble after delay, got {}", rms(&active));

        let _ = render_seconds(&mut eng, 7.0);
        assert_eq!(eng.active_event_voices(), 0);
    }

    #[test]
    fn mixer_gains_scale_ambience_and_events_independently() {
        let mut eng = AudioEngine::new(SR);
        eng.set_mixer(MixerSettings { master: 1.0, ambience: 0.0, events: 0.0, muted: false });
        let _ = render_seconds(&mut eng, 0.9);
        eng.trigger_event(AudioEvent::Impact {
            angular_distance_rad: 0.01,
            diameter_km: 15.0,
            comet: false,
            pressure_bar: 1.0,
        });
        let silent = render_seconds(&mut eng, 0.5);
        assert!(rms(&silent) < 1e-5, "expected silence with ambience=0 and events=0, got {}", rms(&silent));
    }
}
