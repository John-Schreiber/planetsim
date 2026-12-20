# Cleanup review, 2026-12-20

Branch `cleanup-review`, from master `01028bc`. Read-only: scripts over
`git ls-files` and `git log`; no builds, tests or measurements. Result:
`docs/cleanup-review.md`. Numbers in brackets are that document's rows.

Method limits: counts come from regular expressions, not the compiler.
Module graphs count `crate::x` paths, cut each file at its first
`#[cfg(test)]`, and miss `super::` paths.

## Modules

- Commits since 2026-12-12 (165 with code): `world/mod.rs` 33, `tiles.rs` 28,
  `globe.wgsl` 24, `config.rs` 19, `effects.rs` 18, `demo.rs` 17,
  `world/gen.rs` 17, `snapshot.rs` 17, `camera.rs` 16, `shader_defs.rs` 14.
- Changed together: `world/gen.rs` + `world/mod.rs` 17 of 17; `snapshot.rs` +
  `world/mod.rs` 13 of 17; `globe.wgsl` + `shader_defs.rs` 12 of 14;
  `relief.toml` + `camera.rs` 9 of 10, so the camera file changes for looks.
- `world/mod.rs` (2,173 lines): `GenParams`, `Params`, timings, the `World`
  struct (52 fields, 28 `pub`), `step_with` (lines 979-1444), `update_regolith`
  (1445-1811), the water and carbon cycles, fertility and the digest.
- `effects.rs` (925): shader assembly, about 450 lines of shader tests
  (113 on), the atmosphere, and the globe material and its uniform.
- `tiles.rs` (1,733): graphics settings (71-103), cube maths in Rust and WGSL
  (153-340), tile selection (480-735), the material (736-810), the pool and
  update (815-1160), tests (1162 on).
- `camera.rs` (902): floating origin, orbit, look settings (124-195), day and
  night (709-770).

## Module loops in `sim`

- 11 modules: columns, crust, fields, ground, knobs, landforms, patch, refine,
  signals, tectonics, world.
- 7 modules: biospheres, bodies, evolution, milestones, names, realms, traits.
- Two-way pairs (uses each way): evolution/traits 11/5, evolution/names 4/8,
  evolution/realms 15/1, landforms/patch 2/5, refine/world 3/4, columns/world
  1/7, columns/tectonics 1/3, crust/world 1/3, ground/world 1/4, names/traits
  3/1, bodies/traits 2/1, and 1/1 for biospheres/evolution, knobs/world,
  signals/world.
- App: dev, input, render, sim_bridge and ui form one loop. Largest pairs:
  input/ui 16/79, input/render 8/43, sim_bridge/ui 16/38, dev/render 33/5.

## What the app uses from `sim`

References (files): render 20 (8), geom 19 (7), World 14 (10), knobs 10 (3),
rng 9 (5), patch 9 (2), scenario 8 (3), snapshot 8 (4), Params 8 (7),
evolution 8 (5), grid 7 (5), palette 6 (4), noise 5 (4), ground 5 (2), world 4
(2), milestones 2, changes 2, and one each of detail, traits, bodies, Stats,
units. geom, rng, palette, noise, units and detail are re-exports
(`crates/sim/src/lib.rs:4-5`): 41 uses.

`World` fields read directly (approximate, matched by variable name): app 104
uses of 15 fields (params 31, space 18, life 15, time_yr 10), of which
`runner.rs` 60 and `patchview.rs` 21; sim-lore 63 (life 48); companion 39, all
in `query.rs` (life 27). `sim` has 823 public items and 1,617 public fields.

## Focus patch

- Off by default since `4be6c6f` (2026-12-13); the gate is `patchview.rs:556`.
- App: `patchview.rs` 991, `patchtex.rs` 262. Hooks: `globe_vertex.wesl`
  (bindings 83-140, use at 540 on), `tiles.rs` (736-860), `effects.rs`
  (`focus`, `patch_lod`), `shader_defs.rs` (rim constants), `globe.rs:216`
  (`delta_m_at`), `interact.rs:681`, `render/mod.rs:35,85`, `protocol.rs:73`,
  `runner.rs:230`, `demo.rs:825,875`, `bench/runner.rs:303,448`, `config.rs`,
  and `bench-frame.ps1:138-139`.
