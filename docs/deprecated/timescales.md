# Timescales: sim step, climate and life cadence, and the player's pace

Plan by the `timescales` session, 2026-12-05, from master 942a5b6. Doc
only: no code has changed. Raw numbers and the run list are in
`worklogs/2026-12-05-timescales.md`.

The owner asked: "are we running climate too frequently?" and "we need a
better planned stack-up of sim loop length, and what the player timescale
is." Later in the day the owner added three requirements, all built into
the plan below:

- Size each phase's pace by the decisions the player makes in it, not by
  "lifeless means fast". About 2.5 minutes for the Hadean is too fast to
  decide, plan and act.
- Two game modes, **snowglobe** (watch the world run) and **gameplay**
  (paced to decide, plan and act). Either can be switched on at any time,
  and the pace eases between them.
- **Don't let the pace outrun the physics.** No mode coarsens or skips
  physics to go faster. When the CPU can't keep up, the game runs slower
  than its target, never less accurately, and the pace shown is the rate
  actually reached.

## Short answer

**Too frequently? Yes, by about 2×, but that is not what makes the game
feel wrong.**

- Every 2 steps (0.2 Myr) gives the same planet as every step: in a
  lifeless world, where runs can be compared exactly, the drift is at the
  noise floor (+0.01 °C, +0.5 % CO2). It saves 34–40 % of a step: at
  level 6, 17.8 → 11.2 ms young and 27.1 → 16.3 ms mature; at level 7,
  55 → 35 and 60 → 40 ms.
- Every 5 or 10 steps is measurably wrong: +0.3 and +0.8 °C, +3.5 % and
  +12 % CO2 in the lifeless world, and the carbon thermostat responds
  about 2× too slowly at 10 (its time constant in the sim is ~1.1 Myr).
- In worlds with life, all these drifts are smaller than chaos. A
  harmless 10 % change to an unrelated knob moves mean temperature by
  1–2 °C and milestone times by hundreds of Myr. The one effect above the
  chaos is 1–2 % fewer living lineages at 10 steps.
- The climate's cost only matters when the pace is fast, which is only
  in the lifeless and microbial phases. The default start (a modern
  biosphere) runs at 0.17–0.25 Myr/s, so level 6 needs about 70 ms of
  CPU per wall second, with or without the saving.

