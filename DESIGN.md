# planetsim: design notes

A planet-scale god game in the spirit of SimEarth, with a physically grounded
simulation. The player is an all-knowing controller who spends credits to act on
the planet.

## Design pillars

1. **The planet simulates itself.** The player nudges the planet; the physics
   does the rest.
2. **Broad and vague is cheap. Precise is expensive.**
3. **Every action echoes.** Effects show up second, third and later, over
   millions of years.
4. **Leverage beats effort.** One well-planned, well-timed, precise action beats a
   stream of pushes. The planet itself punishes meddling. No arbitrary penalty
   rules.

## Layout

| Path            | What it is                                                                            |
|-----------------|---------------------------------------------------------------------------------------|
| `crates/sim`    | Pure Rust simulation. No rendering and no scripting. Deterministic, runs headless, tested. |
| `crates/rules`  | Game layer: credits, actions, goals. Hosts Luau (through `mlua`) and exposes the sim to it. |
| `rules/`        | Game rules in **Luau**. Hot-reloadable.                                               |
| `app`           | Front end: globe-to-closeup map, UI panels.                                           |

Split: **physics is written in Rust, the game is written in script.** Script never
runs per cell. It reads summaries and issues actions.

## The action model

### Actions are inputs to the physics, never outputs

An action may change only **forcings, parameters, or matter and energy in the
world**: solar constant, orbital elements, volcanic outgassing rate, the impactor
flux, a mantle plume, an impact event, a seeded species. **No action may write a
result directly**, such as setting a cell's temperature or placing a river.

This one rule is what makes pillar 3 work. An impact does not "make a crater". It
delivers kinetic energy and mass at a place. The simulation turns that into:

```
impact ─► crater + ejecta (topography)  ─► new drainage, crater lake, decades of local erosion
       ─► dust/sulfate in the stratosphere ─► albedo ↑ ─► cooling for years
       ─► cooling ─► sea ice ↑ ─► albedo ↑ (amplifying) ─► possible glaciation
       ─► glaciation ─► sea level ↓ ─► rivers cut down to a new base level ─► sediment pulse to the coast
       ─► ice melts ─► ground rebounds as the ice weight comes off ─► rivers cut down again over ~10 kyr
       ─► mass extinction ─► species diversify again over ~Myr into the emptied niches
```

The chain above is not scripted anywhere. It falls out of the coupled systems.
That puts a requirement on the simulation: it must include **slow reservoirs**,
which are what make effects ring through time:

| Reservoir                         | Time scale    | Why it matters                                          |
|-----------------------------------|---------------|---------------------------------------------------------|
| Atmospheric heat                  | years         | quick response                                          |
| Upper / deep ocean heat           | 10² / 10³ yr  | delayed warming or cooling, "committed" change          |
| Ice sheets                        | 10⁴ yr        | albedo feedback, sea level, the ground sinking under ice and rebounding |
| Ground rebound after ice or erosion | 10⁴ yr      | delayed uplift that makes rivers cut down again        |
| Carbon in soil, ocean and rock    | 10⁵–10⁶ yr    | **silicate weathering thermostat**, the planet's master stabilizer |
| Sediment stored in valleys and on the shelf | 10⁴–10⁶ yr | erosion pulses released long after their cause |
| Topography / plates               | 10⁶–10⁸ yr    | mountains set rain shadows, and with them climate      |
| Biodiversity                      | 10⁶ yr        | slow recovery, and adaptive radiation into emptied niches |

### Every number is a knob

The simulation has **no hard-coded constants**. Every coefficient is a named
knob in `crates/sim/src/knobs.rs`, with:

- units and a valid range;
- a category: Planet, Atmosphere, Surface, Interior, Generation, Numerics;
- **Earth values as defaults** wherever Earth has one.

