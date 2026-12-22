# Worklog: Step 7 — Early Earth (Gough Sun, Ozone Shield, UV Gating Land Life)

- **Branch:** `step7-uv-life` (based on `faffb61`, which merged `f248f64`)
- **Date:** 2026-12-22

## What landed

1. **Gough brightening Sun & O₂-derived ozone/UV (`f248f64`, merged in `faffb61`):**
   - Added Gough (1981) faint-young-Sun luminosity factor `solar_luminosity_factor(planet_age_yr, modern_age_yr, dimming_k)` in `crates/sim/src/climate/radiation.rs`, with knobs `star_age_start_yr`, `star_age_modern_yr`, `faint_young_sun_k` (defaulting to modern Earth `4.56e9 yr` so existing tests stay at `1.0 × solar_constant`).
   - Added saturating Chapman/Kasting-style `ozone_shield(o2_bar, o2_half_bar)` (knob `ozone_o2_half_bar`, default `0.001 bar`) and Beer–Lambert `surface_uv_factor(solar_factor, ozone, pressure_bar)` using `DetMath::exp_d()`.
   - Wired `Climate::{solar_factor, ozone_shield, surface_uv_factor}` into `climate/mod.rs`, `climate/grid.rs`, and `world/step.rs`.

2. **UV gating land life (`step7-uv-life`):**
   - Added `uv_tolerance(l: &Lineage, f: &Fold) -> f64` in `crates/sim/src/evolution/ecology.rs`, derived from existing lineage traits (`pigment.abs()` screening, `Effect::Armor` mineral shell, `Effect::Burrowing` shelter), avoiding any new serialized field or snapshot format bump.
   - Added pure deterministic `uv_stress_multiplier(surface_uv: f64, uv_tolerance: f64, habitat: Habitat) -> f64` (returns `1.0` in `Habitat::Sea` or when `surface_uv <= 1.0` / non-finite; attenuates excess UV on `Habitat::Land` via `DetMath::exp_d()` clamped to `[0.1, 1.0]`).
   - Passed `surface_uv_factor` through `Environment` (`world/mod.rs` `environment!` macro) to `evolution::ecology` and `capacity`.
   - Gated application in `capacity()` at `surface_uv > 1.05` so modern-Earth worlds (`surface_uv ~ 1.0`) are bit-for-bit unchanged.
   - Added unit tests in `crates/sim/src/evolution/tests.rs`: sea and modern Earth unaffected, capacity gate at `1.05`, anoxic land stress monotonic in tolerance and trait-derived end-to-end check, and determinism.

## Verification

Run on `step7-uv-life` via `scripts/cargo-queue.ps1`:
- `ftest --lib evolution`: **26 passed, 0 failed** (0.94s)
- `ftest --test determinism`: **6 passed, 0 failed** (2.91s)
- `fast-build`: **ok** (0 errors, 0 warnings)

## Decisions for review

1. **Derive `uv_tolerance` from existing traits (`pigment`, `Armor`, `Burrowing`) instead of adding a new `Lineage` field or trait row.**
   - *Why:* Reuses existing physics/gameplay traits (`dark_pigment` is already described in `traits.toml` as "A dark sunscreen against harsh light"), avoids a snapshot `FORMAT` bump, and keeps this step minimal and non-disruptive.
   - *How to reverse:* Add a dedicated `uv_tolerance` trait/field in `traits.toml` + `Lineage` (bumping `snapshot::FORMAT`) and have `uv_tolerance()` read it.
2. **Gate `uv_stress_multiplier` in `capacity()` at `surface_uv > 1.05`.**
   - *Why:* Guarantees zero drift and bit-identical behavior for modern-Earth worlds where `surface_uv ~ 1.0` (`~0.995–1.02`).
   - *How to reverse:* Remove the `> 1.05` guard and apply `uv_stress_multiplier` unconditionally (which already returns `1.0` for `surface_uv <= 1.0`).
3. **Return `1.0` for `Habitat::Sea` in `uv_stress_multiplier`.**
   - *Why:* `evolution::types::Habitat` currently only models `Sea` and `Land` (no separate shallow-water/shore habitat enum variant); water shields deep-sea life from surface UV.
   - *How to reverse:* When a shallow-water/shore habitat or depth-weighted UV fraction is added to `RegionEnv`, apply a reduced exposure coefficient there.
4. **Bare-land UV sensitivity `k = 0.35`, tolerance mitigation `0.85`, floor `0.1`.**
   - *Why:* At anoxic 1 bar (`surface_uv ≈ 12`), unshielded lineages hit the `0.1` floor while fully shielded lineages retain `~0.55–0.62` capacity, creating a strong ecological gate without instant zeroing or NaN/divide-by-zero risk.
   - *How to reverse:* Promote the constants into `crates/sim/data/knobs/` alongside the Step 7 tuning pass (**T**).
