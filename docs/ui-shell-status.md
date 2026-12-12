# UI shell: status (branch `ui-shell`, planetsim-6e)

> **Now (2026-12-05):** Partly done: steps 1–6 are in master; the
> leftovers' first five (status line, PLANET table and FORECAST sparklines,
> window sizes and the show/hide list, pinned windows, knob drag and the
> registry) are on branch `ui-leftovers` (section 7). What is left is under
> "Open". See the [roadmap](roadmap.md) for order and open decisions.

Work list from planetsim-43, 2026-12-05, in order:

1. README key tables generated from `app/assets/controls.toml`.
2. The rest of DESIGN item 25: focus on selection, bookmarked views,
   roll if cheap. In-game rebinding waits.
3. The menu and window chrome from `docs/deprecated/ui-review.md`, with its defaults
   for the five owner decisions.
4. DESIGN item 30: better stand-ins for life, then wind and currents, then
   impacts, each priced with `scripts/bench-frame.ps1`.

## What is built

### 1. Key tables from one source

Each README key table sits between `<!-- keys: <section> -->` and
`<!-- end keys -->`. The rows come from `controls.toml`: each `[[key]]`
row has a `section` (or takes the previous row's), and `[[pointer]]` rows
list the mouse inputs. The app test `keys::tests::readme_matches_the_table`
fails when the README differs; `PLANETSIM_BLESS=1` with the same test
rewrites the blocks. It also fails when a section has no block or a block
names no section. The in-game help bar already read the table (item 25).

### 2. Focus, bookmarked views, roll

`camera.rs`: a `View` (yaw, pitch, altitude, heading, look, roll) and
`Orbit::flying`, the view the camera eases to; it replaces the home-view
flag, so Home, focus and bookmarks share one easing. `camera_keys` reads
the keys. Focus (C) flies to the inspected place (`inspect::Inspecting`)
at `focus_altitude`, standing back so the place sits mid-screen under the
automatic tilt (`view_of`; test `focus_puts_the_place_mid_screen`).

### 3a. The menu bar

`menus.rs` and `assets/menus.toml`: a bar at the top (Planet, Time, View,
Tools, Life, Knobs, Help) whose items are action ids. Labels and keys come
from `controls.toml`. A click presses the action for one frame
(`keys::press`, made live in `First` by `advance_presses`), so the systems
that answer the key answer the menu. A test checks every action is in a
menu or in `not_in_menus`. `PLANETSIM_MENU=<title>` opens a menu at start.
The knobs have no keys now (decision 9). Save scenario, Restart and New
seed are actions too, with no keys.

### 3b. Time on the bar

The time controls (pause/run, slower, faster) are buttons on the menu
bar, with tips giving their keys, followed by the time line (time, era,
credits and income, fps, speed, layer, seed, lighting: `Body::TimeBar`,
still filled by `ui.rs`). The separate time bar is gone. The bar wraps to
a second row on narrow screens (seen at 1280×720).

### 3c. Tool palette

The TOOL window lists every tool with its key; the one on right-click is
lit, and a click puts a tool there. Brush, cost and messages stay under
it. Tool names come from `interact::Tool::name` for the palette and the
Tools menu (`interact::tool_for`), not from labels in `menus.toml`.

### 3d. Knobs panel

`knobpanel.rs` fills the KNOBS window (K, or Knobs → knobs panel): a row
per knob with its value and − / + buttons. Click a value to type one
(Enter sets, Esc or a click elsewhere cancels). Test
`shown_values_type_back` checks every shown value parses back.
`PLANETSIM_MENU=knobs-panel` opens it at start.

### 3e. Window chrome

Every titled window has − (roll up by hand; + unrolls), pin (placed
before the other windows, so they move around it) and × in its title.
× presses the window's toggle where it has one (knobs, tree, place, the
scenario dialogs); always-shown panels are shut instead, until Window →
show closed panels. Window → reset window layout sends every window home
and forgets `saves/windows.txt` places. Panels are opaque. The field
guide keeps its own bar (`plain_title_bar`).

### 6a. Key sheet

