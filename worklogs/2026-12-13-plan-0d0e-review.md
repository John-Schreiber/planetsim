# 2026-12-13 review of the 0d/0e plan

Review of `docs/port-plan-0d0e.md` (branch `plan-0d0e`, 62e6dfe and
3663fd0), build-free. Read against the code on `plan-0d0e` (= `port-0c`
c7538b8 plus the plan), the replan, roadmap, sim-space, the 0c port plan
and worklog, layer1-plan §8, pace-spec, data-schemas and the band 0,
band 1, marks and µ specs. No cargo was run.

**Verdict: not ready to build from as written.** D1 can start once the
three D1 items below (1, 2, 3) are fixed in the text. D3 and later need
the design changes in 4–9 first, and the owner should see the real
consequences of decision 2 (finding 5) before D3 sets the levels.

Findings, most serious first. "Plan" line numbers are
`docs/port-plan-0d0e.md`.

## 1. The crust grid at a fixed level 7 breaks every test world below level 7

Plan :101–103 puts tectonics on its own uniform `Space` at
`interior.crust_level`, default 7, whatever the world's level. 33 of the
83 `World::new` calls in tests and examples use level 5, 11 use level 3
(`grep "World::new(" crates app`), among them `predictable_plates.rs:9`
(level 5, 300 Myr, two worlds). With a level-7 crust grid those worlds get
a crust grid 16–256× finer than their leaves: the plates cost what they
cost at level 7 (~22 ms a tick, 0c worklog "Optimisation") in every fast
test, and every leaf is coarser than the grid, so results change and the
"same bits at level 7" rule says nothing about the tests.

*Fix:* default `crust_level` to the world's start leaf level
(`numerics.leaf_level`, or `World::new`'s `level`), stored in the world at
creation; the knob overrides it. State in D1 that tests keep their level
and their results.

## 2. "Same particles bit for bit" with refinement on is false; the D1 checkpoint would fail for the wrong reason

Plan :86–89 says a run with refinement on and one with it off "have the
same particles and plates, bit for bit", and the D1 checkpoint (:369–372)
asks for "the same plates and particles as the uniform one for 50 Myr"
and crust volume conserved to 1e-9. But surface changes are scattered onto
the particles' `thickness_m` and load every tick (`tectonics/particles.rs:567–681`,
the `d[0]`, `d[2]` shares), and refinement changes erosion, so particle
thickness, load (and in 0e, columns) must differ. What stays equal is what
`predictable_plates.rs:73–89` checks: ids, plate, crust type, rest
positions, `tectonic_m`, the per-node `plate`/`continental`/`tectonic_m`.
Crust volume is not conserved over 50 Myr either (erosion to the deep sea,
delamination, subduction erosion); only the transfer is.

*Fix:* scope the rule and the D1 test to the `predictable_plates` set;
test conservation per transfer (leaves → grid → leaves, Σ thickness·area
to 1e-12) rather than over a run.

## 3. "`world_hash` unchanged" can't hold for any commit that adds state or a knob

Ground rule :84–85 and checkpoints D1 (:369), E1 (:401–402) use
`cargo ex world_hash`, which hashes `World::snapshot_bytes()`
(`examples/world_hash.rs:43–46`). `Params` is serialized, so adding
`crust_level`, `detail_memory_km`, `ice_level` or `display_level`, or
`World::crust`, changes the bytes even when no number moves. Moving Airy
thickening, delamination and crustal flow into the tectonics tick
(:111–112) also reorders them: today they run first in the step
(`world/isostasy.rs:16–48`, called at `world/mod.rs:739`), the plate tick
runs after erosion and isostasy (`:806–836`).

*Fix:* use `World::digest()` (`world/mod.rs:1134`) or a field-by-field
comparison for "same bits"; keep the grid's Airy step at the position
`step_crust_airy` has now in D1 step 2, and move it (if at all) in a
separate, drift-stated commit.

## 4. `min_level` 6 conflicts with every view the plan puts at level 7

`Space::level_view(L)` keeps leaves coarser than `L` as nodes
(`sim-space/src/view.rs:34–56`). With `min_level` 6 (:178) a "uniform view
at `numerics.ice_level` 7" (:146–148) and the display grid restricted to
`display_level` 7 (:205–208) are not uniform: their node sets change
whenever ocean or interior leaves coarsen to 6. The cryosphere's state
then needs remapping on every pass, and the app's 98,304-entry arrays no
longer match. The same trap applies to the knobs that allow it today:
`numerics.climate_level` and `gyre_level` go to 8, `life.regions_level`
to 6 (`data/knobs/numerics.toml:145–152`, `:45–52`, `life.toml:95–102`);
a view level above `min_level` also breaks L1 #31 (region keys fixed).

