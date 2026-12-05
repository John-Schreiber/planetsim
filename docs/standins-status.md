# Stand-ins status (DESIGN item 30)

Branch `standins`, planetsim-6e, 2026-12-05. Handover: this branch stops
after the animal glyphs; the rest of item 30 is open and listed below.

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

## Open (where to start)

- **Life on the globe, the rest of it**
  - The bloom swirl and the canopy in `globe.wgsl` still use noise taps,
    on the baked 3D `noise_tex`. The item asks for baked 2D tiles instead.
    Start with a tile baked in `noisetex.rs`, then price the
    `land-38km` and `sea-38km` views.
  - Lights for societies: check that they are drawn only where the sim
    has societies.
  - Glyphs per lineage body plan (legs, wings, fins from traits) instead
    of three fixed shapes.
- **Wind and currents** (`effects.rs`: flow particles on the F key,
  gizmo lines from CPU particles). Not started.
  - The item asks for GPU-advected streaks or a line-integral texture,
    coloured by speed, fading with age, at a fixed density on screen.
  - A cheap first step: reuse the glyph approach. Draw one mesh of
    ribbon quads, each a particle's recent path, with a baked streak
    texture, instead of gizmo lines.
- **Impacts** (`globe.wgsl` `player_effects`). Not started.
  - The item asks for a size-driven shockwave and an ejecta curtain, a
    dust pall carried by the wind, a cooling melt sheet with a baked
    crack tile, a sky flash, and craters from the sim's own state.
  - This is the largest part; it needs a plan doc first.

## Checks

- app tests: 25 pass (`test --profile fast -p app --features dev`).
- lint: no new warnings.
- `PLANETSIM_DEMO=1` runs at 1600×900 and 3840×2160. At 38 km the herd
  glyphs read clearly, a body and a head pointing along the heading. Not
  yet tried by hand: toggling animals and flying low over sea to see
  shoals.
