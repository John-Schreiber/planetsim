# Genesis: the ways life can start

Status: plan only, no code (owner, 2026-12-05). It extends
[early-earth.md](early-earth.md) section 3 and phase 5. Open questions are
in the [roadmap](../roadmap.md).

The early-Earth plan has life start by one rate per region (abiogenesis),
with spontaneous starts and panspermia as modes. The owner wants the whole
range: more birthplaces, more ways to start, aimed panspermia as a player
action, and the weird outcomes. This page plans them as one system, so
each idea is a row of data or a term in the same rate, not a special case.

Rules it keeps:
- **Physics first.** Every path needs a physical cause in the sim's state:
  water, energy, feedstock, temperature, impacts. Nothing is scripted to a
  date. The look comes from the sim state.
- **Weird, not Earth.** Each path leaves its own marks on the first life,
  so worlds differ in how life began, not only when.
- **One origin, unless sterilized** (owner): while anything lives the
  origin rate is off; panspermia arrivals and the special outcomes below
  follow the same rule unless noted.
- **Data and Luau.** Birthplaces, paths and their weights are rows in
  `crates/sim/data/origins.toml`; the quirks of origin are drawn in
  `rules/life.luau`. Rust does the rates over the mesh and the seeding.
- **Deterministic.** Every roll comes from the world's own random stream
  keys, so a seed replays the same genesis on every machine.

## One rate, many terms

The early-Earth rate is

    rate(region) = origin_rate × area × water × energy × chemistry × window

Here it becomes a sum over **birthplaces** (where) times **paths** (how):

    rate(region) = Σ_birthplace weight_b × site_b(region)
                   × Σ_path boost_p(region) × window(region)

