# Cleanup review: what to tidy, in what order

Read-only review of master `01028bc`, 2026-12-20, for
[roadmap](roadmap.md) step 11. Nothing is changed yet: pick from the table.
Evidence is in the [worklog](../worklogs/2026-12-20-cleanup-review.md).
Nothing was built or measured; "(inferred)" marks what I did not check.

## Do these first

1. **Remove the focus patch from the viewer (1).** It has been off by
   default since 2026-12-13. About 1,250 lines go, plus its parts in the
   ground shader, so later work has less to carry.
2. **Remove it from the simulation (2).** The simulation uses one small
   function from it. Move that, keep the fault and karst rules, and delete
   the rest.
3. **Name positions and heights by what they are measured from (3).** This
   is the kind of mistake that drew the false circle.
4. **Describe the cell record once (4).** Today Rust packs 15 words by
   number and the shader unpacks them by the same numbers, by hand.
5. **Split the simulation's step into one function per process (5).**
   `world/mod.rs` is in most simulation changes, and one function in it is
   466 lines long.

## Can the focus patch go now?

**Yes.** It no longer needs to wait for L1-4. With it off, players already
see none of its rivers, rock or colour.

| Question | Answer |
|---|---|
| What is it? | App: `patchview.rs` and `patchtex.rs`, 1,253 lines, plus hooks in 13 other files. Simulation: `patch/`, 2,742 lines. Also 3 examples (562 lines) and `tests/patch.rs` (432) |
| Is it off? | Yes, unless `PLANETSIM_PATCH=1` (`patchview.rs:556`) |
| What still needs it? | `ground.rs` and `landforms.rs` call `setting_at`, 15 lines that name a cell's geological setting. They also import rock types through it that live in `sim-detail` |
| What would be lost? | The optional close view with carved rivers, plants that follow the ground, blown sand, salt flats, soil made from rock, and the canyon example. Git keeps them |
| What to keep? | `patch/faults.rs`, `patch/karst.rs` and `landforms.rs` (about 1,170 lines). The earlier review wants their rules for L1-4 and layer 2. Only the patch and tests use them today |

## The list

Size: small is up to 5 files, medium 6 to 15, large is more. "Ground looks",
"rock layers" and "G2" are the work in progress.

| # | Change | What it buys | Size | Risk | How to check | Wait for, or collides with |
|---|---|---|---|---|---|---|
| 1 | Remove the patch from the viewer | −1,250 lines; 4 textures and 2 shader settings fewer | Medium | Low | Same pictures; frame bench | Ground looks (`globe_vertex.wesl`, `tiles.rs`) |
| 2 | Remove it from the simulation: move `setting_at` to `ground.rs`, keep faults and karst | About −1,900 lines in `sim`, and a loop between modules gone | Medium | Low | World hashes; tests | After 1 |
| 3 | Rename drawn and planet-centred positions in the shaders, add one function to convert, and widen the test that guards it | Stops the false-circle mistake | Small | Low | Same pictures | Ground looks (`globe.wgsl`) |
| 4 | One table for the cell record; generate the packing numbers, the shader's readers and its scales | A new field is one line, not three edits | Small, 4 files | Medium | Compare packed words; same pictures | Ground looks; not beside 1 |
| 5 | Split `step_with` into one function per process | Physics changes stop meeting in one file | Small, 2 files, 470 lines | Medium | World hashes on 3 seeds; step time | Rock layers and G2: between them |
| 6 | Move the soil step (367 lines) out of `world/mod.rs` | As 5 | Small | Low | As 5 | After 5 |
| 7 | One constant for the 6,000 m height code, and one for the 100 km least radius | 13 hand copies gone | Medium | Low | Same pictures | Ground looks; after 3 |
| 8 | Settings files by subject (below) | Snow is no longer set in the camera's code | Medium | Low | Same pictures | Ground looks (`relief.toml`) |
| 9 | Use the planet's own radius for the brush and crater rings | Fixes a fault: `interact.rs:40` assumes Earth's | Small | Low | Changes pictures on other planet sizes, on purpose | Nothing |
| 10 | Delete unused functions, the `rayon` entry in `sim-core` and `PLANETSIM_NO_NEAR` | Less to read | Medium, few lines | Low | Build and tests | Nothing |
| 11 | App imports basics from `sim-core`, not through `sim` | Shows what the app really needs from `sim` | Medium | Low | Build | After 1 |
| 12 | A read-only view of the world for the app | The simulation can change inside without breaking the app | Medium; do `runner.rs` first | Medium | Same pictures; tick time | After 5 and 11 |
| 13 | Split `effects.rs` (sky, ground material, shader tests) and `tiles.rs` (cube maths, tile choice, drawing) | One job per file | Two small jobs | Low | Same pictures | After 1, 3, 4 |
| 14 | Break the loop between evolution, names and traits, then make a `sim-life` crate | Physics edits stop rebuilding life (inferred) | Large: split in 3 | Medium | World hashes; build time | After 12 |
| 15 | One shared hash function | 6 copies become 1 | Medium | Low | World hashes | After rock layers |

Changes 2, 5, 6, 9, 14 and 15 stay clear of the ground shader work. Do the
shader ones (1, 3, 4, 7, 8, 13) one at a time.

## The interface between app and simulation

The app names 22 parts of `sim`, about 150 times. About 40 of those are
basics such as geometry and random numbers, which change 11 removes. The app
also reads 15 fields of `World` directly, about 100 times, 60 of them in
`runner.rs`. Five types could cover the rest: a read-only **world view**, the
**drawn fields** (`sim::render`), **knobs**, **scenarios and saves**, and
**timings**. The start is there: `world/view.rs` already does part of it.

Inside `sim`, 11 modules depend on each other in a ring around `world`, and 7
in a ring around `evolution`. In the app, all five main folders form one ring.

## Settings layout

| File in `app/assets` | Holds | Read by |
|---|---|---|
| `relief.toml` | Height exaggeration, slope contrast, bump cap | `render/`, not the camera |
| `ground_look.toml` (new) | Snow, sheen, plant muting, rock blending | `render/` |
| `sea_ice.toml` (new) | Ice edge, smoothing, plate sizes | `render/` and `prep.rs` |
| `graphics.toml` | As the roadmap's graphics settings item plans | Its own settings type, not `tiles.rs` |

## Not worth doing

- **Swapping our maths, noise or random numbers for a library.** Results must
  match on every machine, and these files are small (404 lines in all).
- **Removing the old globe mesh.** The flat map still draws with it. Only its
  switch, `PLANETSIM_LEGACY_GLOBE`, could go.
- **One constant for the `1e5` year step.** Nearly all 39 uses are tests and
  examples choosing a step.
- **Splitting `plate.rs`, `fields.rs` or `cryosphere.rs` because they are
  long.** They do one job each (judged by name and size, inferred).
- **A `sim-physics` crate now.** Rock layers and G2 are still changing what it
  would expose.
- **Separate Rust types for every position and height.** Names and a few
  conversion functions buy most of it. The shaders can't use Rust types.
