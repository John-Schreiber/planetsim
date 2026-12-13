# Port plan for 0c: the sim and the app onto sim-space

*Status: built on branch `port-0c`, steps 1–10 done (2026-12-13); 5c,
optimisation and tuning to come (§5). Plan written build-free (2026-12-12,
branch `port-plan`). Written against
[sim-space.md](sim-space.md) as designed: the crate is being built on
`sim-space-impl`, so names below are the design's. Decisions taken
unattended are listed in §9 and in the worklog
`worklogs/2026-12-11-port-plan.md`.*

0c is the replan's big-bang step ([replan, "Migration: big bang, on a
branch"](replan-human-scale.md#migration-big-bang-on-a-branch)): every sim
module and every app reader moves from the icosphere `sim_core::Mesh` to
`sim-space`, tectonics moves to crust particles, and the icosphere, the
three extra icospheres (climate, gyres, life regions) and the plate
rest-frame maps are deleted. Old saves are dropped (`snapshot::FORMAT`
bump). Scenario folders keep working, since they are rasters resampled at
load.

This page tells the build session what to change, in what order, and what
`sim-space` must offer first. It does not repeat the sim-space API, the
data schemas or the band 0 field list: it points at them.

Contents:
1. Inventory
2. Ground rules for the port (shared patterns)
3. Per module
4. Tectonics on particles
5. Order of work and checkpoints
6. Migration of tables and saved state
7. Rust, data and Luau; crates
8. Gaps in sim-space for 0c (consolidated)
9. Risks, estimates, decisions and open questions

## 1. Inventory

Counted on `0.2` at 895360d by grepping for `Mesh`, `mesh.`, `neighbors`,
`locate`, `nearest`, the climate grid, `life.owner`/region maps,
`to_rest`/`to_now`/`rest_index`, `topology`, `CellLookup`, `Refined`,
`mean_spacing`, `ls_gradient`, `rings`, and direct per-cell array indexing
(`elevation[`, `plates.*[`, `flow.*[`, `climate.*[`), then reading each
hit. "Lines" is the rough number of lines that must change (rewritten,
moved or deleted), not the hit count. False positives were dropped
(`sim-lore/src/plate.rs` is the specimen plate, `audio/src/dsp.rs` matched
on unrelated names).

### crates/sim-core

| File | Lines | What |
|---|---|---|
| `src/mesh.rs` (490) | −330 | `Mesh`, `icosphere`, `locate`, `nearest*`, `smooth`, `disc`, `rings`, `ls_gradient*` deleted. The vector helpers (`dot`, `cross`, `normalize`, `tangent_frame`, `from_lon_lat`, `Mat3` ops) stay, renamed to `sim_core::geom` (the module name `mesh` would lie). |
| `src/lib.rs` | 2 | module rename |

### crates/sim/src, by module

| Module | Files (lines today) | Lines to change | Notes |
|---|---|---|---|
| Tectonics | `tectonics/mod.rs` (510), `motion.rs` (423), `crust.rs` (243), `setup.rs` (196), `tests.rs` (123) | ~1,100 (most rewritten) | §4. Rest frames, resampling, hole filling and pit smoothing go. |
| World step | `world/mod.rs` (849) | ~250 | struct on `Space` + `FieldSet`, the step as a schedule |
| Isostasy, flexure | `world/isostasy.rs` (280), `erosion::flexural_filter` | ~130 | |
| World creation | `world/gen.rs` (174) | ~120 | noise on leaf samples, particle seeding |
| Inspection, tools | `world/view.rs` (304), `world/tools.rs` (76) | ~120 | `inspect_cell` by leaf, `reshape`/`ignite` by `disc` |
| Erosion, deposition, routing, lakes | `erosion.rs` (488) | ~260 | |
| Climate grid | `climate_grid.rs` (219) | ~200 (rewritten as a coarse view) | |
| Climate | `climate/mod.rs` (510), `moisture.rs` (339), `radiation.rs` (194), `wind.rs` (175), `tests.rs` (105) | ~250 | |
| Gyres | `gyre.rs` (272) | ~120 | |
| Coasts | `coast.rs` (421) | ~130 | plus `coasts.toml` (§6) |
| Evolution, life regions | `evolution/ecology.rs` (719), `mod.rs` (375), `speciation.rs`, `player.rs`, `shocks.rs`, `types.rs`, `taxonomy.rs`, `tests.rs` | ~280 | regions become a coarse view |
| Impacts | `impacts.rs` (183) | ~30 | |
| Geochem, fertility | `geochem.rs` (328), `World::update_fertility` | ~60 | |
| Landforms | `landforms.rs` (340) | ~120 | |
| Ground | `ground.rs` (416) | ~90 | regolith becomes a stock |
| Detail | `detail.rs` (914) | ~30 | `cell_roughness` only |
| Rasters, scenarios | `raster.rs` (317), `scenario.rs` (757) | ~140 | `from_mesh`/`to_mesh` → space |
| Render fields | `render/fields.rs` (351), `equirect.rs` (202), `colors.rs` (292), `mod.rs` | ~250 | |
| Snapshot | `snapshot.rs` (164) | ~40 | `FORMAT` 24 |
| Focus patch | `patch/faults.rs` (454), `karst.rs` (350), `landscape/mod.rs` (762), `landscape/hydrology.rs` | ~210 | kept working until layer 1 retires it (decision 8) |
| Baseline | `baseline/world.rs` (144), `baseline/mod.rs` | ~70 | the one adapter to re-point |
| Misc | `bench.rs`, `lib.rs` | ~10 | |
| **New** | `cryosphere.rs`, `fields.rs` (process and field registry), `tectonics/particles.rs`, regolith and fire parts | ~1,500 new | §3, §4 |

Sum for `crates/sim/src`: about **3,960 lines changed** in 44 files, plus
**~1,500 new**.

### crates/sim tests and examples

| File | Lines | File | Lines |
|---|---|---|---|
| `tests/landforms.rs` | ~100 | `tests/player_hand.rs` | ~40 |
| `tests/patch.rs` | ~30 | `tests/predictable_plates.rs` | ~25 (§4.8) |
| `tests/shocks.rs`, `ground.rs`, `earth_baseline.rs` | ~30 | `tests/snapshot.rs`, `determinism.rs` | ~15 |
| `tests/baseline.rs` | ~5 | `examples/ground.rs`, `landforms.rs`, `erode.rs`, `canyon.rs` | ~90 |
| `examples/profile.rs`, `compare.rs`, `scenario.rs`, `life.rs`, `layers.rs`, `coasts.rs`, `patch_bench.rs`, `bench.rs` | ~30 | | |

About **365 lines** in 21 files. Every test that builds `World::new(level,
…)` keeps compiling if `level` keeps meaning "leaf level"; the level-4 and
level-5 fast tests become cube levels 5 and 6 (decision 1).

### crates/sim-lore, crates/rules, crates/companion

| File | Lines | What |
|---|---|---|
| `sim-lore/src/stand.rs` | ~30 | per life region; `life.mesh` → region view |
| `sim-lore/src/fieldguide.rs`, `encyclopedia.rs` | ~10 | region centres |
| `sim-lore/src/forecast.rs`, `examples/forecast.rs` | ~5 | `World` clone only |
| `sim-lore/tests/habitus.rs` | ~5 | |
| `companion/src/query.rs` | ~10 | `mesh.level`, region centres |
| `rules` | 0 | sees only `RulesWorldSnapshot` aggregates |

About **60 lines** in 7 files.

### app/src

| File | Lines | What |
|---|---|---|
| `render/tiles.rs` (1207) | ~150 | `bake_lookup`/`CellLookup` from `Space`; `FACES` become wrappers of `sim_space::cube` (sim-space §1) |
| `render/globe.rs` (464) | ~120 | `topology: Mesh` → `Space`; per-leaf buffers |
| `render/refine.rs` (133) | −133 | deleted (legacy refined mesh; jittered samples replace its domain warp) |
| `sim_bridge/prep.rs` (292) | ~60 | `land_gradient` from sim-space `gradient`; new-space hand-off |
| `sim_bridge/smooth.rs` | ~20 | |
| `render/flow.rs`, `fauna.rs` | ~80 | tracer `nearest(p, hint)` → `locate` |
| `audio.rs`, `input/pick.rs`, `ui/inspect.rs`, `ui/guide/range.rs` | ~55 | `locate`, `neighbours` |
| `sim_bridge/simthread/runner.rs`, `io.rs`, `protocol.rs`, `sim_bridge/mod.rs` | ~40 | `mesh.level`, hovered leaf |
| `render/shore.rs`, `effects.rs`, `moon.rs`, `rivers.rs`, `sky.rs` | ~40 | spacing, colours by leaf |
| `render/patchview.rs`, `patchtex.rs` | ~60 | until layer 1 |
| `dev/demo.rs`, `dev/bench/views.rs`, `dev/bench/mod.rs` | ~40 | |
| `assets/shaders/globe_vertex.wesl` | ~40 | lookup texel format (§3.18) |

About **830 lines** in 25 files.

### Totals

| | Files | Lines changed | New |
|---|---|---|---|
| sim-core | 2 | ~330 (deleted) | |
| sim src | 44 | ~3,960 | ~1,500 |
| sim tests, examples | 21 | ~365 | ~400 (new tests) |
| sim-lore, companion, rules | 7 | ~60 | |
| app | 25 | ~830 | |
| **All** | **99** | **~5,550** | **~1,900** |

