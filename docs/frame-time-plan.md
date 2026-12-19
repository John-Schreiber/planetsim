# Close-view frame time: where it goes and a plan to bring it down

> **Now (2026-12-18):** Items 1 (early stop, local band) and 3 (narrow wall
> blend) are built into the normal shader, together with a front-to-back tile
> order and a fix for periodic 30 ms stalls; the baked warp (item 1's second
> half), baked patterns (5) and the keyframe-blend (4) are not. At eye height
> a 4K frame is still about 50 ms: see "Ground view, 2026-12-18" below and
> `worklogs/2026-12-18-ground-view-speed.md` for the split and what is left.
> The 2026-12-13 text below is kept as written (measured on branch
> `frame-time`, from `0.2` at 1f910de, before the tiles went down to eye
> height).

## Ground view, 2026-12-18 (branch `ground-view-speed`)

Measured at eye height (1.7 m), 100 m and 38 km over the rugged site,
3840x2160 borderless fullscreen, `fast` profile, GPU opaque pass:

| | land-eye | land-hover | land-38km |
|---|---|---|---|
| before | 72.4 ms (10.0 M triangles) | 52.2 (5.8 M) | 16.5 (1.0 M) |
| tiles nearest first | 63.7 | 45.5 | 16.5 |
| local coast band, early stop, interpolated cell code, narrow wall blend | 53.7 | 37.4 | 11.3 |

Where the rest goes at eye height (53.7 ms): vertices and raster 14.9 (the
flat shader), steep-face second read 9.5, mineral patterns 13.6 (both reads),
bump 2.7, colour noises 1.5, remaining coast 3.3; half-resolution runs at
the same tiles show about 19 ms of the shading follow the triangle count (2x2
quads of tiny triangles), not the pixels. What is not done: baked coast warp,
baked patterns, a cheaper vertex gather, hidden-tile culling; options and
estimates are in the worklog.

## The problem

After step 0c the close views roughly doubled (C5 bench, 3840×2160, mean
frame ms, 0.1 → 0c): globe 3.85 → 5.36, orbit-150km 8.41 → 13.66,
land-38km 10.83 → 15.24, land-lowest 11.02 → 20.26, sea-lowest 12.02 →
19.74, land-38km-pan 11.11 → 23.14, limb 5.60 → 9.79. The screen is 60 Hz
(16.7 ms). The flat ablation (vertex colour, unlit) stays near 0.1's (0.9
ms opaque at 1.1 M triangles), so geometry is not the problem: it is the
ground's fragment shader (`globe.wgsl`).

## Where the time goes (measured)

RTX 3070, 4K, vsync off, world `out/bench/world-L7-S1-400.psnap`, GPU
opaque pass in ms. "Release" rows are one `--release` run (`ft-base`);
"fast" rows are `-Fast` runs (`ft-exp`, `ft-exp2`), whose GPU times match
release within ~0.3 ms (land-lowest-vertex: 11.35 release, 11.34 fast).
Single runs; repeat noise is about ±0.3–0.5 ms.

Cut by cut at the lowest camera over the rugged site (with the focus patch
up; release; full shader 17.92):

| part cut (`Ablate` / view) | opaque | its cost |
|---|---|---|
| everything (flat colour) | 0.93 | – |
| per-pixel coast (`-vertex` views) | 11.35 | **6.6** |
| ground patterns, both reads (`NoGround`) | 14.26 | **3.7** |
| steep-face second read (`NoWall`) | 14.81 | **3.1** |
| aerial haze (`NoHaze`) | 16.38 | 1.5 |
| colour noises + vegetation patches (`NoLooks`) | 16.79 | 1.1 |
| bump, sphere-direction read (`NoBump`) | 17.00 | 0.9 |

The cuts overlap (the wall read includes a second bump, ground and looks
call), so they don't add up exactly, but together they account for nearly
all of the 17 ms above flat. At 38 km the shape is the same (no-ground 13.4,
no-wall 14.0, vertex coast 10.5–11.0, against ~17.2 with the patch up).

The per-pixel coast, split further (fast, land-38km with patch, 17.20):

| variant | opaque | note |
|---|---|---|
| vertex coast | 11.03 | the coast branch skipped |
| pixel coast, coast noise forced to 0 | 13.30 | so the cell lookup + coast surface cost ~2.3 ms |
| full pixel coast | 17.20 | so the coast noise costs ~3.9 ms |

Why the coast costs so much everywhere, not only at the shore:

- **The coast band covers everything.** The pixel coast runs where
  `|hc0 − 0.5| < COAST_NOISE_AMP_MAX · COAST_MAX + 0.06` = 0.6 · 1.125 +
  0.06 = 0.735, and the height code is 0 … 1, so the test is always true:
  every tile pixel, land or sea, runs it.
- **The coast noise is hashed value noise to the pixel.** `coast_fbm`
  takes a domain warp of three `fbm_v` sums (about 12 `vnoise`) and then
  ~13 octaves down to the pixel at 38 km: ~25 `vnoise`, each 8 `pcg3`
  hashes, per pixel.
