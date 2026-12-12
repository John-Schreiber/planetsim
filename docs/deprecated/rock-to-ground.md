# Plan: from rock layers to ground you believe

> **Now (2026-12-05):** Partly done: phases 1–5 and 7 are in master (the "none of it in master yet" below is history). Phase 6 is partly done. Phase 8 waits for tier 1. See the [roadmap](../roadmap.md) for order and open decisions.

Status (2026-12-03): phases 1–5 and 7 are built. Phase 3 is in the viewer,
by planetsim-24, on `interact`; the rest is on branch `rock`, all of it
merged into `interact` (b095e09), none of it in `master` yet. Phases 6 and 8
are open; see "Open work" below. Approved by the owner 2026-12-02. Owner
decisions (2026-12-02):
- Questions 1–3 at the end are answered as proposed.
- Question 4: rock type matters for weathering, switched on by default;
  re-tune the climate defaults rather than hiding it behind a knob at 0.
- Rock albedo feeds the climate (§4a).
- The patch's lit PBR shading waits; it is not part of the current close-up
  shader work.
- The close-up look isn't settled, but keep sheen low: little gloss, glints
  rare and faint (§4a).

It builds on the canyon work
(`docs/rendering-and-lod.md`, "A simulated grand canyon" and "Plan: bringing
the canyon into the game") and comes before that doc's tier 1 layer stacks.

## Built so far (branch `rock`, 2026-12-02 to 03)

Sim side only. The viewer (`app/src/patchview.rs`, `patchtex.rs`) is
planetsim-24's and isn't touched here.

- **Phase 3, colour in the viewer** (planetsim-24, `interact` e2503e1 and
  05c0675): the patch's ground is the globe's colour times the patch's
  local colour (rock at the texel's height, then regolith by its cover)
  over the patch's mean colour, so the patch matches the globe on average.
  Roughness and the material id (salt included) come from
  `Patch::surface`. The lit PBR shading per material waits (owner's
  decision).
- **`Patch::reset_sea`** (88331e1), for the viewer: rebuilds the sea cells
  and outlets from the current heights after the viewer adds its
  near-field detail to a patch cut from the world.

- **Phase 1, material table:** `crates/sim/data/rocks.toml`, with
  composition, erosion, weathering rate, yield, grain and roughness per rock.
  `Composition::colour` derives each colour from the minerals. Every rock
  lands within ΔE 7.2 of its old hand-picked colour (`tests/rocks.rs`, bound
  8). `Rock::props()` now returns `&'static Props`.
- **Phase 2, regolith in the patch** (`Patch::reg`, `Patch::mix`,
  `PatchParams::regolith` and the `soil_*` knobs):
  - soil production, faster on bare rock and slower under cover, with
    limestone dissolving;
  - creep that moves regolith first;
  - slope failures and cliff retreat dropping talus on the lowest neighbour;
  - scree aprons armouring weak slopes against retreat;
  - erodibility blended from rock to regolith by cover thickness.

  Material that falls into a river carrying more than `channel_q`
  (1e7 m³/yr) is taken away; without that, talus choked the main river and
  the test canyon came out 290 m deep instead of ~425 m. The canyon is now
  404 m deep and 2.8 km wide (3.3 km without regolith), because scree slows
  the widening.
- **Read-only API for the viewer:** `Patch::surface(i)` returns base colour
  (sRGB), roughness (≥ 0.5) and a material id: the `Rock` discriminant 0–11,
  or `REGOLITH_ID` (16) + grain (clay 16, sand 17, grit 18, scree 19).
  `Patch::fertility(i)` returns 0–1. The canyon example draws with them and
  writes regolith and fertility maps.
- **Phase 5, river sediment** (`PatchParams::sediment`, `sed_kc`,
  `sed_settle`; `Patch::qs`, `Patch::sed`):
  - each step, rivers pass their load down the drainage, donors first;
  - each cell adds what it cut (regolith and rock, each with its own mix)
    and talus that fell in the step before;
  - each cell drops half of what exceeds `sed_kc` × discharge × slope as
    alluvium, never above the lowest cell draining into it, and passes the
    rest on.

  The budget balances exactly (eroded + fallen in = settled + exported +
  waiting; `tests/patch.rs`). With `sed_kc` = 0.001, about 3% settles on the
  test plateau: strings of alluvium on the canyon floor and at tributary
  mouths. The canyon's depth is unchanged. Two things were tried and
  dropped:
  - filling pits to the brim with the river's load: this turns a big
    river's bed into the drainage fill's ε-tilted flats, which it can barely
    cut, so the bed rose with the uplift;
  - skipping the mix bookkeeping for small loads: it saved nothing.
- **Phase 7, wind and salt** (2026-12-03; `PatchParams::wind`, `wind_ms`,
  `wind_runoff`, `wind_rate`, `wind_hop`, `salt`, `lake_evap`,
  `dry_every`; `Patch::wind`, `Patch::dry`; `RegMix::salt`; `SALT_ID` = 20):
  - **Wind** is a deterministic, continuous take on Werner's slab model.
    - Dry, bare, sandy ground gives up sand, as the cube of the wind speed
      and never more than it has. Ground in a lee (behind a 15° shadow line
      within 1 km upwind) and river beds give up none.
    - Sand hops 150 m downwind, split between the two cells nearest where
      it lands. At each landing a share settles: all of it in a lee, a
      river (it joins the load) or the sea, or before a steep rise; 60% on
      sand; 20% on bare ground; more under plants.
    - The ground it left keeps a coarse lag, which the surface darkens into
      a varnished pavement.
    - It runs as one sweep downwind along the wind's major axis.
    - On a world patch, the wind is the climate's wind at the centre.
  - **Salt:** what weathering dissolves (rock lost × (1 − yield):
    limestone mostly) travels with the water, donors first.
    - Each lake (cells under the filled surface, with one exit) gathers its
      water and salts and evaporates `lake_evap` (1.5 m/yr) over its wet
      area.
    - A lake that can't fill to its brim shrinks onto its lowest cells, so
      its evaporation matches its inflow, and keeps all its salts there: a
      flat white playa. An overflowing lake keeps the evaporated share.
    - Hollows spilling into a big river are flushed. Hollows under 4 cells
      drain into the ground. Both keep none; without those two rules, salt
      crusted the ledges of the canyon walls.
    - Salt shows as material 20, matte (0.7), and makes the ground barren.
  - Both run every `dry_every` (4) steps, over the time since. The test
    canyon's depth is unchanged (525 m at 3 Myr against 529 m without wind).
    Sand gathers along rims and in gullies. The rim plain loses its sand to
    a coarse lag.
  - Tests (`tests/patch.rs`):
    - sand drifts into the lee of a scarp and leaves a lag upwind;
    - an arid closed bowl keeps 100% of its salts on its floor;
    - a humid one sends half on;
    - salts are conserved to 1e-9.
  - Cost at 256²: about 1.1–1.4 ms per step on average, on a busy machine.
    That is ~5 ms on the one step in four that runs it, on the patch's own
    thread. Dune ridges need finer cells or shorter steps than 100 m and
    2000 yr; at this scale wind makes sand sheets and drifts.
- **Phase 4, plants** (2026-12-03; `PatchParams::plants`, `plant_tau`,
  `root_hold`, `root_weather`; `Patch::cover_regional`). `Patch::cover`
  now changes over time:
  - The world's regional cover (`cover_regional`, smooth across the patch)
    is spread by how well each cell suits plants: water gathered from
    upslope, nutrients (phosphorus held by clay, none on salt) and gentle
    slopes. The spread sums back to the regional cover. Then each cell is
    held to what its soil can root, `1 − exp(−reg / 0.15 m)`: bare rock has
    none, and stripped ground stays bare until soil forms again.
  - Cover moves toward that over `plant_tau` (300 yr).
  - Feedbacks: full cover cuts regolith erodibility by `root_hold` (70%)
    and creep by half that, and speeds soil production by `root_weather`
    (50%).
  - The test plateau has no regional cover, so the canyon is unchanged.
  - Tests (`tests/patch.rs`), on the plateau at 0.5 m/yr of runoff and 0.5
    regional cover:
    - the patch keeps 0.50 on average: washes 0.92, uplands 0.36, steep
      ground 0;
    - roots keep 1.64 m of soil against 1.40 m without;
    - shock probe: after the soil and plants are stripped, cover is 0.02
      after 100 yr, 0.27 after 2 kyr, 0.42 after 5 kyr and 0.49 after
      20 kyr. It comes back with the soil, not at once.
  - Cost: about 0.5 ms per step at 256².
  - The viewer should draw `cover` as it is: spreading it again by
    fertility would count the ground twice.
- **Performance at 256²** (fast profile, `patch_bench`), about 10.8 ms per
  step in all, against ~4.4 ms before this work:
  - route 1.7, rock 0.2, regolith and plants 1.1, incise 0.9, sediment
    2.3, slopes 1.3, hillslope 1.6, wind and salt 1.3 (averaged; they run
    one step in four);
  - the sediment pass is serial along the drainage tree, and its cost is
    memory access rather than arithmetic.

  `sediment`, `regolith`, `wind`, `salt` and `plants` switch each part off.
  If the patch needs to be faster, the next things to try are storing the
  load mix in f32 and a structure-of-arrays layout.

## Open work

In rough order. None of it is started.

1. **Phase 6, the globe** (§5). It touches `world.rs` and `render.rs`, which
   other sessions work in, so check with them first. Steps, one at a time,
   each with a climate and life regression run because each shifts
   equilibria:
   - rock colour per global cell, from the setting and the composition
     table (every desert stops being the same tan);
   - rock-dependent erodibility in `World::update_erodibility`;
   - rock-dependent weathering and fertility in `World::update_fertility`.
     Per the owner, this is on by default, with the climate defaults
     re-tuned rather than hidden behind a knob at 0;
   - rock albedo into the climate (§4a).
2. **Naming the ground in the inspect panel:** "red sandy soil on
   cross-bedded sandstone, 0.4 m", from `Patch::surface`, the regolith mix
   and the rock. The sim part (a `Patch::describe(i)`) is ours; the panel is
   planetsim-24's, so agree it first. The Geology map layer and regolith in
   the cross-section tool belong with it.
3. **Phase 8, real rock columns** (DESIGN.md "Unfinished work" 13a): the
   patch takes the global cell's layer stack instead of a template. It
   waits for the tier 1 geology record (`docs/rendering-and-lod.md`).
4. **Smaller items:**
   - lit PBR shading per material in the patch shader (§4a), when the owner
     settles the close-up look; keep sheen low;
   - a release-build timing of the patch on a quiet machine (the numbers
     above are from the fast profile, partly on a busy machine);
   - the patch's edges: cells along an edge drain inward, so small closed
     hollows form there (they now catch a little salt). Open edges, or
     edges that take the world's slope, would fix it;
   - dune ridges need finer cells or shorter steps than 100 m and 2000 yr;
     at today's scale wind makes sheets and drifts;
   - fresh colour on new scars and wet darkening along rivers (§4, items 1
     and 3) aren't built;
   - merging into `master` is the owner's call.

## The idea in one paragraph

The canyon already knows which rock is at any point
(`patch::Geology::rock`). Today that knowledge is used for erosion (K, Sc,
retreat, diffusivity) and for one flat colour per rock. What you see on a
real landscape is mostly **material that came from the rock**, not bare rock:
red sand from red sandstone, grey clay from shale, scree under limestone
cliffs, dark grit off basalt, a white salt crust in a dry basin. Add one
missing stock, **regolith** (loose weathered material: soil, sand, scree and
alluvium), that is made from the rock below, moved downhill and downstream,
and kept or lost. Most of the realism follows from it. Colour, sand, terrain
shape and fertility all come from the same chain:

```
rock (composition) ─► weathering ─► regolith (inherits colour, grain, nutrients)
                                        │
          creep · scree fall · rivers · wind
                                        ▼
            talus · fans · bars · floodplains · dunes · salt flats
                                        │
     colour on screen  ·  armour vs erosion  ·  soil fertility ─► plants ─► roots hold soil
```

This fits the memory note on endogenous feedbacks: regolith is a stock with
production and loss fluxes, not a set-point.

## What exists today

| Piece | Where | Limit |
|---|---|---|
| 12 rocks with K, Sc, retreat, D and an sRGB colour | `crates/sim/src/patch/geology.rs` | Colour is hand-picked. No composition, no weathered look, no products. |
| Rock at (x, y, depth); 3 settings picked from the world | `Geology::rock`, `landscape::setting_at` | Derived per place, not from stored geology. |
| Patch step: uplift, routing, incision, slope limits, cliff retreat, diffusion | `patch/landscape.rs` | Moves bare rock only. No sediment, so no talus, bars or fans (a listed to-do). Walls are too V-shaped (a listed to-do). |
| Patch colour = rock colour mixed toward the globe's ground colour by `cover × (1 − slope)` | `app/src/patchview.rs` `publish` | No soil, sand, weathering or streaks. Plants are uniform world cover. |
| Global soil fertility from weathering, dust, ash, sediment and leaching | `World::update_fertility` | Doesn't depend on rock type. Basalt and granite are the same. |
| Global erodibility from plants and burrowers | `World::update_erodibility` | No rock term. |
| Global terrain colour: `DESERT` ramp by elevation, mixed with plants | `render.rs` `Layer::Terrain` | Every desert is the same tan. |

## Design

### 1. A material table built on composition

Give each rock a small composition vector instead of only a colour. Its look
and behaviour are then derived from it, and tier 1's stacks and metamorphism
(shale → slate → schist) can reuse it unchanged.

```
Composition (fractions; sum ≈ 1 except Fe, Corg, P):
  quartz, feldspar, clay, carbonate, mafic, evaporite
  fe       iron content
  ox       oxidation state, 0 reduced (grey/green) … 1 oxidised (red)
  corg     organic carbon (darkens: black shale, coal)
  p        phosphorus (feeds fertility)
  grain    typical clast size it breaks into (clay … boulder)
```

**Derived colour.** Base colour comes from the mineral mix: quartz and
carbonate are pale, feldspar is pink to buff, clay is grey-buff, mafic is dark.
Then iron tints it by oxidation (hematite red when oxidised, goethite yellow
in between, green-grey when reduced), and organic carbon darkens it. Keep
today's hand-set colours as calibration targets: the derived colour must land
within a small ΔE of them, so the canyon keeps its look.

**Weathered colour.** A surface exposed for a long time differs from fresh
rock:
- iron-bearing rock reddens (oxidation rind);
- in dry climates, rock varnish darkens it (Mn and Fe film, ~10⁴ yr);
- in wet climates, leaching bleaches it.

The patch draws the weathered colour on faces that are old relative to their
retreat speed, and the fresh colour on fast-retreating faces and new scars.

**Products.** What weathering makes, derived from composition:

| Rock | Regolith it makes | Look | Notes |
|---|---|---|---|
| Sandstone | Loose quartz sand | Its own colour, paler | Wind can move it; the source of dunes |
| Shale and mudstone | Clay-rich soil | Grey, green or red after the parent | Holds nutrients; erodes easily; slumps |
| Limestone | Little residue (it dissolves) plus blocky scree; thin red clay (terra rossa) | Pale scree, red-brown soil pockets | Karst later; CO2 sink by dissolution |
| Granite | Grus (coarse feldspar and quartz grit) | Pinkish buff | Rounded tors where joints let it |
| Basalt | Fine dark grit, then deep red clay where wet | Black to rust | High P and fast weathering: fertile, a strong CO2 sink |
| Schist | Platy, micaceous scree | Silvery grey | |
| Evaporite | Dissolves; salt crusts in closed basins | White | Later |

Each material gets these knobs (`rock.<material>.*`, see the tier 1 list in
`rendering-and-lod.md`): K, Sc, retreat, D, weathering rate, regolith yield
(m of regolith per m of rock), grain, P, and the surface optics in §4a. Store the table as data
(`crates/sim/data/rocks.toml`, beside the name tables), so it can be tuned
without code changes.

### 2. Regolith in the patch (the new stock)

Add to `Patch`:
- `reg: Vec<f64>`: regolith thickness, m;
- `reg_src: Vec<RegMix>`: what the regolith is made of, a compact mix (sand,
  clay, coarse, Fe/ox, P, plus the dominant parent rock for colour). It is
  advected with the material, as a mass-weighted average.

Fluxes each step:
1. **Production** (soil production function): bedrock turns into regolith at
   `P = P0 · w(rock) · f(climate) · exp(−reg/h0)`, which is fast under thin
   cover and stops under thick cover (Heimsath et al. 1997; h0 ≈ 0.5 m).
   Climate comes from the patch's runoff and the cell's temperature. The
   surface height doesn't change, so the rock–regolith boundary drops by
   P·dt.
2. **Creep:** today's diffusion moves regolith, not rock. Where regolith runs
   out, the flux is limited by supply, so ridges go bare (the
   soil-mantled versus bedrock threshold).
3. **Shedding to talus:** above Sc, regolith and the rock lost to cliff
   retreat fall to the first cell downslope that is gentler than the angle
   of repose (~0.7). That gives **scree cones under cliffs**, in the colour
   of the cliff above, not of the slope they lie on.
4. **Armour:** a cell's incision and retreat use K and retreat of its
   *cover* when the cover is coarse and thick enough. Blocky limestone or
   basalt scree lying on a weak shale slope protects it. This is how real
   canyon walls keep their cliff–slope–cliff stairs (Glade et al. on hard
   caps). It targets the "walls too V-shaped" to-do without a separate
   undercutting model.
5. **Rivers:** stream power strips regolith first (K_reg ≫ K_rock), then
   cuts rock. Carried load is the sum stripped upstream. It drops where
   transport capacity (∝ Q·S) falls below load: **gravel bars** at bends,
   **fans** where side canyons meet the main valley, **floodplains** on
   gentle reaches. This is the patch version of `erosion::deposit`, using
   the same capacity idea as the global model.
6. **Wind (arid patches only, later):** where runoff is below a threshold and
   cover is low, the sand fraction drifts downwind (prevailing wind from the
   cell's climate). It builds sand sheets and simple dune ridges by a
   saltation and avalanche cellular rule (Werner 1995). Tiny per step, run
   every few steps.
7. **Closed basins:** water that evaporates leaves a salt crust (white)
   whose amount scales with the dissolved load of the inflow (carbonate and
   evaporite parents).

Everything is explicit and per cell or along the receiver stack: parallel
where it is per cell, serial where it follows the stack, with serial
reductions as the rest of the sim does. Budget: under 1 ms per step at 256²
(the patch step is ~4.4 ms today).

### 3. Fertility and plants in the patch

Cell fertility in the patch:
`fert = P_supply(reg_src.p, production) × retention(clay, reg) × leach(runoff) + organic(cover)`.
- Basalt and shale soils are rich; quartz sand and limestone scree are poor.
- Floodplains and fans are rich (fresh mixed sediment).
- Steep bare walls have none.

Plant cover per cell = the world's cover for the place, redistributed by
fertility × water (runoff accumulates downslope: green ribbons along
washes and floodplains, bare mesas) × slope. It sums back to the world's
regional cover, so the patch stays consistent with the globe.

Feedback: cover lowers regolith K (roots) and raises production (root
wedging, soil acids). Probe after a shock (an impact or a dry spell) that
soil strips and greens again over the expected time, rather than snapping
back.

### 4. Colour on screen

Per cell, in order:
1. **Exposed rock** = the weathered colour of the rock at the surface, with
   the bedding stripes `canyon.rs` already draws, and fresh colour on scars.
2. **Regolith over it**, by opacity `1 − exp(−reg / 0.1 m)`: the colour of
   `reg_src` (sand pale and warm, clay darker and matte, scree speckled with
   the parent).
3. **Wet darkening** where the ground is wet (floodplains, river edges).
4. **Plants**, by local cover, using lineage colour as the globe does.
5. **Salt crust, river and sea.**
6. **Desert-varnish streaks:** a dark tint just below cliff lips, along the
   downslope flow lines. Cheap, and it reads at once as a desert cliff.

`patchview::publish` builds this per cell at publish time, the same way it
mixes colours now. The GPU layer-table path (rendering phase 4) later moves
step 1 into the shader so walls get per-pixel strata. Colours change only
with the patch state (slowly), so this adds no pulses (memory note on motion
feel).

### 4a. Rocks drive PBR, not only colour

A rock is more than a base colour: its roughness, sheen and texture at
grain scale tell you what it is. Each material and each regolith product
carries a small **surface optics** record, derived from composition where
possible:

| Property | Driven by | Examples |
|---|---|---|
| Albedo (linear base colour) | §1's derived fresh or weathered colour | Shared with the climate: the same number sets bare-ground albedo in the sim, so a red plateau looks and warms the same |
| Roughness | Grain and texture | Loose sand and grus ~0.9 (matte); clay soil 0.8; blocky scree 0.75; fresh limestone faces 0.6; desert varnish 0.55; river-washed bedrock 0.5; salt crust 0.7 but very bright |
| Specular F0 | Mineralogy | Silicates and carbonate ~0.04 (default dielectric); quartz-rich sand slightly higher; mica in schist and phyllite gives a raised F0 with sparkle (glints from a noise mask) |
| Metallic | | 0 for every rock. Ore bodies and pyrite later, as sparse glints, never a metallic surface |
| Normal detail | Structure at grain and bed scale | Bedding grooves on cliff faces (along strike), joint blocks on granite and basalt, flaky schist, ripples on sand, cracked polygons on dry clay and salt |
| Wetness | Patch water: riverbanks, floodplains, rain | Albedo darker (×0.6–0.8), roughness a little lower (no lower than ~0.5); the same rock looks different wet and dry, mostly by darkening |
| Cavity / AO | Regolith thickness and slope | Fine sediment fills hollows; scree has deep cavities |

**Where it lives.**
- The table sits beside the erosion properties in `rocks.toml` (and
  `Props`), so one material record drives erosion, chemistry and looks.
- Per cell, the patch exports blended optics, not just rgb: base colour,
  roughness, a wetness value and a material id (or the top two ids and a
  weight) for normal and glint detail. With regolith, the blend is by the
  cover opacity in §4. With plants, plants win.
- The patch shader looks up per-material detail (normal pattern, glint
  mask) by id and lights it as PBR. Today the patch mesh is unlit with the
  hillshade baked in (`patchview::publish`), so this needs the lit
  material the close-up shader work is building.
- The sun's direction then matters, as on a real cliff: varnish and wet
  bedrock catch low sun, sand stays flat and soft. Lighting must not
  flicker as the sun moves (memory note on motion feel): optics change only
  with the patch state.
- The globe uses the cell's blended albedo and roughness only. Normal and
  glint detail is close-up only.
- **Low sheen (owner, 2026-12-02).** Keep the specular response
  restrained: no roughness below ~0.5 except open water, wet ground darkens
  more than it shines, and glints are rare and faint. Rock should read
  through colour and texture, not gloss.

### 5. The globe (cell grain)

Until tier 1 stacks exist, derive a **dominant surface material per cell**
from the same `setting_at` logic plus the platform column at the cell's
erosion depth (accumulated erosion is known from elevation history; at
first use the setting alone). Then:
- **Terrain colour:** replace the elevation-only `DESERT` ramp with the
  weathered and regolith colour of that material, mixed with aridity: red
  plateaus, black basalt provinces, pale limestone, white salt pans in closed
  basins (`flow.filled > elevation`, dry). Blend between climate keyframes
  as now.
- **Erodibility:** multiply `World::erodibility` by the material's K.
- **Weathering:** scale the CO2 sink by material (basalt ~5× granite).
  Re-check the climate equilibrium: this changes the thermostat.
- **Fertility:** add a parent-P term to `update_fertility`.
- **Coasts:** beach colour from the upstream drainage's material (black sand
  from basalt, white from carbonate or quartz, red from red beds).

Constraint: plates must never read any of this
(`tests/predictable_plates.rs`). If derived only, there's no snapshot format
change. If anything is stored, bump `snapshot::FORMAT`.

## Phases

Each phase ships on its own, headless-testable first.

**1. Material table (sim only).**
- `Composition`, the derived fresh and weathered colours, products, and
  `rocks.toml`; `Rock::props` reads from it.
- Tests: the derived colours match today's hand-set colours within ΔE; the
  canyon regression (`tests/patch.rs`) is unchanged.

**2. Regolith stock in the patch: production, creep, talus and armour.**
- Tests: mass is conserved (rock lost × yield = regolith gained + exported);
  determinism hash; talus accumulates at cliff bases; a hard-cap / soft-slope
  profile keeps more stairs than without armour (measure in the canyon
  section).
- `examples/canyon.rs` draws regolith in the map, view and section (soil as a
  coloured band over rock).
- Check performance with `patch_bench`.

**3. Colour and PBR.**
- `patchview::publish` and the canyon example use the colour stack in §4.
- The patch exports per-cell optics (§4a), and the patch shader lights them
  (coordinate with whoever owns the patch shader).
- Before/after PNGs from the canyon example in `out/`, and a play build for
  the owner to look at.

**4. Fertility and local plants** (§3), with the shock probe.

**5. River sediment in the patch:** bars, fans and floodplains (this closes
the "no sediment" to-do in `rendering-and-lod.md`).

**6. The globe** (§5): colour first (visible, low risk); then erodibility,
weathering and fertility one at a time, each with a climate and life
regression run, because they shift equilibria.

**7. Wind, dunes and salt:** arid patches only.

**8. Tier 1 layer stacks** replace the derived columns. The composition
table and regolith model carry over unchanged. This is what the tier 1 list
in `rendering-and-lod.md` asks for.

UI, alongside the phases: the inspect panel names the surface ("red sandy
soil on cross-bedded sandstone, 0.4 m"); the Geology map layer; the
cross-section tool shows regolith.

## Questions for the owner

1. **How physical should colour be?** A composition-derived colour (this
   plan) or a hand-picked palette per rock and product? The derived version
   costs a bit more up front, and makes new rocks and metamorphism free
   later.
2. **Globe colours.** Phase 6 changes how every desert looks on the globe.
   Should it happen now, or wait until the patch version has been seen?
3. **Priority of sand and dunes** (phase 7) against river sediment (phase 5).
4. **Climate coupling.** Rock-dependent weathering changes the carbon
   thermostat. Is it fine to re-tune the defaults, or should it start behind
   a knob at 0?
