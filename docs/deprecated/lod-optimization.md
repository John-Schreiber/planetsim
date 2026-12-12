# Level of detail as an optimization (DESIGN 31)

> **Now (2026-12-06):** Phases 0, 1, 2, and 6 (`G2` LoD Core) are all in
> master (`2095e49`, `c7480ac`, `lod-phase1`, `lod-phase2`, `lod-phase6`);
> `G3` post-LoD shader trim is next, and Phases 3–5 (landforms) wait for `S6`.
> See the [roadmap](../roadmap.md) for order and open decisions.

Written by the `lod-writeup` session, 2026-12-05, from master 103bc97. It
reads the LoD plan ([fractal-lod-and-landforms.md](fractal-lod-and-landforms.md),
with the owner's 2026-12-05 decisions: L1 yes, the bigger 102 km patch in
phase 6, L2 wait) as a frame-time plan, and adds one measurement: the cost
of the globe mesh's density.

## In short

- **The far globe is mostly triangle overhead.** At the globe view, the
  globe's 2.95 M triangles cost about 6 of the opaque pass's 7.4 ms. A
  quarter as many triangles took the pass to 3.1 ms and the frame from 9.8
  to 5.2 ms (measured below). That is CDLOD's first win, and it needs no new
  look.
- **Close views cost per pixel, and pay twice where surfaces overlap.** At
  38 km the near field is about 6.6 ms of the 9.5 ms opaque pass; the patch
  overlay adds 1.7 ms opaque and 0.6 ms in its transparent rim, over ground
  the near field already shaded. CDLOD cuts this by drawing each pixel once
  (one surface instead of three) and by moving the coarse noise octaves from
  pixels to vertices.
- **The same changes fix the close-up glitches.** The dark pit (32), the
  near-field far edge (32), and the rough coasts (28) come from three
  surfaces (globe, near field, patch) built from different heights at
  different times. One height function drawn on one set of tiles removes
  the cause.
- **Proposed order:** bench additions, then phases 0, 1, 2 and **6 before
  3–5**, so the frame-time and glitch wins come first and the bigger patch
  is built on the same twin. Landforms (3–5) then add cost under a budget.

## 1. Where 4K frame time goes today

### The numbers

Release build, 3840×2160, vsync off, RTX 3070 (Vulkan), bench world
L6 S1 400 Myr. Run `fauna-before` in the `ui-shell` worktree's
`out/bench.jsonl`, 2026-12-05 (the main checkout has no `out/bench.jsonl`;
the `frame` worktree that wrote the older one is gone). The `standins2`
release runs of the same day agree within ~0.2 ms. GPU times are the wgpu
timestamp queries per pass; "opaque" is `main_opaque_pass_3d`.

| View | Frame mean | p99 | Opaque | Transparent | Bloom + post | Triangles |
|---|---|---|---|---|---|---|
| globe (2.9 radii up) | 9.68 | 11.01 | 7.49 | 0.12 | ~0.9 | 2.95 M |
| day-globe | 10.62 | 11.87 | 8.33 | 0.10 | ~0.9 | 2.95 M |
| orbit-150km | 8.13 | 9.21 | 5.31 | 0.70 | ~0.9 | 3.08 M |
| land-38km | 13.06 | 14.52 | 9.53 | 1.13 | ~0.9 | 3.61 M |
| land-38km-no-overlay | 10.53 | 11.82 | 7.81 | 0.49 | | 3.09 M |
| land-38km-no-near | 5.98 | 7.32 | 2.88 | 1.20 | | 3.48 M |
| land-lowest (25 km) | 15.08 | 16.68 | 11.10 | 1.44 | ~0.9 | 3.61 M |
| land-lowest-no-overlay | 11.22 | 13.19 | 8.45 | 0.46 | | 3.09 M |
| sea-38km | 12.44 | 14.27 | 8.76 | 1.41 | | 3.61 M |
| sea-lowest | 13.72 | 15.87 | 9.85 | 1.58 | | 3.61 M |
| dusk-land-lowest | 16.52 | 18.44 | 12.15 | 1.62 | | 3.61 M |
| afterglow-land-lowest | 16.65 | 17.86 | 12.43 | 1.63 | | 3.61 M |
| forest-lowest (standins2) | 17.77 | 19.78 | 13.55 | 1.92 | | 3.61 M |

