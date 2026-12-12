# Starting biospheres

> **Now (2026-12-05):** Done: reference page. Starts are chosen by scenario (DESIGN 26, 5267f89). See the [roadmap](roadmap.md) for order and open decisions.

A starting biosphere is the life a new planet begins with: a list of
**founder lineages** that `Evolution::seed` plants when the world is made.
From there, evolution takes over (DESIGN.md, "Evolution: fast, weird,
unpredictable"). A biosphere only sets the start. Nothing holds life to it
afterwards.

Status (2026-12-05): built. The list moved from Rust into data in step G
of the data-tables plan ([Data tables](deprecated/data-tables.md)). **Decided the
same day: choosing a start moves into scenarios**; see "Folding into
scenarios" at the end. Until that's built, this page describes the code as
it is.

## Where it lives

| What | Where |
|---|---|
| The list (one source of truth) | `crates/sim/data/biospheres.toml` |
| Loading and lookup | `crates/sim/src/biospheres.rs`: `biospheres()`, `by_start(start)`, `parse` |
| Planting the founders | `Evolution::seed` in `crates/sim/src/evolution.rs` |
| Tests | `crates/sim/tests/biospheres.rs`: the order is frozen, the founders match the old Rust, bad files are refused with a reason |
| Data folder notes | `crates/sim/data/README.md` |

## The shipped biospheres

This is the data file itself, so it can't drift from the docs:

```toml
{{#include ../crates/sim/data/biospheres.toml}}
```

Each founder gives:
- a **habitat**: `sea` or `land`;
- an **energy** source: `chemo` (vent chemistry), `photo` (sunlight) or
  `hetero` (eating others);
- **innovations**, as slugs from `traits.toml`, turned into the trait
  bitmask on load;
- **t_opt**, the optimum temperature in °C.

Everything else about a founder is the same for all of them and set in
`seed`: temperature tolerance 12 °C, water need and dispersal 1, a random
`form`, body size (unicellular unless the founder is multicellular), and a
generated genus and binomial name.

## How a planet gets one

- **Only a scenario chooses one** (since 2026-12-05, below). The manifest
  names it by key:

  ```toml
  [life]
  biosphere = "primordial"   # any key in biospheres.toml
  ```

  A manifest without `[life]` gets the file's first biosphere. An unknown
  key is refused with the list of keys. Generated starts are scenarios too
  (`scenarios/generated-*`, no field files), and a bare `app LEVEL SEED`
  opens `generated-modern` at that level and seed.
- **In the viewer**, the scenario menu (F3) lists every start. The world
  panel shows the current one ("biosphere: … start").
- **Saves and snapshots** store the key in `params.evolution.biosphere`.
  `biospheres::DEFAULT` is what `Params::default` uses (examples, tests).

## What seeding does

For each founder, in file order (each draws from the world's random
stream, so order matters):
1. Make the lineage and give it a genus and a binomial name.
2. Count its innovations as discovered and record their origins.
3. Fill every region to that lineage's carrying capacity, as if it were
   alone.

Then ten rounds of ecology let the founders compete and settle. The
milestones the start already passed are marked: first life, and one for
each innovation the founders carry. A modern start therefore doesn't
replay "first photosynthesis".

## What else a start implies

Some consequences are mechanism, not data, so they stay in Rust:
- **Primordial air:** a primordial scenario sets its own `"planet.o2" = 0`
  knob (`scenarios/generated-primordial`, `earth-primordial`). Vent
  microbes live in anoxic air; oxygen then rises only if life evolves
  oxygenic photosynthesis. No Rust code tests for a biosphere any more.
- **Credits:** income comes from the living biosphere (`rules/credits.luau`,
  DESIGN.md "Credits"): biomass times diversity. A lifeless world earns
  nothing per Myr, only milestone rewards.

## What reads it

The Luau rules see the start's **key** as `ctx.world.biosphere` (from
`params.evolution.biosphere` in `World::life_context`):
- `rules/life.luau`: a world that doesn't start `"modern"` gets mostly
  microbial traits, so plants and animals may never come.
- `rules/bodies.luau`: a modern start weights animal and producer plates
  higher, an early start microbes.

## Adding a biosphere

1. Add a `[[biosphere]]` block to `biospheres.toml`. Scenarios name it by
   key, so its place in the file only matters for the first one (the
   default when a manifest has no `[life]`). Reordering founders within a
   biosphere changes every world started with it.
2. Give it a unique `key`, an `about` line, and its founders, using
   innovation slugs that exist in `traits.toml` (load fails with the
   biosphere, founder and slug otherwise).
3. Run `cargo ftest --test biospheres` through the build queue.
4. Give it a scenario (`scenarios/generated-<key>/scenario.toml`, with the
   knobs its air needs) so players can choose it from the menu.

## Known copies (fixed 2026-12-05, branch `scenario-menu`)

`LifeStart`, the `life.start` knob, the `% 3` cycling, the L key and the
`start == 1` air are gone; scenarios name keys and `biospheres.toml` is
the one list. What is left: `biospheres::DEFAULT` names `"modern"` for
`Params::default` (a test checks the key exists), `simthread.rs` names the
default scenario folder `generated-modern`, and the Luau rules compare
`ctx.world.biosphere` with `"modern"`. A new biosphere needs only the data
file and, to be chosen, a scenario.

## Folding into scenarios (decided 2026-12-05)

The owner asked whether biospheres and scenarios are redundant. They
overlap in one place: **choosing a start**. Today there are two ways, the
`life.start` knob with the `L` key, and a scenario's `[life] start` with
F3. The founder sets themselves aren't redundant, because scenarios name
them. Decision:

- **A scenario is the only way to choose a start.** A scenario says where
  the planet comes from: Earth field files, as today, or **generated**
  from a level and seed with no field files. It also gives its knobs and
  `[life] biosphere = "<key>"` from `biospheres.toml`.
- **Generated starts become scenarios** in `scenarios/`, e.g.
  `generated-lifeless`, `generated-primordial` and `generated-modern`,
  with descriptions. A bare `cargo fast -- LEVEL SEED` loads the default
  generated scenario at that level and seed.
- **`biospheres.toml` stays** as the library of founder sets that scenarios
  pick by key. The `life.start` knob, the `LifeStart` enum and its
  `"none"` alias, the `L` key and the hand-written lists under "Known
  copies to fix" all go. Primordial air becomes a mechanism keyed by the
  biosphere key, or simply the scenario's own `o2` knob.
- **The scenario menu** (DESIGN item 26) lists generated and Earth
  scenarios together. Loading one asks to confirm, because no key may throw
  the running world away (DESIGN item 26, "no key throws the world away").
- **Saves:** older saves store the `life.start` index. Loading one maps the
  index to the biosphere key (0 lifeless, 1 primordial, 2 modern), so old
  saves keep working.

Assigned to the feature track (planetsim-6e) as part of item 26, because
it touches the same files (`scenario.rs`, `simthread.rs`, the knobs and the
menu).
