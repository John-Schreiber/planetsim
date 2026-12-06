# Worklog: U3 — Procedural Audio Thread & `crates/audio` (`2026-12-06`)

Branch: `audio-thread` (worktree `.claude/worktrees/audio-thread`, branched from `ed9a6d4`).
Goal: implement a dedicated, lock-free, physically-driven procedural audio engine in a Bevy-free workspace crate (`crates/audio`) and wire it cleanly into `app` (`DESIGN.md` "Planned: sound design", roadmap U3).

## Architecture

### `crates/audio` (`#![forbid(unsafe_code)]`, zero `bevy` / `sim` dependencies)
- **`src/state.rs`**:
  - `AudioState` — per-frame physical snapshot (`altitude_radii`, `surface_closeness`, `land_fraction`, `wind_speed_m_s`, `precip_m_yr`, `ice_cover`, `forest_cover`, `volcanic_activity`, `pressure_bar`, `global_temp_c`, `biodiversity`, `tectonic_vigor`, `paused`), with `.sanitized()` clamping NaN/Inf/out-of-range values.
  - `AudioEvent` — discrete physical events (`Impact { angular_distance_rad, diameter_km, comet, pressure_bar }` and `GeologicalRumble { angular_distance_rad, strength }`).
  - `MixerSettings` — `master`, `ambience`, `events` (`0.0..=1.0`), and `muted`.
  - `AtomicBridge` — wait-free, lock-free safe Rust bridge (`AtomicU32` bit-packed floats + `AtomicBool` flags + bounded `crossbeam_queue::ArrayQueue<AudioEvent>` of capacity 64). Pushing state or events from Bevy never blocks or allocates; reading inside the real-time `cpal` callback never locks or allocates.
- **`src/dsp.rs`** (`AudioEngine`, built on `fundsp 0.23.0`):
  - Exposes deterministic hardware-independent `AudioEngine::render_block(&mut self, out_lr: &mut [f32])` for offline tests.
  - **Continuous procedural beds** (all stereo `fundsp` graphs with distinct noise seeds and incommensurate ultra-slow modulators `0.023..0.127 Hz` so textures evolve continuously without rhythmic loops or beats):
    - *Orbital planet hum*: deep ~48 Hz / 72 Hz / stereo-detuned 96 Hz drone low-passed at 185 Hz; dominant in orbit, receding smoothly on descent.
    - *Atmospheric descent wind*: stereo pink noise through dynamic `bandpass_q` + `lowpass_hz`, peaking during descent through air and scaling with `pressure_bar` and `wind_speed_m_s` (silent in vacuum).
    - *Surface terrain beds* (entering smoothly with `surface_closeness * air`): ocean surf (slowly swelling pink+brown noise), open land wind (dynamic band-passed pink noise), liquid rainfall texture (`1.1–3.8 kHz` wash, fading out when frozen), cold crystalline ice/snow air (narrow high resonant bands + faint glassy overtone), and forest canopy rustle (breeze-modulated mid-high organic rustle).
    - *Climate tonal pad*: continuous open-fifth/ninth `soft_saw_hz` + `sine_hz` bed through a dynamic `lowpass_q` whose cutoff tracks `global_temp_c` (`135 Hz` ice age → `~700 Hz` temperate → `1550 Hz` hot greenhouse) and richness tracks `biodiversity`. Below `−15 °C` (snowball), the warm body thins out, leaving a sparse high harmonic shimmer (`880 / 1318 / 1760 Hz`).
    - *Geological ambient rumble*: deep `brown` noise low-passed at ~80 Hz driven by local volcanic glow and elevated global mantle vigour.
  - **Smooth parameter slewing**: one-pole exponential smoothers (`Slew`) on every bed gain (`tau = 0.30–0.80 s`), filter cutoff (`tau = 0.35–0.80 s`), and mixer/mute gain (`tau = 0.035–0.05 s`, snapping cleanly to bit-exact `0.0` below `1e-6`).
  - **Discrete event voice pool** (`[EventVoice; 16]`, fixed inline array, zero heap allocation):
    - *Impact shockwave boom*: physical propagation delay (`0.015 + 0.85 * angular_distance_rad + 0.12 * min(altitude, 4)` s), distance low-pass muffling (`1950 * exp(-1.65 * dist)` Hz), distance attenuation, diameter-scaled pitch sweep & tail length, air-pressure coupling (with muted seismic thud on thin/airless worlds), and icy volatile crackle for comets.
    - *Geological rumble*: distance-delayed, slow-attack deep sub-bass + muffled noise swell for mantle plumes.
  - **Output safety**: stereo 18 Hz DC blocker, gentle `tanh` soft-limiter above `0.85`, hard `[-0.98, 0.98]` safety clamp, finite guard, and bit-exact `0.0` bypass when muted.
