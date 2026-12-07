# Worklog: S1 — Pressure Boiling Point, Endogenous Shocks & Lifeless Fix (`sim-improvements`)

Date: 2026-12-06  
Branch: `sim-improvements`  
Worktree: `.claude/worktrees/sim-improvements`

## Summary of S1 Changes

1. **Pressure-dependent boiling point (`DESIGN 1`, commit `37812d9`)**
   - Added `boiling_point_c(pressure_bar: f64)` in `crates/sim/src/evolution/types.rs` using `DetMath::ln_d` (Clausius–Clapeyron anchored at 100 °C / 1.01325 bar through the triple point 0.01 °C / 0.00611657 bar, capped at the critical point 220.64 bar / 373.95 °C).
   - Added `EvolutionParams::max_temp_c(&self, pressure_bar: f64)` capping upper thermal habitability at `min(life.t_max, boiling_point_c(pressure_bar))`.
   - Passed `surface_pressure_bar` into `evolution::Environment` from `World`, threading `t_max` through `ecology`, `capacity`, `innovate`, `lose`, `split_ranges`, `bud`, and `adapt`.

2. **`generated-lifeless` starting O2 & Great Oxidation guard (commit `a326465`)**
   - Set `"planet.o2" = 0.0` in `scenarios/generated-lifeless/scenario.toml`.
   - Guarded `Test::O2Above` in `crates/sim/src/evolution/milestones.rs` with `!self.lineages.is_empty()` so lifeless worlds (including `earth-today-bare`) never fire `great_oxidation` at 0 Myr.
   - Added `lifeless_world_does_not_record_great_oxidation` in `crates/sim/tests/milestones.rs`.

3. **CH4 mass-balance stock & impact-winter extinction pulse (`DESIGN 7a`, commit `fc1588f`, `FORMAT 23`)**
   - Replaced target-relaxation CH4 (`ch4_ubar_per_biomass`, `ch4_abiotic_ubar`) with a physical mass-balance stock in `crates/sim/src/world/mod.rs`:
     - Fluxes (`In<MicrobarPerYr>`): `evolution.ch4_flux_per_biomass` (default `0.3 µbar/yr`) and `evolution.ch4_abiotic_flux` (default `0.001 µbar/yr`, scaled by tectonic outgassing).
     - O2-dependent photochemical sink via `EvolutionParams::ch4_lifetime_yr(o2_bar)` using `evolution.ch4_lifetime_anoxic_kyr` (default `10 kyr`, ~10 yr at 0.21 bar O2).
     - Added `MicrobarPerYr` (`"µbar/yr"`) unit in `crates/sim-core/src/units/mod.rs`.
   - Added short-term impact-winter extinction pulse `Evolution::impact_winter` in `crates/sim/src/evolution/shocks.rs` driven by peak airborne impact dust column (`ImpactParams::winter_severity`, four knobs: `life.impact_winter_column`, `life.impact_winter_kill`, `life.impact_winter_photo`, `life.impact_winter_specialist`). Photosynthetic surface producers, large bodies, and thermal specialists take heavier losses than vent chemotrophs, burrowers, spore-formers, and thermal generalists.
   - Bumped `sim::snapshot::FORMAT` from `22` to `23`.
   - Added `ch4_is_a_physical_stock` (`crates/sim/src/world/mod.rs`) and `impact_winter_selectivity_and_recovery` (`crates/sim/tests/shocks.rs`).

4. **Reconciliation with `master` / `arch-cleanup` (commit `ffee4c3`)**
   - Ported all three S1 commits onto the modular `master` layout (`crates/sim/src/evolution/{mod,ecology,milestones,shocks,speciation,tests,types}.rs` and `crates/sim/src/world/mod.rs`).
   - Removed the obsolete monolithic `crates/sim/src/evolution.rs` and `crates/sim/src/world.rs`.
   - Resolved `crates/sim/src/knobs.rs` to `master`'s `include!(concat!(env!("OUT_DIR"), "/knobs_gen.rs"))` and migrated the S1 knob additions/updates into `crates/sim/data/knobs/life.toml` and `crates/sim/data/knobs/atmosphere.toml`.

5. **Earth-today & parent-rock CO2 baseline checks (`DESIGN 8` / `M2`, commit `0947805`)**
   - Removed the untracked scratch probe `crates/sim/tests/cal_probe.rs` (unasserted 12k-step parameter sweep).
   - Added fast regression baseline tests in `crates/sim/tests/earth_baseline.rs` (~1.96 s):
     - `earth-today`: relax `T = 9.91 °C`, `CO2 = 283 ppm` → `+5 Myr`: `T = 9.08 °C`, `CO2 = 288 ppm`, `O2 = 0.180 bar`, `CH4 = 0.011 µbar`.
     - Generated L4 seed 1 (parent-rock fertility active): `t = 0`: `T = 14.76 °C`, `CO2 = 280 ppm` → `+20 Myr`: `T = 14.62 °C`, `CO2 = 366 ppm`, mean land `soil = 0.490`.

## Verification

- `pwsh -WorkingDirectory .claude/worktrees/sim-improvements -File scripts/cargo-queue.ps1 -Brief ftest-all`: **PASS** (206 passed, 0 failed across `sim-core`, `sim`, `sim-lore`, `rules`, `companion`, `audio`).
- `pwsh -WorkingDirectory .claude/worktrees/sim-improvements -File scripts/cargo-queue.ps1 -Brief fast-build`: **PASS** (0 errors, 0 warnings).
- `pwsh -WorkingDirectory .claude/worktrees/sim-improvements -File scripts/cargo-queue.ps1 -Brief test --profile fast -p app --features dev`: **PASS** (72 passed, 0 failed).
- `pwsh -WorkingDirectory .claude/worktrees/sim-improvements -File scripts/cargo-queue.ps1 -Brief lint`: **PASS** (0 warnings in any touched/new code; all new math uses `DetMath`).

## Decisions for review

1. **Defer retuning `olr_a` / `albedo_vegetation` / `fertility_weathering` to `S2`** *(unattended)*:
   - **Choice:** Kept current `climate.olr_a` (`203.3`), `climate.albedo_vegetation` (`0.30`), and `geochem.fertility_weathering` (`1.0`) unchanged, replacing the scratch `cal_probe.rs` sweep with fast baseline assertions in `crates/sim/tests/earth_baseline.rs`.
   - **Why:** `S2` (`Early Earth 0–1 + CO2 Freeze-Out Tuning`) immediately replaces the relative `weathering_ref`/`co2_ref` carbon calibration with absolute carbon calibration + seafloor weathering + mantle/crust carbon stocks ("build only once"). Retuning relative-mode constants here would be thrown away in `S2`.
   - **How to reverse:** Adjust `olr_a`, `albedo_vegetation`, and `fertility_weathering` defaults in `crates/sim/src/climate/mod.rs` and `crates/sim/src/geochem.rs`.
