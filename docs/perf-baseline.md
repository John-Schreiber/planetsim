# Performance baseline (step 0 of docs/deprecated/optimization-plan.md)

Started by planetsim-e3 (2026-12-04, stub, no numbers); measured and
continued by planetsim-5a (2026-12-05, branch `opt`).

Measured 2026-12-05 by planetsim-5a (branch `opt`), release build,
`scripts/cargo-queue.ps1 -Hold` around each timed run. The machine was
busy throughout (other sessions' builds and app runs; CPU load 40–100 %
before runs), so each number is the **minimum of 3** runs; the spread is
in the notes.

Machine: owner's Windows box (Ryzen 7 5700X3D).

## Step-0 table

ms per step, min of 3 (spread across the three runs in brackets).

| run | total | crust | surface | isostasy | tectonics | climate | life | routing |
|---|---|---|---|---|---|---|---|---|
| `profile 6 30 2` | 26.3 (26.3–31.9) | 0.33 | 1.74 | 0.71 | 0.85 | 15.7 | 5.0 | 1.95 |
| `profile 6 30 1` | 26.0 (26.0–27.0) | 0.30 | 1.80 | 0.73 | 0.76 | 16.4 | 4.0 | 1.98 |
| `profile 7 30 2` | 69.0 (69.0–75.9) | 1.08 | 8.07 | 1.84 | 3.03 | 38.9 | 8.9 | 7.15 |
| `profile 7 30 1` | 68.7 (68.7–77.0) | 1.23 | 8.55 | 1.93 | 3.06 | 38.5 | 8.0 | 7.38 |

Climate phases, ms per step (same runs):

| run | energy | terrain | circulation | gyres | ocean | moisture | veg+dust |
|---|---|---|---|---|---|---|---|
| `profile 6 30 2` | 2.59 | 0.13 | 0.75 | 1.64 | 1.92 | 2.09 | 1.37 |
| `profile 7 30 2` | 4.95 | 0.39 | 2.51 | 1.45 | 4.99 | 4.71 | 3.21 |

The climate total holds more than those phases. `profile` now breaks
out the rest (`Timings::climate_parts`); at level 6 (min of 3): carbon
cycle and sea level 1.14, basins 0.06, **regrid 2.78**, fine-mesh water
fields 0.26, fertility 0.79.

Other timings:

| job | result |
|---|---|
| forecast ensemble, level 6 (`forecast -- 6 1`) | **3.8 s** (3.76–4.35); DESIGN.md item 15 said ~9 s |
| `patch_bench` (256², 1 Myr) | 12.0 ms/step (11.96–13.15): sediment 3.1, route 1.7, hillslope 1.7, slopes 1.4 |

## Bit-identity baseline

`world_hash` (FNV-1a of `World::snapshot_bytes()`), 400 steps, hash
every 100. Every change must print exactly what its parent prints: the
hashes move whenever master changes the world itself, so compare with the
parent commit, not a fixed list. On master after the step-0 timers
(752a99f):

    5 2 40 4:  54e788033e48e10f a9ff2ba539d98bbc 2ed8f24626a41a9c 22d75bd4031a863f fa0b55a9413202cd
    6 1 40 4:  0badafb2e6a5f584 7c356da66dfa4139 91c04f42551bfe73 80013a4a47ed6fcd 77a0d1e4a5bfbf4d
    6 2 40 4:  2a05beac195748d1 272366e584f45a34 6642eb2e18db87b9 ee6914774db6c5b7 326edaeceff829fa

After merging master into `opt` (e2fbcf8; the world grew by 6 bytes), and
unchanged through 0f33011:

    5 2 40 4:  3205a21125a80092 b30cb6b6b56830ff 630a5a48f22ee1d5 c37e2bf729588142 d992c9f31ec55f82
    6 1 40 4:  aecdb63c478615b1 5c021b906141539c a46ccf079b56c582 6d2159578a8e9f10 14b6563e69c0c720
    6 2 40 4:  23ad2ba11e2db01e 0ea92b816ab69a01 eab1fc74a8a2ab24 e8c8759ffe6a033a 4856e48653a7d38f

## Changes

