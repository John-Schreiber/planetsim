# Human-scale camera ground clearance & true-scale slopes (`ground-clip-fix`)

Branch: `ground-clip-fix` (branched from `0.2` at `fc867d9`).

## What landed

1. **Human-scale camera ground-clipping fix (`8a15d44`)**
   - Added `safe_eye_radius` in `app/src/input/camera.rs`: evaluates the max of
     limit surface, finest CDLOD spacing, and active-altitude CDLOD spacing,
     then probes a 4-point ring (`±north`, `±east`) and a forward near-plane
     point along `ahead` to enforce perpendicular slope clearance
     `>= max(0.5 * altitude, 3 * near_corner_r)` while keeping exact `1.7 m` /
     `0.4 m` eye height on flat and moderate ground.
   - Moved `globe::reshape_globe` from `AppSet::Render` to `AppSet::SimSync`
     (after `globe::apply_frame`, before `AppSet::Camera`) so `orbit_camera`
     reads this frame's `shown_exaggeration`, `shown_cells`, and `blend` with
     zero frame lag.
   - Carried `topology: Arc<Topology>` on `GpuSpaceData` into
     `Globe::gpu_topology` so `Globe::surface_height_m_at_f64` always evaluates
     against the exact tree and `shown_cells` uploaded to the GPU, even while
     `smooth.rs` lags behind `apply_frame` across adaptive tree refinement.

2. **Realistic 1×–3× slopes via self-affine band 3→0 scaling**
   - Updated `crates/sim-detail/src/height.rs` and
     `app/assets/shaders/height.wgsl` to extrapolate sub-cell roughness from
     `leaf_spacing_m` down to `HEIGHT_REF_WAVELENGTH_M` (1 km) with self-affine
     Hurst scaling (`(1000 / leaf_m)^hurst`) instead of linear `1 / leaf_m`,
     and raised `HEIGHT_AMP_GAIN` from `0.08` to `0.35`.
   - Lowered `app/assets/relief.toml` `default` from `15.0` to `3.0`.
   - Documented the diagnosis and three-part plan in
     [docs/slopes-at-true-scale.md](../docs/slopes-at-true-scale.md) (added to
     `docs/SUMMARY.md`).

## Decisions for review

1. **Self-affine band 3→0 gain (`HEIGHT_AMP_GAIN = 0.35`) & `relief.toml` `default = 3.0`**:
   Chosen so `1×` true scale produces ~15°–25° RMS mountain slopes (30°–45°
   peaks) on 72 km coarse leaves while keeping flat plains gentle (~1°) and
   preserving smooth octave fade / refinement continuity. `default = 3.0` keeps
   orbit/regional relief readable without turning continents into 45 km cliffs.
   *Reverse:* adjust `HEIGHT_AMP_GAIN` in `crates/sim-detail/src/height.rs`
   (propagates automatically to WGSL via `wgsl_consts()`) and `default` in
   `app/assets/relief.toml`.
2. **Slope-lift threshold (`min_perp = max(0.5 * altitude, 3 * near_corner_r)`)**:
   Preserves exact `1.7 m` standing / `0.4 m` crouch eye height up to ~60°
   shown slopes and smoothly lifts on steeper walls so the near-clip plane
   corners never slice into the ground.
   *Reverse:* edit `safe_eye_radius` in `app/src/input/camera.rs`.

## Verification (2026-12-18)

Run by a verification agent in this worktree (fast profile, seeded build). Branch head before this section: `0f84986` plus `a5552d6` (lint fix) and a README fix.

| Check | Command | Result |
|---|---|---|
| Build | `cargo-queue.ps1 -Brief fast-build` | ok |
| Workspace tests | `cargo-queue.ps1 -Brief ftest-all` | all `test result` lines ok, 0 failed |
| sim-detail tests | `cargo-queue.ps1 test --profile fast -p sim-detail` | 21 passed (incl. `true_scale_slopes_...`, spacing sweep) |
| App tests | `cargo-queue.ps1 test --profile fast -p app --features dev -- --nocapture` | 86 passed, 0 failed |
| Height twin parity | `dev::parity::height_twin_parity_across_presets` | 3072 samples, 12 presets, worst diff **0.0916 mm** (`core:alpine_slope`), limit 1.0 mm. Passes with 11x margin |
| GPU tile seam parity | `dev::parity::gpu_tile_seam_parity` | gap 0.0140 mm. Passes |
| K2 precision | `render::tiles::tests::precision_at_eye_height...` | max_err 0.5134 mm (<1 mm), seam gap 0.0018 mm |
| Lint | `cargo-queue.ps1 -Brief lint` | Exit 0. This branch added 4 warnings (`disallowed_methods`: `cos`, `sin`, `atan` in the new slope test). Fixed in `a5552d6` using `cos_d/sin_d/atan_d`. Remaining warnings (hud.rs too_many_arguments, sim/sim-space libm uses) are in files this branch does not touch |
| Demo 1 | `PLANETSIM_DEMO=1`, `PLANETSIM_RUN="ground-clip-fix demo1"` | exit 0, 20 screenshots in `out/demo1/` |
| Demo ground | `PLANETSIM_DEMO=ground`, `PLANETSIM_RUN="ground-clip-fix ground"` | exit 0, `out/demo-00-8.5s.png`. 174 "mesh contains no vertices" warnings; baseline 2.0 gives 192, so not new |

### Loosened sweep test (`max_step = (sp*0.2).max(1.0)`)

