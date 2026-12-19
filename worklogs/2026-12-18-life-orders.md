# Life by orders (branch life-orders), 2026-12-18

Plan: `docs/life-orders-plan.md`. Unattended run, steps O0 to O4.

## Measures

`cargo ex life -- <level> <seed> <myr>` prints a `SAMENESS` block at 50, 200
and 500 Myr (`evolution/sameness.rs`, `Evolution::sameness`):

- kinds alive; orders (taxa at order rank) among them;
- ways of life: distinct (habitat, energy, tier, trait set), tier by the
  `tiers.toml` rule (producer, grazer, predator, apex by size) written in
  `sameness::tier_of` until O3 reads the file;
- near-copies: share of kinds with another living kind of the same trait
  set, habitat and energy and a thermal optimum within 5 K;
- range: share of the habitable regions of its medium (land > 5 % land,
  sea < 95 % land) a kind occupies: median, and share of kinds in more
  than half;
- species~: sum over kinds of the species estimate (1 per kind before O1);
- births per Myr by cause, deaths by cause, and the life step in ms
  (averaged over the window; noisy when other jobs share the machine).

**Level used: 4.** The life regions are level 4 (1,536) at any world level
from 4 up, so level 4 changes only the physics resolution under them. Seed 1
at level 5 gave the same picture as level 4 (table). All before/after
numbers use level 4.

## O0: today's model (baseline)

Level 4, seeds 1, 2, 3 (logs kept in the scratchpad, numbers copied here).

| seed | Myr | kinds | orders | ways | near-copies | species~ | range median | in >½ of regions |
|---|---|---|---|---|---|---|---|---|
| 1 | 50 | 230 | 38 | 62 | 77.4 % | 230 | 0.01 | 1.3 % |
| 1 | 200 | 240 | 37 | 89 | 73.8 % | 240 | 0.03 | 0.8 % |
| 1 | 500 | 240 | 35 | 92 | 67.9 % | 240 | 0.03 | 0.0 % |
| 2 | 50 | 231 | 39 | 69 | 79.7 % | 231 | 0.03 | 0.4 % |
| 2 | 200 | 239 | 34 | 118 | 60.3 % | 239 | 0.03 | 0.8 % |
| 2 | 500 | 239 | 37 | 111 | 61.1 % | 239 | 0.03 | 1.3 % |
| 3 | 50 | 238 | 24 | 86 | 73.1 % | 238 | 0.03 | 0.4 % |
| 3 | 200 | 240 | 31 | 98 | 72.5 % | 240 | 0.03 | 0.8 % |
| 3 | 500 | 240 | 32 | 92 | 65.4 % | 240 | 0.04 | 0.8 % |
| 1 (level 5) | 50 | 236 | 37 | 57 | 83.1 % | 236 | 0.03 | 1.3 % |
| 1 (level 5) | 200 | 239 | 40 | 90 | 72.0 % | 239 | 0.03 | 1.7 % |

Births per Myr, seed 1 (0–50 / 50–200 / 200–500 Myr): bud 4.0 / 0.0 / 0.0,
split 8.8 / 3.9 / 2.1, loss 0.24 / 0.18 / 0.09, innovation 3.9 / 2.5 / 1.6.
Deaths per Myr: 12.5 / 6.5 / 3.8. So the world sits at the 240 limit from
about 50 Myr on and only turns over: most births are pieces of broken
ranges (`split`), then innovations. Budding stops once the limit is hit.
The life step is 7–10 ms (seed 3: 16 ms in the first 50 Myr).
Near-copies are 60–80 % of all kinds, as the owner saw.

## What was built (all in `crates/sim/src/evolution/` unless noted)

- **O0** `sameness.rs`, `Counters`, the report in `examples/life.rs`.
- **O1** `Lineage` gains `rich`, `t_mean`, `t_sd` (f32 per region), `apart_myr`,
  `diverged_myr`. `bud` is gone: richness grows logistically towards a
  species-area cap (`rich_per_density * (density*area)^0.25`) at the old
  speciation rate; spread follows ln(richness); `t_mean` adapts locally at
  `adaptation * (floor + (spread/3 K)^2)`. Capacity reads the local mean and
  a tolerance widened by the spread (and pays the generalist cost for it).
  Dispersal and plate riding mix statistics by mass; founders carry part
  (`founder_richness`, `founder_spread`). Richness above what the current
  density holds is cut at once (bottlenecks cost species), regrowth takes
  Myr. FORMAT 42 to 43; world hash includes richness.