The rules layer reads and writes knobs by key (`planet.obliquity`,
`atmosphere.static_stability`, `interior.collision_uplift`, …). It decides
which knobs are player actions and what each costs, using the cost ladder
below. The forecast fan shows the feedback. Physics-derived knobs come before
fitted ones. For example, insolation is computed from obliquity, and wind belts
from rotation rate, rather than using a fixed Earth curve.

### Cost = what you can control, not how big the effect is

Price the **push**, not its consequences, so triggering a tipping point is cheap.
Every action has a precision profile, and cost grows with each kind of precision:

```
cost = base × directness × spatial × temporal × certainty

  directness : 1  tweak an upstream setting (perturb the outer comet belt, let a star pass by)
               4  set the rate directly (raise the bombardment rate)
              16  make a specific event happen (an asteroid at a time and place)
  spatial    : (planet area / target area)^α      α ≈ 0.3–0.5
  temporal   : 1 if the effect arrives "sometime this epoch", rising as the window shrinks
  lead time  : targeted actions get cheaper the further ahead they are ordered (see below)
  certainty  : the player can pay to narrow the outcome's variance; cost ∝ 1/σ
```

Example on the user's asteroid ladder (relative costs, to be tuned):

| Action                                   | Directness | Where     | When     | Outcome          | ~Cost |
|------------------------------------------|------------|-----------|----------|------------------|-------|
| Solar output +0.5 %                      | parameter  | planet    | gradual  | certain, slow    | 10    |
| Disturb the outer comet belt             | upstream   | planet    | 1–20 Myr | random count     | 15    |
| Raise the bombardment rate ×3 for 5 Myr  | rate       | planet    | this epoch | random places  | 60    |
| Asteroid, 10 km, in this region          | event      | ~10⁶ km²  | ±10 kyr  | ±500 km          | 400   |
| Asteroid, 10 km, exactly here, now       | event      | point     | now      | exact            | 2500  |

Imprecise actions are **sampled by the simulation**: the deterministic RNG decides
where the comets fall. The player buys a probability distribution, and pays more
to make it narrower.

### Why meddling costs you: natural penalties only

There are no habituation multipliers and no rules that tax repeated actions. All
of the cost of meddling comes from three things the simulation does anyway:

1. **The planet pushes back.** Stabilizing feedbacks absorb any sustained push.
   Pump CO2 and rock weathering draws it back down over 10⁵ yr, so holding a
   change means paying for it again and again. Retune the feedback itself, for
   example with a land plant that weathers rock faster, and the change maintains
   itself.
2. **You end up chasing side effects.** Every push spreads through the coupled
   systems. Broad, cheap actions spread widely, so the side effects are
   widespread and messy. Fixing them takes more broad actions, which cause more
   side effects. The cost is the spiral, not a rule. Cheap fixes look cheap only
   until you count the bill for chasing their consequences.
3. **Life suffers from fast change, not from change.** Losses to biomass and
   diversity scale with the *rate* of environmental change compared with how
   fast species can migrate and adapt. This is real ecology, not a game rule.
   Slow change is tolerated; a jittery planet run by constant meddling
   collapses. Since credits come from the biosphere (below), meddling drains
   your own income.

### Why planned, precise actions pay off

Expensive targeted actions should be the skilled play. They win on three counts:

1. **They're clean.** Precise actions have small, local side effects, so there's
   little to chase afterwards. Their total cost is often below that of the cheap
   broad option.
2. **Lead time is physical leverage.** A targeted event ordered far in advance
   needs only a small nudge:

   | Action              | Physics of the lead time                                                                 |
   |---------------------|------------------------------------------------------------------------------------------|
   | Targeted asteroid   | The nudge needed to steer it ∝ 1/lead time, so ordering early is cheap. But the predicted impact point drifts with lead time, so long-range orders need a mid-course correction (cheap if made in time, expensive if made late). |
   | Mantle plume        | Takes ~10–30 Myr to rise. Seed it early under the right spot and it arrives just as the plate above thins. |
   | Seeding a species   | Spreads at its own pace. Seed it at the edge of a newly opening biome. |
   | Diverting a river   | Cheapest when the river is already about to break out of its course on its own: a nudge at that moment. |

   So the skill loop is: forecast, commit early, correct cheaply, and arrive on
   time. Panic orders at the last moment cost the most.