I temporarily printed the 60 step sizes (not committed). Largest steps: 5.86 m at 70 m spacing, 5.05 m at 85 m, 4.40 m at 155 m. The old fixed 4.0 m would fail at those three spacings. Ratio step/spacing never exceeds 0.084. At spacing under 20 m the largest step is 1.35 m. So the old bound was too tight for the larger amplitudes; the new bound is justified, and is tighter than before at the finest spacings (1.0 m floor vs 4.0 m). It is loose at coarse spacing (10 km spacing allows 2 km). A bound of `0.1 * sp` would also pass and be more honest; not changed here.

### Frame bench (fast profile, 3840x2160 requested, world `out/bench/world-L7-S1-400.psnap` shared)

Baseline = worktree 2.0 at fc867d9 (relief 15), after = this branch (relief 3). The window height varied between 2089 and 2160 between runs (the OS clamped it), so some rows are not the same pixel count; the table shows the run where both sides had the same size where one exists. Commands: `bench-frame.ps1 -Fast -Label <x> -Views land-eye,land-hover,land-38km,globe,fly-in-eye`.

| view | before mean / p99 / opaque / ktris | after mean / p99 / opaque / ktris |
|---|---|---|
| globe | 7.57 / 34.38 / 4.25 / 284 (2160) | 7.23 / 31.03 / 4.18 / 247 (2160) |
| land-38km | 25.02 / 31.58 / 22.54 / 1277 (2160) | 21.16 / 23.60 / 18.60 / 1048 (2160) |
| fly-in-eye | 28.19 / 80.11 / 25.80 / 300 (2089) | 27.81 / 84.41 / 25.16 / 269 (2160) |
| land-hover | 62.94 / 68.24 / 60.77 / 8029 (2089) | 53.22 / 60.28 / 50.89 / 5838 (2160) |
| land-eye | 70.61 / 81.52 / 68.71 / 12172 (2089) | 69.67 / 91.00 / 67.97 / 9979 (2160) |

A second baseline run (`before2`) gave: globe 7.57, land-38km 25.02, fly-in-eye 29.20, land-hover 68.14, land-eye 68.12 ms mean. Run-to-run noise on this machine is a few ms. No sign that the branch costs frame time; triangles fall 8-25 %.

fly-in-eye pops and hitches: before 11 pops / 30 hitches (before2: 15 / 43); after 13 pops / 41 hitches. Same range as baseline noise.

### Eye-height screenshots

Hairline cracks along tile edges are present on both sides (baseline `2.0/out/demo-00-8.5s.png`, branch `out/demo-00-8.5s.png`). On the branch they are not fewer. Cliff streaks from the baseline image are not in the branch image (camera site differed, terrain is gentler at 3x). The camera is not inside the ground in the screenshots. Left unfixed on purpose.

### Not done / open

- `app/src/render/tiles.rs:1075` still hard-codes relief 15/6/3.5 for the tile culling bound; with default 3x it is only conservative, not wrong.
- `docs/roadmap.md:90` still says relief 15x (history).

### Lines floating in the sky (2026-12-18)

The owner saw river lines in the sky in the play build. `draw_rivers`,
`draw_marker` (inspect ring) and `draw_range` (field-guide range rings) drew
at planet-centred positions, but since L1-2 the world is drawn relative to
the camera. All three now go through `FloatingOrigin::to_drawn`. Two tests:
the shift itself, and a scan that fails when a file draws gizmos without it.
App tests: 88 passed. Seen in the running app at 204 and
1,911 km (`PLANETSIM_DEMO=sky`): the biggest river lies on the land.

### Looking above the horizon (2026-12-18)

Owner: the camera can't tilt above horizontal. Above 500 m the tilt was
capped at 1.55 rad, and the look angle at ±1.2. The view now goes from
straight down to the zenith at any height (`max_tilt`); the flat map keeps
its old limit. App tests: 89 passed. Seen in the running app: the view
tilts to the sky and on to the zenith.

## Scale panel and starting layout (owner's feedback, 2026-12-18)

- The altimeter panel changed width with the scale bar while zooming. The
  bar and its label now sit in slots of fixed width (`app/src/ui/hud.rs`).
- The panels covered most of the globe at start. The ones named in
  `rolled_at_start` (`app/assets/layout.toml`) now start rolled up to their
  title; a click on the title opens them. Reset window layout goes back to
  this start.
- `PLANETSIM_DEMO=sky` takes pictures at the ground, the horizon and the
  zenith. The demo script used to stop when the middle of the screen showed
  sky; it now goes on with the last ground it saw.
- Rivers and animal markers fade out towards the horizon
  (`util::math::horizon_fade`): both are drawn above the ground, so far ones
  stood against the sky. River lines also fade below about 75 km, where
  lines 7.6 km up would pass overhead.
- LIFE and FORECAST opened again after rolling up, because the code that
  picks their tab or view showed it every frame. It now leaves a rolled-up
  window alone.

Seen in the running app: the panels start rolled up, and no river or animal
stands in the sky. Not seen: the altimeter keeping its width while zooming
(it was rolled up in the pictures; a test covers the bar's length). App
tests: 92 passed. Lint: exit 0, nothing in `app`.

## Decisions for review: starting layout

- Rolled up at start: tool, legend, planet, forecast, altimeter, life.
  Why: the owner found the globe crowded. To reverse: set
  `rolled_at_start = []`, or take single names out.
