# Scenario menu: status

DESIGN item 26 (save and load scenarios, a scenario menu), with the two
owner rules added to it on 2026-12-05: biospheres fold into scenarios
(`docs/biospheres.md`, "Folding into scenarios"), and no key throws the
world away. Branch `scenario-menu`, session planetsim-6e. Built unattended
while the owner was away, so the choices made are listed below for review.

## What is built

- **FILES window** (bottom left): *Save scenario…* and *Scenarios… (F3)*.
- **Save scenario:** a form asks for a name and a description (Tab
  switches field, Enter saves, Esc cancels; the form takes the keyboard
  while open). It writes `scenarios/<folder>/` through
  `sim::scenario::save`: `export`'s rasters and `scenario.toml`, plus
  `world.psnap`, named by the manifest's new `snapshot` field. A notice
  says where it went.
- **Scenario menu (F3):** Restart and New seed, then every scenario in
  `scenarios/` and every save in `saves/`, each with its name, key facts
  (start age, "a new planet" or time saved; seed; level; life) and
  description. Facts come from `Scenario::summary` and the snapshot header,
  which now records living lineages (snapshot FORMAT 22).
- **Discard the current world?** Opening anything, Restart and New seed
  ask first: Save first…, Discard, Cancel. Save first opens the form and
  runs the action after saving.
- **F9 twice** loads the quick save: the first press shows "Press F9
  again to load the quick save", a second within 1.5 s loads, any other
  key cancels. F5 stays a key.
- **Biospheres by key:** `[life] biosphere = "<key>"` from
  `biospheres.toml`; `EvolutionParams::biosphere` holds the key. The
  `life.start` knob, `LifeStart`, the L key, `% 3` cycling and the
  `start == 1` air are gone.
- **Generated scenarios:** `scenarios/generated-lifeless`, `-primordial`
  and `-modern` have no field files and build exactly what `World::new`
  makes (a test checks it). `app LEVEL SEED` opens `generated-modern` at
  that level and seed.
- **One description:** the menu, `scripts/scenarios.ps1 -List` (through
  `cargo ex scenario -- list`) and this repo's docs read each
  `scenario.toml`'s `description`; nothing copies it.
- `PLANETSIM_MENU=scenarios|save|discard` opens a window at start, for
  screenshots.

## Decisions for review

Each: the choice, why, how to reverse it.

1. **A saved scenario carries an exact snapshot as well as maps.** Why:
   "save the current world" should bring back this world, life included;
   maps alone lose every lineage. The maps stay so the scenario survives a
   later build (the snapshot format changes often) and can be hand-edited.
   On another build it opens from the maps with new life, and says so.
   Reverse: stop writing `snapshot` in `scenario::save`.
2. **Backspace and Enter do nothing now.** The rule allowed "a key that
   only opens the menu"; Enter and Backspace are also typing keys, so a key
   that pops a dialog while the player types elsewhere seemed worse than
   none. Restart and New seed are buttons in the menu. Reverse: in
   `scenarios.rs` `menu_keys`, call `ask(.., Discard::Restart(..))` on
   those keys.
3. **Old saves don't map an index to a key.** Snapshots of another format
   are refused, not migrated, until 1.0 (`snapshot.rs`), and this change
   bumps the format, so there is no old save to map. Old *scenarios* used
   `[life] start`; the six in `scenarios/` were rewritten. The `"none"`
   alias is gone as the owner's decision asked. Reverse: add a serde alias
   on `LifeSpec`.
4. **The default biosphere** for `Params::default` (examples, tests) is
   `biospheres::DEFAULT = "modern"`, as `start = 2` was; a manifest without
   `[life]` gets the file's first biosphere (lifeless), as `LifeStart`'s
   default was. Reverse: change either line.
5. **Primordial air is the scenario's knob** (`"planet.o2" = 0` in
   `generated-primordial`, as `earth-primordial` already had), not code.
   Restart keeps it, since Restart keeps the knobs.
6. **No thumbnails.** A globe picture needs an off-screen render or a
   stored image per save; not cheap. Left for item 27's menu work.
7. **Where the buttons live:** a small FILES window, bottom left, until
   item 27's menu bar exists.
8. **Save never overwrites:** a name whose folder exists gets `-2`, `-3`.
9. **Primordial Earth's description** had a literal `\n` and indent in it
   (a typo in `earth_import.rs`). Fixed there and in the file. Changing
   `earth_import.rs` changes the generator stamp, so `scripts/scenarios.ps1`
   rebuilds the three Earth scenarios once on the next play run (it
   downloads ETOPO into `data/` if missing). The output should match the
   committed files.

## Checks

- `cargo ftest` (all sim tests), `cargo test -p rules`, `cargo lint` (no
  new warnings), `cargo ex scenario -- check` on all six scenarios.
- Tests: `saved_scenario_opens_exactly` (save, summary, exact reopen,
  fallback to maps), `generated_scenario_is_world_new`,
  `folder_names_are_plain`, and the biosphere tests by key.
- The app was run (`PLANETSIM_DEMO=1`, with `PLANETSIM_MENU` for each
  window) and the menu, form and confirm were seen on screen. Clicking
  through a save and an open by hand has not been done.

## Next

Item 27 (UI review write-up), then item 25 (camera and key table, marking
the world-discarding actions as menu-only).