- `sim`: `faults` 454, `grid` 225, `karst` 350, `landscape/` 1,574, `shear`
  107, `mod` 32 = 2,742. Examples: canyon 335, landforms 186, patch_bench 41.
  Tests: `patch.rs` 432, and parts of `landforms.rs`.
- Users in `sim`: `ground.rs:12,134,167,332,411`, `landforms.rs:274,284` and
  `render/mod.rs:5`. Only `setting_at` (`landscape/mod.rs:230-244`) is the
  patch's own; `Composition`, `Grain`, `MaterialId`, `Setting` and
  `core_materials` are re-exported from `sim-detail`. The module comment
  "Nothing in the global simulation depends on it yet" is out of date.
- `landforms.rs` (365) is used only by the patch and by tests, though
  `setting_at` runs the other way. `docs/deprecated-review.md:313-323,519-523`
  wants `cell_faults` and karst kept as pure functions. `karst.rs` uses the
  patch's `Grid`, so keep its site rules and drop the grid part.
- The 1,900 lines to delete: `grid`, `landscape/`, `shear` and `mod` (1,938),
  less `setting_at`. What `karst` still needs of `grid` would lower it.
- Not checked: whether removing four texture bindings changes frame time.

## Traps

1. **Drawn against planet-centred positions** (`globe.wgsl`). `p`
   (`in.world_position`, line 592) and `cam_world` (602) are shifted by the
   floating origin; `g.camera.xyz` and `up` are planet-centred. "World" names
   the shifted ones. Line 1012 adds the origin back by hand, and 1134 mixes
   `g.camera` with `p - cam_world`, correctly. The guard
   (`effects.rs:290`) looks only for the text `length(p)`; `normalize(p)` or
   `dot(p, p)` would pass. Proposed: `drawn_pos`, `drawn_cam`, `planet_cam`,
   `planet_pos(drawn)`, and a test that lists the allowed uses of `drawn_pos`.
   Rust has `FloatingOrigin::to_drawn` and a test that scans gizmo code.
2. **One planet's radius as a constant.** `interact.rs:40` has
   `RADIUS_KM = 6371`, used at 268, 275, 294, 307 and 567 for brush, crater and
   plume sizes; the radius is a setting. `camera.rs:98` `MIN_ALTITUDE` is
   0.4 m over Earth's radius, used by the HUD at any radius. Not run.
3. **Metres or planet radii.** `effects.rs:922` folds both the exaggeration and
   the radius into `g.relief.x` ("radii per metre"). `globe.rs` has
   `surface_height_m_at` (real metres), `ground_height_radii` (67) and
   `limit_height_radii_at` (223): drawn heights, with no "drawn" in the name.
   Proposed: `_real_m`, `_drawn_radii`.
4. **The same number with different meanings.** 6000 is both the height code's
   span and `ROUGH_MAX_M` (`sim-detail/src/detail.rs:83`); `1e5` is a time step
   in years, a least radius in metres and pascals per bar. Never unify by
   value.
5. **Packed lanes by index.** Cell words are written `w[0]`-`w[14]`
   (`prep.rs:204-228`) and read `base + 1u`-`14u` (`globe_vertex.wesl:227-250`).
   Lanes are then read as `in.ground_d.y`, `in.life.z`. Scales are copied too:
   temperature `(t + 40) / 80` against `* 80 - 40` (`globe.wgsl:874`), wind
   `/ 50` against `* 50` (947).
6. **Axes.** The simulation has z up, Bevy y up. `util/math.rs:52-63` converts;
   `prep.rs:165` does it by hand. Both sides are plain vectors.

## Hand-synced copies left

