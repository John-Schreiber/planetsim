# Replan: adaptive samples, human scale first

*Status: accepted as the new roadmap queue (owner, 2026-12-11). Layers 0
and 1 are the plan. Layers 2–5 are provisional: once the low-level work is
done, the old roadmap is re-evaluated in the new context and these layers
are rewritten from that review.*

The owner set this order: adaptive samples instead of a regular grid,
then human scale first, then work outward through the game, life and
graphics layers. Everything deferred or on hold is undeferred and placed
below. The [roadmap](roadmap.md) holds the queue and status. This page
keeps the reasoning. Ideas behind it are in
[growth directions](growth-directions.md): §8 (replace the focus patch,
the scale ladder, marks), §1h (orders, realms and pyramids) and §9
(roguelike actions).

**Ground rules from the owner (2026-12-11):**
- Existing saves and scenario snapshots need not load. The migration may
  be a big bang if that costs less work than a staged one.
- This replan is the new roadmap. After layers 0–1, the old queue (G/S/U
  packages) is reviewed against the new base, item by item.

## Why this order

The sim and the renderer grew top-down: a ~120 km icosphere sim, then
detail added downward until something gave out (the focus patch, LoD
octaves, "below 64 km" fixes). Every close-up feature was built twice,
once for the globe and once for the patch, and close-ups still feel like
another game. Building the world representation first, and then the
closest scale, means:
- every later layer is built once, on the final representation (the
  roadmap's "build only once" rule, applied to the base);
- the human-scale layer's needs set what the outer layers and the sim
  must provide;
- physics tuning (CO2 freeze-out, Earth-today drift) isn't done twice;
- plates are touched once, not twice (see "Plates as particles, now").

The cost: visible progress on game and life waits behind two foundation
layers. "Parallel work" lists what can run meanwhile.

## Layer 0: adaptive samples

### Volume or shells? Shells: a surface tree with columns

A true volume (a 3D octree of the planet's interior, oceans and air) is
not needed, and the budget is better spent elsewhere. Nothing the game
simulates needs 3D cells:
- **Solid earth:** plates are kinematic and the mantle is a box model
  (Early Earth: mantle temperature, lid regimes). What varies with depth
  is the *rock record*: layers with a material, a thickness and an age.
  That is a 1D column, not a volume.
- **Ocean:** thermohaline circulation, anoxic bottom water and plankton
  depth need about four layers (mixed layer, thermocline, deep, bottom),
  not a 3D grid.
- **Air:** the lapse rate, cloud decks, inversions (katabatic pooling,
  foehn) and aurora height need about four layers (boundary layer, free
  troposphere, tropopause and stratosphere, upper), the same way.
- **Caves, overhangs, arches** at human scale are viewed detail, made by
  stateless functions where the rock column says karst or lava tubes.
  They are never sim state.

So the structure is **an adaptive quadtree on the cube-sphere surface,
with a column of concentric shell layers under (and over) each node**,
2.5D rather than 3D. Columns adapt by splitting or merging layers where
they have structure (a thick sedimentary stack, a stratified sea), not
by adding cells.

**Budget, as a ballpark:** about 100–200k stored surface nodes, each
with ~24 rock layers on its crust particle (~12 B each), 4 ocean layers
and 4 air layers (~16 B each). That is about 40–80 MB. A true octree
with the same horizontal detail would cost one to two orders of
magnitude more, mostly in empty or uniform rock and air.

The surface tree shares its keys with the CDLOD tiles, so sim samples,
tiles and marks share one address (a Morton code per face), with no
cell-lookup texture and no seam between sim and renderer. Samples are
jittered by blue noise inside each node, so the grid doesn't print on
the world.

### Plates as particles, now

**Yes: crust as particles in layer 0, SPH forces later.** Porting to the
new tree means rewriting how crust is sampled anyway. Today each plate
keeps crust in its rest frame and is resampled onto the mesh every plate
step. Writing that resampler again for the quadtree, then replacing it
with particles later, would touch plates twice.

The split:
- **Crust particles (Lagrangian) own the solid earth:** thickness, age,
  crust type, plate id, and the **rock column** (the tier 1 geology
  record). Strata then ride with the crust by construction, which is
  what rock to ground phase 8 and S6 need. Marks on solid ground (a
  crater, a lava field, a scarp) anchor to particles, so they drift with
  their plate.
- **The surface tree (Eulerian) owns everything that flows:** water,
  sediment in transit, climate and air, ocean layers, nutrients, life.
- **Each plate step:** particles move by their plate's exact rotation
  (rigid kinematics, Euler poles from today's dynamics), then they are
  binned into tree nodes. Erosion strips layers from the columns under a
  node, and deposition adds layers.
- **Ridges insert particles and trenches remove them,** and a removed
  column can feed arc magmatism.
- **Stored refinement** follows particle density and the other sim
  criteria.
- **Deferred to later as an addition, not a rewrite:** SPH pressure and
  viscosity forces in deforming zones (wide orogens, microplates,
  strike-slip as emergent motion). They act on the same particles, so
  adding them later touches nothing else.

Rules kept:
- plate decisions don't read surface state (`tests/predictable_plates.rs`);
- particles are ordered by id, binning uses a spatial hash with a
  deterministic order, and there are no parallel float reductions.

This is DESIGN 10's hybrid (phases 1–2): rigid kinematics with crust on
particles. The particles are binned into the tree rather than being its
generators, which keeps the tree's keys shared with LoD.

### Two kinds of refinement

1. **Stored refinement** depends on sim state only, never the camera:
   relief, coast distance, discharge, plate stress, particle density,
   life density, marks. These nodes are simulated, saved and identical
   on every machine.
2. **Viewed refinement** goes from the deepest stored node down to human
   scale (~1 m), around the camera. It is stateless (the stored nodes,
   particle columns, seed and marks), never saved, and regenerates
   exactly on return.

### Making it work

- **Linear quadtree:** nodes in sorted arrays by Morton key, not
  pointers. This gives ordered parallel traversal (rayon) and a
  deterministic order for reductions.
- **2:1 balance, finite volume:** neighbouring leaves differ by at most
  one level, and fluxes conserve mass and energy across levels.
- **Refine and coarsen conserve:** stocks split by area and sum on merge,
  and intensive fields interpolate. Tests check totals.
- **Isotropy:** jittered samples, multiple-flow-direction routing
  weighted by true angles, diffusion weighted by real face lengths. A
  test measures river direction bias on a flat, noisy plane.
- **Cube seams:** from the cube-sphere topology, as CDLOD already does.
- **One tree for all:** climate and life regions are coarse levels of
  the same tree, not separate icospheres.
- **Planet size cap:** depth from face root to ~1 m is about
  log2(π/2 × R / 1 m), ~23 levels for Earth, of which perhaps 10–14 are
  stored (level 10 ≈ 9.8 km, level 14 ≈ 0.6 km on Earth),
  stored. `planet.radius`'s `max` is capped by the band 0 bench test.
- **Snapshot:** sparse nodes plus particles. A `FORMAT` change, and old
  saves are dropped (owner, 2026-12-11).

### Migration: big bang, on a branch

Old saves need not load, so a staged migration (an interface both the
icosphere and the tree implement, with dual runs) costs more work than
it saves. Instead:

1. **0a. Baseline.** On today's master, record the numbers the new world
   must match or beat: `compare` statistics (hypsometry, river length
   distribution, plate speeds, ocean ages, climate means, crust share) on
   three seeds, step time and frame bench. They become a test fixture
   with tolerances, so no icosphere code needs to survive to compare
   against.
2. **0b. Build `sim-space`** (new crate between `sim-core` and `sim`):
   the quadtree, columns, crust particles, sampling and neighbour
   queries, `locate`, refine and coarsen, and Morton keys shared with the
   tiles.
3. **0c. Port in one pass,** on one branch: tectonics to particles, then
   erosion, routing, isostasy, coasts, climate, ocean and gyres, life
   regions, impacts, render fields, then the app's readers. The icosphere
   `Mesh` and the plate rest-frame maps are deleted, not kept beside the
   new code. The branch is broken until the port is done, which is
   acceptable on a branch.
4. **0d. Make it adaptive and tune** to the baseline fixture. Then run
   determinism and the cross-platform hash.
5. **0e. Shells:** rock columns (with 0c), then ocean layers, then air
   layers when the graphics layer needs them.

Rough size: the sim has about 44 files that use the mesh and the app
about 22. A big bang means one long branch and one large merge, instead
of every module being changed twice.

### Pulled in from the previous queue

The owner said (2026-12-11) that valid, current items from the old
roadmap can be pulled in where they make sense. The roadmap's work-order
table lists them per step. The main ones:
- **0a:** the frame bench, `perf-baseline` and the Earth baseline tests
  feed the fixture.
- **0b:** `In<U>` units (DESIGN 17a) and one declaration per field (DESIGN
  22) from the start, and the crate split (U3) through `sim-space`.
- **0c:** the thermostat audit (DESIGN 7a) is done as each module is
  rewritten, so every regulating loop is a stock and flux on the new
  tree. Tectonic landforms B/C, forecasts (DESIGN 15) and routing (DESIGN
  16) are ported, not redesigned.
- **0d:** the climate and gyre cadences (T2) and the cross-platform check
  (DESIGN 17).
- **0e:** S6's tier 1 record and data table H become the particle rock
  columns, and rock erodibility and albedo (rock to ground 6) come with
  them.

### Undeferred items placed here

- **DESIGN 10 (variable mesh and particles):** the adaptive tree replaces
  the variable Voronoi mesh. Crust particles are built now. SPH forces
  come later as an addition.
- **The sampling interface** ([growth §8a](growth-directions.md)) is part
  of 0b.
- **One source of truth leftovers:** `CRATER_RATIO` (with marks in
  layer 1), and data table H (the strata generator becomes how particle
  columns are built).
- **Crate split:** `sim-space`.

## Layer 1: human scale first

### What

Band 0 (~1 m, view to ~100 m) and band 1 (~10 m, view to ~1 km) of the
[scale ladder](growth-directions.md#the-scale-ladder-planned-from-human-scale-outward),
built first and to a finished look, on placeholder inputs where the outer
layers don't exist yet.

1. **The band 0 spec:** four to six reference scenes (a lava field, a
   pale-mat shore, a burned slope, a weird forest, a karst upland, a
   glacier front). Each has a mock-up, and a list of the inputs it needs
   from outside: substrate, regolith and moisture, local climate, the
   life roles present, recent events. **These lists are the requirements
   for layers 2–5.**
2. **Viewed refinement down to 1 m:** stateless surface material, micro
   relief and water edges from the stored nodes. Camera-relative f64
   positions on the CPU and tile-relative f32 in shaders. Person-height
   walking on W A R S (the keys exist; see `controls.toml`).
3. **Microclimate function** ([growth §3](growth-directions.md#3-amplified-consequences-and-local-weather)):
   aspect, foehn, cold pooling, frost hollows. It feeds the look and the
   later vegetation.
4. **Placeholder life instances** by role (harvester, mover, shaper),
   drawn from whatever the current life model provides, so the scenes are
   alive before layer 4 replaces the model.
5. **Marks:** the persistent record, craters first (absorbing the
   [impacts plan](deprecated/impacts-plan.md)'s "craters that stay" and removing
   `CRATER_RATIO`'s copy), then burns, lava, scarps and landslides.
6. **Band 0 frame bench** and the planet-size cap test.
7. **Retire the focus patch** (`sim::patch`, `patchview`, LoD phase 6's
   patch textures). The patch's jobs move as listed in
   [growth §8](growth-directions.md#what-the-patch-does-and-where-each-job-goes).
   Rock to ground's chain (regolith, fertility, colour) is re-pointed to
   sample points.

### Pulled in from the previous queue

Impacts plan steps 1 and 5, the rock-to-ground chain on sample points,
the close-up look's goals, G3's close-up budget (as the band 0 budget),
G0's generated shader constants for the Rust twins, procedural
vegetation B as role placeholders, and the camera keys and feel
(DESIGN 25).

### Superseded by layers 0–1

- **Focus patch:** the patch overlay (done), G2 phase 6 (interim until
  step 7), V3 (bigger patch), LD5/RC1–3 patch-specific coast fixes.
- **[Close-up look](deprecated/close-up-look.md):** its patch-based steps are
  replaced. Its goals (no zoom stops, relief that reads, light) carry
  into layer 1.
- **GPU ports 2–3** (bake the near field, near-field mesh on the GPU): the
  near field no longer exists as such. The work becomes viewed refinement
  on the GPU with a Rust twin.

## Layer 2: outward through the bands (provisional)

Bands 2–4 (slope ~100 m, valley ~1 km, landscape ~10 km), driven by layer
1's input lists:

- **Landforms:** LoD phases 3–5, [tectonic landforms](deprecated/tectonic-landforms.md)
  A4, C1's globe feedback and D, and **strike-slip** (on hold, now
  undeferred).
- **The tier 1 geology record (S6)** in the particle rock columns (layer 0), and
  [rock to ground](deprecated/rock-to-ground.md) phase 6 rest (rock erodibility and
  albedo) and phase 8 (real rock columns).
- **Rivers:** sub-cell channels following the sim's routing (growth §8),
  and light phase 3's river ribbons, built once on the final surface.
- **Coasts:** DESIGN 9 rest (the Shore habitat waits for layer 4), coast
  mix calibration (M3), dunes and coral in the look.
- **Map modes:** schematic, contour, watershed
  ([growth §5](growth-directions.md#5-readable-maps-and-modes)).

## Layer 3: game (provisional)

The owner's preferred direction is roguelike
([growth §9](growth-directions.md#9-actions-as-a-roguelike-not-an-rts-budget)).

- **Undeferred:** DESIGN 11 (cost formula with lead time) and DESIGN 12
  (fragility layer, forecast-ahead naming), reshaped as the draft and
  upgrade ladder. DESIGN 6's life actions. Declarative play, first as a
  drafted "controller" relic, still exploratory.
- **Runs and goals:** per-scenario goals (DESIGN 39) as win and loss, and
  the timescales plan's gameplay and snowglobe modes (E11, T1–T13).
- **Actions:** energy and leverage pricing, and actions with weight
  (growth §2). The events layer (growth §3) finds fires, ruptures, floods
  and droughts, and makes marks.
- **UI:** draft panel, in-game rebinding (DESIGN 25, undeferred), the U2
  rest, the companion window's run view.
- **Credits:** `credits.luau` becomes the energy refill.

## Layer 4: life (provisional)

- **Orders, realms and pyramids**
  ([growth §1h](growth-directions.md#1-life-with-stakes)): the
  `Lineage` → `Order` refactor, statistics below the order, realms opened
  by capabilities, slots per tier from energy and variety. Bottleneck
  cost, punctuated equilibrium and exclusion follow from it.
- **[Procedural evolution](deprecated/procedural-evolution.md) phases 2–4** on the
  order model.
- **Genesis (R1) and Early Earth phase 5:** birthplaces, origin modes,
  aimed panspermia (a drafted action in layer 3).
- **Nutrients and salinity** (DESIGN 2, 29, M1, from S4), with Liebig's
  law. They live on the surface tree, with the ocean shell layers from layer 0.
- **Life → geology** (DESIGN 5): reefs, carbonate and organic burial,
  written as marks and rock-column layers.
- **Band 0 life for real:** [procedural 3D organisms](deprecated/procedural-3d-organisms.md),
  [procedural vegetation](deprecated/procedural-vegetation.md) B–E, the rest of the
  stand-ins, replacing layer 1's placeholders.
- **Lore and sound:** names and lore leftovers (DESIGN 4), and lineage
  voices (sound).

## Layer 5: graphics (provisional)

- **G3** (shader budget and 4K check), redone against bands 0–4.
- **[Light, weather and water](deprecated/light-weather-water.md) phases 1–2 and
  4–7:** horizon shadows, water light with Beer–Lambert optics and silt
  and plankton (growth §6), glow, clouds from the sim's air shell layers (layer 0),
  lightning, optics.
- **Cheap clouds driven by the sim** (owner, 2026-12-18): the sunrise and
  sunset optics look great and should stay as they are; what the sky
  lacks is clouds for that light to catch. Where they are and what kind
  comes from the simulated climate (the air layers of step F), never
  from decoration; drawing them must be cheap. Start with the small
  prototype in [light phase 5](deprecated/light-weather-water.md#phase-5-clouds-and-weather-approved-with-a-feel-and-budget-gate),
  but seen both from orbit and from the ground, and judge it at sunset.
- **The Moon's effects on the planet** (owner, 2026-12-11: they come
  over): moonlight on the night side, the moon's glint on the ocean, the
  moon visible in the daytime sky through the atmosphere, and the phase
  driving tides (a tidal range on coast leaves, feeding the waterline
  and tidal flats) and a phase readout in the HUD. The moon itself (from
  0.1's `moon-tex`) carries over unchanged.
- **G4 and G5** rest: moonlight, tides and the waterline, fire and lava
  glow, dust and haze.
- **[Aurora](deprecated/aurora.md)**: the field as a sim stock and the story
  hooks (the knob-driven first version is in the roadmap's next steps);
  sea and sky swell.
- **Look:** saturation and value pass (V4, globe texture phase 5),
  curvature wear (L2).
- **UI scale and real-pixel images** (DESIGN 19 rest).

## Planet physics: parallel, in two halves

S2–S4's physics splits by whether it depends on the grid:
- **Grid-independent, any time:** Early Earth phases 0–1 (planet age,
  faint Sun, radiogenic heat, carbon stocks, OLR limit, haze), phases 2–4
  (magma ocean box, mantle temperature, lid regimes, volatile stocks),
  phase 6 (iron and oxygenation), and the thermostat audit (DESIGN 7a).
  These are box models.
- **Calibrated after layer 0 (0d):** CO2 freeze-out and modern cooling, Earth
  today's cold drift (M4), crust budget (DESIGN 7), `climate_every_steps`
  (T2), and S4's coupled feedbacks. Tuning them on the icosphere first
  would be redone.

## Parallel work that isn't redone

- **U1:** the UI guiding style and leftovers (in progress).
- **U3:** typed units on the remaining fields, build speed, the crate
  split (including `sim-space`).
- The grid-independent physics above.
- **Life measurements** (growth's suggested order, step 1): useful
  evidence for layer 4 even on today's model.
- **Owner actions** B1–B6, unchanged.

## Goal across all steps: smooth, regular pacing in time

*Owner, 2026-12-11: smooth, regular pacing and interpolation in time, to
avoid the breathing and pulsing that come from running sim loops at
different time resolutions.*

### The cause today

Loops run at different cadences. Measured by the 0a baseline
([worklog](../worklogs/2026-12-11-baseline.md)), with `climate_every_steps`
at its default of 1: plates every 10th step, coasts every 5th, gyres every
3rd. Each slow loop updates the whole planet at once, so its fields jump
on its own beat. Every displayed field (temperature, ice, vegetation,
coasts, relief) peaks at the plate period and its harmonics, 10³–10⁵ times
the background. Step cost beats too: a base of ~23.5 ms on a 400 Myr L6
world, 37.5 ms on plate steps, 32.5 ms on coast steps, 28 ms on gyre steps
(p99/median 1.7–1.8). The playback smoother (`app/src/sim_bridge/smooth.rs`,
[timescales §7.4](deprecated/timescales.md)) hides this by interpolating between
keyframes on a minimum-jerk path, at the price of delay (one plate step,
capped by `view.max_delay_s`). Past the cap, it spreads the jump over
later keyframes, which is the "breathing" the owner had accepted. The
new base fixes this at its source instead of hiding it downstream.

### The design

1. **One base tick, with every process applied every tick as a rate.**
   A slow process (climate, gyres, plates, life) still *solves* at its
   own cadence, but its result becomes a **tendency**: a rate of change
   applied in equal parts on every base tick until its next solve. No
   field jumps on a loop's beat. This is operator splitting with
   tendencies, as weather models do, and it stays deterministic because
   the tendencies are sim state and are saved.
2. **Staggered solves.** A slow process doesn't solve the whole planet on
   one tick. It solves 1/N of the tree per tick, in a fixed Morton-order
   rotation, so cost per tick is even (no cheap-and-dear alternation) and
   no global beat exists. Where a solve must be global (gyres, the
   carbon box), its result goes through tendencies (1).
3. **Plates move continuously.** Crust particles move by their plate's
   rotation every base tick (an exact rotation by a small angle), not in
   plate-step jumps. Binning into the tree runs on the staggered
   schedule, and boundary events (ridge insertion, trench removal)
   happen at the tick they fall in.
4. **Discrete changes are eased, with a timestamp.** Refining or merging
   nodes, coast flips, a mark's birth, an order's appearance: each
   carries the sim time it happened, and the viewer eases it in over a
   fixed blend time, the way CDLOD morphs tiles. Events (§3 of growth)
   play at their timestamp, not at the next keyframe.
5. **Presentation interpolates between consecutive base ticks.** With no
   jumps in the state, the smoother only needs to interpolate one base
   tick behind. The delay shrinks from a plate step to a base tick, and
   the min-jerk path and its delay cap become a fallback rather than the
   main tool. Interpolation is per field kind: linear for stocks and
   intensive fields, slerp for rotations, eased blends for discrete
   changes.
6. **Even pacing.** The sim runs at a steady Myr per second, set by the
   pace mode. Wall time per tick is regulated by a smoothed controller
   rather than "as fast as possible", so speed changes ease (the
   timescales plan's 5 s ease, T6) and never burst then stall.

### Measured, not eyeballed

Following the owner's viewer-motion notes, this is checked with numbers:
- **The pulse test:** a frame-to-frame change series of the displayed
  fields (temperature, ice, vegetation, coasts, relief) over a fixed
  run, and its spectrum. Peaks at any loop's frequency fail the test.
- **Tick cost spread:** the ratio of the 99th-percentile tick to the
  median stays under a knob (suggested 1.5×).
- **Delay:** the measured display delay at each pace mode.

The frame bench and `out/viewer.jsonl` gain these series.

### Where it lands

- **0b:** `sim-space` supports tendencies (a rate per field, per node)
  and a staggered scheduler. Each process's cadence and stagger is a
  knob in TOML.
- **0c:** each ported module is written as solve → tendency, plates as
  continuous rotation. Forecast branches (DESIGN 15) use the same ticks.
- **0d:** the pulse test and cost-spread test pass on adaptive worlds.
  Cadences (T2, T4) are tuned once, here.
- **1:** presentation interpolation one tick behind, eased discrete
  changes, and the pace controller. The old smoother is cut down to the
  fallback.

Pulled in from the previous queue: timescales T2–T4, T6 and T8, and the
"tighten after a shock" question (T11), which tendencies make moot since
nothing waits for a beat.

## At every step: maintenance, code organization, and the Rust / data / Luau split

*Owner, 2026-12-11: every step considers future maintenance, code
organization, and the split between Rust, data and Luau.* The split
follows the owner's rule that anything that doesn't need Rust's speed, or
is data, goes in Luau rules and TOML, and CLAUDE.md's one-source-of-truth
rule.

### The split

**Moddable without recompilation** (owner, 2026-12-11): anything a mod
might change (tables, rules, and fields only Luau uses) must work from
data and Luau in a release build. A new field that Rust must read to mean
anything is Rust. A field that can be defined and used only in Luau is
TOML ([sim-space §4](sim-space.md)). Every id that data or Luau can name
is namespaced (`core:…`, `<mod>:…`), and mods change other namespaces only
through explicit patches.

| Goes in | What | Examples in this replan |
|---|---|---|
| **Rust** | Hot loops, numerics, data structures, determinism, anything run per sample per step | `sim-space` (tree, columns, particles, Morton keys, sampling), finite-volume fluxes, routing, particle binning, viewed-refinement kernels and their GPU twins |
| **Data (TOML)** | Tables, ids, names, thresholds, palettes, every coefficient (knobs) | refinement criteria and depths, shell layer counts, scale bands, mark kinds and fade rates, realms and trophic tiers, roles, the band 0 scene list, draft tables, rarities |
| **Luau** | Rules that decide rather than compute: per-event or per-era logic, costs, scoring, generated content | the energy and draft rules, credits and refill, milestone rewards, a world's own traits and body-part grammar, which events become marks, scenario goals |

Tests: a rule that runs per sample per step stays in Rust even if it
reads like a rule. A Rust table that a designer would tune moves to TOML.
A TOML file that grows conditionals becomes a Luau rule over TOML data.

### Code organization

- **Crates by stable interface:**
  - `sim-core`: maths, RNG, units;
  - `sim-space`: the tree, columns, particles and sampling;
  - `sim`: physics modules on `sim-space`;
  - `sim-lore`: names and text;
  - `rules`: Luau.

  The crate-split plan's later splits (`sim-physics`, `sim-life`,
  `sim-surface`) are judged at each layer's end, once the interface is
  known.
- **One module per process.** Each physics module reads and writes fields
  through `sim-space`, never another module's internals. Fields are
  declared once (name, units, stored or derived, saved or not), and
  snapshots, render fields, the companion window and Luau contexts are
  derived from that declaration rather than hand-listed.
- **Stateless detail functions** live in one place with their GPU twins,
  and the shader constants are generated from the same Rust source (the
  `shader_defs.rs` pattern), so the Rust twin and WGSL can't drift.
- **Deleting is part of the step.** The icosphere, rest-frame maps,
  `sim::patch` and `patchview` are removed when replaced, not left
  beside the new code.

### Build-free work runs against a previous build

*Owner, 2026-12-11: two agents in parallel, only one of them building.
The other does Luau, data, docs and design, and must be able to run its
work against a previous build.*

Luau rules already hot-reload from `rules/`. Most sim data does not:
tables such as `traits.toml`, `capabilities.toml`, `milestones.toml`,
`biospheres.toml`, `rocks.toml`, `palette.toml` and `controls.toml` are
compiled in with `include_str!`, so a data change needs a rebuild. To fix
that:
- **Data loads at run time, in every build.** One loader for every data
  file. The embedded copy is the default. Mods (`mods/<name>/data`,
  `rules`) override or extend it in release builds too, because the game
  must be moddable without recompilation (owner, 2026-12-11). In dev
  builds, `PLANETSIM_DATA` points at a worktree on top of that. New tables (refinement
  criteria, cadences, shells, bands, mark kinds, realms, draft tables)
  use this loader from the start.
- **A published build.** The build slot copies its finished binaries
  (headless checker, test and example executables, and the app with its
  DLLs) to a shared folder per commit, for example
  `target/published/<commit>/`, with a manifest.
- **A headless checker** in that build: loads `PLANETSIM_DATA` and
  `PLANETSIM_RULES` from a worktree, validates every table and rule (the
  existing parse and sync tests, run as a command), and runs a short
  seeded world to report what changed. Build-free agents run it on their
  own worktree's data and rules without compiling.
- **The app from a published build** runs through a launcher script that
  sets the DLL path (an extension of `cargo-queue.ps1`, not a direct
  `app.exe` start), with `PLANETSIM_DATA` and `PLANETSIM_RULES` pointing
  at the agent's worktree.
- **Limit:** a build-free change that needs a new Rust field or hook
  waits for the build slot. The checker reports it as "needs Rust".

### Checklist for every step

Each step's "done" includes:
1. **Placement:** which crate and module. Is the interface the one the
   next layer needs?
2. **Split:** each new piece is Rust, data or Luau by the table above.
   New tables, ids and names go in TOML or are generated, never
   hand-copied (add a check if two copies must exist).
3. **Luau surface:** what rules can see and change. It is kept small and
   versioned, and covered by the live sync tests.
4. **Maintenance cost:** what code this removes, what it adds, and
   whether a future agent can find and change it from the docs (module
   docs, the book).
5. **Tests:** determinism, conservation where stocks move, and the
   baseline fixture where results change.
6. **Docs:** the plan's status line, the roadmap row, rustdoc on new
   public items.

## Risks

- **Size:** one long branch touching most of the sim and a third of the
  app. The baseline fixture (0a) is what tells the port when it is done.
- **Square-grid bias** in rivers and fronts, if jitter and multiple flow
  directions don't fully hide it. It is measured by the isotropy test.
- **Particle bookkeeping:** gaps and overlaps at boundaries, and ghost
  crust. Mitigation: insertion and removal rules tested on long runs
  (the 1 Gyr two-branch test) against the crust-share baseline.
- **Determinism** across refinement and particle binning: refinement uses
  float thresholds on sim state. That is deterministic with `DetMath` and
  ordered traversal, and is checked by the cross-platform hash on
  adaptive worlds.
- **Performance:** finite volume with 2:1 balance and particle binning
  cost more per sample than the icosphere's uniform stencil. Adaptivity
  should more than pay for it. Measured against `perf-baseline`.
- **Game feel waits** two layers. The parallel list and layer 1's
  finished look are the mitigation.

## Decisions (owner, 2026-12-11)

- **Saves:** old saves and snapshots are not preserved, and the migration
  may be a big bang.
- **This is the new roadmap.** The old queue is re-evaluated after the
  low-level work.
- **Volume:** shells, not a true volume (recommended above, from the
  owner's question). Surface quadtree plus columns of shell layers for
  rock, ocean and air. *Reverse:* if a later need for 3D cells appears,
  the column layers can be split into an octree locally.
- **Plates:** crust as particles now, SPH forces later (recommended
  above, from the owner's question).

## Questions for the owner

1. **Shell counts:** about 24 rock layers per column, 4 ocean and 4 air?
   *Default:* yes, as knobs, merged where uniform. *Owner (2026-12-12):*
   accepted.
2. **Stored depth:** about 10–14 levels (finest stored nodes from ~10 km at level 10
   to ~0.6 km at level 14 on
   Earth), with the rest viewed? *Default:* yes, tuned in 0d against the
   baseline and frame bench. *Owner (2026-12-12):* accepted; open whether
   stored cells should be equal or equally interesting. Adaptive until 0d
   compares it with a uniform depth (see the roadmap).
