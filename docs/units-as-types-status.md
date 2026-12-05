# Units as types (DESIGN.md 17a step 2): status

> **Now (2026-12-05):** Partly done: layers 1–3 are in master. Typing the remaining fields is queued. See the [roadmap](roadmap.md) for order and open decisions.

Branch `units` (worktree `.claude/worktrees/units`), from master 16c6cb0,
2026-12-03; owner's decisions built 2026-12-04; master (1cf697d) merged
in. Not pushed; master untouched.

## Commits

| Commit | Step |
|---|---|
| 9c81de7 | Part 1: unit types, checked knob units, values with units at load |
| 6f832e4 | Consistency: methane source fields are µbar |
| 32bfb1d | Part 2: climate gas partial pressures typed |
| 0d78180 | Part 3: carbon and water cycle parameters typed |
| 7b41e25 | Docs: this file and DESIGN.md 17a status |
| 16b625b | One year length everywhere: 365 days |
| 30df3e8 | Fertility weathering gets its own reference temperature (FORMAT 17) |
| c09c5fd | Standard units for crustal flow and cliff slope |
| 76aa886 | Merge master fc97926 (landforms, vegetation) |
| f95c1ec | Merge master 1cf697d (docs) |
| 39dac6e | Lint: one-arm match in `units::edge` becomes an `if` |
| (this commit) | Docs: owner's decisions, test and Linux results |

All commits were signed normally. Each step's cumulative diff is also in
`docs/patches/units-NN-*.patch` (untracked; each is relative to the commit
before that step, so with every commit made they are only a record).

## Owner's decisions (2026-12-04)

