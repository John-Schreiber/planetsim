# Layer 1 Step 2 (`L1-2`): Viewed Refinement to ~1 m & First Zoom to the Ground

Branch: `l1-2-ground-view` (branched from `0.2` at `82e142f`, merged `--no-ff` signed into `0.2`).
Spec: [docs/layer1-plan.md](../docs/layer1-plan.md) §2 Step 2 (`2a, 2c–2g` & Checkpoint `K2`) and [docs/port-plan-0d0e.md](../docs/port-plan-0d0e.md) §5 (`2b` / H1 was already landed in `998821c`).

## What landed

1. **2a. Precision (`9bc041f`, refined in `66b76d0`)**
   - Added `FloatingOrigin` resource (`cam_pos`, `origin`, `surface_r` in `DVec3`/`f64`) and upgraded `Orbit`/`View` (`yaw`, `pitch`, `altitude`, `target_altitude`) to `f64`.
   - Added `GlobeUniform::origin` and `AtmosphereUniform::origin`; shifted tile origins, legacy mesh, atmosphere, moon, flow, fauna, spaceview, and picking (`ray_sphere_f64`) to camera-relative floating origin each frame.
   - Unlocked `tiles::MAX_LEVEL = 24` and `tiles::max_level_for_radius(radius_m)` down to ~0.3 m quad edges (level 20 on Earth, level 22 on 20,000 km worlds).
   - Replaced absolute cube-to-sphere projection in `globe_vertex.wesl` with exact tile-relative `cube_to_sphere_delta(face, p0, st0, inv_l0, duv)` and tile-relative vertex reconstruction `tile_origin_rel + tile_delta_up * (1 + h_r) + tile_p0 * (h_r - g.origin.w)`.
   - **GPU small-angle `tan` fix (`66b76d0`)**: NVIDIA Vulkan SFU `tan(5.99e-6)` had a 3.13% error (2,245 mm tile seam gap at level 17). Switching `cube_to_sphere_delta` to `a + a^3 / 3` for `|a| < 0.01` dropped the measured RTX 3070 seam gap from `2,245.41 mm` to `0.0140 mm` (guarded by `dev::parity::gpu_tile_seam_parity`).
   - **8-corner frustum culling (`66b76d0`)**: replaced spherical bounding-volume culling in `tiles::select_tiles` with an exact 8-corner displaced-volume frustum test (`FrustumPlanes::culls_corners`) plus spherical-cap bulge pad, cutting `land-eye` from 6,396 tiles (13.1 M tris) to 4,458 tiles (9.1 M tris) and `land-hover` from 4,301 to 2,768 tiles.

2. **2d. Limit surface (`c0fb258`, refined in `66b76d0`)**
   - Implemented `crates/sim-detail/src/height.rs`: 15-octave band 3 → band 0 (`2^13 m` down to `2^-1 m`) split-domain `(int_m: [i32; 3], frac_m: [f32; 3])` height & analytic gradient twin, faded by morphed vertex spacing (`OCTAVE_FADE_LO..HI = 4..8` from `bands.toml [blend]`) and local sim leaf spacing (`LEAF_FADE_LO..HI = 0.5..1.5`, so 1 km and 72 km leaves have neither a gap nor doubled relief). Appended its constants to `sim_detail::wgsl_consts()`.
   - Added WGSL port `app/assets/shaders/height.wgsl` wired into `globe_vertex.wesl` with per-tile `tile_m_int`/`tile_m_frac` in `TileGpu`.
   - Exported `SPACE_KERNEL_RADIUS` from `sim_space::SpaceConfig::default().kernel_radius` (`1.25`) via `tiles::wgsl_consts()`, added `Topology::accum_weights` (exact 2-hop Wendland C2 gather), and mirrored `shown_cells` in `Globe` so CPU `limit_height_radii_at` matches the GPU vertex shader's `smooth.rs` keyframe blend and unorm8 quantization bit-for-bit.

3. **2e. Context tiles (`d514e16`)**
   - Implemented `crates/sim-detail/src/ctx.rs`: `TileCtx`, `LinearField`, `context_tile_level`, `PlaceholderAdapter` integration for missing 0e/L2 inputs, and `TileCtxCache` with a dedicated background worker thread, LRU/keyed caching, generation invalidation, and `<= 2 ms/frame` dispatch budget (`CTX_BUDGET_MS = 2.0`), wired into `tiles::update_tiles`.

4. **2c. Camera down to the eye (`669cc20`, refined in `66b76d0`)**
   - Replaced `MIN_ALTITUDE` clamp with `eye_height_m = 1.7` and `crouch_height_m = 0.4` (`walk_speed_m_s = 1.6`, `walk_eye = KeyV`, `crouch = KeyN` in `app/assets/controls.toml`, `app/assets/menus.toml`, and synced `README.md`).
   - W A R S walks at human pace (Shift 3× brisk) over `globe.limit_height_radii_at`, blending smoothly into flight above 10–40 m; mouselook reaches all the way down to crouch and can look above the horizon; picking (`pick.rs`) and altimeter (`hud.rs`, down to `0.1 m`) read the limit-surface twin.

5. **2f–2g. Focus patch off by default & band 0/1 bench views (`4be6c6f`)**
   - Disabled the focus patch by default (`AppConfig::patch_enabled = false`), keeping `PLANETSIM_PATCH=1` for A/B comparison until Step 9.
   - Added band 0 eye (`1.7 m`), band 1 hover (`100 m`), `land-hover`, `land-eye`, and `fly-in-eye` sweep views in `app/src/dev/bench/views.rs` & `runner.rs` (plus `PLANETSIM_DEMO=ground` in `demo.rs`), and fixed `runner.rs` fixed-sun `up` vector under floating origin.

## Checkpoint K2 verification

