# 2026-12-20 plants-step1 (docs/plants-3d-plan.md step 1: one tuft on screen)

## Done
- `roles.toml` `[plants]`: `on` (default true), `tuft_figure = "herb"`, `tuft_inputs`
  (height 0.3 m, openness, blade, twist), `grid_spacing_m = 1`, `range_m = 40`,
  `max_instances = 8000`. Loaded and checked in `sim-detail` `RolesTable::plants`
  (bare figure id resolved to its full id).
- `crates/sim-detail/src/figure_mesh.rs`: figure row → triangle mesh, plain Rust,
  part values (`ramp`, `scale/add`, `times`, `jitter`) evaluated from inputs.
  Step 1 builds `blade` parts without `when` only. Tests: deterministic, finite,
  ≤ 120 tris, real size. The herb tuft: 10 blades, 50 triangles, ~0.27 m tall.
- `app/src/render/plants.rs`: placeholder grid fixed to the ground (tangent frame at an
  anchor snapped to a 2 km planet lattice; hash jitter ±0.4 cell; tufts thin by
  rank < cover), tuft where the nearest cell's `life.x` > 0, at
  `surface_height_m_at_f64` (finest tile spacing, as the camera), random yaw,
  base 2 cm in the ground. Colour = cell terrain colour × the ground shader's
  herb/forest tint (copy of three `globe.wgsl` constants, test fails if they drift).
  StandardMaterial, roughness 1, reflectance 0, double-sided. Rebuilt when the eye
  moves 15 % of the range.
- Bench: `EYE_ALTITUDE`/`HOVER_ALTITUDE` are now metres (negative altitude = metres),
  divided by the shown planet's radius at run time (`views::radii`); same values on
  Earth. New views `forest-eye` and `*-no-plants` for land-eye, forest-eye,
  land-hover, land-38km (`Ablate::NoPlants` → `plants::BENCH_OFF`).

## Numbers (fast build, 1600x1000, world-L7-S1-400-f43, one run each)
| view | mean ms on | off | opaque on | off | ktris on | off |
|---|---|---|---|---|---|---|
| land-eye | 7.09 | 7.68 | 6.33 | 6.99 | 3833 | 3833 |
| forest-eye | 8.16 | 8.33 | 7.43 | 7.65 | 2215 | 1965 |
| land-hover | 4.87 | 5.05 | 4.12 | 4.30 | 2075 | 2075 |
| land-38km | 3.08 | 3.28 | 1.74 | 1.74 | 449 | 449 |

Plants cost is below run-to-run noise (~0.7 ms here; plants-on came out faster).
forest-eye: +250 k triangles ≈ 5000 tufts (50 tris each). The rugged site is snow:
no cover, no tufts. CPU: the grid costs nothing per frame except on rebuilds;
the rebuild time is printed (`plants: N tufts, built in X ms`) but the bench log
was not kept, so it is **unmeasured** here.

Sheet: `out/plants/sheet.png` (off left, on right); crop `out/plants/forest-eye-crop.png`.

## Look (blunt)
Small, sparse, thin green tufts on a flat green plain; they sit on the ground (no
floating seen). Darker and more saturated than the ground (no muting toward litter,
no haze on them). The grid still reads as rows close up; a hard edge at 40 m.

## Open
- Rebuild CPU ms not recorded; a rebuild walks ~5000 height-twin calls (could hitch
  when walking). Measure with the app's stderr.
- Cover is the nearest cell (shader interpolates); no PLANT_MUTE, no haze on plants.
- Hard range edge; thinning is step 5. Anchor jump every 2 km reshuffles the grid.
- The rugged bench site has no plants; land-eye prices nothing. A `forest-hover` view
  (plan §3) not added.
- Bevy warned "mesh contains no vertices" during the run; fixed after (mesh starts as
  one hidden tuft), not re-run.

## Decisions for review
- **Generator in `sim-detail`, not `sim-lore` (D7).** The figure tables live in
  `sim-detail`, and `sim-lore` does not depend on it. Reverse: move `figure_mesh.rs`.