The replan's "about 44 files in the sim and 22 in the app" holds for
sources; tests and examples add the rest.

## 2. Ground rules for the port

These patterns apply to every module in §3, so §3 only names deviations.

### 2.1 Indices: a leaf index is the new cell index

Every per-cell `Vec` today is indexed `0..mesh.len()`. On the branch it is
indexed `0..space.len()` in Morton order. Two stages, so the branch
compiles early (§5):
1. **Leaf arrays.** `World` holds `space: Space` and keeps its plain
   `Vec<f64>` fields, now one entry per leaf. Modules call `Space`
   (`neighbours`, `area`, `sample_pos`, `locate`, `sample`) instead of
   `Mesh`. Nothing uses tendencies yet.
2. **Fields.** Each module's arrays move into the `FieldSet` under
   `FieldDecl`s declared beside the module, its process is registered in
   the schedule, and slow solves become tendencies (§2.4).

Stage 1 exists only on the branch; stage 2 is what merges.

### 2.2 Geometry replacements

| Today (`Mesh`) | On `sim-space` | Note |
|---|---|---|
| `mesh.pos[i]` | `space.sample_pos(i)` | the jittered sample, where values live |
| `mesh.area[i]` (sr) | `space.area(i)` | `area_m2` stays a cached `Vec` (× R²) |
| `neighbors(i)`, `neighbor_angles(i)` | `neighbours(i)` with face `length`; angle = chord between samples | the angle is computed once per tree change into a cached `Vec` (gap G2) |
| the `W = 0.577` Voronoi edge factor (`erosion::diffuse`, `gyre`) | the real face length / sample distance | removes a hexagon assumption |
| `mean_spacing()` | `√(area)` per leaf, or the level's nominal size | spacing-scaled knobs read the leaf's own size |
| `locate(p, hint)` with barycentric weights | `locate(p)` for the leaf, `sample_weights(p)` for interpolation stencils | gap G3 |
| `nearest_fast(p)` | `locate(p)` | exact, no hint |
| `smooth(field, passes)` | `space.smooth(field, passes)` or a physical-width kernel | gap G4 |
| `disc(c, cos_r)`, `rings(i, k)` | `space.disc(p, r)`, `space.rings(i, k)` | gap G4 |
| `ls_gradient*` | `space.gradient(i, values)` | gap G1 |
| `Mesh::icosphere(level)` for coarse grids | a coarse view (§2.3) | |

### 2.3 Coarse levels: one tree, coarse views

Today three more icospheres exist: the climate (`climate_level_offset`,
level 5), the gyres (`gyre_level` 5) and the life regions (`life.regions_level`
4), each with its own nearest-cell owner map and triangle stencils. On the
cube sphere they become **coarse views of the same keys**: a coarse level's
nodes are the ancestors of the leaves, so

- **owner** (fine → coarse) is key arithmetic: the leaf's ancestor at the
  coarse level, no search;
