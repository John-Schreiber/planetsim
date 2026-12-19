# Plan for 0d and 0e: adaptive refinement, rock, ice and wetlands

*Status: plan, build-free (2026-12-13, branch `plan-0d0e`), revised the
same day after [review](../worklogs/2026-12-13-plan-0d0e-review.md) and
the owner's answer ("I want to build in a logical order, don't rush
things"), then reordered on their "move human scale up": the first layer 1
steps now follow 0d, ahead of 0e. Nothing here is built. Choices for the
owner are in §9.*

**0d** turns on stored refinement: the tree gets finer where the world is
interesting, down to about 1 km in a few places. Then the globe draws
those cells and the camera first reaches the ground ([layer 1](layer1-plan.md)
steps 1 and 2). **0e** then gives the ground its record, seen as it is
built: rock columns, ice that carves and leaves deposits, and wetlands.
Ocean and air layers come later (step F).

The owner's requirements:

- Cells are **never coarser than today** (level 7, ~72 km on Earth), and
  about 1 km locally where it is warranted.
- **Fine cells where there is ice**, so mountain glaciers, cirques and
  fjords can exist. The speed cost is planned from the start.
- **Glacial landforms:** ice erosion, till and outwash, and a record of
  ice extent, flow direction and retreat that layer 1 can draw U-shaped
  valleys, cirques, moraines, drumlins, eskers, kettle lakes and erratics
  from. Grounded ice cuts below sea level (fjords).
- **Inland wetlands:** waterlogged ground, peat, its plants and look.
- **New England as the reference landscape:** the mechanisms that made
  it, not a copy of it (§4.6).

It builds on the [replan](replan-human-scale.md), the
[sim-space design](sim-space.md) and the [0c port plan](port-plan-0c.md).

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
| `Space::refine` / `coarsen`, 2:1 balance, `Remap`; `FieldSet::remap` | built and tested in `sim-space`; the sim never calls them |
| `refinement.toml`, `RefineConfig` | parsed and bound to signal names; only the inspector (`app/src/render/spaceview.rs`) computes signals, with its own code |
| `shells.toml`, `Columns<RockLayer>`, `Columns<FluidLayer>` | built; particle rock columns are created empty with capacity 2 |
| Coarse views for climate, gyres, life regions | built; keyed by node |
| Explicit shallow-ice flow | built; hits its substep cap every run and lags |
| Scheduler with Morton-key chunks | built; survives a refinement mid-cycle |
| `baseline::pulse` | change series and a plain DFT; no Welch, no pass or fail |
| `materials.toml` | draft, not read; has till, outwash, peat, glacier ice; `rocks.toml` still holds the rocks behind the Rust `Rock` enum |

### What breaks on an adaptive tree

1. **Tectonics is the leaf space.** Plate arrays, gather weights and
   neighbourhoods are indexed by leaf; many readers outside `tectonics/`
   read `plates.*[leaf]`.
2. **Widths counted in cells:** `flexure_passes`, `marine_hops`, coast
   `fetch_rings` and shelf hops, landform rings, `belt_passes`. As global
   passes or ring walks, keeping the same width in km costs many times
   more on fine leaves.
3. **One world spacing** (`World::spacing_km`) scales the landslide slope,
   creep and alluvial slope.
4. **Explicit solvers:** ice flow and data-field diffusion take their
   substep from the smallest leaf.
5. **Leaf indices held outside the `FieldSet`:** runoff and evaporation
   vectors, `area_m2`, pending spread writes, stencils, life owners, the
   sea-distance cache, `Change::at`, the hover pick and the fire demo in
   the app.
6. **Silent length checks:** `step_ice` returns, and `update_regolith`
   skips weathering, if the climate's arrays don't match the leaf count.
7. **`World::level()` is the finest leaf level,** used as "the level" by
   new-world, snapshot-header and scenario-export code.
8. **The app assumes a uniform tree** (it rebuilds its copy from
   `(level, seed)`; its lookup texture has ~10 km texels).
9. **Below sea level means ocean** to routing and coasts, even in an
   enclosed basin. Ice will dig such basins.
10. **Beats still in the step:** gyres, coasts and plate dynamics are
    solved whole every few ticks.

## 2. Ground rules

