# planetsim

A planet-scale god game in the spirit of SimEarth. Plates, climate, rivers and
life run as a physical simulation on a geodesic globe; you turn the knobs and
watch what happens over millions of years. Design notes are in
[DESIGN.md](DESIGN.md).

## Build and run

Needs a Rust toolchain (edition 2024) and a GPU with Vulkan, DX12 or Metal.

```sh
cargo run --release -p app              # default planet: level 6, seed 1
cargo run --release -p app -- 7 42      # level 7, seed 42
```

Or build once and run the binary directly:

```sh
cargo build --release -p app
target/release/app [LEVEL] [SEED]
target/release/app --scenario scenarios/test     # build a scenario folder
target/release/app --load saves/quick.psnap      # continue a save
target/release/app --help                        # usage
```

Shaders and fonts are compiled into the binary, so it runs from any folder.

While working on the code, use the `fast` build instead. It is optimised
like release but rebuilds in a fraction of the time (no LTO, parallel
codegen, incremental, Bevy linked as a DLL):

```sh
cargo fast                 # = cargo run --profile fast -p app --features dev
cargo fast -- 7 42
cargo fast-build           # build only
```

Start it through cargo: `target/fast/app.exe` needs Bevy's DLLs, which
`cargo run` puts on the path. Use `--release` for anything you share or
compare across machines; replays are only exact on the same build.

To keep a build to play, run `pwsh scripts/play.ps1 -Run`. It builds
release, copies the exe to `play/planetsim-<commit>.exe` (the last 8 are
kept) and starts it. To set up a new git worktree, use
`pwsh scripts/new-worktree.ps1`, which seeds its `fast` build folder from
an existing one, so the first build takes about a minute instead of
several.

Each checkout's intermediate build files live in its own folder under
`D:\cargo-build` (set in the user-level `~/.cargo/config.toml`), and D: is
small. `pwsh scripts/cache-check.ps1` lists the folders with their size,
last write and owning worktree; `-Prune` deletes orphaned, then least
recently used, folders while D: has less than 10 GB free (`-WhatIf`
previews). `play.ps1` and `new-worktree.ps1` run it first. To also run it
hourly, run this once (a task for your user only; no admin needed):

```
schtasks /Create /SC HOURLY /TN "planetsim cache-check" /TR "pwsh -NoProfile -WindowStyle Hidden -File C:\Users\bzbb4\planetsim\scripts\cache-check.ps1 -Prune -Quiet"
```

| Argument | Default | Meaning |
|----------|---------|---------|
| `LEVEL`  | 6       | Mesh subdivision level. Cells = 10·4^LEVEL + 2 (level 6 is about 41k cells). Each step up costs roughly 4× as much. |
| `SEED`   | 1       | World seed. The same level and seed always give the same planet, on any platform. |
| `--scenario DIR` | | Build a scenario folder (`scenarios/<name>/`). Make a test one with `cargo run --release -p sim --example scenario -- export scenarios/test 6 1 2`. |
| `--load FILE` | | Continue a `.psnap` save. |
| `--companion [PORT]` | off (`7373`) | Start the localhost HTTP/JSON companion window server (`PLANETSIM_COMPANION=1\|PORT`). |

Saves and scenarios carry their own mesh level, which overrides `LEVEL`.

To pick a level for your machine, run
`cargo run --release -p sim --example bench`.

## Controls

Press **H** in the window to show or hide the key list. Every key lives in
one table, `app/assets/controls.toml` (with the camera's feel: look
sensitivity, inverted y, move speed); change a key there and the game, the
help bar and the menus follow. The keys below are key *positions*: the
movement keys W A R S sit where W A S D do on a Colemak keyboard. On
QWERTY, set them to `KeyW KeyA KeyS KeyD` in the table (and give day/night
another key; the table refuses a key bound twice).

The tables below are generated from that file (a test checks them).

**Camera**

<!-- keys: camera -->
| Key | Action |
|-----|--------|
| left drag | rotate the globe; near the ground, look around |
| middle drag | look around from where you are, at any height |
| scroll | zoom |
| W | move forward |
| A | move left |
| R | move back |
| S | move right |
| PgUp | climb |
| PgDn | descend |
| Z / Home | home view (north up) |
| O | spin the globe |
| C | fly to the inspected place |
| Ctrl+1 | fly to view 1 (Shift: store this view) |
| Ctrl+2 | fly to view 2 (Shift: store this view) |
| Ctrl+3 | fly to view 3 (Shift: store this view) |
| Ctrl+4 | fly to view 4 (Shift: store this view) |
| Ctrl+Q | roll left |
| Ctrl+F | roll right |
| V | walk at eye height (1.7 m) |
| N | crouch (0.4 m) |
<!-- end keys -->

