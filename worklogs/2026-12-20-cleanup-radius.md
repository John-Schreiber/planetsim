# 2026-12-20 cleanup-radius (roadmap cleanup 9: the viewer takes the radius from the sim)

## Done (commit be74e04)
- `Frame` carries `radius_m` (`world.params.radius_m`); `apply_frame` sets `Globe::radius_m` each frame.
- `render::globe::default_radius_m()` = the sim's `planet.radius` data default
  (`sim::knobs::data_defaults()`): the only radius used before the first frame.
  Both `Globe` constructors use it; no 6371 literal is left in non-test app code
  except those listed below as deliberate.
- `input/interact.rs`: `RADIUS_KM` const removed; `Interact::radius_km` is copied
  from `Globe` in `interact_controls`; brush, crater, plume, shower spread and the
  brush ring scale to it.
- `globe.wgsl` glints: cells were `up * 63710` (100 m on Earth); now
  `bitcast<f32>(g.cells.w) / 100.0` (the radius already in the uniform). 6371000/100
  is exact in f32, so Earth is bit-identical.
- `globe_vertex.wesl`: `tile_m_frac` initial value 6371000 → 0 (always overwritten
  from the tile; `.w` is the radius from `tiles.rs` `ctx.input.radius_m`).
- `aurora.rs` `AuroraUniform::new()`: initial `geo.x`/`tau.w` from the default
  radius (overwritten from `globe.radius_m` on the first update anyway).
- `ui/hud.rs` ladder ticks: lowest tick from `CROUCH_HEIGHT_M` directly instead of
  `MIN_ALTITUDE * radius_km` (same on Earth).

## Radius literals left, and why
- `input/camera.rs:98 MIN_ALTITUDE` (crouch / Earth radius): used by the HUD ladder's
  scale (`hud.rs` `ladder_y`) and bench sweep. The camera itself clamps with
  `crouch_altitude_radii(globe.radius_m)`. **Open**: `ladder_y` should take the
  radius (small; bottom of the ladder is off-scale on other planets).
- `dev/bench/views.rs` `EYE_ALTITUDE`, `HOVER_ALTITUDE` (1.7 m, 100 m on Earth):
  bench reference views, documented as Earth-radius; on a half-size planet the
  hover view is 50 m. Deliberate (bench views are fixed in radii).
- `crates/sim/data/marks.toml` `reference_radius = core:planet.radius`: deliberate reference.
- Tests: `tiles.rs` 1140–1151, 1285–1287, 1467, 1485; `camera.rs` 788, 862; `hud.rs`
  422–424; `aurora.rs` 848, 866; `dev/parity.rs` 689, 732, 875 (dev parity checks
  at Earth scale). Left as is.

## Comparisons (frame bench, -Fast 1600x1000, world-L7-S1-400-f43, before = 8fcea02)
max channel difference per pixel, before vs after:
- globe: 27,393 px, max 27 (master noise: up to ~250k, max ~150)
- orbit-150km: 1,233 px, max 8 (noise ~8k, max ~100)
- land-38km: 2 px, max 1 (ground views are said to be identical run to run; 2 px at 1/255 — treat as noise, unconfirmed)
- land-hover: 0 px
Shots: out/bench/shots/{before,after}-earth-*.png. Timings unchanged within noise.

## Not done: a half-radius planet
I made a world with `PLANETSIM_DATA` pointing at a data copy with
`planet.radius = 3185500`, via `cargo ex bench_world`. Its before/after shots were
the same (3,794 px max 9 at orbit, 0 at hover), so the override was not read:
`PLANETSIM_DATA` needs `sim-core/dev-data`, which the plain example build does not
enable. I deleted the misnamed world file. To do: run
`cargo ex bench_world --features sim-core/dev-data -- 6 1 300 out/bench/world-half.psnap`
with `PLANETSIM_DATA=<copy of crates/sim/data with radius 3185500>` (or set the knob in the
knobs panel and rebuild the planet in the app), then bench orbit-150km and land-hover on
8fcea02 and on this branch. Expected before the fix: the globe drew the half-size
planet's metres as if the radius were 6371 km (tiles, camera speeds, relief scale),
and brush and crater rings were drawn at half their true size.

## Checks
fast-build OK; lint OK (only the sim crate's existing warnings); app tests
(`test --profile fast -p app --features dev`) 130 passed, 1 ignored. Sim crates were not
changed, so ftest-all was not run.

## Decisions for review
- Radius sent every frame (one f64), not once per world: simplest, and it follows the
  knob when the planet is rebuilt. To reverse, send it with `new_topology`.
- Default before the first frame = the sim's data default, not a viewer constant.
- Bench views stay fixed in radii (Earth metres); not changed to metres.