1. **Keep `In<U>`** (below) rather than storing `uom` quantities.
2. **One year: 365 days** (3.1536e7 s, `uom`'s `year`). Built: 16b625b.
3. **Fertility weathering gets its own reference temperature.** Built:
   30df3e8.
4. **Standard units for the two odd knobs.** Built: c09c5fd.
5. **`iridium-units` parser bugs: later.** Listed under "Left to do".
6. **Cross-platform check on the Linux box.** See "Linux check".

### Year length (16b625b)
- `climate::SECONDS_PER_YEAR` 3.156e7 → 365 × 86400 = 3.1536e7 s; the
  canyon example's own 3.156e7 now uses the constant. No other year
  constants exist in the sim, app or rules.
- `units`: kyr/Myr/Gyr built on the 365-day year (`uom`'s `year`); the
  Julian year unit is gone.
- `units::edge`: `yr`, `year`, `years` are registered as 365 days,
  overriding `iridium-units`' Julian ones (its `julian_year` stays Julian,
  for anyone who means it); kyr/Myr/Gyr follow.
- Sim results change (the year in seconds feeds dust transport and the
  runoff/evaporation conversions). In three 400-step level-4 runs, CO2
  moved by under 1 % at step 100 and by up to 7 % at step 400 as the runs
  diverge (high-CO2 run: 1474 → 1378 µbar).
- What was re-pinned: only `tests/units.rs`
  `scenario_with_units_loads_to_fixed_bits`, two values:
  `"5e-8 1/yr"` → `interior.delamination_rate` now 0.05 exactly
  (0x3fa999999999999a; was 0x3fa9999999999999, one ulp under) and
  `"0.35 km/√Myr"` → `interior.ocean_subsidence` now 349.99999999999994
  (0x4075dfffffffffff; was 0x4075e00000000000). Edge unit tests now
  expect 365-day scaling (10 yr = 3650 days). No other repo test pins a
  result the year affects; all passed unchanged.
- Not re-measured: `geochem::EARTH_EROSION_INDEX` (0.088, measured on the
  earth-today scenario). Runoff changes by 0.07 %, below its 2 figures.
- Snapshots: the year changes values, not the shape of saved state, so it
  needs no `FORMAT` bump by itself (old saves load; they just don't
  replay exactly, which is already the rule across builds).

### Fertility reference temperature (30df3e8)
`GeochemParams::fertility_weathering_reference_c` (`In<Celsius>`, 15 °C),
knob `surface.fertility_weathering_temperature` (°C, −100…200). Land
fertility used `escape_reference_c` before. Same default, so results are
unchanged (gases identical at every checkpoint). A field was added to
saved state: snapshot `FORMAT` 16 → 17.

### Standard units (c09c5fd)
- `interior.crustal_flow`: "per 100 kyr" → 1/Myr. Field
  `crustal_flow_rate` → `crustal_flow_per_myr`, default 0.5 → 5.0, range
  [0, 1] → [0, 10]; the two uses divide by 1e6 instead of 1e5.
- `coast.cliff_rise` ("m per 60 km", 600) → `coast.cliff_slope` (m/m,
  0.01, range 1e-5…0.2); field `cliff_rise_m` → `cliff_slope`; the shore
  slope is computed as peak / spacing. The key was renamed so an old
  value (600) fails the range check instead of being read as a slope.
- No scenario file, rules file or other data in the repo sets either
  knob. Elevation, crust thickness, coast scores and gases were
  bit-identical before and after over three 400-step runs; only the
  stored parameter values differ. Renamed fields keep the saved shape,
  so `FORMAT` stays 17.
- The special parser cases and unit types for both are gone; only
  `surface.erodibility` remains unchecked.

## Why `In<U>` and not `uom` quantities

The plan was `uom` quantities in the core. `uom` keeps every value in SI
base units, and the round trip is not exact: 3 µbar is stored as
0.30000000000000004 Pa and comes back as 3.0000000000000004 µbar. A probe
over 100 000 values found 12 % of µbar, 11 % of bar and 8 % of Myr round
trips off by an ulp. State that is updated every step (CO2, oxygen) would
then drift away from what the plain-`f64` code computes, so the sim's
results would change.

So the core uses `sim::units::In<U>`: an `f64` held *in the unit `U`*.

- `U` is a unit type (`Microbar`, `Bar`, `PerMyr`, `MPerSqrtMyr`,
  `Celsius`, 56 in all). Each gets its dimension and SI factor from `uom`
  (µbar and kyr/Myr/Gyr were added to `uom` with its `unit!` macro). `uom` has no fractional powers, so √ units are checked through
  their square.
- `In<U>` is `#[repr(transparent)]`, serializes as a bare `f64` (typing a
  field leaves snapshot bytes unchanged), prints like the bare number, and its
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

The owner chose to keep `In<U>` (2026-12-04).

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
- `GeochemParams`: `fertility_weathering_reference_c` (`In<Celsius>`),
  `weathering_temp_efold_k`, `escape_efold_k`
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
  Myr, Gyr, a 365-day `yr`, `√x`, and the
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
  - `every_knob_unit_matches_its_uom_type`: for all 342 knobs plus the
    per-innovation ones, the unit text parsed at run time has the
    dimension and factor (to 1e-12) and offset of the row's `uom` type.
    Only `surface.erodibility` is unchecked (its unit, m^(1−3m)/yr,
    depends on `surface.discharge_exponent`).
  - `scenario_with_units_loads_to_fixed_bits`: 16 knobs given with units
    (same-unit, scaled, offset °C/K, rad→°, √Myr, composite) load to
    pinned `f64` bit patterns. Pinned on Windows; run it on the Linux box
    to close the cross-platform check (it is there to catch `powf`
    differences). One shows why it is worth pinning: with Julian years
    `5e-8 1/yr` loaded as 0.049999999999999996 /Myr; with 365-day years
    it is 0.05.
  - `scenario_numbers_and_unit_errors`.
- Unit tests in `units` and `units::edge` (typed arithmetic is the `f64`
  arithmetic; serialization is a bare `f64`; the `uom` round-trip problem
  stays documented by a test).
- **Bit identity (parts 1–3).** Besides the existing determinism tests, a temporary
  example (not committed) hashed the whole `World::snapshot_bytes()`
  every 100 steps of three 400-step level-4 runs (default; primordial
  life; modern life with 2000 µbar CO2 and a raised plant floor), on the
  build before part 1 and after each step: all 15 hashes identical every
  time.
- Results at 0d78180: every target passed. Results on the merged tree:
  `PLANETSIM_PLATES=1 cargo ftest`
  (fast) at f95c1ec: every target passes: lib 67, adjectives 5,
  determinism 3, ground 2, habitus 3, landforms 11, patch 13,
  player_hand 5, predictable_plates 1, rocks 2, shocks 2, snapshot 3,
  units 3. `cargo lint` at 39dac6e: no warnings in this branch's code;
  the rest are already on master.

## Merge with master

76aa886 merged fc97926 (landforms and vegetation), f95c1ec the later docs
commit 1cf697d. One conflict: World's land fertility, where this branch
gave the weathering term its own reference temperature and master added
the parent-rock nutrient factor; both kept. `ground.rs` (new on master)
reads `leaching_threshold_m_yr` through `.get()`. Neither branch added
knobs (their new parameters are data tables, `rocks.toml` and
`habitus.toml`, outside the knob registry), so there were no new knob
units to type.

## Linux check

Run on 2026-12-04 at 39dac6e (the merged tree) on the Linux box
(`debian.schreiberia.org`, reached with Windows OpenSSH; its login shell
is fish, so the commands ran as a bash script). WSL was not needed.
`scripts/crossplatform.ps1` was not used as is: it builds the Windows side
in a shared `%TEMP%` target folder, and the overnight rules allow only
this worktree's own. Both sides used the `fast` profile instead of
release, each in its own target folder: on Linux a fresh
`~/planetsim-units-check-target` from `git archive 39dac6e`.

- Compilers differ: rustc 1.97.1 on Windows, 1.100.1 on Linux.
- `tests/units.rs` on Linux: all 3 pass, so the 16 values given with
  units load to the same bit patterns as on Windows (no `powf` drift).
- `tests/determinism.rs` on Linux: all 3 pass.
- `life 5 2 150` (level 5, seed 2, 150 Myr), twice on each machine: 0
  lines differ run to run on either, and 0 of 225 lines differ between
  Windows and Linux.

No bit differences found.

## Left to do

- `iridium-units` parser bugs (owner: later): with parentheses a chain of
  divisions is read right to left (`m/yr/(m/s)³` as `m/yr·(m/s)³`), and
  `per a/b` is read as `per a per b`. Guarded (refused, not misread);
  worth reporting upstream.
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

## For the owner

- Nothing open from the first round; all six decisions are built or
  recorded above.
- The temporary golden-hash example was not committed: it would need
  re-pinning whenever the sim changes.
