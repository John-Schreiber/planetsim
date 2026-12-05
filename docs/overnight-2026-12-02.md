# Overnight and daytime work, 2026-12-02 (planetsim-24)

> **Now (2026-12-05):** Archived: a report from one night. Its decisions are settled or listed in the roadmap. See the [roadmap](roadmap.md) for order and open decisions.

## Start here

**State.** Item 1 (impacts kill life) is on master (1168d3d). Patches
01–21 are committed together on `interact` as 084655b (signed, with you
present). All sim tests pass, determinism included. The latest playable
build is `play/planetsim-interact-day-18.exe` (before patches 19–21).

**On master.** planetsim-37 fast-forwarded master to 3f5a43e, so master
has patch 18's refuges (without them, item 1 let the default bombardment
wipe out many-celled life on some seeds for good).

**Performance at 084655b** (release, `examples/profile`, modern start;
`examples/patch_bench`):

| | ms/step | biggest parts |
|---|---|---|
| level 6 (41k cells) | 25.7 | climate 15.9 (gyres 4.0, energy 2.5), life 4.8 |
| level 7 (164k cells) | 64.2 | climate 35.5, life 8.7, surface 7.6, routing 7.1 |
| focus patch 256² | 4.4 | route 1.6 (fill 1.2), slopes 1.2, incise 0.8 |

Unchanged from this morning (level 6 was 24–27, the patch 4.2). Climate is
still about 60 % of a step; `numerics.gyre_every=3` takes ~10 % off.

**Next steps** (recommended order; DESIGN.md "Suggested order" has the
full list):
1. Your decisions below (gyre_every, patch defaults, primordial
   greenhouse, the cold Earth today) and DESIGN.md's open decisions
   (default-world cooling, coast mix).
2. A fresh playable build in `play/` (day-18 predates patches 19–21).
3. Rules in Luau with credits and first actions (DESIGN 11): the game
   loop; the largest piece still missing.
4. Earth-today calibration (8), then the Shore habitat (9) and nutrient
   cycles (2).
5. Units as types (17a step 2).
6. LoD tiles and shelf edges, with planetsim-37 (13).
7. Climate speed: it is ~60 % of a step.

**Not committed on purpose:** `scenarios/earth-*` (10 MB of GeoTIFFs,
rebuilt with `cargo run --release -p sim --example earth_import --
--preset bare|today|primordial`) and `docs/patches/` (the same work as
cumulative diffs, kept only as a backup; safe to delete).

**Decisions waiting for you:**
1. O2 is calibrated to Earth today (done as you asked); Earth today still
   runs about 5 °C cold even with its biosphere (item 4 and 02).
2. Climate speed: turn on `numerics.gyre_every` (17), and consider fewer
   moisture iterations or climate every 2 steps (10).
3. Focus-patch defaults: 51 km at 200 m, a 6 Myr spin-up, triggered below
   ~95 km after 1.5 s (08).
4. Primordial Earth: 0.3 bar CO2 and 10 mbar methane so it doesn't start as
   a snowball (02), plus an odd temperature jump while settling, worth a
   look.

**Things to try in the build:** zoom in and hold still over land (focus
patch); Tab twice for the clade tree, then hover and click; click a place,
then a species, for its field guide; F3 for the Earth scenarios; I for a
10 km impact (watch the event log).

---

Work on branch `interact`, one commit per item. Batches go to master by
fast-forward when they are green.

## 1. Impacts hit life directly: done

Big strikes now kill life outright, in `Evolution::impact`, called where
craters are dug. Before this, an impact's only toll on life was its effect
on the 100 kyr climate, which is (correctly) nearly nothing.

- **Near the strike:** 98 % of life dies out to 4 crater radii (fireball,
  ejecta blanket), tapering to the edge.
- **Worldwide:** the die-off grows with impact energy,
  `1 − exp(−(D / 12 km)³)`: about 7 % for a 5 km body, 44 % for a 10 km
  (Chicxulub-class) one, near-total above 30 km.
- **Who survives:** vent chemotrophs are 90 % spared and single-celled life
  60 %; complex life takes the full hit.
