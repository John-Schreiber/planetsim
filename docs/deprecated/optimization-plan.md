# Optimization plan: faster steps, same bits

> **Rule change (owner, 2026-12-05):** speedups may now change sim results
> slightly. Determinism still holds (same seed → same result on every run
> and on Windows and Linux). A change that alters results must state its
> drift, measured on several seeds and levels (mean temperature, sea level,
> O2/CO2, land fraction, living lineages, milestones), in its commit and in
> `perf-baseline.md`. Prefer the bit-identical version when the gain is
> similar.

Proposal by planetsim-e3, 2026-12-04, for the quiet daytime slot. Doc only:
nothing here has been measured yet, and no heavy job runs until
planetsim-24 grants a slot.

## Status (handover, 2026-12-05, planetsim-5a)

The numbers, proofs and how to measure are in
[perf-baseline.md](../perf-baseline.md); this is the summary for the next
session.

**Done** (all bit-identical, in master up to fa1bcbe unless noted; ready on `opt`: 6e5c6a3, 89d7456 and this doc):

- Step 0, measured: level 6 step 26.3 ms, climate 15.7 ms.
- Candidate 1, climate: regrid fused, energy balance, moisture, ocean,
  gyres and the sea-level solve. Level 6 step 26.3 → 17.6 ms.
- Candidate 2, first half: the `powf_d` term, computed in parallel
  before the serial incision instead of cached (no new state), world and
  patch. World surface 1.41 → 1.23 ms, patch step 11.96 → 10.61 ms.
  Commit 6e5c6a3, on `opt`.
- Coast classification (a hot path found while splitting the life
  timer): per-shore-cell work in parallel; a coast update drops from
  about 8 ms to about 2 ms (every 5th climate update). Commit 89d7456, on `opt`.
- Proof tools: `world_hash` (and `scripts/crossplatform.ps1`, item 17),
  and a state fingerprint at the end of `patch_bench`.

**Pending:** the Linux half of the cross-platform check for everything
from fb8456d on. The 1Password SSH agent stopped signing while the owner
was away; run `pwsh scripts/crossplatform.ps1` once it is unlocked.

**Done since** (branch `opt2`, 2026-12-05, both bit-identical; numbers
in perf-baseline.md):

- DESIGN item 16, routing: the flood's buckets as intrusive LIFO lists
  and `route`'s buffers kept between calls. `route` L6 1.54 → 1.19 ms,
  L7 5.75 → 5.31 ms. Commit c8cc3a8. The level-by-level accumulation
  idea below was built and measured: bit-identical but slower here, so
  dropped (perf-baseline.md "Status").
- DESIGN item 16, evolution competition (candidate 3): pairwise guild
  shares once per step, not per pair per region. `ecology` 5.3–5.7 →
  4.2–4.3 ms at L6 with 240 lineages. Commit 4676559.

**Done since** (branch `opt-forecast`, 2026-12-05):

- DESIGN item 15, forecast. Re-measured: 2.75 s per ensemble on 16
  threads, 5.29 s on the app's 4 (perf-baseline.md "Forecast (item 15)",
  with the per-phase cost of a branch step). Branches now drop from 6 to
  4 at high game speed (`ForecastParams::branches_at`, −37 %, inside
  sampling noise; a38881e). Coarser cadence or dt in branches measured
  (−22 to −43 %) but they bias CO2/O2 by 5–10× the noise: left as knobs
  for the owner (timescales T2/T4). Phase timings per branch and a
  better `forecast` example: 066b03a.

**Next, in order:**

1. DESIGN item 31: the LoD write-up of the open decisions for the owner.

## Rules every item follows

1. **Results stay bit-identical.** Proof for each change:
   `tests/determinism.rs`, a snapshot hash (`World::snapshot_bytes()`)
   every 100 steps over three 400-step runs (the check the `units` branch
   used), and the Windows/Linux run (`scripts/linux-check.sh`) for changes
   to arithmetic. A change that cannot pass these is not an optimization;
   it goes to the owner as a model change.
2. **What keeps bits.** A per-cell parallel map that does the same
   operations per cell. A cache of a value computed by the same function
   from the same inputs. Skipping work whose output is provably unchanged.
   **What breaks bits.** Reordering a floating-point sum, a parallel
   reduction (rayon `sum` splits differently by core count), fused or
   reassociated arithmetic, `f32` in place of `f64`, and libm calls in place
   of `DetMath` (`exp_d`, `powf_d`).
