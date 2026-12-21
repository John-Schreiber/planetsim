# 2026-12-20 cleanup-patch-sim: remove the focus patch from the simulation

Cleanup item 2 of docs/cleanup-review.md. Branch `cleanup-patch-sim` from master 1dd1cb7.

## What went

- `crates/sim/src/patch/`: `mod.rs`, `landscape/` (mod, hydrology, regolith; 1,574 lines),
  `shear.rs` (strike-slip proof, needed `Patch`).
- Examples `canyon`, `landforms`, `patch_bench` (all drove `Patch`); `tests/patch.rs`.
- From `tests/landforms.rs`, the four tests that built a `Patch`:
  `patch_karst_sinks_on_limestone_and_springs_below_it`, `patch_karst_needs_water`,
  `faulted_patch_from_a_world`, `strike_slip_offsets_a_trench` (and `karst_plateau`).
- README: the focus-patch paragraph and the `canyon` example row.

## What moved where, and why

- `patch/faults.rs` → `crates/sim/src/landforms/faults.rs`, `patch/karst.rs` →
  `landforms/karst.rs`, `patch/grid.rs` → `landforms/local_grid.rs`, as submodules of
  `landforms` (`landforms.rs` stays a file; Rust's non-mod-rs layout). Why there: both read
  `landforms`' regime and karst types and are its sub-cell half; `crate::landforms::faults`
  reads as what it is. `grid.rs` had to stay because `PatchKarst` routes on its `Grid`;
  renamed `local_grid` so it isn't confused with the global `crate::grid`. Rules unchanged:
  only imports and a module-doc note changed.
- `setting_at` → `crates/sim/src/ground.rs` (its main user); `landforms.rs` calls
  `crate::ground::setting_at`.
- Rock types (`Composition`, `Grain`, `Setting`, `core_materials`, `MaterialId`) are
  imported from `sim_detail::geology` / `sim_detail::tables` in `ground.rs`,
  `render/mod.rs`, `landforms.rs`, `tests/landforms.rs`, `tests/rocks.rs`.

## Guard test (K9)

`crates/sim/tests/no_patch.rs`: fails if `crates/sim/src/patch` or `app/src/patch` exists,
or if `patch::`, `mod patch;`, `mod patch {`, `patchview`, `patch_relief` or `FocusPatch`
appears in .rs/.wgsl/.wesl/.toml/.luau under sim src/examples/tests/data, `app/src` or
`app/assets`. `rock_patch_km` and the like pass.

## Same worlds

`cargo ex world_hash -- 5 <seed> 150 15`, master 1dd1cb7 vs branch: seed 1 and seed 2
identical at all 16 checkpoints (seed 1 at 150 Myr `2b2606642604305e`, seed 2
`fcff1413a74eeacd`). Running both seeds at once through the queue fails for the second
with "Access is denied (os error 5)" (both try to replace the example exe), so they ran
one after the other.

## Checks

- `fast-build` ok; `lint` no new warnings in touched files (pre-existing ones elsewhere).
- `ftest-all`: first run stopped at `sim --test pulse` (1 failed, under load); `pulse` alone
  passed (16.8 s); `ftest-all --no-fail-fast` then 373 passed, 0 failed.
- App tests (`test --profile fast -p app --features dev`): 130 passed, 1 ignored.
- Not run: `cargo docs` (intra-doc links in the moved modules unverified).

## Open

- Karst routing (`PatchKarst::routing`/`dissolve`) and `rock_solubility` lost their tests
  with the patch tests; a test on a bare `local_grid::Grid` plateau would restore them.
- `PatchFaults` and `patch_setting` in `landforms/faults.rs` now have no caller but tests
  (kept for L1-4 as the review asks).
- Many plan and history docs still mention the patch; left alone as history.

## Decisions for review

- **Bench output keeps its `patch`, `patch_n`, `patch_km`, `tris.patch_mesh` fields.**
  `scripts/bench-frame.ps1` would tolerate their absence (no StrictMode; a missing property
  is `$null`), but `patch_mesh` is slot 2 of the `[usize; 5]` triangle counts that
  `runner.rs` indexes in three places and `docs/bench-frame.md` documents; reworking that
  was out of this task's budget. Reverse: drop slot 2 in `triangles()` and its users in
  `app/src/dev/bench/runner.rs`, the two columns in `bench-frame.ps1`, and the doc rows.
- **Faults, karst and the local grid sit under `landforms/`** rather than at the crate top.
  Reverse: move the three files and fix `use` lines.
- **Patch-driven tests deleted, not rewritten** (listed above). Git keeps them.
