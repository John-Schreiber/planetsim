# Optimization plan: faster steps, same bits

Proposal by planetsim-e3, 2026-12-04, for the quiet daytime slot. Doc only:
nothing here has been measured yet, and no heavy job runs until
planetsim-24 grants a slot.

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
   (the pattern of `docs/fractal-lod-and-landforms.md`).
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
