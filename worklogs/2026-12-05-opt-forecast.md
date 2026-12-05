# 2026-12-05 opt-forecast: DESIGN item 15, the forecast's cost

Branch `opt-forecast` from master 9ec2311. The numbers, with all four
worlds and every option, are in `docs/perf-baseline.md` "Forecast
(item 15)".

## What was done

- **066b03a** `Forecast::timings` (each branch's phase timings),
  `ForecastParams::set` (fields by name, for tools and pace modes), and
  the `forecast` example: `threads=`, `runs=`, `warm=`, `start=`,
  `fseed=`, `forecast.<field>=`, `csv=1`, ms per branch step by phase.
  No result change.
- **a38881e** Fewer branches at high game speed:
  `ForecastParams::branches_at(pace, secs_per_branch)` with new knobs
  `min_branches` (4) and `ensembles_per_horizon` (3). The app sends each
  forecast request its own settings, from the achieved pace and the last
  ensemble's time per branch. Test `fewer_branches_are_a_prefix`.
- Docs: perf-baseline.md, optimization-plan.md Status, DESIGN item 15
  status.

## Measurements (release, L6, hold)

- Re-measured: 6 × 20 Myr is 2.75 s on 16 threads, **5.29 s on the app's 4
  threads**. At 4 threads the cost is the serial cost of 1200 branch steps,
  ~17.5 ms each: climate grid ~5 (25 ms per update), tectonics 2.6,
  surface 2.5, routing 1.9, life 1.9 young / 6.1 mature, isostasy 1.5.
- Per-branch pools (same bits): −10 % on 16 threads, +22 % on 4. Dropped.
- 4 branches: −36 to −40 %; median shifts inside the noise between two
  forecast seeds (they are the first 4 of the 6 branches).
- Climate every 10 steps: −22 to −28 %, CO2 median 25–50 ppm off, O2
  0.007–0.016 bar, sea level 7–14 m at some point in the 20 Myr; noise is
  1–8 ppm, 0.001–0.004 bar, 0.2–0.4 m. dt 0.2 Myr: −22 to −44 %, sea level
  up to 21 m off. Not taken.

## Decisions for review

1. **Branches 6 → 4 above ~1.9 Myr/s** (achieved pace). Why: −37 % at no
   drift beyond sampling noise, and the timescales plan wants ≥ 3 fresh
   ensembles per horizon. Floor 4 (not 3) so the quartile band still means
   something; milestone odds go in quarters. Reverse: set
   `min_branches = branches` (6) in `ForecastParams::default`, or
   `forecast.min_branches=6`.
2. **Forecast cadence stays 5, dt stays 0.1 Myr.** The cheaper settings
   bias CO2/O2 by 5–10× the noise. Kept as knobs
   (`forecast.climate_every_steps`, `forecast.dt_yr`) for timescales
   T2/T4, which are the owner's.
3. **Shared rayon pool kept** over per-branch pools (faster on the app's
   4 threads). Documented on `forecast::run`.

## Open

- Coarser forecast mesh: needs world resampling between levels (does not
  exist). A feature; owner decision.
- Sharing plate kinematics between branches (plate decisions read only
  `tectonic_m`): up to ~15 % of a branch step, but the plate step also
  resamples each branch's own fields. Not attempted.
- In mature worlds life is the largest branch cost (~30 ms per update
  serial at 145 lineages): a candidate for the life track.
- The 4-thread pool vs 6 branches: 6 branches make the work stealing
  uneven only at the end; 8 threads would give each branch more. Thread
  budgets belong to the pace modes (timescales).
- Linux box: excluded (outward-facing).

Next on the track: DESIGN item 31, the LoD write-up.
