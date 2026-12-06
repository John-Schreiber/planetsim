# Companion second-screen window

> **Now (2026-12-06):** Built (`companion` merged to master). Serves the Encyclopedia & Field Guide (with PNG specimen plates), interactive SVG Clade Tree, live Telemetry & Planet console (SSE), and unit-aware Knobs editor over localhost HTTP/JSON. See [DESIGN 19](DESIGN.md#planned-fullscreen-4k-and-a-second-screen-2026-12-01) and the [roadmap](roadmap.md).

## Running it

Enable the local HTTP server (`127.0.0.1`, localhost-only) with either a CLI flag or an environment variable:

```sh
cargo fast -- --companion             # http://127.0.0.1:7373
cargo fast -- --companion 8080        # custom port
PLANETSIM_COMPANION=1 cargo fast      # default port 7373
PLANETSIM_COMPANION=8080 cargo fast   # custom port
```

Then open `http://127.0.0.1:7373` in a browser on a second monitor. In `dev` builds, `companion/` (`index.html`, `style.css`, `app.js`) is served directly from disk so edits hot-reload on browser refresh; release builds embed those files into the binary.

## Architecture

- **`crates/companion`** (`axum` + `tokio` + `serde_json` + `png`): isolated workspace crate owning the HTTP/JSON/PNG/SSE router, DTOs, and query builders.
- **`app/src/companion.rs` (`CompanionPlugin`)**: thin Bevy bridge running the server on its own runtime thread when enabled. All `sim::World` reads and knob writes execute on the simulation thread via `Command::Companion` (`tokio::sync::oneshot`), never touching `World` from HTTP threads. Live state ticks (~1 Hz) and globe selection updates push over `tokio::sync::watch` to SSE clients.

## API endpoints

| Endpoint | Purpose |
|---|---|
| `GET /`, `/style.css`, `/app.js` | Browser frontend |
| `GET /api/state` | Planet summary, climate/gases, biomass/species, credits, pause/speed, inspected place, selected topic, recent events |
| `GET /api/encyclopedia/index` | Browsable directory of living lineages, fossils, taxa, traits, milestones, and eras |
| `GET /api/encyclopedia/search?q=...` | Ranked search across `sim-lore` topics, milestones, and eras |
| `GET /api/encyclopedia/topic/<kind>/<id>` | Structured rich-text page (`title`, `subtitle`, `plate_url`, linked `sections`, hover `tip`s, gallery) |
| `GET /api/encyclopedia/plate/<lineage_id>.png` | Specimen plate rendered via `sim-lore::plate` and encoded as RGBA8 PNG |
| `GET /api/tree` | Clade tree nodes, eras, milestones, and events for the interactive SVG tree |
| `GET /api/knobs`, `POST /api/knobs` | Grouped `sim::knobs` catalog and unit-aware edits (`{ key, value }` or `{ key, text }`) |
| `POST /api/command` | `pause`, `resume`, `toggle_pause`, `speed`, `highlight_range`, `clear_range`, `focus_lineage`, `focus_place`, `select_topic` |
| `GET /api/events` | Server-Sent Events (`text/event-stream`) pushing `event: state` updates |