**View**

<!-- keys: view -->
| Key | Action |
|-----|--------|
| 1 | terrain layer |
| 2 | rain layer |
| 3 | temperature layer |
| 4 | plates layer |
| 5 | fertility layer |
| 6 | life layer |
| 7 | coast layer |
| M | flat map (Shift: relief) |
| - | less relief |
| = | more relief |
| D | day and night |
| F | wind, then ocean currents |
| T | contour lines over the layer |
| L | animals |
| B | sim-space inspector: quadtree leaves, samples, seams (Shift: with LoD tiles) |
| F11 | fullscreen |
| Alt+M | mute audio |
<!-- end keys -->

**Time** (the game starts at 1 Myr per second)

<!-- keys: time -->
| Key | Action |
|-----|--------|
| space | pause |
| [ | slower |
| ] | faster |
<!-- end keys -->

**Planet** (each knob key raises the knob)

<!-- keys: planet -->
| Key | Action |
|-----|--------|
| menu | day length (Shift lowers) |
| menu | CO2 (Shift lowers) |
| menu | axial tilt (Shift lowers) |
| menu | sunlight (Shift lowers) |
| menu | plume rate (Shift lowers) |
| menu | ocean water (Shift lowers) |
| menu | bombardment (Shift lowers) |
| menu | mantle vigour (Shift lowers) |
| menu | nitrogen, air pressure (Shift lowers) |
| K | knobs panel |
<!-- end keys -->

**The player's hand**

The tools act at the cursor, and each use costs credits. The planet pays
credits as it lives: more for a lush, varied biosphere, plus a one-off
bonus for each milestone. The time bar shows your credits, and the tool
panel shows the current tool and its price. Prices and income are rules
in `rules/*.luau`; edit and save one, and the game reloads it. Fire is
refused in thin air.

<!-- keys: hand -->
| Key | Action |
|-----|--------|
| click | inspect a place: its ground, climate and the life there |
| right click | use the tool shown in the tool panel |
| I | impact at the cursor (Shift: a comet) |
| Y | meteor shower at the cursor |
| U | raise ground, held (Shift lowers) |
| G | hotspot plume at the cursor |
| X | cull life, held |
| E | set land alight |
| J | carry life (Shift drops) |
| , | smaller brush |
| . | larger brush |
| Q | tool on right-click (Shift: back) |
<!-- end keys -->

**Panels**

<!-- keys: panels -->
| Key | Action |
|-----|--------|
| menu | show closed panels |
| menu | reset window layout |
| Tab | tree of life: rows, clades, off (Shift: off) |
| / | search the field guide |
| Esc | close the dialog, page or panel |
| H | show or hide this help |
<!-- end keys -->

**Saves and scenarios**

<!-- keys: files -->
| Key | Action |
|-----|--------|
| F3 | scenario menu |
| menu | save scenario… |
| F5 | quick save (Shift: a new named save) |
| F9 | quick load (press twice) |
| menu | restart this seed, same knobs |
| menu | a new planet with the same knobs |
| menu | open a scenario or save |
<!-- end keys -->

Quick save writes `saves/quick.psnap`; Shift+F5 writes a new named save,
`saves/<seed>-<Myr>.psnap`. Quick load needs a second press within 1.5 s.

No single key throws the world away. Opening a scenario or save, Restart
(this seed, same knobs) and New seed all ask "Discard the current world?"
first, with Save first, Discard and Cancel. The FILES buttons (bottom
left) are *Save scenario…*, which writes `scenarios/<name>/` with a name
and description you give, and *Scenarios… (F3)*. A saved scenario opens
exactly as it was on the same build, and from its maps (with new life) on
later ones. Choosing a starting biosphere means choosing a scenario:
`generated-lifeless`, `generated-primordial`, `generated-modern` or an
Earth map.

