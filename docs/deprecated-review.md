# Review of the deprecated 0.1 docs: what is still worth pulling in

*Status: review, docs only (2026-12-18, branch `deprecated-review`, from
master `0d055be`). No code was built or run. Every claim that a thing
"exists" or "is missing" was checked by search in the code at that commit;
where a claim rests on inference it says so.*

The old planning docs in `docs/deprecated/` were written against the 0.1
sim (fixed icospheres, a focus patch). Since then 0.2 became master: an
adaptive cube-sphere quadtree (`crates/sim-space`), crust particles and
rock columns, stateless detail (`crates/sim-detail`), tendencies and a
staggered scheduler. This page says which old ideas still matter, for
which step of the [roadmap](roadmap.md), and which are done or dead.
Classes: **Use now** (a named next step), **Later** (a named layer or
step), **Needs rework** (the idea stands, the base changed), **Done**
(code evidence), **Drop** (owner decision), **Owner decision**.

## 1. The ten most valuable items, in priority order

1. **Reapply the `ui-rules` branch (step: housekeeping, before step 2).**
   Seven small commits still not in master: brass theme roles, `ui_scale`,
   resizable windows, the rules price table. Its tests also catch two
   real hand-synced copies (see §7). The paths moved, so reapply by hand.
2. **Early-earth phases 0–1 inside step T (tuning).** Planet age, a Sun
   that brightens, radiogenic heat, absolute carbon calibration, seafloor
   weathering, CH4 as a stock, an outgoing-radiation limit. The sim still
   has a fixed solar constant and a calibration that assumes balance
   after 20 plate steps. Do this *before* touching knobs, or T tunes
   around a missing physical cause. [early-earth](deprecated/early-earth.md).
3. **Cadence rule from timescales (step: tick profile, step 4, and again
   in T).** Life and cryosphere cadence 1 → 2 are the two cheap savings
   the old docs priced; the carbon thermostat's cadence must stay at
   most a fifth of its response time (about 1.1 Myr in the sim, so
   0.2 Myr). State drift on several seeds. [timescales](deprecated/timescales.md),
   [optimization-plan](deprecated/optimization-plan.md).
4. **Bench method from lod-optimization and close-up-look (step 3,
   close-view cuts).** GPU timestamps, flat and no-bump ablations,
   interleaved repeats with a 0.3 ms noise floor, and "write the contrast
   and detail numbers into the bench so cuts can't quietly flatten the
   look". [lod-optimization](deprecated/lod-optimization.md),
   [close-up-look](deprecated/close-up-look.md).
5. **Till, outwash and peat vocabulary (steps G2 and W).** The grain and
   colour words from rock-to-ground and globe-surface fit the glacial
   record; peat is still a climate-only guess at `ground.rs:206`.
   [rock-to-ground](deprecated/rock-to-ground.md).
6. **Fix the credits-bonus copy and the field-guide article bug
   (housekeeping).** Both are live bugs found while cross-checking; both
   are covered by `ui-rules` tests.
7. **The 3D organisms plan's building blocks (step 8, producers).** The
   shared blueprint, anchors, vertex attributes and the turntable viewer
   are the most complete design for the "small first version". It needs
   its base moved onto `OrderLook` and TileCtx (see §3 and the
   prerequisites). [procedural-3d-organisms](deprecated/procedural-3d-organisms.md).
8. **Vegetation ideas that survive (step 8, then L1-6).** Wetness from
   flow accumulation, riparian strips, tree line, a second canopy
   lineage. Keep the ideas; drop the patch hooks.
   [procedural-vegetation](deprecated/procedural-vegetation.md).
9. **Impacts steps 2, 3, 4 and 6 (marks, layer 5).** The melt crack
   tile, sky flash and dust pall are not covered by any live spec, apart
   from one line in the marks spec. Park them there so they are not lost.
   [impacts-plan](deprecated/impacts-plan.md).
