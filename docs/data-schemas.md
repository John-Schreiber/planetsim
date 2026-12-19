# Data schemas and the mod format

*Status: design and drafted data, build-free (2026-12-11, branch
`data-schemas`). No code reads the new files yet: a build session wires
them through the data loader of [sim-space §8](sim-space.md#8-data-one-runtime-loader-planetsim_data).
Open choices are in "Decisions for review" at the end and in the worklog
`worklogs/2026-12-11-data-schemas.md`.*

The owner's rules this page applies (2026-12-11):
- **The game is moddable without recompiling.** If a field or table needs
  Rust to mean anything, it is Rust. If it can be defined and used from
  Luau and data alone, it is TOML.
- **Every id that data or Luau touches is namespaced:** `core:name` for
  the built-in game, `<mod>:name` for a mod.
- **Realms, tiers and roles are namespaced data.**
- **The mod permission model is a data policy** that may be opened later.
- **Mods declare public or private for their ids.** Private ids never
  reach another mod; public ids are readable, and writable only where
  flagged and where the policy allows.

The page has six parts:
1. the mod format;
2. a schema and a drafted `core` file for each new table;
3. what changes in each existing table;
4. the Luau surface, with today's rules mapped onto it and an example mod;
5. the checker spec;
6. decisions for review.

The schemas themselves live in the header comment of each drafted file
and are included here from there, so this page never holds a second copy.

## 1. The mod format

### 1.1 Folder layout

```text
<game folder>/
  mods/
    mods.toml               which mods load, in what order (the player's file)
    <id>/
      mod.toml              manifest
      data/*.toml           tables: rows for known tables, patches, and the mod's own raw tables
      rules/*.luau          the mod's rules, in their own Luau environment (`_*.luau` first)
      assets/               textures, sounds, fonts its rows name, by path relative to assets/
```

- **`core` is a mod too,** with no folder under `mods/`: its data is the
  embedded copies of `crates/*/data/` and `app/assets/`, overridden in dev
  builds by `PLANETSIM_DATA`, and its rules are `rules/` (overridden by
  `PLANETSIM_RULES`). It always loads first.
- **A file in `data/` with a known table's name** (`realms.toml`) adds
  rows to that table in the mod's namespace. Any file may also hold
  `[[patch]]` entries. A file with any other name is a **raw table**: the
  game ignores it, and the mod's own rules read it with
  `w.data:own("<name>")`. That is how a mod keeps data only its Luau uses.
- **The checker warns** when a raw table's name is within two edits of a
  known table (`realm.toml`), since that is almost always a typo.

### 1.2 `mod.toml`

{{#include ../mods/example/mod.toml}}

Shown as the example mod's file, which is the reference. Rules:
- `id` is the namespace: `[a-z][a-z0-9_]{1,31}`, equal to the folder
  name, not in `mod_policy.toml`'s `reserved` list.
- `game` and `api` are semver ranges. `game` covers the data format (the
  tables' schemas); `api` covers the Luau surface (§4), which is versioned
  on its own because it changes at a different pace.
- `[dependencies]` must be present at those versions and load earlier.
  `load_after` only orders, for mods that may be absent.
- Unknown keys are an error.

### 1.3 `mods.toml` and load order

{{#include ../mods/mods.toml}}

- **The load order is `load`, as written.** It is not sorted
  automatically: the player's order is explicit, so the same file always
  gives the same world. The checker fails if a dependency or `load_after`
  mod comes later, and prints an order that works (a topological sort,
  ties kept in the written order).
- **Data loads in layers:** `core` (embedded, then `PLANETSIM_DATA` in dev
  builds), then each mod in load order. Within a namespace, files load in
  name order and rows in file order.
- **Every world records its sources:** the mod list with versions, and a
  hash of every data and rules file, go into saves and replays (sim-space
  §8). A replay with a different mod set is refused or flagged.

### 1.4 Ids and bare names

- **Syntax.** `ns:name`, with `name` `[a-z][a-z0-9_]*`. Knob keys keep
  their dots (`core:planet.radius`). Ids are lowercase snake_case
  everywhere, so today's `rocks.toml` names (`CapLimestone`) become
  `cap_limestone` (decision 3).
- **Ids are unique per table,** not across tables: `core:lava` can be a
  material and a mark kind. Where the table isn't clear from the column,
  the full form is `ns:table/name` (`core:realms/subsurface`), as patches
  write it.
- **Bare names resolve to the file's namespace.** In a core file, `lava`
  is `core:lava`; in a mod's file, `caves` is `example:caves`. Naming
  another namespace needs the full id (`core:bioluminescence` in a mod).
  There is no fallback from a mod's namespace to `core` (decision 4).
- **Ids are resolved per file, before merging,** so a patch body's bare
  names are the patching mod's (`append = { varied_by = ["spore_load"] }`
  in the example adds `example:spore_load` to a core row).
- **Typed columns.** Each id-valued column names its table in the schema
  (a realm's `tiers` are tier ids), so a reference is checked against the
  right table.
- **A row can't be defined in another namespace.** `id = "core:x"` in a
  mod's file is an error: changing core is a patch.

### 1.5 Visibility, writability and grants

Every field, row, hook, exported function and event carries:

| Key | Values | Mod default | Core default |
|---|---|---|---|
| `visibility` | `"private"`: only its own namespace sees it; it is absent from other mods' Luau contexts and lists, and naming it reads as "unknown or private id". `"public"`: other namespaces can read it. | private for fields, hooks and functions; public for rows (realms, roles, materials, mark kinds, events…) | public |
| `writable` | public ids only. Fields: other mods may write values through the gate. Rows: other mods may patch them. Providers (§4): other mods may wrap them. | false | false, except where flagged (fields in `fields.toml`, tables in `mod_policy.toml`'s `[tables]`) |
| `grant` | mod ids that may see a private id, and write it if it is writable, or write a public one that isn't | — | — |

The policy (`crates/sim/data/mod_policy.toml`) sets how far `writable`
reaches:

```toml
{{#include ../crates/sim/data/mod_policy.toml:schema}}
```

- **One gate.** Every write and patch a mod makes goes through one Rust
  function, which reads the id's visibility, `writable`, `grant` and the
  policy. Nothing else checks permissions, so opening the policy is an
  edit to that file.
- **What no policy changes:** private stays private (only its own `grant`
  opens it); writes go through the stock and rate API, so conservation
  and determinism hold; every cross-namespace write is logged with tick
  and namespace, in saves and replays.
- **Interface.** A mod's public ids are its interface. The checker lists
  them per mod (§5), so a mod author sees what others can depend on.

### 1.6 Patches

A mod changes a row of another namespace only with a `[[patch]]` entry,
in any data file:

```toml
[[patch]]
target = "core:traits/oxygenic"   # ns:table/name
op = "merge"                      # "merge" (default), "replace" or "remove"
set = { rarity = 0.5 }            # merge: deep-merge (tables merge; values and arrays replace)
append = { requires = ["example:thing"] }   # merge: append to arrays
unset = ["theme"]                 # merge: remove optional keys
# replace: row = { ...the whole row, same id... }
# remove:  no body
```

- **Applied in load order,** after all rows of all namespaces are
  loaded, so a patch may target a row from a mod loaded later only if it
  lists that mod in `load_after` (else the checker fails: the target
  doesn't exist yet).
- **Allowed** only when the target is visible to the patcher and
  writable for it (row `writable`, else the table's flag in
  `mod_policy.toml`), under `patch_policy`.
- **`remove` on an order-sensitive table** (traits, milestones, roots,
  biosphere founders; §1.7) is a tombstone: the row keeps its handle and
  its place in saves, and is marked `disabled`, never appearing in a
  world. Everywhere else it deletes the row.
- **Conflicts.** Two patches on the same row and key: both apply in load
  order, the last wins, and the checker reports it as a conflict with the
  order that resolved it. Patches on disjoint keys of one row are listed,
  not flagged.
- **Singleton tables** (`theme`, `layout`, `[settings]` blocks) are
  patched with `target = "core:<table>"` and `op = "merge"`.

### 1.7 Per-table merge rules

Each table's loader declares, in Rust, its key column, its row array,
whether mods add rows, which patch ops it allows, and whether row order
matters. The table below is the spec for those declarations. Once they
exist, the checker prints them (`checker tables --markdown`), this page
includes that output, and this table goes (one source).

| Table | File | Key | Rows | Mods add rows | Patch ops | Order matters |
|---|---|---|---|---|---|---|
| traits | `crates/sim/data/traits.toml` | `slug` → id | `[[trait]]` | yes (channels only, no hooks) | merge, replace, remove = tombstone | yes: lineage bitsets, saves |
| capabilities | `capabilities.toml` | `slug` | `[[capability]]` | yes | all | no |
| milestones | `milestones.toml` | `key` | `[[milestone]]` | yes (tests from the existing vocabulary) | merge, remove = tombstone | yes: the track's display order |
| biospheres | `biospheres.toml` | `key` | `[[biosphere]]` | yes | all; founders replace as a list | founders: yes (RNG draws) |
| materials (was rocks) | `materials.toml` | `id` (was `name`) | `[[material]]` | yes | all | no |
| patterns | `patterns.toml` | `id` | `[[pattern]]` | yes, existing generators | all | no |
| bodies | `bodies.toml` | plan `slug`; mark `(trait, mark)` | `[[plan]]`, `[[mark]]` | yes | all | no |
| habitus | `habitus.toml` | word | (per section) | yes | merge | no |
| adjectives, epithets, roots | lexicon files | word / list name | (per file) | yes | merge | roots: yes (names hash by position) |
| palette | `palette.toml` | ramp name, colour name | `[ramp.*]`, `[colour]` | yes (ramps for their own layers) | merge | ramp stops sorted |
| knobs | `knobs/*.toml`, mods' `knobs.toml` | `key` | `[[knob]]` | data knobs only (no `field`) | merge (`default`, `min`, `max`, `doc`) | no |
| controls | `app/assets/controls.toml` | `action` | `[[key]]` | bindings for the mod's own actions | merge | the knobs panel order |
| menus | `app/assets/menus.toml` | menu `title` | `[[menu]]` | items for their own actions and panels | merge (`append = { items = [...] }`) | yes (display) |
| theme | `app/assets/theme.toml` | — | singleton → `[[theme]]` | new themes | none on core's | no |
| layout | `app/assets/layout.toml` | — | singleton | no | none (the player's) | no |
| fields | `fields.toml` | `id` | `[[field]]`, `[[rust_field]]` | data fields | none on declarations | no |
| schedule | `schedule.toml` | table key | `[process.*]` | `runs = "luau"` only | merge | no |
| refinement | `refinement.toml` | `id` | `[[criterion]]` | yes (registered signals) | all | no |
| shells | `crates/sim-space/data/shells.toml` | `id` | `[[shell]]` | no (needs Rust) | merge | no |
| bands | `bands.toml` | `id` | `[[band]]`, `[[mosaic.process]]` | no (needs Rust) | merge | ladder order |
| marks | `marks.toml` | `id` | `[[kind]]` | yes | all | no |
| realms, tiers, roles | their files | `id` | `[[realm]]`, `[[tier]]`, `[[role]]`, `[[figure]]` (roles.toml; patched as `core:figures/<id>`) | yes | all | tiers: by `rank`; figures: ties by file order |
| looks | `looks.toml` | `id` | `[[binding]]` | yes | all | by `priority` |
| coasts, karst, weather | their files | `id` | `[[coast]]`, `[[style]]`, `[[weather]]` | yes, existing factors and channels | all | karst: first match; weather: by `priority` |
| events | `events.toml` (mods; core's later) | `id` | `[[event]]` | yes | merge | no |
| mod_policy | `mod_policy.toml` | — | singleton | no | none (the player's) | no |

### 1.8 Handles and saves

At load, each table's ids are interned into compact numeric handles for
hot paths. Saves, replays and Luau always use names.

**Handle order: load order, not sorted names** (decision 5). Core rows
first, in file order, then each mod's rows in load order. Sim-space §4
said "sorted by `ns:name`"; load order is just as deterministic for a
given mod set, and it keeps every core handle fixed when a mod is added.
That keeps the trait bit positions that `evolution::innov` names, the
roots that names hash by position, and the material texture layers of a
core-only world unchanged.

A save that names ids from a mod that isn't loaded keeps them as opaque,
named blobs and warns (sim-space §4).

### 1.9 What the checker reports

In short: every error with file, line, id and a stable code; every patch
and conflict; every cross-namespace write; each mod's interface (public
ids); and "needs Rust" for anything that names a Rust vocabulary entry,
signal, field or process that doesn't exist. The full list is §5.

## 2. The new tables

**Where each file lives.** Sim-space §8 keeps one data folder per crate,
and the loader resolves `<root>/crates/<crate>/data/<name>`. The rule used
here: a table lives with the crate whose Rust gives it meaning.
- `crates/sim-space/data/`: mechanics of the space itself. Only
  `shells.toml` (the column store) and sim-space's own `space.toml`
  (jitter, kernel radius).
- `crates/sim/data/`: everything that names sim processes, signals,
  fields or life. That includes `schedule.toml` and `refinement.toml`,
  which sim-space §8 first put in its own folder: their names are the
  sim's (sim-space §7 already moves `schedule.toml` to `sim` in 0c), and
  sim-space keeps a test table of its own.
- Band 0 tables (`bands.toml`, `looks.toml`, `materials.toml`,
  `patterns.toml`, `weather.toml`) go in `crates/sim/data/` for now and
  move to the `sim-detail` crate's folder when it exists (band0-spec
  decision 6). Marks name bands, and materials replace `rocks.toml`, so
  `sim` needs them in any case.

| File | Folder | Replaces | Mods add rows | Needs Rust for |
|---|---|---|---|---|
| `fields.toml` | sim | — | data fields | a field Rust reads |
| `schedule.toml` | sim | World::step's beats | Luau cadences | a Rust process |
| `refinement.toml` | sim | sim-space's `refine.toml`, `max_stored_level` | criteria on registered signals | a new signal |
| `shells.toml` | sim-space | layer counts in `space.toml` | no | a shell |
| `bands.toml` | sim (later sim-detail) | growth §8 and band0-spec §4.3 tables | no | a band |
| `marks.toml` | sim | — | kinds | a shape, fade model or feature function |
| `realms.toml` | sim | `Habitat` (sea, land), later | realms | a bound on a new field |
| `tiers.toml` | sim | — | tiers | a match term |
| `roles.toml` | sim | — | roles, figures | a layer, placement or motion style; a building block, input, skin or far form ([life roles spec](life-roles-spec.md) §7) |
| `looks.toml` | sim (later sim-detail) | — | bindings | a channel |
| `materials.toml` | sim (later sim-detail) | `Rock` enum, `rocks.toml`, planned `surface.toml` | materials | a pattern generator |
| `patterns.toml` | sim (later sim-detail) | — | patterns | a generator |
| `detail.toml` | sim (later sim-detail) | — (new, [band 1 spec](band1-spec.md) §6) | no (sections are patched) | a detail function |
| `microclimate.toml` | sim (stays: the cryosphere reads `[snow]`) | — (new, [microclimate spec](microclimate-spec.md) §8); takes `detail.toml`'s `[snow]` | modifiers, life responses (sections are patched) | a term or an output |
| `coasts.toml` | sim | `CoastType`, `TYPES`, the score array, palette `[[coast]]` | coast types | a factor |
| `karst.toml` | sim | `KarstStyle` and its choice | styles | a climate input or feature |
| `weather.toml` | sim (later sim-detail) | — (new) | weather types | a chance rule or look channel |
| `mod_policy.toml` | sim | — | no (the player's) | — |

Every file carries `format = 1`, so a later schema change can be read
alongside the old one. Values marked `TUNE` need tuning; everything else
is an Earth value with its source in the comment, or today's number.

### 2.1 `fields.toml`

```toml
{{#include ../crates/sim/data/fields.toml:schema}}
```

- **Two rows.** `[[field]]` declares a data field completely.
  `[[rust_field]]` only sets visibility and write flags on a field Rust
  declares, because `mod_writable` is data even for Rust fields (sim-space
  §4). The Rust declaration stays the one source of the field itself; the
  checker fails on a `rust_field` id that no `FieldDecl` has.
- **`mod_writable` is spelled `writable`** here, to match every other id
  (decision 7). Sim-space §4's `mod_writable` text means the same flag.
- **Drafted core rows:** `core:soil_organic` (char and peat; Luau adds
  char on fire events, built-in decay) and `core:salinity` (a placeholder
  the core rules write per era until M1), both from band0-spec decision
  20. The Rust-field write list is empty: picking the "short reviewed
  list" is decision 9.
- **Field ids:** band0-spec writes both `core:regolith` (§2.2) and
  `core:regolith_m` (§3.1), and `core:ice` and `core:ice_m`. Ids should
  not carry units (the unit is in the declaration), so this page uses
  `regolith`, `ice` … in new text, and the realm bounds drafted here use
  `regolith_m` and `ice_m` as band0-spec §3.1 does. The build session
  picks one when it declares them (decision 8).

### 2.2 `schedule.toml`

```toml
{{#include ../crates/sim/data/schedule.toml:schema}}
```

The drafted rows mirror today's beats. New against sim-space §7: `runs =
"luau"` rows give Luau periodic hooks (`mod.every`) a cadence in data, so
mods can add them; `core:rules_era` is the core rules' per-era hook. The
planned `cryosphere` process is commented out, since a row for a process
the sim doesn't register is an error.

### 2.3 `refinement.toml`

```toml
{{#include ../crates/sim/data/refinement.toml:schema}}
```

This file owns `min_level` and `max_level`, so the stored depth has one
source; sim-space's `space.toml` loses `max_stored_level`. Criteria are
drafted for relief, coasts, rivers, plate boundaries, marks and life
edges, with ice commented out until the cryosphere exists.

### 2.4 `shells.toml`

```toml
{{#include ../crates/sim-space/data/shells.toml:schema}}
```

`keep_top` is new: compaction never merges the top layers band 0 reads
(the top 4 of the rock column, band0-spec §3.2), so a thick stack
compacts at depth and stays readable at the surface.

### 2.5 `bands.toml`

```toml
{{#include ../crates/sim/data/bands.toml:schema}}
```

Bands 0–2 come from band0-spec §4.3; 3–6 from growth §8's ladder.
`[mosaic]` replaces band0-spec's fixed `core:band0.hold_above_pace`
number with a rule: hold the mosaic when an epoch would pass faster than
the blend can show (decision 10). Periods that follow from other data
(the tide, from the day and the moon) are derived in Rust, not repeated.

### 2.6 `marks.toml`

```toml
{{#include ../crates/sim/data/marks.toml:schema}}
```

The kinds, the crater section and the full design (anchoring, fading,
drawing, events, saves) are in the [marks spec](marks-spec.md#41-markstoml),
which includes the rest of the file. The fade models are physical where
possible: a mark with relief lasts until the relief lost since its birth
(erosion and burial) reaches that relief, so it fades fast in wet
mountains and slowly in deserts, at the sim's own rates (decision 11).

### 2.7 `realms.toml`

```toml
{{#include ../crates/sim/data/realms.toml:schema}}
```

Eleven realms from growth §1h: vents, sunlit sea, deep sea, shore, fresh
water, lowland, upland, ice, brine, air, subsurface. Vents and the sunlit
sea start open. Bounds are AND-ed ranges, evaluated in Rust per leaf; a
realm that needs more names a Luau rule (decision 12).

### 2.8 `tiers.toml`

```toml
{{#include ../crates/sim/data/tiers.toml:schema}}
```

The energy passed up a level stays the existing knob
`core:life.trophic_efficiency`; tiers only scale it, so the number has
one source.

### 2.9 `roles.toml`

```toml
{{#include ../crates/sim/data/roles.toml:schema}}
```

Roles say how an order looks; tiers say what it eats. The match is a
weighted sum of trait and energy terms, so an order can hold several
roles with draw weights (growth §1f).

The same file holds the placeholder figures (`[[figure]]`, built from
Rust building blocks), the sub-order draw constants (`[draw]`), the
motion constants (`[motion.*]`) and life's budgets per band
(`[[budget]]`); their schema and rows are in the
[life roles spec](life-roles-spec.md#27-the-schema-and-the-rows).

### 2.10 `looks.toml`

```toml
{{#include ../crates/sim/data/looks.toml:schema}}
```

Two core bindings: char darkening from `core:soil_organic`, and salt
crust from `core:salinity`. The example mod adds a glow from its own
field.

### 2.11 `materials.toml` and `patterns.toml`

```toml
{{#include ../crates/sim/data/materials.toml:schema}}
```

```toml
{{#include ../crates/sim/data/patterns.toml:schema}}
```

- **One table for rocks and surfaces** (decision 13), not band0-spec's
  `rocks.toml` plus `surface.toml`: the bake's texture array and
  `RockLayer::material` index one handle space, and a mod adds either
  kind the same way.
- **The 14 rows of `rocks.toml` are not copied** into the draft. The
  build session moves them (rename the file and the array, add `class`
  and `patterns`), so no second copy exists in the meantime. Proposed
  patterns for them: limestones `clints` and `flutes`; sandstones, shales,
  mudstone and interbeds `bedded`; basalt `cooling_polygons`; schist and
  granite `boulders`; alluvium `gravel`; evaporite `desiccation_polygons`.
- New rows: `fresh_basalt`, `tephra`, `till`, `outwash`,
  `carbonate_sand`, `sinter`, `travertine`, `peat` (band0-spec §3.2,
  which listed sinter and travertine as one), and the surfaces `snow`,
  `firn`, `glacier_ice`, `ash`, `char`, `salt_crust`, `microbial_mat`,
  `cushion_floor`, `water_film`.

### 2.12 Enumerations turned into data: `coasts.toml`, `karst.toml`, `weather.toml`

Band0-spec decision 19 lists the enumerations band 0 draws from that
become namespaced rows: materials (§2.11), roles (§2.9), mark kinds
(§2.6), coast types, karst styles and weather types.

```toml
{{#include ../crates/sim/data/coasts.toml:schema}}
```

The coast scores in `coast.rs` are already products of factors, so the
table writes each type as a product of terms over Rust-computed factors.
It is a transcription of today's array and must reproduce it bit for bit
(decision 14). *Wired 2026-12-12 (`port-pre`): `coast::classify` reads the
rows; the bit-for-bit test keeps the old array. `takes_over` names its
factor.*

```toml
{{#include ../crates/sim/data/karst.toml:schema}}
```

```toml
{{#include ../crates/sim/data/weather.toml:schema}}
```

### 2.13 `strata.toml`

Initial rock columns and named stratigraphic columns (data table H;
[0d/0e plan §4.1](port-plan-0d0e.md#41-rock-columns)).

```toml
{{#include ../crates/sim/data/strata.toml:schema}}
```

**Left as Rust vocabularies** (they need code per value): pattern
generators, feature functions, bake channels, mark shapes and fade
models, drawing layers, placements and motions, coast factors, the
energy kinds (`photo`, `chemo`, `hetero`), and rock `grain` (its four
values drive regolith code paths; a candidate for data once that code is
table-driven). Each is listed by the checker so a mod author can see what
exists.

## 3. Migration of existing tables to namespaced ids

Bare names in core files resolve to `core`, so the core files' text
changes little. What changes is in the code that reads them, in saves,
and in three places where position is identity.

| Table | Id column | What changes | Hot path, interning |
|---|---|---|---|
| `traits.toml` | `slug` | Slugs become `core:slug`. `requires`, `provides`, `needs`, gate `has`/`lacks` resolve to core. World-made rows (`rules.traits`, `w_cap_…`) get the namespace of the rules that made them. `life.trait.<slug>.*` knobs become `core:life.trait.<slug>.*`, and a mod's traits get `<mod>:life.trait.<slug>.*`. | **Lineages store traits as a `Mask = u128` by row position.** Core has ~90 rows plus world-made ones, so mods adding traits will overflow 128 bits: the mask must become a growable or table-sized bitset (finding 1). Bit positions become handles in load order (§1.8), so core positions don't move and `evolution::innov`'s named indices stay valid; a load-time check asserts each named index's id. Saves must store trait ids, not bits (today they store the mask). `Table::position(slug)` and `traits::index(slug)` are linear string scans: fine at load, but check no per-step caller remains. |
| `capabilities.toml` | `slug` | `core:slug`; traits and Luau name them. | Load-time only. |
| `milestones.toml` | `key` | `core:key`. Tests `{ first = "<slug>" }` resolve to trait ids. The bonus amounts now in `rules/credits.luau` (`bonuses`) are data: a `bonus` column here (finding 4). | **Saves store a reached milestone by position** (`Reached::milestone: u16`) and `tests/milestones.rs` freezes the key order. Store ids in saves; keep the position as the display order. `reached_at(key)` is a string scan, called from UI and rules, not per step. |
| `biospheres.toml` | `key` | `core:key`; scenarios' `[life] biosphere = "primordial"` resolves to core. Founder `innovations` resolve to trait ids. | Load-time only. Founders' order stays meaningful (RNG draws). |
| `rocks.toml` → `materials.toml` | `name` → `id` | CamelCase names become snake_case ids (`CapLimestone` → `core:cap_limestone`); rows move into `materials.toml` with `class` and `patterns`. | **The `Rock` enum's discriminant is the id today.** It becomes the interned handle (`RockLayer::material: u16`). Rust code that needs a particular rock (`patch::geology`, karst, the canyon) looks its handle up by id once at load, into a struct of handles. |
| `palette.toml` | ramp and colour names | `[ramp.ocean]` is `core:ocean` in the ramps table; mods add ramps for their own layers. `[[coast]]` rows move to `coasts.toml` keyed by id (they are matched by enum position today). | Colours are resolved at load into arrays; no change on hot paths. Fold `palette-reload` into the loader (sim-space §13). |
| `bodies.toml` | plan `slug` | `core:slug`; `requires`/`any`/`lacks` resolve to traits; frames and marks stay Rust vocabularies (`bodies::FRAMES`, `MARKS`). `rules.body_tables` in `bodies.luau` holds tables that are data (finding 5). | Plates only; load-time. |
| `habitus.toml` | adjective word | Rows keyed `core:<word>`; the lexicon words themselves stay plain Latin text. | Per order at birth, not per step. |
| `adjectives.toml`, `epithets.toml` | word, list name | Ids `core:<word>`, lists `core:<condition>`. `lexicon::adjective(word)` is a `HashMap` lookup; unchanged. | Naming, at birth. |
| `roots.toml` | position | **Names hash parts by position**, so new entries go at the end. With mods, positions are load order (core first), so core names don't change; a world with a mod that adds roots gets different names, which its recorded mod set explains. | Naming only. |
| `knobs/*.toml` | `key` | `core:planet.radius`. Scenario `[knobs]` keys resolve to core. **Knob rows have no default today; defaults are Rust `Default` impls.** For mods to retune a default without a build, rows need a `default` column, read at run time, with the generated table as the schema and a test that the TOML default equals the Rust one until the Rust one is removed (finding 3). Mods add data knobs (no `field`) in their own `knobs.toml`. | The knob table is indexed by position; `name_for(key)` scans `NAMES`: UI only. |
| `app/assets/controls.toml` | `action` | Core actions stay bare (`core:`); the Rust `actions!` list stays the source of which core actions exist (a test checks it). Mods bind keys to their own actions (`example:open_spores`), which open their panels. | Input mapping is built once at load. |
| `app/assets/menus.toml` | menu `title` | Items are action ids; mods append items with a patch. `not_in_menus` stays core. | — |
| `app/assets/theme.toml` | — | Becomes `[[theme]]` rows keyed by id, so a mod can add a theme; the player picks one. | — |
| `app/assets/layout.toml` | — | Unchanged: the player's. | — |
| `crates/sim/data/README.md` | — | Add the new files and the namespacing rule. | — |
| Scenario manifests (`scenarios/*/scenario.toml`) | knob keys, biosphere key, field names | Bare names resolve to core; a scenario inside a mod (`mods/<id>/scenarios/`, later) resolves to the mod. | — |
| `rules/*.luau` | hook names | See §4.3. | — |

**Findings** (numbered for the worklog):
1. `traits::Mask` is a `u128`; mods adding traits will overflow it.
2. Milestones are saved by position; traits are saved as a mask by
   position. Both must save ids for mods to come and go.
3. Knob defaults live in Rust, so a mod (or a build-free agent) can't
   retune a default today. A `default` column fixes that. *Done
   2026-12-12 (`port-pre`): read at run time in core layers (dev override
   included); mods retune them once patches exist.*
4. `rules/credits.luau`'s `bonuses` table is data hand-keyed by milestone
   key, a second list of milestone keys; it belongs in `milestones.toml`.
5. `rules/bodies.luau`'s `body_tables` is data too; candidate for
   `bodies.toml`.
6. `palette.toml`'s `[[coast]]` colours are matched to `CoastType` by
   position, a hand-synced pair; `coasts.toml` keys them by id. *Done
   2026-12-12 in part: palette rows are keyed by coast id (a test checks
   both files); the colours move into `coasts.toml` with 0c's coast.rs.*

## 4. The Luau surface

### 4.1 Environments and the execution model

- **One environment per mod.** Each mod's `rules/*.luau` run in their own
  Luau state with one global, `mod`, bound to the mod's namespace, plus
  the standard library (no `os`, `io`, or `require` of files). Mods share
  nothing except through the API: public ids, exports and events.
- **Core is a mod.** Its `rules/` run the same way. Today's global `rules`
  table survives in core's environment only, as a shim: `rules.income =
  f` registers the provider `core:economy.income`, and so on (§4.3), so
  the core files move to the new calls one at a time.
- **Rules decide, they don't compute.** Hooks run per event, per era or
  once per world, never per leaf per tick. They see leaf *sets* and
  per-region summaries, and they write whole batches.
- **Writes are queued** and applied at the end of the tick, after the
  Rust processes, in a fixed order: namespace load order, then hook
  registration order, then call order. Then the built-in data-field
  processes run (`core:data_fields`). So the result doesn't depend on
  timing, and two runs with the same mods give the same bits.
- **Randomness** comes only from `w.random()`, seeded by the world seed,
  the hook's id and the tick, as `Rules::generate` seeds `ctx.random`
  today. `math.random` is not seeded by the world.
- **Errors.** A hook that raises has that call's queued writes dropped,
  and the error goes to the rules error line, as today. After a set
  number of errors (knob) the hook is switched off for the session, with
  a notice. Errors are deterministic, so replays match.
- **Cost.** Each hook call has an instruction budget, counted with
  Luau's interrupt callback, not wall time, so it is deterministic. Over
  budget is an error. The checker reports instruction counts per hook.

### 4.2 Type sketch

This is the API's shape for the build session, version 1. The real
definition file is generated from the Rust bindings once they exist
(and shipped to mod authors for `luau-analyze`), and this sketch goes.

```lua
--!strict
-- The API a mod's rules see (api 1). Ids are "ns:name"; a bare name
-- resolves to the calling mod's namespace. Private ids of other mods are
-- never listed and read as "unknown or private id".

export type Id = string
export type Leaves = { read __leaves: true }      -- opaque set of leaves, Morton order
export type Numbers = { number } | number          -- one value per leaf of a set, or one for all

export type FieldInfo = {
    id: Id, label: string, unit: string,
    kind: "stock" | "intensive",
    storage: "stored" | "derived",
    source: "rust" | "data",
    visibility: "public" | "private",
    writable: boolean,        -- as declared
    can_write: boolean,       -- for the caller, after grants and the policy
}

export type Fields = {
    list: (self: Fields) -> { FieldInfo },
    info: (self: Fields, id: Id) -> FieldInfo?,
    read: (self: Fields, id: Id, at: Leaves) -> { number },
    -- per-region mean, min, max at a coarse tree level (<= 5), and the total
    summary: (self: Fields, id: Id, level: number) ->
        { mean: { number }, min: { number }, max: { number }, total: number },
    -- writes: queued, applied at the end of the tick through the one gate
    add: (self: Fields, id: Id, at: Leaves, amount: Numbers) -> (),  -- a source or sink, logged
    rate: (self: Fields, id: Id, at: Leaves, per_yr: Numbers) -> (), -- a tendency until replaced
    set: (self: Fields, id: Id, at: Leaves, value: Numbers) -> (),   -- data fields only
}

export type Query = {                              -- one condition; a list of them is AND-ed
    field: Id?, above: number?, below: number?,    -- on a field or signal
    realm: Id?,                                    -- leaves in a realm
    near: { lat: number, lon: number, radius_m: number }?,
}

export type Data = {
    rows: (self: Data, table: string) -> { any },  -- visible rows, with full ids
    row: (self: Data, id: Id) -> any?,             -- "ns:table/name"
    own: (self: Data, file: string) -> any,        -- this mod's raw table data/<file>.toml
}

export type Knobs = { get: (self: Knobs, key: Id) -> number }

export type Marks = {
    add: (self: Marks, kind: Id, shape: { [string]: any }, params: { [string]: number | string }) -> (),
    near: (self: Marks, at: Leaves, kind: Id?) -> { { kind: Id, age_yr: number, params: { [string]: any } } },
}

export type WorldStats = {                         -- today's rules::World, read-only
    myr: number, biomass: number, alive: number, ways: number, complex: number,
    -- alive: orders alive; ways: distinct (habitat, energy, tier, trait set) among them;
    -- income pays for ways (rules/credits.luau).
    temperature_c: number, o2_bar: number, co2_ppm: number,
    land_biomass: number, fire: number, tool_users: number,
    oxygenic_share: number, multicellular_share: number, flight_share: number,
    land_share: number, tool_user_share: number,
    reached_milestones: { Id },
}

export type World = {
    tick: number, myr: number, seed: number,
    stats: WorldStats,
    fields: Fields, data: Data, knobs: Knobs, marks: Marks,
    all: (self: World) -> Leaves,
    select: (self: World, q: { Query }, within: Leaves?) -> Leaves,
    regions: (self: World, level: number) -> { Leaves },
    count: (self: World, at: Leaves) -> number,
    random: () -> number,                          -- seeded by world, hook and tick
}

export type Event = {
    id: Id, source: string,                        -- the namespace that emitted it
    tick: number, myr: number,
    leaves: Leaves?, lat: number?, lon: number?,
    size: number?, intensity: number?, heading: number?,
    payload: { [string]: any }?,
}

export type UiNode = { kind: string, [string]: any }   -- as rules/ui.luau builds today
export type PanelContext = {
    lat: number, lon: number,
    field: (self: PanelContext, id: Id) -> number?,    -- sampled under the pointer
    [string]: any,                                      -- today's inspect context keys
}

export type HookOpts = {
    visibility: ("public" | "private")?,           -- default private (core: public)
    writable: boolean?,                            -- providers: others may wrap
    grant: { string }?,
}

export type Mod = {
    id: string, version: string, api: number,
    -- listeners: every registered one runs, in order
    on: (event: Id, fn: (ev: Event, w: World) -> (), opts: HookOpts?) -> (),
    every: (process: Id, fn: (w: World) -> (), opts: HookOpts?) -> (),   -- a `runs = "luau"` schedule row
    -- providers: one answer per id; the owner provides, others wrap if writable
    provide: (name: string, fn: (...any) -> ...any, opts: HookOpts?) -> (),
    wrap: (target: Id, fn: (prev: (...any) -> ...any, ...any) -> ...any) -> (),
    -- generators: once per world at creation; returned rows join the caller's namespace
    generate: (name: string, fn: (ctx: any, w: World) -> any, opts: HookOpts?) -> (),
    -- UI panels, as rules.ui.<panel> today
    panel: (name: string, fn: (ctx: PanelContext) -> UiNode?, opts: HookOpts?) -> (),
    -- functions and tables other mods may import (default private)
    export: (name: string, value: any, opts: HookOpts?) -> (),
    import: (id: Id) -> any,
    -- events: kinds are rows in the mod's events.toml
    emit: (event: string, ev: { [string]: any }) -> (),
    log: (msg: string) -> (),
}

declare mod: Mod
```

Notes on the surface:
- **Reading is open to public ids; writing goes through the gate.**
  `fields:add` and `fields:rate` work on any field the caller can write
  (Rust or data); `fields:set` only on data fields, since setting a Rust
  field's value outright would bypass its physics. Writes to a Rust stock
  are logged as explicit sources, so conservation is still auditable.
- **Kinds of hook.** Listeners (`on`, `every`) all run. Providers answer
  one question (income, a price, the pace): one owner, and other mods
  wrap them only if the provider is public and writable, in load order,
  each wrapper getting the previous answer. Generators run once per world
  and return rows (traits, body plans) into the caller's namespace.
  Panels return UI nodes.
- **Events** are rows (`events.toml`): Rust registers the ones it emits
  (`core:fire.burned`, `core:eruption`, `core:impact`,
  `core:milestone.reached`, `core:trait.discovered`, `core:order.born`,
  `core:order.extinct`, `core:world.created`, `core:era.changed`), and the
  checker lists them; mods declare their own in data. Event rows are
  public by default.
- **Leaf sets, not leaves.** `select`, `regions` and an event's `leaves`
  give sets; `read` returns one array per set. A hook that wants
  per-region logic works on `summary` at a coarse level (level 5 is
  6,144 regions, ~310 km on Earth).
- **What isn't exposed:** per-leaf iteration of the whole tree each tick,
  Rust internals, other mods' private ids, the policy, the player's
  settings, files.

### 4.3 Today's rules on the new surface

Today all rule files fill one global table, `rules`, and see plain
numbers (`rules::World`, `Action`); they can't change the sim. The new
surface keeps every one of these as a core hook, adds reads of fields and
rows, and adds writes through the gate.

| Today (`rules/*.luau`, `crates/rules`) | Becomes | Kind |
|---|---|---|
| `rules.income(w)` (`credits.luau`) | `core:economy.income`, `w` = `World.stats` | provider (public, writable: mods may wrap income) |
| `rules.bonus(m)`, `rules.bonuses` | `core:economy.milestone_bonus`; the `bonuses` table moves to a `bonus` column in `milestones.toml` | provider + data |
| `rules.discovery(d)` (`life.luau`) | `core:economy.discovery` | provider |
| `rules.cost.<kind>(a, w)` (`actions.luau`) | `core:cost.<kind>` per action id (`core:cost.impact` …); a mod's actions get `<mod>:cost.<action>` | provider per action |
| `rules.pace(w, mode)` (`pace.luau`) | `core:pace` | provider |
| `rules.shower(ctx)` (`actions.luau`) | `core:actions.shower` | provider (called per use) |
| `rules.traits(ctx)` (`life.luau`) | generator `core:world_traits`; ctx keeps `seed`, `count`, `generated_price`, `world` (at birth); `traits` and `capabilities` come from `w.data:rows(...)` instead of being copied in | generator |
| `rules.bodies(ctx)`, `rules.body_tables` (`bodies.luau`) | generator `core:world_bodies`; `body_tables` → data | generator + data |
| `rules.ui.inspect(ctx)`, `rules.ui.status(ctx)` (`ui.luau`) | panels `core:inspect`, `core:status`; mods add panels | panel |
| `rules.util` (`_util.luau`) | `mod.export("util", {...}, { visibility = "public" })`; mods use `mod.import("core:util")` | export |
| — (new) | `core:rules_era` (`mod.every`): the salinity placeholder and per-era summaries | listener |
| — (new) | `core:marks.from_event`, `core:looks.order_born`, `core:looks.role_weights` (band0-spec §5) | listeners |

`crates/rules/src/lib.rs` changes accordingly: `Rules` holds one
environment per namespace, the registries (listeners, providers,
generators, panels, exports), the write queue and the gate. The Rust
callers (`economy.rs`, `inspect.rs`, the examples) call providers and
generators by id instead of by `rules.<name>`.

### 4.4 The example mod

`mods/example/` ("lantern caves") shows the format end to end and is the
checker's first fixture: it must pass with no errors, and its interface
report must list exactly its public ids (`example:spore_load`,
`example:caves`, `example:glower`, `example:spore_glow`,
`example:spore_bloom`, `example:mean_spores`, and its knobs). It is off
in `mods/mods.toml`. Until 0c declares `core:karst_fraction`, the checker
reports that bound as "needs Rust" and exits with code 2.

`data/fields.toml`, a public read-only field and a private one:

```toml
{{#include ../mods/example/data/fields.toml}}
```

`data/realms.toml` and `data/roles.toml`:

```toml
{{#include ../mods/example/data/realms.toml}}
```

```toml
{{#include ../mods/example/data/roles.toml}}
```

`data/looks.toml`, `data/knobs.toml`, `data/schedule.toml` and
`data/events.toml`:

```toml
{{#include ../mods/example/data/looks.toml}}
```

```toml
{{#include ../mods/example/data/knobs.toml}}
```

```toml
{{#include ../mods/example/data/schedule.toml}}
```

```toml
{{#include ../mods/example/data/events.toml}}
```

`data/patches.toml`:

```toml
{{#include ../mods/example/data/patches.toml}}
```

`rules/spores.luau`:

```lua
{{#include ../mods/example/rules/spores.luau}}
```

## 5. Checker spec

The headless checker runs from a published build against a worktree's
`PLANETSIM_DATA`, `PLANETSIM_RULES` and `mods/` (replan, "Build-free work
runs against a previous build"). Range checks live in the loaders, not in
the checker, so the game and the checker reject the same things. The
build session implements this list.

**Messages.** Each has a severity (error, warning, note, needs-Rust), a
stable code (`E-REF-001`), the file and line, the id, a message and a
hint. Output is text, or JSON with `--json`. Exit codes: 0 clean, 1 any
error, 2 only needs-Rust notes. Flags: `--mods a,b` (override the load
list), `--all` (every folder in `mods/`), `--run <ticks>`, `--seed`,
`--json`, `tables --markdown`.

**A. Manifests and load order**
1. Every `mods/<dir>/` has a `mod.toml`; `id` matches the folder, has the
   right syntax, is unique and not reserved; unknown keys are errors.
2. `game` and `api` ranges include the running build's; every dependency
   is present at a matching version; no cycles.
3. `mods.toml`: every listed mod exists; dependencies and `load_after`
   come earlier. On failure, print a working order.

**B. Tables**
4. Each data file is a known table or a raw table; raw tables within two
   edits of a known name are warned about.
5. Each table parses with the game's own loader (`deny_unknown_fields`,
   `format` known, range checks).
6. Ids: syntax; no duplicates per namespace and table; no row defined in
   another namespace.
7. References: every id-valued column resolves, after all mods and
   patches, to a row in the right table that the file's namespace can
   see. A private id of another mod reads "unknown or private id".
8. Units parse (the knob unit parser); ramps and stops are sorted;
   numbers are finite and inside the loaders' ranges.
9. Rust vocabularies: every generator, feature function, channel, shape,
   fade model, layer, placement, motion, energy kind, coast factor,
   weather chance rule, karst climate input and shell layer type exists.
   An unknown one is needs-Rust, naming the vocabulary and what exists.
10. Registered names, both ways: `schedule.toml` "rust" rows against the
    sim's processes; refinement signals and realm bounds against
    registered signals and fields; `[[rust_field]]` ids against Rust's
    `FieldDecl`s; event ids against Rust's emitted events;
    `mod_policy.toml`'s `[tables]` against the table registry.
11. Table checks: every material's patterns exist (at most 2); every
    role has a layer, placement and motion; every mark kind has a shape,
    fade and params, and the per-kind budgets sum to at most
    `total_budget`; every look binding names a field the file's namespace
    can read; tiers' ranks are unique; a realm's tiers exist; coasts have
    exactly one `fallback`; karst has a last row with an empty `when`
    (warn on rows that can never match); weather has an `always` row;
    shells' `keep_top < max_layers`; refinement levels inside
    `MAX_LEVEL`; data knobs have `default` inside `[min, max]` and no
    `field`; `mod_policy.toml` isn't in a mod.
12. Order-sensitive core tables (traits, milestones, roots, biosphere
    founders) keep their core rows in the frozen order: today's
    `tests/traits.rs`, `tests/milestones.rs`, `tests/roots.rs` and
    `tests/biospheres.rs` checks, run as checker commands.

**C. Patches and permissions**
13. Every patch: the target exists and is visible; the op is allowed for
    the table; merge keys exist in the schema; a replace row is a valid
    row with the target's id; permission under `patch_policy` and the
    target's `writable`.
14. List every patch, grouped by target; report conflicts (same row and
    key from two mods) with the winner by load order.
15. List every grant given and received.

**D. Rules**
16. Load each namespace's `rules/*.luau` in its own environment; syntax
    errors, and `--!strict` type errors when `luau-analyze` and the
    generated API definition file are available.
17. Registrations: hook names valid; `on` events, `every` processes,
    `wrap` targets and `import` ids exist and are visible; wrap targets
    are writable; no id is provided twice in one namespace.

**E. Interface report**
18. Per mod: its public ids by kind (fields with `writable`, rows by
    table, providers, exports, events, knobs), as its interface; the ids
    of other namespaces it reads, writes, patches, wraps or imports; and
    its needs-Rust list.

**F. Short run** (`--run`)
19. A seeded world for N ticks with the mod set: every hook fires at
    least once where it can (synthetic events are emitted for listeners
    whose events don't occur); every write through the gate is recorded,
    and a refused write is an error naming the hook, id and rule that
    refused it.
20. Data-field totals before and after, against the logged sources and
    the built-in processes (conservation); instruction counts per hook;
    write volume per tick.
21. Determinism: run twice, compare `Space::hash()`, `FieldSet::hash()`
    and the write log; then save, load and compare again. Load the save
    without the mods: opaque blobs and a warning, no crash.
22. Without `--mods`, the same run on core alone, and a short diff of the
    stats the mod set changes.

**G. Fixtures**
23. `mods/example` passes with no errors (exit 0 once 0c lands; 2
    before), and its interface report matches a checked-in expected list.
24. Later, one broken fixture per error code under `mods/_fixtures/`, each
    expected to give exactly its code.

## 6. Decisions for review

Each was made unattended from the owner's rules, Earth and the design
notes. *Reverse* says how to undo it.

1. **`core` is a mod** with the same loader, environment and permission
   gate as any other, except that it loads first and its ids are public.
   *Reverse:* special-case core in the loader (more code, two paths).
2. **Load order is the player's explicit list,** checked, not sorted
   automatically. *Reverse:* topologically sort `mods.toml` by
   dependencies, ties by name.
3. **Ids are lowercase snake_case everywhere;** `rocks.toml`'s CamelCase
   names become `cap_limestone` … (band0-spec wrote `core:FreshBasalt`;
   this page uses `core:fresh_basalt`). *Reverse:* allow CamelCase for
   material ids.
4. **No bare-name fallback from a mod to `core`:** a mod writes
   `core:bioluminescence` in full, as sim-space §4 says. Simple and never
   ambiguous when a mod later adds a same-named row. *Reverse:* let a bare
   name try the mod's namespace, then `core`, with a checker warning on
   shadowing.
5. **Handles in load order (core first, file order), not sorted by
   `ns:name`,** so core handles never move when a mod is added (trait
   bits, roots hashing, texture layers). Deviates from sim-space §4.
   *Reverse:* sort by `ns:name`, and accept that adding a mod renumbers
   core handles (saves are by name either way).
6. **Order-sensitive tables tombstone on `remove`** (traits, milestones,
   roots, founders), so handles and saves stay stable. *Reverse:* forbid
   `remove` on those tables.
7. **`mod_writable` is spelled `writable`,** one flag for every kind of
   id. *Reverse:* keep `mod_writable` for fields.
8. **Field ids carry no unit suffix** (`regolith`, `ice`), since the unit
   is in the declaration; band0-spec §3.1's `regolith_m`, `ice_m` are
   used in the drafts for now. The build session picks one name per field
   when it declares them. *Reverse:* keep `_m` suffixes.
9. **No Rust field is writable by mods yet;** `core:soil_organic` (data)
   is. Candidates for the reviewed list: `core:soil_fertility` (nutrient
   mods), `core:dust_deposition` (dust and ash mods), `core:regolith`
   (soil mods). **Owner, 2026-12-11: none for now; keep them closed.** A
   mod-permissions pass follows once the sim core works (after 0d).
   *Reverse:* flag them in `[[rust_field]]`.
10. **The band 0 mosaic hold is a rule, not a number:** hold when an
    epoch passes in under `hold_factor × blend_s` of real time.
    *Reverse:* restore a fixed `hold_above_pace` knob.
11. **Marks with relief fade by erosion** (gone when local erosion since
    birth exceeds their relief), burns by plant cover, so their lifetimes
    come from the sim's own rates. *Reverse:* plain half-lives per kind.
12. **Realm bounds are AND-ed ranges in TOML,** evaluated in Rust per
    leaf, with a Luau rule for anything more. *Reverse:* realms as Luau
    rules only (slower, per era).
13. **One `materials.toml` for rocks, sediments and surfaces,** instead of
    `rocks.toml` plus `surface.toml`. *Reverse:* split by `class` into two
    files feeding one handle space.
14. **Coast types as products of Rust factors,** a transcription of
    today's scores, checked bit for bit before the old code goes.
    *Reverse:* keep the score array in Rust and make only labels and
    colours data (mods then can't add coast types).
15. **`schedule.toml` and `refinement.toml` live in `crates/sim/data/`,**
    not sim-space's folder, because they name the sim's processes and
    signals; `refinement.toml` owns the stored depth. *Reverse:* keep them
    in sim-space with the names as strings it doesn't check.
16. **Band 0 tables sit in `crates/sim/data/` until `sim-detail` exists.**
    *Reverse:* create `crates/sim-detail/data/` with the crate.
17. **Mods may add Luau cadences to `schedule.toml`** (`runs = "luau"`),
    and nothing else there. *Reverse:* fixed core cadences for mod hooks.
18. **Event kinds are rows** (`events.toml`), public by default like
    other rows; Rust registers the kinds it emits. *Reverse:* events as
    Luau-declared ids with hook visibility.
19. **Writes queue to the end of the tick** in load, registration and
    call order; hook budgets count instructions, not time. *Reverse:*
    apply writes immediately (order then depends on hook order within the
    tick, still deterministic but harder to reason about).
20. **`fields:set` only on data fields;** Rust fields take `add` and
    `rate` only, logged as sources. *Reverse:* allow `set` on writable
    Rust fields.
21. **Themes become rows,** so mods can add one; the player picks it.
    Layout stays the player's only. *Reverse:* keep theme a singleton.
22. **`mod_policy.toml` is the player's,** never patchable by mods; it
    also holds the per-table patch flags. *Reverse:* move the table flags
    into each table's file header.

## 7. For the build session: order of wiring

1. `sim_core::data` loader and the table registry (key, rows, merge,
   order), with `format` and `deny_unknown_fields`; namespacing and
   handles (load order).
2. Saves by id: traits (and the growable trait bitset), milestones.
3. The headless checker's A–C and E against core alone; then the example
   mod as fixture.
4. Migrate existing tables (§3) through the loader, one per commit,
   removing their `include_str!`s from the grep allow list.
5. `rocks.toml` → `materials.toml`; `coasts.toml` and `karst.toml` with
   their bit-for-bit tests; then the band 0 tables as band 0 is built.
6. The Luau environments, registries, gate and write queue; core's
   `rules` shim; the checker's D and F.
7. `fields.toml`, `schedule.toml`, `refinement.toml` and `shells.toml`
   with 0b/0c; `realms`, `tiers`, `roles` with layer 4 (layer 1
   placeholders read `roles.toml` first).