- **Event log:** strikes that cost at least 10 % of all life are logged
  ("a 23 km asteroid struck: 60 % of all life lost"). A large enough loss
  ends the era through the existing mass-extinction rule.
- **Knobs:** `life.impact_local_kill`, `life.impact_local_radii`,
  `life.impact_extinction_size`, `life.impact_vent_survival`,
  `life.impact_microbe_survival`. Snapshot `FORMAT` is now 10, so older saves
  won't load.
- **Tests:** `tests/shocks.rs` checks that a 50 km strike leaves less than
  5 % of complex life while microbes ride it out, that a 5 km strike costs
  less than 15 %, and that ground zero is emptied. The climate shock bounds
  still hold.

Check run: `life` example, level 5, seed 1, 400 Myr, default bombardment
(0.1 bodies ≥ 5 km per Myr):

| | mass extinctions | biomass at 400 Myr | land | O2 bar |
|---|---|---|---|---|
| with impact kills | 2 (67 and 130 Myr) | 0.84 | 0.35 | 0.25 |
| without | 0 | 0.86 | 0.40 | 0.27 |

Life recovers each time, and two mass extinctions in 400 Myr is close to
Earth's rate (five big ones in 540 Myr).

## 2. Thermostat audit: findings, no change kept

I looked for "relax toward a computed target" rules in `world.rs`,
`geochem.rs`, `climate.rs` and `evolution.rs`:

| Rule | Verdict |
|---|---|
| Carbon cycle | Fixed earlier (stock and fluxes, 53e0e3e). |
| Sea level | A solve from the conserved ocean water stock. Physical. |
| Isostasy | Relaxes on the mantle's viscous timescale. Physical. |
| Climate precipitation and SST "relaxation" | Damping within the climate iteration, not set points. |
| CH4 | Set to balance each update. Right at 100 kyr steps (methane lives about 10 years). |
| **O2** | The one candidate; see below. |

O2 relaxes toward `o2_bar_per_biomass × oxygenic + o2_per_coal × coal`
with a fixed 4 Myr residence. That is mathematically a stock with a
constant-rate sink, so it can't blow up the way the old carbon rule did. What
isn't endogenous is the sink: it ignores the planet. I tried making it physical,
with half from reduced volcanic gases (following outgassing) and half from
oxidative weathering of exposed reduced rock (following erosion: runoff and
relief), calibrated so the starting planet behaves as before.

It works mechanically, but the starting planet is a poor reference: its
mountains roughly double in height over the first few hundred Myr (peak
relief 2.5 → 4.9 km), so erosion rises and O2 settles about 30 % lower
(0.25 → 0.17 bar at 400 Myr, seed 1, level 5). Keeping it means choosing a
reference state and retuning O2, which is a calibration decision, so I
reverted it. **For you:** should O2's sinks follow volcanism and erosion?
If yes, against what reference: Earth today, or a planet averaged over its
first 100–200 Myr? The change itself is small, about 40 lines.

## 4. Earth-today drift: measured and largely explained (no retuning)

I built the scenario with the repo's own pipeline (`earth_import`: ETOPO
2022 at 1/12°, PB2002 plates, level 6) into the worktree's gitignored
`data/` and `scenarios/`, then ran `scenario load`:

| run | settle (100 kyr) | later | sea level at settle |
|---|---|---|---|
| as built (no life, bare land albedo 0.36) | 11.85 → 8.91 °C | 7.93 °C at 5 Myr, CO2 466 ppm, sea −138 m | −66.6 m |
| (a) bare land at vegetated albedo 0.30 | **15.26** → 14.74 °C | 12.98 °C at 1 Myr | −66.6 m |
| (b) modern biosphere at start | 11.85 → 9.93 °C | 9.84 °C at 1 Myr | −66.6 m |

Findings:

1. **Most of the cold is the missing plants.** The scenario is lifeless, so
   its continents have bare-rock albedo. Given vegetated albedo it starts at
   15.3 °C, about Earth's real value. Run (b) grows plants only after the
   first climate update, so it starts as cold as the bare planet.
2. **The −66.6 m settling drop is not ice.** It is identical at 9 °C and
   15 °C, so it comes from isostatic settling of the basins (elevation moves
   290 m RMS during settling), not from growing ice sheets.
