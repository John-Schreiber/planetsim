# Stand-ins status (DESIGN item 30)

Branch `standins`, planetsim-6e, 2026-12-05: the animal glyphs. Branch
`standins2`, the same day: wind and current streaks, bloom and canopy from
baked tiles, and the impacts plan (`docs/deprecated/impacts-plan.md`). What is left
is listed under "Open". Worklog: `worklogs/2026-12-05-standins2.md`.

## Done

### Animals as glyphs (`app/src/fauna.rs`)

The gizmo line specks are now glyphs in the field guide's plate style. A
herd is an oval body with a head, a flock is a bird with swept-back wings,
and a shoal is a fish. Each is tinted by its lineage's colour.

- **Baked, not per pixel.** The three shapes are signed-distance shapes
  baked once at startup into a 96×32 atlas (`glyph_atlas`). All specks
  share one mesh, rebuilt each frame with one quad per speck, and one
  unlit, alpha-blended material. Nothing new runs per pixel.
- **Facing the camera.** Each glyph is a sprite that faces the camera,
  turned so it points along the speck's heading as seen on screen. Glyphs
  lying flat on the ground were tried first, and in the low oblique views
  they shrank to slivers.
- **Size.** A glyph's size follows its distance from the camera
  (`GLYPH_ANGLE` = 0.016 rad, about 30 px on a 4K screen), so it stays
  about the same size on screen at any height. It is 0.75–1.25 times that
  size, by the region's animal density.
- **Spawned in view.** Specks used to spawn over the whole globe, so a
  view at 38 km saw only two or three of them. They now spawn in the
  regions out to the horizon plus one region's width (`Fauna::look_near`).
  Their number is `SPECKS_IN_VIEW` (900) times the mean animal density in
  view, capped at `MAX_SPECKS`. Specks more than 1.5 × that reach away are
  dropped, so the camera moving brings new ones.
- **Cost.** See "Prices" below.

### Wind and current streaks (`app/src/flow.rs`, branch `standins2`)

The F key's flow particles were gizmo lines from CPU particles spread over
the whole globe. They are now streaks:

- **From the sim's fields.** Tracers advect through the sim's prevailing
  surface wind or ocean surface current (per cell, east and north m/s,
  `FlowField`), the same data as before.
- **Fixed density on screen.** Tracers (`STREAKS` = 2400) spawn at random
  points of the screen cast onto the globe and die when they leave the
  screen or pass the horizon, so the view is equally covered at any height.
- **Steady motion on screen.** The time-lapse grows with a tracer's
  distance from the camera, so a streak at the typical speed
  (`WIND_TYPICAL` 8 m/s, `CURRENT_TYPICAL` 0.25 m/s) crosses `SCREEN_RATE`
  = 0.05 rad of the view a second. In calm views (a still plateau) it eases
  faster, down to `CALM_FLOOR` = 15 % of the typical speed, so still air
  still shows its drift; colour, not motion, tells absolute speed.
- **Look.** One mesh of camera-facing ribbons, each through the tracer's
  last `TRAIL` × `TRAIL_DT` = 0.7 s of path, with a baked streak texture: a
  bright core in a dark ink rim (reads over snow and deep sea alike), a
  rounded head and a fading, thinning tail. Tinted by speed from four new
  theme roles in `theme.toml` (`wind_slow`, `wind_fast`, `current_slow`,
  `current_fast`), faded in and out with age. About 8 px wide at 4K.
