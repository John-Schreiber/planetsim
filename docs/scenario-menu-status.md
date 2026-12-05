# Scenario menu: status

> **Now (2026-12-05):** Archived: DESIGN 25 and 26 are done and in master (5267f89, 3b477d7). Its decisions for review are listed in the roadmap. See the [roadmap](roadmap.md) for order and open decisions.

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

## Item 25: camera and key table

Built: `app/assets/controls.toml` and `app/src/keys.rs` (the `actions!`
list, parsing with checks for unknown, missing, duplicate and double-bound
entries, `just`/`held`/`consume`, `key_label`, `help_line`), and the
camera in `camera.rs` (`heading`, `look_pitch`, walk, climb, look
blending). Every system that read a `KeyCode` now asks the table.

### Decisions for review (item 25)

1. **Knobs moved behind Alt** (Alt+R C T S P W B V N; Shift+Alt lowers).
   W A R S were knobs; the item said they "have to move", and behind a
   modifier keeps the letters people know. Reverse: the `knob_*` rows in
   `controls.toml`.
2. **Animals moved from A to L.** L was free once it stopped restarting
   (item 26). Reverse: the `animals` row.
3. **No Q/E roll or turn.** Q is the tool key and the Colemak E position
   sends F (wind and currents). Turning is drag or middle drag instead.
   Reverse: add `turn_left`/`turn_right` actions and rows, and move Q or F.
4. **PageUp/PageDown climb and descend** (exponential, `altitude_rate`).
   The keys near W A R S are taken or are typing keys. Reverse: the
   `altitude_*` rows.
5. **Middle drag looks around and stays** where you left it; no snap
   back on release. Z/Home brings north up and level again. Reverse:
   ease `heading` and `look_pitch` to zero on middle release in
   `orbit_camera`.
6. **Left drag turns into looking around from closeness 0.6**
   (`mouselook_from`, smoothstep to 1.0), not a switch. A knob in the
   `[camera]` table.
7. **Feel settings are in the same TOML** (`look_sensitivity` 0.004
   rad/px, `invert_y` false, `move_speed` 0.8 altitudes/s,
   `altitude_rate` 1.5/s). No in-game settings screen yet.
8. **Alt-less bindings don't fire while Alt is held**, so Alt+R doesn't
   also walk back. Shift is never part of a binding, only a variant.
9. **Backspace and Enter stay unbound** (see item 26, decision 2).
10. **The README's key tables are a second, hand-written copy** of the
    table. Not generated yet; a check or a generated table is open.

Not checked by hand: walking and looking around were run in a demo
(no panic), not driven with the keyboard and mouse.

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

Items 26, 27 and 25 are done. Open from 25: roll, focus on selection,
bookmarked views, in-game rebinding, and the README key tables generated
from `controls.toml`.