3. **A slower cooling remains:** about −1.8 °C per Myr in run (a), with peaks
   eroding (5489 → 5186 m). That is the part left for calibration.
4. The new carbon cycle behaves as intended here: CO2 rises as the planet
   cools (weathering slows), with no spikes.

**For you:** should the Earth-today scenario start vegetated (a
present-day biosphere, or at least vegetated albedo on land), and should
settling keep sea level fixed by adjusting ocean volume? Both are
scenario-definition choices, so I left them alone.

## Daytime work (patches, since commits need you)

Each finished item is saved as a cumulative diff against HEAD in
`docs/patches/`, numbered in order: patch NN contains everything up to and
including item NN. To commit them as separate commits tonight, in the
`interact` worktree: `git stash push -m day` (or keep the tree), then for each
patch in order run `git apply` on the difference, or simply commit the final
tree with one message per item using `git add -p`. The messages are below.

**01 Units and the 10 km impact** (`01-units-and-10km-impact.patch`). All sim
tests pass.

> Units: CO2 and methane are partial pressures (µbar); displays show true ppm
>
> co2_ppm/ch4_ppm held partial pressures in µbar (they add to surface
> pressure in bar), so the names were wrong. Renamed to co2_ubar/ch4_ubar
> (and the reference levels); ClimateParams::co2_ppm()/ch4_ppm() give the
> mixing ratio (partial over total pressure), used everywhere a value is
> shown as ppm: HUD, forecast fan, chronicle and telemetry JSON, examples.
> Knob keys unchanged; postcard stores fields by position, so saves are
> unaffected. I key and the impact/comet tools: 10 km (Chicxulub-class)
> instead of 50 km, which now ends complex life.

**02 Earth scenarios and Earth-calibrated O2** (`02-earth-scenarios-and-o2.patch`,
cumulative). All sim tests pass.

> Earth scenarios (today, primordial, bare); O2 sinks follow volcanism and erosion, calibrated to Earth
>
> earth_import --preset bare|today|primordial. "Earth today" starts with
> a modern biosphere; "Primordial Earth" puts today's map under ~3.8 Ga
> conditions (75 % Sun, 14 h day, 0.3 bar CO2, 10 mbar CH4, no O2, vent
> microbes). Oxygen is now a stock whose sink follows reduced volcanic gases
> (outgassing) and erosion of fresh rock (runoff and relief per m² of planet)
> relative to Earth today (surface.erosion_reference = 0.088, measured on
> earth-today), split by life.o2_volcanic_share. O2 production per oxygenic
> biomass raised 0.5 -> 0.6 so Earth today holds about 0.21 bar. The scenario
> example reports O2, erosion (x Earth) and outgassing. Snapshot FORMAT 11.

Results:
- **Earth today** (living, level 6): 9.9 °C, O2 0.21 → 0.19 bar over 6 Myr,
  erosion 1.00–1.03× Earth. It is still about 5 °C colder than Earth (plant
  cover on the modern start doesn't reach the vegetated-albedo test's 15 °C);
  a calibration item.
- **Primordial Earth** settles near freezing (−2 °C) and warms to 9 °C
  within 1 Myr as CO2 builds. With Archean-typical values (0.05 bar CO2) it
  settles into a snowball (−39 °C), and the carbon stock then builds CO2
  toward a thaw: the real snowball escape emerging on its own. Odd: the
  climate before settling reads 15–60 °C and the settle step drops it
  steeply. Worth a look (warm/frozen bistability during settling).
- **Generated default planet** (seed 1, 400 Myr): O2 runs a little below
  Earth's because it erodes more; life does fine.

The scenarios live in the worktree's `scenarios/` (built from the gitignored
`data/`); F3 in the app cycles through them.

**03 Focus patch, phase 1** (`03-patch-module.patch`, cumulative; new files
are marked intent-to-add so they appear in the diff).

