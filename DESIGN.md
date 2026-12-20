# planetsim: design notes

A planet-scale god game in the spirit of SimEarth, with a physically grounded
simulation. The player is an all-knowing controller who spends credits to act on
the planet.

**Concept, in one line (owner, 2026-12-01): SimEarth + SimLife + the
procedural parts of Dwarf Fortress.** Each one contributes a different layer,
as a genre touchstone only: the game borrows no names, art or content.
- **SimEarth:** the whole planet as a coupled system (crust, climate, ocean,
  atmosphere, life) that the player nudges rather than drives.
- **SimLife:** life as the thing to watch and shape: lineages, traits that
  evolve under pressure, ecosystems, and actions on life itself.
- **Dwarf Fortress (procedural side only):** a world that writes its own
  history and lore: generated names with meanings, field-guide entries,
  engraved plates, eras, named events and a chronicle, all derived from
  what the simulation actually did. Not its fortress or colony play.

**Feel and look (owner, 2026-12-01).**
- **Tools and interaction: CAD meets real-time strategy.** Precise,
  deliberate tools (snapping, measuring, construction lines, numeric entry,
  undo, selections and groups) with the immediacy of an RTS (select, then
  act on the map; hotkeys; queued orders; units of action you can see
  working). Fits the cost ladder: precision is a tool you pay for.
- **Data and presentation: Grafana/Datadog meets vintage natural science
  and retrofuture computing.** Dense, live, honest dashboards (time series,
  panels, alerts, drill-down), dressed as a naturalist's notebook and an
  old research terminal: engraved plates, ink and paper, serif and
  monospace, phosphor and amber. The field guide and plates are the
  natural-science side; the forecast fan is the dashboard side.
- **Guiding style (owner, 2026-12-05): brass and mahogany campaign
  furniture, leather, and minicomputers with high-resolution displays.**
  The expedition officer's field kit meets the lab's minicomputer: warm
  dark wood and oxblood or tan leather as the frames and panel grounds,
  brass for edges, hinges, rules, dials and the active state (engraved,
  not shiny chrome), and recessed screens set into them, crisp and
  high-resolution, where the live data glows (phosphor and amber on deep
  glass). Panels read as fitted cases and instrument bays, folding and
  latching; type is engraved labels on brass plates outside the screens,
  monospace inside them. Materials stay restrained and flat enough to
  read at 4K: texture as a quiet grain, never skeuomorphic clutter, and
  data always wins over decoration. This governs the theme
  (`app/assets/theme.toml`), window chrome, menus and the field guide.

When choosing what to build, a feature should strengthen at least one of
these three layers, and ideally tie two together (for example a mass
extinction that the physics causes, the life layer suffers and the history
layer names).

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

### Side thread: declarative play (exploratory, 2026-12-01)

*Status: an idea to explore alongside the main plan, not a change to it.
The current loop (credits, actions, forecast fans) stays the plan.*

