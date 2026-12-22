# 2026-12-21 plants-forms: 3D plant forms, lineage orders, tint, marks and baked AO

## Goal
Roadmap step 10, [`docs/plants-3d-plan.md`](../docs/plants-3d-plan.md) steps 3 and 4, plus the crate check beforehand.

## Crate evaluation
- **`bevy_flora`** (MIT/Apache-2.0, Bevy 0.20): best external Bevy match (`default-features = false`, `generate_skeleton`, deterministic seeds), but pulls in `bevy` so it cannot live in Bevy-free `sim-detail`, and targets Earth-style stylized trees rather than `roles.toml` `[[figure]]` blocks and tight triangle caps.
- **`bagobor/verdant`**: Bevy app/generator (viewer + wind shader + `.glb` export), not a headless crates.io library (`verdant` on crates.io is tree-sitter).
- **`bevy_procedural_tree`** (0.4.0): targets Bevy 0.19 (behind our 0.20).
- **`lindenmayer` / `lsystem`**: string-rewriting grammars only, no 3D mesh builder.
- **Choice**: extend plain-Rust `sim-detail/src/figure_mesh.rs` with zero new dependencies.

## Commits on `plants-forms`
- `de6d883`: `plants: add stalk, crown, and blob blocks with LOD0/LOD1 to figure_mesh`
- `7a50acb`: `plants: scatter canopy trees, shrubs, and cushions with LOD0/LOD1 and bark colouring`
- `0bbdef5`: `plants: drive 3D plant forms from lineage orders and habitus`
- `5f01c1e`: `plants: step 4 lineage tint, trait marks and baked vertex AO`

## Verification
- `sim-detail`: 28 passed + 2 doc-tests.
- `sim-lore --lib`: 14 passed.
- `app --features dev -- plants`: 7 passed.
- `fast-build`: OK, 0 warnings.

## Decisions for review
1. **Plain-Rust `figure_mesh.rs` vs `bevy_flora` / `bagobor/verdant`.**
   - *Choice:* extend `sim-detail/src/figure_mesh.rs` with zero new crates.
   - *Why:* keeps `sim-detail` Bevy-free, fits `roles.toml` `[[figure]]` blocks directly, and honours tight triangle caps and deterministic seeds.
   - *Reverse:* introduce a Bevy-side generator crate (such as `bevy_flora` with `default-features = false`) for trees/shrubs and keep `sim-detail` data-only.
2. **Layer/height-to-form mapping.**
   - *Choice:* `Layer::Canopy` >= 3 m -> `Canopy`, < 3 m -> `Shrub`; `Layer::Ground` >= 1 m -> `Shrub`, `blade < 0.3 && height <= 0.4` -> `Carpet`, else `Herb`; `Layer::Climber` -> `Herb`; `Layer::Crust` -> `None`.
   - *Why:* cleanly separates the existing 3D forms using the sim's own layer, blade, and height values without adding new taxonomy.
   - *Reverse:* adjust the thresholds or mapping function where orders are mapped to forms.
3. **Bounded synchronous `OrderMeshCache`.**
   - *Choice:* `ORDER_VARIANTS = 4` and `MAX_CACHED_ORDER_MESHES = 256` built synchronously inside the existing time-sliced `Job` (`BUILD_SLICE_MS = 3.0`).
   - *Why:* avoids unbounded memory growth and main-thread stalls while reusing the existing scheduling slice.
   - *Reverse:* change the cache constants or move mesh generation to a dedicated async task.
4. **`lineage_tint = 0.6` default in `roles.toml` `[plants]`.**
   - *Choice:* linear blend `cover * (1 - t) + lineage * t` with `lineage_tint = 0.6`.
   - *Why:* preserves exact endpoints (`0.0` = pure cover tint, `1.0` = pure lineage tint) while letting lineage colour read clearly without clashing against ground cover.
   - *Reverse:* edit `lineage_tint` in `roles.toml` `[plants]`.
5. **Trait marks from `life.choose_body` + `life.marks_for`.**
   - *Choice:* drive `has_flowers`, `has_thorns`, and `has_needles` from `life.choose_body` + `life.marks_for`; cap LOD0 flowering herb blades at 15.
   - *Why:* keeps visual marks grounded in lineage traits while holding flowering herb tufts under 120 triangles.
   - *Reverse:* remove the LOD0 blade cap or raise the triangle budget for flowering herbs.
6. **Baked `FigureMesh::ao` replacing `Scatter::base_dark`.**
   - *Choice:* bake ambient occlusion into `FigureMesh::ao` and drop `Scatter::base_dark`.
   - *Why:* prevents double-darkening at plant bases now that AO is stored per vertex.
   - *Reverse:* restore `Scatter::base_dark` and remove the baked AO multiplier.

## Still open
- Live visual review / screenshots across seeds 1–3 at eye height and 100 m (not yet run).
- Step 5: matching far cover palette to `lineage_tint`, per-form thinning hand-over, and 4K frame-bench timing.
- Step 6: mats (humus/moss litter colours).