> Focus patch, phase 1: the canyon model moves into sim::patch
>
> crates/sim/src/patch/{geology,grid,landscape}.rs hold the rocks, the grid
> and routing, and the Patch with its step (constants now PatchParams).
> examples/canyon.rs is a thin driver; its output is identical to the
> prototype (checked side by side at 128² for 2 Myr). Routing builds its
> receivers in parallel and its receivers-before-donors order from the
> receivers, with Barnes' Priority-Flood+ε fill. tests/patch.rs checks exact
> repeats and the canyon's depth and width band. examples/patch_bench.rs
> times each phase.

Speed: 256² at 9.4 ms per step (was 9.7). Routing is 70 % of it, and within
routing the fill's binary heap is 4.6 ms. A radix heap was twice as slow.
The remaining lever from the plan is **rerouting every few steps** (or
only after large changes). That changes results slightly, so I'd like your
OK before making it the default. Phase 2 (`PatchInputs::from_world`) is next
on this track.

**04 Lore UI, and a faster canyon** (`04-lore-ui-and-canyon-speed.patch`,
cumulative). Play build: `play/planetsim-interact-day-04-lore.exe`.

> Lore on screen: field-guide cards with specimen plates, milestone track, era
>
> Clicking a species in the inspect panel opens its field-guide card: the
> engraved plate (Evolution::plate) beside name, taxonomy, appearance,
> range, ecology, history, etymology and Latin diagnosis
> (Evolution::field_guide), built on the sim thread on request; Esc closes
> it. A milestone strip under the time bar shows the count, the latest
> four reached (when, by whom) and "?" slots ahead. The time bar names the
> era. Panels use Bevy 0.20 picking (Hovered, PointerClick), and a click
> on a panel no longer also picks the globe behind it.
>
> Focus patch: reroute every 4 steps (PatchParams::reroute_every): 256² at
> 4.2 ms per step, was 9.7 (the canyon differs a little in detail; you OK'd
> that).

Checked on screen (demo screenshots): the card shows *Solirhiza sulcata*
with its plate and full entry. **Frame rate:** for a while this morning every
build, including yesterday's 60 fps one, ran at a steady 13 fps (77 ms
frames). That was Windows throttling the window while the display was
asleep, not a regression: once the display woke, the same build ran at
60 fps. A keep-awake process (`SetThreadExecutionState`, display
required) now holds the display on for 16 hours, so unattended
measurements are valid again.

**05 Tree of life answers the pointer** (`05-tree-hover.patch`).

> Tree of life: hover names a lineage and its dates, click opens its field guide
>
> tree::draw returns its rows (node, name, born, died) with the image; the
> app hit-tests the pointer over the tree panel (Tab), shows a tooltip
> ("Solirhiza sulcata   since 0.0 Myr, alive (click: field guide)") and
> opens the card on click. Extinct lineages show their span.

Not checked on screen: the demo script can't move a mouse. Please try it:
Tab, then hover and click a row.

**06 Milestone odds** (`06-milestone-odds.patch`). Play build:
`play/planetsim-interact-day-06-tree-odds.exe`.

