# Worklog: H1 — the globe draws the adaptive tree (`h1-globe-tree`)

Branch `h1-globe-tree` from `0.2` (`8adbe8b`). Implements step **H1 (L1-2b)** of
[port-plan-0d0e.md](../docs/port-plan-0d0e.md) (§5 H1 checkpoint) and
[layer1-plan.md](../docs/layer1-plan.md) (§2 Step 2b).

## What changed

1. **Removed `DisplayGrid` and `numerics.display_level` (`snapshot::FORMAT` 38 → 39)**
   - Deleted `numerics.display_level` from `crates/sim/data/knobs/numerics.toml`
     and `Params::display_level` from `crates/sim/src/world/mod.rs`, bumping
     `sim::snapshot::FORMAT` to `39`.
   - Removed `DisplayGrid` and `restrict_*` from
     `app/src/sim_bridge/simthread/runner.rs`. `Frame` now sends the real
     adaptive `sim_space::Space` (O(1) `Arc` clone) with a monotonic
     `space_gen` and full per-leaf arrays directly.

2. **Direct GPU adaptive tree lookup (replaces the 6-face `CellLookup` texture)**
   - Deleted `CellLookup`, `bake_lookup`, `lookup_res_for`, `InitialLookup`,
     and `cell_lookup` (`Rgba32Uint` 2D array texture, ~96 MB at 1024²×6).
   - Added `GpuSpaceData` in `app/src/render/topology.rs` (~8.2 MB total at
     105k leaves):
     - `@group(3) @binding(15) space_tree: array<u32>` — level-6 coarse bucket
       table (`6 × 4096` `(lo, hi)` ranges), sorted 32-bit left-aligned Morton
       keys (exact to level 16 ≈ 150 m), and CSR 2-hop candidate lists (built
       with a stack-allocated buffer per leaf).
     - `@group(3) @binding(17) space_samples: array<vec4<f32>>` — per-leaf
       jittered sample positions (Bevy axes) and pre-inverted Wendland radii.
   - Updated `globe_vertex.wesl` (`accum_space`) and `coast_tiles.wgsl`
     (`pixel_cells`) to run `locate_leaf` + single-pass Wendland C² gather
     directly on the GPU, matching `sim_space::Space::sample` at every zoom
     with zero camera dependence.
   - Added `tiles::max_level_for_radius(radius_m)` following `band0-spec.md`
     §3.7, capped at `MAX_LEVEL = 12` until L1-2a introduces f64 tile origins.
   - Made `LegacyGlobeMesh` (`refine.rs`) cache its render-only icosphere and
     rebuild lazily only when flat map, globe↔map blend, or
     `PLANETSIM_LEGACY_GLOBE=1` is active (zero cost in globe view).

3. **Smoother keyframe carry across tree changes (`app/src/sim_bridge/smooth.rs`)**
   - Added `remap_packed_cells` (O(N) pre-order Morton scan): unchanged leaves
     keep their exact packed history, split children inherit their parent's
     record, and merged parents inherit their first child's record (clean cut
     until L1-3 eases).
   - `Upload` now carries `gpu_space` and `space_gen` atomically alongside
     `cells`, so `space_tree`, `space_samples`, and `cell_data` swap together
     on the GPU with zero flicker or index mismatch even when `+k` splits and
     `-k` merges keep `n_cells` constant.

4. **Key-based picking, hover, B inspector, and readers**
   - `pick::Hit` now carries `key: sim_space::Key`; `SimMailbox::hovered` and
     `ui/status.rs` track hover freshness by `Key`.
   - `render/spaceview.rs` (B inspector) reads `globe.topology` directly
     (removing its old uniform `Cells` rebuild and `WANTED` flag).
   - Hardened `fauna.rs`, `flow.rs` (tracks `space_gen`), and `rivers.rs`
     against adaptive leaf index changes.

## Measurements

### 4K frame-time benchmark (RTX 3070, 3840×2160, `-Fast`, `-Hold`, adaptive L7→L10 world `h1-L7-S1-20.psnap`)

