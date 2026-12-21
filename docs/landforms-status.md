# Tectonic landforms: status (2026-12-03)

> **2026-12-20:** the focus patch, the `landforms` example and the patch tests named below were removed (cleanup 2). The fault and karst rules live on in `crates/sim/src/landforms/`.

> **Now (2026-12-05):** Partly done: B and C are in master. Part A (proxy), A4, C1 feedback and D are open. Strike-slip is on hold. See the [roadmap](roadmap.md) for order and open decisions.

Branch `landforms` (from master 16c6cb0), worktree
`.claude/worktrees/landforms`. It builds Parts B and C of
`docs/deprecated/tectonic-landforms.md`. Part A is skipped on purpose, because it
needs long calibration runs; a labelled proxy stands in for it.

## Commits

All three commits were signed. None failed, so `docs/patches/` was not
needed.

| Commit | What |
|---|---|
| `8734947` | B1/B2/C1/C2: regime proxy, sub-tile faults, karst per cell and in the patch, tests, `cargo ex landforms` |
| `47da9a5` | Strike-slip in the patch by whole-cell shifts (a proof, not wired in) |
| `2340c90`, `ac41c9c` | This file, and a status section in `docs/deprecated/tectonic-landforms.md` |
| `ad74dd8` | Owner follow-up: `Alluvium`, `Evaporite` and `solubility` in rocks.toml; `Setting::{Rift, BasinRange, FoldThrust, Transform}` for faulted patches; viewer labels |
| (docs) | Status updated for the follow-up |

## What was built

**Super-tile (`crates/sim/src/landforms.rs`).** It is derived on demand and
never stored, so snapshots, plates and climate don't change.

- `Regime` {Stable, NarrowRift, WideRift, FoldThrust, Transform} and
  `Deformation` {regime, axis, rate, total, proxy}, read through
  `trait DeformationSource`.
- `BoundaryProxy` (the **proxy for Part A**). In order:
  - Ocean floor is stable.
  - Continental crust at or beside a converging boundary is fold-thrust.
  - Continental crust at or beside a spreading boundary is a narrow rift.
  - A plate edge with |v_t| > 2|v_n| (computed locally from the two plates'
    velocities, a stand-in for A1) is a transform.
  - Crust thicker than 45 km of `tectonic_m` with no convergence within two
    rings is a wide rift (stand-in for orogenic collapse, A3.1).
  - Continental crust two to three rings behind a trench that consumes
    ocean floor older than 60 Myr is a wide rift (stand-in for back-arc
    extension, A3.2).
- `karst_at` (C1) multiplies three terms:
  - lithology: the soluble share of the bedrock;
  - climate: runoff above 0.1 m/yr, no frozen ground, plants adding soil
    CO2;
  - base level: soluble thickness limited by the height above the sea or
    the lowest neighbour.
  It returns the karst fraction, style (doline or tower), underground
  share of runoff and denudation rate.

**Faults (`crates/sim/src/landforms/faults.rs`), B1 and B2.**

- Ownership: each fault is owned by (world seed, plate, rest-frame cell).
  Faults are drawn on a lattice in the cell's rest-frame tangent plane and
  kept only when their midpoint falls inside that cell. Because of this,
  faults travel with the plate, and any point's fault field is a pure
  function of its direction. Sums run in (plate, owner, index) order.
- Per regime:

| Regime | Slip | Dip | Spacing | Polarity |
|---|---|---|---|---|
| Narrow rift | normal | 60° | 40–60 km | one per cell (half-grabens) |
| Wide rift | normal | 55° | 15–30 km | per cell, or alternating per line for horst and graben |
| Fold-thrust | reverse | 30° | 5–15 km | one per cell |
| Transform | strike-slip | – | 30–60 km | – |

  Polarity flips across cells, which act as the accommodation zones.
- Shape and size:
  - Strike follows the cell's axis, ±10° per cell.
  - Segment lengths follow a power law.
  - Segments overlap at relays or leave small gaps.
  - Displacement is γ·L, with γ chosen per line so that heave sums to
    total strain × width (rule 1).
- Uplift profile: the up side carries a_up and the down side 1 − a_up,
  each falling off quadratically, with a_up·w_up = (1 − a_up)·w_down. That
  makes the field zero-mean per transect (rule 2). A (1 − r²)² taper brings
  it to zero at the tips.
- Patch: `Patch::from_world` gathers the faults and adds their rate to the
  uplift while the regime is active, for `PROXY_ACTIVE_YR` = 5 Myr (rule
  4). After a spin-up of 5 Myr or more, throw equals what was recorded.
  The rock frame (`lifted`) rises with the uplift, so strata step across
  faults and blocks tilt without a separate offset call.
- Patches over deforming ground take a faulted setting by the centre's
  regime (`patch_setting`, added in `ad74dd8`): NarrowRift → `Rift`,
  WideRift → `BasinRange`, FoldThrust → `FoldThrust`, Transform →
  `Transform`. Stable ground keeps what `setting_at` gives.

**Karst in the patch (`crates/sim/src/landforms/karst.rs`), C2.**

