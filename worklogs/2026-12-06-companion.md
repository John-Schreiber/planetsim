# 2026-12-06: Second-Window Companion HTTP/JSON API + Web Frontend (DESIGN 19 / U2)

Branch `companion`. Built a localhost-only (`127.0.0.1`) HTTP/JSON/PNG/SSE companion server powered by `axum` + `tokio` in a dedicated workspace crate (`crates/companion`), wired cleanly into `app` via `CompanionPlugin`, with a multi-tab vanilla ES6 browser frontend (`companion/`).

## How to launch

```pwsh
# Default port 7373:
$env:PLANETSIM_COMPANION = "1"
pwsh -File scripts/cargo-queue.ps1 fast
# Open http://127.0.0.1:7373

# Or custom port via CLI / env:
pwsh -File scripts/cargo-queue.ps1 fast -- --companion 8080
# PLANETSIM_COMPANION=8080
```

When `PLANETSIM_COMPANION` is unset or `"0"` (and `--companion` is not passed), `CompanionPlugin` binds no socket and spawns no threads.

## Architecture & Crate Layout

- `crates/companion/` (added to workspace `Cargo.toml` and `.cargo/config.toml` `lint` alias):
  - `src/dto.rs`: typed JSON request/response DTOs (`StateDto`, `PageDto`, `SpanDto`, `SearchResponseDto`, `IndexDto`, `TreeDto`, `KnobsResponseDto`, `KnobUpdateReq/Res`, `CommandReq/Res`, `ApiError`).
  - `src/query.rs`: `CompanionQuery`, `CompanionReply`, `CompanionEffect`, `SimMeta`, `build_state_dto`, `execute_query` — pure simulation-thread execution against `sim::World` and `sim_lore`.
  - `src/routes.rs`: `axum::Router` serving static assets (`/`, `/style.css`, `/app.js` — read from `companion/` on disk in `dev` builds, embedded via `include_str!` otherwise) and all `/api/*` + SSE routes.
  - `src/lib.rs`: `CompanionConfig`, `CompanionServer`, `start_server`, `start_headless`.
  - `tests/api_integration.rs`: live TCP `127.0.0.1:0` integration test backed by a stepped headless `sim::World`.
- `app/src/companion.rs`: thin Bevy `CompanionPlugin` starting `CompanionServer` when configured and applying `SimMailbox` camera focus requests (`Orbit::flying = Some(view_of(...))`).
- `app/src/sim_bridge/`: `Command::Companion(CompanionRequest)` in `protocol.rs`, `SimMailbox` camera-focus & SSE-sender slots in `mailbox.rs`, and sim-thread query dispatch + ~1 Hz/dirty SSE broadcast in `runner.rs`.
- `app/src/util/config.rs` & `app/src/main.rs`: `PLANETSIM_COMPANION` env var and `--companion [PORT]` CLI flag parsing.
- `companion/{index.html,style.css,app.js}`: brass-and-mahogany campaign frame with laid-paper natural-science plates for the Encyclopedia & Clade Tree and recessed amber/phosphor minicomputer wells for Telemetry & Knobs.

## New Dependencies

- `crates/companion/Cargo.toml`: `axum = "0.8"`, `tokio = { version = "1", features = ["rt", "net", "sync", "time", "macros"] }`, `futures-util = "0.3"`, `serde = "1.0.229"`, `serde_json = "1.0.154"`, `png = "0.18.1"`. (`tokio`, `futures-util`, `serde_json`, `png` were already in `Cargo.lock`; `axum` 0.8.9 + `hyper`/`tower`/`http` were added cleanly without altering `bevy_dylib`.)

## API Contract

