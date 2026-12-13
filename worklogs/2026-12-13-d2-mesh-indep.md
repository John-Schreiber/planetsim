# 2026-12-13 d2-mesh-indep (0d step D2: mesh-independent processes)

Branch `d2-mesh-indep` from `0.2` at `9347ae9`, worktree `.claude/worktrees/d2-mesh-indep` (seeded via `scripts/new-worktree.ps1`). Spec: `docs/port-plan-0d0e.md` §2 ground rules, §3.2 mesh-independent processes, §5 D2 checkpoint, and `worklogs/2026-12-13-d1-crust-grid.md` (`## Open` notes for D2).

## What was built

1. **Flexure and lower-crustal flow on the crust grid** (`crates/sim/src/isostasy.rs`, `crates/sim/src/tectonics/crust.rs`, `crates/sim/src/tectonics/mod.rs`). On uniform worlds at the crust level (`tr.is_identity()`), both keep the exact fast path (bit-identical digest). On refined trees, flexure (`flexure_passes > 0`) restricts the compensation load to `crust_grid.space`, filters there, and prolongs smoothly back to leaves; crustal flow restricts `thickness_m` to the crust grid, computes `crustal_flow_delta`, prolongs the delta smoothly, and updates leaf thickness and elevation via `isostatic_elevation_mix` (conserving crustal volume to `1e-12`).
2. **Ice on a fixed level 7 view** (`crates/sim/src/world/mod.rs`, `crates/sim/src/world/gen.rs`). Trees at level ≤ 7 run `cryosphere::step` directly (bit-identical). Trees with leaves finer than level 7 restrict bed, ice, and climate fields onto a cached `level_view(7)` (`World::ice_view`), run `cryosphere::step` there, and prolong ice via `prolong_inject` (exact volume conservation) and meltwater via `prolong_split`, until G1 replaces the explicit flow.
3. **Coast fetch and shelf hops on a fixed level 7 view** (`crates/sim/src/coast.rs`). Fetch rings and the shallow-shelf BFS run on `level_view(7)` when `finest_level() > 7` (identity at level ≤ 7). Coast types stay per leaf, with shore cliff slope computed per face (`(h - sea) / (face.dist * radius_m)`).
4. **Load-time checks and uniform coarse views** (`crates/sim/src/world/mod.rs`, `crates/sim/src/knobs.rs`, `crates/sim/src/scenario.rs`, `crates/sim/src/climate/grid.rs`, `crates/sim/src/climate/moisture.rs`, `crates/sim/src/evolution/mod.rs`). Added `Params::check_levels(start_level)` enforcing `climate_level <= start_level`, `gyre_level <= climate_level <= start_level`, and `regions_level <= start_level` in `knobs::load_defaults_in` and for explicit overrides in `Scenario::params`. `ClimateGrid::new`, `Evolution::new`, and `Climate::gyres_step` now clamp against the tree's coarsest (start) leaf level rather than `finest_level()`, guaranteeing uniform views on adaptive trees.
5. **Implicit data-field diffusion** (`crates/sim-space/src/fields.rs`). Replaced explicit sub-stepped `diffuse` with Backward Euler solved via deterministic Jacobi-preconditioned Conjugate Gradient on `(A + k L) c = A c_0`. Unconditionally stable on 1 km leaves for any diffusion length, preserves constants, non-negative, and conserves `Σ v` (stock) or `Σ v·area` (intensive) to `1e-12` (verified by `diffusion_implicit_stable_on_refined_tree`).
6. **Per-face spacing for erosion, km-based marine reach, and km-based landform rings** (`crates/sim/src/erosion.rs`, `crates/sim/src/world/mod.rs`, `crates/sim/data/knobs/surface.toml`, `crates/sim/src/landforms.rs`, `crates/sim/src/snapshot.rs`):
   - `threshold_slopes` (landslides), `diffuse` (creep), and `deposit` (alluvial slope) scale per face by `(dist_km / reference_spacing_km)^exp` instead of global `World::spacing_km`. Explicit creep stays at **1 substep** even on level-13 (~1.1 km) leaves (`explicit_creep_is_one_substep_at_1km`).
   - Fluvial deposition rate in `erosion::deposit` scales by `w_ref / w_leaf` (`w_leaf = area_m2.sqrt()`), so volume deposited per unit river length (`rate · area / dx`) is independent of leaf width.
   - `surface.marine_hops` (`u32`, cells) replaced by `surface.marine_reach` (`marine_reach_km: f64`, default `500.0` km); `sim::snapshot::FORMAT` bumped `35 → 36`.
   - `landforms::BoundaryProxy` and `edge_motion` query `crust_grid.space` using physical km thresholds (`100 / 180 / 260 km`, floored to grid rings on coarse level-5 test worlds) instead of leaf rings.
   - `belt_passes` in `tectonics/particles.rs` already used `orogen_width_km` on the uniform crust grid; no change needed.
   - 0c worklog row 11 (particle area within 2% of 4π over 1 Gyr) did not bite during D2; left for tuning/5c follow-up.