3. **GPU work is viewer-only.** Float results differ between GPU vendors
   and drivers, so the sim can't depend on them. A GPU twin is fine where
   the CPU stays authoritative and a parity test bounds the difference
   (the pattern of `docs/deprecated/fractal-lod-and-landforms.md`).
4. **Measure in release, one job at a time.** Timings come from
   `cargo run --release -p sim --example profile`, which reports time per
   phase and the climate's own phases. Builds and runs count against the
   two heavy-job slots.

## Step 0: baseline (one heavy slot, about 15 min)

The latest numbers are from 2026-12-01 (DESIGN.md: climate about 18 ms
and life about 13 ms per step at level 6; climate about 60 % of a step).
Since then: ground layers, landforms, stands and the units pass, so
re-measure before choosing:

- `profile 6 30 2` (modern biosphere) and `profile 6 30 1` (primordial):
  ms per step by phase, and the climate's seven phases.
- One forecast ensemble at level 6 (DESIGN.md item 15: ~9 s).
- `patch_bench` for the focus patch.

Output goes in this doc as a table, and the ranking below is revised
from it.

## Candidates, in proposed order

### 1. Climate phases (biggest share)

`Climate::step` times seven phases: energy balance, terrain, circulation,
gyres, ocean, moisture, vegetation + dust. The work depends on which ones
dominate, but three cheap patterns apply to all of them:

- **Static between plate steps.** `terrain` and the wind stencil
  (`upstream_stencil`) depend on elevation, which changes only at plate
  steps and by erosion. Cache them, keyed on a hash or generation counter
  of `h` and sea level, and recompute only when the key changes. If
  erosion changes `h` every step, cache the parts that depend only on the
  mesh (tangent frames, neighbour weights).
- **Serial per-cell loops → parallel maps.** climate.rs has 24 rayon
  calls; list the remaining serial loops that write only their own cell,
  and convert those. Loops with sums stay serial, or keep their exact
  order.
- **Allocations per step.** Reuse scratch buffers across steps.

Target: climate time −30–50 % at level 6, bit-identical.

### 2. Stream-power erosion and routing (DESIGN.md item 16)

- **Cache `powf_d` per routing.** The drainage-area term `A^m` only
  changes when routing does. Same function, same inputs, so same bits.
  It's the bulk of the 4 % libm cost.
- **Parallel flow accumulation by level.** Routing (~1.7 ms) is serial.
  Group cells by depth in the receiver tree and sum donors in a fixed
  order (sorted donor index), one level at a time in parallel. Each sum
  keeps its order, so bits hold. Worth it only if step 0 shows routing
  above a few % of a step.

### 3. Evolution competition (O(n²) per region)

The competition loop compares every pair of lineages in a region. If step
0 shows life time growing with lineage count:

- Skip pairs that can't interact (different habitat or energy class,
  disjoint niches) by bucketing lineages first. The remaining pairs are
  visited in the same order, so the sums are unchanged.
- Per-region work is independent, so parallelise over regions if it
  isn't already, with each region's sum order kept.

### 4. Forecast ensembles (DESIGN.md item 15)

The forecast is advice, not the world's state, so options that change its
numbers are an **owner decision**, not an optimization:

- fewer branches at high game speed;
- a coarser forecast mesh, with snapshot resampling between levels.

Candidates 1–3 speed up forecasts too, for free. Propose the rest after
step 0.

### 5. GPU (viewer-only)

No sim phase moves to the GPU under rule 3. Candidates that keep the CPU
authoritative:

- **Climate overlays and smoothing** are already on the GPU (item 14).
- **Stand texture (vegetation part B)** is a feature rather than an
  optimization, but it is GPU-only by design and uses the data part A
  exposes (`stand::stand_cells`, `Habitus::to_gpu`).
- **Patch preview erosion**: a GPU twin of the focus-patch erosion could
  show where the ground is heading between CPU patch steps, with a parity
  test. Only if `patch_bench` shows the patch is the limit when zoomed in.

## What planetsim-e3 would take

Step 0, then candidate 1 (climate) and the `powf_d` cache from candidate
2. They're on separate branches so each can merge alone. Each gets its
bit-identity proof in its commit message. Candidates 3–5 wait for the
step-0 numbers and a new grant.