All checks ran on Windows 11, NVIDIA GeForce RTX 3070 (Vulkan), `fast` profile:

| Check | Result | Measurement |
|---|---|---|
| **Precision test (K2)** (`precision_at_eye_height_max_radius_under_1mm`) | PASS | `R = 20,000 km`, `eye = 1.7 m`, `level = 22`: `max_err = 0.5134 mm`, `max_jitter = 0.0004 mm` (`< 1.0 mm`); level-18 adjacent seam = `0.0018 mm` |
| **GPU seam parity** (`dev::parity::gpu_tile_seam_parity`) | PASS | RTX 3070 level-17 adjacent tile seam: `0.0140 mm` (`< 1.0 mm`; down from `2,245.41 mm` before small-angle `tan` fix) |
| **Height twin parity (K2)** (`dev::parity::height_twin_parity_across_presets`) | PASS | RTX 3070 across all 12 `scenes.toml` presets (3,072 samples across band 0/1/2 spacings on 2× Earth radius): worst diff = `0.0200 mm` (`< 1.0 mm`) |
| **Face table & quadtree** (`faces_match_sim_space`, `quadtree_2to1_balance_morph_continuity_and_limb_refinement`, `detail_parity`) | PASS | `app --features dev`: **85/85 passed** |
| **Context tile cache** (`sim_detail::ctx::tests::*`) | PASS | Linear-model error `< 0.01 K` on 1 km leaves; worker cache respects `<= 2 ms` budget |
| **Fly-in to 1.7 m (`fly-in-eye`)** | PASS | `0` pops, `0` hitches across 3,734 frames (18,476 km → 1.7 m → 18,476 km), `diff_p50 = 0.00579`, `diff_p99 = 0.01171` |
| **Workspace tests (`ftest-all`)** | PASS | All crates green (0 failures) |
| **Lint (`cargo lint`)** | PASS | 0 warnings in `sim-detail`, 0 new warnings in `app` |
| **Build (`fast-build`)** | PASS | Green (0 warnings) |
| **Demo (`PLANETSIM_DEMO=1`)** | PASS | Ran cleanly end-to-end |

### Patch-off vs patch-on & band 0/1 bench numbers (RTX 3070, `fast` profile, level 6 seed 1)

1. **A/B comparison at 1920×1080 (`PLANETSIM_NOVSYNC=1`)**:
   - `orbit-150km`: patch-off `5.78 ms mean / 6.70 ms p99` (285 tiles) vs patch-on `5.82 ms mean / 6.81 ms p99` (285 tiles).
   - `land-38km`: patch-off `7.65 ms mean / 8.74 ms p99` (628 tiles, `6.83 ms` opaque GPU) vs patch-on `8.44 ms mean / 10.06 ms p99` (628 tiles, `7.62 ms` opaque GPU; **−0.79 ms mean / −1.32 ms p99** with patch off).
2. **Band 0/1 ground views after 8-corner culling (`l1-2-final`, 1280×720 vsync-on)**:
   - `land-hover` (100 m): `16.67 ms mean / 18.72 ms p99`, `2,768` tiles (`5.67 M` tris, `0.698 ms` CPU tile select, `15.44 ms` opaque GPU).
   - `land-eye` (1.7 m): `19.81 ms mean / 21.97 ms p99`, `4,458` tiles (`9.13 M` tris, `1.049 ms` CPU tile select, `19.20 ms` opaque GPU).

## Decisions for review

1. **Walk/eye and crouch keybindings (`KeyV` / `KeyN`)**: Bound `walk_eye` to `KeyV` (toggles between `1.7 m` eye height and `100 m` hover) and `crouch` to `KeyN` (toggles `0.4 m` crouch / `1.7 m` eye) in `app/assets/controls.toml`, keeping Colemak `W A R S` free for walking and avoiding existing bindings. *Reverse:* edit `app/assets/controls.toml` (and re-run `PLANETSIM_BLESS=1` for `README.md`).
2. **Focus patch opt-in via `PLANETSIM_PATCH=1`**: Disabled the focus patch by default (`AppConfig::patch_enabled = false`) per Step 2f while keeping `PLANETSIM_PATCH=1` for A/B checks until Step 9 retires `patchview.rs`. *Reverse:* set `PLANETSIM_PATCH=1` in the environment or flip the default in `app/src/util/config.rs`.
3. **Small-angle `tan` polynomial in `cube_to_sphere_delta`**: Used `a + a^3 / 3` for `|a| < 0.01` in `tiles::cube_wgsl()` to bypass NVIDIA Vulkan SFU `tan()` inaccuracy near zero (which caused a 2.25 m gap at level 17). Exact to `< 1e-11` at `|a| = 0.01` (sub-ULP in `f32`). *Reverse:* revert `cube_wgsl()` in `app/src/render/tiles.rs` (not recommended — breaks `gpu_tile_seam_parity`).
4. **CPU mirror `Globe::shown_cells` for eye-height parity**: Kept a CPU copy of the active `smooth.rs` keyframe slot buffer (`~1.3 MB`, updated only when new keyframes arrive) so `Globe::surface_height_m_at_f64` reads the exact keyframe-blended, unorm8-quantized cell values rendered by `globe_vertex.wesl`. *Reverse:* remove `shown_cells` from `app/src/render/globe.rs` (would reintroduce keyframe-lag offset at 1.7 m under `exag = 15`).
5. **Relief exaggeration at eye height**: Kept `relief.toml`'s single fixed exaggeration scale (`15.0` default, per owner 2026-12-13). At `15×`, `f32` 1-ULP rounding of `up` in coarse `disp_recipe` can show a few-centimetre hairline at level-20 4-way corners (`~3 mm` at `1×`); full `f64`/split-domain `disp_recipe` can follow if needed in Step 3/8.
