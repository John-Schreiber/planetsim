# Worklog: 0e Step E1 — Materials and rock columns (`e1-materials-columns`)

Date: 2026-12-14
Branch: `e1-materials-columns` (branched from `0.2` at `173459d`)
Plan: `docs/port-plan-0d0e.md` (§4.1 Rock columns, §5 E1 checkpoint; 0c row 15; L1 #33–#35)

## Summary

Implemented 0e Step E1 without altering any existing simulation physics or `World::digest()` outputs:

1. **Permeability & interned `MaterialId` handles (`E1a`, `dff88a5`)**:
   - Added dimensionless drainage `permeability` (`0.0..=1.0`) to all 25 rock and sediment rows in `crates/sim/data/materials.toml`, validated at load by `MaterialsTable::load_in` and `planetsim-check`.
   - Removed the Rust `Rock` enum from `crates/sim-detail/src/geology.rs`; replaced with interned `MaterialId` handles (`MaterialId::of`, `MaterialId::props`, `MaterialId::label`, `MaterialId::name`) and `CoreMaterials` (`core_materials()`), looked up once at load from `materials.toml`.
   - Widened `Patch::surface`'s `Surface::material` from `u8` to `u16` (`REGOLITH_ID = 0xF000`, `SALT_ID = 0xF004`) so it indexes the full `MaterialsTable` handle space.
2. **`keep_top_m = 100 m` compaction (`E1b`, `e3477d2`)**:
   - Added optional `keep_top_m` to `crates/sim-space/data/shells.toml` (`100.0` on `rock`, L1 #33), validated in `ShellsConfig` (`ShellsConfig::spec`), and implemented in `Columns<L>::compact` (sparing `max(keep_top, layers covering keep_top_m)`, capped at `len - 2` so compaction always frees a slot when all layers are thin).
   - Added `Columns<RockLayer>::remap_materials` and `Particles::with_keep_top_m`.
3. **`strata.toml` initial column generator (`E1c`, `6c09785`)**:
   - Created `crates/sim/data/strata.toml` (data table H) with `[regions]`, named column `core:canyon` (replacing hardcoded `STRATA` — one source of truth), and 22 bottom-to-top `[[stratum]]` rules for oceanic, continental platform, orogen, volcanic, rift, basin-and-range, fold-thrust, and transform settings.
   - Added typed loader, cross-table validator against `MaterialsTable`, and deterministic Rust evaluator (`StrataTable::generate_particle`) in `crates/sim-detail/src/tables/strata.rs`, keyed by `(world_seed, plate, Voronoi province in plate rest frame)`.
   - Wired `strata.toml` into `planetsim-check` and documented its schema in `docs/data-schemas.md` (§2.13).
4. **Particle rock columns, bedding/joint orientation & `FORMAT 40` (`E1d`, `58c35fa`)**:
   - Sized `Tectonics::particles` columns from `shells.toml` (`cap = 24, keep_top = 4, keep_top_m = 100 m`) and added per-particle attributes `bedding_dip_rad`, `bedding_strike_rad`, `joint_strike_rad` (L1 #34).
   - Populated initial particle columns above the implicit basement (`thickness_m - sum(layers)`) at the end of `World::assemble` (`World::init_rock_columns`) using deterministic hashes independent of `world.rng`.
   - Bumped `sim::snapshot::FORMAT` `39 -> 40`; snapshots store `World::material_names` and `World::restore_materials` remaps `RockLayer::material` handles by name on load if `materials.toml` ordering/mods differ.
5. **`cargo ex column` (`E1e`, `ccb6ca5`)**:
   - Added `crates/sim/examples/column.rs` inspecting columns, bedding/joint orientations, material breakdown, columns RAM, and snapshot size/round-trip at 0 and 500 Myr.

## Verification & Checkpoint Results

### `World::digest()` parity & step time (`planetsim-check --run 5 --level 5 --seed 1`)
- Before E1 (`173459d`): `digest c16fb311226157d4 -> 359762aef69e7eae`, `18.8 ms/step`
- After E1 (`58c35fa`):  `digest c16fb311226157d4 -> 359762aef69e7eae`, `18.3 ms/step`
- Existing `World::digest()` fields are bit-for-bit identical; zero step-time regression (initial column generation runs once at `World::assemble`).

### `cargo ex column` output (level 6, seed 1, 0 -> 500 Myr)
```text
World::new(level=6, seed=1) in 0.16 s
=== 0 Myr (t = 0.0 Myr, 26250 leaves, 24576 particles, 24576 surface) ===
  shell config: cap = 24, keep_top = 4, keep_top_m = 100 m; max layers used = 7
  continental (6974): 6974 non-empty, mean 3.83 layers, cover 820 m, basement 37408 m, mean dip 9.0°
  oceanic     (17602): 12109 non-empty, mean 0.69 layers, cover 103 m, basement 6897 m, mean dip 1.6°
  columns RAM: 6.75 MB (589824 slots × 12 B); at 150k particles: 41.2 MB
  top materials: mudstone 33.8% interbeds 12.7% schist 10.5% massive_limestone 10.4% cross_sandstone 10.3% red_shale 7.5% cap_limestone 5.1% granite 5.1%
  sample platform (p#335, plate 2, total 35178 m, base 34428 m, dip 2.4°, strike 26°, joint 183°): cross_sandstone(198m) / evaporite(68m) / red_shale(173m) / massive_limestone(311m)
  sample orogen (p#9205, plate 11, total 42050 m, base 41316 m, dip 42.0°, strike 257°, joint 355°): schist(733m)
  sample oceanic (p#0, plate 2, total 7000 m, base 6787 m, dip 1.7°, strike 174°, joint 338°): mudstone(213m)
  snapshot 0myr: 23.31 MB raw, 6.52 MB deflated (.psnap), round-trip OK
Stepped 1000 ticks (500 Myr, dt=0.5 Myr) in 75.33 s (75.33 ms/step)
=== 500 Myr (t = 500.0 Myr, 26250 leaves, 39907 particles, 37230 surface) ===
  shell config: cap = 24, keep_top = 4, keep_top_m = 100 m; max layers used = 5
  continental (6709): 341 non-empty, mean 0.14 layers, cover 56 m, basement 46243 m, mean dip 1.5°
  oceanic     (30521): 0 non-empty, mean 0.00 layers, cover 0 m, basement 13046 m, mean dip 0.0°
  columns RAM: 10.96 MB (957768 slots × 12 B); at 150k particles: 41.2 MB
  top materials: schist 43.2% granite 22.8% tilted_sandstone 13.9% interbeds 6.2% cross_sandstone 5.2% mudstone 4.2% red_shale 3.7% massive_limestone 0.4%
  sample platform (p#14242, plate 18, total 55393 m, base 54636 m, dip 2.5°, strike 334°, joint 100°): cross_sandstone(204m) / red_shale(161m) / interbeds(244m) / mudstone(148m)
  sample orogen (p#14257, plate 18, total 46314 m, base 44538 m, dip 47.4°, strike 334°, joint 100°): granite(771m) / tilted_sandstone(332m) / schist(673m)
  snapshot end: 39.40 MB raw, 16.54 MB deflated (.psnap), round-trip OK
```

### Level-7 0 Myr columns & snapshot size (`cargo ex column -- 7 1 0`)
- Leaves: `105,000`, particles: `98,304` (`World::new` in `0.41 s`).
- Columns RAM: `27.00 MB` (`2,359,296` slots × `12 B`), projecting to `41.2 MB` at 150k particles (on the ~40 MB target).
- Snapshot size: `88.61 MB` raw, `23.55 MB` deflated (`.psnap`), round-trip OK.

### Checks
- `cargo ex canyon -- 128 2 1`: passed (`rim 528 m, river 128 m, depth 400 m`).
- `cargo ftest --test rocks`: 2/2 passed (colours ΔE < 8, roughness >= 0.5, permeability sanity).
- `cargo ftest --test snapshot`: 4/4 passed (including `particle_columns_round_trip_and_remap_materials_by_name`).
- `planetsim-check --data . --mods example`: 0 errors, 0 warnings (`materials.toml: 36 materials`, `strata.toml: 1 named columns, 22 stratum rules`).
- `cargo ftest-all`: all crates and test targets passed (0 failed).
- `cargo lint`: 0 new warnings across all workspace crates (`sim-detail` 0, `column.rs` 0).
- `cargo fast-build`: green.
- `cargo test --profile fast -p app --features dev`: 85/85 passed.
- `pwsh -File scripts/docs.ps1 -NoApi`: green.
- `PLANETSIM_DEMO=1` (`PLANETSIM_RUN="e1-materials-columns demo"`): exited 0.

## Decisions for review

1. **Permeability scale (`0.0..=1.0` dimensionless drainage index)**:
   - *Choice*: Added `permeability` to all `rock` and `sediment` rows in `materials.toml` on a `0.0..=1.0` dimensionless drainage scale (matching `solubility`), with impermeable crystalline/clay/till rocks near `0.03–0.08` (granite `0.05`, till `0.08`, shales `0.03–0.05`) and free-draining coarse sediments near `0.85–0.95` (outwash `0.95`, talus `0.95`, carbonate sand `0.85`).
   - *Why*: Directly fits §4.5 wetland drainage ("till and granite hold water, gravel drains") without needing log-scale hydraulic conductivity conversions.
   - *Reverse*: Replace values in `materials.toml` with log10(K) or m/s and relax the `0.0..=1.0` range check in `crates/sim-detail/src/tables/materials.rs`.
2. **Bedding dip, strike, and joint orientation stored as `Particles` attributes**:
   - *Choice*: Declared `bedding_dip_rad`, `bedding_strike_rad`, and `joint_strike_rad` as standard `Particles` attributes in `crates/sim/src/tectonics/particles.rs` (in radians, plate rest frame).
   - *Why*: Reuses `Particles`'s existing `insert`, `compact`, `permute`, and serde machinery with zero custom bookkeeping.
   - *Reverse*: Move to a compact `[f32; 3]` side vector on `Particles` if 12 B/particle RAM savings are needed later.
3. **`strata.toml` province key (Voronoi cell in plate rest frame)**:
   - *Choice*: Keyed stratigraphic province selection by `(world_seed, plate, 3D jittered Voronoi cell in plate rest frame)` at `regions.scale_km = 900 km`, with smooth per-particle thickness/dip variation from rest-frame `Noise` and a `max_cover_frac = 0.25` cap so the implicit basement always dominates.
   - *Why*: Produces coherent regional geology fixed in each plate's rest frame without cube-grid seams, and runs in ~15 ms at level 7 with zero impact on `world.rng` or `World::digest()`.
   - *Reverse*: Tune `scale_km` / `max_cover_frac` / `[[stratum]]` rows in `crates/sim/data/strata.toml` (data-only) or swap `rest_province_hash` in `crates/sim-detail/src/tables/strata.rs`.
4. **Compaction fallback when `keep_top_m` spans the whole column**:
   - *Choice*: `Columns::compact` spares `max(keep_top, layers covering keep_top_m)` capped at `len - 2` (never below `keep_top`).
   - *Why*: Prevents `push_top` from panicking out-of-bounds if a column fills with 24 thin (<4 m) layers whose total thickness is still `< 100 m`.
   - *Reverse*: Change the cap or merge strategy in `crates/sim-space/src/columns.rs`.
5. **Snapshot material-name remapping (`World::material_names`, `FORMAT 40`)**:
   - *Choice*: Store `material_names: Vec<String>` in `World` and remap `RockLayer::material` by name in `World::restore_materials` on load (fast-path no-op when names match; error only if a referenced material is missing).
   - *Why*: Keeps hot-path `RockLayer` at 12 bytes (`u16` handle) while ensuring saves remain portable across `materials.toml` row additions/reorders and mods.
   - *Reverse*: Store strings per layer or an external table in the snapshot header.
