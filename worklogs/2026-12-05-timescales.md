# Worklog: timescales (2026-12-05)

Branch `timescales`, from master 942a5b6. Task: plan the stack-up of sim
step, climate and life cadence and the player's pace; answer the owner's
"are we running climate too frequently?". Output: `docs/timescales.md`
(no code changes).

## What I did

- Read the step loop (`World::step`), the app's pacing (`life_pace`,
  `view_time`, the `due` counter in `app/src/simthread.rs`) and the
  smoother (`app/src/smooth.rs`).
- Wrote a temporary probe example (not committed) that steps a world with
  the default 0.1 Myr dt and logs, every 1 Myr: a copy of the app's
  `life_pace`, global temperature, CO2, O2, sea level, lineages, biomass,
  ms per step and climate+life ms; at the end the milestone times, the
  lineage count and an FNV-1a hash of the snapshot (as `world_hash`).
- Runs (fast profile; the machine was shared with other sessions' builds
  and benches, so per-step times inside these runs are inflated 3–10×
  and only the clean profile runs below are used for cost):
  - lifeless, L5, seed 1, 1000 Myr, climate every 1/2/5/10 steps;
  - CO2-doubling shock at 200 Myr, lifeless L5 seed 1, every 1 and 10;
  - modern, L5, seeds 1–3, 1000 Myr, every 1/2/5/10;
  - primordial (`planet.o2 = 0`, as the scenario), L5, seeds 1–3,
    3000 Myr; L6 seeds 1–3 to ~750 Myr (stopped: too slow on the shared
    machine; used to check L5's pace curve).

- Timed steps with `profile` (fast profile, `RAYON_NUM_THREADS=10` as
  the app's sim pool, queue held as `timescales-profile`, 2 reps, min
  taken) at L5/6/7, cadence 1/2/5, plus lifeless and primordial at L6;
  and mature worlds (probe, L6 300 Myr, L7 120 Myr, cadence 1 and 2,
  queue held as `timescales-late`).
- Noise floor: cadence 1 with `numerics.fill_epsilon=0.0011` (from
  0.001), modern seeds 1–3 and lifeless seed 1.
- Wrote `docs/timescales.md`, added it to `docs/SUMMARY.md` (Plans) and
  DESIGN to-do item 33 (the free number between 32 and master's 34).
- Folded in the coordinator's later briefs: the Hadean row and the four
  early-Earth assumptions, decision-sized pace, and the snowglobe and
  gameplay modes that never outrun the physics.

## Measurements

Step cost, ms (min of 2; machine shared, ±20 %):

    young (20 steps in, modern):  L5 e1 9.1  e2 5.6  e5 3.2
                                  L6 e1 17.8 e2 11.2 e5 6.8
                                  L7 e1 54.9 e2 34.9 (e5 45–53, noisy)
    L6 lifeless e1 17.0, primordial e1 20.7
    mature (240 lineages):        L6 e1 27.1 (climate+life 22.5) e2 16.3 (11.5)
                                  L7 e1 60.5 (43.0)              e2 40.0 (22.4)

Lifeless L5 seed 1, 1000 Myr, means (T °C, CO2 ppm, sea m) and final hash:

    e1     7.92  912  823  ed0eaf4e228fbb7b
    e2     7.93  916  823  31f26217105dbd3b
    e5     8.21  944  846  bb1abfcc942150f9
    e10    8.70 1021  832  c4a2128684a02b39
    noise  7.91  912  821

CO2 doubling at 200 Myr (lifeless L5 seed 1), CO2 ppm at 200/201/202/205:
e1 1075 → 1529 → 1240 → 1076 (τ ≈ 1.1 Myr); e10 1224 → 2215 → 1984 →
1378 (≈ 2× slower).

Modern L5 seeds 1–3, 1000 Myr: table in the doc, section 6. Final hashes
seed 1: e1 785b736606a7408e, e2 95306d534ee35113, e5 c068ed9e16fde8bb,
e10 19f8d040314761fd, noise 1328800df4635c88.

Primordial L5 (planet.o2 = 0), 3000 Myr, milestone times in the doc,
section 3. Hashes: seed 1 16903b44ec89dfb7, seed 2 5c492925c82f1ee1,
seed 3 10ffabf6dd45e1ab. All three end frozen (−24 to −39 °C).

Pace-limited wall time today (bias 1, home view): primordial 3000 Myr
89 / 163 / 89 min; modern 1000 Myr 83 / 71 / 67 min (seeds 1 / 2 / 3).

The probe (`crates/sim/examples/zz_timescales_probe.rs`) was temporary
and is not committed; it was a copy of `life_pace` plus the
`world_hash` FNV hash around `World::step`.

## Open

- Everything in `docs/timescales.md` section 9 waits for the owner.
- Not in scope, noticed: all primordial worlds freeze over at ~2 Gyr,
  modern worlds cool by ~10 °C per Gyr (relates to DESIGN item 8 and the
  missing Sun brightening in early-earth), and `generated-lifeless`
  starts with 0.21 bar O2, so it records the Great Oxidation at 0 Myr.
- `git merge master` into this branch was refused by the permission
  classifier, so the branch is still on 942a5b6. DESIGN.md (item 33
  next to master's 34) and SUMMARY.md may need a trivial conflict fix
  when merging.

## Decisions for review

1. **Climate, carbon and life every 2 steps** proposed as the default
   (doc only, no code). Why: lifeless drift at the noise floor, carbon
   τ ≈ 1.1 Myr so 0.2 Myr is τ/5, and 34–40 % cheaper steps. Reverse:
   keep `numerics.climate_every_steps = 1`.
2. **Life stays on the climate's cadence** (no separate knob). Why: it
   is coupled through the carbon cycle, and the display keyframes only
   once per Myr anyway. Reverse: add `numerics.life_every_steps`.
3. **Forecast branches keep cadence 5.** Why: the bias is well inside
   the fan, and 2 would make ensembles ~1.7× dearer. Reverse:
   `ForecastParams::climate_every_steps`.
4. **Gameplay pace from decision density at 60 s per decision**, with
   the defaults in the doc's table (Hadean 16 min, ~2 h in total). Why:
   the owner's "size by decisions" brief. Reverse: edit the densities in
   the proposed `pace.toml`.
5. **Snowglobe caps of 4, 4, 3, 2, 1.5 and 1 Myr/s.** Why: today's early
   pace, slowing as life gets complex, so the motion stays readable.
   Reverse: the caps in `pace.toml`.
6. **Mode switch on `Backslash` plus a Time menu toggle, 5 s ease.**
   Why: it is free and sits next to `[` and `]`. Reverse: the
   `controls.toml` row.
7. **Display delay capped at 3 s; past it, keyframes go per step.** Why:
   the owner prefers lag to beats, but a 10-minute-old display is too
   much to act on. Reverse: the `view.max_delay_s` knob.
8. **Session target ~2 h in gameplay, ~20 min in snowglobe.** Why:
   strategy-session norms, and a watchable history. Reverse: the
   densities and caps.
9. **Milestones measured at L5, not L6** (L6 runs stopped at ~760 Myr).
   Why: L6 ran at ~270 ms/step on the shared machine. Life runs on a
   level-4 region grid at every mesh level, and the early pace
   thresholds agreed. Reverse: rerun the probe at L6 on a quiet machine.
