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

| Argument | Default | Meaning |
|----------|---------|---------|
| `LEVEL`  | 6       | Mesh subdivision level. Cells = 10·4^LEVEL + 2 (level 6 is about 41k cells). Each step up costs roughly 4× as much. |
| `SEED`   | 1       | World seed. The same level and seed always give the same planet, on any platform. |
| `--scenario DIR` | | Build a scenario folder (`scenarios/<name>/`). Make a test one with `cargo run --release -p sim --example scenario -- export scenarios/test 6 1 2`. |
| `--load FILE` | | Continue a `.psnap` save. |

Saves and scenarios carry their own mesh level, which overrides `LEVEL`.

To pick a level for your machine, run
`cargo run --release -p sim --example bench`.

## Controls

Press **H** in the window to show or hide the key list.

**View**

| Key | Action |
|-----|--------|
| drag | rotate the globe |
| scroll | zoom |
| Z / Home | reset the view |
| O | auto-rotate on/off |
| D | day/night lighting on/off |
| − / = | less / more relief exaggeration |
| 1–7 | layer: terrain, rain, temperature, plates, fertility, life, coasts |
| F | flow particles: off → wind → ocean currents |
| Tab | tree of life |
| K | knobs panel |
| H | key help |

**Time**

| Key | Action |
|-----|--------|
| space | pause / resume |
| [ / ] | halve / double game speed (starts at 1 Myr/s) |

**Planet** (each key raises the knob; hold **Shift** to lower it)

| Key | Knob |
|-----|------|
| R | rotation rate |
| C | CO₂ |
| T | axial tilt |
| S | sunlight (solar constant) |
| P | mantle plume rate |
| W | ocean water volume |
| B | bombardment (impact) rate |
| V | mantle vigor |
| N | nitrogen (air pressure) |

**Events and restarts**

| Key | Action |
|-----|--------|
| I | a 50 km asteroid impact at the cursor, or anywhere if the cursor is off the planet (Shift+I: a comet) |
| Y | a meteor shower around the cursor |
| U (hold) | raise the ground under the cursor (Shift+U: lower it); the crust thickens to match, so it stays |
| , . | brush size smaller / larger (100–3000 km) |
| G | start a mantle plume (hotspot) under the cursor |
| Backspace | restart this seed, keeping the knobs |
| Enter | new planet with a new seed |
| L | new planet with the next starting biosphere: lifeless, primordial, modern |

**Saves and scenarios**

| Key | Action |
|-----|--------|
| F5 | quick save (`saves/quick.psnap`) |
| Shift+F5 | a new named save (`saves/<seed>-<Myr>.psnap`) |
| F9 | load the quick save |
| F3 | open the next scenario in `scenarios/` |

Notices (saved, loaded, a scenario's settling report, errors) appear under
the time bar.

## The screen

- **Top:** time, speed, layer and seed; notices below it.
- **Left:** planet vitals (climate, sea, air, carbon), forecast fans, and the
  knobs panel (K).
- **Right:** life (lineages, biomass, gases, most abundant) and the event log.
- **Bottom right:** the tree of life (Tab).

## Files it writes

- `saves/*.psnap`: saves (F5). They load and continue identically on any
  platform.
- `out/viewer.jsonl`: one JSON line per second of frame times, simulation
  pace and planet vitals, plus life events. Useful for debugging; `tail` it.
  The path is fixed to this repo at build time.

`PLANETSIM_NOVSYNC=1` renders without vsync, for profiling. `PLANETSIM_FPS=N`
caps the frame rate at N (default 60; `0` for no cap).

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

```sh
cargo run --release -p sim --example life -- 6 1 500
cargo test -p sim
```