*Fix:* the ice and display grids are separate uniform `Space`s with a
`Transfer`, as the crust grid is, or `min_level` ≥ 7. Add a load-time
check that `min_level` ≥ climate, gyre and region levels.

## 5. Owner decision 2 is framed as budget against depth, but its real cost lands on layer 1

Decision 2 (:490–493) offers "~10 km, ~100k leaves" against "the replan's
10–14 levels and 200k". Three problems:

- **Level 10 is inside what the owner settled.** The roadmap's "Settled"
  (2026-12-12) says "stored depth 10–14 tuned in 0d"; the replan says
  "perhaps 10–14" (`replan-human-scale.md:145–147`). The departures are
  elsewhere: the budget (100k, not up to 200k) and **`min_level` 6
  (~156 km) everywhere quiet**, which halves today's 72 km in ocean and
  land interiors. That second one isn't in decision 2 or 4 at all, yet it
  changes what the globe shows (finding 4's display grid prolongs it).
- **Layer 1's specs assume finer.** Band 0 "must look right when the
  nearest stored leaf is as coarse as ~20 km (level 9, a quiet interior)"
  and ~1 km at refined coasts and ranges (`band0-spec.md:61–64`); band 1
  calls level 13 "the finest stored on Earth" (`band1-spec.md:74–76`); µ
  expects "adaptive to ~level 13 from 0d" (`microclimate-spec.md:55`);
  marks dig craters "at least two leaves across", sized for 1–20 km leaves
  (`marks-spec.md:33`, `:467–470`). With 10 km finest and 156 km
  interiors, craters under ~300 km are never dug in interiors and every
  band 0 scene is mostly synthesized. Layer 1 "works either way", but the
  decision should say which specs change and by how much.
- **The arithmetic argues against coverage, not depth.** :174–179 shows
  that a criterion covering 10⁷ km² can't go to level 13 — true — but
  `budget` already limits the count. `max_level` 10 additionally forbids a
  few thousand level-12/13 leaves at marks, the steepest relief or a
  glacier valley, which the budget could afford. The real limits on depth
  are numerical (diffusion, data-field and ice substeps, finding 6), not
  the budget.

*Fix:* rewrite decision 2 as three choices with their layer 1 effect:
`min_level` (6 or 7: interiors at 156 or 72 km), `budget` (100k now, 200k
if ticks allow), `max_level` (10 for everything, or 12–13 for the
high-priority criteria under the budget). A reasonable default: `min_level`
7, budget 100–120k, coasts 9, relief and rivers 10, marks and ice to 12.

## 6. "Widths in km, converted per leaf" hides cost blow-ups at fine leaves

Plan :139–140 and :145 treat the cell-counted operators as a units change.
They are not all convertible, and the ones that are get dearer exactly
where refinement goes:

- **Flexure** is `Space::smooth` with a global pass count
  (`world/isostasy.rs:104`, `erosion.rs:448`, `stencil.rs:91–105`). A pass
  count can't be "per leaf": its width scales with each leaf's size, and
  a 100 km width at 10 km leaves needs ~(72/10)² ≈ 50× the passes over the
  whole tree.
- **Coast fetch and landform rings** (`coast.rs:525`, `landforms.rs:165`)
  turned into km discs hold ~(72/10)² ≈ 50× the leaves at refined coasts.
- **Data-field diffusion** (`sim-space/src/fields.rs:727–760`) is
  explicit, serial, with substeps set by the worst leaf. The example mod's
  field (`mods/example/data/fields.toml:16`, 2 km in 100 yr, run with
  dt = 1e5 yr) goes from ~15 to ~800 substeps over all leaves at 10 km.
- The **cryosphere** (moved to a view) and hillslope `diffuse` (per-face κ,
  checked: one substep at 1 km) are fine.

*Fix:* run flexure and fetch on the crust grid or a fixed coarse view
(flexural wavelengths are ~100–300 km anyway) and prolong smoothly; make
data-field diffusion implicit or cap it to a view; add a D2 cost check
(`ex profile`) on a hand-refined tree, not only at uniform level 7.

## 7. Index consumers the plan misses on a non-uniform tree

The display grid keeps the app's arrays at level 7, but several paths
hand the app a **sim leaf index** or take a frame index back into the sim:

- hover: `runner.rs:266` and `:437` send `world.space.locate(p)`;
- the fire demo: `dev/demo.rs:279–280` indexes `world.space.sample_pos(i)`
  with an index into a frame array;
- the change list: `Change::at` is a leaf index (`changes.rs:45–53`), used
  for `coast_flip`, `crust_insert`/`crust_remove` (now crust-grid indices)
  and `plate_relabel`; it is stale after every pass.

And two silent skips after a remap: `step_ice` returns when
`climate.temperature_c.len() != space.len()` (`world/mod.rs:957`), and
`update_regolith` skips weathering on the same test (`:942`). With the
climate at cadence > 1, `ClimateFields` (per leaf) must be re-prolonged on
the apply tick or both silently stop.

*Fix:* list these in D3; the change list carries keys (or display
indices) instead of leaf indices; re-prolong `ClimateFields` and the
cryosphere's derived arrays on apply; turn the length checks into asserts.

## 8. Batched passes every `step_every` ticks are a beat, and the apply tick is a cost spike

Plan :181–191 applies a whole pass every 8 ticks. That is a period-8
loop in both pulse series the plan itself enforces (:212–213, D4): the
field series (coast flips and the sea-level shift risk 4 names) and the
cost series (remap, rebuild of the sea-distance search, which loses its
repair cache, `climate/seasons.rs`; life owners; routing). Apply ticks
are 1 in 8, so they set the p99 in `cost_spread_max` 1.5
(`app/assets/pace.toml:410`). The background build also takes cores from
the sim's rayon loops on the ticks it runs. Separately, the plate dynamics
pass (`tectonics/mod.rs:661–684`: forces, `merge_fragments`, lifecycle,
plumes) still runs whole every 10th tick; the pacing table (:220) covers
its speeds, not its cost, and 0c row 8's staggered boundary solve is not
in any step.

*Fix:* apply passes in Morton chunks every tick (a pass's changes spread
over `step_every` ticks, the scheduler's pattern), or bound the apply
cost by `max_changes` measured against the median tick; put the dynamics
pass's cost and 0c row 8 in D4; give 0d a tick-time target (none is
stated; risk 1 only says "lower `budget`").

## 9. The comparison "equal or equally interesting" comes after tuning

The roadmap's open question says 0d "runs both on the baseline worlds …
and reports which to keep" (`roadmap.md:44–53`). The plan runs it in V
(:257–260), after T has tuned on the adaptive tree (:349). If the owner
picks uniform, T was tuned on the wrong configuration.

*Fix:* run the comparison at the end of D3 (or D4, with the pulse test),
before E and T, and stop for the owner's answer there (or take adaptive
as the default and say so).

