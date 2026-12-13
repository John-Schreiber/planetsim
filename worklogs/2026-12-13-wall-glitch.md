# 2026-12-13 wall-glitch (missing CDLOD tiles on pool growth)

Branch `wall-glitch` fast-forwarded to `0.2` (`24a8332`). Brief: investigate and fix the glitch reported in `worklogs/2026-12-13-frame-time.md` ("Glitch the owner saw") where jumping straight from `globe` to `land-lowest` left mountains ending in a vertical wall and a flat surface with ruled tile edges.

## Root cause

In `app/src/render/tiles.rs`, `TileState` starts with `INITIAL_POOL = 384` pooled `TileMesh` entities spawned with `Visibility::Hidden`. When a view selected more than `pool_size` tiles (e.g. jumping straight from `globe` at 138 tiles to `land-lowest` at 553 tiles, or `land-lowest` to `sea-lowest` at 817 tiles):

1. `update_tiles` grew the pool by calling `spawn_tile_entity`, which issued deferred `commands.spawn((..., Visibility::Hidden))` for slots `old_pool_size..count`.
2. In the same system run, `update_tiles` updated `Visibility` over the `tile_entities` query (which did not yet contain the deferred entities) and set `state.last_active = count`.
3. On subsequent frames while the camera stayed still, `count == state.last_active` and `changed == false`, so the visibility sync loop did not re-run. Slots `old_pool_size..count` remained `Visibility::Hidden` indefinitely.

This matched `frame-time`'s `out/bench.jsonl` stock run (`ft-stock`) to the triangle:
- `land-lowest`: `tiles = 553`, `globe_tris = 786,432` = `384 * 2048` (169 tiles missing).
- `sea-lowest`: `tiles = 817`, `globe_tris = 1,132,544` = `553 * 2048` (264 tiles missing).

## Fix

- Updated `spawn_tile_entity` in `app/src/render/tiles.rs` to accept an explicit `visibility: Visibility`: `setup` still spawns the initial pool as `Visibility::Hidden`, while pool growth during `update_tiles` spawns newly needed slots directly with `Visibility::Inherited` so they render on the very same frame once `Update` commands flush before `PostUpdate` visibility propagation.
- Extracted `sync_tile_pool` and added ECS regression test `render::tiles::tests::pool_growth_makes_new_tiles_visible_immediately` exercising `globe` (138) → `land-lowest` (553) → still `land-lowest` (`changed = false`) → `sea-lowest` (817) → `globe` (138) through a real Bevy `Schedule`.

## Verification

- `cargo test --profile fast -p app --features dev`: 79 passed, 0 failed (including `pool_growth_makes_new_tiles_visible_immediately`).
- `cargo lint`: passed, 0 new warnings.
- Visual check (`PLANETSIM_BENCH=wall-glitch-fix`, `PLANETSIM_BENCH_VIEWS=globe,land-lowest,sea-lowest`, `PLANETSIM_WINDOW=3840x2160`, `PLANETSIM_RUN="wall-glitch visual verify"`, L6 seed 1):
  - `globe`: 138 tiles, `282,624` globe tris (`138 * 2048`).
  - `land-lowest`: 526 tiles, `1,077,248` globe tris (`526 * 2048`) — continuous horizon, no missing tiles or vertical wall.
  - `sea-lowest`: 640 tiles, `1,310,720` globe tris (`640 * 2048`).
- `PLANETSIM_DEMO=1` (`PLANETSIM_RUN="wall-glitch demo check"`): exits 0.

## Decisions for review

- **Keep `INITIAL_POOL = 384` and spawn grown slots directly as `Visibility::Inherited`** rather than raising `INITIAL_POOL` to mask the bug. Raising the initial pool would still fail whenever a view exceeded the new constant; spawning grown slots visible fixes the deferred-command invariant for any tile count with zero wasted entities in globe view. Reverse: trivial edit in `app/src/render/tiles.rs`.
