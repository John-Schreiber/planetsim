# 2026-12-05: rough coasts (DESIGN 28, first bullet)

Branch `rough-coasts`, from master ed01000. Owner's bug: "isostatic coast
changes and water level are a bit rough" (`docs/shots/coast-rough-2026-12-05.png`).

## Reproducing

`PLANETSIM_DEMO=coast` (new; commit 0b4584d) picks a low shore cell
(within 300 m of sea level, with sea beside it) backed by the highest land,
looks down at it from 0.03 and 0.006 radii, cuts a patch, then drops to
0.0045 and shoots for a minute. Run on `--scenario scenarios/earth-today`:

    $env:PLANETSIM_RUN = "rough-coasts"; $env:PLANETSIM_DEMO = "coast"
    pwsh -File scripts/cargo-queue.ps1 fast -- --scenario scenarios/earth-today

Before (master): `docs/shots/coast-rough-before-2026-12-05.jpg` (0.006
radii) and `coast-rough-before-low-2026-12-05.jpg` (0.0045, patch spun up).
Sea painted over hills in blocks, land at the sea surface, and the patch
square a flat sheet of sea at its own level, as in the owner's shot.

After: `docs/shots/coast-rough-after-2026-12-05.jpg`,
`coast-rough-after-low-2026-12-05.jpg`. One sea surface, one coastline on
the geometry, no square. Full runs in `out/before/`, `out/after/` and
`out/demo-*.png` of this worktree (not committed).

## Root causes

1. **The coast is paint; the relief isn't.** The globe draws its coast in
   the fragment shader from the cells' height code plus `coast_fbm`, whose
   amplitude (`coast_amp`, up to 0.6 code ≈ 7 km of height) moves the shore
   by up to about a cell (~120 km at level 6). Its geometry eases to sea
   level on the code alone. The near field and the patch overlay added
   real relief wherever the *cells* were land (`smoothstep(0, 40, land)`),
   while the paint decided land and sea elsewhere. So close up, sea was
   painted over hundreds of metres of relief and land onto the flat sea
   surface: the "blocks of land and sea at different water levels". Not
   a time-lag problem: the near field reads the same live keyframes as the
   globe.
2. **The patch was frozen to its cut.** The overlay drew
   `max(patch_h, 0) − base_at_cut` over the live cells. Where the patch
   seed said sea (it copied the paint: −(0.5 − hc)·12 km), that pulled
   the live land down to sea level: a flat square at a different level
   (the "square holes"). Where the live coast moved since the cut, patch
   relief and live coast disagreed. The patch's own sea level stays the
   one at the cut.
3. **Flat tan plains:** an artifact, not physics. `globe_start_height`
   gave land the noise drew over cells at sea a floor of
   `clamp((hc − 0.5)·12000, 1, 30)` m: flat plains 1–30 m above the sea,
   then the overlay drew them. The patch itself has no marine fill (sea
   cells are base cells and export sediment); its lakes are filled only
   for routing. Rivers do grade land down to their base level (0) near
   outlets, which is physical, but small.
4. **Cells flipping in one step:** the globe's cells don't; their heights
   follow the minimum-jerk keyframes, so the code (and the painted coast)
   moves smoothly. What did step: near-field roughness, which was 0 at
   or below sea level and jumped to the full neighbour relief when a cell
   rose above it (the near field rebuilds on a 5 m roughness change and
   morphs 0.6 s, so it showed as a swell, not a pop).

The coordinator's lead (docs/lod-optimization.md, "Rough coasts" on master:
the patch as a change from its seed over the live height, land and sea on
the final height against the live sea level) matched 2; 1 was the larger
part and needed the same rule for the near field.

## The fix (commit 1f1fabc)

`app/src/shore.rs`, mirrored in `globe_vertex.wesl` (`coast_*`):

- **Coast height** `s` = live blended code as metres + the globe's coast
  noise. The noise is baked per vertex on the CPU (`shore::vertex_noise`,
  the Rust port of `coast_fbm` moved here from `patchview`, octaves down
  to twice the vertex spacing; on the near field it rides in the detail's
  w and morphs). Its amplitude is per cell (`cell_noise_amp`: the code's
  least-squares slope × 2.4 cell spacings, packed in word 13's top 16
  bits), blended by the vertex, so it is smooth in space and in time.
  First try: exact per-triangle slope from barycentric gradients, as the
  globe's per-pixel `fwidth` does. It jumped at the cells' triangle edges
  and drew dotted lines of islands across the sea; dropped.
- **Surface** = the cells floored at sea level, eased on `s` (instead of
  the code), at least a coastal plain rising 0.04 m per m of `s` (cap
  150 m) where the noise draws land over cells at sea; `s` itself at sea;
  plus detail faded in over ±40 m of `s`; plus, for the patch, its change
  since its seed (`mesh_h − seed`, not faded).
- **Land** where the surface is above sea level; the sea surface at 0.
  More than 2 × 300 m of `s` inland, pits below sea level stay dry land.
- **Fragment:** on the near field and the patch (`near.w < 0`) the full
  coast noise is replaced by its octaves finer than a vertex spacing
  (`coast_fine`), shifting the shore by up to 0.8 spacing, so the paint
  stays on the geometry's coast. `near.x` now carries the near field's
  finest spacing for this.
