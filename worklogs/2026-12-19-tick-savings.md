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