- **restriction** (`down_mean`, `down_max`, ecology's region sums) is a
  segmented reduction over a contiguous run of leaves, because a node's
  descendants are one run in Morton order. Ordered, so deterministic;
- **prolongation** (`up_at`, `up_vec_at`) is `sample` on the coarse view at
  the leaf's sample position, which is smooth and replaces the triangle
  stencils.

Sim-space §14 names `Space::level_view(level)` as undesigned. For 0c a
uniform tree is enough, so the minimum is a `CoarseView { space: Space,
runs: Vec<Range<u32>> }` built with `Space::uniform(level, seed, cfg)` and
the runs from key containment (gap G5). In 0d, when the tree adapts, the
same type is rebuilt after each `Remap`.

### 2.4 Solve → tendency, per process kind

The replan's pacing design ([replan, "Goal across all
steps"](replan-human-scale.md#goal-across-all-steps-smooth-regular-pacing-in-time))
says every process applies every tick as a rate. Processes fall into four
kinds, and each module in §3 says which it is:

| Kind | Rule | Modules |
|---|---|---|
| **Every tick** | cadence 1, writes state directly; no tendency needed | erosion, isostasy, routing, impacts, geochem box, particle motion |
| **Local, staggered** | solves 1/N of the leaves per tick in Morton chunks (`Scheduler::due`); writes a tendency per leaf: `(solved − current) / N` for intensive targets, the solved rate for stocks | coast, fertility, life regions, cryosphere mass balance, tectonic boundary solve (§4.5) |
| **Global iterative** | an iterative solve (Jacobi, relaxation) runs `iterations / N` iterations every tick, warm-started; every N ticks its latest iterate is published as tendencies | climate, gyres (decision 6) |
| **Global box** | a few numbers per tick; no spatial stagger | carbon and water cycles, sea level, O₂ and CH₄ |

A tendency toward a published solution is interpolation in time, not a
thermostat: the target is the physics' answer, not a set point (DESIGN 7a).
Where a module today relaxes toward a computed target as physics
(isostasy's `mantle_relaxation_yr`), that stays physics.

### 2.5 Fields: declaration, kind and units

Fields are declared once beside their module (sim-space §4). The band 0
spec's §3.1 table is the list of new 0c fields; §3 below names each
module's fields and refers there for the new ones. Rules used:
- Per-area quantities with conserved totals (water depth, sediment,
  regolith, ice) are **intensive** in metres per area, so split and merge
  keep `∫ v dA` (sim-space §4, "Intensive, split").
- **Vectors** (wind, currents, ice velocity) are stored as three intensive
  components in sim axes and projected to east/north on read. Their remap
  is then plain per component, and no tangent frame enters the store
  (gap G6, decision 12).
- **Several numbers per leaf** (`regolith_mix`, coast scores) are separate
  scalar fields named from one Rust array of part names
  (`core:regolith_mix.clay` …), so the list has one source.
- Field ids carry no unit suffix (data-schemas decision 8): `core:ice`,
  `core:regolith`, `core:fire_regime`.

### 2.6 Tests in every module

Each ported module keeps its unit tests on a small uniform space (level
3–5) and gains, where it moves a stock, a conservation test (total before
and after a step within 1e-12 relative, as sim-space §4's tests). The
world-level checks are the baseline fixture, determinism, snapshots and
`predictable_plates` (§5).

## 3. Per module

Each entry: **reads / writes today**, **fields on sim-space** (R = Rust
field, D = derived, S = stock-like intensive per area, I = intensive),
**schedule** (`crates/sim/data/schedule.toml` row), **tendency**, **API**
(gaps G# in §8), **tests**, **deleted**.

### 3.1 Tectonics

See §4 for the design. Summary for the table:
- **Today** reads and writes `Tectonics` per cell (`plate`, `continental`,
  `age_myr`, `boundary`, `convergence_m_yr`, `thickness_m`, `tectonic_m`,
  `dynamic_topo`), plus `elevation`, `surface_load` and `uplift`
  (`tectonics/mod.rs:456–509`, the step).
- **Particles** own crust thickness, tectonic thickness, surface load,
  age, type, plate, dynamic topography and the rock column. **Leaf fields**
  (D, rebuilt from particles): `core:plate`, `core:continental` (share
  0–1), `core:crust_age` (Myr), `core:crust_thickness` (m),
  `core:boundary` (kind), `core:convergence` (m/yr), `core:uplift` (m/yr,
  a tendency on particles).
- **Schedule:** `tectonics` (motion every tick; boundary solve staggered,
  plate dynamics global; §4.5).
- **Deleted:** `Plate::rest`, `Tectonics::rest_index`,
  `rebuild_rest_frames`, `advance_rotations`' caps, `sample_boundaries`
  and its hole filling (`motion.rs:103–181`), `smooth_continental_pits`
  (`crust.rs:227–243`, an artifact fix for nearest-cell resampling), the
  `Fx` hasher and `FxMap`.

### 3.2 Isostasy and flexure

- **Today:** `world/isostasy.rs:15–108`. `step_crust_airy` thickens crust
  by `uplift`, delaminates, runs lower-crustal flow, and moves elevation
  by local Airy; `relax_isostasy` turns surface change into thickness
  change and surface load, then relaxes elevation toward the flexural
  Airy + thermal + dynamic target on `mantle_relaxation_yr`. Sea level by
  volume bisection (`isostasy.rs:110–250`).
- **Fields:** `core:elevation` (R, I, m) stays a leaf field. Thickness,
  tectonic thickness and surface load move to particles (§4.3). The
  isostatic target per leaf is computed from the binned crust (§4.4);
  erosion's change of elevation is scattered back onto the contributing
  particles' `thickness_m` and `surface_load_m` with the binning weights,
  so it rides with the crust as it does today through the rest frames.
- **Schedule:** `isostasy`, cadence 1. **Tendency:** none (every tick).
- **API:** binning weights per leaf (§4.4), `smooth` or a kernel for the
  flexural filter (G4).
- **Lower-crustal flow** (`crust.rs:169–225`) runs on particles: excess
  over `max_crust_thickness_m` moves to particle neighbours by the same
  rule, using the particle hash (G9).
- **Tests:** `sea_level_matches_exact_bisection` unchanged; new: a column
  eroded and deposited conserves crust volume (Σ thickness × area over
  particles).
- **Deleted:** the per-cell thickness arrays.

### 3.3 Erosion and deposition

- **Today:** `erosion.rs:270–488`: implicit stream power on the stack,
  deposition with lakes and marine hops, landsliding by threshold slope,
  linear diffusion with the hexagon factor `W`. Reads `flow`,
  `erodibility`, `area_m2`, dust fields. World wiring in
  `world/mod.rs:524–549`.
- **Fields:** `core:elevation` (written), `core:erodibility` (D),
  `core:erosion_rate` (D, m/yr; band0 §2.2, today `surface_change`
  internal), **`core:regolith`** (R, S, m; band0 §3.1) and
  **`core:regolith_mix.*`** (R, I; band0 §3.1),
  **`core:suspended_sediment`** (D, g/m³; band0 §3.1),
  `core:sediment_to_deep_ocean` (a global, m³).
- **Regolith as a stock (new):** production by weathering at today's
  `ground.rs` cover rate (the formula moves, not the numbers), removal by
  incision and landsliding first (bedrock below), addition by deposition
  and dust fall. The mix is mass-weighted on deposition. Erosion still
  lowers `elevation`; regolith only tracks how much of the lowering came
  out of loose cover, so erodibility rises where regolith is thick
  (knob `surface.regolith_erodibility`, default 1.0 = no change until
  0e tunes it).
- **Schedule:** `erosion`, cadence 1. **Tendency:** none.
- **API:** the stack and receivers from routing; `for_each_face` (G7) for
  diffusion with true face lengths (`flux = κ · Δh · length / distance`,
  divided by area): this replaces `W` and is exact on mixed levels in 0d.
- **Tests:** `stack_orders_receivers_first` on a space; new: diffusion
  conserves Σ h·area on a closed tree; regolith conservation (production
  − removal + deposition = change).
- **Deleted:** the `W` constants.

### 3.4 Routing and lakes

- **Today:** `erosion.rs:103–268` (`route`): priority flood with a bucket
  queue seeded from coastal ocean cells, steepest-descent receivers over
  `neighbor_angles`, a breadth-first stack, discharge with lake
  evaporation and lake fraction. DESIGN 16's speedups are in it.
- **Fields:** `core:discharge` (R, D, m³/s; band0 §2.2), `core:lake_level`
  (D, today `Flow::filled`), `core:lake_fraction` (D),
  `Flow::{receiver, receiver_dist_m, stack}` stay plain arrays owned by
  routing (derived, not fields, rebuilt every tick, not saved).
- **Schedule:** `routing`, cadence 1. **Tendency:** none.
- **API:** `neighbours` with a cached chord distance per neighbour (G2);
  the flood visits neighbours in the order `neighbours` gives (fixed per
  tree), so the pop order and the result stay deterministic. Single
  receiver (D8-like) as today for 0c; **multiple flow directions** are the
  isotropy test's call (sim-space §9) and are a 0d change, since the
  baseline's river statistics are defined on single receivers.
- **Endorheic basins:** the baseline finds none (Earth ~18 %). That is a
  0d calibration (the lake balance exists), not a port change.
- **Tests:** as today; plus seams: a basin that crosses a cube edge drains
  (route on a tilted plane spanning faces 0 and 2).
- **Deleted:** nothing beyond `Mesh` calls.

### 3.5 Coasts

- **Today:** `coast.rs:194–380` classifies shoreline cells from wind,
  fetch (rings), relief, discharge, temperature, vegetation and reef life
  into 10 scored types; palette colours matched by position.
- **Fields:** `core:coast_score.<type>` (D, one per type, from
  `coasts.toml`), `core:coast_type` (D, argmax), `core:tide_range` (D),
  **`core:wave_energy`** (D, W/m; band0 §3.1, from wind, fetch and shelf).
- **Schedule:** `coast`, cadence 2, phase 1, staggered. **Tendency:** on
  the scores (continuous), so `coast_weights` for the renderer never jump;
  `coast_type` is the argmax and its flips carry a timestamp for easing in
  layer 1.
- **API:** `rings(i, fetch_rings)` (G4); `coast_distance` signal
  registered for 0d's refinement.
- **Data:** `coasts.toml` replaces `TYPES` and the score array, with the
  bit-for-bit check of data-schemas decision 14 written against the
  factor function (it doesn't need a mesh, so it can run before the
  icosphere goes). Palette `[[coast]]` keyed by id (§6).
- **Tests:** `coasts_follow_the_physics` on a space.
- **Deleted:** `CoastType` discriminant order as identity, `COAST_TYPES`.

### 3.6 Climate and its grid

- **Today:** `climate_grid.rs` runs `Climate` (`climate/`) on an
  icosphere one level coarser and interpolates every output to the fine
  mesh with triangle stencils and tangent frames, lapse-correcting
  temperature and recomputing runoff on the fine mesh. `Climate` uses
  `ls_gradient_with` for terrain (`wind.rs:63`), semi-Lagrangian upstream
  stencils via `locate` (`wind.rs:43`), `smooth` (wind, orography,
  maritime spread), neighbour loops for currents, and latitude bands by
  area (`radiation.rs:105–190`).
- **Fields (fine leaves):** `core:temperature` (R, I, °C),
  `core:precipitation`, `core:runoff` (m/yr), `core:vegetation` (0–1),
  `core:wind`, `core:current`, `core:gyre_current` (vectors, §2.5),
  `core:sst_anomaly`, `core:upwelling`, `core:dust_source`,
  `core:dust_deposition`; new derived per band0 §3.1:
  **`core:soil_moisture`**, **`core:temperature_amplitude`**,
  `core:humidity`, `core:cloud_fraction` (derived until the air shells).
  The coarse climate's own arrays stay inside `Climate` on its view (not
  fields: internal solver state, saved as today).
- **Grid:** `ClimateGrid` becomes a `CoarseView` (§2.3). Its absolute
  level is a knob (`numerics.climate_level`, default 5; decision 3)
  instead of an offset, because cube levels don't match icosphere counts.
- **Schedule:** `climate`. Global iterative (§2.4): today's
  `iterations_per_step` split across the cadence, published as tendencies
  on the fine fields. The baseline found `climate_every_steps = 1` today,
  while the drafted `schedule.toml` says 2; 0c starts at cadence 1 to
  match the fixture and 0d tunes it.
- **API:** `gradient` (G1), `sample_weights` for upstream stencils (G3),
  `smooth` (G4), coarse view (G5).
- **Thermostat audit (DESIGN 7a):** precipitation's `precip_relaxation`
  and SST's `sst_relaxation_days` are relaxations toward computed targets.
  Under tendencies they become rates of the solved fields; the audit note
  for each goes in the module docs as it is ported.
- **Tests:** `climate/tests.rs` on a coarse uniform space; the band
  checks (rain at the ITCZ, deserts in the subtropics) are mesh-free and
  keep their numbers.
- **Deleted:** `climate_grid.rs`'s owner map, stencils and frames;
  `climate_level_offset`.

### 3.7 Gyres and ocean

- **Today:** `gyre.rs`: a Stommel streamfunction by Jacobi on an
  icosphere at `gyre_level`, with least-squares gradient weights, a
  coarse-to-fine nearest map and fine-to-coarse stencils; run every
  `gyre_every` climate updates (`climate/mod.rs:496`).
- **Fields:** `core:gyre_current` (vector, D on fine leaves). `psi` stays
  solver state on the view (saved for the warm start).
- **Schedule:** `gyres`, cadence 6, `stagger = false` as drafted, but as a
  global iterative solve: `iterations / 6` per tick, published as a
  tendency every 6 ticks (decision 6). That removes the gyre beat the
  baseline sees in step time (period 3, 920×).
- **API:** coarse view (G5), `gradient` weights (G1), true face lengths
  for the Laplacian (G7) in place of `W`.
- **Ocean shells:** `FluidLayer` columns exist per leaf (sim-space §5) but
  stay empty in 0c; 0e fills them. Gyres stay barotropic.
- **Tests:** a gyre in a closed rectangular basin has its western
  boundary current on the west side (new; there is none today).

### 3.8 Ice (new: cryosphere)

- **Today:** no ice field. Ice is `temperature < ice_temp_c` wherever it
  is read: albedo (`radiation.rs`), vegetation, ecology (`ecology.rs:47`),
  carbon cycle, render colours, the baseline's ice fraction.
- **New (band0 §3.1, decision 7 there):** a `cryosphere` module with
  **`core:ice`** (R, S, m of ice per area), **`core:mass_balance`** (D,
  m/yr w.e.), **`core:ice_velocity`** (D, vector) and `core:meltwater`
  (D). Mass balance: accumulation = precipitation × snow fraction (from
  lapse-corrected temperature), ablation by positive degree-years
  (knob `ice.melt_m_per_k_yr`, default 0.6 m/(K·yr) from Earth's ~6 mm
  w.e./(K·day) over the melt season; TUNE). Flow: shallow-ice
  approximation as a diffusion of the ice surface, `D = Γ H^(n+2)
  |∇s|^(n−1)`, n = 3, Γ from Glen's law at −10 °C, explicit with
  sub-steps on faces (G7). Ice over the sea floats off past the grounding
  line (calving: removed and counted as ocean water).
- **Coupling:** albedo, vegetation, ecology and the carbon cycle read
  `ice > ice.cover_m` (knob, default 1 m) instead of the temperature
  threshold. **Sea level** subtracts the ice stock's water from the ocean
  volume (`ocean_volume_at`), so ice ages lower the sea. Ice load joins
  the surface load for isostasy (rebound after deglaciation).
- **Schedule:** a new `cryosphere` row (uncomment the draft's): cadence
  2, staggered mass balance; flow every tick (it is a diffusion and must
  see current thickness).
- **Plates rule:** the ice load is surface load, never tectonic
  thickness, so `predictable_plates` holds.
- **Baseline:** the fixture's `ice fraction` is defined by the
  temperature threshold. Record both the old definition and `ice > 1 m`
  in 0c; the fixture keeps checking the old one (decision 10).
- **Tests:** a cold plateau grows ice and the ice flows downhill;
  conservation (accumulation − ablation − calving = change); sea level
  falls by ice volume / ocean area.

### 3.9 Evolution and life regions

- **Today:** `Evolution` owns an icosphere at `life.regions_level` 4 and
  `owner` (cell → region). `ecology.rs:30–100` sums per-cell environment
  into regions by area, picks a centre cell per region for plate and
  vent, and reads region neighbours for dispersal and plate-boundary
  barriers (`ecology.rs:125–170`). `World::climate_region` maps climate
  cells to regions; `apply_life` hands cover and albedo back per climate
  cell. Wildfire is per region (`ecology.rs`, `fire`).
- **Regions:** a `CoarseView` at `life.regions_level` (cube level 4,
  1,536 regions, ~580 km; decision 2). `owner` is key arithmetic;
  region sums are run reductions; `climate_region` disappears (the
  climate view and the region view share keys, so one is an ancestor of
  the other).
- **Fields:** region state (`pop` per lineage, cover, albedo, wood,
  burrow) stays inside `Evolution` on the region view; it is not per leaf.
  Per leaf, derived: `core:life_cover`, `core:life_albedo` (prolonged with
  `sample`, so region edges blur instead of stepping), and new
  **`core:fire_regime`** (R, I, yr; band0 §3.1): per leaf from fuel
  (vegetation × harvester biomass of the region), dryness (PET over
  precipitation) and lightning (convective rain, from the ITCZ term);
  the region's fire activity becomes the area-weighted mean of its
  leaves (restriction), so the life model sees what it saw.
- **Schedule:** `life`, cadence 2, phase 1, staggered by region chunks;
  global totals (O₂, CH₄, biomass) from the latest region values every
  tick. Speciation and extinction are discrete events with a timestamp.
- **API:** coarse view with neighbours (G5).
- **Tests:** `evolution/tests.rs` on a level 3 region view (was icosphere
  3); `modern_biosphere_holds_oxygen` and `lifeless_planet_loses_oxygen`
  unchanged in numbers' bands.
- **Deleted:** `Evolution::mesh`, `owner` as a stored `Vec`,
  `region_of` by nearest search, `climate_region`.

### 3.10 Impacts

- **Today:** `impacts.rs:169–183` `apply_crater` loops all cells by
  angular distance; `World::step` applies the life kill by position.
- **Port:** `space.disc(pos, r)` (G4) instead of a full loop. The crater
  is a change of elevation, so isostasy scatters it onto particles like
  any surface change. Craters as marks are layer 1.
- **Schedule:** `impacts`, cadence 1. **Tests:** a crater's volume is
  removed and its rim added (unchanged), on a space.

### 3.11 Geochem and fertility

- **Today:** `geochem.rs:202–328` water and carbon cycles read per-cell
  elevation, area, temperature, runoff, vegetation, `life.rock` by
  `life.owner`; `World::update_fertility` (`world/mod.rs:693–728`) makes
  soil and sea fertility per cell.
- **Fields:** `core:soil_fertility`, `core:sea_fertility` (R, I, 0–1).
  The carbon and water states stay global.
- **Schedule:** carbon and water as global boxes every tick (cheap; the
  plate-step coupling of `step_water` becomes per-tick spread and
  subducted area, §4.6); fertility `life` cadence, staggered, as
  tendencies.
- **Deleted:** the `life.owner` indexing (region by ancestor key).

### 3.12 Landforms

- **Today:** `landforms.rs:123–247` deformation per cell from plate edge
  motion (neighbour plates, rings of 3), and karst per cell
  (`karst_at`).
- **Port:** reads `core:plate`, `core:boundary`, `core:convergence` and
  the plates' rotations; `rings` (G4). Tectonic landforms B/C and
  collapse are ported, not redesigned (roadmap 0c row).
- **Fields:** `core:karst.*` (D; style from `karst.toml` when that table
  lands, §6). Not a scheduled process: derived on demand for the view and
  the patch.
- **Tests:** `tests/landforms.rs` uses plate rotations and rest-frame
  points (`landforms.rs:32`, `157–173`); rest-frame cells become
  plate-frame positions (§4.2), the assertions stay.

### 3.13 Ground

- **Today:** `ground.rs` derives `CellGround` per cell (composition,
  cover, wetness, grain, rockiness, age, erosion, leaching) from rock
  settings, slope over neighbours, and plate boundaries.
- **Port:** `cover` becomes the `core:regolith` stock (§3.3) and
  `wetness` reads `core:soil_moisture`; the rest stays derived per leaf.
  `slope` uses `gradient` (G1). `bedrock_parts` reads the particle
  column's top layers once the columns hold materials (§6, 0c minimal).
- **Tests:** `tests/ground.rs` on a space.

### 3.14 Render fields (sim side)

- **Today:** `render/fields.rs` builds per-cell arrays for the app
  (`life_fields`, `wildfire`, `fauna`, `coast_weights`, `climate_cells`,
  `rivers` as cell pairs, `volcanic_glow`), `map_nearest_regions`
  (region by nearest), `sample_grid` for equirect output; `colors.rs`
  per-cell colours.
- **Port:** every packer runs over leaves; region-to-leaf by ancestor;
  `rivers` returns leaf pairs; `sample_grid` uses `sample_many` (sim-space
  §3). Render fields are a list derived from `FieldSet::decls()` where
  the packer is a plain field read (sim-space §4, "one list").
- **Not a process.** Built per frame request on the sim thread, as today.

### 3.15 Snapshot

- **Today:** `snapshot.rs`, `FORMAT = 23`; meshes serialize as levels and
  are rebuilt; rest frames are rebuilt.
- **Port:** `FORMAT = 24`. Saved: the space (seed, config, leaf keys),
  `FieldSet` values and tendencies of fields with `saved`, scheduler
  bounds, particles (ids, plate-frame positions, attributes, columns),
  plates (rotation, omega), the coarse views' solver state (climate
  internal arrays, `psi`, evolution regions), milestones and traits by id
  (§6), and the data and mod hashes (sim-space §8). Derived fields are
  rebuilt after load (`restore_geometry` grows into "rebuild derived").
- **Tests:** `tests/snapshot.rs`: save, load and run on equals never
  saving, bit for bit (unchanged requirement).

### 3.16 Forecasts

- **Today:** `sim-lore/src/forecast.rs` clones `World` and steps branches
  with `StepOptions` (coasts off).
- **Port:** nothing but the clone (the `Space` and `FieldSet` clone).
  Forecast branches use the same base ticks and tendencies (replan,
  "Where it lands"). DESIGN 15's "coarser forecast mesh" becomes
  `coarsen` on the clone, a 0d option. `schedule.toml`'s `forecast` row is
  the app's ensemble launch cadence; it isn't a sim process, so it moves
  to an app setting or gets `runs = "app"` (decision 13).

### 3.17 World step

- **Today:** `World::step_with` (`world/mod.rs:511–647`) hard-codes the
  phases and beats: crust, surface, isostasy, plates every
  `tectonics.step_yr` (1 Myr = 10 steps), climate every
  `climate_every_steps`, coasts every 5 climate updates, then routing.
- **Port:** `step` becomes one base tick:
  1. particles rotate (every plate, one matrix each);
  2. the scheduler runs each due process in a fixed order (tectonics
     boundary chunk, isostasy, erosion and deposition, impacts,
     cryosphere, climate iterations, gyres iterations, coast chunk, life
     chunk, fertility chunk, geochem boxes);
  3. `apply_tendencies(dt)`;
  4. queued Luau writes and data-field processes (data-schemas §4.1);
  5. routing.
  `StepOptions` maps to "skip these process ids". `Timings` keys by
  process id (from the schedule, one list).
- **Fields registry:** `sim::fields` holds the `register(&mut FieldSet)`
  calls of every module in one ordered list, so declaration order (and
  handles) are fixed.
- **Deleted:** `tectonic_clock_yr`, `COAST_EVERY_UPDATES`,
  `climate_every_steps` (now `schedule.toml`), `climate_level_offset`,
  `climate_region`, the per-phase `Timings` fields.

### 3.18 App readers

- **The app's copy of the grid.** `Globe::topology: Mesh` becomes a
  `Space`. For a uniform tree it is rebuilt from `(level, seed, config)`;
  frames carry a tree version, and in 0d a changed tree ships its keys.
- **Globe shader lookup.** `tiles.rs:192–292` bakes a 6-face cube-map
  texture whose texels hold three cell indices and barycentric weights,
  read bilinearly in `globe_vertex.wesl:362–388`. On the port the texel
  holds the **four** largest-weight leaves of `sample_weights` at the
  texel's direction, renormalised (`[leaf0..3]` in a `Rgba32Uint` texel
  plus a second texture of four unorm16 weights, or 3 leaves + 2 weights
  as today if the format must stay; decision 14). The faces and texel
  grid are already the tiles' faces, so the texel → key relation is exact.
  In layer 1 tiles address leaves by key and this lookup goes.
- **`refine.rs`** (the legacy refined mesh for the globe↔map blend) is
  deleted; the blend draws CDLOD tiles at the map projection (it already
  does above `LegacyGlobeMesh`'s use; check `globe.rs` for the last
  caller).
- **Per-leaf packers** (`prep.rs` `pack_cells`, 14 words per cell):
  unchanged in format, one record per leaf. `land_gradient` uses
  `gradient` (G1).
- **Point readers** (pick, hover, inspect, audio, fauna, flow tracers,
  guide range): `topology.nearest(p, hint)` → `space.locate(p)`;
  neighbour loops → `neighbours`.
- **Face table:** `tiles.rs` `FACES`, `FACES_F64` and
  `cube_to_sphere_f64` become wrappers of `sim_space::cube` (sim-space §1,
  "One source of truth"), and the interim face-table test is deleted with
  them.
- **Smoother:** unchanged in 0c (layer 1 cuts it to a fallback). With
  tendencies, its keyframes stop jumping, which is the first visible win.

### 3.19 Companion, rules, lore

- **Companion** (`companion/src/query.rs:252`, `:975–980`): reports the
  leaf level and region centres from the views. Field lists for the
  companion derive from `decls()` later (layer 3 UI); not in 0c.
- **Rules:** no change in 0c. The Luau surface of data-schemas §4 is its
  own build step; 0c only makes sure every field it will expose is
  declared.
- **sim-lore:** `stand.rs` works per region; it takes the region view
  instead of `life.mesh` and maps regions to leaves by ancestor.

## 4. Tectonics on particles

The replan's split ([replan, "Plates as particles,
now"](replan-human-scale.md#plates-as-particles-now)): crust particles
(Lagrangian) own the solid earth, the tree (Eulerian) owns what flows.
This section turns today's `tectonics/` into that, keeping its physics
and its knobs where they still mean something.

### 4.1 What carries over unchanged

Plate dynamics (`motion.rs:293–385`: slab pull from trench share, keel and
collision drag, relaxation, pole wander and alignment, rifting by keyed
draws), plumes (`crust.rs:58–134`), Airy isostasy
(`TectonicParams::isostatic_elevation`, `thickness_for`), ocean-floor
subsidence, arc emergence on tectonic crust against the fixed datum,
delamination, subduction erosion, collision thickening, and the keyed
random streams (`Tectonics::keyed`). They are rules about plates and
columns; only the columns move from cells to particles.

### 4.2 State

**Plates:** `omega`, cumulative `rotation`, `subducting`, `colliding` (as
today, `mod.rs:330–346`, minus `rest`).

**Particles** (sim-space `Particles`), one per crust patch:

| Attribute | Unit | Note |
|---|---|---|
| `id` | — | ascending, never reused |
| `plate` | — | |
| `rest` | unit vector | **position in the plate's frame**, constant while the particle lives (decision 11) |
| `area` | sr | the patch of crust it stands for; new at a ridge = the gap it fills |
| `crust` | oceanic / continental | |
| `age` | Myr | since formation |
| `thickness_m` | m | full crust, surface processes included |
| `tectonic_m` | m | tectonic processes only; plate decisions read this |
| `surface_load_m` | m | net erosion and deposition, relaxing flexurally (`flexural_memory_myr`) |
| `dynamic_m` | m | plume swell already applied |
| `state` | surface / subducting(since tick) / dead | §4.6 |
| rock column | `Columns<RockLayer>` | 0c: basement and sediment layers; 0e fills it |

The world position is `R_plate · rest`, computed once per tick for all
particles (a parallel map, collected in order). Storing plate-frame
positions makes rigid motion exact: no renormalisation creep over a
gigayear, and the "rest frame" survives as what it really is, the plate's
frame, with no per-plate map. Sim-space §6 stores world positions and
lists this as the alternative; 0c needs it (gap G8). Each tick
`R ← Rot(ω̂, |ω| dt) · R`, re-orthonormalised every 64 ticks (Gram–Schmidt,
fixed order), so rotation is continuous (replan pacing item 3).

On a rift the new plate copies the old plate's `rotation` (as
`motion.rs:400` does), so the moving particles keep their `rest`. Detail
that rides with plates (faults, karst in `patch/`, band0 decision 4)
anchors to a plate-frame position: `Key::at(rest, anchor_level)` replaces
"rest-frame cell index".

**Seeding:** `World::new` puts one particle at the sample of each leaf of
the **crust grid** (§4.3), with `area` = the leaf's area, crust type,
thickness and age from today's generator (`world/gen.rs:40–95` and
`Tectonics::from_fields`), plate from `random_plates` (`setup.rs:166`),
`rest = R⁻¹ · pos` with `R = I` at start.

