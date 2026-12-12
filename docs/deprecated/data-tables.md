# Plan: move content tables out of Rust and into data

> **Now (2026-12-06, `arch-cleanup`):** Partly done: steps A–G are in master, step I (regolith mixes / `RegMix::salt()` + `rocks.toml` labels) landed on `arch-cleanup`. Step H (dynamic platform strata generator, roadmap decision V1 / S6) remains open. See the [roadmap](../roadmap.md) for order and open decisions.

Status: plan approved 2026-12-04; the owner took every recommendation
(see the end).

Built on 2026-12-04:
- A and B, palettes and plant colours (4f): `palette.toml`, with a
  dev-build reload.
- C, the app theme (d5): `app/assets/theme.toml`, with a dev-build reload.
- D, name parts (e3): `roots.toml`. Fire's four Hearth roots are
  appended.
- E, epithets (73): `epithets.toml`.
- F, milestones (ee): `milestones.toml`. Fire's two milestones are
  appended.
- G, starting biospheres (73): `biospheres.toml`.

Left: **H** (platform strata) and **I** (regolith mixes). Both are in
planetsim-dd's files (`patch/geology.rs`, `patch/landscape.rs`), so they
need dd or the owner's go-ahead.

Three tables already live in `crates/sim/data/`: `adjectives.toml`,
`habitus.toml` and `rocks.toml`. They show the pattern works. Each is a
TOML file compiled in with `include_str!`, parsed once into a
`OnceLock`, and checked by its own test in `crates/sim/tests/`. This plan
finds the other tables in the Rust code that are content rather than
logic, and moves them the same way.

## What counts as data

Something should be data when all of these hold:

- **It is a list of rows**, not a formula. Names, words, colours,
  thresholds per item, starting setups.
- **Someone other than a programmer could edit it**: the owner tuning a
  palette, a modder adding a root, a writer fixing a gloss.
- **Its shape is stable.** Adding a row should not need new code.

Things that stay in Rust:

- **Physics coefficients.** They are already knobs (`knobs.rs`), with
  units, ranges and keys that scenarios and Luau can override. Moving
  their defaults to a file adds nothing the registry doesn't already
  give.
- **Trait hooks and formulas** (`capacity()`, `feedbacks()`, the
  geology setting functions). These are mechanism. DESIGN.md already
  says hooks stay in Rust.
- **Feel tuning in the app** (camera easing, window snapping, sky
  sizes). These change with code and are tuned by running the app; a
  file would only add a reload step. Revisit if a settings screen
  appears.
- **Test scripts** such as `DEMO` in `app/src/interact.rs`.

## Inventory

Ordered by value. Line numbers are on master at fc97926.

### A. Map palettes and legends (`crates/sim/src/render.rs`)

About 450 float literals, nearly all colours:

- Ramps for elevation, ocean depth, moisture, temperature, soil and sea
  fertility (`render.rs:472-505`).
- Fixed colours: lake, salt, river, ice, sea ice, coast land and sea,
  lifeless land and sea (`render.rs:60-80`, `324-325`, `507-511`).
- Coast types (`render.rs:329-338`) and plate boundaries. The boundary
  colours are written **twice**: once in `legend()` (`render.rs:445-448`)
  and again in `cell_colors_with()` (`render.rs:633-636`). They can
  already drift apart.

Move to `crates/sim/data/palette.toml`: one table per layer, with its
ramp stops or swatches and its legend label. `legend()` and the cell
colouring then read the same rows, which fixes the duplication.

Done: the move with B in f5b4161; the dev-build reload (decision 1) on
branch `palette-reload`. Save `palette.toml` while `cargo fast` runs and
the map, the legend and the stand colours change within a second (an
open focus patch keeps its colours until it is cut again). The
sim's `palette-reload` feature, on only through the app's `dev` feature,
holds the swap; the app's `theme::hot_reload_palette` reads the file.

### B. Plant colours, written twice (`render.rs:74-80`, `stand.rs:201-207`)

`FOREST`, `HERBS`, `MATS`, `DARK_PLANTS` and `PALE_PLANTS` exist in
`render.rs` as sRGB 0-255 and again in `stand.rs` as 0-1 (rounded to
three places). They are the same colours today. Keep one copy in
`palette.toml` as sRGB hex and convert on load; `BARK` and `STRAW` go
with them. The stand values will shift by under 0.002 when the rounding
goes, so step 1 checks the stands test and a screenshot, not exact
equality, for these five.