| View | Before H1 (`0c`, uniform L7) | After H1 (adaptive L7→L10) | Opaque GPU | FPS |
|---|---:|---:|---:|---:|
| `globe` | `5.36 ms` | **`5.40 ms`** (`p99 10.60 ms`) | `3.80 ms` | `185` |
| `limb` | `9.79 ms` | **`10.06 ms`** (`p99 11.28 ms`) | `8.36 ms` | `99` |
| `orbit-150km` | `13.66 ms` | **`13.44 ms`** (`p99 15.36 ms`) | `11.16 ms` | `74` |
| `land-38km` | `15.24 ms` | **`16.80 ms`** (`p99 21.58 ms`) | `14.66 ms` | `60` |

GPU lookup memory dropped from ~96 MB (`CellLookup` 6×1024² `Rgba32Uint`) to
~8.2 MB (`space_tree` + `space_samples` at 105k leaves).

## Verification

- `ftest-all`: PASS across all workspace crates (`sim`, `sim-space`, `sim-core`, `sim-lore`, `rules`, `checker`, `audio`, `companion`).
- `cargo lint`: zero new warnings in all H1-touched files.
- `fast-build`: clean, zero warnings.
- `cargo test --profile fast -p app --features dev`: **82 passed, 0 failed**, including Naga shader validation of all variants (`globe_vertex_wesl_validates_all_variants`, `globe_shader_validates`) and new H1 tests:
  - `render::topology::tests::gpu_locate_leaf_matches_space_locate_on_adaptive_tree`
  - `sim_bridge::smooth::tests::remap_packed_cells_carries_across_split_and_merge`
  - `input::pick::tests::adaptive_pick_resolves_refined_leaf_key`
  - `render::tiles::tests::max_level_scales_with_radius_and_respects_f32_cap`
- `PLANETSIM_DEMO=1` (`PLANETSIM_RUN="h1-globe-tree demo"`, `cargo fast -- 6 1`): all 20 steps completed cleanly at 60 fps with live refinement passes landing and zero flicker.
- `PLANETSIM_DEMO=spaceview` (`PLANETSIM_RUN="h1-globe-tree spaceview"`, `cargo fast -- 6 1`): exit code 0; B inspector (`26,250` leaves across levels 6–8, `26–34 ms` background build, `0.010 ms/frame` main thread) aligns 1-to-1 with refined coasts and mountain ranges on the globe.

## Decisions for review

1. **GPU-resident adaptive tree (`space_tree` + `space_samples`) with level-6 coarse buckets and 2-hop Wendland C² gather**
   - *Why:* A per-tile 33×33 vertex lookup would alias 9–18 km refined coasts at globe view (where level-2 tiles have ~78 km quads) and shift coasts on zoom. Direct GPU Morton lookup + Wendland C² gather is exact down to level 16 (~150 m), camera-independent, matches `sim_space::Space::sample` and the B inspector 1-to-1, uses 12× less GPU memory than `CellLookup`, and stays within today's 4K frame-time budget.
   - *Reverse:* Replace bindings 15/17 with per-tile CPU-sampled vertex attributes in `tiles.rs` and `globe_vertex.wesl`.
2. **`tiles::max_level_for_radius` capped at `MAX_LEVEL = 12` until L1-2a**
   - *Why:* `band0-spec.md` §3.7's formula gives ~20 on Earth (~0.3 m vertices), which requires f64 tile origins and a floating origin (L1-2a) to avoid f32 vertex jitter. Capping at 12 keeps f32 tiles rock-steady while scaling down cleanly for smaller planets.
   - *Reverse:* Raise `MAX_LEVEL` in `app/src/render/tiles.rs` once L1-2a lands.
3. **Removed domain warp (`refine::warp_dir`) from adaptive globe & flat map sampling**
   - *Why:* `warp_dir` displaced samples by global `mean_spacing` (~72 km), which would smear 1–18 km refined leaves and break alignment with the B inspector. `sim-space`'s jittered samples (`jitter = 0.75`) and per-pixel `coast_fbm` already prevent grid printing.
   - *Reverse:* Re-introduce local-leaf-scaled domain warp in `refine.rs` if desired.
4. **Lazy `LegacyGlobeMesh` rebuild on flat-map/blend entry**
   - *Why:* Rebuilding a 655k-vertex icosphere on every live refinement pass while in globe view would waste CPU/GPU bandwidth on a hidden mesh. Updating it lazily when `map.t > 0` or `PLANETSIM_LEGACY_GLOBE=1` costs 0 ms in globe view and guarantees index safety on flat map.
   - *Reverse:* Rebuild `LegacyGlobeMesh` eagerly in `prep.rs` on every `space_gen` change.