3. **Timing at tipping points.** Near a tipping point the planet's resistance
   falls, which shows up as slow recovery and rising variance. The same
   precise push at that moment produces a lasting change in state. The
   all-knowing player can see this as a **fragility layer** on the map, derived
   from those statistics, and can plan around it.

**Forecasting** is the planning tool. Because the simulation is deterministic,
the game can branch it and run a cheap low-resolution preview forward.
**Forecasts are free.**

Free forecasts must not solve the game. So a forecast never sees the real
future's random numbers. It runs an **ensemble**: several branches, each with
its own guessed seed. It shows the spread of outcomes, not *the* outcome. The
real timeline keeps a hidden seed. The physics (climate, erosion, plates) stays
fairly predictable for millions of years. Evolution does not (see below). The
further ahead the forecast looks, the more its branches disagree about life,
and so about everything life touches.

### Credits (working proposal)

- **Biosphere income**: ∝ biomass × diversity, per epoch. Penalty 3 above acts
  on this automatically.
- **Discovery bonuses** for emergent events: the first delta, an ice age, a
  supercontinent. They pay the same however they came about. A planned strike
  that triggers an ice age deserves its bonus.
- Optional **scenario goals**.

All formulas live in `rules/*.luau`.

```lua
action "comet_belt_perturbation" {
  directness = "upstream",
  scope      = "planet",
  base       = 15,
  apply = function(ctx)
    sim.impactor_flux:add_pulse { multiplier = ctx.rng:range(1.5, 4), onset_myr = ctx.rng:range(1, 20), decay_myr = 5 }
  end,
}

action "targeted_impact" {
  directness = "event",
  scope      = "point",
  base       = 400,
  -- order far ahead: small deflection, but the arrival point drifts until corrected
  cost  = function(ctx) return ctx.base * ctx.size_factor / math.max(ctx.lead_myr, 0.01) end,
  apply = function(ctx)
    sim.impactors:schedule { at = ctx.target, eta_myr = ctx.lead_myr, sigma_km = 50 * ctx.lead_myr, mass = ctx.mass }
  end,
}
```

### The default view: a fan of possible futures

The main screen shows the globe together with a strip of **forecast
timeseries**. Each one is drawn as a fan:

- **Past:** a solid line.
- **Present:** a "now" marker.
- **Future:** a spread of ensemble branches with median and percentile bands.

The bands widen with the horizon. Example series: mean temperature, CO2, ice
volume, sea level, biomass, diversity, credits per epoch.

- **The fan shows where the game is heading** (the trend) and **how uncertain
  that is**. Uncertainty is a quantity the player learns to read, not a hidden
  thing.
- **Proposing an action overlays a second fan** (preview vs. baseline), so the
  player sees second-order effects before paying. Broad actions visibly widen
  the fan; precise, well-timed ones shift it cleanly.
- **When the future is uncertain about life**, branches split into clusters. For
  example: "in 6 of 10 branches the dark ice algae take over and the ice
  retreats". That is the cue for a planned intervention.
- Ensemble runs **in the background on spare cores** and refreshes whenever
  something changes, with a low-resolution mesh and a few branches. Fans
  sharpen as more branches finish.

## Evolution: fast, weird, unpredictable

Life is the game's main source of surprise, and its main tool for building
self-regulating feedback loops.

### Model (fast: lineages, not individuals)

- **Ecoregions:** the mesh is grouped into ~2–5k regions, each holding a
  climate, substrate and light/chemical energy budget. The barriers between them
  (ocean, mountains, ice, deserts) are recomputed from the physics.
