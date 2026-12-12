# Plan: from a cooling world to the dawn of life

The owner, 2026-12-05: "we also need a plan to better represent the
formation of the early atmosphere and crust from a cooling world, and the
dawn of life."

Status (2026-12-05): **plan only, no code.** Branch `early-earth`. The
owner hasn't reviewed it yet. Each choice made without the owner is listed
under "Open questions" with the default this plan takes.

This page covers the first two billion years: a magma ocean skins over,
steam rains out into the first oceans, the crust recycles and then settles
into plates or a lid, life starts somewhere, and much later oxygen fills
the air. In the game this is the fast opening. The player watches a planet
make itself and nudges it, and life arrives when the planet allows it.
Nothing is scripted to happen on Earth's schedule.

Four directions from the owner shape every section:
- **Stocks and fluxes, not thermostats** ([DESIGN.md](../DESIGN.md), item
  7a). Each loop below is a reservoir with sources and sinks. Its
  level follows from the balance, never from "relax toward a target".
- **Weird, not Earth.** Earth is the calibration, not the script. Another
  seed may keep a stagnant lid, never oxygenate, or start life twice.
- **Fully procedural evolution** ([Procedural evolution](procedural-evolution.md)).
  First life is an event with a rate. Its traits come from where it
  started, and the evolution model takes it from there.
- **Looks come from physics and sim state.** The magma glow is
  temperature, the hazy orange sky is methane over carbon dioxide, and the
  sea's colour comes from what is dissolved in it. Nothing is decoration.

## What exists today

| Area | Where | What it does | What is missing for an early world |
|---|---|---|---|
| World creation | `World::new`, `noise_fields`, `assemble` (`world.rs`) | Noise continents (29 % land), ocean floor aged up to 180 Myr, uplift belts, climate spin-up, then `Evolution::seed` | No molten or crustless start. The planet is born with today's crust, oceans and air |
| Scenarios | `scenario.rs`, `scenarios/*/scenario.toml` | Level, seed, knobs, biosphere, optional rasters. `epoch_ma` is a label only ("the simulation clock still starts at zero") | No planet age. `earth-primordial` fakes 3.8 Ga with hand-set knobs (75 % Sun, 14 h day, 0.3 bar CO2, 10 mbar CH4, no O2) on today's map |
| Interior heat | `TectonicParams::mantle_vigor`, `mantle_heat_decay_gyr` (`tectonics.rs`) | Vigor scales plate speed and plumes and decays e-fold over 3 Gyr **from the moment the world is made** | Not tied to planet age, no radiogenic isotopes, no heat flow, no mantle temperature |
| Tectonics | `tectonics.rs` | Rigid plates, ridges, subduction, arcs becoming continents, rifting, plumes; continental vs oceanic as a bool plus thickness; plate decisions can't read the surface ("Rule: continents stay predictable") | Always plates. No magma ocean, no stagnant or heat-pipe lid, no drips, no felsic crust made from the recycling of mafic crust |
| Carbon | `World::carbon_cycle` (`world.rs`), `geochem.rs` | One surface CO2 stock: outgassing in (ridge, arc, plume activity), continental silicate weathering and shell burial out, solved implicitly | Calibrated by **assuming the starting world is in balance** (`weathering_ref`, `co2_ref`, `activity_ref` taken after `calibration_plate_steps`). An early world starts far from balance. No seafloor weathering, no ocean–air split, no mantle carbon reservoir |
| Water | `World::water_cycle`, `ocean_water_m3` | Ridge degassing, subduction regassing scaled by ocean depth, temperature-driven escape, comet water | Oceans exist from the start. No steam atmosphere, no condensation, no runaway limit in the climate |
| Air | `ClimateParams` (`climate.rs`) | Partial pressures of N2, O2, Ar, CO2 and CH4, with forcing for CO2 (log), CH4 (√) and pressure broadening; linear outgoing longwave `olr_a + olr_b·T` | No H2O-dominated air, no runaway or Simpson–Nakajima limit, no H2, no haze, N2 fixed |
| Oxygen and methane | `World::evolve` (`world.rs`) | O2 is a stock: oxygenic biomass and coal in; volcanic and erosion sinks scaled to Earth today | CH4 **relaxes to a target** (a set point). O2 sinks have no memory: no ferrous-iron ocean, no reduced crust, no escape that oxidizes the planet |
| Sunlight | `planet.solar_constant` | One number | No brightening with the Sun's age |
| Impacts | `impacts.rs` | A Poisson process with a power law; craters, dust, comet water, killing life | A constant rate. No early bombardment, no impact-made reduced air, no ocean-boiling impacts |
| Life's start | `Evolution::seed` (`evolution.rs`), `crates/sim/data/biospheres.toml` | A scenario names founder lineages (`lifeless`, `primordial` = one vent chemotroph, `modern`), planted at capacity everywhere at once | **No origin of life.** A lifeless world stays lifeless forever. `first_life` is marked at seeding |
| Life's limits | `EvolutionParams` | `life.t_min` −20 °C, `life.t_max` 122 °C, vent energy from `vent_field` (spreading and arc boundaries) | Boiling point not tied to pressure (DESIGN item 1). No prebiotic chemistry, no UV, no wet–dry land |
| Milestones | `crates/sim/data/milestones.toml` | Life firsts, and "the Great Oxidation" at an O2 threshold | No planet milestones (crust, first ocean, first craton, plates begin) |

## The Earth record, briefly

Rough dates the plan calibrates against. Each comes with a source in
"References".

| Event | When (Ga) | Evidence |
|---|---|---|
| Solar system (CAI age) | 4.567 | Connelly et al. 2012 |
| Moon-forming impact; magma ocean | ~4.51 | Barboni et al. 2017 |
| Magma ocean solid, steam rains out | within ~1–5 Myr of the impact | Elkins-Tanton 2012; Hamano et al. 2013; Zahnle et al. 2010 |
| Oldest zircon: crust exists | 4.404 | Wilde et al. 2001; Valley et al. 2014 |
| Liquid water at the surface | by ~4.3 (zircon δ¹⁸O) | Mojzsis et al. 2001; Wilde et al. 2001 |
| Early CO2 drawn into the mantle; cool early Earth | by ~4.3–4.0 | Sleep & Zahnle 2001; Zahnle et al. 2010 |
| Heavy bombardment tail | declining from 4.5 to ~3.5 | Neukum et al. 2001; Bottke & Norman 2017 |
| Possible biogenic carbon | 4.1 | Bell et al. 2015 |
| Last universal common ancestor | ~4.2 (4.09–4.33) | Moody et al. 2024 |
| Vent-precipitate microfossils (disputed) | 3.77–4.28 | Dodd et al. 2017 |
| Biogenic graphite, Isua | 3.7 | Ohtomo et al. 2014 |
| Stromatolites | 3.43 | Allwood et al. 2006 |
| N2 pressure no higher than today | ≤ 1.1 bar at 3.5 | Marty et al. 2013 |
| Day length | ~13 h at 3.2 | Eulenfeld & Heubeck 2023 |
| Modern-style plate tectonics widespread | ~3.2–2.5 | Cawood et al. 2018 |
| Continental crust at ~65 % of today's volume | by 3.0 | Dhuime et al. 2012 |
| Mantle at its hottest (+150–250 K over today) | ~3.0–2.5 | Herzberg et al. 2010 |
| Widespread emergent land | ~2.5 | Flament et al. 2008; Bindeman et al. 2018 |
| Oxygenic photosynthesis | by ~3.0–2.7 | Crowe et al. 2013; Planavsky et al. 2014 |
| Great Oxidation Event begins (O2 > 10⁻⁵ PAL) | ~2.43 | Gumsley et al. 2017; Poulton et al. 2021 |
| O2 rises for good | ~2.22 | Poulton et al. 2021 |
| Banded iron formations peak | ~2.5 | Bekker et al. 2010 |