### C. The app's theme (`app/src/ui.rs:20-45`, plus `guide.rs`, `tree.rs`, `fan.rs`)

The Phosphor Amber colours are hex literals in about 29 places in four
files. The comment points at a palette file outside the repo
(`phosphor_themes/palettes.json` in the owner's home folder). Copy the
theme into `app/assets/theme.toml` (role → hex: `panel_bg`, `line`, `fg`,
`dim`, `bright`, `ok`, `err`, `info`, and the guide/tree/fan roles). The
`ui::fg()`-style functions stay; they read the table. A second theme
then becomes a file, not code.

### D. Name parts (`crates/sim/src/names.rs`)

- `ROOT_TABLE` (`names.rs:175`): 79 Greek and Latin roots with
  lemma, gloss and theme.
- `ENDINGS` (`names.rs:289`): 29 endings with gender, lemma, gloss,
  register and theme.
- `FORM_ROOTS` (`names.rs:322`): 12 body-plan prefixes.

These are lexicon, the same kind of thing as `adjectives.toml`, and need
the same provenance notes in `data/README.md`. Move them to
`data/roots.toml` with `[[root]]`, `[[ending]]` and `[[form_root]]`
arrays. Enums (`Theme`, `Gender`, `Lang`, `Register`) stay in Rust and
deserialise from lower-case names; unknown names fail the load.

### E. Epithet word lists (`names.rs:794-985`, `candidates()`)

The habitat, place and substrate groups pick words from hand-written
lists with weights, inside `if` chains ("vent or chemo → profundus 1.0,
abyssalis 1.0"). The words and weights are data; the conditions are
code. Two options:

1. **Light**: move only the word lists, keyed by a named condition
   (`[place.vent] words = { profundus = 1.0, abyssalis = 1.0 }`). The
   `if` chain stays and looks up lists by key.
2. **Full**: a small condition vocabulary (`land`, `vent`, `land_below`,
   `precip_above`, `has = "burrowing"`), like `habitus.toml`'s rules.

Recommend option 1 first. It removes the word literals from Rust and the
test can check every word is in `adjectives.toml`. Option 2 only if
modders ask for new conditions.

### F. Milestones (`crates/sim/src/milestones.rs:44`)

**Done** (branch `data-milestones`): `crates/sim/data/milestones.toml`,
loaded by `milestones::milestones()`; `tests/milestones.rs` freezes the
key order. The loaded table was checked equal to the old constants before
they were deleted; determinism and snapshot tests unchanged.

27 rows of key, title and test. The tests are a small enum
(`Moment`, `First(innovation)`, `O2Above(x)`, `CoalAbove(x)`), so a TOML
row can say `test = { first = "lignin" }` or `test = { o2_above = 0.02 }`.
The titles are writing, and the thresholds are tuning. Moving them lets
the Luau rules layer and the file agree on keys. Order must be kept,
because saves store milestones by index; the loader keeps file order and
the test checks the keys against a list frozen in the test.

### G. Starting biospheres (`evolution.rs:798`, `seed()`)

`p.start` picks one of three founder sets written as Rust tuples:
habitat, energy, innovation bits and optimum temperature. DESIGN.md
lists this as "still coded by name". Move to `data/biospheres.toml`:

```toml
[[biosphere]]
key = "modern"
[[biosphere.founder]]
habitat = "sea"
energy = "photo"
innovations = ["photosynthesis", "oxygenic", "respiration"]
t_opt = 22.0
```

Innovations are named by slug (from `traits::TREE`), so the bitmask is
built on load. `p.start` stays a numeric knob that indexes the list,
and the file's order is fixed so existing seeds keep their biosphere.
Scenarios could later name a biosphere by key.

### H. Platform strata (`patch/geology.rs:230`)

`STRATA` is one fixed rock column (the canyon test plateau) used on every
platform on the planet.

**Owner, 2026-12-05: generate it, don't just move it.** Until the Hadean
work (`early-earth.md`) and tier 1 layer stacks give each place a real
history, the layering is generated per plate at least, and finer where
cheap:
- **Key:** the plate, plus a region within it fixed in the plate's rest
  frame (a few hundred km, so it moves with the plate and neighbouring
  regions differ). Deterministic from the world seed, plate and region;
  no side RNG stream.
- **Generator, not table:** the column is built at run time from rules
  and the sim's state: crust age (older platforms have thicker, more
  complete sequences and deeper unconformities), latitude and climate
  (carbonates warm and wet, red beds and evaporites arid, tillites cold),
  shelf or interior, and life (no carbonate reefs or coal before the
  lineages that make them). It uses the rocks in `rocks.toml`.
- **Data:** the rules (rock suites, thickness ranges, the odds of each
  unit, unconformities) go in TOML (e.g. `strata.toml`), with logic in
  Luau where it doesn't need Rust speed. Today's column stays as a named
  column for the canyon example and tests.
- The globe ground (`ground.rs` `bedrock`) and the patch use the same
  column, so the close-up and the globe agree.

The setting functions (`rift`, `orogen` …) stay in Rust: they mix noise
and depth, which is mechanism. They take the generated column in place of
`STRATA`.

### I. Regolith mixes (`patch/landscape.rs`)

*Done on `arch-cleanup` (2026-12-06):* `RegMix::table()` derives weathered and
talus rows from `rocks.toml`, `RegMix::salt()` derives the salt crust from
`Rock::Evaporite` in `rocks.toml`, and `ground::rock_name` reads `label`
from `crates/sim/data/rocks.toml`.

### Done later: the innovation tree (`traits.rs:257`)

*Moved to `crates/sim/data/traits.toml` on branch `life` (2026-12-04),
bit for bit on two reference runs; see docs/deprecated/life-expansion.md.*

`TREE` is already data in Rust syntax, built from vocabularies. A TOML
copy would work, but its gates and pressure formulas use many types and
the rewrite must reproduce reference runs bit for bit. DESIGN.md's plan
is to move it to Luau when traits are generated at run time. Leave it
until then; this plan doesn't touch it.

## How each move is done

The same steps for every table, one table per commit:

1. **Write the file** next to the existing ones, with a header comment
   that explains every field, as `rocks.toml` does.
2. **Load it** with `include_str!` into a `OnceLock`, as `rock_props()`
   and `habitus_table()` do. Data is compiled in: no file IO in the sim,
   no path to get wrong, and replays stay tied to the build.
3. **Keep the Rust names as a thin accessor** (`palette::layer("elevation")`,
   `ui::fg()`), so callers barely change.
4. **Prove nothing changed.** TOML and Rust parse decimal literals to
   the same `f64`, so values carry over exactly. For each move:
   - a test that compares the loaded table to the old Rust constants,
     written before the constants are deleted and removed after;
   - the determinism and snapshot tests (`cargo ftest`) pass unchanged;
   - for colour moves, a before/after screenshot of each map layer.
5. **Add a checking test** in `crates/sim/tests/` (unique keys, known
   enum names, words present in the lexicon, ramps sorted by stop).

## Order

| Step | Table | Why this order |
|---|---|---|
| 1 | A + B palettes | Biggest block of literals; fixes two duplications. No sim effect. |
| 2 | C app theme | Small; removes the outside-the-repo reference. No sim effect. |
| 3 | H strata, I regolith | Small, next to `rocks.toml`, which already loads. |
| 4 | D name parts | Lexicon; needs provenance notes. Changes names only if a value slips, which the test catches. |
| 5 | F milestones | Touches save indices; needs the frozen key list. |
| 6 | G biospheres | Touches the start of every run; needs the determinism test. |
| 7 | E epithet lists | Most code change; do after D so both name files exist. |

Each step is its own branch and commit and can merge alone. None of them
change snapshots, so peers' branches aren't affected beyond merge
conflicts in the files touched.

## Owner decisions (decided 2026-12-04)

1. **Hot reload: yes**, for the app theme and the map palette only, and
   only with the `dev` feature. Release builds and the sim keep
   compiled-in data.
2. **The app theme lives in `app/assets/theme.toml`.** Sim data stays in
   `crates/sim/data/`.
3. **Epithet lists: option 1** (section E). Only the word lists move;
   the conditions stay in Rust.
4. **The Phosphor palette is copied in once.** The reference to the file
   outside the repo is dropped.