### 4.3 The crust grid: plate decisions on a fixed level

Plate decisions must not read surface state (DESIGN "Rule: continents stay
predictable"). In 0d the stored tree refines by relief, coasts and
discharge, which are surface state. If boundaries were classified on the
leaves, an eroding mountain could refine the tree and so change where a
gap or an overlap is found. So:

- **Boundary classification, insertion and removal run on a fixed
  uniform level, the crust grid** (`interior.crust_level`, knob, default =
  the 0c leaf level, 7; decision 5), a `CoarseView` that never refines.
- Leaves at or above that level read crust from it by restriction;
  leaves below it (0d) by `sample`. The crust grid is a function of the
  particles only, so plate decisions stay a function of tectonic state.
- `tests/predictable_plates.rs` then holds by construction; in 0d it
  gains a run with refinement on.

### 4.4 Binning: from particles to crust per node

Every tick, after motion:
1. **Hash.** `bin` the surface particles into crust-grid nodes
   (sim-space `Particles::bin`, `locate` per particle, stable counting
   sort; deterministic).
2. **Gather per node, per plate.** For node `c` with sample `x`, take the
   particles of the node and its edge neighbours, weight each by
   `w = W(|x − pos| / h) · area` (Wendland C2, `h = interior.bin_radius`
   × node size, default 1.5), and sum per plate. A plate **covers** `c`
   when its weight sum reaches `interior.cover_min` (default 0.5 of a
   full node's sum).
3. **Pick.** Among covering plates, the most buoyant wins (continental
   first, then younger: `more_buoyant`, `motion.rs:33`). The winner's
   weighted means give the node's `thickness_m`, `tectonic_m`,
   `surface_load_m`, `dynamic_m`, age and continental share; its plate is
   the node's plate. The runner-up gives the boundary kind (collision,
   subduction, island arc, as `motion.rs:166–172`) and the convergence
   (relative velocity at `x`). No covering plate: a **gap** (spreading).
   One covering plate with a different-plate neighbour node within one
   hop and diverging motion: also spreading (`Boundary::Spreading` for
   vents, as today's gap cells).
4. **Leaf values.** Leaves take the node values (restriction or `sample`,
   §4.3) as derived fields (§3.1). Because the weights are smooth in
   particle position, a particle crossing a node edge changes values
   gradually: no step per crossing, unlike nearest-cell resampling.

The weights of step 2 are kept per node (CSR, particle index and weight)
until the next binning. Isostasy and erosion use them to **scatter**
surface changes back: a change `Δh` of a leaf's thickness becomes
`Δthickness_p = Δh · area_leaf · w_p / Σ (w·area)` on its winner's
particles, which conserves crust volume exactly (up to the last-particle
remainder rule of sim-space §4). Subducting particles are not in the
weights, so erosion never reaches crust that is no longer at the surface.

### 4.5 Boundary events, uplift and the schedule

`tectonics` runs in three parts:

| Part | When | What |
|---|---|---|
| motion | every tick | plate rotations, particle positions, binning (§4.4) |
| boundary solve | staggered over `cadence` ticks by crust-grid chunks | insertion (§4.6), removal (§4.6), arc emergence, subsidence, uplift rates per node |
| dynamics | global, once per cadence | slab pull, drag, wander, rifts, plume birth; Δω applied as a tendency over the next cadence (ω changes smoothly) |

Cadence: the draft's 4 ticks. With today's 0.1 Myr steps that is a
boundary pass per 0.4 Myr, against one plate step per 1 Myr today, and
nothing jumps because motion is every tick.

**Uplift is parametric, as today, and applied as a rate.** The boundary
solve sets a node uplift rate `u = conv × gain(kind)` (the
`collision_uplift`, `andean_uplift`, `island_arc_uplift` knobs) plus plume
volcanism and arc magmatism (§4.6). Today's spreading of uplift into belts
by `orogen_width_passes` neighbour-averaging passes (`mod.rs:497`) is a
width that depends on the mesh. It becomes a kernel of physical width,
`interior.orogen_width_km` (default 300 km, which is today's 3 passes at
~110 km spacing), so belts look the same at any level. Every tick the
rate is scattered onto the winner's particles: `tectonic_m` and
`thickness_m` both grow by `u · room · dt` (`room` from
`max_crust_thickness_m`, as `crust.rs:21`), and delamination and
lower-crustal flow act on the particles (`crust.rs:15–43`). Elevation
follows through isostasy (§3.2), so a rising range rises a little every
tick.

### 4.6 Insertion at ridges, removal at trenches

**Insertion.** A gap node (no covering plate) gets a new particle at its
sample:
- plate: the plate of the nearest surface particle among the node's
  neighbours within two hops (ties: lower plate id, then lower particle
  id), so both flanks of a ridge accrete to their own plate;
- `area` = the node's area × (1 − total cover weight / full weight), so a
  half-filled gap gets half a patch, and the planet's particle area stays
  near 4π;
- crust: as today's gap rule (`motion.rs:212–243`): if the node's last
  crust was continental and `tectonic_m × rift_thinning ≥
  min_continental_thickness_m`, stretched continent (a rift); otherwise
  new ocean floor at `oceanic_thickness_m`, age 0;
- `spread_area_sr += area` (feeds outgassing and the water cycle);
- the event carries its tick (an eased change for the viewer).

**Removal.** Where a node has a winner and a covering loser, the loser's
particles inside the node are at a trench:
- **oceanic loser:** each particle switches to `subducting` (it leaves the
  surface weights, so the winner alone shows) and keeps riding its plate
  beneath. It is removed when it has travelled `interior.slab_reach_km`
  (default 150 km; Earth's arcs stand ~100–200 km behind the trench, so
  this puts the arc where it belongs) or after `interior.slab_time_myr`
  (default 10 Myr), whichever comes first. At removal, **arc magmatism**:
  the node above the removed particle (the winner's crust) gains uplift
  `interior.arc_magma_fraction` (default 0.1, TUNE) × the particle's
  `tectonic_m × area` spread over the node, as tectonic thickening; and
  `subducted_area_sr += area` (regassing, carbon). Today the arc uplift
  sits on the trench cell and is smeared by the filter; here it lands
  inboard, at the arc's real distance.
- **continental loser (collision):** removed at once, and its
  `collision_thickening × tectonic_m × area` is added to the winner's
  particles in the node (continental volume conserved, as
  `motion.rs:262–268`).
- **subduction erosion** scrapes the winner's margin particles
  (`subduction_erosion × conv × dt` off `tectonic_m` and `thickness_m`),
  and a margin particle thinned below `min_continental_thickness_m` turns
  oceanic with the slab's age, as `motion.rs:276–285`.

**Why old ocean survives today, and the fix.** The baseline's oldest
ocean floor is 624 Myr on every seed: starting crust (124 Myr) that no
trench reached in 500 Myr, against Earth's ~180–280 Myr. Two causes, of
which the first is a resampling artifact:
1. **Cloning.** Nearest-cell resampling is not one-to-one, and the hole
   fill (`motion.rs:116–129`) copies a neighbour's crust into holes. An old
   cell can be copied into gaps beside it, step after step, so old crust
   propagates instead of moving. A particle can't be copied: it is one
   entity, inserted only at gaps with age 0. This removes the artifact by
   construction.
2. **No sink for passive old ocean.** Ocean floor bounded only by passive
   margins and ridges never meets a trench in a rigid-plate model. On
   Earth, old dense lithosphere founders: subduction starts at old
   passive margins and transform faults. Proposed rule, a **plate
   decision on tectonic state only**: at each dynamics pass, a plate
   whose ocean floor older than `interior.subduction_start_age_myr`
   (default 180 Myr, the age of Earth's oldest ocean floor in place)
   touches its own continental margin may **split along that margin**
   with chance `interior.subduction_start_rate_per_myr` (default 0.02,
   TUNE) × the margin's share of the plate edge × dt; the oceanic part
   becomes a new plate whose motion converges on the continent at
   `rift_speed_cm_yr` (reusing `rift`, with the split line given by the
   margin nodes instead of a great circle), so it subducts there. Keyed
   draw purpose `SUBDUCTION_START`. This is today's `rift` with another
   geometry; it reads only plate, crust type and age.

Default: build 1 first and measure the oldest ocean floor over 1 Gyr on
three seeds; turn on 2 (knob `interior.subduction_start`, default on) if
the p99 ocean age stays above 300 Myr. The fixture's
`end.ocean.age_max_myr` (624 ± 156) is then expected to fail low; that
failure is the improvement, and the entry's kind changes to `max` with
Earth's ~280 Myr as the bound (decision 9).

**Area bookkeeping.** The sum of surface particle areas drifts as gaps
and overlaps are filled and removed. A diagnostic records it per tick, and
a test bounds it (within 2 % of 4π over 1 Gyr). If it drifts, the fix is
to renormalise insertion areas against the gap measure, not to add ghost
particles.

### 4.7 Crust thickness, age and type into leaves

| Leaf field | From the winner's particles | Used by |
|---|---|---|
| `core:plate` | winner | life barriers, landforms, render |
| `core:continental` | area-weighted share of continental particles | isostasy (per particle), render, baseline crust share |
| `core:crust_age` | area-weighted mean age; also `core:crust_age_min` (youngest) | subsidence (per particle), vents, render, baseline ages |
| `core:crust_thickness` | weighted mean `thickness_m` | isostatic target |
| `core:boundary`, `core:convergence` | from the pick | vents, uplift, landforms, ground, life |
| `core:uplift` | node rate (m/yr) | fertility (ash), render glow |

Isostasy uses a leaf's **mixture**: the target elevation is the
area-weighted mean of each contributing particle's own isostatic height
(continental and oceanic densities apart), so a coast that cuts a leaf
gives an intermediate height rather than a binary flip.

### 4.8 `tests/predictable_plates.rs`

Kept, with the same two hidden-seed branches and 300 Myr. The assertions
move from per-cell arrays to particles and the crust grid:
- `rifts`, `crust_gained_arc` equal (as today);
- surface particles equal: ids, plate, crust type and the bits of `rest`
  and `tectonic_m`;
- the crust grid's plate and continental share equal;
- `assert_ne!` on leaf elevation (the branches must differ above the
  plates).

`PLATE_FILES` gains `src/tectonics/particles.rs`, `src/fields.rs` and
`../sim-space/src`. What makes it hold: dynamics and the boundary solve
read only particles and plates; erosion, ice and isostasy write only
`thickness_m` and `surface_load_m`; the crust grid never refines.

### 4.9 Performance

At the crust grid's level 7 there are ~98k particles. Per tick: one
mat-vec per particle, one `locate` per particle (integer after the
`(u, v)` step), a counting sort, and the gather over ~5 nodes' particles
per node. That is a few ms per tick on today's 16 threads, against
today's 37.5 − 23.5 = 14 ms plate-step spike every 10th step, now spread.
If it is too dear, bin every other tick (motion stays every tick) or drop
`crust_level` to 6 (24.6k particles).

## 5. Order of work and checkpoints

Before the branch (on `0.2`, small, each its own task). **Done
2026-12-12 on branch `port-pre`** (worklog
`worklogs/2026-12-12-port-pre.md`); the baseline fixture still passes and
the knob and coast changes are bit for bit:
- **P1.** `sim-space` merged with the gaps of §8 marked "before 0c".
- **P2.** The data loader (`sim_core::data`) and the knob `default`
  column with its equality test (data-schemas finding 3), so 0c's new
  knobs are born in data.
- **P3.** `coasts.toml` with the bit-for-bit factor test (data-schemas
  §7 step 5), since it doesn't need the mesh.

**Status on `port-0c`** (worklog `worklogs/2026-12-12-port-0c.md`,
2026-12-13): steps 1–10 done. Step 2 kept the old plate algorithm on
`locate` instead of the `plate_count = 0` stub, so C1 ran with plates on
and off; where the build differs from this plan is in the worklog's
decisions (1–64).

**Order actually used:** 1–4 (C1), 8 early (sim-lore and companion with
the sim), 5a, 5b (C2 partly), a speed pass on the particle tectonics, 9
(app readers, moved ahead of 6 and 7 so the owner could play the port),
6 (stage 2), 7 (new fields), the owner's play fixes (plate soup guard,
subduction erosion at Earth's rate, black holes), then 10 (cleanup and the
owner's look fixes: relief curve, steep faces, overhead light, coasts).

**Steps still to come** (after the table's ten):
- **5c plate lifecycle.** Complete subduction (a plate consumed to the
  end, its slab and arc); fusing of welded continental collisions and of
  plates moving with near-equal motion; the plate count emerges from
  rifting against these rules (no target count; the soup guard of
  decision 58 goes). Physical plate poles from forces replace
  `interior.pole_alignment` (which compounds toward the spin axis today).
  North–south ranges from subduction orogeny follow from the poles.
- **Optimisation.** Plates (21–26 ms a tick at level 7), cryosphere and
  seasons (~34 ms), and the forecast (~55 s per level-7 forecast, decision
  44): a coarser forecast clone, a larger forecast step or cheaper plates.
- **Tuning** for physical, Earth-feeling results (cold climate at 500 Myr,
  land fraction, plate speeds, ocean age, clouds, ice lag), with the
  baseline check.

**Owner's rules for these steps (2026-12-12/13):**
- **Publish first.** When a step's build, `ftest-all` and a short
  `PLANETSIM_DEMO=1` run pass, publish the play build
  (`scripts/published.ps1 -Publish`) and report its id before the docs, so
  the owner can play while the rest is written.
- **The baseline check only in tuning steps.** Port and feature steps run
  a short land and plate check (`cargo ex plate_soup`) instead of the
  full `cargo ex baseline -- check`.
- **Physical feel over an exact baseline match.** The fixture's bands are
  hints; tuning aims at physical, Earth-feeling results.

On branch `port-0c` from `0.2` (one long branch; `cargo fast -p sim`
compiles from step 3 on, the app from step 8):

| Step | What | Compiles | Checkpoint |
|---|---|---|---|
| 1 | `sim-core`: delete `Mesh`, rename `mesh` → `geom`; `sim` depends on `sim-space` | nothing yet | |
| 2 | `World` on a uniform `Space` with leaf arrays (§2.1 stage 1); `gen.rs`, `raster.rs`, `scenario.rs`, `snapshot.rs` (`FORMAT` 24, provisional); `view.rs`, `tools.rs`. Tectonics behind `plate_count = 0` (static crust: the starting particles binned once) | sim lib, with stubs | |
| 3 | Erosion, routing, isostasy, impacts, geochem, ground, fertility | `cargo fast -p sim` | |
| 4 | Coarse views (G5): climate, gyres, life regions; coasts; landforms; render fields; `baseline/world.rs` re-pointed | `ftest -p sim` (non-plate tests) | **C1:** `cargo ex baseline -- stats` with plates off: the `start.*` statistics within tolerance (land fraction, hypsometry, climate means, rivers at t = 0), and 50 Myr without plates for climate and life sanity |
| 5 | Tectonics on particles (§4), `predictable_plates` | `ftest -p sim` | **C2:** `world_matches_baseline` (the full 500 Myr fixture, three seeds), `predictable_plates`, the 1 Gyr ocean-age run (§4.6) |
| 6 | Stage 2 (§2.1): `FieldSet` declarations per module, `fields.rs` registry, `schedule.toml` wired, tendencies, staggered and iterative solves | `ftest -p sim` | **C3:** baseline again (tendencies shift results), determinism (two runs, same hashes), snapshot round trip, conservation tests; `baseline perf` for step time and the pulse series (recorded; the pulse *test* is 0d) |
| 7 | New 0c fields: cryosphere, regolith stock, fire per leaf, the derived band 0 fields (§3) | `ftest -p sim` | **C4:** baseline with the new ice field (old ice definition still checked) |
| 8 | `sim-lore`, `companion`, sim tests and examples | `ftest-all` | |
| 9 | App readers (§3.18), shader lookup | `cargo fast` | **C5:** the app runs through cargo with `PLANETSIM_DEMO=1`, `PLANETSIM_RUN=port-0c`; `bench-frame.ps1` against `baseline-0.1-perf.toml` |
| 10 | Delete and clean: `refine.rs`, leftover shims, `climate_level_offset`, `tectonics.step_yr`, `climate_every_steps` knobs; docs (module rustdoc, this page's status, the roadmap row) | `cargo lint`, `cargo docs` | merge request to the coordinator |

Why this order: the surface modules (step 3) need only geometry
replacements and are the bulk of the mechanical work, so the branch
compiles soon; tectonics is the riskiest piece and gets a clean
checkpoint before it and after it; tendencies (step 6) change results on
their own, so they come after the port is checked against the fixture
with today's beats, and the two kinds of drift aren't mixed.

The baseline harness: `crates/sim/src/baseline/world.rs` is the only
adapter. Its `world_stats` maps leaf fields onto the same `Surface`,
`Drainage`, `Air` and `Life` definitions (`baseline/mod.rs`), with
`region_area` from the region view. `plate_speeds` uses leaf samples. The
`frame` for the pulse reads fields by name. Run with `-- stats` at
C1–C4
and `-- perf` (release, under the queue hold) at C3 and C5.

## 6. Migration of tables and saved state

| Item (data-schemas) | When | Why |
|---|---|---|
| Snapshot `FORMAT` 24, old saves refused | 0c | the owner dropped old saves; one break for everything below |
| Milestones saved by id (finding 2, `milestones.rs:115` `Reached::milestone: u16`) | **0c** | free during the format break; otherwise a second break later |
| Traits saved by id, not a `u128` mask (finding 2) | **0c** | same reason |
| `traits::Mask` u128 → growable bitset (finding 1, `traits/mod.rs:42`, ~40 sites) | can wait | core has ~90 rows; only mods adding traits overflow it, and mod traits come with the Luau environments (data-schemas §7 step 6). Saves by id make the later change save-compatible |
| Knob defaults in data (finding 3) | **before 0c** (P2) | new particle, cryosphere and level knobs should be born in TOML |
| `credits.luau` bonuses → `milestones.toml` (finding 4) | can wait | layer 3 reshapes credits; no sim-space link |
| `bodies.luau` `body_tables` → `bodies.toml` (finding 5) | can wait | layer 4 |
| Palette `[[coast]]` keyed by id (finding 6) | **0c** (or P3) | `coast.rs` is rewritten in 0c anyway |
| `rocks.toml` → `materials.toml`, handles | **0c, minimal** | `RockLayer::material` needs handles for the basement and sediment layers; `Rock` becomes a struct of handles looked up once. Full columns are 0e |
| `karst.toml` | with landforms in 0c if cheap, else layer 2 | |
| Namespaced field ids (`core:`) | **0c** | fields are declared in 0c |
| `schedule.toml` | **0c** (step 6) | drop the draft's `marks` row (a layer 1 process; a row for an unregistered process fails), add `cryosphere`, decide `forecast` (decision 13) |
| `refinement.toml` | 0d | 0c's tree is uniform; signals are registered in 0c (relief, coast distance, discharge, boundary distance) so 0d only wires criteria |
| `fields.toml` data fields | 0c registers the loader path; `soil_organic` and `salinity` need the Luau gate, which is its own step | |
| Scenario folders | unchanged | rasters resample onto leaves at load |
| Knob renames | 0c | removed: `numerics.climate_level_offset`, `numerics.climate_every_steps`, `numerics.tectonics.step_yr` (as a step clock); added: `numerics.climate_level`, `numerics.leaf_level`, `interior.crust_level`, `interior.bin_radius`, `interior.cover_min`, `interior.orogen_width_km`, `interior.slab_reach_km`, `interior.slab_time_myr`, `interior.arc_magma_fraction`, `interior.subduction_start*`, `ice.*`, `surface.regolith_*`. `interior.orogen_width_passes` goes |

## 7. Rust, data and Luau; crates

### 7.1 Per module

| Module | Rust | Data (TOML) | Luau |
|---|---|---|---|
| Tectonics | particles, binning, boundary solve, dynamics | all coefficients (knobs), crust grid level | none (plate decisions must be deterministic and predictable; a mod may later wrap plume or rift *chances* as providers, layer 3) |
| Isostasy, erosion, routing | everything per leaf | knobs | none |
| Cryosphere | mass balance, flow | knobs | none |
| Climate, gyres | solvers | knobs, cadences | none |
| Coasts | factors, classification | `coasts.toml` (types as products of factors) | none |
| Landforms, karst | deformation, karst depth | `karst.toml` styles | none |
| Ground, regolith | per leaf | `materials.toml`, knobs | none |
| Life regions | ecology per region, competition | traits, capabilities, biospheres, realms later | world traits and bodies (today); orders and roles in layer 4 |
| Geochem | boxes | knobs | none in 0c; events (`core:eruption`) are layer 3 |
| Render fields | packers | palette, looks later | none |
| Schedule | scheduler mechanics | `schedule.toml` | `runs = "luau"` rows (`core:rules_era`) |
| Fields | `FieldDecl`s beside modules | `fields.toml` data fields and `[[rust_field]]` flags | reads public fields, writes through the gate (later step) |

The test of the replan's split holds module by module: everything above
runs per leaf per tick, so it is Rust; the tables are data; nothing in 0c
decides per event in a way Luau should own, except what already does.

### 7.2 Code organization and crate splits

Judged by how stable each interface is once on `sim-space`:

- **`sim-life`** (evolution, traits, bodies, names, milestones,
  biospheres; ~6k lines): its input from physics is `Environment`
  (`evolution/types.rs:641`), region aggregates on the region view, and
  its outputs are region cover, albedo, gases and a few totals. That is
  already narrow and does not change in 0d (regions are a coarse view of
  any tree). **Split right after 0c merges.** It is also the biggest build
  time win, since physics edits stop recompiling life. `sim-lore` then
  depends on `sim-life` and not on all of `sim`.
- **`sim-physics`** (tectonics, isostasy, erosion, routing, climate,
  gyres, cryosphere, geochem): its interface is `Space` + `FieldSet` +
  particles. 0d adds remap and refinement hooks to every module, so the
  interface still moves. **Split after 0d.**
- **`sim-surface`** (coasts, ground, landforms, karst, detail): band0
  decision 6 already plans a `sim-detail` crate for the stateless detail
  functions. The derived per-leaf classifiers (coast, ground, karst) are
  thin over physics fields. **Don't make a `sim-surface`;** move `detail.rs`
  and the stateless parts into `sim-detail` in layer 1, keep the
  classifiers in `sim` (later `sim-physics`).
- **`sim`** stays the composition: `World`, the schedule, snapshots,
  scenarios, render packers.

Within `sim`, one module per process (replan, "Code organization"):
`erosion.rs` splits into `routing.rs` and `erosion.rs` in step 3 (routing
is its own process in the schedule), `world/isostasy.rs` becomes
`isostasy.rs`, and `climate_grid.rs` goes (the coarse view is
`sim-space`'s).

## 8. Gaps in sim-space for 0c

Against sim-space's own "gaps for 0c" (§14). "Before 0c" means the branch
can't start well without it; the rest can be added by the 0c branch
inside `sim-space`.

**Status (2026-12-12, `port-pre`):** G1–G5, G7, G8, G9 and G10 are built
and tested (G7 and G9 early, since they were small): `Neighbour::dist`
(G2), `stencil` (`gradient`, `gradient_weights`, `smooth`, `disc`,
`rings`, `for_each_face`), `sample_weights` and `sample_many`,
`Space::level_view` → `CoarseView` (restrict sum/mean/max, prolong
inject/split/sample, uniform and adaptive trees), particles in plate frames
(`rest`, `area`, `State`, typed attribute columns, `orthonormalise`,
`to_rest`, filtered `bin`, `Bins::near`, `Particles::hash`). Open for the
0c branch: G6 (vector helper), G11 (sort helper, 0d), G12 (serde with the
`FORMAT` bump).

| # | Gap | Needed by | When | In sim-space §14? |
|---|---|---|---|---|
| G1 | `gradient(i, values)` per-leaf least-squares stencil, and its weights form (for solvers that reuse it) | climate terrain, gyres, ground slope, app `land_gradient` | before 0c | yes (sketched) |
| G2 | cached chord distance (angle) per neighbour entry, parallel to `neighbours` | routing receivers, threshold slopes, diffusion | before 0c | no (§2 says "the sim computes them per process") |
| G3 | `sample_weights(p) -> [(leaf, w)]` (the kernel weights `sample` uses), and `sample_many` | climate upstream stencils, prolongation, app lookup bake | before 0c | `sample_many` yes; weights no |
| G4 | `smooth(field, passes)`, `disc(p, r)`, `rings(i, k)` | wind, orography, maritime spread, impacts, coast fetch, landforms, patch, tools | before 0c | yes (sketched) |
| G5 | coarse views: `CoarseView { space, runs }`, owner by ancestor key, restriction (sum, mean, max) and prolongation, and neighbours on the view | climate, gyres, life regions, crust grid | before 0c (uniform-only is enough) | yes, "not designed in detail" |
| G6 | vector fields as three intensive components (a helper to declare them and to read east/north) | wind, currents, ice velocity | 0c | no |
| G7 | `for_each_face(|i, j, length, dist|)`, each face once, in order | diffusion, gyre Laplacian, ice flow, lower-crustal flow on leaves | 0c | yes |
| G8 | particles stored in plate frame (`rest`), plate rotations held by the store's user; `area` and free per-particle attribute columns; a `state` (surface, subducting, dead) | tectonics | before 0c | §6 names the alternative; attributes and area no |
| G9 | particle neighbourhood query from bins (particles of a node and its edge neighbours) | binning, lower-crustal flow, insertion's nearest plate | 0c | no (`bin` only) |
| G10 | `Space::hash()` / `FieldSet::hash()` | determinism, checker | before 0c | yes (§12) |
| G11 | a deterministic `(height bits, index)` sort helper | routing (MFD in 0d) | 0d | yes |
| G12 | serde on `Space` (keys + config + seed), `FieldSet`, `Particles`, `Scheduler` bounds | snapshot | 0c | yes ("serde-ready") |

## 9. Risks, estimates, decisions and open questions

### 9.1 Risks

1. **Plate decisions leaking through the tree in 0d.** Covered by the
   fixed crust grid (§4.3); the risk is someone later "optimising" binning
   onto leaves. The predictable-plates test with refinement on (0d) is
   the guard.
2. **Particle bookkeeping:** gaps and overlaps at boundaries, area drift,
   slivers where cover sits just under `cover_min`. Mitigation: area
   diagnostic and test (§4.6), the 1 Gyr three-seed run at C2, and
   `cover_min` as a knob.
3. **The baseline at a different spacing.** Icosphere level 6 (40,962
   cells, ~112 km) sits between cube levels 6 (24,576, ~144 km) and 7
   (98,304, ~72 km). Spacing-scaled knobs (`reference_spacing_km` 60 km)
   absorb most of it, but river lengths and basin counts are
   resolution-dependent. The fixture's floors are wide; expect to argue
   some failures as resolution, with numbers at both levels.
4. **Cost.** Level 7 is 2.4× the cells. Climate at an absolute level 5
   (6,144 nodes, 0.6× today's 10,242) and life at level 4 (1,536, 0.6×
   today's 2,562) keep the two dearest phases cheaper than today; erosion,
   routing and particles grow ~2.4×. Expected step time at C3 ~30–40 ms
   against 24 ms today, before 0d's adaptivity. If that blocks play,
   run 0c's default world at level 6.
5. **Coarser climate and life regions** (decisions 2, 3) show as larger
   blobs. Prolongation by `sample` blurs edges, which helps; 0d revisits.
6. **Cube-face artefacts** in climate and gyres on coarse views (the
   1.4× area variation, seams). Tests: zonal means must not show the face
   pattern (a band at ±35° latitude compared across faces).
7. **Tendencies and implicit schemes.** Stream power is implicit and
   every tick, so it doesn't interact; climate tendencies feeding erosion
   (runoff) lag by up to a cadence, which is physical at 0.1 Myr.
8. **sim-space API churn.** It is being built now; this plan names its
   design's API. The gap list is the contract; if names change, §2.2 and
   §8 are the places to update.
9. **App lookup texture.** Four leaves per texel doubles its size, and the
   kernel can need more than four for smoothness at level changes (0d).
   Mitigation: decision 14, and layer 1 replaces the lookup with tile
   addressing.
10. **Branch length.** ~5,500 changed and ~1,900 new lines on one branch
    while `0.2` moves. Mitigation: P1–P3 first; keep the branch's commits
    module-sized; merge `0.2` into it at each checkpoint, not at the end.

### 9.2 Estimates

In build sessions (one session ≈ one usage window with the build slot):

| Steps | Sessions |
|---|---|
| P1–P3 (before the branch) | 1–2 (P1 is the 0b session's remaining gap work) |
| 1–4 (geometry port to C1) | 2–3 |
| 5 (tectonics to C2) | 2 |
| 6–7 (fields, tendencies, new fields to C4) | 2 |
| 8–10 (lore, tests, app, cleanup to C5) | 2 |
| **Total** | **9–11** |

### 9.3 Decisions for review

Taken unattended from Earth, DESIGN.md and the replan. *Reverse* says how
to undo each.

1. **0c's default leaf level is cube level 7** (~72 km, nearest the 60 km
   reference spacing) for the baseline and the app; fast tests use levels
   5–6. *Reverse:* `numerics.leaf_level` = 6 (cheaper, ~144 km).
2. **Life regions at cube level 4** (1,536, ~580 km), cheaper than today
   but coarser; lineage ranges are recorded, not checked, in the fixture.
   *Reverse:* `life.regions_level` = 5 (6,144; life cost ~2.4× today).
3. **Climate at absolute cube level 5** (6,144 nodes, ~290 km), not
   "leaf level − 1", so the leaf level doesn't drive the dearest phase.
   *Reverse:* `numerics.climate_level` = 6.
4. **Two stages on the branch** (leaf arrays, then fields and
   tendencies), so the port is checked against the fixture before
   tendencies change results. *Reverse:* go straight to fields (fewer
   commits, mixed drift).
5. **Plate decisions on a fixed crust grid** (`interior.crust_level` = 7),
   never on the adaptive tree. *Reverse:* none safe; dropping it breaks
   the predictable-continents rule once 0d refines by relief.
6. **Global iterative solves (climate, gyres) spread their iterations
   over ticks** instead of staggering by Morton chunk, and publish as
   tendencies. *Reverse:* `stagger = true` chunks (needs halo handling
   for the coupled solve).
7. **Uplift belts by a physical width** (`orogen_width_km` 300) replacing
   `orogen_width_passes`. *Reverse:* passes on the crust grid.
8. **The focus patch is kept working** (minimal port of its world reads,
   rest-frame anchors to plate-frame keys) until layer 1 retires it.
   *Reverse:* disable the patch in 0c (saves ~210 lines; close-ups lose
   detail until layer 1).
9. **Old ocean floor:** particles first (no cloning), then subduction
   start at old passive margins as a plate split
   (`subduction_start_age_myr` 180, rate 0.02/Myr) if p99 age stays above
   300 Myr; the fixture's max-age entry becomes a `max` bound at Earth's
   ~280 Myr. *Reverse:* keep the fixture band and leave the sink off.
10. **Ice fraction:** the fixture keeps checking the temperature-threshold
    definition; the new `ice > 1 m` fraction is recorded beside it until
    0d re-baselines. *Reverse:* switch the fixture to the ice field now.
11. **Particles store plate-frame positions**, world positions derived
    per tick from exact plate rotations. *Reverse:* world positions with
    renormalisation (sim-space §6 as written; watch 1 Gyr creep).
12. **Vector fields as three sim-axis components;** multi-part fields as
    named scalars from one Rust list. *Reverse:* a vector `Kind` in
    sim-space with tangent-frame remap.
13. **The `forecast` row** leaves `schedule.toml` (the ensemble cadence is
    an app setting, not a sim process). *Reverse:* add `runs = "app"` to
    the schedule format.
14. **Globe lookup texel: four leaves with weights** from the sampling
    kernel. *Reverse:* three leaves and two weights in today's format
    (no shader change, slightly less smooth).
15. **Arc magmatism at removal**, `slab_reach_km` 150 behind the trench,
    `arc_magma_fraction` 0.1 (TUNE). *Reverse:* uplift at the trench node
    as today.
16. **Regolith erodibility factor starts at 1.0** (regolith is tracked but
    doesn't change erosion until 0e tunes it), so C2's comparison isn't
    disturbed. *Reverse:* set `surface.regolith_erodibility` > 1.
17. **`sim-life` splits right after 0c; `sim-physics` after 0d; no
    `sim-surface`** (folded into band 0's `sim-detail`). *Reverse:* split
    all three after 0d.

### 9.4 Open questions for the owner

None blocks the port; each has a default above. The two worth a look:
- **Decision 9:** is a gigayear world with Earth-like ocean ages (the
  sink on) wanted, or is "plates as they are today" the goal for 0c?
- **Decisions 1–3:** level 7 leaves with coarser climate and life regions
  than today, or level 6 throughout (cheaper, coarser terrain)?