- **Lineages:** a few thousand species-level lineages. Each has a trait vector
  (~24 floats) and a population in each region where it lives. They are stored as
  structures of arrays and stepped in parallel with `rayon` every ~10 kyr.
- **Ecology:** growth from the region's energy budget, competition based on how
  much lineages' traits overlap, predation and parasitism along a trophic trait,
  and dispersal to neighboring regions that barriers slow.
- **Speciation:** lineages accumulate random trait drift. When a lineage's range
  is split (a rift opens, a river cuts through, sea level rises, a glacier
  advances), each separate part drifts on its own and becomes a new lineage.
  **Tectonics and erosion therefore drive speciation directly.** There is also a
  low background rate of speciation in place.
- **Extinction:** a lineage dies when its population collapses, or when change
  outpaces its tolerance traits (the rate-of-change penalty).
- **A phylogeny tree** is kept, pruned of minor extinct branches, for a
  tree-of-life view.

### Weird: traits that aren't Earth's

Traits are open-ended axes, not fixed Earth biology:

- **Energy source:** light, chemical (vents, rock), heat gradients, radiolysis,
  feeding on other life.
- **Medium:** water, ice, air, rock, brine, regolith.
- **Tolerances:** temperature, pressure, salinity, UV, desiccation.
- **Body:** size, mobility, colonial/individual, lifespan.
- **Chemistry:** pigment (albedo), what it excretes, what it binds or dissolves.

**Key innovations** are rare mutations that open a new trait axis or a new
niche. When one appears, an adaptive radiation follows. Many of them couple
straight back into the physics. **These are the feedback loops the player
learns to exploit:**

| Innovation (examples)       | Effect on the planet                                                      |
|-----------------------------|---------------------------------------------------------------------------|
| Rock-dissolving crusts      | Faster weathering, so CO2 drawdown and cooling. A new thermostat.         |
| Dark ice algae              | Lower ice albedo, so melting and warming.                                 |
| Reflective aerial mats      | Higher albedo, so cooling.                                                |
| Reef builders               | Carbonate burial, new coastlines, wave shelter.                           |
| Rooted / mat-binding life   | Slower erosion and wider, single-channel rivers.                          |
| Burrowers                   | Loosened soil, so more sediment and different deltas.                     |
| Methane makers              | A strong greenhouse effect while it lasts.                                |
| Lake productivity (eutrophication) | Organic sediment fills lakes far faster than rivers do: lake, then marsh, then meadow. Nutrient runoff from weathering and erosion speeds it up. |
| Shelf blooms → anoxia       | Nutrient-rich runoff feeds coastal blooms. Bottom waters run out of oxygen, so more organic carbon gets buried, which draws down CO2 (cooling). Dead zones also kill shelf life. A loop players can trigger or exploit. |
| Oxygen-like waste gas       | Poisons the old biosphere, then enables new energy sources.               |

What evolves is generated procedurally. Names and descriptions come from the
traits ("brine-dwelling chemotrophic lattice, colonial, pale"), so each world's
life looks different.

### Unpredictable, by design

Mutation and the order in which innovations appear depend on the hidden seed.
Small random differences grow through competition and radiation. Two forecast
branches can agree about the climate yet disagree about which lineage takes over
the land. That disagreement then feeds into albedo, weathering and erosion. Life
is why the far future stays uncertain even with free forecasts.

### A hidden innovation tree, plus competition

Evolution is mostly logic, not per-cell maths:

- **Innovation tree.** Each innovation (photosynthesis, multicellularity, hard
  parts, roots, flight, rock-dissolving chemistry, …) has prerequisites and an
  upkeep cost: energy, water or a nutrient. No lineage can have everything, so
  specialization comes out of the costs. The tree is hidden; the player learns
  it by watching it unfold. Seeds can weight or lock branches, which is where
  "weird" comes from.
- **Competition and specialization.** Lineages compete in proportion to how
  much their niches overlap. Generalists survive anywhere and lose head-to-head;
  specialists win their niche and die with it. Climate, substrate, light and
  nutrients set what each region pays out.
