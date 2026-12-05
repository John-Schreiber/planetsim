# Expanding evolution with the data tables and the Luau rules

Branch `life` (worktree `.claude/worktrees/life`), started 2026-12-04
from master 81c6809 by planetsim-81. The owner asked: "use the new luau
rules and data to vastly expand the breadth and depth of evolution and
life". This builds DESIGN.md's "Planned: data-driven traits" and the
"Not now: the innovation tree" item of docs/data-tables.md.

## Plan

1. **Traits as data** (`crates/sim/data/traits.toml`). The 24 innovations
   leave `traits::TREE` for a TOML table, loaded once like the other data
   tables. Trait sets become 128-bit masks (`traits::Mask`). Worlds can
   append generated rows (`Evolution::generated`, saved with the world).
   No behaviour change.
2. **Channels.** Generic effects in the table (capacity, optionally
   scaled by a regional signal; cold/heat tolerance; predation; hunting;
   disease; niche overlap; speciation; fire loss; photorespiration; size
   cap; and footprints: weathering, bioturbation, carbonate, cover,
   albedo, methane). They are folded once per lineage per step
   (`traits::Fold`), so the per-region code only multiplies. New pressure
   signals: dark, vent, dominance.
3. **Breadth.** Around 45 new authored traits built from channels only,
   with no new Rust per trait.
4. **Luau.** `rules/life.luau` generates a handful of traits per world
   from the pressure × channel vocabulary. The sim checks each one: it
   must relieve the pressure that makes it appear, may not use hooks or
   change habitat or energy, and must pay upkeep for what it gives
   (`traits::check_generated`, knob `life.generated_price`). A
   `rules.discovery` callback pays credits for each first discovery.

## Status

- Step 1 done (patch `docs/patches/life-01-traits-as-data.patch`).
  Checked: `cargo ex life -- 5 1 300` and `-- 5 2 300 life.start=1` give
  output identical to master's except for wall-clock times; all sim tests
  pass. Snapshot FORMAT 18 → 19.
  The channel plumbing (step 2) is in the same patch, but no shipped trait
  uses a channel yet, so every factor is exactly 1.

Intended commit message for patch 01:

    Life: traits as data (traits.toml), 128-bit trait masks, effect channels

    The 24 innovations move from traits::TREE to crates/sim/data/traits.toml
    (with notes, formerly encyclopedia::TRAIT_NOTES). Trait sets are u128
    masks; a world can append generated rows (Evolution::generated, saved).
    Generic effect channels fold once per lineage per step (traits::Fold);
    with no channel in use every factor is 1, and seeds 1 (modern) and 2
    (primordial) reproduce master's histories exactly. New pressure signals
    dark, vent, dominance. Knob life.generated_price. Snapshot FORMAT 19.
