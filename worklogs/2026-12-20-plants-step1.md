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