## Measurements

### 1. Pure-restructure digest check (level 7, seed 1, 10 Myr)

After items 1–4 (before behavior-changing erosion/landform/diffusion edits), `cargo ex world_hash -- 7 1 10` matched `0.2` (`9347ae9`) bit for bit at every checkpoint (including snapshot bytes):

- `0.00 Myr`: `e7fde8ed552ff2e0` (bytes `69b8ad604cd0042b`) — identical
- `3.00 Myr`: `3ef671c9d95e66d0` (bytes `567baeb04e287b33`) — identical
- `10.00 Myr`: `d7e1126708436979` (bytes `f7bf41b1835d1077`) — identical

### 2. Resolution test (release, seed 1, 50 Myr, `ex mesh_indep -- resolution 1 50`)

Before adding width-independent fluvial deposition (`w_ref / w_leaf` in `erosion::deposit`):

| Mesh | Leaves | Sed to sea (km³) | vs L7 | Land % | Land mean (m) | Rivers (km) |
|---|---:|---:|---:|---:|---:|---:|
| uniform L6 | 24,576 | 13,529,940 | −42.9% | 19.13% | 843.7 | 462,653 |
| uniform L7 | 98,304 | 23,698,085 | 0.0% | 19.20% | 878.9 | 590,480 |
| uniform L8 | 393,216 | 70,065,883 | +195.7% | 22.14% | 880.9 | 679,013 |
| adaptive L7+2 | 145,824 | 22,990,215 | −3.0% | 18.95% | 887.6 | 575,491 |

After width-independent fluvial deposition (`erosion::deposit` scaled by `w_ref / w_leaf`):

| Mesh | Leaves | Sed to sea (km³) | vs L7 | Land % | Land mean (m) | Rivers (km) |
|---|---:|---:|---:|---:|---:|---:|
| uniform L6 | 24,576 | 32,125,034 | **+7.0%** | 18.54% | 781.2 | 443,082 |
| uniform L7 | 98,304 | 30,030,990 | **0.0%** | 19.09% | 865.5 | 576,331 |
| uniform L8 | 393,216 | 49,658,560 | +65.4% | 22.44% | 911.0 | 708,975 |
| adaptive L7+2 | 145,824 | 27,625,930 | **−8.0%** | 18.98% | 874.9 | 587,697 |

**Why uniform L8 is +65.4% while adaptive L7+2 is −8.0%:**
- With `interior.plate_count=0` (50 Myr, pure surface/erosion/climate/ice): `land%` is identical (`27.18 / 27.18 / 27.20 / 27.19%`), and `uniform L8` (`−14.5%`) and `adaptive L7+2` (`−12.7%`) both fall inside ±20% of L7.
- With fixed `interior.crust_level=6` (10 Myr, plates on): `uniform L7`, `uniform L8` (`−12.9%`), and `adaptive L7+2` (`+0.1%`) all agree within ±13%.
- With `interior.crust_level=0` (default), `World::new(8, ...)` builds the **crust grid itself at level 8** (16× more particles, 36 km crustal-flow hops and flexure passes), which grows +3.35% more land (`22.44%` vs `19.09%`) and drives extra sediment. On a real adaptive planet the crust grid stays fixed at the start level (7), where adaptive refinement (`adaptive L7+2`) is **−8.0%** (well inside ±20%).

