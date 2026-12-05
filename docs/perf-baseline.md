# Performance baseline (step 0 of docs/optimization-plan.md)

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
every 100, on master after the step-0 timers (752a99f). Every change
below must print these exactly:

    5 2 40 4:  54e788033e48e10f a9ff2ba539d98bbc 2ed8f24626a41a9c 22d75bd4031a863f fa0b55a9413202cd
    6 1 40 4:  0badafb2e6a5f584 7c356da66dfa4139 91c04f42551bfe73 80013a4a47ed6fcd 77a0d1e4a5bfbf4d
    6 2 40 4:  2a05beac195748d1 272366e584f45a34 6642eb2e18db87b9 ee6914774db6c5b7 326edaeceff829fa

## Changes

| change | commit | proof | effect (level 6, min of 3) |
|---|---|---|---|
| Regrid back to the fine mesh in one parallel pass (was ~15 passes of a few flops per cell; rayon start-up dominated) | fb8456d | hashes match; sim tests; app builds; Linux check pending (see below) | regrid 2.78 → 1.70 ms, step 26.3 → 24.7 ms |

## Status and how to pick it up

planetsim-5a, branch `opt`, optimization track (assigned by planetsim-43,
who merges). Rules: CLAUDE.md "Unattended runs" and the build skill.

**Done:** step 0 (above); the cross-platform hash check (DESIGN item 17,
in master); the regrid fusion.

**Waiting:** the Linux half of the cross-platform check for fb8456d. The
1Password SSH agent stopped signing while the owner is away ("signing
failed ... communication with agent failed"). Decision: carry on, because
the change only regroups passes and every value keeps its expression, and
run `pwsh scripts/crossplatform.ps1` once the agent is unlocked.

**Next, in order:**

1. The rest of the climate: energy balance (2.6 ms), moisture (2.1),
   ocean (1.9), gyres (1.6), the carbon cycle (1.1). Look for the same
   pattern first: many small parallel passes, and allocations per update.
2. `powf_d` cache in stream-power erosion (notes below).
3. DESIGN item 16 (hot paths) and 15 (forecast: already 3.8 s, not 9).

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
- Serial per-cell loops in `climate.rs` that write only their own cell (the
  parallel-map candidates): `teq` and the `sst_anomaly` and temperature
  apply loops in `ocean`, and the gyre add into `cur`. Not candidates: the
  albedo band sums in `energy_balance` and the `global_mean_c` sum (float
  sums, order must stay).
- Allocations per update: `ocean` collects `normal`, `cur` (once per
  smoothing pass), `upwelling_k`, `teq`, the stencil and `next` per
  iteration. `dust` allocates `load` and `dep` per iteration. `smooth_wind`
  allocates per pass. `thomas` allocates `cp`. These can reuse scratch
  buffers.
- `climate_grid.rs`: `down_mean` and `down_max` are serial scatters (they
  must stay serial, since they sum into shared cells). The current/gyre
  land mask loop is a per-cell candidate.
- `powf_d` cache: `erosion::stream_power` (erosion.rs, around line 237)
  computes `flow.erosive_discharge[i].powf_d(m)` for every stack cell each
  step. `erosive_discharge` changes only in `erosion::route`, so the term can
  be stored on `Flow` at the end of `route` (keyed on `m`) and read back in
  `stream_power`. Same function, same inputs, so same bits. Check whether
  `route` runs every step or not before estimating the saving.
