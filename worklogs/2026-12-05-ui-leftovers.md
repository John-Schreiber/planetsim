# 2026-12-05: UI shell leftovers (DESIGN 27, 25, 19)

Branch `ui-leftovers`, from master ed25459. Roadmap Feature item 3, the
first five bullets. Status and decisions: `docs/ui-shell-status.md`
(section 7, "Open", decisions 34–46).

## What I did

1. **Status line** (`app/src/status.rs`): a bar along the bottom edge.
   The place under the pointer (latitude, longitude, height or depth from
   the shown globe; climate, ground and life count from the sim thread
   through the new `Command::Hover` and `inspect::describe_brief`) on the
   left, a hint on the right: on the globe what click and right-click do
   there and the tool's price; on a control its `status::Hint`. The
   telemetry strip now docks above the bottom bars. Setting:
   `status_line` in `app/assets/layout.toml`.
2. **PLANET as a table** of three columns (climate, surface, interior);
   **FORECAST as sparklines** that open into the fans on a click
   (`forecast_fans` in `layout.toml`). `fan.rs` draws both sizes from one
   set of curves, so they can't disagree.
3. **Window sizes** (grip on KNOBS and LIFE; sizes kept in
   `saves/windows.txt`; sized windows clip and their `WinBody` scrolls)
   and a **show/hide list** in the Window menu (`"@windows"` in
   `menus.toml`).
4. **Pinned windows stay shown on their key** (`windows::keeps_shown`,
   read by the K, H, F3 and Tab handlers).
5. **Knobs panel**: drag on values (`Command::KnobSet`), and the whole
   knob registry by group, folded. Values show three significant digits
   so every one types back (test).

Found and fixed on the way:
- `notices.rs` had its own copy of two theme colours (hand-synced); it
  reads the theme now.
- × on the tree stepped it from rows to clades instead of closing it.
- The knobs panel's "click elsewhere cancels typing" check queried a
  component the hovered node didn't have.

`PLANETSIM_DEMO=ui` (new) inspects a place, shoots, opens the knobs and
the fans, sizes KNOBS small, shoots again. With `PLANETSIM_MENU=window`
the Window menu is open; with `PLANETSIM_MENU=knobs-registry` the knobs
panel opens with the planet group unfolded.

## Screenshots

- `docs/shots/ui-leftovers-2026-12-05.jpg`: status line, PLANET table,
  FORECAST fans, Window menu with the show/hide list, KNOBS sized small
  (grip in its corner). 2400×1350.
- `docs/shots/ui-leftovers-knobs-2026-12-05.jpg`: KNOBS with the planet
  registry group open, sparklines in FORECAST.

## Checks

- `cargo test --profile fast -p app --features dev`: 33 pass (new:
  `status::tests::where_reads_as_a_place`,
  `knobpanel::tests::drags_step_and_stay_in_range`,
  `knobpanel::tests::registry_groups_cover_every_knob`).
- `cargo ftest`: all pass.
- `cargo lint`: no new warnings (the app's ten are older).
- Frame cost: see "Bench" below.

## Bench

`scripts/bench-frame.ps1 -Fast -Size 2560x1440 -Views globe -Repeat 3`
(fast profile; the change is CPU-side UI work, so fast is enough to see
a cost), minimum of three runs:

| build | mean ms | p99 ms |
|---|---|---|
| master ed25459 (`ui-before`) | 7.42 | 8.65 |
| `ui-leftovers` (`ui-after`) | 7.31 | 8.26 |

No measurable cost (the difference is noise; the base's runs spread
7.42–15.9 ms from other load). Not measured: the knobs panel with a
registry group open (frames then carry ~500 knob values).

## What's open

In `docs/ui-shell-status.md`, "Open": in-game rebinding and a settings
screen, the command palette (U2), scenario thumbnails, DESIGN 19's rest
(UI scale, real-pixel images, companion window), resizing the field
guide, scenario menu and tree, and trying it all by hand (drags on
values and grips are untested by hand).

## Decisions for review

Each: the choice, why, how to reverse it. Numbers are the status doc's.

- **34. Facts from the sim, dimmed while stale.** The sim answers
  between steps, so on a turning globe they lag; position and height are
  read on the render side and never lag. Reverse: `status::show`.
- **35. Ask at most every 60 ms, only on a new cell** (`ASK_EVERY_S`).
- **36. Notices stay under the menu bar**, not on the status line.
- **37. PLANET's cells**: altitude and relief × as two cells, carbon as
  outgassing and weathering. Reverse: `ui::planet_table`.
- **38. FORECAST starts on the sparklines.** Reverse:
  `forecast_fans = true` in `layout.toml`.
- **39. Only KNOBS and LIFE are resizable**; the grip is two borders,
  not a glyph; double-clicking a title forgets place and size,
  double-clicking the grip only the size.
- **40. KNOBS' body is at most 60 % of the screen's height** unless
  sized, so an open registry group scrolls instead of rolling the window
  up.
- **41. The show/hide list lists named windows only** (not bars,
  notices, the field guide, PLACE or dialogs); names are the titles in
  lower case.
- **42. × presses a toggle with Shift**; Shift+Tab closes the tree.
- **43. Esc still closes a pinned window** that closes on Esc (pinning
  keeps it on its toggle key only).
- **44. Drag steps**: 24 px a nudge; registry knobs ×1.1 or a hundredth
  of their range; Shift ten times finer; each new value is sent at once.
  Reverse: `DRAG_PX`, `knobpanel::default_nudge`.
- **45. Three significant digits** for knob values (`24.0 h`), e-notation
  below 0.001.
- **46. The registry shows the generation and numerics knobs** too, in
  their own groups.
