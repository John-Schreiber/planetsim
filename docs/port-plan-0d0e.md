# Plan for 0d and 0e: adaptive refinement and shell layers

*Status: plan, build-free (2026-12-13, branch `plan-0d0e`, from `port-0c`
c7538b8). Nothing here is built. The owner decided on 2026-12-13 that both
steps come after the 0c port and before layer 1. Decisions taken
unattended are in §9.*

**0d** turns on stored refinement: the tree gets finer where the world is
interesting, the result is tuned once, and determinism, the pulse test and
the tick cost spread are checked. **0e** fills the shell layers: rock
columns on the crust particles, ocean layers and air layers.

It builds on the [replan](replan-human-scale.md) (Layer 0, pacing), the
[sim-space design](sim-space.md) and the [0c port plan](port-plan-0c.md).
It points at them and doesn't repeat them.

Contents:
1. What exists
2. Ground rules
3. 0d design
4. 0e design
5. Steps and checkpoints
6. Build-free work in parallel
7. Estimates
8. Risks
9. Decisions

## 1. What exists

Read from the code on `port-0c` at c7538b8.

**Before D1 starts:** 0c (with 5c) is merged into `0.2`, and the ice
optimisation on `ice-opt` (uncommitted work in `cryosphere.rs` when this
was written) is merged or dropped. The other open 0c rows are in the
[0c worklog](../worklogs/2026-12-12-port-0c.md#left-to-do).

### Ready to use

| Piece | State |
|---|---|
| `Space::refine` / `coarsen`, 2:1 balance, `Remap`; `FieldSet::remap`; `Columns<FluidLayer>::remap` | built and tested in `sim-space`; the sim never calls them |
| `refinement.toml`, `RefineConfig` | parsed and bound to signal names; only the inspector (`app/src/render/spaceview.rs`) computes signals, with its own code |
| `shells.toml`, `Columns<RockLayer>`, `Columns<FluidLayer>` | built; particle rock columns are created empty with capacity 2 |
| Coarse views for climate, gyres, life regions | built; keyed by node, so a refined tree keeps their state |
| Scheduler with Morton-key chunks | built; survives a refinement mid-cycle |
| `baseline::pulse` | change series and a plain DFT; no Welch, no pass or fail, loop periods hand-listed in `baseline-defs.toml` |
| Determinism tests, `world_hash`, `scripts/crossplatform.ps1`, checker digest | built, uniform trees only |
| `materials.toml` | draft, not read; `rocks.toml` still holds the 14 rocks behind the Rust `Rock` enum |

### What breaks on an adaptive tree

Each of these is true on today's uniform level 7 and false once leaves
differ. They are the bulk of 0d.

1. **Tectonics is the leaf space.** Plate, type, age, thickness,
   boundary and uplift arrays, gather weights and neighbourhoods are all
   indexed by leaf (`tectonics/particles.rs`; 0c decision 11). About 66
   uses outside `tectonics/` read `plates.*[leaf]`.
2. **Widths counted in cells:** `flexure_passes`, `marine_hops`, coast
   `fetch_rings` and shelf hops, landform rings, `belt_passes`.
3. **One world spacing:** `World::spacing_km` (mean over the tree) scales
   the landslide slope, creep and alluvial slope.
4. **Leaf-indexed state outside the `FieldSet`:** `World`'s runoff,
   evaporation, erosive floor and scratch vectors, `area_m2`, pending
   spread writes, climate and gyre stencils, life owners, the sea-distance
   cache.
5. **`World::level()` is the finest leaf level,** and the new-world,
   snapshot-header and scenario-export code use it as "the level".
6. **The app assumes a uniform tree:** it rebuilds its copy from
   `(level, seed)`, and the lookup texture (1024² per face, ~10 km texels)
   can't show finer leaves anyway.
7. **Explicit ice flow** on 1 km leaves would need far more substeps than
   its cap allows.
8. **Beats still in the step:** gyres every 3rd tick, coasts every 5th,
   plate dynamics every 10th, each solved whole (left for 0d: owner
   decision 2 in the 0c worklog).

## 2. Ground rules

The [0c ground rules](port-plan-0c.md#2-ground-rules-for-the-port) still
hold. New ones:

- **Same bits first.** Each restructuring commit leaves a uniform level 7
  world bit for bit (`cargo ex world_hash`), and changes results only in a
  separate commit that states its drift on three seeds.
- **Plates never see the tree.** All tectonic state lives on the fixed
  crust grid. So a run with refinement on and one with it off have the
  same particles and plates, bit for bit. This is the strongest test 0d
  has.
- **Physical units, not cells.** Distances in km, widths in km, rates per
  year. A knob or signal whose value changes when a leaf splits is a bug.
- **No cost spikes.** Anything proportional to the leaf count is spread
  over ticks or built off the sim thread and applied on a fixed tick.
- **Playable after every step:** publish the play build before the long
  checks (owner, 2026-12-13).

## 3. 0d design

### 3.1 The crust grid

Tectonics gets its own uniform `Space` at a new knob
`interior.crust_level` (default 7). `Tectonics` keeps its per-node arrays
on that grid. `World` gets `crust`, the same names per leaf, which every
reader outside `tectonics/` uses.

A `Transfer` between two trees sharing keys (new, in `sim-space`, built
from key containment) does both directions:

- **Leaves to grid:** the area-weighted mean of what the surface changed
  since the last tick (thickness, surface load, elevation, type flips).
  Tectonics then runs as today, including crust thickening, delamination
  and lower-crustal flow.
- **Grid to leaves:** ids and classes copy from the containing node (a
  leaf coarser than the grid takes the largest area). Amounts are **added
  as increments**, by the same limited linear reconstruction the remap
  uses, so restricting them gives the grid value back and volume is
  conserved exactly.

At leaf level = crust level the transfer is the identity.

**Sub-grid relief and moving plates.** A leaf finer than the crust grid
differs from the grid value: a valley, a delta. That anomaly lives in the
planet's frame, while the crust under it moves (5 cm/yr crosses a 10 km
leaf in two ticks). So the anomaly in thickness and surface load fades as
the plate moves under it, by the share `min(1, v·dt / D)` per tick, with
knob `interior.detail_memory_km` = D = 100 (2 Myr at 5 cm/yr, close to
`flexural_memory_myr`). It has zero mean per node, so volume is kept.
Still plates keep their detail; rivers re-cut it where the crust now is.

**Mixed crust** (0c row 9, plan §4.7): the grid stores the continental
*share*, not a flag. A leaf's isostatic height is the share-weighted mix
of the continental and oceanic heights, sampled smoothly from the grid.
Without this, refined coasts are 72 km stair steps.

### 3.2 Mesh-independent processes

| Today | Becomes |
|---|---|
| `spacing_km` scaling landslide slope, creep, alluvial slope | the same laws with each leaf's (or face's) own spacing |
| `flexure_passes`, `marine_hops`, `fetch_rings`, shelf hops, landform rings | widths in km, converted per leaf |
| `lake_trap` "at 60 km cells" | left as is; checked by the resolution test |