- **The cell lookup** (`pixel_cells`) reads 4 texels × 3 leaves × up to 4
  keyframe slots × 2 storage words.

Other views (release `ft-base`): globe 3.69 (vertex coast 2.11: the pixel
coast is 1.6 ms there), orbit-150km 11.42, land-38km 12.80 (before the
patch), sea-lowest 17.58, land-38km-pan 21.02, limb 7.95, coast-38km 16.94
(vertex 10.54).

**Not measured yet:**

- **The focus patch's share.** The same view costs ~4–5 ms more once the
  patch is up (land-lowest 13.1 before it arrives, 17.9 after; land-38km
  12.8 / ~17.2), with only ~40 % more triangles. Likely more pixels steep
  enough for the wall read (the patch's carved relief) and the patch's
  ground blending; a patch-off view would tell.
- The pan view's extra ~3 ms over the still view (21.0 against ~17–18):
  likely tile churn and the patch rebuilding; not split.
- How `ground_detail`'s 3.7 ms splits between its parts (provinces, worley
  cracks and pits, dune crests, per-mineral reads).
- The CPU side: frame means sit 2–2.5 ms over the opaque pass in every
  view; not looked at.

## Candidate wins, in order of expected gain

Each was priced with a bench-only switch where marked "measured"
(`Ablate::Exp*`, see "What is built"); the others are estimates.

### 1. Coast noise: stop early, bake the warp — ~4 ms on land, ~6.5 ms at sea (measured)

- **Early stop:** in the pixel coast, add octaves only while the rest of
  them (at most `amp` × their amplitude sum) could still bring the coast
  height into the window where it changes the picture (−300 m … +600 m:
  the shallows' colours and the coast's easing), and skip the noise
  entirely where even all of it can't. Exact for land and sea; elsewhere
  it drops octaves worth less than the remaining bound (sea-depth tint,
  coastal-plain height: a few metres to tens).
- **Baked warp:** the warp's three `fbm_v` sums run at a fixed footprint
  (`COAST_WARP_FOOTPRINT`, 0.004) at every close view, so they are a fixed
  smooth field: bake them into a tileable texture (as `noise_tex` /
  `noise4_tex` were) and read it once.
- Measured (fast, opaque; "all2" = early stop + warp stand-in + the
  local band of item 2): land-38km 17.20 → 13.38; land-lowest 18.82 →
  14.30; coast-38km 17.22 → 12.70; globe 3.70 → 2.58. Early stop alone:
  −1.4 (38 km), −1.0 (lowest), −1.5 (coast). With the old (unbaked) warp,
  early stop + band + the rest: sea-lowest 17.10 → 10.54.