**What the owner feels is the pace.** Some phases are too fast to play in
(2–4 Myr/s; level 7 can't reach that), and others are so slow that one
plate step takes 4–20 s of wall time, or ~10 min near the ground.

**Proposal:**

- Keep dt at 0.1 Myr and the plate step at 1 Myr.
- Run climate, carbon and life every 2 steps, counted in world steps.
  This is the same in every mode.
- Take the pace per phase from a data file, with two modes:
  - **gameplay**, sized by the player's decisions: about 0.1–0.55
    Myr/s, ~2 h from the Hadean to tool users;
  - **snowglobe**, capped for smooth motion: 0.5–4 Myr/s, ~20 min for
    the same span.
- The achieved pace may fall below the target, never the physics.
- Cap the display's delay at slow pace.

## 1. How it works today (checked in the code)

| Part | Where | Value |
|---|---|---|
| Physics step | `app/src/simthread.rs` (`let dt = 1e5`) | 0.1 Myr, fixed |
| Plate step | `tectonics.step_yr` | 1 Myr (every 10th step) |
| Climate, carbon cycle, sea level, fertility, life | `numerics.climate_every_steps`, `World::step` | every step (default 1); forecast branches use 5 |
| Coast classification | `COAST_EVERY_UPDATES` in `world.rs` | every 5 climate updates |
| Climate solver | `climate.iterations_per_step` | 12 relaxation iterations per update, warm-started; 160 at spin-up |
| Carbon cycle | `World::carbon_cycle` | one implicit step over the whole interval |
| Ecology | `Evolution::step` | exponential integrators over the interval |
| Game pace | `life_pace` | 4 Myr/s with no life, 2 with life; each milestone (oxygenic, multicellular, land, flight, tool users) multiplies it by its factor as its biomass share grows |
| Player bias | `[` / `]`, `MIN_PACE_BIAS`, `MAX_PACE_BIAS` | 1/64 to 64; past 64, unthrottled |
| Zoom | `view_time(altitude)` | 1 at the home view, down to 0.03 near the ground |
| Step pacing | the `due` counter | banks at most 4 steps, so a slow frame doesn't cause a burst |
| Display | `app/src/smooth.rs` | plays back one burst period behind, through keyframes one period apart; the period is max(plate step, climate interval) = 1 Myr |
| Shown pace | `ui.rs` | achieved Myr/s (steps/s × 0.1), with the target and steps/s beside it |
| Threads | `simthread.rs` | sim pool: cores − (cores/4 + 2) = 10 of 16; forecasts: cores/4 = 4 |
| Forecasts | `FORECAST_EVERY`, `ForecastParams` | an ensemble every 6 s: 6 branches × 20 Myr |

Corrections to the brief:

- The slowest pace is **0.0525 Myr/s**, not ~0.026: 2 × 0.5 (oxygenic)
  × 0.5 (multicellular) × 0.5 (land) × 0.7 (flight) × 0.3 (tool users).
  With the zoom factor it reaches 0.0016 Myr/s near the ground: one step
  every ~63 s, one plate step every ~10 min.
- The default start (`generated-modern`, `DEFAULT_SCENARIO`) already has
  oxygenic, multicellular and land life, so the app opens at 0.17–0.25
  Myr/s, not 4. The fast 4 and 2 Myr/s phases only occur in the
  lifeless and primordial scenarios.
- Found on the way, not fixed here: `generated-lifeless` has no
  `"planet.o2"` knob, so a lifeless world starts with today's 0.21 bar of
  O2 and records "the Great Oxidation" at 0 Myr. Primordial worlds set
  `planet.o2 = 0` and are fine.

## 2. What a step costs

Measured with the `profile` example (fast profile, 10 rayon threads as
the app's sim pool, queue held, minimum of 2 runs; the machine was shared,
so the spread is up to ±20 %). "Young" is 20 steps into a modern world
(20–40 lineages); "mature" is a modern world at 300 Myr (L6) or 120 Myr
(L7) with 240 lineages, timed by the probe from its last 20 Myr (queue
held). Life's cost grows with the lineage count, so mature is what most
of a session pays.

| Level (cells) | Cadence | Young: total | climate | life | the rest | Mature: total | climate + life |
|---|---|---|---|---|---|---|---|
| 5 (10 k) | 1 | 9.1 | 4.8 | 2.8 | 1.5 | | |
| 5 | 2 | 5.6 | 2.6 | 1.5 | 1.5 | | |
| 5 | 5 | 3.2 | 1.1 | 0.6 | 1.5 | | |
| 6 (41 k) | 1 | 17.8 | 10.3 | 3.4 | 4.2 | 27.1 | 22.5 |
| 6 | 2 | 11.2 | 5.3 | 1.7 | 4.1 | 16.3 | 11.5 |
| 6 | 5 | 6.8 | 2.2 | 0.7 | 3.9 | | |
| 7 (164 k) | 1 | 54.9 | 29.8 | 6.1 | 19.0 | 60.5 | 43.0 |
| 7 | 2 | 34.9 | 14.6 | 3.0 | 17.3 | 40.0 | 22.4 |

ms per step. "Life" includes coast classification (every 5 climate
updates); "the rest" is crust, surface, isostasy, plates and routing.
Lifeless at L6, cadence 1: 17.0 ms; primordial: 20.7 ms. Level 7 at
cadence 5 was too noisy to use (45–53 ms, with the non-climate parts
doubled by load).

What a step costs, as the most steps per second the sim thread can run,
with nothing else on the CPU (in the app, forecasts take 4 threads and
rendering takes some too, so expect less):

| | L6, cadence 1 | L6, cadence 2 | L7, cadence 1 | L7, cadence 2 |
|---|---|---|---|---|
| young world | 56 steps/s = 5.6 Myr/s | 89 = 8.9 Myr/s | 18 = 1.8 Myr/s | 29 = 2.9 Myr/s |
| mature world | 37 = 3.7 Myr/s | 61 = 6.1 Myr/s | 17 = 1.7 Myr/s | 25 = 2.5 Myr/s |

In a mature world at level 6, climate and life are 83 % of the step at
cadence 1 and 71 % at cadence 2.

## 3. When life's milestones arrive

From a primordial start (vent microbes, `planet.o2 = 0`, as
`generated-primordial`), level 5, seeds 1–3, 3000 Myr. Ecoregions are a
fixed level-4 grid at every mesh level, so life runs on the same grid at
L5 and L6. The L6 runs to ~760 Myr agree: the pace first drops below 1.9
at 8/153/69 Myr (L5: 42/39/26), and to 0.5 at 421/514/174 (L5:
133/398/254).

| Milestone (sim Myr after start) | seed 1 | seed 2 | seed 3 | Earth, after first life (~3.8 Ga) |
|---|---|---|---|---|
| first sunlight-eaters | 31 | 48 | 9 | ~0.3–0.4 Gyr |
| first oxygen-makers | 48 | 224 | 23 | ~0.8–1.1 Gyr |
| Great Oxidation (O2 > 0.02 bar) | 69 | 240 | 32 | ~1.4 Gyr |
| first many-celled life | — | 334 | 60 | ~2.2–3.2 Gyr |
| first life on land (`desiccation`) | 18 | 35 | — | ~3.3 Gyr |
| first flight | — | 442 | — | ~3.4 Gyr |
| first tool users | — | 1204 | 1171 | ~3.8 Gyr |
| lineages ever | 18,368 | 43,801 | 32,737 | |

Two things to note:

- **The sim's life is 5–20× faster than Earth's** up to many-celled life,
  and then its pace varies by seed: seed 1 never evolves many cells in
  3 Gyr, and seeds 2 and 3 reach tool users at ~1.2 Gyr.
- **All three worlds freeze over** between ~1.75 and ~2.25 Gyr (global
  mean −25 to −39 °C, CO2 up to 2 %) and stay frozen to 3 Gyr. The
  modern-start worlds cool too, from 13–15 °C to −0.1–4 °C over 1 Gyr.
  This is outside this plan. It fits DESIGN item 8 (Earth today drifts
  cold) and early-earth's Sun brightening, which the sim lacks.

From the default modern start (L5, seeds 1–3, 1000 Myr), the milestones
the founders lack come fast: flight at 2–11 Myr, and tool users at
241 and 378 Myr in seeds 2 and 3 (none in seed 1). Their biomass share
stays under the 1 % the pace counts, so the pace stays at 0.17–0.25.

## 4. Today's pace, phase by phase

The pace in each phase today (bias 1, home view), steps per second it
needs, CPU it takes, and wall time. CPU is the sim thread's busy time per
wall second, at cadence 1 (today) and in a mature world where life
exists. "Keeps up" compares the target with the table above.

| Phase today | Myr/s | steps/s | L6 CPU ms/s | L7 CPU ms/s | Keeps up: L6 / L7 | Span (runs) | Wall |
|---|---|---|---|---|---|---|---|
| **Hadean** (early-earth plan: 4.57 → 4.03 Ga, lifeless) | 4 | 40 | 680 | 2200 | yes, 68 % busy / **no**: 1.8 Myr/s | 540 Myr | **2.3 min** at L6, 5.0 min at L7 (3.1 at cadence 2) |
| Lifeless, any time | 4 | 40 | 680 | 2200 | yes / no | open | 4.2 min per Gyr |
| Microbes | 2 | 20 | 410 | 1100 | yes / **no**: 1.8 Myr/s | 27–228 Myr | 0.2–1.9 min |
| Oxygen-makers spreading, or land without many cells | 1 → 0.5 | 10 → 5 | 270 → 135 | 605 → 300 | yes / yes | 130 Myr to the whole 3 Gyr (seeds 1, 3) | ~30 min per Gyr |
| Modern (oxygenic, many-celled, on land); the default start | 0.25 → 0.175 | 2.5 → 1.75 | 68 → 47 | 150 → 106 | yes / yes | 660 Myr to open-ended | 67–83 min per Gyr |
| Flight, tool users (≥ 1 % of biomass) | 0.0875 → 0.0525 | 0.9 → 0.5 | 24 → 14 | 54 → 32 | yes / yes | 325 Myr (seed 2) | 72 min for those 325 Myr |
| Near the ground, any phase | × 0.03 | | | | | | one plate step per 2–11 min |

Sessions today, pace-limited, at bias 1 and the home view:

- **Primordial start, 3000 Myr: 89 min (seeds 1 and 3), 163 min
  (seed 2).** The first 27–228 Myr take under 2 minutes; after that the
  game sits at 0.5 Myr/s for most of 3 Gyr.
- **Modern start (the default): 67–83 min per 1000 Myr, open-ended.**
- **Lifeless: 4.2 min per Gyr**, CPU-limited at level 7.

So today's fast phases are the short ones. The CPU is the limit only in
the lifeless and microbial phases, and only at level 7; level 6 keeps up
(68 % busy at 4 Myr/s).

## 5. The timescales of each process

What each process needs from the step and the cadence, from its physics
and from how the code integrates it. "Needs" means the interval at which
the result stops changing by more than a few percent.

| Process | Physical timescale | How the code integrates it | Interval it needs | What we run |
|---|---|---|---|---|
| Plate motion | 1–10 cm/yr; at L6 (cell ~110 km) a fast plate crosses a cell in ~1 Myr | rigid rotation per plate step, resampled to cells | ≤ 1 cell per plate step: 1 Myr at L6, 0.5 Myr at L7 for the fastest plates | 1 Myr |
| Uplift, crustal flow, delamination | 1–10 Myr | explicit and exponential per step | ~1 Myr | 0.1 Myr |
| River incision, deposition | 10⁴–10⁶ yr (knickpoints, valley fill) | implicit stream power (Braun–Willett), stable at any dt | ~0.1 Myr for transients to look right | 0.1 Myr |
| Hillslope diffusion | dx²/κ ~ 10⁸ yr at 110 km | explicit, stable below dx²/4κ ≈ 150 Myr | far above the step | 0.1 Myr |
| Isostasy | mantle relaxation 5 kyr (`mantle_relaxation_yr`); flexural memory 2 Myr | exponential approach per step | the 5 kyr part is instant at any step; 2 Myr memory needs ≤ 0.5 Myr | 0.1 Myr |
| Atmosphere, ocean mixed layer, deep ocean, ice sheets | days to 10 kyr (DESIGN, "slow reservoirs") | not integrated in time: 12 iterations of a warm-started relaxation toward the steady state for the current inputs | none of its own: the climate is a diagnosis of its inputs, so it needs updating only as fast as the inputs (CO2, life cover, relief) change | every 0.1 Myr |
| Silicate-weathering thermostat (CO2) | 0.2–0.5 Myr on Earth (Archer 2009; Colbourn et al. 2015); **~1.1 Myr in the sim** (measured below) | implicit Euler over the climate interval | interval ≤ τ/5 ≈ 0.2 Myr for ≤ 2 % error per update; 0.5 Myr gives a ~10 % slower response, 1 Myr a ~2× slower one | 0.1 Myr |
| O2 | 10⁶–10⁷ yr (burial and weathering); fast in anoxic air | implicit per climate interval | ~0.5 Myr | 0.1 Myr |
| Ecology: growth, dispersal | `growth_per_myr` 4 (τ 0.25 Myr), `dispersal_per_myr` 0.6 | exponential integrators (stable) | ~0.1 Myr to resolve a boom; stable at any interval | 0.1 Myr |
| Speciation, innovation | 0.08 and 0.004 per lineage per Myr; generations are folded into the rates (`size_speciation_exponent`) | Poisson draws per interval | ~1 Myr; the chance per draw is exact for any interval | 0.1 Myr |
| Impact dust veil | 2 yr residence | averaged over the interval (`aloft` share) | any | 0.1 Myr |
| Coasts (drawn only) | follow sea level and relief | classified every 5 climate updates | ~1 Myr | 0.5 Myr |
| Forecast fan | horizon 20 Myr; one ensemble ~4 s on all cores (`perf-baseline.md`), more on the 4 forecast threads | a fresh ensemble every 6 s | the horizon should last ≥ 3 ensembles of wall time | at 4 Myr/s the 20 Myr horizon passes in 5 s, one ensemble |
| The player | read the state ~10 s, check the fan ~5–10 s, act ~5 s, watch the outcome ~20–30 s | | ~45–60 s per decision | |

What this says:

- **dt = 0.1 Myr is right.** Nothing fast is resolved at it and nothing
  slow is lost: the fastest integrated processes (ecology booms, the
  carbon response, isostatic memory) have timescales of 0.25–2 Myr.
- **The climate solve itself needs no cadence.** It recomputes a steady
  state; running it ten times per Myr only follows its inputs more
  closely.
- **The carbon cycle sets the cadence.** With the sim's τ ≈ 1.1 Myr,
  0.2 Myr intervals are within the noise and 1 Myr intervals are not
  (section 6).
- **Life is stable at any interval** (exponential integrators, exact
  Poisson rates), but at 0.5–1 Myr a boom shows as one jump, and it is
  coupled to CO2 and O2 through the carbon cycle.

## 6. "Are we running climate too frequently?"

Runs: level 5, 1000 Myr, `numerics.climate_every_steps` = 1, 2, 5,
10. As a noise floor, a cadence-1 run with `numerics.fill_epsilon` raised
by 10 % (1.0 → 1.1 mm: no physical effect, but it perturbs the
drainage). In a world with life, that perturbation shows how far chaos
alone moves a run. Means over the whole run:

**Lifeless (seed 1).** The world is deterministic but not chaotic
(impacts use the same random draws at every cadence), so the drift is
the cadence's own:

| Climate every | T mean °C | ΔT (rms) | CO2 mean ppm | ΔCO2 | Sea level m | Δ |
|---|---|---|---|---|---|---|
| 1 step (today) | 7.92 | | 912 | | 823 | |
| 2 | 7.93 | +0.01 (0.09) | 916 | +0.5 % | 823 | +0.1 |
| 5 | 8.21 | +0.29 (0.34) | 944 | +3.5 % | 846 | +23 |
| 10 | 8.70 | +0.78 (0.89) | 1021 | +12 % | 832 | +9 |
| noise (1, fill_epsilon +10 %) | 7.91 | −0.01 (0.07) | 912 | 0 % | 821 | −1.6 |

**The carbon thermostat's response.** CO2 was doubled at 200 Myr in the
same lifeless world. At cadence 1 the excess fell to 42 % after 1 Myr and
15 % after 2 Myr: an e-folding time of ~1.1 Myr, about 2–5× Earth's
0.2–0.5 Myr. At cadence 10 it was still at 81 % after 1 Myr and 13 %
after 5 Myr, about 2× slower. That is the implicit step's damping error
when the interval is close to the time constant. Rule: interval ≤ τ/5.

**Modern start (seeds 1–3)**, means over 1000 Myr:

| Variant | seed | T °C | CO2 ppm | O2 bar | Sea m | Lineages alive | Ever | Tool users at (Myr) |
|---|---|---|---|---|---|---|---|---|
| every 1 | 1 | 9.46 | 256 | 0.264 | 808 | 232.3 | 5156 | — |
| every 2 | 1 | 9.63 | 254 | 0.269 | 808 | 231.7 | 6799 | 911 |
| every 5 | 1 | 9.29 | 227 | 0.277 | 825 | 230.7 | 7409 | — |
| every 10 | 1 | 9.17 | 241 | 0.265 | 820 | 228.3 | 6437 | — |
| noise | 1 | 8.41 | 391 | 0.280 | 802 | 232.4 | 5271 | — |
| every 1 | 2 | 8.58 | 115 | 0.347 | 626 | 232.6 | 5800 | 241 |
| every 2 | 2 | 8.06 | 147 | 0.354 | 630 | 232.7 | 5710 | 535 |
| every 5 | 2 | 6.87 | 188 | 0.344 | 636 | 231.2 | 5782 | 324 |
| every 10 | 2 | 6.49 | 191 | 0.337 | 627 | 228.8 | 5228 | 204 |
| noise | 2 | 6.14 | 173 | 0.364 | 617 | 231.6 | 6959 | 521 |
| every 1 | 3 | 8.12 | 190 | 0.318 | 768 | 232.9 | 4751 | 378 |
| every 2 | 3 | 9.13 | 141 | 0.307 | 782 | 233.5 | 5606 | 391 |
| every 5 | 3 | 8.88 | 182 | 0.315 | 787 | 232.5 | 4755 | 35 |
| every 10 | 3 | 9.85 | 258 | 0.292 | 791 | 231.3 | 3930 | 430 |
| noise | 3 | 8.84 | 156 | 0.323 | 773 | 233.6 | 5652 | 676 |

The noise run differs from cadence 1 by −1.0, −2.4 and +0.7 °C, as much
as or more than any cadence. Milestone times scatter by hundreds of Myr
in every variant, so with life no cadence up to 10 is distinguishable
from chaos in temperature, CO2, O2 or milestones. Two effects stand above
it in all three seeds:

- Lineages alive: −1.3 to −4.0 at cadence 10 (seeds 1–3), against ±1
  for the noise run.
- Sea level: +10 to +19 m at cadence 5 (+23 m lifeless), against −9 to
  +5 for noise.

Every cadence also changes the `world_hash` from the second step on.
That is expected: the cadence is a knob in `Params`, saved with the
world, so a replay or a save uses its own cadence.

**Answer.** Physically, the climate solve needs no cadence of its own
(section 5), and the carbon cycle needs ≤ 0.2 Myr. So every step (0.1)
is 2× more often than needed. Every 2 steps is free of measurable drift,
and 5 or more is not. It saves 34–40 % of a step. But the saving matters
only in the fast phases. In the default game's phases the sim uses 2–7 %
of the CPU at level 6.

## 7. The proposed stack-up

### 7.1 Physics: the same in every mode

| Knob | Default | Why | Today |
|---|---|---|---|
| sim dt (new `numerics.step_yr`, now a literal in `simthread.rs` and every example) | 0.1 Myr | section 5 | 0.1 Myr, hard-coded |
| `tectonics.step_yr` | 1 Myr | ≤ 1 cell per plate step at L6 | 1 Myr |
| `numerics.climate_every_steps` | **2** (0.2 Myr) | τ/5 for the carbon thermostat; drift at noise level (section 6); saves 6.6 ms per step at L6 young, 10.8 mature, 20 at L7 | 1 |
| new `numerics.life_every_steps` | 2, kept equal to climate | life is coupled to CO2 and O2 through the carbon cycle; decoupling buys about 1.7 (young) to ~6 (mature, estimated) ms and adds a second schedule. Split only if playtests want finer life | (same knob as climate) |
| new `numerics.cadence_tighten` | off | optional: a deterministic rule that runs the next update one step early after a shock (impact over a size, an extinction pulse, a CO2 change over 10 % in one update) | none |
| forecast branches' cadence | 5, unchanged | fan bias at 5 is ~0.2–0.3 °C, well inside the fan's spread; 2 would cost ~1.7× the ensemble time (each branch step 9 → 16 ms at L6, estimated from the mature costs) | 5 |

The cadence is **counted in steps of world time** (`World::steps`), as
today: it never depends on the wall clock, the pace, the mode or the
zoom. A replay, a forecast branch started from the same snapshot, and the
cross-platform hash (`world_hash`, `scripts/crossplatform.ps1`) all see
the same updates. The optional tightening rule reads only world state,
so it is deterministic too.

The mode never changes physics: snowglobe and gameplay run the same dt,
the same cadences and the same solver iterations. Speed comes only from
running steps more often per wall second.

### 7.2 Pace: two modes, per phase, as data

The pace per phase moves out of `life_pace`'s literals into one data
file, `app/assets/pace.toml` (the one source; the app reads it at load
and on reload like the other tables):

```toml
# Pace per phase, Myr per wall second. Phases are found from world state
# (planet age and life's milestones), never from the wall clock.
[[phase]]
key = "hadean"
until = "first_life"         # a state test, as in milestones.toml
decisions_per_100myr = 3     # gameplay: pace = 100 Myr / (this × seconds_per_decision)
snowglobe_cap = 4.0          # Myr/s; the CPU may hold it lower
# ... one table per phase; seconds_per_decision = 60 at the top
```

- **Gameplay** pace per phase comes from the decisions the player makes
  in it: 100 Myr / (decisions per 100 Myr × seconds per decision). A
  density rather than a count per phase, because the sim's phase spans
  vary by seed from tens of Myr to Gyr (section 3): a longer phase offers
  more to decide, not the same amount spread thinner. Densities and
  seconds per decision are the design numbers, tuned from playtests
  (open question 1). Between phases the pace blends by biomass share, as
  `life_pace` does now, so it never jumps.
- **Snowglobe** pace per phase is a cap: as fast as the physics allows,
  but no faster than motion stays readable. The cap is set by the
  display: the smoother keyframes once per plate step, so a cap of
  4 Myr/s means a keyframe every 0.25 s and plates moving at most
  ~2 L6 cells per second.
- **Achieved pace** = min(target, what the CPU reaches). The `due`
  counter already never banks more than 4 steps, so a slow CPU makes a
  slower game, not a coarser one. The UI already shows the achieved
  Myr/s first and the target beside it; keep that, and add a small
  "CPU-limited" mark when the achieved rate is under 90 % of the target
  for over 2 s.
- The player's bias (`[` / `]`) and the zoom factor stay as multipliers on
  either mode.

Proposed defaults, at 60 s per decision. The CPU columns are for
cadence 2 in a mature world (young for the Hadean).

| Phase (found from state) | Expected span | Decisions per 100 Myr | Gameplay Myr/s | Wall (gameplay) | Snowglobe cap Myr/s | Wall (snowglobe) | L6 CPU ms/s, gameplay / snowglobe | L7 CPU ms/s, gameplay / snowglobe |
|---|---|---|---|---|---|---|---|---|
| Magma ocean (box model, 1 kyr steps) | 1–5 Myr | 1 per Myr | 0.017 | ~2–5 min | 0.5 | ~6 s | box model, ~0 | ~0 |
| Hadean surface: crust, oceans, impacts, no life | ~530 Myr (to 4.03 Ga) | 3 | 0.55 | **16 min** | 4 | 2.2 min | 62 / 450 | 190 / CPU-limited at 2.9 |
| Microbial seas | 25–230 Myr (sim); ~150 Myr origin wait first (early-earth) | 3 | 0.55 | 1–7 min, + ~5 min of waiting | 4 | < 1 min | 90 / 650 | 220 / CPU-limited at 2.5 |
| Oxygen and complex sea life | 130–500 Myr; seeds 1, 3 stay here for Gyr | 4 | 0.42 | 5–20 min | 3 | 1–3 min | 68 / 490 | 170 / CPU-limited at 2.5 |
| Land life (today's "modern") | 660–1000+ Myr | 5 | 0.33 | 33–50 min | 2 | 6–8 min | 54 / 330 | 130 / 800 |
| Flight and animals | open | 6 | 0.28 | ~6 min per 100 Myr | 1.5 | ~1 min per 100 Myr | 46 / 245 | 110 / 600 |
| Tool users | open | 15 | 0.11 | ~15 min per 100 Myr | 1 | ~2 min per 100 Myr | 18 / 165 | 45 / 400 |

The decision density is the design number, not the pace: a phase that
gives the player more to do runs slower. Today's pace curve (4 → 0.05)
is close to snowglobe early on and slower than gameplay late, where tool
users run at 0.05 Myr/s. 60 s per decision means read 10–20 s, fan 5–10
s, act 5 s, and watch the outcome 20–30 s.

### 7.3 The mode switch

- **Key and menu.** `Backslash` (free, next to `[` and `]` in the time
  section of `controls.toml`) toggles the mode; the menu bar from item
  27 gets the same toggle under Time. It is not destructive: it changes
  only the pace, never the world.
- **Easing.** The pace eases in log space between the modes, as it
  already eases between phases (`PACE_EASE_S` = 3 s); a mode switch uses
  a longer ease, `PACE_MODE_EASE_S` = 5 s, so a 10× change takes about
  as long as a camera move.
- **Forecasts and the fan.** In gameplay the fan is on: at ≤ 1 Myr/s the
  20 Myr horizon lasts ≥ 20 s, several ensembles. In snowglobe the
  horizon passes in about one ensemble, so the fan fades out and stops
  computing. Its 4 threads are then free; the gain in steps per second
  is unmeasured (one profile with 16 rayon threads instead of 10 was no
  faster, on a busy machine), so the main win is that the forecast no
  longer competes with the sim for the CPU. The
  rule is by pace, not by mode: the fan shows whenever the achieved pace
  is under horizon / (3 × ensemble time), so a slow snowglobe phase or a
  fast gameplay bias does the right thing.
- **Default mode.** Gameplay once early actions exist; until then
  snowglobe, which is what the app does today.

### 7.4 Smooth motion at both ends

- **Fast (CPU-limited).** The sim thread already runs apart from the
  render thread, so there is no per-frame step budget to set: the frame
  rate doesn't drop when the sim is busy. What matters is that steps
  arrive evenly. With a 2-step cadence, steps alternate between cheap
  and dear (about 5 and 28 ms at L6); the smoother plays back by sim time at
  the measured pace, one keyframe (1 Myr = 5 climate updates) behind, so
  the unevenness is averaged out before it is shown. Keep the 4-step bank.
- **Slow.** The smoother already interpolates on a minimum-jerk path
  between keyframes one plate step apart, so nothing beats at any pace.
  The cost is delay: one plate step of wall time, which is 2–9 s at
  gameplay pace but 20 s at 0.05 Myr/s and ~10 min near the ground. A
  player acting on a display 10 minutes old is a problem. Proposal: a
  knob `view.max_delay_s` (default 3 s). When the period would exceed
  it, the smoother keyframes every step (0.1 Myr) instead of every plate
  step, so the delay drops 10×, and the plate step's jump is spread over
  the next 10 keyframes by the same min-jerk path (the "breathing" the
  owner accepted). Raising the zoom floor (`view_time`'s 0.03) to 0.1 is
  the other lever; both are knobs.

### 7.5 Session length

| Session, Hadean to tool users (seed-2-like world) | Gameplay | Snowglobe | Today |
|---|---|---|---|
| Magma ocean | 3 min | 6 s | (no such phase) |
| Hadean, 530 Myr | 16 min | 2.2 min | 2.3 min (L6), 5 min (L7) |
| Microbial, ~230 Myr incl. origin wait | 7 min | 1 min | 2 min |
| Oxygen and complex sea life, ~340 Myr | 13 min | 2 min | 10 min |
| Land life, ~660 Myr | 33 min | 6 min | 45 min |
| Flight to tool users, ~330 Myr | 20–50 min | 3–5 min | 72 min |
| **Total** | **~1.5–2 h** | **~15–20 min** | ~2.2 h, most of it in the last two phases |

Target: **a full play-through of about 2 hours in gameplay** (a long
strategy-game evening; Civilization-style games plan 2–6 h sessions, and
saves make longer worlds fine), and **about 20 minutes in snowglobe**
(a watchable "planet history" run). Both are tuned by the decision
densities and the caps, in data. Worlds that stall in one phase (seeds 1
and 3 stay in the oxygen and sea-life phase for 3 Gyr) need either
the player's `]` or open question 10.

What a slower early game costs: nothing on the CPU side. At the gameplay
Hadean pace (0.55 Myr/s, 16 min), level 6 needs ~60 ms and level 7
~190 ms of CPU per wall second. CPU stops being the limit in every
gameplay phase, so the cadence saving matters only in snowglobe and at
level 7.

## 8. Early Earth: the four assumptions checked

From `docs/deprecated/early-earth.md`, section 4:

1. **The Hadean is about half a billion years: 4.57 to ~4.03 Ga, about
   540 Myr.** Confirmed: the ICS chart puts the Hadean–Archean boundary
   at 4.031 Ga and the solar system's start at 4.567 Ga (Connelly et al.
   2012), so 536 Myr.
2. **The magma ocean lasts a few Myr, and oceans exist by ~4.4 Ga.**
   Confirmed: the melt freezes in ~1–5 Myr (Elkins-Tanton 2012; Hamano et
   al. 2013), and Jack Hills zircons show liquid water by 4.4 Ga (Wilde
   et al. 2001; Mojzsis et al. 2001). For pacing, the magma ocean is
   the box phase (1 kyr steps), which costs nothing next to the mesh.
3. **The default origin of life is a mean wait of ~150 Myr once the
   surface is habitable.** Plausible as a default, with a wide range: the
   oldest accepted evidence is 3.7–3.5 Ga and contested signs reach
   4.1 Ga, while habitability dates from ~4.4–4.3 Ga, so Earth's wait
   was 0.2–0.8 Gyr at most, and a fast start is what the early record
   suggests (Lineweaver & Davis 2002; Spiegel & Turner 2012 show the
   prior is open by orders of magnitude). 150 Myr keeps it in the
   Hadean or earliest Archean. For pacing the wait matters most: in
   gameplay it is a phase with few decisions, so it gets few wall
   minutes (section 7.2).
4. **The clock the player reads is the planet's age in Ga.** Agreed, as a
   display only: the sim keeps its own time since start (`time_yr`) for
   cadences, saves and hashes, and the clock shows `planet.age_start +
   time_yr`. The pace stays in Myr/s.

One thing the early-Earth plan should know: the sim's life is much faster
than Earth's. From a primordial start, oxygen-makers appear
within 23–224 Myr and many-celled life within 60–334 Myr (one seed in
three never evolves it; section 3), where Earth took ~1 and ~2–3 Gyr. Pacing by phases found from world state, as
proposed, works either way; pacing by Earth's eras would not.

## 9. Open questions for the owner

Each has a default the plan uses until the owner decides.

1. **Target wall time per era, once early actions exist.** Default: the
   decision densities in 7.2 (Hadean 16 min, a full game ~2 h).
   Tune from playtests: log per phase the wall time, the actions taken,
   the fan views, and the idle time (no input) to `out/viewer.jsonl`.
   Then lower a phase's density where idle time is over ~30 % of its
   wall time, and raise it where the player pauses or slows the game.
2. **Climate and life every 2 steps instead of every step.** Default: 2.
   Reverse: `numerics.climate_every_steps = 1`.
3. **Life on the climate's cadence, or every step.** Default: the same
   (2). Splitting it needs a second knob and costs ~2–6 ms per step at
   L6.
4. **Forecast branches at cadence 5.** Default: keep 5 (bias ~0.3 °C,
   well inside the fan). Use 2 to match the main world at ~1.7× the
   forecast's cost.
5. **The default mode.** Default: snowglobe until early actions exist,
   then gameplay.
6. **The switch.** Default: `Backslash` plus a Time menu toggle, 5 s
   log-space ease, never destructive.
7. **Snowglobe caps per phase.** Default: 4, 4, 3, 2, 1.5, 1 Myr/s (7.2).
8. **Display delay cap.** Default: 3 s. Past it, keyframes go per step
   instead of per plate step.
9. **Zoom slow-down floor.** Default: keep `view_time`'s 0.03 and rely
   on 8. Alternative: raise it to 0.1.
10. **Worlds that stall in one phase for Gyr.** Default: nothing
    automatic; the player uses `]` or snowglobe. Option: a speed-up after
    N minutes with no input. It is pace, not physics, so it is allowed
    and keeps determinism.
11. **Tighten the cadence after a shock** (big impact, extinction pulse,
    CO2 jump over 10 %). Default: off. Turn it on if playtests show
    shocks that look coarse.
12. **The clock in Ga.** Default: yes, planet age = `planet.age_start`
    + sim time, display only.
13. **The sim's carbon thermostat (τ ~1.1 Myr) is 2–5× slower than
    Earth's.** Not a pacing question, but at Earth's τ a 0.2 Myr cadence
    would sit at τ/1–τ/2.5. If the thermostat is retuned toward Earth,
    keep the cadence at ≤ τ/5 (1 step for τ < 0.5 Myr), or derive the
    cadence from τ.