> Milestone strip: the likeliest milestones ahead with the forecast's odds
>
> The strip shows up to three unreached milestones that some forecast
> branch reaches, with the share of futures and the median wait ("first
> fliers? 100 % · ~7 Myr"), then "?" slots.

At 1280×720 the strip wraps to three rows; at 4K it fits on one.

**07 Focus patch, phase 2: cut from the world** (`07-patch-from-world.patch`).
All sim tests pass.

> Focus patch, phase 2: Patch::from_world
>
> A patch is cut from any place on a World: an n × n tangent-plane grid
> around a centre, with heights (relative to sea level), runoff and uplift
> (the isostatic share of crustal thickening) interpolated from the global
> cells, plus fine relief from noise. Sea cells are base cells. The main
> river is the global flow through the centre cell: it enters at the edge
> facing that cell's largest upstream neighbour, with its discharge, and
> leaves toward the cell it drains to. The model now takes per-cell uplift
> and runoff, several outlets and inflows, and a rock frame that rises per
> cell; the test plateau runs through the same path and keeps its band.
> `canyon -- world` cuts one at a planet's biggest river.
> tests/patch.rs: a river enters, water leaves, and runs repeat exactly.

Next on this track: phase 3, a patch thread in the app, started when the
camera stays low over one place, spinning up the patch and showing it
(phase 4). Both touch the shared render path.

**08 The focus patch in the viewer** (`08-focus-patch-in-viewer.patch`).
Play build: `play/planetsim-interact-day-08-focus-patch.exe`.

> Focus patch in the viewer: zoom in and stay, and a local landscape carves itself
>
> app/src/patchview.rs: when the camera stays below ~95 km over a place
> for 1.5 s, the sim thread cuts a 256² patch at 200 m (51 km) there
> (Patch::from_world) and hands it to a patch thread, which spins it up
> for 6 Myr as fast as it runs (~12 s), then steps it at 0.05 Myr/s,
> publishing heights and colours 2.5 times a second. The viewer draws it
> as its own unlit mesh at the globe's relief scale, with rock colours by
> the surface layer and a baked north-west hillshade, water blue, skirts
> down to sea level, and heights shifted so the edges keep their starting
> level. The globe's fragment shader leaves the patch's square to it (a new
> `focus` vec4 at the end of the globe uniform, in all three copies). The
> tool panel shows "local landscape N Myr". Zooming out or opening the map
> drops it.

Checked on screen (demo, seed 1, 17°N 62°E): an escarpment cut through
the layered plateau appears in the middle of the view. Rough edges: a dark
sliver past the far edge, the test plateau's rock everywhere (the derived
columns per place are next), pale limestone beside the globe's greens, and
a new patch each time you settle over a new place (nothing is cached).

**09 Rock and plants per place** (`09-patch-rock-and-plants.patch`). Play
build: `play/planetsim-interact-day-09-patch-rock.exe`.

> Focus patch: rock derived from the place; plant cover from the world
>
> patch::Setting (Platform, Orogen, Volcanic) picked by setting_at from
> the centre cell: volcanic on ocean crust or near a mantle plume, a
> mountain belt at converging boundaries or on crust over 45 km, otherwise
> a platform with the canyon plateau's strata. Orogens are folded schist
> and quartzite bands with granite plutons; volcanic ground is stacked
> basalt flows over granite. Patches carry the world's plant cover per
> cell; the viewer tints gentle ground with the globe's own colour for that
> cell and leaves cliffs bare. The tool panel names the setting.

**10 Faster steps: coasts on a schedule** (`10-coast-schedule.patch`). All sim
tests pass, determinism included.