The frame is GPU-bound: frame time ≈ the GPU passes + 1.5–3 ms of CPU and
present. Three of the lowest views miss 60 Hz at p99 (16.7 ms), and forest
and dusk miss it on the mean.

Triangles per part (from the bench's render-world counts): globe 2.95 M at
every view (it is never culled as a mesh), near field 133 k (5 rings of
128²), patch overlay 524 k.

### The globe view: triangles, not pixels (measured)

The globe at the home view covers about a quarter of a 4K screen (a disc
about 1570 px across: 2.9 radii up, 0.70 rad field of view), about 1.9 M
pixels. Its 1.5 M vertices are 20 km apart (`RENDER_VERTEX_BUDGET` in
`globe.rs`, `refine.rs` split factor 6 at level 6), so a triangle is
about 5 px at the disc's centre and under a pixel near the limb. The opaque
pass spends 3.9 ns per covered pixel there, against about 1.1 ns at 38 km,
where the whole screen is ground.

To test that, this session rebuilt the app with a smaller budget (a
temporary edit, not committed) and ran the bench (fast profile; GPU pass
times don't depend on the profile, and the m = 6 run matches the release
numbers above within 0.1 ms):

| Globe mesh (split m) | Triangles | globe: opaque / frame | day-globe: opaque / frame | orbit-150km: opaque | land-38km-no-near: opaque |
|---|---|---|---|---|---|
| m = 6 (today) | 2.95 M | 7.43 / 9.79 | 8.23 / 10.62 | 5.00 | 2.83 |
| m = 3 | 0.74 M | 3.06 / 5.15 | 3.37 / 5.47 | 4.62 | 2.17 |
| m = 2 | 0.33 M | 2.12 / 4.18 | 2.24 / 4.25 | 3.88 | 1.81 |

So at the globe view the opaque pass costs about **2 ms per million
triangles**, plus about 1.4 ms for the pixels themselves. The globe's
vertex work (each vertex reads up to 3 cells × 4 keyframe slots × 14 words
in `globe_vertex.wesl`, and emits over a dozen varyings) and its sub-pixel triangles
(each 2×2 pixel quad is shaded whole, so small triangles shade up to four
times the pixels they cover) are about 80 % of the far view's cost. Even
at 38 km, where the near field hides most of the globe, the globe's
triangles cost about 1 ms (2.83 → 1.81 ms).

The cheaper meshes look worse, though, and that's the point of doing it
with tiles rather than by turning the budget down. At m = 2 the colour
blend between cells shows triangular steps along coasts (bench shots
`out/bench/shots/lod-m2-day-globe.png` against `lod-m6-…` in the
`lod-writeup` worktree, not committed): today the domain warp that roughens cell edges (`refine.rs`
`warp_sources`) is stored per vertex, so detail in the blend needs dense
vertices. The LoD plan's cube-map lookup (three cells and weights per
texel, warp included) keeps that detail at any tile density.

### Close views: pixels, and pixels shaded twice

At land-38km (opaque 9.53 ms):
- **Near field:** 9.53 − 2.88 (no-near) ≈ **6.6 ms**. It covers most of the
  screen, with the full globe ground shader (`globe.wgsl`) per pixel.
- **Patch overlay:** 9.53 − 7.81 ≈ **1.7 ms** opaque, plus 0.64 ms in the
  transparent pass (its fading rim: 1.13 − 0.49). The near field still
  draws under the outer part of the patch (it stops at 0.45 of the patch's
  half width, `NEAR_UNDER_PATCH`; the overlay covers it all), so most of
  the patch's pixels are shaded twice, and the rim three times with the
  blend.
- **Globe around them:** ~1.2 ms, of which ~1 ms is the triangle overhead
  above. The globe leaves the near field's and patch's squares by `discard`
  in the fragment shader, so it still rasterises and starts shading there;
  a shader that can discard also loses early depth testing on most GPUs.

At the lowest camera the overlay costs 2.6 ms opaque and 1.0 ms
transparent (11.10 → 8.45, 1.44 → 0.46).

### Why a frame gets dearer as you zoom in

From 150 km (8.1 ms) to 38 km (13.1) to the lowest camera (15.1, and 16.5
at dusk):

