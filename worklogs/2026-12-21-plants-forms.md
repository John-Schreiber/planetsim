# 2026-12-21 plants-forms: 3D plant forms, lineage orders, tint, marks, baked AO, hand-over and mats

## Goal
Roadmap step 10, [`docs/plants-3d-plan.md`](../docs/plants-3d-plan.md) steps 3–6, plus the crate check beforehand.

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
- `79f9710`: `docs: plants-forms worklog and roadmap step 10 status`
- `0af0407`: `docs: clean up roadmap status lines for plants-forms`
- `e61f856`: `plants: step 5 per-form ranges in roles.toml and lineage-tinted far cover`
- `5536d9f`: `plants: step 6 crust/mat cover tint and humus/moss litter colouring`

## Verification
- `sim-detail`: 28 passed + 2 doc-tests (unchanged in step 6).
- `sim-lore --lib`: 16 passed (`average_order_rgb_weights_by_share_and_handles_empty`, `crust_mats_tint_bare_early_land_without_spawning_3d_orders`).
- `app --features dev`: 138 passed, 0 failed, 1 ignored (including all 8 `plants` tests and shader/parity checks).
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
7. **Step 5 per-form ranges and premultiplied `plant_rgb` far-cover blend.**
   - *Choice:* add per-form range knobs in `roles.toml` `[plants]` and carry share-weighted linear `plant_rgb` plus validity weight in `CellField::plant_rgb` so `globe.wgsl` blends far cover using the same `PLANT_LINEAGE_TINT` (`lineage_tint = 0.6`).
   - *Why:* keeps near 3D plants and far ground cover consistent across the hand-over without darkening boundaries where orders stop.
   - *Reverse:* set `lineage_tint = 0.0` in `roles.toml` or revert `e61f856`.
8. **Step 6 `PlantOrders::mat_rgb` fallback for crust/mat orders.**
   - *Choice:* track `Layer::Crust` lineages separately in `PlantOrders::mat_rgb` (biomass-weighted average sRGB per region) and fall back to it in `average_rgb_for_cell` when a region has no 3D producer orders; keep `habitus_form` returning `None` for `Layer::Crust`.
   - *Why:* bare early-land worlds covered only by microbial mats/crusts get their own lineage-tinted ground cover without spawning 3D meshes.
   - *Reverse:* drop `mat_rgb` from `PlantOrders` and return `None` when `regions[r]` is empty.
9. **Step 6 subtle humus-and-moss tint in plant litter (`globe.wgsl`).**
   - *Choice:* modulate the ground floor under cover (weighted by `litter_w = litter_t * tw`) between warm dark brown-olive humus (`vec3(1.06, 0.95, 0.80)`) on drier/wooded ground and cooler muted green-olive moss (`vec3(0.88, 1.05, 0.86)`) on wet/low-cover ground, deepening in dark hollows of the baked litter texture (`1.0 - tex_b`).
   - *Why:* litter previously varied only in brightness; keying off `tw` leaves 10 km/orbit colours unchanged while adding colour variation up close, and preserves `PLANT_LINEAGE_TINT` and `muted(...)` checks.
   - *Reverse:* remove the `litter_w` / `litter_tint` block from `app/assets/shaders/globe.wgsl`.

## Still open
- Live visual review / screenshots across seeds 1–3 at eye height, 100 m, 1 km, and 10 km (including a bare early-land world for crust/mat tint and humus/moss litter).
- 4K frame-bench timing (plants on vs off across `land-eye`, `land-hover`, `forest-eye`, `forest-hover`).
- Live motion watch for wind (`sway_max`, pulses/judder, pause behaviour).