The [0c ground rules](port-plan-0c.md#2-ground-rules-for-the-port) still
hold. New ones:

- **Same values first.** Each restructuring commit leaves a uniform
  level 7 world with the same `World::digest()` (its field list
  unchanged), and changes results only in a separate commit that states
  its drift on three seeds. `world_hash` hashes snapshot bytes, so it is
  for comparing machines and runs, not before and after a new field.
- **Plates never see the surface,** as today: in `predictable_plates`,
  ids, plate and crust type, rest positions and tectonic thickness stay
  equal whatever the tree does. Particle thickness and load do not (they
  take the surface's changes).
- **State that must move with a plate lives on particles or in the
  plate's rest frame.** Loose ground cover lives on leaves.
- **Physical units, not cells.** A knob or signal whose value changes when
  a leaf splits is a bug.
- **No camera dependence.** The tree, the record and everything drawn from
  them depend on the world alone.
- **No cost spikes or beats.** Per-leaf work is spread over ticks.
- **Every step ends with a working play build,** published before the long
  checks.

## 3. 0d design

### 3.1 The crust grid

Tectonics gets its own uniform `Space` at `interior.crust_level`. Its
default is the world's start leaf level, stored at creation (7 for a new
planet; the level-3 and level-5 test worlds keep their results).
`Tectonics` keeps its per-node arrays there, and `World` gets `crust`,
the same names per leaf, for every reader outside `tectonics/`.

A `Transfer` between two trees sharing keys (new, in `sim-space`, built
from key containment):

- **Leaves to grid:** the area-weighted mean of what the surface changed
  since the last tick. Tectonics then runs as today. The grid's Airy step
  stays where `step_crust_airy` is called now; moving it would be its own
  drift-stated commit.
- **Grid to leaves:** ids and classes copy from the containing node.
  Amounts are added as increments by the remap's limited linear
  reconstruction, so restricting them gives the grid value back.

With leaf level = crust level the transfer is the identity.

**Sub-grid relief and moving plates.** A fine leaf's difference from the
grid value (a valley, a trough) sits in the planet's frame while the
crust under it moves. The anomaly in thickness and surface load fades by
`min(1, v·dt / D)` per tick, `interior.detail_memory_km` = D = 100 (2 Myr
at 5 cm/yr). Its mean per node is zero, so volume is kept. D1 measures
relief against plate speed: at 10 cm/yr a valley is gone in ~1 Myr unless
rivers or ice re-cut it.

**Mixed crust** (0c row 9): the grid stores the continental *share*, and
a leaf's isostatic height is the share-weighted mix, so refined coasts
aren't 72 km stair steps.

### 3.2 Mesh-independent processes

| Process | On an adaptive tree |
|---|---|
| landslide slope, creep, alluvial slope | each leaf's or face's own spacing (explicit creep then needs one substep at 1 km) |
| flexure | on the crust grid, prolonged smoothly (its wavelength is hundreds of km) |
| coast fetch and shelf hops | fetch on a fixed level 7 view; coast types still per leaf |
| landform rings, `marine_hops` | widths in km |
| data-field diffusion | implicit, or run on a view where its length is below a leaf |
| ice | level 7 view until G1 replaces the flow (§4.3) |

Load-time checks: `numerics.climate_level`, `numerics.gyre_level` and
`life.regions_level` are at most the start leaf level, so those views stay
uniform.

**Resolution test** (release only): the same 50 Myr from one seed on
levels 6, 7, 8 and one adaptive tree; sediment to sea within ±20 %, with
land share, mean elevation and river length reported. If stream power
fails it, scale incision by channel width over leaf width (width ∝
√discharge).

**Cost check:** `ex profile` on a hand-refined tree, per process and per
leaf, before refinement is turned on. It sets the budget.

### 3.3 Stored refinement

**Levels and budget.** The floor is the start level: no leaf coarsens
below it, and `refinement.toml` drops its own `min_level`. A level-7
planet is 98,304 leaves before any refinement, so the budget starts at
**150,000** (tuned between 130k and 200k from the cost check). 2:1 closure
splits count against it.

A refined line of length L costs about 6·L/h leaves at finest leaf size
h. So ~50k spare leaves buy either ~150,000 km of line at level 9 (18 km)
or ~10,000 km at level 13 (1.2 km). Depth goes where it is warranted, by
priority:

| Where | Level (start) |
|---|---|
| glaciated high relief: troughs, fjords, ice margins in mountains (from G1) | 12–13 |
| marks (layer 1) | to 12 |
| relief and large rivers | 10 |
| coasts, ice margins on flat ground | 9 |
| flat ice-sheet interiors (from G1), plate boundaries | 8–9 |

`refinement.toml` holds the numbers; thresholds in "leaves" become km.
`max_level` stays 13.

**Signals** move into `sim` (one module), registered by id; the inspector
reads them from there. `relief` (height range within a window in km),
`discharge`, `coast_distance` (km), `boundary_distance` (km, crust grid),
`ice` (thickness and speed), `glaciated` (from the record, so a fjord
isn't coarsened away once the ice leaves), `mark_count` (0 until marks
exist). `biomass_gradient` is off: life cover is per ~580 km region and
would print that grid; it returns with a sub-region field.

**The pass runs every tick**, a little at a time:
1. Signals are computed for 1/`step_every` of the leaves.
2. Decide at most `max_changes` splits and merges, ordered by (priority,
   excess, key). This yields the new keys with no geometry yet (new in
   `sim-space`: plan a refine and coarsen without applying).
3. Build geometry, stencils, transfer and owners beside the next tick, on
   one dedicated thread (the sim's cores stay free).
4. Apply at the next tick boundary, waiting if needed, so timing never
   changes results: remap the `FieldSet`, `crust` and pending writes,
   re-prolong climate and cryosphere outputs, repair or remap the
   sea-distance cache. Silent length checks become asserts.

A remap rebuilds whole arrays, so it can't be spread inside a tick;
running every tick makes it an even cost instead of a beat. D3 measures
it (target ≤ 15 % of the median tick).

A pending plan is saved in the snapshot. Change classes `refine` and
`coarsen` (their `[[ease]]` rows exist) carry the leaf key and time; the
change list carries keys, not leaf indices.

**A new world** starts at the start level and refines until converged
before tick 0, ignoring `max_changes`, evaluating the generator's noise
on the new samples.

**Other readers:** `World::level()` becomes the stored start level.
Forecast clones freeze the tree. The app keeps a uniform display grid
(`numerics.display_level`, default 7), so frames and picking don't change
during D3–D4; the B inspector gets the real keys, and `ex region` (new in
D3) writes a hillshade map of a chosen area at leaf resolution. Step H1,
next after D4, removes the display grid and draws the tree.

### 3.4 Pacing and tick time

Today a tick is ~83 ms at level 7 (`ex profile -- 7 10`,
[0c worklog](../worklogs/2026-12-12-port-0c.md), before `ice-opt`).
Targets on the same machine, level 7 floor, budget full:

| After | Median tick | p99 / median |
|---|---|---|
| D4 | ≤ 110 ms | ≤ 1.5 |
| W (ice, record, wetlands in) | ≤ 145 ms, ice ≤ 20 ms of it | ≤ 1.5 |

Missing a target lowers `budget` (data), not the physics.

| Process | Change |
|---|---|
| climate | iterations spread over the ticks, published as tendencies ([port plan §2.4](port-plan-0c.md#24-solve--tendency-per-process-kind)) |
| gyres | iterations spread the same way |
| coast | staggered; scores are fields, the type is their argmax |
| plate dynamics and boundary solve | staggered across ticks (0c row 8); compaction and weight layout measured, spread if they spike |
| refinement | §3.3 |

**The pulse test** extends `sim::baseline::pulse`: Welch spectra, the
step-cost series, the seam ratio across stagger chunks, loop periods
derived from `schedule.toml` (the hand list in `baseline-defs.toml` goes).
`[pulse]` thresholds move from `app/assets/pace.toml` to a sim data file
that both read, since the sim's baseline needs them. It runs as
`cargo ex baseline -- pulse` and a release-only test.

The presentation-side reference recording, the stall injector and the
presenter-hash check (layer 1 requests #27, #29) move to layer 1 step 3,
which is what uses them.

## 4. 0e design

### 4.1 Rock columns

**Materials.** `rocks.toml`'s rows move into `materials.toml`
([data schemas §2.11](data-schemas.md#211-materialstoml-and-patternstoml)),
with a permeability column; the `Rock` enum becomes an interned handle.
Saves store names.

**Where ground lives.**

| Store | Holds | Moves with plates |
|---|---|---|
| particle column | rock layers above the basement | yes |
| leaf fields | loose cover: regolith, till, outwash, peat | no |

The basement isn't stored: it is the particle's `thickness_m` minus its
layers. Per particle also bedding dip and strike and a joint direction.

**What a leaf shows.** A particle is ~72 km; a leaf may be 1 km. The
leaf's exposed rock is the column **at the depth the leaf's surface lies
below the particles' mean surface** (the sub-grid anomaly of §3.1), so a
canyon or trough shows deeper layers in its walls. Bodies narrower than a
particle (a granite pluton, a quartzite ridge) are a share of the column,
placed by a seeded field in the plate's rest frame: the same on every
tree and every view.

**What moves columns.** Only the *bedrock* part of erosion strips them
(loose cover goes first, and isn't counted twice). Loose sediment becomes
a layer only when buried deeper than `surface.lithify_depth_m`, by setting
(sandstone, limestone, mudstone, evaporite, tillite from till, coal from
peat).

| Event | Column |
|---|---|
| ridge | new floor, empty column (the basement is the basalt) |
| arc and plume volcanism | volcanic layers |
| orogeny | metamorphism and pluton share at depth, exposed by later erosion |
| collision | the loser's layers on the winner's |
| crater | breccia and melt; excavation removes layers |
| subducted or removed particle | its column leaves the budget |

**Generator:** initial columns from `strata.toml` rows (age, latitude and
climate, setting), keyed by plate and a region fixed in its frame. Data
rows evaluated in Rust, since deposition uses the same rules every tick;
the schema goes in [data schemas §2](data-schemas.md). The canyon's fixed
column stays as a named column. Compaction keeps `keep_top` layers and a
new `keep_top_m` (100 m).

**What reads them.** `ground.rs` takes its bedrock from the column.
Erodibility is multiplied by the top material's `k`
(`surface.rock_erodibility_weight`). Bare land's albedo blends toward the
material's (`atmosphere.rock_albedo_weight`). `core:regolith_mix` is
stored (row 16). Weathering rate by rock (the CO2 sink) is not in 0e.

A **mass budget** covers every source and sink: stripped, deposited,
carried to the deep sea, lithified, dust lifted and dropped, impact
excavation, subduction erosion, removed slabs, volcanism, till, outwash,
calving.

### 4.2 Fine cells and ice speed

Explicit flow can't do this. Its stable substep falls with the square of
the leaf size, so 1 km leaves need thousands of times more substeps than
72 km ones, and at level 6 it already integrates ~1.25 kyr of a 100 kyr
tick. Ice on a 72 km view cannot make a valley glacier.

### 4.3 The ice solver

A tick (100 kyr) is far longer than ice takes to settle, so the sim wants
the **steady ice of the tick's climate**, not its time steps. Default
method: **balance flux** (Budd and Warner 1996; Le Brocq et al. 2006),
which costs like river routing:

1. Route each leaf's net mass balance down the ice surface, split among
   lower neighbours by slope and face length, with the slope smoothed over
   several ice thicknesses.
2. Thickness from flux by the shallow-ice relation
   `H = (q / (Γ |∇s|³))^(1/5)`, with a slope floor.
3. A few under-relaxed iterations per tick, warm-started; the ice eases
   toward the result with a response time.
4. Floating ice calves, as now. The ocean gives up exactly the water the
   ice holds.

G1 starts by testing it against the analytic dome profile and against
today's explicit solver run to convergence at level 7. If it fails
(oscillating domes, grid-locked flow), the fallback is an implicit
shallow-ice step (lagged diffusivity, conjugate gradient) on the ice
leaves. `ice-opt`'s faster explicit solver stays as the reference.

### 4.4 Glacial erosion and the record

**Cold phase.** A tick can't resolve glacial cycles, yet New England's
ground is that of ice that has left. So on a world with any ice, each
tick solves twice: the present climate (the ice you see), and a cold phase
(`ice.glacial_swing_k` = 5 K, lasting `ice.glacial_fraction` = 0.8 of the
tick, sea lowered by its ice). Ground inside the cold-phase ice and
outside today's is deglaciated country.

**Erosion.** Where ice is grounded, above or below sea level:
`E = K_g u_b^l` from the sliding speed (Herman et al. 2015), capped per
tick, weighted by each phase's time, times the material's `k`. It strips
loose cover, then bedrock, so valleys widen and overdeepen.

**Deposits.** The eroded mass is carried with the ice, keeping its source
composition (erratics). It drops as **till** under slow ice and at
margins; meltwater takes a share as **outwash**, which rivers carry on.

**Below sea level.** Ocean becomes the below-sea water *connected* to the
ocean; an enclosed overdeepening is a lake. A trough the sea can reach
after the ice leaves is a fjord.

**The record,** in two parts, both riding the plates:

| Where | What |
|---|---|
| per particle | last glaciated, greatest thickness, flow direction, total ice erosion, till source mix |
| rest-frame points at leaf spacing, capped | cold-phase margin and today's margin (age, flow direction), subglacial meltwater paths |

Layer 1 draws from it (step 4): U-valleys from the trough leaves, cirques at thin
ice on high headwalls, moraines along margin points (recessional ones
between the two margins), drumlins on till along the flow, eskers along
the meltwater points, kettles on outwash and till near margins, erratics
from the source mix. Marks M2 adopts the margin points as its `ice_max`
mark.

### 4.5 Wetlands

`core:wetland_fraction` (0–1 per leaf, derived, since bogs are smaller
than most leaves) from:

- water surplus (soil moisture, precipitation less evapotranspiration),
- flatness, measured over a fixed distance,
- drainage: material permeability (till and granite hold water, gravel
  drains),
- glacial disruption: till and outwash inside the record (kettle and
  inter-drumlin hollows), and lake margins.

`core:peat_m` is a stock on leaves: it grows with plant production on
waterlogged ground and decays in proportion to its thickness (Clymo
1984), so depth settles by flux at a few metres. Ice and rivers remove
it; burial makes coal. Today's climate-only peat guess in `ground.rs`
goes.

**Plants and look:** waterlogging cuts tree cover and favours mosses and
sedges, as data rows with a water tolerance (bog, fen, swamp forest are
combinations of wetness, temperature and nutrients). Ground colour and
gley come from the two fields.

### 4.6 The New England check

Mechanisms, and what must emerge from a world's history:

| Mechanism | Shows as | Built in |
|---|---|---|
| old orogeny, long erosion | worn, rounded ranges; exposed granite and schist; lone resistant peaks | E2 |
| continental ice and retreat | scoured rock, till, outwash, moraines, drumlins, eskers, erratics | G2 |
| ice below sea level, then flooding | rocky drowned coast, islands, a fjord | G2 |
| stripped ground, slow soil | thin stony soils | G2 |
| disrupted drainage | many lakes, bogs and swamps | W |
| cool wet climate | mixed conifer and broadleaf forest | life, existing; W |

`ex landscape` (new) scores a region on these. G2 and W test them on a
hand-set world (an old range on a cold coast, then warmed); T finds such
country on a real seed.

## 5. Steps and checkpoints

Each step is its own branch from `master`, merged when its checkpoint passes,
in this order. This table is the joint order of 0d, 0e and
[layer 1](layer1-plan.md#2-steps-and-checkpoints); `L1-n` is its step n,
`L1 #n` row n of
[its request table](layer1-plan.md#82-every-request-the-layer-1-specs-made),
and `row n` the 0c worklog's "Left to do" table.

| Step | What | Needs | Sessions | Seen |
|---|---|---|---|---|
| D1 | crust grid | 0c | 3 | |
| D2 | mesh-independent processes | D1 | 2 | |
| D3 | refinement live | D2 | 3–4 | B inspector, maps |
| D4 | pacing, pulse test, cell comparison | D3 | 2 | |
| H1 | the globe draws the tree (L1-2b) | D4 | 1–2 | **fine cells on the globe** |
| L1-1 | layer 1 foundations | 0c | 1–2 | |
| L1-2 | camera to the ground (rest of L1-2) | H1, L1-1 | 2 | **first zoom to the ground** |
| E1 | materials and columns | D1, L1-1 | 2 | |
| E2 | columns move and matter | E1, D3 | 2 | rock colour, layers in walls |
| G1 | ice on fine cells | D4, E2 | 2–3 | mountain glaciers |
| G2 | glacial erosion, deposits, record, fjords | G1 | 2–3 | U-valleys, fjords, lakes |
| W | wetlands | E2, G2 | 2 | wetland ground |
| T | tuning | the sim steps above | 3–4 | |
| V | verification and docs | T | 1 | |
| L1-3, L1-4 | pace; band 0 and 1 drawing with the glacial forms | E2, G2, W | 6–7 | moraines, drumlins, eskers, kettles |
| F | ocean and air layers | E2; before L1-5 | 2–3 | |
| L1-5 to L1-9 | microclimate, life, marks, bench, patch removal | layer 1's plan | 9–10 | |

**Why the ground view comes before rock columns.** L1-1 and L1-2 need
nothing from 0e ([layer 1 §8.1](layer1-plan.md#81-what-each-step-needs)):
the ground's height is the leaf elevation plus stateless octaves, and its
colour comes from today's setting-based rock. So the first view shows real
fine cells on placeholder ground. Rock columns are needed for drawing that
ground properly (L1-4), so E and G stay ahead of it, and each shows in the
ground view as it lands. They do need L1-1 first only because it moves
`rocks.toml` into `materials.toml`.

**D1. Crust grid** (§3.1; rows 9, 12). `Transfer`; tectonics on its own
space; then the share mixture and detail fade.
*Checkpoint:* after the restructure, `World::digest` unchanged at level 7
and the low-level tests unchanged; each transfer conserves
Σ thickness·area to 1e-12; `predictable_plates` set equal on a
hand-refined tree; drift of the share and fade stated on three seeds;
fine relief against plate speed reported.

**D2. Mesh-independent processes** (§3.2; row 11 if it bites).
*Checkpoint:* resolution test passes; drift at level 7 stated on three
seeds; cost check on a hand-refined tree written down with the budget it
allows.

**D3. Refinement live** (§3.3; rows 14 partly, 20; L1 #28, #31, #32).
Signals, plan and apply, remap of all state, snapshot `FORMAT` bump,
change classes, new-world refinement, display grid, inspector, `ex
region`.
*Checkpoint:* `ex refine_stats` (new) shows floor and budget held, stocks
and crust volume conserved, apply time; `ftest-all`;
`predictable_plates` with refinement (release); region and species cell
keys unchanged by a pass; play build with B showing refined coasts and
ranges.

**D4. Pacing and comparison** (§3.4; rows 8, 13, 17 partly, 21 if vectors
become state; L1 #26, #30 partly).
*Checkpoint:* `ex baseline -- pulse` passes with refinement on; D4 tick
target met; 1 and 16 threads equal, save and load with a plan pending
equals never saving. Then the roadmap's **equal or equally interesting
cells** comparison, before anything is tuned: uniform against adaptive at
the same leaf count (statistics, step time, pulse, `ex region` maps).
Report it to the owner; adaptive stands unless they say otherwise.

**H1. The globe draws the tree** ([L1-2b](layer1-plan.md#step-2-viewed-refinement-to-1-m),
taken first). Tiles address leaves by key with `sample_many`; frames carry
the keys; the smoother carries its keyframes across a tree change (a split
or merge shows as a cut until L1-3's eases); picking by key; the display
grid and lookup texture go.
*Checkpoint:* play build with refined coasts and ranges visible on the
globe, matching the B inspector; a run with passes landing shows no
flicker; drawn shape and colours don't change with the camera; frame time
within today's budget.

**L1-1 and L1-2.** As in [layer 1's plan](layer1-plan.md#2-steps-and-checkpoints)
(checkpoints K1, K2), with two things the adaptive tree adds to L1-2:
the octaves start at a wavelength that follows the local sample spacing
smoothly, so 1 km and 72 km areas have neither a gap nor doubled relief;
and a pass under a walker doesn't move the ground at eye height by more
than it moves the leaf. The patch goes off by default here (L1-2f), so
close-ups lose its gullies and rock colour until E2 and L1-4.

**E1. Materials and columns** (§4.1; row 15; L1 #33–#35). The rows are
already in `materials.toml` (L1-1); E1 adds permeability, replaces the
`Rock` enum and builds the columns.
*Checkpoint:* canyon and `tests/rocks.rs` unchanged; digest unchanged
apart from new state; `ex column` (new) at 0 and 500 Myr; snapshot round
trip, size (columns ~40 MB at 150k) and step time stated.

**E2. Columns move and matter** (§4.1; row 16; L1 #36, #38, #39, #40's
top material and regolith).
*Checkpoint:* the mass budget closes; a canyon on a refined tree shows
layers in order down its walls; an old range shows exposed pluton rock;
drift from erodibility and albedo stated on three seeds; play build
(ground colour follows rock).

**G1. Ice on fine cells** (§4.3). The solver test, then ice on leaves and
the `ice` refinement criterion.
*Checkpoint:* dome profile within 10 %; a valley glacier in a 1 km-leaf
mountain test flows down the valley; ice volume and ocean water balance;
ice ≤ 20 ms; drift stated.

**G2. Glacial erosion and record** (§4.4).
*Checkpoint:* on the hand-set world, after a cold phase and warming:
troughs with flat floors and steep sides, a flooded trough joined to the
sea, enclosed basins holding lakes, till and outwash in place, margin and
meltwater points on the plate after 2 Myr of motion; mass budget closes;
`ex region` maps for the owner.

**W. Wetlands** (§4.5).
*Checkpoint:* peat settles (no runaway) over 10 Myr; wetlands on flat wet
till and lowlands, not on slopes or gravel (maps); `ex landscape` on the
hand-set world; W tick target; play build (wetland colour and cover).

**T. Tuning** (rows 1, 2, 4, 37–39; 0c owner decisions 8 and 9). One pass
for everything that moved: refinement, rock, ice, wetlands. Targets: the
[baseline fixture](../crates/sim/tests/fixtures/baseline-defs.toml) as
hints, Earth feel first. Cold climate at 500 Myr, ocean ages, plate
speeds, land share, cloud cover, long rivers, closed basins, CO2
freeze-out, `K_g` and the cold phase, peat rates. The fixture run moves to
level 7.
*Checkpoint:* `ex baseline -- check 7 500 plates` with every miss inside
tolerance or explained; new fixture; pulse test passes; a seed with New
England-like country, seen on the globe and from the ground; play build for
the owner.

**V. Verification.** Determinism set and `crossplatform.ps1` on an
adaptive world (needs the Linux host; otherwise recorded open, roadmap
B4), rustdoc, roadmap rows.
*Checkpoint:* `ftest-all`, `cargo lint`, `cargo docs`.

**L1-4's glacial forms** (new in layer 1's plan as 4g): the features of
§4.4's record, and the wetland look.

**F. Ocean and air layers** (later, not dropped). After layer 1 steps 1–4,
which don't need them, and before step 5, which does (L1 #37, #40
salinity and clarity).
- Ocean, four layers on the climate view: temperature and salinity,
  moved by the gyre currents with a horizontal diffusion knob, and
  overturning as box exchange between the deep and high-latitude mixed
  layers. Without transport they would drift without bound. No feedback
  into the climate.
- Air, four layers derived from the climate solve: near-surface stability,
  cloud fraction, humidity, lightning for fire (row 24).
- Ocean or air cells finer than the climate view come after that, when
  something needs them.

*Checkpoint:* salt conserved; climate fields unchanged; cloud mean
0.4–0.7; inversions over winter poles and cold currents.

**Layer 1's other requests:** #27 and #29 move to layer 1 step 3 (§3.4);
#30's µ series waits for layer 1 step 5; #32 counts zero until marks
exist.

## 6. Build-free work in parallel

| While the slot builds | Build-free |
|---|---|
| D1–D2 | layer 1's `scenes.toml` and material rows; `strata.toml` rules |
| D3–D4 | `refinement.toml` in km; the frame and smoother changes H1 needs |
| H1, L1-1, L1-2 | permeability; the ice solver write-up and its test cases |
| E1–E2 | glacial and wetland constants with Earth sources; wetland plant rows |
| G–W | tuning probes; the `ex landscape` measures; 4g's features |

A new table is checked only once its Rust loader is published; until then
parse it with Python's `tomllib`. Two agents at most, one building.

## 7. Estimates

In build sessions (one usage window with the build slot), counted from the
start of D1:

| Milestone | Part's sessions | Total by then |
|---|---|---|
| 0d done (D1–D4) | 10–11 | 10–11 |
| **globe shows fine cells** (H1) | 1–2 | **11–13** |
| **first zoom to the ground** (L1-1, L1-2) | 3–4 | **14–17** |
| rock columns (E1–E2) | 4 | 18–21 |
| ice, fjords, wetlands (G1, G2, W) | 6–8 | 24–29 |
| tuned and verified (T, V) | 4–5 | 28–34 |
| pace and ground drawing (L1-3, L1-4) | 6–7 | 34–41 |
| ocean and air (F), rest of layer 1 | 11–13 | 45–54 |

Build-free sessions run beside them, about one for every two.

## 8. Risks

1. **Tick cost.** The floor keeps today's 98k leaves and adds refinement,
   columns, a second ice solve and wetlands. The levers are `budget` and
   the per-priority levels.
2. **The ice method** (§4.3) is chosen on paper. G1 tests it first.
3. **Budget starves the fine places:** 1 km is ~10,000 km of line at
   most. If fjords and mountain glaciers come out coarse, raise the budget
   or their priority.
4. **Sub-grid relief and plate motion** (§3.1). The fade is a model, not
   transport. If ranges smear or stick to the planet frame, use a finer
   crust grid (4× particle cost), then detail samples in plate frames.
5. **Resolution dependence** of erosion, lakes and deposition: tested in
   D2 before refinement is on.
6. **One tuning pass for four sources of drift.** Each has an off switch
   (budget at the floor, rock weights 0, `K_g` 0, no peat).
7. **The first ground view is on placeholders** (setting-based rock,
   preset detail, no eases, patch off) until E2 and L1-4.
8. **Parallel work in `cryosphere.rs`** (`ice-opt`) against G1.

## 9. Decisions

### 9.1 Approved by the owner (2026-12-13)

Never coarser than ~72 km and ~1 km where warranted, with cost budgeted;
fine cells where there is ice; ocean and air refinement deferred; glacial
landforms and fjords, wetlands, New England as the reference; human scale
moved up (the globe and the first ground view follow 0d).

### 9.2 For the owner

Each has a default, so nothing blocks.

1. **Ocean and air layers move to F,** during layer 1. "Refinement
   deferred" could mean only their fine cells. *Default:* the whole step,
   since nothing before layer 1 step 5 reads them. If not meant, F goes
   after E2.
2. **The tick may reach ~145 ms** (1.75× today) for the finer world.
   *Default:* yes.
3. **Human scale before rock.** "Move human scale up" is read as: globe
   and first ground view right after 0d, with rock, ice and wetlands next
   and the drawing of them after. *Default:* this order. The other reading,
   all of layer 1 before 0e, would draw bands 0 and 1 on placeholder rock
   and redo them.
4. **A cold phase each tick** stands for glacial cycles (5 K, 80 % of the
   time). *Default:* on. Without it deglaciated country only appears over
   millions of years, and buried by little record.
5. **Ice is solved for its steady state,** not stepped through time.
   *Default:* yes.

### 9.3 Taken unattended

*Reverse* says how to undo each.

6. "Fine cells where there is ice" means margins, fast ice and mountains
   to 1–2 km, flat sheet interiors to 18–36 km: a 1.5×10⁷ km² sheet at
   level 9 alone is ~46k leaves. *Reverse:* raise the interior level and
   the budget.
7. Budget 150k, not the review's 100–120k: the floor alone is 98k.
   *Reverse:* data.
8. Crust grid as its own `Space` at the start level. *Reverse:* a view of
   the leaf tree.
9. Passes every tick, built one tick ahead. *Reverse:* batches (a beat).
10. Rock on particles, loose cover on leaves, basement implicit, narrow
    bodies from a rest-frame field. *Reverse:* leaf columns that travel
    with plates.
11. The fine record is rest-frame points, not particle values.
    *Reverse:* marks only, once M2 exists.
12. Strata rules are TOML rows evaluated in Rust, not Luau. *Reverse:* a
    Luau hook at creation.
13. D8 water routing stays. *Reverse:* MFD with sim-space gap G11.
14. No rock-dependent weathering, peat carbon or wetland methane yet.
    Each moves the climate equilibrium. *Reverse:* a factor on the CO2
    sink, a flux to the carbon and CH4 stocks, then a climate regression.
15. Adaptive cells are the default after the D4 comparison. *Reverse:*
    budget at a uniform count.
16. Pace (L1-3) waits until after V, since no sim step needs it; a tree
    change shows as a cut until then. *Reverse:* L1-3 right after L1-2 (2
    sessions later for rock and ice).
