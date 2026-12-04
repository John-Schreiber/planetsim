# Performance baseline (step 0 of docs/optimization-plan.md)

planetsim-e3, 2026-12-04, branch `perf` (from `interact` eda9a6f, plus the
plan cherry-picked from 3d85b4d).

**No numbers yet.** The owner asked for all agents to wind down before the
first release build finished, so nothing was measured. Every cell below is
missing.

Machine: owner's Windows box (Ryzen 7 5700X3D, per the build skill). Slot:
heavy slot 2 of 2. Another session was benchmarking in slot 1, so expect
noise when this is re-run; note what else was running.

## Step-0 table (to fill)

ms per step, two runs each so noise is visible.

| run | total | crust | surface | isostasy | tectonics | climate | life | routing |
|---|---|---|---|---|---|---|---|---|
| `profile 6 30 2` #1 / #2 | missing | | | | | | | |
| `profile 6 30 1` #1 / #2 | missing | | | | | | | |
| `profile 7 30 2` #1 / #2 | missing | | | | | | | |
| `profile 7 30 1` #1 / #2 | missing | | | | | | | |

Climate phases, ms per step:

| run | energy | terrain | circulation | gyres | ocean | moisture | veg+dust |
|---|---|---|---|---|---|---|---|
| each run above | missing | | | | | | |

Other timings:

| job | result |
|---|---|
| forecast ensemble, level 6 (`forecast -- 6 1`; DESIGN.md item 15 says ~9 s) | missing |
| `patch_bench` (defaults: 256², 1 Myr) | missing |

## Status and how to pick it up

**Done**

- `docs/optimization-plan.md` is on this branch (cherry-pick of 3d85b4d).
- The `fast` build folder for this worktree is already seeded.
- Code read for candidates 1 and 2 (notes below). No code was changed.

**Remaining** (granted scope, in order)

1. Step-0 numbers above.
2. Candidate 1, climate, bit-identical.
3. `powf_d` cache in stream-power erosion, bit-identical.

**Next steps and commands** (run from this worktree, one heavy job at a time)

1. Build once:
   `cargo build --release -p sim --example profile --example forecast --example patch_bench`
2. Profiles, each twice:
   `cargo run --release -p sim --example profile -- 6 30 2`, then `-- 6 30 1`,
   `-- 7 30 2`, `-- 7 30 1`.
3. `cargo run --release -p sim --example forecast -- 6 1` and
   `cargo run --release -p sim --example patch_bench`.
   Note: `forecast.rs` uses `sim::milestones::MILESTONES`; after a merge of
   `interact` with the milestones API change it becomes `milestones()`.
4. Write a snapshot-hash example (scratch or `crates/sim/examples/`): hash
   `World::snapshot_bytes()` every 100 steps over three 400-step runs
   (different levels and starts, e.g. 5/2, 6/1, 6/2), and save the hashes
   from the unchanged code before touching anything.
5. Make each change, then `cargo ftest` (determinism tests unchanged), the
   hash run (all hashes must match), release re-time with the same profile
   commands, and the Linux check (`scripts/linux-check.sh` over Windows
   OpenSSH, `bash` explicitly since the login shell is fish) if arithmetic
   moved.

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