1. **More pixels are ground.** The globe view shades ~1.9 M ground pixels;
   from 150 km down it is all 8.3 M.
2. **More octaves per pixel.** Every noise loop in `globe.wgsl` (`fbm_d`,
   `fbm3`, `fbm_recipe`, `coast_fbm`, the `band()` fades in
   `ground_detail`) runs from its base wavelength down to the pixel's
   footprint (`limit = 0.25 / footprint`). Each halving of altitude adds
   about one octave to each loop, and `close_up()` turns on extra terms
   below ~1.4e-5 radii per pixel. At 38 km the bump loop runs about 12
   octaves per pixel.
3. **Overlapping surfaces.** Near field under the patch, the patch's
   transparent rim over both, the globe under the near field's square
   (discarded, but rasterised). None of this exists at the globe view.
4. **Grazing views.** The lowest views tilt to the horizon: the sky,
   haze (6 samples, ~0.14 ms each at 4K) and the far ground at large
   footprints are all in frame, and dusk adds the sun column.

Vertex work goes the other way: it is fixed (the whole 2.95 M globe every
frame, plus 0.66 M for the near field and overlay), so it dominates far out
and is diluted close in. The aim of DESIGN 31 is to flip both: few
triangles far out, more close in, and each pixel shaded once with only the
octaves its triangle can't carry.

## 2. What each phase of the LoD plan changes

