# 2026-12-20 cleanup-step: split `World::step_with` (cleanup item 5)

Branch `cleanup-step`, from master 2fdfe6e. Pure refactor.

## What changed

`World::step_with` (crates/sim/src/world/mod.rs) went from 458 lines to 81;
mod.rs from 2191 to 1815 lines. The processes moved to the new
`crates/sim/src/world/step.rs` (about 506 lines), one function each, with a
doc comment saying what it reads and writes. `step_with` keeps the tick's
frame: the refinement pass, the `lap` timing slots (`Timings`), the land mask
taken before the tick, the `StepOptions` gates, the `clim/all` and
`life/coast` profiling spans (they run to the end of the tick, as before),
the regolith update and its timing, and `route()`.

Functions in step.rs, in the order `step_with` calls them:

- `step_erosion` — stream power, deposition, dust, hillslope diffusion, threshold slopes (`opts.erosion`).
- (`update_regolith` stays a direct call in `step_with`; it already was a function.)
- `step_impacts` — impact arrivals from `rng` plus queued ones; craters, columns, life kills (`opts.impacts`).
- (`relax_isostasy` unchanged.)
- `step_tectonics` — plates, rock columns, crust events and relabels as changes, staggered plate dynamics and water cycle.
- `step_cryosphere` — ice when due.
- `step_global_boxes` — carbon cycle, sea level, impact dust veil (every tick).
- `step_gyres` — spread gyre solve.
- `step_climate` — direct or spread climate (phase A/B, seasons, tendency); returns `climate_direct`.
- `step_fertility` — soil fertility chunk when due.
- `step_life` — evolution when due, order changes.
- `step_coast` — coast chunk and tendencies (`opts.coast`).
- `step_data_fields` — fields.toml built-ins, tendencies, spreads.
- `push_coast_flips` — land/sea flips as changes.

Grouping: one function per scheduled process (the `Procs` handles), so G2
(glacial erosion) lands in `step_erosion`/`step_cryosphere` and rock hardness
in `step_erosion`/`step_tectonics` without touching the rest. Shared locals
(`tick`, `t_end`, `procs`, `timings`) are passed as arguments; `Procs` is
`Copy`; no buffers are cloned that were not before.

## Proof

`world_hash 5 <seed> 150 15`, fast profile, master exe vs branch exe (copies,
run three at a time): seeds 1, 2, 3 byte-identical output
(150 Myr hashes 2b2606642604305e, fcff1413a74eeacd, 0ab312989d192c91).

Step time: `bench 50 9 0` (release, the build skill's step bench), master
and branch exes alternated, 3 runs each, under `cargo-queue -Hold step`.
Measured levels only (6 and up are predicted from these):

| level | master ms/step (runs) | median | branch ms/step (runs) | median |
|---|---|---|---|---|
| 5 | 18.2, 18.8, 17.1 | 18.2 | 17.6, 18.1, 16.4 | 17.6 |
| 4 | 10.3, 12.2, 11.0 | 11.0 | 12.4, 12.4, 11.3 | 12.4 |

No change beyond noise: level 5 (the chosen one) is 3 % faster, level 4
(1638 cells, ~10 ms) 13 % slower; run-to-run spread is 10-20 %. The bench is
short (whole hold 4 s), so this only rules out a large change. A longer
`profile` example run would pin it down (open).

## Checks

- `fast-build`: ok.
- `lint`: no warnings in the changed files after fixing one doc-comment
  line in step.rs (a line starting `> 0` read as a block quote); the other
  warnings (e.g. `plate_soup` example) were there before.
- `ftest-all`: all ok, no failures (pulse included, passed first time).
- App tests (`test --profile fast -p app --features dev`): 130 passed, 1 ignored.

## Open

- Step time measured only with the short `bench`; a `profile` run on an
  aged world would give per-phase times.
- `update_regolith` (with its timing) could fold into an erosion group if
  G2 wants erosion+regolith as one unit; left as is to keep timing slots.

## Decisions for review

- `update_regolith` and `relax_isostasy` stay direct calls in `step_with`
  (they were already one function each); only inline blocks moved.
- `step_with` itself stays in mod.rs beside `tick`/`step`, so the public
  entry points are in one place; only the processes moved. To move it too,
  cut it into step.rs; nothing else changes.
