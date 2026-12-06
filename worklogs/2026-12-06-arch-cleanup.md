# Worklog: Architecture, DRY, Encapsulation & Luau Cleanup (`arch-cleanup`)

Branch: `arch-cleanup` (branched from `master` at `e3ea791`, worktree `.claude/worktrees/arch-cleanup`).
Date: 2026-12-06.

## Goal

Restore development velocity by fixing insufficient abstractions, DRY violations, flat file/god-struct organization, and weak encapsulation across `crates/sim`, `crates/rules` (`rules/*.luau`), and `app`, while migrating suitable non-hot-loop rules from Rust into Luau and aligning bidirectionally with `docs/roadmap.md`, `DESIGN.md`, and soon-to-be-deprecated paths ("build only once").

## What Changed (by Phase & Signed Commit)

### Phase 1 — `crates/sim` Core Abstractions, DRY, Encapsulation & Data Hygiene
- **`9b8bba5`** — Broke the 1-line `climate` ↔ `units` cycle (`SECONDS_PER_YEAR` moved to `units`, re-exported from `climate`, unblocking `sim-core` split). Added `V3`/`Mat3` helpers, `Mesh::{smooth, disc, rings, ls_gradient, ls_gradient_with, ls_gradient_weights}`, `Rng::gaussian`, and `Tectonics::{to_rest, to_now}`. Deduplicated `climate::smooth` + `erosion::flexural_filter`, `faults::disc` + `karst::disc_cells`, `landforms::rings`, `climate`/`gyre` tangent-plane gradients, `evolution`/`impacts` Box-Muller Gaussian, and plate rest-frame rotations.
- **`7233fd2`** — Unified `Habitat`/`Energy` string parsing (`from_name`/`as_str`), reused `traits::index` in `biospheres.rs`, added `#[serde(deny_unknown_fields)]` to `WorldBodies`/`LexiconFile`/`RockFile`, validated capability `pressure`/`channel`/`signal`/`marks` in `traits::parse_capabilities()`, added `tests/bodies.rs`. Closed `data-tables.md` Step I (`RegMix::salt()` derived from `Rock::Evaporite` / `rocks.toml`; `label` added to `rocks.toml` for `ground::rock_name`). Extended `LifeContext` (`generated_price`) and `TraitName` (`kind`).
- **`6291f1c`** — Unified `render::cell_colors_with` and `render::equirect` via shared `layer_color_and_shade` (fixing `Layer::Terrain` vegetation drift); added `Layer::{shows_rivers, is_terrain_like}`. Moved `water_cycle` and `carbon_cycle` out of `world.rs` into `geochem.rs`. Unified `world::crustal_flow` + `tectonics::tectonic_flow` and continental pit-smoothing in `tectonics.rs` (hoisting inner-loop `Vec` allocations). Added `StepOptions` + `World::step_with` (retiring `scenario::relax`'s 6-field `Params` clobbering and `World::skip_coast`). Replaced `ClimateGrid::update`'s 11-tuple Rayon cliff with grouped nested zips. Restored `world.coast` inside `World::from_snapshot_bytes` (`snapshot::FORMAT` unchanged at 22). Added `app` façade methods (`Timings::per_step`, `Coast::layer_weights` / `render::coast_weights`, `render::climate_cells`, `World::inspect_cell`/`inspect_pos`, `World::rules_world_snapshot`, `Ledger::pay_new_rewards`/`set_credits`).

### Phase 2 — `crates/sim-lore` Crate Split (`docs/crate-split-plan.md` Step 1 / Roadmap `U3`)
- **`85e6d92`** — Converted inherent `impl Evolution` / `impl World` blocks in leaf presentation modules into extension traits (`LookExt`, `FieldGuideExt`, `EncyclopediaExt`, `StandExt`, `PlateExt`, `ForecastExt`) and moved `plate_seeds` into `bodies.rs`.
- **`f12ad0d`** — Extracted **5,586 LOC** across 7 leaf modules (`chronicle`, `encyclopedia`, `fieldguide`, `forecast`, `look`, `plate`, `stand`) into new workspace crate `crates/sim-lore` (shrinking `crates/sim/src` to 18.4k LOC) with zero new external dependencies (`bevy_dylib` fingerprint unchanged).

### Phase 3 — `crates/rules` & Rust → Luau Rule Migrations + `G0` Test/Lint Coverage
- **`0a6ad53`** — Derived `serde::Serialize` on `rules::{World, Action, Milestone, Discovery}` and routed calls through `LuaSerdeExt` (eliminating manual `t.set` boilerplate and `.expect("table")` in `bonus()`). Surfaced Lua runtime errors instead of silently returning `0.0`. Added `CostResult` (`Allowed` / `Forbidden(Option<String>)`), `Rules::pace`, `Rules::shower` (`ShowerDrop`), and `_*.luau`-first load order.
- **`4a01ebe`** — Extracted shared `pick`/`weighted`/`find_by_key` into `rules/_util.luau`. Migrated game pacing from `app/src/simthread.rs` into **`rules/pace.luau`** (supporting `"gameplay"` and `"snowglobe"` modes, live hot-reloadable). Migrated shower salvo composition and descriptive refusal reasons into **`rules/actions.luau`**. Fixed `rules/life.luau:159` duplicate `w`, replaced positional `groups[5]/[6]` with key lookup, and wired `ctx.generated_price`. Updated `rules/bodies.luau` to read `TraitName.kind` (dropping fragile `kind_of_trait` slug parsing) and added `or f.name` fallback. Added live Luau sync tests (`credits.luau` vs `milestones.toml`, `bodies.luau` vs `FRAMES`/`MARKS`, actions, pace, shower, `generated_price`). Updated `.cargo/config.toml` (`lint` now checks `sim`, `sim-lore`, `rules`, `app`; added `ftest-all`).

### Phase 4 — `app`: Dead-Code Removal (`Patch overlay` Step 3), `G0` Single-Source Shaders & `util/`
- **`e7790bc`** — Deleted dead `PLANETSIM_PATCH_OLD`, `app/assets/shaders/patch.wesl`, `PatchMaterial`, `PatchMesh`, and unused 512²/1024² RGBA `tex`/`surf` texture baking in `patchtex::amplify` (−735 net LOC; stops wasted CPU work on every patch publish).
- **`135b4d5`** — Added `app/src/render/shader_defs.rs` as the single source of truth for `struct Globe` (`GlobeUniform`), `struct VertexOutput`, `@group(3)` bindings, `IMPACT_SLOTS`, `CELL_WORDS`, `AIR_SUN`, wave tile constants, rim/hole thresholds, and linear mineral colors (derived from `Composition::colour()`). Added `naga` WESL validation for `globe_vertex.wesl` (default, `NEAR_FIELD`, `PATCH_OVERLAY`) and an `encase` byte-offset parity test for `GlobeUniform` in `shader_tests` (completes `G0`).
- **`fbd9331`** — Added `app/src/util/{config, math, async_job}.rs`: `AppConfig` parsed once via `OnceLock` (eliminating per-frame `std::env::var` calls); centralized sRGB/linear (7 copies), smoothstep (9 copies), `to_bevy`/`to_sim`/`lat_lon`, `Globe::surface_radius` (7 copies), `pick::screen_center` (4 copies), `sim::rng::Rng` (replacing 3 xorshift64 RNGs); reusable `AsyncJob<K, V>` replacing `OverlayBuild` + per-publish OS thread spawning.

### Phase 5 — `app`: Shared UI Widgets, Sim-Bridge Encapsulation & Modular Organization
- **`cffb564`** — Added `ui/widgets.rs` (`UiFonts`, panel chrome helpers, RGBA8 image constructors), unified `ui/text_input.rs` (`TextInput` + `TextInputPlugin`, retiring 3 duplicated keyboard loops in `scenarios`, `knobpanel`, `search`), and retired `lore::TreeTip` onto screen-edge-clamped `windows::Tip`.
- **`0faae47`** — Wired `simthread` & `inspect` to Phase 1's `sim` façade; unified `Tool::action_for` across preview and charging; retired `interact.rs`'s duplicate render-thread `PRICES` Luau VM (strictly one `rules::Rules` VM on the sim thread); replaced all 9 scattered `pub(crate) static Mutex` side-channels with `SimMailbox`.
- **`cb0fa97`** — Reorganized 42 flat `app/src/*.rs` files via `git mv` into `util/`, `sim_bridge/`, `render/`, `ui/`, `input/`, `dev/`.
- **`846ca97`** — Extracted `dev/demo.rs` (373 LOC) from `input/interact.rs`, split `simthread.rs` (1,030 LOC → 5 files) and `windows.rs` (1,323 LOC → 4 files), shrank `main.rs` (569 → 245 LOC), and replaced the flat 45-system `.chain()` with `AppSet { Input, SimSync, Camera, Render, Ui, PostUi }.chain()` and 5 domain plugins (`SimBridgePlugin`, `InputPlugin`, `RenderPlugin`, `UiPlugin`, `DevPlugin`).

### Phase 7 — `crates/sim-core` Crate Split (`docs/crate-split-plan.md` Step 2)
- **`8d55e66`** — Extracted **1,923 LOC** across the 6 foundation modules (`dmath`, `mesh`, `rng`, `noise`, `palette`, `units`) into workspace crate `crates/sim-core` (with its own `clippy.toml` `DetMath` guardrails and `palette-reload` feature forwarding, re-exported from `sim`, zero new external dependencies, `bevy_dylib` untouched).

### Phase 8 — Split `world.rs` & `evolution.rs`, Data-Driven `data/knobs/*.toml`
- **`a918d0b`** — Split `crates/sim/src/world.rs` (1,546 LOC) into `world/{mod (790), gen (174), isostasy (280), tools (76), view (304)}`.
- **`27bdcf5`** — Split `crates/sim/src/evolution.rs` (3,242 LOC) into `evolution/{mod (372), types (629), ecology (718), speciation (525), shocks (117), taxonomy (401), milestones (74), player (144), tests (349)}`.
- **`e4de775`** — Migrated all **346 knobs** out of `crates/sim/src/knobs.rs` (664 → 304 LOC) into 8 per-category TOML files under `crates/sim/data/knobs/{planet, atmosphere, ocean, surface, interior, life, generation, numerics}.toml`, compiled via `crates/sim/build.rs` into `$OUT_DIR/knobs_gen.rs` with full compile-time `In<U>` checking and zero `Cargo.lock` changes.

### Phase 9 — Split `tectonics`, `climate`, `traits`, `names`, `render`, and `patch/landscape`
- **`27b81e2`** — Split `tectonics.rs` (1,383 LOC) → `tectonics/{mod, setup, motion, crust, tests}` and `climate.rs` (1,270 LOC) → `climate/{mod, radiation, wind, moisture, tests}`.
- **`e8af0ef`** — Split `traits.rs` (1,289 LOC) → `traits/{mod, schema, catalog, generate, tests}` and `names.rs` (1,320 LOC) → `names/{mod, lexicon, generate, tests}`.
- **`740343f`** — Split `render.rs` (982 LOC) → `render/{mod, colors, fields, equirect}` and `patch/landscape.rs` (1,414 LOC) → `patch/landscape/{mod, regolith, hydrology}`.

### Phase 10 — `Win`-Owned Panel Visibility, `guide`/`bench`/`rules` Splits & Declarative Luau UI Prototype
- **`6fbc472`** — Moved panel visibility onto `Win::visible_when` / `Win::sync_display` (eliminating `HelpPanel`/`TreePanel`/`KnobsPanel` mutually-exclusive `Without<...>` queries in `panel.rs`), and split `ui/guide.rs` (843 → `guide/{mod, page, card, range}`), `dev/bench/mod.rs` (875 → `bench/{mod, views, runner, frame_diff}`), and `crates/rules/src/lib.rs` (834 → `rules/src/{lib, types, tests}`).
- **`c06f9d3`** — Prototyped the declarative Luau UI bridge: `crates/rules/src/ui.rs` (`UiRole`, `UiNode`, `UiPanelSpec`, `Rules::ui_panel`), `rules/ui.luau` (`rules.ui.inspect` + `rules.ui.status`), and generic Bevy UI renderer `app/src/ui/luau_ui.rs` wired live to the Place Inspect panel via the sole sim-thread `Rules` VM (with automatic Rust fallback).

## File-Size Impact (Agent Token & Parallelism Check)

- **Zero active Rust files over 800 LOC** remain in `crates/sim`, `crates/sim-core`, `crates/rules`, or `app/src` (largest active Rust files: `world/mod.rs` 790, `scenario.rs` 757, `evolution/ecology.rs` 718, `ui/guide/card.rs` 680).
- Every remaining file ≥ 800 LOC is either deprecated/relegated (`plate.rs`, `patchview.rs`, `nearfield.rs`), waiting on `softer-light` (`globe.wgsl` 1,210 — recommended split after `softer-light` merges: `globe_terrain.wgsl`, `globe_water.wgsl`, `globe_effects.wgsl`, plus thin `globe.wgsl` composer via `effects.rs`), or a lore leaf (`encyclopedia.rs` 971).

## Deprecation Guardrails Respected

Intentionally left untouched (slated for deletion/replacement on roadmap):
- `render/nearfield.rs` (retired in `G2` LoD Phase 2) and `render/patchview.rs` `OverlayMaterial` internals (retired in `G2` LoD Phase 6) — minimal hookup only.
- `render/rivers.rs` (`G4`), `render/moon.rs` (`G1` / `moon-texture`), `render/fauna.rs` fixed glyphs (`G5`).
- `render/skylut.rs`, `assets/shaders/{air,brdf}.wgsl` (active on `softer-light`).
- `crates/sim-lore/src/plate.rs` drawing internals (`S5`), `crates/sim/src/world.rs::update_fertility` (`S4`), `crates/sim/src/patch/geology.rs` `STRATA` (`S6` / `V1`).
- `sim::snapshot::FORMAT` preserved at `22` (avoiding conflict with `sim-improvements`'s bump to `23`).

## Roadmap & `DESIGN.md` Reconciliation Checklist (for Merge)

Because the main checkout had unstaged edits to `docs/roadmap.md`, `DESIGN.md`, and `docs/genesis.md`, those root/roadmap files were intentionally left untouched on this branch to avoid conflicts. When merging `arch-cleanup`:

1. **`docs/roadmap.md` — `G0` (Shader & Test One-Source Foundation)**: mark **done** (`struct Globe`, `VertexOutput`, `@group(3)` bindings, `CELL_WORDS`, `AIR_SUN`, wave/rim/mineral constants in `app/src/render/shader_defs.rs`; `globe_vertex.wesl` `naga` validation + `GlobeUniform` `encase` layout test in `shader_tests`; `.cargo/config.toml` `lint` covers `sim`, `sim-lore`, `rules`, `app` + `ftest-all`). Note `patch.wesl` was deleted (no longer needs validation).
2. **`docs/roadmap.md` — `Patch overlay` row & `G2` step 3**: mark `Patch overlay` **done** (`PLANETSIM_PATCH_OLD`, `patch.wesl`, `PatchMaterial`, and unused RGBA baking retired on `arch-cleanup`).
3. **`docs/roadmap.md` — `Data tables` row & `S6`**: mark Step **I** (regolith mixes / `RegMix::salt()` + `rocks.toml` labels) **done**; only Step **H** (dynamic strata generator) stays in `S6`.
4. **`docs/roadmap.md` — `Crate split and build times` row & `U3`**: mark the first two splits (**`crates/sim-lore`** and **`crates/sim-core`**) **done** and note `climate` ↔ `units` cycle broken; later splits, 256 CGUs, and remaining `In<U>` fields remain open.
5. **`docs/roadmap.md` — `U1` / Luau audit**: note `rules/life.luau:159`, `credits.luau`/`bodies.luau`/`actions.luau` sync tests, and `rules/_util.luau` are built here (coordinate with `ui-rules` merge).
6. **`docs/roadmap.md` — `S2` / `Timescales`**: note `rules/pace.luau` now drives `"gameplay"` and `"snowglobe"` pacing live (ready for `S2` decision-density tuning without Rust edits).
7. **`docs/roadmap.md` — stale `standins2` bullet**: remove stale note about `noisetex.rs PERIOD/PER_CELL vs globe.wgsl TN_PERIOD/TN_TEXELS` (already fixed in `c7480ac`).
8. **`DESIGN.md` item 22 (One source of truth)**: note shader header/binding/mineral generation and Luau sync tests landed.

### Active Worktree Merge Order Notes
- **`softer-light`**: low conflict (`air.wgsl`, `brdf.wgsl`, `skylut.rs` untouched; only `effects.rs`, `globe.wgsl`, `atmosphere.wgsl` headers changed).
- **`moon-texture`**: trivial (`moon.rs` moved with `git mv` to `app/src/render/moon.rs` with zero logic edits).
- **`sim-improvements`**: moderate overlap in `world.rs` (`water_cycle`/`carbon_cycle` moved to `geochem.rs`, `StepOptions` added) and `evolution.rs` (`Habitat`/`Energy` helpers); `snapshot::FORMAT` untouched (`22`).
- **`ui-rules`**: moderate overlap in `app/src/ui/*`, `crates/rules/src/lib.rs`, `rules/{actions,credits,life}.luau`, and `fieldguide.rs` (moved to `crates/sim-lore/src/fieldguide.rs`). Recommend merging `ui-rules`, `softer-light`, and `sim-improvements` first or rebasing/reconciling cleanly per file.

## Decisions for review

1. **Include `plate.rs` in `crates/sim-lore` (7 modules, 5.6k LOC)**:
   - *Choice:* Moved `plate.rs` along with `fieldguide`, `encyclopedia`, `look`, `stand`, `chronicle`, and `forecast` into `crates/sim-lore` after moving 12-line `plate_seeds` into `bodies.rs`.
   - *Why:* `plate.rs` is the largest leaf presentation file (2,544 LOC) with zero reverse sim dependencies; moving it removes ~18% of `sim` compile load and enforces one-way layering.
   - *How to reverse:* Move `crates/sim-lore/src/plate.rs` back to `crates/sim/src/plate.rs` and re-export from `sim`.
2. **Extension traits (`sim_lore::prelude::*`) instead of inherent `impl Evolution`/`impl World`**:
   - *Choice:* Exposed `LookExt`, `FieldGuideExt`, `EncyclopediaExt`, `StandExt`, `PlateExt`, `ForecastExt` at `sim_lore::*` and `sim_lore::prelude::*`.
   - *Why:* Required by Rust's orphan rule for a separate crate, and preserves ergonomic method-call syntax (`world.life.field_guide(...)`) for downstream callers.
   - *How to reverse:* Fold back into inherent `impl` blocks if reverting the crate split.
3. **Strictly one `rules::Rules` Luau VM on the sim thread**:
   - *Choice:* Retired `interact.rs`'s `thread_local! PRICES` VM; sim thread publishes `[CostResult; Tool::ALL.len()]` and generates `ShowerSalvo` drops via `SimMailbox`.
   - *Why:* `mlua` isn't compiled with `send`, and running two independent VMs risked hot-reload/error divergence; one VM means one hot-reload clock and unified error reporting.
   - *How to reverse:* Restore `thread_local! PRICES` in `input/interact.rs` if instant per-pixel drag-size repricing is ever needed without a sim-thread round trip.
4. **Initial `"snowglobe"` pace curve in `rules/pace.luau`**:
   - *Choice:* `6.0` Myr/s lifeless, `3.0` Myr/s base living, `math.sqrt(factor)` per milestone (~0.49 Myr/s modern lush world vs ~0.0525 Myr/s `"gameplay"`).
   - *Why:* Gives `S2` / `Timescales` a working, live hot-reloadable Luau entry point while preserving `"gameplay"` parity with the previous Rust `life_pace`.
   - *How to reverse:* Edit `rules/pace.luau` directly (live hot-reloadable, no Rust rebuild).
5. **Mineral linear colors in `globe.wgsl` derived via exact sRGB → linear**:
   - *Choice:* `shader_defs.rs` derives `COL_QUARTZ`..`COL_EVAPORITE` from `sim::patch::geology::Composition::colour()` using `util::math::srgb8_to_linear_rgb`.
   - *Why:* Removes hand-typed approximate gamma-2.2 floats (delta ≤ 0.005 linear) and guarantees shader mineral detail matches `sim::patch::geology::to_linear`.
   - *How to reverse:* Override the conversion function in `app/src/render/shader_defs.rs`.
6. **Keep `knobpanel` text input on `TextFilter::Any`**:
   - *Choice:* Used `TextFilter::Any` for knob value editing rather than `TextFilter::Number`.
   - *Why:* `Params::set_knob_text` accepts suffixed unit strings like `"400 µbar"` or `"2 Myr"`.
   - *How to reverse:* Switch the `TextFilter` argument in `app/src/ui/knobpanel.rs`.
7. **Keep `"patch_mesh":0` field in `bench.rs` JSON output**:
   - *Choice:* Retained the `"patch_mesh":0` key after deleting `PatchMesh`.
   - *Why:* Keeps `scripts/bench-frame.ps1` log parsers backwards-compatible without breaking existing benchmarks.
   - *How to reverse:* Remove the key in `app/src/dev/bench/mod.rs` and update `scripts/bench-frame.ps1` together.
