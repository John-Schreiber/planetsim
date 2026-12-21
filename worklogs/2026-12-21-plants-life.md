# 2026-12-21 plants-life: colour/tone variation and wind sway

Branch `plants-life` (from master 5eabd66). Budget: 25 tool calls (owner).

## Done
- **Colour and tone** (commit 54c2364). `figure_mesh` now gives each vertex its blade number and
  how far along the blade it is. Per vertex: bases darker (`base_dark` 0.35, fading as (1-t)^1.5),
  tips toward straw (`tip_pale` 0.35 · t³). Per blade: a share yellowed or dead (`dead_share` 0.10
  mean, each tuft 0–2× from its hash, more on dry ground; half again as many half-yellow), ±8 %
  tone. Per plant: brightness ±10 % (`tint_spread` 0.06 → 0.10), hue ±8 % (`hue_spread`, new).
  By place: a ground-fixed two-scale value field (`patch_m` 9 m) makes patches drier (toward
  straw, `patch_dry` 0.45) or greener; drier where the cell's soil is dry. Moisture used:
  `ground_c` lane 2 (soil wetness, the lane the cover tint already reads). Rain lane not used.
  Straw = the live colour's grey toward the litter tone × `straw_lift` 1.25. Knobs in
  `crates/sim/data/roles.toml` [plants] (one source of truth, read by `sim_detail::tables`).
- **Wind sway**: written, parked on branch `plants-life-sway-wip` (not merged into plants-life):
  `ExtendedMaterial<StandardMaterial, PlantSway>` (extension, not a custom material, so lighting
  stays Bevy's), `app/assets/shaders/plant_sway.wgsl`; UV_0 = flex (height²/plant height, root 0)
  and per-plant phase; bend = steady lean + ground-fixed gust field (three waves fitting a 4096 m
  period, drifting downwind at the wind speed) + per-plant flutter (0.35–0.85 Hz, own phase);
  ≤ 3 % of height at 10 m/s (D6). Wind from `FlowField.wind` at the cell under the eye (climate
  east/north), lagged 4 s; fallback knob 4 m/s east.

## Measured
- Bench (fast, 1600x1000, world-L7-S1-400-f43, 2 runs, with the sway build): opaque GPU ms
  plants on/off: eye 8.09/8.12, 8.52/8.58; 10m 8.22/8.24, 8.67/8.48; hover 7.43/7.43, 7.51/7.68.
  No difference, but see below: the plants were not drawn in that build.

## Open (blocking)
- **Plants invisible with the sway material.** Triangles are submitted (3838k vs 1965k without)
  but the shots show bare ground, no error in the log. Suspected: `materials.get_mut` every frame
  (to tick the clock) re-prepares the material every frame and it is never ready. Fix to try: set
  the material only on build / wind change, take the clock from a source that does not touch the
  material asset (e.g. a ShaderBuffer, or `globals.time` if real time is acceptable — bench pauses
  virtual time), then recheck shots. Also: first wind frames diffed to 0 because `Time` (virtual)
  is paused in the bench; the WIP switched to `Time<Real>`.
- **Colour unverified by eye**: the only shots taken were with the broken sway build. Rebuild
  plants-life (colour only) and shoot forest-eye/10m/hover.
- Bench wind views (`forest-eye-wind-a/b/c`) are on the WIP branch; they are ~6.5 s apart, not 1 s.

## Checks
- fast-build OK (both). App tests 132 passed (sway build). Lint: one new warning
  (too_many_arguments on update_plants) fixed with an allow on the WIP branch, not re-linted.
  Sim tests (workspace minus app, with the roles.toml/figure_mesh changes): all passed.

## Decisions for review
- D6 kept at 3 % of height at 10 m/s: that is ~4 mm at a 0.3 m tuft in 4 m/s wind, likely
  invisible. Real grass bends far more; raise `sway_share` once it draws (knob).
- Dry/green patches from soil wetness + a 9 m value field (no rain lane); era/lineage colour later
  (plan step 4).
- Sway on real time, so grass moves while the world is paused. Reverse: use `Time` (virtual).
