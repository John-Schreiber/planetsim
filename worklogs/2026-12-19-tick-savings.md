# Worklog: Tick profile and savings (`tick-savings`)

Date: 2026-12-19
Branch: `tick-savings` (from master `c64751c`)
Task: roadmap next step 5, before G2. Aim: median tick at most 115 ms on the G1 world
(105,000 leaves), with room for G2's second ice solve (about 12.4 ms).

## 1. Baseline (master `c64751c` plus timing-only instrumentation)

Command, as in the G1 worklog: `cargo run --release -p sim --example profile -- 7 30`
(level 7, fresh world, 20 warm-up steps, 30 timed steps, 105,000 leaves, 102,724
particles), run under `cargo-queue.ps1 -Hold` three times in a row.
The only code difference from `c64751c` is the finer timers (`SurfaceParts`) and a
p99 column in the example; they change no result.
With 30 steps, p99 is the largest step (same as max).

| Run | mean | p50 | p90 | p99 = max |
|---|---:|---:|---:|---:|
| 1 | 130.6 | 129.0 | 151.7 | 156.7 |
| 2 | 138.5 | 140.9 | 157.9 | 170.2 |
| 3 | 132.5 | 131.4 | 155.6 | 158.5 |
| mean of runs | 133.9 | 133.8 | 155.1 | 161.8 |

Noise between runs: p50 spread 11.9 ms (129.0–140.9) on the same binary, so a saving
below about 3 ms is not visible in one run's p50; the per-process means below are
steadier (run-to-run spread 0.5–2 ms) and are what each saving is judged on.
The G1 number (141.9 ms median) is within this range; the machine is shared with
other sessions' builds and app runs.

Time per process, ms per step (mean of 30 steps; mean of three runs, spread in brackets):

| Process | ms | spread |
|---|---:|---:|
| crust | 1.90 | 1.83–1.99 |
| surface (erosion, regolith, impacts) | 36.7 | 35.4–38.3 |
| isostasy | 2.77 | 2.66–2.95 |
| tectonics | 26.7 | 25.9–28.0 |
| climate (incl. ice 12.1, data fields) | 32.8 | 31.8–33.8 |
| life (incl. coast) | 6.1 | 5.8–6.4 |
| routing | 4.4 | 4.1–4.8 |
| refine_apply | 17.5 | 17.3–18.0 |
| refine plan (outside the laps) | 4.9 | |

Surface in parts: prep (pre-incision copy, erodibility with regolith cover) 5.8,
stream_power 0.97, deposit 3.1, dust 0.20, diffuse 3.4, threshold slopes 6.0,
`update_regolith` 17.1, impacts 0.01.

## 2. Savings made (all results-neutral)

Digest check for every row: `ex world_hash -- 6 <seed> 30 3` (snapshot-bytes FNV hash and
`World::digest` at checkpoints), seeds 1 and 3, 30 Myr, level 6, `RAYON_NUM_THREADS` 1 and
16, against a detached worktree at `4be520c` (baseline code). Run after each group of
commits below; every run printed **same** (bit-identical) at 1 and 16 threads. Numbers are
release, `profile -- 7 30`, ms per step, held queue; some intermediate runs shared the machine
with other sessions, so they are good to about ±1 ms.

| Commit | What | Before → after |
|---|---|---|
| 7caf074 | regolith bedrock weathering / lithification on columns in parallel: requests made serially in node order into kept scratch buffers, stable counting sort by particle, apply in parallel over disjoint particle chunks (`ColumnsMut`), budget sums replayed serially in the old order | regolith 17.1 → ~10 (columns part ~8 → 4.4 plan + 2.9 apply) |
| 228dee7 | `update_regolith` per-leaf pass parallel (`LeafBufs`) | regolith leaf loop ~3 → 0.9 |
| 8fb3c56 | exposed rock found once per crust node, not per leaf (test `exposed_materials_match_exposed_rock_per_leaf`) | exposed rock 7.0 → 3.0 |
| d28970e | hillslope creep and landslide limits: per-face value once, parallel (`per_face` scratch) | diffuse 3.4 → 1.3, threshold 6.0 → 3.0 |
| 9e18d42 | refinement `remap_touch` parallel | folded into 0d6a662 numbers |
| 99186db | particle attribute getters look up one name, not thirteen | prep 5.8 → 3.6–4.0 |
| 166a811 | soil fertility reads exposed rock in one batch | fertility 3.1 → 2.7–3.0 |
| 95f08b6 | new leaves' touching lists built beside the tick, in the refinement worker | moves ~2 ms out of the apply |
| b217a0c | tectonic volcanism / orogeny on particle columns in parallel | tectonics columns 5.3 → 2.0 |
| 1ee0364 | test only (see below) | |
| 0d6a662 | touching lists reuse two spare buffers (fresh allocations page-fault on Windows) | flow.remap/touch ~7.5 → 5.4, refine_apply 17.5 → 17.0 |

