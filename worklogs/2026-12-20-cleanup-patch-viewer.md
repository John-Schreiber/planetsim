# 2026-12-20 cleanup-patch-viewer

Cleanup item 1 (docs/cleanup-review.md): remove the focus patch from the
viewer. Behaviour unchanged: the patch was off by default since 2026-12-13.

## What went

- `app/src/render/patchview.rs`, `patchtex.rs` (deleted).
- `Command::FocusPatch`, its dispatch in the sim thread, `PLANETSIM_PATCH` and
  `PLANETSIM_PATCH_KM` (`util/config.rs`), the patch line in the tool status
  text (`interact.rs`), the patch height in `globe.rs`'s height probe (it
  added 0 with the patch off).
- Ground shader: the four patch textures on `TileMaterial` (bindings 2, 7, 8, 9)
  and their 1x1 dummies, the `focus` and `patch_lod` uniforms in
  `GlobeUniform`, the `PATCH_RIM_INNER` / `RIM_FLAT` constants
  (`rim_consts_wgsl`), and the patch sampling block plus its helpers in
  `globe_vertex.wesl`. `globe.wgsl` had no patch code.
- `PLANETSIM_DEMO=focus` and the `focus` demo step (also used in two other demo
  scripts, where it cut a patch even with the switch off).
- Patch-only helpers left dead: `shore::is_land`, `vertex_noise`, `surface`
  (and the test of `is_land`), `AsyncJob::clear`, the `cores` re-export.
- Bench: the wait for a patch before measuring (only with `PLANETSIM_PATCH`).
- README rows for `PLANETSIM_DEMO=focus`, `PLANETSIM_PATCH_DUMP`, `PLANETSIM_PATCH_OLD`.

Total against master:  19 files changed, 31 insertions(+), 1644 deletions(-).

## What stayed, and why

- The bench output keeps `patch`, `patch_n`, `patch_km` and `tris.patch_mesh`
  (now always false/0) so old `out/bench.jsonl` lines compare; bench-frame.ps1
  still prints its `k patch`/`patch` columns.
- The simulation's `patch/` module, its examples and tests (item 2).
- History docs (DESIGN.md, plans, worklogs) still name `patchview.rs`; they
  describe the past. `docs/bench-frame.md` line 25 still mentions
  `PLANETSIM_DEMO=focus` and its patch views; not rewritten (left for a docs pass).
- `shore.rs` module doc still explains the coast rule in terms of the patch
  (history of why); its pointer to `patchview` now says removed 2026-12-20.

## Same pictures, frame times

Frame bench, fast profile, 1600x1000 window, second monitor, one run each.
World: `out/bench/world-L7-S1-400-f43.psnap` (the script's default), not
`world-L7-S1-400.psnap` as briefed: that file is snapshot format 42 and this
build reads 43 only. Before = master 9b19e3b build, after = 05226e9.

Shots compared pixel by pixel (PIL, RGB 0-255 per channel):

| view | mean diff | max diff | differing pixels |
|---|---|---|---|
| forest-38km | 0.0023 | 3 | 3450 of 1600000 |
| globe | 0.0358 | 62 | 34273 of 1600000 |
| land-38km | 0.0000 | 1 | 2 of 1600000 |
| land-eye | 0.0000 | 1 | 7 of 1600000 |
| land-hover | 0.0000 | 1 | 25 of 1600000 |
| land-lowest | 0.0000 | 1 | 2 of 1600000 |
| orbit-150km | 0.0016 | 29 | 1357 of 1600000 |

| view | mean ms before | after | opaque GPU ms before | after |
|---|---|---|---|---|
| globe | 3.13 | 3.07 | 0.56 | 0.55 |
| orbit-150km | 3.30 | 3.17 | 1.24 | 1.24 |
| land-38km | 3.52 | 3.24 | 1.73 | 1.75 |
| land-lowest | 3.53 | 3.26 | 1.78 | 1.79 |
| forest-38km | 4.44 | 4.40 | 3.74 | 3.72 |
| land-hover | 5.06 | 5.01 | 4.27 | 4.17 |
| land-eye | 7.31 | 7.49 | 6.54 | 6.73 |

Triangle counts identical per view. Differences in time are within run-to-run
noise for single fast-profile runs; no release numbers taken.

## Checks

fast-build clean (no app warnings), lint passes (only pre-existing warnings in
the `sim` example plate_soup), `test --profile fast -p app --features dev`:
129 passed, 1 ignored. No non-app crate touched, so no ftest-all.

## For item 2 (the simulation's patch)

- Nothing in the app uses `sim::patch` any more (the build passes without
  patchview/patchtex). `ground.rs`/`landforms.rs` `setting_at` is sim-side.
- `docs/layer1-plan.md` K9 wants a grep test for no `patch::`, `patchview`,
  `patch_relief`: the app part now holds; add the test with item 2.
- Decide whether the bench's dead `patch*` output fields go (see below).

## Decisions for review

- **Bench output keeps its patch fields** (always none) so old lines compare.
  Reverse: drop them in `dev/bench/runner.rs` and the two columns in
  `scripts/bench-frame.ps1`.
- **Demo scripts lost their `focus` step** (coast demo, the long demo at 62 s);
  they now just shoot without a patch. Reverse: git (05226e9).
- **Dead patch-only helpers removed** (`shore::is_land` with its test,
  `vertex_noise`, `surface`, `AsyncJob::clear`) rather than kept with
  `allow(dead_code)`. Git keeps them.

## Globe and orbit differences: noise (coordinator)

Master 9b19e3b rendered twice with the same world and views differs from
itself more than this branch differs from master: globe 88,047 pixels
changed (max 122), orbit-150km 3,035 (max 64), forest-38km 5,927 (max 6).
So the differences in the table above are run-to-run, not the removal.
