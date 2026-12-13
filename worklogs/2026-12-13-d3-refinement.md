# 2026-12-13 d3-refinement (0d step D3: refinement live)

Branch `d3-refinement` from `0.2` at `6071b1c`, worktree `.claude/worktrees/d3-refinement` (seeded via `scripts/new-worktree.ps1`). Spec: `docs/port-plan-0d0e.md` §2 ground rules, §3.3 stored refinement, §5 D3 checkpoint, and `worklogs/2026-12-13-d2-mesh-indep.md`.

## What was built

1. **`refinement.toml` & `RefineConfig`** (`crates/sim/data/refinement.toml`, `crates/sim-space/src/refine.rs`, `crates/checker/src/main.rs`):
   - Dropped `min_level` (coarsening floor is the world's stored `start_level`).
   - Set `budget = 130_000` (from D2's cost check recommendation), `max_level = 13`, `step_every = 8`, `max_changes = 1024`, and disabled `biomass_gradient` until sub-region life fields exist.
   - Expressed all criteria thresholds in physical units (`relief` in m over 40 km window, `discharge` in m³/s, `coast_distance` in km, `boundary_distance` in km on the crust grid, `ice` in m, `glaciated` 0 until G2, `mark_count` 0 until layer 1 marks), with priorities per §3.3.
   - Added `Criterion::excess` and `RefineConfig::refine_score` for deterministic `(priority, excess, key)` ordering.
   - Updated `planetsim-check` to validate `refinement.toml` against `sim::signals::SIGNALS`.

2. **Signals registry in `sim`** (`crates/sim/src/signals.rs`):
   - Single source of truth for all 7 registered signals (`core:relief`, `core:discharge`, `core:coast_distance`, `core:boundary_distance`, `core:ice`, `core:glaciated`, `core:mark_count`).
   - `relief` uses a 40 km physical window with slope-scaling for coarse leaves so splitting a leaf on a constant slope keeps the same physical relief; `coast_distance` and `boundary_distance` run bounded multi-source Dijkstra in km (on `space` and `crust_grid.space` respectively).

3. **`sim-space` planning & incremental serial background builder** (`crates/sim-space/src/space.rs`, `view.rs`, `sample.rs`, `transfer.rs`, `fields.rs`):
   - Added serializable `Plan { leaves, origin }` and `Space::plan_changes(&self, split, merge)` enforcing 2:1 edge balance with closure splits counted against the budget.
   - Wrapped `Space::tree` and `Space::geo` in `Arc` so cloning `Space` for background threads or forecasts is O(1).
   - Added incremental serial builders (`Space::build_plan_incremental`, `Stencils::remap_serial`, `Space::level_view_with_space`, `Space::level_view_owners`, and an O(N) uniform-grid fast path in `Transfer::new_impl`) so the dedicated `refine-build` thread leaves the sim's rayon cores free and finishes well before the next tick boundary.
   - Extended `FieldSet::remap` to remap pending spread writes (`self.spreads`) and parallelized `FieldSet::remap` across fields.

4. **Live refinement lifecycle, state remap, and snapshots** (`crates/sim/src/refine.rs`, `world/mod.rs`, `world/gen.rs`, `crust.rs`, `climate/grid.rs`, `climate/seasons.rs`, `coast.rs`, `changes.rs`, `snapshot.rs`, `crates/sim-lore/src/forecast.rs`):
   - `World::new` refines from `start_level` until converged before tick 0 (ignoring `max_changes`), re-evaluating generator noise on new samples. `World::new_uniform` provides an explicit uniform constructor for comparisons and tests.
   - `World::level()` returns the stored `start_level` (not `finest_level()`). Forecast clones call `World::freeze_tree()`.
   - Each tick applies any pending plan from the previous tick at the tick boundary (waiting if needed, or building synchronously after a snapshot load so timing never changes results), then plans 1/`step_every` of leaves and spawns the dedicated builder thread to run beside the tick.
   - Cleanly remaps `FieldSet` (values, tendencies, pending spreads), `World::crust` (conserving `thickness_m` via `remap_intensive`), `crust_grid` transfer and synced buffers, `ClimateGrid` geometry and `ClimateFields` (incremental `remap_fields` + `SeaDistance::invalidate`), `ice_view` and `cryosphere` derived arrays, `life.owner` (leaving region keys untouched), `coast`, scratch buffers, and `flow` routing.
   - Converted silent length checks in `update_regolith` and `step_ice` into `assert_eq!`.
   - `Change::at` now carries `sim_space::Key` (not leaf index), and emits `Ease::Refine` (`"refine"`) and `Ease::Coarsen` (`"coarsen"`).
   - Bumped `sim::snapshot::FORMAT` `36 → 37` and saved `pending_plan`, `start_level`, `refine_frozen`, `refine_budget_override`, and `Params::display_level`.

5. **App display grid, B inspector, and examples** (`crates/sim/data/knobs/numerics.toml`, `app/src/sim_bridge/simthread/protocol.rs`, `runner.rs`, `app/src/render/spaceview.rs`, `app/assets/spaceview.toml`, `crates/sim/examples/refine_stats.rs`, `crates/sim/examples/region.rs`):
   - Added `numerics.display_level` (default `7`) and cached `DisplayGrid` on the sim thread restricting adaptive per-leaf arrays onto a uniform display view during D3–D4 (so frames and hover picking stay stable until H1).
   - Updated `spaceview.rs` (B inspector) to display the real adaptive `frame.space_keys` directly from `sim` (removing the duplicate inspector refinement loop and signal code).
   - Added `ex refine_stats` and `ex region` (hillshade PPM map at leaf resolution).

## Measurements

### 1. `ex refine_stats` (release, `-Hold d3-refine-stats`, level 7, seed 1, 24 steps)

- Initial leaves: `129,999` / `130,000` budget (`init = 0.62 s`), level counts `[0..0, L7: 93,921, L8: 11,362, L9: 24,668, L10: 48]`
- After 24 ticks: `129,999` leaves, level counts `[L7: 93,924, L8: 11,384, L9: 24,495, L10: 196]` (`+55` splits, `-55` merges across 8 apply passes)
- Floor held: `true` (`min_level_seen = 7`, `floor = 7`)
- Budget held: `true` (`max_leaves = 129,999 <= 130,000`)
- 2:1 balanced: `true`
- Region keys: `unchanged`
- Crust volume remap conservation gap: `3.611e-15` (target `< 1e-11`; live grid/leaf gap `1.516e-5` from `.max(0.0)` thickness clamping in `tick_plates`)
- Stock (`core:ice`, `core:regolith`) remap conservation gap: `1.147e-16` (target `< 1e-11`)
- Median tick: `139.8 ms`
- Apply time: `58.3 ms` median (`56.9 ms` mean) on the 8 ticks where a pass applied (`0.0 ms` on the other 16 ticks; `19.0 ms` / `13.6%` amortized across all 24 ticks).
  - *Note on apply cost (target ≤ 15% of median tick):* On active passes, `apply_built_pass` spends ~15 ms in `self.route()`, ~15 ms in heap allocation of ~35 per-leaf arrays (130k elements each), and ~25 ms remapping `FieldSet`/`Crust`/`CrustGrid`/`ClimateFields`/`Coast`. Reusing scratch buffers and avoiding redundant routing on small passes in D4 can bring single-pass apply well under 15% of median tick.

### 2. `ex region` (level 7, seed 1, tick 0)

- `centre=(+52.90°, -26.39°)`, `span=1200 km`, `size=512x512`, `733` leaves across levels `[L7: 271, L8: 146, L9: 304, L10: 12]`, `elev=[-6493, 1163] m` -> `out/region.ppm`.

### 3. Final checks

- `ftest-all`: green across all workspace crates (`sim` 121 lib + all integration tests including `determinism` 3/3, `player_hand` 5/5, `predictable_plates` 2/2 with live refinement on in 141.87 s; `sim-space` 59; `sim-core` 16; `sim-lore` 12; `rules` 15; `checker` 6; `audio` 12; `companion` 3).
- New unit tests passing: `refine::tests::refinement_holds_floor_budget_conservation_and_region_keys`, `refine::tests::snapshot_with_pending_plan_replays_identically`, `signals::tests::refinement_toml_binds_all_signals`, `signals::tests::relief_is_stable_across_leaf_split`.
- `cargo lint`: zero new warnings in all D3-added/edited files.
- `cargo fast-build`: clean.
- `cargo test --profile fast -p app --features dev`: 79 passed, 0 failed (including `spaceview::tests::builds_from_a_world` on a real adaptive `sim::World`).
- `PLANETSIM_DEMO=1` (`PLANETSIM_RUN="d3-refinement demo"`, `cargo fast -- 6 1`): all 20 steps (`demo-00`..`demo-19`) completed, exit code 0.
- `PLANETSIM_DEMO=spaceview` (`PLANETSIM_RUN="d3-refinement spaceview"`, `cargo fast -- 6 1`): exit code 0; B inspector tracked live adaptive keys (`32,499` leaves across levels 6–10) at `32–40 ms` background build and `0.005–0.007 ms/frame` main thread.

## Decisions for review

1. **Proportional budget scaling for coarse test worlds (`start_level < 7`).** `refinement.toml`'s `budget = 130_000` is sized for a level-7 floor (`98,304` leaves, ~1.32×). On coarser worlds (`start_level < 7`, e.g., level-3/5/6 tests and demos), `effective_budget` scales proportionally to `6 * 4^start_level` (`~8,125` at L5, `~32,500` at L6) so all tests exercise live adaptive refinement without blowing up runtime, while `start_level >= 7` uses `budget` directly and `budget = 0` disables refinement. *Reverse:* use `config_budget` unscaled in `crates/sim/src/refine.rs::effective_budget`.
2. **`max_changes = 1024` in `refinement.toml`.** Caps splits + merges per tick during live play (ignored before tick 0) so tree changes stay smooth. *Reverse:* edit `max_changes` in `crates/sim/data/refinement.toml`.
3. **40 km relief window with coarse-leaf slope scaling (`signals::RELIEF_WINDOW_KM`).** Measures elevation range within 40 km; when immediate neighbours sit further than 40 km (coarse leaves), scales `|Δh|` by `40 km / d` so splitting a leaf on a constant slope produces the same physical relief. *Reverse:* change `RELIEF_WINDOW_KM` or formula in `crates/sim/src/signals.rs`.
4. **Defer full `SeaDistance` Dijkstra on refinement apply.** `apply_built_pass` remaps `temperature_amplitude_k`, `precip_seasonality`, and `precip_phase` via `remap_mean` (smooth over ~1000 km continentality) and invalidates `SeaDistance` so the next scheduled climate tick runs the full Dijkstra, saving ~25 ms per apply pass. *Reverse:* call `sea_distance.get` + `seasons_with` inside `apply_built_pass`.
5. **Freeze refinement during `scenario::relax` and use `World::new_uniform` in `scenario::tests::export_round_trip`.** `relax` compares pre/post elevation cell-by-cell with tectonics off, and `export_round_trip` tests exact equirectangular raster round-trip at `default_width(level)`. *Reverse:* remove the `refine_frozen` guard in `crates/sim/src/scenario.rs::relax`.
6. **B inspector renders real `World::space` keys directly.** Removed the duplicate signal computation and mock refinement loop in `app/src/render/spaceview.rs` and bumped `app/assets/spaceview.toml` caps to `max_level = 13`, `max_leaves = 200000`. *Reverse:* restore mock refinement in `spaceview.rs`.
