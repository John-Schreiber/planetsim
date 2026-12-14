# Layer 1 Step 1 (L1-1): Foundations (`l1-1-foundations`)

*Branch `l1-1-foundations` from `0.2` (`998821c`). Implements `docs/layer1-plan.md` §2 Step 1 (`1a–1e`) and Checkpoint `K1`.*

## Summary of Changes

- **1a. `crates/sim-detail` crate**:
  - New workspace crate depending only on `sim-core` and `sim-space` (no Bevy, no `sim::World`), with `clippy.toml` matching `sim-core`'s `DetMath` rules (enforced by `sim-space/tests/repo_rules.rs`).
  - Moved `sim::detail` → `sim_detail::detail` and `sim::patch::geology` → `sim_detail::geology` (plus pure `Composition` constructors from `sim::ground`); `sim` re-exports both, and `app` imports directly from `sim_detail`.
  - Exposed `sim_detail::wgsl_consts()` (G0 one source of truth for stateless stack shader constants), prepended by `app/src/render/effects.rs` and tested by `dev::parity::detail_parity`.
  - Added `-p sim-detail` to `.cargo/config.toml` `lint` and `docs` aliases.
- **1b. Layer 1 tables & checker (Marks M1)**:
  - Typed loaders through `sim_core::data` in `crates/sim-detail/src/tables/` for all ten Layer 1 tables: `bands.toml`, `detail.toml`, `patterns.toml`, `materials.toml` (deterministic interned `MaterialId(u16)` sorted by `ns:id`), `looks.toml`, `weather.toml`, `microclimate.toml`, `roles.toml`, `marks.toml` (with `MARK_FEATURES` and `marks_vocab_markdown()`), and `app/assets/pace.toml`.
  - Moved all 14 `[[rock]]` rows from `crates/sim/data/rocks.toml` into `crates/sim/data/materials.toml` as `[[material]]` rows (snake_case ids), deleted `rocks.toml`, removed its `include_str!` exemption from `repo_rules.rs`, and pointed `Rock::props()` / `Rock::handle()` at `MaterialsTable` without changing stored sim state.
  - Extended `crates/sim-core/src/data.rs` `DataFile::worktree_dir()` to resolve `app/assets` cleanly for `pace.toml`.
  - Wired `planetsim-check` (`crates/checker/src/main.rs`) to load and cross-validate all 10 Layer 1 tables + `scenes.toml` on both core and mods (including `mods/example`), and added `planetsim-check vocab marks [--markdown]`.
- **1c. Scene presets & placeholder adapter**:
  - Created `crates/sim/data/scenes.toml` with all 12 core presets (6 Band 0 + 6 Band 1) with camera poses, sun poses, and complete merged input sets.
  - Implemented `sim_detail::scene::{ScenesTable, PlaceholderAdapter, PartialSimInputs, ResolvedInputs, InputSource}` to fill missing inputs from the nearest preset and track per-field `Real` vs `Placeholder` provenance for the debug overlay.
  - Added `crates/sim/examples/scenes.rs` (`cargo ex scenes`) writing one contact sheet PNG per preset to `out/scenes/`.
- **1d. Missing derived sim inputs**:
  - Added `Sec` and `WPerM` units in `crates/sim-core/src/units/mod.rs`.
  - Added the 8 missing Band 0 §3.1 / Band 1 §3.3 derived fields in `crates/sim/src/fields.rs` (zero stored state changes): `core:aridity`, `core:wind_gust`, `core:rain_erosivity`, `core:discharge_variability`, `core:wave_energy`, `core:wave_period`, `core:wave_direction`, and `core:relief` (reusing `sim::signals::relief_at`).
- **1e. Luau hooks & write queue**:
  - Added `crates/rules/src/hooks.rs`: `rules.hook(name, fn)` registry for `core:looks.order_born`, `core:looks.role_weights`, and `core:marks.from_event`, deterministic `ctx.random()`, and `ctx.fields:add` / `ctx.fields:set` write queue (`Rules::drain_field_writes()`, `Rules::call_periodic_hook()` + `FieldWrite::to_deltas()` bridging to `World::periodic_write`).

## Checkpoint K1 Verification

