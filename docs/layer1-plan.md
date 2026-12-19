# Layer 1 build plan: human scale, from the specs to code

*Status: plan, build-free (2026-12-12, branch `layer1-plan`, from `0.2`
1033b26). Written against the six layer 1 specs and the
[0c port plan](port-plan-0c.md) as designed; `port-0c` is being built
now, so names below are the port plan's. Nothing here is built.
Decisions taken unattended are in §9 and in the worklog
`worklogs/2026-12-12-layer1-plan.md`. Order changed 2026-12-13 (owner:
"move human scale up"): see
[the joint order](port-plan-0d0e.md#5-steps-and-checkpoints).*

Layer 1 of [the replan](replan-human-scale.md#layer-1-human-scale-first)
is human scale: band 0 (~1 m, seen to ~100 m) and band 1 (~10 m, seen to
~1 km), built to a finished look on placeholder inputs where the outer
layers don't exist yet, and the focus patch retired. Six specs say what
to build:

| Spec | What it settles | Its own build steps |
|---|---|---|
| [Band 0](band0-spec.md) | six scenes and their inputs, the frame budget, stateless generation, the `sim-detail` crate | — |
| [Band 1](band1-spec.md) | six more scenes, how bands 0–2 blend, placement cells, the context tile, rocks, budgets | — |
| [Marks](marks-spec.md) | the persistent record, craters first | M1–M6 ([§6](marks-spec.md#6-build-order)) |
| [Microclimate](microclimate-spec.md) | µ: local climate from the leaves down to a metre | — |
| [Pace](pace-spec.md) | the presentation clock, eases, the pace controller, the pulse test | requests ([§8](pace-spec.md#8-requests)) |
| [Life roles](life-roles-spec.md) | placeholder life by role: orders, species draws, figures, placement | requests ([§8](life-roles-spec.md#8-requests)) |

This page tells the build sessions what to change, in what order, with
what checks, and what layer 1 needs from 0c, 0d and 0e. It does not
repeat the specs: each step points at the sections it builds.

Contents:
1. Inventory
2. Steps and checkpoints
3. Build-free work in parallel
4. Rust, TOML and Luau per step
5. Tests and benches per step
6. Risks
7. Estimates
8. Dependencies on 0c, 0d and 0e
9. Decisions for review and open questions
10. Hand-synced copies that need code

## 1. Inventory

Counted on `0.2` at 1033b26 (before 0c's app port lands), by reading the
files each spec names and grepping for the focus patch (`sim::patch`,
`patchview`, `patchtex`, `patch_relief`, `patch_ground`, `patch_lod`,
`FocusPatch`, `PATCH_*`), the smoother (`smooth.rs`, `burst_myr`), the
pace constants (`PACE_EASE_S`, `VIEW_EASE_S`, `*_PACE_BIAS`, `view_time`,
`FORECAST_EVERY`), the camera limits (`MIN_ALTITUDE`), the tile depth
(`MAX_LEVEL`) and the crater copies (`CRATER_RATIO`, `RADIUS_KM`).
"Lines" is a rough count of lines written, rewritten or deleted, not of
hits. 0c changes some of these files first (port plan §1); the counts
are layer 1's share on top.

### New crate: `crates/sim-detail`

The stateless stack below the app, no Bevy, depending on `sim-core` and
`sim-space` only ([band 0 decision 6](band0-spec.md#6-decisions-for-review),
§9 decision 2 here). The checker and the app depend on it.

| Module | Lines (new) | What | Step |
|---|---|---|---|
| `detail.rs` (moved from `sim`, 914) | ~150 changed | the shaders' noise twin, `disp_recipe`, octave tables; the G0 `wgsl_consts` generator for every code constant below | 1 |
| `geology.rs` (moved from `sim::patch`, 407) | ~100 changed | `Composition`, colours; `Rock` becomes material handles from `materials.toml` | 1 |
| `tables.rs` | ~700 | typed loaders for `bands`, `detail`, `materials`, `patterns`, `looks`, `weather`, `microclimate`, `roles`, `scenes` (marks and pace load in their own crates) | 1 |
| `scene.rs` | ~350 | scene presets and the placeholder adapter: fill each input from the real source or the nearest preset, and say which | 1 |
| `height.rs` | ~600 | the limit surface: octaves from band 3 to band 0 with the octave fade by morphed spacing ([band 1 §4.2](band1-spec.md#42-geometry-octave-fade)); camera-independent | 2 |
| `ctx.rs` | ~400 | `TileCtx`: context tile key, leaf fields and gradients, top rock layers, marks, order statistics | 2 |
| `features/` | ~1,800 | band 0 and band 1 feature functions with filtered evaluation ([band 1 §6](band1-spec.md#6-rust-data-and-luau)'s list), mark features ([marks §4.3](marks-spec.md#43-the-building-blocks)) | 4, 7 |
| `patterns.rs` | ~700 | pattern generators, baked once per material into a texture array | 4 |
| `bake.rs` | ~600 | the 65×65 tile bake's CPU twin (materials, weights, wetness, snow, char, cover, mark influence, look bindings) | 4 |
| `mosaic.rs`, `weather.rs` | ~350 | stationary mosaic phases; the stateless weather function | 4 |
| `rocks.rs` | ~400 | rocks class: placement by hash, the twin near the walker, the rock mesh library | 4 |
| `micro/` | ~1,300 | µ: terrain inputs at fixed scales (horizon, Sx, TWI, HAND), the terms, the climatology per context tile, the aggregate µ | 5 |
| `life/` | ~3,000 | species pools and cell draws, the building blocks and `BodyMesh`, `FigureBodies`, suitability and downscaling, placement cells, thinning and cover, herds and swarms | 6 |
| **Sum** | **~10,000 new**, ~1,300 moved | | |

### crates/sim

| File | Lines | What | Step |
|---|---|---|---|
| `detail.rs` (914) | −914 | moves to `sim-detail` | 1 |
| derived fields (climate, routing, coast) | ~150 | band 1 §3.3's derived fields, if 0c didn't add them (§8) | 1 |
| `life_source.rs` (new) | ~450 | `LifeSource`, `LineageOrders`, `OrderLook`, `OrderRegionStats` ([life roles §1](life-roles-spec.md#1-what-the-sim-gives-and-what-is-drawn-on-demand)) | 6 |
| `marks/` (new) | ~1,400 | record, arenas, host anchoring, the index, the `marks` process, fold fields `core:record_*`, save section | 7 |
| `impacts.rs` (183) | ~250 | keyed draws, the 1 km floor, dig rule, morphology classes, `[crater]` | 7 |
| `snapshot.rs` | ~80 | the marks section (`FORMAT` bump, the first of layer 1) | 7 |
| `cryosphere.rs` (0c) | ~30 | the shared rain–snow partition (µ decision 9) | 5 |
| `patch/` (2,745 in 9 files) | −2,300 | `grid`, `landscape` (mod, hydrology), `shear`, `Patch*` deleted; `geology` moved (step 1); `faults::cell_faults`, karst's solubility and doline functions and regolith's pure production functions move to `landforms.rs` / `ground.rs` / `sim-detail` before the delete | 9 |
| `ground.rs` (416), `landforms.rs` (340), `render/mod.rs` | ~60 | imports from the moved geology; `setting_at` moves out of `patch::landscape` | 1, 9 |
| `baseline/` | ~40 | the pulse frame reads µ's snow and frost series on one context tile (µ §10) | 5 |

### crates/sim tests and examples

| File | Lines | What | Step |
|---|---|---|---|
| `tests/patch.rs` (432) | −432 | goes with the patch | 9 |
| `tests/landforms.rs` (426) | ~120 | the patch-based fault and karst cases move to the stateless functions | 9 |
| `tests/rocks.rs` (65) | ~20 | `Rock` → material handles | 1 |
| `examples/canyon.rs` (335), `patch_bench.rs` (41) | −376 | go with the patch | 9 |
| `examples/landforms.rs` (186) | ~60 | patch views go | 9 |
| new tests: marks (ride, subduction, budgets, save), impacts (counts, volume), life source, determinism with life drawn | ~900 | | 6, 7 |
| new examples: `scenes`, `micro`, `figures`, `marks` (contact sheets, §3) | ~800 | | 4–7 |

### crates/sim-core, rules, checker, sim-lore

| Crate, file | Lines | What | Step |
|---|---|---|---|
| `sim-core`: `snow.rs` (new) | ~60 | the rain–snow partition, read by the cryosphere and µ | 5 |
| `rules` | ~500 | layer 1's hooks: `core:looks.order_born`, `core:looks.role_weights`, `core:marks.from_event`, `rules.pace` over `[[era]]` rows, the `Marks` type ([marks §5.5](marks-spec.md#55-changes-to-the-luau-surface)), periodic writes as tendencies | 1, 3, 6, 7 |
| `checker` | ~1,200 | rules for every layer 1 table ([band 0 §5](band0-spec.md#5-rust-data-and-luau), [band 1 §6](band1-spec.md#6-rust-data-and-luau), [marks §4.5](marks-spec.md#45-what-the-checker-checks), µ §9, [life roles §7](life-roles-spec.md#7-rust-toml-and-luau-mods), pace §7); `vocab` printing for Rust vocabularies (§10) | 1, then each step |
| `sim-lore`: `stand.rs` (795) | ~300 | the per-region stand cover moves to placement (life roles §8); habitus stays as `OrderLook`'s source | 6 |
| `sim-lore`: naming | ~80 | names from species keys | 6 |

### rules/ (Luau) and data

| File | Lines | What | Step |
|---|---|---|---|
| `rules/pace.luau` (34) | ~60 rewritten | reads `[[era]]` rows; its stage table goes | 3 |
| `rules/looks.luau` (new) | ~250 | per-order derived values and tolerances at order birth | 6 |
| `rules/marks.luau` (new) | ~100 | which events become marks (the burn rule first) | 7 |
| `crates/sim/data/scenes.toml` (new) | ~600 | twelve presets (band 0 and band 1) with camera poses and the sun | 1 |
| `crates/sim/data/rocks.toml` → `materials.toml` | moved | the 14 rows move (not copied), if 0c's minimal step didn't | 1 |
| `crates/sim/data/events.toml` (new) | ~120 | `core:impact` with payload, `core:mark.born`, `core:mark.ended`, the placeholder kinds | 7 |
| `app/assets/controls.toml`, `menus.toml` | ~20 | pace mode key and Time menu toggle (T6), walk/eye toggle | 2, 3 |

### app/src and shaders

| File | Lines | What | Step |
|---|---|---|---|
| `render/tiles.rs` (1,250) | ~450 | `MAX_LEVEL` derived from the radius; f64 tile origins; tiles address leaves by key (the lookup texture goes, port plan risk 9); context tiles; dummy patch textures go | 2, 9 |
| `input/camera.rs` (531) | ~300 | f64 camera, floating origin; `MIN_ALTITUDE` → eye height 1.7 m and crouch 0.4 m; walking on W A R S over the twin; `DayNight` as the view clock with season modes | 2, 5 |
| `input/pick.rs` (116) | ~60 | picking on the twin: material, organism, rock, mark | 2, 4 |
| `render/globe.rs` (464) | ~80 | `patch_delta` goes; ground height from the twin | 2, 9 |
| `assets/shaders/globe_vertex.wesl` (526) | ~350 | the height function's WGSL port; tile-relative positions; patch bindings and rim fade go | 2, 9 |
| `assets/shaders/globe.wgsl` (1,223) | ~500 | below band 2, `ground_detail`, `fbm3` colour loops and `close_up` give way to bake reads (G3's budget as band 0's, §9 decision 10) | 4 |
| new shaders: `ground_bake.wgsl`, `instances.wgsl`, `micro_now.wgsl`, eases | ~1,300 | the bake (compute), life and rock instances with motion, µ's "now" layer, the ease table | 3–6 |
| `render/ground.rs` (new) | ~600 | bake plumbing, pattern texture array, look bindings upload | 4 |
| `render/life.rs` (new), `render/fauna.rs` (342) | ~1,300 new, −342 | instances, impostors, shell; fauna glyphs replaced by mover figures | 6 |
| `render/marks.rs` (new) | ~250 | the tile gather and culling, the globe bake of marks | 7 |
| `render/patchview.rs` (979), `patchtex.rs` (262) | −1,241 | deleted | 9 |
| `render/shader_defs.rs` (193), `effects.rs` (828) | ~150 | `PATCH_RIM_INNER`, `RIM_FLAT`, `patch_lod` go; generated constants from `sim-detail` | 1, 9 |
| `sim_bridge/present.rs` (new) | ~700 | the presentation clock, servo, interpolation and extrapolation weights, ease table, telemetry ([pace §6](pace-spec.md#6-what-happens-to-smoothrs)) | 3 |
| `sim_bridge/smooth.rs` (313) | −230 | cut to the minimum-jerk fallback | 3 |
| `sim_bridge/simthread/runner.rs` (719), `protocol.rs` (243), `economy.rs` (129) | ~350 | the metronome and controller replace the `due` counter; `view_time`, `PACE_EASE_S`, `VIEW_EASE_S`, bias limits, `FORECAST_EVERY` move to `pace.toml`; `FocusPatch` goes | 3, 9 |
| `input/interact.rs` (701) | ~80 | strikes sized from the sim's crater (`CRATER_RATIO`, `RADIUS_KM` go); patch status goes | 7, 9 |
| `dev/bench/` (1,056), `dev/demo.rs` (373) | ~400 | band 0 and band 1 views per scene, the pulse mode, the cap pose; patch waits go | 2–9 |
| `companion.rs`, `ui/luau_ui.rs`, `util/config.rs` | ~30 | patch status and `PLANETSIM_PATCH_KM` go | 9 |

### Totals

| | Lines changed | New | Deleted |
|---|---|---|---|
| `sim-detail` | ~250 (moved code) | ~10,000 | |
| `sim` src | ~650 | ~2,100 | ~3,200 (patch, `detail.rs` moved) |
| `sim` tests and examples | ~200 | ~1,700 | ~810 |
| `sim-core`, `rules`, `checker`, `sim-lore` | ~380 | ~1,760 | |
| Luau and data | ~80 | ~1,070 | |
| app and shaders | ~2,750 | ~4,150 | ~1,810 |
| **All** | **~4,300** | **~20,800** | **~5,800** |

Layer 1 is mostly new code: about ten times 0c's ~1,900 new lines,
against fewer changed lines than 0c's ~5,550.

## 2. Steps and checkpoints

All steps start after 0c merges into `0.2`. Their order among 0d's and
0e's steps is in [the joint order](port-plan-0d0e.md#5-steps-and-checkpoints):
step 2b first, right after 0d; then steps 1 and 2; then 0e's rock, ice and
wetlands; then steps 3 onward. Steps that need 0d or 0e say so. Each step is its own branch from `master` (one long branch per step,
not one for the layer), merged when its checkpoint passes. Steps 2 and 3
are independent and go in whichever order their prerequisites allow.

### Step 1. Foundations

- **1a. `sim-detail` crate.** Move `sim::detail` and `sim::patch::geology`
  in; `sim` and the app import them from there. The G0 pattern for every
  code constant of the stateless stack: `sim-detail` writes WGSL
  constants (as `detail::wgsl_consts` does today), the app prepends them
  ([band 0 §4.6](band0-spec.md#46-rust-twin-and-gpu)).
- **1b. Tables.** Loaders through `sim_core::data` for the layer 1 drafts
  (`bands`, `detail`, `materials`, `patterns`, `looks`, `weather`,
  `microclimate`, `roles`, `marks`, `pace`), and the checker's rules for
  each. `rocks.toml` → `materials.toml` if 0c's minimal step didn't move
  it (data-schemas §7 step 5). This is marks step **M1**.
- **1c. Scene presets.** `scenes.toml` (twelve presets: band 0's six and
  band 1's six, each with every input of the merged lists, camera poses
  and the sun) and the placeholder adapter ([band 0 §5](band0-spec.md#5-rust-data-and-luau),
  "Placeholder adapter"). The debug overlay says which inputs are real.
- **1d. Missing sim inputs.** Band 1 §3.3's derived fields and any of
  band 0 §3.1's 0c fields that 0c did not deliver (§8 table), all derived
  from fields 0c ports.
- **1e. Luau hooks.** The subset of data-schemas §7 step 6 layer 1 uses:
  hook registration for `core:looks.order_born`, `core:looks.role_weights`
  and `core:marks.from_event`, the write queue for data fields
  (`core:soil_organic`), and periodic writes as tendencies (pace request
  0c-5, if 0c didn't). The permission gate stays the mod permissions
  pass's.

**K1:** `planetsim-check` validates every layer 1 table on core and the
example mod, from a published build; `detail_parity` passes after the
move; the baseline fixture is bit for bit (no stored state changed);
`cargo ex scenes` writes one contact sheet per preset (inputs only).

### Step 2. Viewed refinement to ~1 m

- **2a. Precision.** f64 camera and tile origins on the CPU, a floating
  origin each frame, tile-relative f32 in shaders, noise domains split
  into an integer tile origin and a local part
  ([growth §8](growth-directions.md#the-scale-ladder-planned-from-human-scale-outward),
  "Precision"; §9 decision 9).
- **2b. Depth.** `tiles.rs` `MAX_LEVEL` derived from `planet.radius`
  ([band 0 §3.7](band0-spec.md#37-outer-bands-l1-steps-2-l2)); tiles address
  leaves by key with `sample_many`, replacing the lookup texture (port
  plan §3.18, risk 9). **Built first, on its own, as step H1** of the
  joint order: it is how the globe shows 0d's fine cells, and it removes
  0d's uniform display grid.
- **2c. The camera down to the eye.** `MIN_ALTITUDE` gives way to the
  eye height (1.7 m) and the crouch (0.4 m); walking on W A R S over the
  twin; mouselook near the ground as DESIGN 25 built it, now all the way
  down. The camera's ground height and picking read the twin.
- **2d. The limit surface.** `sim-detail::height` and its WGSL port:
  octaves from band 3 to band 0, faded by morphed vertex spacing
  (`bands.toml [blend]`), instances standing on the drawn surface
  ([band 1 §4.2](band1-spec.md#42-geometry-octave-fade)). Band 2–3 detail
  is a stand-in from the presets until layer 2.
- **2e. Context tiles.** `TileCtx` per context tile on worker threads,
  cached by key, at most 2 ms of new tiles a frame
  ([band 1 §4.5](band1-spec.md#45-inputs-one-tile-context-for-both-bands)).
- **2f. Patch off by default.** With the twin carrying the camera and
  the limit surface carrying relief, the focus patch is switched off
  (an env switch keeps it for comparison until step 9).
- **2g. Bench views.** The frame bench gains a band 0 eye view and a
  band 1 hover view per preset (ground only for now).

**K2:** the precision test (a camera at 1.7 m on a world at today's
radius maximum: no vertex jitter over 1 mm, measured); the twin test on
heights (GPU readback against Rust within 1 mm on every preset); a fly-in
from the home view to 1.7 m with no pop (the bench's pop check); the face
table test still passes; close-up views at 38 km and 150 km within the
frame target and recorded against the patch-on numbers.

### Step 3. Presentation and pace

Needs 0c's change list, presentation kinds and `numerics.step_yr`. It
records its own presentation-side reference on the old smoother first, and
builds the stall injector and presenter determinism check (requests #27
and #29, moved here from 0d). Builds [pace §8](pace-spec.md#8-requests)'s layer 1 list:

- **3a.** `present.rs`: the four clocks, the presentation clock with its
  servo, interpolation by kind, extrapolate mode, edits past the lag;
  `smooth.rs` cut to the minimum-jerk fallback (pace §6).
- **3b.** The ease table: `Ease` curves in Rust with generated WGSL, the
  `[[ease]]` rows (with `min_ticks_from`), eases on the GPU's slot
  weights.
- **3c.** The metronome and the pace controller in `runner.rs`, reading
  `pace.toml`; the constants it replaces are deleted; `rules/pace.luau`
  reads the `[[era]]` rows.
- **3d.** The mode key and Time menu toggle (T6); the clock shows `P` as
  planet age; the pace readout and telemetry (pace §4.5).
- **3e.** The presentation-side pulse test as a failing check; the
  bench's pop and hitch thresholds read `[pulse]`.

**K3:** the presentation pulse test passes on the baseline worlds in
every view of pace §5.3, with the speed-change script and the stall
injector (no holds); the measured delay per pace mode is recorded;
presenter on and headless give the same `world_hash`.

### Step 4. Band 0 and band 1 drawing

- **4a. Ground.** Patterns baked once per material; the per-tile bake
  (compute, with the Rust twin) with filtered evaluation; look bindings;
  `globe.wgsl`'s close-up procedural colour gives way to bake reads below
  band 2 ([band 0 §4.5](band0-spec.md#45-baked-versus-per-pixel)).
- **4b. Features.** Band 0 and band 1 feature functions (channels, bars,
  surf, scarps, talus, cliffs, dolines, crevasses, fans, terraces,
  mounds, trails), each with filtered evaluation and a twin.
- **4c. Rocks.** The rocks class: GPU placement by hash, the twin near
  the walker, the rock mesh library ([band 1 §4.4](band1-spec.md#44-instances-placement-cells-thinning-and-cover)).
- **4d. Water edges, glaciers and lakes below the leaf** ([band 0 §3.7](band0-spec.md#37-outer-bands-l1-steps-2-l2)),
  shallow-water bottoms.
- **4e. Time.** The stationary mosaic with its hold rule reading the
  presenter's shown pace (step 3, or the old pace until then); the
  weather function; the season view setting.
- **4f. Rock to ground on samples.** The chain (rock → regolith →
  fertility → colour) evaluated per context tile and bake texel from
  the leaf fields and, until 0e, the setting-based rock of today's
  `ground.rs` through the adapter.
- **4g. Glacial landforms and wetlands.** Feature functions over
  [0e's glacial record](port-plan-0d0e.md#44-glacial-erosion-and-the-record)
  (U-valley walls, cirques, moraines, drumlins, eskers, kettle lakes,
  erratics), fixed in the plate's rest frame, and the wetland cover and
  look from its wetland and peat fields.

**K4:** the twin test adds material ids (exact) and rock placement
(exact) on every preset and band 1 hover pose; band 0 and band 1 agree on
filtered means across the band edge (a test over a walk); contact sheets
per preset; the bench per preset within the ground, water and shadow
lines of the budget.

### Step 5. Microclimate

Builds the [microclimate spec](microclimate-spec.md) in `sim-detail`:
terrain inputs at fixed scales, the terms, the climatology per context
tile (Rust, uploaded), the GPU "now" layer, the aggregate µ as render
fields `core:snow_cover` and `core:treeline_share` replacing the globe's
seasonal snow threshold, `DayNight` as the view clock with season modes,
the rain–snow partition in `sim-core` shared with the cryosphere. The
bake (step 4) gains its µ channels; band 0's fog density reads µ.

**K5:** the climatology hash of every preset is the same on Windows and
Linux (or recorded for B4 if the Linux half is still waiting); the seam
walk across context tiles (µ §5.1); the µ series in the sim-side pulse
frame shows no rebake beat; snow cover is continuous from band 3 to
band 4 on a descent; if the cryosphere's threshold changed, the fixture
drift is stated on three seeds.

### Step 6. Placeholder life by role

Builds the [life roles spec](life-roles-spec.md): `LifeSource` and
`LineageOrders` in `sim` (0c's region view and lineage statistics, life
roles requests on 0c); `OrderLook` with role and figure matching; species
pools and cell draws; the building blocks, `FigureBodies` and LODs;
placement cells, thinning with cover conserved, the canopy shell and
impostors; motion styles in the vertex shader; herds and swarms; life
eases; budgets enforced from `roles.toml [[budget]]`; Luau
`core:looks.order_born`. `fauna.rs` goes; `sim-lore`'s per-region stand
cover becomes placement.

**K6:** drawing life changes nothing (`world_hash` with and without);
instance positions are the same in band 0 and band 1 tiles and across
LODs (a test over a walk and a fly-out); species draws are the same on
two machines; the figure-derived cover agrees with `core:life_cover`
within the check of life roles decision 13; `cargo ex figures` contact
sheet on three test worlds for the owner's weirdness check; the bench on
the weird forest, grazed plain and mat shore within life's
`[[budget]]`.

### Step 7. Marks (M2–M6)

[Marks §6](marks-spec.md#6-build-order) is the order. M1 is in step 1.
**M2** (the store and the `marks` process, `[process.marks]` restored in
`schedule.toml`, the save section) and **M3** (craters: keyed impact
draws, the floor, the dig rule, `[crater]`; `CRATER_RATIO` and
`RADIUS_KM` go) are sim-side and may run any time after step 1, before
or between the drawing steps. **M4** (drawing) needs step 4's bake and
tile gather. **M5** (the Luau surface, the burn rule, the debug command)
needs 1e. **M6** (`crater_field`, the bench poses) goes with step 8.

**K7:** marks §6's checks per sub-step: a mark rides its host over 1 Gyr;
ends on subduction; overflow order; save round trip bit for bit; crater
counts per Myr against §3.1 on the baseline seeds; crater volume
conserved; a fly-in to a crater preset without a pop; the example mod's
`spore_scar` made, drawn and faded.

### Step 8. The band 0 bench and the planet-size cap

- The bench prices every budget line on every preset (band 0 eye views,
  band 1 hover views, a night pass of the busiest scene, M6's crater
  poses), and the measured split replaces the spec tables' starting
  numbers ([band 0 §4.1](band0-spec.md#41-frame-budget), `roles.toml
  [[budget]]`).
- **The cap test.** The bench runs the busiest preset on worlds of
  increasing radius and writes the largest passing radius into a fixture
  (`crates/sim/tests/fixtures/band0-cap.toml`); a fast test fails if
  `planet.radius`'s `max` (`knobs/planet.toml`) is above it. The sim step
  at that radius with 0d's stored depth is checked the same way
  ([growth §8](growth-directions.md#the-scale-ladder-planned-from-human-scale-outward)).
  The knob's `max` is lowered to the passing radius in this step
  (starting point: Earth's radius, §9 decision 12).

**K8:** every preset under 16.7 ms at the 99th percentile at 4K on the
owner's machine; the cap fixture recorded; the knob's `max` at or under
it; the frame bench's `baseline-0.1-perf.toml` successor recorded.

### Step 9. Retire the focus patch

The patch has been off by default since step 2. Its jobs have moved
([growth §8](growth-directions.md#what-the-patch-does-and-where-each-job-goes)):
relief to the limit surface (step 2), rivers to the channel function
(step 4), rock, regolith and colour to the bake (step 4), vegetation to
placeholders (step 6), camera and picking to the twin (step 2), local
history to marks (step 7). Deleted:

- `sim::patch`: `grid`, `landscape` (mod, hydrology, regolith's stock
  code), `shear`, `Patch`, `PatchParams` (pure functions salvaged first:
  `faults::cell_faults` and karst's solubility and doline functions into
  `landforms.rs` or `sim-detail`, regolith production into `ground.rs`);
- `app/src/render/patchview.rs`, `patchtex.rs`; the patch bindings,
  `patch_lod` and rim fade in `globe_vertex.wesl`, `effects.rs`,
  `shader_defs.rs` (`PATCH_RIM_INNER`, `RIM_FLAT`) and `tiles.rs`;
  `Command::FocusPatch`; the bench's patch waits and fields; the patch
  status in `interact.rs`, the companion and `luau_ui.rs`;
  `PLANETSIM_PATCH_KM`;
- `tests/patch.rs`, `examples/canyon.rs`, `examples/patch_bench.rs`, and
  the patch cases of `tests/landforms.rs` and `examples/landforms.rs`;
- the docs' references (`rocks.toml`'s header, `karst.toml`'s, the
  deprecated plans stay as history).

**K9:** a grep test finds no `patch::`, `patchview`, `patch_relief` or
`FocusPatch`; `cargo lint` and `cargo docs` clean; the bench's close-up
views no worse than K2's patch-off numbers; the roadmap row and the
replan's status updated.

## 3. Build-free work in parallel

One agent holds the build slot; the other works build-free against the
newest published build (`scripts/published.ps1 -Run`, with
`PLANETSIM_DATA` and `PLANETSIM_RULES` pointing at its worktree) and the
headless checker (`planetsim-check`). A change that needs a new Rust
field, hook, generator or vocabulary entry waits for the slot; the
checker reports it as "needs Rust".

| While the slot builds | Build-free, in parallel | Checked by |
|---|---|---|
| step 1 | `scenes.toml` rows (twelve presets from the specs' scene tables); `events.toml` draft; tuning notes for `roles.toml` figures | the checker once 1b publishes; until then Python's `tomllib` |
| step 2 | material and pattern rows for band 0 and band 1 scenes; µ constants review; `rules/looks.luau` draft against life roles §1.1's derived values | the checker; `cargo ex scenes` from the published build (preset contact sheets) |
| step 3 | `pace.toml` eras and eases tuned from telemetry of the published app; `rules/pace.luau` over `[[era]]` rows once 3c publishes the API | published app with `PLANETSIM_DEMO=1`; `out/viewer.jsonl` |
| step 4 | contact sheets per preset from the published build, compared against the scene sketches; pattern parameters retuned; look bindings | `cargo ex scenes`; the published app's band 0 views |
| step 5 | `[[life_response]]` and `[[modifier]]` rows; µ constants against Earth sources | `cargo ex micro` (µ maps per preset) |
| step 6 | figure rows tuned on contact sheets (the owner's weirdness check); `looks.luau` tolerances; the example mod's figure | `cargo ex figures` on three test worlds; the checker |
| step 7 | mark kinds and looks; `rules/marks.luau` rules beyond the burn rule; the example mod's kind | `cargo ex marks`; the checker's marks rules; `mark add` from the published app |
| step 8 | reading the bench output; proposing budget rows | bench JSON from the slot's run |
| any | docs: rustdoc for new public items, spec status lines, the roadmap row | `pwsh -File scripts/docs.ps1 -NoApi` |

Each new example (`scenes`, `micro`, `figures`, `marks`) is a headless
renderer over `sim-detail` and `raster.rs`, published with the build, so
every table it reads can be tuned without compiling. Writing each
example is part of its step's Rust work (§1).

## 4. Rust, TOML and Luau per step

The replan's rule ([The split](replan-human-scale.md#the-split)): Rust
for what runs per sample, vertex, pixel or instance and for vocabularies;
TOML for tables and coefficients; Luau for per-order, per-event and
per-era decisions; everything a mod might change loads in release
builds.

| Step | Rust | TOML | Luau |
|---|---|---|---|
| 1 Foundations | `sim-detail` crate, loaders, checker rules, the adapter, derived fields, hook registry | `scenes.toml` (new), `materials.toml` (rows moved), every layer 1 draft wired | hook registration only |
| 2 Viewed refinement | precision, depth, camera and walking, the height function and its WGSL port, `TileCtx` | `bands.toml` `[blend]`, `controls.toml` (eye and crouch rows) | — |
| 3 Pace | `present.rs`, `Ease`, metronome, controller, pulse metrics, telemetry | `pace.toml` (every constant), `controls.toml`, `menus.toml` | `rules/pace.luau` (the era rule over `[[era]]`) |
| 4 Drawing | bake, patterns, features, rocks, water, mosaic, weather, look bindings | `materials.toml`, `patterns.toml`, `detail.toml`, `looks.toml`, `weather.toml`, `bands.toml` mosaic and budgets | — |
| 5 Microclimate | µ terms, terrain inputs, climatology, "now" pass, aggregate µ, view clock, rain–snow partition | `microclimate.toml` | per-order tolerances (step 6 writes them) |
| 6 Life | `LifeSource`, draws, building blocks, meshes, placement, motion, eases, budgets | `roles.toml` (roles, figures, `[draw]`, `[motion.*]`, `[[budget]]`), `detail.toml` `[stand]`, `[movers]` | `rules/looks.luau`: `core:looks.order_born`, `core:looks.role_weights` |
| 7 Marks | store, process, impacts, features, gather, saves, `Marks` API | `marks.toml`, `events.toml`, `materials.toml` (melt, breccia) | `rules/marks.luau`: `core:marks.from_event` |
| 8 Bench and cap | bench views, the cap fixture writer and test | `knobs/planet.toml` `max` | — |
| 9 Retire the patch | deletions, salvaged pure functions | headers of `rocks.toml`/`materials.toml`, `karst.toml` | — |

## 5. Tests and benches per step

| Step | Tests (ftest, deterministic) | Benches and recorded numbers |
|---|---|---|
| 1 | table loaders and checker rules on core and the example mod; `detail_parity`; baseline fixture bit for bit; scene presets fill every input | — |
| 2 | precision; height twin (1 mm) on every preset; `faces_match_sim_space`; tile key ↔ leaf addressing; `TileCtx` linear-model error on ≥ 1 km leaves (µ §5.1's 0.01 K bound applies to the same model) | fly-in pop check; band 0 eye and band 1 hover views, ground only; close-up views at 38 and 150 km |
| 3 | presenter determinism (same `world_hash`); ease durations and retargeting; metronome slip; `pace.toml` checker rules | presentation pulse test (pace §5.2) on the baseline worlds and views; the speed-change script; the stall injector; delay per mode |
| 4 | twin material ids exact, rock placement exact; filtered-mean agreement across the band edge; mosaic phases stateless (same scene on return) | per-preset bench: ground shading, water, shadows; tile bake time per frame (≤ 2 ms of new tiles) |
| 5 | climatology hash per preset (cross-platform); seam walk; rain–snow partition shared (the checker's `rain_snow_c` rule) | µ worker time per context tile; the µ series in the sim-side pulse frame |
| 6 | life drawn changes nothing; placement stable across bands and LODs; species draws keyed; cover check against `core:life_cover`; checker roles and figures | life's GPU, CPU and memory against `[[budget]]` on three presets; mesh builds per frame |
| 7 | marks §6's tests (M2–M5) | M4's fly-in; M6's crater preset and saturated airless pose |
| 8 | the cap test (knob `max` ≤ fixture) | every preset, night pass, cap radius; the new perf baseline |
| 9 | no-patch grep test; `cargo lint`, `cargo docs` | close-up views against K2 |

Every step keeps the baseline fixture passing or states its drift on
three seeds (steps 5 and 7 change sim results: the shared rain–snow
partition, keyed impacts and dug craters).

## 6. Risks

1. **Precision at 1.7 m.** Bevy's transforms are f32; at one planet
   radius f32 resolves ~0.4 m. The floating origin must reach every
   system that reads positions (camera, picking, instances, tiles,
   effects, the sky), or something jitters near the ground. Mitigation:
   one f64 origin resource, the precision test in K2, and step 2 first.
2. **Frame budget.** Today's close-up `ground_detail` and `fbm3` colour
   loops cost ~7–9 ms at 4K (G3); band 0's ground shading line is 2.5 ms.
   The bake is what makes the difference; if it doesn't, the levers are
   band 1 §5.1's. The bench exists from step 2 so the overrun shows
   early.
3. **Twin drift.** Two copies of every height, feature and µ function
   (Rust and WGSL). Mitigation: generated constants (G0), the twin tests
   in K2, K4 and K5, and one copy of the climatology (µ decision 4).
4. **Coarse leaves until 0d.** 0c's uniform level 7 leaves (~72 km) are
   coarser than band 0's design range (~1–20 km), so more of every scene
   is synthesized and less follows the sim. The scenes still work (the
   adapter and presets), but they look generic until 0d refines.
5. **0e late.** Rock columns, material per layer, stability and real
   cloud fraction come from 0e. Until then the adapter fills them from
   today's setting-based rock and the presets, and the overlay says so.
6. **Scope.** ~20,000 new lines over nine steps, about ten times 0c's
   new code. Mitigation: a branch and a checkpoint per step, and build-free
   work on tables and contact sheets in parallel.
7. **Patch off before parity.** Between steps 2 and 4, close-ups lose
   the patch's simulated gullies and rock colour. Mitigation: the switch
   keeps it for comparison, and K2 records both.
8. **World histories change twice** (keyed impacts in M3, the shared
   rain–snow partition in step 5). The owner allows it
   ([previous roadmap, settled](deprecated/roadmap-2026-12-06.md#settled-kept-for-reference)); the fixture is re-recorded with
   the drift stated.
9. **Placement across machines.** Species draws and placement must be
   identical on every machine (f32 in a fixed order, `DetMath`).
   Mitigation: the keyed hash tests in K6 and B4's Linux half.
10. **Luau surface churn.** Layer 1 needs a subset of data-schemas §4
    before the mod permissions pass. If the pass changes the hook
    registry, layer 1's three hooks move with it.
11. **App build times.** Most of layer 1 is app and shader work, which
    rebuilds slower than `sim`. Mitigation: `sim-detail` holds the Rust
    twin and the examples, so most tuning runs headless.

## 7. Estimates

In build sessions (one session ≈ one usage window with the build slot),
as the port plan counts:

| Step | Sessions |
|---|---|
| 1 Foundations | 1–2 |
| 2 Viewed refinement | 3 |
| 3 Presentation and pace | 2 |
| 4 Band 0 and band 1 drawing | 4–5 |
| 5 Microclimate | 2 |
| 6 Placeholder life | 3 |
| 7 Marks (M2–M6) | 2–3 |
| 8 Bench and cap | 1 |
| 9 Retire the patch | 1 |
| **Total** | **19–22** |

About twice 0c's 9–11. Build-free sessions run beside them (§3), about
one for every two build sessions.

## 8. Dependencies on 0c, 0d and 0e

### 8.1 What each step needs

| Step | 0c | 0d | 0e |
|---|---|---|---|
| 1 | merged: `Space`, `FieldSet`, `sim_core::data`, the checker | — | — |
| 2 | app readers on `Space`, `sample_many` (G3), plate frames for the rest frame | finer leaves make the scenes follow the sim (works without) | — |
| 3 | change list, presentation kinds, `numerics.step_yr`, plate rotations per frame, tendencies | the recorded presentation reference, timestamped refinement in the change list, the stall injector | — |
| 4 | band 0 §3.1's fields, coast and routing fields | — | rock columns: top layers to ~100 m, material handles, bedding and joints (placeholder until then) |
| 5 | field definitions (heights), `precipitation_phase`, cryosphere | eased refinement; the µ series in the pulse test | near-surface stability, cloud fraction, humidity, albedo by material |
| 6 | region view with stable keys, lineage statistics, order changes, `core:life_cover` knobs | region and species cell keys fixed under refinement | top material and regolith per point, water clarity, salinity |
| 7 | particles in plate frames (G8), isostasy scattering dug craters onto particles, `[process.marks]` dropped (M2 restores it) | the `mark_count` refinement signal wired | breccia and melt layers, lava rock layers |
| 8 | — | stored depth for the sim-step half of the cap test | — |
| 9 | — | — | — |

### 8.2 Every request the layer 1 specs made

Collected from [band 0 §3](band0-spec.md#3-requirements-for-the-outer-bands-and-the-sim),
[band 1 §3](band1-spec.md#3-requirements-for-the-outer-bands-and-the-sim),
[marks §5 and §7](marks-spec.md#7-what-this-changes-elsewhere),
[µ §10](microclimate-spec.md#10-what-µ-forces-on-0c-0d-0e-and-on-life-placement),
[pace §8](pace-spec.md#8-requests) and
[life roles §8](life-roles-spec.md#8-requests). **Status:** *port plan*
(in the [0c port plan](port-plan-0c.md)), *folded* (the roadmap's 0c row
says it is folded into `port-0c`), *asked* (in a spec only), and who
picks it up if the step doesn't deliver it.

#27 and #29 are now built by step 3; #37 and #40's ocean fields come with
step F of [the joint order](port-plan-0d0e.md#5-steps-and-checkpoints),
before step 5.

| # | On | Request | From | Status | If missing |
|---|---|---|---|---|---|
| 1 | 0c | `core:regolith` as a stock moved by erosion, with `core:regolith_mix` | band 0 §3.1 | port plan (step 7) | — |
| 2 | 0c | `core:soil_moisture`, derived first | band 0 §3.1 | port plan | step 1d |
| 3 | 0c | `core:ice` stored with shallow-ice flow; `core:ice_velocity`, `core:mass_balance` derived | band 0 §3.1, decision 7 | port plan (cryosphere) | — |
| 4 | 0c | `core:fire_regime` per leaf | band 0 §3.1 | port plan (step 7) | step 1d |
| 5 | 0c | `core:wave_energy`, `core:suspended_sediment`, `core:temperature_amplitude` | band 0 §3.1 | port plan (step 7, derived band 0 fields) | step 1d |
| 6 | 0c | `core:humidity`, `core:wind_gust`, `core:rain_erosivity`, `core:cloud_fraction` (derived until 0e) | band 0 §2.2, µ §10 | port plan (humidity, cloud fraction); asked (gust, erosivity) | step 1d |
| 7 | 0c | `core:discharge_variability`, `core:aridity`, `core:precipitation_seasonality`, `core:wave_period`, `core:wave_direction`, `core:relief` as a readable field | band 1 §3.3 | asked | step 1d |
| 8 | 0c | `core:precipitation_phase` | µ §10 | folded | µ takes even precipitation (µ question 3) |
| 9 | 0c | field definitions in the declarations: temperature at `air_height_m` at the leaf's mean elevation, wind at `wind_height_m` | µ §10 | folded (2 m / 10 m heights) | step 5 writes them |
| 10 | 0c | the cryosphere's snow fraction uses µ's partition and `[snow]` | µ §10, decision 9 | asked | step 5 switches it (drift stated) |
| 11 | 0c | every band 0 field readable through `Space::sample` with its gradient, changing only by tendencies | band 0 §3.1 | port plan (G1, G3, §2.4) | — |
| 12 | 0c | `numerics.step_yr` knob | pace §8 0c-1 | folded | step 3 adds it |
| 13 | 0c | a presentation kind per field declaration | pace §8 0c-2 | folded | step 3 adds it |
| 14 | 0c | the change list: discrete changes with class and sim timestamp, and events | pace §8 0c-3 | folded | step 3 adds the classes 0c lacks |
| 15 | 0c | each plate's rotation per tick in the frame | pace §8 0c-4 | folded | step 3 |
| 16 | 0c | Luau periodic writes as tendencies | pace §8 0c-5 | folded | step 1e |
| 17 | 0c | the old smoother kept working, `burst_myr` kept in the frame | pace §8 0c-6 | port plan (§3.18) | — |
| 18 | 0c | readable regions: `region_of` for a leaf and a point, leaf runs, fixed region keys | life roles §8 0c-1 | port plan (region view, G5) | step 6 |
| 19 | 0c | per region and lineage in the frame: biomass, order node id (stable), traits, energy, habitat, body-form axes, size, pigment, thermal optimum and tolerance, water need, look words | life roles §8 0c-2 | asked | step 6 |
| 20 | 0c | `order_appear` and `order_vanish` in the change list, with timestamps | life roles §8 0c-3, pace §8 0c-3 | asked (class folded, definition in life roles) | step 6 |
| 21 | 0c | `core:life_cover`'s formula documented in its declaration, constants as knobs | life roles §8 0c-4 | asked | step 6 |
| 22 | 0c | particles in plate frames with host ids (G8), and isostasy scattering a dug crater onto the particles | marks §1.3, §2.5 | port plan (G8 done; §3.10) | — |
| 23 | 0c | drop `[process.marks]` from `schedule.toml` (M2 restores it) | marks §7, port plan §6 | port plan | — |
| 24 | 0c | a `core:ice.retreat` event from the cryosphere | marks §5.1 | asked | the debug command and presets until layer 3 |
| 25 | 0c | a `core:impact` event row with payload (mark id, diameter, angle, heading) | marks §3.2, §7 | asked | M3 |
| 26 | 0d | the sim-side pulse test enforced on the baseline worlds, loop periods derived from `schedule.toml`, cadences (T2, T4) tuned | pace §8 0d-1 | roadmap (0d row) | — |
| 27 | 0d | the presentation-side series recorded on the old smoother as the reference | pace §8 0d-2 | asked | step 3 records it first |
| 28 | 0d | stored refinement timestamped, in the change list, capped per tick | pace §8 0d-3 | asked | step 3 eases tree changes as a cut until then |
| 29 | 0d | the stall injector and the presenter determinism check | pace §8 0d-4 | asked | step 3 |
| 30 | 0d | a refinement eases as a discrete change; the pulse test's µ series | µ §10 | asked | step 5 adds the series |
| 31 | 0d | region keys and species cell keys unchanged by stored refinement | life roles §8 0d | holds by design (fixed levels) | — |
| 32 | 0d | the `mark_count` refinement signal wired to marks | marks §1.6 | asked (`refinement.toml` drafts it) | M2 bins centres; 0d wires the criterion |
| 33 | 0e | rock column top layers to ~100 m or the top 4, whichever is more (`keep_top_m` beside `keep_top` in `shells.toml`) | band 0 §3.2, band 1 §3.4 | roadmap (0e row) | the adapter and presets |
| 34 | 0e | per particle: bedding (dip, strike) and a joint orientation; joint spacing from `materials.toml` `joint_m` | band 0 §3.2 | asked | the adapter |
| 35 | 0e | material ids from data (handles), names in saves | band 0 §3.2 | port plan (0c minimal) | step 1b |
| 36 | 0e | exposure age, derived | band 0 §3.2 | asked | the adapter |
| 37 | 0e | air shells: `core:cloud_fraction`, `core:humidity` for real, near-surface stability | band 0 §3.1, µ §10 | roadmap (0e: air) | µ's `pool_k` constant |
| 38 | 0e | surface albedo by material | µ §10 | roadmap (rock to ground 6) | µ's `surface_albedo` default |
| 39 | 0e | breccia and melt layers for dug craters; lava flows as rock layers | marks §2.5 | asked | marks without column layers |
| 40 | 0e | top material and regolith depth per point; ocean shells' water clarity; `core:salinity` for real | life roles §8 0e | asked (salinity: M1, layer 4) | placeholders |

## 9. Decisions for review and open questions

### 9.1 Decisions for review

Taken unattended from the specs, the replan and DESIGN.md. *Reverse*
says how to undo each.

1. **Nine steps, each its own branch and checkpoint**, in the order
   foundations, viewed refinement, pace, drawing, µ, life, marks, bench,
   retirement; pace may swap with viewed refinement, and M2–M3 run
   whenever the slot is free after step 1. *Reverse:* one layer branch
   (fewer merges, a long-lived branch like 0c's).
2. **`sim-detail` depends on `sim-core` and `sim-space` only, not on
   `sim`.** `TileCtx` is filled by an adapter in the app (and the
   checker) from the frame, so the stateless stack never sees `World`.
   *Reverse:* depend on `sim` (simpler adapters, slower builds, the
   twin tied to the sim's internals).
3. **The patch goes off by default at the end of step 2 and is deleted
   in step 9**, after drawing and life have taken its jobs; pure
   functions are salvaged before the delete. *Reverse:* keep it on until
   step 9 (better close-ups in the interim, two height paths to keep in
   step).
4. **The cap is a recorded fixture plus a fast test** comparing
   `planet.radius`'s `max` with it, not a test that runs the GPU bench.
   *Reverse:* make the bench itself the test (needs the GPU in CI).
5. **Missing 0c fields are added by layer 1's step 1** (derived fields
   only), and missing life statistics by step 6, rather than waiting on
   a 0c follow-up. *Reverse:* a 0c follow-up branch before layer 1.
6. **Pace (step 3) waits for 0d's recorded reference**; if 0d slips,
   step 3 records the reference itself on the old smoother before
   cutting it. *Reverse:* build step 3 straight after 0c with no
   reference.
7. **Tiles address leaves by key in step 2,** and the lookup texture
   goes (port plan risk 9, decision 14's texel). *Reverse:* keep the
   lookup texture for the globe and use keys only for context tiles.
8. **Layer 1 builds the Luau hooks it needs (step 1e)** without waiting
   for the full data-schemas §4 surface; the permission gate stays the
   mod permissions pass's. *Reverse:* schedule data-schemas §7 step 6
   before layer 1.
9. **A floating origin in our own code** (one f64 origin resource,
   positions rebased each frame) rather than a crate such as
   `big_space`. *Reverse:* adopt the crate (less code, a dependency on
   its Bevy version).
10. **Below band 2, the close-up shader's procedural colour gives way
    to bake reads** (G3's trim done by replacement, not tuning); above
    band 2, today's globe shading stays until layer 5. *Reverse:* trim
    `ground_detail` in place (G3 as written) and bake later.
11. **`rocks.toml` → `materials.toml` in step 1** if 0c's minimal step
    didn't move it. *Reverse:* keep both files with a checker test that
    the rock rows agree.
12. **The cap starts at Earth's radius** (growth §8's suggestion), and
    step 8 lowers the knob's `max` to the largest passing radius;
    scenarios clamp. *Reverse:* keep 20,000 km and accept a slow band 0
    on big worlds.
13. **`scenes.toml` lives in `crates/sim/data`** with the other band 0
    tables, moving to `sim-detail`'s data folder when the band tables
    do. *Reverse:* put it in `app/assets` (the bench is the app's).
14. **The life region knob keeps its name, `life.regions_level`** (the
    knob that exists), and the docs that call it
    `numerics.region_level` are corrected when 0c's status is written.
    *Reverse:* rename the knob to `numerics.region_level` in 0c.
15. **The cryosphere switches to µ's shared rain–snow partition in step
    5** if 0c used its own threshold; the drift is stated. *Reverse:*
    two thresholds with a checker test that they agree (µ decision 9's
    reverse).
16. **`fauna.rs` is deleted in step 6;** mover figures replace its
    glyphs. *Reverse:* keep the glyphs above band 2 as a map overlay.
17. **Each table's tuning example (`scenes`, `micro`, `figures`,
    `marks`) is built in its step and published,** so build-free
    sessions tune data on contact sheets. *Reverse:* tune in the app
    only (slower, needs the GPU and a window).
18. **Hand-synced copies that need code are fixed in the step that
    touches the code** (§10), not in a separate cleanup. *Reverse:* a
    cleanup task after step 9.
19. **Part B of this task applied the doc and draft-TOML fixes now:**
    life budgets, the species cap, the region size and the scale ladder
    point at their sources, and `pace.toml` gained `min_ticks_from` so
    eases read cadences from `schedule.toml`. *Reverse:* revert commit
    e28300b.

### 9.2 Open questions for the owner

None blocks layer 1; each has a default.

1. **Patch off at step 2?** Close-ups lose the simulated gullies until
   step 4 draws channels. Default: off, with the switch.
2. **Scope of a first pass.** Band 1's full feature list (eighteen
   feature functions) is the largest single piece. Should step 4 build
   band 0 fully and band 1's channels, surf and rocks first, with the
   rest as a follow-up? Default: all of it in step 4.
3. **The cap at Earth's radius.** Growth §8 suggested it; today's knob
   allows ~3× Earth. Default: Earth, lowered if the bench says so.
4. **Stored depth: equal or equally interesting** (the roadmap's open
   question) decides how coarse band 0's inputs are; layer 1 works
   either way.
5. **Still open in the specs, with defaults:** the weirdness check
   (band 0 question 4, life roles question 2); three species per cell
   for tropical stands (life roles question 3); drainage density (band 1
   question 1); impostors for moving bodies (band 1 question 2); night
   (band 0 question 5); a smaller default world (band 1 question 6);
   `precipitation_phase` before seasonal climate (µ question 3); pace at
   band 0 (deferred by the owner).

## 10. Hand-synced copies that need code

Found in the layer 1 specs and the code they describe. Each is fixed in
the step that touches the code (§9 decision 18). The copies that needed
only docs or draft TOML were fixed in this task (§9 decision 19).

| Copy | Where | One source | Fix | Step |
|---|---|---|---|---|
| loop periods | `crates/sim/tests/fixtures/baseline-defs.toml [pulse] loop_periods` | `schedule.toml` cadences | derive them (pace §5.1) | 0d (pace request 0d-1); else step 3 |
| the pace stage table | `rules/pace.luau` | `pace.toml [[era]]` | the rule reads the rows | 3 |
| pace constants | `PACE_EASE_S`, `VIEW_EASE_S`, `MIN/MAX_PACE_BIAS` (`runner.rs`), `view_time` and `FORECAST_EVERY` (`protocol.rs`), `MARGIN_FRAMES`, `CATCH_UP_S`, `PACE_WINDOW_S`, `TICK` (`smooth.rs`), `POP_RATIO`, `POP_FLOOR`, `HITCH_RATIO` (bench) | `pace.toml` | read the keys, delete the constants | 3 |
| the burst cycle in docs | `smooth.rs` module docs | pace spec §6 | rewritten with the cut | 3 |
| crater size | `CRATER_RATIO` (copy of the knob default) and `RADIUS_KM` (Earth's radius) in `app/src/input/interact.rs` | the sim's crater via `core:impact`; the planet radius from the frame's knob snapshot | marks §3.2 | 7 (M3) |
| ejecta reach | `apply_crater`'s literal 3 radii and 0.375 blanket factor in `impacts.rs` | `marks.toml [crater] ejecta_radii` | read the row | 7 (M3) |
| obliquity start value | `DayNight::default()` `obliquity_deg: 23.44` (`app/src/input/camera.rs`) | `planet.obliquity`'s default in `knobs/planet.toml` | read the knob default | 5 (the view clock) |
| tile depth | `tiles.rs` `MAX_LEVEL = 12` | derived from `planet.radius` (band 0 §3.7) | a function of the radius | 2 |
| body frame names | `bodies.toml`'s header ("microbe: cells, filaments, …") | `bodies.rs` `FRAMES` | the checker prints the list; the header points at it | 6 |
| life vocabularies in comments | `roles.toml`'s layers, placements, motions, far forms, skins, inputs | the Rust vocabularies | `checker vocab roles`; comments point there | 6 |
| mark building blocks | marks spec §4.3's feature table | the features' Rust declarations | `checker vocab marks --markdown`, included in the spec | 7 (M1 prints, M4 declares) |
| band 1 vocabulary | band 1 §6's list of feature functions | the Rust declarations | `checker vocab detail`, included | 4 |
| code constants of the stateless stack | the WGSL ports of the height, bake and µ functions | `sim-detail`'s Rust constants | generated WGSL (G0) | 1, then each step |
| region level knob name | `numerics.region_level` in the port plan and the life roles spec | `life.regions_level` in `knobs/life.toml` | correct the docs with 0c's status (§9 decision 14) | 0c merge |
| cover far out | `core:life_cover` (sim) against the figure-derived cover (app) | not a copy: two quantities with a check | the comparison test (life roles decision 13) | 6 |