10. **Tectonic-landforms Part A and the fractal-LOD landform record
    (layer 2).** Still the right design for faults, rifts and basin and
    range; the code still carries the labelled proxy. Rework the patch
    parts onto `sim-detail`.
    [tectonic-landforms](deprecated/tectonic-landforms.md),
    [fractal-lod](deprecated/fractal-lod-and-landforms.md).

## 2. Every deprecated file

| File | Verdict | What is still live |
|---|---|---|
| [roadmap-2026-12-06](deprecated/roadmap-2026-12-06.md) | History | Open-decision lists were carried into the live roadmap; nothing else. |
| [data-tables](deprecated/data-tables.md) | Done | Parts A–I built; all tables are in TOML. |
| [light-weather-water](deprecated/light-weather-water.md) | Phase 0 done, rest later | Phases 1–2, 4–7 (layer 5); river ribbons (phase 3). Phase 1 should reuse the microclimate `horizon_grid`. |
| [close-up-look](deprecated/close-up-look.md) | Mostly done or reworked | Step 5 (look numbers in the bench) is use-now; the 3× relief hold matches the `ground-clip-fix` default; step 4 (patch seam) is dead. |
| [rock-to-ground](deprecated/rock-to-ground.md) | Done | Phases 1–5, 7 and the colour, leaching and naming parts of 6. Peat and rock-dependent weathering remain (G2, W, T). |
| [globe-surface-texture](deprecated/globe-surface-texture.md) | Done | Phases 1–4. Its "later" list is covered by 0e G2. |
| [patch-overlay](deprecated/patch-overlay.md) | Drop | The patch is being retired ([replan](replan-human-scale.md)); step 1 was done, the rest is moot. |
| [fractal-lod-and-landforms](deprecated/fractal-lod-and-landforms.md) | Later, rework | Phases 3–5 (landform record) for layer 2; phase 6 patch hand-over is moot. |
| [lod-optimization](deprecated/lod-optimization.md) | Done, method live | Phases 0, 1, 2 built. The bench method is use-now (step 3). |
| [tectonic-landforms](deprecated/tectonic-landforms.md) | B and C done; A later | Part A, A4, C1 feedback, D and strike-slip (layer 2). |
| [procedural-vegetation](deprecated/procedural-vegetation.md) | A done; B–C rework; D–E later | See §3. |
| [procedural-3d-organisms](deprecated/procedural-3d-organisms.md) | Needs rework | Step 8 and layer 4. |
| [life-expansion](deprecated/life-expansion.md) | Done | Traits, channels, Luau world traits, plates as data. |
| [procedural-evolution](deprecated/procedural-evolution.md) | Phase 1 done; 2–4 later | Phases 2–4 (anatomy) in layer 4. |
| [early-earth](deprecated/early-earth.md) | Not built | Phases 0–1 in T; later phases layer 4. |
| [genesis](deprecated/genesis.md) | Not built | Layer 4. Review findings in §4. |
| [aurora](deprecated/aurora.md) | Not built | Layer 5, knob-only first version. |
| [optimization-plan](deprecated/optimization-plan.md) | Done, rules live | The bit-identity and drift rules; step 4 candidates. |
| [crate-split-plan](deprecated/crate-split-plan.md) | Partly done | `sim-core`, `sim-lore`, `sim-space`, `sim-detail` exist. Further splits judged at layer ends. |
| [gpu-ports](deprecated/gpu-ports.md) | Mostly dropped | Item 2 equals frame-time item 5 (bake ground patterns). Items 1 and 3 assumed the near field. |
| [ui-review](deprecated/ui-review.md) | Done | The UI shell is built. |
| [timescales](deprecated/timescales.md) | Mostly done | Pace per era and the delay cap are built; the cadence rule is use-now. |
| [impacts-plan](deprecated/impacts-plan.md) | Partly absorbed | Steps 1 and 5 went into the marks spec; 2, 3, 4, 6 are unowned. |

## 3. Items by class and theme

### Use now

