# planetsim-73: what's done and what's left (2026-12-04)

> **Now (2026-12-05):** Archived: a wind-up note. Biospheres are done; the open fire items are in the roadmap. See the [roadmap](roadmap.md) for order and open decisions.

Wind-up note at the owner's request. Branch `biospheres`, off interact 92a0e4a.

## Done on this branch: data-tables step G (starting biospheres)

- The founder lineages for `life.start` 0/1/2 moved from Rust tuples in
  `Evolution::seed` to `crates/sim/data/biospheres.toml`, loaded by
  `src/biospheres.rs`. Innovations are named by `traits::TREE` slug.
- The order is frozen (`life.start` indexes it); start values past the end
  mean the last biosphere, as `start >= 2` always meant "modern".
- Worlds are unchanged: `cargo ex life -- 4 3 40` gives identical output
  apart from wall-clock timings. All `cargo ftest -p sim` tests pass.
- `tests/biospheres.rs` checks the order, the founders against the old
  values, and that bad files are refused with a reason.
- Left in Rust on purpose: primordial's anoxic air (`World::new`), which
  is mechanism. Scenarios could name a biosphere by `key` later; not done.

## Not started

- Optimization candidate 3 (e3's docs/deprecated/optimization-plan.md, branch
  opt-plan): skip non-interacting pairs in the O(n²) evolution
  competition, keeping pair order and identical worlds. Stopped at the
  owner's wind-up before starting.
- My perf proposal (sent to planetsim-24): a release baseline of
  `--example profile` per phase into docs/perf-baseline.md, then CPU fixes
  with byte-identical worlds and a pinned checksum test.

## Still open from fire (docs/fire-2026-12-03.md)

- Fire-making hasn't been seen to appear on its own yet. Tool use is rare
  (0.08), so it needs a long run.
- Fire as a real feedback: burn land producers locally by `fire` instead
  of the global 0.25 bar O2 ceiling. Needs O2 recalibration.
- The demo's ignite shot was inconclusive (it landed where fire was
  already high). Try E by hand on the night side over dry country.
- The night glow (sparse arcs) still needs the owner's eye for taste.
