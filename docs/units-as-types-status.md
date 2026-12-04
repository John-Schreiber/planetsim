# Units as types (DESIGN.md 17a step 2): status

Branch `units` (worktree `.claude/worktrees/units`), from master 16c6cb0,
2026-12-03. Not merged or pushed.

## Commits

| Commit | Step |
|---|---|
| 9c81de7 | Part 1: unit types, checked knob units, values with units at load |
| 6f832e4 | Consistency: methane source fields are µbar |
| 32bfb1d | Part 2: climate gas partial pressures typed |
| 0d78180 | Part 3: carbon and water cycle parameters typed |
| (this commit) | Docs: this file and DESIGN.md 17a status |

All commits were signed normally. Each step's cumulative diff is also in
`docs/patches/units-NN-*.patch` (untracked; each is relative to the commit
before that step, so with every commit made they are only a record).

## The one change from the plan

The plan was `uom` quantities in the core. `uom` keeps every value in SI
base units, and the round trip is not exact: 3 µbar is stored as
0.30000000000000004 Pa and comes back as 3.0000000000000004 µbar. A probe
over 100 000 values found 12 % of µbar, 11 % of bar and 8 % of Myr round
trips off by an ulp. State that is updated every step (CO2, oxygen) would
then drift away from what the plain-`f64` code computes, so the sim's
results would change.

So the core uses `sim::units::In<U>`: an `f64` held *in the unit `U`*.

- `U` is a unit type (`Microbar`, `Bar`, `PerMyr`, `MPerSqrtMyr`,
  `Celsius`, 58 in all). Each gets its dimension and SI factor from `uom`
  (µbar and Julian yr/kyr/Myr/Gyr were added to `uom` with its `unit!`
  macro). `uom` has no fractional powers, so √ units are checked through
  their square.
- `In<U>` is `#[repr(transparent)]`, serializes as a bare `f64` (snapshot
  bytes and `FORMAT` unchanged), prints like the bare number, and its
  operators are the `f64` operators: same-unit add/subtract/compare,
  scaling by a plain number, a ratio of two `In<U>` is a plain `f64`.
  A change of unit is a named method doing the arithmetic the old code
  did (`In<Microbar>::in_bar` is `x * 1e-6`).
- What this catches at compile time: storing a µbar value in a bar field,
  adding µbar to bar without the conversion, giving a knob row a unit its
  field doesn't have. It is stricter than `uom` in one way (a rate per yr
  and one per Myr are different types, not silently converted) and looser
  in another (inside a formula, `.get()` gives a plain number; the type
  stops there).

If the owner prefers real `uom` quantities anyway, the price is a one-off
change of the sim's bits (results within an ulp per conversion, but not
identical) and a snapshot `FORMAT` bump.

## What is built

### Core (`crates/sim/src/units/mod.rs`)
- Unit types with `uom`-derived `SiInfo` (dimension, factor, offset).
- `In<U>`, `KnobField<U>` (how knob get/set reach a field), `unit_of!`
  (knob unit text → unit type).
- The knob table keeps its unit strings (so other branches' rows merge
  cleanly), but each string must name a unit type or it doesn't compile,
  and a field typed `In<U>` must be given `U`'s string (checked: changing
  `planet.n2` to "µbar" fails with ``In<Bar>: KnobField<Microbar>`` not
  satisfied).

### Typed fields
- `ClimateParams`: `co2_ubar`, `ch4_ubar`, `co2_reference_ubar`,
  `ch4_reference_ubar` (`In<Microbar>`); `n2_bar`, `o2_bar`, `argon_bar`,
  `reference_pressure_bar` (`In<Bar>`).
- `GeochemParams`: `weathering_temp_efold_k`, `escape_efold_k`
  (`In<Kelvin>`), `escape_reference_c` (`In<Celsius>`),
  `weathering_relief_per_km` (`In<PerKm>`), `plant_co2_floor_ubar`,
  `plant_co2_half_ubar` (`In<Microbar>`), `carbon_timescale_kyr`
  (`In<Kyr>`), `water_degas_m`, `water_regas_m` (`In<M>`),
  `escape_m_per_myr` (`In<MPerMyr>`), `leaching_threshold_m_yr`
  (`In<MPerYr>`).
- `GeochemState`: `co2_ref` (`In<Microbar>`), `reference_ocean_depth_m`
  (`In<M>`).
- The carbon-cycle update and the plant CO2 limit compute on typed values
  (`co2 / co2_ref` is a typed ratio; `co2 - floor` needs both in µbar).