## 10. Rock columns on ~72 km particles can't show what refined leaves cut

Columns live on crust particles of crust-grid size (`merge_area` 0.6
node areas, `tectonics/mod.rs:186`; ~137k particles at level 7, 0c worklog
:603). A leaf's column is its heaviest particle's (:297–299), and erosion
strips by the particle's scattered, area-averaged Δ (:287). So every
10 km leaf over one particle shows the same top material: a canyon floor
and its rim, a valley and its ridge, expose the same layer, and a valley
cut on one side and fill on the other cancels. Band 0 reads "top rock
layers" per point (L1 #33–#36; `ctx.rs` in layer1-plan §1).

*Fix:* the exposed layer at a leaf comes from the column at the depth of
the leaf's surface below the particle's mean surface (the sub-grid
anomaly the plan already keeps), so valleys expose deeper strata; state
it in §4.1 and test it in E2 with a canyon on a refined tree.

## 11. The column rules double-count regolith and contradict "no stored basement"

- `core:regolith` is a leaf stock that erosion strips first and
  deposition and dust fill (`world/mod.rs:932–950`). "Strip from the top,
  regolith first" and "deposition: push a layer" (:287–288) count the same
  material again in the column. The column should move only by the
  bedrock part of the change; deposited sediment becomes a layer only
  when it leaves the regolith (burial, a depth knob).
- "Ridge: new floor: basalt" (:289) stores a basement layer that :271–274
  says is never stored.
- E2's budget "stripped = deposited + carried to deep sea" (:408) misses
  dust deflation and fall, impact excavation, subduction erosion and
  removed slabs.

*Fix:* write the regolith/column boundary into §4.1, drop the ridge row
(new floor has an empty column), and list every source and sink in the
E2 budget test.

## 12. Passive ocean layers with no horizontal transport drift without bound

§4.2 (:317–329) keeps salinity per climate-view column from E − P, rivers
and sea ice, "deeper layers mix and fill from dense high-latitude water",
nothing read from the currents. Without horizontal exchange, a column's
salinity follows its own E − P forever: the subtropics climb and the wet
tropics fall without limit, and "salt conserved to 1e-9" (E3) still
passes. "Fill from dense high-latitude water" is a global overturning
transport the plan doesn't specify. At ~290 km cells (climate level 5),
"river mouths fresh" (E3 checkpoint) is hardly visible.

*Fix:* advect and mix the layers with the existing gyre currents plus a
horizontal diffusion knob, and specify the overturning as a box exchange
between the deep layer and high-latitude mixed layers; one session (:359)
is low for that. Or defer E3 (finding 14).

## 13. Decisions that are the owner's, taken unattended