> Coasts are classified every 5th climate update, and never in forecasts
>
> Profiling (examples/profile.rs, level 6, modern start) showed most of the
> "life" phase was the coast classifier (9–10 ms of 11), run every step.
> Coasts are only drawn and never fed back (and aren't saved), so they now
> update every 5th climate update, and forecast branches skip them. Step:
> 35 → 27 ms; the dynamics are unchanged.

Where the rest of a level-6 step goes (27 ms): climate 17 (gyres 4.3,
energy balance 2.4, moisture 2.0, ocean 1.8, vegetation and dust 1.3,
moving fields between the coarse and fine meshes about 4), life 5
(evolution 3–4), surface 1.8, routing 1.9. **For you:** any further cut in
climate changes the model:
- solve the gyres every 2–3 climate updates (warm-started; currents move slowly);
- fewer moisture iterations per step (12 now, warm-started);
- climate every 2 steps.
Any of these would take a step to about 18–20 ms. I'd start with the
gyres. **GPU:** the render thread runs well under its frame budget, so
there is headroom, but moving the climate to compute shaders is a
multi-day port, with determinism to re-prove across GPUs (float results
differ by vendor). I'd only do it once the CPU options above are used up.

**11 Clade view of the tree, and a tree panel that updates**
(`11-clade-tree.patch`). Play build: `play/planetsim-interact-day-11-clades.exe`.

> Tree of life: clade-width view (Tab cycles off/lineages/clades); the panel no longer waits for playback
>
> tree::draw_clades draws one band per order, its width over time the
> number of its lineages alive then, as palaeontologists draw clades
> (eras shaded, mass extinctions in red). Clicking a band opens the order
> into its families, and clicking a family closes it again. Hovering names
> the band, its rank, lineages alive and ever, age and etymology. Tab
> cycles off → lineage rows → clades.
>
> Bug fix: the tree image travelled with the terrain frames, which the
> smoother only forwards as playback time reaches them. Zoomed in, game
> time crawls, so the tree never showed; otherwise it lagged a playback
> period. Now the sim thread hands the image and its layout straight to
> the panel (lore::TREE), like the inspect panel.

**12 Clade labels and colours** (`12-clade-labels.patch`). Play build:
`play/planetsim-interact-day-12-clade-labels.exe`.

> Clade view: names on the bands, hues muted toward the panel palette
>
> Bands at least 12 px tall carry their name as text over the image,
> rebuilt only when the labelled bands change.

**13 Phase-3 traits: warm blood, eyes, societies, speech**
(`13-phase3-traits.patch`). All sim tests pass. Play build:
`play/planetsim-interact-day-13-traits.exe`. Snapshot FORMAT 12.

> Life: warm blood, eyes, societies and language join the trait table
>
> Four innovations (23 now), each a data row with its own effect in
> capacity(): warm blood (many cells and respiration; pushed by cold, ice
> and crowding; widens both sides of the thermal niche,
> life.endotherm_tolerance; costly upkeep), eyes (many cells; pushed by
> predation; hunters gain, life.vision_hunt, prey are caught less,
> life.vision_defense), societies (pushed by predation and crowding;
> life.social_gain) and language (tool use and societies; the rarest step;
> life.culture_gain plus niche construction). Milestones "first
> warm-blooded life", "first eyes", "first societies", "first speech"; the
> field guide names the features. One test relied on a coin flip between
> two equally losable traits and now accepts either.

Seen in 300–600 Myr runs (level 5): eyes and societies evolve early and
repeatedly on every seed. Warm blood and tool use evolve on seed 2 (37 and
53 Myr) but are locked on seeds 1 and 3 (each world locks ~10 % of
innovations at random, by design). Speech hasn't appeared yet in a run;
it needs tool use and societies in one lineage. **14 Body size** (`14-body-size.patch`). All sim tests pass. Play build:
`play/planetsim-interact-day-14-body-size.exe`. Snapshot FORMAT 13.

> Life: a body-size axis, capped by oxygen
>
> Each lineage has a typical adult mass (log10 kg): microbes start at
> 10⁻¹² kg, the modern start's many-celled founders at 100 g. Size drifts
> at each split (life.size_drift) with a slight upward trend (Cope's rule,
> life.size_trend), from a hash of the tree node, so the evolution's random
> stream is untouched. Single cells stay under 1 µg; gaining many cells
> lifts a lineage to at least 10 µg. Many-celled bodies above the size
> oxygen supports lose capacity (1 t at 0.21 bar, scaling with O2:
> life.size_cap, life.size_o2_slope), so high-oxygen eras allow giants.
> In impact die-offs, bodies over 1 kg fare worse
> (life.impact_size_exponent). The field guide gives adults' mass; the
> life example lists sizes.

**15 Size in names, eyes on plates** (`15-size-names-and-eyes.patch`). All
sim tests pass.

> Names use real body size; plates draw eyes
>
> The epithet's Size group now reads the body-size axis (tiny to giant
> across 10⁻⁸–10⁵ kg; single cells small), and a lineage much bigger or
> smaller than its parent is likelier to be named for it (Pelagia major,
> Riabacter pumilus). Animals with eyes get an inked eye with a large
> pupil on their plates. The plates example picks an eyed lineage first.

Not yet: size in competition and speciation rates (big lineages split
more slowly and need more range), and eye spots on eyed producers (their
plates are branching plants with no head to put an eye on).

**16 Focus patch polish** (`16-patch-polish.patch`). Play build:
`play/planetsim-interact-day-16.exe` (everything above).