- **`src/output.rs`** (`AudioHandle`, `AudioConfig`, `AudioStatus`):
  - Spawns a dedicated `"planetsim-audio"` supervisor thread that opens the `cpal` default output device and keeps `cpal::Stream` alive on the thread that created it (avoiding WASAPI COM/thread-affinity issues and keeping Bevy startup completely non-blocking).
  - Supports `F32`, `I16`, `U16`, `I32`, `F64` output formats and mono/stereo/multi-channel layouts.
  - Falls back silently to `AudioStatus::Headless` if `PLANETSIM_NO_AUDIO`, `PLANETSIM_DEMO`, or no hardware audio device is available — zero panics and zero stderr spam.

### `app` Integration (without modifying `globe.wgsl`, `globe_vertex.wesl`, `globe.rs`, or `moon.rs`)
- **`app/src/sim_bridge/simthread/protocol.rs` & `runner.rs` & `prep.rs`**:
  - Added `Frame::audio_cells: Vec<[u8; 4]>` (`[forest_canopy, precip_norm, ice_cover, volcanic_glow]` quantized to `u8`, ~160 KB at L6), packed on the background `prep` thread before cell arrays are moved to the GPU buffer. Carried untouched through `smooth.rs` and `globe::apply_frame` into `ui::Latest`.
  - Added `Frame::last_impact: Option<([f32; 3], f32, bool)>` so natural simulation impacts also trigger distance-delayed booms without double-firing player strikes.
- **`app/src/input/interact.rs`**:
  - Added `AudioCue` scheduling on `Interact`: player strikes schedule `AudioCue::Impact` at `now + FALL_S` (so the visual flash occurs before the distance-delayed acoustic boom), and plumes schedule `AudioCue::Plume` immediately.
- **`app/src/audio.rs` & `app/src/main.rs` & `app/src/util/config.rs`**:
  - Added `AudioPlugin`, `AudioSettings(MixerSettings)`, and `AudioEngineHandle(AudioHandle)`.
  - Automatically enters silent headless mode when `PLANETSIM_NO_AUDIO`, `PLANETSIM_DEMO`, or `PLANETSIM_BENCH` is active; honours `PLANETSIM_MUTE=1`.
  - Averages under-camera cell + immediate neighbours for smooth coastline and biome crossfades; pushes `AudioState` in `AppSet::PostUi` via wait-free atomics.
- **`app/src/input/keys.rs`, `app/assets/controls.toml`, `app/assets/menus.toml`, `README.md`**:
  - Added `Action::Mute` bound to `Alt+KeyM` and placed in the `View` menu (`README.md` key table updated to stay in sync with `controls.toml`).

## Dependency & `bevy_dylib` Impact
- Reused `cpal = "0.17.3"` and `crossbeam-queue = "0.3.14"` directly from `Cargo.lock` — verified single `cpal` entry in `Cargo.lock` with identical default features to `rodio`/`bevy_audio`.
- Added `fundsp = { version = "0.23", default-features = false, features = ["std"] }` (per `DESIGN.md` & roadmap U3), disabling `files` (`symphonia`) and `fft` (`fft-convolver`).
- Checked `cargo tree -e features -p app --features dev -i hashbrown@0.16.1`: `gpu-allocator 0.28.0` (under `bevy_render`) already enables `hashbrown 0.16.1` with `default` features, so `fundsp` adds zero new feature unification on `bevy_dylib`.
- After the initial worktree build warmed `D:\cargo-build`, rebuilding `app` after adding `app/src/audio.rs` and wiring `AudioPlugin` did not rebuild `bevy_dylib` (`fast-build`: 53.6 s; `audio` test rebuild: ~4.5 s).
- Added `-p audio` to `lint` and `docs` aliases in `.cargo/config.toml` (`ftest-all` already covers `--workspace --exclude app`).