- **Merged mesh, not GPU instancing.** Copies merged into one mesh with vertex colours
  (one draw), so colour per tuft needs no custom material. Real instancing with a
  per-instance record comes with step 3's per-order meshes.
- **Tuft = the `herb` figure** (no figure is called tuft); inputs fixed in `[plants]`.
- **Cover tint copied from `globe.wgsl`** with a test guarding the copy.

## Feel-alive pass
Owner on step 1: "it feels sad". Done: priority items 1–3; 4 (ground) and haze not done.

- **Scatter** (plan step 2, first version): sites on a 0.2 m lattice in the anchor
  frame, jittered a whole cell by hash; full density (25 sites/m² × cover × clump)
  to `full_m` = 8 m from the eye (3D distance), beyond it sites drop by a fixed rank
  as (full_m/d)² via nested lattice levels (a site's level = shared trailing zeros of
  its indices), so plants never reshuffle as the eye moves, they only appear/vanish
  by rank. Clump field: two-scale value noise, cells 3 m and 1 m; `clump_gap` 0.15
  of plants stand in gaps.
- **No hard edge**: fade over the last 20 % of `range_m` = 150 m (D3) by rank.
- **Variety** (D4): three `herb` variants by share (grass tuft, tall thin tuft, flat
  broad rosette), scale ±20 %, yaw, lean ≤ 8° (shear), tint ±6 % (brightness and a
  red/blue shift). No cushion/stalk form: `figure_mesh` builds only `blade` parts.
- **Rebuild**: when the eye moves half of max(full_m, eye height); spread over frames
  in 3 ms slices (old mesh shown until done); ground height/cell cached on a 1 m
  lattice for the two finest levels (bilinear height).

Numbers (fast, 1600x1000, f43 world, min of 2 runs; noise ~0.3–0.7 ms):
| view | plants | ktris added | mean ms on | off | rebuild CPU |
|---|---|---|---|---|---|
| forest-eye (3.7 m) | 21 620 | 1276 | 9.44 | 9.18 | 121 ms over 35 frames |
| forest-10m | 16 516 | 975 | 9.78 | 9.55 | 108 ms over 31 frames |
| forest-hover (100 m) | 1 809 | 107 | 8.60 | 8.62 | 11 ms over 4 frames |
Before slicing/cache (first try, 4 m full density): 6 038 plants built in 39–48 ms
in one frame — a visible hitch, hence the slicing.

Sheet `out/plants/alive-sheet.png` (off left, on right), crop `out/plants/alive-crop.png`.

Look (blunt): clumps and gaps read, density near the eye is a sparse meadow, no
rows, no edge. Still not a living meadow: the flat olive ground between tufts is
the biggest flaw (item 4 not done); plants are greener/more saturated than the
ground; individual tufts read as thin sprigs; at 10 m they are green dots; from
100 m invisible (fine: the ground cover carries it).

Open:
- Item 4: litter/mat ground under cover near the eye (baked tiled texture), and haze
  on plants matching the ground's.
- Bevy "mesh contains no vertices" warned ~14 k times in the bench (AssetId index 4);
  not confirmed to be the plants mesh.
- `ftest-all`: `sim --test pulse` fails (known failing per 2026-12-19 handoff; sim
  code not touched here); test binaries after it did not run.
- Anchor jump every 2 km still reshuffles the scatter.
- Walking not tried in the app: slice cost per frame unmeasured beyond the 3 ms cap.

### Decisions for review
- **Density falls as (full_m/d)² past 8 m** (about constant plants per pixel), not
  constant to the range: constant 25/m² to 150 m would be ~1.7 M plants. Knob `full_m`.
- **Time-sliced rebuild on the main thread** (3 ms/frame, const `BUILD_SLICE_MS`)
  instead of a worker thread: Globe would need sharing. Reverse: move `Job::run` to
  `AsyncComputeTaskPool` with a snapshot.
- **Variants = one figure with three input sets**, not separate figure rows.
