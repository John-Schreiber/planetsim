# Roadmap: plans, work queue and open decisions

The one place to look for what is planned, what comes next, and what waits
on the owner. Checked against master and the branch list on
2026-12-06 (after merging `softer-light`, `arch-cleanup`, `companion`, `moon-tex`, `audio-thread`, `lod-phase1`/`2`/`6`, and `sim-improvements`). Detail stays in the linked docs. This page holds the status, the
order and the list of open questions, and no other page repeats them.
DESIGN.md's to-do items keep their numbers (`DESIGN 23` = item 23 under
[Unfinished work](DESIGN.md#unfinished-work-as-of-2026-12-01)).

To update: when a step lands, change its row here and in its plan's status
line. When a decision is taken, move it to "Settled" (at the end) with the
date.

## Plans

Status: **done**, **partly done**, **open** (planned, not started),
**on hold** (owner's call), **superseded**.

| Plan | Status | In one line | Doc |
|---|---|---|---|
| Data tables | partly done | Content tables out of Rust into TOML. A–G, I (regolith mixes / `rocks.toml` labels), and `data/knobs/*.toml` are in master. H (dynamic platform strata generator, V1) is open. | [data-tables.md](data-tables.md) |
| One source of truth | partly done | DESIGN 22: audit hand-synced ids, tables and palettes, derive the copies, and add checks. Done: data tables A–G & I, `data/knobs/*.toml`, `controls.toml` (+ README), `G0` shader headers (`shader_defs.rs`, `skylut::wgsl_consts()`, WESL + `GlobeUniform` layout tests), and live Luau sync tests. Left: data table H (`S6`) and `CRATER_RATIO` (`G5`). | [DESIGN 22](DESIGN.md#viewer-performance-and-tooling) |
| Light, weather and water | partly done | Physical light, water, rivers, glow, clouds and optics, all driven by the sim. Phase 0 (sun through the air, sky table) is in master (a55e82d). Phases 1–7 are open. | [light-weather-water.md](light-weather-water.md) |
| Close-up look below 64 km | partly done (paused) | Relief, light and texture below 64 km, with no zoom stop. Steps 1–2 and a first pass of step 3 are in master. The rest of step 3, and steps 4–5, are open. | [close-up-look.md](close-up-look.md) |
| Rock to ground | partly done | Rock layers → regolith → fertility → colour in the focus patch. Phases 1–5 and 7 are in master. Phase 6 (the globe) is partly done: the cells' composition colours the globe (globe texture phase 2), and fertility follows the parent rock. Rock erodibility and rock albedo are open. Phase 8 waits for the tier 1 record. | [rock-to-ground.md](rock-to-ground.md) |
| Globe surface texture | done (phases 1–4) | Gradient noise, composition per cell, material layers, and one BRDF for land and water, all in master. Phase 5 (owner tuning, legend swatches) and "Later" (leaching on colour is built; minerals into nutrient cycles waits for DESIGN 2) are open. | [globe-surface-texture.md](globe-surface-texture.md) |
| Patch overlay | done | The focus patch is drawn as part of the near field. Steps 1–2 (5651515, 711dda9) and step 3 (retiring `PLANETSIM_PATCH_OLD`, `patch.wesl`, `PatchMaterial`, and dead RGBA baking) are in master. | [patch-overlay.md](patch-overlay.md) |
| Fractal LOD and landforms | partly done | CDLOD tiles and GPU detail with a Rust twin, landforms gated by rock and tectonics, and a patch hand-over with no pop. Bench additions (`2095e49`), Phase 0 (`c7480ac`), Phase 1 CDLOD globe tiles (`lod-phase1`), Phase 2 vertex displacement + retiring `nearfield.rs` (`lod-phase2`), and Phase 6 102 km coarse-to-fine focus patch inside tiles + retiring `OverlayMaterial` (`lod-phase6`) are all in master (`G2` done); Phases 3–5 (landforms) wait for `S6` in `G5`. | [fractal-lod-and-landforms.md](fractal-lod-and-landforms.md), [lod-optimization.md](lod-optimization.md) |
| Tectonic landforms | partly done | Faults, rifts, basin and range, and karst. B and C are in master. Part A is a proxy. A4, C1's globe feedback and D are open. Strike-slip is on hold (owner). | [tectonic-landforms.md](tectonic-landforms.md), [landforms-status.md](landforms-status.md) |
| Procedural vegetation | partly done | Stands from the lineages' adjectives. Part A (sim) is in master. B (globe shader hookup), C (patch), D and E are open. | [procedural-vegetation.md](procedural-vegetation.md) |
| Procedural 3D organisms | open | Lifts the 2D specimen plate frame-and-mark grammar (`sim::bodies` + `Look`) into 3D via a hybrid SDF + swept-part builder (`BodyBlueprint`, `Sketch3D`, `Anatomy3D`), driving both an engraved-plate 3D turntable and `G5` in-world instanced stands/reefs/fauna. | [procedural-3d-organisms.md](procedural-3d-organisms.md) |
| Life expansion | done | Traits as data (`traits.toml`), channels, 57 authored traits, a world's own traits in Luau, plates as data. All in master. Leftovers fold into DESIGN 3. | [life-expansion.md](life-expansion.md) |
| Procedural evolution | partly done | Evolution not railroaded to Earth. Phase 1 (capabilities) is in master (1817f0c, 2fccf25). Phases 2–4 (more per world, bodies from parts, headless with rules) are open. | [procedural-evolution.md](procedural-evolution.md) |
| Aurora | open | Aurora gated on field, star, air and dark. Plan only. Four owner decisions are open. | [aurora.md](aurora.md) |
| Sea and sky | superseded in part | Wind waves (now a baked tile), dunes and clouds. The clouds were removed by the 4K work, and light-weather-water phase 5 brings them back from the sim. Swell is open. | [sea-and-sky.md](sea-and-sky.md) (archive) |
| 4K frame | partly done | 4K frame 32–81 → 8–13.5 ms, sky and haze, morphs. Its open list feeds DESIGN 32 and the optimization track. | [frame-4k.md](frame-4k.md) |
| Frame bench | done | `scripts/bench-frame.ps1`, fixed world and views, GPU time per pass. | [bench-frame.md](bench-frame.md) |
| GPU ports | partly done | 1 (the bench) is built. 2 (bake the near field's surface) and 3 (near-field mesh on the GPU) are open and belong to DESIGN 31. 4 (model-changing climate speedups) is the optimization track's last item. | [gpu-ports.md](gpu-ports.md) |
| Optimization | partly done | Faster steps; slight drift is allowed if measured (owner, 7d5cfd5). Climate, stream-power, coasts, DESIGN 16 (`opt2`), DESIGN 15 (`opt-forecast`) and LoD phase 0 are in master. LoD phases 1 → 2 → 6 and post-LoD shader trim (DESIGN 36) are next. | [optimization-plan.md](optimization-plan.md), [perf-baseline.md](perf-baseline.md) |
| Cross-platform check | done | DESIGN 17: snapshot hash, `crossplatform.ps1`, `linux-check.sh`, an opt-in pre-push hook (8f77478). | [perf-baseline.md](perf-baseline.md) |
| Units as types | partly done | DESIGN 17a: consistency pass, `In<U>` in the core, units at the edges, all built. Left: typing the remaining fields. | [units-as-types-status.md](units-as-types-status.md) |
| Crate split and build times | partly done | Split crates when an interface is ready. Build-cache decisions, `crates/sim-lore` (5.6k LOC), `crates/sim-core` (1.9k LOC), and `crates/companion` are in master. Open: later splits (`sim-life`, `sim-surface`, `sim-physics`), 256 codegen units, remote builds. | [crate-split-plan.md](crate-split-plan.md) |
| Scenario menu and biospheres | done | DESIGN 26: save and open scenarios, discard confirm, F9 double tap, a scenario chooses the biosphere (5267f89). | [scenario-menu-status.md](scenario-menu-status.md) (archive), [biospheres.md](biospheres.md) |
| Camera and key table | done | DESIGN 25: `controls.toml`, W A R S walk, mouselook, focus (C), views, roll (3b477d7, 0becdb8). Open: in-game rebinding. | [scenario-menu-status.md](scenario-menu-status.md) (archive), [ui-shell-status.md](ui-shell-status.md) |
| UI review and shell | partly done | DESIGN 27: review (5e02949), all six build steps (to 1bcc3d7), and `ui-leftovers` (2f7cafd) are in master. Guiding style (brass/mahogany/minicomputer, e3ea791) and remaining leftovers are in progress (`ui-rules`). | [ui-review.md](ui-review.md), [ui-shell-status.md](ui-shell-status.md) |
| Stand-ins | partly done | DESIGN 30: animal glyphs (942a5b6), wind/current streaks and baked life tiles (a2898fa) are in master. Society lights, body-plan glyphs and impacts ([impacts-plan.md](impacts-plan.md)) are open. | [standins-status.md](standins-status.md), [impacts-plan.md](impacts-plan.md) |
| Fullscreen 4K and a second screen | partly done | DESIGN 19: fullscreen (F11, `PLANETSIM_FULLSCREEN`), movable windows, and the HTTP/JSON/SSE companion second-screen window (`crates/companion` + `companion/`, `--companion`) are in master. UI scale and real-pixel images are open. | [DESIGN 19](DESIGN.md#planned-fullscreen-4k-and-a-second-screen-2026-12-01), [companion.md](companion.md) |
| Coasts | partly done | DESIGN 9: the classifier, the map layer and the shore in the shader are built. The Shore habitat, coastal feedbacks and coast-mix calibration are open. | [DESIGN 9](DESIGN.md#planned-coasts-as-a-biome-and-in-the-graphics) |
| Names, milestones, tree, field guide | done (core) | DESIGN 4, 6, 20: names, plates, milestones, eras, the clade tree and the field guide are built. Lore leftovers are open. | [DESIGN](DESIGN.md#planned-scientific-names-milestones-and-an-interactive-tree-2026-12-01) |
| Fire | done | Wildfire milestone, night glow, fire-making, rules. Open: fire as a real feedback. | [fire-2026-12-03.md](fire-2026-12-03.md) (archive) |
| Sound design | partly done | Dedicated `crates/audio` (`fundsp` + `cpal`) procedural audio thread & `AudioPlugin` (`audio-thread`) in master: altitude/terrain/climate beds, distance-delayed/muffled impacts & rumbles, `Alt+M` mute. Open: lineage voices (with discovery loop), era motifs, UI paper-and-ink sounds, volume sliders. | [DESIGN](DESIGN.md#planned-sound-design-a-starting-point-2026-12-01) |
| Early Earth | open (approved) | DESIGN 34: planet age, faint young Sun, early carbon cycle, magma ocean box model, lid regimes, dawn of life, oxygenation. Approved as written (owner, 2026-12-05); Phases 0–1 queued in Sim. | [early-earth.md](early-earth.md) |
| Genesis | open (research) | Birthplaces, prebiotic paths, aimed panspermia, Moon return, shadow biosphere. Needs deeper planning/investigation before implementation (owner, 2026-12-05). | [genesis.md](genesis.md) |
| Timescales | open | DESIGN 33: `climate_every_steps = 2` (34–40 % faster steps), snowglobe vs gameplay pace modes, CO2 freeze-out / runaway tuning (owner, 2026-12-05). | [timescales.md](timescales.md) |
| Declarative play | open (exploratory) | Goals with plan and apply, and controllers. Not on the implementation list (owner, 2026-12-05); the main loop is unchanged. | [DESIGN](DESIGN.md#side-thread-declarative-play-exploratory-2026-12-01) |
| Rendering and LOD research | done (analysis) | The options, the tier 1–3 geology record, the canyon. It feeds fractal LOD, rock to ground and DESIGN 13a. | [rendering-and-lod.md](rendering-and-lod.md) |
| Mesh and tectonics research | on hold | DESIGN 10: variable mesh and SPH. It waits until the game loop exists. | [mesh-and-tectonics.md](mesh-and-tectonics.md) |

## Work to be done (folded packages and dependencies)

Overlapping items from the earlier Feature, Optimization, Sim, and Data tracks
are folded into **work packages** so nothing is built twice (owner, 2026-12-05:
"build only once"). Item numbers stay DESIGN's. Rules:
- one agent per active track (`G` graphics/LoD, `S` sim/model, `U` UI/rules/tooling);
- shader work that touches `globe.wgsl` runs one package at a time;
- every package lists its **Depends on** and **Unlocks** links.

### Dependency overview

```
Graphics / LoD / Perf
  G1 (Softer light + Moon ✓) ────────┐
  G0 (GlobeUniform + WESL + tests ✓) ┴──► G2 (LoD Phases 1–2–6 + 102 km patch ✓)
                                          │
                                          ▼
                                        G3 (Post-LoD shader trim & 4K budget)
                                          │
                          ┌───────────────┴───────────────┐
                          ▼                               ▼
                 G4 (Water, coasts,              G5 (3D veg, stand-ins, glow,
                     rivers, horizons)               clouds/optics, aurora)
                                                       ▲
                                                       │ (LoD 3–5 landforms)
Sim & Model                                            │
  S1 (Boiling pt, CH4, shocks ✓)                       │
    │                                                  │
    ▼                                                  │
  S2 (CO2 freeze-out + Early Earth 0–1 + Timescales)   │
    ├──► S3 (Early Earth 2–4 & 6–7) ──► S6 (Tier-1 geology + landforms + H/I) ──┘
    ├──► S4 (Nutrients/salinity + Coasts + DESIGN 38 feedbacks) ──► feeds G4 & G5
    └──► S5 (Proc. evolution 2–4 + Early Earth 5 / Genesis) ◄── R1 (Genesis research)

UI, Rules & Tooling (mostly orthogonal)
  U1 (Guiding style, leftovers, Luau audit, in progress) ──► U2 (Rebinding, thumbnails, companion)
  U3 (Audio thread, Units 17a rest, Crate split) — independent
```

### Graphics, LoD and Frame Budget (`G`)

| ID | Package (folded items) | Status | Depends on | Unlocks |
|---|---|---|---|---|
| **G0** | **Shader & Test One-Source Foundation** (`DESIGN 22` shader audit + `.cargo/config.toml` fix): `struct Globe` (`GlobeUniform`), `VertexOutput`, `CELL_WORDS`, shared material bindings, wave/rim/mineral constants (`shader_defs.rs`) and `AIR_*`/`AIR_SUN` (`skylut::wgsl_consts()`) emitted from one Rust source; `globe_vertex.wesl` WESL validation and `GlobeUniform` `encase` layout test in `shader_tests`; `cargo lint` covers all workspace crates and `cargo ftest-all` tests all non-app crates. (`patch.wesl` retired.) | done | — | G2, G3 |
| **G1** | **Softer Light & Moon** (`DESIGN 35`, `DESIGN 23`, `DESIGN 24`): sun-driven ground bounce, multiple-scattering skylight in `skylut.rs`/`air.wgsl`, sim-driven haze/dust diffusion, unified optical constants, inside-shell `DESIGN 24` horizon wedge fix (`softer-light`), and CPU-baked `512×512×6` lunar albedo/normal cubemaps, young-crater rays, `brdf.wgsl` opposition surge, Lommel-Seeliger lunar backscattering, earthshine & eclipse tint (`moon-tex`) are **done**. *(Moonlight on the planet, daytime sky visibility, and full lunar-phase integration live in `G4`.)* | done | — | G4 |
| **G2** | **LoD Core — Build Only Once** (`DESIGN 31` Phases 1 → 2 → 6 + `DESIGN 32` close-up glitches + `V3` 102 km patch; `patch.wesl` / `PLANETSIM_PATCH_OLD` already retired): **Phase 1 done** (`lod-phase1`: CDLOD 33×33 cube-sphere globe tiles, 9.0× triangle reduction at globe view, baked 6-face cell-lookup texture, continuous morphing across all 12 seams, limb refinement for `DESIGN 24`, flat map on `refine.rs`), **Phase 2 done** (`lod-phase2`: ALU `gnoise` `disp_recipe` vertex displacement + `fbm_recipe_split` frequency-split bump, unified coasts on tiles, camera/picking on Rust twin, `nearfield.rs` retired), and **Phase 6 done** (`lod-phase6`: `Patch::refine` 102.4 km `512² × 200 m` coarse-to-fine focus patch sampled directly on `TileMaterial`, `OverlayMaterial` & `focus` `discard` hole cutout retired, early-Z restored, camera/picking reading live patch delta). | done | G0 ✓ | G3, G4, G5 |
| **G3** | **Post-LoD Shader Budget Trim & 4K Verification** (`DESIGN 36` + `gpu-ports` #2 + `DESIGN 32` quiet release checks): audit & trim remaining close-up fragment cost (`ground_detail`/`fbm3` colour loops at ~7–9 ms — move coarse colour octaves to vertices or baked tile surfaces), cut register pressure and redundant noise/haze taps, split `globe.wgsl` into modular fragment includes if helpful, and record quiet-machine release + fullscreen 4K baseline. | open (next) | G2 ✓ | G4, G5 |
| **G4** | **Water, Coasts, Rivers, Horizons & Moonlight on Tiles** (`DESIGN 28` waterline & tides + Light Phase 2 water light + Light Phase 3 / `DESIGN 21` 3D river ribbons + Light Phase 1 CPU-baked horizon shadows & alpenglow + `DESIGN 23` moonlight on the planet's night side, ocean moon glint, moon visible in the daytime sky through foreground atmosphere, and lunar phases driving moonlight/tides/HUD readout + `close-up-look` step 2): built once on the unified tile surface; water silt/plankton hooks connect when S4 lands. | open | G1, G2, G3 | G5 |
| **G5** | **3D Triangle Spend, Landforms, Stand-Ins, Weather & Sky** (`DESIGN 37` triangle spend + LoD Phases 3–5 + Procedural Vegetation B/C + [Procedural 3D organisms](procedural-3d-organisms.md) + `DESIGN 30` rest & [impacts-plan.md](impacts-plan.md) removing `CRATER_RATIO` + Light Phase 4 fire/lava/smoke glow + `frame-4k` source-coloured dust/smoke & humidity haze + Light Phases 5–7 clouds/lightning/optics under feel-and-budget gate + Aurora Phase 1 `A1–A4` + `close-up-look` steps 3 & 5): instanced 3D close-up vegetation/reefs, 3D fauna & society landmarks (from the shared plate frame-and-mark grammar), glacier fronts/icebergs, 3D ejecta/plumes, multi-layer cloud towers, 3D aurora curtains, and displaced rock landforms. | open | G2, G3 (LoD 3–5 also needs S6; sim clouds need S4) | — |

### Simulation and Model (`S`) — changes results; regression runs each

| ID | Package (folded items) | Status | Depends on | Unlocks |
|---|---|---|---|---|
| **S1** | **Pressure Boiling Point, Endogenous Shocks & Lifeless Fix** (`DESIGN 1` + `DESIGN 7a` + `DESIGN 8` / `M2` + `generated-lifeless` 0 Myr O2 bug): boiling point from surface pressure via `DetMath`, physical `CH4` mass-balance stock (`FORMAT 23`), short-term impact-winter extinction pulse in `evolution/shocks.rs`, `generated-lifeless` O2 fix, and Earth-today / parent-rock CO2 baseline regression tests (`tests/earth_baseline.rs`) are **done** (`sim-improvements` merged). | done | — | S2 |
| **S2** | **Early Earth 0–1 + CO2 Freeze-Out Tuning + Timescales Cadence** (`DESIGN 34` Phases 0–1 + `DESIGN 33` `T2`/`T13` + `DESIGN 7` crust budget + `DESIGN 37` Level 7 check): fix primordial freeze-out (−25 to −39 °C at 1.75–2.25 Gyr) and modern cooling (~10 °C/Gyr); land planet age, faint young Sun, `radiogenic.toml`, age-based impact decay (Phase 0) and absolute carbon calibration, seafloor weathering, mantle/crust carbon stocks, OLR runaway limit and organic haze (Phase 1); calibrate `climate_every_steps = 2` once against the resulting carbon τ (saving 34–40 %/step), add snowglobe/gameplay pace modes, check 2–3 Gyr crust budget, and evaluate Level 7 (`164k` cells) default. | open (next; Early Earth approved) | S1 ✓ | S3, S4, S5 |
| **S3** | **Early Earth 2–4 & 6–7: Cooling World → Lithosphere → Oxygenation** (`DESIGN 34` Phases 2, 3, 4, 6, 7): magma ocean box model & steam collapse + `generated-hadean` (Phase 2); mantle temperature stock, lid regimes, felsic crust maturation & komatiite/TTG rocks (Phase 3); mantle water/N2 stocks & ocean-boiling impacts (Phase 4); ocean ferrous iron, banded iron formations, crust oxidation & emergent GOE (Phase 6); opening viewer layers & planet milestones (Phase 7). *(Phase 5 waits on R1.)* | open | S2 | S5, S6 |
| **S4** | **Ocean/Nutrient/Coast Cycles & Coupled Feedbacks** (`DESIGN 2` + `DESIGN 29` + `M1` + `DESIGN 9` rest + `DESIGN 6` salinity + `DESIGN 38` coupled feedbacks + `rock-to-ground` Phase 6 rest): N:P:K + Fe nutrient stocks & salinity advected by currents, eutrophication/anoxia, Shore habitat & 1/3 beach calibration (`M3`), rock erodibility & albedo into climate, and the approved coupled feedbacks within sim CPU budget (real local wildfire bistability, ozone/UV shield, thermohaline circulation ↔ polar melt/anoxia, methane hydrates/clathrates, ocean pH ↔ calcifiers/reefs, soil water-holding ↔ ET, deglaciation volcanic CO2 pulse, and dynamic cloud-albedo/aerosol feedback in `climate.rs`). | open | S2 | G4 water colour, G5 clouds |
| **S5** | **Procedural Evolution 2–4, Genesis & Life → Geology** (`DESIGN 3` + Early Earth Phase 5 + [genesis.md](genesis.md) + `DESIGN 5` + `Ledger` determinism isolation): richer per-world trait grammar, bodies from parts, continuous trait axes, complex cell / mergers, biota-join disease spike, `on_extinction`/`on_merge` hooks, decoupling `Ledger` from cross-OS sim hashes before headless rules runs, origin hazard + birthplaces/paths/aimed panspermia/Moon return/shadow biosphere, and carbonate/organic-burial/reef geology feedbacks. | open | S2, S3, R1 | — |
| **S6** | **Tier-1 Geology Record, Tectonic Landforms & Dynamic Strata** ([rendering-and-lod.md](rendering-and-lod.md) Tier 1 + `DESIGN 13a` / `rock-to-ground` Phase 8 + Tectonic Landforms Part A/A4/C1/D + Data tables H `V1`; Step I already done): per-cell stratigraphic rock columns riding with crust, dynamic strata generator (`H`), real shear/strain/collapse/back-arc/karst landforms (strike-slip stays on hold), feeding real rock columns into patches and LoD landforms. | open | S3 (rocks/crust) | G5 (LoD 3–5) |

### UI, Luau Rules and Tooling (`U`)

| ID | Package (folded items) | Status | Depends on | Unlocks |
|---|---|---|---|---|
| **U1** | **UI Guiding Style, Leftovers & Luau Audit** (`DESIGN` 2026-12-05 brass/mahogany/leather/minicomputer style + `ui-shell-status.md` leftovers + `DESIGN 19` `ui_scale` + field-guide article bug + Luau sync fixes): theme & chrome pass, `ui_scale` setting, resizable field guide/scenario menu/tree, status-line brush/mouselook hints, `fieldguide.rs` article fix, `rules/life.luau:159` fix, and `credits.luau`/`actions.luau` sync tests. | in progress (`ui-rules`, reclaiming merge & finishing) | — | U2 |
| **U2** | **UI Polish, Settings, Per-Scenario Goals & Companion Window** (`DESIGN 25` rebinding + `DESIGN 19` rest + `DESIGN 18` + `DESIGN 39` per-scenario goals + `V4` + `DESIGN 20`/`4` leftovers): companion second-screen HTTP/JSON/SSE window (`crates/companion` + `companion/`, [companion.md](companion.md)) and declarative Luau UI bridge prototype (`rules/ui.luau`) are **done**; open: in-game key rebinding and camera-feel settings screen, per-scenario goals (`scenario.toml` + Luau evaluation + UI/companion progress, `DESIGN 39`), scenario thumbnails, optional command palette (`U2`), real-pixel images, Monaspace OFL licence beside fonts, globe-texture Phase 5 owner tuning, and field-guide/lore leftovers. | partly done | U1 | — |
| **U3** | **Procedural Audio, Typed Units & Build Speed** (`DESIGN` Sound design / `DESIGN 37` CPU spend + `DESIGN 17a` rest + `crate-split-plan.md`): `crates/sim-lore` and `crates/sim-core` splits, `data/knobs/*.toml` codegen, internal `sim`/`app` module splits, and the dedicated `crates/audio` (`fundsp` + `cpal`) procedural audio thread (`audio-thread`) are **done**; open: finishing `In<U>` types on remaining sim structs, measuring 256 CGUs, and later crate splits. | partly done | — | — |

### Research & Deferred (`R` / `Deferred`)

- **R1. Genesis deep-dive investigation** *(in progress, research agent)*: birthplace/path normalization so vents don't dominate, shadow-biosphere food-web isolation, aimed panspermia & Moon-ejecta math, and `origins.toml`/`rules/life.luau` frozen-accident interface before scheduling `S5`.
- **Deferred — Game Loop Cost Ladder & Lead Time (`DESIGN 11`, `DESIGN 12`, `DESIGN 6` life actions)**: not a priority yet (owner, 2026-12-05).
- **Deferred — Declarative Play & Controllers**: stays exploratory, not on the implementation list (owner, 2026-12-05).
- **Deferred — Variable Mesh & SPH Tectonics (`DESIGN 10`)**: on hold until the game loop exists.

## Open questions and decisions for the owner

Each line gives the question or the choice taken, the default (what is
built or proposed now), how to reverse it, and where the detail is.
Blocking groups come first. Unattended choices made under CLAUDE.md's
"Unattended runs" rule are marked *(unattended)*. They are built and can
be reversed.

### Blocking work

**Level of detail (DESIGN 31)**:
- **L1. Patch hand-over.** Should the cross-fade, and the patch drawn
  inside the tiles, replace today's pop and separate mesh? *Decided 2026-12-05 (owner):*
  yes, try replacing the pop with the LoD hand-over. *Reverse:* keep the overlay as it is.
  [fractal-lod](fractal-lod-and-landforms.md#still-open)
- **L2. Cavity shading early**, on today's mesh, or wait for phase 5?
  *Default:* wait. [fractal-lod](fractal-lod-and-landforms.md#still-open)
- (Its question 3 on merge order is moot: `rocks.toml` is in master.)

**Aurora** ([aurora.md](aurora.md#owner-decisions)):
- **A1. Field as a plain knob in phase 1**, or wait for the sim stock?
  *Decided 2026-12-05 (owner):* a knob.
- **A2. Star activity**: a knob only, or driven by a star-age model?
  *Decided 2026-12-05 (owner):* a knob.
- **A3. CO2 worlds**: a faint glow or nothing? *Decided 2026-12-05 (owner):* a faint glow.
- **A4. Storms**: visible and schedulable, or ambience only? *Decided 2026-12-05 (owner):* ambience only.

**Early Earth (DESIGN 34, [early-earth.md](early-earth.md))**: *approved as written (owner, 2026-12-05)*:
- **E1.** Magma ocean as a box model, not on the mesh. *Decided 2026-12-05 (owner):* yes.
- **E2.** Lid regime set by mantle temperature alone (keeps continents
  predictable). *Decided 2026-12-05 (owner):* yes.
- **E3.** Earth before ~3 Ga: `earth-primordial` stays "today's map, early
  conditions"; a new `generated-hadean` is the real start. *Decided 2026-12-05 (owner):* yes.
- **E4.** Origin-of-life rate: Earth-like, mean wait ~150 Myr once the
  surface is habitable. *Decided 2026-12-05 (owner):* yes.
- **E5.** Can the player place life? *Decided 2026-12-05 (owner):* no
  direct placement, but panspermia by an aimed impact is a player action:
  choose where and how, the sim decides whether it carries life and
  whether it takes ([genesis](genesis.md#panspermia-as-a-player-action-aimed-impacts)).
- **E6.** Income before life from planet milestones (crust, ocean, craton,
  plates). *Decided 2026-12-05 (owner):* yes.
- **E7.** `generated-lifeless` sets `life.origin_rate = 0`. *Decided 2026-12-05 (owner):* yes.
- **E8.** Starting water: 2 ocean masses in total. *Decided 2026-12-05 (owner):* yes.
- **E9.** Several origins of life? *Decided 2026-12-05 (owner):* once, unless
  sterilized: the rate is off while anything lives and returns if all
  life dies.
- **E10.** Origin modes: *Decided 2026-12-05 (owner):* spontaneous,
  abiogenesis and panspermia, a per-scenario setting. Defaults (taken
  unattended): Hadean start = abiogenesis plus rare panspermia via impacts;
  starting-biosphere scenarios = spontaneous; lifeless = none.
  [early-earth](early-earth.md)
- **G1–G4. Genesis** ([genesis.md](genesis.md#open-questions-defaults-taken)):
  birthplace weights, shadow biosphere off in Earth scenarios, aimed
  panspermia priced like a targeted asteroid plus cargo, return from the
  Moon on. *Owner (2026-12-05):* plan and investigate deeper before
  scheduling implementation.
- **E11. Game mode switch** (owner, 2026-12-05): snowglobe/toy (fast) vs
  gameplay (paced for decisions), switchable at any time, never faster
  than the physics can compute at full fidelity. Planned in
  [timescales.md](timescales.md) (section 9).
- **T1–T13. Timescales** ([timescales.md](timescales.md)), defaults taken:
  T1 wall time per era from decision density (Hadean ~16 min, full game
  ~2 h in gameplay); T2 climate every 2 steps (no measurable drift, 34–40 %
  cheaper); T3 life on the climate's cadence; T4 forecasts keep every 5;
  T5 snowglobe by default until early actions exist; T6 `Backslash` plus a
  Time menu toggle, 5 s ease; T7 snowglobe caps 4, 4, 3, 2, 1.5, 1 Myr/s;
  T8 display delay cap 3 s; T9 zoom slow-down floor 0.03; T10 no automatic
  speed-up for stalled worlds; T11 no tighter cadence after shocks; T12
  clock in Ga, display only; T13 if the carbon thermostat is retuned
  faster, the cadence follows (at most τ/5). *Note (owner, 2026-12-05):*
  tuning priority here is the CO2 runaway / freeze-out drift (see "Found
  while measuring" below), not changing the overall game timeline.

**Optimization (opt2, DESIGN 16; [worklog](../worklogs/2026-12-05-opt2.md))**, unattended:
- **O1.** Kept routing and competition bit-identical though drift is allowed;
  a parallel lake fill might save ~0.3 ms at L6 but changes results.
- **O2.** Routing buffers start empty in cloned worlds (forecast branches).
  *Reverse:* copy them on clone.

**Found while measuring (timescales, 2026-12-05)**, not yet queued:
- All three primordial seeds freeze over (−25 to −39 °C) at ~1.75–2.25 Gyr
  and stay frozen; modern starts cool ~10 °C per Gyr. Belongs with M2's
  carbon re-tune and the early-Earth phase 1.
- `generated-lifeless` starts with 0.21 bar O2, so it records the Great
  Oxidation at 0 Myr.
- Life is 5–20× faster than Earth's (oxygen-makers at 23–224 Myr), so pace
  by world state, not by Earth's eras.

**Stand-ins part 2 (standins2, DESIGN 30)**, unattended: decisions 38–47 in
[standins-status.md](standins-status.md) (CPU ribbons for streaks, 2400 on
screen, calm-view speed-up, wind height, theme colours, meshes anchored at
the camera, cube-axis tile projection, tile scales, impacts plan only, extra
bench views). Open: streaks hidden under near ground over high mountains;
crowns need a look by eye; `CRATER_RATIO` copy
in `interact.rs` (impacts plan step 1).

**Forecast (opt-forecast, DESIGN 15)**, unattended:
- **F1.** 4 branches instead of 6 above ~1.9 Myr/s (36–40 % faster, drift
  inside noise). *Reverse:* `min_branches` = 6.
- **F2.** Forecast climate cadence and step unchanged, as knobs (with T2/T4).
- **F3.** Branches share one thread pool. Open: coarser forecast mesh
  (owner's call), shared plate motion (~15 %), the forecast thread budget
  as a pace-mode setting.

**LoD as an optimization (DESIGN 31, [lod-optimization.md](lod-optimization.md))**,
defaults taken (build-only-once sequencing confirmed by owner, 2026-12-05):
- **LD1.** Build phase 6 (patch inside the tiles, 102 km) before phases 3–5,
  and sequence LoD 1 → 2 → 6 ahead of horizon shadows, rivers and
  Vegetation Part B so each is built only once. *Decided 2026-12-05 (owner):* yes.
- **LD2.** Retire the near field in phase 2 (slightly different noise). *Decided 2026-12-05 (owner):* yes.
- **LD3.** Tile density a setting in pixels scaled by screen height. *Default:* 8 px edge at 4K.
- **LD4.** Keep today's mesh for the flat map and the globe↔map blend. *Default:* yes.
- **LD5.** Fix rough coasts now on today's code. *Default:* now (agent on `rough-coasts`).
- **LD6.** Frame target: under 16.7 ms at the 99th percentile on every bench
  view, 2.5 ms kept for landforms. *Default:* yes.
- Found: the far globe's cost is mostly triangles (~2 ms per million; 2.95 M
  today). `GlobeUniform` is declared three times by hand (one-source rule):
  generate it or add a layout test before tiles add fields.

**Rough coasts (rough-coasts, DESIGN 28; [worklog](../worklogs/2026-12-05-rough-coasts.md))**, unattended:
- **RC1.** Close up, the geometry follows the coast the globe paints: hills
  lowered to the sea, a plain raised where the paint says land.
- **RC2.** That coastal plain rises 0.04 m per m of coast height, capped at
  150 m (replaces the flat 1–30 m floor).
- **RC3.** Inland pits below sea level stay dry; near the coast they flood
  as inlets.
- Open: the running patch's own rivers still erode toward the sea level at
  its cut (LoD phase 6); from orbit the painted coast can sit up to a cell
  from the relief (LoD phase 2); a cliff band on steep shores at 0.03 radii.

**LoD bench (bench-lod; [worklog](../worklogs/2026-12-05-bench-lod.md))**,
unattended: ablations by re-registering the shader; the flat cut after the
hole discards; sweep 30 s / 6 s / 30 s; pop and hitch thresholds; view
order. Found: close views are ~92 % pixel shading; the globe view's cost is
pixel shading over tiny triangles, not vertex work; the near field's first
build (~382 km) and ring step (~219 km) are the sweep's pops.

**Model (sim and model track)**:
- **M1. Nutrient cycles (DESIGN 2)**: include iron? One demand trait or an
  N:P ratio? (Ocean transport is decided by DESIGN 29: full transport.)
  *Decided 2026-12-05 (owner):* N:P:K plus trace nutrients (iron among them), with demand as
  ratios. The nutrient list and ratios live in data (TOML), rules in Luau where
  they don't need Rust speed.
  [DESIGN 2](DESIGN.md#life-and-evolution)
- **M2. Fertility from parent rock** raised CO2 27 % (seed 1) and 47 %
  (seed 2) over 200 Myr. Keep it and re-tune? *Decided 2026-12-05 (owner):* keep it, on by
  default, and re-tune the carbon cycle back toward the earlier CO2. *Reverse:* its coefficient.
  [CHANGELOG 2026-12-03](CHANGELOG.md)
- **M3. Coast mix**: about 60 % of shore cells are beaches. Aim for about
  a third sandy, measured on Earth today. *Default:* aim for a third, as
  chosen 2026-12-02. [DESIGN 9](DESIGN.md#planet-physics)
- **M4. Earth today runs about 5 °C cold.** *Default:* start it with plant
  cover in place (DESIGN 8). [overnight-2026-12-02](overnight-2026-12-02.md#4-earth-today-drift-measured-and-largely-explained-no-retuning)

**Viewer**:
- **V1. Data tables H and I**: platform strata and regolith mixes, in
  `patch/geology.rs` and `patch/landscape.rs`, waited for planetsim-dd or
  the owner. *Decided 2026-12-05 (owner):* go ahead; queued first in
  the Data and tooling track. H becomes a generator: rock layering per
  plate at least (finer by region), built at run time from the sim's state,
  with its rules as data, until the Hadean work lands
  ([data-tables H](data-tables.md#h-platform-strata-patchgeologyrs230)).
  [data-tables](data-tables.md)
- **V2. Distance blur**: none (the haze does it), a haze-weighted blur, or
  depth of field? *Default:* none. [frame-4k](frame-4k.md#distance-blur)
- **V3. Bigger focus patch** (102 km): coarse-to-fine spin-up
  (recommended), a longer spin-up, 384², or a 2 Myr spin-up? *Decided
  2026-12-05 (owner):* it must work with the LoD plan, so it is built as
  part of LoD phase 6 (patch hand-over), not before: patch size a knob
  (default 102 km, 512² × 200 m), coarse-to-fine spin-up seeded from the
  twin's heights. [fractal-lod phase 6](fractal-lod-and-landforms.md#phases),
  [frame-4k](frame-4k.md#bigger-focus-patch-documented-not-built-owner-2026-12-04)
- **V4. Globe texture phase 5**: an owner pass on colours and strengths.
  [globe-surface-texture](globe-surface-texture.md#phases)

**Owner actions** (outward-facing, so agents don't do them):
- **B1. Pushing**: sessions commit locally, and the owner decides when to push.
- **B2. The agent signing key on GitHub**: until it is added, pushed
  commits show as Unverified.
- **B3. Remote builds on the Linux box**: proposed, not built. *Default:*
  not built. [crate-split](crate-split-plan.md#open)
- **B4. The Linux half of the cross-platform check** for fb8456d onward:
  waiting for the 1Password SSH agent. *To close:* `pwsh
  scripts/crossplatform.ps1`. [perf-baseline](perf-baseline.md)
- **B5. Pre-push cross-platform hook** *(unattended)*: shipped, not
  turned on. *Turn on:* `git config core.hooksPath scripts/hooks`.
- **B6. The `iridium-units` parser bugs**: report upstream (owner: later).
  [units status](units-as-types-status.md#left-to-do)

### Unattended choices awaiting review

**Light, phase 0** ([light-weather-water](light-weather-water.md#decisions-for-review)):
1. Sunlight normalized to the overhead sun at sea level, so noon colours
   are unchanged. *Reverse:* drop `- zenith` in `sun_light` (globe.wgsl).
2. Physical skylight on land and sea, `SKY_FILL = 1.0`. *Reverse:* lower
   `SKY_FILL`.
3. Softer sunset, `SUN_SOFT = 0.012` rad, `SUN_REFRACT = 0.01` rad.
   *Reverse:* the constants.
4. The twilight band and lit-mode fill knobs are kept. *Reverse:* remove
   them in both shaders.
5. The sky table is for a sea-level observer only. *Reverse:* add an
   altitude axis.
6. Horizon sliver fix, `LIMB_SLACK = 2e-4` radii. *Reverse:* 0.

**Optimization** ([frame-4k](frame-4k.md#open), [perf-baseline](perf-baseline.md)):
1. Haze samples kept at 6: 3 would save about 0.45 ms but put the far
   horizon 12–17 % off at sunset. *Reverse:* `AIR_STEPS` in globe.wgsl.
2. See B4 and B5 above.

**UI review**, the five owner questions; each default is built
([ui-review](ui-review.md#decisions-for-the-owner)):
- U1. Knob keys: no keys; the Knobs menu and panel. *Reverse:*
  `keys = ["Alt+KeyR"]` etc. on the `knob_*` rows.
- U2. Menu bar, no command palette. *Reverse:* add a palette reading `menus()`.
- U3. No help bar; H opens a key sheet. *Reverse:* `hint_strip = true` in
  controls.toml.
- U4. Telemetry strip at the bottom. *Reverse:* `telemetry_strip = false`
  in layout.toml.
- U5. Opaque panels. *Reverse:* `panel_alpha` in theme.toml (was 0.86).

**Scenario menu, DESIGN 26** ([scenario-menu-status](scenario-menu-status.md#decisions-for-review)):
1. A saved scenario holds an exact snapshot as well as maps. *Reverse:*
   stop writing `snapshot` in `scenario::save`.
2. Backspace and Enter do nothing; Restart and New seed are menu buttons.
   *Reverse:* `ask(..)` in `menu_keys`.
3. No index-to-key mapping for old saves; other formats are refused
   (FORMAT 22). *Reverse:* a serde alias on `LifeSpec`.
4. Default biosphere `"modern"`; a manifest without `[life]` gets the
   first (lifeless). *Reverse:* those two lines.
5. Primordial air is the scenario's `"planet.o2" = 0` knob, not code.
6. No globe thumbnails (queued in the UI shell leftovers).
7. FILES buttons, now in the left column (superseded by the UI shell).
8. Save never overwrites (`-2`, `-3`).
9. Fixing the `earth_import.rs` typo rebuilds the Earth scenarios once.

**Camera and keys, DESIGN 25** ([scenario-menu-status](scenario-menu-status.md#decisions-for-review-item-25)):
1. Knobs behind Alt (now no keys at all, U1).
2. Animals moved from A to L. *Reverse:* the `animals` row.
3. No bare Q/E turn: Q is tools, and Colemak E sends F. Roll is on
   Ctrl+Q/F (UI shell 7).
4. PageUp/PageDown climb and descend. *Reverse:* the `altitude_*` rows.
5. Middle-drag look stays where you leave it; Z/Home levels it.
   *Reverse:* ease back on release in `orbit_camera`.
6. Left drag blends into looking around from closeness 0.6
   (`mouselook_from`).
7. The camera feel lives in controls.toml; there is no settings screen.
8. Alt-less bindings don't fire while Alt is held.
9. Backspace and Enter stay unbound.
10. The README key tables were a hand copy; now generated (UI shell 1).

**UI shell** ([ui-shell-status](ui-shell-status.md#decisions-for-review); numbers are that page's):
1. README key tables come from a test with a bless switch, not build.rs or
   an include. *Reverse:* the markers and the test.
2. One README row per action.
3. In-game rebinding deferred.
4. Focus is C, to `focus_altitude` 0.15 radii. *Reverse:* the `focus` row.
5. Views: Ctrl+1–4 go, Shift+Ctrl+1–4 store. *Reverse:* the `view_*` rows.
6. Views last for the session only. *Reverse:* persist the `Local` in
   `camera_keys`.
7. Roll on Ctrl+Q / Ctrl+F, 0.8 rad/s. *Reverse:* the `roll_*` rows.
8. Auto-spin pauses during a flight.
9. and 10. See U1 and U2.
11. A Time menu as well as the bar buttons. *Reverse:* drop it from menus.toml.
12. Tools picked in a menu go on the right mouse button.
13. Quick load from the menu asks the discard confirm.
14. A menu press is a one-frame key press.
15. Word buttons for time, not glyphs. *Reverse:* `time_label` in menus.rs.
16. The bar keeps the whole time line until a status line exists.
17. and 31. The tool palette is in the left column, FILES under it.
18. The knobs panel shows the nine nudged knobs; their key and step are on
    the `knob_*` rows.
19. Typed values only, no drag on the value.
20. Registry knobs are not in the panel yet.
21. See U5.
22. × shuts a panel for the session; Window → show closed panels.
23. Pin only orders placement.
24. No window resizing yet.
25. Chrome buttons are text.
26. and 27. See U3; the key sheet is a centre window.
28. No status line yet.
29. The milestone strip shows the count and the latest; the rest on hover.
30. See U4.
32. The legend and altimeter roll up when crowded.
33. LIFE opens on the biosphere tab. *Reverse:* `life_tab = "events"` in
    layout.toml.

**Stand-ins, DESIGN 30** ([standins-status](standins-status.md#decisions-for-review)):
34. Glyphs face the camera. *Reverse:* build the quad in the tangent plane.
35. Glyph size by angle, `GLYPH_ANGLE` 0.016 rad (a constant, not a knob).
36. Specks spawn in view only (`SPECKS_IN_VIEW` 900 × density).
    *Reverse:* `look_near` with reach π.
37. Three fixed shapes (herd, flock, shoal); per-lineage plans are open.

**Vegetation** ([procedural-vegetation](procedural-vegetation.md#open-questions-for-the-owner)):
- Guide text changed where the epithet is a look word. Old saves show the
  new text; nothing breaks.

### Design questions (exploratory, not blocking)

- Declarative play and controllers: a power-user layer or a mode? Does
  planning cost credits? Autopilot limits? Controller upkeep?
  [DESIGN](DESIGN.md#side-thread-declarative-play-exploratory-2026-12-01)
- Credits: the working proposal's cost formula with lead time (DESIGN 11).
  [DESIGN](DESIGN.md#credits-working-proposal)

### Settled (kept for reference)

- Default-world cooling: re-measured; the slide to 100–130 ppm no longer
  happens (CO2 370–470 ppm, 13.5–14 °C). (DESIGN, 2026-12-02)
- Gyres solved every 3rd climate update (`gyre_every = 3`). (2026-12-02)
- Focus-patch defaults and the primordial greenhouse (0.3 bar CO2,
  10 mbar CH4) kept as they are. (2026-12-02)
- The I key is a 10 km strike, Shift a comet. ([overnight-2026-12-02](overnight-2026-12-02.md))
- Rock to ground questions 1–4: answered as proposed; rock weathering on
  by default; rock albedo feeds the climate. (2026-12-02)
- Fractal LOD: GPU with a Rust twin; proxies now; plan only until the
  owner says so. (2026-12-02)
- Tectonic landforms: collapse on, playas and evaporites in the rock
  table, strike-slip on hold, 10 % wide rifts accepted. (2026-12-02/03)
- Globe texture: Perlin with rotation, opposition surge in, faint glints,
  fake strike as a proxy. Q5 moot: phases 1–4 merged. (2026-12-03)
- Vegetation: colours follow the colour word; no green lean. (2026-12-03)
- Close-up look: hold about 3×, more dramatic lit mode, steps 1–2 first. (2026-12-04)
- Data tables: dev hot reload, theme in app/assets, epithet option 1, the
  Phosphor palette copied in. (2026-12-04)
- Units: keep `In<U>`, a 365-day year, the fertility reference
  temperature, standard units. (2026-12-04)
- Light-weather-water: clouds back if sim-driven and loved; lightning
  fires later; emission by day tried under a 0.1 ms cap; rivers
  exaggerated with height. (2026-12-04)
- Procedural evolution: Earth's list stays, bodies from parts, headless
  runs load the rules. (2026-12-04)
- Biospheres fold into scenarios; no key throws the world away; F9 double
  tap. (2026-12-05)
- Optimizations may change results slightly if the drift is measured. (2026-12-05)
- One fresh agent per task, about two at a time. (2026-12-05)

## Earlier orders (superseded by the queue above)

DESIGN's "Suggested order (reviewed 2026-12-05)" set the three tracks
(interactive, optimization, light) that ran overnight. Its interactive
items 26, 27, 25 and the menu and chrome, the cross-platform check (17),
the climate speedups and light phase 0 are done. The rest is in the queue
above. The original text is kept in DESIGN.md under that heading.