> Focus patch: only on the terrain view; double-sided; lighter skirts
>
> Other layers colour the ground by data the patch doesn't carry, so it
> (and the globe's hole for it) shows only on Terrain. The patch is drawn
> double-sided, so the far skirt still hides the hole when seen from
> behind; skirts are 80 % of the edge colour rather than 50 %.

Clippy over the sim crate: no platform-maths (disallowed) warnings from
today's code.

**17 An opt-in speed knob for the gyres** (`17-gyre-every-knob.patch`).
Snapshot FORMAT 14.

> numerics.gyre_every: solve ocean gyres every N climate updates (default 1)
>
> Between solves the last currents stand; a counter saved with the
> climate keeps loaded games on the same schedule. The profile example
> takes key=value knob overrides. At level 6, gyre_every=3 cuts the gyres
> from 3.9 to 1.4 ms per step (about 10 % of a step). The default is
> unchanged, so nothing behaves differently until you set it.

**18 Size in speciation, and refuges from impacts**
(`18-size-speciation-and-refuges.patch`). All sim tests pass. Snapshot
FORMAT 15.

> Life: big bodies speciate slowly; small ones survive impacts
>
> Speciation of bodies over 1 kg slows by 10^(−¼ · log10 kg)
> (generation time ∝ mass^¼; life.size_speciation_exponent). Body size
> now follows the body plan however it was gained or lost (at least 10 µg
> with many cells, at most 1 µg as a single cell), enforced each step,
> which fixes many-celled lineages left at microbe size by transfer.
>
> Fix to item 1: on seed 1 the default bombardment (a 23 km and a 29 km
> strike in the first 130 Myr) wiped out all many-celled life for good,
> because every many-celled lineage took the full global kill. Now small
> many-celled bodies find refuges: survival rises from none at 1 kg to
> microbes' odds at 10 µg, and burrowers and lineages with spores or seeds
> shelter like microbes (as after the end-Cretaceous impact). At 300 Myr
> seed 1 now has 115 many-celled lineages, and seed 2 has 142 (10 µg to
> 1.6 kg, median about 50 g).

**19 Lint** (`19-lint.patch`): clippy-clean for today's app files (the
usual Bevy `too_many_arguments` / `type_complexity` allows on systems).

**20 Eye spots on eyed producers' plates** (`20-producer-eye-spots.patch`):
five inked eye spots in the crown (checked on *Glaucophyton repens*, seed 2,
25 Myr); animals and producers share one `eye()` mark. Sim tests pass.

**21 Focus patches kept by place** (`21-patch-cache.patch`): the patch
thread keeps the last 4 patches; a new focus within 0.6 of a kept patch's
half-width resumes it (with today's plant colour) instead of spinning up a
fresh one. App only; `cargo clippy -p app` is clean, sim untouched since 20.
Not yet tried in the running app.

**Left alone on purpose:** the stair-stepped shelf edges at ~400 km (the
fix is smoothing in the shared vertex path, planetsim-37's, or LoD tiles)
and CDLOD tiles themselves (a rewrite of the render path; better done with
the path's owner around).

## Commits (resolved)

Signing goes through 1Password's SSH agent (`op-ssh-sign`), which refused
while you were away; nothing bypassed it. With you back, item 1 went in as
1168d3d and patches 01–21 as 084655b.

## 3. Units pass: not started

The rename is mapped out and safe in principle. `co2_ppm` → a µbar
partial-pressure name across 12 files; postcard stores fields by position,
so no FORMAT bump; the knob key `planet.co2` stays. Displays labelled
"ppm" should show the true mixing ratio, partial pressure ÷ total pressure.
I didn't start it, because with commits blocked it would tangle with the
staged item 1 in the same files (`world.rs`, `knobs.rs`, `shocks.rs`), and I
can't create a second worktree from inside this one. It's next once item 1
is committed.

## Still queued

The other thread's open items: stair-stepped continental-shelf edges seen
from ~400 km, and the phase-3 advanced lifeforms.

## Playable build

`play/planetsim-interact-cd19983-dirty-impactlife.exe` includes item 1
(impacts kill life), built from the uncommitted tree.

## When you're back

1. Unlock 1Password, then in `.claude/worktrees/interact` run
   `git commit` (item 1 is staged; its message is in item 1 above).
2. Ask any session in the main checkout to run `git merge --ff-only interact`.
3. Answer the three questions: the I key's size, O2's sinks and reference
   state, and the Earth scenario's start.

**For you to decide:** the I key's 50 km strike now wipes out nearly all
complex life, which is realistic for a body five times Chicxulub's size. Keep
it as the big red button, or make I a 10 km strike and keep 50 km for
Shift or a tool size?