| change | commit | proof | effect (level 6, min of 3) |
|---|---|---|---|
| Regrid back to the fine mesh in one parallel pass (was ~15 passes of a few flops per cell; rayon start-up dominated) | fb8456d | hashes match; sim tests; app builds; Linux check pending (see below) | regrid 2.78 → 1.70 ms, step 26.3 → 24.7 ms |
| Energy balance: per-cell albedo in parallel, fused with the temperature pass; band sums stay serial in cell order | f7bc8f3 | hashes match parent; sim tests; app builds | energy 2.59 → 1.82 ms (load 49–90 %) |
| Moisture: one pass per iteration instead of two; orographic `exp` once per update. Ocean: SST buffer reused, per-cell apply loops parallel | b561232 | same | moisture 2.09 → 0.89, ocean 1.92 → 1.48 ms (load 18–82 %) |
| Gyres: stress, forcing, β and velocity in parallel; Gauss–Seidel stays serial, ocean cells only | a1a36a1 | same | gyres 1.30 → 1.11 ms (load 25–85 %) |
| Sea level: most bisection steps decided from rigorous volume bounds; exact sum only when they can't tell (test compares `to_bits`) | 0f33011 | same, plus `sea_level_matches_exact_bisection` | carbon+sea 1.04 → 0.87 ms (load 28–50 %) |

| Stream power (world and patch): `powf_d` of the discharge, and in the patch the whole incision coefficient, computed in parallel before the serial stack loop (no stored cache) | 6e5c6a3 | world hashes match parent; `patch_bench` state fingerprint (new) matches parent at 128²/0.2 Myr and 256²/0.1 Myr | world surface 1.41 → 1.23 ms; patch incise 1.00 → 0.48 ms, patch step 11.96 → 10.61 ms (load 21–79 %) |
| Coast classification: per-shore-cell work (fetch search, scores) and the river-mouth sediment in parallel | 89d7456 | world hashes match parent; coast fields (`#[serde(skip)]`, so not in the snapshot) hashed by a temporary `world_hash` patch at 5/2 and 6/2, identical | coast 1.60 → 0.40 ms per step on average, about 8 → 2 ms per coast update (temporary timers, one run, load 57 %; the 3-run timing was dropped at handover) |
| Routing: the flood's height buckets as last-in-first-out lists threaded through one `next` array (same pop order, no per-bucket vectors); the flood's and donor lists' buffers kept between calls in a `#[serde(skip)]` scratch on `Flow`. All serial, same order | c8cc3a8 | world hashes match parent; `Flow` compared bitwise with the old `route` at 4 checkpoints at L6 and L7 (temporary bench); sim tests | `route` L6 1.54 → 1.19 ms, L7 5.75 → 5.31 ms (fast build, min of 4, load ~50 %) |
| Evolution competition: the guild share `s + (1 − s)·overlap·fold.overlap` computed once per step into a lineage × lineage matrix (parallel by row) instead of per pair per region (~1.4M `overlap` calls, each 2 `ln_d` + 2 `exp_d`, at L6 with 240 lineages); presence lists per region in parallel; dryness `exp_d` once per region | 4676559 | world hashes match parent; a 150 Myr L6 world (240 lineages) stepped 30 more steps hashes the same old and new; sim tests | `ecology` 5.3–5.7 → 4.2–4.3 ms per step at L6, 240 lineages (temporary timers, load ~58 %); life phase min 21.4 → 19.8 ms at load 100 % |

Whole step at L6 after 0f33011: **17.6 ms** (was 26.3 at step 0; load
28 %). Tried and dropped: summing the 90 albedo bands on separate threads
(same bits, but no gain; 90 tiny tasks cost what they save).

## Status and how to pick it up

planetsim-5a, branch `opt`, optimization track (assigned by planetsim-43,
who merges). Rules: CLAUDE.md "Unattended runs" and the build skill.

This track is handed over: each next task starts in a fresh session.
The summary and the order of what's next are in
[optimization-plan.md](deprecated/optimization-plan.md), "Status".

**Done:** step 0 (above); the cross-platform hash check (DESIGN item 17,
in master); the regrid fusion; the rest of the climate; the `powf_d`
term in stream power; the coast classification (table above).

Life at level 6 (temporary timers, one run, not committed): inputs 0.05,
`life.step` 1.2, apply + erodibility 0.2, coast 1.6 ms per step before
the coast change. So the evolution loop is ~1.2 ms, not the 13 ms of
2026-12-01.

