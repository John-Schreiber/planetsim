# Handover: viewer motion, GPU path, life visuals, map (paused 2026-12-01)

> **Now (2026-12-05):** Archived: a handover from 2026-12-01. Interactivity, picking and the Luau host have since been built. Its leftovers are in the roadmap. See the [roadmap](roadmap.md) for order and open decisions.

Where the viewer and "life-centred play" work stands, and how to pick it
up. All of it is committed on `master` (commits `c235a15` … `e78a7a3`).

## Next: finish interactivity (the owner's choice)

Another session (`planetsim-24`) is building interactivity on branch
`interact` (worktree `.claude/worktrees/interact`):

- cursor picking in a new `app/src/pick.rs`: a `CursorHit` resource
  (`Option<Hit { dir_sim, cell }>`) and `pick::surface_under(...)`;
- aimed impacts with a shader flash;
- uplift and subsidence brushes (new `World` methods);
- `Command` enum additions.

Status as of its last message: picking is done on `interact` (commit
`c3caad4`, rebased on `74a6c70`, not yet merged).
`pick::surface_under(cursor, camera, cam_tf, globe, map_t) ->
Option<Hit { dir, bevy_dir, cell }>` handles both the globe and the flat
map, and `pick::CursorHit` updates every frame. The globe uniform gains
`impacts[8]`, `impact_info[8]`, `cursor` and `cursor_params` after
`cells`, in all three copies (see "GPU path" below). The fragment shader
calls `player_effects()` just before its return, after the night lights.
The meteor shower is on Y; M stays the map.

Check that branch's state first, merge or rebase it, then build on it:

1. **Click to inspect**: use `CursorHit` to show who lives at a place
   (the lineages in the life region under the cursor, with names and
   traits; `sim::evolution::Evolution::describe`, `region_of`). Phase 1's
   last item.
2. **Rules in Luau** (`crates/rules` is an empty stub; the owner chose to
   build the mlua host now rather than prototype in Rust): credits from
   biomass × diversity, discovery bonuses on new innovations, and the
   first actions on life (seed a lineage at a clicked spot, a mutation
   burst in a region, isolate a population), priced by DESIGN.md's cost
   ladder and previewed in the forecast fan.

## What was built this session

| Commit | What |
|--------|------|
| `c235a15`, `45d3eb6` | Smoother thread (`app/src/smooth.rs`): playback one plate-step period behind the sim, keyframes one period apart, minimum-jerk path between them. GPU path (below). |
| `2f61368` | Life and climate update every step. Game speed follows life (`life_pace`), and zooming in slows it. Knob names and units. |
| `389c41c` | Land is coloured by its plant lineages (forest, herbs, mats; pigment). |
| `dbaa1b0` | `scripts/play.ps1`: build release and keep a playable copy in `play/`. |
| `07510a9` | Render mesh 9× denser (1.5M vertices at level 6). |
| `ed39064` | Plankton blooms, forest canopy texture, night lights from tool users. |
| `74a6c70` | Flat map view (M): the globe unrolls into an equirectangular map. |
| `e78a7a3` | Animal specks up close (A). **Not yet seen on screen** (see below). |

### GPU path (shared with other sessions)

- The render mesh is static: each vertex's direction, its three sim cells
  with weights, and a longitude shift for the map's date-line split
  (`globe::static_mesh`).
- Per-cell keyframes are packed by `prep::pack_cells`, 9 words per cell:
  elevation, land-height gradient, colour and glow (unorm16), coast
  weights (unorm8×4), life (cover, canopy, bloom, lights), and one spare
  word. They sit in 5 slots of one storage buffer, uploaded once per
  keyframe.
- The vertex shader `app/assets/shaders/globe_vertex.wesl` (WESL, imports
  `bevy_pbr::render::*`) blends 3 cells × 4 keyframes with the
  minimum-jerk weights from the uniform.
- **The globe uniform is declared three times and must match exactly:**
  `effects::GlobeUniform`, `struct Globe` in `globe.wgsl`, and `struct
  Globe` in `globe_vertex.wesl`. Append new fields at the end of all
  three. `relief` holds x = relief scale, y = map blend, w = map copy
  offset; z is unused. As of `084655b` the last field is `focus` (xyz
  focus-patch centre, w half width in radians, 0 = none): the globe
  fragment shader discards inside that square and `app/src/patchview.rs`
  draws the close-up patch there. New fields go after `focus`.
- Per-vertex attributes cost real frame time: one extra 16 B channel used
  to cost 20–30 slow frames a second. Put new data per cell in the buffer.

## Unfinished in this area

- **Animal specks** (`app/src/fauna.rs`): build, lint and run at 60 fps,
  but they have never been seen on screen. Zoom below ~1,000 km on a
  world that has stepped a few Myr, then tune `SPECKS_PER_DENSITY`, the
  speeds and the sizes.
- **Close-up detail**: the next viewer step is a focus patch or LoD tiles
  plus blended surface materials. `planetsim-82` wrote the analysis in
  `docs/rendering-and-lod.md` and plans a canyon focus-patch tile that
  would reuse the per-cell buffer (ask it before changing the layout).
  At ~400 km, continental-shelf edges still show stair-stepped cell
  outlines.
- **Motion**: the owner accepted a slight "breathing" between the plate
  step and isostatic settling as good enough for now.
- **Phase 3** (advanced lifeforms): a body-size axis, endothermy, eyes,
  sociality, an intelligence chain beyond tool use. Not started.

## Working notes

- **Fast iteration**: `cargo fast` / `cargo fast-build` (`.cargo/config.toml`).
  Running `target/fast/app.exe` directly needs `target/fast/deps` and the
  toolchain `bin` on `PATH` (it is linked against Bevy's DLL).
- **Playing while building**: `pwsh scripts/play.ps1 [-Run]` copies each
  release build to `play/planetsim-<date-time>[-<name>].exe` (see `play/builds.txt` for commits).
- **Measuring**: `out/viewer.jsonl` has `fps`, `slow_frames` (frames over
  20 ms) and `step_ms`. Several instances may write to it; filter by the
  run's `{"start":true,"pid":N}` line. The owner notices rhythmic
  artifacts, so measure motion rather than eyeballing fps.
- **Screenshots** without disturbing the owner: start the app minimized
  and capture with Win32 `PrintWindow(h, hdc, 3)`. Don't bring test
  windows to the front; their input goes into them.
- **Environment switches**: `PLANETSIM_MAP=1` starts on the map,
  `PLANETSIM_FPS=N` caps frames (default 60), `PLANETSIM_NOVSYNC=1`.
- **Commit only your own files**: other sessions leave uncommitted work in
  the shared tree (build-speed files: `Cargo.*`, `.cargo/`, `scripts/*`,
  the README's fast-build section; and `DESIGN.md` edits).