## 1. A cooling world: magma ocean to crust

### What happened

After the Moon-forming impact, the mantle was largely molten. A magma
ocean loses heat as fast as its atmosphere lets it. Under a thick steam
and CO2 blanket the top of the atmosphere radiates no more than about
280 W/m² (the runaway limit), so the magma ocean freezes from the bottom
up in about 1 Myr, up to a few Myr if the blanket is thick (Elkins-Tanton
2012; Lebrun et al. 2013; Hamano et al. 2013). As it freezes it pushes
water and CO2 out into the air. Once the surface is solid, the heat flux
from below drops from hundreds of W/m² to a few, and sunlight alone can't
hold up the steam. It rains out over about a thousand years, leaving a
hot ocean under ~100 bar of CO2 (Zahnle et al. 2010).

The first crust was mafic (basalt, maybe komatiite) and was recycled
fast, by impacts and by sinking back into a hot mantle. Felsic crust (the
TTG suites, the seeds of continents) came from remelting hydrated mafic
crust. The Jack Hills zircons show such crust by 4.4 Ga. How the Hadean
and early Archean lithosphere moved is debated: a stagnant or "squishy"
lid with drips, a heat-pipe lid where magma rises through the lid in
volcanic conduits (Moore & Webb 2013), episodic overturns (O'Neill et al.
2016), or early plates. Modern-style subduction seems widespread only from
~3.2–2.5 Ga (Cawood et al. 2018), when the mantle had cooled enough for
slabs to stay strong: numerical models fail to keep stable subduction
once the mantle is more than about 200–250 K hotter than today (Sizova et
al. 2010).

Heat flow sets the pace. Today Earth loses about 46 TW (Jaupart et al.
2007; Davies & Davies 2010), and radiogenic heat supplies roughly 20 TW
of it (KamLAND, Gando et al. 2011). Radiogenic heat was about four times
today's at 4.5 Ga (U, Th, K decay; Turcotte & Schubert 2014). The mantle
warmed through the Archean and peaked near 2.5–3.0 Ga (Herzberg et al.
2010; Korenaga 2008, who also notes the low Urey ratio this implies).

### How it maps onto the sim

The mesh, plates and erosion need a solid surface. A magma ocean is a
different kind of planet: one temperature, one melt depth, no landforms
that last. So **the magma ocean is a box model that runs before the
mesh world takes over.** It is a few stocks with fluxes between them:
melt depth, mantle and air water, mantle and air CO2, N2, surface
temperature and heat flux. It hands over to `World::assemble` when the
surface freezes. The mesh still exists during the box phase, so the viewer
can draw the glowing surface and convection cells from the box's
temperature, with noise for the pattern. Only the drawing uses the noise:
the sim state is one number.

After hand-over the existing pieces carry most of the load, with four
changes:

1. **Planet age is state.** `World` gets the planet's age, set from the
   scenario's age at start (replacing the label `epoch_ma`) and advanced
   by the clock. Radiogenic heat, sunlight and the impact flux all read
   it. `mantle_vigor` becomes a function of heat production over its
   value today instead of a decay that starts when the world is made.
   Worlds that start at today's age behave as now.
2. **Heat flow and mantle temperature as a stock.** One global mantle
   temperature, warmed by radiogenic heat (an isotope table in TOML) and
   cooled by heat flow through the lid, which depends on the tectonic
   regime. This is the classic parameterized thermal history (Korenaga
   2008), and it is cheap. A heat-flow map per cell follows from crust
   age (half-space cooling, the same model that sets ocean depth) and
   shows as a layer.
3. **A lid regime chosen from the interior alone.** The regime is a
   function of the mantle temperature excess over today's. Above the
   upper threshold there is a stagnant or heat-pipe lid: no plate
   motion, volcanism spread across the surface, crust that thickens and
   founders in drips. Between the thresholds it is episodic: short bursts
   of subduction, then stalls. Below the lower one, today's plates.
   Because the regime reads only interior state, it keeps the
   "continents stay predictable" rule: every forecast branch agrees on
   it. Plates still exist as Voronoi pieces in a lid regime, but they
   don't move, and `Tectonics::step` swaps spreading and subduction for
   drips and resurfacing.
4. **Crust that matures.** Today a cell is continental or oceanic (a
   bool) with a thickness. The Hadean start is all mafic, so continents
   must grow. They grow by the existing arc path once plates run, and
   before that by a "felsic fraction" that rises where thick mafic crust
   remelts (base of drips, plume heads). A cell turns continental when
   its felsic fraction crosses a threshold. This also gives the rock
   tables ([Rock to ground](rock-to-ground.md)) a real source for
   komatiite, basalt and TTG in old cells.

Sea level and freeboard follow from what exists. A hotter mantle makes
ocean floor shallower and continents lower. With most crust still mafic,
the early Earth is mostly sea with scattered volcanic islands and few
emergent continents (Flament et al. 2008; Korenaga 2021). That falls out
of the existing isostasy and ocean-volume solver once crust maturity and
mantle temperature feed it.

## 2. Early air and oceans

### What happened

- **Outgassing.** Magma ocean freezing and then volcanism release H2O,
  CO2 and N2, plus reduced gases (H2, CO, CH4 traces) in amounts set by
  the mantle's oxidation state. The Hadean mantle was already about as
  oxidized as today's (Trail et al. 2011), so volcanic gases were mostly
  H2O and CO2. Big impacts briefly made the air strongly reducing by
  reacting iron with water (Zahnle et al. 2020).
- **Steam atmosphere and its collapse.** About one ocean of water
  (~270 bar as steam) plus tens to ~100 bar of CO2 sat in the air while
  the surface was molten (Zahnle et al. 2010). It collapsed into an
  ocean once the surface froze. The early ocean may have held more water
  than today's, if the hot early mantle stored less (Dong et al. 2021:
  perhaps up to about twice today's).