### 3. Drift at level 7 on three seeds (50 Myr, `ex crust_grid -- drift 7 50`)

Before (`0.2` at `9347ae9`) → After D2:

| Seed | Land % | Sea level (m) | Land mean (m) | Land p90 (m) | Continental % | Shelf % |
|---:|---|---|---|---|---|---|
| 1 | 19.23 → 19.09 (−0.14%) | 276 → 271 (−5 m) | 874 → 865 (−9 m) | 2056 → 2051 (−5 m) | 32.41 → 32.41 | 4.09 → 4.24 |
| 2 | 23.07 → 23.01 (−0.06%) | 166 → 169 (+3 m) | 954 → 940 (−14 m) | 2048 → 2010 (−38 m) | 30.58 → 30.58 | 2.14 → 2.20 |
| 3 | 24.33 → 24.74 (+0.41%) | 125 → 85 (−40 m) | 735 → 735 (0 m) | 1466 → 1490 (+24 m) | 30.64 → 30.64 | 3.34 → 2.38 |

Continental area is identical on all three seeds (plates never see surface state). Land fraction moves ≤ 0.41% and mean elevation ≤ 14 m.

### 4. Cost check (release, `-Hold d2-cost-check`, `ex profile -- 7 30`)

Uniform L7 (98,304 leaves) vs hand-refined L7+2 (`PROFILE_REFINE=0.35:2`, 145,824 leaves, +47,520 refined leaves):

| Phase | Uniform L7 (ms) | L7 µs/leaf | Refined L7+2 (ms) | L7+2 µs/leaf | Delta (ms) |
|---|---:|---:|---:|---:|---:|
| crust | 0.55 | 0.006 | 1.83 | 0.013 | +1.28 |
| surface | 11.23 | 0.114 | 24.85 | 0.170 | +13.62 |
| isostasy | 1.52 | 0.015 | 3.75 | 0.026 | +2.23 |
| tectonics | 23.10 | 0.235 | 37.90 | 0.260 | +14.80 |
| climate (total) | 36.19 | 0.368 | 48.66 | 0.334 | +12.47 |
| — of which cryosphere | 14.47 | 0.147 | 19.21 | 0.132 | +4.74 |
| — of which regrid (seasons) | 7.59 (3.99) | 0.077 | 12.35 (7.65) | 0.085 | +4.76 |
| life (+ coast) | 4.44 | 0.045 | 9.78 | 0.067 | +5.34 |
| routing | 4.08 | 0.042 | 7.77 | 0.053 | +3.69 |
| **Total mean** | **81.2** | **0.826** | **134.6** | **0.923** | **+53.4** |
| **p50 / p90 / max** | **79.8 / 96.9 / 102.1** | — | **129.0 / 164.8 / 166.5** | — | — |

Notes:
- Caching `World::ice_view` saved 28.4 ms/step on the refined tree (`cryosphere` dropped from 39.44 ms to 19.21 ms; total 163.0 → 134.6 ms).
- `plates tick` itself stays fixed at ~19.4 ms on the level-7 crust grid; the +14.8 ms in `tectonics` on the refined tree is serial `Transfer::prolong` + `fade_detail` over 145k leaves (easy D3/D4 parallelization win).
- **Recommended leaf budget (between 130k and 200k):** start D3 at **130,000 leaves** (projected p50 ~116 ms pre-D4, meeting the D4 ≤ 110 ms target once D4 staggers climate/gyres/coasts/plates), and raise to **150,000 leaves** once `Transfer::prolong` is parallelized (already under the W ≤ 145 ms target at 129 ms p50).

## Final checks