- Dissolution:
  - Diffuse lowering is κ·runoff·solubility, with κ = 2.5e-5 m per m of
    runoff, faded out within 30 m of base level. It never goes below base
    level.
  - Doline bowls are dissolved by the water each sink swallows
    (4e-5 m³ of rock per m³ of water, at most 2 mm/yr).
- Doline sites:
  - placed on a 1.5 km joint lattice, and more densely along fault traces;
  - their positions are a pure function of the world, so patches agree on
    them.
- Active sinks:
  - A sink is active only on soluble rock.
  - It acts as an outlet for routing only; it still rises and erodes.
  - Sinks that a river reaches (more than 1e7 m³/yr) are flooded for good.
- Springs:
  - Springs rise at the four lowest contacts of insoluble rock below
    soluble rock.
  - With no contact in the patch, the water drains underground to the
    lowest outlet.
  - Water is conserved, with a lag of one routing.

**Hooks in `landscape.rs`.** These changes are small and additive: two
`Option` fields (`faults`, `karst`), the fault uplift term in `step`, the
karst routing inputs around `route`, one `dissolve` call after `produce`,
and the fault and karst setup in `from_world`. The test plateau gets
neither, so existing behaviour there is unchanged.

## Numbers (`cargo ex landforms -- 5 1 20 2`, level 5, seed 1, 2 Myr)

- Land cells by regime: 1810 stable, 83 narrow rift, 302 wide rift, 51
  fold-thrust, 96 transform.
- Continental `tectonic_m`: p50 38 km, p90 45 km.
- Fault statistics:

| Regime | Length p50 / p90 (km) | D/L p50 | Max throw rate (mm/yr) | Max D (km) |
|---|---|---|---|---|
| Narrow rift | 89 / 90 | 0.037 | 0.87 | 4.3 |
| Wide rift | 38 / 80 | 0.018 | 0.55 | 2.8 |
| Fold-thrust | 37 / 60 | 0.021 | 0.42 | 2.1 |
| Transform | 198 / – | – | slip up to 12 mm/yr | – |

- Karst: 246 land cells have a karst fraction above 0.02; 77 of them are
  tower style.
- Pictures (`out/landforms_*.png`):
  - Wide rift: a clean normal-fault scarp, the hanging wall dropped and the
    fault dying out at its tip.
  - Fold-thrust: parallel thrust scarps that the rivers cross.
  - Karst: doline sites scattered over a limestone plain.

## Visual check in the app

I ran `PLANETSIM_DEMO=focus cargo fast` on the fast build.

- The patch was cut at cell 33824, about 1.9 km up, and rendered with no
  errors (`out/demo-0*.png`).
- The demo only reaches about 0.1 Myr of patch time, so fault throw is at
  most a few tens of metres there and no scarps show yet.
- To judge the faults by eye, let a patch run through its 6 Myr spin-up,
  over a rift or Basin-and-Range cell.

## Tests

`cargo ftest`: all pass.

- lib: 56
- determinism: 3
- ground: 2
- landforms: 10 (new)
- patch: 13
- the other test files: all pass
- `predictable_plates`: skipped by its own gate, because no plate files
  changed

`cargo lint`: no warnings in the changed files. The warnings left are older
ones elsewhere in `sim` and `app`.

New tests (`crates/sim/tests/landforms.rs`):

- faults only where the regime allows (none on cratons or ocean floor);
- faults repeat exactly, and the seed matters;
- offsets are plausible (median D/L 0.008–0.06, throw rate < 3 mm/yr,
  D < 8 km, zero-mean profile);