| What | Where |
|---|---|
| 6000 m code span | `globe.rs:145`, `shore.rs:92`, `coast.wgsl:44`, `globe_vertex.wesl` (the `code` line), `globe.wgsl:754`, `globe.wgsl:912` (as 12000) |
| 100 km least radius (`max(1e5)`) | `camera.rs:109,116,340,543`, `tiles.rs:64`, `sim-detail/src/ctx.rs:50,185` |
| Cell word numbers and scales | Trap 5; only the count, `CELL_WORDS`, is shared |
| Relief 3.0 | `relief.toml` and `examples/rock_bands.rs:33` |
| FNV hash start value | `sim-core/src/rng.rs:55`, `world/mod.rs:1990`, `sim-lore/src/look.rs:146`, `sim-space` `fields.rs:776`, `particles.rs:443`, `space.rs:707`; more in tests and examples |
| Cube faces | `tiles.rs:241,253` and `sim_space::cube::FACES`; a test compares them (1234), so allowed |
| `struct Globe` | `shader_defs.rs` and `GlobeUniform`; a test compares them (`effects.rs:361`), so allowed |
| `.step(1e5)` | 39 calls; most are tests and examples. `DT` is defined in three more |

## Settings

`ReliefConfig` (`camera.rs:127`) also holds snow, sheen, plant muting and sea
ice. Read by `shader_defs.rs:153,169,196,211`, `prep.rs:322`, `runner.rs:367`,
`globe.rs:498`, `input/mod.rs:159`, `main.rs:56` and `demo.rs:720`.
`graphics.toml` loads in `tiles.rs:71-103`.

## Libraries and dependencies

- `rayon` in `sim-core/Cargo.toml:11` has no use in that crate's code. Every
  other listed dependency is named in its crate.
- Both `png` (companion) and `image` (examples) are used; `image` is only a dev
  dependency, so nothing to gain.
- Own code a library could replace: FNV (about 10 lines a copy; one shared
  function beats a dependency), `rng.rs` 61, `noise.rs` 96, `dmath.rs` 154 over
  `libm`, `geom.rs` 93. Results are tied to the exact bits, so keep them.
- Not assessed: `raster.rs` 316, `ui/text_input.rs` 264, `audio/src/dsp.rs` 846
  (beside `fundsp`), `async_job.rs` 212. No library, licence or speed was
  looked up.

## Dead code and leftovers

- Named once in all Rust code: `surface_radius_at`, `crouch_altitude_radii`,
  `any_text_input_focused`, `srgb_to_linear_rgb`, `linear_to_srgb_rgb` (app);
  `publish_state` (companion); `eval_dir`, `avg_build_ms`, `try_of`
  (sim-detail); `capitalized`, `to_gpu` (sim-lore); `prolong_fields`,
  `exposed_bedrock_comp`, `chunk_for_tick`, `deformation_map`,
  `boundary_distance_grid_km`, `knob_files`, `is_additive` (sim). Doc comments
  mention some; `periodic_write` is a planned hook, so leave it. Let the
  compiler confirm each one.
- `PLANETSIM_NO_NEAR` appears only in a test in `config.rs:220`.
- `PLANETSIM_LEGACY_GLOBE`: `tiles.rs:995` draws the old mesh whenever the map
  is not fully the globe, so the mesh stays and only the switch can go.
- `LEGACY_LOW_ALTITUDE` is in use: it sets the "lowest" bench views.
- Unmerged branches: `rock-merge` (`columns.rs`, `tectonics/`; 273 lines) and
  `ui-rules` (25 files, old paths). `ice-opt`, `play-test` and
  `wip-docs-2026-12-18` are unmerged too, but not looked at.

## Not checked

- `docs.ps1` was not run, so the book build with the new page is untested.
- Frame, tick and build time effects of every change in the list.

## Decisions for review

- Recommended removing the focus patch before L1-4, against the roadmap's
  order, because it is off by default. To reverse: keep rows 1 and 2 at step 9.
- Put the page under "Status and handovers" in `SUMMARY.md`. Move the line to
  change it.