Notices (saved, loaded, a scenario's settling report, errors) appear under
the time bar.

**Field guide**

Click a place on the globe (without dragging) to see what lives there, then
click a species to open its field-guide page. It's a linked encyclopedia:

- names of other species, taxa, traits and descriptive words are coloured
  links; hover for a definition, click to open its page;
- the header opens the indexes (contents, species with plate thumbnails,
  taxa, traits, glossary, fossils); ‹ back and forward › also work with the
  mouse's side buttons;
- § links under the title jump to each section of a page;
- a page is a snapshot: it says when it was written, and ↻ refresh rewrites
  it from the world now;
- "show range" rings where a living species lives on the globe;
- `/` searches by name or meaning; Enter opens the top hit, Esc cancels;
- species named in the event log and on milestone chips open their pages.

Esc or × closes it.

**Windows**

Every panel is a window. Drag one by its title (it snaps to the edges of
others) and it stays there, also after a restart; double-click the title
to send it home. Windows never overlap: the one you opened or touched last
gets its place, the rest move aside, and when the screen is too small for
everything a window rolls up to its title (click the title to unroll it).

**Close up**

Zoom in toward the ground and the terrain gains detail as you descend.
Below about 380 km up, rings of finer ground follow the camera, adding
relief the simulation's cells are too coarse to carry. Below about 95 km,
hold still for a moment and a *focus patch* starts: a 51 km square of
ground at the screen centre, simulated at 200 m. Rivers carve it, carry
sediment and drop it, rock weathers into soil, sand drifts, and plants
follow water and soil. The tool panel shows its progress ("local landscape
(mountain belt) 0.5 Myr"). It is drawn as part of the ground around it, so
only what it shapes stands out. Relief is drawn taller than true scale, by the same amount at every
height (3× to start, `app/assets/relief.toml`); - and = change it and the
altimeter shows it. Without day and night the sun sits low close up.

## The screen

Where windows sit until you move them:

- **Top:** time, speed, layer and seed; the milestone strip; notices below it.
- **Left:** planet vitals (climate, sea, air, carbon), forecast fans, and the
  knobs panel (K).
- **Right:** life (lineages, biomass, gases, most abundant), the event log,
  and the place you clicked.
- **Centre:** the field guide.
- **Bottom:** key help and the layer legend; the tool panel at the left, the
  tree of life (Tab) at the right.

## Files it writes

- `saves/*.psnap`: saves (F5). They load and continue identically on any
  platform.
- `saves/windows.txt`: where you moved windows to, one line per window
  (`planet R 30 B 200`: 30 px from the right edge, 200 px from the bottom).
  Delete it to restore the default layout.
- `out/viewer.jsonl`: one JSON line per second of frame times, simulation
  pace and planet vitals, plus life events. Useful for debugging; `tail` it.
  The path is fixed to this repo at build time.

`PLANETSIM_WINDOW=2560x1440` opens the window at that size (default
1280×720). `PLANETSIM_NOVSYNC=1` renders without vsync, for profiling. `PLANETSIM_FPS=N`
caps the frame rate at N (default none: vsync paces frames to the screen).
`PLANETSIM_UNFOCUSED_FPS=N` sets the frame rate while the window is in the
background (default 30); `full` keeps the full rate, as the frame bench does.

For checking the close-up view:

| Variable | Effect |
|----------|--------|
| `PLANETSIM_DEMO=focus` | zoom to the highest land, cut a focus patch and save screenshots to `out/demo-*.png` (`=1` tries every tool instead) |
| `PLANETSIM_DEMO_SITE=tropics` | with the demo: the highest land near the equator, mostly below the snow |
| `PLANETSIM_DEMO=descend` | screenshots of the most rugged land at a ladder of heights, 250 km down to 25 km, to compare the close-up look |
| `PLANETSIM_DEMO=fire` | screenshots of wildfires and their night glow |
| `PLANETSIM_BENCH=1` | walk fixed land and sea views, logging frame and GPU pass times to `out/bench.jsonl` (`docs/bench-frame.md`; not yet run) |
| `PLANETSIM_PATCH_DUMP=1` | save the patch's baked textures to `out/patch-*.png` |
| `PLANETSIM_PATCH_OLD=1` | draw the focus patch with its old separate material, for comparison |
| `PLANETSIM_NO_NEAR=1` | no near-field rings |

## Headless tools

The simulation crate runs without a window. Each example documents its
arguments at the top of its file in [crates/sim/examples/](crates/sim/examples/):

| Example | What it does |
|---------|--------------|
| `bench` | picks a mesh level for this machine |
| `erode` | coupled run that exports terrain, rain, temperature and plate maps to `out/` |
| `life` | runs evolution and prints the event log and top lineages |
| `forecast` | times a forecast ensemble |
| `compare` | compares land hypsometry across seeds against Earth's |
| `scenario` | exports or loads a scenario folder |
| `earth_import` | builds the "Earth today" scenario from ETOPO 2022 |
| `canyon` | prototype: a canyon cut into layered rock on a local 100 m grid; writes views and cross-sections to `out/` |
| `ground` | the ground composition per cell (minerals, regolith) and a map of its colour, to `out/ground/` |
| `layers` | renders every map layer, the globe's cell colours and all legends, to check that palette changes are intended |

Content that isn't code lives in data files, read when the game starts:
`crates/sim/data/` holds the palettes, name parts, epithets, milestones,
starting biospheres, rocks and adjectives (see its README), and
`app/assets/theme.toml` holds the app's colours. In dev builds (`cargo
fast`), saving `palette.toml` or `theme.toml` recolours the running app.

```sh
cargo run --release -p sim --example life -- 6 1 500
cargo test -p sim
```