- **Look:** early stop: none visible expected. Baked warp: the shoreline
  moves slightly unless the vertex shader (`coast_fbm_s` in
  `globe_vertex.wesl`) and the Rust twins (`sim::detail::coast_fbm`,
  `shore.rs`, the patch seed) read the same baked field; they must, to
  keep the paint on the geometry (one source: bake in `sim::detail`, as
  `tnoise`'s twin does). The stand-in priced here was one read of the
  four-noise texture, not the real bake.
- **Effort:** early stop half a day; baked warp a day (bake + twin +
  parity test).
- **Check:** `detail_parity` test extended to the warp; `PLANETSIM_DEMO=
  coastab` at `PLANETSIM_DEMO_SITE=tropics-coast`, before/after shots at
  500, 130, 60 km; the bench coast views; zoom sweep for pops.

### 2. A local coast band — ~1 ms (measured with a proxy), exact

Use the cells' own coast-noise amplitude instead of its maximum in the
band test: `band = amp · COAST_MAX + 0.06`. The vertex shader has `amp`
and the cells' code (`acc.amp`, `acc.code`); pass them in the spare
components of `coast_fd` and test the interpolated code, not `hc0` (which
carries the displacement). Priced with the fragment's slope-based
amplitude as a proxy: land-38km −0.8, coast-38km −1.1, land-lowest −0.15
(steep mountains have large amplitudes, so the band still covers them; the
early stop of item 1 does the rest there). No look change. Effort: an hour
or two. Check: as item 1, plus a seam check where the band ends
(`coastab` at 130 km).

### 3. Steep faces: one read of the colour patterns — ~2–3 ms (bound measured)

The wall read doubles the bump, `ground_detail` and `fbm_looks` on every
pixel steeper than ~30° (and the patch makes many more of them). Options:

- (a) Read the colour patterns at one point only: `up` below the blend,
  `q` above it, with a narrow blend (e.g. 0.62 … 0.72 instead of 0.5 …
  0.85), so only a thin slope band pays twice. Not measured; between the
  two figures below.
- (b) Wall read for the bump only, colours from `up`: measured land-38km
  17.20 → 14.78, land-lowest 18.82 → 15.64. **Look change:** the vertical
  colour streaks on cliffs the owner reported come back. A knob at most;
  not the default.
- Tried and dropped: skipping the `up` read on full walls (`wall ≥
  0.999`): no gain (+0.3 … +0.8 ms, within noise or worse), as the blend
  band holds most steep pixels.
- **Effort:** (a) half a day plus looking at cliffs. **Check:** `PLANETSIM
  _DEMO=relief` (the wall at 25 km, orbiting) against the step-10 shots
  `img/step10-wall-25km-orbiting.jpg`.

### 4. The cell lookup per pixel — ~1.5–2 ms (estimate; 2.3 ms is the bound)

`pixel_cells` blends 4 texels × 3 leaves × up to 4 keyframe slots per
pixel (up to 96 storage reads). Blend the keyframes once per frame per
cell (a small compute pass or CPU loop over ~100 k cells: code and
amplitude, 8 bytes each) and read that: 12 reads, 3 with a same-texel
path. The same-texel shortcut alone (as the vertex shader has it) was
priced: no gain (+0.0 … +1.0 ms), so the slot loop, not the texels, is the
cost. **H1 replaces the lookup texture** (tiles address leaves by key), so
build this as part of H1, not before.

### 5. Ground patterns baked — ~1–2 ms (estimate)

`ground_detail` costs 3.7 ms for both reads (about half with item 3).
Inside it, the cellular noises (`worley8`, 8 hashes each, for clay
cracks, karst pits and salt rims) and the dune crests (`crests`, 16 trains)
are ALU-heavy procedural noise; bake them into tileable textures (the
owner's preference) and read per mineral. Split its cost first (more
`Ablate` cuts). Look: small drift in pattern shape; knob-free.

### 6. Vegetation patches into the colour-noise loop — ~0.3 ms (estimate)

`fbm_looks` has a spare channel (z, unused); the vegetation patches' two
`tnoise` reads at 60 and 500 could come from it. Slight change of the
patch pattern. Effort: an hour.

### 7. Haze steps — 0.3–0.45 ms (measured before, docs/frame-4k.md)

6 → 4 or 3 steps costs 7–17 % colour error at a low sun's far horizon.
Not recommended; listed for completeness.

### Expected total

Items 1–3 together: roughly 6–8 ms off the close land views (land-lowest
~18 → ~11–12 opaque, frame ~13–14 ms), ~6 ms at sea, ~1 ms on the globe:
back under 16.7 ms at 4K with room. Items 4–6 add perhaps 2–3 ms more.

## How this fits H1 (layer 1 step 2b)

H1 rewrites how the globe draws (tiles address leaves by key, the display
grid and the lookup texture go). Items 1, 2, 3, 5 and 6 are shader-only and
carry over unchanged. For H1 itself:

- Give the fragment shader a cheap way to get the cells' blended code and
  coast amplitude at a pixel: blend the keyframes once per frame per leaf,
  not per pixel per slot (item 4).
- Keep the per-pixel coast gated by the local amplitude (item 2), not a
  global maximum: with refined coasts the amplitude falls where leaves are
  small, so the gate gets tighter, not looser.
- The patch's extra ~4–5 ms should be measured before H1 decides how fine
  relief arrives (L1-2f turns the patch off by default).
- Frame time within today's budget is one of H1's checks: run the bench's
  land, sea and coast views and the `-vertex` twins before and after.

## What is built (branch `frame-time`)

Bench-only; the normal shader is unchanged (the switches are constants
that fold away).

- `Ablate::NoWall`, `NoGround`, `NoLooks`, `NoHaze` and named-only views
  (`EXTRA_VIEWS` in `app/src/dev/bench/views.rs`: `globe-vertex`,
  `land-38km-vertex`, `land-lowest-vertex`, the cuts at 38 km and the
  lowest camera, `land-38km-ref`, `land-lowest-ref`). Run with
  `bench-frame.ps1 -Views …`. Working, measured above.
- Pricing prototypes, also `Ablate` switches (`ExpTight`, `ExpSame`,
  `ExpEarly`, `ExpWallSkip`, `ExpAll`, `ExpNoCoastNoise`, `ExpAll2`,
  `ExpWallBump`) with views `*-x-*`: the early stop (`coast_fbm_early` in
  `globe.wgsl`, a working first version of item 1's first half), the
  proxy band (item 2), the same-texel path (item 4, no gain), the wall
  skip (dropped), the warp stand-in (not the real bake) and the bump-only
  wall (item 3b). They build and pass the app's shader validation; they
  are not meant to ship as they are. To finish item 1: move
  `coast_fbm_early` into the normal path, bake the warp with its twin,
  then the checks above; item 2 needs the vertex shader to pass `amp` and
  the code.

## Seen while measuring: a hole at the lowest camera (stock 0.2)

Going straight from the globe view to the lowest camera over the rugged
site, before the focus patch arrives (788 k triangles), part of the
ground is missing: the mountains end in a straight vertical wall, and a
flat sea-coloured surface with ruled straight edges fills where the far
ridge should be (bench shot `ft-stock-land-lowest.png`, view
`land-lowest` run right after `globe`). It happens on an unmodified `0.2`
fast build, so it is not from this work. The straight edges look like
tile boundaries: probably tiles missing from the selection near the
camera, with a sea-level surface showing through. Once the patch is up
(the ordinary bench order) the view is whole. Not investigated further.