- **O2** births of kinds: key innovations (as before; one that would found a
  copy of a living kind within 5 K joins it instead: `merge_dt_k`),
  isolation (range in pieces for 20 Myr and a piece 6 K away in optimum),
  divergence (part of a range 8 K or 2.5 spreads away for 10 Myr), player
  and seed. Smaller trait losses change the kind itself; only a return to
  the sea founds a daughter. Kinds that become copies and touch merge
  (`merge_copies`). Innovation chance scales with species^0.3.
- **O3** `src/realms.rs` reads `realms.toml` and `tiers.toml`
  (`tests/realms.rs` lists the closed realms: shore, fresh_water, ice,
  brine, subsurface, for lack of their fields). Per region and kind a
  (realm, tier) group; groups over `slots_base * slots_scale` press the
  others harder (`slot_harshness`); different ways of life share less
  (`way_floor`, `way_of_life_k`); a tier opens for new kinds when the one
  below holds `opens_after` of its potential (`tier_open`).
- **O4 (sim side only)** `species.rs`: `species_in`, `species_draw` (stateless,
  by kind, region, rank, world naming seed); `LifeTotals.ways/species`;
  income pays `ln(1 + ways)` (`rules/credits.luau`, `rules::World.ways`);
  `InspectedSpecies` gains order name, species here and three drawn names.
  **Not done:** the app's LIFE panel, tree, field guide and event text still
  speak of lineages; the app only compiles against the new fields.

## Results (level 4, final defaults: `slots_scale` 0.7)

Same seeds and times as O0. Baseline in brackets.

| seed | Myr | kinds | orders | ways | near-copies | species~ | alive T / O2 / biomass |
|---|---|---|---|---|---|---|---|
| 1 | 50 | 15 [230] | 7 [38] | 13 [62] | 0.0 % [77] | 140 | |
| 1 | 200 | 107 [240] | 39 [37] | 89 [89] | 7.5 % [74] | 601 | 13.3 C / 0.254 / 0.94 [13.9 / 0.226 / 1.23] |
| 1 | 500 | 189 [240] | 75 [35] | 164 [92] | 8.5 % [68] | 1034 | 14.1 / 0.351 / 1.11 [12.7 / 0.298 / 1.65] |
| 2 | 50 | 19 [231] | 8 [39] | 16 [69] | 0.0 % [80] | 155 | |
| 2 | 200 | 153 [239] | 51 [34] | 140 [118] | 0.0 % [60] | 846 | 12.0 / 0.290 / 1.33 [12.3 / 0.309 / 1.79] |
| 2 | 500 | 235 [239] | 93 [37] | 229 [111] | 0.0 % [61] | 1377 | 13.0 / 0.379 / 4.15 [14.2 / 0.395 / 3.14] |
| 3 | 50 | 30 [238] | 8 [24] | 25 [86] | 13.3 % [73] | 241 | |
| 3 | 200 | 148 [240] | 42 [31] | 121 [98] | 5.4 % [73] | 846 | 15.8 / 0.314 / 1.44 [15.8 / 0.313 / 1.52] |
| 3 | 500 | 238 [240] | 74 [32] | 215 [92] | 3.4 % [65] | 1440 | 15.0 / 0.360 / 3.83 [15.8 / 0.347 / 2.08] |

Same seed twice (seed 1, 200 Myr, two processes): identical rows
(biomass 0.8888, alive 143, 38 traits found at that setting).

### Against "How we know it worked" (200 and 500 Myr, seeds 1 to 3)

- near-copies under 10 %: **met** (0 to 8.5 %; 50 Myr seed 3 is 13 %, not a
  judged time).