- heave sums to the recorded strain (within the test's tolerance);
- neighbouring patches agree at the seam, bit for bit, for both the fault
  field and the doline sites;
- karst needs soluble rock and water;
- patch karst: sinks sit on limestone and springs below it, and runs
  repeat exactly;
- patch karst needs water;
- a faulted patch cut from a world is deterministic, and a stable cell
  gets no faults;
- strike-slip offsets a trench.

## Proxies to replace (Part A)

- `landforms::BoundaryProxy`: replace it with a `DeformationSource` that
  reads the A2 strain field. Nothing downstream changes.
- `PROXY_ACTIVE_YR` (total = rate × 5 Myr): replace it with each cell's
  recorded `strain_total`. Faults already take their active time from
  `Deformation::active_yr()`. `PatchFaults::until_yr` is the longest of
  those times; with per-cell histories, either keep a rate field per
  active time or let the faults stop one by one.
- `COLLAPSE_THICKNESS_M` and the back-arc rule: replace them with the A3
  stock-and-flux balance.
- The transform test in `edge_motion` repeats A1 locally; replace it with
  the stored normal/shear split and `Boundary::Transform`.
- `patch_setting` picks the faulted settings by regime for patches only.
  When Part A exists, `setting_at` could pick them too, and the globe would
  then use their `bedrock_parts`.

## Follow-up (owner, 2026-12-03): rock data, settings, wide rifts

The owner answered:
- **Strike-slip wiring: on hold at the owner's request.** It stays a test
  only (`patch::shear` and its test). Nothing was wired, so nothing had
  to be reverted.
- **Rock data and settings: done** (`ad74dd8`):
  - `rocks.toml` gains a required `solubility` for every rock, and two new
    rocks with full entries: `Alluvium` (basin fill, solubility 0.05) and
    `Evaporite` (salt and gypsum, solubility 1.0, yield 0.1). `Props`
    gains `solubility`.
  - New settings and their rock columns:
    - `Rift`: basalt flows over the platform strata, with a salt bed about
      300 m down.
    - `BasinRange`: 120–200 m of alluvium with evaporite lenses over the
      strata. Footwalls bring the strata up on their crests.
    - `FoldThrust`: the platform strata folded.
    - `Transform`: steep, sheared bands of sandstone, shale and schist.
  - `ground::bedrock_parts` gives each new setting a mix, and the globe's
    ridge control gets values for them.
  - The viewer labels them in `app/src/patchview.rs`.
  - `landforms::solubility(rock)` and `GroundLithology` read rocks.toml:
    the bedrock parts are weighted by each rock's solubility.
- **Wide rifts: accepted.** The stand-in makes about 10 % of land cells
  wide rifts (302 of 2915 at level 5). The owner accepts this until Part A
  replaces the stand-in.

**What changes in current results:**
- Globe: no change. `setting_at` is unchanged, so `ground` and the globe
  colours never see the new settings yet.
- Existing rocks: no change in behaviour. Their solubility values equal
  what the old mineral formula gave (CapLimestone 0.82, MassiveLimestone
  0.75, Mudstone 0.10, the rest 0), and no erosion property changed.
- Karst per cell: the same up to rounding. The summation order changed, so
  the fraction differs in the 16th digit, which is enough for karst patch
  runs to diverge in detail (cell 7330: 21 active sinks after 2 Myr instead
  of 36; similar totals).
- Patches cut from a world over deforming ground: different results. They
  now use the new columns instead of Platform or Orogen. For example, the
  wide-rift test patch erodes more in its soft alluvium (relief after 2 Myr
  1934–2559 m, against 2005–2561 m before).
- The test plateau: unchanged.
- Tests: all existing tests still pass. `tests/landforms.rs` has 11 tests
  now (new: rocks carry solubility, and the faulted settings show the new
  rocks).

## Rock-to-ground wiring

The brief said the `rock` branch was unmerged. In fact `rock` is already an
ancestor of master (16c6cb0), so its material table (`data/rocks.toml`,
`Props`, `Composition`) is in this branch.

What isn't in yet is the owner's decision that `Alluvium` and `Evaporite`
get material entries with a solubility. Until then:

- Done in `ad74dd8`: `landforms::solubility` reads rocks.toml, and
  `Alluvium` and `Evaporite` exist.
- `landforms::GroundLithology` reads `ground::bedrock`, which I made
  `pub(crate)`. When tier 1 layer stacks or a carbonate stock exist,
  implement `Lithology` on them instead.
- Playas: the patch's existing salt crusts on closed lakes stand in. When
  `Evaporite` / `Alluvium` exist as rocks, graben floors could deposit them
  as rock (B2's "closed basins").

## Strike-slip outcome

**It works as a proof, it's cheap, and it is not wired in. Wiring is on
hold at the owner's request (2026-12-03); it stays a test.**

What it does: `patch::shear::Shear` shifts per-cell state by whole cells,
semi-Lagrangian, whenever a cell's rounded displacement changes.

What the test shows: at 1 cm/yr over 100 kyr, a marker trench is offset by
exactly ±5 cells on the two sides of the fault, keeps its full depth, and
the patch keeps running with erosion between shifts.

Cost: one gather of about ten fields per shift. At 1 cm/yr and 200 m cells
that is one shift every ~40 kyr, which is negligible.

It is not wired into `Patch::step` or the viewer because that is messy in
these ways (a decision for the owner):

- Private transient state is not advected (sediment in transit, dissolved
  salts). Karst sites (cell indices) are not advected either.
- Inflows and the river's exit stay fixed at their edge cells.
- Ground entering across the patch edge copies the edge.
- The vertical fault field is shifted with the block, which is only right
  for faults on the moving side.
- The velocity field already exists (`FaultSample::shear`, a rest-frame
  vector), but turning it into patch axes and calling `advance` from
  `step` is one more hook into the shared patch code.

## Not done

- Part A, A4 (closed-basin fraction, rift shoulders, fault-damage
  erodibility, transform valleys) and Part D.
- C1's globe effects: denudation, underground runoff and lower fertility
  don't feed back into the world.
- Poljes and towers are not coded. They should emerge (polje: graben floor
  on insoluble rock with sinks around it; towers: long humid-tropical
  dissolution) but haven't been checked over a long spin-up.
- Accommodation zones are cell edges: polarity flips at cell boundaries,
  not at mapped transfer zones.
- Ocean floor gets no faults (no abyssal hills).

## Owner decisions

All three are answered (2026-12-03):
- Strike-slip wiring is on hold; it stays a test.
- The new rocks and settings are built (`ad74dd8`).
- About 10 % of land cells being wide rifts is accepted while the
  stand-in is in use.
