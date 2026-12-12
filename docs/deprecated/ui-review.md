# UI review: hierarchy, menus and window chrome

> **Now (2026-12-05):** Done: the review and all six build steps are in master (to 1bcc3d7). The five owner decisions were built with their defaults (U1–U5 in the roadmap). See the [roadmap](../roadmap.md) for order and open decisions.

DESIGN item 27, for the owner, 2026-12-05. A review of every panel and
overlay in the viewer, then a proposed layout, menu and window chrome.
Nothing here is built yet. The decisions at the end need your call before
building; until then, the defaults marked *(default)* are what I would
build.

The yardstick is the look in DESIGN's feel notes: **tools like CAD meets
an RTS** (precise, select-then-act, hotkeys, snapping, numbers you can
type), and **data like Grafana meets a naturalist's notebook** (dense live
panels, dressed as engraved plates, ink and amber phosphor).

## What is on screen today

Screenshots were taken at 1280×720 and 2400×1350 (`PLANETSIM_DEMO=1`).

| Window | Where | Shown | Holds |
|---|---|---|---|
| Time bar | top centre | always | time, era, credits and income, fps, speed, layer, seed, day/night |
| Milestones | under the time bar | always | count, latest milestones, odds of the next ones, then "?" chips |
| Notices | under the milestones | when there is one | saves, loads, rewards, errors; fade out |
| PLANET | left column | always | temperature, sea level, land, relief, rain, air, CO2, carbon, mantle, impacts, view |
| FORECAST | left column | always | four fan charts (temp, CO2, O2, sea level) |
| KNOBS | left column | K | the seven shown knobs and their keys |
| LIFE | right column | always | biosphere, lineages, biomass, gases, dominant species |
| EVENTS | right column | when no place is inspected | evolution and extinction news, species as links |
| PLACE | right column | after a click on the globe | the place, its life as links |
| TREE OF LIFE | bottom right | Tab | the tree raster, axis, hover and click |
| Legend (TERRAIN …) | bottom centre | always | the layer's colour key |
| Altimeter | bottom right | always | altitude ladder and scale bar |
| TOOL | bottom left | always | the right-click tool, brush, cost |
| FILES | bottom left | always | Save scenario…, Scenarios… (F3) (item 26) |
| Help | bottom | H (on at start) | about 27 keys with their actions |
| Field guide | centre | from links, `/` | the encyclopedia, search, back and forward |
| Scenarios, save form, discard confirm | centre | F3, buttons | item 26 |

The window system (`windows.rs`) is good, and the review keeps it.
Windows never overlap: they glide aside and snap to each other's edges
like CAD palettes, roll up to their title for want of room, remember
where you put them, and a double click sends one home.

## Findings

### Hierarchy: what is primary

1. **Everything is the same weight.** Every panel has the same frame,
   title size and brightness, so the eye has no first place to go. The
   globe is primary. After it come the clock and speed, then the active
   tool, credits, and what you are looking at (the inspected place). The
   rest is reference.
2. **The help bar is the largest panel** and is on at start: four lines of
   27 keys across the bottom (1180 px). It is reference, shown as if it
   were content, and still incomplete (no mouse, no F11, no Esc).
3. **The top centre is crowded.** Time bar, three rows of milestone chips,
   the notices and reward toasts stack above the planet. At 1280×720 they
   cover the globe's top third. The milestones are a goal track, which
   matters, but they don't need three rows all the time.
4. **The centre is contested.** FORECAST sits over the globe at small
   sizes, and the field guide, the scenario menu and dialogs all dock
   centre, so they push each other around. At 1280×720 the scenario menu
   rolled up to its title on opening.
5. **Panels are translucent over the globe.** Text over bright ice or
   cloud is hard to read (visible in the 2400×1350 shots). Grafana panels
   and engraved plates are both opaque surfaces.

### Grouping by verb

The game has four verbs: **observe**, **meddle**, **time** and **files**.
Today the panels don't follow them:
- *Observe* is spread over seven places: the layer keys (1–7, M, F, D, A),
  PLANET, LIFE, EVENTS, PLACE, TREE, the legend and the field guide.
- *Meddle* is split between TOOL (bottom left, one tool shown), KNOBS
  (left column, hidden) and single-letter keys with no on-screen
  equivalent: you can't pick a tool or change a knob with the mouse.
- *Time* has no controls on screen: the time bar shows speed, but pause
  and speed are keys only.
- *Files* now has the FILES window (item 26), parked bottom left until a
  menu exists.

### A menu for every key

There is no menu bar or command menu. Of the 27 actions in the help,
only the item 26 ones and the field guide links can be done with the
mouse. Several letters are taken by things that should be panel
controls, not keys: the nine knob keys (R C T S P W B V N, with Shift)
fill a quarter of the alphabet. **Item 25 needs W, A, R and S for camera
movement on your Colemak board, and today they are ocean water, animals,
rotation and sunlight.** The knob keys have to move whatever the menu
looks like.

### Window chrome

