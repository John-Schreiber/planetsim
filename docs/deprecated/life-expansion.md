# Expanding evolution with the data tables and the Luau rules

> **Now (2026-12-05):** Done: all four steps and plates as data are in master. The leftovers are under DESIGN 3. See the [roadmap](../roadmap.md) for order and open decisions.

Branch `life` (worktree `.claude/worktrees/life`), started 2026-12-04
from master 81c6809 by planetsim-81. The owner asked: "use the new luau
rules and data to vastly expand the breadth and depth of evolution and
life". This builds DESIGN.md's "Planned: data-driven traits" and the
"Not now: the innovation tree" item of docs/deprecated/data-tables.md.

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

All four steps are committed on `life` (2026-12-04), one commit per step,
with the messages below.

### Checks

- **Step 1 is a pure refactor.** `cargo ex life -- 5 1 300` and
  `-- 5 2 300 life.start=1` gave the same output as master apart from
  wall-clock times.
- **Step 3 changes every seed** (allowed: see memory "changing worlds is
  OK"). Over 300 Myr, worlds discover 33–49 traits where master found
  14–20. Final biomass is 0–20 % above master on the same seed. With all new
  traits switched off (rarity 0), seeds land within seed noise of master:
  1.33 vs 1.24 on seed 3, 1.01 vs 0.94 on seed 1. The rest is lineages
  better fitted to where they live.
- Two tuning fixes came out of those runs:
  1. The new traits' rarity is about a third of the landmarks'.
     Otherwise 34 traits appeared by 60 Myr.
  2. Nitrogen fixation is weak (k = 0.12). At k = 0.45 it alone raised
     biomass by half.
  One rule change too: a channel acts only where its trait's gate holds,
  so a trait gained by transfer outside its niche does nothing.
- **Primordial worlds** oxygenate at times within master's spread
  (27–212 Myr on master; 45–124 Myr here over seeds 2–5).
- **Tests.** `tests/traits.rs` freezes the 24 named rows and checks that a
  world's own traits are refused, repriced, saved, loaded and given a
  page. `crates/rules` checks that `life.luau` makes rows the sim accepts
  unchanged, for 40 seeds, deterministically.
- The names fingerprint in `tests/roots.rs` was re-pinned: the new
  traits' themes steer names. It held with the first 24 alone.
- Snapshot FORMAT 18 → 19 (trait masks, generated rows,
  `Ledger::discoveries_paid`).
- See a world's own traits at work:
  `cargo run --profile fast -p rules --example world_life -- 5 1 300`.
  The `life` example now lists traits by share of living biomass.

### App check (2026-12-04 evening, `PLANETSIM_DEMO=1`)

- **Working on screen.** The Life panel reads "innovated 8 of 87": 81
  shipped traits plus 6 of the world's own. Discovery credits show as
  notices ("first hibernation: +20 credits").
- **Rerun at master's window size** (`PLANETSIM_WINDOW=1600x1000`, on
  planetsim-70's suggestion):
  - The field guide shows a full page: plate, appearance, traits, range,
    ecology and history.
  - The inspector lists the place and its species.
  - So the header-only panels at 1280×720 are the docks clipping at a
    small window. That's a layout matter outside this branch, worth
    noting for the owner.
  - One difference from master's run remains: when the guide opens at
    57 s, the inspector folds to its header. That's docking, which this
    branch doesn't touch.
- On the sim side, `tests/traits.rs::field_guide_pages_write_out` builds
  every page (indexes, all lineages, all traits, a world's own included).

### Not done
- **Not covered:** per-world variants of authored traits; the
  `on_extinction` and `on_merge` callbacks; axes other than body size;
  mergers.
- **Headless runs have no Luau,** so the sim examples and tests never get
  generated traits. The `world_life` example in `crates/rules` does.
- **Done since:**
  - Field-guide prose names later traits through a `phrase` column ("It
    has venom, a backbone and lungs."; at most six), and a world's own
    traits by name.
  - A world's own traits steer genus names through their theme
    (`View::own_themes`, `key_theme`). Names without such traits are
    unchanged: the roots fingerprint holds.

### Commit messages

Patch 01:

    Life: traits as data (traits.toml), 128-bit trait masks, effect channels

    The 24 innovations move from traits::TREE to crates/sim/data/traits.toml
    (with notes, formerly encyclopedia::TRAIT_NOTES). Trait sets are u128
    masks; a world can append generated rows (Evolution::generated, saved).
    Generic effect channels fold once per lineage per step (traits::Fold);
    with no channel in use every factor is 1, and seeds 1 (modern) and 2
    (primordial) reproduce master's histories exactly. New pressure signals
    dark, vent, dominance. Knob life.generated_price. Snapshot FORMAT 19.

Patch 02 (on top of 01):

    Life: 57 new traits built from channels, nine milestones

    Microbes (nitrogen fixation, sulfur and sulfate chemistry, endospores,
    glass and chalk shells), plants (root fungi, lichens, C4-like leaves,
    succulence, needles, bark, fire seeds, flowers, fruit, grass, toxins,
    kelp), animals (filter feeding, reefs, schooling, armour, backbones,
    lungs, eggs, fur, metamorphosis, venom, camouflage, migration, guts,
    parasites, immunity) and makers (castes, farming, metalwork, writing,
    medicine). A channel acts only where its trait's gate holds. Every
    seed's history changes.

Patch 03 (on top of 02):

    Life: each world grows its own traits (rules/life.luau), discovery credits

    rules.traits makes ~6 traits per new planet from the pressure x channel
    vocabulary, weighted by climate and starting biosphere; the sim checks
    them (traits::check_generated: adaptive, no hooks, paid for). Rules::
    generate calls Luau with a seeded ctx.random. rules.discovery pays for
    first appearances (Ledger::discoveries_paid). tests/traits.rs; rules
    test over 40 seeds; world_life example; docs.

Patch 04 (on top of 03):

    Life: field-guide wording for new traits; a world's own traits steer names

    traits.toml gains `phrase` (what a carrier "has"); the field guide
    lists up to six. names::View carries the themes of a world's own traits
    (own_themes, key_theme), so they lean genus names as shipped traits do.
    tests: every field-guide page writes out on a world with its own traits.

## Plates as data (2026-12-04, night)

Asked for: procedural plates for the new life, more body types ("a lot of
the 3 basic forms"), fun traits (radial symmetry, sessile, opposable
thumbs), feathers, feathered non-fliers, and life that is "not railroaded
to Earth … weird and unsettling".

- `sim::bodies`: frames (drawing routines with bounded parameters), plans
  (`data/bodies.toml`: kind, habitat, requires/any/lacks, form, weight,
  parameter ranges, marks) and mark rows (trait, optional `with` traits,
  `replaces`). One plan per genus by weighted rendezvous hashing, so a
  genus keeps its plan when other plans come and go. Frames carry no
  habitat: authored plans say where Earth-like forms live, a world's own
  need not.
- `plate.rs`: 29 frames build lists of drawing steps plus anatomy (head,
  tail, back, hands, tips, stem, ground); marks draw behind or in front;
  copies of the body (school, group, colony, young) reuse the same steps
  scaled. `Evolution::plate_as` draws with a given plan.
- `rules/bodies.luau` (`rules.bodies`): about six plans per new world, with
  narrow, often extreme parameter windows, any habitat, and mostly uncanny
  marks (`STRANGE` = 0.7); and a mark for each of the world's own traits.
  Checked by `bodies::check_plan` / `check_mark`; saved with the world
  (snapshot FORMAT 20).
- Six traits appended: `radial_body`, `sessile`, `tentacles`,
  `grasping_hands`, `opposable_thumbs`, `plumage` (feathers, needing
  fur-and-feathers, not flight).
- Checks: `plate::tests::every_frame_and_mark_draws`, rules test
  `shipped_world_bodies_pass_the_sim_checks` (deterministic, accepted,
  saved). `cargo ex plate_gallery -- [marks]` draws every plan;
  `world_plates` draws a real world's genera. Seeds 1, 3 and 5 at
  300–400 Myr used 18–19 of the 29 frames across about 235 genera, where
  every plate was one of three before.