**Housekeeping**
- *Reapply `ui-rules`.* Brass and mahogany theme roles (`plate_bg`,
  `screen_bg`, `brass`, `brass_dim`) with a palette test, `ui_scale` in
  `layout.toml` with Ctrl+-/=/0, status hints, price table with refusal
  reasons. Evidence: none of these exist in master (searched). Master has
  `app/src/ui/…` and `fieldguide.rs` in `sim-lore`, so reapply by hand
  and rerun its tests.
- *Cull cost preview.* `app/src/input/interact.rs:122` previews with
  `1 - exp(-CULL_PER_S)` while the charge at line 368 is per frame.
  Fixed on `ui-rules`, still wrong in master.
- *Field-guide article.* `crates/sim-lore/src/fieldguide.rs:172` yields
  "An of middle size spire" for the size word `mediocris`. Fixed on
  `ui-rules`.

**Step 3, close-view cuts** ([lod-optimization](deprecated/lod-optimization.md),
[close-up-look](deprecated/close-up-look.md))
- Use the old bench method: GPU timestamps, ablations (flat, no bump),
  interleaved repeats, quiet-machine release only for numbers.
- Write the look numbers (contrast, detail energy) into the bench so a
  cut shows up as a number. This is close-up-look step 5.
- Bake ground patterns instead of per-pixel noise (gpu-ports item 2, the
  same as frame-time item 5). Matches the owner's "bake, don't compute".

**Step 4, tick profile** ([timescales](deprecated/timescales.md) §5,
[optimization-plan](deprecated/optimization-plan.md))
- Life cadence 1 → 2 and cryosphere cadence 1 → 2 in
  `crates/sim/data/schedule.toml` (both are 1, unstaggered). Old costs
  (1.7–6 ms per step at the larger sizes) must be remeasured.
- Keep the old rules: say what keeps bits and what breaks them, and
  state drift on several seeds.

**Step T, tuning** ([early-earth](deprecated/early-earth.md),
[timescales](deprecated/timescales.md))
- Phases 0–1: planet age, a brightening Sun (`solar_constant` is a fixed
  1361 at `crates/sim/src/climate/mod.rs:250`), radiogenic heat tied to
  the interior's decay, absolute carbon calibration (`geochem.rs` still
  calibrates after 20 plate steps), seafloor weathering, CH4 as a stock,
  an outgoing-radiation limit. Inference, not measured: the fixed Sun and
  decaying vigor probably explain the cooling and freeze-out the old
  timescales run saw. This keeps the owner's rule of feedbacks over
  set-points.
- Cadence at most τ/5 for the carbon loop (timescales Q13).
- Rock-fertility CO2 re-tune (M2), a third sandy share in the coast mix
  (M3), an Earth-today cold check (M4). These are the old nutrient and
  tuning follow-ups, still open.

**Steps G2 and W** ([rock-to-ground](deprecated/rock-to-ground.md),
[globe-surface-texture](deprecated/globe-surface-texture.md))
- Till and outwash grain words and colours for the glacial record.
- Peat: replace the climate-only guess at `crates/sim/src/ground.rs:206`
  with the wetland result.
- Port-plan decision 14 already notes there is no rock-dependent
  weathering, peat carbon or wetland methane yet.

### Step 8, procedural producers (small first version)

Keep from [procedural-3d-organisms](deprecated/procedural-3d-organisms.md):
one shared body blueprint, named anchors, per-vertex motion attributes
in the planned format, an engraved turntable for judging, and a test
that every frame and mark has a form. Keep from
[procedural-vegetation](deprecated/procedural-vegetation.md) Part A,
already built (`crates/sim-lore/src/look.rs`, `stand.rs`,
`habitus.toml`), which the life-roles spec reuses in `OrderLook`.

Mapping the roadmap's three forms onto code: mat is the `cushion` frame
(or a bake `sheet` cover channel, not a mesh); tuft is `grass` or
`rosette`; branching stalk is `branching`, `conifer` or `column`.
`FRAMES` has 29 entries, nine of them producers (`crates/sim/src/bodies.rs:65`).