- **Pressure unlocks branches.** An innovation's chance of appearing scales
  with the pressure it would relieve, not with time alone: drought favours
  desiccation tolerance, crowded niches favour new energy sources, predation
  favours hard parts, cold favours antifreeze chemistry. This is a player lever.
  Buying a specific innovation is the precise, expensive end of the cost
  ladder, if it is offered at all. Creating pressure (cooling the planet, an
  impact, isolating a population, crowding a niche) is cheaper and indirect;
  what life invents in response is up to life.
- **Related lineages share innovations.** Transfer chance falls with distance
  on the tree of life (time since the lineages split): close relatives share
  readily (gene transfer, hybridization), distant ones almost never. Innovations
  spread through clades. The transfer rate is a knob per group (microbes high,
  complex life low), and diversity speeds innovation by giving lineages more
  relatives to borrow from.
- **Parallel and convergent evolution.** The tree is over traits, not
  lineages, so unrelated lineages under the same pressure can reach the same
  node independently (eyes, flight, C4 photosynthesis evolved many times on
  Earth). Related lineages share prerequisites, so the same pressure tends to
  produce the same innovation in several of them (parallel evolution),
  reinforced by sharing between relatives.
- **Carcinization: attractor body plans.** Some trait combinations pay off
  across many niches. Drift is biased toward an attractor once a lineage is
  near it, so several lineages independently fall into the same form.
  Attractors vary per seed, so each world has its own crab.
- **Migration.** Populations ride the crust: ecoregions and their populations
  move with the plates (the same rest-frame bookkeeping the crust uses), so
  drifting continents carry their life with them. Barriers come from the
  physics: oceans, mountains, deserts, ice, and climate a lineage cannot
  tolerate. Corridors open and close on their own: land bridges when sea level
  falls or plates collide (an interchange), rifts that split populations.
  Dispersal ability comes from innovations (flight, swimming, rafting,
  wind- and water-borne seeds) and sets which barriers a lineage can cross and
  how fast it spreads over the region graph.
- **What stays numeric is sparse.** Populations per (lineage, region), plus a
  few feedbacks into the physics (albedo, weathering, gases, erosion
  protection, organic burial). Cost is in data structures and branching, not
  floating point.

### As built (first version, `crates/sim/src/evolution.rs`)

- **Regions:** icosphere level 4 (2562 regions). Each gets temperature,
  rain, land share, soil and sea fertility, ice, light, hydrothermal vents
  (ridges, arcs, plumes) and its plate.
- **Lineages** (up to 240 alive) have a habitat (sea or land), an energy
  source (chemical, light or other life), a thermal niche, water need,
  dispersal, pigment, a hidden 4-D body-plan vector, and 19 innovations.
  Each has a density in every region.
- **Ecology:** capacity comes from the energy source:
  - vents and rock for chemical life;
  - light × nutrients × water for producers, with oxygenic photosynthesis
    ×3;
  - producer biomass × trophic efficiency for consumers.

  It is reduced by thermal fit, oxygen poisoning of anaerobes, a
  generalist cost and predation. Competition is Lotka–Volterra-like, within a
  guild, partly over one shared resource and partly by niche overlap.
- **Spread:** diffusion to neighbor regions, rare long founder jumps (more
  for fliers and spores), and plate motion carrying populations with the
  crust.
- **Speciation:** a range broken into separate pieces splits into separate
  lineages, and peripheral populations bud off with shifted niches.
  Speciation runs faster during the radiation that follows a key innovation.
- **The innovation tree:** each innovation has prerequisites and an upkeep.
  The chance of one appearing is the per-world weight × the pressure it
  relieves:
  - crowding → photosynthesis;
  - oxygen → respiration;
  - coastal crowding → desiccation tolerance (leaving the sea);
  - predation → hard parts and burrowing;
  - cold → antifreeze and dark pigment;
  - heat → reflective coat;
  - anoxia → methanogenesis;
  - and so on.

  Each world locks about 10% of innovations and weights the rest
  log-normally. Transferable innovations spread between co-occurring
  relatives, with a rate that falls e-fold per 30 Myr since they split;
  complex life shares at 2% of the microbial rate.