Each birthplace has its own site term from the sim state. Each path adds
to the feedstock or energy at that site. When the planet rolls an origin,
it picks the region, then the birthplace and path in proportion to their
share, and the founder lineage carries both as its **origin record**
(shown in the field guide and the tree's root).

## Birthplaces (where)

Each is a row in `origins.toml`: the site term, a default weight, and what
the founder inherits. Earth defaults weight vents and ponds highest.

| Birthplace | Site term from the sim | Founder inherits |
|---|---|---|
| **Hydrothermal vents** | the vent field: spreading ridges, arcs, plumes, heat-pipe volcanism | chemical energy (`chemo`), heat tolerance, impact survival (`impacts.vent_survival`) |
| **Tide pools and hot-spring ponds** | emergent land × wet–dry cycling (runoff, moisture balance) × volcanism; big tides on wide shelves add cycling | soup-eating (`hetero`) or early light use, UV tolerance |
| **Freezing sea ice** | sea ice that freezes and thaws (eutectic veins concentrate the chemistry); needs a cold world with open water nearby | cold optimum, salt tolerance, slow metabolism |
| **Cloud and haze droplets** | the organic haze from early-earth phase 1 × cloud water; reduced air | airborne spores first: wide dispersal, a hazard on the surface |
| **Deep crust** | pore water in thick crust × heat flow; independent of the surface | slow, hidden, survives sterilizing impacts; surfaces later at vents and springs |
| **Mineral surfaces (clay, pyrite)** | weathering clays or vent sulfides × wet–dry | the takeover path below |

A world's geography then decides which births are likely: a cold,
watery world tends to ice births, a volcanic island world to ponds.

## Paths (how)

Paths raise the rate at sites; they are not separate rolls.

- **Plain chemistry** (the baseline): the feedstock term from a reducing
  air, falling as O2 rises.
- **Impact-made chemistry:** an impact into a reducing air makes HCN and
  organics, and its crater holds a hot-water system for 0.1–1 Myr. Each
  crater adds a local boost that decays over that time. Sterile impacts
  still help. This is what makes aimed impacts useful (below).
- **Lightning and UV:** storm activity (from the climate's convection and
  moisture) and the UV reaching the surface (no ozone before oxygen) add
  to the feedstock where water is present. Tied to the air's makeup: a
  CO2–N2 air makes far less than a reducing one.
- **Mineral first, then takeover:** a self-copying mineral system starts
  first at clay or sulfide sites (a "proto-life" stock per region, shown
  as a layer, not as lineages). It raises the rate of a true origin there.
  When the true origin happens, a **takeover** event replaces the mineral
  system: a visible moment in the chronicle and the root of the tree.
- **Panspermia** (natural): an impact carries life with a small chance,
  higher for slow, gentle deliveries (impact speed, angle, size: big hot
  impacts sterilize what they carry). It lands at the impact site and only
  takes if the site is habitable. Its quirks of origin are drawn apart
  from home-grown life, so it can look alien.

## Panspermia as a player action (aimed impacts)

The game already lets the player order impacts: the targeted asteroid,
whose steering nudge scales as 1/lead time (DESIGN, "Targeted asteroid").
Genesis adds a cargo choice, not a new verb:

- **The player chooses** where it lands, and how: a comet or an asteroid,
  slow and shallow (gentle, more survives) or fast (more chemistry, less
  survival), and the lead time (cheaper early, less precise).
- **The sim decides** whether it carries organics or life, from the
  impactor type and a chance, and whether life takes, from the site.
  Even a sterile impactor raises the local origin rate through
  impact-made chemistry.
- **It obeys the origin rule:** on a living world, a life-bearing impact
  adds no new root (the rate is off), but its chemistry boost and any
  damage still apply.
- **Cost and odds** are knobs in `origins.toml` and the rules, so a
  playtest can tune "aim and hope" between too sure and too random.

This replaces decision E5 "no, only conditions": the player still can't
place life, but can aim an impact and hope.

## Weird outcomes

- **Return from the Moon** (ties to DESIGN 23): big impacts throw rock off
  the planet; some carries life (a share by impact size and the life at
  the site). It is kept as an **ejecta reservoir** with a decay time
  (Myr) and a return rate. After a sterilizing event, returning rock can
  reseed the world: a new root marked "returned", with the old lineage's
  traits, not new quirks. The Moon's surface can show the scars.
- **Shadow biosphere:** at a second, rarer origin roll that ignores the
  "rate off" rule, a mirror-chemistry lineage can start. It can't share
  food with the main tree (opposite handedness), stays small in a narrow
  niche, and can break out if the main tree collapses. Off by default in
  Earth scenarios; on in "weird" scenarios. A knob.
- **Other solvents** (later): on cold worlds with liquid ammonia or
  methane and no liquid water, an origin path with its own window. Needs
  the climate to track those liquids first. Listed for later.

## What the player sees

- An **origin potential** map layer: the summed rate per region, split by
  birthplace on hover, so the player can see where life could start and
  why.
- Proto-life (mineral path) as a faint layer; crater hot-water systems as
  a fading glow at the crater (from the sim state, not decoration).
- The chronicle and the tree's root record the birthplace, the path, and
  takeovers, returns or shadow starts.
- Aimed impacts show their predicted landing ellipse and the odds of
  "carries life" and "takes" before the order.

## Phases

Each after early-earth phase 5 (the base rate and `Evolution::originate`).

1. **Birthplaces as rows:** vents and ponds move into `origins.toml` rows;
   add sea ice and deep crust (their site terms exist in the sim:
   sea ice, heat flow, crust thickness). Origin record on the founder.
2. **Paths:** impact-made chemistry (crater boost with decay), lightning
   and UV (needs storm activity and surface UV from the climate).
3. **Panspermia, natural and aimed:** cargo on sampled impacts; the cargo
   choice and odds on ordered impacts; the "rate off" rule.
4. **Mineral takeover:** the proto-life stock, its layer, the takeover
   event.
5. **Return from the Moon:** the ejecta reservoir and returns; ties to
   DESIGN 23's moon.
6. **Shadow biosphere:** the second roll and the mirror lineage's
   isolation from the food web.
7. **Cloud births and other solvents:** after the haze and the climate
   can carry them.

Tests per phase: the rate is zero without its site (no ice births on a
warm world, no deep-crust births in thin crust); a seed replays the same
genesis; the origin record survives save and load; across seeds of
`generated-hadean`, the mix of birthplaces follows the weights and the
geography; aimed impacts change only odds, never force a start.

## Open questions (defaults taken)

- **G1. Default weights:** vents and ponds high, ice and deep crust
  medium, clouds and mineral low. Tune from seeds.
- **G2. Shadow biosphere:** off in Earth scenarios, on in weird ones.
- **G3. Aimed panspermia cost:** priced like a targeted asteroid plus a
  cargo surcharge; the odds shown before ordering.
- **G4. Return from the Moon:** on by default; returns keep the old
  lineage's traits.
