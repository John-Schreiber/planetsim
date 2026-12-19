# Growth directions

*Status: ideas, not approved. Written 2026-12-11 from the owner's notes in
`thoughts/ideas.txt`, sorted, filled out, and compared with
[the roadmap](roadmap.md) and the code as of `d53da02`.* Nothing here is
queued. When the owner picks a direction, it gets a plan doc or a roadmap
package, and its row in the roadmap's Plans table changes.

The notes come down to one point: **the planet is getting richer to look at
faster than it is getting better to play.** The roadmap's active work is
mostly graphics (G3–G5) and physical sim (S2–S4). Gameplay is either
deferred (the cost ladder, DESIGN 11/12, "not a priority yet", 2026-12-05)
or sits late in S5. Most of the notes push the other way: life that
matters, actions that feel big, consequences you can see. So this page
starts with gameplay and ends with engineering.

Each section has the idea as the notes put it, what it could mean in
practice, what already exists, and where it would fit.

## 1. Life with stakes

### What the notes say

- Life is too fast, has too few lineages, or both.
- Milestones don't feel meaningful.
- Procedural lore plus milestones produce lifeforms that all feel the same
  and don't seem to matter.
- Getting through a bottleneck is too quick and too painless. Escaping one
  should cost something the player feels.
- Players need a reason to follow a clade.
- More body plans, with a stronger effect on how life is drawn.
  Punctuated equilibrium. More competitive exclusion.
- Undifferentiated biomass won't do, even without kingdoms.
- Score specialization, not diversity.

### What exists

- Lineages: `life.max_lineages` (default 240 in `evolution/types.rs`),
  `life.speciation` background rate, a burst after key innovations, and
  attractor body plans (`DESIGN.md`, "A hidden innovation tree").
- Specialization is meant to come from upkeep costs, and competition is
  meant to scale with niche overlap (same section). In practice,
  generalists still seem to spread easily. This needs measuring.
- Pace: measured in 2026-12-05 runs, life is 5–20× faster than Earth's
  (oxygen-makers at 23–224 Myr; roadmap, "Found while measuring").
- Income (`rules/credits.luau`) is `100 × biomass × ln(1 + alive)`.
  It pays for the number of lineages, which is the diversity the notes
  want to stop rewarding.
- Milestones pay a fixed one-off bonus by slug. They aren't tied to the
  clade that reached them or to what it changed.
- Planned: procedural evolution phases 2–4 (S5) and procedural 3D
  organisms (G5) give more body plans. DESIGN 4 includes lineage
  biographies. DESIGN 2 brings in Liebig's law of the minimum.

### Fleshed out

**a. Bottlenecks that cost something.** Surviving a crash should leave a
mark that lasts:
- *Founder effect:* survivors keep only some of the parent's traits.
  Each trait is lost with a chance that rises with the depth of the crash.
  Lost traits must evolve again or be borrowed from relatives.
- *Genetic load:* a per-lineage stock that rises with the crash depth and
  decays over ~1–5 Myr. While it is high, growth is lower and extinction
  risk is higher. It is a stock and a flux, not a timer, in line with the
  endogenous-feedbacks rule.
- *Range collapse:* the lineage restarts from its refuges and must spread
  out again over the barrier graph, so recovery has a shape on the map.
- *Escape by innovation has a price:* an innovation gained under pressure
  arrives with higher upkeep. It relaxes toward the normal upkeep over
  time.

  This is the cost the player feels, and it is the cost of pushing life
  through a bottleneck on purpose.

**b. Punctuated equilibrium.** Long stasis, broken by bursts:
- Stabilizing selection: drift at speciation shrinks while a lineage's
  niche is stable and full. It grows when the niche opens, either through
  a neighbour's extinction or through a new habitat.
- Most speciation is triggered by range splits (a rift, sea level, a
  glacier), not by the background rate. Lower `life.speciation` and raise
  the split-driven rate.
- Together these slow life down without a global slow-down knob. Quiet
  epochs are quiet, and shocks matter more.

**c. Competitive exclusion.** Where two lineages overlap in a region by
more than a threshold, the weaker one declines locally to zero, unless the
two split the niche by moving their trait means apart (character
displacement). The result is crisp ranges and visible fronts instead of
everything everywhere at low density. Range masks as bitsets
(see §7, `roaring`) make the overlap checks cheap.

**d. A reason to follow a clade.**
- *Adopted clades:* the player marks one to three clades. The field guide,
  the tree and the companion window show their story first: biography,
  range over time, near misses.
- *Milestones belong to someone:* "Great Oxidation, by *Lithocyanus*".
  The bonus is larger when an adopted clade did it.
- *Stakes:* an adopted clade's extinction is an event with weight, with a
  named extinction (DESIGN 4) and a gap in income.

**e. Score specialization, not diversity.** Replace `ln(1 + alive)` in
`rules/credits.luau` with a measure of distinct functional roles held
well, for example the sum over occupied niches of the dominant lineage's
specialization (one minus its niche width) × biomass. Many near-copies
then pay little, and a tight web of specialists pays well. This is a
Luau-only change and can be tried now.

**f. No undifferentiated biomass: visual roles from traits.** No kingdoms.
Instead, each lineage gets a *role* derived from its traits' capability
tags (`crates/sim/data/capabilities.toml`):

| Role | From | Drawn as | Changes the ground |
|---|---|---|---|
| Harvester | sessile + autotroph (light or chemistry) | ground cover, stands (procedural vegetation B/C) | albedo, roughness, erosion protection |
| Mover | motile + heterotroph | herds, swarms, migration trails (stand-ins) | grazing pressure, seed dispersal |
| Shaper | binds sediment, secretes shells, decomposes | reefs, peat, chalk, mats | substrate: reef shelves, bogs, carbonate |

The role table goes in TOML as namespaced rows (`core:harvester`,
`core:mover`, `core:shaper`), with the matching rules as data. A mod can
add roles of its own (`<mod>:…`), or patch core ones, without
recompiling. The Life
layer, glyphs, stands and field guide all read that one table. A lineage
can mix roles, and the draw weight follows its biomass share. This also
gives procedural 3D organisms a top-level split to hang body plans on.

**g. Life that visibly reacts to stress.** Patches of life that creep
across the map. Fronts advance and retreat, refuges shrink, and arrows or
hatching show the pressure behind them: cold, drought, a competitor or a
predator. See §5.