- `planetsim-check --data . --run 5 --level 4 --seed 1`: **exit 0** — all 10 Layer 1 tables (`bands`, `detail`, `patterns`, `materials`, `looks`, `weather`, `microclimate`, `roles`, `marks`, `pace`) + `scenes.toml` (12 presets) + core rules valid.
- `cargo test --profile fast -p checker`: **7/7 passed**, including `example_mod_validates_cleanly` (core + `mods/example` enabled, exit 0).
- **Bit-for-bit baseline digest parity**:
  - `0.2` (`998821c`): `level 4 seed 1 5 steps; digest 002f401f5aafd22b -> 29f8bfee905698c9; space L5 dd8e706ef0f21239`
  - `l1-1-foundations`: `level 4 seed 1 5 steps; digest 002f401f5aafd22b -> 29f8bfee905698c9; space L5 dd8e706ef0f21239`
- `cargo ex scenes`: wrote all 12 preset contact sheets to `out/scenes/*.png`.
- `cargo ftest-all`: **all passed** (0 failures across `audio`, `checker`, `companion`, `rules`, `sim`, `sim-core`, `sim-detail`, `sim-lore`, `sim-space`).
- `cargo test --profile fast -p app --features dev`: **82/82 passed**, including `dev::parity::detail_parity` and `render::effects::shader_tests::globe_has_the_detail_constants_once`.
- `cargo lint`: **0 warnings** in `sim-detail`, `checker`, `rules`, and all modified files.
- `cargo fast-build` & `PLANETSIM_DEMO=1` (`PLANETSIM_RUN="l1-1-foundations demo"`): **exit 0** (20/20 demo screenshots rendered).

## Decisions for Review

1. **Legacy rock rows merged directly into `materials.toml` (and `rocks.toml` deleted)**: All 14 `[[rock]]` rows moved into `crates/sim/data/materials.toml` as `[[material]]` rows (`alluvium` as `class = "sediment"`, the other 13 as `class = "rock"`), with `Rock::props()` reading through `sim_detail::tables::materials()`. *Why:* one source of truth (no duplicate rock definitions), satisfies `layer1-plan.md` §9 decision 11 and removes `rocks.toml` from `repo_rules.rs`. *Reverse:* restore `rocks.toml` from `998821c` and revert `geology.rs` / `materials.toml`.
2. **Pure `Composition` constructors moved from `sim::ground` to `sim_detail::geology`**: `Composition::of_rock`, `mix`, `of_regolith`, and `normalised` moved beside `Composition` in `sim-detail` to satisfy Rust's orphan rule after moving `geology` out of `sim`. *Reverse:* use an extension trait in `sim::ground`.
3. **Derived Band 1 fields use pure closed-form formulas with zero stored state**: `wave_energy`/`wave_period`/`wave_direction` use fetch-limited JONSWAP/SMB scaling capped at Pierson–Moskowitz; `discharge_variability` combines `precipitation_seasonality` and winter snow share (`cryosphere::rain_snow()`); `wind_gust` and `rain_erosivity` scale from mean wind/precipitation and seasonality; `relief` reuses `signals::relief_at`. *Why:* keeps `World::digest()` bit-for-bit identical while providing physical ranges for Band 0/1 scenes. *Reverse:* swap formulas or promote to stored fields in 0e/L2.
4. **Hook registration API on `rules` (`rules.hook(name, fn)`)**: Exposed `rules.hook` alongside existing `rules.*` tables, with `ctx.fields:add` / `ctx.fields:set` queueing `FieldWrite`s drained by the host (`World::periodic_write` for periodic hooks). *Why:* minimal, deterministic subset needed by Layer 1 without blocking on the full mod-permissions pass (`layer1-plan.md` §9 decision 8). *Reverse:* migrate `rules.hook` to `mod.on` / `mod.hook` during the mod permissions pass.

## Notes for L1-2

- `sim-detail` is ready for `height.rs` and `ctx.rs` (`TileCtx`); add new stateless stack constants to `sim_detail::wgsl_consts()` so `app` picks them up automatically.
- `PlaceholderAdapter` in `sim_detail::scene` is ready to feed `TileCtx` for any fields not yet produced by 0e/L2 and expose `ResolvedInputs::overlay_summary()` to the debug overlay.