With creep scaled per face, explicit diffusion needs one substep even at
1 km leaves. Scaled by the world mean it would need ~20 on every leaf.

**The cryosphere** runs on a uniform view at a knob `numerics.ice_level`
(default 7), like the climate; leaves read the ice by sampling. This keeps
its cost and lag independent of refinement. If `ice-opt` lands a solver
that handles fine leaves, this can be dropped.

**Resolution test** (new): the same 50 Myr from one seed on uniform levels
6, 7 and 8 and one adaptive tree. Sediment carried to sea, land fraction,
mean elevation and river lengths are reported, with a bound of ±20 % on
sediment. If stream power fails it (a channel is narrower than a leaf, so
incision volume depends on leaf width), scale incision by
`channel width / leaf width`, with width ∝ √discharge (Leopold and
Maddock).

### 3.3 Stored refinement

**Signals** move into `sim` (one module), registered by id, and the
inspector reads them from there, so the second copy goes. Each is
physical and hardly moves when a leaf splits:

| Signal | Definition |
|---|---|
| `relief` | height range within a window (km, knob) |
| `discharge` | from routing, m³/s |
| `coast_distance` | km to the shore |
| `boundary_distance` | km to a plate boundary (from the crust grid) |
| `biomass_gradient` | change of life cover over a fixed distance |
| `mark_count` | marks in the leaf: 0 until marks exist (layer 1 M2) |