**Waiting:** the Linux half of the cross-platform check for every change
from fb8456d on. The
1Password SSH agent stopped signing while the owner is away ("signing
failed ... communication with agent failed"). Decision: carry on, because
the change only regroups passes and every value keeps its expression, and
run `pwsh scripts/crossplatform.ps1` once the agent is unlocked.

**DESIGN item 16 done** (planetsim opt2, 2026-12-05, branch `opt2`,
c8cc3a8 and 4676559, both bit-identical; table above).

Routing: what is left is order-dependent and serial. The flood's pop
order sets the filled levels, and the stack (serialized in the snapshot)
is breadth-first. Tried and dropped, all bit-identical but slower on
this (busy) machine: parallel seed scan and donor lists (each rayon pass
over ~40k cells costs ~0.05–0.15 ms here, more than the work), and
accumulation level by level in stack order with the outlet level (~70 %
of cells, 41–48 levels at L6) in parallel (0.13 → 0.4 ms at L6, the extra
passes cost more than the parallel level saves). Remaining at L6 per
call (fast build): seeds 0.2, flood 0.3, receivers 0.2 (parallel), stack
0.15, accumulation 0.15 ms.

Evolution: with the overlap matrix the O(k²) part is a multiply-add per
pair. What is left in `ecology` is per lineage × region (about 54k a
step at 240 lineages): `capacity`, the growth `powf_d`, the disease
`exp_d`/`powf_d`. Grouping each region's lineages by guild (fewer
compares in the pair loop) was tried; no measurable gain, dropped. Other
life parts at L6 (240 lineages, load ~58 %): `update_env` ~0.55,
`ride_plates` ~0.64, `feedbacks` ~0.77 ms: candidates if life matters.

**DESIGN item 15 done** (planetsim opt-forecast, 2026-12-05, branch
`opt-forecast`, 066b03a and a38881e); see "Forecast (item 15)" below.

**Next:** DESIGN item 31 (LoD write-up).

What is left in the climate is mostly real arithmetic: the carbon
cycle's per-cell `powf_d`/`exp_d` weathering (~0.7 ms), the serial
Gauss–Seidel sweep in the gyres, the `upstream_stencil` point location
for the currents, and 8 energy-balance iterations of ~0.2 ms each.

**How to measure:** build first (`cargo-queue.ps1 -Brief build --release
-p sim --example profile --example world_hash`), then each timed run
under its own hold (`cargo-queue.ps1 -Hold 5a-opt-profile -- <exe> 6 30
2`), three runs, take the minimum and note the load. Proof: `world_hash`
for the three baseline worlds (through the queue, no hold), sim tests
(`ftest`), the app (`fast-build`), then the cross-platform check.

**Notes from reading the code** (for picking targets once numbers exist)

- `World::step` changes elevation every step (erosion, diffusion, dust), so
  the coarse `h_c` handed to `Climate::update` changes every update. A cache
  keyed on `h` would almost never hit. What is mesh-only and can be cached
  safely:
  - In `Climate::terrain`, the per-neighbour `dx`, `dy` and the sums `sxx`,
    `sxy`, `syy` and `det` depend only on the mesh. Precomputing them in the
    same order keeps the bits; only `sxh`, `syh` and `ss` need `h`.
  - `upstream_stencil` for the wind depends on the wind, which depends on
    `h` through blocking and drag, so it can't be cached across updates.
    Note that `wind_stencil` is serialized (not `#[serde(skip)]`), so any
    change to it must keep the snapshot bytes identical.
- Done in the table above: the per-cell loops in `ocean` and the SST
  buffer. Still open, small: the gyre add into `cur`; `dust` allocates
  `load` and `dep` per iteration; `smooth_wind` allocates per pass. Not
  candidates: the `global_mean_c` sum (float sum, order must stay).
- `climate_grid.rs`: `down_mean` and `down_max` are serial scatters (they
  must stay serial, since they sum into shared cells). The current/gyre
  land mask loop is a per-cell candidate.
- (Done in 6e5c6a3, by computing in parallel instead of caching.)
  `powf_d` cache: `erosion::stream_power` (erosion.rs, around line 237)
  computes `flow.erosive_discharge[i].powf_d(m)` for every stack cell each
  step. `erosive_discharge` changes only in `erosion::route`, so the term can
  be stored on `Flow` at the end of `route` (keyed on `m`) and read back in
  `stream_power`. Same function, same inputs, so same bits. Check whether
  `route` runs every step or not before estimating the saving.

## Forecast (item 15)

Measured 2026-12-05 (planetsim opt-forecast), release,
`examples/forecast.rs` under `cargo-queue.ps1 -Hold`, one run per cell
unless noted; load from other sessions varied (one 16-thread run hit
7.9 s while another process held the CPU at 100 %).

