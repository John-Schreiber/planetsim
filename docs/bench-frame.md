# Frame bench: state and how to pick it up

> **Now (2026-12-05):** Done: the bench is built and used (`scripts/bench-frame.ps1`). Results are in [4K frame](frame-4k.md). The LoD additions (zoom sweep, ablations, `land-100km`, `limb`, `lod` fields; step 1 of [LoD as an optimization](deprecated/lod-optimization.md#4-proposed-order)) and the release baseline of all views are [below](#lod-additions-2026-12-05). See the [roadmap](roadmap.md) for order and open decisions.

Status (planetsim-70, 2026-12-04, branch `frame`): **built and run.** Steps
1–4 below are done: the `bench_world` example, `scripts/bench-frame.ps1`,
the first runs and checks, and a screenshot per view. On top of the plan:
triangle counts per part (from the render world), `PLANETSIM_BENCH_VIEWS`
to pick views, and hiding that holds. Results and what they led to are in
`docs/frame-4k.md`. The history below is kept for reference.

## Where the window opens (2026-12-18)

`scripts/bench-frame.ps1` now runs borderless fullscreen, at the chosen
screen's own size, on a screen that is not the primary if there is one
(the owner works on the primary). `-Screen other|primary|N` sets
`PLANETSIM_SCREEN`, detected at run time by `util::placement`. `-Size WxH`
still gives a decorated window; the app shrinks it to fit and centres it
(frame included), and the script warns when it does not fit a work area.
Bench windows do not take keyboard focus. Fullscreen and windowed runs
may present differently: compare only rows with the same `window` field.

## What it is for

Comparing two builds on the same pictures. Today's `PLANETSIM_DEMO=focus`
lands the camera somewhere different on every run, because the sim's
timing moves the site. The bench fixes the world, the camera and the
light, and reports frame times and the GPU time of each render pass.
planetsim-d5 is waiting to time the waves on it (48 against 16 trains),
so the sea views matter.

## Done (branch `bench`)

- `app/src/bench.rs`. `PLANETSIM_BENCH=<label>` starts the bench:
  - **World and light:** the sim starts paused (`simthread.rs`), the
    panels are hidden, and the sun is held over the camera's shoulder.
  - **Sites:** picked from the world itself: the highest land, and a
    sea cell farthest from land.
  - **Views:** a fixed list (`VIEWS`):
    - the globe;
    - 150 km over the highest land;
    - 38 km over the land, also with the overlay hidden and with the
      near field hidden;
    - the lowest camera over the land, also with the overlay hidden;
    - a 38 km pan over the land;
    - 38 km and the lowest camera over the sea.
  - **Settling:** each view settles for at least its `settle` time. Below
    0.015 radii it also waits for the focus patch, up to 30 s. Then it is
    measured for 6 s.
  - **Output:** one JSON line per view in `out/bench.jsonl`:
    - frame ms (mean, p50, p99);
    - GPU and CPU ms for every render pass (`passes_ms`);
    - whether the patch was showing, the window size, the adapter and the
      profile.

    The app quits after the last view.
- **GPU timing:** Bevy's `RenderDiagnosticsPlugin` (wgpu timestamp
  queries), added only while the bench runs (`bench::DiagnosticsPlugin`).
  Bevy's default "Functionality" settings priority already turns on
  `TIMESTAMP_QUERY` where the adapter has it (DX12 and Vulkan).
- **Splitting the cost:** the globe and the near field draw in the same
  opaque pass. The bench therefore repeats some views with one part
  hidden. Each part's cost is the difference.

## Left to do

1. **A fixed world file.** The bench only fixes the world when it is
   started with `--load`. Planned:
   - a sim example, `bench_world`
     (`cargo ex bench_world -- 6 1 400 out/bench/world-L6-S1-400.psnap`):
     `World::new(level, seed, Params::default())`, stepped at
     `dt = 1e5` to the given Myr, then `World::save`.
   - Use 400 Myr, so there is life on land (see
     `overnight-2026-12-02.md`).
   - Rebuild the file after any sim change. The file is the fixed point
     when two viewer builds are compared.
2. **`scripts/bench-frame.ps1`.** It should:
   - make the world file if it's missing;
   - run the app with `PLANETSIM_BENCH=<label>`, `PLANETSIM_NOVSYNC=1`,
     `PLANETSIM_FPS=0`, `PLANETSIM_UNFOCUSED_FPS=full`, `PLANETSIM_WINDOW=3840x2160` (and 2560x1440),
     and `-- --load <file>`;
   - print the new lines of `out/bench.jsonl` as a table: view, mean,
     p99, and the main passes (`main_opaque_pass_3d`,
     `main_transparent_pass_3d`, post-processing).

   Default to `--release`, because these numbers are compared
   (`.claude/skills/build`), and offer `-Fast` for checking the script.
3. **The first run, and checks:**
   - **Pass names:** confirm the diagnostics paths exist. They come from
     Bevy's span names, so check `passes_ms` in the first line.
   - **Hiding:** check that hiding works. Nothing else may reset
     `Visibility` on `NearMesh` or `OverlayMesh`. The bench sets it every
     frame, which should win, but check the "-no-near" view looks right.
   - **Repeatability:** run twice and compare means. Aim for within ~3 %.
     If the pan or patch views wobble, lengthen `MEASURE_S` or the
     settles.
   - **Sea site:** check it has waves in view. The farthest-from-land
     cell may be under sea ice at high latitude. If so, limit the search
     to |lat| < 50°.
4. **Not yet in it:** screenshots per view (for the look before/after the
   near-field bake, item 2 of gpu-ports). Add a `Screenshot` at the end of
   each view's settle, as `interact::demo` does.

## How to pick it up

```
git switch bench            # or merge it; it touches only the files below
cargo lint                  # should pass, nothing new
```

Files: `app/src/bench.rs` (new), `app/src/main.rs` (module, plugin,
system after `interact::demo`), `app/src/simthread.rs` (starts paused
under the bench), this doc. Nothing in the sim crate changes. Normal runs
are untouched unless `PLANETSIM_BENCH` is set.

## LoD additions (2026-12-05)

Added by the `bench-lod` session for step 1 of the
[LoD order](deprecated/lod-optimization.md#4-proposed-order). Measuring tools only:
default rendering is unchanged (the switches below are off unless the
bench sets them).

### Running

    pwsh scripts/bench-frame.ps1                         # all views, release, 4K
    pwsh scripts/bench-frame.ps1 -Views zoom-sweep,limb  # some views only
    pwsh scripts/bench-frame.ps1 -Repeat 3               # 3 runs in one hold, plus a min-per-view table

`-Views` sets `PLANETSIM_BENCH_VIEWS`; `-Repeat` runs the app N times
inside the one queue hold and prints the minimum of each column per view
(use it when the machine is busy). Every line carries a `run` id
(`<label>@<unix seconds>`), so runs appended to the same file can be told
apart. The script sets `PLANETSIM_RUN` to `bench <label>` unless it is set.

### The views

The list is `VIEWS` in `app/src/bench.rs` (the one definition):

```rust
{{#include ../app/src/dev/bench/views.rs:views}}
```

New in this step:

- **`land-100km`** (0.016 radii, just above the patch's 0.015): globe and
  near field without a focus patch, so phases 1–2 are measured without
  phase 6's overlay in the way. A patch, once made, stays until the
  camera is above twice its trigger altitude, so the view runs right
  after `orbit-150km`, before any low view (the first baseline run had it
  last and got a patch; its numbers were redone).
- **`limb`** (0.3 radii, looking up by `look_up` = 0.45 rad from the
  automatic tilt, so the horizon is just above the middle of the frame):
  the silhouette at a grazing angle, for DESIGN 24's dashes and the
  tiles' silhouette refinement. The screenshot is the check.
- **Ablations** (`Ablate` in `bench.rs`): `-flat` cuts the ground shader
  (`globe.wgsl`, used by the globe, near field and patch overlay) to the
  vertex colour right after the hole discards, so coverage stays the
  same and only vertex, raster and the discard tests remain; `-no-bump`
  skips the bump noise (`fbm_recipe`). The switches are WGSL constants
  (`BENCH_FLAT`, `BENCH_NO_BUMP`) prepended to the shader from
  `Ablate::wgsl_consts`; outside the bench they are `false` and the
  branches fold away. When a view wants another ablation, the bench
  re-registers the shader and the pipelines recompile during the settle,
  so the ablation views come last and grouped. The overlay-off case was
  already there (`-no-overlay`).
- **`zoom-sweep`**: below.

### The zoom sweep

Over the rugged site, from the globe view (2.9 radii) down to the lowest
camera (0.004 radii, ~25 km) in `SWEEP_LEG_S` = 30 s at a fixed rate in
log altitude, held there `SWEEP_HOLD_S` = 6 s (the focus patch arrives,
as for a player who stops), and back up in 30 s. The altitude follows the
clock, so a slow frame moves the camera further, as a player sees it.

Each frame the tonemapped picture is boxed down 8×8 into luminance by one
small render pass (`bench_diff`, before upscaling; `bench/frame_diff.rs`),
read back without stalling, and compared with the frame before. The pass
and readback exist only during the sweep. Readbacks arrive in order a few
frames late; the k-th belongs to the k-th frame since capture started
(the summary's `captured` and `changes` should be equal, or differ by
the frames still in flight).

One JSON line per frame goes to **`out/bench-sweep.jsonl`**:

| field | meaning |
|---|---|
| `run`, `view` | the run id and `zoom-sweep` |
| `frame`, `t` | frame index and seconds since the sweep started |
| `leg` | `down`, `hold` or `up` |
| `altitude`, `altitude_km` | camera altitude, planet radii and km |
| `frame_ms` | time since the previous frame |
| `opaque_ms`, `transparent_ms`, `gpu_ms` | GPU time of the main opaque and transparent passes, and of all passes; the latest timestamp results, which lag the frame by a few frames |
| `tris` | triangles drawn by part: `near`, `overlay`, `patch_mesh`, `globe`, `other` |
| `tiles` | LoD tiles drawn (0 until phase 1) |
| `patch` | a focus patch on screen |
| `diff` | mean absolute luminance change from the frame before (tonemapped, 0–1 scale; `null` before the first readback) |
| `diff_block_max` | the largest mean change over one 32×32 block of the 1/8 image (256×256 screen pixels): a local pop |
| `pop` | `diff_block_max` over 3× its running median (±15 frames) and over 0.01 |
| `hitch` | `frame_ms` over 2× its running median and over one 60 Hz frame (16.7 ms) |

The view's line in `out/bench.jsonl` adds a `sweep` object: the legs, the
number of frames and readbacks, `diff_p50` and `diff_p99`, the largest
block change and its altitude (`block_max`, `block_max_km`), and the
pops and hitches with their altitudes (`pop_km`, `hitch_km`, first 40).
The motion itself moves the picture every frame; a pop is what stands out
of that trend. Thresholds are the constants `POP_RATIO`, `POP_FLOOR`,
`HITCH_RATIO`, `HITCH_FLOOR_MS`, `TREND_FRAMES` in `bench.rs`.

### New fields in `out/bench.jsonl`

- `run`, `ablate`.
- `tris.globe` (meshes with the globe material) and `tris.rest`
  (`other` minus the globe). `other` keeps its old meaning (everything
  but the near field and the patch meshes), so old lines compare.
- `lod`: `globe_tris`, `near_tris`, `near_half_km` (half the near field's
  square on the ground), `overlay_tris`, `patch_n` and `patch_km` (the
  patch on screen, 0 if none), and `tiles`, `tile_select_ms` (means over
  the measured frames). Phase 1's tile code reports its tiles and its
  selection time through `bench::record_tiles`, and they land in these
  fields and in the sweep's `tiles`.

### Release baseline (2026-12-05)

Release build of `bench-lod` 08fe9dd (the look is master 748d05b's),
3840×2160, vsync off, RTX 3070 (Vulkan), world L6 S1 400 Myr,
`bench-frame.ps1 -Repeat 3`: three runs in one queue hold
(16:45–17:04). Each column is the **minimum over the three runs** (taken
column by column); the last column is the spread of the mean. GPU times
in ms per frame from the timestamp queries. `land-100km` is from a
second hold (17:12, `-Views globe,orbit-150km,land-100km -Repeat 3`),
after its order was fixed; `globe` and `orbit-150km` there agreed with
the first hold within 0.15 ms.

**Load.** The queue hold kept other sessions' builds out (one waited on
another session's bench hold before ours started), and no other `app`
was running. CPU load, sampled every 30 s during the hold, averaged 53 %
(max 79 %), mostly the bench's own app; before the hold it was 85–100 %
from builds. Spreads are within ~2 % except the first `land-38km`
(13.71 in run 1, 12.59–12.6 after), so minima were taken but barely
matter.

<!-- ANCHOR: baseline -->
| View | Frame mean | p99 | Opaque | Transparent | Globe / near / overlay triangles | Patch | Mean, 3 runs |
|---|---|---|---|---|---|---|---|
| globe | 9.93 | 11.32 | 7.62 | 0.12 | 2.95 M / 0 k / 0 k | no | 9.93–10.11 |
| globe-flat | 2.66 | 5.50 | 0.55 | 0.12 | 2.95 M / 0 k / 0 k | no | 2.66–2.70 |
| day-globe | 10.72 | 11.59 | 8.40 | 0.11 | 2.95 M / 0 k / 0 k | no | 10.72–10.95 |
| limb | 7.46 | 8.46 | 5.08 | 0.24 | 2.95 M / 0 k / 0 k | no | 7.46–7.51 |
| orbit-150km | 8.19 | 9.51 | 5.22 | 0.72 | 2.95 M / 127 k / 0 k | no | 8.19–8.42 |
| land-100km | 8.50 | 9.53 | 5.62 | 0.64 | 2.95 M / 133 k / 0 k | no | 8.50–8.55 |
| land-38km | 12.59 | 14.36 | 8.95 | 1.19 | 2.95 M / 133 k / 524 k | yes | 12.59–13.71 |
| land-38km-no-overlay | 10.85 | 12.39 | 7.93 | 0.50 | 2.95 M / 133 k / 0 k | yes | 10.85–11.03 |
| land-38km-no-near | 6.13 | 7.49 | 2.94 | 1.23 | 2.95 M / 0 k / 524 k | yes | 6.13–6.23 |
| land-38km-flat | 3.23 | 5.89 | 0.77 | 0.52 | 2.95 M / 133 k / 524 k | yes | 3.23–3.26 |
| land-38km-no-bump | 11.59 | 12.79 | 8.21 | 1.03 | 2.95 M / 133 k / 524 k | yes | 11.59–11.61 |
| land-38km-pan | 11.79 | 13.54 | 8.77 | 0.54 | 2.95 M / 133 k / 524 k | yes | 11.79–11.84 |
| land-lowest | 15.44 | 16.77 | 11.30 | 1.48 | 2.95 M / 133 k / 524 k | yes | 15.44–15.71 |
| land-lowest-no-overlay | 11.46 | 12.51 | 8.59 | 0.47 | 2.95 M / 133 k / 0 k | yes | 11.46–11.62 |
| land-lowest-flat | 3.19 | 5.95 | 0.76 | 0.49 | 2.95 M / 133 k / 524 k | yes | 3.19–3.23 |
| land-lowest-no-bump | 13.45 | 14.66 | 9.68 | 1.33 | 2.95 M / 133 k / 524 k | yes | 13.45–13.50 |
| sea-38km | 12.81 | 14.52 | 8.94 | 1.44 | 2.95 M / 133 k / 524 k | yes | 12.81–13.07 |
| sea-lowest | 14.17 | 15.59 | 10.07 | 1.61 | 2.95 M / 133 k / 524 k | yes | 14.17–14.37 |
| noon-land-38km | 14.55 | 15.69 | 10.75 | 1.26 | 2.95 M / 133 k / 524 k | yes | 14.55–14.75 |
| dusk-land-38km | 14.70 | 15.69 | 11.19 | 1.27 | 2.95 M / 133 k / 524 k | yes | 14.70–14.84 |
| dusk-land-lowest | 16.78 | 18.10 | 12.39 | 1.66 | 2.95 M / 133 k / 524 k | yes | 16.78–16.99 |
| afterglow-land-lowest | 17.08 | 18.25 | 12.66 | 1.67 | 2.95 M / 133 k / 524 k | yes | 17.08–17.27 |
| noon-sea-lowest | 14.98 | 16.54 | 10.77 | 1.71 | 2.95 M / 133 k / 524 k | yes | 14.98–15.16 |
| dusk-sea-lowest | 14.94 | 16.17 | 11.00 | 1.70 | 2.95 M / 133 k / 524 k | yes | 14.94–15.12 |
| wind-globe | 10.52 | 11.43 | 7.99 | 0.31 | 2.95 M / 0 k / 0 k | no | 10.52–10.60 |
| wind-land-38km | 13.83 | 15.16 | 10.03 | 1.26 | 2.95 M / 133 k / 524 k | yes | 13.83–13.91 |
| forest-38km | 17.00 | 18.52 | 12.59 | 1.78 | 2.95 M / 133 k / 524 k | yes | 17.00–17.19 |
| forest-lowest | 18.30 | 19.85 | 13.63 | 1.99 | 2.95 M / 133 k / 524 k | yes | 18.30–18.46 |
| currents-sea-38km | 13.15 | 14.57 | 9.11 | 1.56 | 2.95 M / 133 k / 524 k | yes | 13.15–13.27 |
| zoom-sweep | 10.96 | 16.49 | 7.94 | 0.52 | varies | part | 10.96–10.99 |

The zoom sweep's row covers the whole sweep (6000 frames, globe to 25 km
and back): its p99 of 16.5 ms comes from the low part of the up leg,
where the patch is on screen.
<!-- ANCHOR_END: baseline -->

### What the ablations show

Against the estimates in [LoD as an optimization](deprecated/lod-optimization.md#3-expected-savings-and-how-each-is-measured):

- **The globe view's cost is in the fragment stage, multiplied by small
  triangles, not in vertex work.** With the ground shader cut to a flat
  colour, all 2.95 M globe triangles cost 0.55 ms of opaque pass (7.62
  with shading). The write-up's m = 3 run (4× fewer triangles: 7.43 →
  3.06 ms) still stands as the measured saving, but its mechanism is
  quad overshading: each 2×2 pixel quad of a 1–5 px triangle runs the
  full ground shader, so the pixel shader runs several times per covered
  pixel. Phase 1's win depends on triangles getting bigger on screen
  (the 8 px target edge), not on a cheaper vertex shader; the extra
  lookup read per vertex it adds is cheap by this measure. Caveat: a
  driver may drop vertex outputs the flat shader doesn't read, so 0.55
  ms is a lower bound on vertex plus raster cost.
- **Close views are ~92 % pixel shading.** `land-38km` 8.95 → 0.77 ms
  opaque flat, `land-lowest` 11.30 → 0.76, with the same triangles and
  coverage. As the write-up says, they cost per pixel and per overlap.
- **The bump noise is smaller than phase 2's estimate assumed.** Off, it
  saves 0.74 ms opaque + 0.16 transparent at 38 km (frame 12.59 →
  11.59) and 1.62 + 0.15 at the lowest camera (15.44 → 13.45). Phase 2
  moves the octaves coarser than the vertex spacing (about 8 of 12) to
  vertices, so it can save about two thirds of that: **~0.7 ms at 38 km
  and ~1.3 ms at the lowest camera**, the low end of the write-up's
  1–3 ms. The rest of phase 2's saving has to come from drawing each
  pixel once (retiring the near field under the patch), which the
  ablation doesn't price; the colour loops (`ground_detail`, `fbm3`) are
  most of the remaining ~7–9 ms and stay per pixel.
- **The overlay** (existing `-no-overlay` views): 1.7 ms of frame at 38 km
  and 4.0 at the lowest camera, as the write-up has (phase 6: −1 to
  −3.9 ms).
- **`land-100km`** (no patch): 8.50 ms, opaque 5.62, between
  `orbit-150km` and `land-38km-no-overlay`: the base for phases 1–2
  without phase 6.

### What the sweep shows

Release sweep, three runs (they agree to the frame on where events
happen):

- **Two real pops, both the near field.** Its first appearance at
  ~382 km on the way down is the largest change of the sweep (block
  0.16, whole-frame 0.035, ten times the trend), and its disappearance
  at ~383 km on the way up mirrors it: the first build has nothing to
  morph from (`nearfield.rs`). The step from 101 k to 127 k near-field
  triangles at ~219 km (and back at ~221 km) is the second (block
  0.05–0.06). Both are what phase 2 removes (no near field, distance
  morphs in the tiles).
- **The patch arrives and leaves smoothly.** It came 2.1 s into the
  hold at 25 km (block change 0.018, flagged only because the still
  camera's trend is ~0.0001) and left at ~198 km on the way up (twice
  its trigger altitude) with no flag.
- **No hitches** (frames over twice the trend and over 16.7 ms). Frame
  time by altitude: 11.6 ms over 2000 km (the globe's triangles), 9.1
  between 500 and 60 km, 10.8–11.5 below 60 km on the way down, and
  15.6–16.0 below 60 km on the way up, where the patch overlay is on.
- The image-change readback adds one small pass during the sweep only.
  The sweep's frames run within ~1 ms of the still views at the same
  height (9.1 ms between 150 and 60 km against 8.2–8.5 for
  `orbit-150km` and `land-100km`); that difference is the pass, the
  readback and the near field rebuilding while the camera moves, not
  split out yet.