- **CO2 drawdown.** The 100 bar of CO2 couldn't stay. Hot seawater
  reacting with fresh basaltic crust made carbonate, and subduction or
  resurfacing carried it into the mantle within some 10–100 Myr (Sleep
  & Zahnle 2001; Zahnle et al. 2010), giving a cool Hadean by ~4.3 Ga,
  consistent with the zircons.
- **Faint young Sun.** The Sun was about 70 % as bright at 4.57 Ga and
  ~75 % at 3.8 Ga (Gough 1981). Under today's air the Earth would have
  frozen, yet liquid water persisted: the faint young Sun paradox (Sagan
  & Mullen 1972; Feulner 2012). The answer is most likely more CO2
  (~0.01–1 bar in the Archean), methane once life made it, fewer clouds
  and less land, all held by the carbon cycle (Charnay et al. 2020;
  Catling & Zahnle 2020).
- **The early carbon cycle.** Continental weathering cools a warm world
  (Walker et al. 1981), but with little emergent land seafloor weathering
  carried much of the load. Its temperature dependence is weaker but it
  works with no land at all (Coogan & Dosso 2015). A carbon cycle model
  with both kept the Archean temperate, 0–50 °C, with ocean pH rising
  from ~6.6 at 4.0 Ga to ~7.0 at 2.5 Ga (Krissansen-Totton et al. 2018).
- **Methane and haze.** Once methanogens evolve, CH4 builds to 10³–10⁴
  ppm in anoxic air, where its lifetime is millennia rather than a
  decade (Pavlov et al. 2000). Above a CH4:CO2 ratio of ~0.1 an orange
  organic haze forms, which cools the surface and caps methane warming
  (Trainer et al. 2006; Arney et al. 2016).
- **Nitrogen.** N2 was about today's 0.8 bar or less in the Archean
  (Marty et al. 2013; Som et al. 2016 argue for under 0.5 bar at 2.7 Ga).
  Its pressure broadens the greenhouse (Goldblatt et al. 2009), which the
  sim already models through `atmosphere.pressure_greenhouse`.
- **Impacts and late delivery.** The impact rate fell roughly e-fold
  every ~140 Myr from formation to ~3.5 Ga, with a slow tail since
  (Neukum et al. 2001; Bottke & Norman 2017). The late veneer added
  ~0.5 % of Earth's mass after the core formed (Walker 2009), bringing
  some water and volatiles. Impacts above a few hundred km across could
  boil the oceans (Sleep et al. 1989), though no single impact probably
  sterilized the whole crust (Abramov & Mojzsis 2009).

### Oxygenation, later

Oxygenic photosynthesis existed by ~3.0–2.7 Ga (Crowe et al. 2013;
Planavsky et al. 2014), yet O2 stayed below 10⁻⁵ of today's level until
~2.43 Ga and rose for good only at ~2.22 Ga (Gumsley et al. 2017;
Poulton et al. 2021). The delay means the sinks were large and shrank
slowly:
- **Reduced volcanic and metamorphic gases**, whose share fell as
  volcanism moved from under the sea to dry land (Kump & Barley 2007;
  Gaillard et al. 2011);
- **Dissolved ferrous iron** in an anoxic ocean, rusted out as banded
  iron formations (Bekker et al. 2010);
- **Hydrogen escape**, which slowly oxidized the planet: methane's
  hydrogen lost to space leaves oxygen behind in the crust (Catling et
  al. 2001; Zahnle et al. 2006).

Two marks show the rise in the rock: sulfur isotope fractionation that
needs an oxygen-free air disappears (Farquhar et al. 2000; Pavlov &
Kasting 2002), and methane collapses, which may have set off the Huronian
glaciations (Kopp et al. 2005). Lyons et al. (2014) review the whole
story.

### How it maps onto the sim

1. **Air as stocks**, each with its sources and sinks, extending the
   current partial pressures:
   - H2O air ↔ ocean: in the box phase the steam stock is set by surface
     temperature (saturation). After hand-over the ocean is the existing
     ocean volume and the air keeps the climate's moisture.
   - CO2 air + ocean (one surface carbon stock, as now, split between
     air and ocean by a partition that depends on temperature and pH), a
     **mantle carbon stock**, and a **crust carbonate stock**. Outgassing
     moves mantle → surface, weathering moves surface → crust, and
     subduction or drips move crust → mantle, with some returned at
     arcs. Burial of organic carbon goes to an organic crust stock (DESIGN
     "more feedback from life into geology", item 1).
   - N2: air and mantle stocks; outgassing in, a small burial out (life's
     fixation later). Starts near today's 0.8 bar by default.
   - CH4: **a stock**, with production (methanogens, abiotic vents)
     against photochemical destruction whose lifetime depends on O2. This
     replaces today's relaxation to a target in `World::evolve`.
   - H2: a short-lived stock from volcanoes and impacts, destroyed by
     escape. It matters for prebiotic chemistry and as an O2 sink.
   - O2: kept as the stock it is, with its sinks rebuilt as stocks of
     reductants (below).
2. **Climate that survives the extremes.** The energy balance needs a
   ceiling on outgoing longwave as water vapour thickens: the
   Simpson–Nakajima limit, ~282 W/m² for Earth (Goldblatt et al. 2013).
   Absorbed sunlight plus interior heat above it means a runaway: the
   ocean goes into the air, which the box model handles. Haze adds
   albedo when CH4:CO2 passes ~0.1. Everything else (CO2's log forcing,
   pressure broadening, CH4's √ forcing) exists; the log forcing needs a
   check at bars of CO2, where it undershoots.
3. **Absolute calibration instead of assumed balance.** `weathering_ref`,
   `co2_ref` and `activity_ref` assume the starting planet is in balance.
   An early world is not. Replace them with absolute rates calibrated once
   on Earth today (outgassing ~5–10 Tmol C/yr, Plank & Manning 2019), so
   a planet that starts with 100 bar of CO2 drains it at the rate its
   crust and oceans allow. This also closes the 7a audit item on the
   calibration taken at the first update.
4. **Seafloor weathering** as a second sink, scaled by ocean-floor
   production and bottom-water temperature (Coogan & Dosso 2015;
   Krissansen-Totton et al. 2018). Without it an all-ocean world has no
   carbon sink at all.
5. **Sunlight from the Sun's age** (Gough 1981), so `planet.solar_constant`
   means today's value and early scenarios stop hand-setting it.
6. **Impacts from the age.** The rate follows the Neukum chronology's
   decay plus today's tail. An impact adds water (as now), CO2 and N2 by
   type, and a pulse of H2 for big iron-rich bodies. Bodies big enough
   to boil the ocean send the world briefly back into the box model's
   steam state.
7. **Oxygen's sinks as stocks.** A ferrous iron stock in the ocean,
   filled by vents and weathering and emptied by O2 into banded iron
   (with a map layer and a rock in the column). The reduced gas flux
   falls as volcanism shifts to land and as hydrogen escape oxidizes the
   crust, tracked as a cumulative "crust oxidation" stock. The GOE then
   happens when oxygen production outruns these sinks. It is a tipping
   point that emerges from the stocks. A milestone records it, but
   nothing schedules it.

## 3. The dawn of life

### Where and when

Two settings lead the debate, and the plan keeps both:
- **Hydrothermal vents**: alkaline vents with natural pH and redox
  gradients across mineral walls (Martin et al. 2008); the
  Nuvvuagittuq precipitates, if biogenic, fit this (Dodd et al. 2017).
- **Wet–dry ponds on volcanic land**: cycles of drying concentrate
  nucleotides and drive polymerization (Pearce et al. 2017; Damer &
  Deamer 2020). They need emergent land, UV, and feedstock such as HCN
  from a reducing air after impacts (Zahnle et al. 2020).

Life appeared fast once the surface was habitable: probably by 4.1–3.8
Ga and certainly by 3.5 Ga. A fast start suggests a high rate
(Lineweaver & Davis 2002), but one sample can't rule out luck (Spiegel &
Turner 2012). That argues for a knob with a wide range.

