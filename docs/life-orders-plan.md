# Life by orders: fewer, more distinct kinds

*Status: O0 to O3 built and O4 sim side done on branch `life-orders` (see worklogs/2026-12-18-life-orders.md for results, missed targets and what is left); original text: in progress, branch `life-orders` (owner, 2026-12-18: make the
life sim "less granular and samey"). It builds
[growth directions §1h](growth-directions.md#1-life-with-stakes), which the
replan had in layer 4. This page says what is built now, in which steps, and
what waits.*

## The problem

Each `Lineage` (`crates/sim/src/evolution/types.rs`) is a species, with up
to `life.max_lineages` (240) alive. New ones come from five places:

| Where (`evolution/speciation.rs`) | What it makes today |
|---|---|
| `bud` | a near-copy of its parent, at 0.08 per Myr: most of the crowd |
| `split_ranges` | a near-copy for each piece of a broken range |
| `lose` | a near-copy without one trait |
| `innovate` | a real novelty: one new trait, founding an order, family or genus |
| `player.rs`, `seed` | the player's and the starting kinds |

`shared_resource` is 0.85, so any two kinds of one habitat and energy source
share most of their resource whatever else they do. Nothing limits how many
similar kinds coexist, and income pays `ln(1 + alive)` for the crowd.

## The target

- **The unit of simulation is an order:** something that looks or lives
  differently from its relatives. Tens alive, perhaps a hundred or more on a
  rich planet, not 240 near-copies.
- **Below the order, statistics per region:** species richness, and the mean
  and spread of the thermal optimum.
- **Species are drawn on demand** from those statistics, the same ones each
  time for the same place.
- **Realms and tiers** limit how many orders share a way of life.

Evolution stays procedural and may be weird. Nothing here steers it towards
Earth's history.

## Steps

Each step ends with a build that runs, tests and lint passing, the measures
below for seeds 1, 2 and 3, and a signed commit.

### O0. Measure first

Add a `sameness` report to `cargo ex life`, kept as a tool:

- kinds alive, and how many distinct orders they belong to;
- **distinct ways of life:** the number of different (habitat, energy, tier,
  trait set) combinations alive;
- **near-copies:** the share of kinds whose nearest living relative has the
  same trait set, habitat and energy, with a thermal optimum within 5 K;
- the share of regions each kind lives in (median, and the share of kinds in
  more than half of the habitable regions): the generalist question;
- births and deaths per Myr, by cause, and the life step's time.

Run it on today's model at 50, 200 and 500 Myr. Those numbers go in the
worklog and are what O1 to O3 are judged against.

### O1. Variation inside a kind

- Per region, next to `pop`: `richness` (species, a real number ≥ 1 where
  it lives), `t_mean` (local thermal optimum) and `t_spread`. Use `f32`
  vectors, like `pop`.
- `bud` no longer makes a kind. Its rate raises `richness` where the kind
  lives, levelling off with the region's size and productivity
  (species–area, exponent about 0.25 on Earth), and widens `t_spread`.
- `adapt` moves `t_mean` per region towards the local temperature, at a rate
  proportional to the spread squared (the breeder's equation). So one order
  can live from the tropics to the cold, as orders do, without becoming a
  generalist everywhere at once.
- Dispersal, riding the plates and long jumps mix the statistics by biomass,
  and arriving founders carry only part of the richness and spread.
- A crash in `pop` cuts richness and spread. Recovery takes Myr. This is
  what gives bottlenecks a cost.
- `capacity` and `overlap` read the local values. `t_tol` stays the
  tolerance of one species.

### O2. When a new order is born

Only three ways, besides the player and the start:

1. **A key innovation** whose trait founds an order or class
   (`founds` in `traits.toml`). Smaller gains and losses change the
   kind itself, or split it when only part of its range gains them and that
   part is big enough to last.
2. **Isolation:** a piece of a broken range becomes its own order only after
   it has been apart for long enough to have drifted far, measured by the
   distance in thermal optimum, water need, size and body form. Pieces that
   meet again earlier merge.
3. **Divergence within a range:** the local statistics of two parts differ
   by more than the kind's own spread can hold.

Thresholds are knobs. Between births a kind stays much the same while its
statistics wander, which is punctuated equilibrium.

### O3. Realms, tiers and exclusion

- Read `realms.toml` and `tiers.toml` (today drafts no code reads). Use only
  the realms whose fields exist; a realm with a missing field stays closed,
  and a test lists which ones.
- `Habitat` (sea, land) stays, since the climate and geology read it. A
  realm narrows it.
- A tier opens when the tier below holds its `opens_after` share.
- Slots per realm, tier and province come from the energy reaching the tier
  and the variety of the realm. Over its slots, competition gets harsher for
  the kinds that overlap most. Slots never kill a kind outright.
- Overlap counts the way of life as well as temperature, so kinds that differ
  can coexist and copies can't.
- `life.max_lineages` becomes a safety limit that rarely binds; the test
  fails if it does on the three seeds.

### O4. What the player sees

- The LIFE panel, tree, field guide and events speak of orders, with species
  as a count ("about 340 species").
- Representative species are drawn on demand from (order, region, rank, world
  seed), named by the namer in `sim`. Nothing about them is stored.
- `credits.luau` pays for filled ways of life, not for `ln(1 + alive)`.
  About the same income on a lush planet, so the pace of play stays.

### Later

Trophic cascades tuned for play, provinces as the player's map layer, notable
species kept by name, adopted clades, and procedural evolution phases 2–4
([procedural evolution](deprecated/procedural-evolution.md)).

## How we know it worked

On seeds 1, 2 and 3 at 200 and 500 Myr, compared with O0:

- near-copies: under 10 % of kinds;
- distinct orders: no fewer than today (O0 baseline), and at least 90 % of
  kinds with a way of life of their own (no other kind with the same habitat,
  energy, tier and trait set). *Changed 2026-12-18 by the plan's author, not
  because a run missed it:* the first target was "distinct ways of life: no
  fewer than today", but O2 puts the variation inside the order (family-rank
  gains change the kind in place), so distinct trait sets must drop. The
  `ways` number is still reported next to the new ones;
- alive: tens, up to roughly 120, well below the limit, and never stuck at it
  at 500 Myr on any of the three seeds;
- producers outweigh consumers in each realm, and tiers appear bottom up;
- biomass, oxygen and temperature stay physically sensible. They may differ
  from today's: the world is untuned, and tuning is a later step;
- the life step takes no longer than today;
- the same seed gives the same world, run twice and on any thread count.

## Rules for the work

- Physical sense over matching the baseline. Fixture bands are hints.
- New thresholds are knobs in `crates/sim/data/knobs/life.toml`, with the
  source or the word TUNE.
- `dmath` functions in anything that steps the world.
- Saves from before may stop loading: raise `FORMAT` and say so.
- Keep the type name `Lineage` until O3 works. Renaming it to `Order` touches
  about 25 files and goes in its own commit, with no other change in it.
- Where the plan and the code disagree, choose the simpler thing that meets
  the target, and write it under "Decisions for review" in the worklog.