## Verification
- `pwsh -WorkingDirectory .claude/worktrees/audio-thread -File scripts/cargo-queue.ps1 test --profile fast -p audio`: **12 passed, 0 failed** (finite/bounded output, mute slew to bit-exact silence, orbital-vs-surface spectral shift, distinct sea/forest/ice spectra, climate pad warmth & snowball shimmer, vacuum air silence, impact distance delay + muffling + decay, geological rumble delay + decay, independent mixer bus scaling, NaN/Inf/odd-buffer resilience, env config & headless fallback).
- `pwsh -WorkingDirectory .claude/worktrees/audio-thread -File scripts/cargo-queue.ps1 -Brief fast-build`: **0 errors, 0 warnings**.
- `pwsh -WorkingDirectory .claude/worktrees/audio-thread -File scripts/cargo-queue.ps1 test --profile fast -p app --features dev`: **61 passed, 0 failed** (including `audio::tests::*`, `readme_matches_the_table`, `shipped_controls_parse`, `every_action_is_placed`, `util::config::tests::*`).
- `pwsh -WorkingDirectory .claude/worktrees/audio-thread -File scripts/cargo-queue.ps1 -Brief ftest-all`: **all workspace crates passed, 0 failed** (including `crates/audio`).
- `pwsh -WorkingDirectory .claude/worktrees/audio-thread -File scripts/cargo-queue.ps1 -Brief lint`: **0 warnings in `crates/audio` and 0 warnings in all modified `app` files** (pre-existing clippy warnings elsewhere untouched).

## Decisions for review
1. **`fundsp 0.23` (`std` only, no `files`/`fft`) over hand-rolled DSP or `bevy_kira_audio`**
   - *Why*: Matches `DESIGN.md` ("For the procedural core, `fundsp` (pure-Rust synthesis, MIT/Apache) on its own audio thread") and roadmap U3 while keeping `crates/audio` free of `bevy`, `symphonia`, and `fft-convolver`, and adding zero new feature unification on `bevy_dylib`.
   - *How to reverse*: Replace the graph builders in `crates/audio/src/dsp.rs` with custom pure-Rust oscillators/filters and remove `fundsp` from `crates/audio/Cargo.toml`.
2. **Wait-free `AtomicU32` snapshots + `crossbeam_queue::ArrayQueue` (`#![forbid(unsafe_code)]`)**
   - *Why*: Guarantees the real-time `cpal` callback and Bevy main thread never lock or block, with zero `unsafe` code. Individual parameters slew over 35–800 ms, so cross-field tearing across adjacent 60 Hz frames is physically inaudible.
   - *How to reverse*: Swap `AtomicBridge` in `crates/audio/src/state.rs` for a triple buffer if atomic multi-field snapshots are ever needed.
3. **Per-cell audio cues packed on the `prep` thread into `Frame::audio_cells` (`Vec<[u8; 4]>`)**
   - *Why*: `prep.rs` consumes `life_cells`, `climate_cells`, `coast`, and `glow` before sending frames to the renderer, and sibling work owns `globe.rs`. Packing 4 bytes/cell on the background `prep` thread avoids touching `globe.rs` and adds zero per-frame work on the render thread.
   - *How to reverse*: Read unpacked fields directly if `Globe` later retains CPU-side climate/life arrays.
4. **Mute shortcut `Alt+M` (`Action::Mute`) in `controls.toml` and `View` menu; bench/demo auto-headless**
   - *Why*: `Alt+KeyM` has zero conflicts in `controls.toml` (all knob bindings dropped Alt under decision U1) and doesn't touch Colemak movement (`W A R S`) or `M` (flat map). Disabling hardware audio automatically during `PLANETSIM_DEMO` and `PLANETSIM_BENCH` keeps automated runs silent and avoids audio-device contention during frame benchmarks.
   - *How to reverse*: Change or clear `keys` on the `mute` row in `app/assets/controls.toml` (and bless `README.md`), or change the `enabled` condition in `app/src/audio.rs::AudioPlugin::build`.
5. **Acoustic distance delay (`0.85 s/rad`) and cutoff rolloff (`1950 * exp(-1.65 * dist)` Hz)**
   - *Why*: Real speed of sound across a planet takes hours, which would disconnect the boom from the flash. `0.85 s/rad` (~0.85 s at 6,371 km, ~2.67 s at the antipode) gives an immediate, readable "flash first, muffled boom later" cue per `DESIGN.md`.
   - *How to reverse*: Adjust the constants in `EventVoice::spawn` in `crates/audio/src/dsp.rs`.
