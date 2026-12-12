# Worklog: marks-spec, 2026-12-12

Branch `marks-spec` from `0.2` (e7cf674). Build-free: no cargo, no app.
Task: the marks spec for layer 1 step 5 (craters first).

## Done

- `docs/marks-spec.md` (Plans, after the band 1 spec): what a mark is and
  isn't; the record; anchoring to a host crust particle and a plate-frame
  key; fade, soften, fresh, overprint and fold; budgets, memory and the
  planet-size cap; the plate-frame index; drawing at every distance with
  filtered evaluation and no pop; the residual rule for dug craters; what
  feeds back into the sim; craters in full (size-frequency and counts,
  `CRATER_RATIO`, morphology by size and gravity, ejecta, rays, melt,
  degradation, ocean floor, plates and subduction, the stateless
  `crater_field`); the Rust/TOML/Luau split and the building blocks; events,
  order in a tick, randomness, saves, Luau API changes; build order M1–M6;
  22 decisions and 7 open questions.
- `crates/sim/data/marks.toml` (DRAFT, read by no code): new columns
  `anchor`, `soften`, `fresh`, `overprint`; named material slots;
  `[settings]` area scaling, overflow, tile cap, cull contrast, κ floor;
  a `[crater]` section that names the impact knobs instead of copying them;
  `blowdown` and `avulsion` rows; the old `age_at_birth` param dropped.
- `crates/sim/data/materials.toml`: `impact_melt`, `breccia` (tint source).
- Example mod: `data/marks.toml` (`spore_scar`), knob `scar_min_fire_m`,
  a `core:fire.burned` hook in `rules/spores.luau` making the mark.
- `docs/data-schemas.md` §2.6: the hand list of kinds replaced by a
  pointer to the spec.
- Checked with `pwsh -File scripts/docs.ps1 -NoApi`: only the known
  missing `crates/sim-space/data/shells.toml` include fails; every
  include and cross-page anchor in the new page resolves. TOML files
  parse (Python `tomllib`).

## Measured (by hand from the knobs, no runs)

- At today's impact knobs (0.1/Myr ≥ 5 km, b = 2, ratio 15): ~560 craters
  ≥ 1 km per Myr planet-wide, ~160 on land; ≥ 20 km 1.4/Myr (Earth's
  estimate ~3/Myr, Grieve & Shoemaker 1994).
- Alive on land: ~190 (0.2 mm/yr erosion), ~770 (0.05), ~3,200 (0.012
  mm/yr). Crater budget 2,000.
- Memory: ≤ 1.6 MB of marks at Earth's radius, ≤ 16 MB at the 20,000 km
  knob maximum.

## Found (one source of truth)

- `app/src/input/interact.rs`: `CRATER_RATIO = 15.0` (known) and
  `RADIUS_KM = 6371.0` (a copy of Earth's radius, wrong on other worlds).
  Spec step M3 removes both.
- `impacts.rs` `apply_crater`: literal 3 radii and 0.375 blanket factor;
  `[crater] ejecta_radii` replaces them when wired.
- band0-spec §2.4 still lists kinds and params by hand; it should include
  the `kinds` anchor of `marks.toml` when next edited (not edited here, to
  keep this branch to the marks pages).

## Open

- The decisions and open questions below go to the roadmap when merged.
- The `[process.marks]` row in `schedule.toml` must come back in M2 (the
  port plan drops it in 0c).
- Proposed, not drafted: core `events.toml` rows (`core:impact` payload,
  `core:mark.born`, `core:mark.ended`, placeholder event kinds), the four
  `core:record_*` Rust fields, data-schemas §4.2's `Marks` type.

## Decisions for review

All are in the spec's §8 with choice, why and how to reverse; in short:

1. Anchor = host particle + plate-frame key; plate read from the host;
   subduction ends, collision folds. Reverse: plate id + position only.
2. Every crater ≥ 1 km is a mark; the impacts process samples down to it;
   smaller and folded craters are the stateless `crater_field`. Reverse:
   change `min_diameter_m`.
3. Craters ≥ 2 leaf edges are also dug into the sim. Reverse: dig all, or
   only above a fixed size.
4. Budgets are densities (area-scaled to Earth's radius): 4,096 total,
   2,000 craters. Reverse: `area_scaled = false`.
5. Overflow folds the least visible, not the oldest. Reverse: a new
   `oldest` order.
6. Ejecta and ray brightness: `fresh` half-life on the crater row (10⁵ yr
   at 1 bar, 10⁹ airless), replacing the impacts plan's
   `impacts.ejecta_fade_yr` knob. Reverse: a knob the row names.
7. Relief fade counts erosion and burial. Reverse: erosion only.
8. Profiles soften by diffusion (band 1's scarp rule, lunar κ floor).
   Reverse: `soften = "none"`.
9. Dug craters draw only the residual above the dig-scale low-pass.
   Reverse: subtract the sampled bowl at view time.
10. Sub-leaf crater lakes are drawn; dug ones are sim water. Reverse: a
    per-mark water stock.
11. No mark writes fields while alive (no albedo feedback). Reverse: a
    look-to-field binding.
12. No seafloor crater under water > 2 impactor diameters; marine craters
    between 0.1 and 2. Reverse: tune the ratios.
13. Impacts move to keyed draws (worlds change once). Reverse: keep the
    sequential stream.
14. The strike animation waits for the sim's crater; `CRATER_RATIO` and
    `RADIUS_KM` go. Reverse: read the knob snapshot.
15. Material slots are named. Reverse: positional lists.
16. New materials `impact_melt`, `breccia` (tint source). Reverse: reuse
    `fresh_basalt`, `talus`.
17. `blowdown` and `avulsion` drafted as rows. Reverse: remove them.
18. Four Rust fold fields `core:record_*`. Reverse: per-kind or one field.
19. Kinds can't declare field writes; feedback is the event maker's.
    Reverse: a `feeds` column.
20. `tile_cap` 8 per context tile by visibility. Reverse: no cap.
21. The example mod gets a mark kind and hook. Reverse: sketch in the spec.
22. Earthworks stay Rust-made. Reverse: make them in Luau from an event.

Open questions (spec §9): budget per planet or per land area; tsunami
deposits as marks; marks split by rifts; flood basalts and lava marks;
life reading marks (layer 4); a marks map mode; glow for fresh melt at
night.