- distinct ways of life no fewer than today: **met** at 500 Myr on all
  seeds, and at 200 Myr (89 = 89, 140, 121). With the slot scale at 0.4 it
  was missed at 200 Myr on seeds 1 and 3 (40 and 81 vs 89 and 98) and
  alive stayed lower: the knob trades one target against the other.
- alive: tens, well below the limit, never stuck: **missed**. 107 to 153 at
  200 Myr is "well below" but seeds 2 and 3 reach 235 and 238 of 240 at
  500 Myr: stuck near the limit (1,300 to 1,400 species). Seed 1 is 189.
  `slots_scale` 0.4 holds seed 2 at 142 but cuts ways of life below the
  baseline early. Not solved; the limit still binds late.
- producers outweigh consumers, tiers bottom up: only checked by the tier-gating
  unit test and the founders; not measured per realm.
- biomass, oxygen, temperature: temperature within about 1 K of the baseline;
  O2 0.25 to 0.38 vs 0.23 to 0.40; biomass 0.9 to 1.4 at 200 Myr (baseline
  1.2 to 1.8) but 1.1 to 4.2 at 500 Myr (baseline 1.7 to 3.1): seeds 2 and 3
  have more life on land (land biomass 0.5 to 0.6 vs 0.2). Untuned world.
- life step: see below.
- same seed, same world: **met** on seed 1 (above); the determinism tests
  are in the final test run.
- Pace: with fewer kinds early, the first 50 Myr are slow (13 to 30 kinds vs
  230); milestones come later than before (first spores and seeds about 137
  Myr vs 32 on seed 1 in an earlier trial). `innovation_species_exp` is the
  knob. The milestones "a hundred lineages" and "a thousand lineages" count
  kinds, so they move; they should count species (not done).

### Life step time

Held queue, level 4 seed 1, 200 Myr, one process at a time: life step
**6.41 ms before, 4.90 ms after** (whole run 31.5 s vs 28.9 s). In parallel
500 Myr runs at 190 to 240 kinds it was 9 to 12 ms vs the baseline's 7 to 10
ms, so late in rich worlds it is about the same, not faster.

### Tests and lint

`ftest-all` equivalent (`cargo test --no-fail-fast` over sim-core, sim-space,
sim, sim-lore, rules, companion, checker): no failures. App tests: 98 pass.
Lint: remaining warnings are in files I did not change (`sim-space`
transfer.rs, `shocks.rs`, `speciation.rs` index loops that predate this work)
and one index loop in `ride_plates` kept from before. An earlier run of
`pulse` failed on timing (p99/median 1.78) while other jobs were running; it
passed in the final run. I did not check it on a clean baseline.

## Decisions for review

- **Family-rank gains change the kind in place** (plan O2.1), the mirror of
  `lose_in_place`. traits.toml has 87 traits (5 class, 19 order, 63 family;
  family is the default). Class and order gains, and anything changing habitat
  or energy, still found a kind. (An earlier note here said 24 of 25 traits
  founded an order; wrong.) Reverse: drop the `gain_in_place` branch in
  `found_with`.
- **Smaller trait losses are in place**; only a return to the sea founds a
  daughter. Reverse: drop the `!back` branch in `found_without`.
- **`bud` removed**, `counters.bud` stays 0 for the report's comparison.
- **Merging copies** (`merge_copies`) and **joining a twin** (`found_with`) are
  my additions to the plan: without them near-copies stayed at 15 to 25 %
  (in-place transfer and loss made kinds identical). Knob `merge_dt_k`;
  set it to 0 to switch both off.
- **`slots_scale` 0.7**: 1.0 left seeds at the 240 limit from 200 Myr; 0.4
  kept seed 2 at 142 but cut ways of life below the baseline early. 0.7
  met ways of life and still hit the limit late on two seeds. Those runs
  were before family-rank gains went in place; since then neither 0.7 nor
  1.0 reaches the limit (follow-up round below).
- **Slots per region, variety = 1**: `varied_by` is not read and energy
  reaching a tier is not used; slots are `slots_base * slots_scale` per
  (realm, tier) per region. Side tiers (decomposers, parasites) are always
  open. Realm of a kind in a region: air if it can fly, else the most
  specific one that admits it.