- **Patch seed** = the same function at the cut (`add_near_detail`), so
  its own sea starts on the near field's. `PatchFrame` carries the seed
  and the near field's detail instead of the cut-time base; the relief
  texture is x detail, y change since the seed, zw gradient.
- **Roughness** fades in over the first 100 m above sea (`ROUGH_FADE_M`).
- Constants are defined once in `shore.rs` and put into both shaders
  (`shore::wgsl_consts`, a marker line in globe_vertex.wesl); a test checks
  the marker took.

Test: `patchview::tests::patch_sea_follows_the_live_sea_level` (app). A
level-4 world, a 192 km patch cut at a shore: the seed equals the near
field's surface (so the same sea); after 30 world steps (3 Myr: the
ground moved by up to 6 km, 973 of 2304 cells changed between land and
sea) and 150 patch steps, the overlay and the near field share one coast
height, agree on land and sea wherever the patch didn't change the
ground, and the patch's sea is drawn at the live sea level. It also
decodes the relief texture and checks its two channels.

## Measurements

Tests: `cargo ftest` all pass; `cargo test --profile fast -p app
--features dev` 30 pass (new: the agreement test, two `shore` tests, the
shader constants check); `cargo lint` adds no warnings.

Near-field rebuild (worker thread, demo log): 25–34 ms before, 38–43 ms
after (the coast noise per vertex). Not on the frame.

Frame bench (`scripts/bench-frame.ps1 -Fast`, 4K, bench world L6 S1
400 Myr, both runs under the queue hold one after the other; GPU passes
don't depend on the profile). `rough-before` is master ed01000's app built
in this worktree, `rough-after` commit 1f1fabc. ms, opaque pass:

| View | before | after |
|---|---|---|
| globe | 7.45 | 7.84 |
| day-globe | 8.25 | 8.46 |
| orbit-150km | 5.25 | 3.90 |
| land-38km | 9.54 | 7.25 |
| land-lowest | 11.15 | 7.46 |
| sea-lowest | 9.88 | 9.19 |
| noon-land-38km | 10.57 | 7.88 |
| dusk-land-lowest | 12.20 | 8.42 |
| forest-lowest | 13.32 | 9.78 |

Frame means: land-38km 13.14 → 10.46, land-lowest 15.14 → 11.07,
forest-lowest 17.90 → 13.97, globe 9.67 → 10.13. Full tables in
`out/bench.jsonl`.

Why close-up views got 2–4 ms cheaper: the fragment shader runs
`coast_fbm` (a warp plus up to 16 octaves) wherever the pixel *might*
reach the coast, `|hc0 − 0.5| < coast_amp · COAST_MAX`. On steep
mountain coasts `coast_amp` is near its 0.6 cap, so that test passed over
most of the land in view. The near field and patch now skip it and run
only the few sub-vertex octaves inside a band about a vertex spacing wide.

The globe-only views read 0.2–0.4 ms slower. The globe's vertex shader
had picked up the per-cell amplitude read and sum for all 1.5 M vertices;
it now runs only in the near-field and overlay variants (after the bench,
not re-measured; the globe's shader is otherwise unchanged, so the rest is
run-to-run noise).

## Decisions for review

1. **The coast noise moves the near field's geometry.** Close up, the
   near field and the patch now draw the coast the globe paints, by
   lowering hills to the sea and raising a plain where the paint says
   land. The alternative (drop the noise close up and draw the cells'
   own coast) would not meet the globe beyond the near field. Reverse:
   `select(0.0, noise, …)` → 0 in `coast_height` (globe_vertex.wesl) and
   the fragment's `g.near.w < 0` branch.
2. **Coastal plain** where the noise draws land over cells at sea: rising
   0.04 m per m of coast height, at most 150 m (`shore::PLAIN_RISE`,
   `PLAIN_MAX_M`), instead of the old flat 1–30 m. About 1.5 m/km at a
   level-6 shore: a low coastal plain. Knob candidates if the owner wants
   them live.
3. **Pits inland stay dry** beyond 2 × 300 m of coast height; nearer the
   coast a dip below sea level floods (an inlet). Reverse: `inland()` in
   shore.rs and `coast_draw`/`coast_code` in the shader.
4. **The patch isn't re-levelled in its own simulation:** it still erodes
   toward the sea level of its cut. Only its drawing follows the live sea
   (its change since its seed rides on the live surface). Re-levelling the
   running patch (shift `h` by the live change, `reset_sea`) would let
   its rivers grade to the new sea; left for LoD phase 6, which reseeds
   the patch anyway.
5. **The far globe is unchanged:** its geometry still eases on the code
   without the noise, so from orbit the paint and the relief can differ
   by up to a cell, as before. Fixed by construction in LoD phase 2.
6. `PLANETSIM_DEMO=coast` added beside `focus`.

## Open

- Far globe, as 5.
- The near field's coarser rings take their sub-vertex wiggle from the
  pixel footprint (×16) as a stand-in for their spacing.
- Re-level the running patch (4).
- At very steep shores the eased surface stands as a cliff band along the
  coast (visible at 0.03 radii); it was there before (the same ease).