Ensemble, 6 branches × 20 Myr at L6, seed 1 after 50 steps: **2.75 s on
16 threads, 5.29 s on 4** (the app's forecast pool, `cores / 4`). The 3.8 s
of step 0 was on all cores. At 4 threads the ensemble costs what its 1200
branch steps cost one after another, ~17.5 ms each (serial, per branch
step, climate and life every 5th step):

| world | crust | surface | isostasy | tectonics | climate (grid) | life | routing |
|---|---|---|---|---|---|---|---|
| seed 1, 5 Myr, 27 lineages | 0.61 | 2.48 | 1.52 | 2.58 | 6.61 (5.19) | 1.90 | 1.85 |
| seed 1, 30 Myr, 145 lineages | 0.55 | 2.25 | 1.38 | 2.34 | 5.76 (4.58) | 6.06 | 1.75 |

So per update (every 5 steps) the climate grid is ~25 ms and life 10–30
ms serial; in a mature world life is the biggest single part.

Tried, same bits: each branch in its own small pool (`threads / branches`
threads) instead of one shared pool: 2.48 s on 16 threads (−10 %) but
6.45 s on 4 (+22 %: two rounds of branches). Dropped; the shared pool's
work stealing already keeps 4 threads busy.

Options that change the fan, at 4 threads, against the current settings
(time; largest shift of the fan's median over the 20 Myr in the four
worlds seed 1/2/3 at 5 Myr and seed 1 at 30 Myr). The yardstick is
sampling noise: the same settings with another forecast seed.

| option | time vs 6 branches | temp °C | CO2 ppm | O2 bar | sea level m |
|---|---|---|---|---|---|
| another forecast seed (noise) | — | 0.015–0.091 | 1.3–7.7 | 0.0007–0.0036 | 0.16–0.44 |
| **4 branches** (prefix of the 6) | **−36 to −40 %** | 0.004–0.042 | 0.4–1.7 | 0.0003–0.0011 | 0.08–0.28 |
| climate every 10 steps | −22 to −28 % | 0.07–0.32 | 25–50 | 0.007–0.016 | 6.6–13.9 |
| dt 0.2 Myr, climate every 3 (0.6 Myr) | −22 to −27 % | 0.07–0.28 | 7.9–30 | 0.003–0.008 | 15–21 |
| dt 0.2 Myr, climate every 5 (1 Myr) | −40 to −44 % | 0.08–0.25 | 24–39 | 0.008–0.019 | 1.8–5.4 |

Times, 6 branches → option (s): seed 1 young 4.26 → 2.69 (4 branches),
3.33 (cadence 10), 3.18, 2.55; seed 2 4.09 → 2.61, 3.16, 3.19, 2.42;
seed 3 5.07 → 3.05, 3.97, 3.79, 2.83; seed 1 at 30 Myr 6.72 → 4.29, 4.82, 4.92, 3.83.

Taken: **4 branches at high game speed** (a38881e). Fewer branches are
exactly the first of the six (branch seeds depend only on the branch
index), so its shifts are inside the noise; milestone odds lose
resolution (quarters instead of sixths). `ForecastParams::branches_at`
drops to `min_branches` (4) when one ensemble no longer fits
`ensembles_per_horizon` (3) times into the horizon's wall time; with
~0.7 s per branch that is from ~1.9 Myr/s up. Cadence and dt options
move CO2 and O2 by 5–10× the noise (a bias, the carbon cycle's interval,
as docs/deprecated/timescales.md says), so they stay knobs at today's values
(`forecast.climate_every_steps`, `forecast.dt_yr`) for the owner
(timescales T2/T4).

Not done: a coarser forecast mesh (no resampling between levels exists
yet; a feature, not a tweak); sharing plate kinematics between branches
(plate decisions read only `tectonic_m`, so they agree across branches,
but the plate step also resamples every branch's own fields; ~15 % of a
branch step); the Linux box (outward-facing, excluded).

## Frame baseline (LoD step 1, 2026-12-05)

Measured by the `bench-lod` session (branch `bench-lod`) with the frame
bench ([Frame bench](bench-frame.md#lod-additions-2026-12-05)): release
build, 3840×2160, vsync off, RTX 3070 (Vulkan), world L6 S1 400 Myr,
`scripts/bench-frame.ps1 -Repeat 3`, three runs inside one queue hold.
These are the "before" numbers for every phase of
[LoD as an optimization](deprecated/lod-optimization.md). The table is kept once,
in [bench-frame.md](bench-frame.md#release-baseline-2026-12-05), and
included here:

{{#include bench-frame.md:baseline}}