- **Carcinization:** 3 attractors per world in body-plan space, each with
  a prerequisite. Speciation pulls nearby body plans in, and arrival earns a
  capacity bonus. Independent arrivals are counted and announced.
- **Feedbacks** (scaled together by `life.coupling`):
  - O2 relaxes toward a level set by oxygenic biomass, with a residence of
    4 Myr. It is self-limited by photorespiration and by wildfires above
    0.25 bar.
  - CH4 comes from methanogens and is destroyed fast in oxygenated air.
  - Producers on land set the vegetation cover. Cover feeds albedo,
    evapotranspiration, dust, weathering and erosion protection. Bare
    continents are dusty, bright and erode faster.
  - Pigment changes albedo, rock-dissolving life speeds weathering, shelled
    sea life buries carbon, and burrowers raise erodibility.
- **Wood and coal.** Lignin (wood) lets land plants grow tall and shade
  out soft ones (crowding for light is the pressure). Wood that nothing
  can digest is buried as coal: a carbon sink that cools the planet and
  leaves oxygen behind. Lignin decay (the pressure is wood piling up in a
  decomposer's range) lets decomposers eat wood and closes the sink. In
  seed 2 at level 5, forests appeared at 2.5 Myr, coal burial drew CO2
  from 280 to about 120 ppm and raised O2 to 0.27 bar, and burial
  collapsed once decomposers spread (~35–110 Myr): a Carboniferous.
- **Tool use** (land animals, rare): ×1.4 capacity (niche construction)
  and wider founder jumps. A seed for later civilization play.
- **Starting biosphere** (`life.start`): 0 lifeless, 1 primordial (one vent
  chemotroph in anoxic air), 2 modern (the default: plankton, land plants,
  grazers, vent microbes).

  A primordial run (level 5, seed 1) reproduced Earth's early story on its
  own:
  1. Methanogens raised CH4 to about 1000 ppm, a greenhouse that warmed the
     planet while weathering drew CO2 down to a few ppm.
  2. Oxygenic photosynthesis appeared at 100 Myr. Oxygen rose, methane
     collapsed, the planet cooled from 18 to 7 °C, and 2/3 of lineages died
     out (a Great Oxidation glaciation).
  3. Respiration, multicellularity and land life followed.
- **Cost:** about 1–1.5 ms per world step at level 6. Life updates with the
  climate (every 5 steps).

Still to do: a tree-of-life view, eutrophication and shelf anoxia,
salinity niches, lineage-level forecasts, and player actions on life.

**Forecasts show the impact, never the cause.** Forecast branches run the real
evolution sim with different hidden seeds, so new innovations can emerge inside
a branch. The forecast shows only their footprint: a CO2, oxygen, albedo or
temperature fan that splits partway along. An innovation is named only when it
appears in the real timeline, which is the discovery moment and its bonus.
Branches may find different innovations from each other and from reality, so
forecasts can't be mined to reveal the tree. Reading "something living changes
the planet here, in some branches" becomes a skill.

### Acting on life (follows the cost ladder)

| Action                                          | Directness | Notes                                              |
|-------------------------------------------------|------------|----------------------------------------------------|
| Nearby supernova / solar flare cycle            | upstream   | Raises mutation rates everywhere and causes some extinction. Cheap and blunt. |
| Raise mutation rate in a region                 | rate       | Speeds up evolution locally.                       |
| Isolate a population (raise a ridge, divert a river) | event | Forces speciation where you choose.               |
| Seed a lineage / edit a lineage's trait         | event      | Precise and expensive. Lead time: seed it ahead of a biome that is opening up. |

Discovery bonuses include each new key innovation, the first life on land, the
first lineage living in air, and the first rise of a planet-altering gas.

## Simulation: several time scales, one planet

| Process            | Typical step  | Method (starting point)                                                         |
|--------------------|---------------|---------------------------------------------------------------------------------|
| Plate tectonics    | ~1 Myr        | Rigid plates on a sphere (Euler-pole rotation). Subduction uplift, rifting, collision mountain building. After Cortial et al. 2019. |
| Ground loading     | ~10 kyr       | The crust sinks under ice, sediment or water and rebounds as the load comes off (elastic plate with a slow viscous response). |
| Fluvial erosion    | ~10–100 kyr   | Stream-power law, solved implicitly with Braun & Willett 2013, plus hillslope diffusion and sediment transport and deposition. |
| Climate            | ~yearly mean  | Energy balance with ocean heat layers, moisture advection, orographic rain, ice and albedo. |
| Carbon cycle       | ~1 kyr        | Outgassing, silicate weathering (depends on temperature, runoff and fresh rock), organic burial. |
| Hydrology / sea    | per climate step | Sea level from ice volume and ocean basin volume; lakes from priority-flood. |
| Evolution          | ~10 kyr       | Lineages on an ecoregion graph (see "Evolution" above). Feeds back into albedo, weathering, gases and erosion. |

**Determinism:** a seeded RNG and fixed step order. A save file is the seed plus
the action log.

## Map: zoom from globe to close-up

**Two separate resolutions:**

1. **Global simulation mesh.** A geodesic (icosahedral) mesh. Its subdivision
   level is **chosen automatically at startup by a benchmark**: the finest level
   at which a full coupled step fits the frame budget at the chosen game speed.
   It can be changed later in settings. On a 3070-class machine, expect about
   160k–650k cells (~30–15 km spacing).
2. **Focus patch.** When the camera zooms below the global cell size, a nested
   high-resolution patch (for example 512² over the visible area) is simulated
   live. It takes its boundary conditions from the global mesh: inflow,
   uplift, climate. The patch is only for display and local detail; it does not
   feed back into the global simulation. The patch resolution is also set by the
   benchmark. Below the patch resolution, the renderer adds procedural detail,
   which is labelled as visual only.

**Rendering:** sphere tiles (quadtree on a cube sphere) whose level of detail
follows the camera distance. Data layers can be toggled: elevation, rain,
discharge, plates, ice, biomass, temperature anomaly, and provenance (the "your
footprint" view), and fragility (how close each region is to a tipping point).

**Front end: Bevy + bevy_egui, from the start.** Starting in eframe and switching
later would not save work. The 3D parts (sphere tiles, camera, shaders) would be
written against raw wgpu and then rewritten for Bevy. Only the egui panels would
carry over, and bevy_egui runs those as they are. The simulation lives in its own
crate, so the front end stays thin either way.

For iteration speed, dev builds use Bevy's `dynamic_linking` feature to keep
rebuilds short. Headless `sim` work (PNG exports, tests) never compiles Bevy at
all.

## First milestones

1. `sim`: geodesic mesh, elevation, Braun–Willett erosion under a static uplift
   field. Export an equirectangular PNG and check the rivers.
2. Benchmark harness that picks the mesh level automatically.
3. Climate (energy balance + moisture) and the carbon cycle with weathering.
   Test: the thermostat recovers from a CO2 pulse.
4. Rigid plates, uplift, ground loading.
5. `app`: Bevy globe with tiles that refine with zoom and with layer toggles; then the focus patch.
6. `rules`: Luau host, the cost formula with lead time, credits, the first
   actions (solar output, outgassing, comet belt, bombardment rate, targeted
   impact with mid-course correction).
7. Evolution: ecoregions, lineages, speciation when ranges split, the first
   key innovations that feed back into the physics (done, see "As built"),
   and the tree-of-life view (to do).
8. Free ensemble forecasts with hidden-seed branches, and the fragility layer.
