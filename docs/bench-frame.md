# Frame bench: state and how to pick it up

> **Now (2026-12-05):** Done: the bench is built and used (`scripts/bench-frame.ps1`). Results are in [4K frame](frame-4k.md). See the [roadmap](roadmap.md) for order and open decisions.

Status (planetsim-70, 2026-12-04, branch `frame`): **built and run.** Steps
1–4 below are done: the `bench_world` example, `scripts/bench-frame.ps1`,
the first runs and checks, and a screenshot per view. On top of the plan:
triangle counts per part (from the render world), `PLANETSIM_BENCH_VIEWS`
to pick views, and hiding that holds. Results and what they led to are in
`docs/frame-4k.md`. The history below is kept for reference.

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