- **The cryosphere on a 72 km view** (decision 10, :514–515). The band 0
  glacier-front scene wants `core:ice` at ~1 km where glaciers are
  (`band0-spec.md:579`, `:817–818`), and the commented `ice` criterion in
  `refinement.toml` refines for it. At 72 km, mass balance averages peaks
  and valleys, so mountain glaciers can't form on refined ranges. That's a
  layer 1 look decision. A middle way: mass balance per leaf (local and
  cheap), flow on the view.
- **`min_level` 6** (finding 5): what the globe shows in quiet areas.
- **Ocean and air on the climate view** (decision 12): layer 1 asks for
  salinity and clarity per point (L1 #40); fine as placeholders, but say
  so.

## 14. What can be cut or moved later

- **E3 and E4.** The owner's order is "0d (adaptive refinement) and 0e
  (rock layers) before layer 1" (0c worklog :1315); the replan adds air
  layers "when the graphics layer needs them" (`replan-human-scale.md:176–177`).
  Layer 1 has fallbacks for both (L1 #37: µ's `pool_k`; #40:
  placeholders). E4's checkpoint (cloud mean 0.4–0.7 from today's 0.011,
  0c worklog :993) is a tuning project of its own. Moving both after
  layer 1 step 1 saves ~2 sessions and a tuning source.
- **Presentation-side recording, stall injector, presenter hash** (:232–235,
  D4): layer 1 step 3 takes them if 0d doesn't (L1 #27, #29). Cheap to
  drop from 0d.
- **The `biomass_gradient` signal** (:171): `core:life_cover` is per life
  region (`world/mod.rs:685–688`, regions at level 4, ~580 km), so its
  gradient is nonzero only on region borders and would refine along the
  region grid, printing it on the world. Leave the criterion off until
  life has sub-region structure, or read the climate's vegetation.

## 15. Smaller points

- **New world at `min_level` 6:** :197–199 says "starts uniform, then
  refines". Say at which level, and that the first refinement converges
  before tick 0 ignoring `max_changes`; otherwise a world started at 7
  (98k leaves, near the 100k budget) takes many passes to coarsen.
- **2:1 closure and the budget:** the planner must count balance-forced
  splits (`sim-space.md:204–212`) against `budget`, or the cut overshoots.
- **Pass = two remaps:** `Space::refine` and `coarsen` each return one
  `Remap` (`space.rs:378`, `:412`); a pass with both is two remaps of
  every array.
- **`strata.toml` has no schema** in `data-schemas.md` §2, and the
  original table H note puts its logic in Luau
  (`deprecated/data-tables.md:189–191`). Build-free work (§6) needs the
  schema first; say whether the generator is Rust or Luau.
- **Pulse thresholds** live in `app/assets/pace.toml`; the sim's
  `baseline` example reading them is a cross-crate data path. Fine, but
  name the loader.
- **Fade (§3.1):** steady-state fine relief scales with
  `D / v` (100 km at 10 cm/yr erases a valley in ~1 Myr), so fast plates
  are smoother. Measure relief against plate speed in D1's test so risk 2
  is judged on a number.
- **Column memory:** at ~137k particles × 24 × 12 B it is ~40 MB, not ~30
  (risk 5).
- **Slow checks:** `predictable_plates` with refinement on at ~100k
  leaves is ~6,000 ticks; the resolution test runs level 8 (393k leaves).
  Both belong with the release-only tests.

## 16. Estimates

15–18 sessions (:455–457) looks low in two places. D1 (2) moves every
per-leaf tectonic array (`Gathered`, `Weights`, `NodeCache`, `pending_m`,
`volcanic_m_yr`, `tectonic_uplift`, `rest_leaf`, `hood`) to a second space,
adds the transfer, `World::crust` for ~66 readers, the continental share
(0c row 9, sized M) and the fade: closer to 3. D3 (2) adds signals, the
planner, a background build, remap of ~20 arrays, snapshot, display grid,
the index fixes of finding 7 and new-world refinement: closer to 3–4. With
E3 and E4 cut (finding 14) the total stays near 16–19.

## What holds

Checked and correct: the inventory in §1 (`refine`/`coarsen`/`Remap`,
`FieldSet::remap`, `Columns::remap`, `RefineConfig` unused by the sim,
inspector computing its own signals in `spaceview.rs`, rock columns empty
with capacity 2, `baseline::pulse` with a plain DFT and a hand list, the
14 rocks, lookup texture 1024², `World::level()` = finest level, the
beats at 3, 5 and 10 ticks, Δω easing in `tectonics/mod.rs:675–681`); the
leaf counts and band arithmetic in §3.3; hillslope diffusion needing one
substep at 1 km with per-face κ; the pulse thresholds quoted in D4;
`refine`/`coarsen` ease rows in `pace.toml`; layer 1's requests #26–#40
all placed.
