# Review of the deprecated 0.1 docs: what is still worth pulling in

*Status: review, docs only (2026-12-18, branch `deprecated-review`).
Checked by search against the code of master `0d055be`; the roadmap's
"Next steps" are read from master `f9a2579`. No code was built or run.
A claim that something "exists" or "is missing" was checked with more than
one search term and carries a `file:line`. A claim that rests on inference
says so. Coverage of what was read is in [section 10](#10-what-was-read-and-what-was-not).*

The deprecated plans in `docs/deprecated/` were written against the 0.1 sim.
Two things changed in 0.2, and both are tested against every item below:

1. **A sampled grid, not a hex grid.** The leaves of the adaptive
   quadtree are only how the samples are organised. Each leaf has one
   jittered sample, values are read through a kernel
   ([sim-space §3](sim-space.md)), density is adaptive, and fields are
   remapped when leaves split or merge.
2. **One world, not a patch.** The focus patch is being replaced by one
   world that zooms from orbit to human scale. A close-up mesh, a close-up
   sim, a second texture set, a hand-over or a cross-fade is moot as a
   method. Where its goal still stands, the way to reach it is on the
   samples, the limit surface, context tiles or marks, fixed to the ground.

Classes: **Use now** (a named step), **Later** (a named step or layer),
**Needs rework** (the idea stands, the base changed), **Done** (with code
evidence), **Drop** (with the owner decision), **Owner decision**. Grid
verdicts: **(a)** unaffected, **(b)** valid but restated in km or through
sampling, **(c)** moot, it only worked around the hex grid. **[1w]** marks
an item that must be re-expressed as part of the one world.

Steps are named as in the roadmap's "Next steps": housekeeping;
`ground-clip-fix`; close-view shader cuts; aurora first version; tick
profile and savings; G2 then W; T then V; L1-3 then L1-4 with boulders and
erratics; retire the focus patch (L1-9); small first version of 3D
producers.

## 1. The ten most valuable items, in priority order

1. **Aurora first version** (step: aurora first version). Phase 1 of
   [aurora.md](deprecated/aurora.md) is the plan to follow, with changes
   found against the current sky shader (section 4.3): the shell's edge
   fade would erase the upper curtains, the heights must scale with the
   planet's radius, the knobs must live outside the sim, and the view from
   the ground needs no patch sky.
2. **Reapply `ui-rules`** (housekeeping). Seven commits not in master, and
   two real hand-synced copies it fixes (section 8).
3. **Early-earth phases 0–1 inside T**, before any knob is touched. CH4 as
   a stock is already built; planet age, the brightening Sun, radiogenic
   heat, the absolute carbon calibration, seafloor weathering, the outgoing
   radiation limit and haze are not (table in 3.2).
4. **Cadences** (tick profile and savings, and again in T). Life cadence
   1→2 is the one open saving from timescales. Cryosphere cadence 2 needs
   a fresh argument, because G1 replaced the flow it was written for (3.3).
5. **Bench method and look numbers** (close-view shader cuts). GPU
   timestamps, flat and no-bump ablations, interleaved repeats with a
   0.3 ms noise floor, and the contrast and detail numbers written into
   the bench so a cut cannot flatten the look.
6. **Till, outwash and peat vocabulary** (G2, W) from rock-to-ground and
   globe-surface-texture; peat at `ground.rs:206` is still a climate-only
   guess.
7. **Credits-bonus copy and field-guide article bug** (housekeeping).
8. **Impacts steps 2, 3, 4, 6 and light phases 1, 3, 4** (Later, layer 5
   and marks). No live spec owns them, and each must be re-expressed on
   samples and marks, not on the patch.
9. **Vegetation ideas that survive** (L1-4 stands, then the 3D producers):
   wetness from flow accumulation, riparian strips, tree line, a second
   canopy lineage, stands from the habitus table.
10. **3D organisms plan** (small first version of 3D producers): the
    blueprint, anchors, vertex attributes and turntable, based on
    `OrderLook`, with the prerequisites in 3.9.

## 2. Every deprecated file

| File | Verdict | What is still live |
|---|---|---|
| [roadmap-2026-12-06](deprecated/roadmap-2026-12-06.md) | History, with open items | Packages G3–G5, S2–S6, U1–U3, R1 and the open decisions: table in section 5. |
| [data-tables](deprecated/data-tables.md) | Done | A–I built. Hot reload rule (theme and palette only, dev feature) still holds. |
| [light-weather-water](deprecated/light-weather-water.md) | Phase 0 done | Phases 1–7: 3.5. |
| [close-up-look](deprecated/close-up-look.md) | Mostly done or moot | Step 5 (look numbers into the bench) is use-now; the 3× relief hold is the `ground-clip-fix` default; step 4 (patch seam) is moot. |
| [rock-to-ground](deprecated/rock-to-ground.md) | Done, with leftovers | Rock-dependent CO2 weathering (T); beach colour from drainage; wet darkening, varnish and surface optics (L1-4). |
| [globe-surface-texture](deprecated/globe-surface-texture.md) | Done (phases 1–4) | Phase 5 tuning; one-vocabulary rule; the cell-lookup warp is moot (4.1). |
| [patch-overlay](deprecated/patch-overlay.md) | Drop | Moot as a method (4.2). Its channel table (words A–D) survives as the band bake's vocabulary. |
| [fractal-lod-and-landforms](deprecated/fractal-lod-and-landforms.md) | Later, rework | Landform record and gates (layer 2); the rules it keeps (3.7). Patch hand-over (phase 6) is moot. |
| [lod-optimization](deprecated/lod-optimization.md) | Done, method live | Phases 0, 1, 2 built. The bench method is use-now. |
| [tectonic-landforms](deprecated/tectonic-landforms.md) | B and C built on the patch; A open | Part A, A4, D, strike-slip (3.7). B and C need rework: the patch is going. |
| [procedural-vegetation](deprecated/procedural-vegetation.md) | A built; B–E open | 3.8. |
| [procedural-3d-organisms](deprecated/procedural-3d-organisms.md) | Needs rework | 3.9. |
| [life-expansion](deprecated/life-expansion.md) | Done | `on_extinction`/`on_merge` hooks and "axes other than body size" are open (3.10). |
| [procedural-evolution](deprecated/procedural-evolution.md) | Phase 1 done | Phases 2–4 (3.10). |
| [early-earth](deprecated/early-earth.md) | Not built, except CH4 | 3.2. |
| [genesis](deprecated/genesis.md) | Not built | 3.2 and 3.10. |
| [aurora](deprecated/aurora.md) | Use now | 4.3 and 3.5. |
| [optimization-plan](deprecated/optimization-plan.md) | Done, rules live | Bit-identity and drift rules; forecast knobs. |
| [crate-split-plan](deprecated/crate-split-plan.md) | Partly done | `sim-core`, `sim-lore`, `sim-space`, `sim-detail` exist. Codegen units, remote builds and later splits are open (3.11). |
| [gpu-ports](deprecated/gpu-ports.md) | Mostly moot | Item 2 is frame-time item 5; the integer-exact rule and the "viewer-only GPU" rule stay. |
| [ui-review](deprecated/ui-review.md) | Done | Shell built; open items are `ui-rules`' (3.1). |
| [timescales](deprecated/timescales.md) | Mostly done | 3.3. |
| [impacts-plan](deprecated/impacts-plan.md) | Partly absorbed | Steps 1 and 5 went into [marks-spec](marks-spec.md); 2, 3, 4, 6 are unowned (3.6). |

## 3. Items by class and theme

### 3.1 Housekeeping and the UI

- **Reapply `ui-rules`.** Use now, housekeeping. Brass and mahogany theme
  roles (`plate_bg`, `screen_bg`, `brass`, `brass_dim`) with a palette
  test, `ui_scale` in `layout.toml` with Ctrl+-/=/0, status hints, price
  table with refusal reasons. Evidence: none of these exist in master
  (searched `ui_scale`, `screen_bg`, `brass`, `cost_kinds`,
  `every_milestone_is_in_credits_luau`). Master has `app/src/ui/…`, and
  `fieldguide.rs` is in `sim-lore`, so reapply by hand. (a)
- **Cull cost preview.** Use now, housekeeping.
  `app/src/input/interact.rs:122` previews `1 - exp(-CULL_PER_S)` while the
  charge at `:368` is per frame. Fixed on `ui-rules`. (a)
- **Field-guide article.** Use now, housekeeping.
  `crates/sim-lore/src/fieldguide.rs:172` gives "An of middle size spire"
  for `mediocris`. Fixed on `ui-rules`. (a)
- **UI review leftovers.** Done: resize grip and `win.resizable` exist
  (`app/src/ui/windows/chrome.rs`). Open: status line, Monaspace licence
  file, in-game rebinding, scenario thumbnails, per-scenario goals
  (DESIGN 39; no `[goal]` in `scenarios/` or `crates/`). Command palette:
  decided no (U2). Later, UI track. (a)

### 3.2 Early earth, genesis and the box models

Evidence for early-earth phases 0–1 and neighbours. Every "missing" was
searched with several terms (age, Gough, brighten, luminosity, faint;
radiogenic, isotope, heat flow; seafloor, basalt weathering; olr, runaway,
Simpson; haze; impact decay, Neukum).

| Piece | State | Evidence |
|---|---|---|
| Planet age as state | missing | `scenario.rs:51,402,430` has `epoch_ma` as a label; no `planet_age`, `age_start`, `sun_age` in `crates/sim/src` or `data/`. |
| Brightening Sun | missing | `climate/mod.rs:46,250` fixed `solar_constant: 1361.0`, read at `climate/radiation.rs:111`. |
| Radiogenic heat, mantle temperature | missing | Only `mantle_vigor` decaying from world creation: `tectonics/mod.rs:67-72,310-311` (`mantle_heat_decay_gyr: 3.0`), `data/knobs/interior.toml:165-172`. No `radiogenic.toml`. |
| Impact rate from age | missing | `impacts.rs:16,69` constant `rate_per_myr: 0.1`; knob `planet.impact_rate` (`knobs.rs:241`). |
| Absolute carbon calibration | missing | `geochem.rs:60,114` `calibration_plate_steps: 20`; `:145-147` `weathering_ref`, `co2_ref`; `:216` the calibrated flag. |
| Seafloor weathering | missing | No match for `seafloor_weath`, `basalt_weather`, `ocean_crust` in `crates/sim`. |
| Mantle and crust carbon stocks | missing | Same files; one surface CO2 stock only. |
| **CH4 as a stock** | **built** | `world/mod.rs:673-676` (source minus lifetime sink, implicit step), test `ch4_is_a_physical_stock` at `:1836`; `evolution/types.rs:139-147,310-313` (`ch4_flux_per_biomass`, `ch4_abiotic_flux`, `ch4_lifetime_anoxic_kyr: 10`, `ch4_o2_half_bar`). The old doc's "relaxes to a target" is out of date. |
| Outgoing-radiation limit | missing | `climate/mod.rs:79-80,266-267` linear `olr_a + olr_b·T`; `radiation.rs:112,131`. No `olr_limit`, `runaway`, `Simpson`. |
| CO2 log forcing at bars | unchecked | `climate/mod.rs:268` `co2_forcing_w_m2: 5.35` (log); not tested at bars. |
| Organic haze | missing | No `haze_ratio` or organic-haze term; only dust haze (`effects.rs`). |
| N2 stock | missing | `climate/mod.rs:57,254` `n2_bar: 0.78` fixed. |
| Boiling point from pressure | built | `evolution/types.rs:390`, test `boiling_point_and_pressure_cap` (`evolution/tests.rs:337-340`). Phase 5's prerequisite is met. |
| Origin of life, `origins.toml` | missing | `evolution/mod.rs:251` marks `first_life` at seeding; no `origins.toml`, `originate`, `origin_rate`, `prebiotic`, `origin_deck`, `biochem`. |
| `generated-hadean` scenario | missing | `scenarios/` has six scenarios, no hadean. |

- **Phases 0–1** (planet age, Sun, radiogenic heat, impact decay, absolute
  calibration, seafloor weathering, carbon stocks, OLR limit, haze, N2).
  Use now, in T, before knobs. Box models and global stocks: (a). The
  inference that the fixed Sun and the decaying vigor explain the freeze-out
  found in [timescales](deprecated/timescales.md) §3 is not measured.
- **Phase 2** (magma ocean box model, steam sky, `generated-hadean`).
  Later (layer 4, box model). (a). Its glow and steam are drawn from the
  global state, so nothing needs a patch.
- **Phase 3** (lid regimes, felsic fraction, heat-flow layer). Needs rework
  (b). "Voronoi plate pieces" and "a cell turns continental" are now crust
  particles and columns; the felsic fraction is a column property on
  samples, the heat flow per sample from crust age. The regime stays a
  global function of the mantle temperature. Later, layer 2/4.
- **Phases 4–7** (volatile stocks, origin, oxygenation, the opening as
  play, planet milestones). Later, layer 4. (a).
- **Genesis phases 1–7** and questions G1–G4. Later, layer 4. The default
  weights in genesis.md still stand. (a), except "tidal cycling from shelf
  fraction" (b): use `coast`'s km-based shelf width, not hops.

### 3.3 Cadence, pace and timescales

- **Climate every 2 ticks.** Done: `schedule.toml` `[process.climate]
  cadence = 2`. Pace per era, the mode switch and the display delay cap:
  Done (`app/assets/pace.toml`: `default_mode`, `mode_ease_s = 5.0`,
  `max_delay_s = 3.0`). The Backslash binding was not found in
  `app/assets/*.toml`; unverified.
- **Life cadence 1→2.** Use now, tick profile and savings. `[process.life]
  cadence = 1`. The old figures (1.7–6 ms at level 6) are for the old mesh.
  Life now runs on the fixed region level (`evolution/types.rs:16-17`,
  `region_level: 4`, 1536 regions), so its cost no longer scales with
  adaptive leaves. Re-measure with `profile`. State drift on three seeds
  (the old rule) against the noise floor the old doc found: a 10 % change
  to an unrelated knob moves temperature 1–2 °C.
- **Cryosphere cadence 1→2.** Use now, tick profile and savings, with a
  changed argument. `schedule.toml`'s comment still describes the old
  explicit flow ("a diffusion over the whole ice that must see the balance's
  current thickness"). G1 replaced it with a steady-state balance-flux
  solve eased by `1 - exp(-dt/τ)`, τ = `ice.response_yr` = 30 kyr
  ([G1 worklog](../worklogs/2026-12-14-g1-ice-fine.md)). Consequences: the
  old reason for cadence 1 is gone; at cadence 2 the easing uses
  `dt = 2 × step_yr`, so the result should move little; warm starts and 8
  iterations keep it stable. Cost, from the worklog: `cryosphere` 12.37 ms
  of a 141.9 ms median tick at 105k leaves, so cadence 2 saves about 6 ms
  per tick (about 4 %). **G2 solves the ice twice per tick** (present
  climate and a cold phase, [port-plan §4.4](port-plan-0d0e.md)), about 25
  ms, over the 20 ms limit for ice, so the cold-phase solve is the better
  candidate for a slower cadence. Measure both before G2 and again after.
  The G1 3-seed drift table (−1.1, −2.1, −0.3 °C at 50 Myr) shows the
  noise a cadence change is judged against.
- **Carbon thermostat cadence at most τ/5.** Use now, in T. τ is about
  1.1 Myr in the sim, 0.2–0.5 on Earth. Climate cadence 2 at `step_yr`
  0.1 Myr is 0.2 Myr. If T retunes τ toward Earth, the cadence follows.
- **Wall time per era from decision density** (timescales T1, with
  logging to `out/viewer.jsonl`). Later, L1-3. Whether the playtest logging
  exists was not checked.
- **Fan visible only at pace under horizon/(3 × ensemble)**. Later,
  forecast. Not checked in code.
- **Drop:** T11 cadence tightening after shocks (moot with tendencies and
  the scheduler), T10 stall speed-up; forecast branch cadence is an app
  setting (`FORECAST_EVERY`, `protocol.rs:231`);
  `ForecastParams.min_branches = 4` (`sim-lore/src/forecast.rs:76`) is
  built (F1).
- **Grid:** timescales §5's "a fast plate crosses one L6 cell per plate
  step" is (b): restate per leaf size in km. The old ms per step at "level
  5/6/7" are (c): re-measure on adaptive leaves; the G1 worklog's 141.9 ms
  median at 105k leaves is the current figure.

### 3.4 Ground, rock and regolith

- **Rock albedo into the climate.** Done: `climate/grid.rs:408-412`, knob
  `atmosphere.rock_albedo_weight`. **Rock-dependent erodibility.** Done:
  `world/mod.rs:915-917` (`k^rock_erodibility_weight`, 0e E2). **Fertility
  from parent rock, leaching, laterite, podzol, gley, ground naming.**
  Done: `ground.rs`.
- **Rock-dependent CO2 weathering** (basalt about 5× granite). Use now, in
  T. Missing: [port-plan-0d0e](port-plan-0d0e.md) decision 14 and §4.1
  ("Weathering rate by rock is not in 0e"); `geochem.rs` has one
  temperature-and-runoff rule. Owner decision 2026-12-02: on by default,
  with the climate re-tuned. (a)
- **Till and outwash grain, colour and nutrient words.** Use now, G2. The
  rock-to-ground vocabulary (grain classes, products table) fits the
  glacial record. (a)
- **Peat and wetland soil.** Use now, W. `ground.rs:206` still guesses peat
  from climate. (a)
- **Beach colour from the upstream drainage's material** (§5). Later,
  L1-4 bake. (b) via the drainage the limit surface provides.
- **Wet darkening, desert varnish streaks, fresh colour on scars, surface
  optics (roughness, F0, mica glints, normal detail).** Later, L1-4 band
  bake. [1w], (b): derived from sample values and marks at draw time, never
  stored in a close-up texture. Keep the owner rule: roughness never below
  about 0.5 except water, glints rare and faint.
- **Wind and salt** (patch phase 7: sand hops, playa from closed lakes).
  Needs rework [1w]. A playa is a closed basin on the limit surface with its
  salt in the column; dunes need finer than 100 m, so they are band detail
  from the wind field, or marks. Later, layer 2.
- **Regolith stock, scree armour, alluvium bars and fans, plants and roots
  feedback, plants shock probe** (patch phases 2, 4, 5). Needs rework
  [1w]. The stock is the column's regolith on samples (E2: columns move and
  matter); local shapes (scree cones, fans, bars) are stateless detail on
  the limit surface from the column and the channel function; local plant
  cover is L1-6 placeholder life. The tests (mass budget, determinism)
  carry over as column tests.
- **Phase 8 (real columns), data table H (strata).** Done: E1,
  `strata.toml`, `columns.rs`.
- **Salvage before deleting the patch:** `patch/landscape/regolith.rs`
  production functions into `ground.rs`; keep the canyon test as a column
  test. Step: retire the focus patch.

### 3.5 Light, water, sky, aurora

- **Aurora first version.** Use now, aurora first version. Details and
  required changes: 4.3.
- **Light phase 1 (terrain shadows, alpenglow).** Later, layer 5. Needs
  rework [1w], (b): the patch bake (8 azimuths, 512²) and the per-vertex
  packed word are gone. Use the microclimate spec's `horizon_grid`
  ([microclimate-spec](microclimate-spec.md), near line 154) per leaf and
  the limit surface for fine horizons. Sun transmittance is already in
  (`sun_light` in `globe.wgsl`, light phase 0).
- **Phase 2 (water light: sky reflection, absorption, crest scattering,
  baked foam tile, caustics) and moonlight, lunar phases, tides (DESIGN 23,
  28).** Later, layer 5. (a). No `lunar_phase`, `moon_phase` or `moonlight`
  match in `crates/` or `app/`; `moon.wgsl` and the moon textures exist.
- **Phase 3 (river ribbons).** Needs rework [1w]. `rivers.rs` still draws
  gizmo lines. Ribbons come from the L1-4 channel function on the limit
  surface (width from discharge, meanders seeded per reach), not from
  "reaches joining cell centres" (hex assumption, (b)). "Hand off to the
  patch" is moot (c). Later, with L1-4.
- **Phase 4 (blackbody table, day glow under a 0.1 ms cap, smoke and lava
  glow).** Later, layer 5. (a).
- **Phases 5–7 (clouds, lightning, rainbows and halos).** Later, layer 5,
  under the owner's "sim-driven and loved" gate. Cloud cover is "derived
  per cell at frame prep and packed per vertex": restate per leaf with
  `sample` (b). A cloud shell does not need the patch.
- **Left from phase 0:** the dusk horizon wedge and the +1.5 ms at
  `dusk-land-38km` were re-measure items; they belong to the close-view
  shader cuts' re-measurement.

### 3.6 Impacts and marks

- **Steps 2 (melt crack tile and blackbody cooling), 3 (sky flash), 4 (dust
  pall on the wind), 6 (brush ring and plume without a pulse).** Later,
  marks (M4) and layer 5. `globe.wgsl:624` `player_effects` and
  `interact.rs:43` `CRATER_RATIO = 15.0` are still there. Steps 1 and 5
  (size and timing from the sim, craters that stay) are specified in
  [marks-spec](marks-spec.md) §3.2 and not built. (a) for the sky flash (it
  lights the same shell the aurora uses); [1w] for the lasting look of fresh
  craters: a mark on the samples, drawn with the limit surface, not a tint
  list in a uniform.

### 3.7 Landforms and tectonics

- **Part A (shear and transform class, strain field, orogenic collapse,
  back-arc).** Later, layer 2. Not built: no `Transform`, `collapse` or
  `back_arc` in `tectonics/*.rs`; `landforms.rs:86-122,179` still has the
  labelled proxy `BoundaryProxy`/`DeformationSource`. Rework (b): the strain
  is a field on samples; `landforms.rs:179` converts a km radius to rings,
  but a ring is a hop count on a variable-density tree, so read the strain
  through the kernel over a km radius.
- **A4 (closed-basin fraction, rift shoulders, fault-damage erodibility,
  transform valleys).** Later, layer 2. Endorheic routing exists
  (`routing.rs:30,247`); the sub-sample playa fraction does not.
- **B1 (fault generator).** Needs rework [1w]. `patch/faults.rs`: keep the
  rules (rest-frame ownership, heave sums to strain, zero mean) but
  evaluate faults statelessly on the limit surface, keyed by crust-particle
  plate and rest-frame position, so they travel with the plate. Layer1-plan
  step 9 already salvages `cell_faults`. "Cell boundaries are accommodation
  zones" (b): use a distance in km.
- **B2 (fault uplift field, rock offset across faults).** Needs rework
  [1w]: throw adds to the limit-surface height and offsets the depth used
  to look up the column, so strata step across a fault at any zoom.
- **C1, C2 (karst).** C1 is built as derived (`landforms::karst_at`); globe
  feedback (denudation, underground runoff, fertility) is not. C2
  (`patch/karst.rs`) needs rework [1w]: dolines on a joint lattice as band
  detail gated by `data/karst.toml`; springs where soluble rock sits on
  insoluble in the column. Later, layer 2.
- **Part D (isolation term for speciation, names, a "pull apart" brush,
  regime map layer).** Later, layers 2–3.
- **Strike-slip.** On hold (owner 2026-12-03). The whole-cell shifts were a
  patch trick (c); rework as a stateless offset of a fault's two sides.
- **Fractal-LOD landform record (gates, strike, rock id) and bands.**
  Later, layer 2. No `LandformRecord`; `sim-detail/src/height.rs` is the
  generic stack. Rule 3 "zero mean per cell" is (b): zero mean per leaf
  area; "cell lookup cube-map with warp" is (c) (4.1).
- **Rules the detail must keep** (never feeds back, pure function, fixed to
  the rest frame, continuous in zoom, rivers in valleys, slopes capped by
  rock Sc). Use now as the checklist for L1-4 and layer 2. (a); they fit
  the one-world design directly.
- **Drop:** the patch seeded from the twin and the 102 km coarse-to-fine
  patch (V3, phase 6), the bigger-patch knob.

### 3.8 Vegetation (stands)

- **Part A.** Done: `sim-lore/src/look.rs`, `stand.rs`, `data/habitus.toml`,
  `cargo ex stands`. Not wired into the app: `stand_cells` and `to_gpu` are
  used only by `crates/sim-lore/examples/stands.rs`.
- **Colour follows the colour word.** Decided; whether the app's
  `plant_colours` (`crates/sim/src/render/colors.rs:70`) reads the habitus
  was not confirmed.
- **Part B (two-layer stand texture, stochastic ecotone blend).** Needs
  rework [1w], (b). "The three cells around a fragment pick one id by
  barycentric weights" is the old cell lookup (c); with samples, weight
  stands by the kernel weights of the samples around the point. This is band
  1 stands in [band1-spec](band1-spec.md) and placeholder life in L1-6. Use
  now as the source of the look rules in L1-4.
- **Part C (wetness from flow accumulation, riparian strips, tree line,
  slope, second canopy lineage per region).** Use now, L1-4/L1-6 and the 3D
  producers' placement. Tree line and scenes exist as rows
  (`microclimate.toml`, `scenes.toml`); a second canopy lineage per stand is
  not computed. (b): flow accumulation at the sample's scale, not at 200 m
  patch cells.
- **Part D (instanced crowns).** Replaced by the 3D producers step.
- **Part E (motion, disturbance, succession).** Later, L1-6/L1-7 (marks).
- **B3 field-guide stand swatch ("forests from above").** Later, UI.
- **Owner item:** grasslands come out red, blue and purple as often as
  green (decided 2026-12-03: keep).

### 3.9 3D organisms and the first producers

Keep from [procedural-3d-organisms](deprecated/procedural-3d-organisms.md):
one `BodyBlueprint` shared by the 2D plate and the 3D builder; named
anchors; a vertex format with phase and sway attributes; an engraved
turntable in the field guide; a test that every frame and mark has a form.
`FRAMES` has 29 entries (6 microbe, 9 producer, 14 animal,
`crates/sim/src/bodies.rs:65`). Mat is the `cushion` frame (or a bake
`sheet` cover, not a mesh), tuft is `grass` or `rosette`, branching stalk is
`branching`, `conifer` or `column`.

Needs rework, in this order:

- Place the blueprint (a plain struct) and the mesher in `sim-detail`; fill
  the blueprint in `sim-lore`. Otherwise the crate order breaks
  (`sim-lore → sim → sim-detail`). The blueprint comes out of the private
  `Sketch`/`Ctx` in `crates/sim-lore/src/plate.rs`. Owner decision
  (section 7).
- Heights come from the limit surface and a tile context, not
  `Globe::surface_height_m_at` plus the patch delta. Placement is by hash on
  the leaf grid from L1-4's boulder code. The "400k triangles, 0.5 ms"
  budget is dead; the budget is life's `[[budget]]` rows in `roles.toml`.
- Pull forward from L1-6: `OrderLook`, `BodyProvider`/`BodyMesh`, species
  draws and LOD/impostor/canopy shell. `roles.toml` is parsed and checked
  (`sim-detail/src/tables/roles.rs`) but nothing draws from it.
- Later (P4): part-graph unification with procedural-evolution phase 3.

### 3.10 Life and evolution

- **Life expansion, traits as data, plates as data.** Done (`traits.toml`,
  `capabilities.toml`, `bodies.toml`, `rules/bodies.luau`). Open:
  `on_extinction` and `on_merge` callbacks (no match in `rules/`),
  per-world variants of authored traits, axes other than size, mergers.
  Later, layer 4.
- **Procedural evolution phases 2–4** (grammar of parts, anatomy from tags,
  headless runs with rules). Later, layer 4. No `anatomy.toml`.
- **Genesis review findings still standing.** `impacts.vent_survival` and
  `microbe_survival` are flat (`impacts.rs:49-50,87-88`);
  `Evolution::divergence` returns 0 across roots (`taxonomy.rs:292`); the
  `1/lead` versus `sqrt(lead/0.1)` reconcile at `rules/actions.luau:13-14`.
  `World::coast` is a field (`world/mod.rs:486`); its serde-skip status was
  not confirmed.
- **Regions are a fixed level-4 grid.** `evolution/types.rs:16-17`.
  Ecoregion distances and jump hops (`jump_max_hops: 6`, `ecology.rs:162`)
  count region steps. See section 9.

### 3.11 Build, bench and tooling

- **Codegen units 256** for `sim`/`app`/`rules`. Not adopted:
  `Cargo.toml:26` still `codegen-units = 16`. Measure the `profile` example
  with and without if rebuild time hurts.
- **Remote builds on the Linux box.** Scripts exist
  (`scripts/setup-linux-builder.*`); the plan's sync was not checked. Owner
  action B3.
- **Further crate splits** (`sim-life`, `sim-surface`, `sim-physics`). Later,
  judged at layer ends. The cycle `world → ground → patch → world` breaks
  when the patch is retired, after the material table and `setting_at` move
  out (4.2).
- **Bench method.** Use now, close-view shader cuts: GPU timestamps,
  ablations, interleaved repeats, quiet-machine release for numbers.
- **gpu-ports #2** (bake ground patterns) equals frame-time item 5. #3 is
  moot (c).
- **Owner actions B1–B6** (pushing, signing key on GitHub, Linux
  cross-platform check, pre-push hook, `iridium-units` parser bugs). Owner.
- **Forecast knobs** (O1, O2, F1–F3): O1 and F1 are built; O2 (routing
  buffers empty in cloned worlds) was recorded in the old roadmap, unchecked.

## 4. The sampled grid and the one world

### 4.1 Each old item against the sampled grid

(a) Unaffected: early-earth box models, genesis, aurora, light phases 0, 2,
4 and 7, impacts steps 2–4 as sky and colour effects, life and trait
tables, UI, data tables, the optimization rules.

(b) Valid, restate in km or through sampling:

- **Per-cell weights and thresholds**: fractal-LOD "gates per cell" and
  "zero mean per cell"; cloud cover per cell; vegetation "stand per region,
  10th packed word per cell"; fire tables per cell. Read them as sampled
  fields: weights through the kernel, zero mean per leaf area.
- **Hop and ring distances**: tectonic-landforms "within two rings",
  "collapse above 45 km with no convergence within two rings" (proxy),
  coast fetch and shelf in hops, timescales "one L6 cell per plate step". A
  hop is a different distance on each leaf, so convert to km.
  `landforms.rs:179` and `coast.rs:640-735` already convert;
  `fetch_rings = 3` (`coast.rs:346,376`) does not.
- **Old timings per cell** (timescales §2, lod-optimization costs): (c),
  re-measure on adaptive leaves.
- **Fixed spacing** in the plans (110 km cells, "level 6"): spacing is now a
  local number (`grid.rs:39` `mean_spacing`).

(c) Moot, it only worked around the hex grid:

- **The ragged-edge warp and its cube-map lookup** in globe-surface-texture
  and lod-optimization (`refine.rs warp_sources`, "m = 2 steps along
  coasts"): the jittered samples replace that job
  ([sim-space §1](sim-space.md), "The warp").
- **The hexagon factor `W = 0.577`** (port-plan-0c line 171), already
  removed: no match in `crates/sim`.
- **Black-hexagon fixes** (`app/src/sim_bridge/smooth.rs:391`) and every
  note about visible hex facets in the old docs.
- Value-noise lattice artefacts are a separate problem (the noise's own
  lattice); that fix (gradient noise with per-octave rotation) is done.

### 4.2 Each old item against "one world", and what still needs the patch

Moot as a method: patch-overlay (the whole plan), fractal-LOD phase 6
(hand-over, cross-fade, height texture inside the tiles, 102 km patch),
close-up-look step 4 (seam), lod-optimization phase 6, the patch parts of
vegetation C, light phase 1's patch bake, gpu-ports #3, rock-to-ground
phases 2, 4, 5, 7 as *patch* models.

Where the goal stands, how it works in one world:

| Goal | One-world form |
|---|---|
| Rivers and channels at human scale | L1-4 channel function on the limit surface, from sample drainage and discharge; ribbons for orbit views from the same reaches |
| Strata in walls, faults offsetting strata | Lookup into the column at depth plus throw, per sample, at any zoom |
| Karst (dolines, springs) | Band detail gated by `karst.toml`, with sinks as marks where a spring or doline matters |
| Vegetation | Stands from habitus on samples (band 1), species draws by hash, 3D producers by instance placement |
| Close-up light and shadows | `horizon_grid` per leaf plus limit-surface horizons, one sky table |
| Soil and fertility | Column regolith and `ground.rs`, one derivation from orbit to 1.7 m |
| History at a place (scars, craters) | Marks, fixed to the ground in the crust frame |

**What still depends on the focus patch beyond layer1-plan step 9's list.**
Step 9 lists `sim::patch` (`grid`, `landscape`, `shear`, `Patch`),
`patchview`, `patchtex`, the shader bindings, `Command::FocusPatch`,
`PLANETSIM_PATCH_KM`, the patch tests, `canyon`, `patch_bench`. Also found:

- **The material table and ground setting live in `patch/`.**
  `ground.rs:12,134,150,308`, `render/mod.rs:5`, `landforms.rs:274,284` and
  `tests/rocks.rs:6,27` use `patch::{Composition, Grain, MaterialId,
  Setting, core_materials}`, `patch::landscape::setting_at` and
  `patch::geology::to_linear`. The globe's ground colour, the inspect
  panel's ground names and the karst solubility depend on these. Moving
  them is a precondition of deleting the module, and step 9's "pure
  functions salvaged first" does not name them. Check whether `setting_at`
  is still needed after E1's columns.
- **Camera ground:** `app/src/render/globe.rs:206` still adds
  `patchview::delta_m_at`; that goes with `ground-clip-fix`'s limit-surface
  check.
- **Others:** `app/src/dev/demo.rs:495` (`FocusPatch` in a demo),
  `simthread/protocol.rs:73` and `runner.rs:230` (these two are in step 9's
  `FocusPatch` item), `app/src/util/config.rs:45,93`,
  `app/src/render/shore.rs:32` (a comment that names
  `patchview::add_near_detail`), `scripts/bench-frame.ps1:107` (reads a
  `patch` field), `app/assets/shaders/globe.wgsl:364` (a comment pointing at
  `patch::geology`), `crates/sim/data/karst.toml`.
- **Docs:** `bench-frame.md`, `frame-4k.md`, `frame-time-plan.md`,
  `handoff-viewer-and-life.md`, `landforms-status.md`, `life-roles-spec.md`,
  `mesh-and-tectonics.md`, `overnight-2026-12-02.md`, `port-plan-0c.md`,
  `rendering-and-lod.md` mention the patch.
- **Behaviour only the patch has**: plants (`Patch::cover`, the cover and
  root feedback), wind-blown sand and salt flats, the fault and karst
  generators, regolith production. After L1-4, plants wait for L1-6's
  placeholder life and the 3D producers; sand and salt wait for layer 2;
  faults and karst are salvaged as pure functions. Per the roadmap, anything
  not taken over is dropped or waits for the next step. The canyon example's
  check that "scree slows widening" is lost unless ported to column tests.

### 4.3 Aurora first version against the current sky shader

Code read: `app/assets/shaders/atmosphere.wgsl` (93 lines),
`app/src/render/effects.rs:556-700`, `app/src/input/camera.rs:26-60`.

What in phase 1 still holds:

- The aurora is added in the atmosphere ray march, not painted on the
  ground. Only rays that miss the planet draw the sky (`hits_ground` sets
  alpha 1), so the aurora is never added over the ground. The sky mesh is
  the far side of a 1.5-radius sphere (`SKY_MESH_RADIUS`), so the depth
  test hides it behind terrain, mountains included: phase 4's terrain
  occlusion comes free.
- Real auroral heights are 0.016–0.047 radii, inside the shell
  (`SHELL_RADIUS = 1.06`). The output is premultiplied, so additive
  emission works.
- `sun` and `air_shadow(o, ray, sun)` (`air.wgsl:95`) give the darkness
  test. Lit mode (`day_night = false`) must skip the aurora, as the plan
  says.
- Floating origin: `origin` is subtracted for the mesh and for the ray
  direction (`cam_world`), while the march uses planet-centred f32 `cam`.
  The aurora is at least 0.016 radii away, far above f32's step of about
  6e-8 at 1.0, and magnetic latitude and local time are direction
  quantities. No change is needed for the f64 floating origin.

What must change:

1. **The shell's edge fade would erase the curtains.** The last line
   multiplies the whole result by `soft`, built from the ray's lowest point
   (`fade = 1 - smoothstep(1.0, shell, low)`). At a closest approach of
   1.047 radii `soft` is about 0.05; at 1.016 it is 0.9. The red tops
   (200–300 km) near the limb would nearly vanish. Add the aurora after
   `soft`, or fade it by its own layer limits.
2. **Scale with the planet.** Heights in the plan are Earth kilometres;
   `SHELL_RADIUS` and the haze height (clamped 0.003–0.018) are in radii and
   exaggerated. Pass the planet radius and keep the layer in km. For planets
   much larger than Earth the layer is a thinner fraction; check against the
   planet-size cap.
3. **Do not use the haze march's `STEPS = 16`.** The aurora needs its own
   intersection of the ray with the layer between two spheres, then 12–16
   samples inside it, with an early exit where the ray never reaches the
   oval's magnetic-latitude band.
4. **Inputs are not in the viewer yet.** `AtmosphereShell` has
   `pressure_bar`, `day_night` and `dust_g_m2` only. O2 and N2 shares exist
   in the sim (`ClimateParams.o2_bar`, `n2_bar`; the frame carries `o2_bar`
   at `runner.rs:750`) and must be passed on. There is no `star.activity`,
   `planet.magnetic_field` or `magnetic_tilt` knob.
5. **Knobs outside the sim.** The roadmap says no sim changes. Knobs in
   `crates/sim/data/knobs/*.toml` are saved with the world, so keep these
   three as app settings (an `app/assets/aurora.toml` with the plan's
   defaults, reloadable like the theme) until phase 2 makes the field a
   stock. The plan's "`knobs.rs`" registry is TOML now.
6. **One source of truth.** New uniforms and constants must come from one
   Rust definition, like `AIR_*` (`skylut::wgsl_consts`) and the
   `GlobeUniform` layout test. The `AtmosphereUniform` comment calls
   `params.y` "limb sharpness" while the shader reads it as dust optical
   depth (`effects.rs:562` against `atmosphere.wgsl`): fix the comment while
   adding the fields.
7. **Fine rays as a baked tile**, not per-pixel noise (the owner's rule).
8. **Phase 4, from the ground.** Its dependency on "the near-field and
   patch sky" and on clouds is gone: there is one sky shell, and no cloud
   shell exists (`globe.wgsl:18` "No clouds"). Nothing hides the aurora but
   terrain, for now. When light phase 5 brings clouds back, the aurora (and
   stars) behind them must be dimmed by the cloud transmittance. Red tops of
   far storms show above the horizon from the geometry.
9. **Colour from the air** (O2 and N2 shares) is (a). Decided: storms are
   ambience only, CO2 worlds get a faint glow.

All four owner decisions A1–A4 are settled (knob, knob, faint glow,
ambience). The roadmap's budget (under 0.3 ms at 4K, no sim change) matches
phases 1 and 4.

## 5. The old roadmap's packages and open decisions

The first version of this review said "nothing else" for the old roadmap.
That was wrong: these packages were open when it was superseded on
2026-12-11.

| Package | What was left | Class, step | Evidence |
|---|---|---|---|
| G3 | Close-view shader trim, 4K baseline | Use now, close-view shader cuts (the [frame-time plan](frame-time-plan.md) replaces it) | |
| G4 | Water light, tides, 3D rivers, horizon shadows, moonlight, lunar phases, close-up step 2 | Later, layer 5; rivers with L1-4 | 3.5 |
| G5 | 3D triangle spend; landforms LoD 3–5; vegetation B/C; 3D organisms; stand-ins rest (society lights, body-plan glyphs); impacts and `CRATER_RATIO`; light 4–7; frame-4k source-coloured smoke and humidity haze; aurora phase 1; close-up 3 and 5 | Split: aurora → Use now; 3D organisms → last step; vegetation, impacts → 3.6, 3.8; landforms → layer 2 | 3.5–3.9 |
| S2 | Early-earth 0–1, freeze-out, cadence, pace modes, crust budget over 2–3 Gyr, level 7 default check | Use now, T (cadence and pace are done; the level 7 default is moot with adaptive leaves; the crust-budget check goes to V) | 3.2, 3.3 |
| S3 | Early-earth 2–4, 6–7 | Later, layer 4 box models | 3.2 |
| S4 | N:P:K and iron stocks, salinity advected, eutrophication and anoxia, Shore habitat, coast mix, coupled feedbacks (wildfire bistability, ozone and UV, thermohaline, hydrates, ocean pH and calcifiers, soil water holding, deglaciation volcanic CO2 pulse, cloud albedo and aerosol) | Later, after T. `data/fields.toml:73-77` says salinity is "a placeholder until M1"; no match for `thermohaline`, `ozone`, `ocean_ph`, `calcif`, `cloud_albedo`; `geochem.rs:9-10` has "hydrated crust" only; wildfire exists in `evolution/`. W covers peat and wetland methane | |
| S5 | Procedural evolution 2–4, genesis, `Ledger` isolation, `on_extinction` hooks, disease spike on join | Later, layer 4 | 3.10 |
| S6 | Geology record, landforms, strata | Partly done (E1, E2, G1); Part A and the landform record: layer 2 | 3.7 |
| U1 | UI style, leftovers, Luau audit | Use now, housekeeping | 3.1 |
| U2 | Rebinding, per-scenario goals, thumbnails, companion extras | Later, UI | 3.1 |
| U3 | `In<U>` on the remaining sim structs; 256 codegen units; later splits | Later | 3.11 |
| R1 | Genesis research (birthplace normalisation, shadow food web, aimed panspermia math) | Done as the review section inside genesis.md; Later with S5 | 3.10 |

Open decisions in the old roadmap, and where they stand:

- **L1, L2, LD1–LD6 (LoD)**: L1 (hand-over yes) is moot (c); L2 (cavity
  shading early) stays "wait" and belongs to the close-view cuts decision;
  LD3 (8 px at 4K) and LD6 (p99 under 16.7 ms with 2.5 ms for landforms)
  hold; LD5 and RC1–RC3 (coast fixes on the patch) are dropped.
- **A1–A4 (aurora)**: settled.
- **E1–E10, G1–G4**: settled by the owner; they stay the defaults for
  layer 4.
- **E11, T1–T13**: see 3.3. T1 and T13 stay open in T.
- **O1, O2 (routing)**: O1 kept bit-identical; O2 unchecked.
- **F1–F3 (forecast)**: F1 built; F2, F3 are settings.
- **M1 (N:P:K decided), M2 (keep fertility from rock, re-tune CO2), M3
  (coast mix a third sandy), M4 (Earth today about 5 °C cold)**: M2–M4 are
  open items for T.
- **V1 (strata generator) done; V2 (distance blur) default none; V3
  (102 km patch) dropped; V4 (globe texture tuning) open.**
- **B1–B6**: owner actions.
- **The unattended UI, scenario, camera, shell and stand-ins decisions**:
  built with their defaults. "No window resizing yet" is done since;
  "no status line yet" is `ui-rules`'.
- **Settled list**: all still stand, except "focus-patch defaults" (moot).

## 6. Proposed roadmap edits (proposals only; `roadmap.md` untouched)

1. Housekeeping: replace "U1 (UI style, in progress)" with "reapply
   `ui-rules` by hand", and add the credits copy and the article fix.
2. Plans table: the close-view frame time row still says "plan only (bench
   prototypes on `0.2`)"; `frame-time` is merged.
3. Aurora first version: link section 4.3's changes.
4. Tick profile and savings: name life cadence 1→2 and the cold-phase ice
   solve as the candidates; cryosphere cadence needs a new argument
   (G1's solve).
5. T: early-earth phases 0–1 first; rock-dependent CO2 weathering; carbon
   cadence at most τ/5; M2–M4.
6. Retire the focus patch: add the dependents in 4.2 (material table and
   `setting_at` out of `patch/` first).
7. Small first version of 3D producers: list the prerequisites in 3.9 and
   say mat is a bake cover.
8. Layer rows: add impacts steps 2–4 and 6, light phases and river ribbons
   to layer 5; tectonic Part A and the landform record to layer 2.
9. Link this page from the deprecated section header.

## 7. Questions for the owner (each with a recommended default)

1. **Early-earth phases 0–1 inside T, before knobs?** Default: yes.
2. **Life cadence 2, and cryosphere cadence 2 (or the cold phase only)?**
   Default: life yes if drift on three seeds is within noise; cryosphere
   decided after G2's design, measuring the cold phase first.
3. **Where do the blueprint and mesher live?** Default: plain
   `BodyBlueprint` and the mesher in `sim-detail`, filled by `sim-lore`.
4. **First producer forms: tuft, branching stalk, cushion; mats stay bake
   cover?** Default: yes.
5. **Reapply the brass theme as is?** Default: yes.
6. **Aurora settings as app settings, not sim knobs?** Default: yes
   (`app/assets/aurora.toml`), moved into the sim only when the field
   becomes a stock.
7. **Move the material table and `setting_at` out of `patch/` in
   housekeeping, or as the first commit of retiring the patch?** Default:
   the first commit of the retire step, after L1-4's colour is in.
8. **Genesis weights.** Default: genesis.md's G1–G4.
9. **Unmerged branches** `ground-clip-fix` and `wip-docs-2026-12-18`.
   Default: leave to their owners; the latter was not inspected.

## 8. Contradictions and stale claims in live docs

- [layer1-plan](layer1-plan.md) status line says "Nothing here is built",
  yet L1-1 and L1-2 are done. Its step 9 leaves out the dependents in 4.2.
- [replan-human-scale](replan-human-scale.md) puts procedural 3D organisms
  and vegetation B–E in layer 4; the roadmap now pulls a small producer
  version last, before L1-5..9. It also says the old queue is reviewed
  "after layers 0–1"; this page is that review.
- [growth-directions](growth-directions.md) says snapshot FORMAT 23 (now 42,
  `crates/sim/src/snapshot.rs:40`) and "the sim runs on fixed icospheres"
  (line 558).
- [roadmap](roadmap.md): the plans-table row for close-view frame time is
  stale; "U1 in progress" is stale.
- `crates/sim/data/roles.toml` header says "DRAFT: not read yet", but
  `sim-detail/src/tables/roles.rs` parses and checks it.
- `app/src/render/effects.rs:562` comment on `params.y` ("limb sharpness")
  disagrees with `atmosphere.wgsl` ("dust optical depth").
- Hand-synced copy against CLAUDE.md: `rules/credits.luau` lists 23
  milestone bonuses, `milestones.toml` has 38 rows; 15 fall back to 50.
- Two live bugs from the old docs: the Cull preview and the article bug
  (3.1).
- `crates/sim/data/schedule.toml`'s cryosphere comment describes the flow
  solver G1 removed (3.3).

## 9. Regular-grid assumptions still in the current code and docs

Candidates to check, not confirmed bugs:

- `crates/sim/src/fields.rs:661-668`: open-water fetch is `(sea neighbours /
  all neighbours) × 5 × cell_m`. A leaf has four to eight neighbours
  depending on balance, so the fraction depends on the tree, not the water.
- `crates/sim/src/coast.rs:346,376` `fetch_rings: 3`, `:603`
  `FETCH_VIEW_LEVEL = 7`, `:640-735` shelf hops times `v_spacing_km`: a
  fixed level-7 view, so distance is uniform there (fine), but the ring
  count is not a distance elsewhere.
- `crates/sim/src/tectonics/particles.rs:1564`
  `c.space.rings(c.space.locate(q), 2)`: a two-hop search around a sample;
  on an adaptive tree the search radius varies with local density.
- `crates/sim/src/baseline/pulse.rs:251` `hop = (l / 2).max(1)`: a hop
  stride in a test.
- `crates/sim/src/evolution/types.rs:16-17` fixed `region_level: 4`,
  `:27,261` `jump_max_hops: 6`, `ecology.rs:84-96` speeds in `mean_spacing`
  units: regions are a regular level-4 grid by design (0c decisions 1–3),
  so life ignores adaptive density.
- `crates/sim/data/knobs/numerics.toml` `numerics.climate_level` default 5:
  climate on a uniform view, by design (0c decisions 1–3).
- `crates/sim/src/landforms.rs:179`: rings from a km radius over a mean
  spacing.
- `crates/sim/src/grid.rs:39` `mean_spacing` ("what the old icosphere's
  measured"): knobs scaled by a single mean spacing.
- `crates/sim/src/erosion.rs:42-45,150-214` `reference_spacing_km` with a
  scale exponent: the right pattern (km-based); the model for the others.
- Live docs: `growth-directions.md:558`, `port-plan-0c.md:1119-1130`
  (baseline at "icosphere level 6"), `layer1-plan.md:485` ("uniform level 7
  leaves, ~72 km").

## 10. What was read and what was not

The first pass of this review claimed all deprecated files were read in
full. Its context was reset before that could be checked, and the token
use looked too low for 447 KB. After the coordinator's challenge, every one
of the 23 files in `docs/deprecated/` was read again, whole, in this pass,
in this order: early-earth, timescales, light-weather-water, rock-to-ground,
tectonic-landforms, procedural-vegetation, procedural-3d-organisms, genesis,
fractal-lod-and-landforms, roadmap-2026-12-06, globe-surface-texture,
lod-optimization, data-tables, close-up-look, patch-overlay, aurora,
impacts-plan, optimization-plan, gpu-ports, crate-split-plan, ui-review,
life-expansion, procedural-evolution.

Live docs: `roadmap.md` (and master's new "Next steps" section, read from
`f9a2579`), `replan-human-scale.md`, `CLAUDE.md` and the write-docs skill
were read in full. `growth-directions.md`, `port-plan-0d0e.md`,
`layer1-plan.md`, `life-roles-spec.md`, `frame-time-plan.md` and
`sim-space.md` were read in the parts cited (sim-space §1–3 and §9 in
full). Only skimmed or grepped: the band0, band1, marks, microclimate and
pace specs, `DESIGN.md`, `port-plan-0c.md`.

Code was searched, not run. Unverified: the CO2 freeze-out cause
(inference); whether `World::coast` is serde-skipped; the Backslash mode
toggle; the fan's pace rule; the playtest logging; whether the app's plant
colours read the habitus; `wip-docs-2026-12-18` (not inspected); the effect
of cadence 2 on drift (not run). This branch is based on master `0d055be`;
the roadmap moved to `f9a2579` meanwhile and was read from there.