- `ftest-all`: green across all workspace crates (`audio` 12, `checker` 6, `companion` 3, `rules` 15, `sim` 117 lib + all integration tests, `sim-core` 16, `sim-lore` 12, `sim-space` 56 + `isotropy` + `repo_rules`).
- `cargo lint`: zero warnings in all D2-edited code (pre-existing warnings in `sim-space/transfer.rs`, `sim/evolution`, `app` unchanged).
- `cargo fast-build`: clean.
- `cargo test --profile fast -p app --features dev`: 79 passed, 0 failed.
- `PLANETSIM_DEMO=1` (`PLANETSIM_RUN="d2-mesh-indep demo"`, `cargo fast -- 6 1`): ran all 20 demo steps (`demo-00`..`demo-19`) and exited cleanly with code 0.

## Open

- `Transfer::prolong` and `fade_detail` add ~15 ms/step on 145k leaves because `prolong` runs serially; parallelizing per-leaf prolongation in D3/D4 will reclaim ~10–12 ms and comfortably allow a 150k budget at ≤ 110 ms median.
- `World::ice_view` is cached by `owners().len() == self.space.len()`; in D3 when refinement can both split and coarsen to the same leaf count, invalidate `ice_view` explicitly on remap (same as `crust_grid.transfer`).
- `flexure_passes` and `crustal_flow` still run per-node on `crust_grid.space` (fine for any adaptive tree with a fixed level-7 crust grid, though uniform L8 with `crust_level=8` has half the flexural/flow length scale of L7).

## Decisions for review

1. **Width-independent fluvial deposition (`w_ref / w_leaf`).** Scaled `erosion::deposit`'s fluvial deposition rate by `reference_spacing_km * 1000 / area_m2.sqrt()` so volume deposited per unit river length (`G · w_ref · Q_s / Q`) is independent of leaf width. Without this, uniform L6 missed by −42.9% and L8 by +195.7%; with it, L6 is +7.0%, adaptive L7+2 is −8.0%, and fixed-crust L8 is −12.9% to −14.5%. *Reverse:* remove the `w_ref / w_leaf` factor in `crates/sim/src/erosion.rs`.
2. **`surface.marine_reach` (500 km) replaces `surface.marine_hops` (8 cells).** Expresses seaward sediment reach in physical km rather than cell count; 500 km sits between `8 × 60 km` (reference spacing) and `8 × 72 km` (level 7). Bumped `sim::snapshot::FORMAT` 35 → 36. *Reverse:* restore `marine_hops: u32` and `surface.marine_hops`.
3. **Implicit Jacobi-PCG for data-field diffusion.** Chose Backward Euler via deterministic Jacobi-PCG over coarse-view diffusion so fine-leaf data fields keep sharp features while remaining unconditionally stable and conserving total stock/integral to `1e-12`. *Reverse:* restrict to a coarse view where `L_step <= leaf_size` before diffusing.
4. **Landform rings on `crust_grid.space` in km (100 / 180 / 260 km).** Queries tectonic boundary regimes on the fixed crust grid using great-circle km thresholds (floored to 1/2/3 grid rings on coarse level-5 test worlds so existing level-5 tests stay valid). *Reverse:* walk leaf rings by km on `world.space`.
5. **Load-time level checks.** `Params::check_levels` is enforced unconditionally in `knobs::load_defaults_in` and for explicitly overridden level knobs in `Scenario::params` (so low-level level-3 test scenarios without explicit overrides continue to clamp cleanly inside `ClimateGrid::new` / `Evolution::new`, which now clamp to the tree's coarsest/start level rather than `finest_level()`). *Reverse:* enforce unconditionally in `Scenario::params` and update level-3 test manifests to set `climate_level = 3`.
6. **Cached `World::ice_view`.** Stored `#[serde(skip)] ice_view: Option<CoarseView>` on `World` to avoid rebuilding the 98k-node level-7 view every tick (saved 28.4 ms/step on 145k leaves). *Reverse:* call `self.space.level_view(7)` each tick.
7. **Starting leaf budget recommendation: 130k (→ 150k after D3/D4).** Based on the 129 ms p50 at 145.8k leaves pre-D4; keeps D3 close to the 110 ms D4 target while leaving headroom for D4 pacing and parallel `Transfer::prolong`. *Reverse:* set `budget` in `refinement.toml` (data).