### Edges (`crates/sim/src/units/edge.rs`, `iridium-units` 0.2.1)
- `parse_unit`: knob unit text and value units. Adds bar, mbar, µbar, kyr,
  Myr, Gyr (Julian years, matching iridium's `yr`), `√x`, and the
  plain-number labels ("× start", "cells", …).
- `value_in(text, unit)`: `"0.4 mbar"` → 400 in a µbar knob. A value in
  the knob's own unit, or with no unit, keeps its exact bits.
- `Params::set_knob_text`; scenario `[knobs]` accept a number or text
  (`"planet.co2" = "0.4 mbar"`), converted once at load; the examples
  that take `key=value` (chronicle, forecast, profile, life, erode)
  accept units.
- `display_scaled`: picks the unit of a family that reads best
  (`3.2e7 yr` → `32 Myr`; families: days…Gyr, µbar/mbar/bar, m/km,
  1/Myr…1/yr; hours are left alone so a day stays "24 h"). The knobs
  panel (`app/src/ui.rs`) uses it.
- Two `iridium-units` 0.2.1 parser bugs are refused rather than misread:
  with parentheses, divisions chain right to left (`m/yr/(m/s)³` was
  read as `m/yr·(m/s)³`), and `per a/b` is read as `per a per b`. The
  knob strings that hit them were rewritten (`(m/yr)/(m/s)³`,
  `(1/d)/(m/yr)`, `1/(m/yr)`, `1/(m/kyr)`).

### Consistency pass (continued from step 1)
- Knob labels: `atmosphere.co2_reference` said ppm (µbar);
  `life.ch4_per_biomass`, `life.ch4_abiotic` said ppm (µbar).
- Fields renamed: `ch4_ppm_per_biomass` → `ch4_ubar_per_biomass`,
  `ch4_abiotic_ppm` → `ch4_abiotic_ubar` (they set the µbar methane
  target directly).
- `ClimateParams` doc units added; a misplaced doc line put back.
- A script compared every knob field's unit suffix with its knob unit;
  no other mismatches (only abbreviations such as `ch4_forcing_w_m2`).

## Tests

- `tests/units.rs`
  - `every_knob_unit_matches_its_uom_type`: for all 341 knobs plus the
    per-innovation ones, the unit text parsed at run time has the
    dimension and factor (to 1e-12) and offset of the row's `uom` type.
    Only `surface.erodibility` is unchecked (its unit, m^(1−3m)/yr,
    depends on `surface.discharge_exponent`).
  - `scenario_with_units_loads_to_fixed_bits`: 16 knobs given with units
    (same-unit, scaled, offset °C/K, rad→°, √Myr, composite) load to
    pinned `f64` bit patterns. Pinned on Windows; run it on the Linux box
    to close the cross-platform check (it is there to catch `powf`
    differences). One shows why it is worth pinning: `5e-8 1/yr` loads
    as 0.049999999999999996 /Myr.
  - `scenario_numbers_and_unit_errors`.
- Unit tests in `units` and `units::edge` (typed arithmetic is the `f64`
  arithmetic; serialization is a bare `f64`; the `uom` round-trip problem
  stays documented by a test).
- **Bit identity.** Besides the existing determinism tests, a temporary
  example (not committed) hashed the whole `World::snapshot_bytes()`
  every 100 steps of three 400-step level-4 runs (default; primordial
  life; modern life with 2000 µbar CO2 and a raised plant floor), on the
  build before part 1 and after each step: all 15 hashes identical every
  time.
- Results at 0d78180 (`cargo ftest`, fast profile, `PLANETSIM_PLATES=1`):
  every target passes: lib 63, adjectives 5, determinism 3, ground 2,
  patch 13, player_hand 5, predictable_plates 1, rocks 2, shocks 2,
  snapshot 3, units 3. `cargo lint`: no warnings in changed code (the
  remaining clippy warnings are already on master).

## Left to do

- Type the remaining `Params` fields: tectonics, evolution, impacts,
  coast, erosion, generation and the climate's transport, rain and ocean
  knobs. The knob table already names their unit types; typing a field
  is then checked against it. Left alone because other branches
  (vegetation, landforms, rock, interact) are editing those files.
- Fertility coefficients (`fertility_dust`, `fertility_ash`, …) and the
  water budget volumes (m³; no unit type yet) in `GeochemParams`/
  `GeochemState`.
- `World` per-cell fields (`Vec<f64>` in m, m/yr, °C): typing vectors
  (`Vec<In<M>>`) is possible with the same zero cost but touches nearly
  every module.
- The UI shows auto-scaled units only in the knobs panel; other panels
  format their own units.

## For the owner to decide

1. **`In<U>` instead of `uom` quantities** (above): keep, or accept a
   one-off change of results to store SI `uom` quantities.
2. **Three year lengths.** `climate::SECONDS_PER_YEAR` is 3.156e7 s;
   `iridium-units`' `yr` (and the units here) is Julian, 3.15576e7 s;
   `uom`'s `year` is 365 d, 3.1536e7 s. The sim's value differs from the
   Julian year by 0.0076 %. Switching it to Julian changes results.
3. **Fertility weathering uses the escape reference temperature.**
   `World` (land fertility, `world.rs` near the leaching line) computes
   weathering as `exp((T − escape_reference_c) / weathering_temp_efold_k)`:
   hydrogen escape's reference temperature (15 °C) reused for rock
   weathering. Probably meant to be its own reference; both are 15 °C by
   default, so a separate knob with the same default would not change
   results.
4. **`interior.crustal_flow` is "per 100 kyr"** and `coast.cliff_rise`
   "m per 60 km": checked as special units. Moving them to 1/Myr and a
   plain slope would read better but changes the stored numbers (and
   the arithmetic that rescales them).
5. **`iridium-units` parser bugs** (division chain with parentheses,
   `per a/b`): worked around and guarded; worth reporting upstream.
6. The temporary golden-hash example was deleted after the last check; a
   committed version would need re-pinning whenever the sim changes, so
   it was not added.