### How the sim should do it

**Origin as a hazard, not a script.** Each climate update, every
ecoregion gets an origin rate:

    rate(region) = life.origin_rate × area × water × energy × chemistry × window

- **water**: liquid water present (sea share, or wet–dry cycling on land
  from the runoff and the moisture balance);
- **energy**: the vent field (spreading, arcs, plumes and, in a lid
  regime, the widespread heat-pipe volcanism) for vent origins; wet–dry
  cycling plus volcanism on emergent land for pond origins;
- **chemistry**: a feedstock term that is high in a reducing air (H2,
  CH4, recent impacts) and falls as O2 rises, so a modern oxic world
  doesn't spawn new life in its puddles;
- **window**: temperature between `life.t_min` and the boiling point at
  the local pressure (DESIGN item 1 becomes a prerequisite).

The planet sums the rates and rolls once per update from its own random
stream key. An origin picks a region in proportion to its rate. The kinds
of setting and their weights are a table in TOML (`crates/sim/data/origins.toml`):
vent and pond to begin with, and room for weirder ones the physics
supports (eutectic ice veins, pumice rafts) with low default weights.

**Seeding the existing model.** An origin calls a new
`Evolution::originate(region, setting)` that shares code with `seed`: one
founder lineage, unicellular, no innovations, energy `chemo` for a vent
origin, `chemo` or `hetero` (eating the prebiotic soup) for a pond. Its
thermal optimum is the birthplace's temperature, and its `form` vector
and **frozen accidents** (pigment hue, handedness, a name root) come from
the Luau rules (`rules/life.luau`), so every world's first life looks
different. It starts in one region, not everywhere, and spreads by the
existing dispersal. The `first_life` milestone fires at that moment.
Starting biospheres stay as shortcuts for scenarios that skip the dawn.

