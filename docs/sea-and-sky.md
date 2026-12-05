# Sea and sky: wind waves, swell and clouds on the globe

> **Now (2026-12-05):** Archived, superseded in part: the clouds were removed by the 4K work, and the waves are now a baked tile. Swell and the fire-glow review are in the roadmap. See the [roadmap](roadmap.md) for order and open decisions.

Status 2026-12-03, branch `sea-sky`. All of it is in
`app/assets/shaders/globe.wgsl` (`wind_waves`, `cloud_field`, `cumulus`,
`weather`). The inputs are the climate's per-cell wind (east, north, ±25 m/s),
rain and temperature, which `app/src/prep.rs` packs as `climate`.

## A trap on the sphere: anything "along the wind"

The wind direction at a pixel lies in the surface, so `dot(up, dir)` is
exactly 0. You cannot build a wave phase from it (`k · dot(up, dir)` is flat),
and you cannot stretch noise along it with `up + dir · dot(up, dir) · s`
(no stretch). Sliding noise by `dir · time` fails the other way: wherever the
wind turns, neighbouring pixels slide by different amounts. The difference
grows with time, so after a few minutes the pattern shears into garbage.

What works:

- **Fixed world directions, weighted by the wind** (waves). Each train has a
  fixed direction and frequency, so its phase is well defined everywhere.
  The wind only picks how much of each shows.
- **Taps along the wind** (clouds, foam). Sample a static field at
  `up ± dir · δ` and average. That smears it along the wind without moving
  anything.
- **Bounded drift with handover** (clouds, cumulus). Drift only within a
  generation's life, then hand over to a fresh generation.

The dune ripples in `ground_detail` (Quartz) used the `dot(up, wd)`
stretch, so they never lined up. They now use `crests`, the waves' train bank
with no time term (fixed 2026-12-03).

## Wind waves (done)

Five octaves, wavelengths 1/500 of the radius down by 2.4× each. Each octave
has a bank of 48 plane-wave trains on a golden spiral of world directions,
rotated per octave. A train's weight is `(½ + ½ cos θ)^(2s)`, where θ is the
angle between its direction across the surface and the wind. The spreading
exponent s runs from 8 in light air to 20 in strong wind (half weight at
about ±25° and ±15°). A wider spread (s of 1–4, 2026-12-03) made the
crossing trains interfere into dimples instead of long crests. Trains that point
nearly through the surface (tangent length below 0.55–0.85) are left out, so
their crests don't stretch. The amplitude is renormalised by
`√Σw²`, so the sea's energy doesn't depend on how many trains count.

- Dispersion: ω grows as √k, so longer waves run faster. The time scale is
  sped up like the rest of the globe.
- Wind builds the long octaves (`build`). Light air leaves ripples.
- A slow, gentle phase warp per octave (one gradient-noise call, 2 rad at
  about 12 wavelengths) bends the crests, so they don't look like corduroy.
- The slope that a pixel can't resolve becomes glint roughness, as before.
- Whitecaps sit on the resolved crests (`crest` > ~0.15–0.8) in strong wind.
  They are streaked downwind with three taps of static noise, and the moving
  crests carry them.

## Swell (option 3, later)

The open ocean is mostly swell: long, regular waves raised by storms far away
that outrun them, often crossing the local wind sea at an angle. Today every
train follows the local wind, so a calm patch has no long waves, and a storm
belt's seas stop at its edge.

Plan:

1. **A swell field per cell, on the sim side (or app side, at frame
   prep).** Accumulate wave energy where the wind is strong and has a long
   fetch over water. Then let it propagate downwind along great circles,
   decaying slowly (swell travels thousands of km). Cheapest version:
   repeatedly smooth the strong-wind field over ocean cells, advected along
   the wind (a few passes, like `wind_smoothing_passes`). Keep a direction
   (unit vector) and a height per cell.
2. **Two more bytes per cell in the vertex data**: swell direction (an angle)
   and height. Pack them beside `climate`.
3. **Shader**: one extra octave below the wind sea (wavelength ~2.4× the
   longest), with a narrow spread (s ≈ 8). It is weighted by the swell
   direction rather than the wind, with amplitude from swell height. It
   reuses `wind_waves`'s train bank, with no new sampling scheme.
4. Coasts: swell refracts and slows in shallow water, so its crests turn to
   meet the shore. As a first step, damp it by depth (`depth_m` is already
   there) and bend the weight toward the depth gradient.

Cost: one more octave of the train bank (~16 dot products, a few sin/cos).

## Dunes (done)

Sand ripples (Quartz, two bands: ~1/400 and ~1/4000 of the radius) blend
from the plain grain noise to crests across the wind as wind and dryness
rise. `crests` weights trains by |cos θ|⁸, since either way along the wind
counts, and uses the grain noise as the phase warp, so the crests bend and
break. The cost is the same two noise calls as before, plus the bank's dot
products.

## Clouds (done)

- **Generations.** Two cloud generations, half a life (90 s) apart, each with
  its own pattern (a seed from its generation number). Each drifts with the
  wind for its life only. Where the wind varies, that drift stretches and
  shears it. A generation fades in and out with sin² weights that sum to
  one, and the blend is renormalised by `√Σw²`, so contrast doesn't dip
  mid-handover. Clouds form and dissipate instead of ghosting.
- **No beat.** Each place's clock is offset by a slow noise, so handovers
  roll across the globe instead of happening everywhere at once.
- **Streets and streaks.** The fine layer (2 taps) and the wisps (3 taps)
  are smeared along the wind, more in stronger wind.
- **Cumulus.** Where the air is warm and wet, puffs sit on a jittered lattice
  (8 nearest cells, as `worley8`). Each has its own birth, lifetime and
  size: it grows fast and melts more slowly, with lumpy edges. Two lattices
  hand over like the generations. Drawn only where a puff spans a few pixels.
- Drift speed is `CLOUD_DRIFT` = 6e-5 rad/s per m/s, about 7× the old drift.

Cost: the clouds now sample the field twice plus a cheaper shadow twice. Before,
it was two fields plus one shadow, with fewer taps. Cumulus adds 16 hashes and
2 value-noise calls in warm, wet air. Measure in release if frame time on
the 4K screens suffers. The shadow could drop to one generation.

## Open (wound up 2026-12-04)

- **The waves' GPU cost is still unmeasured.** `WAVE_TRAINS` went from 16
  to 48 for longer crests (7849fc0). Plan: a release build at 4K
  (`PLANETSIM_WINDOW=3840x2160 PLANETSIM_NOVSYNC=1 PLANETSIM_FPS=0`) with 48
  and then 16 trains, comparing the median `frame_ms_avg` in
  `out/viewer.jsonl`. Use the fixed-camera bench with a sea view (4f's), not
  the plain demo. From orbit only the longest octave is active, so the
  demo understates the worst case, which is close over open sea with all 5
  octaves. This is a heavy job; book a slot with the merger. If 48 costs
  too much, try 32, or cut trains by octave (the short octaves need fewer).
- **Wildfire night glow (73's fire merge, on interact): not yet judged.**
  Screenshots were taken with `PLANETSIM_DEMO=fire` at midnight and at both
  twilights, but not reviewed or kept. The demo only shows midnight. To
  shoot dusk, add a temporary hour offset to `day.hour_angle` in the demo's
  `"fire"` step (±1.5 rad puts the sun just below the horizon). Things to
  check: the glow's terminator band (`smoothstep(-0.15, 0.02, ·)`) against
  the city lights, and whether the fronts' drift and shimmer read as steady
  motion rather than a beat.
- Swell (above).
- Rivers render poorly (DESIGN.md item 21).
