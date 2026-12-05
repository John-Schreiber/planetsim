# 2026-12-05 lod-writeup: DESIGN item 31, LoD as an optimization

Branch `lod-writeup` from master 103bc97. Optimization track, item 3
("DESIGN 31, LoD write-up"). Docs only: no code is committed.

## Read

- DESIGN items 24, 28 (first bullet: rough coasts), 31, 32.
- `docs/fractal-lod-and-landforms.md` (owner decisions of 2026-12-05: L1
  yes, the bigger patch in phase 6; L2 stays "wait"),
  `docs/rendering-and-lod.md`, `docs/frame-4k.md`, `docs/bench-frame.md`,
  `docs/perf-baseline.md`, `docs/optimization-plan.md`,
  `docs/roadmap.md`, `docs/gpu-ports.md`, the "Left" list of
  `docs/light-weather-water.md`, "What is left" in `docs/close-up-look.md`.
- Code: `app/src/globe.rs`, `refine.rs`, `nearfield.rs`, `patchview.rs`
  (focus, start height, hole), `bench.rs` (views), `camera.rs`
  (altitudes, field of view), `globe_vertex.wesl`, `globe.wgsl`
  (holes, footprint), `atmosphere.wgsl` (limb slack).

## Bench numbers used

`out/bench.jsonl` is not in the main checkout (the `frame` worktree that
wrote it is gone). The 4K release runs on file are in three worktrees'
`out/bench.jsonl` (read only):

- `ui-shell`, labels `fauna-before` / `fauna-after`: all 17 views, 4K,
  release, RTX 3070 Vulkan.
- `standins2`, labels `standins2-before` / `-after`: 10 views, 4K, release.
- `light`: fast-profile runs, busy machine (GPU passes usable, frame
  times not).

## Measured

One experiment, to test whether the globe view's cost is triangles or
pixels. Fast profile (GPU pass times don't depend on it; the m = 6 run
matches the release numbers within 0.1 ms), 4K, bench world copied from
the `standins2` worktree, each run under the bench's own queue hold
(82 s, ~80 s, ~70 s). `RENDER_VERTEX_BUDGET` in `app/src/globe.rs` was
edited for the runs and reverted (`git checkout`); nothing committed.

| Split m | Triangles | globe opaque / frame | day-globe opaque / frame | orbit-150km opaque | land-38km-no-near opaque |
|---|---|---|---|---|---|
| 6 (today) | 2.95 M | 7.43 / 9.79 | 8.23 / 10.62 | 5.00 | 2.83 |
| 3 | 0.74 M | 3.06 / 5.15 | 3.37 / 5.47 | 4.62 | 2.17 |
| 2 | 0.33 M | 2.12 / 4.18 | 2.24 / 4.25 | 3.88 | 1.81 |

About 2 ms per million globe triangles at the globe view; ~80 % of that
view's opaque pass. The m = 2 shots show triangular steps in the coast
colour blend (the per-vertex domain warp needs dense vertices), which is
why the write-up asks for tiles with the cube-map lookup, not a smaller
budget. Labels `lod-m6`, `lod-m3`, `lod-m2` in this worktree's
`out/bench.jsonl`; shots in `out/bench/shots/` (gitignored).

## Done

- 4a365c1: `docs/lod-optimization.md` (in SUMMARY under Plans). Docs
  build passes (`scripts/docs.ps1 -NoApi`).

## Decisions for review

- **Reused the release numbers on file** (ui-shell `fauna-before`, 4K,
  2026-12-05) for the cost table instead of a new release run: a release
  app build takes ~5 min and the machine was shared. Reverse: run
  `pwsh scripts/bench-frame.ps1 -Label lod-base` on a quiet machine and
  replace the table.
- **Proposed phase 6 before phases 3–5** (O1 in the doc, default yes):
  it needs only the twin, and it removes the overlay's cost and the
  close-up glitches early. Reverse: keep the plan's order.
- **Added a rule to phase 6** that the plan didn't state: the patch is
  stored as a change from its seed and drawn over the twin's live
  height, with land/sea from the sum against the live sea level (the
  rough-coast cause, DESIGN 28). Not edited into
  `fractal-lod-and-landforms.md`; the merging session may copy it.
- **Questions O1–O6** go to the roadmap's open decisions (with
  defaults); not edited into `roadmap.md` here, to avoid clashing with
  other branches.
- **Hand-synced copy noted:** `GlobeUniform` is declared three times
  (Rust and two shaders), already known in the LoD plan; the write-up
  asks for a generated struct or a layout test before tiles add fields.
- `out/bench.jsonl` named in the brief isn't in the main checkout (the
  `frame` worktree is gone); used the worktrees' copies instead.