The phases are those of [fractal LOD](fractal-lod-and-landforms.md#phases).
CDLOD here means: one 33×33 grid instanced per tile on a cube sphere,
selected each frame by a screen-space error (triangle edge in pixels), with
the outer 30 % of each level's range morphing to the parent's grid.

### Vertices and fragments, far and near

| | Today | With tiles |
|---|---|---|
| Globe view | 2.95 M triangles, 1–5 px each; ~6 ms of triangle overhead | ~60–120 k triangles at an 8 px target edge over 1.9 M px; ~1.5–2 ms opaque |
| 150 km | 2.95 M globe + 127 k near field | ~150–250 k, all near the camera |
| 38 km and lowest | 3.6 M; ground shaded up to 3× under the patch | 250–400 tiles × 2 k triangles (the plan's budget), each pixel shaded once |
| Octaves per pixel | all, from the base wavelength down to the footprint | only those finer than ~2 × the vertex spacing; coarser ones are vertex displacement (phase 2) |

The triangle target should be in pixels and scale with the screen height,
so 1440p and 4K get the same look (owner's screens: detect, don't
hardcode).

### Phase by phase

- **Phase 0 (shared noise, twin skeleton):** no frame change. It gives the
  parity harness and the baseline zoom sweep that every later phase is
  measured against.

  > **Built** (branch `lod-phase0`, 2026-12-05; worklog
  > `worklogs/2026-12-05-lod-phase0.md`): `sim::detail` is the Rust twin
  > of noise.wgsl and the globe shader's sums (`vnoise`, `gnoise`, the
  > baked texture's `tnoise`, `fbm_d`/`fbm`, `fbm_recipe`, `fbm_v`,
  > `coast_fbm`), f32, with a pinned determinism hash. Its constants and
  > octave tables are the only copy, inserted into the shaders
  > (`detail::wgsl_consts`); noisetex and shore use the twin instead of
  > their own copies. The parity harness is an app test,
  > `detail_parity` (`app/src/parity.rs`; needs a GPU, skips without
  > one), running the shader's own functions in a compute pass. On an
  > RTX 3070 the ALU noises agree to ~1e-6 and anything read from the
  > baked texture to ~3e-3 of its ±1 range (the GPU's sub-texel filter
  > precision), so the plan's 0.5 m bar holds through the texture only up
  > to ~110 m of amplitude. **For phase 2:** displaced octaves should use
  > the ALU `gnoise` (twin-exact to 1e-6) in the vertex shader and keep
  > the texture for normal-only octaves, and positions should be taken
  > relative to the tile so the finest octaves don't run out of f32. No
  > visible change (fast-build screenshots and frame times match master
  > within run-to-run noise); release baseline sweep in the worklog.
- **Phase 1 (tiles, today's look):** the globe mesh becomes tiles; the flat
  map keeps `refine.rs`. Saves most of the globe view's triangle overhead
  (5–6 ms opaque, ~4.5 ms of frame at 4K, measured above as an upper bound:
  tiles add a lookup texture read per vertex) and ~1 ms at the close views.
  The near field's and patch's squares become tiles not drawn, instead of
  a `discard`, so the globe material can drop `discard` and keep early
  depth. The fragment shader is unchanged.

  > **Built** (branch `lod-phase1`, 2026-12-06; worklog
  > `worklogs/2026-12-06-lod-phase1.md`): 6-face tangent cube-sphere CDLOD
  > quadtree (`app/src/render/tiles.rs`) instancing a shared 33×33 (2048-tri)
  > grid via pooled `MeshTag` entities + `TileGpu` storage buffer, viewport-scaled
  > 8 px @ 4K target (`LD3`), smooth limb refinement for `DESIGN 24`, continuous
  > outer-30% vertex morphing across all 12 cube seams, baked 6-layer `Rgba32Uint`
  > cell-index + barycentric-weight lookup texture (`CellLookup`) preserving
  > `refine::warp_dir` coast detail, flat map/blend kept on `refine.rs` (`LD4`),
  > and `PLANETSIM_LEGACY_GLOBE=1` escape hatch. Cuts globe-view triangles 9.0×
  > (2.95 M → 327 k, ~68 µs CPU selection).
- **Phase 2 (fractal LOD, generic):** the octaves coarser than the vertex
  spacing move from `globe.wgsl`'s bump loop into vertex displacement, and
  the near field's own detail (`nearfield::detail`, CPU, gradient noise)
  moves to the twin and the tile shader. This retires the near field: its
  CPU rebuilds (10–20 ms on half the cores, in a background pool, the
  source of earlier hitches), its 0.6 s time morph, and its seams with the
  globe. Fragment saving: at an 8 px tile edge the bump loop keeps about 4
  of its ~12 octaves at 38 km. The bump's current share of the pass is not
  measured since the noise bake (it was 6.4 of 27.6 ms before it), so the
  saving is an estimate, 1–3 ms at the close views, to be measured with an
  ablation view (below). The colour loops (`ground_detail`, `fbm3`) stay
  per pixel; their coarse octaves could move to vertices too, as a later
  step, if the bench shows they dominate.

  > **Built** (branch `lod-phase2`, 2026-12-06; worklog
  > `worklogs/2026-12-06-lod-phase2.md`): `sim::detail::disp_recipe` (ALU
  > `gnoise`, zero-mean ridged crests, analytic gradient) + `fbm_recipe_split`
  > in Rust and WGSL (`detail_parity` on RTX 3070 `< 4.2e-5` / `< 0.06 m`),
  > `cell_roughness` packed in `cell_data` word 13, tile vertex displacement
  > and unified `shore.rs` coastal shaping with seam-continuous `v_spacing`
  > frequency handoff to `globe.wgsl`, camera ground clamp & picking routed
  > through the Rust twin, and `app/src/render/nearfield.rs` (`NearField`,
  > `NearMaterial`, CPU worker pool, 0.6 s morph, `near`/`near_box` cutouts)
  > retired.
- **Phases 3–5 (landform record, landforms, rock on screen):** these add
  cost. Gates and shapes run per vertex (top two gates only), materials per
  pixel. The plan's budget is ≤ 2.5 ms of GPU for tile vertices plus detail
  at the closest zoom. Each landform is checked against it on the bench.
- **Phase 6 (patch hand-over, bigger patch):** the patch becomes a height
  texture the tiles sample inside the focus square. The overlay mesh (524 k
  triangles; about 2 M at 102 km) and its transparent rim go, and the patch's
  pixels are shaded once. Saving between ~1 ms (rim + double shading) and
  2.5–3.9 ms (the frame difference with the overlay hidden, an upper bound
  because hiding it also left part of the square unshaded). The bigger
  patch then costs texture memory, not triangles or pixels.

  > **Built** (branch `lod-phase6`, 2026-12-06; worklog
  > `worklogs/2026-12-06-lod-phase6.md`): deterministic `Patch::refine` +
  > `upsample_bilinear` (`256² × 400 m` coarse spin-up → `512² × 200 m` =
  > `102.4 km` fine refinement, configurable via `PLANETSIM_PATCH_KM`),
  > `patch_relief`/`patch_ground` textures sampled directly on `TileMaterial`
  > in `globe_vertex.wesl` with eased cross-fades and `PATCH_RIM_INNER = 0.85`
  > rim blend, camera/picking reading live `patchview::delta_m_at`, and
  > `OverlayMaterial`, `PATCH_OVERLAY`, transparent rim pass, and `focus`
  > `discard` hole cutout retired (early-Z restored).

### The morphs

Today two time-based morphs hide jumps: the near field blends from the
previous mesh over 0.6 s (`MORPH_S`) after each rebuild (zoom octave steps
of 55–114 m, the patch arriving at 768 m rms), and the overlay blends over
0.4 s. Under CDLOD, zoom changes are distance morphs in the vertex shader:
continuous, with no rebuild and no CPU work. The only time morphs left are
for data: the keyframe blend (already minimum-jerk) and the patch's spin-up
publishes (phase 6's cross-fade). That fits the owner's preference for lag
over beats, and the zoom sweep below is how it is checked.

### The horizon (DESIGN 24)

The dashes are fixed (a55e82d: `LIMB_SLACK`, the sky fills 1.3 km inside
the unit sphere). Tiles keep that fix valid: a tile edge's chord sag is
L²/8R, under 1.3 km for any edge shorter than ~250 km, which every tile
near the camera is. Distance-based selection makes far-horizon tiles
coarse, though, so the selection should add one or two levels where a
tile is on the silhouette (its normal nearly across the view), so the
limb is smooth to the pixel; then `LIMB_SLACK` can shrink to the tiles'
worst sag plus the relief at the limb. The **dark wedge** left in
`dusk-land-lowest` has suspects that tiles remove (the globe's skirts at
the focus square, back faces of the separate meshes) and one they help
(grazing depth precision: tile positions relative to the camera). If it
is still there after phase 1, it is in the sky or lighting, not geometry.

### The close-up glitches (DESIGN 32)

- **Dark pit at the lowest camera:** the near field sunk under the patch
  showing where the overlay doesn't cover it. Phase 2 retires the near
  field and phase 6 draws the patch inside the tiles, so there is nothing
  under the patch to show.
- **Thin black line on the horizon:** if it is the near field's far edge,
  phase 2 removes it (tiles are continuous to the horizon); if it is the
  sky shell, it stays with 24.
- **Morph pops:** measured by the zoom sweep below, before phase 1 (as the
  baseline) and after each phase.
- **Quiet-machine release numbers:** still needed as the baseline; the
  numbers above are release, but on a machine with other sessions.

### Rough coasts (DESIGN 28, first bullet)

Three surfaces, three water levels:
- the **globe** blends the live keyframes and draws the coast in the
  fragment shader from the height code plus `coast_fbm`;
- the **near field** adds CPU detail to the same live blend, but only on
  land (`smoothstep(0, 40, land)`), and rebuilds only when roughness
  changes by 5 m (`ROUGH_CHANGE_M`);
- the **patch** is cut from the elevations and sea level on screen at the
  cut (`Focus`), erodes to its own base level, and is drawn as a delta over
  the *live* blend, again only where the blend is land.

When isostasy or sea level move, the live blend moves but the patch's
coast and the near field's detail don't, and whole cells change between
land and sea in steps: the blocks and square holes in the screenshot. The
LoD plan fixes the first two by construction (phase 2: one height
function, and the land/sea test on the final displaced height, so the
geometric coast and the shaded coast are one line). For the patch it needs
one rule the plan doesn't state yet, added here for phase 6: **the patch
is stored as a change from its seed** (patch height − the twin's height at
the cut), drawn on top of the twin's height *now*, with land and sea
decided on that sum against the live sea level. Then a sea-level change
moves the patch's shore with everything else, and the patch carries only
what it carved.

Item 28 says this goes first, before the waterline look; it shouldn't wait
for phase 6. A small fix on today's code (the same delta rule in
`patchview.rs`, and the near field's detail fading on the final height,
not the cell blend) is question O5.

## 3. Expected savings and how each is measured

| Step | Views that should move | Expected (4K, GPU opaque unless noted) | Confidence |
|---|---|---|---|
| Phase 1, globe tiles | globe, day-globe | −5 to −6 ms opaque; frame ~9.7 → ~5 ms | measured as an upper bound (m = 3 and m = 2 runs) |
| | orbit-150km, land views | −0.4 to −1.1 ms | measured (same runs) |
| Phase 2, near field into tiles | land-38km, land-lowest, sea views | −1 to −3 ms (bump octaves to vertices); CPU: no near-field rebuilds; p99 down | estimate; ablation needed |
| Phases 3–5, landforms | all ground views | +≤ 2.5 ms at the closest zoom (budget) | budget, checked per landform |
| Phase 6, patch in tiles | land-38km, land-lowest, dusk/forest-lowest | −1 to −3.9 ms (opaque + transparent) | bracketed by the no-overlay views |

With phases 1, 2 and 6, the dearest views (forest-lowest 17.8 ms, dusk
16.5) should land at 11–14 ms, inside 60 Hz at p99 with room for the
landforms' 2.5 ms.

### Bench additions (before phase 1)

> **Built** (branch `bench-lod`, 2026-12-05): all six below, with a
> release baseline. See [Frame bench](../bench-frame.md#lod-additions-2026-12-05)
> for the schema, the table and what the ablations show. In short: the
> globe view's cost is pixel shading multiplied by small triangles (flat:
> 0.55 of 7.62 ms opaque), and the bump noise is 0.9 ms at 38 km and
> 1.8 ms at the lowest camera, so phase 2's bump saving is ~0.7–1.3 ms,
> the low end of the estimate. The sweep finds two pops, both the near
> field (its first appearance at ~382 km, and a ring step at ~219 km).

All in `app/src/bench.rs`, measured under the bench's own queue hold, one
hold per run, release build for reported numbers:

1. **`zoom-sweep`:** descend over the rugged site from 0.02 radii to the
   lowest camera and back at a fixed rate in log altitude (e.g. 20 s each
   way), then the same from the globe view to 0.02. Per frame, write to
   `out/bench-sweep.jsonl`: altitude, frame ms, GPU passes, triangles by
   part, and the image change (mean absolute luminance difference of a
   1/8-scale readback, and its maximum over 32×32 blocks). A pop is a
   block spike above the smooth trend that motion explains. This is also
   DESIGN 32's morph check and the plan's motion test.
2. **`-flat` ablation views** (globe, land-38km, land-lowest): the same
   views with the ground fragment shader cut to a flat colour, so vertex
   and raster cost is separated from shading at each phase.
3. **`-no-bump` ablation** (land-38km, land-lowest): `fbm_recipe` off,
   to price what phase 2 can move to vertices.
4. **`land-100km`** (0.016 radii, above the patch altitude): near field and
   globe without a patch, so phases 1–2 are measured without phase 6's
   overlay in the way.
5. **`limb`** (0.3 radii, limb in frame) and the existing
   `dusk-land-lowest`: the silhouette refinement and the wedge, with
   screenshots.
6. **Tiles as a part** in the triangle counts, and the tile count and
   selection time (CPU ms) per view.

Each phase reports: the table above before and after (interleaved runs,
same build profile), the sweep's p99 and largest block spike, and the
screenshots side by side.

## 4. Proposed order

1. **Bench additions** (above), and a release baseline on a quiet machine
   (DESIGN 32). Small; needed by everything after.
2. **Phase 0:** `detail::vnoise` matching `noise.wgsl`, the parity harness,
   the baseline sweep.
3. **Phase 1:** globe tiles with today's look, the cube-map cell lookup
   (with the warp), the holes as tiles not drawn. First frame-time win
   (the far views). The map keeps `refine.rs`; during the globe↔map blend
   the old mesh draws (O4).
4. **Phase 2:** first port the near field's detail to the twin and the tile
   shader and retire `nearfield.rs` (same look, one surface); then move the
   coarse bump octaves to displacement, with the zero-mean, rest-frame and
   river rules. Second win (the close views), the pit and the far-edge line
   gone, the camera and picking on the twin.
5. **Phase 6, moved up:** the patch seeded from the twin, drawn inside the
   tiles as a height texture with the cross-fade and edge blend, stored as
   a change from its seed (the rough-coast rule above), at the bigger 102 km
   size with the coarse-to-fine spin-up. Third win (the lowest views), and
   it retires the overlay mesh and `patch.wesl`. It needs only the twin of
   phase 2, not the landforms: when phases 3–5 land later, the seed picks
   them up through the same function. This is planetsim-24's code
   (`patchview.rs`, `patchtex.rs`): coordinate first.
6. **Phases 3, 4, 5** in the plan's order, each under the 2.5 ms budget.
   Cavity shading stays in phase 5 (L2, wait).

Why this order fits phase 6 and the bigger patch: the patch's seed, edge
blend and height texture all sit on the tiles and the twin from phases 1–2,
which is the dependency the owner's decision already set. Moving 6 ahead
of 3–5 changes nothing in its design; it only stops the overlay's cost and
glitches waiting on the landform work.

## 5. Risks

- **The globe↔map transition.** Today one mesh blends between sphere and
  map (`relief.y`). Tiles cover the sphere only. Keeping the refined mesh
  for the map and during the blend means two paths to keep alike (O4).
- **Losing the ragged cell edges.** The cube-map lookup's texel size limits
  the warp's detail; at too coarse a lookup the m = 2 steps above come
  back. Size the lookup so a texel is under a pixel at the globe view
  (about 1024² per face at level 6), and check with the bench shots.
- **Bevy plumbing.** Hundreds of instances of one grid with per-tile data
  needs either Bevy's automatic batching with a storage buffer of tiles, or
  a custom draw. Getting this wrong costs CPU per frame; the bench's
  selection-time column watches it.
- **Selection hitches.** Tile selection runs every frame on the main
  thread. It must stay under ~0.2 ms with hysteresis, or it brings back the
  pulses the owner notices.
- **Precision close up.** Positions relative to the tile centre and split
  noise domains, as the plan says; check at the lowest camera with the
  sweep.
- **Twin drift.** The parity test is the only guard and it needs a GPU,
  so it can't run in `cargo ftest`. Run it in `scripts/crossplatform.ps1`.
- **Fragment cost moves, not vanishes.** Octaves moved to vertices add
  vertex work (about 20 octaves × ~0.4 M vertices). Cheap at that count,
  but measure with the `-flat` views.
- **Shared code.** *(Resolved on `arch-cleanup`, `G0`)*: `struct Globe`
  (`GlobeUniform`), `struct VertexOutput`, shared `@group(3)` bindings,
  `CELL_WORDS`, `AIR_SUN`, wave/rim constants, and linear mineral colours
  are now emitted from one Rust source (`app/src/render/shader_defs.rs`)
  with a `naga` WESL validator (`globe_vertex.wesl`) and an `encase`
  byte-offset layout test in `shader_tests`.
- **Bench noise.** All numbers so far were taken with other sessions on the
  machine. Differences under ~0.3 ms need interleaved repeat runs.

## Open questions for the owner

Each has a default that work can proceed on.

- **O1. Phase 6 before phases 3–5?** *Default: yes* (order above). Reverse:
  run the phases in the plan's order; nothing in phase 6 changes.
- **O2. Retire the near field in phase 2**, by porting its detail to the
  twin's value noise? The detail would look a little different (value noise
  for gradient noise, same amplitude and octaves). *Default: yes*; keep the
  amplitudes and check with screenshots at the bench views.
- **O3. Tile density:** a knob for the target triangle edge in pixels,
  scaled by screen height. *Default: 8 px at 4K* (6 px at 1440p, the same
  angle). Smaller looks smoother at the limb and costs more.
- **O4. The flat map:** keep today's refined mesh for the map and for the
  globe↔map blend. *Default: yes.* Tiles on the map are possible later but
  the map needs no fine detail.
- **O5. Rough coasts now or with phase 6?** *Default: now*, a small fix on
  today's code (the patch as a change from its seed over the live height,
  land and sea on the final height), since DESIGN 28 puts it first; phase 6
  then keeps the same rule. It touches planetsim-24's `patchview.rs`.
- **O6. Frame target:** p99 under 16.7 ms at every bench view in a release
  build at 4K, with ≥ 2.5 ms kept for landforms. *Default: yes*; a phase
  that misses it doesn't merge without the owner's look.

Still open from the plan and unchanged here: the `rock` merge order (plan
question 2; it only gates phase 3) and L2 (cavity early: wait).
