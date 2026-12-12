# Proposal: GPU and optimisation work for the quiet afternoon

> **Now (2026-12-05):** Partly done: 1 (the bench) is built. 2 and 3 are candidates for DESIGN 31. 4 is in the optimization queue. See the [roadmap](../roadmap.md) for order and open decisions.

Status: proposal (planetsim-4f, 2026-12-04), for the owner via
planetsim-24. Nothing is built.

## The rule that decides everything

The simulation must stay deterministic: the same seed gives the same
planet on every machine. That is why the sim uses `DetMath` instead of
platform `exp`/`sin`. GPU floating point is not reproducible across
vendors or drivers: fused multiply-adds, `exp`/`pow` precision and the
order of reductions all differ. So there are only two safe kinds of GPU
port:

1. **Viewer-only.** The GPU computes something that is only drawn and
   never fed back into the sim: shading, meshes, map images. It can
   differ by a hair between machines, as rendering already does.
2. **Integer-exact.** WGSL `u32`/`i32` arithmetic is exact everywhere,
   so a kernel that works entirely in integers (fixed point) can match
   the CPU bit for bit. A parity test would prove it on each GPU.

Anything that feeds the climate, erosion or life back into the world is
neither. It stays on the CPU.

## Where the time goes today

Measured or quoted in this session's notes (level 6 unless noted):

| Where | Cost | Kind |
|---|---|---|
| **GPU frame, 4K, close to the ground** | 36–40 ms (21 ms before phase 2, 2026-12-03) | viewer |
| Globe land shader: ground layers | ~6 ms of that | viewer |
| Globe land shader: recipe bump | ~2 ms | viewer |
| Overlay drawing the patch with the full globe shader | ~9 ms | viewer |
| Near-field mesh rebuild (CPU worker) | ~15 ms per rebuild | viewer |
| `ground_cells` per published frame (sim thread, level 7) | 2.3 ms | viewer |
| Sim step | ~27 ms (`overnight-2026-12-02.md`) | sim |
| …of which climate | ~17 ms (gyres 4.3, moving fields between meshes ~4, energy 2.4, moisture 2.0, ocean 1.8, vegetation and dust 1.3) | sim |
| …of which life | 5 ms, up to 13 ms late in a run | sim |

The frame at 4K is what the owner feels most: 36–40 ms is 25–28 fps
close to the ground, on a 60 Hz screen.

## What I'd take, in order

### 1. A benchmark that gives the same numbers twice (half a day)

Today's measurements use `PLANETSIM_DEMO=focus` with vsync off. The
camera lands somewhere different on every run (the sim's timing moves
the site), so two builds are never compared on the same view. Fix that
first:

- `PLANETSIM_BENCH=<script>`: a fixed seed, a sim paused at a fixed
  time, and a scripted camera path (orbit, a 38 km pass, the lowest
  camera, a pan) at fixed timestamps;
- **GPU timestamp queries** (wgpu `TIMESTAMP_QUERY`) around the globe,
  near-field and overlay passes, written to `out/viewer.jsonl` next to
  the frame times, so the GPU cost is measured directly rather than
  inferred from the frame time;
- a `scripts/bench-frame.ps1` that runs it and prints a table.

It is viewer-only, so it has no determinism risk. Every item below is
measured with it.

### 2. Bake the near field's surface instead of shading it per pixel (1–2 days)

The near field and the patch overlay cover the whole screen up close,
and every pixel evaluates the full globe land shader: ~13 octaves of
bump, up to 8 noise and 2 cellular evaluations for the ground layers,
plus mottle, canopy crowns, snow line and clouds. The same terrain is
redrawn identically frame after frame, because the camera only moves.

Bake it instead. When the near field rebuilds (it now snaps to the
planet, so its tiles are stable), a compute pass writes the ground
detail colour factor, the bump gradient and the roughness into a
texture per ring, at about 2× the vertex density. The fragment shader
then samples the texture for the octaves the bake holds, and evaluates
only the octaves finer than the bake, which are few up close.

- Expected: most of the ~15–20 ms gap back to about 21 ms, at the cost
  of the bake on rebuild (one compute dispatch).
- Determinism: viewer-only.
- Shared with planetsim-24's patch overlay, which bakes a similar
  texture; coordinate the format (words A–D are already shared).
- Measure: the bench's close-up passes, GPU time per pass, before and
  after; screenshots at both demo sites for a visual diff.

### 3. Move the near-field mesh build to the GPU (2–3 days, with planetsim-24)

The CPU worker spends ~15 ms per rebuild. This is option 3 of
`rendering-and-lod.md` and the CDLOD plan in
`fractal-lod-and-landforms.md`: tiles displaced in the vertex shader
from a GPU height function, with a Rust twin for picking and camera
ground, and a parity test (`detail_parity`, heights within 0.5 m). The
plan already exists; it needs a slot. Viewer-only, with the twin used
only by the viewer (picking, camera).

### 4. CPU before GPU for the sim (owner decisions, not ports)

For the sim step, the cheapest wins are still the ones the 2026-12-02
notes list, and they change the model slightly, so they are the owner's
call:
- solve the gyres every 2–3 climate updates (warm-started);
- fewer moisture iterations;
- climate every 2 steps.

Each is a regression-run change like tonight's fertility one. I would
not port the climate to compute shaders: float results would differ by
GPU, and making it integer-exact is a rewrite.

The one integer-friendly sim piece is **routing** (receivers, the
stack, flow accumulation over a fixed order). It costs ~2 ms, so a port
would save little. Not worth it yet.

### Not proposed

- **Forecast branches on the GPU.** They are not authoritative, but a
  GPU climate would drift from the real timeline's CPU climate and bias
  the fan. Same determinism problem in another form.
- **`ground_cells` on the GPU.** 2.3 ms on the sim thread, off the
  frame's critical path; derived on the CPU so the flat map and the
  inspect panel agree.

## What I'd measure, and how it's judged

- Frame: GPU time per pass and frame time at the bench's fixed views,
  at 4K and 1440p, vsync off; mean and 99th percentile.
- Look: before/after screenshots at the bench views. The bake must not
  change the far view. Up close, differences should be limited to
  texture-filtering softness.
- Motion: the owner's check for shimmer and pulses. The bake must not
  bring back the swimming that the snapping and the Nyquist fade fixed.
- Sim: none of the above touches the sim. `cargo ftest` and the
  determinism tests should pass unchanged as a guard.

## Order for this afternoon

1 first (it's small, and everything else needs it), then 2. Item 3 when
planetsim-24 has a slot, since the near field is theirs. Item 4 only
with the owner's go-ahead on each model change. At most two heavy jobs
at once, per tonight's rules: the bench runs are the heavy part.
