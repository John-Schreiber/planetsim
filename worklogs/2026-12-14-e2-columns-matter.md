# Worklog: 0e Step E2 — Columns move and matter (`e2-columns-matter`)

Date: 2026-12-14
Branch: `e2-columns-matter` (branched from `0.2` at `c32bba6`)
Plan: `docs/port-plan-0d0e.md` (§4.1 Rock columns, §5 E2 checkpoint; 0c row 16; L1 #36, #38, #39, #40)

## Summary

Implemented 0e Step E2 so particle rock columns evolve dynamically with surface and tectonic processes while conserving rock mass, expose deeper strata and narrow bodies at sub-grid depth, and feed erodibility, bare-land albedo, and viewer ground colour:

1. **Materials, bare-rock albedo & knobs (`E2a`, `0abc081`)**:
   - Added `tillite`, `coal`, and `quartzite` to `crates/sim/data/materials.toml` and extended `CoreMaterials` / `REQUIRED_CORE_MATERIALS` in `crates/sim-detail`.
   - Added `Composition::albedo()` (linear RGB luminance of `Composition::colour`) and `MaterialId::albedo()` (L1 #38), with a normalized crustal fallback composition for `tint = "source"` materials (`impact_melt`, `breccia`, `talus`).
   - Added knobs `surface.lithify_depth_m` (`200.0 m`), `surface.rock_erodibility_weight` (`0.5`, off-switch `0.0`), and `atmosphere.rock_albedo_weight` (`0.35`, off-switch `0.0`) in `crates/sim/data/knobs/surface.toml` and `atmosphere.toml`.
2. **Dynamic column updates, `core:regolith_mix_*`, and closed rock mass budget (`E2b`, `265de9b`)**:
   - Added `crates/sim/src/columns.rs` (`RockMassBudget`, `ExposedRock`, `push_rock_layer` with 5 Myr same-material coalescing, `strip_particle_column`, `stack_layers_onto`, `metamorphose_deep_layers`, `lithify_material`, rest-frame `pluton_field` / `quartzite_field`, `sample_particle_at_depth`).
   - Updated `World::update_regolith` (with overflow-free weathering `h + h0 ln(1 + (P0 w t / h0) exp(-h/h0))`) to strip loose cover first, strip remaining bedrock erosion + weathering from particle columns, lithify regolith buried deeper than `surface.lithify_depth_m` into setting-appropriate rock layers, and maintain stored `core:regolith_mix_{clay,sand,coarse,salt}` (0c row 16).
   - Wired tectonic and impact column updates: ridge empty columns (implicit basalt basement), plume & arc volcanism (`fresh_basalt` / `tilted_basalt` layers), orogeny (steepening dip, deep metamorphism to `schist`/`quartzite`, granite pluton emplacement at depth), continental collision (loser's layers stacked onto winner's), particle merge volume conservation, subduction erosion & removed-slab accounting, and impact craters (excavation + `impact_melt` + `breccia`, L1 #39).
   - Added `Transfer::restrict_node` in `crates/sim-space/src/transfer.rs` and `Particles::columns_and_attr_mut` in `crates/sim-space/src/particles.rs`. Bumped `sim::snapshot::FORMAT` `40 -> 41`.
3. **Sub-grid depth exposure, `ground.rs`, and `TileCtx` (`E2c`, `f7771bf`)**:
   - `World::exposed_rock(leaf)` reads the dominant particle's column at `World::subgrid_depth_m(leaf)` (the leaf's depth below its crust node's area-weighted mean surface) and evaluates seeded plate-rest-frame fields for granite plutons and quartzite ridges (tree- and view-invariant).
   - Wired `World::exposed_rock` and `core:regolith_mix_*` into `crates/sim/src/ground.rs` so globe colour, 1.7 m ground view colour, `ground::describe`, and `parent_nutrients` all follow the exposed column rock.
   - Added derived field `core:exposure_age` (Myr, L1 #36) and wired real per-leaf `regolith_m`, `top_material`, `sub_material`, `bedding_dip_deg`, and `exposure_age_yr` into `CtxWorldSnapshot` / `TileCtx` (`crates/sim-detail/src/ctx.rs`, `app/src/sim_bridge/`, `app/src/render/tiles.rs`; L1 #36, #40).
4. **Rock erodibility & rock albedo (`E2d`, `32c4769`)**:
   - Scaled fluvial `stream_power` erodibility by `k^surface.rock_erodibility_weight` on bare rock (blending to `surface.regolith_erodibility` under thick regolith; exact identity when weight is `0.0`).
   - Added `Climate::rock_albedo` / `ClimateGrid::set_rock_albedo` and blended bare-land planetary albedo in `climate/radiation.rs` toward `0.16 + 0.60 * material.albedo()` by `atmosphere.rock_albedo_weight` (exact identity when weight is `0.0`).
5. **Tests & 3-seed drift (`E2e`, `0a470a2`)**:
   - Added `crates/sim/tests/columns.rs` (4 integration tests) and `cargo ex column -- drift [level] [myr]`.

## Verification & Checkpoint Results (§5 E2)

### Mass budget, canyon stratigraphy, eroded pluton & sensitivity (`cargo ftest --test columns`)
- `rock_mass_budget_closes`: passed (`rel_err < 1e-5` across erosion, deposition, lithification, crater excavation/melt/breccia, volcanism, and plate motion).
- `refined_canyon_shows_layers_in_stratigraphic_order`: passed (refined tree canyon walls expose `cap_limestone` -> `cross_sandstone` -> `red_shale` -> `massive_limestone` in exact stratigraphic order; `ground::cell_ground` follows each stratum's composition).
- `old_mountain_range_exposes_pluton_and_metamorphic_rock`: passed (stripping 1000 m off a metamorphosed orogen brings `pluton_depth_m` to `0.0`, exposing `granite` plutons and `schist`/`quartzite`, with deterministic rest-frame placement).
- `rock_erodibility_and_albedo_matter`: passed (soft `red_shale` erodes >1.25× faster than hard `granite` at weight `0.5`, identical at `0.0`; basalt albedo much lower than limestone/evaporite).

### 3-seed drift check (50 Myr at level 7, 100 ticks @ 0.5 Myr, `cargo ex column -- drift 7 50`)

Comparing rock weights `off` (`rock_erodibility_weight = 0.0, rock_albedo_weight = 0.0`) vs `default` (`0.5, 0.35`):

| Seed | Mode | `T_mean` (°C) | ΔT (°C) | Land (%) | Mean land elev (m) | Δelev (m) | Sed to sea (10¹⁵ m³) | Δsed (%) | Mass budget rel err | Wall time (s) |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | off | 14.702 | — | 22.15 | 908.6 | — | 36.154 | — | `1.909e-8` | 18.62 |
| 1 | default | 15.594 | +0.892 | 22.06 | 931.8 | +23.2 | 31.206 | −13.7% | `1.902e-8` | 18.92 |
| 2 | off | 11.146 | — | 25.09 | 901.2 | — | 63.939 | — | `1.795e-8` | 19.78 |
| 2 | default | 12.516 | +1.370 | 25.21 | 910.5 | +9.3 | 56.633 | −11.4% | `1.808e-8` | 21.62 |
| 3 | off | 13.933 | — | 26.24 | 833.9 | — | 35.390 | — | `1.152e-8` | 17.58 |
| 3 | default | 14.992 | +1.059 | 26.21 | 848.6 | +14.7 | 31.205 | −11.8% | `1.272e-8` | 18.44 |

- Rock mass budget closes to `~1.2e-8 .. 1.9e-8` relative error across all 6 runs (pure f32 layer-thickness rounding).
- Resistant bedrock (granite, schist, limestone, sandstone) reduces sediment export by ~11–14% and raises mean land elevation by ~9–23 m; darker exposed rock warms global mean temperature by ~0.9–1.4 °C.

### Workspace checks
- `cargo ftest-all`: all crates and test targets passed (0 failed).
- `cargo lint`: 0 new warnings across all workspace crates.
- `cargo fast-build`: green.
- `cargo test --profile fast -p app --features dev`: 85/85 passed.
- `pwsh -File scripts/docs.ps1 -NoApi`: green.
- `PLANETSIM_DEMO=1` (`PLANETSIM_RUN="e2-columns-matter demo"`): exited 0; globe screenshot verified ground colour following exposed column rock.

## Decisions for review

1. **Rock erodibility scaling (`k^weight`, default `surface.rock_erodibility_weight = 0.5`)**:
   - *Choice*: Multiply bare-rock stream-power erodibility by `material.k.powf_d(rock_erodibility_weight)` blended with `regolith_erodibility` by regolith cover `1 - exp(-reg / h0)`.
   - *Why*: `k^w` is strictly positive for all `k > 0`, gives exact identity (`1.0`) at `w = 0`, and moderates extreme `k` ratios (`0.25..3.0` -> `0.50..1.73` at `w = 0.5`) until step T tunes fluvial K.
   - *Reverse*: Change `surface.rock_erodibility_weight` in `crates/sim/data/knobs/surface.toml` (0 disables) or swap `powf_d` in `crates/sim/src/world/mod.rs`.
2. **Rock planetary albedo mapping (`0.16 + 0.60 * a_surf`, default `atmosphere.rock_albedo_weight = 0.35`)**:
   - *Choice*: Map bare-rock surface albedo `a_surf` (linear luminance of `Composition::colour`) to top-of-atmosphere planetary albedo `0.16 + 0.60 * a_surf` (matching Earth's atmospheric scattering + ~50% cloud transmission), then blend `albedo_land` toward it by `rock_albedo_weight`.
   - *Why*: Keeps mean land planetary albedo close to `albedo_land = 0.36` (drift only +0.9..+1.4 °C) while letting dark basaltic provinces (~0.21) warm and bright carbonate/evaporite basins (~0.50) cool.
   - *Reverse*: Set `atmosphere.rock_albedo_weight = 0.0` in `crates/sim/data/knobs/atmosphere.toml` or adjust the mapping in `World::leaf_rock_planetary_albedo` (`crates/sim/src/columns.rs`).
3. **Lithification depth (`surface.lithify_depth_m = 200.0 m`)**:
   - *Choice*: Loose regolith exceeding 200 m lithifies into a rock layer chosen by depositional setting (`coal` / `tillite` / `evaporite` / `massive_limestone` / `cross_sandstone` / `mudstone`).
   - *Why*: Sits in Earth's shallow burial/diagenesis onset (~100–300 m) so thin hillslope soils stay loose regolith while basins and deltas build sedimentary strata.
   - *Reverse*: Tune `surface.lithify_depth_m` in `crates/sim/data/knobs/surface.toml`.
4. **Stored `core:regolith_mix_*` field names (0c row 16)**:
   - *Choice*: Declared four stored intensive fields `core:regolith_mix_clay`, `core:regolith_mix_sand`, `core:regolith_mix_coarse`, `core:regolith_mix_salt` (`crates/sim/src/fields.rs`).
   - *Why*: `sim_core::data::Id::parse` permits `[a-z0-9_]` (no dots), so underscore suffixes match all other core field ids while remapping cleanly on refinement.
   - *Reverse*: Allow `.` in `Id::parse` and rename the four fields in `crates/sim/src/fields.rs`.
5. **Fallback composition for `tint = "source"` materials (`impact_melt`, `breccia`, `talus`)**:
   - *Choice*: Provide a normalized neutral crustal `Composition` fallback in `MaterialId::props()` when `comp` is omitted in `materials.toml`.
   - *Why*: Ensures `Composition::of_rock` and `Composition::of_regolith` always have minerals summing to 1.0 even before Layer 1 step 4 implements shader-side target-rock tint lookup.
   - *Reverse*: Resolve `tint = "source"` dynamically from the underlying column layer in `World::exposed_bedrock_comp` when L1-4 lands.