*Prerequisites*, short list:
L1-4 boulder and instance placement, the `BodyProvider`/`BodyMesh`
interface from the life-roles spec, the blueprint pulled out of the
private `Sketch`/`Ctx` in `app/src/…/plate.rs`, a mesher in a headless
crate, heights from the limit surface and TileCtx (not the old patch
delta), and the `roles.toml` budgets (the old "400k triangles, 0.5 ms"
figures are dead).

### Later

- **Layer 5 (light and sky):** light phases 1–2 and 4–7 (phase 1 reads
  the `horizon_grid` defined in [microclimate-spec](microclimate-spec.md));
  river ribbons (phase 3; `app/src/render/rivers.rs` still draws gizmo
  lines); aurora, first as viewer-only knobs, with the magnetism stock
  as a later box model.
- **Marks (M4, layer 5):** impacts steps 2 (melt crack tile), 3 (sky
  flash), 4 (dust pall on wind), 6 (remove the brush ring and plume
  pulse). Also `CRATER_RATIO` and `player_effects` removal as in
  [marks-spec](marks-spec.md) §3.2.
- **Layer 2:** tectonic-landforms Part A (replace
  `BoundaryProxy`/`DeformationSource` in `crates/sim/src/landforms.rs`),
  A4, C1 feedback, D, strike-slip; fractal-LOD phases 3–5 (no
  `LandformRecord` exists).
- **Layer 4:** genesis and early-earth later phases; procedural-evolution
  phases 2–4 (no `anatomy.toml` yet); the rest of the 3D organisms plan
  (P1–P4, with part-graph unification).
- **L1-6 / layer 1 tail:** vegetation D and E (motion, disturbance,
  succession).
- **Layer ends:** further crate splits (`sim-life`, `sim-surface`,
  `sim-physics`).

### Needs rework

- Vegetation B and C: hooked to the patch; move to leaves and TileCtx.
- Tectonic-landforms B2 and C2 (sub-tile faults, karst in the patch):
  move to `sim-detail`. `patch/{faults,karst,shear}.rs` are salvaged
  in layer1-plan step 9 before deletion.
- Light phase 1 horizon bake: patch based; use `horizon_grid`.
- gpu-ports item 3 (near-field GPU mesh) and fractal-LOD phase 6.
- 3D organisms plan: base on `OrderLook` and the life-roles spec's
  `BodyProvider`; respect the layer 1 swap test (`FigureBodies` replaced
  by `ProceduralBodies`).

### Done (with evidence)

- Data tables A–I: `strata`, `roots`, `milestones`, `biospheres`,
  `palette`, `traits`, `capabilities`, `bodies`, `materials`, `scenes`,
  `marks`, `roles` all exist in `crates/sim/data/` or `app/assets/`.
- Life expansion; procedural-evolution phase 1.
- Rock-to-ground 1–5, 7 and 6's colour, leaching and naming
  (`crates/sim/src/ground.rs` has laterite, podzol, gley and
  `describe()`).
- Pace per era (`app/assets/pace.toml`, with `max_delay_s = 3.0`) and the
  tendencies scheduler (`schedule.toml`) replace timescales T2, T6, T8.
  The lifeless-world O2 bug is fixed
  (`scenarios/generated-lifeless/scenario.toml` sets `planet.o2 = 0`).
- Lod-optimization 0, 1, 2; `frame-time` merged; ice-opt content merged
  under new hashes (`f53fe7c`, `894e03c`).
- Crate split: `sim-core`, `sim-lore`, `sim-space`, `sim-detail`.
- `vent_weight` fix from `ui-rules` is in `rules/life.luau:145`.

### Drop

- Patch overlay, bigger patch (V3), the interim patch coast fixes: the
  patch is retired ([retire-the-patch decision](replan-human-scale.md),
  owner 2026-12-11).
- Timescales T11 (cadence tightening): moot with tendencies and
  staggering.
- Optimization-plan "GPU patch preview erosion".
- Blue-noise Delaunay points from [growth-directions](growth-directions.md)
  §8b: the replan's adaptive samples win.
- gpu-ports 2 and 3 as stated (no near field any more); item 2's idea
  survives in step 3 as "bake ground patterns".