- **Height.** Currents lie on the sea. The wind rides `WIND_LIFT` (3 km)
  above the highest shown ground of its cell and neighbours (times
  `WIND_CLEAR` = 1.6, to clear the near field's sub-cell peaks), eased over
  0.3 s, so it passes over ridges and shows a little parallax.
- **Draw order fix (also for the animal glyphs).** Blended meshes draw far
  to near by their origin. The patch and its rim are blended meshes at the
  globe's centre, as the glyph and streak meshes were, so they tied and the
  patch painted over animals and streaks near the camera. Both meshes now
  sit at the camera with their vertices relative to it; depth still hides
  them behind hills.

### Bloom and canopy from baked tiles (`noisetex.rs` `life_image`, `globe.wgsl` `life_tile`)

- One 256² RGBA8 tile with a full mip chain, baked at startup: r the bloom
  swirls (a twice domain-warped periodic noise, marbled like eddy
  filaments), g tree crowns (a dome per jittered grid cell, of varied size,
  missing in gaps a coarse noise opens between groves). Both average 0.5,
  so the last mips change nothing; the test `life_tiles` checks the chain,
  the means and the seams.
- The shader projects the tile along the axis the point faces most (one
  read; two or three blended near the cube's edges and corners), at the
  mip the pixel's footprint asks for, so a pattern finer than a pixel
  averages out instead of shimmering. Each pattern is read at two scales,
  the fine one turned (`OCTAVE_ROT`) so they never line up: bloom 400 km
  and 55 km tiles, canopy 6 km (groves) and 850 m (crowns).
- This replaces the bloom's own `fbm` octave loop (up to a dozen noise
  reads a pixel, where there was bloom) and the ridged crown channel of
  `fbm_looks` (which shared its loop, so that saves only arithmetic).
- Periods and texel count reach the shader as constants injected from
  `noisetex.rs` (`life_wgsl_consts`), one source.
- The bench gained a site over the greenest country (`Site::Green`, two
  rings of neighbours all green land) with `forest-38km` and
  `forest-lowest`: the crown tile runs only where there is canopy, so the
  old views didn't price it.

### Prices

`scripts/bench-frame.ps1`, release, 3840×2160, one hold per run, labels
`fauna-before` and `fauna-after` in `out/bench.jsonl`:

| view | mean ms before → after | p99 ms before → after | k triangles before → after |
|---|---|---|---|
| globe | 9.68 → 9.65 | 11.01 → 11.13 | 2953 → 2953 |
| orbit-150km | 8.13 → 8.11 | 9.21 → 9.30 | 3079 → 3080 |
| land-38km | 13.06 → 13.05 | 14.52 → 14.66 | 3609 → 3610 |
| land-lowest | 15.08 → 15.04 | 16.68 → 16.59 | 3609 → 3610 |
| land-38km-pan | 11.48 → 11.44 | 13.47 → 14.40 | 3609 → 3610 |
| sea-38km | 12.44 → 12.42 | 14.27 → 14.70 | 3609 → 3609 |
| sea-lowest | 13.72 → 13.76 | 15.86 → 15.62 | 3609 → 3609 |
| dusk-land-lowest | 16.52 → 16.44 | 18.44 → 17.44 | 3609 → 3610 |

The mean frame time doesn't change beyond noise (±0.1 ms) in any view;
p99 moves both ways, which is noise too. The land views gain 1–2 k
triangles: these are the glyphs (a few hundred quads). Few animals live in
the bench world (`out/bench/world-L6-S1-400.psnap`), so this prices a
light load. The worst case is `MAX_SPECKS`: 3000 quads (6 k triangles) in
one blended draw, and CPU work of the same order as the old gizmo lines.

### Prices, `standins2`

`scripts/bench-frame.ps1`, release, 3840×2160, labels `standins2-before`
(commit 239adc8: the new bench views on the old code, with the old gizmo
flow particles) and `standins2-after` (1f6eecc), in `out/bench.jsonl`:

| view | mean ms before → after | p99 ms before → after | transparent pass ms | k triangles |
|---|---|---|---|---|
| globe | 9.75 → 9.69 | 11.33 → 10.96 | 0.12 → 0.12 | 2953 → 2953 |
| land-38km | 13.07 → 13.24 | 14.37 → 14.69 | 1.13 → 1.13 | 3610 → 3610 |
| land-lowest | 15.19 → 15.05 | 16.40 → 16.22 | 1.45 → 1.44 | 3610 → 3610 |
| sea-38km | 16.68 → 12.40 | 23.09 → 13.97 | 1.38 → 1.39 | 3609 → 3609 |
| sea-lowest | 16.65 → 13.85 | 21.28 → 18.44 | 1.55 → 1.57 | 3609 → 3609 |
| forest-38km | 16.74 → 16.75 | 18.25 → 18.46 | 1.73 → 1.72 | 3611 → 3611 |
| forest-lowest | 17.93 → 17.77 | 19.76 → 19.78 | 1.95 → 1.92 | 3611 → 3611 |
| wind-globe | 13.13 → 10.38 | 20.25 → 11.76 | 0.12 → 0.30 | 2953 → 2987 |
| wind-land-38km | 16.66 → 13.45 | 21.69 → 14.77 | 1.12 → 1.22 | 3610 → 3644 |
| currents-sea-38km | 12.95 → 12.70 | 18.42 → 14.21 | 1.42 → 1.51 | 3609 → 3644 |

- **Streaks**, within the after run (same view without and with them):
  globe +0.7 ms, land-38km +0.2 ms, sea-38km +0.3 ms; the transparent
  pass grows 0.1–0.2 ms (34 k triangles, one blended draw). The old gizmo
  particles cost about +3.5 ms in the same views (before run), so the
  wind views got about 3 ms cheaper.
- **Life tiles**: the land and forest views are unchanged within noise
  (±0.2 ms), as expected: the crown channel shared a loop. The sea views'
  4 ms drop is mostly noise in the before run (its sea p99s are high, and
  another session's runs were active on the machine that hour); the bloom
  saving is real but small (bloom covers little of the bench's open sea).
  A quiet re-run of `sea-38km` before and after would pin it down.

## Decisions for review

34. **Glyphs face the camera** rather than lying flat on the ground. Flat
    glyphs vanish in oblique views. To reverse, build the quad from the
    tangent plane (heading and `heading × up`) instead of the camera's
    right and up vectors.
35. **Glyph size is set by angle**: `GLYPH_ANGLE` = 0.016 rad, a constant
    in `fauna.rs`, not a knob.
36. **Specks spawn in view only**, at `SPECKS_IN_VIEW` = 900 times the mean
    density in view. To reverse, weight spots over the whole globe again
    (`look_near` with a reach of π).
37. **Shapes**: herd = body and head, flock = chevron bird, shoal = fish.
    These are placeholders by the item's own words. Per-lineage body plans
    (from traits) would be the next step.

Branch `standins2`:

38. **Streaks are CPU tracers in one ribbon mesh**, not GPU advection or a
    line-integral texture. It reuses the glyph approach, costs little (see
    Prices), and needs no compute pass. To go further, the plan in the item
    (GPU-advected streaks) still stands; `flow.rs` keeps the same inputs.
39. **Fixed count on screen**: `STREAKS` = 2400, spawned at random screen
    points. A constant in `flow.rs`; raise it for denser fields.
40. **Time-lapse by distance, easing faster in calm views**
    (`CALM_FLOOR` = 0.15). Motion is relative; colour carries the absolute
    speed. To reverse (a fixed pace), set `CALM_FLOOR` to 1.0.
41. **The wind rides 3 km over the highest ground around** (`WIND_LIFT`,
    `WIND_CLEAR` = 1.6, neighbour maximum, eased). The sim's wind is a
    surface wind; the height is for reading it over the near field's
    peaks. Over the highest mountains some streaks near the camera are
    still buried (see Open). To reverse, set `WIND_CLEAR` to 1 and
    `WIND_LIFT` lower.
42. **Streak colours are theme roles** (`theme.toml`: `wind_slow`,
    `wind_fast`, `current_slow`, `current_fast`; pale grey to amber, pale
    teal to pale yellow-green), so they hot-reload with the theme. To move
    them, they are four fields in `theme::Theme`.
43. **Glyph and streak meshes sit at the camera** (vertices relative to
    it), so they draw after the blended patch and rim. This changes the
    animal glyphs too (they were hidden near the camera over a patch). To
    reverse, set the anchor back to the origin; a render-order fix in the
    patch would be the alternative.
44. **Life tiles are laid by a cube-axis projection** (one read, two or
    three near the cube's edges), not triplanar (always three). Near the
    edges the pattern stretches up to ~1.8× and two reads blend. To
    reverse, read all three axes in `life_tile`.
45. **Tile scales**: bloom 400 km and 55 km, canopy 6 km and 850 m tiles
    (`BLOOM_PERIOD`, `BLOOM_FINE`, `CANOPY_PERIOD`, `CANOPY_FINE` in
    `noisetex.rs`). The crowns' strength in the colour is unchanged
    (`0.45 * crowns - 0.12` of canopy), so forests keep their colour.
46. **Impacts: plan only** (`docs/deprecated/impacts-plan.md`). Step 1 and 2 are small
    but nothing can price them yet: the first thing to build is a bench
    view that fires a strike. The plan's three open choices have defaults
    there (`IMPACT_LAPSE` = 20, sprites for the dust pall, an
    `impacts.ejecta_fade_yr` knob).
47. **The bench gained five views** (`forest-38km`, `forest-lowest`,
    `wind-globe`, `wind-land-38km`, `currents-sea-38km`) and a site; a full
    bench run takes about a minute longer. `PLANETSIM_BENCH_VIEWS` picks
    fewer.

## Open (where to start)

- **Wind over the highest mountains.** Near the camera over the highest
  ranges some streaks still pass under the near field's peaks
  (`wind-land-38km`). Fix: sample the near field's own height
  (`nearfield.rs`) for tracers inside it, or raise `WIND_CLEAR` there.
- **Wind and currents, further.** GPU-advected streaks or a line-integral
  texture (the item's first idea), if the owner wants a denser field; and
  streaks on the flat map (hidden there today, as before).
- **Life on the globe, the rest of it**
  - The crown tile is subtle at 38 km in the bench world (its forests are
    mostly low canopy); judge it by eye over a dense forest. The tile's
    look is in `canopy_tile` (crown size, gaps) and its strength in
    `globe.wgsl` (`0.45 * crowns - 0.12`).
  - Lights for societies: check that they are drawn only where the sim
    has societies.
  - Glyphs per lineage body plan (legs, wings, fins from traits) instead
    of three fixed shapes.
- **Impacts**: `docs/deprecated/impacts-plan.md`, six steps. Start with a bench view
  that fires a strike, then step 1 (size and timing from the sim, removing
  the hand-synced `CRATER_RATIO` in `interact.rs`) and step 2 (the melt
  crack tile, in the life tile's free blue channel).

## Checks

`standins2`: see the worklog for the final checks.

`standins`:

- app tests: 25 pass (`test --profile fast -p app --features dev`).
- lint: no new warnings.
- `PLANETSIM_DEMO=1` runs at 1600×900 and 3840×2160. At 38 km the herd
  glyphs read clearly, a body and a head pointing along the heading. Not
  yet tried by hand: toggling animals and flying low over sea to see
  shoals.