- `GET /` · `GET /style.css` · `GET /app.js` — browser frontend assets
- `GET /api/state` — planet summary, climate, gases, biomass, species counts, credits, pause/speed state, highlighted lineage, currently inspected place, selected viewer topic, recent events
- `GET /api/encyclopedia/index` — browsable directory (living lineages by class, extinct fossils, taxa, traits, milestones, eras)
- `GET /api/encyclopedia/search?q=<query>` — ranked hits across `sim_lore` (`Lineage`, `Taxon`, `Trait`, `Word`) plus milestones, eras, and index concepts
- `GET /api/encyclopedia/topic/<kind>/<id>` — rich-text page (`title`, `subtitle`, `plate_url`, `lineage_id`, `is_living`, `sections` with linked `spans` + hover `tip`s + `gallery`)
- `GET /api/encyclopedia/plate/<lineage_id>.png` — `sim_lore::plate` specimen engraving encoded as RGBA8 PNG (`Cache-Control: public, max-age=120`)
- `GET /api/tree` — phylogenetic tree nodes, eras, milestones, and events for interactive SVG rendering
- `GET /api/knobs` — all `sim::knobs::all_knobs()` grouped by category with current value, default, units, min/max, and doc
- `POST /api/knobs` — `{ "key", "value" }` or `{ "key", "text" }` validated via `Params::set_knob` / `set_knob_text`, returning `200` or structured `400` (`unknown_knob` / `out_of_range` / `invalid_units`)
- `POST /api/command` — `{ "action": "pause" | "resume" | "toggle_pause" | "speed" | "highlight_range" | "clear_range" | "focus_lineage" | "focus_place" | "select_topic", ... }`
- `GET /api/events` — SSE (`text/event-stream`) streaming `event: state` JSON ticks (~1 Hz and on state/selection changes)

## Verification

All checks run in `.claude/worktrees/companion` via `scripts/cargo-queue.ps1`:

- `test --profile fast -p app --features dev`: **52 passed**, 0 failed (including `util::config::tests::companion_port_parsing_variants`, `sim_bridge::mailbox::tests::mailbox_roundtrips_slots`).
- `-Brief fast-build`: exited 0 (`Finished fast profile [optimized] target(s) in 40.63s`).
- `-Brief lint`: exited 0 (**0 warnings** in `companion` and all touched `app` modules).
- `ftest-all`: exited 0 — `companion` (2 unit tests + `companion_http_api_end_to_end` integration test over live TCP `127.0.0.1:0`), `rules` (13 passed), `sim` (68 unit + all integration suites incl. `determinism`, `predictable_plates`, `snapshot`), `sim-core` (10 passed), `sim-lore` (12 unit + `encyclopedia` + `habitus`).

## Decisions for review

- **1. Dedicated `crates/companion` crate with `axum` + `tokio`**: Isolated HTTP/SSE/DTOs outside `app` so `axum` routes and headless `sim::World` tests compile and run fast without Bevy. Reverse: inline into `app/src/companion/`.
- **2. `Command::Companion` + `tokio::sync::oneshot` + `watch` channel**: Keeps all `sim::World` reads/writes strictly on the simulation thread without locks around `World`; `watch::Sender<Option<StateDto>>` pushes immediate selection/inspect updates and ~1 Hz ticks to SSE clients without dropping or lagging. Reverse: `runner.rs` and `crates/companion/src/routes.rs`.
- **3. `--companion [PORT]` positional disambiguation**: `--companion=PORT` accepts any `u16`; space-separated `--companion PORT` consumes `0` or `>= 10` as a port and leaves `1..=9` as positional `LEVEL` so `app --companion 6 1` still runs level 6, seed 1 on default port 7373. Reverse: `app/src/main.rs` `parse_args`.
- **4. `focus_lineage` targets peak-population region**: Focusing the 3D globe camera on a living species aims at its highest-density ecoregion (rather than raw global centroid, which cancels toward zero for cosmopolitan species) and pulls altitude to `min(target_altitude, 1.6)`. Reverse: `crates/companion/src/query.rs` `peak_lineage_dir` and `app/src/companion.rs` `apply_companion_camera_focus`.
- **5. Dev-mode disk reload for `companion/` assets**: `AppConfig` / `CompanionPlugin` passes `repo_dir("companion")` when `#[cfg(feature = "dev")]` so browser refreshes pick up HTML/CSS/JS edits immediately, while release builds serve embedded `include_str!` copies. Reverse: `app/src/companion.rs`.