Titles are consistent, but the windows aren't:
- Only the field guide has a close button (×). Everything else closes by
  its key or not at all (PLANET, LIFE and FORECAST can't be closed).
- No window can be resized; long ones scroll with the wheel (guide,
  scenario menu), the rest grow to fit.
- Some panels have no title (time bar, help, legend, altimeter, tool,
  files) and are dragged by their body; that's right for bars but makes
  the tool and files windows look like floating chips.
- There is no pin (keep shown) and no way to reset the layout except
  double-clicking each title.
- Remembered places are per window key in `saves/windows.txt`, measured
  from the nearer screen edge: good, keep.

## Proposal

### Layout

```
┌──────────────────────────────────────────────────────────────────────────┐
│ Planet  View  Tools  Life  Knobs  Window  Help │ ❚❚ ▶ ▶▶  1.5 Myr  ×0.3 │ 1473 cr +121 │  menu bar
├────┬─────────────────────────────────────────────────────────┬───────────┤
│ ⊕ I│  milestones: 10/38  latest · next (one row, expands)    │ INSPECT   │
│ ⁂ Y│                                                         │ place     │
│ ▲ U│                                                         │ life here │
│ ◉ G│                                                         │ (links)   │
│ ✕ X│                      globe                              ├───────────┤
│ ♨ E│                                                         │ LIFE      │
│ ✋J│                                                         │ EVENTS    │
│────│                                                         │ (tabs)    │
│ ◐ ,│                                                         │           │
├────┴─────────┬───────────────────────────┬───────────────────┴───────────┤
│ PLANET │ FORECAST (sparklines, tabs)    │ legend · altimeter · scale bar │  telemetry strip
└──────────────┴───────────────────────────┴───────────────────────────────┘
  status line: what's under the cursor · the last notice · hints
```

- **Menu bar** (top, thin, always): the commands, grouped by verb, each
  with its key. Right of it, the **time controls** as buttons (pause,
  play, fast) with the time and speed, then **credits**. This replaces the
  time bar.
- **Tool palette** (left edge, vertical, CAD style): one button per tool
  with its key, the active one lit; brush size and cost under it. Picking
  a tool with the mouse puts it on right-click (what Q does now). Tool
  options appear under the palette when a tool needs them.
- **Inspector** (right column, top): the clicked place and its life. LIFE
  and EVENTS share the column below as tabs, so nothing jumps when a
  place is inspected.
- **Telemetry strip** (bottom): PLANET as a compact table, FORECAST as
  sparklines that open into the full fans on click, the legend, the
  altimeter and the scale bar. One row, Grafana style, collapsible.
- **Status line** (very bottom): what is under the cursor, the latest
  notice, and context hints ("right-click: impact, 2000 credits"). Help
  leaves the screen; H opens a key sheet over the globe.
- **Milestones**: one row under the menu bar; it expands on hover.
- **Centre** stays free for the globe. The field guide, the scenario
  menu and dialogs open as floating windows over it, and they are
  the only windows allowed there.
- **Small screens:** the telemetry strip and the right column roll up to
  their titles first; the menu bar and the palette never do.

### Menus

Every action is in a menu with its key beside it. The key labels come from
item 25's key table, so menus, tooltips and the key sheet can't drift.

| Menu | Holds |
|---|---|
| **Planet** | Scenarios… (F3), Save scenario…, Quick save (F5), Quick load (F9 twice), Restart…, New seed…, Quit |
| **View** | Layers 1–7, Map (M), relief (− =), Day/night (D), Wind and currents (F), Animals (A), Spin (O), Reset view (Z), Fullscreen (F11) |
| **Tools** | the seven tools with keys, brush smaller/larger (, .), Next right-click tool (Q) |
| **Life** | Tree of life (Tab), Field guide, Search (/), Milestones, Show range |
| **Knobs** | the knobs panel (K), then each shown knob with Raise and Lower; the full registry by group |
| **Window** | show/hide each panel, Pin, Reset layout |
| **Help** | Keys (H), About |

The knob keys leave the letter row: knobs are changed in the knobs panel
(buttons, drag on the value, or a typed number, the CAD way) and from the
Knobs menu. *(default)* **No letter keys for knobs at all.** That frees R
C T S P W B V N, which is what item 25 needs.

### Window chrome

One title bar for every window that isn't a bar:

```
 TITLE ───────────────────────── ⌃ ⌖ ×
```

- **⌃ roll up** (what the window manager already does for want of room,
  now also by hand), **⌖ pin** (stays shown when its toggle key is
  pressed, and isn't pushed aside), **× close** (same as its key).
- **Drag** by the title, **double-click** to send home: as now.
- **Resize** from the bottom-right corner for windows with long content
  (field guide, scenario menu, events, knobs, tree). The size is
  remembered with the place.
- **Opaque panels** in the theme's paper colour with a hairline rule, a
  small-caps title, and tabular figures for numbers.
- **Window → Reset layout** forgets every remembered place.

### Look

- One accent colour for "you can act on this" (buttons, links, the active
  tool), so the eye finds the controls.
- Brightness carries the hierarchy: the clock, credits and the inspected
  place bright; telemetry values normal; labels dim.
- Engraved-plate touches stay where they earn it: the field guide,
  specimen plates, the tree of life. The dashboards read as instruments.

## Decisions for the owner

1. **Knob keys:** move all knob nudges into the knobs panel and menu
   *(default)*, or keep them behind a modifier (Alt+letter)?
2. **Menu bar or command palette:** a classic menu bar *(default)*, or a
   searchable command palette (Ctrl+K) with the same entries, or both?
3. **Help bar:** remove it in favour of the menu labels and an H key sheet
   *(default)*, or keep a one-line hint strip?
4. **Telemetry strip at the bottom** *(default)*, or keep PLANET and
   FORECAST in a left column (with the tool palette inside it)?
5. **Panel opacity:** opaque *(default)*, or a slider in settings?

## Building it

In steps, each playable:
1. The key table and the menu bar (with item 25), reading the same table.
2. Time controls and credits in the menu bar; the time bar goes.
3. Tool palette; knobs panel with click, drag and typed values; knob
   keys removed.
4. Chrome: roll up, pin, close, resize, reset layout; opaque panels.
5. Right column tabs (inspector, life, events) and the telemetry strip.
6. Status line; help to an H sheet; milestones to one row.