- **Realm fields**: `water_depth`, `elevation_above_sea`,
  `hydrothermal_flux` (the region's vent value, not the file's units),
  `temperature`; five realms stay closed (tests/realms.rs).
- **Innovation pace**: chance scales with species^0.3 (`innovation_species_exp`)
  so fewer kinds do not stall the world; early game is still slower than
  before. Milestones "a hundred" and "a thousand" now count
  species alive.
- **Credits** pay `ln(1 + ways)` (about the same at 200 ways). `alive` is
  kept in the rules table.
- **Not done**: `Lineage` not renamed to `Order`.
- One commit holds O0 to O4 sim code; the worklog and credits are separate.


## Follow-up round: in-place gains, new targets, realms, pace, app

Plan targets changed by the coordinator (reason in the plan): distinct orders
not below the O0 baseline; at least 90 % of kinds with a way of life of their
own; alive tens up to ~120, not at the limit at 500 Myr. Old `ways` is still
reported: V0 at 500 Myr 90 / 118 / 106 (baseline 92 / 111 / 92).

| 500 Myr, seeds 1/2/3 | V0 (defaults) |
|---|---|
| kinds | 106 / 137 / 117 |
| orders | 60 / 87 / 68 (baseline 35 / 37 / 32: met) |
| own way of life | 74-82 % (target 90 %: MISSED) |
| near-copies | 9.4 / 4.4 / 1.7 % |

At 200 Myr kinds 56 / 66 / 40, orders 28 / 41 / 17 (baseline 37 / 34 / 31):
orders at 200 Myr miss on seeds 1 and 3. Seed 2 alive (137) is a little over ~120.

Variants (500 Myr): V1 `slots_scale` 1.0: 114-145 kinds, 70-95 orders, own way
72-79 %, not much different. V2 `merge_dt`=0: own way 54-63 %, near-copies
10-24 %, so the twin rule and `merge_copies` are still needed. V3 merge_dt 12:
fewer orders (54-63). V4 slower isolation/divergence: 60/82/105 kinds, own way
76-92 % (only seed 3 reaches 90) but fewer orders on seeds 1-2. Kept V0.

Realms: `realm_of` prefers air (no bounds) then the most specific; deep_sea is
inside sunlit_sea by bounds so it is rarely chosen. The grazer tier never
appears (all consumers carry predation). Tier first alive: producer, predator
0 Myr; decomposer 77-144 Myr; parasite 183-387 Myr (seeds 2, 3); apex 356 Myr
(seed 1). Full per-realm lines are in the `life` example SAMENESS report.

Pace (Myr, baseline -> now): photosynthesis, oxygen, many-celled, land 0 -> 0
(starting biosphere has them). Forests: never / 11 / 21 -> never / 81.5 / 118.5.
Fliers: 10.3 / 16.9 / 22.7 -> 36.0 / 35.5 / 43.9. Tool users: 405 / 280 / 116
-> none / none / 359. Slower, as the coordinator accepted for the early game.

App: PLACE panel (rules/ui.luau), LIFE panel, field guide, events and the
Species milestones speak of orders with species counts; drawn species are named
in the field guide (uses `EvolutionParams::default()`). Milestone titles are
now "a hundred / a thousand species alive at once". `Lineage` not renamed.
`docs/data-schemas.md` has `ways`; the DRAFT notes in realms/tiers.toml now
name the fields read and not read. `PLANETSIM_DEMO=ui` picture checked: PLACE
reads "8 species in 6 orders here ... (click an order ...)".

## Merge checks (2026-12-19)

On 426cd02: lint exit 0, 98 app tests pass, all non-app suites pass except
`tests/pulse.rs`, which failed in both full runs (the second on step-cost
spread, p99/median 1.62, limit 1.50; the first run's message was not kept) and
passed twice on its own. Measured with the queue held, level 6, 360 steps,
three runs each, alternating: master 1.31 / 1.32 / 1.32, this branch
1.31 / 1.35 / 1.33; median step 48.3–48.7 ms on master, 46.3–47.3 ms here.
So the failures came from other builds and tests running at the same time.
Open: the test judges wall-clock time inside `ftest-all`, so it can fail on
a busy machine; its spread check belongs in a held run.
