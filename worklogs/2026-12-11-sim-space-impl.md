# 2026-12-11/12 sim-space-impl (step 0b: the crate, the loader, the inspector)

Branch `sim-space-impl` from `0.2`, worktree
`.claude/worktrees/sim-space-impl`, build folder seeded. `0.2` merged in
twice (data-schemas 0f991f0, then 7b0a1ce with the `.gitignore` fix).
Spec: `docs/sim-space.md`, its worklog `2026-12-11-sim-space.md`, and
`docs/data-schemas.md` (the drafted tables this wires to).

## What was done

- **`sim_core::data`** (new): `data_file!` embeds a table and knows its
  worktree folder; layers are embedded, then the dev override
  (`PLANETSIM_DATA`, else the build's own worktree; `dev-data` feature,
  on through the app's `dev`), then mods in `mods/mods.toml` load order in
  every build. Mod manifests and lists checked (ids, reserved names,
  dependency order). Every layer read is hashed (`data_hashes`). `Id`
  parsing and qualification, `ModPolicy` (`mod_policy.toml`).
- **`Kg`, `M3`** units with their `unit_of!` arms.
- **`crates/sim-space`** (new): `key`, `cube`, `tree`, `space`, `sample`,
  `fields`, `columns`, `particles`, `schedule`, `refine`, `config`,
  `isotropy`, as in the design (status and differences in
  `docs/sim-space.md` §15). 37 unit tests plus `tests/isotropy.rs` and
  `tests/repo_rules.rs`.
- **Data:** `crates/sim-space/data/space.toml` (jitter, kernel radius) and
  `shells.toml` (written here: data-schemas included it but the file
  wasn't in the merge). `.gitignore` unignores `crates/sim-space/data/`.
  Reads the sim's `schedule.toml`, `refinement.toml`, `fields.toml`,
  `mod_policy.toml` as drafted; no schema change was needed.
- **Chores (§15):** workspace member, `lint`/`docs` aliases and the build
  skill's crate lists, `clippy.toml` copy with a match test, grep test
  against new `include_str!` tables (allow list of today's 18 uses).
- **App:** `tiles.rs` test `faces_match_sim_space` (frames, warp, inverse,
  seams; the seam list is now one const shared by both tile tests). The
  inspector `render/spaceview.rs` with `app/assets/spaceview.toml`, action
  `space_view` (B; Shift: tiles) in `controls.toml` and the View menu,
  README key table regenerated. Frames carry plate ids and discharge per
  cell only while the inspector is on.
- **Docs:** `docs/sim-space.md` §15 (status, isotropy table, differences)
  and §16 (the inspector, how to open it); roadmap row.

## Measured

- **Isotropy** (`cargo run --profile fast -p sim-space --example
  isotropy`): steepest descent mean |error| 9.20° at jitter 0 → 4.28° at
  0.75 (minimum), 5.00° at 1. MFD 0.24° → 0.45° (max 1.30°) at 0.75 →
  0.89° at 1; spread ~9.2° throughout. Full table in sim-space.md §15.
  Jitter stays **0.75**.
- **Inspector build** (fast build, L6 world from `cargo fast`, background
  thread): 60–80k leaves (levels 6–9) in 145–280 ms per rebuild, every 2 s.
- **Inspector main-thread time** (logged per rebuild): 0.29–0.34 ms per
  frame mean, 0.43–0.55 ms worst, with tile outlines on (first frame
  0.85 ms).
- **Frame bench** (`scripts/bench-frame.ps1 -Fast -Views globe,limb
  -Repeat 2`, 3840×2089, min of 2 runs; mean / p99 ms):
  - off: globe 3.82 / 8.53, limb 5.52 / 9.49;
  - inspector on (`PLANETSIM_SPACEVIEW=1`, 3840×2160): globe 4.55 / 9.85,
    limb 6.38 / 11.38;
  - with tile outlines (`=tiles`, 3840×2160): globe 4.59 / 9.02, limb
    6.55 / 14.32.
  - So the inspector costs about 0.7–0.9 ms per frame at 4K (≈80k leaves
    of line gizmos, mostly GPU line drawing; ~0.3 ms of it main thread).
    The off run had a slightly shorter window (2089 vs 2160 rows), so the
    difference is a rough upper bound. Debug view only; off costs nothing.

## Open

- Published build and headless checker (replan "Build-free work"); the
  crate side of §12 exists.
- Migrating the 16 existing `include_str!` tables to the loader
  (data-schemas §3 and §7); patches and the table registry.
- Serde for `Space`, `FieldSet`, particles (0c's `FORMAT` bump);
  `sample_many`, `level_view`, gradient/disc stencils, the flux iterator.
- Stored-refinement budget by priority lives in the inspector for now; it
  belongs in sim-space or sim with 0d.
- Clippy on this toolchain warns in older files (camera, effects, hud,
  sim evolution/tectonics/coast); not touched here.

## Decisions for review

1. **Area quadrature: 3×3 Gauss–Legendre from level 10** instead of 2×2
   from 16: children then sum to their parent within 1e-14, which the
   intensive conservation test needs. *Reverse:* `space::node_area`.
2. **Jitter 0.75** from the sweep: least steepest-descent bias, MFD
   within 1.3°, the largest the kernel covers. *Reverse:* `space.toml`.
3. **`sample` reproduces constants to rounding,** not bit-exactly
   (Shepard). Exact would need a special case. *Reverse:* check for equal
   candidate values first.
4. **`coarsen` passes `(first_index, parent)`** like `refine` passes
   `(index, key)`. *Reverse:* drop the index.
5. **Singleton tables ignore mod layers** (`load_core_table`, with a
   printed note) until patches exist; row tables (fields, schedule `luau`
   rows, refinement criteria) take mod rows in the mod's namespace.
   *Reverse:* apply whole-file replacement for singletons.
6. **Mods folder:** `PLANETSIM_MODS`, else the worktree's `mods/` in dev
   builds, else `mods/` beside the exe. Bad mod lists warn and load no
   mods rather than stop the game. *Reverse:* `sim_core::data::roots`.
7. **`PLANETSIM_DATA` defaults to the build's own worktree in dev builds**
   (the design's "crate's data folder from `CARGO_MANIFEST_DIR`"), so a
   fast build reads edited data on restart. *Reverse:* embedded unless the
   variable is set.
8. **Data fields: `writable` on a private field without `grant` is an
   error** (it would do nothing). *Reverse:* allow it silently.
9. **Field ids:** the drafted rows (`soil_organic`, `salinity`) load as is;
   decision 8 of data-schemas (unit suffixes) is untouched, since no Rust
   field is declared yet.
10. **Inspector key B** (free, Colemak-neutral position); Shift+B adds
    tiles. *Reverse:* `controls.toml`.
11. **The inspector refines past the icosphere's resolution** (to level
    10 cap; data is ~level 7) using interpolated elevation, so refinement
    patterns are visible; deeper leaves show interpolation, not detail.
    *Reverse:* `spaceview.toml` `max_level = 7`.
12. **Shells:** ocean `keep_top = 1` (the mixed layer stays its own), air
    `keep_top = 0`, rock 24/4 as drafted. *Reverse:* `shells.toml`.
13. **Frame fields for the inspector** (`plate_cells`, `discharge_cells`)
    are filled only while it is on (an atomic flag), so they cost nothing
    otherwise. *Reverse:* remove with the inspector after 0c.