**h. Simulate to the order; everything below it as statistics.** Life
is simulated too close (owner, 2026-12-11). Today each `Lineage`
(`evolution/types.rs`) is a species: a binomial name, its own trait
values, its own population per region, up to `life.max_lineages` alive.
Genus, family, order and class are labels grouped on top of them. That
is why life looks like many near-copies that don't matter: the sim spends
its units on species-level differences the player can't tell apart.

*Owner, 2026-12-11: this direction, with realms and pyramids, "feels
better". It is the preferred direction for planning, not yet approved
to build.*

Instead, make the **order** the unit of simulation, and carry everything
below it as statistics:

- **An order** has the things that make it look and act differently: a
  body plan (§1f roles, procedural evolution phase 3 parts), habitat,
  energy source, innovations, the attractor it sits near, and a
  **trophic tier** in a **realm** (below). There can be more than tens of
  them, potentially a few hundred alive, but never an unstructured
  crowd: the realms and pyramids decide how many each tier holds. Each
  order matters, has a name, and is worth following (§1d).
- **Realms and pyramids** (owner, 2026-12-11). Life is organized as a
  set of realms, each with its own trophic pyramid, and evolution opens
  new realms:
  - *Realms* are habitat spaces such as sunlit sea, deep sea and vents,
    fresh water, shore, lowland, upland, air, ice and brine, and the
    subsurface. A realm is a namespaced TOML row (`core:sunlit_sea`, `core:lowland`,
    and `<mod>:…` for mods): which sim fields bound it,
    and which capabilities open it (`capabilities.toml`: land needs
    desiccation tolerance and support; air needs flight). A world starts
    with one or two, typically vents and sunlit sea. Opening a realm is a
    milestone, and §9's draft pick if that model is taken up.
  - *Each realm has its own pyramid:* primary producers at the base, then
    grazers and filter feeders, predators, apex predators, with
    decomposers and parasites alongside. The tiers are namespaced data
    too (`core:producer`, `core:grazer`, …), so a mod can add a tier or a
    realm with its own pyramid. Each tier's energy is about a
    tenth of the tier below (a knob, `life.trophic_efficiency`, Earth's
    ~10 %).
  - *Slots per tier:* the number of orders a tier can hold scales with
    the energy reaching it and with how varied the realm is (the number
    of distinct climates, substrates and provinces in it). So the base
    is wide (many producer orders in sea and on land) and each tier up
    is narrower. Over its slots, a tier enforces competitive exclusion
    (§1c): the weakest order declines.
  - *Bottom-up order of appearance:* a new tier can only gain orders once
    the tier below has enough biomass. Producers first fill a realm, then
    grazers arrive, then predators. Good populations of aquatic and land
    producers come first, by construction.
  - *Provinces:* geographically isolated parts of a realm (continents
    split by plates, ocean basins) can grow parallel pyramids of
    endemic orders, which is where biogeography and convergent evolution
    (attractors) show.
  - *Stakes:* a top-heavy pyramid is fragile. Losing a producer order
    cascades upward (a trophic cascade), and losing an apex can release
    grazers that strip the base. Both are endogenous shocks (§2's "drift
    toward interesting trouble").
  - *A total cap* stays as a safety knob (`life.max_orders`, replacing
    `life.max_lineages`), sized from the realm and tier slots so that it
    rarely binds.
- **Inside the order, per region:**
  - *richness*, the number of species, as a number and not a list;
  - *trait mean and spread* for each continuous axis (thermal optimum
    and tolerance, size, water need, pigment, dispersal);
  - *biomass*.

  Speciation and extinction are rates that move richness. Selection and
  drift move the mean and the spread.
- **What falls out of the statistics:**
  - *Bottlenecks have a cost by construction (§1a):* a crash cuts
    richness *and* spread. A low-spread order adapts slowly, which is
    the founder effect and genetic load without extra rules. Recovery
    means rebuilding richness and spread over Myr.
  - *Punctuated equilibrium (§1b):* a new order is born only when spread
    within an order pushes part of it across a threshold (a key
    innovation, or a body-plan attractor), or when a range split isolates
    a part that drifts far. Between births, orders sit in stasis while
    richness and spread wander.
  - *Competitive exclusion (§1c)* acts between orders, on overlapping
    trait distributions, which is where it reads on the map.
  - *Generalist versus specialist* is the spread itself: wide spread
    survives anywhere and loses head-to-head (§1e scores specialization
    as narrow, well-filled spread).
- **Species, genera and families are made on demand, statelessly.** The
  field guide, band 0 creatures and plants (§8), and the companion window
  draw *representative species* from the order's distribution in that
  region. Each is a deterministic function of (order, region, rank index,
  seed), with names built by the existing naming rules. The same place
  shows the same species when you come back. They are drawn, not
  simulated.
- **Cost:** about as many units as today's lineage cap, each with a few
  more numbers per region. Exclusion and slots work per realm and tier,
  so most pairs never interact. It should land near today's cost, with
  far more meaning per unit; this needs measuring.
- **What the player sees:** the Life layer and the field guide can show
  each realm's pyramid: tiers, filled and empty slots, and which order
  holds each one. Empty slots read as opportunities, and a missing tier
  reads as a fragile realm.
- **What is lost:** single-species stories, such as one species' range
  over time. The order carries the story instead. If needed, a few
  *notable species* (an adopted one, or the first to reach a milestone)
  can be kept as named records inside their order, which is a mark for
  life in the sense of §8.
- **One source of truth:** ranks, the statistics each order carries, and
  the speciation and divergence thresholds are data (TOML knobs). The
  naming rules already live in `sim-lore` and stay the one namer.
- **Format and worlds:** a snapshot format change, and worlds change.
  That is [allowed](deprecated/roadmap-2026-12-06.md#settled-kept-for-reference).
  `Lineage` → `Order` touches the tree, the field guide, the plates,
  milestones, the Life layer and Luau's `life.luau` context. It is a large
  refactor, best done before procedural evolution phases 2–3 build more
  on species-level lineages.

### Where it fits

Mostly S5 (procedural evolution 2–4) plus DESIGN 2 (Liebig's law, in S4).
The order-level model (h) is the foundation: a–e are easier to build on it
than to retrofit onto species-level lineages, so it should come first in
the sim work, ahead of phases 2–3.
The cheap first steps don't need S2/S3 and could go ahead of them:
measuring how widespread generalists are, the punctuated-equilibrium
knobs, the income formula, and adopted clades. Suggested as a new package
"S7 Life with stakes", or as an early slice of S5.

## 2. Actions that cost energy and feel big

### What the notes say

- Price actions by energy: orogeny on a plate boundary should be cheaper
  than a Yellowstone-sized megavolcano.
- Cost indicators shown in the world, and dramatic actions with easing and
  pop.
- Tighten the in-world feedback, encourage the player to step in, and tune
  for cost, not for slow creep, which is boring and sandboxy.

(Reading "diagenic" as *diegetic*, meaning shown inside the world, such as
a gauge on the tool or a glow at the target rather than a number in a
panel. If "diagenetic", meaning sediment turning to rock, was meant, this
section needs another look.)

### What exists

- The cost ladder (`DESIGN.md`, "Cost = what you can control"): cost
  grows with directness, spatial, temporal and certainty precision, with
  lead-time discounts. The rule is to price the push, not its effect.
- `rules/actions.luau` prices impact, comet, shower, raise, lower, plume,
  cull, carry and ignite. Prices come from size and strength, not from
  energy against the state the world is in.
- DESIGN 11/12 (cost formula with lead time, fragility layer) are deferred
  by the owner.

### Fleshed out

**Energy as the base of the push, with leverage from stored energy.**
The base term is the energy the player adds. A divisor counts what the
planet already holds:

```
base = E_added / leverage
  leverage: stress already stored at the site (plate-boundary strain,
            magma under a plume, a river near breakout, a fire-ready
            fuel load)
```

Raising a range on an active collision boundary just speeds up what is
already happening, so it is cheap. A megavolcano on a stable craton has to
supply all of its energy, so it is dear. This doesn't break "price the
push": it measures the push in physical units, and it is the fragility
idea (DESIGN, "Timing at tipping points") applied to price. The leverage
inputs are sim fields the rules already see or could be given.

**Cost you can feel.**
- In the world: the tool cursor shows the energy as a brass gauge that
  fills as the size grows, and the target glows or shakes in proportion
  to leverage, so cheap spots look ripe.
- Actions land with weight: anticipation (a short ease-in while the
  camera settles), impact (a flash, a shake, sound from `crates/audio`),
  then consequences unfolding over the next few seconds instead of
  appearing in one frame.
- The forecast fan shows the bill: the immediate cost beside the expected
  cost of chasing side effects. That is DESIGN's penalty 2 made visible.

**Tune for intervention, not creep.** Make the planet drift toward
interesting trouble, so that intervening is the game. That means more
endogenous shocks (S1's impact pulse, S4's feedbacks: wildfire
bistability, hydrates, thermohaline flips), fewer smooth slow trends, and
costs set so that one or two well-timed actions per era decide the
outcome. This fits [pace for decisions](deprecated/timescales.md): era pace is sized
by player decisions.

### Where it fits

It means un-deferring DESIGN 11/12, which is the owner's call. The energy
pricing and the feel work are mostly `rules/actions.luau` plus app-side
effects, and don't depend on G3–G5.

## 3. Amplified consequences and local weather

### What the notes say

Wildfires, fault ruptures, rivers rising after the rain changes, droughts
in the rain shadow. Adiabatic and katabatic winds, the lapse rate, and
microclimates.

### What exists

- The global climate already has a lapse rate (`atmosphere.lapse_rate`,
  6.5 K/km) and rain shadows from descending lee winds
  (`crates/sim/src/climate/mod.rs`).
- Fire: milestone, night glow, rules. "Fire as a real feedback" is in S4.
  Fault and landform work is in S6. Clouds and lightning are light phases
  5–6 (G5).

### Fleshed out

**An events layer.** It finds short, local, dramatic changes in sim state
between steps: a fire front, a rupture along a stressed boundary, a river
over its banks after rain rises, a rain-shadow drought, a glacier surge.
Each becomes an *event* with a place, a size and a duration. The app draws
it (smoke, a scarp flash, a flood tint), sound plays it, and the companion
window logs it. These are not new physics. They are the sim's own changes,
found and shown. This makes consequences visible at play speed, and it
gives §2's "pop" something to land on.

**Microclimates as a downscaling function, not a regional sim.** The
focus patch is being retired (owner, 2026-12-11; see §8), so
microclimates can't live in it. Instead, a pure function takes the
sampled cell climate (§8a) and the local terrain at the sample point
(height, slope, aspect and openness from the same detail function the
LoD tiles use), and returns the local climate:
- slope and aspect insolation (warm south slopes, cold north slopes);
- foehn: dry adiabatic warming on the lee side (9.8 K/km against ~6 K/km
  moist on the way up), using the cell's wind direction;
- katabatic cold-air pooling in valleys at night and in winter, from
  openness (how enclosed the point is);
- frost hollows and fog in basins.

It works anywhere on the planet at any zoom, and it is deterministic
because it is stateless. It feeds vegetation, snow lines and the look.
The global sim stays as it is, apart from optional feedback (§8c's
denser samples on relief would let the sim itself see more of the
contrast). The lapse rates are knobs.

### Where it fits

The events layer is new and app-side, and could start now from existing
fields. Microclimates join the stateless detail stack in §8, beside LoD
landforms and procedural vegetation B.

## 4. Landforms and terrain detail

### What the notes say

Stratovolcanoes and shield volcanoes. Stateless landforms. Oversample and
dither the physics hex grid to make graphics data. Anchor noise to the
plate's own frame. Snap LOD vertices to the grid. Camera-relative f64.
Drive subdivision from "detail density".

### What exists, mostly already in the plan

- **Volcano types, stateless landforms, plate-local noise:**
  [fractal LOD](deprecated/fractal-lod-and-landforms.md) already has landforms as a
  *pure function* of rest-frame position, record and seed, fixed to the
  plate's rest frame. Its gates make arc cones, calderas, shields at
  plumes and flood-basalt steps. These are LoD phases 3–5 (band 3, Layer 2).
  *Refinement (owner, 2026-12-14):* drive volcano style from **magma
  felsic fraction / silica and volatiles** rather than a binary
  arc-versus-plume gate. Derive melt felsic fraction from overriding
  `continental_share`, crustal thickness (assimilation), and subduction
  water supply (flux melting), so oceanic plumes make mafic shields and
  flood basalts (`fresh_basalt`), continental plumes can assimilate
  crust into rhyolitic calderas, and oceanic vs. continental arcs span
  basaltic-andesite to felsic stratovolcanoes and explosive `tephra`.
  Add `andesite` and `rhyolite` rows to `materials.toml` (with
  `komatiite` / `ttg` when Early Earth lands), and pair with full
  per-layer P–T metamorphic grades ([rendering-and-lod](rendering-and-lod.md))
  during the post-Layer-1 review.
- **Camera-relative precision:** in the LoD plan, below ~1 km.
- **Detail density:** today's CDLOD picks tiles by distance and screen
  error. The notes add terrain importance: coasts and shelves, high
  relief and plate stress, river corridors. This is worth adding to LoD
  as a cap that lets flat interiors stop early, which saves triangles
  (2 ms per million at globe view, per the LoD bench).
- **Vertex snapping against shimmer:** worth checking on the tile morph
  once G3 runs its quiet 4K checks.

### Fleshed out

**Dithered sampling of the cell grid.** Hex and Voronoi cells show
through as patches with straight edges. When baking cell fields into
graphics data, sample each texel at a position jittered by blue noise
inside its cell's neighbourhood, with weights falling off with distance.
Cell edges then break into natural interleaving at no cost per pixel.
This fits [bake, don't compute per pixel](deprecated/globe-surface-texture.md): it
goes in the existing cell-lookup bake, not the shader. §8 takes the same
idea into the sim itself.

## 5. Readable maps and modes

### What the notes say

A simpler, more schematic terrain mode as a toggle. A contour view and a
watershed view. Life patches that creep around and show pressures.

### What exists

Map layers (`sim::render::Layer`): Terrain, Precipitation, Temperature,
Plates, Fertility, Coast, Life. There is no contour, watershed or
schematic layer. DESIGN mentions turtle-graphics contours for an old-map
flat view.

### Fleshed out

- **Schematic:** flat hypsometric steps, rivers as clean lines, plate
  boundaries as symbols, no lighting or texture. This is the "CAD" half of
  [feel and look](deprecated/ui-review.md), and it is also the fastest view to draw.
- **Contours:** isolines from the height field (index lines every 1 km,
  thin lines between), drawn in ink on the flat map and on the globe.
- **Watersheds:** colour each cell by its drainage basin from the existing
  river routing, with divides drawn as lines. It shows where a rain change
  will flood and which basin a diverted river joins. That ties straight to
  §2 (a river near breakout is cheap to divert).
- **Pressure on the Life layer:** for each region, an arrow toward the
  stronger neighbour or a hatch by its limiting factor (Liebig: the scarce
  nutrient, cold, drought, a competitor). This needs §1c and DESIGN 2.

Layers come from the one `Layer` enum, so legends and keys follow.

## 6. Look: muted ground, real water

### What the notes say

Lower albedo saturation by 30–50 % and lean on value contrast.
Noise-modulated albedo. Edge wear from curvature. Beer–Lambert water with
sediment plumes, chlorophyll and grease ice. Schlick Fresnel, GGX sun
glitter driven by wind, forward subsurface scattering on shelves.

### What exists

- [Globe surface texture](deprecated/globe-surface-texture.md) phases 1–4: gradient
  noise, composition per cell, material layers, one GGX + Fresnel BRDF for
  land and water, and a GGX water glint. Phase 5, the owner's colour pass,
  is open (V4).
- Light phase 2 (water light) is in G4. S4 adds silt and plankton hooks.
- Cavity shading is LoD decision L2 (wait for phase 5).

### What's new or sharper

- **Desaturation and value contrast** are the owner's V4 pass. A global
  saturation knob, applied in the theme or palette TOML rather than the
  shader, lets that pass be tried in minutes.
- **Curvature wear** (light crests, dark gullies) is a baked term from the
  tile heights. It overlaps L2. Suggest deciding them together.
- **Water optics as one model:** Beer–Lambert absorption per band, with
  extra scattering from sediment (from the sim's river sediment load) and
  chlorophyll (from marine autotroph biomass). Plumes then fan out from
  deltas after storms, and upwelling shelves turn teal. Sea-ice slush is a
  roughness and albedo blend near freezing. Wind glitter needs wind speed
  in the water BRDF's roughness. All of this belongs in G4 and needs S4's
  fields. It isn't new work, but the notes give G4 a clear target.
- Physically driven, in line with the 4K work's rule (aphysical
  decoration such as the old clouds was removed, [frame-4k](frame-4k.md)):
  nothing here is decoration.

## 7. Engineering suggestions

The notes list libraries and refactors. Checked against the code:

| Suggestion | Today | Verdict |
|---|---|---|
| Replace custom UI with `bevy_egui` / `egui_dock` | DESIGN once planned bevy_egui; the built UI is custom Bevy UI driven by `theme.toml`, `layout.toml`, `menus.toml` (UI shell, U1) | **Not now.** The shell is built and styled; a switch is a rewrite. Maybe for dev-only panels. |
| Sim state as plain data, serde + postcard, save version header | Done: `sim::snapshot` uses postcard with `FORMAT` (23); other versions are refused (scenario-menu decision 3) | `#[serde(default)]` for added fields would let old saves load; it is a reversal of decision 3 and only works for appended fields with postcard. Owner's call. |
| mlua serde snapshots to Luau | Done: `mlua` `serialize` feature, `to_value_with`/`from_value_with` in `crates/rules` | Nothing to do. |
| `hexasphere`, `kiddo`/`rstar` | Custom icosphere and refine in sim-core | `kiddo` could help picking and range queries; the mesh code works and is deterministic. Low priority. |
| `iddqd`, `slotmap` | Ids are indices | Good for lineages and plates that die (no index reuse bugs). Consider when §1 touches lineage storage. |
| `bitvec` / `roaring` range masks | None | **Yes, with §1c.** Cheap overlap and exclusion. |
| `faer` sparse solvers | Gyres solved every 3rd update | Only if an implicit solve becomes the bottleneck. Check determinism across platforms first. |
| `wide` / `pulp` SIMD | Scalar, rayon | Possible in hot loops; mind the cross-platform hash (`DetMath`, no FMA differences). |
| `rand_xoshiro` | SplitMix64 in `sim-core::rng`, serializable | No gain worth the churn. |
| GPU compute for river carving, weather advection, micro-erosion, scattering LUTs | Sky table baked on CPU (`skylut`); GPU ports doc | Fine for **visual-only** detail (never feeds the sim). Matches GPU ports 2–3 and LoD's Rust twin rule. |

## 8. Replacing the focus patch: planned from human scale outward

*Update 2026-12-11: the owner made this the new roadmap, in a firmer
form: an adaptive cube-sphere quadtree with shell columns and crust
particles, built as a big bang. See [the replan](replan-human-scale.md).
Where this section differs (blue-noise Delaunay points, a staged
migration), the replan wins.*

### The direction (owner, 2026-12-11)

Replace the focus patch. The owner's reasons:
- **Hard to integrate:** it is a second sim with its own spin-up,
  hand-over, seams and exaggeration rules, and every close-up feature has
  to be built twice: once for the globe, once for the patch.
- **Hurts revisiting:** a place is only detailed while a patch is cut
  there. The viewer keeps the last few patches, so coming back later can
  give a different-looking place, and a place nobody looked at has no
  detail history at all.
- **A strange feel:** the jump from the globe's look to a locally
  simulated 200 m world reads as a different game inside the game.

Replace it with five parts that work together:
1. **Sampling:** the sim's fields read at any point, smoothly, never as
   "the cell's value" (step a below), and later a sim that is itself
   built on samples (steps b–d). This was also the original note: move
   from hex-based to sampling-based, which is behind §4's dithered bake
   too.
2. **LoD:** the CDLOD tiles already in master carry all close-up geometry.
3. **Stateless landform generation:** detail below the sim's spacing is a
   pure function of (rest-frame position, sampled fields, per-cell
   records, marks, seed). The same place always looks the same, and it
   changes only when the sim changes it.
4. **Plan from human scale outward, within a limited span:** the closest
   layer is what a person standing on the ground sees. Each layer outward
   is designed to supply what the layer inside it needs, up to the
   planet. This replaces starting at planet scale and refining down until
   something gives out (owner, 2026-12-11). The largest planet is capped
   so band 0 performs well on every world (see the scale ladder).
5. **Limited stateful terrain and graphics ("marks"):** a small,
   persistent, budgeted record of things the stateless functions can't
   infer from sim fields, so player changes and big events stick and are
   still there, weathered, when you come back.

### What exists

- The sim runs on fixed icospheres: the surface at level 6 (40,962 cells,
  ~120 km), climate on a coarser one, life regions at level 4
  (2,562). Spacing-dependent knobs are rescaled from the mean spacing.
- [Mesh and tectonics](mesh-and-tectonics.md) (DESIGN 10) studied a
  variable-density Voronoi mesh and hybrid particles that *are* the mesh
  (crust particles, a moving Voronoi diagram, SPH forces only at
  boundaries). It is on hold "until the game loop exists". Its
  recommendation leaned on the focus patch as the cheaper way to get
  close-up detail. With the patch going, that argument goes too.
- The focus patch (`sim::patch`, `app/src/patchview.rs`) is a 102 km,
  200 m regional sim. Since LoD phase 6 it is drawn inside the tiles. It
  carries a lot of the close-up chain: its own rivers and erosion, rock
  layers → regolith → fertility → colour ([rock to ground](deprecated/rock-to-ground.md)),
  the close-up look, and patch vegetation (procedural vegetation C).
- The fractal LoD plan already makes landforms a pure function of
  rest-frame position, a per-cell record and the seed, with a Rust twin.
  That is the stateless detail stack the patch's jobs can move into.

### What the patch does, and where each job goes

| Patch job today | Replacement |
|---|---|
| Relief below the cell size | LoD landforms (phases 3–5), fed by the per-cell landform record (S6) |
| Its own rivers and erosion | Sub-cell channels made by a deterministic function that follows the sim's routing and discharge: the trunk river where the sim puts it, tributaries by a stream-power-shaped branching rule. Variable density (c) puts real samples along major rivers. |
| Rock column, regolith, fertility, colour | The rock-to-ground chain evaluated per sample point from the tier 1 rock record (S6) instead of per patch texel. It is mostly pure functions already. |
| Coarse-to-fine spin-up and hand-over | Gone: nothing to spin up |
| Vegetation stands, microclimates | Stateless functions of sampled climate, the local terrain and the lineages' traits (procedural vegetation B, §3) |
| Camera and picking heights | The LoD Rust twin |
| Local history (a fresh crater, a burn, a diverted river) | Marks (below): persistent, so it survives leaving and coming back |

What is lost: emergent detail from actually simulating 200 m erosion. In
its place is synthesized detail that follows the sim. The bet is that the
synthesized detail looks as good, works everywhere at once, and costs
nothing to keep in step. Variable density (c) is the hedge: where detail
really has to emerge, the sim gets more real samples there.

### The scale ladder, planned from human scale outward

**The approach.** The renderer and sim grew top-down: a planet sim at
~120 km, then refinement down to wherever it ran out (the patch, LoD
octaves, "below 64 km" fixes). That is why close-ups feel like an
afterthought. Instead, design the closest layer first, around what a
person standing there sees, and work outward. For each band, write down:
- **What you see:** the things that make this scale feel real.
- **What makes it:** a stateless function of the next band out, the seed
  and marks, or (from the sim cell up) the simulation itself.
- **What it needs from the next band out:** this list *is* the spec for
  the outer band. Requirements flow outward, so the sim keeps exactly the
  records that the close layers need, and nothing it can't show.
- **What state is allowed:** which marks live at this band, and their
  budget.
- **Budget:** frame time and memory at the band's typical view.

**The bands.** The first pass of this table (2026-12-11) became
`bands.toml`, the one source of each band's id, name, detail size, view
distance, wavelengths, budgets and whether it is stateless or simulated
(drafted for [band 0 §4.3](band0-spec.md#43-octave-and-instance-limits-per-band)):

```toml
{{#include ../crates/sim/data/bands.toml:bands}}
```

What each band shows and what it needs from the band outside it, in
words (the [band 0](band0-spec.md) and [band 1](band1-spec.md) specs
replace the first two rows with full input lists):

| Band | What you see | Needs from outside |
|---|---|---|
| `band0` | ground cover, soil and rock surface, plants and creatures at body size, water edges, ash, snow, tracks | substrate and regolith, moisture, local climate (§3), the lineages present and their roles (§1f) and body plans, marks |
| `band1` | trees and stands, boulders, outcrops, streams, small gullies, burrows, reefs' heads | slope and aspect, rock type and jointing, the channel network down to first order, stand density by role |
| `band2` | hillslopes, scree, terraces, gullies, dune fields, lava lobes, small craters | landform record (style, age, strike), drainage, erosion rate, marks |
| `band3` | river valleys, cones, scarps, calderas, karst, glacial cirques (guided by the sim's routing) | sampled sim fields, tier 1 rock record, routing and discharge |
| `band4` | ranges, basins, plateaus, coasts, deltas | the sim (sampled fields, variable density, §8c) |
| `band5` | climate, rock record, life regions, plates | — (the simulation) |
| `band6` | climate belts, continents, oceans, sky | — (the simulation and the sky table) |

**What this changes:**
- **Band 0 is designed first**, as a target look: a few reference scenes
  (a lava field, a pale-mat shore, a burned slope, a weird forest),
  drawn or mocked, with the list of inputs each needs. The inputs list
  then becomes the per-cell record S6 and S5 must provide.
- **The detail functions are built inside-out.** Band 0–1 materials and
  instances are specified first, then the landform bands that place them.
  Each band is a stateless function, so revisiting is exact.
- **Body plans and roles (§1) meet terrain at band 0.** Creatures and
  plants at body size are where §1's work becomes visible, and where
  procedural 3D organisms land.
- **Microclimates (§3) belong to bands 0–2.**
- **The camera** can go all the way down. A person-height view is the
  closest layer, not something the LoD happens to reach.

**Limiting overall scale: a maximum planet size set by human-scale
performance** (owner, 2026-12-11). Band 0 must run well on every world
the game allows, so the largest planet is capped by what band 0 can
afford, not by physics. A bigger radius costs in three places:
- **LoD depth:** a cube face edge is about π/2 × R. With 33×33 tiles at
  ~1 m spacing (~32 m tiles), Earth needs about 18 levels from face to
  band 0. Each doubling of the radius adds one level, more selection and
  morph work, and a little more f32 pressure.
- **The sim:** a fixed sample count makes cells grow with R, so more of
  the view is synthesized and less is simulated. A fixed cell size makes
  sim cost grow with R², about 4× per doubling.
- **State:** the marks budget and any baked tiles scale with area.

So:
- **The cap is `planet.radius`'s `max`** in `crates/sim/data/knobs/planet.toml`,
  the one source of truth. Today's value (about 3× Earth's radius when
  this was written) was set for physics range, not performance.
- **It is derived, not guessed:** a frame-bench view at band 0 (person
  height, on the busiest scene from the band 0 spec) runs on a world at
  the cap, and must meet LD6's frame target (under 16.7 ms at the 99th
  percentile). A test fails if the knob's `max` is above the largest
  radius that passes. The sim step budget at that radius is checked the
  same way.
- **Suggested starting cap:** Earth's radius (6,371 km), lowered if the
  bench says so. Scenarios and generation clamp to it, and Earth imports
  sit at the cap.
- **A smaller default world** stays an option on top: a Mars-sized world
  saves about one LoD level and gives ~2× finer cells for the same sample
  count.
- **Bands stay few and generous:** about one per factor of 10, each with a
  hard octave count and frame budget, so no band covers two orders.

**Precision:** human scale on a planet needs camera-relative positions
in f64 on the CPU, with tile-relative f32 in shaders (the LoD plan's rule
taken all the way down) and noise domains split into a tile origin and a
local part.

### Marks: a little state so changes stick

Stateless generation alone forgets history that isn't in the sim's
fields. A sim cell is ~120 km, so a 2 km crater, a burn scar, a lava
flow, a landslide or a river diverted around a ridge changes the cell's
numbers a little but its *shape* not at all. Marks keep that shape.

- **What a mark is:** a record with a kind, a position in its plate's
  rest frame (so it rides with the crust), a size, an orientation, a
  birth time and a few kind-specific parameters. Kinds are data in
  TOML, with their landform and look rules beside them.
- **Kinds to start with:**
  - impact craters and ejecta (the [impacts plan](deprecated/impacts-plan.md)'s
    "craters that stay" already lists up to 16 fresh ones);
  - lava flows and new cones;
  - fault-rupture scarps (from §3's events);
  - burn scars;
  - landslides;
  - river avulsions and diversions;
  - player-raised or player-lowered ground.
- **Each mark has a band** (from the scale ladder) and a budget per
  band. Big marks (a crater, a lava field) live long. Band 0–1 marks (a
  burned stand, a fresh landslide, a trampled shore) are few, short-lived,
  and made only by events and actions, never by the camera.
- **Who makes them:** the sim, when an event happens (§3's events layer
  is the detector), and player actions. Marks are sim state, saved in the
  snapshot and deterministic. The viewer never invents them.
- **How they're read:** the stateless landform and look functions take
  the marks near a point as one more input. A crater mark carves its bowl
  and lays its blanket in the detail function. The cell-scale effect
  (crater lake, drainage change, dust) stays in the sim, as it does
  today.
- **How they age:** each mark fades by the sim's own rates (erosion,
  plant cover, space weathering, as `impacts.ejecta_fade_yr` proposes).
  A faded mark is folded into its cell's landform record (for example,
  "cratered terrain, density x") and removed. The count stays inside a
  budget: a knob, *suggested default* a few thousand planet-wide, with the
  oldest and smallest folded first when it overflows.
- **What it gives:**
  - **Revisiting:** come back after 50 Myr and the crater you made is
    still there, eroded, breached and filled with a lake, because that is
    what its mark and the sim's erosion say.
  - **Player changes stick,** at the scale the player sees them, which
    is the point of §2's actions.
  - Natural history shows up as the same marks, so a planet's surface
    becomes a readable record.
- **Fits the rules:** actions are inputs to the physics (a mark records
  a physical event; it isn't painted on), one source of truth (kinds in
  TOML), and determinism (sim state, fixed budget, ordered folding).

### What "sampling-based" can mean, from small to large

**a. A sampling interface (decouple first).** Everything outside the sim
that reads cells (render bakes, LoD tiles, picking, the companion window,
Luau context, and the detail functions above) goes through one
`sample(field, point)` call. It returns a
smooth interpolation over the nearest samples (barycentric over the
Delaunay triangle, or a short radial kernel), never "the cell's value".
The sim is unchanged. Readers no longer depend on the grid, which is the
precondition for every step below. This also makes §4's dithered bake the
default behaviour instead of a special case. It is cheap, and it can be
done now.

**b. Blue-noise points instead of the icosphere.** The same number of
samples, spread by Poisson-disk sampling from the world seed, with the
graph built from their spherical Delaunay triangulation. This gains more
than looks: on an icosphere, flow routing, diffusion and fronts lean
toward the grid's six directions (straight river runs, hexagonal coasts
and ranges). An irregular graph has no preferred direction, so rivers
meander and coasts fray on their own. The costs:
- The point set and triangulation must be bit-identical on every platform
  (generate them with `sim-core::rng`, and use exact or integer
  predicates). A deterministic Delaunay is the main build risk.
- Cell areas and edge lengths vary, so every flux needs proper weights
  (most already use them through the mesh's adjacency, but this has to be
  audited).
- Each seed gets its own mesh, so worlds change. That is
  [allowed](deprecated/roadmap-2026-12-06.md#settled-kept-for-reference). The snapshot format
  changes.

**c. Variable density.** The same point set, denser on continents, coasts
and steep relief, sparser over abyssal plains. DESIGN 10 option 1
estimates about 2× finer land at the same count. The density must come
from sim state, never the camera, so results don't depend on where the
player looks.

**d. Moving samples (particles).** The samples ride with the crust and
the mesh is rebuilt from them: DESIGN 10's hybrid. This removes the
rest-frame resampling (and its streaks and ghost crust) and lets
deformation emerge. It is the largest step, and the one DESIGN 10
already phases.

### Where it fits

Retiring the patch changes the roadmap in several places:
- G2's phase 6 (the 102 km patch inside tiles) becomes interim.
- The impacts plan's "craters that stay" becomes the first mark kind.
- The close-up look, rock to ground phase 8, and vegetation C retarget
  from the patch to sample points.
- S6 (tier 1 rock record, landform record) becomes the critical path for
  close-up detail.
- DESIGN 10's hold is worth lifting at least for steps a and b.

Order:
1. **Band 0 first, as a spec:** reference scenes and their input lists,
   which become the requirements for the outer bands and for S6. Also
   step a (the sampling interface), before LoD 3–5 and G4 add more cell
   readers.
2. **Marks, starting with craters:** it absorbs the impacts plan's
   "craters that stay" and removes `CRATER_RATIO`'s hand copy on the way.
   Then lava, scarps and burns as §3's events land.
3. **Move the patch's jobs one by one** into the stateless stack (table
   above), each behind a switch, so the patch keeps working until the
   last job has moved.
4. **Retire the patch** (`sim::patch`, `patchview`, the phase 6 textures).

Steps b–d run in parallel as DESIGN 10. Step b is a smaller, separate
step from particles, with a gameplay benefit (natural rivers and coasts)
of its own. Suggested prototype, following DESIGN 10's phase 1:
`sim-core` gets a seeded spherical Poisson-disk point set and a
deterministic Delaunay, and an example runs erosion and routing on it
beside the icosphere, compared with the `compare` statistics
(hypsometry, river length distribution, plate stats). No production
change until it holds up.

## 9. Actions as a roguelike, not an RTS budget

### The idea (owner, 2026-12-11: "feels better", the preferred direction for planning)

Move the action model from an RTS or SimEarth-style budget (credits flow
in, spend them on any tool at any time) toward a roguelike: a world is a
run, choices are offered rather than bought, and a run can be lost.

### What exists

- **Credits:** income from the biosphere (`rules/credits.luau`) and
  one-off milestone bonuses, spent on tools priced in `rules/actions.luau`.
  All tools are open from the start.
- **DESIGN's cost ladder** (directness × spatial × temporal × certainty,
  with lead-time discounts) is written but deferred (DESIGN 11/12).
- **Saves:** quick save and load, named saves, scenarios with exact
  snapshots. No key throws a world away.
- **Forecasts are free** (DESIGN, "Why planned, precise actions pay off").
- **Game mode switch** (E11): snowglobe, fast and toy-like, versus
  gameplay, paced for decisions.

### What "roguelike" would mean here

- **A run is one planet,** from its start (Hadean, or a scenario) to an
  end: a goal reached (per-scenario goals, DESIGN 39: complex life on
  land, a society, an order you carried through three mass extinctions)
  or a loss (sterilized, locked in a snowball, a runaway greenhouse, the
  adopted order extinct). Runs are about 1–2 hours, which matches the
  timescales plan's gameplay pace.
- **Actions are drafted, not bought.** At decision points (era
  boundaries, milestones, mass extinctions), the planet offers a choice
  of one of three actions or upgrades. The player builds a *kit* over the
  run. A comet-steering world plays differently from a mantle-plume
  world.
- **Charges and energy, not a bank.** Each action has charges, or draws
  on an energy pool that the planet refills (volcanism, impacts, the
  biosphere). §2's energy pricing survives as how far a charge goes:
  hitting a ripe spot (high leverage) gets more out of one charge.
- **DESIGN's cost ladder becomes the upgrade ladder.** Precision is
  something you draft: "comets land within 200 km", "plumes arrive 10 Myr
  sooner", "a lineage edit keeps its spread". The broad, cheap version of
  an action comes first. The precise version is a rare upgrade, so skill
  shows in timing and leverage, not in a bank balance.
- **Milestones become meaningful** (§1's complaint): reaching one is a
  draft pick, not a fixed bonus. What life does changes what you can do
  next, and the milestone belongs to the order that reached it (§1d).
- **Relics, or world traits:** persistent run modifiers, some offered and
  some rolled at start. Examples: a large moon (strong tides, stable
  obliquity), a hot young star, a volatile-rich crust. They reuse knobs
  and scenarios, so they need no new physics.
- **Meta-progression is knowledge, not power:** the codex fills across
  runs with innovations, body-plan attractors, orders and landforms you
  have seen. Each needs to be seen once to be named and once to be
  understood. New starts and action families unlock by discovery, never
  by stat boosts. This fits DESIGN's hidden innovation tree ("the player
  learns it by watching it unfold") and the notes' "tune for cost, not
  creep".
- **Permanence:** no reload inside a run. Saves become suspend-and-resume
  only. This matches §8's "player changes stick": both make each action
  final.

### Example: the nearby supernova card (owner, 2026-12-19)

A natural fit for a drafted action ("card"): rare, dramatic, one charge,
and it connects the sky to life. Draft, all numbers to be tuned:

- **As a card:** you pick the moment, and distance is the dial. Far is a
  spectacle with a light dusting of new elements. Near strips ozone, harms
  life on land and in shallow water, and spares deep water, rock and
  burrowers. Too near can end the run.
- **Leverage:** worth little on a thriving world. Worth a lot when one
  order crowds out the rest, since it opens ways of life on the surface.
- **Upgrades:** foresight (a red giant swells in the sky some Myr ahead),
  a chosen distance, a shield (thicker ozone or a strong field first).
- **As an event too:** the same thing can come unasked, rarely, with the
  giant star as the warning, so players learn what the card does by
  surviving one.
- **On screen:** the star flares over the stars, by day too, then leaves a
  nebula that fades over the next steps.
- **Needs:** stars as single points and the event itself ([roadmap](roadmap.md),
  "Stars"), and ozone as something the sim tracks and surface life feels.

### What it changes or conflicts with

| Existing | Roguelike version | Conflict? |
|---|---|---|
| Credits income from biomass and diversity | Energy pool and draft picks; biosphere health refills energy | Replaces `credits.luau`'s spending role; income still makes sense as energy refill |
| All tools open | Drafted kit | New: pools and rarities as data (TOML) and Luau |
| Cost ladder (DESIGN 11/12, deferred) | Upgrade ladder | Reuses the idea; un-defers it in another form |
| Free forecasts | Keep free (they are the planning tool), or make deeper forecasts a drafted upgrade | Owner call; DESIGN calls them free |
| Quick save and load, scenario snapshots | Suspend-only inside a run; snapshots stay for scenarios, sandbox and tests | Conflicts with quick load in gameplay mode |
| Snowglobe and gameplay modes (E11) | Snowglobe stays the sandbox; gameplay becomes the run | Fits: two modes already planned |
| Declarative play (exploratory) | A drafted "controller" relic could be its first form | Fits loosely |

### A hybrid worth trying first

**Draft for access, energy for use.** Keep a single resource (energy,
refilled by the planet: today's income formula, renamed and retuned),
but gate *which* actions exist, and how precise they are, by draft picks
at milestones and era ends. This keeps today's tools and rules working,
tests whether drafting makes milestones matter, and doesn't need
permadeath to try. Permadeath and suspend-only saves can come later as a
gameplay-mode setting.

### Where it fits

- A Luau-first prototype: a draft table in TOML (action, rarity,
  upgrades, which milestones offer it), a `rules.draft` hook in a new
  `rules/draft.luau`, and a pick panel in the UI (U2). It uses the existing
  tools and milestones, and needs no sim change.
- It pairs with per-scenario goals (DESIGN 39), which define a run's win
  and loss, and with timescales' gameplay mode.
- It makes §1 (orders worth following, milestones that matter) and §2
  (energy, leverage, feel) part of one loop instead of separate polish.

## Against the roadmap

| Direction | Nearest package | Gap |
|---|---|---|
| 1 Life with stakes | S5, DESIGN 2 in S4, DESIGN 4 | The order as the unit of simulation, with statistics below it, is new and reshapes S5. Bottleneck cost, punctuated equilibrium, exclusion, adopted clades, role table and income formula are not planned anywhere |
| 2 Energy costs and feel | DESIGN 11/12 (deferred) | The deferral itself; energy and leverage pricing is new |
| 3 Events and microclimates | S4 fire, S6 faults, close-up look | The events layer is new; stateless microclimates are new |
| 4 Landforms | LoD 3–5, S6 | Mostly planned; detail-density cap and dithered bake are new |
| 5 Map modes | — | Schematic, contour, watershed, pressure layers are new |
| 6 Look | V4, G4, L2 | Saturation knob and water-optics target sharpen existing items |
| 7 Engineering | U3, crate split | Mostly done or not worth it; roaring for §1c |
| 8 Replace the patch | DESIGN 10 (on hold), G2 phase 6, S6, rock to ground 8, vegetation C, impacts plan 5 | Retiring the patch, the human-scale-outward scale ladder, marks (persistent local history), the sampling interface, sub-cell channels, and blue-noise points separated out from particles are all new |
| 9 Roguelike actions | DESIGN 11/12 (deferred), DESIGN 39 goals, E11 modes, U2 | New: runs, drafted kits, an upgrade ladder, knowledge as meta-progression, suspend-only saves |

## Suggested order

1. **Measure life first:** generalist spread, lineage counts over time,
   how fast bottlenecks are escaped, on three seeds. Without numbers,
   tuning §1 is guesswork.
2. **Cheap gameplay slice, in Luau and knobs:** the specialization income
   formula, punctuated-equilibrium knobs, adopted clades in the field
   guide and tree, and milestones credited to a clade.
3. **Watershed and contour layers** (small, from existing data), the
   saturation knob for V4, and the **sampling interface** (§8a) before
   more cell readers are written.
4. **Events layer** (app-side), then energy and leverage pricing plus
   action feel. If roguelike actions (§9) are taken up, prototype the
   hybrid (draft for access, energy for use) here, in Luau, with
   per-scenario goals as win and loss. Item 4 needs the owner to un-defer
   DESIGN 11/12 or replace them with §9.
5. **Sim work:** orders as the unit with statistics below (§1h) first;
   bottleneck cost, punctuated equilibrium and competitive exclusion
   (with roaring masks) then mostly fall out of it; then the role table
   feeding stand-ins and vegetation. After
   S2, alongside S5.
6. **Replace the patch** (§8): the band 0 spec and the sampling
   interface first, then marks starting with craters, then move the patch's
   jobs one at a time as S6 and LoD 3–5 land, then retire it. In
   parallel, the **blue-noise mesh prototype** (§8b) as an example
   outside the game.
7. Graphics items stay in G3–G5 as planned, with this page's targets
   added.

## Questions for the owner

1. Un-defer the game loop (DESIGN 11/12) so §2 can start? *Default:*
   keep it deferred, but do step 2 above, which needs no cost ladder.
2. Replace diversity with specialization in income, or blend the two?
   *Default:* blend, half and half, as a knob in `credits.luau`.
3. Slow life with punctuated equilibrium (default) or with a global rate
   knob?
4. Old saves loading with defaults (`serde(default)`) versus refusing them
   (today)? *Default:* keep refusing until the format settles.
5. "Diagenic": diegetic (shown in the world) as read here?
6. Lift DESIGN 10's hold for a blue-noise mesh prototype (§8b), keeping
   particles (§8d) on hold? *Default:* yes, since the patch is no longer
   the cheaper route to close-up detail.
7. Is synthesized sub-cell detail (rivers, rock, microclimate that follow
   the sim but aren't simulated at 200 m) acceptable as the patch's
   replacement, or must some of it emerge from simulation? *Default:*
   synthesized, with variable density (§8c) as the hedge.
8. Maximum planet size: capped by human-scale performance through
   `planet.radius`'s `max`, with a band 0 bench test that fails if the
   cap is too large. Start the cap at Earth's radius? Also make a smaller
   planet the default world? *Default:* cap at Earth's radius pending the
   bench; keep Earth-sized as the default world.
9. Marks budget and kinds: a few thousand planet-wide, starting with
   craters, lava, scarps, burns, landslides, avulsions and player
   terrain edits? *Default:* yes.
10. Unit of simulation for life: the order, organized by realm and
    trophic tier (a few hundred at most, slots per tier from energy and
    variety), with species, genera and families as statistics and drawn
    on demand? *Default:* yes, ~10 % trophic efficiency, worlds starting
    with vents and sunlit sea, notable species kept as named records.
11. Actions: keep the RTS budget, try the roguelike hybrid (draft for
    access, energy for use), or go full roguelike (runs, permadeath,
    suspend-only saves in gameplay mode)? Are forecasts still free?
    *Default:* prototype the hybrid in Luau; forecasts stay free;
    snowglobe stays the sandbox with saves. *Owner leans roguelike
    (2026-12-11).* How far (hybrid or full) is still open.