H opens a KEYS window in the centre: every key by section (titles in
`controls.toml`'s `[[section]]` list), mouse inputs first. It starts
closed, and the help bar along the bottom is gone (a setting brings it
back). `PLANETSIM_MENU=keys` opens the sheet at start.

### 6b. Milestones in one row

The milestone strip is one row under the menu bar, clipped at its width;
pointing at it shows every chip (`lore::expand_track`).

### 5a. Telemetry strip

A new dock, `Dock::Strip`, lays windows left to right along the bottom:
PLANET, FORECAST, the legend and the altimeter. The tool palette and
FILES move up to the left column, above KNOBS. The legend and the
altimeter have title bars now (their title rows), so they roll up when a
small screen has no room, like the rest. `app/assets/layout.toml`
(`telemetry_strip`) switches back to the old columns.

### 5b. Right column

PLACE (when a place is inspected) sits on top of the right column, and
LIFE below it holds two tabs, biosphere and events, so EVENTS no longer
disappears when a place is inspected.

### 7. Leftovers (branch `ui-leftovers`, 2026-12-05)

Worklog: `worklogs/2026-12-05-ui-leftovers.md`.

- **Status line** (`status.rs`, `status_line` in `app/assets/layout.toml`):
  a thin bar along the bottom edge. Left: the place under the pointer,
  its latitude, longitude and height above or depth below the sea (from
  the shown globe, so it follows the pointer at once), then the cell's
  climate, ground and life count from the sim thread (`Command::Hover`,
  `inspect::describe_brief`), dim while they are for the cell just left.
  Right: a hint for what the pointer is over. On the globe: click,
  right-click with the tool's price, drag, scroll. On a control: its
  `status::Hint` (title bars, value cells, the grip, the forecast, the
  registry groups). The telemetry strip now sits above the bottom bars.
- **PLANET** is a table: three columns (climate, surface, interior) of
  label and value, numbers right-aligned (`ui::planet_table`).
- **FORECAST** starts as one sparkline per vital sign with its value
  and the median ahead; a click opens the fans and another click closes
  them (`forecast_fans` in `layout.toml`). `fan.rs` draws both from the
  same curves.
- **Window sizes**: KNOBS and LIFE have a grip in the bottom-right
  corner. Drag to size; double-click it for the window's own size. The
  size is kept with the place in `saves/windows.txt` (an optional
  `W H` after the place). A sized window clips, and its `WinBody` takes
  the height and scrolls with the wheel. While it is being sized it keeps
  its place and the others make room.
- **Window → show/hide list**: every named window (`Win::listed`), shown
  or hidden; a click switches it, by its toggle or by shutting it
  (`"@windows"` in `menus.toml`). The menu stays open so several can be
  switched.
- **Pinned windows stay shown on their key** (`windows::keeps_shown`):
  K, H, F3 don't hide a pinned window, and Tab cycles a pinned tree
  between rows and clades. × still closes it and unpins it.
- **Knobs panel**: drag a value left or right to change it (24 px a
  nudge, Shift ten times finer), or click it and type. Below the nudged
  knobs, the whole registry by group (each `sim::knobs::Category`, then
  the innovations), folded until clicked; names carry the knob's doc, key
  and range as a tip. While a group is open, frames carry every knob's
  value. `PLANETSIM_MENU=knobs-registry` opens it with a group unfolded.
- **Smaller fixes**: notices take the theme's colours (they had a copy);
  × on the tree closes it at once (it used to step rows → clades), and
  Shift+Tab does too; `PLANETSIM_DEMO=ui` shoots the panels.

## Open

- **In-game rebinding** and a **settings screen** for the camera feel
  (decision 3): the key table is the base.
- **A command palette** (owner decision U2): could read `menus()`.
- **Scenario thumbnails** in the scenario menu.
- **DESIGN 19's rest**: the UI-scale setting, images sized in real
  pixels, the companion window.
- **Resizing more windows**: the field guide, the scenario menu and the
  tree have long or drawn content and need their insides to follow a
  size (the guide's body has its own `max_height`, the tree is a raster
  of fixed size). Only KNOBS and LIFE are resizable now.
- **Status line extras**: the latest notice on the status line (notices
  stay under the menu bar, decision 28); hints for the brush ring's size
  and for what a drag on the globe does close up (mouselook).
- Nothing here has been tried by hand: the demo shots show the status
  line, the table, the sparklines and fans, the window list, a sized
  window and the registry; dragging values and grips is untested by hand.

## Decisions for review

Each: the choice, why, how to reverse it.

1. **A test with a bless switch, not `build.rs` or an mdBook include.**
   The README must read well on GitHub, where includes don't work, and a
   build shouldn't rewrite tracked files. Reverse: drop the markers and the
   test; write the tables by hand.
2. **One row per action** in the README tables, with the table's short
   labels. Details the old hand tables carried (save paths, the 1 Myr/s
   start, fire refused in thin air) moved into the prose around them.
   Reverse: merge rows by `help` group in `section_table`.
3. **In-game rebinding waits** (43's call). The table and its checks are
   the base for it: a rebinding screen writes `controls.toml`.
4. **Focus is C** ("centre"; free since the knobs moved behind Alt). It
   flies to the place last clicked (the inspect marker), keeps the
   heading, and comes down to `focus_altitude` = 0.15 radii (about
   950 km on Earth, regional) unless already lower. With nothing
   inspected it shows a notice. Reverse: the `focus` row and `[camera]`
   value.
5. **Views are Ctrl+1–4, stored with Shift+Ctrl+1–4.** The digits are the
   layers, and Shift is the table's variant modifier, so storing is the
   variant of going. RTS games often store with Ctrl+digit and go with the
   digit; that would take the layer keys. Reverse: the `view_*` rows.
6. **Views last for the session**, not saved with the world or in a file:
   a view is a place on one world, and saves are exact snapshots of the
   sim, not the viewer. Reverse: write `views` (a `Local` in
   `camera_keys`) to a file beside the save.
7. **Roll is Ctrl+Q / Ctrl+F** (the physical Q and E keys on the owner's
   Colemak; bare Q is the tool key, bare F wind), at `roll_rate` 0.8 rad/s.
   It turns the picture about the line of sight; moving and dragging
   still follow the heading, not the roll. Home levels it. Reverse: the
   `roll_*` rows and the `Quat::from_axis_angle` line in `orbit_camera`.
8. **Auto-spin pauses during a flight**, so the flight can arrive.
9. **Knobs have no keys** (the review's default for owner decision 1):
   the Knobs menu raises and lowers each one; the panel with typed values
   comes later in step 3. The keys are a setting: put
   `keys = ["Alt+KeyR"]` (etc.) back on the `knob_*` rows in
   `controls.toml`.
10. **A menu bar, no command palette yet** (default for owner decision
    2). A palette could read the same `menus()`.
11. **A Time menu** (pause, slower, faster) until the time controls move
    onto the bar as buttons (review step 2); the review's menu list has
    none. Reverse: drop it from `menus.toml` (and the test asks where
    those actions went).
12. **Tools from the menu go on the right mouse button**, not used: the
    pointer is on the menu, not the globe (the review's palette works
    this way).
13. **Quick load from the menu asks "Discard the current world?"** like
    any other open; the key keeps its double tap.
14. **A menu press is a one-frame key press** for every system, including
    `held` (a raise from the menu would be one stroke, but tools only
    select from the menu).
15. **Word buttons for time** ("pause"/"run", "slower", "faster"), not
    ▶ ❚❚ glyphs: the UI font may not have them, and words match the
    menus. The Time menu stays (it lists the keys). Reverse: `time_label`
    in `menus.rs`.
16. **The bar keeps the whole time line**, fps and seed included, rather
    than trimming it to time and credits. Trimming is a choice for the
    status line (review step 6).
17. **The palette stays bottom left** (not the left edge, as the review
    draws it) until the telemetry strip frees the left column (review
    step 5). Reverse: its `Win::new("tool", Dock::BottomLeft, 0)`.
18. **The knobs panel shows the nine knobs the Knobs menu nudges**
    (day length … nitrogen), in the key table's order; it showed seven
    before (no vigour or nitrogen). Each knob's sim key and step now live
    on its `knob_*` row in `controls.toml` (`knob`, `nudge`), read by the
    key handler, the panel and the sim thread's frame; `SHOWN_KNOBS` and
    main.rs's table are gone. Reverse: drop rows from the table.
19. **Typed values, no drag on the value.** Click a value, type a number
    with or without a unit, Enter. The text goes to the sim thread's
    `Params::set_knob_text` (the scenario files' parsing), and a bad value
    comes back as a notice. Dragging to change a value is not built. *(Built on `ui-leftovers`, 44.)*
20. **Registry knobs** (the rest of `sim::knobs`, by group) are not in the
    panel or menu yet; a knob is shown when it has a nudge row. *(In the panel on `ui-leftovers`, by group; not in the Knobs menu.)*
21. **Opaque panels** (the review's default for owner decision 5), as the
    theme setting `panel_alpha = 1.0` in `app/assets/theme.toml`; 0.86 was
    the old look. Reverse: that value.
22. **× on always-shown panels shuts them** for the session (not
    remembered between runs); Window → show closed panels brings them all
    back. No per-panel show/hide list in the Window menu yet. *(Built on `ui-leftovers`, 41.)*
23. **Pin only changes placement order** (pinned windows go right after
    the bars). The review also had pinned windows stay shown when their
    key is pressed; not built. *(Built on `ui-leftovers`, 43.)*
24. **No resizing yet.** Long windows still scroll with the wheel. *(KNOBS and LIFE on `ui-leftovers`, 39.)*
25. **Chrome labels are text** (− / + / pin / ×), not icons.
26. **No help bar** (the review's default for owner decision 3): the
    menus and the H key sheet show the keys, and nothing about keys is on
    screen at start. The old bar is the setting `hint_strip = true` in
    `controls.toml`.
27. **The key sheet is a centre window** (it may cover the globe while
    open, like the field guide); H, × or the Help menu close it.
28. **No status line yet** (review step 6): what's under the cursor would
    need a place description each frame from the sim thread. Notices stay
    under the menu bar; clicking a place shows it in PLACE. *(Built on
    `ui-leftovers`: the sim describes a place when the pointer's cell
    changes, not each frame; 34–36.)*
29. **The milestone strip shows the count and the latest milestones
    first**; odds and "?"s are seen on hover (or on a wide screen).
30. **Telemetry strip at the bottom** (the review's default for owner
    decision 4), as the setting `telemetry_strip = true` in
    `app/assets/layout.toml`; `false` is the old left column. The strip
    holds the panels as they are: PLANET is not yet a compact table and
    FORECAST not yet sparklines that open into fans. *(Both on `ui-leftovers`, 37–38.)*
31. **The tool palette moves to the left column** (top), FILES under it,
    KNOBS after (decision 17 waited for this).
32. **The legend and altimeter roll up** to their titles when crowded,
    instead of overlapping (they had no title bar, so they couldn't).
33. **LIFE opens on the biosphere tab** (`life_tab` in
    `app/assets/layout.toml`; "events" opens on the news). The events
    were always shown before, except while inspecting; now they're one
    click away, and big ones still come as notices.

34. **The status line shows facts from the sim thread, dimmed while
    stale.** The sim answers between steps (a step can take hundreds of
    ms), so on a turning globe the facts lag the pointer; position and
    height are read on the render side and never lag. Reverse:
    `status::show` (drop the facts, or show them only when fresh).
35. **The status line asks the sim at most every 60 ms** and only when
    the cell changes (`ASK_EVERY_S`).
36. **Notices stay under the menu bar**, not on the status line (as 28).
37. **PLANET's table drops "view" into two cells** (altitude, relief ×)
    and splits carbon into outgassing and weathering; three groups of five
    or six. Reverse: `ui::planet_table`.
38. **FORECAST starts on the sparklines** (`forecast_fans = false`): the
    strip is shorter, and the fans are a click away. Reverse: `true`.
39. **Only KNOBS and LIFE are resizable** (see Open). The grip is a
    corner drawn as two borders, not a glyph (decision 25's reason).
    A window's size is forgotten with its place (double-click on the
    title, or Window → reset window layout); double-clicking the grip
    forgets only the size.
40. **The KNOBS body is at most 60 % of the screen's height** unless
    sized, and scrolls: with a registry group open it would otherwise be
    rolled up for want of room.
41. **The show/hide list lists only named windows**: not the bars, the
    notices, the field guide (opened by links), PLACE (shown with an
    inspected place) or the dialogs. Names are the titles in lower case
    (the key sheet is "keys").
42. **× presses a window's toggle with Shift**, which the tree reads as
    "off" (Tab alone steps rows → clades → off). Shift+Tab also closes
    the tree; the key table's label says so.
43. **Esc still closes a pinned scenario menu or PLACE**: pinning keeps a
    window on its *toggle* key only, as the review says.
44. **Drag steps**: 24 px a nudge; registry knobs without a nudge row
    step ×1.1 when positive and bounded below by zero, else a hundredth
    of their range (5 % of the value for an open range). Shift is ten
    times finer. A drag sends every new value to the sim at once (no
    "release to apply"). Reverse: `DRAG_PX`, `default_nudge`.
45. **Knob values show three significant digits** (`24.0 h`, not
    `24.00 h`), and e-notation below 0.001, so every value typed back
    lands within half a percent (a test checks every registry knob).
46. **The registry includes the generation and numerics knobs** (their
    own groups): generation knobs only act on a new world, numerics trade
    accuracy for speed. Reverse: drop them in `knobpanel::groups`.

## Checks

- `cargo test -p app --features dev` (24 tests), lint with no new warnings,
  `PLANETSIM_DEMO` runs (no panic). Focus, views and roll have not been
  tried by hand.
- Menu bar: a 2400×1350 demo shot with `PLANETSIM_MENU=knobs` shows the
  bar over the time bar and the open Knobs menu over the milestones.
  Clicking items has not been tried by hand.
- `ui-leftovers`: `cargo test -p app --features dev` (33 tests: new ones
  for the status line's place text, knob drags, and the registry typing
  back), `cargo ftest`, lint with no new warnings, `PLANETSIM_DEMO=ui`
  shots (in the worklog).