`refinement.toml` thresholds in "leaves" become km, and its levels are
re-set from the budget. The arithmetic: a uniform level 7 is 98k leaves;
level 6 is 25k; a band of 10⁷ km² (coasts) costs ~30k leaves at level 9
and ~120k at level 10. So depth 13 can't be bought by any criterion that
covers much area. Start: `min_level` 6, `max_level` 10, `budget`
100,000 (today's cost), coasts to level 9.

**The pass**, every `step_every` ticks:
1. Signals are computed 1/`step_every` of the leaves per tick.
2. Decide: splits and merges ordered by (priority, excess, key), cut at
   the budget and at a new `max_changes` per pass. This gives the new
   leaf keys, with no geometry yet (new in `sim-space`: plan a refine or
   coarsen without applying it).
3. Build the new geometry, climate and gyre stencils, routing stencil,
   transfer and life owners **on a background thread**.
4. Apply a fixed number of ticks later (the sim waits if the build is not
   done), so the result never depends on timing: remap the `FieldSet`,
   `crust` and pending writes, rebuild derived arrays, route water.

A pending pass (keys and apply tick) is saved in the snapshot. New change
classes `refine` and `coarsen` (their `[[ease]]` rows already exist in
`pace.toml`) carry the leaf, level and time.

**A new world** starts uniform, then refines before the first tick,
evaluating the generator's noise on the new samples instead of
interpolating.

**Other readers:**
- `World::level()` is replaced by the world's `params.leaf_level`.
- Forecast clones freeze the tree.
- **The app keeps a uniform display grid:** frames are restricted to
  `numerics.display_level` (default 7) on the sim thread, so the app, its
  lookup texture and point readers don't change. The sim-space inspector
  (key B) is sent the sim's real keys. Layer 1 step 2b, which addresses
  tiles by key, removes the display grid.

### 3.4 Pacing

The tick cost must stay even while the tree grows, and no field may move
on a loop's beat ([pace spec §5.1](pace-spec.md#51-sim-side-0d-runs-and-enforces)).

| Process | 0d change |
|---|---|
| climate | cadence > 1: iterations spread over the ticks, published as tendencies ([port plan §2.4](port-plan-0c.md#24-solve--tendency-per-process-kind)). This also pays for part of the extra leaves |
| gyres | iterations spread the same way ([plan decision 6](port-plan-0c.md#93-decisions-for-review)) |
| coast | staggered; scores are fields written as tendencies, the type is their argmax |
| plate dynamics | speeds already ease (5c); the water cycle's share is applied per tick |
| particle compaction, weight re-layout | measured; spread if they spike |
| refinement | §3.3 |

**The pulse test** extends `sim::baseline::pulse`: Welch spectra, the
step-cost series, the seam ratio across stagger chunks, loop periods
**derived** from `schedule.toml` and `step_every` (the hand list in
`baseline-defs.toml` is deleted), thresholds read from `pace.toml`
`[pulse]`. It runs as `cargo ex baseline -- pulse` and a release-only
test. The µ series waits for layer 1 step 5; the series list is data, so
adding one is small.

**Presentation side** (recorded, not enforced): a frame bench mode writing
`out/pulse.jsonl` on today's smoother, a dev stall injector in the runner,
and a check that a run with the app's presenter and a headless run give
the same world hash.

### 3.5 Tuning, determinism, the comparison

**Tuned once, after 0e** (step T), because rock erodibility and albedo
move the same numbers. Targets: the [baseline
fixture](../crates/sim/tests/fixtures/baseline-defs.toml) as hints, Earth
feel first (owner). Known work: the cold climate and ice at 500 Myr, ocean
ages (the max-age entry becomes a bound near 280 Myr), plate speeds, land
share, cloud cover, ice lag, long rivers, no closed basins, CO2
freeze-out and modern cooling, climate and gyre cadences. The fixture run
moves to level 7, and a new fixture is recorded at the end.

**Multiple flow directions** stay out unless the river-direction bias on
an adaptive tree exceeds the isotropy bound (today's D8 over jittered
samples: [sim-space §15](sim-space.md#isotropy-numbers-9)).

**Determinism** (step V): adaptive runs equal at 1 and 16 threads;
save and load with a pass pending equals never saving; refinement on and
off give the same plates; `world_hash` and `crossplatform.ps1` on an
adaptive world.

**Equal or equally interesting cells** (the roadmap's open question): V
runs uniform level 7 against adaptive at the same leaf count and reports
fixture statistics, step time, pulse test and inspector shots. The band 0
bench doesn't exist until layer 1, so that part waits.

## 4. 0e design

### 4.1 Rock columns

**Materials.** `rocks.toml`'s rows move into `materials.toml`
([data schemas §2.11](data-schemas.md#211-materialstoml-and-patternstoml)),
and the `Rock` enum becomes an interned handle (u16) with a struct of the
handles Rust names. Saves store names.

**What a column is.** The layers *above the basement*, on each crust
particle. The basement's thickness is not stored: it is the particle's
`thickness_m` minus the layers, so there is nothing to keep in step. Its
material follows from the crust type. New per particle: bedding dip and
strike, and a joint direction.

**Generator** (data table H): initial columns from `strata.toml` rules
(crust age, latitude and climate, shelf or interior), keyed by plate and a
region fixed in the plate's frame. The patch's fixed `STRATA` column stays
as a named column for the canyon.

**What moves them.** All through the particles, so strata ride with the
crust:

| Event | Column |
|---|---|
| erosion (scattered Δ < 0) | strip from the top, regolith first |
| deposition (Δ > 0) | push a layer; material by setting (river sand, shelf carbonate, deep mud, evaporite, till), from `strata.toml` |
| ridge | new floor: basalt |
| arc and plume volcanism | volcanic layers |
| collision | the loser's layers go on the winner's |
| crater | breccia, and melt in complex craters |

Compaction keeps `keep_top` layers and, new in `shells.toml`,
`keep_top_m` (100 m).

**What reads them.**
- A leaf's column is that of its heaviest gather particle (materials don't
  average). `World::column_at(leaf)` and a derived
  `core:surface_material`; exposure age is derived from erosion rate and
  the top layer's age.
- `ground.rs` takes its bedrock from the column, replacing the
  setting-based weights.
- **Erodibility** (rock to ground 6): multiplied by the top material's
  `k` over granite's, knob `surface.rock_erodibility_weight`.
- **Albedo:** bare land's albedo blends toward the material's (from its
  composition), knob `atmosphere.rock_albedo_weight`; derived
  `core:surface_albedo`.
- `core:regolith_mix` is stored, mass-weighted on deposition, and
  `surface.regolith_erodibility` is tuned (row 16, plan decision 16).

Weathering rate by rock (the CO2 sink) is not in 0e: it moves the climate
equilibrium and belongs to the planet-physics track.

### 4.2 Ocean layers

Four layers (mixed, thermocline, deep, bottom) as state on the climate
view, not on leaves: the same nodes hold whatever the tree does, and it
costs ~6k columns instead of ~100k. Leaves sample them.

- Temperature and salinity per layer. Salinity from evaporation minus
  rain, river water and sea ice; the mixed layer's temperature is the
  climate's SST; deeper layers mix and fill from dense high-latitude
  water. Salt is conserved.
- **Passive:** nothing feeds back into the climate solve or currents.
  Gyres stay barotropic.
- Outputs: `core:salinity` (the drafted data field in `fields.toml`
  becomes this Rust field) and derived `core:water_clarity` from suspended
  sediment and plankton.

### 4.3 Air layers

Four layers (boundary, free troposphere, tropopause and stratosphere,
upper), **derived** on the climate view from the solve, not new dynamics:
temperature and humidity per layer. Outputs: a near-surface **stability**
(the lowest layer's lapse rate: inversions over cold ground and cold
currents), `core:cloud_fraction` from the layers' humidity (replacing the
1 % of today's column estimate), `core:humidity`, and the lightning term
for fire (0c decision 54).

## 5. Steps and checkpoints

Each step is its own branch from `0.2`, merged when its checkpoint passes.
`L1 #n` is row n of
[layer 1's request table](layer1-plan.md#82-every-request-the-layer-1-specs-made);
`row n` is the 0c worklog's "Left to do" table. Commands run through the
build queue. "Play build" means published and started.

Order: D1 → D2 → D3 → D4 → E1 → E2 → E3 → E4 → T → V.

| Step | What | Sessions |
|---|---|---|
| D1 | crust grid | 2 |
| D2 | mesh-independent processes | 1–2 |
| D3 | refinement live | 2 |
| D4 | pacing and the pulse test | 2 |
| E1 | materials and columns | 2 |
| E2 | columns move and matter | 1–2 |
| E3 | ocean layers | 1 |
| E4 | air layers | 1 |
| T | tuning | 2–3 |
| V | verification and docs | 1 |

**D1. Crust grid** (§3.1; rows 9, 12).
1. `Transfer` in `sim-space`, with conservation tests on an adaptive tree.
2. Tectonics on its own space; `World::crust` per leaf.
3. Continental share and the isostatic mixture; the detail fade.

*Checkpoint:* after 2, `world_hash` at level 7 is unchanged. After 3,
`plate_soup` on three seeds with the drift stated. A test world on
hand-refined leaves keeps the same plates and particles as the uniform
one for 50 Myr, and conserves crust volume to 1e-9.

**D2. Mesh-independent processes** (§3.2). Per-leaf scaling, widths in km,
cryosphere on its view, the resolution test; a slot for any 5c leftover
that bites (row 11's area test).
*Checkpoint:* `tests/resolution.rs` passes; drift at level 7 stated on
three seeds; `ex profile -- 7 30` no slower.

**D3. Refinement live** (§3.3; rows 14 partly, 20; L1 #28, #31, #32).
Signals, plan-then-build pass, remap of all state, snapshot with a
`FORMAT` bump, change classes, new-world refinement, display grid,
inspector on the real tree.
*Checkpoint:* `ex refine_stats` (new: leaves per level, pass times,
totals before and after) shows the budget held and every stock and the
crust volume conserved; `ftest-all`; `predictable_plates` with refinement on;
region and species cell keys unchanged by a pass (test); play build with B
showing refined coasts and mountains.

**D4. Pacing** (§3.4; rows 13, 17 partly, 21 if vectors become state;
L1 #26, #27, #29, #30 partly; [pace §8](pace-spec.md#8-requests) "On
0d").
*Checkpoint:* `ex baseline -- pulse` passes on the three baseline worlds
with refinement on (field peaks ≤ 6, p99/median cost ≤ 1.5, seams ≤ 1.5:
values from `pace.toml`); `out/pulse.jsonl` recorded; presenter and
headless hashes equal; play build.

**E1. Materials and columns** (§4.1; L1 #33, #34, #35; rows 15).
`materials.toml` wired, `rocks.toml` removed, `strata.toml` and the
generator, columns seeded and carried, `keep_top_m`.
*Checkpoint:* the canyon and `tests/rocks.rs` unchanged; `world_hash`
unchanged apart from the new state; `ex column` (new: prints columns at
points) after 0 and 500 Myr; snapshot round trip; snapshot size and step
time stated.

**E2. Columns move and matter** (§4.1; L1 #36, #38, #39, #40 top material
and regolith; row 16).
*Checkpoint:* a layer-mass budget test (stripped = deposited + carried to
deep sea); `predictable_plates`; drift from erodibility and albedo stated
on three seeds; play build (ground colour follows the rock).

**E3. Ocean layers** (§4.2; L1 #40 salinity and clarity).
*Checkpoint:* salt conserved to 1e-9 over 100 Myr; climate fields bit for
bit unchanged; salinity map looked at (subtropics salty, river mouths and
poles fresh); step time stated.

**E4. Air layers** (§4.3; L1 #37; row 24).
*Checkpoint:* cloud fraction mean within 0.4–0.7 (Earth ~0.67);
inversions over winter poles and cold-current coasts (maps); determinism.

**T. Tuning** (§3.5; rows 1, 2, 4, 37, 38, 39; owner decisions 8 and 9 in
the 0c worklog). The only step that runs the full baseline check repeatedly.
*Checkpoint:* `ex baseline -- check 7 500 plates` with every miss either
inside tolerance or explained; new fixture recorded; pulse test still
passes; play build for the owner.

**V. Verification** (§3.5). Determinism set, cross-platform run (needs the
Linux host; otherwise recorded as open, roadmap B4), equal-versus-
interesting report, rustdoc, this page's status, the roadmap rows.
*Checkpoint:* `ftest-all`, `cargo lint`, `cargo docs`,
`scripts/crossplatform.ps1`.

**Layer 1's requests**, all accounted for: #26, #27, #29, #30 in D4; #28,
#31, #32 in D3; #33–#35 in E1; #36, #38, #39 in E2; #37 in E4; #40 split
between E2 and E3. Partly left open: #30's µ series (no µ until layer 1
step 5); #32 counts zero until marks exist; #39's lava *flows* (no
eruption events yet, so only volcanic layers).

## 6. Build-free work in parallel

| While the slot builds | Build-free |
|---|---|
| D1, D2 | `materials.toml` rows from `rocks.toml` and patterns; `strata.toml` rules (rock suites, thickness ranges, Earth sources) |
| D3 | `refinement.toml` in km with level and budget arithmetic; pulse thresholds review |
| D4, E1 | rows for gabbro, andesite, tuff and others the generator needs; ocean and air constants with Earth sources |
| E2–E4 | tuning targets and probes for T; contact sheets of columns from the published `ex column` |
| any | rustdoc, spec status lines |

A new table is checked only once its Rust loader is published; until then,
parse it with Python's `tomllib`. Two agents at most, one building.

## 7. Estimates

In build sessions (one session ≈ one usage window with the build slot):
0d mechanics **7–8**, 0e **5–6**, tuning and verification **3–4**, in
total **15–18**. 0c was estimated at 9–11. Build-free sessions beside
them: about 4.

## 8. Risks

1. **Tick cost.** 83 ms a tick at uniform level 7 (0c worklog). At 100k
   leaves adaptivity costs nothing extra in leaf processes, but the
   transfer, signals and passes are new. If a step is too slow to play,
   lower `budget` or `max_level` (both data).
2. **Sub-grid relief and plate motion** (§3.1). The fade is a model, not
   transport. If coasts or ranges visibly smear or stick to the planet
   frame, the fallback is finer crust (`crust_level` 8, 4× the particle
   cost), then detail samples carried in plate frames.
3. **Resolution dependence** of erosion, lakes and deposition: fine leaves
   incise deeper and `lake_trap` was calibrated at 60 km. The resolution
   test is in D2, before refinement is on.
4. **Refine and coarsen flicker or jumps:** hysteresis, physical signals
   and `max_changes`; the pulse test's coast and relief series are the
   judge. A pass across a coast moves sea level slightly.
5. **Columns cost** ~30 MB at 100k particles, in the world, every
   snapshot and every forecast clone, and makes compaction dearer.
6. **One tuning pass for two sources of drift** (refinement, rock). Both
   have a knob that turns them off (`budget` at the uniform count, the two
   weights at 0), so a miss can be traced.
7. **Parallel work in `cryosphere.rs`** (`ice-opt`) against D2.

## 9. Decisions

### 9.1 For the owner

Each has a default, so nothing blocks.

1. **One tuning pass after both steps**, not 0d tuned and then retuned for
   0e. *Default:* yes.
2. **Stored depth about 10 km (level 10), ~100k leaves,** rather than the
   replan's 10–14 levels and up to 200k: depth 13 doesn't fit a budget
   the tick can afford (§3.3). *Default:* yes, both are data.
3. **Fine relief fades as the plate moves under it** (100 km). *Default:*
   yes; the alternative is much more machinery (risk 2).
4. **The globe stays at today's ~72 km until layer 1 step 2;** refinement
   shows in the sim's results and the B inspector. *Default:* yes. The
   other way is `display_level` 8 (four times the frame packing).
5. **Rock changes erosion and ground albedo** (worlds get different
   histories). *Default:* on, tuned in T.
6. **Ocean layers passive, air layers derived:** enough for layer 1's
   inputs, no new dynamics. *Default:* yes; feedbacks come with the
   planet-physics track.

### 9.2 Taken unattended

*Reverse* says how to undo each.

7. Crust grid at level 7 as its own `Space`; transfers by increments.
   *Reverse:* a view of the leaf tree (needs `min_level` ≥ 7).
8. Signals and thresholds in km, not leaves. *Reverse:* per-criterion
   units.
9. Passes are built in the background and applied on a fixed tick.
   *Reverse:* apply at once (a cost spike each pass).
10. Cryosphere on a fixed view at level 7. *Reverse:* on leaves, once its
    solver allows.
11. Columns store only what lies above the basement. *Reverse:* a stored
    basement layer with a test that it matches `thickness_m`.
12. Ocean and air on the climate view, not on leaves. *Reverse:* leaf
    columns with `Columns::remap` (built).
13. D8 routing stays. *Reverse:* MFD with sim-space gap G11.
14. No rock-dependent weathering in 0e. *Reverse:* a factor on the CO2
    sink by top material, then a climate regression.
