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