Surface (the biggest process): 36.7 → 24.3 ms.

### How 95f08b6 stays deterministic

- The new leaves' touching lists (`routing::new_leaf_touch`) are a pure function of the new
  tree, computed in `build_pass_serial`, the same function the worker runs. Which thread runs
  it, and when, cannot change the lists.
- `apply_pending_refinement` always joins the worker's handle before it applies a pass; if
  there is no worker (headless, or after load) the pass is built synchronously with the same
  function. The tick therefore never reads a half-finished result, and the apply sees the same
  bytes whenever the side work finished.
- A snapshot stores the pending plan, not the built pass; load rebuilds via
  `build_pass_serial`. So save and load with a pass pending equals never saving. Tests:
  `save_and_load_with_pending_refinement_plan_replays_identically` (existing, weak: loads
  once), `snapshot_with_pending_plan_replays_identically` (in `refine.rs`), and the new
  `save_and_load_at_every_tick_equals_never_saving` (saves and loads at each of 10 ticks with
  a pass pending, steps both one tick, compares tree keys and digest; asserts a refinement did
  happen).

## 3. Final measurement (HEAD after 0d6a662, release, `profile -- 7 30`, queue held, 3 runs)

| Run | mean | p50 | p90 | p99 = max |
|---|---:|---:|---:|---:|
| 1 | 110.6 | 109.7 | 122.0 | 131.0 |
| 2 | 119.0 | 117.7 | 135.0 | 157.3 |
| 3 | 114.3 | 115.7 | 125.1 | 133.2 |
| mean of runs | 114.6 | 114.4 | 127.4 | 140.5 |
| baseline (section 1) | 133.9 | 133.8 | 155.1 | 161.8 |

Per process, ms per step (runs 1 / 2 / 3; baseline in brackets):
crust 2.15 / 1.93 / 1.89 [1.90]; surface 21.7 / 23.2 / 22.3 [36.7]; isostasy 2.75 / 2.95 / 2.94
[2.77]; tectonics 22.8 / 24.4 / 23.9 [26.7]; climate 29.9 / 32.5 / 31.2 [32.8]; life 5.8 / 6.2 /
6.0 [6.1]; routing 4.3 / 4.8 / 4.3 [4.4]; refine_apply 16.0 / 17.8 / 16.7 [17.5]; refine plan
about 4.7 [4.9].

**Result: about 19 ms (14%) off the median; mean of the three runs' p50 is 114.4 ms, the
median of them 115.7 ms. The 115 ms aim is met on the average and missed on the median of runs,
with no room to spare (run-to-run spread of p50 is 8 ms on the same binary, as in the baseline,
because the machine is shared).** The stop rule ("under 115 with a few ms to spare") is not
reached; I stopped because the remaining candidates all either change results or are large.

## 4. Small-drift options (level 6, 500 Myr, 3 seeds, `tick_drift`)

"mean" is the mean over the last fifth of the run (every 10 ticks); "end" the final tick.
Single runs of this system are chaotic: any change moves kinds and orders a lot, so only
temperature, O2, ice and land share are a fair comparison. Variants run off the same code:
base; life cadence 2 (`phase = 1`, `schedule.toml`); cryosphere cadence 2 (phase 0);
`numerics.ice_iterations=4` (knob, default 8). No yardstick run of a trivial perturbation
(ice_iterations=7) was finished: it was stopped when the machine became busy.