**How life starts: three modes (owner, 2026-12-05).** The full range of
birthplaces, paths, aimed panspermia and weird outcomes is planned in
[genesis.md](genesis.md). A world setting,
chosen per scenario; abiogenesis and panspermia can both be on.
- **Spontaneous:** life appears as soon as any region is habitable (or at
  the start, from a starting biosphere, as today's scenarios do). No wait,
  no luck: the shortcut for scenarios that skip the dawn.
- **Abiogenesis:** the rate per region from water, energy, chemistry and
  temperature described above (the default, Earth-like ~150 Myr).
- **Panspermia:** life arrives on impactors or dust from elsewhere. Each
  impact carries life with a small chance (a knob, scaled by impact speed:
  slow, gentle deliveries survive); it lands at the impact site, and only
  takes if the site is habitable. Its frozen accidents (handedness,
  pigment) are drawn apart from home-grown life, so it can look alien.
  It also happens naturally; aiming one is a player action (decision 5,
  [genesis.md](genesis.md)). Under
  "once, unless sterilized" it is another way life can return after a
  sterilizing impact.

The mode and its knobs live in `origins.toml` (with the rate's settings);
Luau draws the quirks of origin.

**Weird outcomes on purpose.**
- **One origin, unless sterilized** (owner, 2026-12-05). After the first
  origin the rate is off while anything lives, so the tree of life has one
  root. If all life dies (an ocean-boiling impact, a runaway greenhouse),
  the rate comes back and life can start again as a new root. *Earlier
  draft:* the rate kept running and later origins competed as extra roots;
  that is the reverse switch.
- **Re-sterilization.** An ocean-boiling impact can wipe surface life;
  vent life survives by `impacts.vent_survival` as now. A world can lose
  life and start it again.
- **Never.** With a low rate or a poor setting, a world can stay sterile
  for a billion years. Its credits come from planet milestones meanwhile
  (open question 6).

**Looks from state.** The first life is not drawn as anything until it
alters the world: mats darken or tint shallow water by their pigment,
methane makes the orange haze, and iron oxidizing in the sea leaves
rust-red bands. Archean oceans rich in ferrous iron may have been greener
than today's (Matsuo et al. 2025): sea colour can come from the iron
stock.

## 4. What the player sees and does

This is the fast opening. Its pace and timescales are being planned in
`docs/deprecated/timescales.md` (branch `timescales`); this plan doesn't edit that
doc. **Assumptions it makes about timescales**, for that agent to confirm
or correct:

1. The game can run at a different sim rate per era: the magma ocean (a
   few Myr) in seconds, the Hadean and Archean (~2 Gyr) in minutes, and
   slower later when life is complex.
2. The box phase steps in ~1 kyr, independent of the mesh step. After
   hand-over the usual steps apply (0.1 Myr steps, 1 Myr plate steps),
   and the early world may run its climate and life less often than
   every step, since nothing fast lives there.
3. Planet age is the clock the player reads: "4.41 Ga" rather than "Myr
   since start". Scenarios set the starting age.
4. Forecast branches (the fan) work in the Hadean as they do later, and
   start mattering once there are oceans and a carbon cycle.

**What the player sees** (all from sim state):
- the magma ocean glowing by its temperature, dimming as a crust skins
  over and cracks;
- an opaque white-grey steam sky that rains out into the first ocean,
  with sea level climbing on the globe;
- bombardment: craters and short-lived glow, the impact rate visibly
  falling;
- volcanic islands and the first continents rising, a heat-flow layer,
  and a tectonic regime readout (lid, episodic, plates);
- sky colour from composition (CO2-rich, hazy orange with methane), sea
  colour from iron;
- the moment of first life as a milestone card, then mats and the
  methane haze spreading;
- much later, banded iron and the oxygen rise on the air chart.

**What the player does** (actions already planned in DESIGN "Credits",
priced by the cost ladder):
- steer or add impacts: water-rich comets to grow the ocean, iron bodies
  for a reducing pulse that feeds prebiotic chemistry, or none, to spare
  young life;
- raise or lower outgassing, or place a plume (`World::add_plume`
  exists) to build land or warm a frozen world;
- adjust the Sun's output (a "solar output" action);
- not place life directly: the player can only make conditions better.
  Whether to allow seeding life from outside is open question 5.

New milestones (appended to `milestones.toml`, never reordered): crust
forms, first ocean, oldest surviving crust, first craton, plates begin,
first life (exists), second genesis, banded iron, Great Oxidation
(exists).

## 5. Feedbacks and knobs

Every loop is a stock with fluxes. The new stocks: magma melt depth,
mantle temperature, mantle water, mantle carbon, crust carbonate, crust
organic carbon, N2 (air and mantle), CH4 and H2 in the air, ocean ferrous
iron, and crust oxidation. Two existing loops lose their set points: the
carbon cycle's first-update calibration, and methane's relaxation to a
target.

Each coefficient is a knob in `knobs.rs` with an Earth default, as every
coefficient is today. Tables (radiogenic isotopes, origin settings) go in
`crates/sim/data/*.toml`. Things that are rules rather than physics (an
origin's frozen accidents, the founder's name) go in `rules/life.luau`.
The box model, the stocks and the origin rate stay in Rust: they feed the
deterministic state every step and need `DetMath`.

New knobs (names follow the registry's groups; defaults are Earth's):

| Key | Default | Meaning | Source |
|---|---|---|---|
| `planet.age_start` | 4.57 Gyr (today) in `Params::default`; 0.06 Gyr in Hadean scenarios | Planet age at the scenario's start, Gyr after the solar system formed | Connelly et al. 2012; Barboni et al. 2017 (Moon at ~4.51 Ga) |
| `planet.sun_age_today` | 4.57 Gyr | The age at which `planet.solar_constant` applies | Connelly et al. 2012 |
| `planet.sun_brightening` | 0.4 | L(t) = L_today / (1 + this × (1 − t / t_today)), ~70 % at formation | Gough 1981 |
| `planet.impact_decay` | 144 Myr | e-folding time of the early impact flux | Neukum et al. 2001 (6.93 Gyr⁻¹) |
| `planet.impact_early_factor` | Neukum's ratio at t = 0 | Early impact flux over today's | Neukum et al. 2001; Bottke & Norman 2017 |
| `planet.boil_ocean_size` | 400 km | Impactor diameter that vaporizes the ocean | Sleep et al. 1989 |
| `interior.radiogenic_heat_today` | 20 TW | Radiogenic heat production today (isotope shares in `data/radiogenic.toml`) | Gando et al. 2011; Turcotte & Schubert 2014 |
| `interior.heat_flow_today` | 46 TW | Calibrates the lid's heat loss today | Jaupart et al. 2007; Davies & Davies 2010 |
| `interior.mantle_temperature_today` | 1350 °C | Potential temperature today | Herzberg et al. 2010 |
| `interior.plates_below` | +175 K | Mantle excess below which plates are stable | Sizova et al. 2010 |
| `interior.lid_above` | +250 K | Mantle excess above which the lid is stagnant or heat-pipe | Sizova et al. 2010; Moore & Webb 2013 |
| `interior.felsic_threshold` | 0.5 | Felsic fraction at which a cell counts as continental | design choice; checked against Dhuime et al. 2012 growth |
| `interior.magma_ocean_depth` | 1000 km | Starting melt depth after the giant impact | Elkins-Tanton 2012 |
| `interior.water_inventory` | 2 ocean masses | Total surface + mantle water at the start | Dong et al. 2021; Hirschmann 2018 (range 1–3) |
| `interior.carbon_inventory` | 100 bar CO2 equivalent | Surface + crust carbon at the start | Zahnle et al. 2010 |
| `interior.nitrogen_inventory` | 0.8 bar | N2 at the start (air) | Marty et al. 2013 |
| `atmosphere.olr_limit` | 282 W/m² | Runaway (Simpson–Nakajima) limit | Goldblatt et al. 2013 |
| `atmosphere.haze_ratio` | 0.1 | CH4:CO2 at which organic haze forms | Trainer et al. 2006; Arney et al. 2016 |
| `atmosphere.ch4_lifetime_anoxic` | 10 kyr | Methane lifetime without O2 | Pavlov et al. 2000 |
| `interior.outgassing_today` | 7 Tmol C/yr | Absolute CO2 outgassing today (replaces the start-relative calibration) | Plank & Manning 2019 |
| `ocean.seafloor_weathering_share` | 0.2 | Share of today's carbon sink from seafloor weathering | Coogan & Dosso 2015; Krissansen-Totton et al. 2018 (range ~0.1–0.5) |
| `ocean.seafloor_weathering_temperature` | 20 K per e-fold | Its bottom-water temperature dependence | Krissansen-Totton et al. 2018 (weaker than continental's 13 K) |
| `ocean.iron_supply` | calibrated to BIF deposition | Ferrous iron from vents per unit of vent activity | Bekker et al. 2010 |
| `life.origin_rate` | gives a ~150 Myr mean wait on an Earth-like Hadean | Origin hazard per unit of suitable habitat | Lineweaver & Davis 2002; Spiegel & Turner 2012 (range many orders) |
| `life.origin_o2_half` | 10⁻⁵ PAL ≈ 2 µbar | O2 that halves the prebiotic feedstock term | Pavlov & Kasting 2002 (anoxic threshold) |

Defaults marked "design choice" or "calibrated" get their value when the
phase that adds them is measured on seeds, and the phase's status notes
record it.

## 6. Phases

In order. Each is a branch-sized piece with its own tests, and each keeps
worlds that start today unchanged unless it says otherwise (worlds may
still shift slightly; the owner accepts new histories after sim changes).
Every phase that adds serialized state bumps `sim::snapshot::FORMAT`, uses
`DetMath`, and keeps `tests/determinism.rs` and
`tests/predictable_plates.rs` passing.

### Phase 0. Planet age and the secular clocks

- **Scope:** planet age as state; Sun brightening; radiogenic heat from an
  isotope table; `mantle_vigor` from heat production; impact rate from
  age. Scenario `epoch_ma` becomes the starting age; `earth-primordial`
  drops its hand-set solar constant.
- **Files:** `world.rs`, `climate.rs` (insolation input), `tectonics.rs`
  (vigor), `impacts.rs`, `scenario.rs`, `knobs.rs`, new
  `crates/sim/data/radiogenic.toml`, `scenarios/earth-primordial`.
- **Tests:** Sun at 0.70 / 0.75 / 1.0 of today at 0 / 0.8 / 4.57 Gyr;
  radiogenic heat ~4× today at formation; a world at today's age matches
  the old vigor; snapshot round-trip.
- **Check against Earth:** luminosity curve vs Gough 1981; heat
  production vs Turcotte & Schubert.

### Phase 1. Carbon and air ready for an early world

- **Scope:** absolute carbon calibration; seafloor weathering; mantle and
  crust carbon stocks; CH4 as a stock; haze; the OLR limit; a check of
  CO2 forcing at bars.
- **Files:** `world.rs` (`carbon_cycle`, `evolve`), `geochem.rs`,
  `climate.rs`, `knobs.rs`.
- **Tests:** `tests/shocks.rs` gains an early-world case: 1 bar CO2 at
  3.8 Ga drains to a temperate balance; an all-ocean world still has a
  sink; a CO2 spike recovers (existing test still passes); CH4 settles at
  a level set by its fluxes, not a target.
- **Check against Earth:** a 3.8 Ga run stays within 0–50 °C with CO2 of
  0.01–1 bar (Krissansen-Totton et al. 2018; Catling & Zahnle 2020);
  `earth-today` drift no worse than now (DESIGN item 8).

### Phase 2. Magma ocean and steam atmosphere

- **Scope:** the box model (melt depth, surface temperature, heat flux,
  steam, CO2, N2), the hand-over to `assemble` with an all-mafic surface
  and a condensed ocean, a `generated-hadean` scenario starting after the
  giant impact. The viewer draws glow and steam from the box state.
- **Files:** new `crates/sim/src/early.rs` (box model), `world.rs`
  (a world that is in its box phase), `scenario.rs`, `knobs.rs`,
  `scenarios/generated-hadean/scenario.toml`, app: globe colour and sky
  from the box state.
- **Tests:** the melt freezes in 1–5 Myr; the steam rains out within a
  few kyr of the surface freezing; water and carbon are conserved across
  the hand-over; determinism.
- **Check against Earth:** crust and liquid ocean well before 4.4 Ga
  (Wilde et al. 2001; Mojzsis et al. 2001); CO2 falling to under a bar
  within ~100 Myr (Sleep & Zahnle 2001).

### Phase 3. Hadean and Archean lithosphere

- **Scope:** mantle temperature as a stock; lid regime from it (stagnant
  or heat-pipe, episodic, plates); drips and resurfacing in the lid
  regimes; felsic fraction and its growth into continents; heat-flow
  map layer.
- **Files:** `tectonics.rs`, `world.rs`, `knobs.rs`, app layer list,
  `crates/sim/data/rocks.toml` (komatiite, TTG), and `docs/deprecated/rock-to-ground.md`
  for the layer column.
- **Tests:** regimes switch in order as the mantle cools;
  `predictable_plates.rs` extended to a lid-to-plates transition; crust
  budget stays bounded over 2 Gyr on several seeds.
- **Check against Earth:** plates by ~3.2–2.5 Ga (Cawood et al. 2018);
  continental volume ~65 % of today by 3.0 Ga (Dhuime et al. 2012); land
  area a few percent before ~2.5 Ga (Flament et al. 2008); mantle peak
  near 2.5–3.0 Ga (Herzberg et al. 2010).

### Phase 4. Volatiles, impacts and late delivery

- **Scope:** mantle water and nitrogen stocks; outgassing from melt
  production in every regime; impact delivery by body type; H2 pulses
  from iron-rich impacts; ocean-boiling impacts returning to the steam
  state.
- **Files:** `geochem.rs`, `world.rs` (`water_cycle`), `impacts.rs`,
  `early.rs`, `knobs.rs`.
- **Tests:** water and nitrogen budgets close (degassed − regassed −
  escaped + delivered = change); a 500 km impact boils the ocean and it
  rains back; determinism.
- **Check against Earth:** N2 ≤ ~1 bar at 3.5 Ga (Marty et al. 2013);
  ocean volume within 1–2× today through the Archean (Dong et al. 2021).

### Phase 5. The dawn of life

- **Scope:** origin rate per region; `origins.toml`;
  `Evolution::originate`; frozen accidents from `rules/life.luau`; second
  genesis; boiling point from pressure (DESIGN item 1) as a prerequisite.
- **Files:** `evolution.rs`, `world.rs` (`Environment` gains pressure,
  feedstock, wet–dry), new `crates/sim/data/origins.toml`,
  `rules/life.luau`, `milestones.toml` (append), `knobs.rs`,
  `docs/biospheres.md` (how starts relate to origins).
- **Tests:** no origin without liquid water; rate 0 keeps a world sterile
  (`generated-lifeless` sets it to 0); an origin seeds one lineage in one
  region and fires `first_life`; across 50 seeds of `generated-hadean`
  the first-life age histogram is recorded (the calibration test, with
  wide bounds); `crates/rules` test that frozen accidents vary by seed.
- **Check against Earth:** on Earth-default knobs most seeds start life
  between 4.3 and 3.8 Ga and nearly all by 3.5 Ga (Bell et al. 2015;
  Moody et al. 2024; Allwood et al. 2006).

### Phase 6. Oxygenation

- **Scope:** ocean ferrous iron stock and banded iron; reduced-gas flux
  falling with land volcanism; crust oxidation by hydrogen escape; O2
  sinks rebuilt on these stocks; methane collapse; banded iron as a rock
  layer.
- **Files:** `world.rs` (`evolve`), `geochem.rs`, `evolution.rs`
  (feedbacks), `knobs.rs`, `crates/sim/data/rocks.toml`,
  `milestones.toml` (append banded iron).
- **Tests:** with no oxygenic life, O2 stays under 10⁻⁵ PAL; with it,
  O2 rises only after the iron stock and the reduced flux allow, and
  stays up; CH4 falls when O2 rises; `modern_biosphere_holds_oxygen` and
  `lifeless_planet_loses_oxygen` still pass.
- **Check against Earth:** on `generated-hadean` seeds where oxygenic
  photosynthesis evolves, the delay from it to the GOE is hundreds of
  Myr, not instant (Lyons et al. 2014); O2 after the GOE at 1–10 % of
  today, not 100 % (Lyons et al. 2014; Poulton et al. 2021).

### Phase 7. The opening as play

- **Scope:** the viewer side gathered: era clock in Ga, regime readout,
  heat-flow and iron layers, steam and haze sky, iron-tinted sea, planet
  milestones, early actions wired to the rules (`rules/actions.luau`),
  and credits for a lifeless world (open question 6). Depends on
  `docs/deprecated/timescales.md` for the pace.
- **Files:** `app/src/*` (layers, sky, panels), `rules/credits.luau`,
  `rules/actions.luau`, `crates/sim/data/milestones.toml`.
- **Tests:** a `PLANETSIM_DEMO=1` run of `generated-hadean` reaches a
  solid crust, an ocean and (usually) first life in one session.
- **Check:** the owner plays it.

Phases 0 and 1 are worth doing even without the rest: they fix the
start-in-balance assumption and the hand-set primordial knobs. Phases 2–4
can run in parallel after 0. Phase 5 needs 1 (chemistry from the air);
phase 6 needs 1 and 5.

## 7. Open questions for the owner

Each has the default this plan takes until the owner says otherwise.

1. **Magma ocean as a box model, not on the mesh?** Default: box model,
   with the mesh drawn from it. A mesh magma ocean (convection cells,
   crust rafts) is prettier but much more work, and its detail can't last.
2. **Which lid regimes?** Default: three (stagnant or heat-pipe, episodic,
   plates) switched by mantle temperature alone, to keep continents
   predictable. Letting water or crust thickness decide (as some models
   argue) would break the forecast rule.
3. **Earth scenarios before ~3 Ga.** There is no map of Hadean Earth.
   Default: keep `earth-primordial` as "today's map, early conditions",
   labelled as such, and make `generated-hadean` the real start. An
   alternative is to retire `earth-primordial`.
4. **Origin rate default.** *Decided 2026-12-05 (owner): Earth-like.* Default: Earth-like (mean wait ~150 Myr after
   habitable). Lower makes sterile worlds common, which is weirder but
   may be dull to play.
5. **Can the player seed life?** *Decided 2026-12-05 (owner): no direct
   placement; panspermia by an aimed impact is a player action (see
   [genesis.md](genesis.md)).* Default: no. The player can only make
   conditions better. An expensive "panspermia" action is possible later
   if the owner wants it.
6. **Credits before life.** Today a lifeless world earns only milestone
   rewards. Default: planet milestones (crust, ocean, craton, plates)
   pay rewards, so the opening isn't income-free.
7. **`generated-lifeless` after origins exist.** *Decided 2026-12-05
   (owner): sterile.* Default: it sets
   `life.origin_rate = 0`, so it stays sterile as its description says.
8. **Water inventory.** Default: 2 ocean masses in total, some of it
   ending in the mantle. Fewer makes a drier world with more land.
9. **More than one origin.** *Decided 2026-12-05 (owner): once, unless
   sterilized.* While anything lives the origin rate is off; if all life
   dies it comes back, and the new start is a new root. The tree view and
   names still need to cope with a second root after a re-start.

10. **Origin modes.** *Decided 2026-12-05 (owner):* spontaneous,
    abiogenesis and panspermia are all available as a per-scenario setting
    (see "How life starts" above). Defaults: `generated-hadean` uses
    abiogenesis plus rare panspermia; scenarios with a starting biosphere
    are spontaneous; `generated-lifeless` has all three off.

## References

- Abramov, O. & Mojzsis, S. J. (2009). Microbial habitability of the Hadean Earth during the late heavy bombardment. *Nature* 459, 419–422.
- Allwood, A. C. et al. (2006). Stromatolite reef from the Early Archaean era of Australia. *Nature* 441, 714–718.
- Arney, G. et al. (2016). The pale orange dot: the spectrum and habitability of hazy Archean Earth. *Astrobiology* 16, 873–899.
- Barboni, M. et al. (2017). Early formation of the Moon 4.51 billion years ago. *Science Advances* 3, e1602365.
- Bekker, A. et al. (2010). Iron formation: the sedimentary product of a complex interplay among mantle, tectonic, oceanic, and biospheric processes. *Economic Geology* 105, 467–508.
- Bell, E. A. et al. (2015). Potentially biogenic carbon preserved in a 4.1 billion-year-old zircon. *PNAS* 112, 14518–14521.
- Bindeman, I. N. et al. (2018). Rapid emergence of subaerial landmasses and onset of a modern hydrologic cycle 2.5 billion years ago. *Nature* 557, 545–548.
- Bottke, W. F. & Norman, M. D. (2017). The late heavy bombardment. *Annual Review of Earth and Planetary Sciences* 45, 619–647.
- Catling, D. C., Zahnle, K. J. & McKay, C. P. (2001). Biogenic methane, hydrogen escape, and the irreversible oxidation of early Earth. *Science* 293, 839–843.
- Catling, D. C. & Zahnle, K. J. (2020). The Archean atmosphere. *Science Advances* 6, eaax1420.
- Cawood, P. A. et al. (2018). Geological archive of the onset of plate tectonics. *Phil. Trans. R. Soc. A* 376, 20170405.
- Charnay, B. et al. (2020). Is the faint young Sun problem for Earth solved? *Space Science Reviews* 216, 90.
- Connelly, J. N. et al. (2012). The absolute chronology and thermal processing of solids in the solar protoplanetary disk. *Science* 338, 651–655.
- Coogan, L. A. & Dosso, S. E. (2015). Alteration of ocean crust provides a strong temperature dependent feedback on the geological carbon cycle. *EPSL* 415, 38–46.
- Crowe, S. A. et al. (2013). Atmospheric oxygenation three billion years ago. *Nature* 501, 535–538.
- Damer, B. & Deamer, D. (2020). The hot spring hypothesis for an origin of life. *Astrobiology* 20, 429–452.
- Davies, J. H. & Davies, D. R. (2010). Earth's surface heat flux. *Solid Earth* 1, 5–24.
- Dhuime, B. et al. (2012). A change in the geodynamics of continental growth 3 billion years ago. *Science* 335, 1334–1336.
- Dodd, M. S. et al. (2017). Evidence for early life in Earth's oldest hydrothermal vent precipitates. *Nature* 543, 60–64.
- Dong, J. et al. (2021). Constraining the volume of Earth's early oceans with a temperature-dependent mantle water storage capacity model. *AGU Advances* 2, e2020AV000323.
- Elkins-Tanton, L. T. (2012). Magma oceans in the inner solar system. *Annual Review of Earth and Planetary Sciences* 40, 113–139.
- Eulenfeld, T. & Heubeck, C. (2023). Constraints on Moon's orbit 3.2 billion years ago from tidal bundle data. *JGR Planets* 128, e2022JE007466.
- Farquhar, J., Bao, H. & Thiemens, M. (2000). Atmospheric influence of Earth's earliest sulfur cycle. *Science* 289, 756–758.
- Feulner, G. (2012). The faint young Sun problem. *Reviews of Geophysics* 50, RG2006.
- Flament, N., Coltice, N. & Rey, P. F. (2008). A case for late-Archaean continental emergence via thermal evolution of the upper mantle. *EPSL* 275, 326–336.
- Gaillard, F., Scaillet, B. & Arndt, N. T. (2011). Atmospheric oxygenation caused by a change in volcanic degassing pressure. *Nature* 478, 229–232.
- Gando, A. et al. (KamLAND) (2011). Partial radiogenic heat model for Earth revealed by geoneutrino measurements. *Nature Geoscience* 4, 647–651.
- Goldblatt, C. et al. (2009). Nitrogen-enhanced greenhouse warming on early Earth. *Nature Geoscience* 2, 891–896.
- Goldblatt, C. et al. (2013). Low simulated radiation limit for runaway greenhouse climates. *Nature Geoscience* 6, 661–667.
- Gough, D. O. (1981). Solar interior structure and luminosity variations. *Solar Physics* 74, 21–34.
- Gumsley, A. P. et al. (2017). Timing and tempo of the Great Oxidation Event. *PNAS* 114, 1811–1816.
- Hamano, K., Abe, Y. & Genda, H. (2013). Emergence of two types of terrestrial planet on solidification of magma ocean. *Nature* 497, 607–610.
- Herzberg, C., Condie, K. & Korenaga, J. (2010). Thermal history of the Earth and its petrological expression. *EPSL* 292, 79–88.
- Hirschmann, M. M. (2018). Comparative deep Earth volatile cycles. *EPSL* 502, 262–273.
- Jaupart, C., Labrosse, S. & Mareschal, J.-C. (2007). Temperatures, heat and energy in the mantle of the Earth. *Treatise on Geophysics* 7, 253–303.
- Kopp, R. E. et al. (2005). The Paleoproterozoic snowball Earth: a climate disaster triggered by the evolution of oxygenic photosynthesis. *PNAS* 102, 11131–11136.
- Korenaga, J. (2008). Urey ratio and the structure and evolution of Earth's mantle. *Reviews of Geophysics* 46, RG2007.
- Korenaga, J. (2021). Was there land on the early Earth? *Life* 11, 1142.
- Krissansen-Totton, J., Arney, G. N. & Catling, D. C. (2018). Constraining the climate and ocean pH of the early Earth with a geological carbon cycle model. *PNAS* 115, 4105–4110.
- Kump, L. R. & Barley, M. E. (2007). Increased subaerial volcanism and the rise of atmospheric oxygen 2.5 billion years ago. *Nature* 448, 1033–1036.
- Lebrun, T. et al. (2013). Thermal evolution of an early magma ocean in interaction with the atmosphere. *JGR Planets* 118, 1155–1176.
- Lineweaver, C. H. & Davis, T. M. (2002). Does the rapid appearance of life on Earth suggest that life is common in the universe? *Astrobiology* 2, 293–304.
- Lyons, T. W., Reinhard, C. T. & Planavsky, N. J. (2014). The rise of oxygen in Earth's early ocean and atmosphere. *Nature* 506, 307–315.
- Martin, W., Baross, J., Kelley, D. & Russell, M. J. (2008). Hydrothermal vents and the origin of life. *Nature Reviews Microbiology* 6, 805–814.
- Marty, B. et al. (2013). Nitrogen isotopic composition and density of the Archean atmosphere. *Science* 342, 101–104.
- Matsuo, T. et al. (2025). Archaean green-light environments drove the evolution of cyanobacteria's light-harvesting system. *Nature Ecology & Evolution*.
- Mojzsis, S. J., Harrison, T. M. & Pidgeon, R. T. (2001). Oxygen-isotope evidence from ancient zircons for liquid water at the Earth's surface 4,300 Myr ago. *Nature* 409, 178–181.
- Moody, E. R. R. et al. (2024). The nature of the last universal common ancestor and its impact on the early Earth system. *Nature Ecology & Evolution* 8, 1654–1666.
- Moore, W. B. & Webb, A. A. G. (2013). Heat-pipe Earth. *Nature* 501, 501–505.
- Neukum, G., Ivanov, B. A. & Hartmann, W. K. (2001). Cratering records in the inner solar system in relation to the lunar reference system. *Space Science Reviews* 96, 55–86.
- Ohtomo, Y. et al. (2014). Evidence for biogenic graphite in early Archaean Isua metasedimentary rocks. *Nature Geoscience* 7, 25–28.
- O'Neill, C. et al. (2016). A window for plate tectonics in terrestrial planet evolution? *PEPI* 255, 80–92.
- Pavlov, A. A. et al. (2000). Greenhouse warming by CH4 in the atmosphere of early Earth. *JGR Planets* 105, 11981–11990.
- Pavlov, A. A. & Kasting, J. F. (2002). Mass-independent fractionation of sulfur isotopes in Archean sediments: strong evidence for an anoxic Archean atmosphere. *Astrobiology* 2, 27–41.
- Pearce, B. K. D. et al. (2017). Origin of the RNA world: the fate of nucleobases in warm little ponds. *PNAS* 114, 11327–11332.
- Planavsky, N. J. et al. (2014). Evidence for oxygenic photosynthesis half a billion years before the Great Oxidation Event. *Nature Geoscience* 7, 283–286.
- Plank, T. & Manning, C. E. (2019). Subducting carbon. *Nature* 574, 343–352.
- Poulton, S. W. et al. (2021). A 200-million-year delay in permanent atmospheric oxygenation. *Nature* 592, 232–236.
- Sagan, C. & Mullen, G. (1972). Earth and Mars: evolution of atmospheres and surface temperatures. *Science* 177, 52–56.
- Sizova, E. et al. (2010). Subduction styles in the Precambrian: insight from numerical experiments. *Lithos* 116, 209–229.
- Sleep, N. H. et al. (1989). Annihilation of ecosystems by large asteroid impacts on the early Earth. *Nature* 342, 139–142.
- Sleep, N. H. & Zahnle, K. (2001). Carbon dioxide cycling and implications for climate on ancient Earth. *JGR Planets* 106, 1373–1399.
- Som, S. M. et al. (2016). Earth's air pressure 2.7 billion years ago constrained to less than half of modern levels. *Nature Geoscience* 9, 448–451.
- Spiegel, D. S. & Turner, E. L. (2012). Bayesian analysis of the astrobiological implications of life's early emergence on Earth. *PNAS* 109, 395–400.
- Trail, D., Watson, E. B. & Tailby, N. D. (2011). The oxidation state of Hadean magmas and implications for early Earth's atmosphere. *Nature* 480, 79–82.
- Trainer, M. G. et al. (2006). Organic haze on Titan and the early Earth. *PNAS* 103, 18035–18042.
- Turcotte, D. L. & Schubert, G. (2014). *Geodynamics*, 3rd ed. Cambridge University Press.
- Valley, J. W. et al. (2014). Hadean age for a post-magma-ocean zircon confirmed by atom-probe tomography. *Nature Geoscience* 7, 219–223.
- Walker, J. C. G., Hays, P. B. & Kasting, J. F. (1981). A negative feedback mechanism for the long-term stabilization of Earth's surface temperature. *JGR* 86, 9776–9782.
- Walker, R. J. (2009). Highly siderophile elements in the Earth, Moon and Mars: update and implications for planetary accretion and differentiation. *Chemie der Erde* 69, 101–125.
- Wilde, S. A. et al. (2001). Evidence from detrital zircons for the existence of continental crust and oceans on the Earth 4.4 Gyr ago. *Nature* 409, 175–178.
- Zahnle, K., Claire, M. & Catling, D. (2006). The loss of mass-independent fractionation in sulfur due to a Palaeoproterozoic collapse of atmospheric methane. *Geobiology* 4, 271–283.
- Zahnle, K. et al. (2010). Earth's earliest atmospheres. *Cold Spring Harbor Perspectives in Biology* 2, a004895.
- Zahnle, K. J. et al. (2020). Creation and evolution of impact-generated reduced atmospheres of early Earth. *Planetary Science Journal* 1, 11.