Borrowed from infrastructure-as-code (Terraform's HCL): the player
**declares outcomes**, and a declarative layer works out which settings and
actions get there. The player says *what*; the planner proposes *how*.

```hcl
goal "breathable" {
  o2_bar   = between(0.18, 0.25)
  by_myr   = 300
  certainty = 0.7          # share of forecast branches that must agree
}

goal "keep_the_forests" {
  milestone  = "forests"
  keep_alive = clade("Dendrosomatales")
}
```

- **Plan, then apply.** `plan` searches for the cheapest set of ordinary
  actions (outgassing, solar output, impacts, actions on life) whose
  forecast ensemble meets the goals at the stated certainty. It shows a
  diff, as Terraform does: each action, its cost, the odds it buys, and its
  side effects on other goals ("this also ends the Lycozoic"). `apply`
  commits them as normal actions. The declarative layer gives the player no
  new powers; it is another way into the same action model and cost ladder.
- **Drift.** The planet is chaotic, so the real timeline drifts from the
  plan. The layer watches the forecast against the declared goals. When the
  odds fall below the certainty, it flags drift and offers a new plan, like
  `terraform plan` after a manual change.
- **It fits the pillars.** Wide tolerances and distant deadlines are
  cheap; tight ones are expensive ("broad and vague is cheap"). The planner
  looks for leverage points, not brute force ("leverage beats effort"). The
  diff shows the echoes before you pay ("every action echoes").
- **Modules and outputs.** Reusable bundles of goals ("a temperate garden
  world", "an ice age by 400 Myr"), and outputs that read the world's
  state back (O2, the dominant clade, the current era). These could be
  shared between players like Terraform modules.
- **Where it would live.** Goals are data, so Luau rules (`crates/rules`)
  can host them. Plain Luau tables could serve instead of an HCL-like
  syntax.

**How the planner might work.** Every evaluation is a forecast ensemble, so
the search must be thrifty. Options: short-horizon sensitivities (nudge each
knob, see how the goal metrics move) to rank leverage points first; then a
small derivative-free search (CMA-ES or Bayesian optimisation) over a few
actions, run in the background on spare cores or the Linux box. Milestone
odds (`Forecast::milestone_odds`) already give one kind of goal metric.

**Open questions.**
- Is it a power-user layer beside hands-on play, or a mode of its own?
- Does planning cost credits, or only applying?
- Should anything run on its own? A budgeted "reconcile" that re-applies
  plans automatically is close to an autopilot, which could take the
  player out of the game. Proposing plans without applying them keeps the
  player in charge.
- How do goals on life ("keep this clade alive") fit with life staying
  unpredictable by design?

**Kubernetes-style controllers (a second form of the same idea).**
Terraform plans once and waits for approval. Kubernetes runs
**controllers**: small loops that keep comparing the *spec* (desired) with
the *status* (observed) and act to close the gap, forever. On a chaotic
planet that suits long goals better than one-shot plans.

```hcl
controller "thermostat" {
  spec {
    watch    = global_mean_c
    target   = between(12, 18)
    actuator = outgassing            # the only knob it may turn
    budget   = 40 credits per 10 Myr
    interval = 2 Myr
  }
  # status, written by the game: observed 19.4 °C, Progressing,
  # last action +3% outgassing at 412.0 Myr, budget left 22
}
```

- **Spec and status, level-triggered.** A controller acts on the current
  gap, not on events, so it recovers from surprises (an impact, a bloom)
  without special cases. Its status shows conditions such as Ready,
  Progressing, Degraded or OutOfBudget, plus an event log, like `kubectl
  describe`.
- **The planet already runs controllers.** The carbon–silicate thermostat,
  plant weathering and ice–albedo feedback are natural reconcile loops.
  Showing them in the same form as the player's ("weathering: pulling CO2
  down, Progressing") teaches the player how the planet works, and the
  player's controllers join in alongside them. This is close to the Gaia
  hypothesis, played as a game.
- **Tuning is the gameplay, and lag bites.** Actions take effect over
  millions of years, so a naive controller overshoots and hunts: the
  climate swings back and forth because the player tuned it badly. Gain,
  interval and dead band are the player's settings. That puts "every action
  echoes" into the controller itself, and makes precise, well-timed control
  expensive and skilled, as the pillars want.
- **Bounded by design.** Each controller owns one or a few actuators and a
  budget (resource quotas and limits). Two controllers that want the same
  knob conflict, as two field managers do in server-side apply: the game
  shows the conflict instead of letting them fight silently. Every action a
  controller takes is an ordinary, priced action.
- **Operators for life.** Custom controller types defined in Luau, like
  Kubernetes operators and custom resources: "keep *Dendrosomatales*
  alive" might act by carrying populations to refuges or culling a
  competitor (the cull and carry actions on the `interact` branch). Mods
  could add new controller types the same way.
- **Terraform and Kubernetes together.** A plan sets up controllers rather
  than one-off actions; the controllers then hold the result against drift.
  Hands-on play stays: the player can act directly at any time, and
  controllers treat that as just another change to reconcile.

**Open questions for controllers.**
- Does a running controller cost upkeep (credits per Myr) on top of its
  actions?
- How much should the game help with tuning? Showing the controller's
  forecast response (does it hunt?) in the fan before deploying may be
  enough.
- Where is the line between a well-designed controller set and an
  autopilot that plays the game for you? Budgets, single-knob ownership
  and visible failure modes are the current answer.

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
- **Wildfire.** Each life region has a fire activity, 0–1: land plant
  cover (fuel) times flammability (oxygen above `life.fire_ignite_o2`,
  0.15 bar, more in oxygen-rich air; a dry season, scaled by
  `life.fire_wet`; warmth; no ice). The land-area mean is
  `LifeTotals::fire`. Above 0.01 it reaches the "first wildfires"
  milestone. The globe draws it as fire fronts on the night side. It is a
  picture, not yet a force: the 0.25 bar ceiling above is still the only
  standing fire feedback. The player can set land alight (E; Luau prices
  it, and forbids it in thin air), and that fire dies down over ~1 Myr.
- **Fire-making** (`fire_use`; needs tool use; not transferable). The
  pressure is wildfire where the lineage lives, plus cold. Fire-makers get
  ×1.3 capacity (`life.fire_use_gain`) and set their own land burning
  (`life.fire_use_burn`). Reaching it is the "first fire-makers"
  milestone.
- **Tool use** (land animals, rare): ×1.4 capacity (niche construction)
  and wider founder jumps. A seed for later civilization play.
- **Starting biosphere** (a scenario's `[life] biosphere`, keys in
  `biospheres.toml`): lifeless, primordial (one vent chemotroph in anoxic
  air), modern (the default: plankton, land plants, grazers, vent
  microbes).

  A primordial run (level 5, seed 1) reproduced Earth's early story on its
  own:
  1. Methanogens raised CH4 to about 1000 ppm, a greenhouse that warmed the
     planet while weathering drew CO2 down to a few ppm.
  2. Oxygenic photosynthesis appeared at 100 Myr. Oxygen rose, methane
     collapsed, the planet cooled from 18 to 7 °C, and 2/3 of lineages died
     out (a Great Oxidation glaciation).
  3. Respiration, multicellularity and land life followed.
- **Cost:** life and climate update every step (0.1 Myr) since
  2026-12-01, about 13 and 18 ms per step at level 6; forecast branches
  keep a 5-step cadence to stay cheap.
- **Game speed follows life** (viewer, `life_pace` in `app/src/simthread.rs`):
  4 Myr/s on a barren planet, 2 with microbes, slowing as oxygenic
  photosynthesis, multicellularity, land life, flight and tool use spread
  through the biomass, to about 0.2 Myr/s for a modern biosphere and 0.05
  with tool users. `[` / `]` bias it; zooming in slows it further (to 1/30
  near the ground), so the ground doesn't heave under a close camera.

Still to do (see also "Unfinished work" at the end): nutrient cycles (see the next section,
which also covers eutrophication and shelf anoxia), salinity niches,
lineage-level forecasts, and player actions on life.

### Planned: biochemistry limits and nutrient cycles

**Scope decision (2026-12-01).** Life is carbon chemistry in liquid water.
Chemistry largely forces this, so there are no simulation paths for other
chemistries or solvents. Molecular detail (genomes, codons, amino acids) is also
out: it is far finer than anything the player could see. Biochemistry is
modelled in layers:

1. **Forced by planet state, deterministic:** the habitability window and
   which metabolisms the available energy (redox, light, vents) can support.
2. **Major transitions, rare and gated:** oxygenic photosynthesis, complex
   cells, multicellularity. Each needs its preconditions plus luck and is
   irreversible.
3. **Frozen accidents, cosmetic:** rolled once per biosphere (pigment colour
   set by the star's spectrum, handedness). They make each world's life
   distinct without adding mechanics.
4. **Convergent forms:** the attractor body plans already built.

**Fixes to the current model (from a review on 2026-12-01):**

*Status: built on 2026-12-01 (branch evo-traits), except the boiling point's dependence on surface pressure. That needs the surface pressure passed in through `Environment` (world.rs), so for now `life.t_max` is a fixed 122 °C. Sea life sees the water temperature, which never drops below `life.sea_min_temp` (−1.8 °C) under ice. Defaults for rarity: oxygenic photosynthesis 0.5, multicellularity 0.5, tool use 0.08, the rest 1. Each innovation's upkeep and rarity are knobs `life.trait.<slug>.upkeep` / `.rarity`.*

- **A hard habitability window.** A lineage's preferred temperature currently
  drifts without bounds, so life can adapt to any temperature. Add knobs: a
  lower limit around −20 °C (brines stay liquid), and an upper limit at the
  lower of boiling at the current surface pressure and ~122 °C (the highest
  temperature any known organism tolerates). Sea life under ice stays viable.
- **A "complex cell" innovation** (eukaryogenesis): not transferable, very
  rare, and driven by luck rather than pressure. Multicellularity then
  requires it. Some worlds will stay microbial for billions of years (a
  "boring billion").
- **Rarity per innovation.** Add a `rarity` field to `InnovationSpec`, exposed
  as knobs: high for major transitions (oxygenic photosynthesis, complex
  cells, tool use), low for minor adaptations (pigments, antifreeze). This
  replaces the hard-coded `0.08` on tool use.
- **No canned constants in `capacity()`.** Turn these into knobs: the ice
  factors (0.3/0.85), the burrowing bonus (1.2), the rock-dissolving bonus
  (0.5), the multicellular bonus (1.3), the 0.2/0.3 energy floors, the 0.08
  above and the per-innovation upkeep values in `TREE`.

**Nutrient cycles.** Fertility is currently an index recalculated from
physics every step (`World::update_fertility`). Life reads it but never uses
it up, so it cannot create shortages or gluts. Replace it with stocks that
life draws down and returns:

| Nutrient | Source | Sink | What it adds |
|---|---|---|---|
| **Phosphorus** | Rock only: weathering, ash, dust | Burial in sediment; uplift and weathering return it | The long-term limit on life. Oxygen-free seafloors release buried P, so dead zones feed further growth (the feedback behind ocean anoxic events). |
| **Nitrogen** | Atmospheric N2, usable only once fixed; lightning fixes a little without life | Denitrification back to N2 in oxygen-free water | The short-term limit on growth. Fixation is costly and works poorly around oxygen. |
| **Iron** (proposed) | Dissolved freely in oxygen-free oceans; dust, vents | Oxygen rusts it out (banded iron) | Oxygen-making life starves itself of iron; dusty regions become hotspots. |

Sulfur and silica are deferred; they would follow the same pattern.

- **Ocean (proposed):** one well-mixed deep-ocean stock per nutrient.
  Regional surface supply = deep stock × upwelling, plus rivers and dust. The
  deep ocean mixes in ~1 kyr, so this is realistic at our timesteps, and the
  gyres and upwelling already computed do the work. Full transport by
  currents is the more expensive alternative.
- **Land:** a soil stock per ecoregion. Weathering, ash and dust add to it.
  Leaching and erosion carry it to rivers and then to the ocean.
- **Uptake and recycling.** Growth draws nutrients down and decay returns
  them. What is buried is lost until tectonics brings it back.
- **Limitation.** The scarcest nutrient caps growth: a smooth version of
  Liebig's law of the minimum, replacing the current fertility term in
  `capacity()`.
- **A per-lineage nutrient-demand trait (proposed)** that drifts at
  speciation. Fast, hungry growers use up a region, then slow, thrifty ones
  take over, so evolution pushes regions into shortage or surplus on its own.
  A separate N:P ratio per lineage is the finer alternative, probably too
  fine for the scope above.
- **Shortages create innovation pressure:** nitrogen fixation (new), rock-
  dissolving chemistry (existing) to mine P, iron scavenging, and root fungi
  that help plants take up nutrients.
- **Surplus becomes eutrophication.** Blooms decay, water loses its oxygen,
  complex sea life dies and buried P is released. This gives emergent dead
  zones and mass-extinction risk for the player to manage, and more organic
  burial draws down CO2.
- **Player actions** follow the cost ladder. Broad actions (dust storms,
  volcanic ash) are cheap. Targeted ones (iron-seeding one ocean region) are
  expensive, and their second-order effects arrive later as dead zones.
- All coefficients are knobs with Earth defaults. P, N and Fe each get a map
  layer.

**Open choices to confirm before building:** whether to include iron, the
ocean model (deep pool versus full transport), and the lineage trait (one
demand trait versus an N:P ratio).

### Planned: data-driven traits

*Status (2026-12-04, branch `life`; docs/deprecated/life-expansion.md): the table is
data, `crates/sim/data/traits.toml` (81 rows: the 24 landmarks plus 57
built only from channels). Trait sets are 128-bit masks. Effects are hooks
(the Rust mechanisms below) plus generic channels (capacity, optionally
scaled by a regional signal; cold and heat tolerance; predation; hunting;
disease; niche overlap; speciation; fire loss; photorespiration; size cap;
and the footprints weathering, bioturbation, carbonate, cover, albedo and
methane), folded once per lineage per step (`traits::Fold`). A channel acts
only where its trait's gate holds. New signals: dark, vent, dominance.
**Generated traits per world are built:** `rules/life.luau` makes about six
per new planet from the pressure × channel vocabulary, and
`traits::check_generated` enforces "adaptive and paid for" (no hooks, no
habitat or energy change, at least one channel relieving a signal the
pressure reads, upkeep at most 1 − `life.generated_price` × benefit).
`rules.discovery` pays credits for first appearances. Still open: axes
other than body size, mergers, per-world variants of authored traits, and
`on_extinction`/`on_merge` callbacks.*

*Earlier status: step 1 built on 2026-12-01 (`traits.rs`). Prerequisites, upkeep, transfer, the rank founded, pressure (gate plus weighted signals), effects on gain, transfer pigment, jumps and milestones are all data. Effects moved to data as well: each innovation lists `Effect`s (`traits.rs`), and `capacity()`, `feedbacks()` and `transfer()` check effects, not innovation names (13 effects; oxygenic, methane, wood and wood-eating are hooks). Still coded by name: `describe()` (to be replaced by bestiary text fragments). The starting biospheres moved to `data/biospheres.toml` (data-tables step G). The rewrite reproduced three reference runs byte for byte.*

Today each innovation is wired in by hand: an index in `innov`, an arm in
the `innovate()` pressure match and special cases in `capacity()` and
`feedbacks()`. Adding a trait means touching three functions. Instead,
traits become **data built from a small vocabulary of generic hooks**, so
new traits (including ones generated per world) need no new code.

**Two kinds of trait, one definition format:**

- **Switches** (innovations): on or off, with prerequisites, upkeep and
  whether they can be transferred, as now.
- **Axes** (continuous): a float per lineage with bounds, a drift size at
  speciation and a cost curve. Body size, nutrient demand, evolvability,
  attack, defense, ornament and dormancy are all axes. The thermal niche
  becomes one too.

**Each trait is described only in terms of shared vocabularies:**

- **Pressures it answers** (why it appears): the existing signals (crowding,
  cold, heat, aridity, ice, infertility, predation, coast, wood) plus new
  ones (each nutrient's shortage, UV, low oxygen, disturbance). The trait
  lists weights over them; the chance it appears is the weighted sum, as now.
- **Effects** (what it does), from a fixed list of channels:
  - capacity: a multiplier, optionally conditional on habitat, energy source
    or an environment signal (for example "× (1 + k·ice)");
  - tolerance: widening one side of a niche (temperature, salinity,
    aridity, oxygen, UV);
  - resource access: adding a term to the energy budget (vents, rock, wood,
    fixed nitrogen, mined phosphorus);
  - interaction: attack, defense, competition overlap;
  - movement: dispersal, founder-jump distance, which barriers it crosses;
  - planet feedback: emits or absorbs a gas (O2, CH4, CO2, N2), takes up or
    releases a nutrient, changes albedo, weathering or erodibility, or
    buries a sediment type (see the next section);
  - evolution: speciation rate, mutation size, transfer rate.
- **Upkeep** in the same channels, so every gain has a price.

**Generic rules replace special cases:**

- **Loss.** A lineage that pays a trait's upkeep while none of the pressures
  that trait answers are present has a chance to drop it, which founds a
  daughter lineage without it. This gives cave dwellers without pigment,
  flightless island species, stripped-down parasites, and land life
  returning to the sea.
- **Mergers (symbiosis).** Rarely, two lineages sharing a region fuse. The
  result takes the union of their switches and a blend of their axes. A
  merger of a host and a respiring microbe *is* the complex-cell transition.
  Lichens, coral with algae inside and nitrogen-fixing root partners arise
  the same way. The tree of life becomes a network, and the tree view must
  draw merge edges.
- **Density-dependent disease.** Mortality rises with a lineage's own
  density and with how much of a region it dominates. Monocultures crash;
  diversity recovers. When a land bridge or other corridor joins two biotas,
  disease spikes for a while (the plague of an interchange).
- **Body size** is the first axis built. Bigger lineages win competition but
  reproduce and speciate more slowly and die first in crises. Oxygen caps
  the maximum size (giant insects in high-oxygen eras). Small isolated
  regions pull size toward the middle (island dwarfs and giants). Crises
  select for small survivors, which radiate and grow again.

**Generated traits per world.** Each world also rolls a handful of new
traits from the vocabularies: pick a pressure, an effect channel that
relieves it, and an upkeep that scales with the gain. Traits must be
adaptive (the effect must relieve the pressure) and paid for, so the
generator cannot create a free lunch. Names and descriptions are built
from the parts ("cold-driven dark carapace: wider cold tolerance, lower
albedo, slower growth"). This replaces adding exotic traits by hand.

**Authored and generated traits mix freely.** Both are rows in the same
table and use the same channels, prerequisites, loss, transfer and merger
rules. They differ only in where the row comes from:

- **Authored landmark traits:** hand-designed, named, with tuned effects.
  These carry the recognisable story beats. Candidates beyond the current
  19: exoskeleton, endoskeleton, endothermy (warm blood), eyes, nervous
  system, lungs, seeds, carbon-concentrating photosynthesis (C4-like),
  nitrogen fixation, calcified shells, silica shells, venom, sociality.
- **Generated traits:** rolled per world to fill gaps and add weirdness.
  They can require authored traits ("needs exoskeleton") and authored
  traits can require them, so they slot into the same tree.
- **Per-world variants of authored traits:** a world can jitter an authored
  trait's numbers and re-skin its name and material (a chitin, silica or
  calcite exoskeleton), so landmarks stay recognisable without being
  identical everywhere.

**The vocabulary is designed from the authored list.** Each authored trait
is a test case for the channels. Most fit with a few extra channels:

- Endothermy: broad tolerance on both temperature sides, with upkeep that
  scales with the gap between body and environment temperature (needs a
  channel for upkeep conditional on the environment).
- Exoskeleton: defense, plus a body-size cap that depends on O2, plus a
  growth penalty (needs a channel that caps an axis).
- Eyes and nervous system: attack, plus faster dispersal, with energy
  upkeep.
- Seeds: dormancy, plus longer founder jumps and tolerance to drought.

**Escape hatch: named hooks.** A few traits own state or physics the
channels can't express: lignin (the wood stock and coal burial),
oxygenic photosynthesis (the O2 budget), methanogenesis (CH4), nitrogen
fixation (the N stock). Their rows name a hook (`hook = "wood"`), and the
hook is Rust code. The data still sets their prerequisites, pressures,
upkeep and knobs; only the special mechanism is code. Generated traits may
use channels only, never hooks, so the generator can't invent new physics.
A hook is the exception: add one only when an authored trait truly needs
new state, and try new channels first. Hooks stay in Rust, not Luau: they
run per lineage, per region, per step inside parallel loops and in every
forecast branch. Luau gets what runs rarely: loading the trait table at
world creation, and callbacks on rare events (`on_innovation_discovered`,
`on_extinction`, `on_merge`) for credits, discovery bonuses and naming.

**Where definitions live.** Earth's traits are a data table in the sim
crate. Every number in it is registered as a knob automatically
(`life.trait.<name>.<field>`), so the no-canned-constants rule holds by
construction. Moving the table to the Luau rules layer is possible later,
but keeping it in Rust keeps the hot path fast.

**Performance.** When a lineage gains, loses or merges traits, its
effects are folded into a cached per-lineage set of multipliers and
additive terms. `capacity()` and `feedbacks()` read the cache, so the cost
per step stays about where it is.

**Migration.** The current 19 innovations are rewritten as data first, with
no behaviour change: the seed-1 primordial run (methane greenhouse, Great
Oxidation glaciation, then respiration, multicellularity and land) and the
seed-2 Carboniferous run must reproduce. New traits come after that.

Later candidates for this system: arms races (attack/defense axes that
ratchet with upkeep), evolvability as an axis plus an innovation that raises
it, colonial superorganisms, and runaway ornaments that raise speciation.

### Planned: names, descriptions and lore (Dwarf Fortress / RimWorld style)

Today a lineage gets a fresh random name at every split (`genus()`), and
`describe()` builds one line: colour, place, diet and body ("Xalorin, a
pale vent rock-eating lattice"). Relatives share nothing, and nothing is
remembered. The goal is life you can read like a bestiary and a history.

- **Names that follow the tree (built, 2026-12-01).** Each lineage has a
  binomial name, genus plus species epithet ("Vashal ornu"), inside a
  family and an order (`Evolution::taxa`). Daughters keep their genus
  until it is older than `life.genus_span` (15 Myr), then found a new
  genus in the same family; families renew after `life.family_span`
  (60 Myr). Key innovations found higher ranks: major transitions
  (photosynthesis, predation, leaving the sea, multicellularity,
  methanogenesis, flight, wood, tool use) a new order, the rest a new
  family (`InnovationSpec::founds`). Family and order names come from the
  founding genus, the order's ending set by its energy source: genus
  Vashal → family Vashalidae → order Vashalales (producers), Vashalida
  (consumers) or Vashalota (chemotrophs). Names draw from their own
  random stream, so naming never changes the dynamics.
  `Evolution::describe` adds "(order › family)". Mergers will found new
  taxa the same way once built.
- **Common names** built from traits in the DF manner: a few prominent
  traits become compounds, with a body word chosen by body plan and diet
  ("glasswing", "ashback strider", "mire lattice", "giant cave crawler",
  "rockgnawer"). Size words come from the body-size axis (tiny … colossal).
  A world's lexicon picks a subset of synonyms so each world has its own
  flavour.
- **Bestiary descriptions:** a short paragraph assembled from sentence
  fragments, one slot each for appearance, habitat, diet, defence, behaviour
  and reproduction. ("A small creature of the cold shallows, covered in dark
  silica plates. It sifts drifting bloom from the water and burrows when
  hunted. Its young wait out droughts as hard cysts.") Each trait row
  carries its own fragments, so this fits the data-driven trait table:
  authored traits have hand-written fragments, generated traits get them
  from the parts of their recipe. Axes map to graded words.
- **Lineage biographies, RimWorld style:** a few lines drawn from the
  lineage's own event log. Descent, survived crises, lost and gained traits,
  migrations, mergers. ("Descended from the Vashal vent mats. Survived the
  Great Choking in deep refugia. Lost its pigment in the caves beneath the
  Ochre Range.") This needs a small per-lineage history list.
- **Named places.** Continents, seas, mountain ranges, island chains and
  rifts get generated names when they form, and keep them as they drift,
  in DF world-generation style ("the Ochre Range", "the Sea of Glass").
  Biographies and events refer to them. Continents and supercontinents
  follow the rules below.

**Continents and supercontinents.** Names attach to continental crust (the
per-cell `continental` flag in `tectonics.rs`), not to land above sea
level, so a continent drowned by high seas keeps its name, and a
continental shelf counts as part of it.

- **Cratons carry identity.** The oldest continental crust (from
  `age_myr`) is grouped into cratons, which survive many supercontinent
  cycles, as Laurentia and Baltica have on Earth. Each craton gets a
  permanent name. A continent is named after its largest craton, so names
  last through rifting and collisions instead of churning.
- **Tracking from step to step.** A continent is a connected group of
  continental cells. Each step, groups are matched to the previous step's
  by shared cells (cells ride their plates, so overlap is meaningful). The
  best match keeps the name.
- **Rifting.** When a continent splits, the piece holding the named craton
  keeps the name. Other pieces take their own craton's name, or a new name
  if they have none. Event: "the Vashal rift opens: Kerumax breaks away
  from Ornuvia".
- **Collision.** When continents join, the result takes the name of the
  biggest craton. The others survive as named regions inside it ("the
  Teki shield of Ornuvia") and return as continent names if it rifts
  apart again along the old seam.
- **Supercontinents.** When one continent holds more than a set share of
  all continental crust (a knob, default around 0.75), it gets a new grand
  name, built with a world-specific "all" prefix in its phonology, like
  Pangaea or Rodinia. Each assembly gets a different name. Its breakup is
  an event, and the fragments take back their cratons' names where they
  can, so old continents re-emerge across cycles. The supercontinent cycle
  becomes a named chronology: "the third assembly, Panvashal".
- **Size classes.** Small pieces of continental crust are named as
  microcontinents or island arcs, not continents. The area thresholds are
  knobs.
- **Display.** Names show as map labels that follow the crust as it
  drifts, and appear in the timeline and biographies. Names never change
  silently; every change is an event.

**Names that evolve, like words.** Names descend the way words do in a
language family, instead of being rolled fresh:

- **Sound change.** Each world rolls a small set of sound laws in its
  phonology: consonant shifts (v→b, sh→s, k→ch before i), vowel shifts,
  lost endings, softening between vowels. Laws switch on at points in
  time, so a name's form depends on when it branched off. A descendant's
  name is its ancestor's name run through the laws that have switched on
  since they split, plus a new epithet or suffix: Vashal → Vasal → Bazal.
- **It applies to everything that descends:** lineage clade stems,
  continents and fragments from a rift, cratons' regional names inside a
  supercontinent, island arcs budding from a continent. Related things
  sound related, and how far a name has drifted shows how long ago the
  split was.
- **Reconstructed ancestors.** Extinct ancestors and vanished continents
  are shown with a reconstructed form marked with an asterisk, as
  linguists write proto-forms (*Proto-Vashal). The tree-of-life view and
  the timeline use these for nodes that never got a name of their own.
- **Cheap and deterministic.** Laws are string rewrites applied when a
  name is created. They draw from the evolution random stream, so forecast
  branches can name things differently, as they already evolve
  differently.

**Provisional names for things still forming.** Things that are not yet
stable get a provisional name, promoted to a full name (an event) once
they stabilize:

- **Protocontinents:** early continental crust too young or small to be a
  craton (an age and area knob) is "Proto-X". It becomes a craton, with a
  full name, when it is old and large enough. In a young world's first
  hundreds of millions of years, most land is provisional.
- **Assembling supercontinents:** when one continent passes a lower share
  of continental crust (a knob below the supercontinent threshold), it is
  "Proto-Panvashal" until assembly completes. If it breaks up before then,
  the name is dropped with an event ("Proto-Panvashal never formed").
- **Protocells and first life:** a lifeless world starting life
  (a lifeless or primordial start) shows the first population as protocells before
  it settles into a true lineage, then gives the founding lineage its name.
- **Rifts that might fail:** a rift that has not yet opened an ocean is a
  "proto-sea". It becomes a named sea once it floods, or a failed-rift
  valley if it stalls.

The thresholds for every provisional-to-full promotion are knobs.
- **Named events and eras.** Mass extinctions are named from their cause
  ("the Great Choking" for an anoxia event, "the Ashfall Dying" for
  volcanism, "the Long White" for a snowball). Eras are split at mass
  extinctions and named after their dominant lineages ("the Age of
  Glasswings"), which gives the timeline a geological column.
- **Where the text lives.** The lexicon, sentence templates and fragments
  are data, moddable through the Luau rules layer, which already owns rare
  event callbacks and naming. Generating text happens on events or when a
  panel opens, never per step, so cost is irrelevant.
- **Later:** a tool-using species could name things in its own language,
  giving the same world a second set of names.

### Planned: scientific names, milestones and an interactive tree (2026-12-01)

Today taxon names are random syllables in the world's phonology ("Vashal
ornu"). Only the rank endings are Latin, so a name tells the player
nothing. Descriptions are one line, milestones are four events, and the
tree of life (`app/src/tree.rs`) is an unlabelled raster with no hover or
click. This plan makes life readable and explorable. It complements the
section above: common names, bestiary paragraphs, biographies and sound
laws stay. This section changes the *scientific* names and adds
milestones, eras and the tree view.

**Owner decisions:** names mix Latin and Greek roots with a minority of
coined roots; epithets and descriptions use botanical-style descriptive
adjectives; an LLM is at most an optional offline job, never in the game
loop.

**No kingdoms.** Nothing in the world's rules ties feeding to body plan:
photosynthetic animals, sessile animals, mobile plants, plants with
shells and heterotrophic plants are all allowed. So "plant" and "animal"
are never categories in the sim or the namer. Every naming choice is made
from a lineage's own traits (energy source, mobility, body plan, hard
parts, habitat), one by one. Earth's botanical and zoological terms are
two *registers* of vocabulary, and a lineage's mix of traits sets how
much it draws on each. A sessile, shelled photosynthesiser can be
*Ostracophyton operculatum*, and a mobile one *Heliodon cursorius*.

**1. Latin and Greek names that mean something** (`crates/sim/src/names.rs`)

*Status: built (2026-12-01), parts 1 and 2.* `names::genus` builds genus,
family and order names from about 80 trait-keyed roots and 29 gendered
endings, with registers weighted by traits; `names::epithet` picks the
species adjective. Taxa store gender and etymology (`snapshot::FORMAT` 7).
Coined roots are one syllable, and `life.name_coined` (0.15) sets their
share. Genus names stay at or under about 14 letters, and epithets never
echo the genus. Body-plan attractors have Greek names ("ctenomorph").
Naming leaves the dynamics unchanged: the life example gives identical
numbers before and after. Not yet built: class/phylum ranks, the Latin
diagnosis line, and showing etymology in the UI.

- **Roots keyed to traits.** A lexicon of Greek and Latin roots, each
  tagged with the trait it expresses:
  - habitat: *thalasso-, pelag-, bentho-, geo-, chthon-*
  - energy: *helio-/photo-, litho-/chemo-, phago-*
  - body: *phyll-, dendr-, rhiz-, ostrac-, pter-, oryct-*
  - colour: *melano-, leuco-, erythro-, argyro-, chloro-*
  - climate: *cryo-, thermo-, xero-*
- **Genus** = one or two roots chosen from the founder's most distinctive
  traits, plus a gendered ending: *-phyton* (n.), *-ella* (f.), *-odon,
  -ites, -opsis, -therium* (m.). For example, a dark rooted land
  photosynthesiser is *Melanorhiza*, and a polar shelled grazer is
  *Cryostracodon*.
- **The mix.** About 15 % of roots (a knob) are coined in the world's
  phonology. Each world also weights synonyms differently (*helio-* or
  *photo-*, *-odon* or *-ites*), so two worlds don't read the same. Coined
  roots descend by the sound laws above, and Latin roots stay fixed, as
  real scientific names do.
- **Rank endings borrow the real codes' styles, chosen by traits.** The
  founder's traits pick the register: mostly sessile, photosynthetic
  founders lean to the botanical endings (*-aceae, -ales*), mobile
  consumers to the zoological ones (*-idae, -iformes*), and chemotrophs to
  the bacterial ones. Mixed founders get a weighted pick, not a forced
  category, and an ending is only a label: it never limits what the
  clade's descendants can become. Major transitions
  (multicellularity, leaving the sea, wood) also found a class or phylum
  (*-phyta, -zoa*). Body-plan attractors get Greek form names
  (*Radiomorpha, Spiromorpha*).
- **Etymology is stored** on each `Taxon` (Greek *melas* "black" +
  *rhiza* "root"), so the UI can explain every name.
- **Constraints:** names stay on `name_rng`, so the dynamics are
  unchanged; names are checked for duplicates; bump
  `snapshot::FORMAT` for the new fields.

**2. Descriptive adjectives** (epithets and descriptions)

One lexicon of Latin adjectives, each stored as a stem plus its declension
class, so it agrees with the genus's gender (*rugosus/-a/-um*,
*vulgaris/-e*, *volans* for all genders). Each group maps to one trait, so
related species share descriptors and differ by the trait that split them:

| Group | Examples | Driven by |
|---|---|---|
| Texture | *squamosus, rugosus, velutinus, glaber, hirsutus, spinosus, striatus, reticulatus, lamellosus* | `form` vector, hard parts, reflective coat |
| Shape | *lanceolatus, ovoideus, globosus, filiformis, flabellatus, radiatus, spiralis, ramosus, digitatus, discoideus* | the `form` quadrants `describe()` already uses |
| Colour | *niger, albus, ruber, argenteus, viridis, pallidus, fuscus* | pigment |
| Size | *pusillus, minor, major, giganteus* | biomass relative to the genus (body-size axis once built) |
| Abundance | *vulgaris, communis, rarus* | range and biomass |
| Place | *borealis, australis, littoralis, pelagicus, abyssalis, montanus, deserticola, cavernicola* | range, and where the split happened |
| Habit | *vorax, volans, fossor, faber, sessilis, errans, gregarius* | innovations |

- **Choosing the epithet:** score how far each group's trait differs
  from the parent and siblings, take the adjective for the largest
  difference, and skip epithets already used in the genus. For example:
  *Melanorhiza velutina*, *Cryostracodon rugosus*, *Heliophyton vulgare*.
- **Register is a soft weight, never a filter.** The lexicon's `use`
  field (`bot`, `zoo` or both, from the glossaries that attest each word)
  only shifts the odds. Each trait pushes on its own: mobility and
  feeding on other life toward `zoo`, sessility and photosynthesis toward
  `bot`, and shells, scales and limbs toward `zoo` whatever the energy
  source. A photosynthetic burrower can be *fossorius*, and a shelled
  sessile grazer *operculatus* and *ramosus* at once. The nouns in the
  field guide and the Latin diagnosis (*thallus, corpus, testa, frons*)
  are picked from body-plan traits the same way.
- **The lexicon is built:** `crates/sim/data/adjectives.toml`, 410
  adjectives from public-domain botanical and zoological glossaries, with
  sources and licences in `crates/sim/data/README.md` and checks in
  `crates/sim/tests/adjectives.rs`. `names::epithet` uses it.
- **The same lexicon in descriptions:** anglicised in the field guide ("a
  velutinous, lanceolate frond of the boreal coasts"), and optionally as a
  Latin diagnosis line, as real species descriptions have ("*Thallus
  velutinus, lanceolatus; margine rugoso.*").

**3. Generated field-guide entries**

*Status: built (2026-12-01), sim side.* `Evolution::field_guide` in
`fieldguide.rs`: appearance from the lexicon's English forms, range by
latitude band, ecology from shared ground (grazes on, hunts, hunted by,
competes with, reef shelter), history (parent, own events, eras
outlived), etymology and a Latin diagnosis (*Frons strigosa, tubulosa,
viridis; margine circinato.*). Classes now sit above orders: many cells,
land and wood found one (*Sarcozoa*, *Solopsida*). Named places will
replace latitude bands once they exist.

*Status: viewer built (2026-12-03) as a linked encyclopedia.*
`sim::encyclopedia` writes pages as linked text (`Rich` spans carrying a
`Topic` to open and a hover tip) for living species (the entry above plus
traits and relatives), extinct species (fossil record), taxa, traits
(definition, prerequisites, first origin, carriers) and lexicon words
(forms, gloss, species named with them), and indexes: Contents, Species
(with plate thumbnails), Taxa, Traits, Glossary, Fossils.
`Evolution::search` finds names and meanings; `range_of` gives a species'
regions. The entry's plain text is unchanged (`field_guide` is built from
`field_guide_rich`, and a test checks they agree), and pages never touch
the sim's random streams. In the app (`guide.rs`, `search.rs`): a window
with history (back/forward), § section jumps, a "written at" stamp with
refresh (pages are snapshots), "show range" rings on the globe, `/`
search, and links from the event log and milestone chips. Open: search
over page text, range on the flat map, named places.

A small grammar (Tracery-style templates over traits, seeded per lineage)
replaces the one-line `describe()` with a short entry. It extends the
bestiary paragraphs above:
- appearance (size, symmetry, appendages, texture, colour);
- range, using named places;
- ecology, from the sim's own relationships ("grazes on *Heliophyton*",
  "shelters in reefs built by *Ostracella*");
- history, from the lineage biography ("survived the end-*Melanophytic*
  extinction");
- the etymology line.

Optionally, a **specimen plate**: a small drawing generated from the
`form` vector and innovations (fronds, shell whorls, radial or bilateral
bodies) in the lineage's colour, using the existing raster code. How to
draw it is in 3b.

**3b. Specimen plates as procedural line art** (from `thoughts/line art.md`)

*Status: first version built (2026-12-01).* `Evolution::plate` in
`crates/sim/src/plate.rs` (in the sim crate rather than the app, so plates
render headless; the app only uploads the RGBA): tapered, wobbling
strokes; SDF shapes with shadow-weighted contours, hatching and
cross-hatching; off-register wash pooling at edges; laid paper with
foxing; a ruled double border. Microbes under a lens, L-system producers
with leaves, roots and spores, and animals as radial stars, coiled shells
or segmented bilateral bodies with legs, fins, wings, feelers, setae and
hands. Genus-seeded proportions; converged lineages draw from their
attractor's form. About 15–45 ms at 256 px; `cargo run --release -p sim
--example plates` writes PNGs to `out/plates/`. Not yet: labels (the UI
draws them), extra figure views, texture marks per adjective, plate
numbering, vignettes.

The plate is the text grammar's picture twin. It works the same way and
reads the same inputs, so **a name, its description and its drawing
agree**: *Melanorhiza ramosa* is drawn dark, rooted and branching.

**Style: early scientific illustration** (natural-history plates of
roughly the 1600s to 1800s, engraved and then hand-coloured):
- **Engraved line:** lines swell and taper with pressure. Shading is
  parallel hatching and cross-hatching that follows the form (along the
  distance-field gradient or the L-system's branch direction), with
  stipple for soft surfaces. No smooth gradients, no outlines of even
  weight.
- **Hand colouring:** a thin, flat watercolour wash in the lineage colour,
  slightly off the line (small seeded misregistration), pooling darker at
  the edges, and sometimes left unfilled in places. The ink does the
  shading; the colour only tints.
- **Plate layout:** the specimen centred, often with numbered extra views
  (side view, cross-section, a magnified detail of texture or a part),
  each marked "Fig. 1", "Fig. 2" in small serif type. A ruled border, a
  plate number ("Tab. IV") at the top corner, and the binomial name in
  italic serif below, with the Latin diagnosis line from 2.
- **Paper:** warm off-white with faint laid lines and light foxing,
  seeded per plate. Kept subtle, so it reads as old paper and not as a
  filter.
- **Plate order:** plates are numbered in the order lineages were first
  described (opened) in that world, so a run builds up its own
  bound-volume feel.

- **Modular parts on attachment points** (the main technique; the picture
  equivalent of the trait fragments). Each trait row carries a drawing
  fragment as well as its text fragments: a part (shell, frond, fin, leg
  pair, wing, holdfast, spines, eye spots) plus the anchors it attaches to
  and how it scales. A body plan supplies the base and its anchors
  (radial, bilateral, sessile stalk, colony). Assembly applies the
  anchors' transforms and draws parts back to front. Authored traits get
  hand-made parts. Generated traits combine parts from their recipe, as
  their text does.
- **L-systems for growth forms:** producers, colonies and reef builders
  (fronds, trees, corals, stromatolite layers, root mats). The same `form`
  quadrants and shape adjectives that pick the epithet set the grammar's
  parameters: *ramosus* branches, *flabellatus* fans out, *filiformis*
  grows long thin strands, *digitatus* splits into a few lobes,
  *spiralis* coils.
- **Signed-distance bodies for animals:** capsules, ellipses and polygons
  combined with smooth union and subtraction give blobby, organic
  silhouettes from a few numbers (length, girth, segments, symmetry). We
  draw into a raster, so there is no need for marching squares: ink where
  |d| < line width, and hatching from the distance gradient plus noise for
  shading. Texture adjectives become marks: *squamosus* scales,
  *striatus* stripes, *spinosus* spines along the contour, *velutinus*
  stippling.
- **Engraver's hand:** a small noise offset and line-weight variation on
  every stroke, seeded per lineage, so plates look engraved and not
  rendered.
- **Relatives look related.** Plate parameters are inherited along the
  tree like the names: a genus shares one silhouette seed, and a species
  differs mainly in the trait that split it from its parent (the same
  difference score that picks the epithet). A clade's plates read as a
  family, and convergent body plans (Radiomorpha …) look alike while
  coming from different parts.
- **Event vignettes later** (the DF engraving idea): a biography line or
  named event becomes a small scene graph (subject, action, setting),
  e.g. (*Melanorhiza*, survives, Great Choking) is the plate in a dim,
  ash-hatched setting. Second step, after plates work.
- **Not used:** wave function collapse (no grid-like subject among the
  life work; maybe later for plate borders or era-band ornaments) and 3D
  blockouts with edge detection (too heavy for a card image).
  Turtle-graphics contours suit an old-map style for the flat map view,
  which is a separate job.

**Constraints.** The plate is a pure function of (world seed, lineage id,
traits, `form`, colour). It uses a hash, not a sim random stream, so it
never affects the dynamics or the names. It is drawn on the app side into
`app/src/raster.rs` (it needs antialiased lines, curves and fills added)
when a card opens, and cached per lineage. About 256×256 for the card,
and a thumbnail for tree hovers. Parts and L-system rules are data, so the
Luau rules layer can load them later, with the lexicons. An optional SVG
export of the same strokes would serve the offline chronicle (7) as
illustrations. Later, the same silhouettes at a few pixels could replace
the dots in `app/src/fauna.rs`.

**Build order for plates:** raster primitives (tapered strokes,
hatching, wash, paper) and the plate frame with its serif labels; SDF
animal bodies with body plans; L-system producers; trait parts on
anchors; extra figure views; inheritance along the tree; then vignettes.

**4. Milestones**

*Status: the table and checks are built (2026-12-01).* `milestones.rs`
holds 23 milestones (firsts, the Great Oxidation at 0.02 bar O2, a coal
age, 100 and 1,000 lineages, land over sea, recovery after an extinction).
`Evolution::reached` records when and by whom; a starting biosphere marks
its own milestones quietly at time 0. The innovation table's milestone
strings moved here. Not yet built: the milestone track in the UI and
forecast odds.

- **Milestones as a data table** next to `TREE` in `traits.rs`, each with
  a condition on `LifeTotals` or on events. This replaces the four
  hard-coded milestone strings. Candidates:
  - first life; oxygenic photosynthesis; the Great Oxidation (O2 crosses a
    level);
  - first predators, multicellular life and skeletons;
  - life on land; forests; a coal age (a peak in undecayed wood);
  - first flight; first convergence on a body plan;
  - 100 and 1,000 lineages; land biomass passing sea biomass;
  - recovery after a mass extinction; tool users.
- **Milestone track:** a strip above the tree and time bar. Reached
  milestones show an icon and the lineage that reached them. Unreached ones
  show as greyed "?" slots, which gives the player goals. Reaching one
  posts a notice (`notices.rs`).
- **Milestones in the forecast:** "Forests: 60 % of futures within 200
  Myr". With actions on life, these become targets to play for.
- **Moddable:** once the Luau host exists, the milestone table and the
  lexicons load from rules, so mods can add milestones, roots and endings.

**5. Eras.** *Status: built (2026-12-01), sim side:* `Evolution::eras` and `current_era()`, named by `names::era` from the dominant lineage's strongest trait ("Lycozoic", "Solibiotic"; Neo-, Meta- … for repeats; "Azoic" with no life). Mass-extinction events name the era they end. Not yet shown in the UI. Mass extinctions mark era boundaries (as in "Named events and
eras" above). Each era gets a formal name from its dominant order,
*Palaeo-/Meso-/Neo-* + root + *-zoic/-phytic* (the *Melanophytic*), beside
its common name ("the Age of Glasswings"). Eras show as coloured bands
behind the tree and on the time axis.

**6. An interactive tree of life**

- **Clade-width (spindle) diagram by default.** One band per order or
  family, its width set by lineage count or biomass over time, as
  palaeontologists draw clades. Clicking a band expands it into families,
  then into lineages. This also fixes the "dense barcode" problem once
  hundreds of lineages are alive.
- **Labels:** clade names at the band ends, era names in the background,
  milestone markers on the axis. They are drawn as Bevy UI text over the
  image, because the raster has no text.
- **Hover** shows a tooltip with name, etymology, dates and innovations.
  **Click** on a lineage highlights its ancestry, opens its field-guide
  card, and shows its range on the globe.
- **From the globe:** clicking a region lists the lineages living there
  and jumps to them in the tree. This needs the cursor picking in the
  `interact` worktree (`app/src/pick.rs`).
- **Navigation:** scroll to zoom the time axis, drag to pan; colour by
  order, energy source or habitat.
- **Plumbing:** the sim thread sends a layout (rows, bands, label
  positions) with the image. The app hit-tests against it and sends the
  selection back as a `Command`.

**7. Optional: an offline chronicle written by an LLM.** *Status: built
(2026-12-01):* `sim::chronicle::export` (JSON), the `chronicle` example,
and `scripts/chronicle.py` for any OpenAI-compatible endpoint (llama.cpp
server by default, `--dry-run` for prompts; about 8k tokens a chapter).
Forecasts also give milestone odds (`Forecast::milestone_odds`). Never in the game
loop: a local model needs too much GPU, and the game must stay
deterministic. At the end of a run, or on demand, the game exports the
event log, taxa, etymologies and field-guide entries as JSON. A separate
script sends that to a local model (llama.cpp as an overnight batch job)
or an API, which writes a natural history of the world in era chapters.
The generated text stays complete without it.

**Order:** names and adjectives (1, 2) with eras (5) first, since they are
sim-side and every view shows them. Then milestones (4) and the
interactive tree (6), which needs picking landed. The field guide (3) can
be built alongside 6, because it is what a click opens. Specimen plates
(3b) follow the field-guide card they sit on. The chronicle (7)
comes last, if at all.

### Planned: more feedback from life into geology

The carbon cycle is one CO2 stock balanced between outgassing and
weathering. Sediment does not record what it is made of, so buried carbon
never comes back. The theme of this section: **life changes what the rocks
are made of, and tectonics returns it millions of years later.**

1. **Sediment tagged by composition:** carbonate, organic shale, coal, and
   later banded iron and phosphate (with the nutrient cycles). Each has a
   fate:
   - Carbonate carried into a subduction zone returns as arc CO2. When open-
     ocean shelled plankton evolve, carbonate burial moves from shelves to
     the deep sea and gets subducted. This damps the carbon cycle and makes
     snowball episodes less likely (Earth's "Mid-Mesozoic revolution").
   - Organic shale and coal that are uplifted and weathered consume O2 and
     release CO2. This closes the long-term oxygen and carbon loops; today
     coal burial is a one-way sink.
   - Organic-rich basins become fossil-fuel reserves for the tool-use
     branch.
2. **Methane hydrates.** Organic burial on cold continental margins builds a
   frozen methane store that releases suddenly past a warming threshold
   (PETM-style). A tipping point for the fragility layer, and one that grows
   with the biosphere's productivity.
3. **An ozone shield.** O2 produces ozone, which blocks UV. Until then, land
   life needs a UV-tolerance trait or stays in the sea. A real causal gate on
   colonizing land.
4. **Reefs and carbonate platforms that build land.** Shelled sea life in
   shallow warm water raises the seafloor (atolls, platforms, new coastline)
   and shelters coasts from erosion.

Smaller or later: plankton sulfur emissions brightening marine clouds (only
if the climate gains a cloud term to scale; strength is debated, so a
knob), plants turning braided rivers into meandering ones and thickening
soils that hold water, and peat wetlands as a carbon store and methane
source.

Speculative, off by default and labelled as such in game: biogenic
sediment lubricating subduction (Sobolev & Brown 2019), and life
speeding continental crust growth (Rosing et al. 2006). Turning either on
breaks the predictability rule below, and the knob text says so.

### Rule: continents stay predictable

*Status: built on 2026-12-01 (branch evo-traits). Plate decisions read `Tectonics::tectonic_m`, a thickness kept by tectonic processes alone: spreading, rifting, convergence and plume uplift, delamination, lower-crustal flow, and the thin-cell floor, mirroring the rules `World::step` applies to the full thickness but without surface loads. Arc emergence uses the isostatic height of tectonic crust against a fixed datum (sea level at creation). Random draws are keyed by (seed, step, purpose, plate), so the only random state is `seed` and `steps`. Test: `tests/predictable_plates.rs` runs two hidden-seed branches for 300 Myr and requires identical plates, continents and tectonic crust. It fails on the old code (8 vs 10 rifts).*

*Crust budget (fixed 2026-12-01): continental crust used to grow without limit (level 5, 1 Gyr: 29 % → 64–69 %) because arcs added crust and almost nothing removed it. Two knobs now balance it: `interior.subduction_erosion` (0.15), which scrapes the overriding margin where ocean floor dives under a continent and turns margin crust thinned below `min_continental_thickness` into ocean floor, and `interior.arc_emergence` (500 m), which requires arcs to stand 500 m above the datum on tectonic crust before they become continent. Level 5, 1 Gyr: seed 1 goes 29 → 32 → 36 → 42 → 39 %, seed 2 29 → 30 → 33 → 38 → 42 % (sea level +349 / +504 m, was +1.7–2.2 km). Erosion has a sharp threshold: 0.1 still grows, and 0.3 settles near 23 % with heavy margin churn and very young ocean floor. A slow residual rise in seed 2 is worth watching over longer runs.*

**Decision (2026-12-01):** feedback from the surface (climate, erosion,
sea level, life) into tectonics must be weak enough that continent
formation can be forecast far ahead. Forecast branches should agree on
where the continents go. Climate and life fan out; plates do not. This
also lets the game forecast and name a supercontinent before it forms
("Proto-Panvashal, forecast to assemble in ~180 Myr").

**How:** plate motion and the continental-crust budget depend only on
tectonic state. Surface processes may change elevation and the isostatic
balance, but never which crust is continental, how plates move, or when
they rift.

**What already holds:** the tectonic random stream is separate from the
hidden stream (`World::reseed` does not touch it), so branches roll the
same plate events.

**Leaks found in the current code (to fix):**

- **Arc emergence reads surface elevation.** An arc cell becomes
  continental when its elevation clears sea level plus
  `arc_emergence_m` (`tectonics.rs`, step 7). Elevation includes erosion,
  and sea level follows ice volume, so climate and life decide which arcs
  become continents. Fix: base emergence on tectonic uplift accumulated
  above the sea floor (or on tectonic thickness), with sea level fixed at
  a reference datum for this test.
- **Surface loads edit crustal thickness.** Erosion and deposition change
  `thickness_m` directly (`World::step`, the surface-load pass), and
  thickness feeds rift thinning and lower-crustal flow. Fix: keep a
  tectonic thickness that plates use for every decision, and apply the
  surface load only in isostasy (which already subtracts it).
- **Continental area slows plates.** Keel drag scales with each plate's
  continental area, so the first leak also changes plate speeds. Fixing
  the first leak fixes this.
- **The random stream can drift out of step.** Some draws happen only when
  a condition holds (a plate is big enough to rift, a plume lands under a
  big plate). If plate geometry ever differs between branches, every
  later draw shifts and the futures diverge completely. Fix: a counter-
  based stream keyed by (seed, plate, step, purpose), so a draw never
  depends on how many came before.

**What may still couple, weakly:** surface loads (ice sheets, sediment,
eroded mountains) still move elevation through isostasy. That changes
coastlines and heights, not plate motion, so the continents are still
predictable. Random impacts change only the surface unless the player
targets them; player actions on tectonics are inputs shared by every
branch, so they stay predictable too.

**Test:** run two branches from the same state with different hidden seeds
(different life, climate noise and impacts) for 1 Gyr. Plate IDs,
continental cells and named continents must match exactly. The test
fails if any surface process leaks into plate decisions.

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

## Planned: coasts as a biome and in the graphics

Today the sim has no notion of coast type. The viewer's shader paints
beaches and turquoise shallows from noise near sea level
(`app/assets/shaders/globe.wgsl`), so sand appears everywhere, including
under cliffs and on ice coasts. Coasts should come from the physics, matter
to life, and look like what they are.

**Classifying coast cells (sim).** Every land or sea cell touching the
shoreline gets a coast type, recomputed with the climate, from inputs the
sim already has:

| Input | Source |
|---|---|
| Wave energy | Onshore wind × fetch (open water upwind), from the climate winds |
| Sediment supply | River sediment reaching the mouth, plus erosion of nearby slopes (`erosion.rs`) |
| Slope and relief | Elevation near the shore |
| Shelf width | Distance to the 200 m depth contour |
| Tide range | A tide knob scaled by the moon and by shelf width (wide shelves amplify tides) |
| Temperature, ice, rain | Climate |

| Coast type | When |
|---|---|
| Sandy beach | Sediment supply and wave energy both moderate to high, gentle slope |
| Dunes (behind beaches) | Sandy beach with onshore wind and a dry climate |
| Barrier islands and lagoons | Sandy, wide gentle shelf, moderate tide |
| Rocky cliffs | Steep relief, high wave energy, little sediment |
| Delta | A big river's sediment outpaces the waves |
| Tidal flats | Big tides, fine sediment, sheltered |
| Salt marsh / mangrove | Sheltered and muddy; mangroves where warm (a temperature knob), marsh elsewhere. Needs life (see below). |
| Reef coast | Warm, clear, shallow, little sediment. Needs reef-building life. |
| Fjord / ice coast | Glaciated now or recently, high relief |

Each type is a weighted score, not a hard rule, so cells can be mixed and
types shift smoothly as climate and sea level change. All thresholds are
knobs.

**Coast as a habitat (evolution).** Add a third habitat, **Shore**
(intertidal and shallow shelf), between Sea and Land:

- The shelf is the richest sea habitat: light reaches the bottom, and
  rivers and upwelling bring nutrients.
- The intertidal zone exposes life to drying out at low tide, so it
  becomes the route onto land. The existing coastal-crowding pressure
  for desiccation tolerance moves here.
- River mouths are brackish, a salinity niche.
- Coast type changes the payout: deltas and marshes are rich, cliffs poor,
  reefs rich only for reef dwellers.

**Coastal feedbacks (with the data-driven traits):**

- Salt marsh and mangroves are traits, not just a coast type. They trap
  sediment, build land outward, protect coasts from erosion, and bury
  carbon ("blue carbon").
- Reefs shelter coasts and make lagoons (see "Reefs and carbonate
  platforms").
- Rising seas drown beaches and marshes; marshes keep up only if sediment
  supply is high enough.

**Graphics (viewer).** The sim sends coast type and its scores per cell to
the viewer (alongside the existing height code). The shader paints from
them instead of from noise:

- sand only on sandy coasts, with paler dune bands inland where dunes
  form;
- dark rock and sharper relief on cliffs, and white ice cliffs on ice
  coasts;
- brown and green fans on deltas, grey-brown tidal flats, olive salt marsh,
  dark green mangrove fringes;
- turquoise shallows scaled by shelf depth and water clarity, with brown
  river plumes where sediment is high and coral patches on reefs;
- a thin animated surf line, stronger where wave energy is high.

Fractal coastline noise stays for shape, but colour follows the sim. At
close zoom, the focus patch can draw beaches and spits below cell size,
labelled visual only like other procedural detail. A "Coast" map layer
shows the types with a legend. Bays, capes, deltas and reefs get names (see
the naming section).

## Simulation: several time scales, one planet

| Process            | Typical step  | Method (starting point)                                                         |
|--------------------|---------------|---------------------------------------------------------------------------------|
| Plate tectonics    | ~1 Myr        | Rigid plates on a sphere (Euler-pole rotation). Subduction uplift, rifting, collision mountain building. After Cortial et al. 2019. |
| Ground loading     | ~10 kyr       | The crust sinks under ice, sediment or water and rebounds as the load comes off (elastic plate with a slow viscous response). |
| Fluvial erosion    | ~10–100 kyr   | Stream-power law, solved implicitly with Braun & Willett 2013, plus hillslope diffusion and sediment transport and deposition. |
| Climate            | ~yearly mean  | Energy balance with ocean heat layers, moisture advection, orographic rain, ice and albedo. |
| Carbon cycle       | ~1 kyr        | Outgassing, silicate weathering (depends on temperature, runoff and fresh rock), organic burial. |
| Nutrient cycles (planned) | ~10 kyr | P, N (and maybe Fe) stocks: rock and air sources, uptake and recycling by life, burial, a well-mixed deep ocean with regional upwelling. |
| Sediment composition (planned) | ~1 Myr | Carbonate, organic shale, coal (later iron, phosphate) carried with the crust; subduction returns CO2, uplift oxidizes organics, cold margins store methane hydrate. |
| Hydrology / sea    | per climate step | Sea level from ice volume and ocean basin volume; lakes from priority-flood. |
| Evolution          | ~10 kyr       | Lineages on an ecoregion graph (see "Evolution" above). Feeds back into albedo, weathering, gases and erosion. |

**Determinism:** a seeded RNG and fixed step order. A save file is a full state
snapshot (see "Planned: snapshots and scenarios"); the seed plus the action log
still replays a run from its start on the same build.

## Snapshots and scenarios (built; see "Status and next steps" at the end)

Agreed 2026-12-01. A planet can't be run backwards to find an Earthlike seed:
erosion, diffusion, clamps and extinctions are many-to-one, the coupled system
is chaotic, and a 32-bit seed only picks among noise planets. So Earth (or any
authored world) comes in as an initial state, and the same machinery gives
save and load.

**Two formats, one construction path.**

1. **Snapshot (`.psnap`): exact save and load.** serde + postcard +
   deflate (flate2: pure Rust and already in the tree; zstd would need a C build).
   The header holds a magic number, a format version, the git hash, the mesh
   level and the hidden seed. It stores all `World` state except what is
   rebuilt from the level (terrain, region and climate meshes, stencils,
   tangent frames, `area_m2`), `Plate.rest` (rebuilt from per-cell arrays at
   the start of every tectonic step), timings, and scratch buffers that are
   written before every read (each checked one by one). Solver fields that
   warm-start the next update (moisture, gyres, SST) are state and are saved.
   It includes all three RNG streams (`World`, `Tectonics`, `Evolution`) and
   queued player impacts. It stores the whole `Params`, since some fields
   have no knob.
   - **Promise:** on the same build, loading and running gives a bit-for-bit
     identical future. Saves from another build load but don't replay exactly.
   - **Compatibility:** bump the format version on any state change and refuse
     other versions until 1.0. No migrations.
   - Forecasts still never see the restored hidden RNG.
   - **Evolution** (checked with the evo-traits author). Rebuilt on load:
     `mesh` (level = `min(region_level, terrain level)`), `owner`, `area`,
     and `env` (rewritten by `update_env` before anything reads it).
     Saved: lineages, tree, events, attractors, taxa, discovered, origins,
     `time_myr`, `weights` (rolled once at creation and not re-derivable),
     `totals`, the per-region outputs (cover, rock, burrow, albedo, wood,
     undecayed), consonants/vowels, `rng`, `name_rng`. `Lineage.pop` is sized
     to the region mesh, so snapshots load only at the same region level.
   - **Tectonics** (after the predictable-continents rewrite): the random
     state is `seed` + `steps` (draws are a pure function of seed, step,
     purpose, plate). `Plate.rest` is skipped (rebuilt every step).
     `from_fields` sets `tectonic_m` = thickness, `datum_m` = the import's
     sea level, `steps` = 0.
2. **Scenario: an authored folder** with `scenario.toml` plus equirectangular
   rasters (f32 GeoTIFF or 16-bit PNG):
   ```toml
   name = "Earth today"
   level = 7                     # maps are resampled to the mesh
   start_ma = 0
   seed = 42                     # hidden timeline seed
   relax = true                  # settle before play (below)
   [knobs]                       # by key, so they survive struct changes
   "planet.co2" = 420
   [fields]
   elevation   = "elevation.tif" # required
   crust_age   = "age.tif"       # optional: else from depth, as now
   plate_id    = "plates.png"    # optional: else random growth, as now
   continental = "continental.png"
   thickness   = "thickness.tif"
   [plates]                      # Euler poles by plate id; else random
   1 = { lat = -1.2, lon = -127.5, deg_per_myr = 0.64 }
   [life]
   start = "none"                # none | primordial | snapshot
   ```
   A scenario may name a `.psnap` instead of rasters, so a played and saved
   world can ship as a scenario.
3. **One construction path.** Split `World::new` into `InitialFields`
   (elevation plus optional plates, age, continental mask, thickness, plumes)
   and `World::assemble(level, fields, params, seed)` (everything after the
   noise: plates, climate spin-up, life). The noise generator becomes one
   source of `InitialFields`. `Tectonics::from_fields` fills gaps with the
   formulas `Tectonics::new` uses today. Resampling averages continuous
   fields by area and takes the majority plate id.

**Relaxing.** Real topography won't sit in balance with the sim's isostasy,
flexure and climate. With `relax`, the loader freezes the plates, settles
isostasy and flexure, and spins up climate, then reports how much each field
moved. That drift is also a calibration test: Earth with Earth-default
knobs should stay roughly Earth.

**Snapshot → scenario exporter (testing tool).** It writes a snapshot's
fields to scenario rasters plus a `scenario.toml` holding the knobs that
differ from the defaults. Uses:
- Round-trip test of the loader without external data: snapshot → scenario →
  load at the same level → fields match within resampling error, and plate
  ids and continental masks match except along boundaries.
- Hand editing: export a played world, repaint a map, load it again.
- Golden scenarios for regression tests.
The importer and the exporter share the raster code.

**Earth importer.** Rust, as a `sim` example or small tool crate: no second
language. It writes scenario folders; the sim only reads rasters. Raw
downloads stay out of git in `data/` (ignored); generated scenarios are
committed if small.
- First target: **relaxed Earth today with no life**. ETOPO 2022 elevation
  (GeoTIFF), Bird PB2002 plates with NNR-MORVEL56 Euler poles (plain text),
  crust age derived from depth at first (the Seton et al. 2020 grid is
  netCDF; add it if a pure-Rust reader works), present-day knobs.
- Later: past Earth (e.g. Pangaea at 250 Ma) from PALEOMAP elevation. Plate
  ids there come from GPlates, whose reconstruction library (pygplates) is
  Python-only; that is the one case that may justify a Python step, run
  offline to write rasters.

**Status and next steps** (2026-12-01).

Built in `crates/sim`:
- `tests/determinism.rs` (same seed → same state digest) and
  `tests/snapshot.rs` (save → load → 30 more steps stays byte-identical).
- `World::noise_fields` + `World::assemble`; `Tectonics::from_fields` with
  `PlateFields` (`Tectonics::new` is `from_fields` with nothing given).
- `snapshot.rs`: `World::save/load`, `snapshot::peek`, `FORMAT` (bump it on
  any change to a serialized struct).
- `raster.rs`, `scenario.rs`: scenario folders with elevation, uplift, plate
  ids, crust age, continents, thickness and `[plates]` Euler poles; `relax`;
  `export` (exact round trip at the same level).
- `examples/scenario.rs` (export / load and report),
  `examples/earth_import.rs` (ETOPO 2022 + PB2002 plates in a
  no-net-rotation frame; data goes in `data/`, output in `scenarios/`).

Next:
1. **App** (in progress in another session): F5/F9 quick save and load,
   Shift+F5 named saves in `saves/`, Open scenario, and a panel for the relax
   report.
2. **Earth today drifts cold.** Settling cools the global mean from 11.8 to
   8.7 °C and drops sea level 59 m in 100 kyr (ice grows), with real or random
   plates alike; CO2 climbs to ~470–510 ppm over 5 Myr. A climate calibration
   job: Earth with Earth-default knobs should stay roughly Earth.
3. **Seafloor ages for Earth.** Ages are derived from depth. The Seton et
   al. 2020 age grid is netCDF only; add it if a pure-Rust reader works, or
   fetch it through OPeNDAP the way ETOPO is fetched.
4. **`epoch_ma`** is only a label; decide whether the clock or mantle heat
   (`elapsed_myr`) should start from it.
5. **Past Earths** (e.g. 250 Ma) from PALEOMAP elevation; plate ids need
   GPlates (pygplates, Python), the one case that may justify a Python step.
6. Minor: craters rebound ~3.5 km within ~100 kyr in normal stepping (crater
   excavation seems not to change crustal thickness, so isostasy erases it).
   Seen while testing relax; not investigated.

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

For iteration speed, the `fast` profile (`cargo fast`) skips LTO, builds in
parallel and incrementally, and uses Bevy's `dynamic_linking` feature to keep
rebuilds short. Headless `sim` work (PNG exports, tests) never compiles Bevy at
all.

## Planned: fullscreen 4K and a second screen (2026-12-01)

The GUI is about to grow (milestone track, interactive tree, field-guide
cards). The viewer was laid out for one windowed 1080p-class screen. The
owner plays on two monitors, one of them 4K.

**Today:** the window uses Bevy's default size, windowed, with vsync on
(`app/src/main.rs`). There is no fullscreen option, and the window size
is not remembered between runs. Every panel in `app/src/ui.rs` is placed
with fixed logical-pixel sizes, and text is 12–13 px. The tree
(`TREE_W` 760 × `TREE_H` 300, drawn on the sim thread) and the forecast
fan (`FAN_W` 300) are fixed-size CPU images stretched to fit their
panels. The 3D view runs 4× MSAA, HDR and bloom at full window size. On a
4K screen at 150–200 % Windows scaling the UI stays readable but the
images blur; at 100 % the UI is tiny and fills a small corner.

**Nothing about the screen is hardcoded.** The owner's setup (a 4K
monitor at 100 % Windows scaling, 60 Hz, plus a second monitor) is the
first test case, not an assumption. Every screen-dependent value is
detected at start and again when a window moves to another monitor or
changes size: the scale factor (`Window::scale_factor`), each monitor's
resolution and refresh rate (Bevy's `Monitor` entities), and how many
monitors there are. Each value then has an automatic default and a
setting the player can override, saved between runs. Thresholds such as
"what counts as a high-resolution screen" are settings too, not
constants in code.

**Fullscreen and 4K**

1. **Fullscreen.** F11 and Alt+Enter toggle borderless fullscreen on the
   current monitor. Borderless, not exclusive: switching in and out is
   smoother, and it behaves better beside a second screen. A start
   option (`PLANETSIM_WINDOW=fullscreen` or `3840x2160`) also lets 4K be
   tested in a window. The window mode and size are remembered between
   runs.
2. **One UI-scale setting.** Bevy's `UiScale` sits on top of the OS
   scale factor. The automatic value comes from the window's monitor:
   its pixel height relative to a reference height (a setting, 1080 by
   default), divided by the OS scale factor so it never doubles up. At
   100 % Windows scaling on a 4K screen that gives 2×; at 200 % it gives
   1×, because Windows already scales. Ctrl +/- adjusts it, remembered
   between runs, and it is recomputed when a window moves to a monitor
   with a different resolution or scaling. All sizes, gaps and font sizes
   move into one theme struct, so they scale together.
3. *Partly built (2026-12-03, `app/src/windows.rs`):* every panel is a
   window with a dock home (top, bottom, left, right, bottom corners,
   centre); columns start clear of the bars they share width with, so
   homes follow the screen size. Drag a title to move a window (it snaps
   to edges), double-click to send it home; places are kept in
   `saves/windows.txt`, measured from the nearer screen edges. Windows
   never overlap: the latest-touched wins its place, others glide aside,
   and with no room a window rolls up to its title. Still to do from the
   plan below: percentage sizing and resizable docks, and scrolling
   (instead of rolling up) for tall windows on small screens.

   **A layout that grows with the screen.** Fixed panel positions become
   docked areas, sized by percentage with minimum and maximum widths:
   - left: planet and knobs;
   - right: life and events;
   - top: time bar and milestone track;
   - bottom: the tree, as a dock you can resize.

   At 4K the tree can take the full width, with a field-guide card
   beside it. Docks can be collapsed so the globe can be viewed alone.
4. **Sharp images.** The tree and fan images are sized to their panel in
   real pixels (logical size × scale factor) and redrawn when the window
   is resized. At 4K the tree is about 3000 × 800 px, roughly 10× its
   pixels today, so measure its cost on the sim thread. The interactive
   clade tree ("Planned: scientific names, milestones and an interactive
   tree") should draw its bands as a 2D mesh on the GPU and its labels as
   Bevy UI text instead: sharp at any size and simpler to hit-test.
5. **3D cost at 4K.** That's 8.3 million pixels, with 4× MSAA on an HDR
   target plus bloom. Measure first, with `PLANETSIM_NOVSYNC` and the
   telemetry. Fixes, if needed:
   - a render-scale setting (0.5–1.0) that renders the 3D view smaller
     and upscales it, while the UI stays at full resolution. Its
     automatic value comes from measured frame time against the
     monitor's refresh rate, not from the resolution: it lowers only
     when frames miss their deadline, so a fast GPU keeps full
     resolution at 4K;
   - SMAA or TAA instead of MSAA (TAA suits a slowly turning globe, but
     check it for smearing);
   - check bloom's cost on its own.

   The 1.5M-vertex globe mesh is fine at 4K. Close zoom still waits on
   the focus patch ("Map: zoom from globe to close-up").
6. **Frame pacing.** Higher resolution changes how smoothly frames
   arrive. The smoothing (`app/src/smooth.rs`) must work at whatever
   refresh rate the monitor reports (60 Hz on the owner's screens; 120 or
   144 Hz elsewhere), with nothing tuned to one rate. Recheck it at 4K
   before calling this done, since the owner notices judder.

**A second screen: windows you can undock**

Bevy supports several OS windows. Each extra window is a `Window` entity
that can be dragged to the other monitor, or placed there directly
(`MonitorSelection::Index(1)`). It needs only a cheap 2D UI camera
pointed at it, with the panel's UI root tied to that camera; there is no
second 3D render. The tree and fan images are ordinary textures, so any
window can show them. Each window keeps its monitor's own display
scaling, so images are sized per window (point 4 above).

7. **Companion window first.** One "second screen" window (F12 or a menu
   entry) holds the life panels. It opens on whichever monitor the
   globe is not on, or where it was last placed; with one monitor it
   opens as an ordinary window. It holds the milestone track, a large
   interactive tree, events, the selected lineage's field-guide card, and
   the forecast fan. The main screen then shows the globe in fullscreen
   with just the time bar and a minimal panel. Closing the companion
   returns its panels to the main window's docks.
8. **Pop out any panel, later.** Each dock panel gets a pop-out button
   that turns it into its own window ("planetsim: Tree of life").
   Closing the window docks the panel again. With docks from point 3,
   this is mostly a matter of moving a panel's UI root to another
   window's camera. Build it only if the companion window isn't enough.
9. **Remember the layout.** Which panels are popped out, and each
   window's monitor, position and size, are saved in settings and
   restored at the next start. If that monitor is gone, the panel docks.
10. **Linked selection across windows.** Selection is one shared
    resource. Clicking a lineage in the tree on screen 2 highlights its
    range on the globe on screen 1, and clicking the globe jumps the
    tree, however the panels are arranged.

**Things to watch with several windows:**
- **Frame pacing (the main risk).** Bevy renders every window in one
  loop. With vsync on two monitors, especially at different refresh
  rates, presenting to one can wait for the other and cause judder.
  Keep vsync only on the globe window and turn it off on the UI windows.
  UI windows redraw only when their content changes (panels update at a
  few Hz). Measure frame-time steadiness with the companion open.
- **Keyboard and mouse.** Keys go to the focused window, so global
  shortcuts (pause, speed, Tab and so on) must work from every window.
  Hover and click in the tree use that window's own cursor, not the
  globe's picking (`app/src/pick.rs` in the `interact` worktree).
- **Fullscreen beside a second screen.** Clicking a window on the second
  monitor must not minimise the fullscreen globe; borderless fullscreen
  avoids that.

**Order:** fullscreen and UI scale (1, 2) first: small and an immediate
win. The dock layout (3) together with the milestone track and the
interactive tree, since they fill the space. Sharp images (4) as part of
the interactive tree. Measure 3D cost and frame pacing (5, 6) on the
owner's machine. The companion window (7, 9, 10) after the docks, and
pop-out panels (8) only if still wanted.

## Planned: sound design (a starting point, 2026-12-01)

*Status: partly built (branch `audio-thread`, 2026-12-06; `worklogs/2026-12-06-audio-thread.md`).
Dedicated `crates/audio` (`fundsp` + `cpal`, zero Bevy deps) procedural audio
thread and `app/src/audio.rs` (`AudioPlugin`, `Alt+M` mute, silent headless
fallback) are in master: altitude hum/wind, terrain beds (surf, land wind,
rain, ice, forest), climate pad, and distance-delayed/muffled impact & plume
events. Open: lineage voices (with discovery loop), era motifs, UI sounds, and
in-app volume sliders.*

Sound is probably the cheapest strong cue for scale and mass, and it can
carry all three layers of the concept (planet, life, history).

**Scale and mass**
- **Altitude sets the mix.** Orbit: near silence and a deep, slow drone
  (the planet's hum). Descending: wind rising through the atmosphere. Near
  the ground: a bed from the cell under the camera: surf or open wind for
  sea or land, rainfall from precipitation, a thin cold texture over ice,
  rustling from forest cover. The sound always says where you are and how
  high.
- **Distance as delay and muffling.** An impact flashes first and booms
  later; the farther away, the more its highs are cut. Large things are
  slow.
- **No rhythmic loops.** The owner notices pulses: beds are continuous,
  slowly evolving textures that crossfade smoothly ("lag over beats", as
  for the camera). This is about the ambience. The music layer below has a
  steady pulse on purpose, but never a loop.

**Planet layer, through time**
- Climate as an evolving pad: warmth brightens the tone, ice ages darken
  it, a snowball thins it to almost nothing. Forecast uncertainty might
  become slight detuning.
- Low sounds for geology: rumbles for rifting and great eruptions, a deep
  tone as a supercontinent assembles.

**Life layer**
- Each lineage gets a procedural voice from its traits, the same inputs as
  its name and plate, so all three agree: microbes a fizzing grain,
  producers slow tones and rustle, animals generated calls (pitch from
  size, rhythm from body form, timbre from texture).
- Biodiversity is audible: a radiation fills the soundscape, a mass
  extinction drops it to silence.
- In a future discovery loop, the first time a new species' call is heard
  is the discovery cue; its field-guide card plays the call.

**History layer**
- Short motifs for milestones and era changes, perhaps generated from the
  era's name root (a theme per era).
- Paper-and-ink interface sounds matching the engraved plates: pen
  scratch, page turn, press stamp.

**Music layer** (owner, 2026-12-19; not in planetsim yet, but see Infinite
Glass below): arpeggios in
the manner of Philip Glass, with walks on an elliptic curve deciding what
changes and when. Own volume and mute, beside master, ambience and events.

*The arpeggio: three small state machines, not random notes from a scale.*
1. **Harmony:** a walk over triads that share two notes, not V7 to I.
   Three moves:
   - P: major and minor on the same root (C minor, C major);
   - L: a major triad's root down a semitone, or a minor triad's fifth up
     one (C minor, A♭ major);
   - R: relative major and minor (A♭ major, F minor).

   Use 3 to 4 chords per walk, and hold each for 2 to 8 additive cycles.
2. **Figure:** index patterns over a sorted four-note voicing (root, third,
   fifth, octave): rising `[0,1,2]`, pendulum `[0,2,1,2]`, arch
   `[0,1,2,3,2,1]`. On a chord change take the inversion closest to the
   last one, so the top note never jumps.
3. **Meter:** constant eighth notes at 112 to 138 a minute, in groups that
   grow and shrink. Start with a cell of k steps (say 3), repeat it 2 to 4
   times, then add one step from the figure: 3+3+4+4+5, and back 5+4+3.
   Accent only the first step of each group (velocity 105 against 68).
   Under it, a bass on its own timer, every 4 or 6 eighths, on the root or
   alternating root and fifth, so the upper cells drift against a steady
   floor.

*The walks: many voices that never line up the same way twice.*
- The rank of an elliptic curve over the rationals is how many independent
  points of infinite order it has under chord-and-tangent addition. In
  August 2026 Levent Alpöge and Ava Howell, working with Claude, found
  curves of rank at least 30 and then at least 31
  ([Epoch AI](https://epoch.ai/frontiermath/open-problems/elliptic-curve-rank));
  one of rank at least 32 has been reported since. We use a curve with
  many known independent points; it need not be the record.
- **What we hear:** the curve's real points form one or two circles, and
  adding a fixed point turns the circle by a fixed angle. Because the
  points are independent, no whole-number mix of their angles ever adds up
  to whole turns. So each voice is a steady rotation, none repeats, and no
  set of them falls back into step. That is proven, not luck.
- **Why it has structure:** a voice that sounds when its angle falls in a
  chosen arc has at most three different gaps between its notes (the
  three-gap theorem). The ear gets a pattern, not noise.
- **Use:** each voice takes one point. The walks choose when a voice
  enters, which group gets a step added or removed, and which of P, L and R
  comes next. The arpeggio keeps the pulse and the harmony, so the result
  stays consonant.
- **How:** don't add the points exactly while playing: their fractions grow
  by the square of the step count. Work out each angle once, offline
  (elliptic logarithm over the real period), and store it as a 64-bit
  fraction of a turn. Each step is then one wrapping addition, the same on
  every machine. The curve and its points are data, with their source and
  licence, and a test that recomputes the angles from them.

*The planet plays it (proposal):* diversity sets how many voices play, a
mass extinction cuts them to the bass, climate sets brightness as it does
for the pad, and an era change moves to a new chord walk. The world's seed
picks the starting points, so each world has its own piece. The music runs
on real time, not simulation steps, so it doesn't speed up or stop with
the game.

*Open for the owner:* when it plays (always and quiet, only from orbit, or
at milestones), and its sound (organ, soft synth, or piano-like).

*Start from Infinite Glass* (owner, 2026-12-20): the owner's own project
([code](https://github.com/John-Schreiber/infinite-glass), MIT;
[play it](https://john-schreiber.github.io/infinite-glass/)) already makes
most of this music. It is the reference for the notes; don't design them again.
- It has the P, L and R chord walk, additive cells, loops of unequal length
  (7, 8, 11 and 12 steps), and an elliptic curve walk with points kept as
  angles. Its curve is y² + y = x³ − 7x + 6, of rank 3, with one point each
  for beats of 3, 4 and 5. Three voices need no higher rank.
- `glass/composer.py` and `glass/sources.py` write notes and make no sound,
  so they can be ported to Rust on their own. `docs/music-theory.md` explains
  each choice, and the browser version is already a port to compare with.
- Its sounds come from Surge XT (GPL-3.0, a separate program), so planetsim
  needs its own voices in `crates/audio`.

*First step:* let the planet play it as it is. Infinite Glass takes control
messages on this computer (`--udp`, port 9123): intensity, chord moves,
extra percussion hits, style and volumes. A small bridge sends diversity as
intensity, an extinction as a low intensity and a drum hit, and an era change
as a chord move. That tests the mapping by ear before any port. It must be
off by default and send to this computer only.

*Then:* port the composer, with a test that the same settings and seed give
the same notes as the original, and render to a WAV file through
`AudioEngine::render_block` before it goes in the app.

**Technical shape (open)**
- Bevy's built-in audio plays files with simple spatial sound, but has no
  synthesis or data-driven mixing.
- For the procedural core, `fundsp` (pure-Rust synthesis, MIT/Apache) on
  its own audio thread, fed a small per-frame state (altitude, the cell
  below, biodiversity, recent events), the same pattern as the sim and prep
  threads. `bevy_kira_audio` is the alternative for a sample-heavy approach
  with mixing and effects. CC0 recordings can fill textures where synthesis
  falls short (surf, wind).
- The audio thread must never block the sim or the renderer: frame pacing
  is already sensitive.
- Master, ambience, music and event volume, and mute.

**Order:** after the cheap camera and background cues; lineage voices go
with the discovery loop, since they are the same feature heard.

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
   and the tree-of-life view (done, `app/src/tree.rs`).
8. Free ensemble forecasts with hidden-seed branches, and the fragility layer.

## Unfinished work (as of 2026-12-01)

One list of what is planned or half-built, grouped by area. Each item
points to the section with the detail. Done items are marked *Status:
built* in their sections and are not repeated here.

**Order, status and open owner decisions live in `docs/roadmap.md`**
(the book's Roadmap page), the one queue and the one list of questions.
Item numbers here stay fixed because agents, notes and docs cite them:
an item that is merged into another says "→ see item N" instead of being
renumbered or deleted.

**Progress on 2026-12-02** (details and measurements in
`docs/overnight-2026-12-02.md`):
- *7a:* O2 is now a stock whose sinks follow volcanism and erosion,
  calibrated to Earth today (`surface.erosion_reference`). Impacts kill
  life directly, with size-dependent refuges; their dust veil saturates.
- *8:* the Earth-today cold drift is mostly the missing plant cover (bare
  land albedo); the settling sea-level drop is basin geometry, not ice.
  Scenarios: `earth_import --preset bare|today|primordial`.
- *13 and "Plan: bringing the canyon into the game":* phases 1–2 built
  (`sim::patch`, `Patch::from_world`, rock setting per place), and a
  first viewer (`app/src/patchview.rs`), which keeps the last few
  patches and resumes one when the camera comes back to it.
- *17a:* step 1 started (`co2_ubar`/`ch4_ubar`, displays show true ppm);
  step 2 built on 2026-12-03 (branch `units`, see the 17a status).
- *3 and the handover's phase 3:* warm blood, eyes, societies and
  language in the trait table; a body-size axis (log10 kg) with an oxygen
  cap, slower speciation for big bodies, size words in names, and eyes
  drawn on the plates of animals and eyed producers.
- *Names and lore (4), interactive tree (6):* field-guide cards with
  plates, a milestone track with forecast odds, eras in the time bar,
  and a clade-width tree view with hover and click.

**Working rules for every change** (they hold for all of these):
- Runs must stay deterministic, on one machine and across Windows and
  Linux. In `crates/sim`, use `crate::dmath::DetMath` (`.exp_d()`,
  `.powf_d()`, …), never the platform `f64` functions (`cargo clippy`
  flags them), and never a parallel float `sum`/`reduce`. Check with
  `tests/determinism.rs` and `pwsh scripts/crossplatform.ps1`.
- Bump `sim::snapshot::FORMAT` whenever a serialized struct gains, loses
  or retypes a field (`tests/snapshot.rs`).
- Plate decisions must not read surface state (`tests/predictable_plates.rs`).
- Every coefficient is a knob (`knobs.rs`; per-innovation keys
  `life.trait.<slug>.*`).

### Life and evolution

1. **Boiling point from surface pressure.** `life.t_max` is a fixed 122 °C.
   Pass surface pressure into `evolution::Environment` (world.rs) and cap
   it at the boiling point there. ("Planned: biochemistry limits …")
2. **Nutrient cycles** (P, N, maybe Fe) as stocks life draws down,
   eutrophication and shelf anoxia, a nutrient-demand trait, N fixation.
   Three choices still open: whether to include iron, a deep-pool or
   full-transport ocean, and one demand trait or an N:P ratio. (Same
   section.) → Build it with item 29, which settles the ocean choice
   (full transport by the current field).
3. **Traits as data, remaining steps** ("Planned: data-driven traits"):
   - continuous trait axes (body size first: competition, slower
     speciation, extinction risk, O2-capped size, island dwarfs and
     giants), with an axis definition format beside the switches;
   - mergers (symbiosis), including a rare **complex-cell** innovation that
     multicellularity then requires;
   - the disease spike when a corridor joins two biotas (density-dependent
     disease itself is built);
   - per-world generated traits from the pressure × effect vocabulary;
   - more authored landmark traits: *built, in master 2026-12-05* (57 from
     channels, including exoskeleton, backbone, nitrogen fixation, glass
     shells, venom, flowers, grass, farming; docs/deprecated/life-expansion.md);
   - per-world generated traits and `rules.discovery`: *built, in master*;
     still to do: the `on_extinction` and `on_merge` callbacks;
   - capabilities instead of Earth's order (procedural evolution phase 1):
     *built, in master*; phases 2–4 in `docs/deprecated/procedural-evolution.md`;
   - `describe()` and the starting biospheres in `seed()` still name
     innovations directly.
   Built so far: the table (`traits.rs`), pressures, gains, effects,
   rarity and upkeep knobs, trait loss (with return to the sea), disease.
4. **Names, descriptions and lore** ("Planned: names, descriptions and
   lore"): common names and bestiary paragraphs from trait fragments,
   lineage biographies from per-lineage history, named places and
   continents (cratons, supercontinents, proto-names), named extinctions
   and eras, names that change by sound laws. Built: binomial taxonomy
   (genus, family, order). Next: Latin and Greek names with stored
   etymology, descriptive-adjective epithets, generated field-guide
   entries with line-art specimen plates, a milestone table and track, formal era names, the
   interactive clade-width tree, and an optional offline LLM chronicle
   ("Planned: scientific names, milestones and an interactive tree").
5. **Life → geology feedbacks** ("Planned: more feedback from life into
   geology"): sediment tagged by composition (carbonate subduction returns
   CO2, uplifted organics consume O2, fossil-fuel basins), methane
   hydrates, the ozone shield gating land life, reefs building land.
   Reef life already feeds the coast classifier (`Evolution::reef_life`).
6. **Viewer and play** ("Still to do" under "As built"): salinity niches,
   lineage-level forecasts, player actions on life ("Acting on life").
   The tree-of-life view exists (`app/src/tree.rs`). Salinity niches →
   see item 29, which makes salinity a stock.

### Planet physics

7. **Crust budget follow-up.** Continental crust now settles near 40 %
   (`interior.subduction_erosion` 0.15, `interior.arc_emergence` 500 m), but
   seed 2 still creeps upward at 1 Gyr. Check runs of 2–3 Gyr and several
   seeds, and margin churn (cells flipping between ocean and continent).
   ("Rule: continents stay predictable")
7a. **Thermostats → endogenous feedbacks** (owner's direction,
    2026-12-01). Regulating loops should be stocks and fluxes, never
    "relax toward a computed target". Done: the carbon cycle is a mass
    balance on the surface carbon stock (outgassing in; weathering and
    burial out, taken implicitly), and impact dust saturates while aloft
    before being averaged over the step (`tests/shocks.rs`). Still to
    audit: other `target`-plus-relaxation rules (isostasy's
    `mantle_relaxation_yr` is physical; check climate, sea level, O2/CH4,
    fertility), and the `weathering_ref`/`co2_ref` calibration taken at
    the first update. Also: an impact winter no longer moves the 100 kyr
    climate, which is physically right at this step, so the bite of a big
    strike on life needs its own short-term path (an extinction pulse in
    `evolution.rs`), not a climate swing.
8. **Earth today drifts cold** after relaxing (11.8 → 8.7 °C, CO2 climbing
   to ~500 ppm): a climate calibration job. Also seafloor ages for Earth,
   `epoch_ma`, past Earths, and craters rebounding too fast. ("Status and
   next steps" under "Snapshots and scenarios")
9. **Coasts**: built so far: the classifier (`coast.rs`) with 13 coast
   knobs, run with each climate update and fed by reef-building life; the
   Coast map layer (key 7); and the globe shader painting the shore fringe
   and shallows from the sim's coast weights (sand, rock, mud, ice). Still
   to do: the Shore habitat for life (`evolution.rs`), coastal feedbacks
   (marsh and mangrove sediment trapping, blue carbon, reef shelter), dune
   bands and coral patches in the shader, and calibrating the coast mix
   against Earth (beaches are about 60% of shore cells today). ("Planned:
   coasts as a biome and in the graphics")
10. **Mesh and tectonics research**: a variable-density mesh and SPH
    tectonics, analysis only so far (`docs/mesh-and-tectonics.md`).

### Game layer

11. **Rules in Luau**: no longer a stub. `crates/rules` hosts Luau, and
    `rules/` holds `actions.luau`, `credits.luau`, `life.luau` and
    `bodies.luau`. Still to check against "Credits (working proposal)": the
    cost formula with lead time, and which of the first actions (solar
    output, outgassing, comet belt, bombardment rate, targeted impact) are
    wired to play.
12. **Forecasts**: the hidden-seed ensemble and fan panel exist. Still to
    do: the fragility layer, and forecast-ahead naming (for example
    "Proto-Panvashal, forecast to assemble in ~180 Myr", now possible
    because plates are predictable).
13. **Map**: the focus patch for close zoom ("Map: zoom from globe to
    close-up"). *Built:* `sim::patch` and `app/src/patchview.rs`, drawn
    as an overlay on the near field (`docs/deprecated/patch-overlay.md` steps 1–2,
    5651515 and 711dda9). Left: retiring the old patch mesh (overlay
    step 3) and the close-up look (`docs/deprecated/close-up-look.md`).
13a. **Real rock columns for the focus patch** (phase 8 of
    `docs/deprecated/rock-to-ground.md`). The patch still invents its rock column: the
    test plateau's strata, or one of three settings (platform, orogen,
    volcanic) picked by `landscape::setting_at`. Phase 8 swaps that for the
    layer stack of the global cell it is cut from. Each layer has a
    material, a thickness and an age, built from what the cell lived
    through: shelf seas laying limestone and shale, rivers and deserts laying
    sandstone, volcanoes laying basalt, burial turning rock to schist,
    granite intruding at arcs and collisions. It needs:
    - the tier 1 geology record per cell, which doesn't exist yet
      (`docs/rendering-and-lod.md`, "Tier 1 (sim state): a geology record
      per cell"), riding with `Crust`, saved and deterministic;
    - a mapping from the record's materials to entries in
      `crates/sim/data/rocks.toml` (composition, erosion, weathering), adding
      rocks the table lacks.

    Everything downstream carries over unchanged: the composition table and
    derived colours, regolith, sediment, wind and salt, fertility, plant
    cover, and `Patch::surface` for the viewer. Patches cut from the world
    then show the rock their history laid down, instead of a canyon
    template. Order: after the tier 1 record; this is what that record is
    for in the patch.

### Viewer, performance and tooling

14. **Frame smoothing and GPU blending: built** (`app/src/smooth.rs`,
    `app/assets/shaders/globe_vertex.wesl`). The viewer plays the
    simulation back one plate-step period behind it, through keyframes one
    period apart on a minimum-jerk path, so landforms move evenly instead
    of jumping at each plate step; the panels are delayed to match. Each
    keyframe is packed per cell (`prep::pack_cells`: elevation, land-height
    gradient, colour, glow, coast weights, two reserved life words) into
    slots of one GPU storage buffer, uploaded once per keyframe. The render
    mesh is static (each vertex's three cells and weights), and the vertex
    shader blends the keyframes and applies the relief scale, so the CPU
    sends only blend weights per frame. Still open: a slight "breathing"
    between the plate step and isostatic settling.
15. **Forecast cost.** One ensemble (6 branches × 20 Myr at level 6) takes
    ~9 s on a quarter of the cores (started every 6 s, so in practice back
    to back). Options: fewer branches at
    high game speed, a coarser forecast mesh once a world can be resampled
    between levels (snapshots make this feasible), or running branches on
    the Linux box.
    *Status (2026-12-05, branch `opt-forecast`):* re-measured 2.75 s on
    16 threads, 5.3 s on the app's 4. Branches drop to 4 at high game
    speed (−37 %, a38881e). Coarser cadence or dt in branches bias the
    fan (CO2 25–50 ppm); knobs only. Mesh and Linux options open; see
    `docs/perf-baseline.md` "Forecast (item 15)".
16. **Hot paths.** Stream-power erosion's `powf_d` per cell (the bulk of the
    4 % libm cost) could be cached per routing; drainage routing (~1.7 ms)
    is still serial; the evolution competition loop is O(n²) per region.
    *Status (2026-12-05, branch `opt2`):* done, bit-identical: `powf_d` in
    parallel (6e5c6a3), routing's flood queue and buffers (c8cc3a8), the
    competition's pair shares once per step (4676559). What is left is
    order-bound or per lineage × region; see `docs/perf-baseline.md`.
17a. **Units: a consistency pass, then units as types.** Names and units
    drift. `ClimateParams::co2_ppm` holds a CO2 *partial pressure* in µbar
    (it is added to surface pressure in bar), so "ppm" is the wrong unit.
    Three layers, decided 2026-12-01:
    1. **Consistency pass** over `crates/sim`: every quantity gets a name
       and doc unit that match what the code does (`co2_ppm` → µbar), and
       per-cell/per-step/per-Myr rates are made explicit. Start with
       climate/geochem, where the bug was found.
    2. **`uom` in the core** (compile-time dimensions): typed quantities in
       `Params`, `World` fields and the climate/geochem code, so mixing a
       pressure with a mixing ratio, or a rate per year with one per Myr,
       fails to compile. Unwrap to raw values at DetMath call sites
       (`exp_d`/`powf_d`). Snapshots store plain SI values; bump `FORMAT`
       if field types change.
    3. **`iridium-units` at the edges** (runtime units, parsing): knob
       units become checked units instead of label strings; scenario files
       and knob overrides may give values with units (`co2 = "400 µbar"`,
       `plume_rate = "0.05 /Myr"`), checked and converted to SI once at
       load; the UI auto-scales for display (`3.2e7 yr` → `32 Myr`). Not in
       hot loops or the sim's arithmetic: it checks dimensions at run time,
       carries a unit per value, and scales composite units with platform
       `powf`. Guard: convert to plain SI `f64` at load, and test that a
       scenario loads to identical bits on Windows and Linux. A test checks
       each knob's runtime unit against its `uom` type. (Reviewed v0.2.1:
       MIT, depends only on `thiserror`, Rust ≥ 1.94.)
    *Status (2026-12-03, branch `units`; detail in
    `docs/units-as-types-status.md`):* layers 2 and 3 built, sim results
    bit-identical. One change from the plan: values are not stored as
    `uom` quantities (SI storage does not round-trip: 3 µbar comes back
    3.0000000000000004), but as `units::In<U>`, an `f64` held in unit `U`
    whose dimension and SI factor come from `uom`. Every knob row's unit
    text names a unit type; typed fields so far: the climate gases
    (`In<Microbar>`/`In<Bar>`) and the carbon/water-cycle parameters. Knob
    units are checked against `uom` by `tests/units.rs`; scenario files,
    `set_knob_text` and the examples take values with units; the knobs
    panel scales units for display. Owner's decisions (2026-12-04), built:
    keep `In<U>`; one year of 365 days everywhere (3.1536e7 s, was
    3.156e7 in the climate; results change); land fertility weathering
    has its own reference temperature (snapshot FORMAT 17); crustal flow
    in 1/Myr and cliff slope in m/m instead of "per 100 kyr" and "m per
    60 km". Left: typing tectonics, evolution, impacts, coast and erosion
    fields, and the two `iridium-units` parser bugs (guarded).
17. **Cross-platform check as a habit.** `scripts/crossplatform.ps1` is
    manual. Hash `World::snapshot_bytes()` instead of comparing printed
    output, and run it before pushes (a git hook or a scheduled run on the
    Linux box). *Built* (8f77478, cf0261f): `world_hash`,
    `scripts/crossplatform.ps1`, `scripts/linux-check.sh`, and an opt-in
    pre-push hook in `scripts/hooks/` (turning it on is the owner's call).
18. **Small viewer debts**: (the tree-of-life barcode is fixed by the
    clade-width view, Tab twice); continental-shelf bands still trace cell outlines up close (data
    resolution: the focus patch is the fix, → see item 13); the Monaspace OFL licence
    text should ship beside the bundled fonts (still open).
19. **Fullscreen 4K and a second screen** ("Planned: fullscreen 4K and a
    second screen"): fullscreen toggle, one UI-scale setting, docked
    layout, images sized in real pixels, 3D render scale if 4K is too
    slow, then a companion window for the second monitor with linked
    selection, and pop-out panels later. Movable, non-overlapping windows
    with remembered places are built (`windows.rs`, 2026-12-03);
    `PLANETSIM_WINDOW=WxH` sets the window size for testing. Fullscreen is
    built too (F11, `PLANETSIM_FULLSCREEN=1`), and the docked layout came
    with item 27. Left: the UI-scale setting, images sized in real pixels,
    and the companion window.
20. **Field guide, next** (built 2026-12-03, see "3. Generated field-guide
    entries"): not yet tried by hand beyond screenshots (drag, hover,
    search typing); search over page text; range rings on the flat map;
    event lines link the first two words as the species name, which a
    differently worded event would get wrong.
21. **Render rivers better** (owner, 2026-12-03). *Planned in full as
    phase 3 of `docs/deprecated/light-weather-water.md` (ribbons, width exaggerated
    with altitude); build it there.* Today they are straight
    lines from each river cell to the cell it drains into (`app/src/rivers.rs`),
    floating above the ground. In the screenshots they read as zig-zag
    polylines that cross the coast and don't sit in valleys. To do: draw them on the
    surface (in the globe shader or as decals), meandering below cell size,
    widening with discharge, ending at the coast, and matching the focus
    patch's own rivers where it is shown.
22. **One source of truth for ids and tables** (owner, 2026-12-04; rule in
    `CLAUDE.md`). Build and enforce it: (a) audit for hand-synced copies
    — resource and buffer ids, binding indices, enum lists mirrored in
    WGSL, Luau or scripts, index tables, names and palettes repeated in
    docs; (b) give each one a single definition (TOML in
    `crates/sim/data/` or `app/assets/`, or a Rust enum or const table)
    and derive the rest through `build.rs`, load-time reading or injection
    into shaders and scripts; (c) where two copies must stay, add a test
    or build check that fails when they differ; (d) add a lint or CI check
    so new hand-synced copies are caught. *Do it as part of the data-tables
    plan* (`docs/deprecated/data-tables.md`, steps F–I). Item 25's key table is one
    such table. *Partly built:* data tables A–G & I (palettes, theme, name
    parts, epithets, milestones, biospheres, regolith/rock labels),
    `data/knobs/*.toml`, `controls.toml` with the README key tables
    generated from it, `G0` shader headers (`shader_defs.rs`,
    `skylut::wgsl_consts()`, WESL + `GlobeUniform` layout tests), and live
    Luau sync tests. Left: data table H (`S6`), `CRATER_RATIO` (`G5`), and
    the lint (d).
23. **Moon: a lunar texture, and maybe phases** (owner, 2026-12-05). Today
    the moon (`app/src/moon.rs`) is an ico-6 sphere with vertex colours and
    displaced craters: 260 craters and 7 maria from a fixed seed, under a
    plain `StandardMaterial`. Close up it shows facets and smeared colour.
    To do: bake a lunar albedo and normal (or height) texture once from the
    same crater and mare model, rather than computing noise per pixel. Add
    rays from young craters, mare/highland albedo contrast, and the
    opposition surge from `brdf.wgsl`'s shadow-hiding term so the full moon
    looks flat-bright.
    *Phases, maybe:* the sun already lights it, so phases show geometrically.
    What's missing: moonlight on the planet's night side scaled by the
    phase (pairs with light-weather-water's optional moon glint),
    earthshine on the moon's dark side from the planet's day-side albedo,
    and perhaps a small phase readout in the HUD. Orbit and month stay
    shortened for viewing.
    *Built* (branch `moon-tex`, 2026-12-06; `worklogs/2026-12-06-moon-tex.md`):
    deterministic CPU-baked `512×512×6` mipmapped lunar albedo + object-space
    normal cubemaps (9 near-side-biased maria, ~1,607 multi-scale craters, 7
    rayed young craters; ~119 ms startup bake) and dedicated `moon.wgsl`
    reusing `brdf.wgsl`'s opposition surge with Lommel-Seeliger backscattering,
    live planet-albedo earthshine, and umbral/penumbral eclipse tint.
    *Planned in `G4` (owner, 2026-12-06):* phase-scaled **moonlight on the
    planet** (night-side diffuse fill + ocean moon glint in `globe.wgsl`),
    **moon visible in the daytime sky** (transmitted through foreground sky
    scattering so the sunlit face reads against blue sky while the dark side
    blends into the sky), and full **lunar phases** (driving moonlight,
    `DESIGN 28` tides, and a compact HUD phase readout).
24. **Aliasing at the horizon** (owner, 2026-12-05: "the horizon has some
    aliasing, or something"). *Screenshot 2026-12-05, low view over the
    sea at dusk:* a dashed dark line along the horizon, dashes evenly
    spaced. Likely cause, not yet confirmed: `atmosphere.wgsl` discards
    every ray that hits the analytic unit sphere (`air_sphere(cam, ray,
    1.0)`), but the globe and near-field meshes are faceted. Each
    silhouette edge is a chord that dips inside that sphere, so in the
    sliver between them neither the sky nor the ground draws and the clear
    colour shows: one dash per mesh edge, with gaps at the vertices. Fix to
    try first: discard against a slightly smaller radius (1 minus the
    mesh's chord sag and any sea-surface or relief offset at the limb), so
    the sky fills the sliver and the depth test hides it behind real
    ground. Alternatively, make the globe's silhouette analytic. Check with
    a PLANETSIM_DEMO screenshot at this view. If the cause is something
    else, the earlier candidates:
    - the planet's silhouette against the sky or atmosphere shell (no MSAA
      or a hard alpha edge);
    - the near-field or patch overlay meeting the globe;
    - grazing-angle shimmer in the ground texture or noise (mip or
      anisotropy at the limb);
    - the analytic twilight/air column, which was just changed (37dda5d).

    Fix it at its source, for example a coverage-based soft limb in the
    shader or MSAA/FXAA priced with `scripts/bench-frame.ps1`, rather than
    blurring everything. Pairs with light-weather-water phase 1 (terrain
    horizon shadows) on branch `light`.
    *Built* (`softer-light`, 2026-12-06): inside-shell depth-tested sky fill
    in `atmosphere.wgsl` eliminated the dark horizon wedge (`dusk-land-lowest`
    858 → 0 pixels) at zero frame cost. Re-check on CDLOD tiles in `G2`.
25. **Camera controls: movement keys, mouselook, more control** (owner,
    2026-12-05; owner types Colemak).
    - *Movement on W A R S*: forward, left, back, right. The owner's Colemak
      lives in keyboard firmware, so the OS and Bevy get Colemak codes.
      Bind `KeyW/KeyA/KeyR/KeyS` literally; WASD codes would land on the
      wrong keys. W, A, R and S are taken today (W ocean volume, A fauna,
      R rotation, S solar constant; see `main.rs` and `fauna.rs`) and have
      to move. That fits the knob keys moving behind a modifier or into the
      knobs panel anyway.
    - *Keys in one table* (per the one-source-of-truth rule): action →
      key → label. The help overlay, tooltips and menus read it, and
      rebinding later writes it, so QWERTY players can pick WASD.
    - *Mouselook at full zoom*: at ground level, drag turns the view (yaw
      and pitch about the eye) instead of orbiting the planet, and the move
      keys walk or fly over the surface. Blend from orbit to look as you
      zoom in, with no mode switch.
    - *Middle mouse = freelook* (maybe): hold to look around from where you
      are at any zoom, then release to snap back or stay. Left drag stays
      orbit, right stays the interact tool (`interact.rs`).
    - *More comprehensive*: Q/E (physical) to roll or turn, keys to raise
      and lower altitude, smooth keyboard zoom, a focus-on-selection key,
      bookmarked views, and inverted-y and sensitivity settings. Keep the
      lag-not-beats feel (camera eases; no pulses).
    *Built* (branch `scenario-menu`, 2026-12-05): one key table,
    `app/assets/controls.toml` (keys, labels, help groups, menu-only rows
    and the camera's feel), read by every system and the help bar. W A R S
    move along the ground, PageUp/PageDown climb and descend, left drag
    blends into looking around near the ground, middle drag looks around
    at any height, and the home view eases heading and look back. The knobs
    moved behind Alt and animals to L. Choices made unattended are in
    `docs/scenario-menu-status.md`. Then (branch `ui-shell`): C flies to
    the inspected place, Ctrl+1–4 fly to views stored with Shift+Ctrl+1–4,
    and Ctrl+Q / Ctrl+F roll; choices in `docs/ui-shell-status.md`.
    In-game rebinding is not built yet.
26. **Save- and load-scenario buttons, with a scenario menu** (owner, 2026-12-05). Saving exists only as
    keys (F5 quick save, Shift+F5 named save, F3 next scenario). Add a
    button that saves the current world as a scenario in `scenarios/<name>/`
    (the same `scenario.toml` format `scripts/scenarios.ps1` and F3 read).
    It asks for a name and a short description, and shows a note when
    saved. Put it in the menu from item 27.
    *Load scenario* goes next to it: a button that opens a scenario menu
    listing everything in `scenarios/` (and saves). Each entry shows its
    name, a one- or two-line description, and key facts: start age, seed,
    level, and whether life is on. A thumbnail of the globe would help if
    it's cheap. Pick one to load. The description lives in each
    `scenario.toml` as a `description` field, the single source the menu,
    `scripts/scenarios.ps1` and the docs all read. Add it to the three
    existing scenarios. F3 opens the scenario menu; it no longer loads the
    next scenario directly (see the rule below).
    *Biospheres fold in* (owner, 2026-12-05): a scenario becomes the only
    way to choose a start. Generated planets become scenarios with no field
    files (generated-lifeless, -primordial, -modern), `[life] biosphere`
    names a key in `biospheres.toml`, and the `life.start` knob, `LifeStart`
    and the L key go. Old saves map their index to a key. Detail in
    `docs/biospheres.md`, "Folding into scenarios".
    *Rule: no key throws the world away* (owner, 2026-12-05: "I don't like
    the L key clearing the sim like that"). No single keypress may discard
    or replace the running world. Today these do: `L` (new planet, next
    biosphere), `Backspace` and `Enter` (restart), `F3` (next scenario)
    and `F9` (load the quick save). Each becomes a menu button with a
    confirm ("Discard the current world?", with Save first, Discard and
    Cancel), or a key that only *opens* that menu. Exception: quick load
    (F9) stays a key, confirmed by a double tap (owner, 2026-12-05: F-keys
    are hard to hit by accident). The first press shows a notice, "Press F9
    again to load the quick save"; a second press within about 1.5 s
    loads, and anything else cancels it. No dialog. Quick save (F5) stays a
    key, since it loses nothing. Item 25's key table marks such actions as
    menu-only, so new ones can't be bound to a bare key.
    *Built* (branch `scenario-menu`, 2026-12-05): FILES buttons, the menu
    (F3), the save form, the discard confirm, F9 twice, generated
    scenarios and biospheres by key. Choices made unattended are in
    `docs/scenario-menu-status.md`.
27. **UI review: hierarchy, organization, menus, window chrome** (owner,
    2026-12-05). Audit every panel and overlay (HUD, knobs, tree of life,
    field guide, inspector, help, notices, the movable windows in
    `windows.rs`) for:
    - what is primary and what is secondary;
    - grouping that matches the game's verbs (observe, meddle, time, files);
    - a real menu bar or command menu that every key action is also
      reachable from, labelled with its key from item 25's table;
    - consistent window chrome (title bar, close, pin, drag, resize,
      remembered places).

    Hold it to the look in DESIGN's feel notes: CAD meets RTS tools, and
    Grafana meets vintage natural-science plates. Write up the findings and
    a proposed layout for the owner before building.
    *Built:* the review (`docs/deprecated/ui-review.md`, 5e02949) and all six of its
    build steps with the defaults for its five decisions (branch
    `ui-shell`, up to 1bcc3d7). Left: the status line, compact PLANET and
    sparkline FORECAST, resizing, the show/hide list, and a command
    palette if wanted (`docs/ui-shell-status.md`).
28. **Water levels along coasts: a visible waterline, and tides** (owner,
    2026-12-05, from a screenshot of an icy coast at a low sun: the sea
    runs into the land through haze, with no edge where they meet). Light-
    weather-water phase 2 covers shallow-water colour and foam, but not the
    line itself. To do, with that phase:
    - *The waterline:* where the sea surface meets the ground, a crisp
      edge. Water goes clear right at the edge (depth → 0); there's a
      darker wet band just above it and a thin swash or foam line along it,
      at every zoom. It's a strong cue to read where land starts.
    - *Tide marks:* the wet band's height comes from the coast's tide
      range, already in the sim (`coast.tide` and `coast.big_tide` knobs,
      amplified on wide shelves; `coast.rs`). Big-tide coasts show wide
      wet flats and a strandline; narrow-tide coasts a thin line. Maybe
      the water level itself rises and falls with the moon's phase and
      the visual day (pairs with 23's moon). Shown exaggerated like
      relief, so it reads from height.
    - *Ice coasts* (as in the screenshot): an ice-foot edge or tide crack
      where sea ice or shelf ice meets land, instead of a beach.

    Check at the same low view as the screenshot and at regional zoom.
    Also look at how the near-field or patch ground meets the globe's sea
    at the coast (close-up-look step 4).
    - *Rough coasts as the land moves (owner, 2026-12-05,
      screenshot `docs/shots/coast-rough-2026-12-05.png`):* as isostasy
      and sea level shift the coast, it changes in rough, blocky steps.
      Up close, rectangular blocks of land and sea sit at different water
      levels, with flat tan plains just above the sea and square holes
      where the patch, near field and globe disagree. To check:
      - whether the patch and near field use an older sea level or older
        heights than the globe (spun up once and not re-levelled as the
        sim moves on);
      - whether whole cells flip between land and sea in one step, rather
        than the shore moving smoothly (interpolate in time; the owner
        prefers lag to beats);
      - the low flats that the marine fill or lake fill leave at sea level.

      This goes first in item 28, before the waterline look. It also
      touches item 32 and the LoD plan's phase 6 hand-over.

      *Fixed on branch `rough-coasts` (2026-12-05;
      `worklogs/2026-12-05-rough-coasts.md`).* The main cause was the
      globe's coast being paint (cell code plus coast noise, up to a cell
      off) while the near field and patch raised relief on the cells'
      land; the patch was also frozen to its cut, and its seed made the
      flat plains. Now one rule (`app/src/shore.rs`): a coast height from
      the live cells plus the coast noise, the surface eased on it, the
      patch drawn as its change since its seed, and land where the final
      surface is above the live sea level. Open: the far globe keeps the
      paint-only coast (LoD phase 2), and the running patch isn't
      re-levelled in its own simulation (phase 6).
29. **Rivers into the sea: salinity and fertility from physics** (owner,
    2026-12-05). Today `sea_fertility` (`World::update_fertility`) is an
    index per cell, 1 − exp(−(upwelling + dust + river)). The river term
    counts only discharge in that same cell. Nothing is carried along the
    coast or offshore, nothing is used up, and there is no salinity. Make
    both stocks moved by fluxes (as in 7a: no set
    points):
    - *Salinity* per sea cell, as a salt-and-freshwater balance:
      evaporation raises it; rain, river discharge at the mouth and ice
      melt lower it; ocean currents (the gyre solve) and mixing carry it
      between cells. A total salt stock is conserved, apart from evaporite
      burial in closed basins and hydrothermal input. Brackish river
      plumes, salty enclosed seas and fresh polar surface water come out
      of it.
    - *Nutrients* (N, P, silica) as stocks: weathering on land, washed out
      by runoff (reusing the soil-fertility terms), delivered at river
      mouths with the sediment load (`erosion.rs`); plus upwelling and
      dust. Carried by the same currents, drawn down by marine production
      (life), returned by remineralization, and buried with organic
      sediment. Sea fertility becomes what's there, not an index.
    - *Feeds:* salinity niches for life (6) and brackish mouths (Coasts,
      "River mouths are brackish"); eutrophication and shelf anoxia (2);
      sea-ice freezing point and density; the shown water colour. Light-
      weather-water phase 2 takes silt and plankton from the sim (`mud`,
      `life.z`), so plumes show where the physics puts them.
    - *Rules:* deterministic (DetMath, no parallel float sums), snapshot
      FORMAT bump, every coefficient a knob. Calibrate to Earth today
      (mean ~35 g/kg; the Amazon plume, the Baltic and the Red Sea as
      checks).

    Do it with nutrient cycles (2), which already plans N/P stocks and an
    ocean transport choice (deep pool or full transport). This item
    decides that choice: full transport by the existing current field.
30. **Better stand-ins for life, wind and currents, and impacts** (owner,
    2026-12-05). These are placeholders today and should get better ones,
    still not final art. Follow "bake, don't compute per pixel" and
    physical looks, keep motion eased (no pulses), and price each in
    `scripts/bench-frame.ps1`.
    - *Life on the globe* (`globe.wgsl` life marks: plant cover, canopy,
      sea bloom, lights; `fauna.rs` animals as gizmo line specks): bloom
      swirls and canopy from baked tiles, not more noise taps. Animals as
      small instanced sprites or glyphs sized by density, in the
      field-guide plate style, rather than gizmo lines. Lights for
      societies, only where the sim has them.
    - *Wind and currents* (`effects.rs` flow particles, F key; drawn as
      gizmo lines from CPU particles): GPU-advected streaks or a
      line-integral texture on the surface, coloured by speed, fading by
      age, at a fixed density on screen at any zoom. Currents follow the
      sea surface and wind sits at height with a little parallax.
    - *Impacts and player effects* (`globe.wgsl` `player_effects`: glow,
      flash, shockwave ring, dust pall, melt; plume heat rings; 8 slots):
      a shockwave driven by size (a real expanding ring speed and an
      ejecta curtain), the dust pall carried by the wind field, a melt sheet
      cooling with a baked crack tile, and a sky flash that lights the
      atmosphere shell. Impacts mark the ground through the sim's crater
      state, not only for 14 s. Then the other effects (brush ring, plume)
      in the same style.
    Touches `globe.wgsl` and `effects.rs`, so do it after `light` lands.
    *Built* (2026-12-05, branch `standins`): animals as baked glyph
    sprites, spawned in view. (Branch `standins2`): wind and current
    streaks from the sim's fields, bloom and canopy from a baked tile;
    impacts planned in `docs/deprecated/impacts-plan.md`. The rest is open, see
    `docs/standins-status.md`.
31. **Level of detail as an optimization** (owner, 2026-12-05). Plan:
    `docs/deprecated/fractal-lod-and-landforms.md` and `docs/rendering-and-lod.md`
    (GPU fields and CDLOD tiles, a GPU shader with a Rust twin, no pops
    at the patch hand-over). The aim here is frame time: fewer vertices
    and fragments for the far globe, more near the camera, so a 4K frame
    gets cheaper as you zoom in rather than dearer. Finer tiles at the
    limb also help the horizon dashes (24). The plan's open decisions (the
    patch hand-over, cavity shading on today's mesh) go to the owner
    before building. Measure every step under the bench hold.
    *Built (`G2` complete, 2026-12-06):* Phase 0 (`lod-phase0`, `sim::detail`
    Rust/WGSL parity twin), Phase 1 (`lod-phase1`, `worklogs/2026-12-06-lod-phase1.md`:
    CDLOD 33×33 cube-sphere globe tiles, 9.0× globe triangle reduction, baked
    6-face cell-lookup texture, continuous seam morphing, flat map on
    `refine.rs`), Phase 2 (`lod-phase2`, `worklogs/2026-12-06-lod-phase2.md`:
    ALU `gnoise` `disp_recipe` tile vertex displacement, `fbm_recipe_split`
    frequency-split bump, unified coasts, camera/picking on twin, `nearfield.rs`
    retired), and Phase 6 (`lod-phase6`, `worklogs/2026-12-06-lod-phase6.md`:
    `Patch::refine` 102.4 km `512² × 200 m` coarse-to-fine focus patch sampled
    directly on CDLOD tiles, `OverlayMaterial` & `focus` `discard` hole cutout
    retired). Next: `G3` (post-LoD shader budget trim & quiet release 4K bench).
32. **Close-up glitches and frame-time checks** (left from the 4K work,
    2026-12-05; detail in `docs/frame-4k.md` "Open"):
    - A sharp-edged dark pit in the near distance at the lowest camera
      (the bench's `land-lowest` shot): shaded ground seen through a cut,
      likely the near field sunk under the patch showing where the patch
      overlay doesn't cover it.
    - A thin black line on the horizon at the lowest camera: the far
      edge of the near field or of the sky shell. Likely the same as the
      dashed horizon in 24 (sky discards on the analytic sphere); fix there.
    - Measure that the morphs don't pop: a bench view that descends from
      0.02 to the lowest camera and logs the change per frame (the
      owner's motion checks, `out/viewer.jsonl`).
    - Frame times on a quiet machine, in a release build and fullscreen.
      The last runs were on a busy machine, and the CPU side of the frame
      looked 1–3 ms slower after `life` merged. The GPU passes were
      unchanged.
33. **Timescales and pace: the step, climate cadence and game modes**
    (owner, 2026-12-05: "are we running climate too frequently?").
    Plan in `docs/deprecated/timescales.md`: keep the 0.1 Myr step, run climate,
    carbon and life every 2 steps (no measurable drift, 34–40 % cheaper
    steps), and move the pace per phase into data with two modes:
    gameplay, paced by the player's decisions (~2 h from the Hadean to
    tool users), and snowglobe, capped for smooth motion (~20 min).
    The pace never outruns the physics, and the display's delay is
    capped at slow pace. Open questions at the end. Not started.
34. **Early Earth: a cooling world, its first air and oceans, and the
    dawn of life** (owner, 2026-12-05). Plan in `docs/deprecated/early-earth.md`:
    planet age as state (Sun, radiogenic heat, impact flux), an early
    carbon cycle without the start-in-balance calibration, a magma-ocean
    box model handing over to the mesh, lid regimes from mantle heat, life
    starting by an origin rate rather than a seeded biosphere, and the
    oxygen rise from stocks of reductants. Seven phases; open questions
    for the owner at the end. Not started.
35. **Softer light: diffusion and lighter shadows** (owner, 2026-12-05:
    "the light still feels too harsh, we need some diffusion, I think the
    shadows are too dark"). From the physics, not a brighter flat ambient:
    - *Ground bounce from the sun:* today the bounce under
      `brdf_hemisphere` is scaled by the fixed night ambient (0.025), so a
      slope turned from the sun gets almost nothing back from the sunlit
      ground around it. Scale the bounce by the sunlight on level ground
      times the regional albedo (bright deserts, snow and cloud-free sand
      fill shadows strongly; forest and sea weakly).
    - *Skylight with multiple scattering:* `skylut.rs` and `air.wgsl` are
      single scattering, which under-counts the sky's light on the ground
      (most in thick or dusty air). Add a multiple-scattering term (e.g. a
      small precomputed multiple-scattering table, Hillaire 2020) so the
      sky fill matches clear-sky ratios (diffuse about 10–20 % of global
      light at mid sun on Earth, more in haze).
    - *Haze and dust from the sim* raise the diffuse share and soften the
      sun (wider sun aureole, softer terminator), as the air already holds
      them.
    - Check against Earth: shadowed-to-lit ratios on photographs of clear
      and hazy days; the bench's `land-38km`, `dusk-land-lowest` and
      `forest-lowest` views by eye; frame cost under the bench hold.
    Pairs with light-weather-water phase 1 (terrain shadows, alpenglow):
    once cast shadows exist, this fill is what lights them.
    *Built* (`softer-light`, 2026-12-06): Hillaire (2020) isotropic
    multiple-scattering LUT (`skylut.rs`), two-lobe Mie aureole, midpoint MS
    in `air.wgsl`, sun/sky-driven `brdf_ground_bounce`, lit-mode skylight,
    clear-sky zenith white balance, and unified optical constants.
36. **Post-LoD shader budget trim and optimization** (owner, 2026-12-05).
    Lowest 4K views currently miss 60 Hz at p99 (`land-lowest` 16.8 ms,
    `dusk-land-lowest` 18.1 ms, `forest-lowest` 19.9 ms), ~92 % pixel
    shading. Once LoD phases 1 → 2 → 6 reclaim 4–7 ms (globe quad
    overshading, near-field/patch double shading, coarse bump octaves to
    vertices), audit and trim the remaining fragment budget: `ground_detail`
    and `fbm3` colour loops (~7–9 ms at close views; move coarse colour
    octaves to vertices or baked tile surfaces), shader register pressure,
    haze/noise taps, and shader validation covering WESL files as well as
    WGSL. Target: comfortable headroom under 16.7 ms p99 at 4K for
    landforms, water, rivers, horizons and clouds.
37. **Spending spare triangle and CPU budgets** (owner, 2026-12-05).
    Measured on the owner's machine (RTX 3070, Ryzen 7 5700X3D): flat
    geometry takes only 0.55–0.77 ms for 3.6M triangles, and the sim CPU
    pool is >90 % idle at gameplay pace. Once LoD phases 1 → 2 → 6 free
    fragment headroom:
    - *Triangle budget (lightweight/baked shaders, avoiding sub-pixel slivers
      on `globe.wgsl`):* true displaced landform silhouettes (LoD 2–5),
      instanced 3D close-up vegetation stands and reefs fading into canopy
      tiles, 3D river ribbons and glacier fronts/icebergs, 3D articulated
      close-up fauna and society landmarks, multi-layer cloud towers, 3D
      aurora curtains, and 3D impact ejecta / volcanic plume geometry.
    - *CPU budget (idle cores + background threads):* trade CPU for GPU
      fragment ms via CPU-baked horizon shadow maps, altitude-aware
      multi-scattering sky LUTs, regional cloud/aerosol maps, and CDLOD
      tile selection; spend sim cores on deeper coupled physics (item 38,
      nutrients/salinity, Tier-1 geology record), Level 7 (`164k` cells)
      default resolution once cadence 2 lands, higher lineage cap and
      lineage-clustered forecasts, 102 km coarse-to-fine focus patches, and
      the dedicated `fundsp` procedural audio thread.
38. **Additional coupled planetary feedbacks** (owner, 2026-12-05, within
    sim CPU budget). Physical stocks-and-fluxes loops (no arbitrary rules):
    - *Real local wildfire ↔ forest/grassland bistability* (burning tall
      canopy opens land to grasses, raises albedo and runoff, and pulls O2
      down; ties `fire_use` lineages into continental climate).
    - *Ozone / UV shield ↔ land colonization and mutation rate* (harsh UV
      below ~0.01–0.02 bar O2 suppresses land survival while feeding
      prebiotic chemistry and mutation pressure).
    - *Thermohaline circulation ↔ polar melt and deep-ocean anoxia* (pairs
      with DESIGN 29 salinity: polar freshening slows overturning, cuts
      poleward heat transport, and stalls upwelling into deep anoxia).
    - *Methane hydrates / permafrost carbon reservoir ("clathrate gun")*
      (slow burial in cool epochs; rapid warming releases a CH4 spike).
    - *Ocean pH / carbonate saturation ↔ calcifiers and reefs* (CO2 spikes
      stunt shelled plankton and reefs, prolonging high CO2 and weakening
      coastal wave shelter).
    - *Soil water-holding ↔ evapotranspiration ("Green Sahara" bistability)*
      (coupling root-built soil depth to moisture retention and ET).
    - *Deglaciation / sea-level unloading → volcanic CO2 pulse* (lithostatic
      unloading triggers temporary volcanic outgassing to help terminate
      deep glaciations).
    - *Dynamic cloud-albedo and biological/dust aerosol feedback* in
      `climate.rs` (single source for both climate sensitivity and Light
      Phase 5 clouds).
39. **Per-scenario goals** (owner, 2026-12-06). Allow each scenario
    (`scenarios/<name>/scenario.toml`, single source of truth) to declare
    optional goals/objectives tailored to that world — for example,
    terraforming a lifeless start, escaping or surviving a snowball, reaching
    oxygenation or tool-using societies within a window, or keeping a modern
    climate stable. Goal evaluation and progress/reward policy live in Luau
    (`rules/`) reading world summaries and milestones (never hardcoded in
    Rust); the UI (and companion window) shows goal status, progress, and
    optional forecast odds, while sandbox/snowglobe scenarios may omit goals.

### Open decisions (for the owner)

Moved to `docs/roadmap.md`, "Open questions and decisions for the owner",
which is the one list. Default-world cooling, gyres, the focus-patch
defaults and the primordial greenhouse are under "Settled" there. The coast
mix (M3), Earth today's cold start (M4) and pushing (B1) are still open.

### Suggested order (reviewed 2026-12-05)

*Superseded by the queue in `docs/roadmap.md` (2026-12-05). It is kept
here as the record of the tracks that ran overnight. Most of it is done:
26, 27, 25 and the menu and chrome, 17, the climate speedups, and light
phase 0.*

Three tracks run side by side. Each has one owner, so files don't collide.

**Interactive / UI shell** (one agent, in this order):
1. Save- and load-scenario menu (26): self-contained, playable at once.
2. UI review (27): a write-up and proposed layout for the owner, no code.
3. Camera controls and the key table (25), after branch `light` lands,
   because `light` is editing `camera.rs` and `main.rs`.
4. Then the menu and window chrome from 27 as approved, with 19.

**Optimization** (one agent, bit-identical results):
1. Cross-platform check by snapshot hash (17), the gate for everything after.
2. `docs/deprecated/optimization-plan.md`, then hot paths (16) and forecast cost (15).
   Time measurements under the build-queue bench hold (see the build skill).
3. Level of detail for frame time (31), after `light` lands: first a
   write-up of the plan's open decisions for the owner, then build.

**Viewer stand-ins** (whoever is free after `light` lands): better
stand-ins for life, wind and currents, and impacts (30).

**Light, weather and water** (branch `light`, `docs/deprecated/light-weather-water.md`):
phase 0 is in progress. It also owns horizon aliasing (24), coast waterlines and tides (28, with phase 2), moonlight and
earthshine (23's phase part) and rivers (21, its phase 3). The moon texture
(23) goes to whoever is free after that.

**After these:** the rules game loop check (11), Earth-today calibration
(8), the Shore habitat and coastal feedbacks (9), nutrient cycles (2), the
data-tables plan with 22, procedural evolution phases 2–4 (3), and river salinity and nutrients by physics (29, with 2). Mesh and
tectonics research (10) waits until the game loop exists.