| Seed | Variant | T °C (mean) | O2 bar | ice sea-level m | ice area % | land % | kinds | orders |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| 1 | base | 12.50 | 0.297 | 107.1 | 5.14 | 15.67 | 173.7 | 107.4 |
| 1 | life 2 | 12.26 | 0.281 | 112.0 | 5.39 | 15.66 | 74.1 | 29.0 |
| 1 | cryo 2 | 12.83 | 0.278 | 109.2 | 5.20 | 15.66 | 92.4 | 43.5 |
| 1 | ice iter 4 | 14.01 | 0.282 | 88.7 | 4.41 | 15.79 | 62.1 | 27.6 |
| 2 | base | 9.94 | 0.375 | 158.0 | 6.72 | 18.22 | 107.0 | 65.3 |
| 2 | life 2 | 9.67 | 0.373 | 156.0 | 6.73 | 18.21 | 112.8 | 66.0 |
| 2 | cryo 2 | 13.79 | 0.456 | 115.8 | 5.00 | 18.04 | 106.9 | 64.4 |
| 2 | ice iter 4 | 11.55 | 0.410 | 134.2 | 5.79 | 18.23 | 107.2 | 59.7 |
| 3 | base | 15.38 | 0.392 | 41.1 | 2.18 | 19.01 | 88.4 | 49.4 |
| 3 | life 2 | 17.16 | 0.403 | 31.4 | 1.72 | 19.03 | 58.8 | 32.3 |
| 3 | cryo 2 | 14.52 | 0.353 | 49.5 | 2.56 | 18.98 | 86.0 | 61.7 |
| 3 | ice iter 4 | 14.54 | 0.355 | 47.4 | 2.47 | 18.95 | 58.2 | 34.7 |

Readings: life cadence 2 holds T, O2, ice and land within seed-to-seed scatter in seeds 1
and 2 and warms seed 3 by 1.8 K; but kinds and orders fall to 40-70% of base in seeds 1 and
3 (a coarser life tick evolves fewer lineages). Cryosphere cadence 2 and ice_iterations 4
both move ice by 10-30% and, through it, T and O2 (seed 2: +3.9 K for cadence 2). Both are
visible in the world's character, not just noise. Time saved if taken: life cadence 2 about
3 ms; ice_iterations 4 about 3.5 ms (cryosphere 12.1 → 8.2-8.5, measured); cryosphere cadence 2 about
6 ms but as a period-2 spike unless spread.

## 5. Decisions for review

1. **No small-drift saving taken.** The target is met on average and missed by under 1 ms on
   the median of runs; the drift options visibly change life (life 2) or ice, T and O2 (cryo
   2, ice_iterations 4). Reverse/choose: set `life` `cadence = 2, phase = 1` in
   `crates/sim/data/schedule.toml` (about -3 ms; check `ex baseline -- pulse 6 360`), or set
   `numerics.ice_iterations = 4` (about -3.5 ms, no beat).
2. **Cryosphere cadence 2 and G2.** G2 solves ice twice per tick (present climate and a cold
   phase, `glacial_swing_k` 5 K, `glacial_fraction` 0.8). Recommendation: do not slow the
   present-climate solve; if G2 needs savings, slow or shorten the cold-phase solve (it feeds
   only a fraction of the ice state and is slower-changing). A cadence-2 direct write of the
   solver output spikes every second tick (the solver is serial: 8 iterations over a heap
   routing); `ice_iterations` is the beat-free knob. Decide when G2 is built.
3. **Scratch buffers kept between ticks** (`RegolithScratch`, `TecScratch`, `RouteScratch`
   spares, `per_face`): fresh per-tick allocations cost page faults on Windows (plan phase
   17-23 ms → 4.8). They are `#[serde(skip)]` and rebuilt on load; reverting means allocating
   per tick (slower, same results).
4. **`sim::prof` module and `tick_drift` example** are kept as tools (spans cost one atomic
   check when off). Remove with the `prof::span` calls if the owner wants the code smaller.

## 6. Ranked cost list left (release, ms/step, current)

| Item | ms | Estimate if done | Notes |
|---|---:|---:|---|
| `tp/plates_tick` (gather 9.4, scatter 2.7, uplift 1.7) | 15 | 4-6 | gather is the particle→leaf pass; parallel with counting sort as for regolith; needs care for sum order |
| cryosphere | 12 | 3-6 | serial balance-flux solver; knobs above or colouring; G2 doubles it |
| refine apply: flow.remap 5.4 + remap_fields 8 + coast 4.5 + tendency 4 | 17 | 3-5 | remap_fields per field parallel; coast distance Dijkstra |
| regolith columns | 7 | 1-2 | plan 4.4 is still serial |
| `deposit` | 3.5 | 1-2 | stack dependency, serial |
| plan signals + Dijkstra | 4.7 | 1-2 | |

Rejected: plates gather (complex, sum-order risk, left for its own task), `deposit`
(serial dependency), routing flood and ice solver internals (serial by nature); shrinking
the surface prep further (gain under 1 ms).
