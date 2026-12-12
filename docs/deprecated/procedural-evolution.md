# Procedural evolution

> **Now (2026-12-05):** Partly done: phase 1 is in master (1817f0c, 2fccf25). Phases 2–4 are queued under DESIGN 3. See the [roadmap](../roadmap.md) for order and open decisions.

The owner, 2026-12-04: "I want evolution to be fully procedural"; "rules
should make sense, but not be too limiting"; it should "allow combinations
that make sense by the rules and the sim, but don't/didn't happen on
Earth"; "evolution is not railroaded to earth, I want weird and
unsettling".

Decided with the owner (same evening):

- **Earth's list stays**, and procedural material is added on top, much
  more of it than the six traits a world gets today.
- **Bodies are assembled from parts** (symmetry, segments, limbs, heads,
  eyes, mouths) built from a lineage's traits, not only picked from the 29
  frames, which become presets.
- **Headless runs load the rules** (examples in `crates/rules`); the sim
  keeps the authored table so it still builds and tests alone.

## What railroads evolution today

1. **Prerequisites copy Earth's order.** `requires` names exact traits: tool
   use needs a backbone-line history; fire needs tool use. A tentacled sea
   animal can never use tools, though nothing in the sim forbids it.
2. **Earth's list is the vocabulary.** Worlds add only six traits each,
   built from Earth's pressures and channels.
3. **Bodies are Earth's.** Plans name Earth forms; marks are Earth parts.

## Phases

### 1. Capabilities instead of lineage order

A trait can `provide` capability tags (`manipulator`, `skeleton`, `sensor`,
`lung`, `cognition`, …) and `need` them: each need is met by *any* trait
providing it, or by the trait of that slug. Earth's rows keep their
`requires` where the dependence is physical (oxygenic needs photosynthesis)
and trade the historical ones for needs (tool use needs a manipulator and
cognition, not a backbone line). A world's own traits may provide tags, so
a world can reach tools through tentacles, or large bodies through a
hydrostatic skeleton.

Checks: needs resolve against the whole table, including a world's own
rows; every trait stays reachable; a generated trait may provide tags but
not the physics hooks (oxygenic, rooted, fire).

### 2. Much more per world

`rules/life.luau` grows a grammar of body parts and habits (skeleton,
covering, locomotion, senses, feeding, defence, reproduction, social), each
with channels and tags, and makes 20–30 traits per world, some of them
alternatives to Earth's (a world's own manipulator, skeleton, sense).
Same checks as now (`traits::check_generated`): adaptive, paid for, no
hooks.

### 3. Bodies from parts

A lineage's anatomy (symmetry, segment count, limb count and kind, heads,
eye count and placement, mouth placement, covering) is derived from its
traits' tags and its form, per genus. `data/anatomy.toml` maps tags to
parts; a world's rules add parts of their own. A general renderer draws
the anatomy; the 29 frames remain as presets that plans can still pick.

### 4. Headless with rules

Examples and tests that need a world's procedural life move to
`crates/rules` (as `world_life` and `world_plates` already have).

## Status

- Phase 1: done on branch `life`. The capabilities are data,
  `crates/sim/data/capabilities.toml` (note, plate marks, and how a world
  grows its own), read by the sim and given to both scripts as
  `ctx.capabilities`. Rows in `crates/sim/data/traits.toml` say `provides`
  and `needs`, and a need is
  met by any trait providing the tag (no "or by slug" form, and no
  cognition tag yet). Tool use needs a manipulator, which tentacles,
  grasping hands or an exoskeleton give; schooling and nocturnality need a
  sensor; grinding teeth need a skeleton. Each world's `rules/life.luau`
  makes some traits of its own that provide one (about a third of them),
  and `rules/bodies.luau` gives those one of its marks. A test in
  `crates/rules` fails if the rules leave a capability out. The
  generated-names fingerprint in `crates/sim/tests/roots.rs` was re-pinned.