### Owner decisions

See §6.

## 4. Genesis review findings still standing

From [genesis](deprecated/genesis.md): `vent_survival` and
`microbe_survival` are still flat numbers (`evolution/shocks.rs`,
`impacts.rs`); `Evolution::divergence` is at `taxonomy.rs:292`;
`rules/actions.luau:13-14` uses `sqrt(lead/0.1)` while the prose says 1/lead
(reconcile before layer 4). The origin decisions (about 150 Myr, no
seeding, one origin unless sterilized) are in the owner's notes and
unchanged.

## 5. Proposed roadmap edits (proposals only; `roadmap.md` untouched)

1. Housekeeping: replace "U1 (UI style, in progress)" with "reapply
   `ui-rules` by hand (seven commits, tests included)".
2. Plans table: "Close-view frame time: plan only (bench prototypes on
   `0.2`)" is stale; `frame-time` is merged.
3. Step T: add "early-earth phases 0–1 first (see this page), then knobs;
   carbon cadence at most τ/5".
4. Step 4: name life and cryosphere cadence 1 → 2 as the candidates, with
   drift on several seeds.
5. Step 3: add "write look numbers into the bench".
6. Step 8: list the prerequisites (below) so they are checked before it
   starts, and say mat is a bake cover, not a mesh.
7. Layer 5 row: add impacts steps 2, 3, 4, 6, light 1–2 and 4–7, river
   ribbons, aurora knobs.
8. Layer 2 row: add tectonic Part A, fractal-LOD landform record.
9. Link this page from the deprecated section header so later sessions
   find it.

## 6. Questions for the owner

1. **Early-earth phases 0–1 inside T, before knobs?** Default: yes.
2. **Cadence 2 for life and cryosphere?** Default: yes if drift on
   several seeds is within noise; else keep cryosphere at 1.
3. **Where does the body mesher and blueprint live?** Default: a plain
   `BodyBlueprint` struct and the mesher in `sim-detail` (headless),
   filled by `sim-lore`, which keeps the crate order
   `sim-lore → sim → sim-detail`.
4. **First three producer forms: tuft, branching stalk and cushion, with
   mats staying bake cover?** Default: yes.
5. **Reapply the brass theme as is?** Default: yes; its worklog lists
   unfinished checks (tree clade labels with `UiScale`, other windows
   without the case border).
6. **Aurora placement.** Default: layer 5, knobs only, no air layers.
7. **Genesis weights.** Default: the G1–G4 defaults in genesis.md.
8. **Unmerged branches.** `ground-clip-fix` (commits `8a15d44`,
   `0f84986`) awaits step 2; `wip-docs-2026-12-18` was not inspected.
   Default: leave both to their owners.

## 7. Contradictions and stale claims in live docs

- [layer1-plan](layer1-plan.md) status line: "Nothing here is built",
  yet L1-1 and L1-2 are done.
- [replan-human-scale](replan-human-scale.md): layer 4 lists procedural
  3D organisms and vegetation B–E; the roadmap now pulls a small
  producer version before L1-5..9. It also says the old queue is reviewed
  "after layers 0–1"; this page is that review.
- [growth-directions](growth-directions.md): says snapshot FORMAT 23
  (now 42, `crates/sim/src/snapshot.rs:40`) and fixed icospheres at level 6.
- [roadmap](roadmap.md): the frame-time and U1 rows above are stale.
- `crates/sim-detail` `roles.toml` header still says "DRAFT: not read
  yet", but `tables/roles.rs` parses and validates it. Nothing draws from
  it yet.
- Hand-synced copy against the CLAUDE.md rule: `rules/credits.luau`
  lists 23 milestone bonuses while `milestones.toml` has 38 rows; 15
  fall back to a default of 50. `ui-rules` adds the sync test.

## 8. What was not checked

Five specs were only skimmed (band0, band1, marks, microclimate; pace was
grepped), as was DESIGN.md. The CO2 freeze-out cause is inference. Whether
`World::coast` is `serde(skip)` was not confirmed. No code was run.
